//! A display-free driver for testing input and idle turns.

use crate::accessibility::{Access, Activation, Updates};
use crate::driver::{Driver, Loop, Monitor, Window};
pub use crate::input::{Input, KeyParts};
use crate::window::Step;
use accesskit::TreeUpdate;
#[cfg(test)]
use accesskit::{Node, NodeId, Role, TreeId, TreeInfo};
use artic_platform::{
    AppHandler, Axes, Chrome, HostContext, HostEvent, LogicalSize, SurfaceInfo, SurfaceLoss, Waker,
    WindowDesc,
};
use artic_render::{RawHandles, SurfaceId, Target};
use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::dpi::PhysicalSize as WinitSize;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::ControlFlow;
use winit::raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};

/// An adapter that applies updates while `connected`, keeping them.
#[derive(Debug, Default)]
pub(crate) struct FakeAdapter {
    pub(crate) connected: bool,
    pub(crate) applied: Vec<TreeUpdate>,
}

impl FakeAdapter {
    /// An adapter that accepts updates.
    pub(crate) fn connected() -> Self {
        Self {
            connected: true,
            ..Self::default()
        }
    }
}

impl Updates for FakeAdapter {
    fn update_if_active(&mut self, updater: impl FnOnce() -> TreeUpdate) {
        if self.connected {
            self.applied.push(updater());
        }
    }
}

/// A whole tree rooted at node 1.
#[cfg(test)]
pub(crate) fn whole() -> TreeUpdate {
    TreeUpdate {
        tree: Some(TreeInfo::new(NodeId(1))),
        ..incremental()
    }
}

/// An incremental update of node 7, with the root, 1, focused.
#[cfg(test)]
pub(crate) fn incremental() -> TreeUpdate {
    TreeUpdate {
        nodes: vec![(NodeId(7), Node::new(Role::Label))],
        tree: None,
        tree_id: TreeId::ROOT,
        focus: NodeId(1),
    }
}

/// Lines recorded by the app and its windows.
pub(crate) type Log = Rc<RefCell<Vec<String>>>;

/// A window's state, which the test changes and reads.
#[derive(Debug)]
pub(crate) struct State {
    pub(crate) size: Cell<(u32, u32)>,
    pub(crate) scale: Cell<f64>,
    pub(crate) monitor: Cell<Option<u8>>,
    pub(crate) redraws: Cell<usize>,
    pub(crate) steps: RefCell<Vec<Step>>,
    pub(crate) access: Access<FakeAdapter>,
    pub(crate) events: Cell<usize>,
}

/// A window that logs its drop.
pub(crate) struct FakeWindow {
    id: u32,
    state: Rc<State>,
    handles: Arc<dyn RawHandles>,
    log: Log,
}

impl fmt::Debug for FakeWindow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakeWindow")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl Drop for FakeWindow {
    fn drop(&mut self) {
        self.log.borrow_mut().push(format!("dropped {}", self.id));
    }
}

/// The handles of a fake window, which has none.
#[derive(Debug)]
pub(crate) struct FakeHandles;

impl HasWindowHandle for FakeHandles {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        Err(HandleError::Unavailable)
    }
}

impl HasDisplayHandle for FakeHandles {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Err(HandleError::Unavailable)
    }
}

impl Window for FakeWindow {
    type Id = u32;
    type Monitor = FakeMonitor;
    type Adapter = FakeAdapter;

    fn id(&self) -> u32 {
        self.id
    }

    fn handles(&self) -> &Arc<dyn RawHandles> {
        &self.handles
    }

    fn inner_size(&self) -> WinitSize<u32> {
        let (width, height) = self.state.size.get();
        WinitSize::new(width, height)
    }

    fn scale_factor(&self) -> f64 {
        self.state.scale.get()
    }

    fn current_monitor(&self) -> Option<FakeMonitor> {
        self.state.monitor.get().map(FakeMonitor)
    }

    fn request_redraw(&self) {
        self.state.redraws.set(self.state.redraws.get() + 1);
    }

    fn apply(&self, step: Step) {
        self.state.steps.borrow_mut().push(step);
    }

    fn access(&self) -> &Access<FakeAdapter> {
        &self.state.access
    }

    fn accessibility_event(&self, _event: &WindowEvent) {
        self.state.events.set(self.state.events.get() + 1);
    }
}

/// A monitor identified by number.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct FakeMonitor(u8);

impl Monitor for FakeMonitor {
    fn refresh_rate_millihertz(&self) -> Option<u32> {
        Some(60_000)
    }
}

/// Hands out windows, numbered from 1 and logging to `log`, keeping each one's state for the
/// test, and refuses them while `refuse` is set.
#[derive(Debug, Default)]
pub(crate) struct FakeLoop {
    pub(crate) log: Log,
    pub(crate) windows: RefCell<Vec<Rc<State>>>,
    pub(crate) refuse: Cell<bool>,
    pub(crate) exited: Cell<bool>,
}

impl FakeLoop {
    /// The window at this index in opening order.
    #[cfg(test)]
    pub(crate) fn window(&self, index: usize) -> Rc<State> {
        Rc::clone(&self.windows.borrow()[index])
    }
}

impl Loop for FakeLoop {
    type Window = FakeWindow;

    fn create_window(&self, _desc: &WindowDesc, _waker: &Waker) -> Option<FakeWindow> {
        if self.refuse.get() {
            return None;
        }
        let state = Rc::new(State {
            size: Cell::new((30, 20)),
            scale: Cell::new(1.0),
            monitor: Cell::new(Some(0)),
            redraws: Cell::new(0),
            steps: RefCell::new(Vec::new()),
            access: Access::new(FakeAdapter::connected(), Arc::new(Activation::default())),
            events: Cell::new(0),
        });
        let mut windows = self.windows.borrow_mut();
        windows.push(Rc::clone(&state));
        Some(FakeWindow {
            id: windows.len() as u32,
            state,
            handles: Arc::new(FakeHandles),
            log: Rc::clone(&self.log),
        })
    }

    fn exit(&self) {
        self.exited.set(true);
    }
}

/// Records each call as a line, then runs `react` with the line and the context.
#[cfg(test)]
#[derive(Debug)]
pub(crate) struct Script<R> {
    pub(crate) log: Log,
    /// The time of the most recent frame.
    pub(crate) frame_time: Option<Duration>,
    pub(crate) react: R,
}

#[cfg(test)]
impl<R> Drop for Script<R> {
    fn drop(&mut self) {
        self.log.borrow_mut().push("dropped app".into());
    }
}

#[cfg(test)]
impl<R: FnMut(&str, &mut dyn HostContext)> Script<R> {
    /// Saves a callback and lets the script respond.
    fn record(&mut self, cx: &mut dyn HostContext, line: String) {
        self.log.borrow_mut().push(line.clone());
        (self.react)(&line, cx);
    }
}

#[cfg(test)]
impl<R: FnMut(&str, &mut dyn HostContext)> AppHandler for Script<R> {
    fn started(&mut self, cx: &mut dyn HostContext, _waker: Waker) {
        self.record(cx, "started".into());
    }

    fn woken(&mut self, cx: &mut dyn HostContext) {
        self.record(cx, "woken".into());
    }

    fn idle(&mut self, cx: &mut dyn HostContext) -> Option<Duration> {
        self.record(cx, "idle".into());
        Some(Duration::from_secs(2))
    }

    fn surface_changed(&mut self, cx: &mut dyn HostContext, surface: SurfaceId, info: SurfaceInfo) {
        let SurfaceInfo {
            size,
            scale,
            display,
            refresh_rate,
        } = info;
        let line = format!(
            "changed {} {}x{} @{scale} on {display:?} {refresh_rate:?}",
            surface.get(),
            size.width,
            size.height
        );
        self.record(cx, line);
    }

    fn surface_lost(&mut self, cx: &mut dyn HostContext, surface: SurfaceId, loss: SurfaceLoss) {
        self.record(cx, format!("lost {} {loss:?}", surface.get()));
    }

    fn event(&mut self, cx: &mut dyn HostContext, event: HostEvent) {
        let line = match event {
            HostEvent::Pointer { surface, pointer } => {
                format!("pointer {} {:?}", surface.get(), pointer.phase)
            }
            HostEvent::CloseRequested { surface } => format!("close {}", surface.get()),
            HostEvent::AccessibilityRequested { surface } => {
                format!("reader {}", surface.get())
            }
            other => format!("{other:?}").to_lowercase(),
        };
        self.record(cx, line);
    }

    fn frame(
        &mut self,
        cx: &mut dyn HostContext,
        surface: SurfaceId,
        _target: Target<'_>,
        time: Duration,
    ) {
        self.frame_time = Some(time);
        self.record(cx, format!("frame {}", surface.get()));
    }
}

/// The initial description for a test window.
pub(crate) fn desc(title: &str) -> WindowDesc {
    WindowDesc {
        title: title.into(),
        size: LogicalSize {
            width: Some(30.0),
            height: Some(20.0),
        },
        chrome: Chrome::System,
        resizable: Axes::BOTH,
    }
}

/// Opens a window through the host context.
pub(crate) fn open(cx: &mut dyn HostContext) -> SurfaceId {
    cx.windows()
        .expect("the driver has windows")
        .open(&desc("main"))
}

/// Counts of host events and wakes delivered to the app.
#[derive(Debug, Default)]
struct Counts {
    events: Cell<usize>,
    wakes: Cell<usize>,
}

/// An app that opens one window and counts events and wakes without logging them.
#[derive(Debug)]
pub(crate) struct Counter {
    counts: Rc<Counts>,
    deadline: Option<Duration>,
    close_at_idle: bool,
}

impl AppHandler for Counter {
    fn started(&mut self, cx: &mut dyn HostContext, _waker: Waker) {
        open(cx);
    }

    fn woken(&mut self, _cx: &mut dyn HostContext) {
        self.counts.wakes.set(self.counts.wakes.get() + 1);
    }

    fn idle(&mut self, cx: &mut dyn HostContext) -> Option<Duration> {
        if std::mem::take(&mut self.close_at_idle) {
            cx.windows()
                .expect("the driver has windows")
                .close(SurfaceId::new(1));
        }
        self.deadline
    }

    fn surface_changed(
        &mut self,
        _cx: &mut dyn HostContext,
        _surface: SurfaceId,
        _info: SurfaceInfo,
    ) {
    }

    fn surface_lost(&mut self, _cx: &mut dyn HostContext, _surface: SurfaceId, _loss: SurfaceLoss) {
    }

    fn event(&mut self, _cx: &mut dyn HostContext, _event: HostEvent) {
        self.counts.events.set(self.counts.events.get() + 1);
    }

    fn frame(
        &mut self,
        _cx: &mut dyn HostContext,
        _surface: SurfaceId,
        _target: Target<'_>,
        _time: Duration,
    ) {
    }
}

/// One open window whose app counts host events and wakes.
pub struct OneWindow {
    driver: Driver<Counter, FakeWindow>,
    event_loop: FakeLoop,
    counts: Rc<Counts>,
}

impl fmt::Debug for OneWindow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OneWindow")
            .field("events", &self.events())
            .finish_non_exhaustive()
    }
}

impl Default for OneWindow {
    fn default() -> Self {
        Self::new()
    }
}

impl OneWindow {
    /// Starts the driver with one open window.
    pub fn new() -> Self {
        Self::starting_at(Instant::now(), None)
    }

    /// Starts the driver's clock at `start`. Each idle turn returns `deadline`.
    pub fn starting_at(start: Instant, deadline: Option<Duration>) -> Self {
        Self::build(start, deadline, false)
    }

    /// Starts the driver's clock at `start`. The app closes its window on the first idle turn
    /// and returns no deadline on any turn.
    pub fn closing_at_idle(start: Instant) -> Self {
        Self::build(start, None, true)
    }

    /// Starts a driver with the given idle deadline and window behavior.
    fn build(start: Instant, deadline: Option<Duration>, close_at_idle: bool) -> Self {
        let event_loop = FakeLoop::default();
        let counts = Rc::new(Counts::default());
        let app = Counter {
            counts: Rc::clone(&counts),
            deadline,
            close_at_idle,
        };
        let mut driver = Driver::starting_at(app, Waker::new(|| {}), start);
        driver.resume(&event_loop);
        Self {
            driver,
            event_loop,
            counts,
        }
    }

    /// Asks the driver how long the loop should wait.
    pub fn wait(&mut self) -> ControlFlow {
        self.driver.wait(&self.event_loop)
    }

    /// Starts a turn for the given reason.
    pub fn begin_turn(&mut self, cause: StartCause) {
        self.driver.begin_turn(&self.event_loop, cause);
    }

    /// The number of wakes delivered to the app.
    pub fn wakes(&self) -> usize {
        self.counts.wakes.get()
    }

    /// Sends an event to the window.
    pub fn handle(&mut self, event: &WindowEvent) {
        self.driver.handle(&self.event_loop, 1, event);
    }

    /// The number of host events delivered to the app.
    pub fn events(&self) -> usize {
        self.counts.events.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use winit::dpi::PhysicalPosition;
    use winit::event::DeviceId;

    // A fake window identifies itself without exposing native handles.
    #[test]
    fn fake_window_has_no_native_handles() {
        let event_loop = FakeLoop::default();
        let window = event_loop
            .create_window(&desc("main"), &Waker::new(|| {}))
            .unwrap();
        assert_eq!(format!("{window:?}"), "FakeWindow { id: 1, .. }");
        assert!(matches!(
            window.handles().window_handle(),
            Err(HandleError::Unavailable)
        ));
        assert!(matches!(
            window.handles().display_handle(),
            Err(HandleError::Unavailable)
        ));
    }

    // A wake, a redraw and a lost surface leave the count of delivered events alone.
    #[test]
    fn one_window_counts_only_host_events() {
        let mut window = OneWindow::default();
        window.handle(&WindowEvent::CloseRequested);
        assert_eq!(window.events(), 1);
        window.driver.wake(&window.event_loop);
        window.handle(&WindowEvent::RedrawRequested);
        window.handle(&WindowEvent::Destroyed);
        assert_eq!(window.events(), 1);
        assert_eq!(format!("{window:?}"), "OneWindow { events: 1, .. }");
        assert_eq!(&*window.event_loop.log.borrow(), &["dropped 1"]);
    }

    // Only a reached deadline wakes the app, even when an event interrupts the same wait.
    #[test]
    fn one_window_wakes_at_its_deadline() {
        let start = Instant::now();
        let delay = Duration::from_millis(10);
        let deadline = start + delay;
        let mut window = OneWindow::starting_at(start, Some(delay));
        assert_eq!(window.wait(), ControlFlow::WaitUntil(deadline));
        window.begin_turn(StartCause::WaitCancelled {
            start,
            requested_resume: Some(deadline),
        });
        assert_eq!(window.wakes(), 0);
        window.begin_turn(StartCause::ResumeTimeReached {
            start,
            requested_resume: deadline,
        });
        assert_eq!(window.wakes(), 1);
    }

    // Closing the window at idle requests one more turn before the driver waits for an event.
    #[test]
    fn one_window_closing_at_idle_comes_back_at_once() {
        let start = Instant::now();
        let mut window = OneWindow::closing_at_idle(start);
        assert_eq!(window.wait(), ControlFlow::WaitUntil(start));
        assert_eq!(window.wait(), ControlFlow::Wait);
    }

    // Without a deadline the driver waits for an event.
    #[test]
    fn one_window_waits_for_events() {
        assert_eq!(OneWindow::new().wait(), ControlFlow::Wait);
    }

    // The first move enters the window, and each move adds one event.
    #[test]
    fn one_window_delivers_a_move() {
        let mut window = OneWindow::new();
        let moved = WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: PhysicalPosition::new(10.0, 20.0),
        };
        assert_eq!(window.events(), 0);
        window.handle(&moved);
        assert_eq!(window.events(), 2);
        window.handle(&moved);
        assert_eq!(window.events(), 3);
        assert_eq!(window.event_loop.windows.borrow().len(), 1);
    }
}

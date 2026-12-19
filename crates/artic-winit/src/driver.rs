//! What the host does with each of winit's callbacks, over an event loop and windows it can fake.

use crate::accessibility::{Access, Updates};
use crate::displays::Displays;
use crate::surfaces::Surfaces;
use crate::translate::{Translated, translate};
use crate::window::{Step, steps};
use accesskit::TreeUpdate;
use artic_platform::{
    Accessibility, AppHandler, Clock, HostContext, HostEvent, SurfaceInfo, SurfaceLoss, Waker,
    WindowDesc, Windows,
};
use artic_render::{PhysicalSize, RawHandles, SurfaceId, Target};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::dpi::PhysicalSize as WinitSize;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::ControlFlow;

/// The event loop, as the driver uses it.
pub(crate) trait Loop {
    type Window: Window;

    /// A new window for `desc`, or `None` if the platform refused it. Its accessibility handlers
    /// wake the loop with `waker` when a screen reader starts reading it.
    fn create_window(&self, desc: &WindowDesc, waker: &Waker) -> Option<Self::Window>;

    fn exit(&self);
}

/// A native window, as the driver uses it.
pub(crate) trait Window {
    type Id: PartialEq + Copy;
    type Monitor: Monitor;
    /// What the window hands accessibility updates through.
    type Adapter: Updates;

    fn id(&self) -> Self::Id;

    /// The window's native handles, which the renderer may keep alive.
    fn handles(&self) -> &Arc<dyn RawHandles>;

    fn inner_size(&self) -> WinitSize<u32>;

    fn scale_factor(&self) -> f64;

    fn current_monitor(&self) -> Option<Self::Monitor>;

    fn request_redraw(&self);

    /// Makes one change toward a new description.
    fn apply(&self, step: Step);

    /// The window's accessibility: whether a screen reader reads it, and its adapter.
    fn access(&self) -> &Access<Self::Adapter>;

    /// Passes an event to the window's accessibility adapter, before artic sees it.
    fn accessibility_event(&self, event: &WindowEvent);
}

/// A display, as the driver uses it, ordered by the platform's identity for it.
pub(crate) trait Monitor: Ord {
    fn refresh_rate_millihertz(&self) -> Option<u32>;
}

/// Translates winit's callbacks into calls on the `AppHandler`.
pub(crate) struct Driver<A, W: Window> {
    app: A,
    surfaces: Surfaces<W::Id, Rc<W>>,
    /// Each monitor's display id.
    displays: Displays<W::Monitor>,
    opened: Vec<SurfaceId>,
    /// The waker the handler gets when the loop first resumes, and `None` once it has.
    waker: Option<Waker>,
    /// A clone of it, which each window's accessibility handlers wake the loop with.
    accessibility_waker: Waker,
    /// The origin for converting absolute clock readings back to winit deadlines.
    start: Instant,
    /// The time source of every frame's `time` and of `HostContext::clock`.
    clock: Clock,
    suspended: bool,
    exiting: bool,
    reporting: bool,
}

impl<A: AppHandler, W: Window> Driver<A, W> {
    pub(crate) fn new(app: A, waker: Waker) -> Self {
        Self::starting_at(app, waker, Instant::now())
    }

    /// A driver whose clock counts from `start`.
    pub(crate) fn starting_at(app: A, waker: Waker, start: Instant) -> Self {
        Driver {
            app,
            surfaces: Surfaces::default(),
            displays: Displays::default(),
            opened: Vec::new(),
            accessibility_waker: waker.clone(),
            waker: Some(waker),
            start,
            clock: Clock::new(move || start.elapsed()),
            suspended: false,
            exiting: false,
            reporting: false,
        }
    }

    /// Calls the handler with a context, then reports the surfaces the call opened or lost. A call
    /// made while reporting leaves its surfaces to that report, so reporting never nests.
    /// Returns whether this call took any surfaces to report.
    fn call<L: Loop<Window = W>>(
        &mut self,
        event_loop: &L,
        call: impl FnOnce(&mut A, &mut dyn HostContext),
    ) -> bool {
        let Driver {
            app,
            surfaces,
            opened,
            clock,
            suspended,
            exiting,
            accessibility_waker,
            ..
        } = self;
        let mut cx = Context {
            clock,
            event_loop,
            surfaces,
            opened,
            suspended: *suspended,
            exiting,
            accessibility_waker,
        };
        call(app, &mut cx);
        if self.reporting {
            return false;
        }
        self.reporting = true;
        let reported = self.report(event_loop);
        self.reporting = false;
        reported
    }

    /// Reports newly opened surfaces and lost ones until a call opens or loses no more.
    /// Returns whether it took any opened or lost surfaces.
    fn report<L: Loop<Window = W>>(&mut self, event_loop: &L) -> bool {
        let mut reported = false;
        loop {
            let opened = std::mem::take(&mut self.opened);
            let lost = self.surfaces.take_lost();
            if opened.is_empty() && lost.is_empty() {
                return reported;
            }
            reported = true;
            for surface in opened {
                self.refresh(event_loop, surface, None);
            }
            for surface in lost {
                self.report_gone(event_loop, surface);
            }
        }
    }

    /// Reports `surface` gone for good, then lets go of its window.
    fn report_gone<L: Loop<Window = W>>(&mut self, event_loop: &L, surface: SurfaceId) {
        self.call(event_loop, |app, cx| {
            app.surface_lost(cx, surface, SurfaceLoss::Gone)
        });
        self.surfaces.reported(surface);
    }

    /// Reads `surface`'s facts from its window, with `size` and `scale` from an event when it has
    /// them, and reports them if they changed. The monitor is read each time, since a move between
    /// displays doesn't always send an event. Nothing is reported while suspended: resuming reports
    /// every surface.
    fn refresh<L: Loop<Window = W>>(
        &mut self,
        event_loop: &L,
        surface: SurfaceId,
        changed: Option<(PhysicalSize, Option<f32>)>,
    ) {
        if self.suspended {
            return;
        }
        let Some(window) = self.surfaces.window(surface).map(Rc::clone) else {
            return;
        };
        let inner = window.inner_size();
        let (size, scale) = changed.unwrap_or((
            PhysicalSize {
                width: inner.width,
                height: inner.height,
            },
            None,
        ));
        let monitor = window.current_monitor();
        let refresh_rate = monitor
            .as_ref()
            .and_then(W::Monitor::refresh_rate_millihertz)
            .map(|millihertz| millihertz as f32 / 1000.0);
        let info = SurfaceInfo {
            size,
            scale: scale.unwrap_or(window.scale_factor() as f32),
            display: self.displays.id(monitor),
            refresh_rate,
        };
        if self.surfaces.update(surface, info) {
            self.call(event_loop, |app, cx| app.surface_changed(cx, surface, info));
        }
    }

    /// The loop resumed: the first time, the handler starts; after a suspension, every surface is
    /// reported again.
    pub(crate) fn resume<L: Loop<Window = W>>(&mut self, event_loop: &L) {
        if let Some(waker) = self.waker.take() {
            self.call(event_loop, |app, cx| app.started(cx, waker));
            return;
        }
        self.suspended = false;
        self.surfaces.forget_facts();
        self.call(event_loop, |app, cx| app.event(cx, HostEvent::Resumed));
        let surfaces: Vec<SurfaceId> = self
            .surfaces
            .windows()
            .map(|(surface, _)| surface)
            .collect();
        for surface in surfaces {
            if self.exiting {
                return;
            }
            self.refresh(event_loop, surface, None);
        }
    }

    /// The loop suspended: every surface is lost until it resumes.
    pub(crate) fn suspend<L: Loop<Window = W>>(&mut self, event_loop: &L) {
        if self.suspended {
            return;
        }
        self.suspended = true;
        let surfaces: Vec<SurfaceId> = self
            .surfaces
            .windows()
            .map(|(surface, _)| surface)
            .collect();
        for surface in surfaces {
            if self.surfaces.window(surface).is_none() {
                continue;
            }
            self.call(event_loop, |app, cx| {
                app.surface_lost(cx, surface, SurfaceLoss::Suspended)
            });
        }
        self.call(event_loop, |app, cx| app.event(cx, HostEvent::Suspended));
    }

    /// An event for the window the library calls `key`.
    pub(crate) fn handle<L: Loop<Window = W>>(
        &mut self,
        event_loop: &L,
        key: W::Id,
        event: &WindowEvent,
    ) {
        let Some(surface) = self.surfaces.id(key) else {
            return;
        };
        let Some(window) = self.surfaces.window(surface).map(Rc::clone) else {
            return;
        };
        window.accessibility_event(event);
        match translate(event, || window.inner_size()) {
            Translated::Changed { size, scale } => {
                self.refresh(event_loop, surface, Some((size, scale)))
            }
            Translated::Moved => self.refresh(event_loop, surface, None),
            Translated::Close => {
                self.call(event_loop, |app, cx| {
                    app.event(cx, HostEvent::CloseRequested { surface })
                });
            }
            Translated::Destroyed => {
                self.surfaces.close(surface);
                self.report(event_loop);
            }
            Translated::Redraw if self.suspended => {}
            Translated::Redraw => {
                self.refresh(event_loop, surface, None);
                if self.surfaces.window(surface).is_none() {
                    return;
                }
                let time = self.clock.now();
                self.call(event_loop, |app, cx| {
                    app.frame(cx, surface, Target::Handles(window.handles()), time)
                });
            }
            Translated::Other => {
                let Some(input) = self.surfaces.input(surface) else {
                    return;
                };
                let events = input.translate(surface, event);
                for (index, event) in events.into_iter().flatten().enumerate() {
                    if index > 0 && self.surfaces.window(surface).is_none() {
                        break;
                    }
                    self.call(event_loop, |app, cx| app.event(cx, event));
                }
            }
        }
    }

    /// Gives the handler a turn before sleep, only while the app is running.
    /// If reporting opened or lost surfaces calls the handler again, its deadline may be stale,
    /// so the driver asks for another turn at once.
    fn idle<L: Loop<Window = W>>(&mut self, event_loop: &L) -> Option<Duration> {
        if self.waker.is_some() || self.exiting {
            return None;
        }
        let mut deadline = None;
        if self.call(event_loop, |app, cx| deadline = app.idle(cx)) {
            Some(Duration::ZERO)
        } else {
            deadline
        }
    }

    /// Chooses the next wait on the same time scale as the host clock.
    pub(crate) fn wait<L: Loop<Window = W>>(&mut self, event_loop: &L) -> ControlFlow {
        control_flow(self.start, self.idle(event_loop))
    }

    /// Wakes the app when the loop resumes because a timer expired.
    pub(crate) fn begin_turn<L: Loop<Window = W>>(&mut self, event_loop: &L, cause: StartCause) {
        if matches!(cause, StartCause::ResumeTimeReached { .. }) {
            self.wake(event_loop);
        }
    }

    /// Reports each window a screen reader started reading, then counts it active,
    /// so artic's first update after the report is the whole tree; then settles the handler.
    pub(crate) fn wake<L: Loop<Window = W>>(&mut self, event_loop: &L) {
        let requested: Vec<SurfaceId> = self
            .surfaces
            .windows()
            .filter(|(_, window)| window.access().activation().is_requested())
            .map(|(surface, _)| surface)
            .collect();
        for surface in requested {
            let still_requested = self
                .surfaces
                .window(surface)
                .is_some_and(|window| window.access().activation().is_requested());
            if !still_requested {
                continue;
            }
            self.call(event_loop, |app, cx| {
                app.event(cx, HostEvent::AccessibilityRequested { surface })
            });
            if let Some(window) = self.surfaces.window(surface) {
                window.access().activation().activate_if_requested();
            }
        }
        self.call(event_loop, |app, cx| app.woken(cx));
    }

    /// The loop is exiting: every window still open is lost. A window the handler opens meanwhile
    /// is never created.
    pub(crate) fn drain<L: Loop<Window = W>>(&mut self, event_loop: &L) {
        self.exiting = true;
        for surface in self.surfaces.drain() {
            self.report_gone(event_loop, surface);
        }
    }
}

/// A deadline outside the range of `Instant` leaves the loop waiting for events.
fn control_flow(start: Instant, deadline: Option<Duration>) -> ControlFlow {
    deadline
        .and_then(|time| start.checked_add(time))
        .map_or(ControlFlow::Wait, ControlFlow::WaitUntil)
}

/// What a handler call can ask of the host.
struct Context<'a, L: Loop> {
    clock: &'a Clock,
    event_loop: &'a L,
    surfaces: &'a mut Surfaces<<L::Window as Window>::Id, Rc<L::Window>>,
    opened: &'a mut Vec<SurfaceId>,
    suspended: bool,
    exiting: &'a mut bool,
    accessibility_waker: &'a Waker,
}

impl<L: Loop> HostContext for Context<'_, L> {
    fn request_frame(&mut self, surface: SurfaceId) {
        if self.suspended {
            return;
        }
        if let Some(window) = self.surfaces.window(surface) {
            window.request_redraw();
        }
    }

    fn exit(&mut self) {
        *self.exiting = true;
        self.event_loop.exit();
    }

    fn clock(&self) -> Clock {
        self.clock.clone()
    }

    fn windows(&mut self) -> Option<&mut dyn Windows> {
        Some(self)
    }

    fn accessibility(&mut self) -> Option<&mut dyn Accessibility> {
        Some(self)
    }
}

impl<L: Loop> Accessibility for Context<'_, L> {
    fn is_active(&self, surface: SurfaceId) -> bool {
        self.surfaces
            .window(surface)
            .is_some_and(|window| window.access().activation().is_active())
    }

    fn update(&mut self, surface: SurfaceId, update: TreeUpdate) {
        if let Some(window) = self.surfaces.window(surface) {
            window.access().hand_over(update);
        }
    }
}

impl<L: Loop> Windows for Context<'_, L> {
    fn open(&mut self, desc: &WindowDesc) -> SurfaceId {
        if *self.exiting {
            return self.surfaces.reserve();
        }
        match self
            .event_loop
            .create_window(desc, self.accessibility_waker)
        {
            Some(window) => {
                let surface = self.surfaces.insert(window.id(), Rc::new(window));
                self.surfaces.apply(surface, desc.clone());
                self.opened.push(surface);
                surface
            }
            None => {
                let surface = self.surfaces.reserve();
                self.surfaces.lose(surface);
                surface
            }
        }
    }

    fn update(&mut self, surface: SurfaceId, desc: &WindowDesc) {
        let before = self.surfaces.apply(surface, desc.clone());
        let Some(window) = self.surfaces.window(surface) else {
            return;
        };
        let current = window.inner_size().to_logical::<f64>(window.scale_factor());
        for step in steps(before.as_ref(), desc, current) {
            window.apply(step);
        }
    }

    fn close(&mut self, surface: SurfaceId) {
        self.surfaces.close(surface);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{FakeLoop, FakeWindow, Log, Script, State, desc, open, whole};
    use pretty_assertions::assert_eq;
    use std::cell::RefCell;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use winit::dpi::PhysicalPosition;

    /// An app that runs `react`, and its log.
    fn script<R>(react: R) -> (Script<R>, Log)
    where
        R: FnMut(&str, &mut dyn HostContext),
    {
        let log = Log::default();
        let app = Script {
            log: Rc::clone(&log),
            frame_time: None,
            react,
        };
        (app, log)
    }

    /// A driver whose app runs `react`, and its log.
    fn driver<R: FnMut(&str, &mut dyn HostContext)>(
        react: R,
    ) -> (Driver<Script<R>, FakeWindow>, Log) {
        let (app, log) = script(react);
        (Driver::new(app, Waker::new(|| {})), log)
    }

    /// A started driver, its loop and its log.
    struct Fixture<R> {
        driver: Driver<Script<R>, FakeWindow>,
        event_loop: FakeLoop,
        log: Log,
    }

    /// A started driver whose app opened `windows` windows, with an empty log; its app runs `react`
    /// on every later call.
    fn running(
        windows: usize,
        mut react: impl FnMut(&str, &mut dyn HostContext),
    ) -> Fixture<impl FnMut(&str, &mut dyn HostContext)> {
        let (mut driver, log) = driver(move |line, cx| {
            if line == "started" {
                for _ in 0..windows {
                    open(cx);
                }
            } else {
                react(line, cx);
            }
        });
        let event_loop = FakeLoop {
            log: Rc::clone(&log),
            ..FakeLoop::default()
        };
        driver.resume(&event_loop);
        log.borrow_mut().clear();
        Fixture {
            driver,
            event_loop,
            log,
        }
    }

    /// A started driver whose app opened `windows` windows and stops the reader of the window at
    /// `index` once, when `reader 1` is reported.
    fn stopping(windows: usize, index: usize) -> Fixture<impl FnMut(&str, &mut dyn HostContext)> {
        let window = Rc::new(RefCell::new(None::<Rc<State>>));
        let stop = Rc::clone(&window);
        let fixture = running(windows, move |line, _| {
            if line == "reader 1"
                && let Some(state) = stop.borrow_mut().take()
            {
                state.access.activation().deactivate();
            }
        });
        *window.borrow_mut() = Some(fixture.event_loop.window(index));
        fixture
    }

    fn take(log: &Log) -> Vec<String> {
        std::mem::take(&mut *log.borrow_mut())
    }

    fn changed(surface: u64, size: &str, display: u64) -> String {
        format!("changed {surface} {size} @1 on DisplayId({display}) Some(60.0)")
    }

    // The driver's clock reads the time since the start it was built with, and never goes back.
    #[test]
    fn the_driver_clock_counts_from_its_start() {
        let start = Instant::now()
            .checked_sub(Duration::from_secs(60))
            .expect("an instant one minute ago is representable");
        let (app, _) = script(|_, _| {});
        let driver = Driver::<_, FakeWindow>::starting_at(app, Waker::new(|| {}), start);
        let first = driver.clock.now();
        let second = driver.clock.now();
        assert!(first >= Duration::from_secs(60));
        assert!(first < Duration::from_secs(120));
        assert!(second >= first);
    }

    // The host's clock never reads earlier than a reading before it.
    #[test]
    fn clock_never_goes_back() {
        let (mut driver, _) = driver(|_, _| {});
        let mut readings = Vec::new();
        driver.call(&FakeLoop::default(), |_, cx| {
            let clock = cx.clock();
            readings.push(clock.now());
            readings.push(clock.now());
        });
        assert!(readings[0] <= readings[1]);
    }

    // A frame's time and each clock the context hands out read the driver's one clock.
    #[test]
    fn a_frame_time_and_every_clock_read_the_driver_clock() {
        let readings = Rc::new(RefCell::new(Vec::new()));
        let observed = Rc::clone(&readings);
        let mut fixture = running(1, move |line, cx| {
            if line == "frame 1" {
                let mut readings = observed.borrow_mut();
                readings.push(cx.clock().now());
                readings.push(cx.clock().now());
            }
        });
        fixture.driver.clock = Clock::new(|| Duration::from_secs(60));
        fixture
            .driver
            .handle(&fixture.event_loop, 1, &WindowEvent::RedrawRequested);
        let time = fixture
            .driver
            .app
            .frame_time
            .expect("the window drew a frame");
        assert_eq!(time, Duration::from_secs(60));
        assert_eq!(*readings.borrow(), [Duration::from_secs(60); 2]);
    }

    // The first resume starts the app, and its first window reports its facts after `started`
    // returns; a later resume reports them again.
    #[test]
    fn the_first_resume_starts() {
        let (mut driver, log) = driver(|line, cx| {
            if line == "started" {
                open(cx);
            }
        });
        let event_loop = FakeLoop::default();

        driver.resume(&event_loop);
        assert_eq!(take(&log), ["started".to_string(), changed(1, "30x20", 0)]);
        driver.resume(&event_loop);
        assert_eq!(take(&log), ["resumed".to_string(), changed(1, "30x20", 0)]);
    }

    // A redraw reports the facts that changed since the last report, then draws.
    #[test]
    fn a_redraw_reports_new_facts_then_draws() {
        let Fixture {
            mut driver,
            event_loop,
            log,
        } = running(1, |_, _| {});

        event_loop.window(0).size.set((40, 20));
        driver.handle(&event_loop, 1, &WindowEvent::RedrawRequested);
        assert_eq!(take(&log), [changed(1, "40x20", 0), "frame 1".into()]);
        driver.handle(&event_loop, 1, &WindowEvent::RedrawRequested);
        assert_eq!(take(&log), ["frame 1"]);
    }

    // A window the app closes when told of its new facts gets no frame.
    #[test]
    fn a_window_closed_while_refreshing_draws_no_frame() {
        let Fixture {
            mut driver,
            event_loop,
            log,
        } = running(1, |line, cx| {
            if line.starts_with("changed 1 40x20") {
                cx.windows()
                    .expect("the driver has windows")
                    .close(SurfaceId::new(1));
            }
        });

        event_loop.window(0).size.set((40, 20));
        driver.handle(&event_loop, 1, &WindowEvent::RedrawRequested);

        assert_eq!(
            take(&log),
            [
                changed(1, "40x20", 0),
                "lost 1 Gone".into(),
                "dropped 1".into()
            ]
        );
    }

    // A move reads the window's monitor, and reports only when it changed.
    #[test]
    fn a_moved_window_reads_its_monitor() {
        let Fixture {
            mut driver,
            event_loop,
            log,
        } = running(1, |_, _| {});
        let moved = WindowEvent::Moved(PhysicalPosition::new(1, 2));

        event_loop.window(0).monitor.set(Some(1));
        driver.handle(&event_loop, 1, &moved);
        assert_eq!(take(&log), [changed(1, "30x20", 1)]);
        driver.handle(&event_loop, 1, &moved);
        assert_eq!(take(&log), Vec::<String>::new());
    }

    // A window on no monitor has a display id of its own and no refresh rate, and reports its
    // window's scale.
    #[test]
    fn a_window_on_no_monitor_has_no_refresh_rate() {
        let Fixture {
            mut driver,
            event_loop,
            log,
        } = running(1, |_, _| {});

        event_loop.window(0).monitor.set(None);
        event_loop.window(0).scale.set(2.0);
        driver.handle(
            &event_loop,
            1,
            &WindowEvent::Moved(PhysicalPosition::new(1, 2)),
        );

        assert_eq!(take(&log), ["changed 1 30x20 @2 on DisplayId(1) None"]);
    }

    // A resize reports the size it carries, not the one the window last had.
    #[test]
    fn a_resize_carries_its_size() {
        let Fixture {
            mut driver,
            event_loop,
            log,
        } = running(1, |_, _| {});

        driver.handle(
            &event_loop,
            1,
            &WindowEvent::Resized(WinitSize::new(50, 10)),
        );

        assert_eq!(take(&log), [changed(1, "50x10", 0)]);
    }

    // Suspending loses every surface once, then reports, draws and schedules nothing.
    #[test]
    fn suspended_reports_and_draws_nothing() {
        let Fixture {
            mut driver,
            event_loop,
            log,
        } = running(2, |line, cx| {
            if line == "woken" {
                cx.request_frame(SurfaceId::new(1));
            }
        });

        driver.suspend(&event_loop);
        assert_eq!(
            take(&log),
            ["lost 1 Suspended", "lost 2 Suspended", "suspended"]
        );
        driver.suspend(&event_loop);
        driver.handle(&event_loop, 1, &WindowEvent::RedrawRequested);
        driver.handle(
            &event_loop,
            1,
            &WindowEvent::Resized(WinitSize::new(50, 10)),
        );
        driver.wake(&event_loop);
        assert_eq!(
            (take(&log), event_loop.window(0).redraws.get()),
            (vec!["woken".to_string()], 0)
        );
    }

    // A window closed while the others are lost to a suspension is lost for good, never also as
    // suspended.
    #[test]
    fn a_window_closed_while_suspending_is_gone() {
        let Fixture {
            mut driver,
            event_loop,
            log,
        } = running(2, |line, cx| {
            if line == "lost 1 Suspended" {
                cx.windows()
                    .expect("the driver has windows")
                    .close(SurfaceId::new(2));
            }
        });

        driver.suspend(&event_loop);

        assert_eq!(
            take(&log),
            ["lost 1 Suspended", "lost 2 Gone", "dropped 2", "suspended"]
        );
    }

    // Resuming stops reporting surfaces once the app asks to exit.
    #[test]
    fn resuming_stops_when_the_app_exits() {
        let Fixture {
            mut driver,
            event_loop,
            log,
        } = running(2, |line, cx| {
            if line == "resumed" {
                cx.exit();
            }
        });

        driver.resume(&event_loop);

        assert_eq!(
            (take(&log), event_loop.exited.get()),
            (vec!["resumed".to_string()], true)
        );
    }

    // A window the platform destroyed is lost, dropped once its loss is reported, and its events
    // are ignored after.
    #[test]
    fn a_destroyed_window_is_lost() {
        let Fixture {
            mut driver,
            event_loop,
            log,
        } = running(1, |_, _| {});

        driver.handle(&event_loop, 1, &WindowEvent::Destroyed);
        assert_eq!(take(&log), ["lost 1 Gone", "dropped 1"]);
        driver.handle(&event_loop, 1, &WindowEvent::RedrawRequested);
        assert_eq!(take(&log), Vec::<String>::new());
    }

    // A surface lost while another's loss is being reported is reported once, and each window is
    // dropped after its own report.
    #[test]
    fn a_destroyed_window_is_reported_once() {
        let Fixture {
            mut driver,
            event_loop,
            log,
        } = running(2, |line, cx| {
            if line == "lost 1 Gone" {
                cx.windows()
                    .expect("the driver has windows")
                    .close(SurfaceId::new(2));
            }
        });

        driver.handle(&event_loop, 1, &WindowEvent::Destroyed);

        assert_eq!(
            take(&log),
            ["lost 1 Gone", "lost 2 Gone", "dropped 2", "dropped 1"]
        );
    }

    // A handler that panics while a closed window's loss is reported can't leave the window to drop
    // before the app does.
    #[test]
    fn a_panic_in_a_reported_loss_drops_the_window_after_the_app() {
        let Fixture {
            mut driver,
            event_loop,
            log,
        } = running(1, |line, cx| match line {
            "close 1" => cx
                .windows()
                .expect("the driver has windows")
                .close(SurfaceId::new(1)),
            "lost 1 Gone" => panic!("the handler failed"),
            _ => {}
        });

        let result = catch_unwind(AssertUnwindSafe(|| {
            driver.handle(&event_loop, 1, &WindowEvent::CloseRequested);
        }));
        drop(driver);

        assert!(result.is_err());
        assert_eq!(
            take(&log),
            ["close 1", "lost 1 Gone", "dropped app", "dropped 1"]
        );
    }

    // The same holds while the loop exits: windows still waiting for their report drop after the
    // app.
    #[test]
    fn a_panic_while_exiting_drops_the_windows_after_the_app() {
        let Fixture {
            mut driver,
            event_loop,
            log,
        } = running(2, |line, _| {
            if line == "lost 1 Gone" {
                panic!("the handler failed");
            }
        });

        let result = catch_unwind(AssertUnwindSafe(|| driver.drain(&event_loop)));
        drop(driver);

        assert!(result.is_err());
        assert_eq!(
            take(&log),
            ["lost 1 Gone", "dropped app", "dropped 1", "dropped 2"]
        );
    }

    // A close request reaches the app, which decides whether to close.
    #[test]
    fn a_close_request_reaches_the_app() {
        let Fixture {
            mut driver,
            event_loop,
            log,
        } = running(1, |_, _| {});

        driver.handle(&event_loop, 1, &WindowEvent::CloseRequested);

        assert_eq!(take(&log), ["close 1"]);
    }

    // A window the platform refuses is reported lost after the call that opened it.
    #[test]
    fn a_refused_window_is_lost() {
        let (mut driver, log) = driver(|line, cx| {
            if line == "started" {
                open(cx);
            }
        });
        let event_loop = FakeLoop::default();
        event_loop.refuse.set(true);

        driver.resume(&event_loop);

        assert_eq!(take(&log), ["started", "lost 1 Gone"]);
    }

    // A window opened while losses are reported is reported after them, never in the middle.
    #[test]
    fn windows_opened_while_reporting_are_reported_after() {
        let Fixture {
            mut driver,
            event_loop,
            log,
        } = running(2, |line, cx| match line {
            "woken" => {
                let windows = cx.windows().expect("the driver has windows");
                windows.close(SurfaceId::new(1));
                windows.close(SurfaceId::new(2));
            }
            "lost 1 Gone" => _ = open(cx),
            _ => {}
        });

        driver.wake(&event_loop);

        assert_eq!(
            take(&log),
            [
                "woken".to_string(),
                "lost 1 Gone".into(),
                "dropped 1".into(),
                "lost 2 Gone".into(),
                "dropped 2".into(),
                changed(3, "30x20", 0)
            ]
        );
    }

    // Exiting loses every open window, and a window the app opens meanwhile is never created.
    #[test]
    fn exiting_loses_every_window() {
        let Fixture {
            mut driver,
            event_loop,
            log,
        } = running(2, |line, cx| {
            if line.starts_with("lost") {
                open(cx);
            }
        });

        driver.drain(&event_loop);

        assert_eq!(
            (take(&log), event_loop.windows.borrow().len()),
            (
                vec![
                    "lost 1 Gone".to_string(),
                    "dropped 1".into(),
                    "lost 2 Gone".into(),
                    "dropped 2".into()
                ],
                2
            )
        );
    }

    // An update makes only the changes that take the window to its new description.
    #[test]
    fn an_update_applies_only_what_changed() {
        let Fixture {
            mut driver,
            event_loop,
            log: _,
        } = running(1, |line, cx| {
            if line == "woken" {
                cx.windows()
                    .expect("the driver has windows")
                    .update(SurfaceId::new(1), &desc("notes"));
            }
        });

        driver.wake(&event_loop);

        assert_eq!(
            *event_loop.window(0).steps.borrow(),
            [Step::Title("notes".into())]
        );
    }

    // A wake reaches the app, and a frame it asks for schedules a redraw.
    #[test]
    fn a_wake_reaches_the_app() {
        let Fixture {
            mut driver,
            event_loop,
            log,
        } = running(1, |line, cx| {
            if line == "woken" {
                cx.request_frame(SurfaceId::new(1));
            }
        });

        driver.wake(&event_loop);

        assert_eq!(
            (take(&log), event_loop.window(0).redraws.get()),
            (vec!["woken".to_string()], 1)
        );
    }

    // Each window gets its own enter, and closing on enter cuts the pair short.
    #[test]
    fn input_reaches_the_app() {
        let Fixture {
            mut driver,
            event_loop,
            log,
        } = running(2, |line, cx| {
            if line == "pointer 2 Enter" {
                cx.windows()
                    .expect("the driver has windows")
                    .close(SurfaceId::new(2));
            }
        });
        let moved = WindowEvent::CursorMoved {
            device_id: winit::event::DeviceId::dummy(),
            position: PhysicalPosition::new(10.0, 20.0),
        };

        driver.handle(&event_loop, 1, &moved);
        assert_eq!(take(&log), ["pointer 1 Enter", "pointer 1 Move"]);
        driver.handle(&event_loop, 2, &moved);
        assert_eq!(take(&log), ["pointer 2 Enter", "lost 2 Gone", "dropped 2"]);
        driver.handle(&event_loop, 1, &moved);
        assert_eq!(take(&log), ["pointer 1 Move"]);
    }

    // Events for a window the driver doesn't know are ignored.
    #[test]
    fn events_for_unknown_windows_are_ignored() {
        let Fixture {
            mut driver,
            event_loop,
            log,
        } = running(1, |_, _| {});

        driver.handle(&event_loop, 7, &WindowEvent::RedrawRequested);

        assert_eq!(take(&log), Vec::<String>::new());
    }

    // A screen reader that starts on a window is reported once the loop wakes, while the window
    // doesn't count as read yet, and the window counts as read after, by `woken`, which comes last.
    #[test]
    fn a_started_reader_is_reported_then_counted() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let during = Rc::clone(&seen);
        let Fixture {
            mut driver,
            event_loop,
            log,
        } = running(2, move |line, cx| {
            if line == "reader 2" || line == "woken" {
                let reading = cx
                    .accessibility()
                    .expect("the driver reads windows")
                    .is_active(SurfaceId::new(2));
                during.borrow_mut().push(reading);
            }
        });

        event_loop.window(1).access.activation().request();
        driver.wake(&event_loop);

        assert_eq!(take(&log), ["reader 2", "woken"]);
        assert_eq!(*seen.borrow(), [false, true]);
        let active = [0, 1].map(|index| event_loop.window(index).access.activation().is_active());
        assert_eq!(active, [false, true]);
    }

    // A reader that stops while its start is being reported leaves the window unread, and a later
    // start is reported again.
    #[test]
    fn a_reader_stopped_during_the_report_is_reported_again() {
        let Fixture {
            mut driver,
            event_loop,
            log,
        } = stopping(1, 0);

        event_loop.window(0).access.activation().request();
        driver.wake(&event_loop);
        let stopped = event_loop.window(0).access.activation().is_active();
        event_loop.window(0).access.activation().request();
        driver.wake(&event_loop);

        assert_eq!(stopped, false);
        assert_eq!(take(&log), ["reader 1", "woken", "reader 1", "woken"]);
        assert!(event_loop.window(0).access.activation().is_active());
    }

    // A window the app closes while another window's reader is reported is not reported after its
    // loss.
    #[test]
    fn a_window_closed_during_the_report_is_not_reported() {
        let Fixture {
            mut driver,
            event_loop,
            log,
        } = running(2, |line, cx| {
            if line == "reader 1" {
                cx.windows()
                    .expect("the driver has windows")
                    .close(SurfaceId::new(2));
            }
        });

        event_loop.window(0).access.activation().request();
        event_loop.window(1).access.activation().request();
        driver.wake(&event_loop);

        assert_eq!(
            take(&log),
            ["reader 1", "lost 2 Gone", "dropped 2", "woken"]
        );
    }

    // A window whose reader stops while another window's reader is reported isn't reported.
    #[test]
    fn a_reader_stopped_before_its_report_is_not_reported() {
        let Fixture {
            mut driver,
            event_loop,
            log,
        } = stopping(2, 1);

        event_loop.window(0).access.activation().request();
        event_loop.window(1).access.activation().request();
        driver.wake(&event_loop);

        assert_eq!(take(&log), ["reader 1", "woken"]);
    }

    // Every event of a known window reaches its accessibility adapter first, also while suspended.
    #[test]
    fn events_reach_the_adapter() {
        let Fixture {
            mut driver,
            event_loop,
            ..
        } = running(1, |_, _| {});

        driver.handle(
            &event_loop,
            1,
            &WindowEvent::Moved(PhysicalPosition::new(1, 2)),
        );
        driver.suspend(&event_loop);
        driver.handle(&event_loop, 1, &WindowEvent::RedrawRequested);
        driver.handle(&event_loop, 7, &WindowEvent::RedrawRequested);

        assert_eq!(event_loop.window(0).events.get(), 2);
    }

    // An update goes to its window's adapter; one for a surface with no window goes nowhere.
    #[test]
    fn updates_reach_their_window() {
        let Fixture {
            mut driver,
            event_loop,
            ..
        } = running(1, |line, cx| {
            if line == "woken" {
                let accessibility = cx.accessibility().expect("the driver reads windows");
                accessibility.update(SurfaceId::new(1), whole());
                accessibility.update(SurfaceId::new(9), whole());
            }
        });

        driver.wake(&event_loop);

        assert_eq!(
            event_loop.window(0).access.adapter.borrow().applied,
            [whole()]
        );
    }

    // A deadline is absolute on the clock whose origin was passed to the driver.
    #[test]
    fn a_deadline_waits_until_it() {
        let start = Instant::now() - Duration::from_secs(10);
        let delay = Duration::from_secs(20);
        assert_eq!(
            control_flow(start, Some(delay)),
            ControlFlow::WaitUntil(start + delay)
        );
    }

    // A past deadline stays in the past even when the loop has been running for a minute.
    #[test]
    fn wait_uses_the_driver_start() {
        let start = Instant::now() - Duration::from_secs(60);
        let (app, _) = script(|_, _| {});
        let mut driver = Driver::<_, FakeWindow>::starting_at(app, Waker::new(|| {}), start);
        let event_loop = FakeLoop::default();
        driver.resume(&event_loop);
        assert_eq!(
            driver.wait(&event_loop),
            ControlFlow::WaitUntil(start + Duration::from_secs(2))
        );
    }

    // With no work due the loop waits for an event.
    #[test]
    fn no_deadline_waits() {
        assert_eq!(control_flow(Instant::now(), None), ControlFlow::Wait);
    }

    // A deadline beyond the range of Instant cannot be scheduled.
    #[test]
    fn an_overflowing_deadline_waits() {
        assert_eq!(
            control_flow(Instant::now(), Some(Duration::MAX)),
            ControlFlow::Wait
        );
    }

    // A window closed at idle is reported, and only the next turn can use the handler's deadline.
    #[test]
    fn idle_after_a_reported_loss_comes_back_at_once() {
        let mut fixture = running(1, |line, cx| {
            if line == "idle" {
                cx.windows()
                    .expect("the driver has windows")
                    .close(SurfaceId::new(1));
            }
        });
        let deadline = fixture.driver.idle(&fixture.event_loop);
        assert_eq!(take(&fixture.log), ["idle", "lost 1 Gone", "dropped 1"]);
        assert_eq!(deadline, Some(Duration::ZERO));
        assert_eq!(
            fixture.driver.idle(&fixture.event_loop),
            Some(Duration::from_secs(2))
        );
    }

    // A window opened by the idle call is reported, and the loop comes back at once.
    #[test]
    fn idle_after_a_reported_window_comes_back_at_once() {
        let mut fixture = running(0, |line, cx| {
            if line == "idle" {
                open(cx);
            }
        });
        let deadline = fixture.driver.idle(&fixture.event_loop);
        assert_eq!(deadline, Some(Duration::ZERO));
        let log = take(&fixture.log);
        assert_eq!(log[0], "idle");
        assert!(log.iter().any(|line| line.starts_with("changed 1 ")));
    }

    // No job may run before the host calls started.
    #[test]
    fn idle_before_the_start_asks_nothing() {
        let (mut driver, log) = driver(|_, _| {});
        assert_eq!(driver.idle(&FakeLoop::default()), None);
        assert!(take(&log).is_empty());
    }

    // Draining windows ends the interval in which the handler may run background work.
    #[test]
    fn idle_while_exiting_asks_nothing() {
        let mut fixture = running(0, |_, _| {});
        fixture.driver.drain(&fixture.event_loop);
        assert_eq!(fixture.driver.idle(&fixture.event_loop), None);
        assert!(take(&fixture.log).is_empty());
    }
}

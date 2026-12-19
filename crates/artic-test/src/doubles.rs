//! A renderer and a host context that do nothing, for tests and benches that run an app without
//! drawing or asking its host for anything, and a host with no windows whose loop wakes the app
//! only when its waker runs.

use artic_platform::{AppHandler, Clock, Host, HostContext, Waker};
use artic_render::{RenderError, Renderer, Scene, SurfaceId, SurfaceView, TargetKind};
use std::convert::Infallible;
use std::fmt;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

/// A renderer that draws nothing, on pixel buffers.
#[derive(Debug)]
pub struct Blank;

impl Renderer for Blank {
    fn accepts(&self, kind: TargetKind) -> bool {
        kind == TargetKind::Pixels
    }

    fn render(&mut self, _scene: &Scene, _surface: SurfaceView<'_>) -> Result<(), RenderError> {
        Ok(())
    }

    fn surface_lost(&mut self, _surface: SurfaceId) {}
}

/// A host context with no capabilities, whose clock stands at zero, which nothing is asked of.
#[derive(Debug)]
pub struct Idle;

impl HostContext for Idle {
    fn request_frame(&mut self, _surface: SurfaceId) {}

    fn exit(&mut self) {}

    fn clock(&self) -> Clock {
        artic_core::testing::frozen()
    }
}

/// A host with no windows that starts the app with a waker of its own, then hands `script` the
/// loop, which calls the app's `woken` each time that waker runs, as a real host's loop does: a
/// test that waits through [`WakeLoop::run_until`] passes only when the app's wakes arrive.
pub struct WakeDriven {
    script: Box<dyn FnOnce(&mut WakeLoop<'_>)>,
}

impl WakeDriven {
    /// The host that runs `script` once the app has started.
    pub fn new(script: impl FnOnce(&mut WakeLoop<'_>) + 'static) -> WakeDriven {
        WakeDriven {
            script: Box::new(script),
        }
    }
}

impl fmt::Debug for WakeDriven {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("WakeDriven").finish_non_exhaustive()
    }
}

impl Host for WakeDriven {
    type Error = Infallible;

    fn targets(&self) -> TargetKind {
        TargetKind::Pixels
    }

    fn run(self, mut app: impl AppHandler + 'static) -> Result<(), Infallible> {
        let (wake, woken) = mpsc::channel();
        app.started(
            &mut Idle,
            Waker::new(move || {
                let _ = wake.send(());
            }),
        );
        (self.script)(&mut WakeLoop {
            app: &mut app,
            woken,
        });
        Ok(())
    }
}

/// The loop a [`WakeDriven`] host's script drives: the app, and the wakes its waker sent.
pub struct WakeLoop<'a> {
    app: &'a mut dyn AppHandler,
    woken: Receiver<()>,
}

impl WakeLoop<'_> {
    /// Calls the app's `woken` for each wake its waker sent, until `done` holds or `limit` has
    /// passed.
    pub fn run_until(&mut self, limit: Duration, done: impl Fn() -> bool) {
        let deadline = Instant::now() + limit;
        while !done() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            if self.woken.recv_timeout(left).is_ok() {
                self.app.woken(&mut Idle);
            }
        }
    }
}

impl fmt::Debug for WakeLoop<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("WakeLoop").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use artic_core::dispatcher::Dispatcher;
    use artic_core::testing::wake_turn;
    use artic_core::tree::UiTree;
    use artic_element::Application;
    use artic_platform::Runner;
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;

    /// Runs, on `host`, a runner whose root is an application with no surface, counting in
    /// `settles` each time the runner settles, through its after-drain hook.
    fn run_runner(host: WakeDriven, settles: &Rc<Cell<u32>>) {
        let mut tree = UiTree::new();
        let application = Application::new().build(&mut tree).id();
        let mut runner = Runner::new(tree, Blank, Box::new(crate::text::engine()), application);
        let counted = Rc::clone(settles);
        runner
            .hooks()
            .after_drain(move |_| counted.set(counted.get() + 1));
        host.run(runner).expect("the run ends");
    }

    // A runner on the wake-driven host settles once for the one wake a task posted from another
    // thread 50 ms later sends, which runs the task, and not before it; `run_until` returns once
    // `done` holds, and the host and its loop print their names alone.
    #[test]
    fn run_until_returns_once_a_wake_makes_done_hold() {
        let _turn = wake_turn();
        let ran = Arc::new(AtomicBool::new(false));
        let done = Arc::clone(&ran);
        let settles = Rc::new(Cell::new(0));
        let counted = Rc::clone(&settles);
        let started = Instant::now();
        let host = WakeDriven::new(move |main| {
            assert_eq!(format!("{main:?}"), "WakeLoop { .. }");
            let before = counted.get();
            let posted = Arc::clone(&done);
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(50));
                Dispatcher::post(move || posted.store(true, Ordering::SeqCst));
            });
            main.run_until(Duration::from_secs(5), || done.load(Ordering::SeqCst));
            assert_eq!(counted.get(), before + 1, "one settle for the one wake");
        });
        assert_eq!(format!("{host:?}"), "WakeDriven { .. }");

        run_runner(host, &settles);

        assert!(ran.load(Ordering::SeqCst));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    // With no wake, `run_until` settles the runner not once and returns once its limit has passed.
    #[test]
    fn run_until_times_out_with_no_wake() {
        let _turn = wake_turn();
        let settles = Rc::new(Cell::new(0));
        let counted = Rc::clone(&settles);
        let limit = Duration::from_millis(50);
        let started = Instant::now();

        run_runner(
            WakeDriven::new(move |main| {
                let before = counted.get();
                main.run_until(limit, || false);
                assert_eq!(counted.get(), before, "no settle without a wake");
            }),
            &settles,
        );

        assert!(started.elapsed() >= limit);
    }

    // The idle host reports zero every time the app reads its clock.
    #[test]
    fn the_idle_clock_stays_at_zero() {
        let readings = [Idle.clock().now(), Idle.clock().now()];
        assert_eq!(readings, [Duration::ZERO; 2]);
    }

    // The blank renderer draws on pixel buffers only.
    #[test]
    fn blank_accepts_only_pixels() {
        assert!(Blank.accepts(TargetKind::Pixels));
        assert!(!Blank.accepts(TargetKind::Handles) && !Blank.accepts(TargetKind::Custom));
    }
}

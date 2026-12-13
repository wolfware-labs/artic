//! A renderer and a host context that do nothing, for tests and benches that run an app without
//! drawing or asking its host for anything, and a host with no windows whose loop wakes the app
//! only when its waker runs.

use artic_platform::{AppHandler, Host, HostContext, Waker};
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

/// A host context with no capabilities, which nothing is asked of.
#[derive(Debug)]
pub struct Idle;

impl HostContext for Idle {
    fn request_frame(&mut self, _surface: SurfaceId) {}

    fn exit(&mut self) {}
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
    use artic_platform::{HostEvent, SurfaceInfo, SurfaceLoss};
    use artic_render::Target;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::thread;

    /// An app that keeps the waker it's started with in `waker` and counts its wakes in `woken`.
    struct Counting {
        waker: Rc<RefCell<Option<Waker>>>,
        woken: Rc<Cell<u32>>,
    }

    impl AppHandler for Counting {
        fn started(&mut self, _cx: &mut dyn HostContext, waker: Waker) {
            *self.waker.borrow_mut() = Some(waker);
        }

        fn woken(&mut self, _cx: &mut dyn HostContext) {
            self.woken.set(self.woken.get() + 1);
        }

        fn surface_changed(&mut self, _cx: &mut dyn HostContext, _: SurfaceId, _: SurfaceInfo) {}

        fn surface_lost(&mut self, _cx: &mut dyn HostContext, _: SurfaceId, _: SurfaceLoss) {}

        fn event(&mut self, _cx: &mut dyn HostContext, _event: HostEvent) {}

        fn frame(&mut self, _cx: &mut dyn HostContext, _: SurfaceId, _: Target<'_>, _: Duration) {}
    }

    /// Runs a counting app on a wake-driven host whose script gets the loop, the app's waker and
    /// its count of wakes, and returns how many times the app was woken.
    fn run_counting(script: impl FnOnce(&mut WakeLoop<'_>, Waker, &Cell<u32>) + 'static) -> u32 {
        let waker = Rc::new(RefCell::new(None));
        let woken = Rc::new(Cell::new(0));
        let app = Counting {
            waker: Rc::clone(&waker),
            woken: Rc::clone(&woken),
        };
        let counted = Rc::clone(&woken);
        let host = WakeDriven::new(move |main| {
            let started = waker.borrow_mut().take().expect("the app started");
            script(main, started, &counted);
        });
        host.run(app).expect("the run ends");
        woken.get()
    }

    // `run_until` calls the app's `woken` when a wake arrives from another thread, and returns
    // once `done` holds.
    #[test]
    fn run_until_returns_once_a_wake_makes_done_hold() {
        let started = Instant::now();

        let woken = run_counting(|main, waker, woken| {
            thread::spawn(move || waker.wake());
            main.run_until(Duration::from_secs(5), || woken.get() == 1);
        });

        assert_eq!(woken, 1);
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    // With no wake, `run_until` calls no `woken` and returns once its limit has passed.
    #[test]
    fn run_until_times_out_with_no_wake() {
        let limit = Duration::from_millis(50);
        let started = Instant::now();

        let woken = run_counting(move |main, _waker, _woken| main.run_until(limit, || false));

        assert_eq!(woken, 0);
        assert!(started.elapsed() >= limit);
    }

    // The blank renderer draws on pixel buffers only.
    #[test]
    fn blank_accepts_only_pixels() {
        assert!(Blank.accepts(TargetKind::Pixels));
        assert!(!Blank.accepts(TargetKind::Handles) && !Blank.accepts(TargetKind::Custom));
    }
}

// A worker post and then a timer wake the real desktop loop without a window or a frame.

use artic_core::dispatcher::{Dispatcher, WakeHook};
use artic_platform::{
    AppHandler, Host as _, HostContext, HostEvent, SurfaceInfo, SurfaceLoss, Waker,
};
use artic_render::{SurfaceId, Target};
use artic_test::require;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

const DELAY: Duration = Duration::from_millis(50);

#[derive(Default)]
struct Steps {
    hook: Option<WakeHook>,
    posted: Arc<AtomicBool>,
    done: Rc<Cell<bool>>,
}

impl AppHandler for Steps {
    fn started(&mut self, cx: &mut dyn HostContext, waker: Waker) {
        self.hook = Some(Dispatcher::set_wake(move || waker.wake()).unwrap());
        Dispatcher::set_clock(cx.clock());
        let posted = Arc::clone(&self.posted);
        let owner = thread::current().id();
        thread::spawn(move || {
            thread::sleep(DELAY);
            Dispatcher::post(move || {
                assert_eq!(thread::current().id(), owner);
                posted.store(true, Ordering::Release);
            });
        });
    }

    fn woken(&mut self, cx: &mut dyn HostContext) {
        Dispatcher::run_pending();
        if self.posted.swap(false, Ordering::Acquire) {
            eprintln!("dispatcher_post_wakes_loop passed");
            let done = Rc::clone(&self.done);
            let clock = cx.clock();
            let start = clock.now();
            Dispatcher::spawn(async move {
                Dispatcher::timer(DELAY).await;
                assert!(clock.now() >= start + DELAY);
                done.set(true);
            })
            .detach();
            Dispatcher::run_pending();
        }
        if self.done.get() {
            eprintln!("timer_wakes_loop passed");
            cx.exit();
        }
    }

    fn idle(&mut self, _: &mut dyn HostContext) -> Option<Duration> {
        Dispatcher::next_deadline()
    }

    fn surface_changed(&mut self, _: &mut dyn HostContext, _: SurfaceId, _: SurfaceInfo) {}

    fn surface_lost(&mut self, _: &mut dyn HostContext, _: SurfaceId, _: SurfaceLoss) {}

    fn event(&mut self, _: &mut dyn HostContext, _: HostEvent) {}

    fn frame(&mut self, _: &mut dyn HostContext, _: SurfaceId, _: Target<'_>, _: Duration) {}
}

// A worker post and a timer each wake the loop. Winit needs the main thread and allows only
// one event loop per process.
fn main() {
    let host = match artic_winit::Host::new() {
        Ok(host) => host,
        Err(error) => {
            require::no_display(error);
            return;
        }
    };
    thread::spawn(|| {
        thread::sleep(Duration::from_secs(60));
        eprintln!("the dispatcher test timed out waiting for the loop to wake");
        std::process::exit(1);
    });
    let steps = Steps::default();
    let done = Rc::clone(&steps.done);
    host.run(steps).expect("the loop runs");
    assert!(done.get(), "the loop ended before both wakes");
}

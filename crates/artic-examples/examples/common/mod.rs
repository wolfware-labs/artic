use artic_core::dispatcher::{Dispatcher, Priority};
use artic_core::testing::wake_turn;
use artic_core::tree::UiTree;
use artic_element::Application;
use artic_platform::{AppHandler, Runner, Waker};
use artic_test::doubles::{Blank, Idle};
use std::time::Duration;

/// Checks that a wrapped runner asks for another turn until it finishes its background work.
pub fn check_idle<A: AppHandler>(wrap: impl FnOnce(Runner<Blank>) -> A) {
    let _turn = wake_turn();
    let mut tree = UiTree::new();
    let application = tree.alloc(Box::new(Application::default()));
    let runner = Runner::new(
        tree,
        Blank,
        Box::new(artic_test::text::engine()),
        application,
    );
    let mut app = wrap(runner);
    app.started(&mut Idle, Waker::new(|| {}));
    Dispatcher::post_local_with(Priority::Background, || {});
    Dispatcher::post_local_with(Priority::Background, || {});

    assert_eq!(app.idle(&mut Idle), Some(Duration::ZERO));
    assert_eq!(app.idle(&mut Idle), None);
}

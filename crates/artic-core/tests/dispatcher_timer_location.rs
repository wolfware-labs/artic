// This test runs in its own binary because the panic hook applies to the entire process.

use artic_core::dispatcher::Dispatcher;
use std::panic::{self, catch_unwind};
use std::sync::{Arc, Mutex};
use std::time::Duration;

// A timer created without a clock reports the file that requested it.
#[test]
fn timer_without_a_clock_panics_at_the_caller() {
    let files = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&files);
    panic::set_hook(Box::new(move |info| {
        recorded
            .lock()
            .unwrap()
            .push(info.location().map(|location| location.file().to_owned()));
    }));

    let result = catch_unwind(|| Dispatcher::timer(Duration::from_millis(50)));

    let _ = panic::take_hook();
    assert!(result.is_err());
    assert_eq!(*files.lock().unwrap(), [Some(file!().to_owned())]);
}

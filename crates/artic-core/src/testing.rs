//! Helpers for tests that must run alone in a process of their own, or take turns with the other
//! tests in theirs, and for tests of the dispatcher's wake hook and input adapters.

use crate::dispatcher::{Dispatcher, WakeHook};
use crate::input::{Code, NamedKey};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The named logical keys an input adapter can report.
pub const NAMED_KEYS: &[NamedKey] = NamedKey::ALL;

/// The physical key codes an input adapter can report.
pub const CODES: &[Code] = Code::ALL;

/// Makes the calling test the only one in its process that installs the dispatcher's wake hook,
/// with [`set_wake`](crate::dispatcher::Dispatcher::set_wake) or by starting a runner, until the
/// guard drops. The process has one hook at a time, so tests that install one take turns; a test
/// takes its turn before anything that holds the hook, which then drops before the turn ends.
pub fn wake_turn() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Installs a wake hook that counts its calls in `wakes`, for a test that holds its [`wake_turn`].
///
/// # Panics
///
/// When another hook is installed.
pub fn counting_wake_hook(wakes: &Arc<AtomicUsize>) -> WakeHook {
    let hook_wakes = Arc::clone(wakes);
    Dispatcher::set_wake(move || {
        hook_wakes.fetch_add(1, Ordering::Relaxed);
    })
    .expect("no other wake hook is installed")
}

/// The current test binary, set to run `test` alone as a child, with the variable `child` set so
/// the test knows it is the child. Callers add their own arguments and variables before running it.
pub fn rerun(test: &str, child: &str) -> Command {
    let mut command = Command::new(std::env::current_exe().expect("the test binary"));
    command
        .args([test, "--exact", "--nocapture", "--test-threads=1"])
        .env(child, "1");
    command
}

/// Runs a child that [`rerun`] built and returns what it printed to stdout.
///
/// # Panics
///
/// When the child fails, or when it ran no test, as with a misspelt test name.
pub fn run_child(command: &mut Command) -> String {
    let output = command.output().expect("the test binary runs");
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "the child failed: {stdout}\n{stderr}"
    );
    assert!(
        stdout.contains("1 passed"),
        "the child ran no test: {stdout}"
    );
    stdout
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Set in the children these tests run.
    const CHILD: &str = "ARTIC_RERUN_CHILD";

    // `rerun` runs the named test again as a child with the marker set, and `run_child` returns
    // what the child printed.
    #[test]
    fn rerun_runs_the_test_as_a_child() {
        if std::env::var_os(CHILD).is_some() {
            println!("printed by the child");
            return;
        }
        let stdout = run_child(&mut rerun(
            "testing::tests::rerun_runs_the_test_as_a_child",
            CHILD,
        ));
        assert!(stdout.contains("printed by the child"), "{stdout}");
    }

    // A misspelt test name runs no test in the child, and `run_child` panics rather than pass.
    #[test]
    #[should_panic(expected = "the child ran no test")]
    fn run_child_refuses_a_child_that_ran_no_test() {
        run_child(&mut rerun("testing::tests::no_such_test", CHILD));
    }

    // A child that fails makes `run_child` panic.
    #[test]
    #[should_panic(expected = "the child failed")]
    fn run_child_refuses_a_failing_child() {
        if std::env::var_os(CHILD).is_some() {
            std::process::exit(1);
        }
        run_child(&mut rerun(
            "testing::tests::run_child_refuses_a_failing_child",
            CHILD,
        ));
    }
}

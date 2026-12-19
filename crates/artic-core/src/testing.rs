//! Helpers for tests that must run alone in a process of their own, or take turns with the other
//! tests in theirs, and for tests of the dispatcher's wake hook and text editing.

use crate::dispatcher::{Dispatcher, WakeHook};
use crate::text::{Affinity, Caret, Vertical, VisualLines};
use std::ops::Range;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use unicode_segmentation::UnicodeSegmentation;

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

/// A test layout that wraps after a fixed number of graphemes.
#[derive(Clone, Copy, Debug)]
pub struct FixedWidth {
    /// Graphemes per line. Zero behaves like one.
    pub columns: usize,
}

impl FixedWidth {
    /// Lays out the text at one unit per grapheme and keeps the resulting caret positions.
    #[must_use]
    pub fn layout(self, text: &str) -> impl VisualLines + use<> {
        let mut rows = Vec::new();
        let mut row = vec![0];
        for (at, grapheme) in text.grapheme_indices(true) {
            let next = at + grapheme.len();
            if grapheme.ends_with('\n') {
                rows.push(row);
                row = vec![next];
            } else {
                if row.len() > self.columns.max(1) {
                    rows.push(row);
                    row = vec![at];
                }
                row.push(next);
            }
        }
        rows.push(row);
        FixedLines(rows)
    }
}

/// Each row holds the byte offset of every possible caret, including both ends.
struct FixedLines(Vec<Vec<usize>>);

impl FixedLines {
    /// Finds the row whose first caret is at or before this one, respecting soft wraps.
    fn row(&self, caret: Caret) -> usize {
        let i = self.0.partition_point(|row| row[0] <= caret.offset) - 1;
        if caret.affinity == Affinity::Upstream
            && i > 0
            && self.0[i - 1].last() == Some(&caret.offset)
        {
            i - 1
        } else {
            i
        }
    }
}

impl VisualLines for FixedLines {
    fn line(&self, caret: Caret) -> Range<usize> {
        let row = &self.0[self.row(caret)];
        row[0]..row[row.len() - 1]
    }

    fn x(&self, caret: Caret) -> f32 {
        self.0[self.row(caret)].partition_point(|&at| at < caret.offset) as f32
    }

    fn caret_at(&self, from: Caret, step: Vertical, x: f32) -> Option<Caret> {
        let i = self.row(from);
        let next = match step {
            Vertical::Up => i.checked_sub(1)?,
            Vertical::Down => i + 1,
        };
        let row = self.0.get(next)?;
        let col = (x.round() as usize).min(row.len() - 1);
        let affinity = if col > 0 && col == row.len() - 1 {
            Affinity::Upstream
        } else {
            Affinity::Downstream
        };
        Some(Caret {
            offset: row[col],
            affinity,
        })
    }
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

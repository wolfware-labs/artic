//! Helpers for tests that must run alone in a process of their own, or take turns with the other
//! tests in theirs, and for tests of the dispatcher's wake hook, input adapters, clocks and text
//! editing.

use crate::dispatcher::{Dispatcher, WakeHook};
use crate::input::{Code, NamedKey};
use crate::text::{Affinity, Caret, Vertical, VisualLines};
use crate::time::Clock;
use std::collections::VecDeque;
use std::ops::Range;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use unicode_segmentation::UnicodeSegmentation;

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

/// A clock that always reads zero, for a host in a test that has no time of its own.
#[must_use]
pub fn frozen() -> Clock {
    Clock::new(|| Duration::ZERO)
}

/// A clock that starts at zero and advances only when a test asks it to.
#[derive(Debug, Default)]
pub struct ManualClock(Arc<Mutex<Duration>>);

impl ManualClock {
    /// Returns a clock that shares this test's time.
    #[must_use]
    pub fn clock(&self) -> Clock {
        let time = Arc::clone(&self.0);
        Clock::new(move || *time.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Moves time forward by `elapsed`, stopping at [`Duration::MAX`].
    pub fn advance(&self, elapsed: Duration) {
        let mut time = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        *time = time.saturating_add(elapsed);
    }
}

/// Returns a clock that reads `millis` in order, in milliseconds.
///
/// It pins how many times the code reads the clock. Tests that advance time by hand, such as
/// the dispatcher's timers, use [`ManualClock`].
///
/// # Panics
///
/// Building it panics when a reading is earlier than the one before it, which [`Clock::new`]
/// forbids. Reading the clock after the last scripted time panics.
#[must_use]
pub fn scripted(millis: &[u64]) -> Clock {
    assert!(
        millis.windows(2).all(|pair| pair[0] <= pair[1]),
        "a scripted clock never goes back"
    );
    let readings: Mutex<VecDeque<_>> =
        Mutex::new(millis.iter().copied().map(Duration::from_millis).collect());
    Clock::new(move || {
        readings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
            .expect("read more than scripted")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // A frozen clock and its clones always read zero.
    #[test]
    fn frozen_reads_zero_every_time() {
        let clock = frozen();
        assert_eq!(clock.now(), Duration::ZERO);
        assert_eq!(clock.now(), Duration::ZERO);
        assert_eq!(clock.clone().now(), Duration::ZERO);
    }

    // A clock and its clones consume the same readings in order.
    #[test]
    fn scripted_shares_the_readings_across_clones() {
        let clock = scripted(&[2, 7, 7, 13]);
        let other = clock.clone();
        assert_eq!(clock.now(), Duration::from_millis(2));
        assert_eq!(other.now(), Duration::from_millis(7));
        assert_eq!(clock.now(), Duration::from_millis(7));
        assert_eq!(other.now(), Duration::from_millis(13));
    }

    // The script cannot move the clock backward.
    #[test]
    #[should_panic(expected = "a scripted clock never goes back")]
    fn scripted_refuses_a_decreasing_script() {
        let _ = scripted(&[5, 2]);
    }

    // An extra read fails the test that supplied the script.
    #[test]
    #[should_panic(expected = "read more than scripted")]
    fn scripted_panics_after_the_last_reading() {
        let clock = scripted(&[0]);
        assert_eq!(clock.now(), Duration::ZERO);
        let _ = clock.now();
    }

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

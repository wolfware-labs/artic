//! Examples that open a window: each example in `examples/` runs artic through the `winit` host and
//! the `vello` renderer.

use std::fmt::{self, Display, Formatter};
use std::time::Duration;

/// Ends the process after the number of seconds in `name`. Without it the example runs
/// until its window closes.
///
/// # Errors
///
/// Returns [`BadSeconds`] if the variable isn't a whole number of seconds.
pub fn exit_after(name: &'static str) -> Result<(), BadSeconds> {
    let value = std::env::var_os(name).map(|value| value.to_string_lossy().into_owned());
    if let Some(after) = seconds(name, value.as_deref())? {
        std::thread::spawn(move || {
            std::thread::sleep(after);
            std::process::exit(0);
        });
    }
    Ok(())
}

fn seconds(name: &'static str, value: Option<&str>) -> Result<Option<Duration>, BadSeconds> {
    value
        .map(|text| {
            text.parse()
                .map(Duration::from_secs)
                .map_err(|_| BadSeconds(name, text.to_owned()))
        })
        .transpose()
}

/// A time limit that isn't a whole number of seconds.
#[derive(Debug, PartialEq, Eq)]
pub struct BadSeconds(&'static str, String);

impl Display for BadSeconds {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "`{}` is `{}`, not a whole number of seconds",
            self.0, self.1
        )
    }
}

impl std::error::Error for BadSeconds {}

#[cfg(test)]
mod tests {
    use super::{exit_after, seconds};
    use artic_core::testing::rerun;
    use std::time::Duration;

    // A zero-second timer ends its own process. Without a timer the same child keeps running.
    #[test]
    fn timer_exits_the_child() {
        const CHILD: &str = "ARTIC_TEST_TIMER_CHILD";
        const LIMIT: &str = "ARTIC_TEST_TIMER_SECONDS";
        if std::env::var_os(CHILD).is_some() {
            println!("starting timer test");
            exit_after(LIMIT).unwrap();
            let wait = if std::env::var_os(LIMIT).is_some() {
                5
            } else {
                0
            };
            std::thread::sleep(Duration::from_secs(wait));
            println!("still running");
            return;
        }

        for timed in [false, true] {
            let mut child = rerun("tests::timer_exits_the_child", CHILD);
            child.env_remove(LIMIT);
            if timed {
                child.env(LIMIT, "0");
            }
            let output = child.output().unwrap();
            assert!(output.status.success(), "{output:?}");
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(stdout.contains("starting timer test"), "{stdout}");
            assert_eq!(stdout.contains("still running"), !timed, "{stdout}");
        }
    }

    // Without a limit the example keeps running. With one it runs that many seconds.
    #[test]
    fn seconds_reads_a_whole_number() {
        assert_eq!(seconds("ARTIC_HELLO_SECONDS", None), Ok(None));
        assert_eq!(
            seconds("ARTIC_HELLO_SECONDS", Some("3")),
            Ok(Some(Duration::from_secs(3)))
        );
    }

    // Invalid settings name the example's own variable.
    #[test]
    fn seconds_rejects_other_text() {
        for name in ["ARTIC_HELLO_SECONDS", "ARTIC_LAUNCH_SECONDS"] {
            let error = seconds(name, Some("3s")).expect_err("not a number");
            assert_eq!(
                error.to_string(),
                format!("`{name}` is `3s`, not a whole number of seconds")
            );
        }
    }
}

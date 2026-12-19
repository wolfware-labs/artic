//! The error a launcher's `main` returns.

use artic_core::error::Chain;
use std::fmt::{self, Debug, Display, Formatter};

/// A launcher's `main` returns `Result<(), Report>`. [`Display`] uses [`Chain`] to show the message
/// and each cause on one line. [`Debug`], which Rust uses to print the error returned by `main`,
/// shows the same text.
///
/// `Report` doesn't implement [`std::error::Error`]. If it did, its `From` implementation for every
/// error would overlap the standard library's `From<T> for T`.
pub struct Report(Box<dyn std::error::Error>);

impl<E: std::error::Error + 'static> From<E> for Report {
    fn from(error: E) -> Report {
        Report(Box::new(error))
    }
}

impl Display for Report {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        Display::fmt(&Chain(&*self.0), f)
    }
}

impl Debug for Report {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        Display::fmt(self, f)
    }
}

#[cfg(test)]
#[path = "../tests/common/report.rs"]
mod common;

#[cfg(test)]
mod tests {
    use super::*;

    // `main` propagates errors with `?`. Display and Debug print each cause once, in order.
    #[test]
    fn report_prints_the_message_and_each_cause() {
        fn launch(result: Result<(), impl std::error::Error + 'static>) -> Result<(), Report> {
            result?;
            Ok(())
        }

        assert!(launch(Ok::<_, std::io::Error>(())).is_ok());
        let report = launch(Err(common::failure())).unwrap_err();
        assert_eq!(format!("{report:?}"), "outer: middle: inner");
        assert_eq!(report.to_string(), "outer: middle: inner");
    }
}

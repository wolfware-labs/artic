//! The app and error used by the launch examples.

use std::fmt::{self, Display, Formatter};

/// An app with an empty application root.
pub fn app() -> artic::App {
    artic::App::new(|tree| artic::element::Application::new().build(tree))
}

/// A construction error that retains its cause.
#[derive(Debug)]
pub struct Failure(pub std::io::Error);

impl Display for Failure {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("could not build the app")
    }
}

impl std::error::Error for Failure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

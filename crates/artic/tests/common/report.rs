// A launch failure with two causes, shared by the report test and benchmark.

use std::error::Error;
use std::fmt::{self, Display, Formatter};

/// An error with its own message and a separate cause.
#[derive(Debug)]
struct Failure(&'static str, Box<dyn Error>);

impl Display for Failure {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl Error for Failure {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&*self.1)
    }
}

/// The chain `outer: middle: inner`.
pub fn failure() -> impl Error {
    let middle = Failure("middle", Box::new(std::io::Error::other("inner")));
    Failure("outer", Box::new(middle))
}

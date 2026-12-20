use crate::finite::{self, NumberProblem};
use crate::geometry;
use artic_core::text::Excerpt;
use artic_core::{RustExpr, ToRust};
use std::str::FromStr;

/// The height of a grid row or the width of a grid column.
/// A grid treats a negative or nonfinite length or weight as zero.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GridLength {
    /// Take the space the contents need.
    Auto,
    /// Take this many shares of the remaining space. A lone `*` takes one share.
    Star(f32),
    /// Take this many logical pixels.
    Fixed(f32),
}

impl Default for GridLength {
    fn default() -> Self {
        Self::Star(1.0)
    }
}

impl GridLength {
    /// Reads a list of lengths separated by commas or whitespace. `2 *` names two tracks,
    /// a fixed length of two and a star of weight one.
    ///
    /// # Errors
    ///
    /// Returns an error for an empty item, an invalid length or more than `limit` items.
    /// The error carries the whole list as its source text.
    pub fn parse_list(text: &str, limit: usize) -> Result<Vec<Self>, ParseGridLengthError> {
        let values = geometry::values(text, limit).map_err(|error| {
            let problem = match error {
                geometry::GeometryProblem::Count(_) => GridLengthProblem::TooMany { limit },
                _ => GridLengthProblem::Empty,
            };
            ParseGridLengthError::new(text, problem)
        })?;
        values
            .into_iter()
            .map(Self::read)
            .collect::<Result<_, _>>()
            .map_err(|problem| ParseGridLengthError::new(text, problem))
    }

    /// Reads one trimmed length, normalizing negative zero.
    fn read(text: &str) -> Result<Self, GridLengthProblem> {
        if text.is_empty() {
            return Err(GridLengthProblem::Empty);
        }
        if text.eq_ignore_ascii_case("auto") {
            return Ok(Self::Auto);
        }
        if text == "*" {
            return Ok(Self::default());
        }
        let weight = text.strip_suffix('*');
        let digits = weight.unwrap_or(text);
        let value = finite::parse(digits)? + 0.0;
        if value < 0.0 {
            return Err(GridLengthProblem::Negative(digits.to_owned()));
        }
        Ok(if weight.is_some() {
            Self::Star(value)
        } else {
            Self::Fixed(value)
        })
    }
}

impl FromStr for GridLength {
    type Err = ParseGridLengthError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::read(text.trim()).map_err(|problem| ParseGridLengthError::new(text, problem))
    }
}

impl ToRust for GridLength {
    fn to_rust(&self, out: &mut RustExpr) {
        let krate = env!("CARGO_CRATE_NAME");
        match self {
            Self::Auto => out.type_path(krate, "GridLength::Auto"),
            Self::Star(weight) => out.call(krate, "GridLength::Star", &[weight]),
            Self::Fixed(length) => out.call(krate, "GridLength::Fixed", &[length]),
        }
    }
}

artic_core::text_value!(GridLength);

/// Why a track length or a list of lengths could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid {type_name} '{}': {problem}; expected {forms}", Excerpt(.text))]
pub struct ParseGridLengthError {
    /// The type being parsed.
    pub type_name: &'static str,
    /// The original text.
    pub text: String,
    /// The problem in the text.
    pub problem: GridLengthProblem,
    /// Examples of valid track lengths.
    pub forms: &'static str,
}

impl ParseGridLengthError {
    /// Pairs a problem with the full input.
    fn new(text: &str, problem: GridLengthProblem) -> Self {
        Self {
            type_name: "GridLength",
            text: text.to_owned(),
            problem,
            forms: "Auto, *, 2* or 40",
        }
    }
}

/// A problem in the text of a grid length.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GridLengthProblem {
    /// A length is missing.
    #[error("a value is empty")]
    Empty,
    /// The list exceeds the number of tracks allowed on this axis.
    #[error("more than {limit} items")]
    TooMany {
        /// The maximum number of tracks.
        limit: usize,
    },
    /// A length or weight is not a finite number.
    #[error(transparent)]
    Number(#[from] NumberProblem),
    /// A length or weight is negative.
    #[error("'{}' is negative", Excerpt(.0))]
    Negative(String),
}

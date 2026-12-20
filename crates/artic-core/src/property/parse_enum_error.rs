use crate::text::Excerpt;

/// The error for text that names none of the accepted values.
///
/// `#[derive(UiEnum)]` returns it from the enum's `FromStr`. For `bool`,
/// [`Written::from_text`](crate::Written::from_text) uses it to describe a refusal. The message
/// quotes up to 64 characters of the text and lists every valid name.
///
/// # Examples
///
/// ```
/// use artic_core::property::ParseEnumError;
///
/// let error = ParseEnumError {
///     value: String::from("diagonal"),
///     type_name: "Orientation",
///     expected: &["Horizontal", "Vertical"],
/// };
/// assert_eq!(
///     error.to_string(),
///     "'diagonal' is not a valid Orientation; expected one of: Horizontal, Vertical"
/// );
/// ```
#[derive(Debug, Clone, Eq, PartialEq, thiserror::Error)]
#[error(
    "'{}' is not a valid {type_name}; expected one of: {}",
    Excerpt(.value),
    expected.join(", ")
)]
pub struct ParseEnumError {
    /// The text that matched no value.
    pub value: String,
    /// The type's name, such as `Orientation` or `bool`.
    pub type_name: &'static str,
    /// Every valid name, in declaration order.
    pub expected: &'static [&'static str],
}

//! Why a view's code type couldn't be built from the nodes its view names.

/// Why a view's code type couldn't be built from the nodes its view names: what its
/// [`from_view`](crate::TypeInfo::from_view) returns, one error per field. Positions are added by
/// the loader.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ViewError {
    /// No node is named for one of the code type's fields.
    #[error("the view names no node for the field `{field}`")]
    Missing {
        /// The field, as the code type writes it.
        field: &'static str,
    },
    /// The node named for a field isn't of the field's type.
    #[error("the node named for the field `{field}` isn't a `{expected}`")]
    WrongType {
        /// The field, as the code type writes it.
        field: &'static str,
        /// The type the field takes.
        expected: &'static str,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    // A field with no named node says which field.
    #[test]
    fn missing_names_the_field() {
        let error = ViewError::Missing { field: "email" };

        assert_eq!(
            error.to_string(),
            "the view names no node for the field `email`"
        );
    }

    // A named node of the wrong type says which field and the type it takes.
    #[test]
    fn wrong_type_names_the_field_and_its_type() {
        let error = ViewError::WrongType {
            field: "email",
            expected: "TextBlock",
        };

        assert_eq!(
            error.to_string(),
            "the node named for the field `email` isn't a `TextBlock`"
        );
    }
}

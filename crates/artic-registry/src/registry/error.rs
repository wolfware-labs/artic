/// The duplicates that kept a [`Registry`](crate::Registry) from being built.
///
/// Its message lists every duplicate, one per line.
#[derive(Debug, Clone, Eq, PartialEq, thiserror::Error)]
#[error("{}", lines(&self.duplicates))]
pub struct RegistryError {
    /// Every duplicate found, sorted.
    pub duplicates: Vec<Duplicate>,
}

/// One clash between registered descriptors.
#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd, thiserror::Error)]
pub enum Duplicate {
    /// Two types have the same Rust path.
    #[error("two types are registered for the Rust path `{path}`")]
    RustPath {
        /// The Rust path both descriptors use.
        path: &'static str,
    },
    /// Two static items have the same Rust path.
    #[error("two static items are registered for the Rust path `{path}`")]
    StaticPath {
        /// The Rust path both items use.
        path: &'static str,
    },
    /// A type has two properties with one name, counting the groups it flattens.
    #[error("`{owner}` has two properties named `{name}`, counting the groups it flattens")]
    Property {
        /// The Rust path of the type.
        owner: &'static str,
        /// The property's name.
        name: &'static str,
    },
    /// One owner declares the same attached property twice.
    #[error("`{owner}` declares the attached property `{name}` twice")]
    AttachedProperty {
        /// The Rust path of the owner.
        owner: &'static str,
        /// The attached property's name.
        name: &'static str,
    },
}

fn lines(duplicates: &[Duplicate]) -> String {
    duplicates
        .iter()
        .map(Duplicate::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    // Duplicate static items name the path shared by the items.
    #[test]
    fn duplicate_static_path_names_the_item() {
        let error = Duplicate::StaticPath { path: "app::WIDTH" };

        assert_eq!(
            error.to_string(),
            "two static items are registered for the Rust path `app::WIDTH`"
        );
    }

    // The error's message lists each duplicate on a line of its own.
    #[test]
    fn message_has_a_line_per_duplicate() {
        let error = RegistryError {
            duplicates: vec![
                Duplicate::RustPath { path: "app::Page" },
                Duplicate::Property {
                    owner: "app::Page",
                    name: "Title",
                },
            ],
        };

        assert_eq!(
            error.to_string(),
            "two types are registered for the Rust path `app::Page`\n\
       `app::Page` has two properties named `Title`, counting the groups it flattens"
        );
    }
}

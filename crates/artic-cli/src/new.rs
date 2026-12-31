//! The `new` command: the name of the project it creates.

use artic_ident::is_keyword;

/// The longest package name crates.io takes, in bytes.
const MAX_NAME_BYTES: usize = 64;

/// The dependencies the generated manifest declares, which a project of the same name would
/// shadow.
const RESERVED: [&str; 2] = ["artic", "artic-launch"];

/// Names Cargo refuses or warns about for a binary, written with `_`: the build directories, the
/// test library and the standard library's crates.
const CARGO_NAMES: [&str; 9] = [
    "test",
    "deps",
    "examples",
    "build",
    "incremental",
    "core",
    "std",
    "alloc",
    "proc_macro",
];

/// Windows' reserved file names, apart from the numbered ones.
const WINDOWS_NAMES: [&str; 4] = ["con", "prn", "aux", "nul"];

/// The generated project's files: each path and the template its text comes from.
const FILES: [(&str, &str); 5] = [
    ("Cargo.toml", include_str!("../templates/new/Cargo.toml.in")),
    ("build.rs", include_str!("../templates/new/build.rs.in")),
    (
        "src/main.rs",
        include_str!("../templates/new/src/main.rs.in"),
    ),
    (
        "src/views/main_view.xaml",
        include_str!("../templates/new/src/views/main_view.xaml.in"),
    ),
    (
        "src/views/main_view.rs",
        include_str!("../templates/new/src/views/main_view.rs.in"),
    ),
];

/// Why a project name is refused.
#[derive(Debug, thiserror::Error)]
pub enum NameError {
    #[error("the project name is empty")]
    Empty,
    #[error("the project name is longer than 64 bytes")]
    TooLong,
    #[error("the project name must start with a lowercase ASCII letter")]
    FirstCharacter,
    #[error(
        "the project name may hold only lowercase ASCII letters, digits, `-` and `_`, not {0:?}"
    )]
    Character(char),
    #[error("a `-` or `_` in the project name must be followed by a letter or a digit")]
    Separator,
    #[error("the project name `{0}` is a Rust keyword")]
    Keyword(String),
    #[error("the project name `{0}` is reserved by Cargo, Rust's standard library or Windows")]
    Reserved(String),
    #[error("the project name `{0}` is a dependency of the generated project")]
    Dependency(String),
}

/// A package name that Cargo accepts and whose crate name is snake case.
#[derive(Debug)]
pub struct ProjectName(String);

impl ProjectName {
    /// Checks `text` against the rules every name must meet, in the order they are listed in
    /// [`NameError`].
    ///
    /// # Errors
    ///
    /// The first rule `text` breaks.
    pub fn parse(text: &str) -> Result<ProjectName, NameError> {
        if text.is_empty() {
            return Err(NameError::Empty);
        }
        if text.len() > MAX_NAME_BYTES {
            return Err(NameError::TooLong);
        }
        let mut characters = text.chars();
        if !characters
            .next()
            .is_some_and(|first| first.is_ascii_lowercase())
        {
            return Err(NameError::FirstCharacter);
        }
        let mut after_separator = false;
        for character in characters {
            match character {
                'a'..='z' | '0'..='9' => after_separator = false,
                '-' | '_' if after_separator => return Err(NameError::Separator),
                '-' | '_' => after_separator = true,
                other => return Err(NameError::Character(other)),
            }
        }
        if after_separator {
            return Err(NameError::Separator);
        }
        let name = ProjectName(text.to_owned());
        let crate_name = name.crate_name();
        if is_keyword(&crate_name) {
            return Err(NameError::Keyword(text.to_owned()));
        }
        if reserved_by_others(&crate_name) {
            return Err(NameError::Reserved(text.to_owned()));
        }
        if RESERVED
            .iter()
            .any(|reserved| reserved.replace('-', "_") == crate_name)
        {
            return Err(NameError::Dependency(text.to_owned()));
        }
        Ok(name)
    }

    /// The package name, as the user wrote it.
    #[must_use]
    pub fn package(&self) -> &str {
        &self.0
    }

    /// The crate name Cargo derives from the package name.
    #[must_use]
    pub fn crate_name(&self) -> String {
        self.0.replace('-', "_")
    }
}

/// Fills `template` with the project's names and `version`, the one its artic requirements ask
/// for. A name holds only letters, digits, `-` and `_`, so nothing needs escaping.
fn render(template: &str, name: &ProjectName, version: &str) -> String {
    template
        .replace("{{package}}", name.package())
        .replace("{{crate}}", &name.crate_name())
        .replace("{{version}}", version)
}

/// Fills every template, so a project is rendered whole before the first file is written.
pub fn project_files(name: &ProjectName, version: &str) -> Vec<(&'static str, String)> {
    FILES
        .iter()
        .map(|(path, template)| (*path, render(template, name, version)))
        .collect()
}

/// Whether `crate_name` is one of the names Cargo, the standard library or Windows hold.
fn reserved_by_others(crate_name: &str) -> bool {
    let numbered = ["com", "lpt"].iter().any(|prefix| {
        crate_name
            .strip_prefix(prefix)
            .is_some_and(|digit| matches!(digit.as_bytes(), [b'1'..=b'9']))
    });
    numbered || CARGO_NAMES.contains(&crate_name) || WINDOWS_NAMES.contains(&crate_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<ProjectName, NameError> {
        ProjectName::parse(text)
    }

    // A name of lowercase letters and digits, with single separators between them, is accepted.
    #[test]
    fn name_accepts_what_cargo_new_accepts() {
        for text in [
            "demo", "my-app", "my_app", "a1", "app2-x_y", "my-fn", "my-test",
        ] {
            let name = parse(text).unwrap_or_else(|error| panic!("{text}: {error}"));
            assert_eq!(name.package(), text);
        }
    }

    // The crate name is the package name with each `-` written `_`.
    #[test]
    fn name_crate_name_turns_hyphens_into_underscores() {
        assert_eq!(parse("my-cool_app").unwrap().crate_name(), "my_cool_app");
        assert_eq!(parse("demo").unwrap().crate_name(), "demo");
    }

    // A name of 64 bytes is the longest crates.io takes.
    #[test]
    fn name_of_64_bytes_is_accepted_and_65_is_not() {
        assert!(parse(&"a".repeat(64)).is_ok());
        assert!(matches!(parse(&"a".repeat(65)), Err(NameError::TooLong)));
    }

    // The length is checked before any other rule, so a huge name is refused for its size.
    #[test]
    fn name_length_is_checked_first() {
        assert!(matches!(parse(&"A".repeat(65)), Err(NameError::TooLong)));
        assert!(matches!(parse(&"é".repeat(33)), Err(NameError::TooLong)));
    }

    // An empty name has a variant of its own.
    #[test]
    fn name_empty_is_refused() {
        let error = parse("").unwrap_err();

        assert!(matches!(error, NameError::Empty));
        assert_eq!(error.to_string(), "the project name is empty");
    }

    // The first character is a lowercase ASCII letter: no digit, separator or capital.
    #[test]
    fn name_first_character_is_a_lowercase_letter() {
        for text in ["1app", "_app", "-app", "My-App", "Éa"] {
            assert!(
                matches!(parse(text), Err(NameError::FirstCharacter)),
                "{text}"
            );
        }
        assert_eq!(
            NameError::FirstCharacter.to_string(),
            "the project name must start with a lowercase ASCII letter"
        );
    }

    // A later character is a lowercase ASCII letter, a digit, `-` or `_`; the error names it.
    #[test]
    fn name_other_characters_are_refused() {
        for (text, found) in [
            ("myApp", 'A'),
            ("my app", ' '),
            ("my.app", '.'),
            ("my/app", '/'),
            ("my\u{1b}app", '\u{1b}'),
            ("démo", 'é'),
        ] {
            let error = parse(text).unwrap_err();

            assert!(
                matches!(error, NameError::Character(character) if character == found),
                "{text}: {error}"
            );
        }
        assert_eq!(
            NameError::Character('!').to_string(),
            "the project name may hold only lowercase ASCII letters, digits, `-` and `_`, not '!'"
        );
    }

    // A `-` or `_` sits between two letters or digits: not doubled, not last.
    #[test]
    fn name_separator_is_followed_by_a_letter_or_digit() {
        for text in [
            "my--app", "my__app", "my-_app", "my_-app", "my-app-", "my-app_",
        ] {
            assert!(matches!(parse(text), Err(NameError::Separator)), "{text}");
        }
        assert_eq!(
            NameError::Separator.to_string(),
            "a `-` or `_` in the project name must be followed by a letter or a digit"
        );
    }

    // A crate name that is a Rust keyword is refused, `gen` included.
    #[test]
    fn name_keyword_is_refused() {
        for text in [
            "gen", "fn", "match", "async", "self", "crate", "super", "true",
        ] {
            let error = parse(text).unwrap_err();

            assert!(
                matches!(&error, NameError::Keyword(name) if name == text),
                "{text}: {error}"
            );
        }
        assert_eq!(
            NameError::Keyword("gen".into()).to_string(),
            "the project name `gen` is a Rust keyword"
        );
    }

    // The names Cargo refuses or warns about, in either spelling of `-` and `_`, and the
    // reserved Windows file names, are refused everywhere.
    #[test]
    fn name_reserved_by_cargo_is_refused() {
        for text in [
            "test",
            "deps",
            "examples",
            "build",
            "incremental",
            "core",
            "std",
            "alloc",
            "proc_macro",
            "proc-macro",
            "con",
            "prn",
            "aux",
            "nul",
            "com1",
            "com9",
            "lpt1",
            "lpt9",
        ] {
            let error = parse(text).unwrap_err();

            assert!(
                matches!(&error, NameError::Reserved(name) if name == text),
                "{text}: {error}"
            );
        }
        assert_eq!(
            NameError::Reserved("test".into()).to_string(),
            "the project name `test` is reserved by Cargo, Rust's standard library or Windows"
        );
    }

    // Names that only start like a reserved one are fine.
    #[test]
    fn name_next_to_a_reserved_one_is_accepted() {
        for text in ["tests", "my-core", "com0", "com10", "lpt", "building"] {
            assert!(parse(text).is_ok(), "{text}");
        }
    }

    // The generated project depends on `artic` and `artic-launch`: a package of that name, in
    // either spelling, would be its own dependency.
    #[test]
    fn name_of_a_dependency_of_the_project_is_refused() {
        for text in ["artic", "artic-launch", "artic_launch"] {
            let error = parse(text).unwrap_err();

            assert!(
                matches!(&error, NameError::Dependency(name) if name == text),
                "{text}: {error}"
            );
        }
        assert_eq!(
            NameError::Dependency("artic".into()).to_string(),
            "the project name `artic` is a dependency of the generated project"
        );
    }

    fn files(text: &str, version: &str) -> Vec<(&'static str, String)> {
        project_files(&parse(text).unwrap(), version)
    }

    fn file(text: &str, version: &str, path: &str) -> String {
        files(text, version)
            .into_iter()
            .find(|(candidate, _)| *candidate == path)
            .unwrap_or_else(|| panic!("{path} is generated"))
            .1
    }

    // The project is five files: the manifest, the build script, the entry point and the view with
    // its code.
    #[test]
    fn render_lists_the_five_files() {
        let paths: Vec<_> = files("demo", "1.2.3")
            .iter()
            .map(|(path, _)| *path)
            .collect();

        assert_eq!(
            paths,
            [
                "Cargo.toml",
                "build.rs",
                "src/main.rs",
                "src/views/main_view.xaml",
                "src/views/main_view.rs",
            ]
        );
    }

    // No placeholder is left in any file.
    #[test]
    fn render_leaves_no_placeholder() {
        for (path, text) in files("my-app", "1.2.3") {
            assert!(!text.contains("{{"), "{path}: {text}");
        }
    }

    // The package name goes to the manifest and the window's title, the crate name to the view's
    // class.
    #[test]
    fn render_fills_the_package_and_the_crate_name() {
        assert!(file("my-app", "1.2.3", "Cargo.toml").contains("name = \"my-app\"\n"));
        assert!(file("my-app", "1.2.3", "src/main.rs").contains(".title(\"my-app\")"));
        assert!(
            file("my-app", "1.2.3", "src/views/main_view.xaml")
                .contains("x:Class=\"my_app::views::main_view::MainView\"")
        );
    }

    // The app is version 0.1.0 and each artic requirement is the version the command was built at.
    #[test]
    fn render_requires_the_version_of_the_command() {
        let manifest = file("demo", "1.2.3", "Cargo.toml");

        assert!(manifest.contains("version = \"0.1.0\"\n"), "{manifest}");
        let requirements: Vec<_> = manifest
            .lines()
            .filter(|line| line.starts_with("artic"))
            .collect();
        assert_eq!(requirements.len(), 3, "{manifest}");
        for line in requirements {
            assert!(line.contains("version = \"1.2.3\""), "{line}");
        }
    }

    // The dependencies the manifest declares are exactly the names a project may not take.
    #[test]
    fn render_dependencies_are_the_reserved_names() {
        let manifest = file("demo", "1.2.3", "Cargo.toml");
        let mut names: Vec<_> = manifest
            .lines()
            .filter(|line| line.starts_with("artic"))
            .filter_map(|line| line.split_once(" = "))
            .map(|(name, _)| name)
            .collect();
        names.sort_unstable();
        names.dedup();

        assert_eq!(names, RESERVED);
    }

    // The manifest has the hot reload feature that forwards to the facade's.
    #[test]
    fn render_forwards_the_hot_reload_feature() {
        let manifest = file("demo", "1.2.3", "Cargo.toml");

        assert!(
            manifest.contains("xaml-hot-reload = [\"artic/xaml-hot-reload\"]"),
            "{manifest}"
        );
    }
}

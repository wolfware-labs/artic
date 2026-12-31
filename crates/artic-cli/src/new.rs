//! The `new` command: the name of the project it creates, the files it renders and how they are
//! written.

use artic_ident::is_keyword;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

/// The longest package name crates.io takes, in bytes.
const MAX_NAME_BYTES: usize = 64;

/// The dependencies the generated manifest declares, which a project of the same name would
/// shadow.
const DEPENDENCIES: [&str; 2] = ["artic", "artic-launch"];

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
    #[error("the project name `{0}` starts with `artic_`, the prefix of artic's crates")]
    Namespace(String),
}

/// Why the project could not be created.
#[derive(Debug, thiserror::Error)]
pub enum NewError {
    #[error(transparent)]
    Name(#[from] NameError),
    #[error("destination `{0}` already exists")]
    Exists(String),
    #[error("could not create `{path}`")]
    Create {
        path: String,
        #[source]
        source: io::Error,
    },
    #[error("could not write `{path}`")]
    Write {
        path: String,
        #[source]
        source: io::Error,
    },
    #[error("`{path}` is left behind, because it could not be removed")]
    NotRemoved {
        path: String,
        #[source]
        cleanup: io::Error,
        first: Box<NewError>,
    },
}

impl NewError {
    /// The errors to show a person, in order: a failure that left the new folder behind is the
    /// error that stopped the write, then the folder that stays; any other is itself.
    #[must_use]
    pub fn errors(&self) -> Vec<&(dyn std::error::Error + 'static)> {
        match self {
            NewError::NotRemoved { first, .. } => vec![first.as_ref(), self],
            _ => vec![self],
        }
    }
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
        if reserved(&crate_name) {
            return Err(NameError::Reserved(text.to_owned()));
        }
        if DEPENDENCIES
            .iter()
            .any(|dependency| dependency.replace('-', "_") == crate_name)
        {
            return Err(NameError::Dependency(text.to_owned()));
        }
        if crate_name.starts_with("artic_") {
            return Err(NameError::Namespace(text.to_owned()));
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
fn project_files(name: &ProjectName, version: &str) -> Vec<(&'static str, String)> {
    FILES
        .iter()
        .map(|(path, template)| (*path, render(template, name, version)))
        .collect()
}

/// Creates the project `text` names in `parent`, rendered at `version`.
///
/// # Errors
///
/// A name that breaks a rule, a destination that exists, or a folder or file that cannot be
/// written. Nothing is left behind, except when the folder that was made cannot be removed.
pub fn create(parent: &Path, text: &str, version: &str) -> Result<ProjectName, NewError> {
    let name = ProjectName::parse(text)?;
    write_project(parent, name.package(), &project_files(&name, version))?;
    Ok(name)
}

/// What to run in the new project.
#[must_use]
pub fn next_steps(name: &ProjectName) -> String {
    let package = name.package();
    format!(
        "Created `{package}`\n\nNext steps:\n    cd {package}\n    cargo run\n    \
         cargo run --features xaml-hot-reload\n"
    )
}

/// Writes `files` into the new folder `name` of `parent`. `fs::create_dir` is the check that the
/// destination is free and the claim on it in one call, so no file is written over another
/// project; a failure after it removes the folder.
fn write_project(parent: &Path, name: &str, files: &[(&str, String)]) -> Result<(), NewError> {
    let dest = parent.join(name);
    match fs::create_dir(&dest) {
        Ok(()) => {}
        Err(source) if source.kind() == io::ErrorKind::AlreadyExists => {
            return Err(NewError::Exists(name.to_owned()));
        }
        Err(source) => {
            return Err(NewError::Create {
                path: name.to_owned(),
                source,
            });
        }
    }
    files
        .iter()
        .try_for_each(|(path, text)| write_file(&dest, name, path, text))
        .map_err(|first| failed(name, first, fs::remove_dir_all(&dest)))
}

/// Writes `text` to `path` under `dest`, which only a file that does not exist yet can take.
fn write_file(dest: &Path, name: &str, path: &str, text: &str) -> Result<(), NewError> {
    let target = dest.join(path);
    let failure = |source| NewError::Write {
        path: format!("{name}/{path}"),
        source,
    };
    if let Some(folder) = target.parent() {
        fs::create_dir_all(folder).map_err(failure)?;
    }
    File::create_new(&target)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .map_err(failure)
}

/// The error to return when `first` stopped the write and removing the folder gave `cleanup`.
pub fn failed(name: &str, first: NewError, cleanup: io::Result<()>) -> NewError {
    match cleanup {
        Ok(()) => first,
        Err(cleanup) => NewError::NotRemoved {
            path: name.to_owned(),
            cleanup,
            first: Box::new(first),
        },
    }
}

/// Whether `crate_name` is one of the names Cargo, the standard library or Windows hold.
fn reserved(crate_name: &str) -> bool {
    let numbered = ["com", "lpt"].iter().any(|prefix| {
        crate_name
            .strip_prefix(prefix)
            .is_some_and(|digit| matches!(digit.as_bytes(), [b'1'..=b'9']))
    });
    numbered || CARGO_NAMES.contains(&crate_name) || WINDOWS_NAMES.contains(&crate_name)
}

#[cfg(test)]
#[path = "../tests/common/files.rs"]
mod files;

#[cfg(test)]
mod tests {
    use super::files::names;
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

    // A crate name that starts with `artic_` is in the namespace of artic's own crates, and a
    // project of that name and the version of the crate it shadows breaks the lock file.
    #[test]
    fn name_in_the_namespace_of_artics_crates_is_refused() {
        for text in [
            "artic-foo",
            "artic_foo",
            "artic-core",
            "artic_core",
            "artic-a-b",
        ] {
            let error = parse(text).unwrap_err();

            assert!(
                matches!(&error, NameError::Namespace(name) if name == text),
                "{text}: {error}"
            );
        }
        assert_eq!(
            NameError::Namespace("artic-foo".into()).to_string(),
            "the project name `artic-foo` starts with `artic_`, the prefix of artic's crates"
        );
    }

    // `artic` alone and the launcher are the template's dependencies; a name that only contains
    // or starts like artic is fine.
    #[test]
    fn name_next_to_artic_is_accepted_or_named_a_dependency() {
        for text in [
            "my-artic",
            "articulate",
            "particle",
            "artic2",
            "articfoo",
            "a-artic",
        ] {
            assert!(parse(text).is_ok(), "{text}");
        }
        for text in ["artic", "artic-launch", "artic_launch"] {
            assert!(
                matches!(parse(text), Err(NameError::Dependency(_))),
                "{text}"
            );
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

    // The package name goes to the manifest and the crate name to the view's class; the window's
    // title reads the package name at build time, so main.rs holds no name.
    #[test]
    fn render_fills_the_package_and_the_crate_name() {
        assert!(file("my-app", "1.2.3", "Cargo.toml").contains("name = \"my-app\"\n"));
        assert!(
            file("my-app", "1.2.3", "src/main.rs").contains(".title(env!(\"CARGO_PKG_NAME\"))")
        );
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
    fn render_dependencies_are_the_listed_dependencies() {
        let manifest = file("demo", "1.2.3", "Cargo.toml");
        let mut names: Vec<_> = manifest
            .lines()
            .filter(|line| line.starts_with("artic"))
            .filter_map(|line| line.split_once(" = "))
            .map(|(name, _)| name)
            .collect();
        names.sort_unstable();
        names.dedup();

        assert_eq!(names, DEPENDENCIES);
    }

    // The release holds artic-cli back until the crates its template names are listed, and reads
    // that list from the file this test compares with the template's dependencies.
    #[test]
    fn dependencies_are_the_crates_the_release_waits_for() {
        let file =
            artic_test::workspace::repository().join("scripts/release/template-dependencies.txt");
        let listed = fs::read_to_string(file).expect("the release's list reads");

        assert_eq!(listed.lines().collect::<Vec<_>>(), DEPENDENCIES);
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

    fn folder() -> tempfile::TempDir {
        tempfile::tempdir().expect("a temporary folder")
    }

    fn pair(path: &'static str, text: &str) -> (&'static str, String) {
        (path, text.to_owned())
    }

    // Every file lands under the new folder, with the folders it needs.
    #[test]
    fn write_creates_each_file_with_its_folders() {
        let root = folder();

        write_project(
            root.path(),
            "demo",
            &[pair("a.txt", "one"), pair("src/views/b.txt", "two")],
        )
        .unwrap();

        let demo = root.path().join("demo");
        assert_eq!(fs::read_to_string(demo.join("a.txt")).unwrap(), "one");
        assert_eq!(
            fs::read_to_string(demo.join("src/views/b.txt")).unwrap(),
            "two"
        );
    }

    // A folder that exists is refused and nothing in it changes.
    #[test]
    fn write_refuses_an_existing_folder() {
        let root = folder();
        fs::create_dir(root.path().join("demo")).unwrap();
        fs::write(root.path().join("demo/keep.txt"), "mine").unwrap();

        let error = write_project(root.path(), "demo", &[pair("keep.txt", "new")]).unwrap_err();

        assert!(
            matches!(&error, NewError::Exists(name) if name == "demo"),
            "{error}"
        );
        assert_eq!(names(&root.path().join("demo")), ["keep.txt"]);
        assert_eq!(
            fs::read_to_string(root.path().join("demo/keep.txt")).unwrap(),
            "mine"
        );
    }

    // A file of that name is refused too, and kept.
    #[test]
    fn write_refuses_an_existing_file() {
        let root = folder();
        fs::write(root.path().join("demo"), "mine").unwrap();

        let error = write_project(root.path(), "demo", &[pair("a.txt", "new")]).unwrap_err();

        assert!(matches!(error, NewError::Exists(_)), "{error}");
        assert_eq!(
            fs::read_to_string(root.path().join("demo")).unwrap(),
            "mine"
        );
    }

    // A link that points nowhere is refused as well, and left alone.
    #[cfg(unix)]
    #[test]
    fn write_refuses_a_dangling_link() {
        let root = folder();
        std::os::unix::fs::symlink("nowhere", root.path().join("demo")).unwrap();

        let error = write_project(root.path(), "demo", &[pair("a.txt", "new")]).unwrap_err();

        assert!(matches!(error, NewError::Exists(_)), "{error}");
        assert!(root.path().join("demo").is_symlink());
        assert!(!root.path().join("nowhere").exists());
    }

    // A folder that cannot be made is reported with the reason, and nothing is left.
    #[test]
    fn write_reports_a_folder_it_cannot_create() {
        let root = folder();

        let error =
            write_project(&root.path().join("absent"), "demo", &[pair("a.txt", "x")]).unwrap_err();

        assert!(
            matches!(&error, NewError::Create { path, .. } if path == "demo"),
            "{error}"
        );
        assert!(std::error::Error::source(&error).is_some());
        assert_eq!(names(root.path()), Vec::<String>::new());
    }

    // A write that fails after the folder was made removes the folder, files written included.
    #[test]
    fn write_removes_the_folder_it_made_when_a_write_fails() {
        let root = folder();

        let error = write_project(root.path(), "demo", &[pair("a", "one"), pair("a/b", "two")])
            .unwrap_err();

        assert!(
            matches!(&error, NewError::Write { path, .. } if path == "demo/a/b"),
            "{error}"
        );
        assert!(std::error::Error::source(&error).is_some());
        assert_eq!(names(root.path()), Vec::<String>::new());
    }

    // A file written twice is refused, not overwritten.
    #[test]
    fn write_does_not_overwrite_a_file_it_wrote() {
        let root = folder();

        let error = write_project(
            root.path(),
            "demo",
            &[pair("a.txt", "one"), pair("a.txt", "two")],
        )
        .unwrap_err();

        assert!(matches!(error, NewError::Write { .. }), "{error}");
        assert_eq!(names(root.path()), Vec::<String>::new());
    }

    // When the folder is removed, the error that stopped the write is the one returned.
    #[test]
    fn failed_returns_the_first_error_once_the_folder_is_removed() {
        let first = NewError::Exists("demo".into());

        let error = failed("demo", first, Ok(()));

        assert!(matches!(error, NewError::Exists(_)), "{error}");
    }

    // When the folder cannot be removed, the error names it and its cause is why it stays.
    #[test]
    fn failed_names_a_folder_that_could_not_be_removed() {
        let first = NewError::Exists("demo".into());

        let error = failed("demo", first, Err(io::Error::other("busy")));

        assert_eq!(
            error.to_string(),
            "`demo` is left behind, because it could not be removed"
        );
        let cause = std::error::Error::source(&error).expect("the removal error");
        assert_eq!(cause.to_string(), "busy");
    }

    // A failure that left the folder behind is shown as two errors: what stopped the write, then
    // the folder that stays. Any other failure is shown alone.
    #[test]
    fn errors_lists_the_first_error_before_the_folder_left_behind() {
        let left = failed(
            "demo",
            NewError::Exists("demo".into()),
            Err(io::Error::other("busy")),
        );
        let shown: Vec<_> = left
            .errors()
            .iter()
            .map(|error| error.to_string())
            .collect();

        assert_eq!(
            shown,
            [
                "destination `demo` already exists",
                "`demo` is left behind, because it could not be removed"
            ]
        );
        assert_eq!(NewError::Exists("demo".into()).errors().len(), 1);
    }

    // Each failure's message says what failed at its own layer.
    #[test]
    fn write_error_messages_name_the_destination_and_the_path() {
        assert_eq!(
            NewError::Exists("demo".into()).to_string(),
            "destination `demo` already exists"
        );
        let create = NewError::Create {
            path: "demo".into(),
            source: io::Error::other("denied"),
        };
        assert_eq!(create.to_string(), "could not create `demo`");
        let write = NewError::Write {
            path: "demo/a.txt".into(),
            source: io::Error::other("denied"),
        };
        assert_eq!(write.to_string(), "could not write `demo/a.txt`");
    }

    // A refused name shows its own message, with nothing around it.
    #[test]
    fn create_shows_a_refused_name_as_it_is() {
        let root = folder();

        let error = create(root.path(), "My-App", "1.2.3").unwrap_err();

        assert_eq!(
            error.to_string(),
            "the project name must start with a lowercase ASCII letter"
        );
        assert_eq!(names(root.path()), Vec::<String>::new());
    }

    // The project is the five rendered files under the package's name.
    #[test]
    fn create_writes_the_rendered_project() {
        let root = folder();

        let name = create(root.path(), "my-app", "1.2.3").unwrap();

        assert_eq!(name.package(), "my-app");
        for (path, text) in files("my-app", "1.2.3") {
            let written = fs::read_to_string(root.path().join("my-app").join(path)).unwrap();
            assert_eq!(written, text, "{path}");
        }
    }

    // The next steps name the folder and both ways to run the app.
    #[test]
    fn next_steps_lists_the_commands() {
        assert_eq!(
            next_steps(&parse("my-app").unwrap()),
            "Created `my-app`\n\nNext steps:\n    cd my-app\n    cargo run\n    cargo run --features xaml-hot-reload\n"
        );
    }
}

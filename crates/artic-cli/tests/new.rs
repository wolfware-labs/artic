mod common;

use artic_test::workspace;
use common::files::names;
use common::{cargo_artic, stderr, stdout};
use std::fs;
use std::path::Path;
use std::process::Output;

fn run_in(folder: &Path, args: &[&str]) -> Output {
    cargo_artic()
        .args(args)
        .current_dir(folder)
        .output()
        .expect("the binary runs")
}

// `new demo` writes the project and prints the commands to run it.
#[test]
fn new_writes_the_project_and_prints_the_next_steps() {
    let folder = tempfile::tempdir().expect("a temporary folder");

    let output = run_in(folder.path(), &["new", "demo"]);

    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        stdout(&output),
        "Created `demo`\n\nNext steps:\n    cd demo\n    cargo run\n    cargo run --features xaml-hot-reload\n"
    );
    assert_eq!(
        names(&folder.path().join("demo")),
        ["Cargo.toml", "build.rs", "src"]
    );
    assert!(
        folder
            .path()
            .join("demo/src/views/main_view.xaml")
            .is_file()
    );
}

// Cargo runs the subcommand with its own name first, which the command drops.
#[test]
fn new_after_the_leading_artic_writes_the_project() {
    let folder = tempfile::tempdir().expect("a temporary folder");

    let output = run_in(folder.path(), &["artic", "new", "demo"]);

    assert!(output.status.success(), "{output:?}");
    assert!(folder.path().join("demo/Cargo.toml").is_file());
}

// An existing folder is refused with its name, and the only file in it is the one that was there.
#[test]
fn an_existing_folder_is_refused_and_left_as_it_was() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    fs::create_dir(folder.path().join("demo")).unwrap();
    fs::write(folder.path().join("demo/keep.txt"), "mine").unwrap();

    let output = run_in(folder.path(), &["new", "demo"]);

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{}", stdout(&output));
    assert_eq!(
        stderr(&output),
        "error: destination `demo` already exists\n"
    );
    assert_eq!(names(&folder.path().join("demo")), ["keep.txt"]);
}

// A name Cargo would refuse writes nothing and says which rule it broke.
#[test]
fn a_refused_name_writes_nothing() {
    let folder = tempfile::tempdir().expect("a temporary folder");

    let output = run_in(folder.path(), &["new", "Demo"]);

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        stderr(&output),
        "error: the project name must start with a lowercase ASCII letter\n"
    );
    assert!(names(folder.path()).is_empty());
}

/// Every file of `folder` and its text, in path order, with the version the command was built at
/// written `[version]`.
fn tree(folder: &Path) -> String {
    fn collect(folder: &Path, prefix: &str, found: &mut Vec<(String, String)>) {
        for entry in fs::read_dir(folder).expect("the folder reads") {
            let entry = entry.expect("an entry");
            let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if entry.file_type().expect("a file type").is_dir() {
                collect(&entry.path(), &format!("{name}/"), found);
            } else {
                let text = fs::read_to_string(entry.path()).expect("UTF-8 text");
                found.push((name, text.replace(env!("CARGO_PKG_VERSION"), "[version]")));
            }
        }
    }

    let mut found = Vec::new();
    collect(folder, "", &mut found);
    found.sort();
    found
        .into_iter()
        .map(|(name, text)| format!("=== {name}\n{text}"))
        .collect()
}

fn generate(folder: &Path, name: &str) -> std::path::PathBuf {
    let output = run_in(folder, &["new", name]);
    assert!(output.status.success(), "{output:?}");
    folder.join(name)
}

// The generated project is the same five files every time.
#[test]
fn the_generated_project_is_these_files() {
    let folder = tempfile::tempdir().expect("a temporary folder");

    insta::assert_snapshot!(tree(&generate(folder.path(), "demo")));
}

// The generated Rust code is formatted as rustfmt writes it, whatever the name's length, which no
// other check of the repository reads: rustfmt breaks a chain at 60 characters, and a name of 13
// bytes already reaches that.
#[test]
fn the_generated_project_is_formatted() {
    for name in ["demo", "my-inventory-app", &"a".repeat(64)] {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let project = generate(folder.path(), name);

        let output =
            workspace::cargo_outside(&project, &project.join("target"), &["fmt", "--check"]);

        assert!(
            output.status.success(),
            "{name}: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

// The generated project builds against this workspace's crates, with and without hot reload, and
// every warning is an error. The project sits outside the repository, so no workspace claims it,
// and its target folder is the one the other nested builds share. Run by the Ubuntu job alone,
// since it builds artic twice.
#[test]
#[ignore = "builds the generated project, which takes minutes; CI's Ubuntu job runs it"]
fn the_generated_project_builds_without_warnings() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let project = generate(folder.path(), "demo");
    workspace::seed_lock(&project);
    let patches = ["artic", "artic-launch"].map(|name| {
        let path = workspace::repository().join("crates").join(name);
        format!(
            "patch.crates-io.{name}.path=\"{}\"",
            workspace::slashes(&path)
        )
    });
    let target = workspace::apps_target(Path::new(env!("CARGO_TARGET_TMPDIR")));

    for features in [&[][..], &["--features", "xaml-hot-reload"]] {
        let mut args = vec!["build", "--offline", "--config", "build.warnings=\"deny\""];
        for patch in &patches {
            args.extend(["--config", patch]);
        }
        args.extend(features);
        let output = workspace::cargo_outside(&project, &target, &args);

        assert!(
            output.status.success(),
            "cargo {args:?}:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

// A folder that cannot be created is refused with the reason from the system, which only the cause
// chain shows. The test needs a folder the user cannot write to, which root can.
#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_created_is_refused_with_its_reason() {
    use std::os::unix::fs::PermissionsExt;

    let folder = tempfile::tempdir().expect("a temporary folder");
    fs::set_permissions(folder.path(), fs::Permissions::from_mode(0o555)).unwrap();
    if fs::write(folder.path().join("probe"), "").is_ok() {
        println!("skipped: the user can write to a folder of mode 555");
        return;
    }

    let output = run_in(folder.path(), &["new", "demo"]);

    fs::set_permissions(folder.path(), fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        stderr(&output),
        "error: could not create `demo`: Permission denied (os error 13)\n"
    );
    assert!(names(folder.path()).is_empty());
}

// A project is written even when its next steps cannot be printed, and the error says so.
#[cfg(target_os = "linux")]
#[test]
fn next_steps_that_cannot_be_printed_are_an_error_after_the_project_is_written() {
    let folder = tempfile::tempdir().expect("a temporary folder");

    let output = cargo_artic()
        .args(["new", "demo"])
        .current_dir(folder.path())
        .stdout(common::full())
        .output()
        .expect("the binary runs");

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        stderr(&output),
        "error: `demo` was created, but its next steps could not be printed: \
         No space left on device (os error 28)\n"
    );
    assert!(folder.path().join("demo/Cargo.toml").is_file());
}

// A refused `new` still exits with failure when its error cannot be written, and does not panic.
#[cfg(target_os = "linux")]
#[test]
fn a_new_error_that_cannot_be_printed_still_fails() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    fs::create_dir(folder.path().join("demo")).unwrap();

    let output = cargo_artic()
        .args(["new", "demo"])
        .current_dir(folder.path())
        .stderr(common::full())
        .output()
        .expect("the binary runs");

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{}", stdout(&output));
}

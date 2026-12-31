use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn run_in(folder: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cargo-artic"))
        .args(args)
        .current_dir(folder)
        .output()
        .expect("the binary runs")
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("UTF-8 output")
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).expect("UTF-8 output")
}

fn names(folder: &Path) -> Vec<String> {
    let mut found: Vec<_> = fs::read_dir(folder)
        .expect("the folder reads")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    found.sort();
    found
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

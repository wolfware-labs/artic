use std::ffi::OsStr;
use std::process::{Command, Output};

const USAGE_HEAD: &str = "Usage: cargo artic <command>";

fn run(args: &[&OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cargo-artic"))
        .args(args)
        .output()
        .expect("the binary runs")
}

fn run_text(args: &[&str]) -> Output {
    let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    run(&args)
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("UTF-8 output")
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).expect("UTF-8 output")
}

// Run with no command, `cargo artic` prints its usage and exits successfully.
#[test]
fn prints_usage() {
    let output = run_text(&[]);

    assert!(output.status.success(), "{output:?}");
    let stdout = stdout(&output);
    assert!(stdout.starts_with(USAGE_HEAD), "{stdout}");
}

// The usage lists the one command that exists and none that do not.
#[test]
fn usage_lists_only_new() {
    let stdout = stdout(&run_text(&[]));

    assert!(stdout.contains("    new "), "{stdout}");
    for missing in ["check", "schema", "inspect", "ios", "android", "lsp"] {
        assert!(!stdout.contains(missing), "{missing} in {stdout}");
    }
    assert!(!stdout.contains("No commands"), "{stdout}");
}

// Every spelling of a request for help prints the usage on stdout, and `cargo` passes the
// subcommand's own name as the first argument.
#[test]
fn help_is_printed_for_each_spelling() {
    for args in [
        &["-h"][..],
        &["--help"],
        &["help"],
        &["artic"],
        &["artic", "help"],
        &["artic", "--help"],
    ] {
        let output = run_text(args);

        assert!(output.status.success(), "{args:?}: {output:?}");
        assert!(stdout(&output).starts_with(USAGE_HEAD), "{args:?}");
        assert!(output.stderr.is_empty(), "{args:?}: {}", stderr(&output));
    }
}

// An unknown command is an error on stderr, with the usage, and a failing exit code.
#[test]
fn an_unknown_command_is_refused() {
    let output = run_text(&["frobnicate"]);

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{}", stdout(&output));
    let stderr = stderr(&output);
    assert!(
        stderr.starts_with("error: unknown command `frobnicate`\n"),
        "{stderr}"
    );
    assert!(stderr.contains(USAGE_HEAD), "{stderr}");
}

// The leading `artic` that `cargo artic` passes is dropped once, so a command after it is read.
#[test]
fn the_leading_artic_is_dropped_once() {
    let output = run_text(&["artic", "frobnicate"]);

    assert!(
        stderr(&output).starts_with("error: unknown command `frobnicate`\n"),
        "{output:?}"
    );
    let output = run_text(&["artic", "artic"]);

    assert!(
        stderr(&output).starts_with("error: unknown command `artic`\n"),
        "{output:?}"
    );
}

// `new` without a name is an argument error, not a project.
#[test]
fn new_needs_a_name() {
    let output = run_text(&["new"]);

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = stderr(&output);
    assert!(
        stderr.starts_with("error: `new` needs a project name\n"),
        "{stderr}"
    );
    assert!(stderr.contains(USAGE_HEAD), "{stderr}");
}

// `new` takes one name; a second argument is refused.
#[test]
fn new_takes_one_name() {
    let output = run_text(&["new", "demo", "extra"]);

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        stderr(&output).starts_with("error: unexpected argument `extra`\n"),
        "{output:?}"
    );
}

// An argument that is not UTF-8 is refused before anything reads it as a name.
#[cfg(unix)]
#[test]
fn an_argument_that_is_not_utf8_is_refused() {
    use std::os::unix::ffi::OsStrExt;

    let name = OsStr::from_bytes(b"de\xffmo");
    let output = run(&[OsStr::new("new"), name]);

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        stderr(&output).starts_with("error: an argument is not valid UTF-8\n"),
        "{output:?}"
    );
}

//! `cargo artic`: project tooling for artic apps.

mod new;

use artic_core::error::Chain;
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "\
Usage: cargo artic <command>

Commands:
    new       Create a new artic app
";

/// What the arguments ask for.
#[derive(Debug)]
enum Command {
    Usage,
    New(String),
}

#[derive(Debug, thiserror::Error)]
enum ArgumentError {
    #[error("an argument is not valid UTF-8")]
    NotUtf8,
    #[error("unknown command `{}`", .0.escape_debug())]
    UnknownCommand(String),
    #[error("`new` needs a project name")]
    MissingName,
    #[error("unexpected argument `{}`", .0.escape_debug())]
    Unexpected(String),
}

#[derive(Debug, thiserror::Error)]
enum OutputError {
    #[error("could not print the usage")]
    Usage(#[source] io::Error),
    #[error("`{name}` was created, but its next steps could not be printed")]
    NextSteps {
        name: String,
        #[source]
        source: io::Error,
    },
}

/// Reads the arguments after the program's name. Cargo runs `cargo artic new demo` as
/// `cargo-artic artic new demo`, so one leading `artic` is dropped.
fn parse(args: impl Iterator<Item = OsString>) -> Result<Command, ArgumentError> {
    let words = args
        .map(OsString::into_string)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| ArgumentError::NotUtf8)?;
    let mut words = words.as_slice();
    if let [first, rest @ ..] = words
        && first == "artic"
    {
        words = rest;
    }
    match words {
        [] => Ok(Command::Usage),
        [help, ..] if matches!(help.as_str(), "-h" | "--help" | "help") => Ok(Command::Usage),
        [new, rest @ ..] if new == "new" => match rest {
            [] => Err(ArgumentError::MissingName),
            [name] => Ok(Command::New(name.clone())),
            [_, extra, ..] => Err(ArgumentError::Unexpected(extra.clone())),
        },
        [other, ..] => Err(ArgumentError::UnknownCommand(other.clone())),
    }
}

/// Writes `text` to the standard output and flushes it, so a failure shows here.
fn print(text: &str) -> io::Result<()> {
    let mut stdout = io::stdout();
    stdout.write_all(text.as_bytes())?;
    stdout.flush()
}

/// Writes each error on its own line, with its causes.
fn show(errors: &[&(dyn std::error::Error + 'static)], out: &mut impl Write) -> io::Result<()> {
    errors
        .iter()
        .try_for_each(|error| writeln!(out, "error: {}", Chain(*error)))
}

/// Shows the errors on the standard error and fails.
fn fail(errors: &[&(dyn std::error::Error + 'static)]) -> ExitCode {
    let _ = show(errors, &mut io::stderr());
    ExitCode::FAILURE
}

/// Writes what a failed `new` shows: the error that stopped it and, when the new folder could not
/// be removed, the folder left behind.
fn report_new(error: &new::NewError, out: &mut impl Write) -> io::Result<()> {
    show(&error.errors(), out)
}

/// Writes what a refused command line shows: the error and the usage.
fn report_arguments(error: &ArgumentError, out: &mut impl Write) -> io::Result<()> {
    show(&[error], out)?;
    writeln!(out, "\n{USAGE}")
}

fn main() -> ExitCode {
    match parse(std::env::args_os().skip(1)) {
        Ok(Command::Usage) => match print(USAGE) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => fail(&[&OutputError::Usage(error)]),
        },
        Ok(Command::New(name)) => {
            match new::create(Path::new("."), &name, env!("CARGO_PKG_VERSION")) {
                Ok(name) => match print(&new::next_steps(&name)) {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(source) => {
                        let name = name.package().to_owned();
                        fail(&[&OutputError::NextSteps { name, source }])
                    }
                },
                Err(error) => {
                    let _ = report_new(&error, &mut io::stderr());
                    ExitCode::FAILURE
                }
            }
        }
        Err(error) => {
            let _ = report_arguments(&error, &mut io::stderr());
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A write that failed and left its folder behind is reported as two errors in order, the write
    // with its cause and then the folder with the reason it stays.
    #[test]
    fn a_new_failure_that_left_a_folder_shows_both_errors() {
        let write = new::NewError::Write {
            path: "demo/a".into(),
            source: io::Error::other("denied"),
        };
        let error = new::failed("demo", write, Err(io::Error::other("busy")));
        let mut shown = Vec::new();

        report_new(&error, &mut shown).unwrap();

        assert_eq!(
            String::from_utf8(shown).unwrap(),
            "error: could not write `demo/a`: denied\n\
             error: `demo` is left behind, because it could not be removed: busy\n"
        );
    }

    // A refused command line shows its error, a blank line and the usage.
    #[test]
    fn an_argument_error_shows_the_error_and_the_usage() {
        let mut shown = Vec::new();

        report_arguments(&ArgumentError::MissingName, &mut shown).unwrap();

        assert_eq!(
            String::from_utf8(shown).unwrap(),
            format!("error: `new` needs a project name\n\n{USAGE}\n")
        );
    }

    // Any other failure is one line with its causes.
    #[test]
    fn a_new_failure_shows_one_error() {
        let error = new::NewError::Exists("demo".into());
        let mut shown = Vec::new();

        report_new(&error, &mut shown).unwrap();

        assert_eq!(
            String::from_utf8(shown).unwrap(),
            "error: destination `demo` already exists\n"
        );
    }
}

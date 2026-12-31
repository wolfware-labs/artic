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

/// Shows each error on its own line, with its causes, and fails.
fn fail(errors: &[&(dyn std::error::Error + 'static)]) -> ExitCode {
    for error in errors {
        eprintln!("error: {}", Chain(*error));
    }
    ExitCode::FAILURE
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
                Err(error) => fail(&error.errors()),
            }
        }
        Err(error) => {
            eprintln!("error: {}\n\n{USAGE}", Chain(&error));
            ExitCode::FAILURE
        }
    }
}

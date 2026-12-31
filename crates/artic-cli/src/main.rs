//! `cargo artic`: project tooling for artic apps.

mod new;

use artic_core::error::Chain;
use std::ffi::OsString;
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
    #[error("unknown command `{0}`")]
    UnknownCommand(String),
    #[error("`new` needs a project name")]
    MissingName,
    #[error("unexpected argument `{0}`")]
    Unexpected(String),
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

fn main() -> ExitCode {
    match parse(std::env::args_os().skip(1)) {
        Ok(Command::Usage) => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        Ok(Command::New(name)) => match new::ProjectName::parse(&name) {
            Ok(name) => {
                let files = new::project_files(&name, env!("CARGO_PKG_VERSION"));
                eprintln!(
                    "error: `new {}` would write {} files, but writing is not implemented yet",
                    name.package(),
                    files.len()
                );
                ExitCode::FAILURE
            }
            Err(error) => {
                eprintln!("error: {}", Chain(&error));
                ExitCode::FAILURE
            }
        },
        Err(error) => {
            eprintln!("error: {}\n\n{USAGE}", Chain(&error));
            ExitCode::FAILURE
        }
    }
}

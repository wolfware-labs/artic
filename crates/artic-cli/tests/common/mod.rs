//! What the binary's tests share: a run's output as text and the files it wrote.
#![allow(dead_code, reason = "each test binary uses part of it")]

pub mod files;

use std::process::{Command, Output};

/// A command that runs the `cargo-artic` binary under test.
pub fn cargo_artic() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cargo-artic"))
}

/// `/dev/full`, opened for writing: whatever is written to it fails with "No space left on device".
#[cfg(target_os = "linux")]
pub fn full() -> std::fs::File {
    std::fs::File::options()
        .write(true)
        .open("/dev/full")
        .expect("/dev/full opens")
}

/// A run's standard output.
pub fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("UTF-8 output")
}

/// A run's standard error.
pub fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).expect("UTF-8 output")
}

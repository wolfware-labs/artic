//! What the binary's tests share: a run's output as text and the files it wrote.
#![allow(dead_code, reason = "each test binary uses part of it")]

pub mod files;

use std::process::Output;

/// A run's standard output.
pub fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("UTF-8 output")
}

/// A run's standard error.
pub fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).expect("UTF-8 output")
}

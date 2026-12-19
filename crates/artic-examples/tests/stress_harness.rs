#![cfg(target_os = "linux")]

use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// Runs the harness with a short deadline and returns the reason it failed.
fn failure(command: &mut Command) -> String {
    let start = Instant::now();
    let timeout = Duration::from_secs(30);
    let mut child = command
        .args(["--runs", "3"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("stress harness");
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() >= timeout {
            let _ = child.kill();
            child.wait().unwrap();
            panic!("the harness did not report the failure in time");
        }
        thread::sleep(Duration::from_millis(10));
    }
    let output = child.wait_with_output().unwrap();
    assert!(start.elapsed() < timeout);
    assert_eq!(output.status.code(), Some(1));
    String::from_utf8(output.stderr).unwrap()
}

// An invalid driver setting fails before the harness can start a child.
#[cfg(unix)]
#[test]
fn invalid_driver_setting() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let mut command = Command::new(env!("CARGO_BIN_EXE_stress"));
    command.env("WGPU_POWER_PREF", OsString::from_vec(vec![0xff]));
    let log = failure(&mut command);
    assert!(log.contains("invalid text in WGPU_POWER_PREF"), "{log}");
}

// The prime child exits promptly when no display is available.
#[test]
fn no_display() {
    let mut command = Command::new(env!("CARGO_BIN_EXE_stress"));
    command
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("WAYLAND_SOCKET");
    let log = failure(&mut command);
    assert!(
        log.contains("run 0: child exited with exit status: 1"),
        "{log}"
    );
}

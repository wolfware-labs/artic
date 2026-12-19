#![cfg(target_os = "linux")]

#[path = "../benches/common/mod.rs"]
mod common;

use common::{Display, SAMPLES, configure, matches_client, prepare, wait_for_fill, warm};
use std::ffi::OsStr;
use std::io;
use std::process::Command;
use std::time::Duration;

// Every child uses the same driver. Only the cold child disables shader caches.
#[test]
fn child_environment() {
    for cold in [false, true] {
        let mut command = Command::new("minimal-window");
        let driver = [Some("vulkan".into()), None, Some("adapter".into()), None];
        configure(&mut command, &driver, cold);
        for (key, value) in [
            ("WAYLAND_DISPLAY", None),
            ("WGPU_BACKEND", Some("vulkan")),
            ("WGPU_POWER_PREF", None),
            ("WGPU_ADAPTER_NAME", Some("adapter")),
            ("VK_LOADER_DRIVERS_SELECT", None),
            (
                "MESA_SHADER_CACHE_DISABLE",
                if cold { Some("true") } else { None },
            ),
            (
                "__GL_SHADER_DISK_CACHE",
                if cold { Some("0") } else { None },
            ),
        ] {
            let setting = command.get_envs().find(|(name, _)| name == &key);
            assert_eq!(setting, Some((OsStr::new(key), value.map(OsStr::new))));
        }
    }
}

// A frame, a hidden window and a different process with a matching title all lose.
#[test]
fn only_the_mapped_child_matches() {
    let title = b"Artic startup 37";
    assert!(!matches_client(37, None, title, true));
    assert!(!matches_client(37, Some(38), title, true));
    assert!(!matches_client(37, Some(37), title, false));
    assert!(!matches_client(37, Some(37), b"Artic startup 370", true));
    assert!(matches_client(37, Some(37), title, true));
}

/// Starts a child that stays alive while the test simulates a window.
fn sleeper() -> std::process::Child {
    Command::new("sleep").arg("60").spawn().unwrap()
}

// A missing window and the unpainted frame do not count. Stop at the first green pixel.
#[test]
fn first_fill_ends_the_interval() {
    let mut child = sleeper();
    let pid = child.id();
    let mut frames = [None, Some([0, 0, 0]), Some([0, 255, 0])].into_iter();
    let elapsed = std::cell::Cell::new(Duration::ZERO);
    let time = wait_for_fill(
        &mut child,
        || elapsed.get(),
        |id| {
            assert_eq!(id, pid);
            elapsed.set(elapsed.get() + Duration::from_millis(2));
            Ok(frames.next().unwrap().map(|rgb| (91, rgb)))
        },
        |window, process| {
            assert_eq!(window, 91);
            assert_eq!(process.id(), pid);
            elapsed.set(Duration::from_secs(1));
            Ok(())
        },
    );
    assert_eq!(time.unwrap(), Duration::from_millis(6));
    assert_eq!(elapsed.get(), Duration::from_secs(1));
    assert!(child.try_wait().unwrap().is_some());
}

// A stalled or broken probe leaves no child behind.
#[test]
fn failures_reap_the_child() {
    for timeout in [false, true] {
        let mut child = sleeper();
        let mut clock = [Duration::ZERO, Duration::from_secs(120)].into_iter();
        let error = wait_for_fill(
            &mut child,
            || clock.next().unwrap(),
            |_| {
                if timeout {
                    Ok(None)
                } else {
                    Err(io::ErrorKind::InvalidData.into())
                }
            },
            |_, _| panic!("no window to close"),
        )
        .unwrap_err();
        let expected = if timeout {
            io::ErrorKind::TimedOut
        } else {
            io::ErrorKind::InvalidData
        };
        assert_eq!(error.kind(), expected);
        assert!(child.try_wait().unwrap().is_some());
    }
}

// Even a successful exit before presentation fails the measurement.
#[test]
fn early_exit() {
    let mut child = Command::new("true").spawn().unwrap();
    assert!(child.wait().unwrap().success());
    let error = wait_for_fill(
        &mut child,
        || Duration::ZERO,
        |_| panic!("child exited"),
        |_, _| panic!("no window to close"),
    );
    assert!(error.unwrap_err().to_string().contains("exited"));
}

// An X11 read that returns after the deadline is still a timeout.
#[test]
fn a_late_frame_is_not_a_sample() {
    let mut child = sleeper();
    let mut clock = [Duration::ZERO, Duration::from_secs(61)].into_iter();
    let result = wait_for_fill(
        &mut child,
        || clock.next().unwrap(),
        |_| Ok(Some((91, [0, 255, 0]))),
        |_, _| panic!("the deadline passed"),
    );
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
    assert!(child.try_wait().unwrap().is_some());
}

// Check both display policies without changing other tests' environment.
#[test]
fn missing_display() {
    if std::env::var_os("ARTIC_TEST_NO_DISPLAY").is_some() {
        assert!(Display::connect().is_none());
        return;
    }
    for required in [false, true] {
        let mut test = Command::new(std::env::current_exe().unwrap());
        test.args(["--exact", "missing_display", "--nocapture"])
            .env("ARTIC_TEST_NO_DISPLAY", "1")
            .env_remove("DISPLAY")
            .env_remove("ARTIC_REQUIRE_DISPLAY");
        if required {
            test.env("ARTIC_REQUIRE_DISPLAY", "1");
        }
        let output = test.output().unwrap();
        assert_eq!(output.status.success(), !required);
        let message = if required {
            "ARTIC_REQUIRE_DISPLAY=1"
        } else {
            "skipped"
        };
        assert!(String::from_utf8_lossy(&output.stderr).contains(message));
    }
}

// The full run primes once, times the cold launch, then warms up before ten samples.
#[test]
fn launch_order() {
    assert_eq!(SAMPLES, 10);
    for test in [false, true] {
        let mut order = Vec::new();
        let mut launch = |cold| {
            order.push(cold);
            Duration::from_millis(order.len() as u64)
        };
        let cold = prepare(test, &mut launch);
        assert_eq!(
            cold,
            if test {
                None
            } else {
                Some(Duration::from_millis(2))
            }
        );
        for _ in 0..if test { 1 } else { 1 + SAMPLES } {
            warm(1, &mut launch);
        }
        if test {
            assert_eq!(order, [false]);
        } else {
            let mut expected = [false; 13];
            expected[1] = true;
            assert_eq!(order, expected);
        }
    }
}

// A batch would hide the startup time of each individual child.
#[test]
#[should_panic(expected = "one launch")]
fn rejects_batched_iterations() {
    warm(2, &mut |_| Duration::ZERO);
}

// The generated entry opens a solid green window on the X server.
#[test]
fn minimal_window() {
    if let Some(display) = Display::connect() {
        display
            .launch_once(env!("CARGO_BIN_EXE_minimal-window"), false)
            .unwrap();
    }
}

// Runs the real stress window with a harness PID that no longer exists. The child needs
// an X server and a usable adapter. It must exit within 30 seconds of starting.

mod common;

use artic::Report;
use std::io;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(30);

fn main() -> Result<(), Report> {
    if !common::x11() || common::renderer().is_none() {
        return Ok(());
    }

    let mut harness = Command::new("true").spawn()?;
    assert!(harness.wait()?.success());
    let mut child = Command::new(env!("CARGO_BIN_EXE_stress"))
        .arg("--child")
        .arg(harness.id().to_string())
        .env_remove("WAYLAND_DISPLAY")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let stderr = child.stderr.take().expect("piped child errors");
    let reader = thread::spawn(move || io::read_to_string(stderr));
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() >= TIMEOUT {
            let _ = child.kill();
            child.wait()?;
            panic!("the stress child outlived its harness");
        }
        thread::sleep(Duration::from_millis(10));
    };
    let log = reader.join().expect("the error reader finished")?;
    eprint!("{log}");
    assert!(
        !status.success(),
        "the stress child succeeded without a harness"
    );
    assert!(log.contains("stress: the harness exited"), "{log}");
    Ok(())
}

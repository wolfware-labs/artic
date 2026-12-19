use std::process::Command;

// The generated main reports a construction error and its cause before opening a display.
#[test]
fn a_failed_app_prints_the_chain() {
    let output = Command::new(env!("CARGO_BIN_EXE_failed-app"))
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .expect("the failure example starts");

    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(
        output.stderr,
        b"Error: could not build the app: missing settings\n"
    );
}

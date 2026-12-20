// Run with `cargo run -p artic-launch-fixture-app --example launch`.
// CI sets ARTIC_LAUNCH_SECONDS to close the example after a few seconds.

use artic::element::{Application, Surface};

#[artic_launch::main]
fn app() -> Result<artic::App, artic::Report> {
    artic_examples::exit_after("ARTIC_LAUNCH_SECONDS")?;
    Ok(artic::App::new(|tree| {
        let surface = Surface::new().title("Launch").build(tree);
        Application::new().surfaces([surface]).build(tree)
    }))
}

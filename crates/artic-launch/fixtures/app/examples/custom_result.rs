use artic_launch_fixture_app::Failure;

#[artic_launch::main]
fn app() -> Result<artic::App, Failure> {
    Ok(artic_launch_fixture_app::app())
}

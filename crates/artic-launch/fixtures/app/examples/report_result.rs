#[artic_launch::main]
fn app() -> Result<artic::App, artic::Report> {
    Ok(artic_launch_fixture_app::app())
}

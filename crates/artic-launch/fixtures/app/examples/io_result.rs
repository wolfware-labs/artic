#[artic_launch::main]
fn app() -> Result<artic::App, std::io::Error> {
    Ok(artic_launch_fixture_app::app())
}

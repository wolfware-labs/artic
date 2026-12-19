use artic::App;

type Built = Result<App, std::io::Error>;

#[artic_launch::main]
fn app() -> Built {
    Ok(artic_launch_fixture_app::app())
}

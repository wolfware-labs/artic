// A construction failure that the launcher must report without opening a window.

use artic_launch_fixture_app::Failure;

#[artic_launch::main]
fn app() -> Result<artic::App, Failure> {
    Err(Failure(std::io::Error::other("missing settings")))
}

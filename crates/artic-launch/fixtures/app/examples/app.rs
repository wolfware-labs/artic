#![deny(non_snake_case)]

#[artic_launch::main]
#[allow(non_snake_case)]
pub fn makeApp() -> artic::App {
    artic_launch_fixture_app::app()
}

const _: fn() -> artic::App = makeApp;

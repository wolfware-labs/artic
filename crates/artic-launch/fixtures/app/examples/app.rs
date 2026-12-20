#![deny(non_snake_case)]

#[artic_launch::main]
#[allow(
    non_snake_case,
    reason = "the example checks that the entry attribute keeps the caller's lint attributes"
)]
pub fn makeApp() -> artic::App {
    artic_launch_fixture_app::app()
}

const _: fn() -> artic::App = makeApp;

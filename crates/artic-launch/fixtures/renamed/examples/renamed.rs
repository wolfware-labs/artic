#[desktop::main]
fn app() -> artic::App {
    artic::App::new(|tree| artic::element::Application::new().build(tree))
}

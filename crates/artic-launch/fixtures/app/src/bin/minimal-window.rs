use artic::controls::Border;
use artic::element::{Application, Surface};
use artic::render::Color;

#[artic_launch::main]
fn app() -> artic::App {
    artic::App::new(|tree| {
        let fill = Border::new().background(Color::rgb(0, 255, 0)).build(tree);
        let surface = Surface::new()
            .title(format!("Artic startup {}", std::process::id()))
            .child(fill)
            .build(tree);
        Application::new().surfaces([surface]).build(tree)
    })
}

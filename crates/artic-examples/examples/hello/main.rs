// Hello world runs HelloApp from app.xaml through the desktop launcher.
// CI sets ARTIC_HELLO_SECONDS to start a shutdown timer before opening the window.
//
// Run with `cargo run -p artic-examples --example hello`.

mod app;

use artic::Report;

/// The app every launcher of it runs.
fn app() -> artic::App {
    artic::App::new(app::HelloApp::create)
}

fn main() -> Result<(), Report> {
    artic_examples::exit_after("ARTIC_HELLO_SECONDS")?;
    artic_launch::run(app())
}

#[cfg(test)]
mod tests {
    use super::*;
    use artic::UiTree;
    use artic::controls::{Border, StackPanel, TextBlock};
    use artic::core::tree::TreeKind;
    use artic::element::Surface;

    // The app is one window titled "Hello", holding a border around a panel of the greeting's
    // lines.
    #[test]
    fn hello_view_tree_shape() {
        let mut tree = UiTree::new();
        let app = app::HelloApp::create(&mut tree);
        let children = |node| tree.children(TreeKind::Logical, node).collect::<Vec<_>>();

        let [surface] = children(app.id())[..] else {
            panic!("the app holds one surface");
        };
        assert_eq!(
            tree.get_as::<Surface>(surface)
                .expect("a surface")
                .title
                .get(),
            "Hello"
        );
        let [border] = children(surface)[..] else {
            panic!("the surface holds one child");
        };
        assert!(tree.get_as::<Border>(border).is_some());
        let [panel] = children(border)[..] else {
            panic!("the border holds one child");
        };
        assert!(tree.get_as::<StackPanel>(panel).is_some());
        let lines: Vec<String> = children(panel)
            .into_iter()
            .map(|node| {
                tree.get_as::<TextBlock>(node)
                    .expect("a text block")
                    .text
                    .get()
            })
            .collect();
        assert_eq!(
            lines,
            [
                "Hello from artic",
                "A view written in XAML, with its code in Rust"
            ]
        );
    }
}

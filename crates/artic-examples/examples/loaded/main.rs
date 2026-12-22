// Run with `cargo run --release -p artic-examples --features xaml-runtime --example loaded`.
// The first argument after `--` selects a view file. Relative paths start in the current
// directory. Without an argument the app reads view.xaml beside this source file.
// The app ignores later arguments.

use artic::controls::{Border, TextBlock};
use artic::element::{Application, Surface};
use artic::render::Color;
use artic::view::SourceMap;
use artic::xaml::{Loader, namespaces};
use artic::{Handle, Report, UiTree};
use std::path::PathBuf;

/// The folder holding the example's views.
const VIEWS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/loaded");

/// The view to load when the caller passes no path.
fn default_view() -> PathBuf {
    PathBuf::from(VIEWS).join("view.xaml")
}

fn main() -> Result<(), Report> {
    let path = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(default_view);
    let build = read_view(Loader::new(namespaces())?, path);
    let app = artic::App::new(move |tree| {
        let (root, problem) = build(tree);
        if let Some(problem) = problem {
            eprintln!("{problem}");
        }
        root
    });
    artic_launch::run(app)
}

/// Reads the file now and returns the function that builds the app when its tree is ready.
fn read_view(
    loader: Loader,
    path: PathBuf,
) -> impl FnOnce(&mut UiTree) -> (Handle<Application>, Option<String>) {
    let mut sources = SourceMap::new();
    let file = loader.read_file(&mut sources, path);
    move |tree| {
        let problem = match file.and_then(|id| loader.load(tree, &sources, id)) {
            Ok(view) => {
                if let Some(app) = tree.handle::<Application>(view.root) {
                    return (app, None);
                }
                tree.free(view.root);
                "The root of the view must be an Application.".to_owned()
            }
            Err(errors) => errors.render(&sources),
        };
        let message = TextBlock::new().text("The view did not load.").build(tree);
        let border = Border::new()
            .padding(24.0)
            .background(Color::rgb(244, 246, 248))
            .child(message)
            .build(tree);
        let window = Surface::new().title("View error").child(border).build(tree);
        let app = Application::new().surfaces([window]).build(tree);
        (app, Some(problem))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use artic::NodeId;
    use artic::controls::StackPanel;
    use artic::core::tree::TreeKind;

    /// Builds the example and returns its one surface with any reported problem.
    fn surface(tree: &mut UiTree, path: PathBuf) -> (NodeId, Option<String>) {
        let loader = Loader::new(namespaces()).expect("no duplicate types");
        let build = read_view(loader, path);
        let (app, problem) = build(tree);
        let [surface] = children(tree, app.id())[..] else {
            panic!("one window");
        };
        (surface, problem)
    }

    /// The logical children of a node in the order the view lists them.
    fn children(tree: &UiTree, node: NodeId) -> Vec<NodeId> {
        tree.children(TreeKind::Logical, node).collect()
    }

    // The shipped view loads the same greeting as the compiled hello example.
    #[test]
    fn loaded_view_tree_shape() {
        let mut tree = UiTree::new();
        let (surface, problem) = surface(&mut tree, default_view());
        assert_eq!(problem, None);
        let window = tree.get_as::<Surface>(surface).expect("a surface");
        assert_eq!(window.title.get(), "Hello");
        let [border] = children(&tree, surface)[..] else {
            panic!("one child of the surface");
        };
        assert!(tree.get_as::<Border>(border).is_some());
        let [panel] = children(&tree, border)[..] else {
            panic!("one child of the border");
        };
        assert!(tree.get_as::<StackPanel>(panel).is_some());
        let lines: Vec<_> = children(&tree, panel)
            .into_iter()
            .map(|node| tree.get_as::<TextBlock>(node).expect("a line").text.get())
            .collect();
        assert_eq!(
            lines,
            [
                "Hello from artic",
                "A view written in XAML, with its code in Rust"
            ]
        );
    }

    /// A failed load leaves only the fallback window and its message.
    fn assert_fallback(name: &str) -> String {
        let mut tree = UiTree::new();
        let (surface, problem) = surface(&mut tree, PathBuf::from(VIEWS).join(name));
        let problem = problem.expect("a diagnostic");
        assert!(tree.get_as::<Surface>(surface).is_some());
        let [border] = children(&tree, surface)[..] else {
            panic!("one background for the message");
        };
        let background = tree
            .get_as::<Border>(border)
            .expect("a border")
            .background
            .get();
        assert_eq!(background, Some(Color::rgb(244, 246, 248).into()));
        let [message] = children(&tree, border)[..] else {
            panic!("one fallback message");
        };
        let block = tree.get_as::<TextBlock>(message).expect("a text block");
        assert_eq!(block.text.get(), "The view did not load.");
        assert_eq!(tree.len(), 4);
        problem
    }

    // A missing file reports the read error and shows the fallback.
    #[test]
    fn missing_view_shows_the_fallback() {
        let problem = assert_fallback("missing.xaml");
        assert!(
            problem.contains("missing.xaml:1:1: error: the view can't be read:"),
            "{problem}"
        );
    }

    // An unknown element reports the type error and shows the fallback.
    #[test]
    fn unknown_element_shows_the_fallback() {
        let problem = assert_fallback("unknown.xaml");
        assert!(
            problem.contains("unknown.xaml:3:6: error: no type `Gizmo`"),
            "{problem}"
        );
    }

    // A valid view with the wrong root leaves only the fallback window.
    #[test]
    fn wrong_root_shows_the_fallback() {
        assert_eq!(
            assert_fallback("wrong_root.xaml"),
            "The root of the view must be an Application."
        );
    }
}

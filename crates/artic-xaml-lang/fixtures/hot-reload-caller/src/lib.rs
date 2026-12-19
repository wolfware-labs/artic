//! Build this app alone to check that the facade exports `hot_reload!` with only `xaml`.

use artic::element::Application;
use artic::xaml::{hot_reload, namespaces};
use artic::{App, Handle, UiTree};

/// An app that registers a callback for view changes.
#[must_use]
pub fn app() -> App {
    App::new(build)
}

/// Registers the callback and builds the root.
fn build(tree: &mut UiTree) -> Handle<Application> {
    hot_reload!(namespaces(), |_tree, _reload| {});
    Application::new().build(tree)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The app builds just its root whether hot reload runs or not.
    #[test]
    fn build_makes_the_application() {
        let mut tree = UiTree::new();
        let root = build(&mut tree);
        assert_eq!(tree.len(), 1);
        assert!(tree.contains(root.id()));
        drop(app());
    }
}

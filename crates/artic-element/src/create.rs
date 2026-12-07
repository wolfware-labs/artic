//! What a code type's generated `create` calls to build its view.

use crate::ElementKind;
use artic_core::tree::{Handle, UiTree};
use artic_registry::UiType;

/// Builds the view of the code type `T` in `tree` with its compiled `build`. The facade's own
/// `create_view`, which shadows this one, is where a view that reloads can be built another way,
/// asked for by `T` alone.
#[inline]
pub fn create_view<T: ElementKind + UiType>(
    tree: &mut UiTree,
    build: fn(&mut UiTree) -> Handle<T>,
) -> Handle<T> {
    build(tree)
}

#[cfg(test)]
mod tests {
    use crate::__private::create_view;
    use crate::Application;
    use artic_core::tree::{Handle, UiTree};

    /// A compiled view's `build`: one `Application`.
    fn build_application(tree: &mut UiTree) -> Handle<Application> {
        tree.alloc_typed(Application::default())
    }

    // The view is built by its compiled `build`.
    #[test]
    fn create_view_builds_with_the_compiled_build() {
        let mut tree = UiTree::new();

        let handle = create_view(&mut tree, build_application);

        assert!(tree.get_as::<Application>(handle.id()).is_some());
        assert_eq!(tree.len(), 1);
    }
}

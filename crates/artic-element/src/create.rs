//! What a code type's generated `create` calls to build its view.

use crate::ElementKind;
use artic_core::tree::{Handle, UiTree};

/// Builds a code type's view in `tree` with its compiled `build`. The view's source file, from
/// [`view_file!`](crate::__view_file), goes unused here; the facade's own `create_view`, which
/// shadows this one, is where reloading views can read it.
#[inline]
pub fn create_view<T: ElementKind>(tree: &mut UiTree, _file: &str, build: fn(&mut UiTree) -> Handle<T>) -> Handle<T> {
  build(tree)
}

/// The source file of the view at `$view`, a path in the crate, for [`create_view`]: always empty
/// here, so a build holds no path of the machine it was built on.
#[doc(hidden)]
#[macro_export]
macro_rules! __view_file {
  ($view:literal) => {
    ""
  };
}

#[cfg(test)]
mod tests {
  use crate::__private::{create_view, view_file};
  use crate::Application;
  use artic_core::tree::{Handle, UiTree};

  /// A compiled view's `build`: one `Application`.
  fn build_application(tree: &mut UiTree) -> Handle<Application> {
    tree.alloc_typed(Application::default())
  }

  // The view is built by its compiled `build`, whatever its file.
  #[test]
  fn create_view_builds_with_the_compiled_build() {
    let mut tree = UiTree::new();

    let handle = create_view(&mut tree, "src/views/app.ui", build_application);

    assert!(tree.get_as::<Application>(handle.id()).is_some());
    assert_eq!(tree.len(), 1);
  }

  // A view's file is empty here, so generated code holds no build path.
  #[test]
  fn view_file_is_empty() {
    assert_eq!(view_file!("src/views/app.ui"), "");
  }
}

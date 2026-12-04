// A release build with the facade's hot reload on holds no path of the machine it was built on:
// `hot_reload!` doesn't start watching the compiled views folder, and a code type's `create` names
// no source file. Run it with `cargo test --release -p artic -p artic-xaml-compiler-fixture-app
// --test release`, where the facade's dev-dependency on itself turns the feature on, and again with
// `--profile release-o0` in place of `--release`: at opt-level 3 the optimizer deletes the folder's
// string even when `hot_reload!`'s gate is gone, so only that run catches it.

#![cfg(not(debug_assertions))]

use artic::prelude::UiTree;
use artic_xaml_compiler_fixture_app::views::login::LoginView;
use std::hint::black_box;

// The test binary holds neither the views folder `hot_reload!` would watch nor a view's source
// path, which share the folder's absolute path, and the login view builds compiled.
#[test]
fn a_release_build_holds_no_views_path() {
  let mut tree = UiTree::new();
  artic::xaml::hot_reload!(artic::xaml::namespaces(), |_tree, _reload| {});

  black_box(LoginView::create(&mut tree));

  assert_eq!(tree.len(), 5);
  let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets the crate's folder");
  let views = format!("{manifest}/src/views");
  let binary = std::fs::read(std::env::current_exe().expect("the test binary")).expect("its bytes");
  assert!(
    !binary.windows(views.len()).any(|window| window == views.as_bytes()),
    "the release binary holds {views}"
  );
}

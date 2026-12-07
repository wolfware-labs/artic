// A release build with the facade's hot reload on holds no path of the machine it was built on:
// `hot_reload!`'s `cfg(debug_assertions)` pair keeps the compiled views folder out of the binary,
// and the macro starts no watching of it. A code type's `create` names no file, so the folder is
// the one path there is to keep out. Run it with `cargo test --release -p
// artic-xaml-compiler-fixture-app --test release`, where the app's default `hot-reload` feature
// turns the facade's on, and again with `--profile release-o0` in place of `--release`: at
// opt-level 3 the optimizer deletes the folder's string even when `hot_reload!`'s gate is gone, so
// only that run catches it. With `--no-default-features --features artic/xaml-hot-reload` the
// facade builds without `testing`, and the login view builds through hot reload's release stand-in,
// which no other test runs.

#![cfg(not(debug_assertions))]

use artic::prelude::UiTree;
use artic_xaml_compiler_fixture_app::views::login::LoginView;
use std::hint::black_box;

// The test binary doesn't hold the views folder `hot_reload!` would watch, and the login view
// builds compiled.
#[test]
fn a_release_build_holds_no_views_path() {
    let mut tree = UiTree::new();
    artic::xaml::hot_reload!(artic::xaml::namespaces(), |_tree, _reload| {});

    black_box(LoginView::create(&mut tree));

    assert_eq!(tree.len(), 5);
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets the crate's folder");
    let views = format!("{manifest}/src/views");
    let binary =
        std::fs::read(std::env::current_exe().expect("the test binary")).expect("its bytes");
    assert!(
        !binary
            .windows(views.len())
            .any(|window| window == views.as_bytes()),
        "the release binary holds {views}"
    );
}

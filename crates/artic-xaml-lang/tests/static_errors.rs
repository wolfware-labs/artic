//! Static item errors in a real app's build script.

mod common;

use common::app::App;
use std::fs;

/// Builds an app that names `path` in its view and returns Cargo's diagnostics.
fn errors(package: &str, path: &str) -> String {
    let app = App::new(package, "", "src/views");
    fs::write(
        app.dir.join("src/main.rs"),
        "#[artic::ui_static]\npub const WIDE: f32 = 24.0;\nfn main() {}\n",
    )
    .expect("the app's main");
    fs::write(
        app.dir.join("src/views/card.xaml"),
        format!(
            r#"<Border xmlns="https://artic.rs/ui" xmlns:x="https://artic.rs/markup"
        Width="{{x:Static {path}}}"/>"#
        ),
    )
    .expect("the view");
    let output = app.cargo(&["check", "--quiet", "--color=never"]);
    assert!(!output.status.success(), "{path} built");
    let stderr = app.stderr(&output);
    let error = format!("src/views/card.xaml:2:16: error: no `#[ui_static]` item `{path}`");
    assert!(stderr.contains(&error), "missing {error:?} in {stderr}");
    assert!(stderr.contains("unknown static item"), "{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
    stderr
}

// A missing item names the attribute to add and how to link the crate.
#[test]
fn unregistered_item_gets_the_attribute_and_link_hints() {
    let stderr = errors("static-unknown", "controls::WIDE");
    let help = "mark it `#[ui_static]`, or `#[ui_static(expose)]` for a file loaded at run time; \
                if it is already marked, its crate must be linked where the view is read: \
                name the crate once with `use <crate> as _;` in the app for a file it loads, \
                or in `build.rs` for a compiled view, which also needs the crate in \
                `[build-dependencies]`";
    assert!(stderr.contains(help), "{stderr}");
    assert!(
        !stderr.contains("doesn't exist yet when its build script runs"),
        "{stderr}"
    );
}

// An app's own registered item is unavailable when that app's build script runs.
#[test]
fn app_item_gets_the_build_dependency_hint() {
    let stderr = errors("static-app", "static_app::WIDE");
    let help = "an item defined in `static_app` doesn't exist yet when its build script runs: \
                move `WIDE` to a library crate and add that crate to `[build-dependencies]`";
    assert!(stderr.contains(help), "{stderr}");
    assert!(!stderr.contains("where the view is read"), "{stderr}");
}

//! Source to tree through the runtime loader with the real controls linked in. A load that succeeds
//! is freed, and one that fails must leave the tree empty and report at most the capped number of
//! problems.

#![no_main]

use artic::UiTree;
use artic::xaml::{Limits, Loader, namespaces};
use artic_diagnostics::SourceMap;
use artic_fuzz::{render, view_text};
use libfuzzer_sys::fuzz_target;
use std::sync::OnceLock;

/// A view the loader must build from the registered controls.
const KNOWN_VIEW: &str =
    r#"<Border xmlns="https://artic.rs/ui"><TextBlock>Ready</TextBlock></Border>"#;

/// Loads `text` into a fresh tree and frees what loaded. Returns whether the view loaded.
///
/// # Panics
///
/// When a failed load leaves a node in the tree, reports more problems than the cap and its
/// summary, or a freed view leaves a node behind.
fn load(loader: &Loader, text: &str) -> bool {
    let mut sources = SourceMap::new();
    let file = sources.add("view.xaml", text);
    let mut tree = UiTree::new();
    let loaded = match loader.load(&mut tree, &sources, file) {
        Ok(view) => {
            assert!(tree.contains(view.root));
            tree.free(view.root);
            true
        }
        Err(errors) => {
            assert!(tree.is_empty());
            assert!(errors.len() <= Limits::default().max_errors() + 1);
            render(&errors, &sources);
            false
        }
    };
    assert!(tree.is_empty());
    loaded
}

/// The loader every input goes through, built once as an app does. It loads [`KNOWN_VIEW`] first,
/// so a link-time registry that comes up empty fails every run instead of fuzzing only the parser.
///
/// # Panics
///
/// When the registry cannot be built or the known view does not load.
fn loader() -> &'static Loader {
    static LOADER: OnceLock<Loader> = OnceLock::new();
    LOADER.get_or_init(|| {
        let loader = Loader::new(namespaces()).expect("registered types");
        assert!(load(&loader, KNOWN_VIEW), "the registry holds no controls");
        loader
    })
}

fuzz_target!(|data: &[u8]| {
    if let Some(text) = view_text(data) {
        load(loader(), text);
    }
});

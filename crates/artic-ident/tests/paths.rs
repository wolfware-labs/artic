//! Rust paths as accepted for generated code.

use artic_ident::{PathRules, path_refusal};

// A crate and its items, including raw and Unicode names, can be written as absolute paths.
#[test]
fn accepted_paths_parse_as_absolute_rust_paths() {
    for (path, raw) in [
        ("app", false),
        ("my_app::views", false),
        ("app::étage::LARGE", true),
        ("app::r#type::r#static", true),
    ] {
        let rules = PathRules {
            min_segments: if raw { 2 } else { 1 },
            raw,
        };
        assert_eq!(path_refusal(path, rules), None, "{path}");
        let parsed = syn::parse_str::<syn::Path>(&format!("::{path}")).expect("a Rust path");
        assert_eq!(parsed.segments.len(), path.split("::").count());
    }
}

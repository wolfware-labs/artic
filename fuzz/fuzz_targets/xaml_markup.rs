//! The markup extension parser. It is private to the crate, so the input becomes the value of one
//! attribute of a fixed root and goes through the public parser: every value that decodes to text
//! starting with `{` reaches it.

#![no_main]

use artic_fuzz::{parse_view, view_text};
use libfuzzer_sys::fuzz_target;

/// The document the markup parser sees: `value` as the `Tag` attribute of a root element, with the
/// three characters that would end or break the attribute written as entities, which the parser
/// decodes back to the value itself.
fn wrap(value: &str) -> String {
    let value = value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;");
    format!(r#"<Border xmlns="https://artic.rs/ui" Tag="{value}"/>"#)
}

fuzz_target!(|data: &[u8]| {
    if let Some(value) = view_text(data) {
        parse_view(&wrap(value));
    }
});

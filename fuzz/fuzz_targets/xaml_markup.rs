//! The markup extension parser. It is private to the crate, so the input becomes the value of one
//! attribute of a fixed root and goes through the public parser: every value that decodes to text
//! starting with `{` reaches it.

#![no_main]

use artic_fuzz::{markup_view, parse_view, view_text};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Some(value) = view_text(data) {
        parse_view(&markup_view(value));
    }
});

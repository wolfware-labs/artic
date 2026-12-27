//! Bytes to infoset through the public parser, and the rendering of what it reports.

#![no_main]

use artic_fuzz::{parse_view, view_text};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Some(text) = view_text(data) {
        parse_view(text);
    }
});

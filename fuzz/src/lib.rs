//! The steps the fuzz targets share: reading input bytes as a view, parsing a view, and rendering
//! the diagnostics that come back, so the renderer sees the parser's own spans.

use artic_diagnostics::{Diagnostics, SourceMap};
use std::hint::black_box;

/// The text of one view in `data`, or `None` when it is not UTF-8: every entry point takes `&str`,
/// so the product never receives such bytes.
pub fn view_text(data: &[u8]) -> Option<&str> {
    std::str::from_utf8(data).ok()
}

/// Renders every diagnostic against `sources`, which cuts each source line to a window around its
/// labels.
pub fn render(errors: &Diagnostics, sources: &SourceMap) {
    black_box(errors.render(sources));
}

/// Parses `text` as one view with the default limits, and renders what the parser reports.
pub fn parse_view(text: &str) {
    let mut sources = SourceMap::new();
    let file = sources.add("view.xaml", text);
    match artic_xaml::parse(&sources, file) {
        Ok(document) => {
            black_box(document);
        }
        Err(errors) => render(&errors, &sources),
    }
}

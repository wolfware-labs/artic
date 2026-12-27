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

/// The document the markup parser sees: `value` as the `Tag` attribute of a root element that
/// declares the `x` prefix. The characters that would end or break the attribute, or that attribute
/// normalization would turn into spaces (`&`, `<`, `"`, tab, line feed and carriage return), are
/// written as references, which the parser decodes back to the value itself.
pub fn markup_view(value: &str) -> String {
    let value = value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
        .replace('\t', "&#9;")
        .replace('\n', "&#10;")
        .replace('\r', "&#13;");
    format!(
        r#"<Border xmlns="https://artic.rs/ui" xmlns:x="https://artic.rs/markup" Tag="{value}"/>"#
    )
}

#[cfg(test)]
mod tests {
    use super::markup_view;
    use artic_diagnostics::SourceMap;
    use artic_xaml::infoset::{MemberKey, XamlNode};

    /// Parses the view for `value` and returns the text of its root's `Tag` attribute, or the
    /// rendered diagnostics.
    fn tag(value: &str) -> Result<String, String> {
        let mut sources = SourceMap::new();
        let file = sources.add("view.xaml", markup_view(value));
        let document =
            artic_xaml::parse(&sources, file).map_err(|errors| errors.render(&sources))?;
        let XamlNode::Object { members, .. } = document.root else {
            return Err("the root is not an object".to_owned());
        };
        let tag = members
            .into_iter()
            .find(|member| member.key == MemberKey::Property("Tag".to_owned()))
            .ok_or("no Tag member")?;
        match tag.value.as_slice() {
            [XamlNode::Value { text, .. }] => Ok(text.clone()),
            [_] => Ok(String::new()),
            other => Err(format!("{} values", other.len())),
        }
    }

    // A markup extension with the x prefix parses: the root declares the prefix.
    #[test]
    fn the_x_prefix_is_declared() {
        assert_eq!(tag("{x:Null}"), Ok(String::new()));
    }

    // Tab, line feed and carriage return reach the parser as written, not as attribute
    // normalization's spaces.
    #[test]
    fn tab_and_line_breaks_arrive_unchanged() {
        assert_eq!(tag("a\tb\nc\rd"), Ok("a\tb\nc\rd".to_owned()));
    }

    // The characters that would end or break the attribute are escaped and decoded back.
    #[test]
    fn ampersand_angle_bracket_and_quote_arrive_unchanged() {
        assert_eq!(tag(r#"a&b<c"d"#), Ok(r#"a&b<c"d"#.to_owned()));
    }
}

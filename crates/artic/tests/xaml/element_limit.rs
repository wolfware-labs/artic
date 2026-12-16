//! Views shared by the runtime loader's element limit tests and benchmarks.

/// A root and its direct children.
pub const FLAT: usize = 2;

/// One level left for the text wrappers below the deepest elements.
pub const DEEP: usize = 63;

/// A panel of siblings with enough enclosing borders to put the leaves at `depth`.
pub fn siblings(elements: usize, depth: usize) -> String {
    let children = "<Border/>".repeat(elements - depth + 1);
    if depth == FLAT {
        return format!(r#"<StackPanel xmlns="https://artic.rs/ui">{children}</StackPanel>"#);
    }
    format!(
        r#"<Border xmlns="https://artic.rs/ui">{}<StackPanel>{children}</StackPanel>{}</Border>"#,
        "<Border>".repeat(depth - 3),
        "</Border>".repeat(depth - 3)
    )
}

/// Each element adds one text run of its own and one more for each child.
pub fn mixed_node_count(elements: usize) -> usize {
    elements + (2 * elements - 1)
}

/// An inline at each level with text before, between and after its children.
pub fn mixed_text(elements: usize, depth: usize) -> String {
    format!(
        r#"<TextBlock xmlns="https://artic.rs/ui">{}{}{}x</TextBlock>"#,
        "x<Bold>".repeat(depth - FLAT),
        "x<Bold>x</Bold>".repeat(elements - depth + 1),
        "x</Bold>".repeat(depth - FLAT)
    )
}

use artic_diagnostics::{Diagnostic, Span};

/// Seven limits for reading a XAML file. The defaults allow 1 MiB of text, 4,096 elements,
/// 64 levels of nesting, 256 attributes per element, 32 nested markup extensions, 256 bytes
/// per decoded namespace and 100 errors.
///
/// Each XML start tag counts once, including the root and property elements. Markup extensions
/// will count when they can build nodes. Wrapping text adds at most `k + 1` nodes for a parent
/// with `k` direct XML child elements. A document with `n` elements therefore adds at most
/// `2n - 1` text wrappers.
///
/// The depth limit accounts for the stack each level needs to load, lay out and draw a view
/// on a 512 KiB thread in a debug build. A collection can wrap text in an extra node below
/// its element, so the built view can be one level deeper than its source.
/// A view added below other nodes adds to their depth.
/// For a deeper trusted file, raise the limit with [`Limits::with_max_depth`] and allow enough
/// stack for the resulting tree. These limits apply to the view's source text. Resource
/// dictionaries and images referenced by a view will have their own limits when supported.
///
/// Each limit is inclusive. Setting one to [`usize::MAX`] removes that bound alone. A zero
/// size, depth or element limit rules out every document. An attribute limit of zero permits
/// a tag without attributes but rules out even namespace declarations. A namespace length of zero
/// rules out every nonempty namespace declaration. Zero markup depth still allows plain text.
/// A zero error limit accepts valid files and preserves the location of the first error.
/// A fatal error recorded after that first error follows the summary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    max_size: usize,
    max_depth: usize,
    max_elements: usize,
    max_attributes: usize,
    max_markup_depth: usize,
    max_errors: usize,
    max_namespace_len: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_size: 1_048_576,
            max_depth: 64,
            max_elements: 4_096,
            max_attributes: 256,
            max_markup_depth: 32,
            max_errors: 100,
            max_namespace_len: 256,
        }
    }
}

impl Limits {
    /// The maximum file size in bytes.
    #[must_use]
    pub const fn max_size(&self) -> usize {
        self.max_size
    }

    /// Sets the maximum file size in bytes.
    #[must_use]
    pub const fn with_max_size(mut self, max: usize) -> Self {
        self.max_size = max;
        self
    }

    /// The maximum element nesting depth, counting the root as one.
    #[must_use]
    pub const fn max_depth(&self) -> usize {
        self.max_depth
    }

    /// Sets the maximum element nesting depth, counting the root as one.
    #[must_use]
    pub const fn with_max_depth(mut self, max: usize) -> Self {
        self.max_depth = max;
        self
    }

    /// The maximum number of XML elements in a file, including the root and property elements.
    #[must_use]
    pub const fn max_elements(&self) -> usize {
        self.max_elements
    }

    /// Sets the maximum number of XML elements in a file. Zero refuses the root.
    #[must_use]
    pub const fn with_max_elements(mut self, max: usize) -> Self {
        self.max_elements = max;
        self
    }

    /// The maximum number of attributes per element, including namespace declarations.
    #[must_use]
    pub const fn max_attributes(&self) -> usize {
        self.max_attributes
    }

    /// Sets the maximum number of attributes per element, including namespace declarations.
    #[must_use]
    pub const fn with_max_attributes(mut self, max: usize) -> Self {
        self.max_attributes = max;
        self
    }

    /// The maximum markup extension nesting depth.
    #[must_use]
    pub const fn max_markup_depth(&self) -> usize {
        self.max_markup_depth
    }

    /// Sets the maximum markup extension nesting depth.
    #[must_use]
    pub const fn with_max_markup_depth(mut self, max: usize) -> Self {
        self.max_markup_depth = max;
        self
    }

    /// The maximum byte length of a decoded namespace declaration, including any `using:` prefix.
    #[must_use]
    pub const fn max_namespace_len(&self) -> usize {
        self.max_namespace_len
    }

    /// Sets the maximum byte length of a decoded namespace declaration.
    #[must_use]
    pub const fn with_max_namespace_len(mut self, max: usize) -> Self {
        self.max_namespace_len = max;
        self
    }

    /// The maximum number of errors to keep.
    #[must_use]
    pub const fn max_errors(&self) -> usize {
        self.max_errors
    }

    /// Sets the maximum number of errors to keep after the file size check. A summary of
    /// omitted problems can add one entry. A fatal error takes the last error slot and follows
    /// the summary if it displaced earlier errors.
    ///
    /// At zero, valid files parse normally. The first recoverable error stops the parse with a
    /// summary at its location. A fatal error always retains its own diagnostic.
    #[must_use]
    pub const fn with_max_errors(mut self, max: usize) -> Self {
        self.max_errors = max;
        self
    }
}

/// Reports that a file exceeds the size limit, even when its full length is unknown.
#[must_use]
pub fn size_error(limits: &Limits, span: Span) -> Diagnostic {
    let max = limits.max_size();
    Diagnostic::error(
        span,
        format!("the file is more than the limit of {max} bytes"),
    )
    .with_help("a caller that trusts the file raises `Limits::max_size`")
}

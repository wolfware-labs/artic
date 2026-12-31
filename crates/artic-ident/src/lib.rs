//! Rust identifier rules artic's code generators share, so a name is converted and checked the
//! same way wherever Rust is written from it.

/// Rust's strict and reserved keywords through the 2024 edition, which a name can't be without
/// `r#`; [`is_path_keyword`] tells which of them can't be raw either. A new edition's reserved
/// words join the list, as `gen` did: no test can tell that one is missing.
pub const KEYWORDS: &[&str] = &[
    "Self", "abstract", "as", "async", "await", "become", "box", "break", "const", "continue",
    "crate", "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if",
    "impl", "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub",
    "ref", "return", "self", "static", "struct", "super", "trait", "true", "try", "type", "typeof",
    "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

/// Whether `word` is one of Rust's [`KEYWORDS`].
#[must_use]
pub fn is_keyword(word: &str) -> bool {
    KEYWORDS.contains(&word)
}

/// Whether `text` is an identifier by Unicode's XID rules, as Rust reads one, other than `_`.
/// A keyword is an identifier here; [`is_keyword`] tells them apart.
#[must_use]
pub fn is_identifier(text: &str) -> bool {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    text != "_"
        && (first == '_' || unicode_ident::is_xid_start(first))
        && chars.all(unicode_ident::is_xid_continue)
}

/// `SubmitButton` as `submit_button` and `URLField` as `url_field`: a word starts at a capital
/// after a lowercase letter or a digit, and at the last capital of an acronym. A run of
/// underscores inside the name becomes one, as Rust's `non_snake_case` lint asks; leading and
/// trailing underscores are kept.
#[must_use]
pub fn snake_case(name: &str) -> String {
    let characters: Vec<char> = name.chars().collect();
    let leading = characters
        .iter()
        .take_while(|&&character| character == '_')
        .count();
    let trailing = characters
        .iter()
        .rev()
        .take_while(|&&character| character == '_')
        .count();
    let mut snake = String::with_capacity(name.len() + 4);
    for (index, &character) in characters.iter().enumerate() {
        let inside = (leading..characters.len() - trailing).contains(&index);
        if character == '_' && inside && snake.ends_with('_') {
            continue;
        }
        if character.is_uppercase() && index > 0 {
            let previous = characters[index - 1];
            let after_lowercase = previous.is_lowercase() || previous.is_numeric();
            let starts_word = previous.is_uppercase()
                && characters
                    .get(index + 1)
                    .is_some_and(|next| next.is_lowercase());
            if after_lowercase || starts_word {
                snake.push('_');
            }
        }
        snake.extend(character.to_lowercase());
    }
    snake
}

/// The helper that sets attached property `name` on a node, as its owner's derive writes it:
/// `ColumnSpan` gives `set_column_span`.
#[must_use]
pub fn attached_setter(name: &str) -> String {
    format!("set_{}", snake_case(name))
}

/// `ColumnSpan` as `COLUMN_SPAN`: the [`snake_case`] name in capitals, for a constant.
#[must_use]
pub fn screaming_snake_case(name: &str) -> String {
    snake_case(name).to_uppercase()
}

/// `corner_radius` as `CornerRadius`: each word of a snake_case name capitalized, the underscores
/// dropped. A raw identifier's `r#` isn't part of its name, so `r#type` gives `Type`.
#[must_use]
pub fn pascal_case(name: &str) -> String {
    name.strip_prefix("r#")
        .unwrap_or(name)
        .split('_')
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect::<String>())
                .unwrap_or_default()
        })
        .collect()
}

/// Whether `word` is `self`, `Self`, `crate` or `super`: the keywords that start a path, and so
/// the ones that can't be raw identifiers.
#[must_use]
pub fn is_path_keyword(word: &str) -> bool {
    matches!(word, "self" | "Self" | "crate" | "super")
}

/// Which Rust paths a caller accepts, starting at a crate name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathRules {
    /// Minimum number of identifiers, including the crate name.
    pub min_segments: usize,
    /// Whether to accept raw identifiers such as `r#type`.
    pub raw: bool,
}

/// The first reason a Rust path fails its [rules](PathRules).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The path is empty.
    Empty,
    /// The first segment is empty or names `crate`, `self`, `super` or `Self`.
    NoCrate,
    /// A segment after the first is empty.
    EmptySegment,
    /// A segment isn't an identifier under the caller's rules.
    NotIdentifier,
    /// A segment names a keyword without a valid raw spelling.
    Keyword,
    /// The path contains fewer identifiers than the caller requires.
    TooShort,
}

/// The first reason to refuse `path`, with the byte range of the offending segment or the
/// whole path if it has too few segments. Each segment uses its original spelling.
#[must_use]
pub fn path_refusal(path: &str, rules: PathRules) -> Option<(Refusal, std::ops::Range<usize>)> {
    if path.is_empty() {
        return Some((Refusal::Empty, 0..0));
    }
    let mut start = 0;
    let mut count = 0;
    for segment in path.split("::") {
        let range = start..start + segment.len();
        start = range.end + "::".len();
        count += 1;
        let raw = segment.strip_prefix("r#").filter(|_| rules.raw);
        let word = raw.unwrap_or(segment);
        let refusal = if count == 1 && (segment.is_empty() || is_path_keyword(word)) {
            Refusal::NoCrate
        } else if segment.is_empty() {
            Refusal::EmptySegment
        } else if !is_identifier(word) {
            Refusal::NotIdentifier
        } else if is_path_keyword(word) || (raw.is_none() && is_keyword(word)) {
            Refusal::Keyword
        } else {
            continue;
        };
        return Some((refusal, range));
    }
    if count < rules.min_segments {
        return Some((Refusal::TooShort, 0..path.len()));
    }
    None
}

/// Why a text can't be written as a Rust identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentError {
    /// It isn't an identifier by Unicode's XID rules, or it is `_` alone.
    NotIdentifier,
    /// It is `self`, `Self`, `crate` or `super`, which can't be raw identifiers.
    PathKeyword,
}

/// `text` as Rust writes it as an identifier: as it is, or a keyword as a raw identifier, such as
/// `r#type` for `type`.
///
/// # Errors
///
/// Returns why `text` can't be an identifier: it isn't one, or it is a path keyword.
pub fn rust_identifier(text: &str) -> Result<String, IdentError> {
    if is_path_keyword(text) {
        Err(IdentError::PathKeyword)
    } else if !is_identifier(text) {
        Err(IdentError::NotIdentifier)
    } else if is_keyword(text) {
        Ok(format!("r#{text}"))
    } else {
        Ok(text.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    // The first invalid segment's byte range still addresses the original path.
    #[test]
    fn path_refusals_name_the_first_invalid_bytes() {
        let rules = PathRules {
            min_segments: 1,
            raw: false,
        };
        for (path, reason, range) in [
            ("", Refusal::Empty, 0..0),
            ("::a", Refusal::NoCrate, 0..0),
            ("crate::a", Refusal::NoCrate, 0..5),
            ("self", Refusal::NoCrate, 0..4),
            ("Self", Refusal::NoCrate, 0..4),
            ("super", Refusal::NoCrate, 0..5),
            ("a::", Refusal::EmptySegment, 3..3),
            ("a::::b", Refusal::EmptySegment, 3..3),
            ("a::1", Refusal::NotIdentifier, 3..4),
            ("é::a-b::type", Refusal::NotIdentifier, 4..7),
            ("a::_", Refusal::NotIdentifier, 3..4),
            ("a::self", Refusal::Keyword, 3..7),
            ("a::type", Refusal::Keyword, 3..7),
            ("a::r#type", Refusal::NotIdentifier, 3..9),
        ] {
            assert_eq!(path_refusal(path, rules), Some((reason, range)), "{path}");
        }
    }

    // A raw spelling can escape a keyword except the four that stand for paths themselves.
    #[test]
    fn item_paths_require_two_segments_and_allow_raw_identifiers() {
        let rules = PathRules {
            min_segments: 2,
            raw: true,
        };
        assert_eq!(path_refusal("a", rules), Some((Refusal::TooShort, 0..1)));
        assert_eq!(path_refusal("a::r#type", rules), None);
        for (path, reason, range) in [
            ("a::type", Refusal::Keyword, 3..7),
            ("r#self::a", Refusal::NoCrate, 0..6),
            ("a::r#crate", Refusal::Keyword, 3..10),
            ("a::r#super", Refusal::Keyword, 3..10),
            ("a::r#Self", Refusal::Keyword, 3..9),
            ("a::r#", Refusal::NotIdentifier, 3..5),
            ("a::r#_", Refusal::NotIdentifier, 3..6),
            ("a::r#r#x", Refusal::NotIdentifier, 3..8),
        ] {
            assert_eq!(path_refusal(path, rules), Some((reason, range)), "{path}");
        }
    }

    // A word starts at a capital after a lowercase letter or a digit, and at the last capital of an
    // acronym; an underscore the name already has is kept, a run of them inside the name as one.
    #[test]
    fn snake_case_matches_the_table() {
        let table = [
            ("MyApp", "my_app"),
            ("XMLParser", "xml_parser"),
            ("Views", "views"),
            ("V2Controls", "v2_controls"),
            ("io", "io"),
            ("SubmitButton", "submit_button"),
            ("URLField", "url_field"),
            ("ZIndex", "z_index"),
            ("Email", "email"),
            ("Submit_Button", "submit_button"),
            ("first__name", "first_name"),
            ("Row__Span", "row_span"),
            ("__private__", "__private__"),
            ("a\u{663}B", "a\u{663}_b"),
        ];
        for (name, snake) in table {
            assert_eq!(snake_case(name), snake, "{name}");
        }
    }

    // An identifier follows Unicode's XID rules, as Rust reads one, and isn't `_` alone.
    #[test]
    fn identifiers() {
        for text in ["app", "_private", "v2", "é", "ℕ", "a\u{301}"] {
            assert!(is_identifier(text), "{text:?}");
        }
        for text in ["_", "2d", "my-app", "Vec<T>", " views", "", "a\u{2E2F}"] {
            assert!(!is_identifier(text), "{text:?}");
        }
    }

    // Every keyword is one `syn` refuses as a plain identifier and takes as a raw one, except
    // `self`, `Self`, `crate` and `super`, which it refuses both ways, and `gen`, reserved since
    // Rust 2024, which `syn` still takes plain.
    #[test]
    fn keywords_are_rust_keywords() {
        let plain = |word: &str| syn::parse_str::<syn::Ident>(word).is_ok();
        let raw = |word: &str| syn::parse_str::<syn::Ident>(&format!("r#{word}")).is_ok();
        for &word in KEYWORDS {
            match word {
                "self" | "Self" | "crate" | "super" => {
                    assert!(!plain(word) && !raw(word), "{word}")
                }
                "gen" => assert!(plain(word) && raw(word), "{word}"),
                _ => assert!(!plain(word) && raw(word), "{word}"),
            }
        }
    }

    // `is_keyword` answers for the list and nothing else.
    #[test]
    fn is_keyword_matches_the_list() {
        assert!(is_keyword("type") && is_keyword("Self") && is_keyword("gen"));
        assert!(!is_keyword("Type") && !is_keyword("union") && !is_keyword("email"));
    }

    // An attached property's setter is `set_` and the snake_case name.
    #[test]
    fn attached_setter_is_set_and_the_snake_case_name() {
        assert_eq!(attached_setter("ColumnSpan"), "set_column_span");
        assert_eq!(attached_setter("Row"), "set_row");
    }

    // A constant's name is the snake_case name in capitals.
    #[test]
    fn screaming_snake_case_is_snake_case_in_capitals() {
        assert_eq!(screaming_snake_case("ColumnSpan"), "COLUMN_SPAN");
        assert_eq!(screaming_snake_case("corner_radius"), "CORNER_RADIUS");
    }

    // A snake_case name in PascalCase: each word capitalized, underscores dropped.
    #[test]
    fn pascal_case_capitalizes_each_word() {
        assert_eq!(pascal_case("corner_radius"), "CornerRadius");
        assert_eq!(pascal_case("font__size"), "FontSize");
        assert_eq!(pascal_case("width"), "Width");
        assert_eq!(pascal_case("r#type"), "Type");
    }

    // `self`, `Self`, `crate` and `super` start a path, and are the keywords that can't be raw.
    #[test]
    fn path_keywords() {
        for word in ["self", "Self", "crate", "super"] {
            assert!(is_path_keyword(word), "{word}");
        }
        assert!(!is_path_keyword("type") && !is_path_keyword("Crate"));
    }

    // An identifier is written as it is, a keyword as a raw identifier; a path keyword or a
    // non-identifier can't be one.
    #[test]
    fn rust_identifier_writes_raw_keywords() {
        assert_eq!(rust_identifier("email"), Ok("email".to_owned()));
        assert_eq!(rust_identifier("type"), Ok("r#type".to_owned()));
        assert_eq!(rust_identifier("gen"), Ok("r#gen".to_owned()));
        for word in ["self", "Self", "crate", "super"] {
            assert_eq!(
                rust_identifier(word),
                Err(IdentError::PathKeyword),
                "{word}"
            );
        }
        for text in ["_", "a-b", ""] {
            assert_eq!(
                rust_identifier(text),
                Err(IdentError::NotIdentifier),
                "{text:?}"
            );
        }
    }
}

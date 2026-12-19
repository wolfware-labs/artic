use artic_core::testing::FixedWidth;
use artic_core::text::{EditAction, Motion, TextEditor};
use pretty_assertions::assert_eq;
use proptest::prelude::*;
use unicode_segmentation::UnicodeSegmentation;

/// Text fragments can combine with one another or with the editor's existing text.
fn fragment() -> impl Strategy<Value = String> {
    let alphabet = vec![
        'a',
        'b',
        ' ',
        '\n',
        '\u{301}',
        '\u{200d}',
        '\u{1f468}',
        '\u{1f469}',
        '\u{1f467}',
        '🇯',
        '🇵',
        '東',
        'я',
        '\u{0D4E}',
        '\u{0600}',
    ];
    prop::collection::vec(prop::sample::select(alphabet), 0..=12)
        .prop_map(|chars| chars.into_iter().collect())
}

/// Includes every logical and visual destination.
fn motion() -> impl Strategy<Value = Motion> {
    prop::sample::select(vec![
        Motion::GraphemeBackward,
        Motion::GraphemeForward,
        Motion::WordBackward,
        Motion::WordForward,
        Motion::LineStart,
        Motion::LineEnd,
        Motion::VisualLineUp,
        Motion::VisualLineDown,
        Motion::VisualLineStart,
        Motion::VisualLineEnd,
        Motion::DocumentStart,
        Motion::DocumentEnd,
    ])
}

/// Favors edits and moves while mixing in history and selection changes.
fn action() -> impl Strategy<Value = EditAction> {
    prop_oneof![
        4 => fragment().prop_map(EditAction::Insert),
        1 => Just(EditAction::Insert("\u{200d}".into())),
        4 => (motion(), any::<bool>()).prop_map(|(to, extend)| EditAction::Move { to, extend }),
        2 => motion().prop_map(EditAction::Delete),
        1 => Just(EditAction::SelectAll),
        1 => Just(EditAction::Undo),
        1 => Just(EditAction::Redo),
    ]
}

/// Finds a word in the segmentation of the entire document, including across newlines.
fn word_target(text: &str, at: usize, action: &EditAction) -> Option<usize> {
    let EditAction::Move { to, .. } = action else {
        return None;
    };
    let words = text
        .split_word_bound_indices()
        .map(|(start, part)| start..start + part.len());
    let target = match to {
        Motion::WordForward => words
            .filter(|word| word.end > at)
            .find(|word| {
                text[word.start.max(at)..word.end]
                    .chars()
                    .any(char::is_alphanumeric)
            })
            .map_or(text.len(), |word| word.end),
        Motion::WordBackward => words
            .take_while(|word| word.start < at)
            .filter(|word| {
                text[word.start..word.end.min(at)]
                    .chars()
                    .any(char::is_alphanumeric)
            })
            .last()
            .map_or(0, |word| word.start),
        _ => return None,
    };
    let snapped = if *to == Motion::WordForward {
        boundaries(text).find(|&offset| offset >= target)
    } else {
        boundaries(text)
            .take_while(|&offset| offset <= target)
            .last()
    };
    Some(snapped.expect("the boundaries include both ends of the text"))
}

/// Enumerates all legal caret positions, including the end of an empty document.
fn boundaries(text: &str) -> impl Iterator<Item = usize> {
    text.grapheme_indices(true)
        .map(|(offset, _)| offset)
        .chain(std::iter::once(text.len()))
}

// Letters behind the caret cannot make an emoji ahead of it a word.
#[test]
fn word_forward_skips_an_emoji_after_a_joiner() {
    let text = "aa\u{200d}\u{1f468}\u{1f468}東\u{1f468}a";
    let lines = FixedWidth { columns: 5 }.layout(text);
    let mut editor = TextEditor::new(text);
    let mut go = |to| {
        editor.apply(EditAction::Move { to, extend: false }, &lines);
        editor.selection().active().offset
    };
    assert_eq!(go(Motion::GraphemeForward), 1);
    assert_eq!(go(Motion::GraphemeForward), 5);
    assert_eq!(go(Motion::WordForward), 16);
}

proptest! {
    // A random sequence preserves both ends, follows whole-text word boundaries and undoes cleanly.
    #[test]
    fn random_edits_keep_grapheme_boundaries(
        initial in fragment(),
        actions in prop::collection::vec(action(), 0..=64),
        columns in 1..=8usize,
    ) {
        let mut editor = TextEditor::new(initial.clone());
        let width = FixedWidth { columns };
        for action in &actions {
            let at = editor.selection().active().offset;
            let expected = editor.with_text(|text| word_target(text, at, action));
            let layout = editor.with_text(|text| width.layout(text));
            editor.apply(action.clone(), &layout);
            let selection = editor.selection();
            let text = editor.text();
            for offset in [selection.anchor(), selection.active().offset] {
                prop_assert!(offset <= text.len());
                prop_assert!(boundaries(&text).any(|pos| pos == offset));
            }
            if let Some(target) = expected {
                prop_assert_eq!(selection.active().offset, target);
            }
        }
        for _ in 0..actions.len() {
            let layout = editor.with_text(|text| width.layout(text));
            editor.apply(EditAction::Undo, &layout);
        }
        prop_assert_eq!(editor.text(), initial);
    }
}

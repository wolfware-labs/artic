use super::go;
use crate::testing::FixedWidth;
use crate::text::{EditAction, Motion, TextEditor};
use pretty_assertions::assert_eq;
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence::WithSource;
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

/// Orders the motions so adding one requires updating the generator.
fn after(motion: Motion) -> Option<Motion> {
    match motion {
        Motion::GraphemeBackward => Some(Motion::GraphemeForward),
        Motion::GraphemeForward => Some(Motion::WordBackward),
        Motion::WordBackward => Some(Motion::WordForward),
        Motion::WordForward => Some(Motion::LineStart),
        Motion::LineStart => Some(Motion::LineEnd),
        Motion::LineEnd => Some(Motion::VisualLineUp),
        Motion::VisualLineUp => Some(Motion::VisualLineDown),
        Motion::VisualLineDown => Some(Motion::VisualLineStart),
        Motion::VisualLineStart => Some(Motion::VisualLineEnd),
        Motion::VisualLineEnd => Some(Motion::DocumentStart),
        Motion::DocumentStart => Some(Motion::DocumentEnd),
        Motion::DocumentEnd => None,
    }
}

/// Includes every logical and visual destination.
fn motion() -> impl Strategy<Value = Motion> {
    let motions: Vec<_> =
        std::iter::successors(Some(Motion::GraphemeBackward), |&m| after(m)).collect();
    prop::sample::select(motions)
}

/// Lists one template for each kind of action before generating its arguments.
fn next_template(action: &EditAction) -> Option<EditAction> {
    match action {
        EditAction::Insert(_) => Some(EditAction::Move {
            to: Motion::GraphemeBackward,
            extend: false,
        }),
        EditAction::Move { .. } => Some(EditAction::Delete(Motion::GraphemeBackward)),
        EditAction::Delete(_) => Some(EditAction::SelectAll),
        EditAction::SelectAll => Some(EditAction::Undo),
        EditAction::Undo => Some(EditAction::Redo),
        EditAction::Redo => None,
    }
}

/// Gives inserts an extra chance to join neighboring clusters with a single joiner.
fn strategies(template: EditAction) -> Vec<(u32, BoxedStrategy<EditAction>)> {
    match template {
        EditAction::Insert(_) => vec![
            (4, fragment().prop_map(EditAction::Insert).boxed()),
            (1, Just(EditAction::Insert("\u{200d}".into())).boxed()),
        ],
        EditAction::Move { .. } => vec![(
            4,
            (motion(), any::<bool>())
                .prop_map(|(to, extend)| EditAction::Move { to, extend })
                .boxed(),
        )],
        EditAction::Delete(_) => vec![(2, motion().prop_map(EditAction::Delete).boxed())],
        EditAction::SelectAll | EditAction::Undo | EditAction::Redo => {
            vec![(1, Just(template).boxed())]
        }
    }
}

/// Favors edits and moves while mixing in history and selection changes.
fn action() -> impl Strategy<Value = EditAction> {
    let first = EditAction::Insert(String::new());
    let templates = std::iter::successors(Some(first), next_template);
    prop::strategy::Union::new_weighted(templates.flat_map(strategies).collect())
}

/// Compares whole-text segmentation with caret-relative motion only for the generated alphabet.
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
    let mut editor = TextEditor::new(text);
    assert_eq!(go(&mut editor, Motion::GraphemeForward), 1);
    assert_eq!(go(&mut editor, Motion::GraphemeForward), 5);
    assert_eq!(go(&mut editor, Motion::WordForward), 16);
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(WithSource("proptest-regressions"))),
        ..ProptestConfig::default()
    })]

    // Check both selection boundaries and word moves after each edit, then undo the sequence.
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

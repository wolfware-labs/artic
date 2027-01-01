mod keymap;
mod property;

use crate::reactive::{Scope, assert_no_reactive_leaks, effect, flush_effects, live_counts};
use crate::testing::FixedWidth;
use crate::text::{
    Affinity, Caret, EditAction, Excerpt, Motion, TextEditor, Vertical, VisualLines,
};
use pretty_assertions::assert_eq;
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

// The excerpt adds an ellipsis only after 64 whole characters, even at a multibyte cut.
#[test]
fn excerpt_keeps_whole_characters() {
    assert_eq!(Excerpt("").to_string(), "");
    let exact = "a".repeat(64);
    assert_eq!(Excerpt(&exact).to_string(), exact);
    assert_eq!(
        Excerpt(&format!("{exact}b")).to_string(),
        format!("{exact}…")
    );
    let mixed = format!("{}水", "a".repeat(63));
    assert_eq!(Excerpt(&mixed).to_string(), mixed);
    assert_eq!(
        Excerpt(&format!("{mixed}β")).to_string(),
        format!("{mixed}…")
    );
}

/// Applies one action and returns the active byte offset.
fn apply(editor: &mut TextEditor, action: EditAction) -> usize {
    let layout = editor.with_text(|text| FixedWidth { columns: 4 }.layout(text));
    editor.apply(action, &layout);
    editor.selection().active().offset
}

/// Moves without extending the selection.
fn go(editor: &mut TextEditor, to: Motion) -> usize {
    apply(editor, EditAction::Move { to, extend: false })
}

/// Checks a round trip over the grapheme at the given index.
fn check_step(index: usize, start: usize, end: usize) {
    let mut editor = TextEditor::new("e\u{301}\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}🇯🇵");
    for _ in 0..index {
        go(&mut editor, Motion::GraphemeForward);
    }
    assert_eq!(editor.selection().active().offset, start);
    assert_eq!(go(&mut editor, Motion::GraphemeForward), end);
    assert_eq!(go(&mut editor, Motion::GraphemeBackward), start);
}

// A decomposed accent stays with the letter before it.
#[test]
fn moves_over_a_combining_mark_in_one_step() {
    check_step(0, 0, 3);
}

// The family emoji has five scalars but just one caret step.
#[test]
fn moves_over_a_zwj_family_in_one_step() {
    check_step(1, 3, 21);
}

// Two regional indicators form a single flag.
#[test]
fn moves_over_a_flag_in_one_step() {
    check_step(2, 21, 29);
}

// A step at either end stays in bounds.
#[test]
fn grapheme_motion_stops_at_the_edges() {
    let mut editor = TextEditor::new("é");
    assert_eq!(go(&mut editor, Motion::GraphemeBackward), 0);
    assert_eq!(go(&mut editor, Motion::GraphemeForward), 2);
    assert_eq!(go(&mut editor, Motion::GraphemeForward), 2);
}

// Both ends advance by the byte length of the insertion.
#[test]
fn insert_puts_the_caret_after_the_text() {
    let mut editor = TextEditor::new("ab");
    go(&mut editor, Motion::GraphemeForward);
    assert_eq!(apply(&mut editor, EditAction::Insert("é".into())), 3);
    assert_eq!(editor.selection().anchor(), 3);
    assert_eq!(editor.text(), "aéb");
}

// The typed indicator pairs with the first one already in the buffer.
#[test]
fn insert_that_pairs_a_flag_moves_past_it() {
    let mut editor = TextEditor::new("🇯🇵");
    assert_eq!(apply(&mut editor, EditAction::Insert("🇺".into())), 8);
    assert_eq!(editor.text(), "🇺🇯🇵");
}

/// Counts runs after an effect observes or moves the caret and another action follows.
fn effect_runs(observe: impl Fn(&mut TextEditor) + 'static, action: EditAction) -> usize {
    let scope = Scope::new_root();
    let editor = Rc::new(RefCell::new(TextEditor::new("a")));
    let runs = Rc::new(Cell::new(0));
    scope.run(|| {
        let editor = Rc::clone(&editor);
        let runs = Rc::clone(&runs);
        effect(move || {
            observe(&mut editor.borrow_mut());
            runs.set(runs.get() + 1);
        });
    });
    apply(&mut editor.borrow_mut(), action);
    flush_effects();
    scope.dispose();
    runs.get()
}

// Both ways of reading the text subscribe the effect.
#[test]
fn an_edit_reruns_an_effect_that_reads_the_text() {
    let insert = || EditAction::Insert("b".into());
    assert_eq!(effect_runs(|e| drop(e.text()), insert()), 2);
    assert_eq!(effect_runs(|e| e.with_text(|_| ()), insert()), 2);
}

// Moving the caret and inserting nothing leave the text unchanged.
#[test]
fn a_move_does_not_rerun_it() {
    let action = EditAction::Move {
        to: Motion::GraphemeForward,
        extend: false,
    };
    assert_eq!(effect_runs(|e| drop(e.text()), action), 1);
    assert_eq!(
        effect_runs(|e| drop(e.text()), EditAction::Insert(String::new())),
        1
    );
}

// A move reads the buffer internally without subscribing its caller.
#[test]
fn apply_inside_an_effect_subscribes_it_to_nothing() {
    let layout = FixedWidth { columns: 4 }.layout("a");
    let run = move |e: &mut TextEditor| {
        e.apply(
            EditAction::Move {
                to: Motion::GraphemeForward,
                extend: false,
            },
            &layout,
        );
    };
    assert_eq!(effect_runs(run, EditAction::Insert("b".into())), 1);
}

// Selecting and editing inside an effect must not subscribe it to future edits.
#[test]
fn selecting_and_editing_do_not_subscribe_the_effect() {
    let layout = FixedWidth { columns: 4 }.layout("a");
    let run = move |e: &mut TextEditor| {
        e.apply(EditAction::SelectAll, &layout);
        e.apply(EditAction::Insert("a".into()), &layout);
        e.apply(EditAction::Delete(Motion::GraphemeForward), &layout);
    };
    assert_eq!(effect_runs(run, EditAction::Insert("b".into())), 1);
}

// The editor keeps its signal past the creating scope and frees it on drop.
#[test]
fn dropping_the_editor_frees_its_text() {
    let baseline = live_counts();
    let scope = Scope::new_root();
    let editor = scope.run(|| TextEditor::new("still here"));
    scope.dispose();
    assert_eq!(editor.text(), "still here");
    assert_eq!(live_counts().signals, baseline.signals + 1);
    drop(editor);
    assert_no_reactive_leaks(baseline);
}

// An effect that owns the editor can outlive access to the thread-local runtime.
#[test]
fn editor_drops_during_runtime_teardown() {
    std::thread::spawn(|| {
        let editor = TextEditor::new("last");
        effect(move || drop(editor.text()));
    })
    .join()
    .unwrap();
}

/// Extends the selection without moving its anchor.
fn extend(editor: &mut TextEditor, to: Motion) -> usize {
    apply(editor, EditAction::Move { to, extend: true })
}

// Extending keeps the anchor at the original byte offset.
#[test]
fn shift_forward_extends_by_one_grapheme() {
    let mut editor = TextEditor::new("e\u{301}x");
    assert_eq!(extend(&mut editor, Motion::GraphemeForward), 3);
    assert_eq!(editor.selection().anchor(), 0);
}

// A second extension moves past the selected grapheme and keeps the original anchor.
#[test]
fn extending_a_selection_keeps_moving_the_active_end() {
    let mut editor = TextEditor::new("abc");
    extend(&mut editor, Motion::GraphemeForward);
    assert_eq!(extend(&mut editor, Motion::GraphemeForward), 2);
    assert_eq!(editor.selection().anchor(), 0);
}

// Typing also replaces a selection made in reverse.
#[test]
fn typing_replaces_the_selection() {
    let mut editor = TextEditor::new("ab");
    go(&mut editor, Motion::GraphemeForward);
    extend(&mut editor, Motion::GraphemeBackward);
    assert_eq!(apply(&mut editor, EditAction::Insert("é".into())), 2);
    assert_eq!(editor.text(), "éb");
    assert_eq!(editor.selection().anchor(), 2);
}

// Right collapses the selection without moving past its end.
#[test]
fn forward_with_a_selection_collapses_to_its_end() {
    let mut editor = TextEditor::new("abc");
    extend(&mut editor, Motion::GraphemeForward);
    assert_eq!(go(&mut editor, Motion::GraphemeForward), 1);
    assert_eq!(editor.selection().anchor(), 1);
}

// Left collapses a reversed selection without stepping back again.
#[test]
fn backward_with_a_selection_collapses_to_its_start() {
    let mut editor = TextEditor::new("abc");
    go(&mut editor, Motion::GraphemeForward);
    go(&mut editor, Motion::GraphemeForward);
    extend(&mut editor, Motion::GraphemeBackward);
    assert_eq!(go(&mut editor, Motion::GraphemeBackward), 1);
    assert_eq!(editor.selection().anchor(), 1);
}

// Selecting everything resets both ends even when the caret started in the middle.
#[test]
fn select_all_spans_the_text() {
    let mut editor = TextEditor::new("aé");
    go(&mut editor, Motion::GraphemeForward);
    assert_eq!(apply(&mut editor, EditAction::SelectAll), 3);
    assert_eq!(editor.selection().anchor(), 0);
}

// Replacing a selection with the same text collapses it without publishing an edit.
#[test]
fn identical_replacement_leaves_readers_alone() {
    let runs = effect_runs(
        |editor| {
            editor.with_text(|_| ());
            apply(editor, EditAction::SelectAll);
        },
        EditAction::Insert("a".into()),
    );
    assert_eq!(runs, 1);
}

const ASCII: &str = "hello world, foo_bar 3.14";
const MIXED: &str = "naïve café 東京タワー мир!";

/// Checks the word ends on the way out and their starts on the way back.
fn check_words(text: &str, ends: &[usize], starts: &[usize]) {
    let mut editor = TextEditor::new(text);
    for &end in ends {
        assert_eq!(go(&mut editor, Motion::WordForward), end);
    }
    for &start in starts {
        assert_eq!(go(&mut editor, Motion::WordBackward), start);
    }
}

// A decimal point and an underscore can occur inside a word.
#[test]
fn word_moves_on_ascii() {
    check_words(ASCII, &[5, 11, 20, 25], &[21, 13, 6, 0]);
}

// Each Han ideograph is a word while the katakana run stays together.
#[test]
fn word_moves_on_mixed_script() {
    check_words(MIXED, &[6, 12, 16, 19, 28, 35], &[29, 19, 16, 13, 7, 0]);
}

// A word motion from inside a word finishes that word.
#[test]
fn word_forward_from_inside_a_word_ends_it() {
    let mut editor = TextEditor::new(ASCII);
    go(&mut editor, Motion::GraphemeForward);
    assert_eq!(go(&mut editor, Motion::WordForward), 5);
}

// A word ending inside a grapheme still advances and deletes that whole grapheme.
#[test]
fn word_forward_from_a_prepend_cluster_passes_it() {
    let mut editor = TextEditor::new("\u{0D4E} x");
    let end = go(&mut editor, Motion::WordForward);
    go(&mut editor, Motion::DocumentStart);
    apply(&mut editor, EditAction::Delete(Motion::WordForward));
    assert_eq!((end, editor.text()), (4, "x".to_owned()));
}

// The word starts after a prepend character in the same grapheme.
#[test]
fn word_backward_includes_the_prepend_character() {
    let mut editor = TextEditor::new("\u{0600}東");
    go(&mut editor, Motion::DocumentEnd);
    assert_eq!(go(&mut editor, Motion::WordBackward), 0);
}

// When only punctuation remains, a word step reaches the corresponding edge.
#[test]
fn word_moves_skip_to_the_edges() {
    check_words("... ", &[4], &[0]);
}

// A backward word deletion includes intervening separators.
#[test]
fn delete_word_backward_on_ascii() {
    let mut editor = TextEditor::new("hello, world");
    go(&mut editor, Motion::WordForward);
    go(&mut editor, Motion::GraphemeForward);
    go(&mut editor, Motion::GraphemeForward);
    assert_eq!(
        apply(&mut editor, EditAction::Delete(Motion::WordBackward)),
        0
    );
    assert_eq!(editor.text(), "world");
}

// The ideograph after the space ends the forward deletion.
#[test]
fn delete_word_forward_on_mixed_script() {
    let mut editor = TextEditor::new(MIXED);
    go(&mut editor, Motion::WordForward);
    go(&mut editor, Motion::WordForward);
    assert_eq!(
        apply(&mut editor, EditAction::Delete(Motion::WordForward)),
        12
    );
    assert_eq!(editor.text(), "naïve café京タワー мир!");
}

// Backspace removes both regional indicators.
#[test]
fn delete_grapheme_backward_removes_a_whole_flag() {
    let mut editor = TextEditor::new("🇯🇵ab");
    go(&mut editor, Motion::GraphemeForward);
    assert_eq!(
        apply(&mut editor, EditAction::Delete(Motion::GraphemeBackward)),
        0
    );
    assert_eq!(editor.text(), "ab");
}

// The selection takes precedence even when the deletion points away from it.
#[test]
fn delete_with_a_selection_removes_only_it() {
    let mut editor = TextEditor::new("ab");
    extend(&mut editor, Motion::GraphemeForward);
    assert_eq!(
        apply(&mut editor, EditAction::Delete(Motion::GraphemeForward)),
        0
    );
    assert_eq!(editor.text(), "b");
}

// Removing a newline joins the standalone accent to the preceding letter.
#[test]
fn delete_that_joins_a_mark_snaps_back() {
    let mut editor = TextEditor::new("e\n\u{301}");
    go(&mut editor, Motion::GraphemeForward);
    assert_eq!(
        apply(&mut editor, EditAction::Delete(Motion::GraphemeForward)),
        0
    );
    assert_eq!(editor.text(), "e\u{301}");
}

const WRAPPED: &str = "abcdefghij\nxy";

// Hard lines span soft wraps and exclude both bytes of a CRLF.
#[test]
fn line_start_and_end_stop_at_newlines() {
    let mut editor = TextEditor::new(WRAPPED);
    assert_eq!(go(&mut editor, Motion::LineEnd), 10);
    assert_eq!(go(&mut editor, Motion::GraphemeForward), 11);
    assert_eq!(go(&mut editor, Motion::LineEnd), 13);
    assert_eq!(go(&mut editor, Motion::LineStart), 11);
    let mut editor = TextEditor::new("a\rb\r\nc");
    assert_eq!(go(&mut editor, Motion::LineEnd), 3);
    assert_eq!(go(&mut editor, Motion::GraphemeForward), 5);
    assert_eq!(go(&mut editor, Motion::LineStart), 5);
}

// Extending to a document edge keeps the anchor, and a plain move resets it.
#[test]
fn document_start_and_end() {
    let mut editor = TextEditor::new(WRAPPED);
    go(&mut editor, Motion::GraphemeForward);
    assert_eq!(extend(&mut editor, Motion::DocumentEnd), 13);
    assert_eq!(editor.selection().anchor(), 1);
    assert_eq!(go(&mut editor, Motion::DocumentStart), 0);
    assert_eq!(editor.selection().anchor(), 0);
}

// A short line clips the caret but keeps the original target for the next line.
#[test]
fn down_keeps_the_goal_column_across_a_short_line() {
    let mut editor = TextEditor::new("abcd\nx\nefgh");
    for _ in 0..3 {
        go(&mut editor, Motion::GraphemeForward);
    }
    assert_eq!(go(&mut editor, Motion::VisualLineDown), 6);
    assert_eq!(go(&mut editor, Motion::VisualLineDown), 10);
    assert_eq!(go(&mut editor, Motion::VisualLineDown), 11);
    go(&mut editor, Motion::GraphemeBackward);
    go(&mut editor, Motion::GraphemeBackward);
    assert_eq!(go(&mut editor, Motion::VisualLineUp), 6);
    assert_eq!(go(&mut editor, Motion::VisualLineUp), 2);
}

// Moving up at the top reaches byte zero.
#[test]
fn up_on_the_first_line_goes_to_the_start() {
    let mut editor = TextEditor::new(WRAPPED);
    go(&mut editor, Motion::GraphemeForward);
    assert_eq!(go(&mut editor, Motion::VisualLineUp), 0);
}

// The wrap offset belongs to the line whose end the user requested.
#[test]
fn end_then_home_stay_on_a_wrapped_line() {
    let mut editor = TextEditor::new(WRAPPED);
    assert_eq!(go(&mut editor, Motion::VisualLineEnd), 4);
    assert_eq!(editor.selection().active().affinity, Affinity::Upstream);
    assert_eq!(go(&mut editor, Motion::VisualLineStart), 0);
}

// A vertical move can also reach the upstream side of a wrap.
#[test]
fn down_targets_the_end_of_the_next_wrapped_line() {
    let mut editor = TextEditor::new(WRAPPED);
    go(&mut editor, Motion::VisualLineEnd);
    assert_eq!(go(&mut editor, Motion::VisualLineDown), 8);
    assert_eq!(go(&mut editor, Motion::VisualLineStart), 4);
}

// Columns count whole graphemes, including the last one before a CRLF.
#[test]
fn fixed_width_counts_graphemes_and_empty_lines() {
    let mut editor = TextEditor::new("🇯🇵\r\n\nxy\n");
    assert_eq!(go(&mut editor, Motion::VisualLineEnd), 8);
    assert_eq!(go(&mut editor, Motion::VisualLineDown), 10);
    assert_eq!(go(&mut editor, Motion::VisualLineDown), 12);
    assert_eq!(go(&mut editor, Motion::VisualLineDown), 14);
}

/// A layout whose line and vertical target may disagree with the editor's text.
struct StaleLayout(Range<usize>);

impl VisualLines for StaleLayout {
    fn line(&self, _: Caret) -> Range<usize> {
        self.0.clone()
    }

    fn x(&self, _: Caret) -> f32 {
        0.0
    }

    fn caret_at(&self, _: Caret, _: Vertical, _: f32) -> Option<Caret> {
        Some(Caret {
            offset: self.0.end,
            affinity: Affinity::Downstream,
        })
    }
}

/// Moves with a stale layout and returns the resulting offset.
fn stale_move(editor: &mut TextEditor, to: Motion, range: Range<usize>) -> usize {
    editor.apply(EditAction::Move { to, extend: false }, &StaleLayout(range));
    editor.selection().active().offset
}

// A hook cannot split either a scalar or a cluster.
#[test]
fn hook_offset_inside_a_cluster_snaps_back() {
    let mut editor = TextEditor::new("xe\u{301}");
    assert_eq!(stale_move(&mut editor, Motion::VisualLineEnd, 0..2), 1);
    assert_eq!(stale_move(&mut editor, Motion::VisualLineDown, 0..3), 1);
}

// A stale line start inside a grapheme rounds back to the base letter.
#[test]
fn visual_line_start_snaps_back_inside_a_cluster() {
    let mut editor = TextEditor::new("xe\u{301}");
    assert_eq!(go(&mut editor, Motion::DocumentEnd), 4);
    assert_eq!(stale_move(&mut editor, Motion::VisualLineStart, 2..4), 1);
}

// A stale target beyond the last byte moves to the document end.
#[test]
fn hook_offset_past_the_end_is_clamped() {
    let mut editor = TextEditor::new("é");
    assert_eq!(
        stale_move(&mut editor, Motion::VisualLineUp, 0..usize::MAX),
        2
    );
}

// A line that excludes the caret cannot supply its start or end.
#[test]
fn hook_line_missing_the_caret_is_ignored() {
    let mut editor = TextEditor::new(WRAPPED);
    assert_eq!(stale_move(&mut editor, Motion::VisualLineEnd, 1..4), 0);
    go(&mut editor, Motion::DocumentEnd);
    assert_eq!(stale_move(&mut editor, Motion::VisualLineStart, 0..4), 13);
    editor.apply(
        EditAction::Delete(Motion::VisualLineStart),
        &StaleLayout(0..4),
    );
    assert_eq!(editor.text(), WRAPPED);
}

/// Types one ASCII character per edit.
fn type_ascii(editor: &mut TextEditor, text: &str) {
    assert!(text.is_ascii());
    for ch in text.chars() {
        apply(editor, EditAction::Insert(ch.into()));
    }
}

// Undo and redo restore the selection as well as the exact bytes.
#[test]
fn undo_redo_roundtrip() {
    let mut editor = TextEditor::new("e\u{301} abc");
    let start = editor.selection();
    apply(&mut editor, EditAction::Insert("xy".into()));
    apply(&mut editor, EditAction::Delete(Motion::WordForward));
    apply(&mut editor, EditAction::SelectAll);
    apply(&mut editor, EditAction::Insert("é".into()));
    let end = editor.selection();
    for text in ["xy abc", "xye\u{301} abc", "e\u{301} abc"] {
        apply(&mut editor, EditAction::Undo);
        assert_eq!(editor.text(), text);
    }
    assert_eq!(editor.selection(), start);
    for text in ["xye\u{301} abc", "xy abc", "é"] {
        apply(&mut editor, EditAction::Redo);
        assert_eq!(editor.text(), text);
    }
    assert_eq!(editor.selection(), end);
}

// One undo removes a whole run of typing.
#[test]
fn typing_grouped_into_one_undo_step() {
    let mut editor = TextEditor::new("");
    type_ascii(&mut editor, "hello");
    apply(&mut editor, EditAction::Undo);
    assert_eq!(editor.text(), "");
    apply(&mut editor, EditAction::Redo);
    assert_eq!(editor.text(), "hello");
    assert_eq!(editor.selection().anchor(), 5);
}

// The spaces stay with the preceding word.
#[test]
fn a_new_word_starts_a_new_step() {
    let mut editor = TextEditor::new("");
    type_ascii(&mut editor, "hello world");
    apply(&mut editor, EditAction::Undo);
    assert_eq!(editor.text(), "hello ");
    apply(&mut editor, EditAction::Undo);
    assert_eq!(editor.text(), "");
}

// Consecutive spaces belong to the preceding word in the undo history.
#[test]
fn consecutive_spaces_stay_in_the_same_undo_step() {
    let mut editor = TextEditor::new("");
    type_ascii(&mut editor, "a  b");
    apply(&mut editor, EditAction::Undo);
    assert_eq!(editor.text(), "a  ");
    apply(&mut editor, EditAction::Undo);
    assert_eq!(editor.text(), "");
}

// A paste cannot join either neighbor.
#[test]
fn a_multi_grapheme_insert_is_its_own_step() {
    let mut editor = TextEditor::new("");
    type_ascii(&mut editor, "ab");
    apply(&mut editor, EditAction::Insert("cd".into()));
    type_ascii(&mut editor, "e");
    apply(&mut editor, EditAction::Undo);
    assert_eq!(editor.text(), "abcd");
    apply(&mut editor, EditAction::Undo);
    assert_eq!(editor.text(), "ab");
}

// Returning to the same position does not reopen the original group.
#[test]
fn a_move_closes_the_typing_group() {
    let mut editor = TextEditor::new("");
    type_ascii(&mut editor, "ab");
    go(&mut editor, Motion::DocumentStart);
    go(&mut editor, Motion::DocumentEnd);
    type_ascii(&mut editor, "c");
    apply(&mut editor, EditAction::Undo);
    assert_eq!(editor.text(), "ab");
}

// Redo cannot restore an abandoned edit over a new one.
#[test]
fn a_new_edit_clears_redo() {
    let mut editor = TextEditor::new("");
    type_ascii(&mut editor, "a");
    apply(&mut editor, EditAction::Undo);
    type_ascii(&mut editor, "b");
    apply(&mut editor, EditAction::Redo);
    assert_eq!(editor.text(), "b");
}

// A snapped caret may be beyond the bytes the group would undo.
#[test]
fn typing_after_a_new_flag_leaves_the_existing_indicator_intact() {
    let mut editor = TextEditor::new("🇵");
    apply(&mut editor, EditAction::Insert("🇯".into()));
    type_ascii(&mut editor, "x");
    apply(&mut editor, EditAction::Undo);
    assert_eq!(editor.text(), "🇯🇵");
    apply(&mut editor, EditAction::Undo);
    assert_eq!(editor.text(), "🇵");
}

// Undo restores the selected range and the active side of a soft wrap.
#[test]
fn undo_restores_the_selection_and_its_affinity() {
    let mut editor = TextEditor::new(WRAPPED);
    extend(&mut editor, Motion::VisualLineEnd);
    let before = editor.selection();
    type_ascii(&mut editor, "xy");
    apply(&mut editor, EditAction::Undo);
    assert_eq!(editor.text(), "xefghij\nxy");
    apply(&mut editor, EditAction::Undo);
    assert_eq!(editor.selection(), before);
    assert_eq!(editor.text(), WRAPPED);
}

// One grapheme can contain several scalars and still join a typing group.
#[test]
fn a_combining_sequence_joins_typing() {
    let mut editor = TextEditor::new("");
    type_ascii(&mut editor, "a");
    apply(&mut editor, EditAction::Insert("e\u{301}".into()));
    apply(&mut editor, EditAction::Undo);
    assert_eq!(editor.text(), "");
    apply(&mut editor, EditAction::Undo);
    assert_eq!(editor.text(), "");
}

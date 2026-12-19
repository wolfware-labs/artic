use crate::reactive::{Scope, assert_no_reactive_leaks, effect, flush_effects, live_counts};
use crate::text::{EditAction, Motion, TextEditor};
use pretty_assertions::assert_eq;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Applies one action and returns the active byte offset.
fn apply(editor: &mut TextEditor, action: EditAction) -> usize {
    editor.apply(action);
    editor.selection().active()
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
    assert_eq!(editor.selection().active(), start);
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
    let run = |e: &mut TextEditor| {
        go(e, Motion::GraphemeForward);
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

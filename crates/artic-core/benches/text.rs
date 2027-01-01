use artic_core::input::{Code, Key, KeyState, KeyValue, Modifiers, NamedKey, ShortcutStyle};
use artic_core::reactive::{assert_no_reactive_leaks, live_counts};
use artic_core::testing::FixedWidth;
use artic_core::text::{Affinity, EditAction, Motion, TextEditor, VisualLines};
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use pretty_assertions::assert_eq;
use std::hint::black_box;
use unicode_segmentation::UnicodeSegmentation;

const SAMPLE: &str = "naïve café 東京タワー мир!";
const LENGTH: usize = 14_400;

/// Moves the caret without extending the selection.
fn go(to: Motion) -> EditAction {
    EditAction::Move { to, extend: false }
}

/// Builds a fresh editor for each iteration and checks the result before timing the actions.
fn measure(
    c: &mut Criterion,
    name: &str,
    setup: impl Fn() -> TextEditor,
    run: impl Fn(&mut TextEditor),
    check: impl FnOnce(&mut TextEditor),
) {
    let mut editor = setup();
    run(&mut editor);
    check(&mut editor);
    c.bench_function(name, |b| {
        b.iter_batched_ref(&setup, &run, BatchSize::LargeInput)
    });
}

/// Checks both steps before timing a pair of actions that can cancel each other out.
fn measure_pair(
    c: &mut Criterion,
    name: &str,
    setup: impl Fn() -> TextEditor,
    first: impl Fn(&mut TextEditor),
    check_first: impl FnOnce(&TextEditor),
    second: impl Fn(&mut TextEditor),
    check_second: impl FnOnce(&TextEditor),
) {
    let mut editor = setup();
    first(&mut editor);
    check_first(&editor);
    second(&mut editor);
    check_second(&editor);
    c.bench_function(name, |b| {
        b.iter_batched_ref(
            &setup,
            |e| {
                first(e);
                black_box(e.selection());
                second(e);
            },
            BatchSize::LargeInput,
        )
    });
}

/// Repeats one command a fixed number of times.
fn repeat(editor: &mut TextEditor, lines: &dyn VisualLines, action: EditAction, count: usize) {
    for _ in 0..count {
        editor.apply(action.clone(), lines);
    }
}

/// Checks the byte offset and that the selection is collapsed.
fn check_caret(editor: &TextEditor, at: usize) {
    assert_eq!(editor.selection().active().offset, at);
    assert_eq!(editor.selection().anchor(), at);
}

/// Times movement over the entire mixed-script document and collapsing an extended selection.
fn moves(c: &mut Criterion, text: &str, lines: &dyn VisualLines) {
    let setup = || TextEditor::new(text);
    for (name, motion, count) in [
        ("text/move/grapheme", Motion::GraphemeForward, 8400),
        ("text/move/word", Motion::WordForward, 2401),
        ("text/move/visual_line", Motion::VisualLineDown, 210),
    ] {
        measure(
            c,
            name,
            setup,
            |e| repeat(e, lines, go(motion), count),
            |e| check_caret(e, LENGTH),
        );
    }
    measure_pair(
        c,
        "text/move/extend_and_collapse",
        setup,
        |e| {
            let extend = EditAction::Move {
                to: Motion::GraphemeForward,
                extend: true,
            };
            repeat(e, lines, extend, 10);
        },
        |e| {
            assert_eq!(e.selection().anchor(), 0);
            assert_eq!(e.selection().active().offset, "naïve café".len());
        },
        |e| e.apply(go(Motion::GraphemeBackward), lines),
        |e| check_caret(e, 0),
    );
    let middle = || {
        let mut editor = setup();
        repeat(&mut editor, lines, go(Motion::VisualLineDown), 105);
        check_caret(&editor, LENGTH / 2);
        editor
    };
    measure(
        c,
        "text/move/ends",
        middle,
        |e| {
            e.apply(EditAction::SelectAll, lines);
            for to in [
                Motion::LineStart,
                Motion::LineEnd,
                Motion::DocumentStart,
                Motion::DocumentEnd,
            ] {
                e.apply(go(to), lines);
            }
        },
        |e| check_caret(e, LENGTH),
    );
    measure_pair(
        c,
        "text/move/visual_line_ends",
        middle,
        |e| e.apply(go(Motion::VisualLineEnd), lines),
        |e| {
            check_caret(e, 7269);
            assert_eq!(e.selection().active().affinity, Affinity::Upstream);
        },
        |e| e.apply(go(Motion::VisualLineStart), lines),
        |e| check_caret(e, LENGTH / 2),
    );
}

/// Times edits on the mixed-script document, excluding setup and destruction.
fn edits(c: &mut Criterion, text: &str, lines: &dyn VisualLines) {
    let at_end = || {
        let mut e = TextEditor::new(text);
        e.apply(go(Motion::DocumentEnd), lines);
        e
    };
    measure(
        c,
        "text/insert/typing",
        at_end,
        |e| repeat(e, lines, EditAction::Insert("a".into()), 100),
        |e| {
            check_caret(e, LENGTH + 100);
            e.apply(EditAction::Undo, lines);
            assert_eq!(e.text(), text);
        },
    );
    measure(
        c,
        "text/insert/over_selection",
        || {
            let mut e = TextEditor::new(text);
            e.apply(EditAction::SelectAll, lines);
            e
        },
        |e| e.apply(EditAction::Insert("a".into()), lines),
        |e| assert_eq!(e.text(), "a"),
    );
    measure(
        c,
        "text/delete/grapheme_backward",
        at_end,
        |e| repeat(e, lines, EditAction::Delete(Motion::GraphemeBackward), 100),
        |e| assert_eq!(e.text(), &text[..14_226]),
    );
    measure(
        c,
        "text/delete/grapheme_forward",
        || TextEditor::new(text),
        |e| repeat(e, lines, EditAction::Delete(Motion::GraphemeForward), 100),
        |e| assert_eq!(e.text(), &text[172..]),
    );
    measure(
        c,
        "text/delete/word_backward",
        at_end,
        |e| repeat(e, lines, EditAction::Delete(Motion::WordBackward), 2400),
        |e| assert_eq!(e.text(), ""),
    );
    measure_pair(
        c,
        "text/undo_redo",
        || {
            let mut e = at_end();
            repeat(&mut e, lines, EditAction::Insert("ab".into()), 100);
            e
        },
        |e| repeat(e, lines, EditAction::Undo, 100),
        |e| {
            check_caret(e, LENGTH);
            assert_eq!(e.text(), text);
        },
        |e| repeat(e, lines, EditAction::Redo, 100),
        |e| {
            check_caret(e, LENGTH + 200);
            assert_eq!(e.text(), format!("{text}{}", "ab".repeat(100)));
        },
    );
}

/// Times reading a live editor and creating and freeing a new one.
fn reads(c: &mut Criterion, text: &str) {
    let baseline = live_counts();
    drop(TextEditor::new(text));
    assert_no_reactive_leaks(baseline);
    c.bench_function("text/new_and_drop", |b| {
        b.iter(|| drop(black_box(TextEditor::new(black_box(text)))))
    });
    let editor = TextEditor::new(text);
    let read = || {
        (
            editor.text(),
            editor.with_text(str::len),
            editor.selection(),
        )
    };
    let (copy, len, selection) = read();
    assert_eq!(copy, text);
    assert_eq!(len, LENGTH);
    assert_eq!(selection.active().offset, 0);
    c.bench_function("text/read", |b| b.iter(read));
}

/// Times individual motions with long lines and clusters.
fn long_shapes(c: &mut Criterion) {
    let width = FixedWidth { columns: 40 };
    let line = "word ".repeat(200_000);
    assert_eq!(line.len(), 1_000_000);
    assert_eq!(line.matches('\n').count(), 0);
    let lines = width.layout(&line);
    let mut editor = TextEditor::new(line);
    repeat(&mut editor, &lines, go(Motion::VisualLineDown), 12_500);
    check_caret(&editor, 500_000);
    let mut pair = || {
        editor.apply(go(Motion::WordForward), &lines);
        let end = editor.selection();
        editor.apply(go(Motion::WordBackward), &lines);
        (end, editor.selection())
    };
    let (end, start) = pair();
    assert_eq!(end.active().offset, 500_004);
    assert_eq!(start.active().offset, 500_000);
    c.bench_function("text/move/word_long_line", |b| b.iter(&mut pair));

    let cluster = format!("e{}", "\u{301}".repeat(10_000));
    assert_eq!(cluster.grapheme_indices(true).count(), 1);
    assert_eq!(cluster.len(), 20_001);
    let lines = width.layout(&cluster);
    measure(
        c,
        "text/move/grapheme_long_cluster",
        || TextEditor::new(&cluster),
        |e| e.apply(go(Motion::GraphemeForward), &lines),
        |e| check_caret(e, cluster.len()),
    );

    let flags = "🇯".repeat(10_000);
    assert_eq!(flags.chars().count(), 10_000);
    assert!(flags.chars().count().is_multiple_of(2));
    let lines = width.layout(&flags);
    measure(
        c,
        "text/move/regional_indicator_run",
        || {
            let mut e = TextEditor::new(&flags);
            e.apply(go(Motion::DocumentEnd), &lines);
            e
        },
        |e| e.apply(go(Motion::GraphemeBackward), &lines),
        |e| check_caret(e, flags.len() - 8),
    );
}

/// Keys the shortcut tables name, plus a Dvorak miss and a Cyrillic fallback hit, each on its own
/// physical key.
fn shortcut_keys() -> Vec<(KeyValue, Code)> {
    let character = |text: &str, code| (KeyValue::Character(text.into()), code);
    vec![
        (KeyValue::Named(NamedKey::ArrowLeft), Code::ArrowLeft),
        (KeyValue::Named(NamedKey::ArrowRight), Code::ArrowRight),
        (KeyValue::Named(NamedKey::ArrowUp), Code::ArrowUp),
        (KeyValue::Named(NamedKey::ArrowDown), Code::ArrowDown),
        (KeyValue::Named(NamedKey::Home), Code::Home),
        (KeyValue::Named(NamedKey::End), Code::End),
        (KeyValue::Named(NamedKey::Backspace), Code::Backspace),
        (KeyValue::Named(NamedKey::Delete), Code::Delete),
        character("a", Code::KeyA),
        character("z", Code::KeyZ),
        character("y", Code::KeyY),
        character(";", Code::KeyZ),
        character("я", Code::KeyZ),
    ]
}

/// Every shortcut key with each of the 16 combinations of the four modifiers.
fn shortcut_grid() -> Vec<Key> {
    let mut grid = Vec::new();
    for (logical, physical) in shortcut_keys() {
        for bits in 0..16_u8 {
            grid.push(Key {
                logical: logical.clone(),
                physical,
                state: KeyState::Down,
                repeat: false,
                modifiers: Modifiers {
                    shift: bits & 1 != 0,
                    control: bits & 2 != 0,
                    alt: bits & 4 != 0,
                    meta: bits & 8 != 0,
                },
            });
        }
    }
    grid
}

/// Names the style a case reads, which `native` reads inside the timed closure.
type Style = fn() -> ShortcutStyle;

/// Counts the keys of the grid that name an action under a style.
fn mapped(grid: &[Key], style: Style) -> usize {
    grid.iter()
        .filter(|key| EditAction::for_key(black_box(key), black_box(style())).is_some())
        .count()
}

/// Times the shortcut map over hits and misses of each style; the counts come from the committed
/// tables.
fn keymap(c: &mut Criterion) {
    const APPLE_HITS: usize = 36;
    const STANDARD_HITS: usize = 31;
    let grid = shortcut_grid();
    assert_eq!(grid.len(), 208);
    let native_hits = match ShortcutStyle::native() {
        ShortcutStyle::Apple => APPLE_HITS,
        ShortcutStyle::Standard => STANDARD_HITS,
    };
    let styles: [(&str, Style, usize); 3] = [
        ("text/keymap/apple", || ShortcutStyle::Apple, APPLE_HITS),
        (
            "text/keymap/standard",
            || ShortcutStyle::Standard,
            STANDARD_HITS,
        ),
        ("text/keymap/native", ShortcutStyle::native, native_hits),
    ];
    for (name, style, hits) in styles {
        assert_eq!(mapped(&grid, style), hits, "mapped keys of {name}");
        c.bench_function(name, |b| b.iter(|| mapped(&grid, style)));
    }
}

/// Runs the editor benchmarks with layout outside the timed operations.
fn text(c: &mut Criterion) {
    let sample = SAMPLE.repeat(400);
    assert_eq!(sample.len(), LENGTH);
    assert_eq!(sample.graphemes(true).count(), 8400);
    assert_eq!(sample.unicode_words().count(), 2400);
    let lines = FixedWidth { columns: 40 }.layout(&sample);
    moves(c, &sample, &lines);
    edits(c, &sample, &lines);
    reads(c, &sample);
    long_shapes(c);
    keymap(c);
}

criterion_group!(benches, text);
criterion_main!(benches);

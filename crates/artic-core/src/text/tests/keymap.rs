use super::{WRAPPED, apply};
use crate::input::{Code, Key, KeyState, KeyValue, Modifiers, NamedKey, ShortcutStyle};
use crate::text::{EditAction, Motion, TextEditor};
use pretty_assertions::assert_eq;

const APPLE: ShortcutStyle = ShortcutStyle::Apple;
const STANDARD: ShortcutStyle = ShortcutStyle::Standard;

/// A key's logical value and its physical code.
type Pressed = (KeyValue, Code);

/// One row of the table: the key, the modifiers held and the action it names.
struct Case {
    style: ShortcutStyle,
    key: Pressed,
    held: Modifiers,
    expect: Option<EditAction>,
}

/// The rows of the shortcut table, built up by style.
#[derive(Default)]
struct Table(Vec<Case>);

impl Table {
    /// Adds one row for the chord written as `ctrl+shift` and the like.
    fn row(
        &mut self,
        style: ShortcutStyle,
        key: &Pressed,
        chord: &str,
        expect: Option<EditAction>,
    ) {
        self.push(style, key, held(chord), expect);
    }

    /// Adds one row for modifiers already read.
    fn push(
        &mut self,
        style: ShortcutStyle,
        key: &Pressed,
        held: Modifiers,
        expect: Option<EditAction>,
    ) {
        self.0.push(Case {
            style,
            key: key.clone(),
            held,
            expect,
        });
    }

    /// Adds a row that both styles share.
    fn both(&mut self, key: &Pressed, chord: &str, expect: Option<EditAction>) {
        self.row(APPLE, key, chord, expect.clone());
        self.row(STANDARD, key, chord, expect);
    }

    /// Adds a motion row twice: without Shift it moves, with Shift it extends.
    fn motion(&mut self, style: ShortcutStyle, key: &Pressed, chord: &str, to: Motion) {
        let held = held(chord);
        let shifted = Modifiers {
            shift: true,
            ..held
        };
        self.push(style, key, held, Some(move_action(to, false)));
        self.push(style, key, shifted, Some(move_action(to, true)));
    }
}

/// A key with a character value on a physical key.
fn ch(text: &str, code: Code) -> Pressed {
    (KeyValue::Character(text.into()), code)
}

/// A key with a standard name on a physical key.
fn named(key: NamedKey, code: Code) -> Pressed {
    (KeyValue::Named(key), code)
}

/// The action of a motion, extending the selection or not.
fn move_action(to: Motion, extend: bool) -> EditAction {
    EditAction::Move { to, extend }
}

/// Reads a chord such as `ctrl+shift` into the modifiers it holds.
fn held(chord: &str) -> Modifiers {
    let mut modifiers = Modifiers::default();
    for name in chord.split('+').filter(|name| !name.is_empty()) {
        match name {
            "shift" => modifiers.shift = true,
            "ctrl" => modifiers.control = true,
            "alt" => modifiers.alt = true,
            "cmd" => modifiers.meta = true,
            other => panic!("unknown modifier {other}"),
        }
    }
    modifiers
}

/// A key event for a chord such as `ctrl+shift`.
fn key(pressed: &Pressed, chord: &str, state: KeyState, repeat: bool) -> Key {
    key_with(pressed, held(chord), state, repeat)
}

/// A key event holding the given modifiers.
fn key_with(pressed: &Pressed, modifiers: Modifiers, state: KeyState, repeat: bool) -> Key {
    Key {
        logical: pressed.0.clone(),
        physical: pressed.1,
        state,
        repeat,
        modifiers,
    }
}

/// Every row of the shortcut table, both styles, and the keys that must map to nothing.
fn the_table() -> Table {
    let left = named(NamedKey::ArrowLeft, Code::ArrowLeft);
    let right = named(NamedKey::ArrowRight, Code::ArrowRight);
    let up = named(NamedKey::ArrowUp, Code::ArrowUp);
    let down = named(NamedKey::ArrowDown, Code::ArrowDown);
    let home = named(NamedKey::Home, Code::Home);
    let end = named(NamedKey::End, Code::End);
    let backspace = named(NamedKey::Backspace, Code::Backspace);
    let delete = named(NamedKey::Delete, Code::Delete);
    let a = ch("a", Code::KeyA);
    let y = ch("y", Code::KeyY);
    let z = ch("z", Code::KeyZ);
    let mut t = Table::default();

    t.row(APPLE, &a, "cmd", Some(EditAction::SelectAll));
    t.row(STANDARD, &a, "ctrl", Some(EditAction::SelectAll));
    t.row(APPLE, &z, "cmd", Some(EditAction::Undo));
    t.row(STANDARD, &z, "ctrl", Some(EditAction::Undo));
    t.row(APPLE, &z, "cmd+shift", Some(EditAction::Redo));
    t.row(STANDARD, &z, "ctrl+shift", Some(EditAction::Redo));
    t.row(STANDARD, &y, "ctrl", Some(EditAction::Redo));
    t.row(APPLE, &y, "cmd", None);

    for style in [APPLE, STANDARD] {
        t.motion(style, &left, "", Motion::GraphemeBackward);
        t.motion(style, &right, "", Motion::GraphemeForward);
        t.motion(style, &up, "", Motion::VisualLineUp);
        t.motion(style, &down, "", Motion::VisualLineDown);
        t.motion(style, &home, "", Motion::VisualLineStart);
        t.motion(style, &end, "", Motion::VisualLineEnd);
    }
    t.motion(APPLE, &left, "alt", Motion::WordBackward);
    t.motion(APPLE, &right, "alt", Motion::WordForward);
    t.motion(APPLE, &left, "cmd", Motion::VisualLineStart);
    t.motion(APPLE, &right, "cmd", Motion::VisualLineEnd);
    t.motion(APPLE, &up, "cmd", Motion::DocumentStart);
    t.motion(APPLE, &down, "cmd", Motion::DocumentEnd);
    t.motion(STANDARD, &left, "ctrl", Motion::WordBackward);
    t.motion(STANDARD, &right, "ctrl", Motion::WordForward);
    t.motion(STANDARD, &home, "ctrl", Motion::DocumentStart);
    t.motion(STANDARD, &end, "ctrl", Motion::DocumentEnd);

    t.both(
        &backspace,
        "",
        Some(EditAction::Delete(Motion::GraphemeBackward)),
    );
    t.both(
        &backspace,
        "shift",
        Some(EditAction::Delete(Motion::GraphemeBackward)),
    );
    t.both(
        &delete,
        "",
        Some(EditAction::Delete(Motion::GraphemeForward)),
    );
    t.row(
        APPLE,
        &backspace,
        "alt",
        Some(EditAction::Delete(Motion::WordBackward)),
    );
    t.row(
        APPLE,
        &delete,
        "alt",
        Some(EditAction::Delete(Motion::WordForward)),
    );
    t.row(
        APPLE,
        &backspace,
        "cmd",
        Some(EditAction::Delete(Motion::VisualLineStart)),
    );
    t.row(
        APPLE,
        &delete,
        "cmd",
        Some(EditAction::Delete(Motion::VisualLineEnd)),
    );
    t.row(
        STANDARD,
        &backspace,
        "ctrl",
        Some(EditAction::Delete(Motion::WordBackward)),
    );
    t.row(
        STANDARD,
        &delete,
        "ctrl",
        Some(EditAction::Delete(Motion::WordForward)),
    );
    t.row(STANDARD, &backspace, "cmd", None);
    t.row(STANDARD, &delete, "cmd", None);

    t.both(&delete, "shift", None);
    t.both(&a, "ctrl+shift", None);
    t.both(&a, "", None);
    t.both(&z, "ctrl+alt", None);
    t.row(APPLE, &left, "cmd+alt", None);
    t.row(APPLE, &left, "ctrl", None);
    t.row(STANDARD, &left, "alt", None);
    t.row(STANDARD, &z, "cmd", None);
    t.row(APPLE, &z, "ctrl", None);
    t.row(STANDARD, &up, "ctrl", None);
    t.row(APPLE, &home, "cmd", None);
    t.both(&named(NamedKey::Enter, Code::Enter), "", None);
    t.both(&named(NamedKey::Tab, Code::Tab), "", None);
    t.both(&named(NamedKey::PageUp, Code::PageUp), "", None);
    for page in [
        named(NamedKey::PageDown, Code::PageDown),
        ch(" ", Code::Space),
    ] {
        t.both(&page, "", None);
        t.row(APPLE, &page, "cmd", None);
        t.row(STANDARD, &page, "ctrl", None);
    }
    t.both(&(KeyValue::Dead, Code::KeyA), "ctrl", None);
    t.both(&(KeyValue::Unidentified, Code::KeyZ), "ctrl", None);

    t.row(
        STANDARD,
        &ch("Z", Code::KeyZ),
        "ctrl",
        Some(EditAction::Undo),
    );
    t.row(
        APPLE,
        &ch("Z", Code::KeyZ),
        "cmd+shift",
        Some(EditAction::Redo),
    );
    t.row(
        STANDARD,
        &ch("A", Code::KeyA),
        "ctrl",
        Some(EditAction::SelectAll),
    );
    t.row(
        STANDARD,
        &ch("я", Code::KeyZ),
        "ctrl",
        Some(EditAction::Undo),
    );
    t.row(
        STANDARD,
        &ch("н", Code::KeyY),
        "ctrl",
        Some(EditAction::Redo),
    );
    t.row(
        STANDARD,
        &ch("ф", Code::KeyA),
        "ctrl",
        Some(EditAction::SelectAll),
    );
    t.row(
        STANDARD,
        &ch("z", Code::KeyW),
        "ctrl",
        Some(EditAction::Undo),
    );
    t.row(STANDARD, &ch(";", Code::KeyZ), "ctrl", None);
    t.row(STANDARD, &ch("", Code::KeyZ), "ctrl", None);
    t.row(STANDARD, &ch("яя", Code::KeyZ), "ctrl", None);
    t.row(STANDARD, &ch("я", Code::KeyW), "ctrl", None);
    t.row(
        STANDARD,
        &ch("Я", Code::KeyZ),
        "ctrl+shift",
        Some(EditAction::Redo),
    );
    t.row(
        APPLE,
        &ch("я", Code::KeyZ),
        "cmd+shift",
        Some(EditAction::Redo),
    );
    t
}

// Every cell of the shortcut table holds for both styles, and a chord with an extra modifier or a
// key outside the table maps to nothing.
#[test]
fn shortcut_map_for_both_platforms() {
    for case in the_table().0 {
        let pressed = key_with(&case.key, case.held, KeyState::Down, false);
        assert_eq!(
            EditAction::for_key(&pressed, case.style),
            case.expect,
            "{:?} {:?} holding {:?}",
            case.style,
            case.key,
            case.held,
        );
    }
}

// A key release names no action, so one press undoes once.
#[test]
fn key_up_maps_nothing() {
    let z = ch("z", Code::KeyZ);
    for (style, chord) in [(APPLE, "cmd"), (STANDARD, "ctrl")] {
        let released = key(&z, chord, KeyState::Up, false);
        assert_eq!(EditAction::for_key(&released, style), None, "{style:?}");
    }
}

// A held key repeats its action as a press does.
#[test]
fn repeat_maps_like_a_press() {
    let left = named(NamedKey::ArrowLeft, Code::ArrowLeft);
    for style in [APPLE, STANDARD] {
        let repeated = key(&left, "", KeyState::Down, true);
        assert_eq!(
            EditAction::for_key(&repeated, style),
            Some(move_action(Motion::GraphemeBackward, false)),
            "{style:?}",
        );
    }
}

// The Cmd+Backspace and Cmd+Delete rows delete to the ends of the visual line, not the logical one.
#[test]
fn command_deletes_stop_at_the_visual_line_ends() {
    let backspace = named(NamedKey::Backspace, Code::Backspace);
    let delete = named(NamedKey::Delete, Code::Delete);
    for (caret, pressed, expect) in [
        (6, &backspace, "abcdghij\nxy"),
        (6, &delete, "abcdefij\nxy"),
        (9, &delete, "abcdefghi\nxy"),
        (12, &backspace, "abcdefghij\ny"),
    ] {
        let mut editor = TextEditor::new(WRAPPED);
        for _ in 0..caret {
            super::go(&mut editor, Motion::GraphemeForward);
        }
        let action = EditAction::for_key(&key(pressed, "cmd", KeyState::Down, false), APPLE)
            .expect("a Cmd delete row");
        apply(&mut editor, action);
        assert_eq!(editor.text(), expect, "caret {caret} with {pressed:?}");
    }
}

// A single non-ASCII letter on the physical Z key undoes even on a Latin layout such as BEPO.
#[test]
fn a_latin_letter_beyond_ascii_falls_back_to_the_physical_key() {
    let pressed = key(&ch("à", Code::KeyZ), "ctrl", KeyState::Down, false);
    assert_eq!(
        EditAction::for_key(&pressed, STANDARD),
        Some(EditAction::Undo)
    );
}

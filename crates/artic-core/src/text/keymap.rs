use super::{EditAction, Motion};
use crate::input::{Code, Key, KeyState, KeyValue, Modifiers, NamedKey, ShortcutStyle};

/// The key a row names.
#[derive(Clone, Copy)]
enum RowKey {
    /// A key with a standard name.
    Named(NamedKey),
    /// An ASCII letter in lower case, and the physical key a single non-ASCII character falls back
    /// to.
    Letter(char, Code),
}

/// What a row does to the editor.
#[derive(Clone, Copy)]
enum Act {
    /// Moves the caret; Shift held extends the selection.
    Move(Motion),
    /// Deletes toward a destination.
    Delete(Motion),
    /// Selects the whole document.
    SelectAll,
    /// Reverses the last edit.
    Undo,
    /// Restores the last undone edit.
    Redo,
}

impl Act {
    /// The action, with `extend` read only by a motion.
    fn edit(self, extend: bool) -> EditAction {
        match self {
            Self::Move(to) => EditAction::Move { to, extend },
            Self::Delete(to) => EditAction::Delete(to),
            Self::SelectAll => EditAction::SelectAll,
            Self::Undo => EditAction::Undo,
            Self::Redo => EditAction::Redo,
        }
    }
}

/// One shortcut: a key, the modifiers held exactly, and the action.
#[derive(Clone, Copy)]
struct Row {
    key: RowKey,
    modifiers: Modifiers,
    act: Act,
}

/// Shift alone.
const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..Modifiers::NONE
};
/// Control alone.
const CONTROL: Modifiers = Modifiers {
    control: true,
    ..Modifiers::NONE
};
/// Alt or Option alone.
const ALT: Modifiers = Modifiers {
    alt: true,
    ..Modifiers::NONE
};
/// Command alone, the Windows key elsewhere.
const COMMAND: Modifiers = Modifiers {
    meta: true,
    ..Modifiers::NONE
};

/// A row for a named key.
const fn row(key: NamedKey, modifiers: Modifiers, act: Act) -> Row {
    Row {
        key: RowKey::Named(key),
        modifiers,
        act,
    }
}

/// A row for an ASCII letter and the physical key its fallback reads.
const fn letter(letter: char, code: Code, modifiers: Modifiers, act: Act) -> Row {
    Row {
        key: RowKey::Letter(letter, code),
        modifiers,
        act,
    }
}

/// The rows that differ between the styles only by the shortcut modifier.
fn shared(style: ShortcutStyle) -> [Row; 3] {
    let shortcut = style.shortcut_modifier();
    [
        letter('a', Code::KeyA, shortcut, Act::SelectAll),
        letter('z', Code::KeyZ, shortcut, Act::Undo),
        letter(
            'z',
            Code::KeyZ,
            Modifiers {
                shift: true,
                ..shortcut
            },
            Act::Redo,
        ),
    ]
}

/// The rows both styles read the same way.
const COMMON: &[Row] = &[
    row(
        NamedKey::ArrowLeft,
        Modifiers::NONE,
        Act::Move(Motion::GraphemeBackward),
    ),
    row(
        NamedKey::ArrowRight,
        Modifiers::NONE,
        Act::Move(Motion::GraphemeForward),
    ),
    row(
        NamedKey::ArrowUp,
        Modifiers::NONE,
        Act::Move(Motion::VisualLineUp),
    ),
    row(
        NamedKey::ArrowDown,
        Modifiers::NONE,
        Act::Move(Motion::VisualLineDown),
    ),
    row(
        NamedKey::Home,
        Modifiers::NONE,
        Act::Move(Motion::VisualLineStart),
    ),
    row(
        NamedKey::End,
        Modifiers::NONE,
        Act::Move(Motion::VisualLineEnd),
    ),
    row(
        NamedKey::Backspace,
        Modifiers::NONE,
        Act::Delete(Motion::GraphemeBackward),
    ),
    row(
        NamedKey::Backspace,
        SHIFT,
        Act::Delete(Motion::GraphemeBackward),
    ),
    row(
        NamedKey::Delete,
        Modifiers::NONE,
        Act::Delete(Motion::GraphemeForward),
    ),
];

/// The rows only the Apple style has.
const APPLE: &[Row] = &[
    row(NamedKey::ArrowLeft, ALT, Act::Move(Motion::WordBackward)),
    row(NamedKey::ArrowRight, ALT, Act::Move(Motion::WordForward)),
    row(
        NamedKey::ArrowLeft,
        COMMAND,
        Act::Move(Motion::VisualLineStart),
    ),
    row(
        NamedKey::ArrowRight,
        COMMAND,
        Act::Move(Motion::VisualLineEnd),
    ),
    row(NamedKey::ArrowUp, COMMAND, Act::Move(Motion::DocumentStart)),
    row(NamedKey::ArrowDown, COMMAND, Act::Move(Motion::DocumentEnd)),
    row(NamedKey::Backspace, ALT, Act::Delete(Motion::WordBackward)),
    row(NamedKey::Delete, ALT, Act::Delete(Motion::WordForward)),
    row(
        NamedKey::Backspace,
        COMMAND,
        Act::Delete(Motion::VisualLineStart),
    ),
    row(
        NamedKey::Delete,
        COMMAND,
        Act::Delete(Motion::VisualLineEnd),
    ),
];

/// The rows only the standard style has.
const STANDARD: &[Row] = &[
    letter('y', Code::KeyY, CONTROL, Act::Redo),
    row(
        NamedKey::ArrowLeft,
        CONTROL,
        Act::Move(Motion::WordBackward),
    ),
    row(
        NamedKey::ArrowRight,
        CONTROL,
        Act::Move(Motion::WordForward),
    ),
    row(NamedKey::Home, CONTROL, Act::Move(Motion::DocumentStart)),
    row(NamedKey::End, CONTROL, Act::Move(Motion::DocumentEnd)),
    row(
        NamedKey::Backspace,
        CONTROL,
        Act::Delete(Motion::WordBackward),
    ),
    row(NamedKey::Delete, CONTROL, Act::Delete(Motion::WordForward)),
];

impl RowKey {
    /// Whether a key's logical value names this key.
    fn names(self, key: &Key) -> bool {
        match (self, &key.logical) {
            (Self::Named(named), KeyValue::Named(pressed)) => named == *pressed,
            (Self::Letter(letter, code), KeyValue::Character(text)) => {
                let mut chars = text.chars();
                match (chars.next(), chars.next()) {
                    (Some(only), None) if only.is_ascii() => only.eq_ignore_ascii_case(&letter),
                    (Some(_), None) => key.physical == code,
                    _ => false,
                }
            }
            _ => false,
        }
    }
}

impl Row {
    /// The action this row gives a key, when the key and the modifiers held match it.
    fn action(self, key: &Key) -> Option<EditAction> {
        if !self.key.names(key) {
            return None;
        }
        let mut held = key.modifiers;
        if matches!(self.act, Act::Move(_)) {
            held.shift = false;
        }
        (held == self.modifiers).then(|| self.act.edit(key.modifiers.shift))
    }
}

impl EditAction {
    /// The editing action a key press names under a platform's shortcut style, or `None` when the
    /// key is not an editing shortcut and the control should let it bubble.
    ///
    /// Only a press maps, a repeat included. The modifiers held must be exactly a row's; Shift held
    /// extends a motion. Letters match the logical character ignoring case; a layout whose key
    /// types a single non-ASCII character falls back to the physical key.
    #[must_use]
    pub fn for_key(key: &Key, style: ShortcutStyle) -> Option<Self> {
        if key.state != KeyState::Down {
            return None;
        }
        let own = match style {
            ShortcutStyle::Apple => APPLE,
            ShortcutStyle::Standard => STANDARD,
        };
        shared(style)
            .iter()
            .chain(COMMON)
            .chain(own)
            .find_map(|row| row.action(key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A row built at run time holds the key, modifiers and action it was given.
    #[test]
    fn row_keeps_its_arguments() {
        let built = row(NamedKey::Backspace, ALT, Act::Delete(Motion::WordBackward));
        assert!(matches!(built.key, RowKey::Named(NamedKey::Backspace)));
        assert_eq!(built.modifiers, ALT);
        assert!(matches!(built.act, Act::Delete(Motion::WordBackward)));
    }
}

# Design: The text editor

Issue: #88. Builds on: signals (#8), [text shaping and fonts](text.md) (#37). Unblocks: #89, #90, #91.

`artic_core::text::TextEditor` owns the text, selection and edit history for one control. A control sends an `EditAction` to `apply` and supplies the current layout for visual motions. The editor starts with the caret at byte zero.

## The buffer and its readers

For a form field, a `String` keeps the text contiguous and lets the editor lend the same `&str` to a reader or a layout engine. Inserting or deleting in the middle moves the bytes that follow. That cost grows with the size of the field.

The editor owns an unscoped `Signal<String>`. The editor survives disposal of the scope that created it. Dropping the editor frees the signal unless the thread is already tearing down its reactive runtime, which frees the signal itself.

`with_text` borrows the string and `text` copies it. Both subscribe the running observer. The editor keeps the signal private so that all writes update the selection and history together. A change to the bytes notifies readers once. Moving the caret and replacing text with identical bytes leave readers alone. Neither reading the selection nor applying an action subscribes the caller.

## Positions and movement

The anchor is where a selection starts. Its active end is a caret. Both positions are UTF-8 byte offsets on extended grapheme boundaries, which `unicode-segmentation` finds using the Unicode text segmentation rules. Parley also uses byte offsets for cursors, so layout and editing share a unit. A step crosses a whole grapheme, even when it contains several scalars. The editor preserves the original spelling. For example, precomposed `é` occupies two bytes and `e` followed by U+0301 occupies three.

Extending a selection moves only the active end. A plain grapheme move collapses a selection to its earlier or later end, according to direction. Other plain moves go from the active end and bring the anchor along. `SelectAll` puts the anchor at the start and the caret at the end.

Word motion segments the text from the caret in the direction of travel. A segment counts as a word if it contains an alphabetic or numeric character. Forward goes to the end of the next word and backward to its start. If that position falls inside a grapheme, the caret rounds to the boundary in the direction of travel. The same rule applies on every platform.

Starting at the caret can change the word boundaries. In `"я:\u{0E31}a"`, `WordForward` from byte 2 stops at byte 6. The segment `":\u{0E31}"` counts as a word because the combining mark U+0E31 has the Unicode `Alphabetic` property. Segmenting the whole string would give one word ending at byte 7.

A logical line ends at `\n`. A CRLF pair is a single grapheme and line end stops before the pair. A lone carriage return stays inside the line. Document start and end go to zero and the buffer length.

## Wrapped lines

The control supplies a `VisualLines` implementation describing the editor's current text. It refreshes the layout after a text or wrapping change. The hook gives the current line's byte range, the caret's horizontal position and the nearest caret on an adjacent line at a requested position.

At a soft wrap, one byte offset belongs to two lines. `Affinity::Upstream` puts the caret at the end of the earlier line and `Downstream` at the start of the next. Moving to a visual line end sets upstream affinity, so moving to the line start next stays on that line. Vertical movement preserves the affinity returned by `caret_at` so a target at a wrap stays on the intended row. Other moves use downstream affinity.

The first vertical move remembers the caret's horizontal position. Consecutive vertical moves aim for it even after crossing a shorter line. Any other action clears it. Up on the first line reaches the start of the document and down on the last reaches its end.

The editor clamps offsets from the layout to the buffer length and rounds them down to grapheme boundaries. It ignores a line range that excludes the active caret. Tests use `testing::FixedWidth`, which keeps one caret position per grapheme plus the end of each line and wraps after a fixed number of columns.

## Edits and undo

Inserting replaces the selection. Deleting removes the selection or, if empty, the bytes between the caret and the motion's target. Either operation can join neighboring graphemes. The caret rounds forward after an insertion so it stays past the typed text. After a deletion it rounds back to the start of any newly joined cluster.

An undo step stores the replaced and inserted bytes, their starting offset and the selections before and after the edit. Undo replaces the inserted bytes with the removed ones and restores the earlier selection. Redo reverses that operation. A new edit discards the redo stack. The history has no size limit.

Typing joins the preceding step only for adjacent inserts of one grapheme each, with an empty selection. The first nonspace after whitespace starts a new step. For example, undo after typing `hello world` leaves `hello `. Inserting several graphemes at once, replacing a selection, moving, deleting, selecting all, undoing or redoing closes the group. No timer is involved.

## Shortcuts

`EditAction::for_key` reads one `Key` under a `ShortcutStyle` and returns the action it names, or `None` when the key is not an editing shortcut, so the control lets it bubble. It inserts nothing: typed text arrives as `TextInput`.

`ShortcutStyle` is `Apple` or `Standard`. `ShortcutStyle::native` is the build target's default, `Apple` on macOS and iOS and `Standard` elsewhere, a web build included. A control takes its style from its host or app context, so a host that knows the page runs on a Mac passes `Apple`. `ShortcutStyle::shortcut_modifier` is Command on `Apple` and Control on `Standard`: the one place that turns a written Ctrl into Cmd.

- Only a press maps. A repeat maps as a press, so a held arrow or Ctrl+Z repeats. A release maps nothing.
- The modifiers held must equal the row's exactly. Ctrl+Shift+A, Cmd+Alt+Left and the Control+Alt chord that types AltGr characters on Windows map nothing.
- A motion row is written without Shift. Shift held extends the selection and Shift released moves the caret.
- A letter matches the logical character, ignoring case. When the logical value is one character that is not ASCII, such as a Cyrillic letter, the physical key decides. An ASCII character never falls back: on Dvorak the physical Z key types a semicolon, and Ctrl+; does not undo. An empty value or several characters map nothing.
- Enter, Tab, Space, Page Up, Page Down, dead keys, unidentified keys and every key outside the table map nothing. Enter belongs to the control, Tab to focus and paging to the viewport.
- Shift+Backspace deletes like Backspace. Shift+Delete maps nothing.

| Action | `Apple` | `Standard` |
|---|---|---|
| Select all | Cmd+A | Ctrl+A |
| Undo | Cmd+Z | Ctrl+Z |
| Redo | Cmd+Shift+Z | Ctrl+Y, Ctrl+Shift+Z |
| Grapheme backward, forward (Shift extends) | Left, Right | Left, Right |
| Word backward, forward (Shift extends) | Alt+Left, Alt+Right | Ctrl+Left, Ctrl+Right |
| Visual line up, down (Shift extends) | Up, Down | Up, Down |
| Visual line start, end (Shift extends) | Cmd+Left, Cmd+Right, Home, End | Home, End |
| Document start, end (Shift extends) | Cmd+Up, Cmd+Down | Ctrl+Home, Ctrl+End |
| Delete grapheme backward, forward | Backspace, Shift+Backspace, Delete | Backspace, Shift+Backspace, Delete |
| Delete word backward, forward | Alt+Backspace, Alt+Delete | Ctrl+Backspace, Ctrl+Delete |
| Delete to visual line start, end | Cmd+Backspace, Cmd+Delete | none |

## Later work

The text box in #89 supplies shaped lines and needs editor actions for clicks, double-click word selection and replacing the text from a bound property. It also delivers the shortcut style to controls at run time. Visual left and right in bidirectional text belong to #170. Input method composition belongs to #90. Clipboard actions belong to #91, which adds its rows to the shared rows of the shortcut map, and the key gesture of #99 resolves a written Ctrl through `ShortcutStyle::shortcut_modifier`.

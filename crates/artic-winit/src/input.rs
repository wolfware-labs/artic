//! Input state for one window.

use crate::keys;
use artic_platform::{
    HostEvent, Key, KeyState, Modifiers, PhysicalPoint, Pointer, PointerButton, PointerButtons,
    PointerId, PointerKind, PointerPhase, PointerWheel, TextInput, WheelDelta,
};
use artic_render::SurfaceId;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::keyboard::{Key as WinitKey, PhysicalKey, SmolStr};
#[cfg(modifier_supplement)]
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

/// The fields of a keyboard event used to report a key and its text.
#[derive(Debug, Clone, Copy)]
pub struct KeyParts<'a> {
    /// The key according to the active layout.
    pub logical: &'a WinitKey,
    /// The key's physical location.
    pub physical: PhysicalKey,
    /// Whether the key was pressed or released.
    pub state: ElementState,
    /// Whether the platform repeated the press.
    pub repeat: bool,
    /// The text produced by the key, if any.
    pub text: Option<&'a str>,
    /// The text with all modifiers applied where available, otherwise the same as `text`.
    pub modified: Option<&'a str>,
    /// Whether the platform synthesized the event.
    pub synthetic: bool,
}

/// The columns of the text rule table in `docs/design/host.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Platform {
    /// The Windows column, where a left Control+Alt chord types AltGr characters. The AltGr key
    /// itself clears both flags.
    Windows,
    /// The macOS column, where Option can type text.
    Mac,
    /// The Unix column, where AltGr leaves the Alt flag clear.
    Unix,
}

impl Platform {
    /// The text rule column in `docs/design/host.md` for the build target.
    const CURRENT: Platform = if cfg!(target_os = "windows") {
        Self::Windows
    } else if cfg!(target_os = "macos") {
        Self::Mac
    } else {
        Self::Unix
    };

    /// Whether the held modifiers allow text under the table in `docs/design/host.md`.
    /// Shift never changes the row.
    fn types_text(self, modifiers: Modifiers) -> bool {
        if modifiers.meta {
            return false;
        }
        match (self, modifiers.control, modifiers.alt) {
            (_, false, false) => true,
            (_, true, false) => false,
            (Self::Windows, true, true) => true,
            (_, true, true) => false,
            (Self::Mac, false, true) => true,
            (_, false, true) => false,
        }
    }
}

/// The state needed to place a window's next input event.
#[derive(Debug)]
pub struct Input {
    /// The column to use in the text rule table in `docs/design/host.md`.
    platform: Platform,
    modifiers: Modifiers,
    buttons: PointerButtons,
    position: Option<PhysicalPoint>,
    enter_pending: bool,
}

impl Default for Input {
    fn default() -> Self {
        Self {
            platform: Platform::CURRENT,
            modifiers: Modifiers::default(),
            buttons: PointerButtons::default(),
            position: None,
            enter_pending: true,
        }
    }
}

impl Input {
    /// Starts a window with a given text rule column from `docs/design/host.md`.
    #[cfg(test)]
    fn on(platform: Platform) -> Self {
        Self {
            platform,
            ..Self::default()
        }
    }

    /// The events to deliver in order, including an enter before a move or text after a key.
    pub fn translate(&mut self, surface: SurfaceId, event: &WindowEvent) -> [Option<HostEvent>; 2] {
        match event {
            WindowEvent::ModifiersChanged(modifiers) => {
                let state = modifiers.state();
                self.modifiers = Modifiers {
                    shift: state.shift_key(),
                    control: state.control_key(),
                    alt: state.alt_key(),
                    meta: state.super_key(),
                };
            }
            WindowEvent::CursorEntered { .. } => self.enter_pending = true,
            WindowEvent::CursorMoved { position, .. } => {
                self.position = Some(PhysicalPoint {
                    x: position.x as f32,
                    y: position.y as f32,
                });
                let moved = self.pointer(surface, PointerPhase::Move);
                if std::mem::take(&mut self.enter_pending) {
                    return [self.pointer(surface, PointerPhase::Enter), moved];
                }
                return [moved, None];
            }
            WindowEvent::CursorLeft { .. } => {
                self.enter_pending = false;
                let leave = self.pointer(surface, PointerPhase::Leave);
                self.position = None;
                return [leave, None];
            }
            WindowEvent::MouseInput { button, state, .. } => {
                let button = match button {
                    MouseButton::Left => PointerButton::Primary,
                    MouseButton::Right => PointerButton::Secondary,
                    MouseButton::Middle => PointerButton::Auxiliary,
                    MouseButton::Back => PointerButton::Back,
                    MouseButton::Forward => PointerButton::Forward,
                    MouseButton::Other(id) => PointerButton::Other(*id),
                };
                let pressed = *state == ElementState::Pressed;
                let phase = if pressed {
                    PointerPhase::Down(button)
                } else {
                    PointerPhase::Up(button)
                };
                self.buttons.set(button, pressed);
                return [self.pointer(surface, phase), None];
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let wheel = self.position.map(|position| HostEvent::PointerWheel {
                    surface,
                    wheel: PointerWheel {
                        position,
                        modifiers: self.modifiers,
                        delta: match delta {
                            MouseScrollDelta::LineDelta(x, y) => WheelDelta::Lines { x: -x, y: -y },
                            MouseScrollDelta::PixelDelta(p) => WheelDelta::Pixels {
                                x: -p.x as f32,
                                y: -p.y as f32,
                            },
                        },
                    },
                });
                return [wheel, None];
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => {
                #[cfg(modifier_supplement)]
                let modified = modified_text(event);
                #[cfg(not(modifier_supplement))]
                let modified = event.text.as_deref();
                let key = key_parts(
                    &event.logical_key,
                    event.physical_key,
                    event.state,
                    event.repeat,
                    &event.text,
                    modified,
                    *is_synthetic,
                );
                return self.key(surface, key);
            }
            _ => {}
        }
        [None, None]
    }

    /// A mouse event at the last known position, if the window has one.
    fn pointer(&self, surface: SurfaceId, phase: PointerPhase) -> Option<HostEvent> {
        Some(HostEvent::Pointer {
            surface,
            pointer: Pointer {
                id: PointerId::MOUSE,
                kind: PointerKind::Mouse,
                phase,
                position: self.position?,
                buttons: self.buttons,
                modifiers: self.modifiers,
                pressure: None,
                tilt: None,
            },
        })
    }

    /// Translates the key and its text with this window's modifiers.
    pub fn key(&self, surface: SurfaceId, key: KeyParts<'_>) -> [Option<HostEvent>; 2] {
        let pressed = key.state == ElementState::Pressed;
        if pressed && key.synthetic {
            return [None, None];
        }
        let text = key.text.and(key.modified);
        let key = Key {
            logical: keys::logical(key.logical),
            physical: keys::physical(key.physical),
            state: if pressed {
                KeyState::Down
            } else {
                KeyState::Up
            },
            repeat: key.repeat,
            modifiers: self.modifiers,
        };
        let text = text
            .filter(|text| pressed && !text.is_empty() && !text.chars().any(char::is_control))
            .filter(|_| self.platform.types_text(self.modifiers))
            .map(|text| HostEvent::TextInput {
                surface,
                text: TextInput {
                    text: text.to_owned(),
                },
            });
        [Some(HostEvent::Key { surface, key }), text]
    }
}

/// Borrows the key and its text from the public fields of a keyboard event.
pub fn key_parts<'a>(
    logical: &'a WinitKey,
    physical: PhysicalKey,
    state: ElementState,
    repeat: bool,
    text: &'a Option<SmolStr>,
    modified: Option<&'a str>,
    synthetic: bool,
) -> KeyParts<'a> {
    KeyParts {
        logical,
        physical,
        state,
        repeat,
        text: text.as_deref(),
        modified,
        synthetic,
    }
}

/// The key's text with all modifiers applied.
#[cfg(modifier_supplement)]
fn modified_text(event: &impl KeyEventExtModifierSupplement) -> Option<&str> {
    event.text_with_all_modifiers()
}

#[cfg(test)]
mod tests {
    use super::*;
    use artic_platform::{Code, KeyValue};
    use pretty_assertions::assert_eq;
    use winit::dpi::PhysicalPosition;
    use winit::event::{DeviceId, Touch, TouchPhase};
    use winit::keyboard::{KeyCode, ModifiersState};

    const SURFACE: SurfaceId = SurfaceId::new(7);
    const HERE: PhysicalPoint = PhysicalPoint { x: 10.0, y: 20.0 };

    /// A move to a position in device pixels.
    fn moved(x: f64, y: f64) -> WindowEvent {
        WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: PhysicalPosition::new(x, y),
        }
    }

    /// A window whose cursor has reached HERE.
    fn positioned() -> Input {
        let mut input = Input::default();
        input.translate(SURFACE, &moved(10.0, 20.0));
        input
    }

    /// A mouse press or release.
    fn mouse(button: MouseButton, state: ElementState) -> WindowEvent {
        WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state,
            button,
        }
    }

    /// The expected mouse event with its position, phase and held buttons.
    fn pointer(
        position: PhysicalPoint,
        phase: PointerPhase,
        buttons: PointerButtons,
    ) -> Option<HostEvent> {
        Some(HostEvent::Pointer {
            surface: SURFACE,
            pointer: Pointer {
                id: PointerId::MOUSE,
                kind: PointerKind::Mouse,
                position,
                phase,
                buttons,
                pressure: None,
                tilt: None,
                modifiers: Modifiers::default(),
            },
        })
    }

    // Each button changes its own flag before the event reaches the app.
    #[test]
    fn normalize_mouse_button() {
        let mut input = positioned();
        let none = PointerButtons::default();
        for (button, mapped, held) in [
            (
                MouseButton::Left,
                PointerButton::Primary,
                PointerButtons {
                    primary: true,
                    ..none
                },
            ),
            (
                MouseButton::Right,
                PointerButton::Secondary,
                PointerButtons {
                    secondary: true,
                    ..none
                },
            ),
            (
                MouseButton::Middle,
                PointerButton::Auxiliary,
                PointerButtons {
                    auxiliary: true,
                    ..none
                },
            ),
            (
                MouseButton::Back,
                PointerButton::Back,
                PointerButtons { back: true, ..none },
            ),
            (
                MouseButton::Forward,
                PointerButton::Forward,
                PointerButtons {
                    forward: true,
                    ..none
                },
            ),
            (MouseButton::Other(9), PointerButton::Other(9), none),
        ] {
            assert_eq!(
                input.translate(SURFACE, &mouse(button, ElementState::Pressed)),
                [pointer(HERE, PointerPhase::Down(mapped), held), None]
            );
            assert_eq!(
                input.translate(SURFACE, &mouse(button, ElementState::Released)),
                [pointer(HERE, PointerPhase::Up(mapped), none), None]
            );
        }
    }

    // A move preserves NaN and a coordinate too large to fit in f32.
    #[test]
    fn odd_positions_pass_through() {
        let mut input = positioned();
        let events = input.translate(SURFACE, &moved(f64::NAN, 1e300));
        assert!(matches!(
            events,
            [Some(HostEvent::Pointer { pointer, .. }), None]
                if pointer.phase == PointerPhase::Move
                    && pointer.position.x.is_nan()
                    && pointer.position.y == f32::INFINITY
        ));
    }

    // The first move also enters the window. Both events keep the physical position.
    #[test]
    fn normalize_cursor_move() {
        let mut input = Input::default();
        let position = PhysicalPoint { x: 200.0, y: 100.0 };
        let none = PointerButtons::default();
        let event = moved(200.0, 100.0);
        assert_eq!(
            input.translate(SURFACE, &event),
            [
                pointer(position, PointerPhase::Enter, none),
                pointer(position, PointerPhase::Move, none),
            ]
        );
        assert_eq!(
            input.translate(SURFACE, &event),
            [pointer(position, PointerPhase::Move, none), None]
        );
    }

    /// A wheel or trackpad event.
    fn wheel(delta: MouseScrollDelta) -> WindowEvent {
        WindowEvent::MouseWheel {
            device_id: DeviceId::dummy(),
            delta,
            phase: TouchPhase::Moved,
        }
    }

    /// A scroll reported at the cursor.
    fn scroll(delta: WheelDelta) -> [Option<HostEvent>; 2] {
        [
            Some(HostEvent::PointerWheel {
                surface: SURFACE,
                wheel: PointerWheel {
                    position: HERE,
                    modifiers: Modifiers::default(),
                    delta,
                },
            }),
            None,
        ]
    }

    // Line deltas scroll the view opposite to the motion of its content.
    #[test]
    fn normalize_wheel_line_delta() {
        let mut input = positioned();
        for (x, y, expected) in [
            (0.0, 1.0, WheelDelta::Lines { x: 0.0, y: -1.0 }),
            (-2.0, 0.0, WheelDelta::Lines { x: 2.0, y: 0.0 }),
        ] {
            let event = wheel(MouseScrollDelta::LineDelta(x, y));
            assert_eq!(input.translate(SURFACE, &event), scroll(expected));
        }
    }

    // Trackpad deltas stay in physical pixels with both signs reversed.
    #[test]
    fn normalize_wheel_pixel_delta() {
        let mut input = positioned();
        let event = wheel(MouseScrollDelta::PixelDelta(PhysicalPosition::new(
            3.0, 4.0,
        )));
        assert_eq!(
            input.translate(SURFACE, &event),
            scroll(WheelDelta::Pixels { x: -3.0, y: -4.0 })
        );
    }

    /// A key on the A position of a US keyboard.
    fn letter(
        input: &Input,
        state: ElementState,
        repeat: bool,
        text: Option<&str>,
        synthetic: bool,
    ) -> [Option<HostEvent>; 2] {
        input.key(
            SURFACE,
            KeyParts {
                logical: &WinitKey::Character("a".into()),
                physical: PhysicalKey::Code(KeyCode::KeyA),
                state,
                repeat,
                text,
                modified: text,
                synthetic,
            },
        )
    }

    /// The expected A key event.
    fn expected_key(state: KeyState, repeat: bool, modifiers: Modifiers) -> Option<HostEvent> {
        Some(HostEvent::Key {
            surface: SURFACE,
            key: Key {
                logical: KeyValue::Character("a".into()),
                physical: Code::KeyA,
                state,
                repeat,
                modifiers,
            },
        })
    }

    /// A text event carrying the characters produced by a key press.
    fn typed(text: &str) -> Option<HostEvent> {
        Some(HostEvent::TextInput {
            surface: SURFACE,
            text: TextInput { text: text.into() },
        })
    }

    // A repeated key keeps its logical value and delivers the modified character.
    #[test]
    fn keyboard_parts_preserve_repeat_and_modified_text() {
        let logical = WinitKey::Character("a".into());
        let text = Some("a".into());
        let key = key_parts(
            &logical,
            PhysicalKey::Code(KeyCode::KeyA),
            ElementState::Pressed,
            true,
            &text,
            Some("á"),
            false,
        );
        assert_eq!(
            Input::default().key(SURFACE, key),
            [
                expected_key(KeyState::Down, true, Modifiers::default()),
                typed("á")
            ]
        );
    }

    // The most recent modifier update replaces the window's previous set.
    #[test]
    fn normalize_key_with_modifiers() {
        let mut input = Input::default();
        let none = Modifiers::default();
        for (state, modifiers) in [
            (
                ModifiersState::CONTROL | ModifiersState::SHIFT,
                Modifiers {
                    control: true,
                    shift: true,
                    ..none
                },
            ),
            (ModifiersState::SUPER, Modifiers { meta: true, ..none }),
            (ModifiersState::ALT, Modifiers { alt: true, ..none }),
            (ModifiersState::empty(), none),
        ] {
            let event = WindowEvent::ModifiersChanged(state.into());
            assert_eq!(input.translate(SURFACE, &event), [None, None]);
            assert_eq!(
                letter(&input, ElementState::Pressed, false, None, false),
                [expected_key(KeyState::Down, false, modifiers), None]
            );
        }
    }

    // A repeated press reports the repeat flag and its text again.
    #[test]
    fn normalize_key_repeat() {
        let input = Input::default();
        assert_eq!(
            letter(&input, ElementState::Pressed, true, Some("a"), false),
            [
                expected_key(KeyState::Down, true, Modifiers::default()),
                typed("a")
            ]
        );
    }

    // A press reports printable text after the key. Releases and editing keys produce no text.
    #[test]
    fn normalize_text_input() {
        let input = Input::default();
        let none = Modifiers::default();
        for text in ["a", "á", "abc"] {
            assert_eq!(
                letter(&input, ElementState::Pressed, false, Some(text), false),
                [expected_key(KeyState::Down, false, none), typed(text)]
            );
        }
        assert_eq!(
            letter(&input, ElementState::Released, false, Some("a"), false),
            [expected_key(KeyState::Up, false, none), None]
        );
        for text in ["", "\r", "\t", "\u{8}", "\u{1}", "a\n"] {
            assert_eq!(
                letter(&input, ElementState::Pressed, false, Some(text), false),
                [expected_key(KeyState::Down, false, none), None]
            );
        }
    }

    mod text_rule {
        use super::*;
        use pretty_assertions::assert_eq;

        /// A key whose modified text differs from the ordinary character.
        #[cfg(modifier_supplement)]
        struct FakeKey;

        #[cfg(modifier_supplement)]
        impl KeyEventExtModifierSupplement for FakeKey {
            fn text_with_all_modifiers(&self) -> Option<&str> {
                Some("\u{1}")
            }

            fn key_without_modifiers(&self) -> WinitKey {
                WinitKey::Character("a".into())
            }
        }

        // The supplement supplies the text with every modifier applied.
        #[cfg(modifier_supplement)]
        #[test]
        fn modified_text_is_the_supplement_text() {
            let logical = FakeKey.key_without_modifiers();
            let key = KeyParts {
                logical: &logical,
                physical: PhysicalKey::Code(KeyCode::KeyA),
                state: ElementState::Pressed,
                repeat: false,
                text: logical.to_text(),
                modified: modified_text(&FakeKey),
                synthetic: false,
            };
            assert_eq!(key.modified, Some("\u{1}"));
            assert_eq!(
                Input::default().key(SURFACE, key),
                [
                    expected_key(KeyState::Down, false, Modifiers::default()),
                    None
                ]
            );
        }

        /// Checks the key and any text that follows it after the modifier change.
        fn chord(
            platform: Platform,
            held: ModifiersState,
            code: (KeyCode, Code),
            text: &str,
            modified: &str,
            expected: Option<&str>,
        ) {
            let mut input = Input::on(platform);
            let change = WindowEvent::ModifiersChanged(held.into());
            assert_eq!(input.translate(SURFACE, &change), [None, None]);
            let key = KeyParts {
                logical: &WinitKey::Character(text.into()),
                physical: PhysicalKey::Code(code.0),
                state: ElementState::Pressed,
                repeat: false,
                text: Some(text),
                modified: Some(modified),
                synthetic: false,
            };
            let modifiers = Modifiers {
                shift: held.contains(ModifiersState::SHIFT),
                control: held.contains(ModifiersState::CONTROL),
                alt: held.contains(ModifiersState::ALT),
                meta: held.contains(ModifiersState::SUPER),
            };
            assert_eq!(
                input.key(SURFACE, key),
                [
                    Some(HostEvent::Key {
                        surface: SURFACE,
                        key: Key {
                            logical: KeyValue::Character(text.into()),
                            physical: code.1,
                            state: KeyState::Down,
                            repeat: false,
                            modifiers,
                        },
                    }),
                    expected.and_then(typed),
                ],
                "{platform:?}, {held:?}"
            );
        }

        /// The A key on the test layout.
        const A: (KeyCode, Code) = (KeyCode::KeyA, Code::KeyA);
        /// The Q key on the test layout.
        const Q: (KeyCode, Code) = (KeyCode::KeyQ, Code::KeyQ);

        // Shift alone never blocks text, on any platform.
        #[test]
        fn shift_a_types_on_every_platform() {
            for platform in [Platform::Windows, Platform::Mac, Platform::Unix] {
                chord(platform, ModifiersState::SHIFT, A, "A", "A", Some("A"));
            }
        }

        // Control+1 is a shortcut even when the digit remains printable.
        #[test]
        fn control_1_reports_only_the_key() {
            chord(
                Platform::Unix,
                ModifiersState::CONTROL,
                (KeyCode::Digit1, Code::Digit1),
                "1",
                "1",
                None,
            );
        }

        // Control+= can leave a printable equals sign on Windows.
        #[test]
        fn control_equals_reports_only_the_key() {
            chord(
                Platform::Windows,
                ModifiersState::CONTROL,
                (KeyCode::Equal, Code::Equal),
                "=",
                "=",
                None,
            );
        }

        // Control+A produces the key but its control character cannot be inserted.
        #[test]
        fn control_a_reports_only_the_key() {
            for platform in [Platform::Unix, Platform::Mac] {
                chord(platform, ModifiersState::CONTROL, A, "a", "\u{1}", None);
            }
        }

        // Command+A is a shortcut on macOS.
        #[test]
        fn command_a_reports_only_the_key() {
            chord(Platform::Mac, ModifiersState::SUPER, A, "a", "a", None);
        }

        // Super+A is a shortcut on Unix.
        #[test]
        fn super_a_reports_only_the_key() {
            chord(Platform::Unix, ModifiersState::SUPER, A, "a", "a", None);
        }

        // Alt+A is a shortcut on Windows and Unix.
        #[test]
        fn alt_a_reports_only_the_key() {
            for platform in [Platform::Windows, Platform::Unix] {
                chord(platform, ModifiersState::ALT, A, "a", "a", None);
            }
        }

        // Windows clears Control and Alt while the AltGr key is held, so its characters use R5.
        #[test]
        fn altgr_key_types_on_windows() {
            chord(
                Platform::Windows,
                ModifiersState::empty(),
                Q,
                "@",
                "@",
                Some("@"),
            );
        }

        // A left Control+Alt chord types the AltGr character on Windows.
        #[test]
        fn control_alt_q_types_on_windows() {
            let held = ModifiersState::CONTROL | ModifiersState::ALT;
            chord(Platform::Windows, held, Q, "@", "@", Some("@"));
        }

        // A left Control+Alt chord takes the modified character when it differs from the key's own.
        #[test]
        fn control_alt_q_uses_modified_text_on_windows() {
            let held = ModifiersState::CONTROL | ModifiersState::ALT;
            chord(Platform::Windows, held, Q, "q", "@", Some("@"));
        }

        // Linux reports the AltGr character without the Alt flag.
        #[test]
        fn altgr_q_types_on_linux() {
            chord(
                Platform::Unix,
                ModifiersState::empty(),
                Q,
                "@",
                "@",
                Some("@"),
            );
        }

        // Only Windows treats Control and Alt together as AltGr.
        #[test]
        fn control_alt_a_reports_only_the_key() {
            let held = ModifiersState::CONTROL | ModifiersState::ALT;
            for platform in [Platform::Mac, Platform::Unix] {
                chord(platform, held, A, "a", "a", None);
            }
        }

        // Option+E types the accent when macOS provides it.
        #[test]
        fn option_e_types_on_mac() {
            chord(
                Platform::Mac,
                ModifiersState::ALT,
                (KeyCode::KeyE, Code::KeyE),
                "´",
                "´",
                Some("´"),
            );
        }

        // The default input follows the host's text rule.
        #[test]
        fn default_input_uses_this_platform() {
            assert_eq!(Input::default().platform, Platform::CURRENT);
        }

        // Linux follows the Unix column.
        #[cfg(target_os = "linux")]
        #[test]
        fn linux_uses_the_unix_text_rule() {
            assert_eq!(Platform::CURRENT, Platform::Unix);
        }

        // A non-text key stays silent even if the native event carries characters.
        #[test]
        fn a_key_without_text_has_no_modified_text() {
            let key = KeyParts {
                logical: &WinitKey::Named(winit::keyboard::NamedKey::ArrowUp),
                physical: PhysicalKey::Code(KeyCode::ArrowUp),
                state: ElementState::Pressed,
                repeat: false,
                text: None,
                modified: Some("\u{f700}"),
                synthetic: false,
            };
            assert_eq!(Input::default().key(SURFACE, key)[1], None);
        }
    }

    // A button before the first position changes the held set without inventing a location.
    #[test]
    fn a_button_before_any_move_reports_nothing() {
        let mut input = Input::default();
        assert_eq!(
            input.translate(SURFACE, &mouse(MouseButton::Left, ElementState::Pressed)),
            [None, None]
        );
        assert_eq!(
            input.translate(SURFACE, &wheel(MouseScrollDelta::LineDelta(1.0, 0.0))),
            [None, None]
        );
        let held = PointerButtons {
            primary: true,
            ..PointerButtons::default()
        };
        assert_eq!(
            input.translate(SURFACE, &moved(10.0, 20.0)),
            [
                pointer(HERE, PointerPhase::Enter, held),
                pointer(HERE, PointerPhase::Move, held)
            ]
        );
    }

    // A leave before the first position cancels the pending enter.
    #[test]
    fn a_move_after_enter_and_leave_has_no_enter() {
        let mut input = Input::default();
        let device_id = DeviceId::dummy();
        let enter = WindowEvent::CursorEntered { device_id };
        let leave = WindowEvent::CursorLeft { device_id };
        assert_eq!(input.translate(SURFACE, &enter), [None, None]);
        assert_eq!(input.translate(SURFACE, &leave), [None, None]);
        assert_eq!(
            input.translate(SURFACE, &moved(10.0, 20.0)),
            [
                pointer(HERE, PointerPhase::Move, PointerButtons::default()),
                None
            ]
        );
    }

    // A leave reports the old position once, and a drag outside waits for an explicit reentry.
    #[test]
    fn leaving_reports_the_last_position() {
        let mut input = positioned();
        let device_id = DeviceId::dummy();
        let leave = WindowEvent::CursorLeft { device_id };
        let enter = WindowEvent::CursorEntered { device_id };
        let none = PointerButtons::default();
        assert_eq!(
            input.translate(SURFACE, &leave),
            [pointer(HERE, PointerPhase::Leave, none), None]
        );
        assert_eq!(input.translate(SURFACE, &leave), [None, None]);
        let outside = PhysicalPoint { x: -5.0, y: 20.0 };
        assert_eq!(
            input.translate(SURFACE, &moved(-5.0, 20.0)),
            [pointer(outside, PointerPhase::Move, none), None]
        );
        assert_eq!(input.translate(SURFACE, &enter), [None, None]);
        assert_eq!(
            input.translate(SURFACE, &moved(10.0, 20.0)),
            [
                pointer(HERE, PointerPhase::Enter, none),
                pointer(HERE, PointerPhase::Move, none)
            ]
        );
    }

    // Focus changes cannot type or trigger shortcuts, but can release a held key.
    #[test]
    fn a_synthetic_press_is_dropped_and_a_synthetic_release_kept() {
        let input = Input::default();
        assert_eq!(
            letter(&input, ElementState::Pressed, false, Some("a"), true),
            [None, None]
        );
        assert_eq!(
            letter(&input, ElementState::Released, false, Some("a"), true),
            [
                expected_key(KeyState::Up, false, Modifiers::default()),
                None
            ]
        );
    }

    // Pointer and wheel events use the same modifiers as keyboard events in that window.
    #[test]
    fn modifiers_reach_pointer_and_wheel() {
        let mut input = positioned();
        input.translate(
            SURFACE,
            &WindowEvent::ModifiersChanged(ModifiersState::ALT.into()),
        );
        let modifiers = Modifiers {
            alt: true,
            ..Modifiers::default()
        };
        let position = PhysicalPoint { x: 7.0, y: 5.0 };
        let motion = input.translate(SURFACE, &moved(7.0, 5.0));
        assert!(matches!(
            motion,
            [Some(HostEvent::Pointer { pointer, .. }), None]
                if pointer.phase == PointerPhase::Move
                    && pointer.modifiers == modifiers
                    && pointer.position == position
        ));
        let scroll = input.translate(SURFACE, &wheel(MouseScrollDelta::LineDelta(1.0, 0.0)));
        assert!(matches!(
            scroll,
            [Some(HostEvent::PointerWheel { wheel, .. }), None]
                if wheel.modifiers == modifiers && wheel.position == position
        ));
    }

    // The desktop host ignores touch contacts.
    #[test]
    fn touch_is_ignored() {
        let mut input = Input::default();
        let touch = Touch {
            device_id: DeviceId::dummy(),
            phase: TouchPhase::Started,
            location: PhysicalPosition::new(2.0, 3.0),
            force: None,
            id: 17,
        };
        assert_eq!(
            input.translate(SURFACE, &WindowEvent::Touch(touch)),
            [None, None]
        );
    }
}

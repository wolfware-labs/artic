//! Input state for one window.

use crate::keys;
use artic_platform::{
    HostEvent, Key, KeyState, Modifiers, PhysicalPoint, Pointer, PointerButton, PointerButtons,
    PointerId, PointerKind, PointerPhase, PointerWheel, TextInput, WheelDelta,
};
use artic_render::SurfaceId;
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::keyboard::{Key as WinitKey, PhysicalKey};

/// The state needed to place a window's next input event.
#[derive(Debug)]
pub struct Input {
    modifiers: Modifiers,
    buttons: PointerButtons,
    position: Option<PhysicalPoint>,
    enter_pending: bool,
}

impl Default for Input {
    fn default() -> Self {
        Self {
            modifiers: Modifiers::default(),
            buttons: PointerButtons::default(),
            position: None,
            enter_pending: true,
        }
    }
}

impl Input {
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
                let KeyEvent {
                    logical_key,
                    physical_key,
                    state,
                    repeat,
                    text,
                    ..
                } = event;
                let text = text.as_deref();
                #[cfg(any(
                    target_os = "windows",
                    all(
                        unix,
                        not(any(
                            target_os = "ios",
                            target_os = "android",
                            target_os = "emscripten"
                        ))
                    )
                ))]
                let text = key_text(text, event);
                return self.key(
                    surface,
                    logical_key,
                    *physical_key,
                    *state,
                    *repeat,
                    text,
                    *is_synthetic,
                );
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

    /// Translates the public fields of a keyboard event with this window's modifiers.
    #[expect(
        clippy::too_many_arguments,
        reason = "KeyEvent has private fields, so tests pass its public fields separately"
    )]
    pub fn key(
        &self,
        surface: SurfaceId,
        logical: &WinitKey,
        physical: PhysicalKey,
        state: ElementState,
        repeat: bool,
        text: Option<&str>,
        is_synthetic: bool,
    ) -> [Option<HostEvent>; 2] {
        let pressed = state == ElementState::Pressed;
        if pressed && is_synthetic {
            return [None, None];
        }
        let key = Key {
            logical: keys::logical(logical),
            physical: keys::physical(physical),
            state: if pressed {
                KeyState::Down
            } else {
                KeyState::Up
            },
            repeat,
            modifiers: self.modifiers,
        };
        let text = text
            .filter(|text| pressed && !text.is_empty() && !text.chars().any(char::is_control))
            .map(|text| HostEvent::TextInput {
                surface,
                text: TextInput {
                    text: text.to_owned(),
                },
            });
        [Some(HostEvent::Key { surface, key }), text]
    }
}

/// The text of a key with Control applied, when the key produces text.
#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(any(target_os = "ios", target_os = "android", target_os = "emscripten"))
    )
))]
fn key_text<'a>(
    text: Option<&'a str>,
    event: &'a impl winit::platform::modifier_supplement::KeyEventExtModifierSupplement,
) -> Option<&'a str> {
    text.and(event.text_with_all_modifiers())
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
            &WinitKey::Character("a".into()),
            PhysicalKey::Code(KeyCode::KeyA),
            state,
            repeat,
            text,
            synthetic,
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

    #[cfg(any(
        target_os = "windows",
        all(
            unix,
            not(any(target_os = "ios", target_os = "android", target_os = "emscripten"))
        )
    ))]
    mod modified_text {
        use super::*;
        use pretty_assertions::assert_eq;
        use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

        /// A key whose ordinary text differs from its text with all modifiers applied.
        struct FakeKey {
            text: &'static str,
            modified: &'static str,
        }

        impl KeyEventExtModifierSupplement for FakeKey {
            fn text_with_all_modifiers(&self) -> Option<&str> {
                Some(self.modified)
            }

            fn key_without_modifiers(&self) -> WinitKey {
                WinitKey::Character(self.text.into())
            }
        }

        // Control+A produces the key but its control character cannot be inserted.
        #[test]
        fn control_a_reports_only_the_key() {
            let mut input = Input::default();
            input.translate(
                SURFACE,
                &WindowEvent::ModifiersChanged(ModifiersState::CONTROL.into()),
            );
            let event = FakeKey {
                text: "a",
                modified: "\u{1}",
            };
            let text = key_text(Some(event.text), &event);
            let modifiers = Modifiers {
                control: true,
                ..Modifiers::default()
            };
            assert_eq!(
                letter(&input, ElementState::Pressed, false, text, false),
                [expected_key(KeyState::Down, false, modifiers), None]
            );
        }

        // AltGr+Q can type an at sign even when the host reports Control and Alt.
        #[test]
        fn altgr_q_reports_text() {
            let mut input = Input::default();
            let state = ModifiersState::CONTROL | ModifiersState::ALT;
            input.translate(SURFACE, &WindowEvent::ModifiersChanged(state.into()));
            let event = FakeKey {
                text: "q",
                modified: "@",
            };
            let events = input.key(
                SURFACE,
                &WinitKey::Character("@".into()),
                PhysicalKey::Code(KeyCode::KeyQ),
                ElementState::Pressed,
                false,
                key_text(Some(event.text), &event),
                false,
            );
            assert_eq!(events[1], typed("@"));
        }

        // A non-text key stays silent even if the native event carries characters.
        #[test]
        fn a_key_without_text_has_no_modified_text() {
            let event = FakeKey {
                text: "",
                modified: "\u{f700}",
            };
            assert_eq!(key_text(None, &event), None);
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
        let [Some(HostEvent::Pointer { pointer, .. }), None] =
            input.translate(SURFACE, &moved(7.0, 5.0))
        else {
            panic!("expected one move");
        };
        let [Some(HostEvent::PointerWheel { wheel, .. }), None] =
            input.translate(SURFACE, &wheel(MouseScrollDelta::LineDelta(1.0, 0.0)))
        else {
            panic!("expected one wheel event");
        };
        assert_eq!(
            pointer.modifiers,
            Modifiers {
                alt: true,
                ..Modifiers::default()
            }
        );
        assert_eq!(wheel.modifiers, pointer.modifiers);
        assert_eq!(wheel.position, PhysicalPoint { x: 7.0, y: 5.0 });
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

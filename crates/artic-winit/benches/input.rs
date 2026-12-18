// Times normalization in one window, then delivery through the driver and its app callback.
// Run with `cargo bench -p artic-winit --bench input`.

use artic_platform::{
    Code, HostEvent, Key, KeyState, KeyValue, Modifiers, NamedKey, PhysicalPoint, PointerButton,
    PointerPhase, PointerWheel, TextInput, WheelDelta,
};
use artic_render::SurfaceId;
use artic_winit::testing::{Input, OneWindow};
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use winit::dpi::PhysicalPosition;
use winit::event::{
    DeviceId, ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent,
};
use winit::keyboard::{
    Key as WinitKey, KeyCode, ModifiersState, NamedKey as WinitName, PhysicalKey,
};

const SURFACE: SurfaceId = SurfaceId::new(1);

/// A move to a known physical position.
fn moved() -> WindowEvent {
    WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(10.0, 20.0),
    }
}

/// The first move in a window, then a press at that position.
fn pointer(c: &mut Criterion) {
    let mut group = c.benchmark_group("input");
    let motion = moved();
    let mut input = Input::default();
    let [
        Some(HostEvent::Pointer { pointer: enter, .. }),
        Some(HostEvent::Pointer { pointer: next, .. }),
    ] = input.translate(SURFACE, &motion)
    else {
        panic!("expected two pointer events");
    };
    assert_eq!(
        (enter.phase, next.phase),
        (PointerPhase::Enter, PointerPhase::Move)
    );
    group.bench_function("cursor_moved", |b| {
        b.iter_batched_ref(
            Input::default,
            |input| input.translate(SURFACE, black_box(&motion)),
            BatchSize::SmallInput,
        )
    });

    let button = WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        button: MouseButton::Left,
        state: ElementState::Pressed,
    };
    assert!(
        matches!(
            input.translate(SURFACE, &button),
            [Some(HostEvent::Pointer { pointer, .. }), None]
                if pointer.phase == PointerPhase::Down(PointerButton::Primary)
                    && pointer.buttons.primary
        ),
        "the press sets the primary button"
    );
    group.bench_function("mouse_button", |b| {
        b.iter_batched_ref(
            || {
                let mut input = Input::default();
                input.translate(SURFACE, &motion);
                input
            },
            |input| input.translate(SURFACE, black_box(&button)),
            BatchSize::SmallInput,
        )
    });
    group.finish();
}

/// A wheel notch and a trackpad scroll at the last cursor position.
fn scroll(c: &mut Criterion) {
    let mut group = c.benchmark_group("input");
    let mut input = Input::default();
    input.translate(SURFACE, &moved());
    for (name, delta, expected) in [
        (
            "wheel_line",
            MouseScrollDelta::LineDelta(0.0, 1.0),
            WheelDelta::Lines { x: 0.0, y: -1.0 },
        ),
        (
            "wheel_pixel",
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(3.0, 4.0)),
            WheelDelta::Pixels { x: -3.0, y: -4.0 },
        ),
    ] {
        let event = WindowEvent::MouseWheel {
            device_id: DeviceId::dummy(),
            delta,
            phase: TouchPhase::Moved,
        };
        assert_eq!(
            input.translate(SURFACE, &event),
            [
                Some(HostEvent::PointerWheel {
                    surface: SURFACE,
                    wheel: PointerWheel {
                        delta: expected,
                        position: PhysicalPoint { x: 10.0, y: 20.0 },
                        modifiers: Modifiers::default(),
                    }
                }),
                None
            ]
        );
        group.bench_function(name, |b| {
            b.iter(|| input.translate(SURFACE, black_box(&event)))
        });
    }
    group.finish();
}

/// Modifier changes and key presses, only one producing text.
fn keyboard(c: &mut Criterion) {
    let mut group = c.benchmark_group("input");
    let mut input = Input::default();
    let modifiers = WindowEvent::ModifiersChanged(ModifiersState::SHIFT.into());
    assert_eq!(input.translate(SURFACE, &modifiers), [None, None]);
    group.bench_function("modifiers", |b| {
        b.iter(|| black_box(&mut input).translate(SURFACE, black_box(&modifiers)))
    });

    for (name, logical, code, text, value, physical, typed) in [
        (
            "key_character",
            WinitKey::Character("A".into()),
            KeyCode::KeyA,
            Some("A"),
            KeyValue::Character("A".into()),
            Code::KeyA,
            Some(HostEvent::TextInput {
                surface: SURFACE,
                text: TextInput { text: "A".into() },
            }),
        ),
        (
            "key_named",
            WinitKey::Named(WinitName::Enter),
            KeyCode::Enter,
            Some("\r"),
            KeyValue::Named(NamedKey::Enter),
            Code::Enter,
            None,
        ),
    ] {
        let press = || {
            input.key(
                SURFACE,
                black_box(&logical),
                black_box(PhysicalKey::Code(code)),
                ElementState::Pressed,
                false,
                black_box(text),
                false,
            )
        };
        assert_eq!(
            press(),
            [
                Some(HostEvent::Key {
                    surface: SURFACE,
                    key: Key {
                        logical: value,
                        physical,
                        state: KeyState::Down,
                        repeat: false,
                        modifiers: Modifiers {
                            shift: true,
                            ..Modifiers::default()
                        },
                    },
                }),
                typed
            ]
        );
        group.bench_function(name, |b| b.iter(press));
    }

    #[cfg(any(
        target_os = "windows",
        all(
            unix,
            not(any(target_os = "ios", target_os = "android", target_os = "emscripten"))
        )
    ))]
    {
        use artic_winit::testing::keyboard::FakeKey;

        let control = WindowEvent::ModifiersChanged(ModifiersState::CONTROL.into());
        input.translate(SURFACE, &control);
        let event = FakeKey {
            text: "a",
            modified: "\u{1}",
        };
        let logical = WinitKey::Character("a".into());
        let press = || {
            input.key(
                SURFACE,
                black_box(&logical),
                black_box(PhysicalKey::Code(KeyCode::KeyA)),
                ElementState::Pressed,
                false,
                black_box(&event).selected_text(),
                false,
            )
        };
        assert_eq!(event.selected_text(), Some("\u{1}"));
        assert_eq!(
            press(),
            [
                Some(HostEvent::Key {
                    surface: SURFACE,
                    key: Key {
                        logical: KeyValue::Character("a".into()),
                        physical: Code::KeyA,
                        state: KeyState::Down,
                        repeat: false,
                        modifiers: Modifiers {
                            control: true,
                            ..Modifiers::default()
                        },
                    },
                }),
                None,
            ]
        );
        group.bench_function("key_control", |b| b.iter(press));
    }
    group.finish();
}

/// A move through the driver, including both callbacks and their reports.
fn delivery(c: &mut Criterion) {
    let motion = moved();
    let mut window = OneWindow::new();
    window.handle(&motion);
    assert_eq!(window.events(), 2);
    let mut group = c.benchmark_group("input");
    group.bench_function("delivered_move", |b| {
        b.iter_batched_ref(
            OneWindow::new,
            |window| {
                window.handle(black_box(&motion));
                window.events()
            },
            BatchSize::LargeInput,
        )
    });
    group.finish();
}

criterion_group!(input, pointer, scroll, keyboard, delivery);
criterion_main!(input);

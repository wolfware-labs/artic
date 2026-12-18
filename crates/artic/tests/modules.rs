// The facade's modules are its crates, so code that depends only on the facade reaches every
// artic type at `artic::<crate>::<Name>`.

use artic::core::tree::{Handle, UiTree};

// A control built through the facade's paths alone, the way generated code writes it.
#[test]
fn facade_paths_build_a_control() {
    let mut tree = UiTree::new();

    let border: Handle<::artic::controls::Border> = ::artic::controls::Border::new()
        .padding(::artic::layout::Thickness::uniform(2.0))
        .build(&mut tree);

    assert_eq!(
        border.get(&tree).padding.get(),
        ::artic::layout::Thickness::uniform(2.0)
    );
    let _: ::artic::render::Color = ::artic::render::Color::rgb(0, 0, 0);
    let _: Option<&::artic::element::Surface> = None;
}

// The facade exposes the host's raw input and the conversion to a logical point.
#[test]
fn facade_paths_build_raw_input() {
    use ::artic::core::input::{
        Code, Key, KeyState, KeyValue, Modifiers, PhysicalPoint, Pointer, PointerButtons,
        PointerId, PointerKind, PointerPhase, PointerWheel, TextInput, WheelDelta,
    };
    use ::artic::layout::geometry::Point;

    let pointer = Pointer {
        id: PointerId::MOUSE,
        kind: PointerKind::Mouse,
        phase: PointerPhase::Move,
        position: PhysicalPoint { x: 200.0, y: 100.0 },
        buttons: PointerButtons::default(),
        pressure: None,
        tilt: None,
        modifiers: Modifiers::default(),
    };
    let wheel = PointerWheel {
        delta: WheelDelta::Lines { x: 0.0, y: 1.0 },
        position: pointer.position,
        modifiers: pointer.modifiers,
    };
    let key = Key {
        logical: KeyValue::Character("a".into()),
        physical: Code::KeyA,
        state: KeyState::Down,
        repeat: false,
        modifiers: pointer.modifiers,
    };
    let text = TextInput { text: "a".into() };

    assert_eq!(key.logical, KeyValue::Character(text.text));
    assert_eq!(
        Point::from_physical(wheel.position, 2.0),
        Point::new(100.0, 50.0)
    );
}

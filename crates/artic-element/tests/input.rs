// The router sends a pointer event to the element under it: its Preview event tunnels, the event
// bubbles, and each element's own on_event runs before its handlers while the event is unhandled.

mod common;

use artic_core::input::{
    KeyState, PhysicalPoint, Pointer, PointerButton, PointerId, PointerKind, PointerPhase,
    TextInput,
};
use artic_core::tree::{NodeId, UiTree};
use artic_element::events::{
    KEY_DOWN, KEY_UP, POINTER_ENTERED, POINTER_EXITED, POINTER_MOVED, POINTER_PRESSED,
    POINTER_RELEASED, POINTER_WHEEL, PREVIEW_KEY_DOWN, PREVIEW_KEY_UP, PREVIEW_POINTER_PRESSED,
    PREVIEW_POINTER_RELEASED, PREVIEW_TEXT_INPUT, PointerEventArgs, TEXT_INPUT,
};
use artic_element::{Application, Children, ElementTypes, Handled, InputRouter, RoutedEvent};
use artic_layout::geometry::{Point, Size, Thickness, Transform};
use artic_layout::{HorizontalAlignment, VerticalAlignment};
use common::{Board, Fixture, Log, Reacting, laid_out, mouse};
use pretty_assertions::assert_eq;
use std::cell::RefCell;
use std::rc::Rc;

const SIZE: Size = Size::new(80.0, 20.0);
const DOWN: PointerPhase = PointerPhase::Down(PointerButton::Primary);
const UP: PointerPhase = PointerPhase::Up(PointerButton::Primary);

/// Subscribes a handler on `node` that appends `label` to `log` and leaves the event unhandled.
fn note<A: 'static>(
    log: &Log,
    tree: &mut UiTree,
    event: &'static RoutedEvent<A>,
    node: NodeId,
    label: &'static str,
) {
    let log = Rc::clone(log);
    event.subscribe(tree, node, move |_, _| {
        log.borrow_mut().push(label.to_owned());
        Handled::No
    });
}

/// A board with two leaves side by side, `a` over x from 0 to 40 and `b` over 40 to 80.
fn side_by_side(log: &Log) -> (Fixture, NodeId, NodeId) {
    let mut ui = laid_out(Board::default(), SIZE);
    let left = Reacting::named(log, "a", false);
    left.layout.width.set(Some(40.0));
    left.layout
        .horizontal_alignment
        .set(HorizontalAlignment::Left);
    let right = Reacting::named(log, "b", false);
    right.layout.width.set(Some(40.0));
    right
        .layout
        .horizontal_alignment
        .set(HorizontalAlignment::Right);
    let (a, b) = (ui.add(ui.root, left), ui.add(ui.root, right));
    ui.run(SIZE);
    (ui, a, b)
}

/// Moves the mouse over the physical point `x`, `y` and forgets what that wrote to `log`, so the
/// lines after it are those of the event under test.
fn hover(ui: &mut Fixture, log: &Log, x: f32, y: f32) {
    ui.router_pointer(PointerPhase::Enter, x, y);
    log.borrow_mut().clear();
}

/// The log's lines.
fn lines(log: &Log) -> Vec<String> {
    log.borrow().clone()
}

/// The line a `Reacting` leaf called `name` writes when its `on_event` gets `variant`, raised on
/// `source`.
fn reacted(name: &str, variant: &str, source: NodeId) -> String {
    format!("{name} on_event {variant} from {source:?}")
}

// A press reaches the element under it and no sibling, and the source is that element.
#[test]
fn pointer_pressed_reaches_hit_target() {
    let log = Log::default();
    let (mut ui, a, b) = side_by_side(&log);
    for (node, label) in [(a, "a handler"), (b, "b handler")] {
        let log = Rc::clone(&log);
        POINTER_PRESSED.subscribe(&mut ui.tree, node, move |cx, _| {
            assert_eq!(cx.source(), b);
            log.borrow_mut().push(label.to_owned());
            Handled::No
        });
    }

    hover(&mut ui, &log, 60.0, 10.0);

    let handled = ui.router_pointer(DOWN, 60.0, 10.0);

    assert_eq!(handled, Handled::No);
    assert_eq!(
        lines(&log),
        [reacted("b", "PointerPressed", b), "b handler".to_owned()]
    );
}

// The Preview event runs from the root down to the target before the event bubbles back up.
#[test]
fn preview_pointer_pressed_tunnels_first() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let leaf = ui.add(ui.root, Reacting::named(&log, "leaf", false));
    ui.run(SIZE);
    for (node, preview, main) in [
        (ui.root, "preview root", "root"),
        (leaf, "preview leaf", "leaf"),
    ] {
        note(&log, &mut ui.tree, &PREVIEW_POINTER_PRESSED, node, preview);
        note(&log, &mut ui.tree, &POINTER_PRESSED, node, main);
    }
    hover(&mut ui, &log, 10.0, 10.0);

    ui.router_pointer(DOWN, 10.0, 10.0);

    assert_eq!(
        lines(&log),
        [
            "preview root".to_owned(),
            "preview leaf".to_owned(),
            reacted("leaf", "PointerPressed", leaf),
            "leaf".to_owned(),
            "root".to_owned()
        ]
    );
}

// An element's own on_event runs before the handlers subscribed on its node.
#[test]
fn on_event_runs_before_the_handlers_at_its_node() {
    let log = Log::default();
    let mut ui = laid_out(Reacting::named(&log, "leaf", false), SIZE);
    note(&log, &mut ui.tree, &POINTER_PRESSED, ui.root, "handler");
    hover(&mut ui, &log, 10.0, 10.0);

    ui.router_pointer(DOWN, 10.0, 10.0);

    assert_eq!(
        lines(&log),
        [
            reacted("leaf", "PointerPressed", ui.root),
            "handler".to_owned()
        ]
    );
}

// An element that handles the event stops the route: the on_event and handlers above it don't
// run, except a handler that also sees handled events.
#[test]
fn a_handled_event_skips_on_event_further_up() {
    let log = Log::default();
    let mut ui = laid_out(Reacting::named(&log, "outer", false), SIZE);
    let inner = ui.add(ui.root, Reacting::named(&log, "inner", true));
    ui.run(SIZE);
    note(
        &log,
        &mut ui.tree,
        &POINTER_PRESSED,
        ui.root,
        "outer handler",
    );
    let seen = Rc::clone(&log);
    POINTER_PRESSED.subscribe_including_handled(&mut ui.tree, ui.root, move |_, _| {
        seen.borrow_mut().push("outer sees handled".to_owned());
        Handled::No
    });

    hover(&mut ui, &log, 10.0, 10.0);

    let handled = ui.router_pointer(DOWN, 10.0, 10.0);

    assert_eq!(handled, Handled::Yes);
    assert_eq!(
        lines(&log),
        [
            reacted("inner", "PointerPressed", inner),
            "outer sees handled".to_owned()
        ]
    );
    assert!(ui.tree.contains(inner));
}

// A disabled element keeps its handlers on the route and only its own on_event is skipped.
#[test]
fn a_disabled_element_keeps_its_handlers_but_not_on_event() {
    let log = Log::default();
    let leaf = Reacting::named(&log, "leaf", true);
    leaf.interaction.is_enabled.set(false);
    let mut ui = laid_out(leaf, SIZE);
    note(&log, &mut ui.tree, &POINTER_PRESSED, ui.root, "handler");

    ui.router_pointer(DOWN, 10.0, 10.0);

    assert_eq!(lines(&log), ["handler"]);
}

// Each node's position is in its own coordinates, through a margin and a render transform, and a
// node off the route has none.
#[test]
fn positions_are_in_each_nodes_own_coordinates() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), Size::new(100.0, 100.0));
    let middle = Board::default();
    middle.layout.margin.set(Thickness::uniform(10.0));
    middle
        .appearance
        .render_transform
        .set(Some(Transform::translate(5.0, 0.0)));
    let middle = ui.add(ui.root, middle);
    let leaf = Reacting::named(&log, "leaf", false);
    leaf.layout.width.set(Some(20.0));
    leaf.layout.height.set(Some(20.0));
    leaf.layout.margin.set(Thickness::uniform(2.0));
    leaf.layout
        .horizontal_alignment
        .set(HorizontalAlignment::Left);
    leaf.layout.vertical_alignment.set(VerticalAlignment::Top);
    let leaf = ui.add(middle, leaf);
    let sibling = Board::default();
    sibling.layout.width.set(Some(5.0));
    sibling.layout.height.set(Some(5.0));
    sibling
        .layout
        .horizontal_alignment
        .set(HorizontalAlignment::Left);
    sibling
        .layout
        .vertical_alignment
        .set(VerticalAlignment::Top);
    let sibling = ui.add(ui.root, sibling);
    ui.run(Size::new(100.0, 100.0));
    let root = ui.root;
    let seen = Rc::new(RefCell::new(None));
    let store = Rc::clone(&seen);
    POINTER_PRESSED.subscribe(&mut ui.tree, leaf, move |_, args: &PointerEventArgs| {
        let at = |node| args.position_in(node);
        *store.borrow_mut() = Some((
            args.location.position,
            [at(root), at(middle), at(leaf), at(sibling)],
        ));
        Handled::No
    });

    ui.router_pointer(DOWN, 30.0, 25.0);

    let (position, listed) = seen.borrow().expect("the handler ran");
    assert_eq!(position, Point::new(30.0, 25.0));
    assert_eq!(
        listed,
        [
            Some(Point::new(30.0, 25.0)),
            Some(Point::new(15.0, 15.0)),
            Some(Point::new(13.0, 13.0)),
            None
        ]
    );
}

// A position that isn't finite raises nothing and keeps the hover as it was: no exit, no pair,
// and a refresh has nothing to change, so a later move raises just its own diff.
#[test]
fn a_non_finite_position_routes_nothing() {
    let log = Log::default();
    let (mut ui, a, _) = watched(&log);
    note(&log, &mut ui.tree, &POINTER_PRESSED, a, "pressed");
    note(&log, &mut ui.tree, &POINTER_MOVED, a, "moved");
    hover(&mut ui, &log, 10.0, 10.0);

    for (x, y) in [(f32::NAN, 10.0), (10.0, f32::INFINITY)] {
        for phase in [PointerPhase::Move, DOWN] {
            assert_eq!(ui.router_pointer(phase, x, y), Handled::No);
        }
    }
    ui.router_refresh(1.0);
    assert_eq!(lines(&log), Vec::<String>::new());
    ui.router_pointer(PointerPhase::Move, 60.0, 10.0);

    assert_eq!(handler_lines(&log), ["a exited", "b entered"]);
}

// A scale that isn't a positive finite number does the same: nothing is raised, by an event or a
// refresh, and the hover is kept.
#[test]
fn a_non_finite_scale_routes_nothing() {
    let log = Log::default();
    let (mut ui, _, _) = watched(&log);
    hover(&mut ui, &log, 10.0, 10.0);

    for scale in [0.0, f32::NAN] {
        let moved = mouse(PointerPhase::Move, 60.0, 10.0);
        assert_eq!(ui.router_event_at(moved, scale), Handled::No);
        ui.router_refresh(scale);
    }
    assert_eq!(lines(&log), Vec::<String>::new());
    ui.router_pointer(PointerPhase::Move, 60.0, 10.0);

    assert_eq!(handler_lines(&log), ["a exited", "b entered"]);
}

// A negative or infinite scale routes nothing either: it would mirror the point or send every
// position to (0, 0). The hover is on `b`, which an infinite scale's (0, 0) would leave.
#[test]
fn a_negative_or_infinite_scale_routes_nothing() {
    let log = Log::default();
    let (mut ui, _, _) = watched(&log);
    hover(&mut ui, &log, 60.0, 10.0);

    for scale in [-1.0, f32::INFINITY] {
        let moved = mouse(PointerPhase::Move, 60.0, 10.0);
        assert_eq!(ui.router_event_at(moved, scale), Handled::No);
        ui.router_refresh(scale);
    }
    assert_eq!(lines(&log), Vec::<String>::new());
    ui.router_pointer(PointerPhase::Move, 10.0, 10.0);

    assert_eq!(handler_lines(&log), ["b exited", "a entered"]);
}

// A point on no element raises nothing.
#[test]
fn a_point_on_no_element_raises_nothing() {
    let log = Log::default();
    let mut ui = laid_out(Reacting::named(&log, "leaf", true), SIZE);
    note(&log, &mut ui.tree, &POINTER_PRESSED, ui.root, "handler");

    assert_eq!(ui.router_pointer(DOWN, 500.0, 500.0), Handled::No);

    assert_eq!(lines(&log), Vec::<String>::new());
}

// Releases, moves and wheel turns reach the target through their own events.
#[test]
fn released_moved_and_wheel_reach_the_target() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    note(&log, &mut ui.tree, &POINTER_RELEASED, ui.root, "released");
    note(&log, &mut ui.tree, &POINTER_MOVED, ui.root, "moved");
    note(&log, &mut ui.tree, &POINTER_WHEEL, ui.root, "wheel");

    ui.router_pointer(UP, 10.0, 10.0);
    ui.router_pointer(PointerPhase::Move, 10.0, 10.0);
    ui.router_wheel(10.0, 10.0);

    assert_eq!(lines(&log), ["released", "moved", "wheel"]);
}

// A wheel handler reads the pointer in its own coordinates, as a press handler does: the target
// and the root are listed, and a node off the route is not.
#[test]
fn a_wheel_handler_reads_its_position_in_its_own_coordinates() {
    let log = Log::default();
    let (mut ui, a, b) = side_by_side(&log);
    let root = ui.root;
    let seen = Rc::new(RefCell::new(Vec::new()));
    let store = Rc::clone(&seen);
    POINTER_WHEEL.subscribe(&mut ui.tree, b, move |cx, args| {
        store.borrow_mut().extend([
            args.position_in(cx.source()),
            args.position_in(root),
            args.position_in(a),
        ]);
        Handled::No
    });

    ui.router_wheel(50.0, 10.0);

    assert_eq!(
        *seen.borrow(),
        [
            Some(Point::new(10.0, 10.0)),
            Some(Point::new(50.0, 10.0)),
            None
        ]
    );
}

// A wheel turn off every element, or at a point that is not finite, raises nothing.
#[test]
fn a_wheel_off_every_element_or_at_a_non_finite_point_raises_nothing() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    note(&log, &mut ui.tree, &POINTER_WHEEL, ui.root, "wheel");

    let off = ui.router_wheel(500.0, 500.0);
    let not_finite = ui.router_wheel(f32::NAN, 10.0);

    assert_eq!((off, not_finite), (Handled::No, Handled::No));
    assert_eq!(lines(&log), Vec::<String>::new());
}

// A phase that is not a press, release or move raises none of the pairs.
#[test]
fn other_phases_raise_no_pair() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    note(&log, &mut ui.tree, &POINTER_PRESSED, ui.root, "pressed");
    note(&log, &mut ui.tree, &POINTER_RELEASED, ui.root, "released");
    note(&log, &mut ui.tree, &POINTER_MOVED, ui.root, "moved");

    for phase in [
        PointerPhase::Enter,
        PointerPhase::Leave,
        PointerPhase::Cancel,
    ] {
        ui.router_pointer(phase, 10.0, 10.0);
    }

    assert_eq!(lines(&log), Vec::<String>::new());
}

/// The lines of `log` that a handler wrote, without those of an element's own on_event.
fn handler_lines(log: &Log) -> Vec<String> {
    let mut lines = lines(log);
    lines.retain(|line| !line.contains(" on_event "));
    lines
}

/// Subscribes a note for `event` on each node of `nodes`, written with its label.
fn note_each(
    log: &Log,
    ui: &mut Fixture,
    event: &'static RoutedEvent<PointerEventArgs>,
    nodes: [(NodeId, &'static str); 3],
) {
    for (node, label) in nodes {
        note(log, &mut ui.tree, event, node, label);
    }
}

/// A board and two leaves with a note on each for `PointerEntered` and `PointerExited`, which
/// write "<name> entered" and "<name> exited".
fn watched(log: &Log) -> (Fixture, NodeId, NodeId) {
    let (mut ui, a, b) = side_by_side(log);
    let root = ui.root;
    note_each(
        log,
        &mut ui,
        &POINTER_ENTERED,
        [(root, "root entered"), (a, "a entered"), (b, "b entered")],
    );
    note_each(
        log,
        &mut ui,
        &POINTER_EXITED,
        [(root, "root exited"), (a, "a exited"), (b, "b exited")],
    );
    (ui, a, b)
}

// Moving from one leaf to its sibling exits the first and enters the second, and nothing happens
// to the board, which the pointer stays over; moving off every element exits both.
#[test]
fn pointer_entered_exited_on_move() {
    let log = Log::default();
    let (mut ui, _, _) = watched(&log);
    ui.router_pointer(PointerPhase::Enter, 10.0, 10.0);
    log.borrow_mut().clear();

    ui.router_pointer(PointerPhase::Move, 60.0, 10.0);
    assert_eq!(handler_lines(&log), ["a exited", "b entered"]);
    log.borrow_mut().clear();
    ui.router_pointer(PointerPhase::Move, 500.0, 500.0);

    assert_eq!(handler_lines(&log), ["b exited", "root exited"]);
}

// An element is entered from the outermost down and exited from the deepest up.
#[test]
fn entering_raises_outermost_first_and_exiting_deepest_first() {
    let log = Log::default();
    let (mut ui, _, _) = watched(&log);

    ui.router_pointer(PointerPhase::Enter, 10.0, 10.0);
    assert_eq!(handler_lines(&log), ["root entered", "a entered"]);
    log.borrow_mut().clear();
    ui.router_pointer(PointerPhase::Move, 500.0, 500.0);

    assert_eq!(handler_lines(&log), ["a exited", "root exited"]);
}

// A move raises the exits and enters it causes before its own PointerMoved.
#[test]
fn enter_and_exit_come_before_the_move() {
    let log = Log::default();
    let (mut ui, a, b) = watched(&log);
    note(&log, &mut ui.tree, &POINTER_MOVED, b, "moved");
    note(&log, &mut ui.tree, &POINTER_MOVED, a, "moved a");
    ui.router_pointer(PointerPhase::Enter, 10.0, 10.0);
    log.borrow_mut().clear();

    ui.router_pointer(PointerPhase::Move, 60.0, 10.0);

    assert_eq!(handler_lines(&log), ["a exited", "b entered", "moved"]);
}

// A handled PointerEntered or PointerExited does not make the pointer event handled: only the
// event's own pair counts, and an enter, a leave and a cancel have none.
#[test]
fn a_handled_enter_or_exit_leaves_the_pointer_event_unhandled() {
    let log = Log::default();
    let (mut ui, a, b) = watched(&log);
    for event in [&POINTER_ENTERED, &POINTER_EXITED] {
        event.subscribe(&mut ui.tree, a, |_, _| Handled::Yes);
    }
    POINTER_EXITED.subscribe(&mut ui.tree, b, |_, _| Handled::Yes);

    let entered = ui.router_pointer(PointerPhase::Enter, 10.0, 10.0);
    let moved = ui.router_pointer(PointerPhase::Move, 60.0, 10.0);
    let left = ui.router_pointer(PointerPhase::Leave, 60.0, 10.0);

    assert_eq!(
        (entered, moved, left),
        (Handled::No, Handled::No, Handled::No)
    );
}

// A pointer that leaves the surface exits the whole chain once, and is forgotten.
#[test]
fn leave_exits_the_whole_chain() {
    let log = Log::default();
    let (mut ui, _, _) = watched(&log);
    ui.router_pointer(PointerPhase::Enter, 10.0, 10.0);
    log.borrow_mut().clear();

    ui.router_pointer(PointerPhase::Leave, 10.0, 10.0);
    assert_eq!(handler_lines(&log), ["a exited", "root exited"]);
    log.borrow_mut().clear();
    ui.router_pointer(PointerPhase::Cancel, 10.0, 10.0);

    assert_eq!(handler_lines(&log), Vec::<String>::new());
}

/// `pointer` as a pen numbered 9.
fn as_pen(pointer: Pointer) -> Pointer {
    Pointer {
        id: PointerId(9),
        kind: PointerKind::Pen,
        ..pointer
    }
}

/// A touch contact numbered 7 in `phase` at the physical point `x`, `y`.
fn touch(phase: PointerPhase, x: f32, y: f32) -> Pointer {
    Pointer {
        id: PointerId(7),
        kind: PointerKind::Touch,
        ..common::mouse(phase, x, y)
    }
}

// A lifted finger is released first and then stops hovering: the pair comes before the exits.
#[test]
fn a_touch_contact_stops_hovering_on_release() {
    let log = Log::default();
    let (mut ui, _, b) = watched(&log);
    note(&log, &mut ui.tree, &POINTER_RELEASED, b, "released");

    ui.router_event(touch(DOWN, 60.0, 10.0));
    assert_eq!(handler_lines(&log), ["root entered", "b entered"]);
    log.borrow_mut().clear();
    ui.router_event(touch(UP, 60.0, 10.0));

    assert_eq!(handler_lines(&log), ["released", "b exited", "root exited"]);
}

// Each pointer has its own hover: one leaving doesn't exit what another is over.
#[test]
fn two_pointers_hover_apart() {
    let log = Log::default();
    let (mut ui, _, _) = watched(&log);

    ui.router_pointer(PointerPhase::Enter, 10.0, 10.0);
    ui.router_event(touch(DOWN, 60.0, 10.0));
    assert_eq!(
        handler_lines(&log),
        ["root entered", "a entered", "root entered", "b entered"]
    );
    log.borrow_mut().clear();
    ui.router_pointer(PointerPhase::Leave, 10.0, 10.0);
    assert_eq!(handler_lines(&log), ["a exited", "root exited"]);
    log.borrow_mut().clear();
    ui.router_event(touch(UP, 60.0, 10.0));

    assert_eq!(handler_lines(&log), ["b exited", "root exited"]);
}

// A node freed while hovered runs nothing when the pointer moves on.
#[test]
fn a_freed_hovered_node_is_skipped() {
    let log = Log::default();
    let (mut ui, _, b) = watched(&log);
    ui.router_pointer(PointerPhase::Enter, 60.0, 10.0);
    ui.tree.free(b);
    log.borrow_mut().clear();

    ui.router_pointer(PointerPhase::Move, 10.0, 10.0);

    assert_eq!(handler_lines(&log), ["a entered"]);
}

// The args of an exit and an enter carry a position in the coordinates of the node they are for,
// for the position the pointer moved to.
#[test]
fn an_exited_node_reads_its_own_position_after_a_move() {
    let log = Log::default();
    let (mut ui, a, b) = side_by_side(&log);
    let seen = Rc::new(RefCell::new(Vec::new()));
    for (event, node) in [(&POINTER_EXITED, a), (&POINTER_ENTERED, b)] {
        let seen = Rc::clone(&seen);
        event.subscribe(&mut ui.tree, node, move |cx, args| {
            seen.borrow_mut().push(args.position_in(cx.source()));
            Handled::No
        });
    }
    ui.router_pointer(PointerPhase::Enter, 10.0, 10.0);

    ui.router_pointer(PointerPhase::Move, 60.0, 10.0);

    assert_eq!(
        *seen.borrow(),
        [Some(Point::new(60.0, 10.0)), Some(Point::new(20.0, 10.0))]
    );
}

// Content that moved away from a still pointer is exited when a frame is drawn, and what is now
// under the pointer is entered; each reads its position in its own coordinates.
#[test]
fn refresh_exits_an_element_that_moved_away() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let back = ui.add(ui.root, Reacting::named(&log, "back", false));
    let front = Reacting::named(&log, "front", false);
    front.layout.width.set(Some(40.0));
    front
        .layout
        .horizontal_alignment
        .set(HorizontalAlignment::Left);
    let front = ui.add(ui.root, front);
    ui.run(SIZE);
    let seen = Rc::new(RefCell::new(Vec::new()));
    for (event, node, label) in [
        (&POINTER_EXITED, front, "front exited"),
        (&POINTER_ENTERED, back, "back entered"),
    ] {
        let (seen, log) = (Rc::clone(&seen), Rc::clone(&log));
        event.subscribe(&mut ui.tree, node, move |cx, args| {
            log.borrow_mut().push(label.to_owned());
            seen.borrow_mut().push(args.position_in(cx.source()));
            Handled::No
        });
    }
    ui.router_pointer(PointerPhase::Enter, 10.0, 10.0);
    ui.router_refresh(1.0);
    log.borrow_mut().clear();
    seen.borrow_mut().clear();
    let moved = ui.tree.get_as::<Reacting>(front).expect("a Reacting");
    moved.layout.margin.set(Thickness::new(30.0, 0.0, 0.0, 0.0));
    ui.run(SIZE);

    ui.router_refresh(1.0);

    assert_eq!(handler_lines(&log), ["front exited", "back entered"]);
    assert_eq!(
        *seen.borrow(),
        [Some(Point::new(-20.0, 10.0)), Some(Point::new(10.0, 10.0))]
    );
}

// A scale change moves a still pointer over another element: the same physical point is a
// different logical one.
#[test]
fn refresh_uses_the_current_scale() {
    let log = Log::default();
    let (mut ui, _, _) = watched(&log);
    ui.router_pointer(PointerPhase::Enter, 60.0, 10.0);
    log.borrow_mut().clear();

    ui.router_refresh(2.0);

    assert_eq!(handler_lines(&log), ["b exited", "a entered"]);
}

// A refresh re-targets each hovering pointer from its own position: a scale change that takes
// the touch contact off the board exits what it was over, and leaves the mouse where it is.
#[test]
fn refresh_retargets_each_pointer_from_its_own_position() {
    let log = Log::default();
    let (mut ui, _, _) = watched(&log);
    ui.router_event_at(common::mouse(PointerPhase::Enter, 10.0, 10.0), 2.0);
    ui.router_event_at(touch(DOWN, 100.0, 10.0), 2.0);
    log.borrow_mut().clear();

    ui.router_refresh(1.0);

    assert_eq!(handler_lines(&log), ["b exited", "root exited"]);
}

// With nothing moved a refresh raises nothing.
#[test]
fn refresh_raises_nothing_when_nothing_moved() {
    let log = Log::default();
    let (mut ui, _, _) = watched(&log);
    ui.router_pointer(PointerPhase::Enter, 60.0, 10.0);
    log.borrow_mut().clear();

    ui.router_refresh(1.0);

    assert_eq!(lines(&log), Vec::<String>::new());
}

/// An application with a leaf called "root" as the one child, which is what the surface root
/// stands in for, and no layout.
fn under_application(log: &Log) -> (UiTree, NodeId, NodeId) {
    let mut tree = UiTree::new();
    let app = tree.alloc(Box::new(Application::default()));
    let root = tree.alloc(Box::new(Reacting::named(log, "root", false)));
    Children::add(&mut tree, app, root);
    (tree, app, root)
}

// With nothing focused a key goes to the surface root and nowhere else, through the Preview event
// from the application down and then the event back up, before anything is laid out.
#[test]
fn key_down_routes_to_root_without_focus() {
    let log = Log::default();
    let (mut tree, app, root) = under_application(&log);
    for (node, preview, main) in [(app, "preview app", "app"), (root, "preview root", "root")] {
        note(&log, &mut tree, &PREVIEW_KEY_DOWN, node, preview);
        note(&log, &mut tree, &KEY_DOWN, node, main);
    }

    let handled = InputRouter::default().key(
        &mut tree,
        &ElementTypes::from_link_time(),
        root,
        &common::key::key_down().key,
    );

    assert_eq!(handled, Handled::No);
    assert_eq!(
        lines(&log),
        [
            "preview app".to_owned(),
            "preview root".to_owned(),
            reacted("root", "KeyDown", root),
            "root".to_owned(),
            "app".to_owned()
        ]
    );
}

// A handler of the Preview event above the root that handles it stops the event: neither the
// root's handler nor its on_event runs.
#[test]
fn preview_key_down_handled_on_the_root_stops_key_down_on_the_target() {
    let log = Log::default();
    let (mut tree, app, root) = under_application(&log);
    let seen = Rc::clone(&log);
    PREVIEW_KEY_DOWN.subscribe(&mut tree, app, move |_, _| {
        seen.borrow_mut().push("preview app".to_owned());
        Handled::Yes
    });
    note(&log, &mut tree, &KEY_DOWN, root, "root");

    let handled = InputRouter::default().key(
        &mut tree,
        &ElementTypes::from_link_time(),
        root,
        &common::key::key_down().key,
    );

    assert_eq!(handled, Handled::Yes);
    assert_eq!(lines(&log), ["preview app"]);
}

// A key going up raises the up pair and not the down pair.
#[test]
fn key_up_raises_the_up_pair() {
    let log = Log::default();
    let (mut tree, _, root) = under_application(&log);
    note(&log, &mut tree, &PREVIEW_KEY_UP, root, "preview up");
    note(&log, &mut tree, &KEY_UP, root, "up");
    note(&log, &mut tree, &KEY_DOWN, root, "down");
    let mut key = common::key::key_down().key;
    key.state = KeyState::Up;

    InputRouter::default().key(&mut tree, &ElementTypes::from_link_time(), root, &key);

    assert_eq!(
        lines(&log),
        [
            "preview up".to_owned(),
            reacted("root", "KeyUp", root),
            "up".to_owned()
        ]
    );
}

// Text goes to the surface root through its own pair, as given.
#[test]
fn text_input_reaches_the_root() {
    let log = Log::default();
    let (mut tree, _, root) = under_application(&log);
    note(&log, &mut tree, &PREVIEW_TEXT_INPUT, root, "preview text");
    let seen = Rc::new(RefCell::new(String::new()));
    let store = Rc::clone(&seen);
    TEXT_INPUT.subscribe(&mut tree, root, move |_, args| {
        store.borrow_mut().push_str(&args.input.text);
        Handled::No
    });
    let text = TextInput { text: "é".into() };

    InputRouter::default().text(&mut tree, &ElementTypes::from_link_time(), root, &text);

    assert_eq!(
        lines(&log),
        [
            "preview text".to_owned(),
            reacted("root", "TextInput", root)
        ]
    );
    assert_eq!(*seen.borrow(), "é");
}

// A pointer released where it hovers exits nothing, whatever kind it is: only a touch contact
// stops hovering when it is lifted.
#[test]
fn a_released_mouse_or_pen_at_the_same_point_exits_nothing() {
    for pen in [false, true] {
        let log = Log::default();
        let (mut ui, _, _) = watched(&log);
        let send = |pointer: Pointer| if pen { as_pen(pointer) } else { pointer };
        ui.router_event(send(mouse(PointerPhase::Enter, 10.0, 10.0)));
        log.borrow_mut().clear();

        ui.router_event(send(mouse(UP, 10.0, 10.0)));
        ui.router_event(send(mouse(UP, 10.0, 10.0)));

        assert_eq!(handler_lines(&log), Vec::<String>::new(), "pen: {pen}");
    }
}

// A pointer released over another leaf first exits the leaf it left and enters the new one, and
// then raises its release, in both phases.
#[test]
fn a_released_mouse_or_pen_over_another_leaf_exits_enters_then_releases() {
    for pen in [false, true] {
        let log = Log::default();
        let (mut ui, _, b) = watched(&log);
        note(
            &log,
            &mut ui.tree,
            &PREVIEW_POINTER_RELEASED,
            b,
            "preview released",
        );
        note(&log, &mut ui.tree, &POINTER_RELEASED, b, "released");
        let send = |pointer: Pointer| if pen { as_pen(pointer) } else { pointer };
        ui.router_event(send(mouse(PointerPhase::Enter, 10.0, 10.0)));
        log.borrow_mut().clear();

        ui.router_event(send(mouse(UP, 60.0, 10.0)));

        assert_eq!(
            handler_lines(&log),
            ["a exited", "b entered", "preview released", "released"],
            "pen: {pen}"
        );
    }
}

// A touch contact canceled while it is down exits its whole chain once, deepest first.
#[test]
fn a_canceled_touch_exits_its_whole_chain_once() {
    let log = Log::default();
    let (mut ui, _, _) = watched(&log);
    ui.router_event(touch(DOWN, 60.0, 10.0));
    log.borrow_mut().clear();

    ui.router_event(touch(PointerPhase::Cancel, 60.0, 10.0));
    assert_eq!(handler_lines(&log), ["b exited", "root exited"]);
    log.borrow_mut().clear();
    ui.router_event(touch(PointerPhase::Cancel, 60.0, 10.0));

    assert_eq!(handler_lines(&log), Vec::<String>::new());
}

// A refresh after a move re-targets the pointer from where it moved to, not from where it
// entered: nothing changes at the same scale, and a new scale reads the new physical point.
#[test]
fn a_refresh_after_a_move_uses_the_moved_pointer() {
    let log = Log::default();
    let (mut ui, _, _) = watched(&log);
    ui.router_pointer(PointerPhase::Enter, 10.0, 10.0);
    ui.router_pointer(PointerPhase::Move, 60.0, 10.0);
    log.borrow_mut().clear();

    ui.router_refresh(1.0);
    assert_eq!(handler_lines(&log), Vec::<String>::new());
    ui.router_refresh(2.0);

    assert_eq!(handler_lines(&log), ["b exited", "a entered"]);
}

// A leaf moved under its sibling between two moves is exited, since its chain changed, and
// entered again where it now is; its exit has no position in the leaf's coordinates, since the
// leaf is no longer under the node it was.
#[test]
fn a_node_moved_under_another_parent_is_exited_and_entered_again() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let narrow = Reacting::named(&log, "a", false);
    narrow.layout.width.set(Some(20.0));
    narrow
        .layout
        .horizontal_alignment
        .set(HorizontalAlignment::Left);
    let wide = Reacting::named(&log, "b", false);
    wide.layout.width.set(Some(40.0));
    wide.layout
        .horizontal_alignment
        .set(HorizontalAlignment::Right);
    let (a, b) = (ui.add(ui.root, narrow), ui.add(ui.root, wide));
    ui.run(SIZE);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let store = Rc::clone(&seen);
    POINTER_EXITED.subscribe(&mut ui.tree, a, move |cx, args| {
        store.borrow_mut().push(args.position_in(cx.source()));
        Handled::No
    });
    note(&log, &mut ui.tree, &POINTER_EXITED, a, "a exited");
    note(&log, &mut ui.tree, &POINTER_ENTERED, a, "a entered");
    note(&log, &mut ui.tree, &POINTER_ENTERED, b, "b entered");
    ui.router_pointer(PointerPhase::Enter, 10.0, 10.0);
    Children::remove(&mut ui.tree, ui.root, a);
    Children::add(&mut ui.tree, b, a);
    ui.run(SIZE);
    log.borrow_mut().clear();

    ui.router_pointer(PointerPhase::Move, 70.0, 10.0);
    assert_eq!(handler_lines(&log), ["a exited", "b entered"]);
    log.borrow_mut().clear();
    ui.router_pointer(PointerPhase::Move, 50.0, 10.0);

    assert_eq!(handler_lines(&log), ["a entered"]);
    assert_eq!(*seen.borrow(), [None]);
}

// A leaf moved under its sibling that is still under the pointer is on both chains: it is exited
// and entered again, and its exit reads the position in its coordinates as it is arranged now.
#[test]
fn a_moved_node_still_under_the_pointer_reads_its_current_position_on_exit() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let narrow = Reacting::named(&log, "a", false);
    narrow.layout.width.set(Some(20.0));
    narrow
        .layout
        .horizontal_alignment
        .set(HorizontalAlignment::Left);
    let wide = Reacting::named(&log, "b", false);
    wide.layout.width.set(Some(40.0));
    wide.layout
        .horizontal_alignment
        .set(HorizontalAlignment::Right);
    let (a, b) = (ui.add(ui.root, narrow), ui.add(ui.root, wide));
    ui.run(SIZE);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let store = Rc::clone(&seen);
    POINTER_EXITED.subscribe(&mut ui.tree, a, move |cx, args| {
        store.borrow_mut().push(args.position_in(cx.source()));
        Handled::No
    });
    note(&log, &mut ui.tree, &POINTER_EXITED, a, "a exited");
    note(&log, &mut ui.tree, &POINTER_ENTERED, a, "a entered");
    note(&log, &mut ui.tree, &POINTER_ENTERED, b, "b entered");
    ui.router_pointer(PointerPhase::Enter, 10.0, 10.0);
    Children::remove(&mut ui.tree, ui.root, a);
    Children::add(&mut ui.tree, b, a);
    ui.run(SIZE);
    log.borrow_mut().clear();

    ui.router_pointer(PointerPhase::Move, 50.0, 10.0);

    assert_eq!(handler_lines(&log), ["a exited", "b entered", "a entered"]);
    assert_eq!(*seen.borrow(), [Some(Point::new(10.0, 10.0))]);
}

// `on_event` is told which event it got and which node it was raised on, for every path the
// router raises: the pointer's events and the wheel on a leaf.
#[test]
fn on_event_receives_each_pointer_event_with_its_source() {
    let log = Log::default();
    let mut ui = laid_out(Reacting::named(&log, "leaf", false), SIZE);
    let leaf = ui.root;
    let cases = [
        ("PointerEntered", PointerPhase::Enter),
        ("PointerMoved", PointerPhase::Move),
        ("PointerPressed", DOWN),
        ("PointerReleased", UP),
        ("PointerExited", PointerPhase::Leave),
    ];

    for (variant, phase) in cases {
        log.borrow_mut().clear();
        ui.router_pointer(phase, 10.0, 10.0);
        assert_eq!(lines(&log), [reacted("leaf", variant, leaf)], "{variant}");
    }
    log.borrow_mut().clear();
    ui.router_wheel(10.0, 10.0);

    assert_eq!(lines(&log), [reacted("leaf", "PointerWheel", leaf)]);
}

// A stop above the source is told the source, not its own node.
#[test]
fn on_event_above_the_source_is_told_the_source() {
    let log = Log::default();
    let mut ui = laid_out(Reacting::named(&log, "parent", false), SIZE);
    let child = ui.add(ui.root, Reacting::named(&log, "child", false));
    ui.run(SIZE);
    hover(&mut ui, &log, 10.0, 10.0);

    ui.router_pointer(DOWN, 10.0, 10.0);

    assert_eq!(
        lines(&log),
        [
            reacted("child", "PointerPressed", child),
            reacted("parent", "PointerPressed", child)
        ]
    );
}

// The exits and enters a move causes reach the elements' `on_event` as the exit and the enter,
// each raised on its own node, before the move itself.
#[test]
fn on_event_receives_the_exit_and_enter_a_move_causes() {
    let log = Log::default();
    let (mut ui, a, b) = side_by_side(&log);
    ui.router_pointer(PointerPhase::Enter, 10.0, 10.0);
    log.borrow_mut().clear();

    ui.router_pointer(PointerPhase::Move, 60.0, 10.0);

    assert_eq!(
        lines(&log),
        [
            reacted("a", "PointerExited", a),
            reacted("b", "PointerEntered", b),
            reacted("b", "PointerMoved", b)
        ]
    );
}

// A lifted finger at a position that isn't finite still stops hovering: its chain is exited at
// once, and a later refresh has nothing left to re-target.
#[test]
fn a_lifted_finger_at_a_non_finite_point_stops_hovering() {
    let log = Log::default();
    let (mut ui, _, _) = watched(&log);
    ui.router_event(touch(DOWN, 60.0, 10.0));
    log.borrow_mut().clear();

    ui.router_event(touch(UP, f32::NAN, 10.0));
    assert_eq!(handler_lines(&log), ["b exited", "root exited"]);
    log.borrow_mut().clear();
    ui.router_refresh(2.0);

    assert_eq!(handler_lines(&log), Vec::<String>::new());
}

// A leave reported at a scale that isn't finite still ends the hover: the whole chain is exited,
// deepest first, with the leave's own raw position, and the pointer is forgotten.
#[test]
fn a_leave_at_a_non_finite_scale_still_exits() {
    let log = Log::default();
    let (mut ui, a, _) = watched(&log);
    let raw = Rc::new(RefCell::new(Vec::new()));
    let store = Rc::clone(&raw);
    POINTER_EXITED.subscribe(&mut ui.tree, a, move |_, args| {
        store.borrow_mut().push(args.pointer.position);
        Handled::No
    });
    hover(&mut ui, &log, 10.0, 10.0);

    ui.router_event_at(mouse(PointerPhase::Leave, 10.0, 10.0), f32::NAN);
    assert_eq!(handler_lines(&log), ["a exited", "root exited"]);
    assert_eq!(*raw.borrow(), [PhysicalPoint { x: 10.0, y: 10.0 }]);
    log.borrow_mut().clear();
    ui.router_refresh(1.0);

    assert_eq!(handler_lines(&log), Vec::<String>::new());
}

// The exits an ending event raises at a position that isn't finite carry the last position that
// was, after a move: finite, in the raw event too, and in the exited leaf's own coordinates.
#[test]
fn exits_after_a_non_finite_end_carry_the_last_good_point() {
    let log = Log::default();
    let (mut ui, _, b) = watched(&log);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let store = Rc::clone(&seen);
    POINTER_EXITED.subscribe(&mut ui.tree, b, move |cx, args| {
        store.borrow_mut().push((
            args.location.position,
            args.pointer.position,
            args.position_in(cx.source()),
        ));
        Handled::No
    });
    ui.router_event(touch(DOWN, 10.0, 10.0));
    ui.router_event(touch(PointerPhase::Move, 60.0, 10.0));

    ui.router_event(touch(UP, f32::NAN, 10.0));

    assert_eq!(
        *seen.borrow(),
        [(
            Point::new(60.0, 10.0),
            PhysicalPoint { x: 60.0, y: 10.0 },
            Some(Point::new(20.0, 10.0))
        )]
    );
}

// A surface lost ends every pointer's hover: each chain is exited deepest first, the pointers in
// the order they were first seen, and nothing is left for a refresh to re-target.
#[test]
fn end_hovers_exits_every_pointer_and_forgets_them() {
    let log = Log::default();
    let (mut ui, _, _) = watched(&log);
    ui.router_pointer(PointerPhase::Enter, 10.0, 10.0);
    ui.router_event(touch(DOWN, 60.0, 10.0));
    log.borrow_mut().clear();

    ui.router_end_hovers();
    assert_eq!(
        handler_lines(&log),
        ["a exited", "root exited", "b exited", "root exited"]
    );
    log.borrow_mut().clear();
    ui.router_refresh(1.0);
    ui.router_end_hovers();

    assert_eq!(handler_lines(&log), Vec::<String>::new());
}

// A pointer whose last event was not finite is exited at the last position that was.
#[test]
fn a_loss_after_a_non_finite_event_uses_the_last_good_point() {
    let log = Log::default();
    let (mut ui, _, b) = watched(&log);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let store = Rc::clone(&seen);
    POINTER_EXITED.subscribe(&mut ui.tree, b, move |cx, args| {
        store
            .borrow_mut()
            .push((args.location.position, args.position_in(cx.source())));
        Handled::No
    });
    ui.router_pointer(PointerPhase::Enter, 60.0, 10.0);
    ui.router_pointer(PointerPhase::Move, f32::NAN, 10.0);

    ui.router_end_hovers();

    assert_eq!(
        *seen.borrow(),
        [(Point::new(60.0, 10.0), Some(Point::new(20.0, 10.0)))]
    );
}

// Ending the hovers says whether it exited anything, and the router says whether it holds a
// pointer over an element: both answers for a router with a hover, for one whose pointer is over
// nothing and for one that holds none.
#[test]
fn end_hovers_and_is_hovering_say_whether_a_pointer_is_over_an_element() {
    let log = Log::default();
    let (mut ui, _, _) = watched(&log);
    assert!(!ui.router_is_hovering());
    assert!(!ui.router_end_hovers());

    ui.router_pointer(PointerPhase::Enter, 500.0, 500.0);
    assert!(!ui.router_is_hovering());
    assert!(!ui.router_end_hovers());

    ui.router_pointer(PointerPhase::Enter, 10.0, 10.0);
    assert!(ui.router_is_hovering());
    assert!(ui.router_end_hovers());

    assert!(!ui.router_is_hovering());
    assert!(!ui.router_end_hovers());
}

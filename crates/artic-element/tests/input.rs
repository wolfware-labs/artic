// The router sends a pointer event to the element under it: its Preview event tunnels, the event
// bubbles, and each element's own on_event runs before its handlers while the event is unhandled.

mod common;

use artic_core::input::{PointerButton, PointerPhase};
use artic_core::tree::{NodeId, UiTree};
use artic_element::events::{
    POINTER_MOVED, POINTER_PRESSED, POINTER_RELEASED, POINTER_WHEEL, PREVIEW_POINTER_PRESSED,
    PointerEventArgs,
};
use artic_element::{Handled, RoutedEvent};
use artic_layout::geometry::{Point, Size, Thickness, Transform};
use artic_layout::{HorizontalAlignment, VerticalAlignment};
use common::{Board, Fixture, Log, Reacting, laid_out};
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

/// The log's lines.
fn lines(log: &Log) -> Vec<String> {
    log.borrow().clone()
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

    let handled = ui.router_pointer(DOWN, 60.0, 10.0);

    assert_eq!(handled, Handled::No);
    assert_eq!(lines(&log), ["b on_event", "b handler"]);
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

    ui.router_pointer(DOWN, 10.0, 10.0);

    assert_eq!(
        lines(&log),
        [
            "preview root",
            "preview leaf",
            "leaf on_event",
            "leaf",
            "root"
        ]
    );
}

// An element's own on_event runs before the handlers subscribed on its node.
#[test]
fn on_event_runs_before_the_handlers_at_its_node() {
    let log = Log::default();
    let mut ui = laid_out(Reacting::named(&log, "leaf", false), SIZE);
    note(&log, &mut ui.tree, &POINTER_PRESSED, ui.root, "handler");

    ui.router_pointer(DOWN, 10.0, 10.0);

    assert_eq!(lines(&log), ["leaf on_event", "handler"]);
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

    let handled = ui.router_pointer(DOWN, 10.0, 10.0);

    assert_eq!(handled, Handled::Yes);
    assert_eq!(lines(&log), ["inner on_event", "outer sees handled"]);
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
        *store.borrow_mut() = Some((args.position, [at(root), at(middle), at(leaf), at(sibling)]));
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

// A position that isn't finite routes nothing, and neither does a point outside every element.
#[test]
fn a_non_finite_position_routes_nothing() {
    let log = Log::default();
    let mut ui = laid_out(Reacting::named(&log, "leaf", true), SIZE);
    note(&log, &mut ui.tree, &POINTER_PRESSED, ui.root, "handler");

    for (x, y) in [(f32::NAN, 5.0), (5.0, f32::INFINITY)] {
        assert_eq!(ui.router_pointer(DOWN, x, y), Handled::No);
    }

    assert_eq!(lines(&log), Vec::<String>::new());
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

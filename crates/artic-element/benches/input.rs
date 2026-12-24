//! Input routing: a press, a move, a wheel turn, a refresh, a key and text through
//! `InputRouter`, on chains of counting nodes. Each case checks, before it is timed, that the
//! handlers and elements it should reach ran the number of times it expects.
//!
//! The paths that end a hover are timed too. `end_hovers` ends every pointer's hover, as a lost
//! surface does: its setup, a fresh chain with the pointers hovering, is outside the timing.
//! `pointer_leave` times an enter and the leave that ends it as a pair, so its figure includes
//! the enter.

#[path = "../tests/common/mod.rs"]
mod common;

use artic_core::input::{PointerButton, PointerId, PointerKind, PointerPhase, TextInput};
use artic_core::tree::{NodeId, UiTree};
use artic_element::events::{
    KEY_DOWN, POINTER_ENTERED, POINTER_EXITED, POINTER_MOVED, POINTER_PRESSED, POINTER_WHEEL,
    PREVIEW_KEY_DOWN, PREVIEW_POINTER_MOVED, PREVIEW_POINTER_PRESSED, PREVIEW_POINTER_WHEEL,
    PREVIEW_TEXT_INPUT, TEXT_INPUT,
};
use artic_element::{
    Application, Children, ElementImpl, ElementTypes, EventCx, Handled, InputEvent, InputRouter,
    RoutedEvent,
};
use artic_layout::HorizontalAlignment;
use artic_layout::geometry::{Size, Thickness};
use artic_macros::element;
use common::{Fixture, laid_out, mouse};
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use std::cell::{Cell, RefCell};
use std::hint::black_box;
use std::rc::Rc;

const SIZE: Size = Size::new(80.0, 20.0);
const DOWN: PointerPhase = PointerPhase::Down(PointerButton::Primary);

/// A count shared by the nodes and handlers of one case.
type Calls = Rc<Cell<usize>>;

/// A node that counts the input events its own `on_event` receives.
#[element]
#[derive(Debug)]
struct Counting {
    events: Calls,
}

impl ElementImpl for Counting {
    fn on_event(&mut self, _cx: &mut EventCx<'_>, _event: &InputEvent<'_>) -> Handled {
        self.events.set(self.events.get() + 1);
        Handled::No
    }
}

/// A node that adds its events to `events`.
fn counting(events: &Calls) -> Counting {
    Counting {
        events: Rc::clone(events),
        ..Counting::default()
    }
}

/// A laid out chain of `depth` counting nodes, the root first, each filling its parent.
fn chain(depth: usize, events: &Calls) -> (Fixture, Vec<NodeId>) {
    let mut ui = laid_out(counting(events), SIZE);
    let mut nodes = vec![ui.root];
    for _ in 1..depth {
        let parent = *nodes.last().expect("a chain has a root");
        nodes.push(ui.add(parent, counting(events)));
    }
    ui.run(SIZE);
    (ui, nodes)
}

/// Subscribes a handler on each of `nodes` that counts the calls of `event` into `calls`.
fn listen<A: 'static>(
    ui: &mut Fixture,
    nodes: &[NodeId],
    event: &'static RoutedEvent<A>,
    calls: &Calls,
) {
    for &node in nodes {
        let calls = Rc::clone(calls);
        event.subscribe(&mut ui.tree, node, move |_, _| {
            calls.set(calls.get() + 1);
            Handled::No
        });
    }
}

/// Forgets what a case has counted so far.
fn reset(counts: &[&Calls]) {
    for count in counts {
        count.set(0);
    }
}

/// A press at depth 1, 8 and 32: the hit test, the route, the positions, each element's own
/// `on_event` and both phases' handlers.
fn pointer_pressed(c: &mut Criterion) {
    let mut group = c.benchmark_group("input");
    for depth in [1, 8, 32] {
        let (events, calls) = (Calls::default(), Calls::default());
        let (mut ui, nodes) = chain(depth, &events);
        listen(&mut ui, &nodes, &PREVIEW_POINTER_PRESSED, &calls);
        listen(&mut ui, &nodes, &POINTER_PRESSED, &calls);
        ui.router_pointer(DOWN, 10.0, 10.0);
        reset(&[&events, &calls]);
        assert_eq!(ui.router_pointer(DOWN, 10.0, 10.0), Handled::No);
        assert_eq!(
            (calls.get(), events.get()),
            (2 * depth, depth),
            "a press runs both phases' handlers and each element's on_event once"
        );
        group.bench_function(format!("pointer_pressed/{depth}"), |b| {
            b.iter(|| ui.router_pointer(DOWN, black_box(10.0), 10.0))
        });
    }
    group.finish();
}

/// A move that stays on one leaf, at depth 32, alternating two points so the hit cache misses.
fn pointer_moved_same_target(c: &mut Criterion) {
    let (events, calls, hover) = (Calls::default(), Calls::default(), Calls::default());
    let (mut ui, nodes) = chain(32, &events);
    listen(&mut ui, &nodes, &PREVIEW_POINTER_MOVED, &calls);
    listen(&mut ui, &nodes, &POINTER_MOVED, &calls);
    listen(&mut ui, &nodes, &POINTER_ENTERED, &hover);
    listen(&mut ui, &nodes, &POINTER_EXITED, &hover);
    let mut at = |x: f32| ui.router_pointer(PointerPhase::Move, x, 10.0);
    at(10.0);
    reset(&[&events, &calls, &hover]);
    at(12.0);
    assert_eq!(
        (calls.get(), events.get(), hover.get()),
        (64, 32, 0),
        "a move on the same leaf raises the pair and no enter or exit"
    );
    let right = Cell::new(false);
    c.bench_function("input/pointer_moved/same_target/32", |b| {
        b.iter(|| {
            at(if right.replace(!right.get()) {
                12.0
            } else {
                10.0
            })
        })
    });
}

/// A move between two sibling leaves under a chain of 31, which exits one and enters the other.
fn pointer_moved_new_target(c: &mut Criterion) {
    let (events, hover) = (Calls::default(), Calls::default());
    let (mut ui, nodes) = chain(31, &events);
    let parent = *nodes.last().expect("a chain has a root");
    let mut sides = Vec::new();
    for side in [HorizontalAlignment::Left, HorizontalAlignment::Right] {
        let leaf = counting(&events);
        leaf.layout.width.set(Some(40.0));
        leaf.layout.horizontal_alignment.set(side);
        sides.push(ui.add(parent, leaf));
    }
    ui.run(SIZE);
    listen(&mut ui, &sides, &POINTER_ENTERED, &hover);
    listen(&mut ui, &sides, &POINTER_EXITED, &hover);
    let mut at = |x: f32| ui.router_pointer(PointerPhase::Move, x, 10.0);
    at(10.0);
    reset(&[&hover]);
    at(60.0);
    assert_eq!(
        hover.get(),
        2,
        "a move to the sibling exits one leaf and enters the other"
    );
    let right = Cell::new(false);
    c.bench_function("input/pointer_moved/new_target/32", |b| {
        b.iter(|| {
            at(if right.replace(!right.get()) {
                10.0
            } else {
                60.0
            })
        })
    });
}

/// A wheel turn over a chain of 32.
fn pointer_wheel(c: &mut Criterion) {
    let (events, calls) = (Calls::default(), Calls::default());
    let (mut ui, nodes) = chain(32, &events);
    listen(&mut ui, &nodes, &PREVIEW_POINTER_WHEEL, &calls);
    listen(&mut ui, &nodes, &POINTER_WHEEL, &calls);
    let target = *nodes.last().expect("the chain has nodes");
    let positioned = Rc::new(Cell::new(false));
    let seen = Rc::clone(&positioned);
    POINTER_WHEEL.subscribe(&mut ui.tree, target, move |cx, args| {
        seen.set(args.position_in(cx.source()).is_some());
        Handled::No
    });
    assert_eq!(ui.router_wheel(10.0, 10.0), Handled::No);
    assert!(positioned.get(), "a wheel handler reads its own position");
    reset(&[&calls, &events]);
    assert_eq!(ui.router_wheel(10.0, 10.0), Handled::No);
    assert_eq!(
        (calls.get(), events.get()),
        (64, 32),
        "a wheel turn runs both phases' handlers and each element's on_event once"
    );
    c.bench_function("input/pointer_wheel/32", |b| {
        b.iter(|| ui.router_wheel(black_box(10.0), 10.0))
    });
}

/// A refresh after a frame that moved nothing: the hit cache answers, and nothing is raised.
fn refresh_unchanged(c: &mut Criterion) {
    let (events, hover) = (Calls::default(), Calls::default());
    let (mut ui, nodes) = chain(32, &events);
    listen(&mut ui, &nodes, &POINTER_ENTERED, &hover);
    listen(&mut ui, &nodes, &POINTER_EXITED, &hover);
    ui.router_pointer(PointerPhase::Enter, 10.0, 10.0);
    reset(&[&hover]);
    ui.router_refresh(1.0);
    assert_eq!(
        hover.get(),
        0,
        "a refresh with nothing moved raises nothing"
    );
    c.bench_function("input/refresh/unchanged", |b| {
        b.iter(|| ui.router_refresh(black_box(1.0)))
    });
}

/// A refresh after a frame that moved the leaf under the pointer away, and back, each time.
fn refresh_moved(c: &mut Criterion) {
    let (events, hover) = (Calls::default(), Calls::default());
    let mut ui = laid_out(counting(&events), SIZE);
    let back = ui.add(ui.root, counting(&events));
    let front = counting(&events);
    front.layout.width.set(Some(40.0));
    front
        .layout
        .horizontal_alignment
        .set(HorizontalAlignment::Left);
    let front = ui.add(ui.root, front);
    ui.run(SIZE);
    listen(&mut ui, &[front, back], &POINTER_ENTERED, &hover);
    listen(&mut ui, &[front, back], &POINTER_EXITED, &hover);
    ui.router_pointer(PointerPhase::Enter, 10.0, 10.0);
    let ui = RefCell::new(ui);
    let away = Cell::new(false);
    let flip = || {
        let mut ui = ui.borrow_mut();
        let margin = if away.replace(!away.get()) { 0.0 } else { 30.0 };
        let node = ui.tree.get_as::<Counting>(front).expect("a counting node");
        node.layout
            .margin
            .set(Thickness::new(margin, 0.0, 0.0, 0.0));
        ui.run(SIZE);
    };
    reset(&[&hover]);
    flip();
    ui.borrow_mut().router_refresh(1.0);
    assert_eq!(
        hover.get(),
        2,
        "a refresh after the leaf moved exits it and enters what is under"
    );
    c.bench_function("input/refresh/moved", |b| {
        b.iter_batched(
            flip,
            |()| ui.borrow_mut().router_refresh(1.0),
            BatchSize::PerIteration,
        )
    });
}

/// A chain of 32 counting nodes with `pointers` pointers hovering over its leaf, a mouse and
/// touch contacts, and a handler on each node that counts exits into the returned count. What the
/// hovering counted is forgotten.
fn hovered(pointers: u64, events: &Calls) -> (Fixture, Calls) {
    let (mut ui, nodes) = chain(32, events);
    let exits = Calls::default();
    listen(&mut ui, &nodes, &POINTER_EXITED, &exits);
    for id in 0..pointers {
        let mut pointer = mouse(PointerPhase::Enter, 10.0, 10.0);
        if id > 0 {
            pointer.id = PointerId(id + 1);
            pointer.kind = PointerKind::Touch;
        }
        ui.router_event(pointer);
    }
    reset(&[events, &exits]);
    (ui, exits)
}

/// Ending every hover of one pointer and of four, over a chain of 32.
fn end_hovers(c: &mut Criterion) {
    let mut group = c.benchmark_group("input");
    for pointers in [1, 4] {
        let events = Calls::default();
        let (mut ui, exits) = hovered(pointers, &events);
        ui.router_end_hovers();
        assert_eq!(
            (exits.get(), events.get()),
            (32 * pointers as usize, 32 * pointers as usize),
            "ending the hovers exits the whole chain of each pointer once"
        );
        group.bench_function(format!("end_hovers/{pointers}"), |b| {
            b.iter_batched(
                || hovered(pointers, &events).0,
                |mut ui| {
                    ui.router_end_hovers();
                    ui
                },
                BatchSize::SmallInput,
            )
        });
    }
    group.finish();
}

/// A pointer entering a chain of 32 and leaving it.
fn pointer_leave(c: &mut Criterion) {
    let (events, exits) = (Calls::default(), Calls::default());
    let (mut ui, nodes) = chain(32, &events);
    listen(&mut ui, &nodes, &POINTER_EXITED, &exits);
    let mut enter_and_leave = || {
        ui.router_pointer(PointerPhase::Enter, 10.0, 10.0);
        ui.router_pointer(PointerPhase::Leave, 10.0, 10.0);
    };
    enter_and_leave();
    assert_eq!(exits.get(), 32, "a leave exits the whole chain once");
    c.bench_function("input/pointer_leave/32", |b| b.iter(&mut enter_and_leave));
}

/// An application with one counting node standing for the surface root, and nothing laid out.
fn under_application(events: &Calls) -> (UiTree, Vec<NodeId>) {
    let mut tree = UiTree::new();
    let app = tree.alloc(Box::new(Application::default()));
    let root = tree.alloc(Box::new(counting(events)));
    Children::add(&mut tree, app, root);
    (tree, vec![app, root])
}

/// A key down to the surface root, from the application down and back.
fn key_down(c: &mut Criterion) {
    let (events, calls) = (Calls::default(), Calls::default());
    let (mut tree, nodes) = under_application(&events);
    for &node in &nodes {
        for event in [&PREVIEW_KEY_DOWN, &KEY_DOWN] {
            let calls = Rc::clone(&calls);
            event.subscribe(&mut tree, node, move |_, _| {
                calls.set(calls.get() + 1);
                Handled::No
            });
        }
    }
    let (router, types, key) = (
        InputRouter::default(),
        ElementTypes::from_link_time(),
        common::key::key_down().key,
    );
    let root = nodes[1];
    assert_eq!(router.key(&mut tree, &types, root, &key), Handled::No);
    assert_eq!(
        (calls.get(), events.get()),
        (4, 1),
        "a key runs both phases' handlers on the application and the root, and the root's on_event"
    );
    c.bench_function("input/key_down", |b| {
        b.iter(|| router.key(&mut tree, &types, root, black_box(&key)))
    });
}

/// Entered text to the surface root, from the application down and back.
fn text_input(c: &mut Criterion) {
    let (events, calls) = (Calls::default(), Calls::default());
    let (mut tree, nodes) = under_application(&events);
    for &node in &nodes {
        for event in [&PREVIEW_TEXT_INPUT, &TEXT_INPUT] {
            let calls = Rc::clone(&calls);
            event.subscribe(&mut tree, node, move |_, _| {
                calls.set(calls.get() + 1);
                Handled::No
            });
        }
    }
    let (router, types) = (InputRouter::default(), ElementTypes::from_link_time());
    let (root, text) = (nodes[1], TextInput { text: "a".into() });
    assert_eq!(router.text(&mut tree, &types, root, &text), Handled::No);
    assert_eq!(
        (calls.get(), events.get()),
        (4, 1),
        "text runs both phases' handlers and the root's on_event"
    );
    c.bench_function("input/text_input", |b| {
        b.iter(|| router.text(&mut tree, &types, root, black_box(&text)))
    });
}

criterion_group!(
    benches,
    pointer_pressed,
    pointer_moved_same_target,
    pointer_moved_new_target,
    pointer_wheel,
    refresh_unchanged,
    refresh_moved,
    end_hovers,
    pointer_leave,
    key_down,
    text_input
);
criterion_main!(benches);

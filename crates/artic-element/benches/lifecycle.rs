//! The lifecycle pass: raising the attach, detach, unload, load and size events from the links the
//! tree logged and from what layout reports. Each case checks, before it is timed, that the events
//! it raises ran the number of times it expects.
//!
//! `idle` is what every settle pass pays when nothing was linked. `attach` links 1, 32 and 256
//! children under the root, and `attach_built` links a tree of 256 nodes that was built bottom-up
//! and joins the root at its last link, which logs the descendants before their ancestors.
//! `detach` cuts that many loaded children, which detaches and unloads each. `loaded` gives that
//! many pending nodes their first layout and `size_changed` resizes 32 loaded children; both
//! lay out outside the timing and time the events alone. `loaded_elsewhere` lays one surface out
//! again while 1,000 pending nodes wait under another: the skip that the generation allows keeps
//! its cost off the frame. The setup of each case is outside the timing.

#[path = "../tests/common/mod.rs"]
mod common;

use artic_core::tree::NodeId;
use artic_element::events::{
    ATTACHED_TO_VISUAL_TREE, DETACHED_FROM_VISUAL_TREE, LOADED, SIZE_CHANGED, UNLOADED,
};
use artic_element::{Children, RoutedEvent};
use artic_layout::HorizontalAlignment;
use artic_layout::geometry::Size;
use common::{Board, Calls, Fixture, laid_out, listen};
use criterion::{BatchSize, BenchmarkId, Criterion, criterion_group, criterion_main};
use std::hint::black_box;

const SIZE: Size = Size::new(80.0, 20.0);
const COUNTS: [usize; 3] = [1, 32, 256];

/// A laid out tree, `count` boards linked under its root and each listening to `event`, with
/// nothing raised for them yet.
fn linked<A: 'static>(
    count: usize,
    event: &'static RoutedEvent<A>,
    calls: &Calls,
) -> (Fixture, Vec<NodeId>) {
    let mut ui = laid_out(Board::default(), SIZE);
    let root = ui.root;
    let nodes = (0..count)
        .map(|_| {
            let node = ui.add(root, Board::default());
            listen(&mut ui, &[node], event, calls);
            node
        })
        .collect();
    (ui, nodes)
}

/// A laid out tree with `count` boards loaded under its root and nothing listening yet.
fn loaded(count: usize) -> (Fixture, Vec<NodeId>) {
    let mut ui = laid_out(Board::default(), SIZE);
    let root = ui.root;
    let nodes = (0..count).map(|_| ui.add(root, Board::default())).collect();
    ui.run(SIZE);
    (ui, nodes)
}

/// A settle pass with nothing linked since the last one.
fn idle(c: &mut Criterion) {
    let (mut ui, _) = loaded(256);
    assert!(!ui.structural(), "nothing was linked");
    c.bench_function("lifecycle/idle", |b| b.iter(|| black_box(ui.structural())));
}

/// Links `count` children under the root.
fn attach(c: &mut Criterion) {
    let mut group = c.benchmark_group("lifecycle/attach");
    for count in COUNTS {
        let calls = Calls::default();
        let (mut ui, _) = linked(count, &ATTACHED_TO_VISUAL_TREE, &calls);
        assert!(ui.structural());
        assert_eq!(calls.get(), count, "each child is attached once");
        group.bench_function(BenchmarkId::from_parameter(count), |b| {
            b.iter_batched(
                || linked(count, &ATTACHED_TO_VISUAL_TREE, &calls).0,
                |mut ui| {
                    ui.structural();
                    ui
                },
                BatchSize::PerIteration,
            );
        });
    }
    group.finish();
}

/// A tree of 256 boards, one top over 15 middle boards over 16 leaves each, built bottom-up, each
/// listening to `event`, whose top is not linked to the root yet. Returns the fixture and the top.
fn built<A: 'static>(event: &'static RoutedEvent<A>, calls: &Calls) -> (Fixture, NodeId) {
    let mut ui = laid_out(Board::default(), SIZE);
    let alloc = |ui: &mut Fixture| {
        let node = ui.tree.alloc(Box::new(Board::default()));
        listen(ui, &[node], event, calls);
        node
    };
    let top = alloc(&mut ui);
    let middles: Vec<NodeId> = (0..15).map(|_| alloc(&mut ui)).collect();
    for &middle in &middles {
        for _ in 0..16 {
            let leaf = alloc(&mut ui);
            Children::add(&mut ui.tree, middle, leaf);
        }
    }
    for &middle in &middles {
        Children::add(&mut ui.tree, top, middle);
    }
    (ui, top)
}

/// Links a subtree built bottom-up, whose descendants were logged before its top.
fn attach_built(c: &mut Criterion) {
    let calls = Calls::default();
    let (mut ui, top) = built(&ATTACHED_TO_VISUAL_TREE, &calls);
    let root = ui.root;
    Children::add(&mut ui.tree, root, top);
    assert!(ui.structural());
    assert_eq!(
        calls.get(),
        256,
        "each node of the subtree is attached once"
    );
    let mut group = c.benchmark_group("lifecycle/attach_built");
    group.bench_function("256", |b| {
        b.iter_batched(
            || {
                let (mut ui, top) = built(&ATTACHED_TO_VISUAL_TREE, &calls);
                let root = ui.root;
                Children::add(&mut ui.tree, root, top);
                ui
            },
            |mut ui| {
                ui.structural();
                ui
            },
            BatchSize::PerIteration,
        );
    });
    group.finish();
}

/// `count` loaded children, each listening to both events of a cut, with all of them cut.
fn cut(count: usize, calls: &Calls) -> Fixture {
    let (mut ui, nodes) = loaded(count);
    let root = ui.root;
    for node in nodes {
        listen(&mut ui, &[node], &DETACHED_FROM_VISUAL_TREE, calls);
        listen(&mut ui, &[node], &UNLOADED, calls);
        Children::remove(&mut ui.tree, root, node);
    }
    ui
}

/// Cuts `count` loaded children from the root, which detaches and unloads each.
fn detach(c: &mut Criterion) {
    let mut group = c.benchmark_group("lifecycle/detach");
    for count in COUNTS {
        let calls = Calls::default();
        let mut ui = cut(count, &calls);
        assert!(ui.structural());
        assert_eq!(
            calls.get(),
            2 * count,
            "each child is detached and unloaded"
        );
        group.bench_function(BenchmarkId::from_parameter(count), |b| {
            b.iter_batched(
                || cut(count, &calls),
                |mut ui| {
                    ui.structural();
                    ui
                },
                BatchSize::PerIteration,
            );
        });
    }
    group.finish();
}

/// `count` attached children waiting for their first layout, which has run but raised nothing.
fn waiting(count: usize, calls: &Calls) -> (Fixture, artic_layout::LayoutStats) {
    let (mut ui, _) = linked(count, &LOADED, calls);
    ui.structural();
    let root = ui.root;
    let stats = ui.lay_out_under(root, SIZE);
    (ui, stats)
}

/// Gives `count` waiting children their first layout's `Loaded`.
fn loaded_after_layout(c: &mut Criterion) {
    let mut group = c.benchmark_group("lifecycle/loaded");
    for count in COUNTS {
        let calls = Calls::default();
        let (mut ui, stats) = waiting(count, &calls);
        let root = ui.root;
        assert!(ui.raise_under(root, &stats));
        assert_eq!(calls.get(), count, "each child is loaded once");
        group.bench_function(BenchmarkId::from_parameter(count), |b| {
            b.iter_batched(
                || waiting(count, &calls),
                |(mut ui, stats)| {
                    let root = ui.root;
                    ui.raise_under(root, &stats);
                    ui
                },
                BatchSize::PerIteration,
            );
        });
    }
    group.finish();
}

/// A laid out tree whose root holds `first`, a surface laid out, and `second`, another that has
/// `count` pending children and is never laid out.
fn elsewhere(count: usize, calls: &Calls) -> (Fixture, NodeId) {
    let mut ui = laid_out(Board::default(), SIZE);
    let root = ui.root;
    let first = ui.add(root, Board::default());
    let second = ui.add(root, Board::default());
    for _ in 0..count {
        let node = ui.add(second, Board::default());
        listen(&mut ui, &[node], &LOADED, calls);
    }
    ui.structural();
    ui.run_under(first, SIZE);
    (ui, first)
}

/// Lays one surface out again while 1,000 pending nodes wait under another.
fn loaded_elsewhere(c: &mut Criterion) {
    let calls = Calls::default();
    let (mut ui, first) = elsewhere(1000, &calls);
    ui.run_under(first, SIZE);
    assert_eq!(calls.get(), 0, "the other surface's nodes keep waiting");
    c.bench_function("lifecycle/loaded_elsewhere/1000", |b| {
        b.iter(|| ui.run_under(first, black_box(SIZE)))
    });
}

/// Lays one surface out again after a node was linked or cut under it, which changes the
/// structure each frame, while 1,000 pending nodes wait under another surface.
fn loaded_elsewhere_relinked(c: &mut Criterion) {
    let calls = Calls::default();
    let (mut ui, first) = elsewhere(1000, &calls);
    let toggled = ui.add(first, Board::default());
    ui.run_under(first, SIZE);
    let mut linked = true;
    let mut frame = move |ui: &mut Fixture| {
        if linked {
            Children::remove(&mut ui.tree, first, toggled);
        } else {
            Children::add(&mut ui.tree, first, toggled);
        }
        linked = !linked;
        ui.run_under(first, SIZE)
    };
    frame(&mut ui);
    assert_eq!(calls.get(), 0, "the other surface's nodes keep waiting");
    c.bench_function("lifecycle/loaded_elsewhere_relinked/1000", |b| {
        b.iter(|| frame(&mut ui))
    });
}

/// A loaded subtree of 256 nodes under one parent of a surface, moved under another parent of the
/// same surface, which the pass has to find unchanged.
fn moved_subtree() -> Fixture {
    let mut ui = laid_out(Board::default(), SIZE);
    let root = ui.root;
    let surface = ui.add(root, Board::default());
    let [from, to] = [(); 2].map(|()| ui.add(surface, Board::default()));
    let top = ui.add(from, Board::default());
    for _ in 1..256 {
        ui.add(top, Board::default());
    }
    ui.run(SIZE);
    Children::add(&mut ui.tree, to, top);
    ui
}

/// Moves a loaded subtree inside one surface, which raises nothing and has to cost nothing in
/// proportion to the subtree.
fn moved(c: &mut Criterion) {
    let mut ui = moved_subtree();
    assert!(!ui.structural(), "a move inside the tree raises nothing");
    let mut group = c.benchmark_group("lifecycle/move");
    group.bench_function("256", |b| {
        b.iter_batched(
            moved_subtree,
            |mut ui| {
                ui.structural();
                ui
            },
            BatchSize::PerIteration,
        );
    });
    group.finish();
}

/// A subtree of 256 nodes, half loaded and half still waiting, moved from one surface to another:
/// returns the fixture and the new surface.
fn moved_between_surfaces(calls: &Calls) -> (Fixture, NodeId) {
    let mut ui = laid_out(Board::default(), SIZE);
    let root = ui.root;
    let [first, second] = [(); 2].map(|()| ui.add(root, Board::default()));
    let top = ui.add(first, Board::default());
    for _ in 1..128 {
        ui.add(top, Board::default());
    }
    ui.run_under(first, SIZE);
    ui.run_under(second, SIZE);
    for _ in 0..128 {
        let node = ui.add(top, Board::default());
        listen(&mut ui, &[node], &LOADED, calls);
    }
    ui.structural();
    Children::add(&mut ui.tree, second, top);
    (ui, second)
}

/// Moves a subtree to another surface, whose waiting nodes move with it.
fn move_surface(c: &mut Criterion) {
    let calls = Calls::default();
    let (mut ui, second) = moved_between_surfaces(&calls);
    assert!(!ui.structural(), "a move between surfaces raises nothing");
    ui.run_under(second, SIZE);
    assert_eq!(calls.get(), 128, "the new surface loads the waiting nodes");
    let mut group = c.benchmark_group("lifecycle/move_surface");
    group.bench_function("256", |b| {
        b.iter_batched(
            || moved_between_surfaces(&calls).0,
            |mut ui| {
                ui.structural();
                ui
            },
            BatchSize::PerIteration,
        );
    });
    group.finish();
}

/// 32 loaded children whose width is 40, with a laid out change to 60 waiting to be raised.
fn resizing(calls: &Calls) -> (Fixture, artic_layout::LayoutStats) {
    let mut ui = laid_out(Board::default(), SIZE);
    let root = ui.root;
    let nodes: Vec<NodeId> = (0..32)
        .map(|_| {
            let node = ui.add(root, Board::default());
            let board = ui.tree.get_as::<Board>(node).expect("a board");
            board.layout.width.set(Some(40.0));
            board
                .layout
                .horizontal_alignment
                .set(HorizontalAlignment::Left);
            node
        })
        .collect();
    ui.run(SIZE);
    for node in nodes {
        listen(&mut ui, &[node], &SIZE_CHANGED, calls);
        ui.tree
            .get_as::<Board>(node)
            .expect("a board")
            .layout
            .width
            .set(Some(60.0));
    }
    let stats = ui.lay_out_under(root, SIZE);
    (ui, stats)
}

/// Raises the size change of 32 loaded children.
fn size_changed(c: &mut Criterion) {
    let calls = Calls::default();
    let (mut ui, stats) = resizing(&calls);
    let root = ui.root;
    assert_eq!(stats.resized.len(), 32);
    assert!(ui.raise_under(root, &stats));
    assert_eq!(calls.get(), 32, "each child hears its size change once");
    let mut group = c.benchmark_group("lifecycle/size_changed");
    group.bench_function("32", |b| {
        b.iter_batched(
            || resizing(&calls),
            |(mut ui, stats)| {
                let root = ui.root;
                ui.raise_under(root, &stats);
                ui
            },
            BatchSize::PerIteration,
        );
    });
    group.finish();
}

criterion_group!(
    benches,
    idle,
    attach,
    attach_built,
    detach,
    loaded_after_layout,
    loaded_elsewhere,
    loaded_elsewhere_relinked,
    moved,
    move_surface,
    size_changed
);
criterion_main!(benches);

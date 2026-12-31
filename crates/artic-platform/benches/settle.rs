// What the runner pays at the end of every host call: settling, here from a `woken` call with no
// task queued, so the two drains find nothing, the one after-drain hook runs and does nothing, no
// write asks for a frame and the tree's structure is unchanged. The tree is an application with one
// surface holding a column, after the first settle opened it.
//
// Compare against main as the core benches do:
//
//   cargo bench -p artic-platform --bench settle -- --save-baseline main
//   cargo bench -p artic-platform --bench settle -- --baseline main
//
// `event_pointer` sends a mouse move to a drawn window, whose surface has a handler for it, and
// `event_key` a key to the same window. Both settle without asking for a frame.
//
// A frame settles too, whether it draws or returns early. `frame_redraw` times an OS redraw of the
// window, which presents the last scene again and settles; `frame_suspended` times a frame for the
// same window once it's suspended, which draws nothing and settles; `frame_drawn_hovering` times
// the OS redraw again with a mouse over the window, so the drawn frame also checks what the mouse
// is over.
//
// `surface_lost_hovering` times a suspended loss of a drawn window a mouse is over, which ends the
// mouse's hover. Each iteration builds its own runner, since the loss changes it, and drops it
// outside the timing, as `started` does. `close_hovering` times closing one of two drawn windows
// with a mouse over it, which the runner takes down in its settle loop after the mouse's exit.
//
// The bench checks once, before it's timed, that a settle runs the hook once and asks for no frame,
// and that each frame runs the hook once and renders only when it redraws.
//
// `size_to_content_templated` times a settle of a window sized to a templated control, whose
// reconcile applies the templates under the surface and measures it again before it finds the
// window's size unchanged. Nothing is queued for the pass, so the row is what the pass costs
// when it has no work. It checks before timing that the host was never asked to resize the window
// after it opened.
//
// `attached_subtree/32` links a subtree of 32 leaves under the window from an after-drain hook,
// so the settle raises 32 attaches. `removed_window_loaded` takes a drawn, loaded window out of
// the application, so the settle closes its host window and raises the detaches and the unload
// of the elements that left. Each builds its own runner for each iteration and checks before
// timing what it raised.
//
// Before timing, `idle` checks that the runner returns the pending timer's deadline.
// `idle_background` checks that two jobs take two turns. The first requests another turn
// immediately and the second leaves no deadline. `started` checks that the runner starts
// without exiting and that a new timer uses the host's clock.

#[path = "../tests/common/mod.rs"]
mod common;

use artic_core::dispatcher::{Dispatcher, Priority};
use artic_core::testing::ManualClock;
use artic_core::tree::{NodeId, TreeKind, UiTree};
use artic_element::events::{
    ATTACHED_TO_VISUAL_TREE, DETACHED_FROM_VISUAL_TREE, KEY_DOWN, POINTER_ENTERED, POINTER_EXITED,
    POINTER_MOVED, UNLOADED,
};
use artic_element::testing::TemplateHost;
use artic_element::{Desktop, Handled, SizeToContent};
use artic_platform::{
    AppHandler, HostEvent, Modifiers, PhysicalPoint, Pointer, PointerButtons, PointerId,
    PointerKind, PointerPhase, Runner, SurfaceLoss, Waker,
};
use artic_render::SurfaceId;
use common::{
    Context, Counter, application, count_after_drain, engine, info, key_a, leaf, one_window,
    one_window_with, pixels, target, windows_with,
};
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use std::cell::Cell;
use std::hint::black_box;
use std::rc::Rc;
use std::time::Duration;

const FIRST: SurfaceId = SurfaceId::new(1);
const SECOND: SurfaceId = SurfaceId::new(2);

/// A settle with one after-drain hook that does nothing.
fn after_drain(c: &mut Criterion) {
    let mut runner = one_window(Counter::default());
    let runs = count_after_drain(&mut runner);
    let mut cx = Context::default();
    runner.started(&mut cx, Waker::new(|| {}));
    let frames = cx.frames.len();
    let before = runs.get();
    runner.woken(&mut cx);
    assert_eq!(runs.get(), before + 1);
    assert_eq!(
        cx.frames.len(),
        frames,
        "a settle with nothing to do asks for no frame"
    );

    let mut group = c.benchmark_group("settle");
    group.bench_function("after_drain", |b| b.iter(|| runner.woken(&mut cx)));
    group.finish();
}

/// A one-window runner with an after-drain hook that counts its runs, started, sized and drawn
/// once, with its renderer and the count.
fn drawn() -> (Runner<Counter>, Context, Counter, Rc<Cell<u64>>) {
    drawn_with(|_, _| {})
}

/// Like [`drawn`], after `prepare` changed the tree that holds the window's surface, to subscribe
/// handlers, for example.
fn drawn_with(
    prepare: impl FnOnce(&mut UiTree, NodeId),
) -> (Runner<Counter>, Context, Counter, Rc<Cell<u64>>) {
    let renderer = Counter::default();
    let mut runner = one_window_with(renderer.clone(), prepare);
    let runs = count_after_drain(&mut runner);
    let mut cx = Context::default();
    let mut buffer = pixels();
    runner.started(&mut cx, Waker::new(|| {}));
    runner.surface_changed(&mut cx, FIRST, info(64, 64, 1.0));
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);
    cx.clear();
    (runner, cx, renderer, runs)
}

/// A mouse over the drawn window at a physical point inside its surface.
fn mouse(phase: PointerPhase) -> Pointer {
    Pointer {
        id: PointerId::MOUSE,
        kind: PointerKind::Mouse,
        phase,
        position: PhysicalPoint { x: 12.0, y: 24.0 },
        buttons: PointerButtons::default(),
        pressure: None,
        tilt: None,
        modifiers: Modifiers::default(),
    }
}

/// A mouse move that settles without requesting a frame, and reaches a handler on the surface.
fn event_pointer(c: &mut Criterion) {
    let moves = Rc::new(Cell::new(0));
    let counted = Rc::clone(&moves);
    let (mut runner, mut cx, _, runs) = drawn_with(|tree, surface| {
        POINTER_MOVED.subscribe(tree, surface, move |_, _| {
            counted.set(counted.get() + 1);
            Handled::No
        });
    });
    let event = || HostEvent::Pointer {
        surface: FIRST,
        pointer: mouse(PointerPhase::Move),
    };
    let before = runs.get();
    runner.event(&mut cx, event());
    assert_eq!(runs.get(), before + 1);
    assert_eq!(moves.get(), 1, "the move reaches the surface's handler");
    assert!(cx.frames.is_empty(), "a mouse move asks for no frame");

    let mut group = c.benchmark_group("settle");
    group.bench_function("event_pointer", |b| {
        b.iter(|| runner.event(&mut cx, black_box(event())))
    });
    group.finish();
}

/// A key down that reaches a handler on the surface and settles without requesting a frame.
fn event_key(c: &mut Criterion) {
    let keys = Rc::new(Cell::new(0));
    let counted = Rc::clone(&keys);
    let (mut runner, mut cx, _, runs) = drawn_with(|tree, surface| {
        KEY_DOWN.subscribe(tree, surface, move |_, _| {
            counted.set(counted.get() + 1);
            Handled::No
        });
    });
    let event = || HostEvent::Key {
        surface: FIRST,
        key: key_a(),
    };
    let before = runs.get();
    runner.event(&mut cx, event());
    assert_eq!(runs.get(), before + 1);
    assert_eq!(keys.get(), 1, "the key reaches the surface's handler");
    assert!(cx.frames.is_empty(), "a key asks for no frame");

    let mut group = c.benchmark_group("settle");
    group.bench_function("event_key", |b| {
        b.iter(|| runner.event(&mut cx, black_box(event())))
    });
    group.finish();
}

/// An OS redraw of a drawn window with a mouse over it, which presents the last scene again and
/// checks again what the mouse is over.
fn frame_drawn_hovering(c: &mut Criterion) {
    let enters = Rc::new(Cell::new(0));
    let counted = Rc::clone(&enters);
    let (mut runner, mut cx, renderer, runs) = drawn_with(|tree, surface| {
        POINTER_ENTERED.subscribe(tree, surface, move |_, _| {
            counted.set(counted.get() + 1);
            Handled::No
        });
    });
    let mut buffer = pixels();
    runner.event(
        &mut cx,
        HostEvent::Pointer {
            surface: FIRST,
            pointer: mouse(PointerPhase::Enter),
        },
    );
    assert_eq!(
        enters.get(),
        1,
        "the mouse entering the window reaches the surface's handler"
    );
    cx.clear();
    let (rendered, before) = (renderer.rendered.get(), runs.get());
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);
    assert_eq!(renderer.rendered.get(), rendered + 1);
    assert_eq!(runs.get(), before + 1);
    assert_eq!(
        enters.get(),
        1,
        "a frame with nothing moved enters nothing again"
    );

    let mut group = c.benchmark_group("settle");
    group.bench_function("frame_drawn_hovering", |b| {
        b.iter(|| runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO))
    });
    group.finish();
}

/// A window a mouse is over, drawn, with a count of the exits its surface got.
fn hovered_window() -> (Runner<Counter>, Context, Rc<Cell<usize>>) {
    let exits = Rc::new(Cell::new(0));
    let counted = Rc::clone(&exits);
    let (mut runner, mut cx, ..) = drawn_with(|tree, surface| {
        POINTER_EXITED.subscribe(tree, surface, move |_, _| {
            counted.set(counted.get() + 1);
            Handled::No
        });
    });
    runner.event(
        &mut cx,
        HostEvent::Pointer {
            surface: FIRST,
            pointer: mouse(PointerPhase::Enter),
        },
    );
    cx.clear();
    (runner, cx, exits)
}

/// A suspended loss of a window with a mouse over it, which exits the hovered element.
fn surface_lost_hovering(c: &mut Criterion) {
    let (mut runner, mut cx, exits) = hovered_window();
    runner.surface_lost(&mut cx, FIRST, SurfaceLoss::Suspended);
    assert_eq!(exits.get(), 1, "the loss exits the hovered element once");
    assert!(cx.frames.is_empty(), "the loss asks for no frame");
    drop(runner);

    let mut group = c.benchmark_group("settle");
    group.bench_function("surface_lost_hovering", |b| {
        b.iter_batched(
            || {
                let (runner, cx, _) = hovered_window();
                (runner, cx)
            },
            |(mut runner, mut cx)| {
                runner.surface_lost(&mut cx, FIRST, SurfaceLoss::Suspended);
                (runner, cx)
            },
            BatchSize::PerIteration,
        )
    });
    group.finish();
}

/// Two drawn windows with a mouse over the first window's leaf, and a count of that leaf's exits.
fn two_windows_hovered() -> (Runner<Counter>, Context, Rc<Cell<usize>>) {
    let exits = Rc::new(Cell::new(0));
    let counted = Rc::clone(&exits);
    let mut runner = windows_with(Counter::default(), 2, |tree, _, leaves| {
        POINTER_EXITED.subscribe(tree, leaves[0].id, move |_, _| {
            counted.set(counted.get() + 1);
            Handled::No
        });
    });
    let mut cx = Context::default();
    let mut buffer = pixels();
    runner.started(&mut cx, Waker::new(|| {}));
    for number in 1..=2 {
        let surface = SurfaceId::new(number);
        runner.surface_changed(&mut cx, surface, info(64, 64, 1.0));
        runner.frame(&mut cx, surface, target(&mut buffer), Duration::ZERO);
    }
    let over_the_leaf = Pointer {
        position: PhysicalPoint { x: 12.0, y: 10.0 },
        ..mouse(PointerPhase::Enter)
    };
    runner.event(
        &mut cx,
        HostEvent::Pointer {
            surface: FIRST,
            pointer: over_the_leaf,
        },
    );
    cx.clear();
    (runner, cx, exits)
}

/// A close request for the first of two drawn windows with a mouse over it: the runner takes the
/// window down and exits the leaf the mouse is over.
fn close_hovering(c: &mut Criterion) {
    let (mut runner, mut cx, exits) = two_windows_hovered();
    runner.event(&mut cx, HostEvent::CloseRequested { surface: FIRST });
    assert_eq!(
        exits.get(),
        1,
        "closing the window exits the hovered leaf once"
    );
    assert_eq!(cx.closed, [FIRST], "the window is closed");
    drop(runner);

    let mut group = c.benchmark_group("settle");
    group.bench_function("close_hovering", |b| {
        b.iter_batched(
            || {
                let (runner, cx, _) = two_windows_hovered();
                (runner, cx)
            },
            |(mut runner, mut cx)| {
                runner.event(&mut cx, HostEvent::CloseRequested { surface: FIRST });
                (runner, cx)
            },
            BatchSize::PerIteration,
        )
    });
    group.finish();
}

/// A drawn window that links a subtree when its flag is set.
struct Linking {
    runner: Runner<Counter>,
    cx: Context,
    link: Rc<Cell<bool>>,
    attached: Rc<Cell<usize>>,
}

/// A drawn window whose content gains a subtree of 32 leaves, each counting its attach, in the
/// settle after the flag is set.
fn linking_window() -> Linking {
    let attached = Rc::new(Cell::new(0));
    let place = Rc::new(Cell::new(None));
    let (counted, slot) = (Rc::clone(&attached), Rc::clone(&place));
    let (mut runner, cx, ..) = drawn_with(|tree, surface| {
        let holder = leaf(tree, 1.0).id;
        let mut subtree = vec![holder];
        for _ in 1..32 {
            let child = leaf(tree, 1.0).id;
            tree.add_child(TreeKind::Visual, holder, child);
            subtree.push(child);
        }
        for node in subtree {
            let counted = Rc::clone(&counted);
            ATTACHED_TO_VISUAL_TREE.subscribe(tree, node, move |_, _| {
                counted.set(counted.get() + 1);
                Handled::No
            });
        }
        slot.set(Some((surface, holder)));
    });
    let link = Rc::new(Cell::new(false));
    let wanted = Rc::clone(&link);
    runner.hooks().after_drain(move |tree| {
        if wanted.replace(false) {
            let (surface, holder) = place.get().expect("the window was prepared");
            let content = tree
                .children(TreeKind::Visual, surface)
                .next()
                .expect("the window's content");
            tree.add_child(TreeKind::Visual, content, holder);
        }
    });
    Linking {
        runner,
        cx,
        link,
        attached,
    }
}

/// A settle that raises 32 attaches for a subtree linked in an after-drain hook.
fn attached_subtree(c: &mut Criterion) {
    let Linking {
        mut runner,
        mut cx,
        link,
        attached,
    } = linking_window();
    link.set(true);
    runner.woken(&mut cx);
    assert_eq!(attached.get(), 32, "each node of the subtree is attached");
    drop(runner);

    let mut group = c.benchmark_group("settle");
    group.bench_function("attached_subtree/32", |b| {
        b.iter_batched(
            linking_window,
            |Linking {
                 mut runner,
                 mut cx,
                 link,
                 ..
             }| {
                link.set(true);
                runner.woken(&mut cx);
                (runner, cx)
            },
            BatchSize::PerIteration,
        )
    });
    group.finish();
}

/// What the second window's elements were told when it left the application.
#[derive(Default)]
struct Told {
    detached: Rc<Cell<usize>>,
    unloaded: Rc<Cell<usize>>,
}

/// Two drawn, loaded windows, with a flag that takes the second out of the application in the
/// next settle, and a count of what its surface and leaf are told.
struct Removable {
    runner: Runner<Counter>,
    cx: Context,
    remove: Rc<Cell<bool>>,
    told: Told,
}

fn removable_window() -> Removable {
    let told = Told::default();
    let (detached, unloaded) = (Rc::clone(&told.detached), Rc::clone(&told.unloaded));
    let mut runner = windows_with(Counter::default(), 2, |tree, surfaces, leaves| {
        for node in [surfaces[1], leaves[1].id] {
            let detached = Rc::clone(&detached);
            DETACHED_FROM_VISUAL_TREE.subscribe(tree, node, move |_, _| {
                detached.set(detached.get() + 1);
                Handled::No
            });
        }
        UNLOADED.subscribe(tree, surfaces[1], move |_, _| {
            unloaded.set(unloaded.get() + 1);
            Handled::No
        });
    });
    let mut cx = Context::default();
    let mut buffer = pixels();
    runner.started(&mut cx, Waker::new(|| {}));
    for number in 1..=2 {
        let surface = SurfaceId::new(number);
        runner.surface_changed(&mut cx, surface, info(64, 64, 1.0));
        runner.frame(&mut cx, surface, target(&mut buffer), Duration::ZERO);
    }
    let remove = Rc::new(Cell::new(false));
    let (application, wanted) = (runner.application(), Rc::clone(&remove));
    runner.hooks().after_drain(move |tree| {
        if wanted.replace(false) {
            let second = tree
                .children(TreeKind::Logical, application)
                .nth(1)
                .expect("the second window");
            tree.unlink_both(application, second)
                .expect("a window of the application");
        }
    });
    cx.clear();
    Removable {
        runner,
        cx,
        remove,
        told,
    }
}

/// A settle that closes a loaded window taken out of the application, and raises the detaches and
/// the unload of what left.
fn removed_window_loaded(c: &mut Criterion) {
    let Removable {
        mut runner,
        mut cx,
        remove,
        told,
    } = removable_window();
    remove.set(true);
    runner.woken(&mut cx);
    assert_eq!(cx.closed, [SECOND], "the window's host window is closed");
    assert_eq!(
        (told.detached.get(), told.unloaded.get()),
        (2, 1),
        "the window's elements are detached and its surface is unloaded"
    );
    drop(runner);

    let mut group = c.benchmark_group("settle");
    group.bench_function("removed_window_loaded", |b| {
        b.iter_batched(
            || {
                let Removable {
                    runner, cx, remove, ..
                } = removable_window();
                (runner, cx, remove)
            },
            |(mut runner, mut cx, remove)| {
                remove.set(true);
                runner.woken(&mut cx);
                (runner, cx)
            },
            BatchSize::PerIteration,
        )
    });
    group.finish();
}

/// An OS redraw of a drawn window, which presents the last scene again and settles.
fn frame_redraw(c: &mut Criterion) {
    let (mut runner, mut cx, renderer, runs) = drawn();
    let mut buffer = pixels();
    let (rendered, before) = (renderer.rendered.get(), runs.get());
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);
    assert_eq!(renderer.rendered.get(), rendered + 1);
    assert_eq!(runs.get(), before + 1);
    assert!(
        cx.frames.is_empty(),
        "a redraw with nothing changed asks for no frame"
    );

    let mut group = c.benchmark_group("settle");
    group.bench_function("frame_redraw", |b| {
        b.iter(|| runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO))
    });
    group.finish();
}

/// A frame for a suspended window, which draws nothing and settles.
fn frame_suspended(c: &mut Criterion) {
    let (mut runner, mut cx, renderer, runs) = drawn();
    let mut buffer = pixels();
    runner.surface_lost(&mut cx, FIRST, SurfaceLoss::Suspended);
    let (rendered, before) = (renderer.rendered.get(), runs.get());
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);
    assert_eq!(renderer.rendered.get(), rendered);
    assert_eq!(runs.get(), before + 1);
    assert!(
        cx.frames.is_empty(),
        "a frame for a suspended window asks for no frame"
    );

    let mut group = c.benchmark_group("settle");
    group.bench_function("frame_suspended", |b| {
        b.iter(|| runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO))
    });
    group.finish();
}

const DELAY: Duration = Duration::from_millis(10);

/// Idle reports the deadline without running the pending timer.
fn idle(c: &mut Criterion) {
    let (mut runner, mut cx, ..) = drawn();
    let _timer = Dispatcher::spawn(Dispatcher::timer(DELAY));
    assert_eq!(runner.idle(&mut cx), Some(DELAY));
    c.bench_function("settle/idle", |b| b.iter(|| runner.idle(&mut cx)));
}

/// Two jobs leave the second for the next turn.
fn two_jobs() {
    Dispatcher::post_local_with(Priority::Background, || {});
    Dispatcher::post_local_with(Priority::Background, || {});
}

/// Criterion drops the output of each iteration after stopping its timer.
struct DrainLast;

impl Drop for DrainLast {
    fn drop(&mut self) {
        Dispatcher::run_idle();
        assert!(
            !Dispatcher::has_background_work(),
            "the last idle call drains the second job"
        );
    }
}

/// Idle runs one job and asks for another turn before sleeping.
fn idle_background(c: &mut Criterion) {
    let (mut runner, mut cx, ..) = drawn();
    two_jobs();
    assert_eq!(runner.idle(&mut cx), Some(Duration::ZERO));
    assert_eq!(runner.idle(&mut cx), None);
    c.bench_function("settle/idle_background", |b| {
        b.iter_batched(
            two_jobs,
            |()| (runner.idle(&mut cx), DrainLast),
            BatchSize::PerIteration,
        )
    });
}

/// Start and drop each runner within a single iteration to release the wake hook.
fn started(c: &mut Criterion) {
    let clock = ManualClock::default();
    clock.advance(DELAY);
    let setup = || {
        let cx = Context {
            clock: clock.clock(),
            ..Context::default()
        };
        (one_window(Counter::default()), cx, Waker::new(|| {}))
    };
    let start = |(mut runner, mut cx, waker): (Runner<Counter>, Context, Waker)| {
        runner.started(&mut cx, waker);
        assert!(
            !cx.exited,
            "starting a runner with one window keeps the loop open"
        );
    };
    start(setup());
    let timer = Dispatcher::spawn(Dispatcher::timer(DELAY));
    Dispatcher::run_pending();
    assert_eq!(Dispatcher::next_deadline(), Some(DELAY * 2));
    drop(timer);
    c.bench_function("settle/started", |b| {
        b.iter_batched(setup, start, BatchSize::PerIteration)
    });
}

/// A settle of a window that sizes to a templated control.
fn size_to_content_templated(c: &mut Criterion) {
    let mut tree = UiTree::new();
    let host = tree.alloc_typed(TemplateHost::new(|tree| leaf(tree, 20.0).id));
    let (app, surfaces) = application(&mut tree, &[("main", host.id())]);
    Desktop::set_size_to_content(&mut tree, surfaces[0], SizeToContent::WidthAndHeight);
    let mut runner = Runner::new(tree, Counter::default(), Box::new(engine()), app);
    let mut cx = Context::default();
    let mut buffer = pixels();
    runner.started(&mut cx, Waker::new(|| {}));
    runner.surface_changed(&mut cx, FIRST, info(10, 20, 1.0));
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);
    assert!(
        cx.updated.is_empty(),
        "the window never resized after it opened"
    );

    c.bench_function("settle/size_to_content_templated", |b| {
        b.iter(|| runner.woken(&mut cx))
    });
}

criterion_group!(
    settle,
    after_drain,
    event_pointer,
    event_key,
    frame_redraw,
    frame_drawn_hovering,
    surface_lost_hovering,
    close_hovering,
    attached_subtree,
    removed_window_loaded,
    frame_suspended,
    idle,
    idle_background,
    started,
    size_to_content_templated
);
criterion_main!(settle);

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
// `event_pointer` sends a mouse move to a drawn window. It settles without asking for a frame.
//
// A frame settles too, whether it draws or returns early. `frame_redraw` times an OS redraw of the
// window, which presents the last scene again and settles; `frame_suspended` times a frame for the
// same window once it's suspended, which draws nothing and settles.
//
// The bench checks once, before it's timed, that a settle runs the hook once and asks for no frame,
// and that each frame runs the hook once and renders only when it redraws.
//
// Before timing, `idle` checks that the runner returns the pending timer's deadline.
// `idle_background` checks that two jobs take two turns. The first requests another turn
// immediately and the second leaves no deadline. `started` checks that the runner starts
// without exiting and that a new timer uses the host's clock.

#[path = "../tests/common/mod.rs"]
mod common;

use artic_core::dispatcher::{Dispatcher, Priority};
use artic_core::testing::ManualClock;
use artic_platform::{
    AppHandler, HostEvent, Modifiers, PhysicalPoint, Pointer, PointerButtons, PointerId,
    PointerKind, PointerPhase, Runner, SurfaceLoss, Waker,
};
use artic_render::SurfaceId;
use common::{Context, Counter, count_after_drain, info, one_window, pixels, target};
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use std::cell::Cell;
use std::hint::black_box;
use std::rc::Rc;
use std::time::Duration;

const FIRST: SurfaceId = SurfaceId::new(1);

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
    let renderer = Counter::default();
    let mut runner = one_window(renderer.clone());
    let runs = count_after_drain(&mut runner);
    let mut cx = Context::default();
    let mut buffer = pixels();
    runner.started(&mut cx, Waker::new(|| {}));
    runner.surface_changed(&mut cx, FIRST, info(64, 64, 1.0));
    runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);
    cx.clear();
    (runner, cx, renderer, runs)
}

/// A mouse move that settles without requesting a frame.
fn event_pointer(c: &mut Criterion) {
    let (mut runner, mut cx, _, runs) = drawn();
    let pointer = Pointer {
        id: PointerId::MOUSE,
        kind: PointerKind::Mouse,
        phase: PointerPhase::Move,
        position: PhysicalPoint { x: 12.0, y: 24.0 },
        buttons: PointerButtons::default(),
        pressure: None,
        tilt: None,
        modifiers: Modifiers::default(),
    };
    let event = || HostEvent::Pointer {
        surface: FIRST,
        pointer,
    };
    let before = runs.get();
    runner.event(&mut cx, event());
    assert_eq!(runs.get(), before + 1);
    assert!(cx.frames.is_empty(), "a mouse move asks for no frame");

    let mut group = c.benchmark_group("settle");
    group.bench_function("event_pointer", |b| {
        b.iter(|| runner.event(&mut cx, black_box(event())))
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
            clock: Some(clock.clock()),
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

criterion_group!(
    settle,
    after_drain,
    event_pointer,
    frame_redraw,
    frame_suspended,
    idle,
    idle_background,
    started
);
criterion_main!(settle);

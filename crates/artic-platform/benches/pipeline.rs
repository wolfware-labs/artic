// Draw a changed leaf through the pipeline directly and through a runner with a host clock.
//
// `runner_first_frame/32` times the first frame of a window of 32 leaves that each count their
// `Loaded`, which the runner raises between layout and composition, and checks before timing that
// each was loaded once. `runner_relayout` times a frame whose `SizeChanged` handler resizes a
// sibling, so the runner lays out a second time in the same frame, drains, checks the surface
// again and applies the templates; it checks the frame's counts before timing.

#[path = "../tests/common/mod.rs"]
mod common;

use artic_core::testing::scripted;
use artic_core::time::Clock;
use artic_core::tree::UiTree;
use artic_element::events::{LOADED, SIZE_CHANGED};
use artic_element::{ElementTypes, Handled};
use artic_platform::{
    AppHandler, Axes, FrameServices, FrameStats, Pipeline, Runner, StageTimes, Waker,
};
use artic_render::SurfaceId;
use common::{Context, Counter, application, column, engine, info, leaf, pixels, target};
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// A clock measured from the start of this benchmark.
fn clock() -> Clock {
    let start = Instant::now();
    Clock::new(move || start.elapsed())
}

/// Six reads for the initial draw followed by the changed frame's stage boundaries.
fn readings() -> Clock {
    scripted(&[0, 0, 0, 0, 0, 0, 0, 2, 10, 15, 20, 27])
}

/// The changed leaf must reach the renderer with all three scripted intervals.
fn check(stats: FrameStats) {
    assert_eq!(stats.recorded, 1);
    assert!(stats.rendered, "the frame did not reach the renderer");
    assert_eq!(
        stats.times,
        StageTimes {
            layout: Duration::from_millis(2),
            record: Duration::from_millis(5),
            render: Duration::from_millis(7),
        }
    );
}

// Change the leaf's color and time a prepared and presented frame.
fn drawn(c: &mut Criterion) {
    let mut tree = UiTree::new();
    let child = leaf(&mut tree, 20.0);
    let types = ElementTypes::from_link_time();
    let mut text = engine();
    let mut pipeline = Pipeline::new();
    let mut renderer = Counter::default();
    let mut buffer = pixels();
    let surface = info(64, 64, 1.0);
    let mut draw = |clock: &Clock| {
        child.color.set(child.color.get() ^ 0xff0000);
        let mut services = FrameServices::new(&types, &mut text, clock);
        let frame = pipeline.prepare(
            &mut tree,
            child.id,
            SurfaceId::new(1),
            &surface,
            &mut services,
            Axes::NONE,
        );
        pipeline
            .present(&mut renderer, frame, target(&mut buffer))
            .expect("the leaf renders")
    };
    let script = readings();
    draw(&script);
    check(draw(&script));

    let clock = clock();
    c.bench_function("pipeline/drawn", |b| b.iter(|| draw(&clock)));
}

/// Starts a window and draws once before installing any precheck hook.
fn runner_frame(clock: Clock, configure: impl FnOnce(&mut Runner<Counter>)) -> impl FnMut() {
    let mut tree = UiTree::new();
    let child = leaf(&mut tree, 20.0);
    let (app, _) = application(&mut tree, &[("main", child.id)]);
    let mut runner = Runner::new(tree, Counter::default(), Box::new(engine()), app);
    let mut cx = Context {
        clock,
        ..Context::default()
    };
    let first = SurfaceId::new(1);
    let mut buffer = pixels();
    runner.started(&mut cx, Waker::new(|| {}));
    runner.surface_changed(&mut cx, first, info(64, 64, 1.0));
    runner.frame(&mut cx, first, target(&mut buffer), Duration::ZERO);
    cx.clear();
    configure(&mut runner);
    move || {
        child.color.set(child.color.get() ^ 0xff0000);
        runner.frame(&mut cx, first, target(&mut buffer), Duration::ZERO);
    }
}

// Only the untimed runner records the stats after presentation.
fn runner_drawn(c: &mut Criterion) {
    let stats = Rc::new(Cell::new(None));
    let recorded = stats.clone();
    let mut verify = runner_frame(readings(), |runner| {
        runner
            .hooks()
            .after_present(move |_, _, frame| recorded.set(Some(*frame)));
    });
    verify();
    drop(verify);
    check(stats.get().expect("the runner presents the changed frame"));

    let mut draw = runner_frame(clock(), |_| {});
    c.bench_function("pipeline/runner_drawn", |b| b.iter(&mut draw));
}

/// A started window of 32 leaves that each count their `Loaded`, sized and not yet drawn.
fn first_frame_runner() -> (Runner<Counter>, Context, Rc<Cell<usize>>) {
    let loaded = Rc::new(Cell::new(0));
    let mut tree = UiTree::new();
    let leaves: Vec<_> = (0..32).map(|_| leaf(&mut tree, 20.0)).collect();
    let ids: Vec<_> = leaves.iter().map(|leaf| leaf.id).collect();
    let (content, _) = column(&mut tree, &ids);
    for id in ids {
        let counted = Rc::clone(&loaded);
        LOADED.subscribe(&mut tree, id, move |_, _| {
            counted.set(counted.get() + 1);
            Handled::No
        });
    }
    let (app, _) = application(&mut tree, &[("main", content)]);
    let mut runner = Runner::new(tree, Counter::default(), Box::new(engine()), app);
    let mut cx = Context::default();
    runner.started(&mut cx, Waker::new(|| {}));
    runner.surface_changed(&mut cx, SurfaceId::new(1), info(64, 640, 1.0));
    (runner, cx, loaded)
}

// The first frame of a window whose 32 leaves each get a `Loaded` between layout and composition.
fn runner_first_frame(c: &mut Criterion) {
    let first = SurfaceId::new(1);
    let mut buffer = pixels();
    let (mut runner, mut cx, loaded) = first_frame_runner();
    runner.frame(&mut cx, first, target(&mut buffer), Duration::ZERO);
    assert_eq!(loaded.get(), 32, "each leaf is loaded once");
    drop(runner);

    let mut group = c.benchmark_group("pipeline");
    group.bench_function("runner_first_frame/32", |b| {
        b.iter_batched(
            first_frame_runner,
            |(mut runner, mut cx, _)| {
                runner.frame(&mut cx, first, target(&mut buffer), Duration::ZERO);
                (runner, cx)
            },
            BatchSize::PerIteration,
        )
    });
    group.finish();
}

/// A started window of two leaves, drawn, where each resize of the first makes its `SizeChanged`
/// handler resize the second. Returns the frame to run, which resizes the first, and the count of
/// the handler's calls.
fn relayout_frame(configure: impl FnOnce(&mut Runner<Counter>)) -> (impl FnMut(), Rc<Cell<usize>>) {
    let calls = Rc::new(Cell::new(0));
    let mut tree = UiTree::new();
    let [first, second] = [(); 2].map(|()| leaf(&mut tree, 20.0));
    let (content, _) = column(&mut tree, &[first.id, second.id]);
    let (counted, height) = (Rc::clone(&calls), second.height);
    SIZE_CHANGED.subscribe(&mut tree, first.id, move |_, args| {
        counted.set(counted.get() + 1);
        height.set(args.size.height + 1.0);
        Handled::No
    });
    let (app, _) = application(&mut tree, &[("main", content)]);
    let mut runner = Runner::new(tree, Counter::default(), Box::new(engine()), app);
    let mut cx = Context::default();
    let surface = SurfaceId::new(1);
    let mut buffer = pixels();
    runner.started(&mut cx, Waker::new(|| {}));
    runner.surface_changed(&mut cx, surface, info(64, 64, 1.0));
    runner.frame(&mut cx, surface, target(&mut buffer), Duration::ZERO);
    cx.clear();
    configure(&mut runner);
    let mut tall = false;
    let frame = move || {
        tall = !tall;
        first.height.set(if tall { 30.0 } else { 20.0 });
        runner.frame(&mut cx, surface, target(&mut buffer), Duration::ZERO);
    };
    (frame, calls)
}

// A frame whose handler resizes a sibling: two layouts, with the guard and the templates between.
fn runner_relayout(c: &mut Criterion) {
    let stats = Rc::new(Cell::new(None));
    let recorded = Rc::clone(&stats);
    let (mut verify, calls) = relayout_frame(|runner| {
        runner
            .hooks()
            .after_present(move |_, _, frame| recorded.set(Some(*frame)));
    });
    verify();
    let frame = stats.get().expect("the runner presents the frame");
    assert_eq!(
        calls.get(),
        1,
        "the first leaf's resize reaches the handler"
    );
    assert_eq!(
        (frame.measured, frame.arranged),
        (6, 7),
        "the frame lays out for the first leaf and again for the second"
    );
    drop(verify);

    let (mut frame, _) = relayout_frame(|_| {});
    c.bench_function("pipeline/runner_relayout", |b| b.iter(&mut frame));
}

criterion_group!(
    pipeline,
    drawn,
    runner_drawn,
    runner_first_frame,
    runner_relayout
);
criterion_main!(pipeline);

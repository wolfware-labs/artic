// Draw a changed leaf through the pipeline directly and through a runner with a host clock.

#[path = "../tests/common/mod.rs"]
mod common;

use artic_core::testing::scripted;
use artic_core::time::Clock;
use artic_core::tree::UiTree;
use artic_element::ElementTypes;
use artic_platform::{
    AppHandler, Axes, FrameServices, FrameStats, Pipeline, Runner, StageTimes, Waker,
};
use artic_render::SurfaceId;
use common::{Context, Counter, application, engine, info, leaf, pixels, target};
use criterion::{Criterion, criterion_group, criterion_main};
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

criterion_group!(pipeline, drawn, runner_drawn);
criterion_main!(pipeline);

// Draw a changed leaf through both stages of the pipeline with a host clock.

#[path = "../tests/common/mod.rs"]
mod common;

use artic_core::testing::scripted;
use artic_core::time::Clock;
use artic_core::tree::UiTree;
use artic_element::ElementTypes;
use artic_platform::{Axes, FrameServices, Pipeline, StageTimes};
use artic_render::SurfaceId;
use common::{Counter, engine, info, leaf, pixels, target};
use criterion::{Criterion, criterion_group, criterion_main};
use std::time::{Duration, Instant};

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
        let mut services = FrameServices::new(&types, &mut text);
        services.clock = Some(clock);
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
    let check = || scripted(&[0, 2, 10, 15, 20, 27]);
    draw(&check());
    let stats = draw(&check());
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

    let start = Instant::now();
    let clock = Clock::new(move || start.elapsed());
    c.bench_function("pipeline/drawn", |b| b.iter(|| draw(&clock)));
}

criterion_group!(pipeline, drawn);
criterion_main!(pipeline);

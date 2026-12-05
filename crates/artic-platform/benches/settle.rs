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
// A frame settles too, whether it draws or returns early. `frame_redraw` times an OS redraw of the
// window, which presents the last scene again and settles; `frame_suspended` times a frame for the
// same window once it's suspended, which draws nothing and settles.
//
// The bench checks once, before it's timed, that a settle runs the hook once and asks for no frame,
// and that each frame runs the hook once and renders only when it redraws.

#[path = "../tests/common/mod.rs"]
mod common;

use artic_platform::{AppHandler, Runner, SurfaceLoss, Waker};
use artic_render::SurfaceId;
use common::{Context, Counter, info, one_window, pixels, target};
use criterion::{Criterion, criterion_group, criterion_main};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

const FIRST: SurfaceId = SurfaceId::new(1);

/// A settle with one after-drain hook that does nothing.
fn after_drain(c: &mut Criterion) {
  let mut runner = one_window(Counter::default());
  let runs = Rc::new(Cell::new(0_u64));
  let hook_runs = Rc::clone(&runs);
  runner.hooks().after_drain(move |_| hook_runs.set(hook_runs.get() + 1));
  let mut cx = Context::default();
  runner.started(&mut cx, Waker::new(|| {}));
  let frames = cx.frames.len();
  let before = runs.get();
  runner.woken(&mut cx);
  assert_eq!(runs.get(), before + 1);
  assert_eq!(cx.frames.len(), frames, "a settle with nothing to do asks for no frame");

  let mut group = c.benchmark_group("settle");
  group.bench_function("after_drain", |b| b.iter(|| runner.woken(&mut cx)));
  group.finish();
}

/// A one-window runner with an after-drain hook that counts its runs, started, sized and drawn
/// once, with its renderer and the count.
fn drawn() -> (Runner<Counter>, Context, Counter, Rc<Cell<u64>>) {
  let renderer = Counter::default();
  let mut runner = one_window(renderer.clone());
  let runs = Rc::new(Cell::new(0_u64));
  let hook_runs = Rc::clone(&runs);
  runner.hooks().after_drain(move |_| hook_runs.set(hook_runs.get() + 1));
  let mut cx = Context::default();
  let mut buffer = pixels();
  runner.started(&mut cx, Waker::new(|| {}));
  runner.surface_changed(&mut cx, FIRST, info(64, 64, 1.0));
  runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);
  cx.clear();
  (runner, cx, renderer, runs)
}

/// An OS redraw of a drawn window, which presents the last scene again and settles.
fn frame_redraw(c: &mut Criterion) {
  let (mut runner, mut cx, renderer, runs) = drawn();
  let mut buffer = pixels();
  let (rendered, before) = (renderer.rendered.get(), runs.get());
  runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO);
  assert_eq!(renderer.rendered.get(), rendered + 1);
  assert_eq!(runs.get(), before + 1);
  assert!(cx.frames.is_empty(), "a redraw with nothing changed asks for no frame");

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
  assert!(cx.frames.is_empty(), "a frame for a suspended window asks for no frame");

  let mut group = c.benchmark_group("settle");
  group.bench_function("frame_suspended", |b| {
    b.iter(|| runner.frame(&mut cx, FIRST, target(&mut buffer), Duration::ZERO))
  });
  group.finish();
}

criterion_group!(settle, after_drain, frame_redraw, frame_suspended);
criterion_main!(settle);

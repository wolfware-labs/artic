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
// The bench checks once, before it's timed, that a settle runs the hook once and asks for no frame.

#[path = "../tests/common/mod.rs"]
mod common;

use artic_core::tree::UiTree;
use artic_platform::{AppHandler, Runner, Waker};
use common::{Context, Counter, application, column, engine};
use criterion::{Criterion, criterion_group, criterion_main};
use std::cell::Cell;
use std::rc::Rc;

/// A settle with one after-drain hook that does nothing.
fn after_drain(c: &mut Criterion) {
  let mut tree = UiTree::new();
  let (root, _) = column(&mut tree, &[]);
  let (application, _) = application(&mut tree, &[("main", root)]);
  let mut runner = Runner::new(tree, Counter::default(), Box::new(engine()), application);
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

criterion_group!(settle, after_drain);
criterion_main!(settle);

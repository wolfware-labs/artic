// What view hot reload costs the UI thread, with the service started on a temporary views folder:
//
// - `start`: starting the service on an empty folder: the loader's registry, the watcher and its
//   thread, and the end of the service it replaces.
// - `start_scan`: the same on a folder of 100 views, which the service reads once to map each
//   view's code type to its file, so the difference to `start` is the scan.
// - `idle_settle`: the end of a host call in an app that runs hot reload with nothing due: the
//   runner's settle with the facade's after-drain hook, which finds no file to load.
// - `reload`: the UI thread's side of one reload: the posted task's `mark_due`, through the
//   `testing` feature, then a settle whose after-drain hook loads the card and hands it to an
//   `on_reload` that frees its nodes, as an app that doesn't keep it does.
// - `changed_views`: the watcher thread sorting one write event's three paths, a view, an editor's
//   backup and a Rust file, into the views that changed.
// - `debounce`: the watcher thread's bookkeeping for a burst of 100 changed files, each recorded,
//   then all taken once due, through the `testing` feature's `xaml::testing::Debounce`.
//
// A code type's `create` under hot reload, `create_watched` and `create_unwatched`, is in the fixture
// app's `hot_reload` bench, which has code types.
//
// The views are the compiler's card fixture, a border holding a text block. The loader is built
// once, by `testing::start`, as an app's is by `HotReload::start`, which watches nothing in the
// `bench` profile, where debug assertions are off. Compare against main as the core benches do:
//
//   cargo bench -p artic --bench xaml_hot_reload -- --save-baseline main
//   cargo bench -p artic --bench xaml_hot_reload -- --baseline main
//
// Each bench checks once, before it's timed, that the start leaves a watcher thread running, the idle
// settle that it hands `on_reload` nothing and the reload that it hands it the card, the debounce
// that no file is due before its interval and every one is after it, and the event that one view
// changed.

use artic::element::Application;
use artic::render::TargetKind;
use artic::xaml::namespaces;
use artic::xaml::testing::{self, Debounce, changed_views, mark_due};
use artic_platform::{AppHandler, Host, Waker};
use common::{Blank, Idle, reaches};
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use notify::event::{DataChange, Event, EventKind, ModifyKind};
use std::cell::Cell;
use std::convert::Infallible;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

#[path = "../tests/common/mod.rs"]
mod common;

const BORDER: &str = include_str!("../../artic-xaml-lang/tests/fixtures/border.xaml");

/// The number of views in the scanned folder.
const VIEWS: usize = 100;

/// Starts the service on `views` as an app does, with an `on_reload` that is never called.
fn start(views: &Path) {
  testing::start(namespaces(), Some(views), |_, _| panic!("nothing is saved"));
}

/// Starting the service on an empty folder, and on one that holds `VIEWS` views.
fn starting(c: &mut Criterion) {
  let empty = tempfile::tempdir().expect("a temporary folder");
  let full = tempfile::tempdir().expect("a temporary folder");
  for index in 0..VIEWS {
    std::fs::write(full.path().join(format!("view{index}.xaml")), BORDER).expect("a view file");
  }
  assert_eq!(std::fs::read_dir(full.path()).expect("the folder").count(), VIEWS);
  for views in [empty.path(), full.path()] {
    start(views);
    assert!(reaches(1, testing::watchers), "{} running", testing::watchers());
  }

  let mut group = c.benchmark_group("xaml_hot_reload");
  for (name, views) in [("start", empty.path()), ("start_scan", full.path())] {
    group.bench_function(name, |b| b.iter(|| start(black_box(views))));
  }
  group.finish();
}

/// A host with no windows whose loop times, as `name`, `step` and then the app's `woken`, after one
/// round that checks `on_reload` heard of `reloads` views.
struct Timing<'a> {
  criterion: &'a mut Criterion,
  name: &'static str,
  step: Box<dyn FnMut()>,
  heard: Rc<Cell<u32>>,
  reloads: u32,
}

impl Host for Timing<'_> {
  type Error = Infallible;

  fn targets(&self) -> TargetKind {
    TargetKind::Pixels
  }

  fn run(self, mut app: impl AppHandler + 'static) -> Result<(), Infallible> {
    let Timing {
      criterion,
      name,
      mut step,
      heard,
      reloads,
    } = self;
    app.started(&mut Idle, Waker::new(|| {}));
    step();
    app.woken(&mut Idle);
    assert_eq!(heard.get(), reloads, "{name}: the views on_reload heard of");
    let mut group = criterion.benchmark_group("xaml_hot_reload");
    group.bench_function(name, |b| {
      b.iter(|| {
        step();
        app.woken(&mut Idle);
      });
    });
    group.finish();
    Ok(())
  }
}

/// Runs an app that runs hot reload on `views`, freeing each reloaded view, and times `step` and a
/// settle as `name`, checking first that one round reloads `reloads` views.
fn time_settles(c: &mut Criterion, views: &Path, name: &'static str, step: Box<dyn FnMut()>, reloads: u32) {
  let heard = Rc::new(Cell::new(0_u32));
  let counted = Rc::clone(&heard);
  let views = views.to_path_buf();
  let app = artic::App::new(move |tree| {
    testing::start(namespaces(), Some(&views), move |tree, reload| {
      counted.set(counted.get() + 1);
      if let Ok(view) = reload.result {
        tree.free(view.root);
      }
    });
    Application::new().build(tree)
  });
  let host = Timing {
    criterion: c,
    name,
    step,
    heard,
    reloads,
  };
  artic::run(host, Blank, app).expect("the run ends");
}

/// The settle of an app that runs hot reload with no file due.
fn idle_settle(c: &mut Criterion) {
  let root = tempfile::tempdir().expect("a temporary folder");
  time_settles(c, root.path(), "idle_settle", Box::new(|| {}), 0);
}

/// A reload of the card on the UI thread: marked due, then loaded by the settle's hook.
fn reload(c: &mut Criterion) {
  let root = tempfile::tempdir().expect("a temporary folder");
  let card = root.path().join("card.xaml");
  std::fs::write(&card, BORDER).expect("a view file");
  let card = std::fs::canonicalize(card).expect("the view file");
  time_settles(c, root.path(), "reload", Box::new(move || mark_due(card.clone())), 1);
}

/// One write event's paths sorted into the views that changed.
fn changed(c: &mut Criterion) {
  let event = ["views/card.xaml", "views/card.xaml~", "src/main.rs"].iter().fold(
    Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Content))),
    |event, path| event.add_path(PathBuf::from(path)),
  );
  assert_eq!(
    changed_views(event.clone()).collect::<Vec<_>>(),
    [PathBuf::from("views/card.xaml")]
  );

  let mut group = c.benchmark_group("xaml_hot_reload");
  group.bench_function("changed_views", |b| {
    b.iter_batched(
      || event.clone(),
      |event| black_box(changed_views(event).count()),
      BatchSize::SmallInput,
    );
  });
  group.finish();
}

/// The files of one burst.
const FILES: usize = 100;

/// Records each of `files` as changed at `now`, then takes the ones due a second later.
fn debounce_burst(files: Vec<PathBuf>, now: Instant) -> Vec<PathBuf> {
  let mut debounce = Debounce::default();
  for file in files {
    debounce.push(file, now);
  }
  debounce.take_due(now + Duration::from_secs(1))
}

/// A burst of changed files recorded and taken once due.
fn debounce(c: &mut Criterion) {
  let files: Vec<PathBuf> = (0..FILES)
    .map(|index| PathBuf::from(format!("views/view{index}.xaml")))
    .collect();
  let now = Instant::now();
  let mut early = Debounce::default();
  for file in &files {
    early.push(file.clone(), now);
  }
  assert_eq!(early.take_due(now), Vec::<PathBuf>::new());
  assert_eq!(debounce_burst(files.clone(), now).len(), FILES);

  let mut group = c.benchmark_group("xaml_hot_reload");
  group.bench_function("debounce", |b| {
    b.iter_batched(
      || files.clone(),
      |files| black_box(debounce_burst(files, black_box(now))),
      BatchSize::SmallInput,
    );
  });
  group.finish();
}

criterion_group!(benches, starting, idle_settle, reload, debounce, changed);
criterion_main!(benches);

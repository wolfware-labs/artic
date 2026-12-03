// What view hot reload costs the UI thread, with the service started on a temporary views folder:
//
// - `create_watched`: a code type's `create` for a view under the folder, which builds it from its
//   file: the path made canonical, the file read, loaded through the `Loader` and its root checked
//   against the code type. A reload loads a saved file through the same steps, so this times it
//   too, less the hook's handing of it to `on_reload`.
// - `create_unwatched`: `create` for a view outside the folder, which builds it compiled after the
//   same path check, so what hot reload adds to a compiled view.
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
// The views are the compiler's card fixture, a border holding a text block, and a compiled stand-in
// that builds an empty border. The loader is built once, by `testing::start`, as an app's is by
// `HotReload::start`, which watches nothing in the `bench` profile, where debug assertions are off.
// Compare against main as the core benches do:
//
//   cargo bench -p artic --bench xaml_hot_reload -- --save-baseline main
//   cargo bench -p artic --bench xaml_hot_reload -- --baseline main
//
// Each bench checks once, before it's timed, that its view builds the way it says, the idle settle
// that it hands `on_reload` nothing and the reload that it hands it the card, the debounce that no
// file is due before its interval and every one is after it, and the event that one view changed.

use artic::controls::Border;
use artic::core::tree::{Handle, UiTree};
use artic::element::Application;
use artic::layout::geometry::Thickness;
use artic::render::TargetKind;
use artic::xaml::namespaces;
use artic::xaml::testing::{self, Debounce, changed_views, mark_due};
use artic_platform::{AppHandler, Host, Waker};
use common::{Blank, Idle, padding};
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

/// The card's compiled stand-in: an empty border.
fn compiled_card(tree: &mut UiTree) -> Handle<Border> {
  tree.alloc_typed(Border::default())
}

/// Builds the view of `file` as a code type's generated `create` does.
fn create_card(tree: &mut UiTree, file: &str) -> Handle<Border> {
  artic::__private::create_view(tree, file, compiled_card)
}

/// A view under the watched folder and one outside it, built through `create`.
fn create(c: &mut Criterion) {
  let root = tempfile::tempdir().expect("a temporary folder");
  let views = root.path().join("views");
  std::fs::create_dir(&views).expect("the views folder");
  let watched = views.join("card.xaml");
  let unwatched = root.path().join("card.xaml");
  for file in [&watched, &unwatched] {
    std::fs::write(file, BORDER).expect("a view file");
  }
  let [watched, unwatched] = [&watched, &unwatched].map(|file| file.to_str().expect("a UTF-8 path").to_owned());
  testing::start(namespaces(), Some(&views), |_, _| panic!("the card loads"));

  let mut tree = UiTree::new();
  let card = create_card(&mut tree, &watched);
  assert_eq!(padding(&tree, card), Thickness::new(12.0, 8.0, 12.0, 8.0));
  assert_eq!(tree.len(), 2);
  let mut tree = UiTree::new();
  let card = create_card(&mut tree, &unwatched);
  assert_eq!(padding(&tree, card), Thickness::default());
  assert_eq!(tree.len(), 1);

  let mut group = c.benchmark_group("xaml_hot_reload");
  for (name, file) in [("create_watched", &watched), ("create_unwatched", &unwatched)] {
    group.bench_function(name, |b| {
      b.iter_batched(
        UiTree::new,
        |mut tree| {
          black_box(create_card(&mut tree, black_box(file)));
          tree
        },
        BatchSize::SmallInput,
      );
    });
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

criterion_group!(benches, create, idle_settle, reload, debounce, changed);
criterion_main!(benches);

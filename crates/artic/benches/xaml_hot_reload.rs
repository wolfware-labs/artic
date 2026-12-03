// What view hot reload costs the UI thread, through `artic::xaml::HotReload` started on a temporary
// views folder:
//
// - `create_watched`: a code type's `create` for a view under the folder, which builds it from its
//   file: the path made canonical, the file read, loaded through the `Loader` and its root checked
//   against the code type. A reload loads a saved file through the same steps, so this times it
//   too, less the hook's handing of it to `on_reload`.
// - `create_unwatched`: `create` for a view outside the folder, which builds it compiled after the
//   same path check, so what hot reload adds to a compiled view.
// - `idle_settle`: the end of a host call in an app that runs hot reload with nothing due: the
//   runner's settle with the facade's after-drain hook, which finds no file to load.
// - `debounce`: the watcher thread's bookkeeping for a burst of 100 changed files, each recorded,
//   then all taken once due, through the `testing` feature's `xaml::testing::Debounce`.
//
// The views are the compiler's card fixture, a border holding a text block, and a compiled stand-in
// that builds an empty border. The loader is built once, by `HotReload::start`, as an app's is.
// Compare against main as the core benches do:
//
//   cargo bench -p artic --bench xaml_hot_reload -- --save-baseline main
//   cargo bench -p artic --bench xaml_hot_reload -- --baseline main
//
// Each bench checks once, before it's timed, that its view builds the way it says, the settle
// that it hands `on_reload` nothing, and the debounce that no file is due before its interval and
// every one is after it.

use artic::controls::Border;
use artic::core::tree::{Handle, UiTree};
use artic::element::Application;
use artic::layout::geometry::Thickness;
use artic::render::{RenderError, Renderer, Scene, SurfaceId, SurfaceView, TargetKind};
use artic::xaml::testing::Debounce;
use artic::xaml::{HotReload, namespaces};
use artic_platform::{AppHandler, Host, HostContext, Waker};
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use std::cell::Cell;
use std::convert::Infallible;
use std::hint::black_box;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

const BORDER: &str = include_str!("../../artic-xaml-lang/tests/fixtures/border.xaml");

/// The card's compiled stand-in: an empty border.
fn compiled_card(tree: &mut UiTree) -> Handle<Border> {
  tree.alloc_typed(Border::default())
}

/// Builds the view of `file` as a code type's generated `create` does.
fn create_card(tree: &mut UiTree, file: &str) -> Handle<Border> {
  artic::__private::create_view(tree, file, compiled_card)
}

/// The padding of the border at `handle`.
fn padding(tree: &UiTree, handle: Handle<Border>) -> Thickness {
  tree.get_as::<Border>(handle.id()).expect("a border").padding.get()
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
  HotReload::start(namespaces(), Some(&views), |_, _| panic!("the card loads"));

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

/// A host with no windows whose loop times the app's `woken` calls with `criterion`, after one
/// that checks `on_reload` heard of nothing.
struct Timing<'a> {
  criterion: &'a mut Criterion,
  reloads: Rc<Cell<u32>>,
}

/// The timing host's context, which nothing is asked of.
struct Context;

impl HostContext for Context {
  fn request_frame(&mut self, _surface: SurfaceId) {}

  fn exit(&mut self) {}
}

impl Host for Timing<'_> {
  type Error = Infallible;

  fn targets(&self) -> TargetKind {
    TargetKind::Pixels
  }

  fn run(self, mut app: impl AppHandler + 'static) -> Result<(), Infallible> {
    app.started(&mut Context, Waker::new(|| {}));
    app.woken(&mut Context);
    assert_eq!(self.reloads.get(), 0, "an idle settle hands on_reload nothing");
    let mut group = self.criterion.benchmark_group("xaml_hot_reload");
    group.bench_function("idle_settle", |b| b.iter(|| app.woken(&mut Context)));
    group.finish();
    Ok(())
  }
}

/// A renderer that draws nothing.
#[derive(Debug)]
struct Nothing;

impl Renderer for Nothing {
  fn accepts(&self, kind: TargetKind) -> bool {
    kind == TargetKind::Pixels
  }

  fn render(&mut self, _scene: &Scene, _surface: SurfaceView<'_>) -> Result<(), RenderError> {
    Ok(())
  }

  fn surface_lost(&mut self, _surface: SurfaceId) {}
}

/// The settle of an app that runs hot reload with no file due.
fn idle_settle(c: &mut Criterion) {
  let root = tempfile::tempdir().expect("a temporary folder");
  let views = root.path().to_path_buf();
  let reloads = Rc::new(Cell::new(0_u32));
  let counted = Rc::clone(&reloads);
  let app = artic::App::new(move |tree| {
    HotReload::start(namespaces(), Some(&views), move |_, _| counted.set(counted.get() + 1));
    Application::new().build(tree)
  });
  let host = Timing { criterion: c, reloads };
  artic::run(host, Nothing, app).expect("the run ends");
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

criterion_group!(benches, create, idle_settle, debounce);
criterion_main!(benches);

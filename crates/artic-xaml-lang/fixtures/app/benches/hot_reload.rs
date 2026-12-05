// What view hot reload costs, with the service started on a temporary views folder that holds a copy
// of the login view:
//
// - `start`: starting the service on an empty folder: the loader's registry, the watcher and its
//   thread, and the end of the service it replaces.
// - `start_scan`: the same on a folder of 100 views, the login view among them, which the service
//   reads once to map each view's code type to its file, so the difference to `start` is the scan.
// - `create_watched`: `LoginView::create`, whose file the service mapped at start: the file read,
//   loaded through the `Loader`, and its root taken as the code type. A reload loads a saved file
//   through the same steps, so this times it too, less the hook's handing of it to `on_reload`.
// - `create_unwatched`: `FixtureApp::create`, which no file in the folder names: the service's
//   lookup finds nothing and the view builds through its compiled `build`, so what hot reload adds
//   to a compiled view.
//
// The service is started by `testing::start`, as an app's is by `HotReload::start`, which watches
// nothing in the `bench` profile, where debug assertions are off. Compare against main as the
// core benches do:
//
//   cargo bench -p artic-xaml-compiler-fixture-app --bench hot_reload -- --save-baseline main
//   cargo bench -p artic-xaml-compiler-fixture-app --bench hot_reload -- --baseline main
//
// The bench checks once, before it's timed, that the login view is built from its file after the
// scanning start and compiled after the empty one, and that the watched view is built from its file,
// which says something else than the compiled one does, and the unwatched one is built compiled.

use artic::controls::TextBlock;
use artic::core::tree::{Handle, UiTree};
use artic::xaml::{namespaces, testing};
use artic_xaml_compiler_fixture_app::views::app::FixtureApp;
use artic_xaml_compiler_fixture_app::views::login::LoginView;
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use std::path::Path;

const LOGIN: &str = include_str!("../src/views/login.xaml");
const CARD: &str = include_str!("../src/views/card.xaml");

/// What the login view's status line says as the app compiled it.
const COMPILED: &str = "Signed out";

/// What the login view's status line says in the file, and not in the compiled view.
const FROM_FILE: &str = "From file";

/// The number of views in the scanned folder.
const VIEWS: usize = 100;

/// The text of the status line of the login view `login` built in `tree`.
fn status(tree: &UiTree, login: Handle<LoginView>) -> String {
  let status: Handle<TextBlock> = login.get(tree).status();
  status.get(tree).text.get()
}

/// Starts the service on `views` as an app does, with an `on_reload` that is never called.
fn start(views: &Path) {
  testing::start(namespaces(), Some(views), |_, _| panic!("nothing is saved"));
}

/// What the status line of a login view made now says.
fn login_status() -> String {
  let mut tree = UiTree::new();
  let login = LoginView::create(&mut tree);
  status(&tree, login)
}

/// Starting the service on an empty folder, and on one that holds `VIEWS` views, the login view and
/// cards that name no code type.
fn starting(c: &mut Criterion) {
  let empty = tempfile::tempdir().expect("a temporary folder");
  let full = tempfile::tempdir().expect("a temporary folder");
  std::fs::write(full.path().join("login.xaml"), LOGIN.replace(COMPILED, FROM_FILE)).expect("a view file");
  for index in 1..VIEWS {
    std::fs::write(full.path().join(format!("view{index}.xaml")), CARD).expect("a view file");
  }
  assert_eq!(std::fs::read_dir(full.path()).expect("the folder").count(), VIEWS);
  start(full.path());
  assert_eq!(login_status(), FROM_FILE);
  start(empty.path());
  assert_eq!(login_status(), COMPILED);

  let mut group = c.benchmark_group("hot_reload");
  for (name, views) in [("start", empty.path()), ("start_scan", full.path())] {
    group.bench_function(name, |b| b.iter(|| start(black_box(views))));
  }
  group.finish();
}

/// `LoginView::create` for a view whose file the service maps, and `FixtureApp::create` for one it
/// doesn't, into fresh trees.
fn create(c: &mut Criterion) {
  let root = tempfile::tempdir().expect("a temporary folder");
  std::fs::write(root.path().join("login.xaml"), LOGIN.replace(COMPILED, FROM_FILE)).expect("a view file");
  testing::start(namespaces(), Some(root.path()), |_, _| panic!("the login view loads"));

  let mut tree = UiTree::new();
  let login = LoginView::create(&mut tree);
  assert_eq!(status(&tree, login), FROM_FILE);
  assert_eq!(tree.len(), 5);
  let mut tree = UiTree::new();
  let app = FixtureApp::create(&mut tree);
  assert_eq!(tree.len(), 3);
  assert!(tree.get_as::<FixtureApp>(app.id()).is_some());

  let mut group = c.benchmark_group("hot_reload");
  group.bench_function("create_watched", |b| {
    b.iter_batched(
      UiTree::new,
      |mut tree| {
        black_box(LoginView::create(&mut tree));
        tree
      },
      BatchSize::SmallInput,
    );
  });
  group.bench_function("create_unwatched", |b| {
    b.iter_batched(
      UiTree::new,
      |mut tree| {
        black_box(FixtureApp::create(&mut tree));
        tree
      },
      BatchSize::SmallInput,
    );
  });
  group.finish();
}

criterion_group!(benches, starting, create);
criterion_main!(benches);

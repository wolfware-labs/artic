// What view hot reload costs a code type's generated `create`, with the service started on a
// temporary views folder that holds a copy of the login view:
//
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
//   cargo bench -p artic-xaml-compiler-fixture-app --features hot-reload --bench hot_reload -- --save-baseline main
//   cargo bench -p artic-xaml-compiler-fixture-app --features hot-reload --bench hot_reload -- --baseline main
//
// The bench checks once, before it's timed, that the watched view is built from its file, which
// says something else than the compiled one does, and the unwatched one is built compiled.

use artic::controls::TextBlock;
use artic::core::tree::{Handle, UiTree};
use artic::xaml::{namespaces, testing};
use artic_xaml_compiler_fixture_app::views::app::FixtureApp;
use artic_xaml_compiler_fixture_app::views::login::LoginView;
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use std::hint::black_box;

const LOGIN: &str = include_str!("../src/views/login.xaml");

/// What the login view's status line says in the file, and not in the compiled view.
const FROM_FILE: &str = "From file";

/// The text of the status line of the login view `login` built in `tree`.
fn status(tree: &UiTree, login: Handle<LoginView>) -> String {
  let status: Handle<TextBlock> = login.get(tree).status();
  status.get(tree).text.get()
}

/// `LoginView::create` for a view whose file the service maps, and `FixtureApp::create` for one it
/// doesn't, into fresh trees.
fn create(c: &mut Criterion) {
  let root = tempfile::tempdir().expect("a temporary folder");
  std::fs::write(root.path().join("login.xaml"), LOGIN.replace("Signed out", FROM_FILE)).expect("a view file");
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

criterion_group!(benches, create);
criterion_main!(benches);

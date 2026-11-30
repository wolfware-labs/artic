// What an app pays to load a view with a code type at run time through `artic::xaml::Loader`:
// `views/login.xaml` read and checked, its elements built, then its code type, `LoginView`, built in
// the root's place by the descriptor the registry holds for it: the compiled `View::from_nodes`
// finds each named node through `UiTree::handle`, the derive's thunk creates the code type, and the
// root's margin and child are set on it.
//
// The loader and its registry are built once, outside the timed loop, as an app keeps them, and
// each run loads into a tree of its own. Compare against main as the core benches do:
//
//   cargo bench -p artic-xaml-compiler-fixture-app --bench load -- --save-baseline main
//   cargo bench -p artic-xaml-compiler-fixture-app --bench load -- --baseline main
//
// The bench checks once, before it's timed, that the view loads with its code type at the root.

use artic::core::tree::UiTree;
use artic::view::SourceMap;
use artic::xaml::{Loader, namespaces};
use artic_xaml_compiler_fixture_app::views::login::LoginView;
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use std::hint::black_box;

const LOGIN: &str = include_str!("../src/views/login.xaml");

/// The login view loaded into fresh trees.
fn load(c: &mut Criterion) {
  let loader = Loader::new(namespaces()).expect("no duplicate types");
  let mut sources = SourceMap::new();
  let login = sources.add("login.xaml", LOGIN);

  let mut tree = UiTree::new();
  let loaded = loader.load(&mut tree, &sources, login).expect("the login view loads");
  assert!(tree.get_as::<LoginView>(loaded.root).is_some());
  assert_eq!(loaded.names.iter().count(), 3);
  assert_eq!(tree.len(), 5);

  let mut group = c.benchmark_group("load");
  group.bench_function("code_type", |b| {
    b.iter_batched(
      UiTree::new,
      |mut tree| {
        black_box(loader.load(&mut tree, &sources, black_box(login))).expect("the login view loads");
        tree
      },
      BatchSize::SmallInput,
    );
  });
  group.finish();
}

criterion_group!(benches, load);
criterion_main!(benches);

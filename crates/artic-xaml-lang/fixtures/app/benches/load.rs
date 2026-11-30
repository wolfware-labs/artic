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
// `code_type_refused` loads the same view with one name removed and a margin `Thickness` refuses,
// as a file edited after it was compiled: `from_nodes` reports the missing field, and the root's
// values are checked on a `UserControl` the loader frees.
//
// The bench checks once, before it's timed, that the view loads with its code type at the root,
// and that the edited view reports both problems and leaves the tree empty.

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
  let refused = sources.add(
    "refused.xaml",
    LOGIN
      .replacen(r#"Margin="16""#, r#"Margin="wide""#, 1)
      .replacen(r#"x:Name="status" "#, "", 1),
  );
  let mut tree = UiTree::new();
  let diagnostics = loader.load(&mut tree, &sources, refused).expect_err("the edited view fails");
  let reported: Vec<(&str, Option<&str>)> = diagnostics
    .iter()
    .map(|diagnostic| (diagnostic.message.as_str(), diagnostic.label.as_deref()))
    .collect();
  assert!(
    matches!(reported.as_slice(), [(missing, None), (_, Some("for `Margin`"))] if missing.contains("`status`")),
    "{reported:?}"
  );
  assert!(tree.is_empty());
  group.bench_function("code_type_refused", |b| {
    b.iter_batched(
      UiTree::new,
      |mut tree| {
        black_box(loader.load(&mut tree, &sources, black_box(refused))).expect_err("the edited view fails");
        tree
      },
      BatchSize::SmallInput,
    );
  });
  group.finish();
}

criterion_group!(benches, load);
criterion_main!(benches);

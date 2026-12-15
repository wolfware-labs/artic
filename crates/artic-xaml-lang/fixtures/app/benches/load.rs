// What an app pays to load a view with a code type at run time through `artic::xaml::Loader`:
// `views/login.xaml` read and checked, its elements built, then its code type, `LoginView`, built
// in the root's place by the descriptor the registry holds for it: the compiled `View::from_nodes`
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
// `not_a_code_type` loads the view with `x:Class` naming `TextBlock`, a registered element type:
// the loader reports that the view names a different code type from the requested `LoginView`.
//
// `create/compiled` builds the same view through its code type's generated `create`, which calls
// the `create_view` of `artic::__private` and builds through the compiled `build`, as an app does
// with no views folder watched. The package's default `hot-reload` feature builds the facade with
// `xaml-hot-reload`, so `create_view` first finds that no hot reload service runs on the thread;
// with `--no-default-features` it passes straight to `build`. The `hot_reload` bench times `create`
// with the service running.
//
// The values view exercises typed literals and local nulls through both the loader and the
// compiled builder. Each path checks the root's local null before timing.
//
// The bench checks once, before it's timed, that the view loads with its code type at the root,
// that the edited view reports both problems, that the view naming `TextBlock` reports it alone,
// that each failed load leaves the tree empty, and that `create` builds the code type with as many
// nodes as the load.

use artic::UiType as _;
use artic::controls::{Border, TextBlock};
use artic::core::property::Precedence;
use artic::core::tree::UiTree;
use artic::view::SourceMap;
use artic::xaml::{Loader, namespaces};
use artic_xaml_compiler_fixture_app::views::{login::LoginView, values};
use criterion::{BatchSize, Bencher, Criterion, criterion_group, criterion_main};
use std::hint::black_box;

const LOGIN: &str = include_str!("../src/views/login.xaml");
const VALUES: &str = include_str!("../src/views/values.xaml");

/// Checks that the view explicitly set its width, even though the default is also absent.
fn check_values(border: &Border) {
    assert_eq!(border.layout.width.effective_source(), Precedence::Local);
    assert_eq!(border.layout.width.get(), None);
}

/// The login and values views loaded into fresh trees.
fn load(c: &mut Criterion) {
    let loader = Loader::new(namespaces()).expect("no duplicate types");
    let mut sources = SourceMap::new();
    let login = sources.add("login.xaml", LOGIN);

    let mut tree = UiTree::new();
    let loaded = loader
        .load_as::<LoginView>(&mut tree, &sources, login)
        .expect("the login view loads");
    assert!(tree.get_as::<LoginView>(loaded.root).is_some());
    assert_eq!(loaded.names.iter().count(), 3);
    assert_eq!(tree.len(), 5);

    let values = sources.add("values.xaml", VALUES);
    let mut tree = UiTree::new();
    let loaded = loader
        .load(&mut tree, &sources, values)
        .expect("the values view loads");
    check_values(tree.get_as::<Border>(loaded.root).expect("a border"));

    let mut group = c.benchmark_group("load");
    let errors = loader
        .load(&mut UiTree::new(), &sources, login)
        .expect_err("a code type requires a typed load");
    assert_eq!(errors.len(), 1);
    assert_eq!(
        errors.iter().next().unwrap().message,
        format!(
            "this view names the code type `{}`, which this load doesn't build",
            LoginView::TYPE_INFO.rust_path
        )
    );
    group.bench_function("code_type_not_expected", |b| {
        b.iter_batched(
            UiTree::new,
            |mut tree| black_box(loader.load(&mut tree, &sources, black_box(login))).unwrap_err(),
            BatchSize::SmallInput,
        );
    });
    group.bench_function("code_type", |b| {
        bench_build(b, |tree| {
            loader
                .load_as::<LoginView>(tree, &sources, black_box(login))
                .expect("the login view loads")
        });
    });
    group.bench_function("values", |b| {
        bench_build(b, |tree| {
            loader
                .load(tree, &sources, black_box(values))
                .expect("the values view loads")
        });
    });
    let refused = sources.add(
        "refused.xaml",
        LOGIN
            .replacen(r#"Margin="16""#, r#"Margin="wide""#, 1)
            .replacen(r#"x:Name="status" "#, "", 1),
    );
    let mut tree = UiTree::new();
    let diagnostics = loader
        .load_as::<LoginView>(&mut tree, &sources, refused)
        .expect_err("the edited view fails");
    let reported: Vec<(&str, Option<&str>)> = diagnostics
        .iter()
        .map(|diagnostic| (diagnostic.message.as_str(), diagnostic.label.as_deref()))
        .collect();
    assert!(
        matches!(reported.as_slice(), [(missing, None), (_, Some("for `Margin`"))] if missing.contains("`status`")),
        "{reported:?}"
    );
    assert!(tree.is_empty());
    let element = TextBlock::TYPE_INFO.rust_path;
    let not_a_code_type = sources.add(
        "not_a_code_type.xaml",
        LOGIN.replacen(
            "artic_xaml_compiler_fixture_app::views::login::LoginView",
            element,
            1,
        ),
    );
    let mut tree = UiTree::new();
    let diagnostics = loader
        .load_as::<LoginView>(&mut tree, &sources, not_a_code_type)
        .expect_err("an element type isn't a code type");
    let reported: Vec<&str> = diagnostics
        .iter()
        .map(|diagnostic| diagnostic.message.as_str())
        .collect();
    assert_eq!(
        reported,
        [format!(
            "this view names the code type `{element}`, not `{}`",
            LoginView::TYPE_INFO.rust_path
        )]
    );
    assert!(tree.is_empty());
    for (name, file) in [
        ("code_type_refused", refused),
        ("not_a_code_type", not_a_code_type),
    ] {
        group.bench_function(name, |b| {
            b.iter_batched(
                UiTree::new,
                |mut tree| {
                    black_box(loader.load_as::<LoginView>(&mut tree, &sources, black_box(file)))
                        .expect_err("the view fails");
                    tree
                },
                BatchSize::SmallInput,
            );
        });
    }
    group.finish();
}

/// Times a loaded or compiled view with a fresh tree for each build.
fn bench_build<T>(b: &mut Bencher<'_>, build: impl Fn(&mut UiTree) -> T) {
    b.iter_batched(
        UiTree::new,
        |mut tree| {
            black_box(build(&mut tree));
            tree
        },
        BatchSize::SmallInput,
    );
}

/// The login and values views built from compiled code.
fn create(c: &mut Criterion) {
    let mut tree = UiTree::new();
    let login = LoginView::create(&mut tree);
    assert!(tree.get_as::<LoginView>(login.id()).is_some());
    assert_eq!(tree.len(), 5);

    let mut tree = UiTree::new();
    let view = values::build(&mut tree);
    check_values(view.root.get(&tree));

    let mut group = c.benchmark_group("create");
    group.bench_function("compiled", |b| bench_build(b, LoginView::create));
    group.bench_function("values", |b| bench_build(b, values::build));
    group.finish();
}

criterion_group!(benches, load, create);
criterion_main!(benches);

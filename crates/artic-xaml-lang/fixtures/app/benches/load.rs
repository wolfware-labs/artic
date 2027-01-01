// What an app pays to load a view with a code type at run time through `artic::xaml::Loader`:
// `views/login.xaml` read and checked, its elements built, then its code type, `LoginView`, built
// in the root's place by the descriptor the registry holds for it: the compiled `View::from_nodes`
// finds each named node through `UiTree::handle`, the derive's thunk creates the code type, and the
// root's margin and child are set on it.
//
// Only `load/new_loader` measures creation of the loader and its registry. For the other cases,
// each run loads into a tree of its own. Compare against main as the core benches do:
//
//   cargo bench -p artic-xaml-compiler-fixture-app --bench load -- --save-baseline main
//   cargo bench -p artic-xaml-compiler-fixture-app --bench load -- --baseline main
//
// `code_type_refused` loads the same view with one name removed and a margin `Thickness` refuses,
// as a file edited after it was compiled: `from_nodes` reports the missing field, and the root's
// values are checked on a `UserControl` the loader frees.
//
// `not_a_code_type` requests the `TextBlock` named by `x:Class`. The registry knows the element
// but cannot build it from a view. `wrong_code_type` requests `LoginView` for that same file and
// checks the mismatch the loader reports before it looks up the type.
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
// that the edited view reports both problems, that each refusal gives the expected message,
// that each failed load leaves the tree empty, and that `create` builds the code type with as many
// nodes as the load.

mod common;

use artic::UiType as _;
use artic::controls::{Border, TextBlock};
use artic::core::property::Precedence;
use artic::core::tree::UiTree;
use artic::view::{Diagnostics, LoadedView, SourceMap};
use artic::xaml::Loader;
use artic_xaml_compiler_fixture_app::namespaces;
use artic_xaml_compiler_fixture_app::views::{login::LoginView, statics, swatches, values};
use artic_xaml_compiler_fixture_controls::{Gauge, GaugeStyle};
use artic_xaml_compiler_fixture_docking::Swatches;
use common::bench_build;
use criterion::measurement::WallTime;
use criterion::{BenchmarkGroup, Criterion, criterion_group, criterion_main};
use std::hint::black_box;

const LOGIN: &str = include_str!("../src/views/login.xaml");
const STATICS: &str = include_str!("../src/views/statics.xaml");
const VALUES: &str = include_str!("../src/views/values.xaml");

/// Checks that the view explicitly set its width, even though the default is also absent.
fn check_values(border: &Border) {
    assert_eq!(border.layout.width.effective_source(), Precedence::Local);
    assert_eq!(border.layout.width.get(), None);
}

/// Checks the values of a static item on each kind of property.
fn check_statics(tree: &UiTree, node: artic::NodeId) {
    let gauge = tree.get_as::<Gauge>(node).expect("a gauge");
    assert_eq!(gauge.value.get(), 36.0);
    assert_eq!(gauge.scale.pattern.get(), GaugeStyle::Bars);
    assert_eq!(Gauge::offset(tree, node), Some(36.0));
}

/// Creating a registry and loading the fixture views into fresh trees.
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

    let statics = sources.add("statics.xaml", STATICS);
    let mut tree = UiTree::new();
    let loaded = loader
        .load(&mut tree, &sources, statics)
        .expect("the statics view loads");
    check_statics(&tree, loaded.root);

    let mut group = c.benchmark_group("load");
    group.bench_function("new_loader", |b| {
        b.iter(|| Loader::new(namespaces()).expect("no duplicate types or items"));
    });
    let code_type = LoginView::TYPE_INFO.rust_path;
    let untyped =
        format!("this view names the code type `{code_type}`, which this load doesn't build");
    bench_refusal(
        &mut group,
        "code_type_not_expected",
        |tree| loader.load(tree, &sources, black_box(login)),
        &[(&untyped, None)],
    );
    group.bench_function("code_type", |b| {
        bench_build(b, |tree| {
            loader
                .load_as::<LoginView>(tree, &sources, black_box(login))
                .expect("the login view loads")
        });
    });
    for (name, file) in [("values", values), ("statics", statics)] {
        group.bench_function(name, |b| {
            bench_build(b, |tree| {
                loader
                    .load(tree, &sources, black_box(file))
                    .expect("the view loads")
            });
        });
    }
    let refused = sources.add(
        "refused.xaml",
        LOGIN
            .replacen(r#"Margin="16""#, r#"Margin="wide""#, 1)
            .replacen(r#"x:Name="status" "#, "", 1),
    );
    let margin =
        r#"invalid Thickness 'wide': 'wide' is not a number; expected "4", "4,8" or "1,2,3,4""#;
    bench_refusal(
        &mut group,
        "code_type_refused",
        |tree| loader.load_as::<LoginView>(tree, &sources, black_box(refused)),
        &[
            ("the view names no node for the field `status`", None),
            (margin, Some("for `Margin`")),
        ],
    );
    let element = TextBlock::TYPE_INFO.rust_path;
    let not_a_code_type = sources.add(
        "not_a_code_type.xaml",
        LOGIN.replacen(code_type, element, 1),
    );
    bench_refusal(
        &mut group,
        "not_a_code_type",
        |tree| loader.load_as::<TextBlock>(tree, &sources, black_box(not_a_code_type)),
        &[(&format!("`{element}` isn't a view's code type"), None)],
    );
    let mismatch = format!("this view names the code type `{element}`, not `{code_type}`");
    bench_refusal(
        &mut group,
        "wrong_code_type",
        |tree| loader.load_as::<LoginView>(tree, &sources, black_box(not_a_code_type)),
        &[(&mismatch, None)],
    );
    for (name, item) in [("static_unknown", "MISSING"), ("static_hidden", "PRIVATE")] {
        let path = format!("artic_xaml_compiler_fixture_controls::{item}");
        let file = sources.add(
            format!("{item}.xaml"),
            format!(
                r#"<StackPanel xmlns="https://artic.rs/ui" xmlns:x="https://artic.rs/markup"
                Spacing="{{x:Static {path}}}"/>"#
            ),
        );
        bench_refusal(
            &mut group,
            name,
            |tree| loader.load(tree, &sources, black_box(file)),
            &[(
                &format!("no `#[ui_static]` item `{path}`"),
                Some("unknown static item"),
            )],
        );
    }
    group.finish();
}

/// Checks the exact diagnostics and times the same failed load on a fresh tree.
fn bench_refusal(
    group: &mut BenchmarkGroup<'_, WallTime>,
    name: &str,
    load: impl Fn(&mut UiTree) -> Result<LoadedView, Diagnostics>,
    expected: &[(&str, Option<&str>)],
) {
    let mut tree = UiTree::new();
    let diagnostics = load(&mut tree).expect_err(name);
    let reported: Vec<_> = diagnostics
        .iter()
        .map(|diagnostic| (diagnostic.message.as_str(), diagnostic.label.as_deref()))
        .collect();
    assert_eq!(reported, expected, "{name}");
    assert!(tree.is_empty(), "{name}");
    group.bench_function(name, |b| {
        bench_build(b, |tree| load(tree).expect_err(name));
    });
}

/// The fixture views built from compiled code.
fn create(c: &mut Criterion) {
    let mut tree = UiTree::new();
    let login = LoginView::create(&mut tree);
    assert!(tree.get_as::<LoginView>(login.id()).is_some());
    assert_eq!(tree.len(), 5);

    let mut tree = UiTree::new();
    let view = values::build(&mut tree);
    check_values(view.root.get(&tree));

    let mut tree = UiTree::new();
    let view = statics::build(&mut tree);
    check_statics(&tree, view.root.id());

    let mut group = c.benchmark_group("create");
    group.bench_function("compiled", |b| bench_build(b, LoginView::create));
    group.bench_function("statics", |b| bench_build(b, statics::build));
    group.bench_function("values", |b| bench_build(b, values::build));
    group.finish();
}

/// Loads and builds a node that holds two brushes, including a gradient with its own stop.
fn node_values(c: &mut Criterion) {
    let loader = Loader::new(namespaces()).expect("no duplicate types");
    let mut sources = SourceMap::new();
    let file = sources.add("swatches.xaml", include_str!("../src/views/swatches.xaml"));
    let load = |tree: &mut UiTree| {
        loader
            .load(tree, &sources, black_box(file))
            .expect("the swatches view loads")
    };
    let mut tree = UiTree::new();
    let compiled = swatches::build(&mut tree);
    let loaded = load(&mut tree);
    let brushes = &compiled.root.get(&tree).brushes;
    assert_eq!(brushes.len(), 2);
    let node = tree.get_as::<Swatches>(loaded.root).expect("swatches");
    assert_eq!(&node.brushes, brushes);

    c.bench_function("load/node_values", |b| bench_build(b, load));
    c.bench_function("create/node_values", |b| bench_build(b, swatches::build));
}

criterion_group!(benches, load, create, node_values);
criterion_main!(benches);

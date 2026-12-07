// What an app pays to load a XAML view at run time through `artic::xaml::Loader`: the XAML parsed,
// read into a view with each type looked up in the registry, checked, then built into a tree, each
// property set from its text through the registry's property access.
//
// artic-controls' `load` group times the neutral loader on views built by hand; this one adds
// reading XAML at run time, the parse and the lookups, over the compiler's own fixtures: a card (a
// border with four values around a text block) and a stack panel of three texts and a border. The
// loader and its registry are built once, outside the timed loop, as an app keeps them, and each
// run loads into a tree of its own. `xaml_load/new_loader` times building that loader: the
// registry of every linked type and the XAML language over artic's namespaces.
//
// Compare against main as the core benches do:
//
//   cargo bench -p artic --bench xaml_load -- --save-baseline main
//   cargo bench -p artic --bench xaml_load -- --baseline main
//
// Each bench checks once, before it's timed, that the view loads with the values it says.

use artic::controls::{Border, StackPanel};
use artic::core::tree::{TreeKind, UiTree};
use artic::layout::geometry::Thickness;
use artic::view::SourceMap;
use artic::xaml::{Loader, namespaces};
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use std::hint::black_box;

const BORDER: &str = include_str!("../../artic-xaml-lang/tests/fixtures/border.xaml");
const STACK_PANEL: &str = include_str!("../../artic-xaml-lang/tests/fixtures/stack_panel.xaml");

/// The card and the stack panel loaded into fresh trees.
fn xaml_load(c: &mut Criterion) {
    let loader = Loader::new(namespaces()).expect("no duplicate types");
    let mut sources = SourceMap::new();
    let border = sources.add("border.xaml", BORDER);
    let stack_panel = sources.add("stack_panel.xaml", STACK_PANEL);

    let mut tree = UiTree::new();
    let root = loader
        .load(&mut tree, &sources, border)
        .expect("the card loads")
        .root;
    assert_eq!(
        tree.get_as::<Border>(root)
            .map(|border| border.padding.get()),
        Some(Thickness::new(12.0, 8.0, 12.0, 8.0))
    );
    assert_eq!(tree.len(), 2);
    let mut tree = UiTree::new();
    let root = loader
        .load(&mut tree, &sources, stack_panel)
        .expect("the stack panel loads")
        .root;
    assert!(tree.get_as::<StackPanel>(root).is_some());
    assert_eq!(tree.children(TreeKind::Logical, root).count(), 3);
    assert_eq!(tree.len(), 5);

    let mut group = c.benchmark_group("xaml_load");
    for (name, file) in [("border", border), ("stack_panel", stack_panel)] {
        group.bench_function(name, |b| {
            b.iter_batched(
                UiTree::new,
                |mut tree| {
                    black_box(loader.load(&mut tree, &sources, black_box(file)))
                        .expect("the view loads");
                    tree
                },
                BatchSize::SmallInput,
            );
        });
    }
    group.bench_function("new_loader", |b| {
        b.iter(|| black_box(Loader::new(black_box(namespaces()))).expect("no duplicate types"));
    });
    group.finish();
}

criterion_group!(benches, xaml_load);
criterion_main!(benches);

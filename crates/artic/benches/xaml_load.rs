// What an app pays to load a XAML view at run time through `artic::xaml::Loader`: the XAML parsed,
// read into a view with each type looked up in the registry, checked, then built into a tree, each
// property set from text or a staged object through the registry's property access.
//
// artic-controls' `load` group times the neutral loader on views built by hand; this one adds
// reading XAML at run time, the parse and the lookups, over the compiler's own fixtures: a card (a
// border with four values around a text block), a stack panel, a local null and brushes. The
// largest gradient alone raises the element limit for its stops, border, property and brush. Each
// loader and its registry are built once, outside the timed loop, as an app keeps them, and each
// run loads into a tree of its own. `xaml_load/new_loader` times building that loader: the
// registry of every linked type and the XAML language over artic's namespaces.
//
// xaml_load/refused/fatal_after_cap checks that a fatal error after 100 whitespace errors
// leaves a summary of the error it displaced before timing the load.
//
// The render cases include a line near the file size limit with duplicate attributes spread
// along it. Each duplicate shows its own location and the first assignment. A separate case
// times the first render of duplicates on short lines, with a fresh source map each time.
// xaml_load/render_many_on_long_line_first includes the first-use index build on the long line.
// xaml_load/render_one_in_large_file includes the first use of a file near the size limit,
// with one duplicate on a short line near the end.
//
// Compare against main as the core benches do:
//
//   cargo bench -p artic --bench xaml_load -- --save-baseline main
//   cargo bench -p artic --bench xaml_load -- --baseline main
//
// Each bench checks the expected view or diagnostic before timing the loader.
//
// `siblings_scaling` loads and frees a parent's 1,024 and then 4,096 children, plain borders and
// inline text runs, which shows whether the cost grows with the count it is paid on: work linear in
// the count takes about four times the instructions at each step.

use artic::controls::{Border, StackPanel};
use artic::core::property::Precedence;
use artic::core::tree::{NodeId, TreeKind, UiTree};
use artic::layout::geometry::Thickness;
use artic::render::Brush;
use artic::view::{SourceId, SourceMap};
use artic::xaml::{Limits, Loader, namespaces};
use artic_diagnostics::{Diagnostic, Diagnostics};
use criterion::measurement::WallTime;
use criterion::{
    BatchSize, BenchmarkGroup, BenchmarkId, Criterion, criterion_group, criterion_main,
};
use std::fmt::Write as _;
use std::hint::black_box;

#[path = "../tests/xaml/element_limit.rs"]
mod element_limit;
use element_limit::{DEEP, FLAT, mixed_node_count, mixed_text, siblings};

const BORDER: &str = include_str!("../../artic-xaml-lang/tests/fixtures/border.xaml");
const STACK_PANEL: &str = include_str!("../../artic-xaml-lang/tests/fixtures/stack_panel.xaml");
const LOADER_VALUES: &str = include_str!("../../artic-xaml-lang/tests/fixtures/loader_values.xaml");
const VALUE_OBJECTS: &str =
    include_str!("../../artic-xaml-lang/tests/fixtures/values_objects.xaml");

const PROVIDER_AS_ELEMENT: &str = r#"
<Border xmlns="https://artic.rs/ui" xmlns:x="https://artic.rs/markup">
  <Border.ToolTip><x:Null/></Border.ToolTip>
</Border>"#;

const PROPERTY_ELEMENTS: &str = r#"<Border xmlns="https://artic.rs/ui">
    <Border.Padding>12,8</Border.Padding>
    <Border.Margin>16</Border.Margin>
    <Border.CornerRadius>6</Border.CornerRadius>
</Border>"#;
const NAMED_ARGUMENTS: &str = r#"<TextBlock xmlns="https://artic.rs/ui"
    Text="{Binding Path=Title, Mode=OneWay, FallbackValue='Untitled'}"/>"#;

const COLLIDING_NAMES: &str = r#"<StackPanel xmlns="https://artic.rs/ui" xmlns:x="https://artic.rs/markup">
    <Border x:Name="FirstName"/><Border x:Name="first_name"/>
</StackPanel>"#;

const PREFIXED_VIEW: &str = r#"<Border xmlns="https://artic.rs/ui" xmlns:ui="https://artic.rs/ui">
    <ui:Border><ui:StackPanel>
        <ui:TextBlock Text="One"/><ui:TextBlock Text="Two"/><ui:TextBlock Text="Three"/>
    </ui:StackPanel></ui:Border>
</Border>"#;

/// The brush a view wrote on its border.
fn background(tree: &UiTree, id: NodeId) -> Brush {
    tree.get_as::<Border>(id)
        .expect("a border")
        .background
        .get()
        .expect("a brush")
}

/// Builds and checks the input once, outside the benchmark loop.
fn large_collection(loader: &Loader, sources: &mut SourceMap, count: usize) -> SourceId {
    let text = format!(
        concat!(
            r#"<Border xmlns="https://artic.rs/ui"><Border.Background>"#,
            "<LinearGradientBrush>{}</LinearGradientBrush></Border.Background></Border>"
        ),
        "<GradientStop/>".repeat(count),
    );
    assert!(text.len() < Limits::default().max_size());
    let file = sources.add(format!("stops_{count}.xaml"), text);
    let mut tree = UiTree::new();
    let view = loader
        .load(&mut tree, sources, file)
        .expect("the gradient loads");
    let Brush::Linear(gradient) = background(&tree, view.root) else {
        panic!("a linear gradient")
    };
    assert_eq!(gradient.stops.len(), count);
    assert_eq!(tree.len(), 1);
    file
}

/// Loads each view into a fresh tree.
fn xaml_load(c: &mut Criterion) {
    let loader = Loader::new(namespaces()).expect("no duplicate types");
    let mut sources = SourceMap::new();
    let border = sources.add("border.xaml", BORDER);
    let stack_panel = sources.add("stack_panel.xaml", STACK_PANEL);
    let properties = sources.add("properties.xaml", PROPERTY_ELEMENTS);
    let binding = sources.add("binding.xaml", NAMED_ARGUMENTS);
    let prefixed = sources.add("prefixed.xaml", PREFIXED_VIEW);
    let colliding_names = sources.add("names.xaml", COLLIDING_NAMES);
    let module = "a".repeat(256 - "using:".len());
    let namespace_at_limit = sources.add(
        "module.xaml",
        format!(r#"<p:One xmlns:p="using:{module}"><p:Two/><p:Three/></p:One>"#),
    );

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

    let loader_values = sources.add("loader_values.xaml", LOADER_VALUES);
    let mut tree = UiTree::new();
    let root = loader
        .load(&mut tree, &sources, loader_values)
        .expect("the loader values view loads")
        .root;
    let child = tree
        .children(TreeKind::Logical, root)
        .next()
        .expect("a child");
    let tool_tip = &tree
        .get_as::<Border>(child)
        .expect("a border")
        .interaction
        .tool_tip;
    assert_eq!(tool_tip.effective_source(), Precedence::Local);
    assert_eq!(tool_tip.get(), None);

    let objects = sources.add("values_objects.xaml", VALUE_OBJECTS);
    let mut tree = UiTree::new();
    let view = loader
        .load(&mut tree, &sources, objects)
        .expect("the brushes load");
    let brush = |name| background(&tree, view.names.get(name).expect("a named border"));
    assert!(matches!(brush("solid"), Brush::Solid(_)));
    assert!(matches!(brush("linear"), Brush::Linear(gradient) if gradient.stops.len() == 2));
    assert!(matches!(brush("radial"), Brush::Radial(gradient) if gradient.opacity == 0.5));
    assert_eq!(tree.len(), 4);

    const LARGE_STOPS: usize = 65_536;
    let large_loader = Loader::new(namespaces())
        .expect("no duplicate types")
        .with_limits(Limits::default().with_max_elements(LARGE_STOPS + 3));
    let large = [(1_024, &loader), (LARGE_STOPS, &large_loader)].map(|(count, loader)| {
        let file = large_collection(loader, &mut sources, count);
        (
            BenchmarkId::new("large_collection", count),
            file,
            BatchSize::LargeInput,
            loader,
        )
    });

    let provider = sources.add("provider_as_element.xaml", PROVIDER_AS_ELEMENT);
    let errors = loader
        .load(&mut UiTree::new(), &sources, provider)
        .expect_err("a provider written as an element");
    let messages: Vec<_> = errors.iter().map(|error| error.message.as_str()).collect();
    assert_eq!(messages, ["`x:Null` is a value provider, not an element"]);

    let mut tree = UiTree::new();
    let root = loader
        .load(&mut tree, &sources, properties)
        .expect("the border loads")
        .root;
    assert_eq!(
        tree.get_as::<Border>(root).unwrap().padding.get(),
        Thickness::new(12.0, 8.0, 12.0, 8.0)
    );
    let errors = loader
        .load(&mut UiTree::new(), &sources, binding)
        .expect_err("Binding is unsupported");
    assert_eq!(errors.len(), 1);
    assert_eq!(
        errors.iter().next().unwrap().message,
        "`{Binding}` comes with #94"
    );

    let mut tree = UiTree::new();
    loader
        .load(&mut tree, &sources, prefixed)
        .expect("the inherited prefix resolves");
    assert_eq!(tree.len(), 6);

    let errors = loader
        .load(&mut UiTree::new(), &sources, namespace_at_limit)
        .expect_err("unknown types in the module");
    let messages: Vec<_> = errors.iter().map(|error| error.message.as_str()).collect();
    assert_eq!(
        messages,
        ["One", "Two", "Three"].map(|name| format!("no type `{name}` in `using:{module}`"))
    );

    let errors = loader
        .load(&mut UiTree::new(), &sources, colliding_names)
        .expect_err("the names share a field");
    assert_eq!(errors.len(), 1);
    let error = errors.iter().next().unwrap();
    assert_eq!(error.message, "`first_name` names two elements");
    assert_eq!(
        error.help.as_deref(),
        Some("both names give the field `first_name`")
    );

    let mut group = c.benchmark_group("xaml_load");
    for (name, file, batch, loader) in [
        ("border", border),
        ("stack_panel", stack_panel),
        ("loader_values", loader_values),
        ("property_elements", properties),
        ("inherited_prefix", prefixed),
        ("value_objects", objects),
    ]
    .into_iter()
    .map(|(name, file)| {
        (
            BenchmarkId::from_parameter(name),
            file,
            BatchSize::SmallInput,
            &loader,
        )
    })
    .chain(large)
    {
        group.bench_function(name, |b| {
            b.iter_batched(
                UiTree::new,
                |mut tree| {
                    black_box(loader.load(&mut tree, &sources, black_box(file)))
                        .expect("the view loads");
                    tree
                },
                batch,
            );
        });
    }
    for (name, file) in [
        ("colliding_names", colliding_names),
        ("named_arguments", binding),
        ("namespace_at_limit", namespace_at_limit),
        ("provider_as_element", provider),
    ] {
        group.bench_function(name, |b| {
            b.iter_batched(
                UiTree::new,
                |mut tree| {
                    black_box(loader.load(&mut tree, &sources, black_box(file))).unwrap_err()
                },
                BatchSize::SmallInput,
            );
        });
    }
    group.bench_function("new_loader", |b| {
        b.iter(|| black_box(Loader::new(black_box(namespaces()))).expect("no duplicate types"));
    });
    file_reads(&mut group, &loader);
    refusal_cases(&mut group);
    boundary_cases(&mut group, &loader);
    group.finish();
}

/// Reads a card and refuses an oversized view, each into a fresh source map.
fn file_reads(group: &mut BenchmarkGroup<'_, WallTime>, loader: &Loader) {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let card = dir.path().join("card.xaml");
    let large = dir.path().join("large.xaml");
    let max = Limits::default().max_size();
    std::fs::write(&card, BORDER).expect("write the card");
    std::fs::write(&large, vec![b'x'; max + 1 + 1_048_576]).expect("write the large view");

    let mut sources = SourceMap::new();
    let file = loader
        .read_file(&mut sources, &card)
        .expect("read the card");
    assert_eq!(sources.get(file).text(), BORDER);
    let errors = loader
        .read_file(&mut sources, &large)
        .expect_err("over the limit");
    assert_eq!(errors.len(), 1);
    let error = errors.iter().next().expect("one error");
    assert_eq!(
        error.message,
        format!("the file is more than the limit of {max} bytes")
    );
    assert!(sources.get(error.span.source).text().is_empty());

    for (name, path) in [("read_file", card), ("read_file_too_large", large)] {
        group.bench_function(name, |b| {
            b.iter_batched_ref(
                SourceMap::new,
                |sources| black_box(loader.read_file(sources, black_box(&path))),
                BatchSize::SmallInput,
            );
        });
    }
}

/// Checks refusals at configured limits and the default element and problem limits.
fn refusal_cases(group: &mut BenchmarkGroup<'_, WallTime>) {
    let defaults = Limits::default();
    let plain = r#"<Border xmlns="https://artic.rs/ui"/>"#;
    let size_limit = plain.len() - 1;
    let size_error = format!("the file is more than the limit of {size_limit} bytes");
    let space_error = "`xml:space` must be `default` or `preserve`";
    let max = defaults.max_elements();
    let over = siblings(max + 1, FLAT);
    let element_error = format!("this file has more than {max} elements");
    let mut problems = String::from(r#"<Border xmlns="https://artic.rs/ui" Margin="wide""#);
    for i in 0..150 {
        write!(problems, r#" Unknown{i}="1""#).unwrap();
    }
    problems.push_str("/>");
    let margin =
        r#"invalid Thickness 'wide': 'wide' is not a number; expected "4", "4,8" or "1,2,3,4""#;
    let mut kept = vec![margin.to_owned()];
    kept.extend((0..99).map(|i| format!("`Border` has no property `Unknown{i}`")));
    kept.push("51 more problems not shown".to_owned());
    let expected: Vec<_> = kept.iter().map(String::as_str).collect();
    let children = r#"<Border xml:space="bad"/>"#.repeat(100);
    let unclosed = format!(r#"<Border xmlns="https://artic.rs/ui">{children}"#);
    let mut fatal = vec![space_error; 99];
    fatal.extend([
        "at least 1 more problem not shown",
        "`<Border>` is never closed",
    ]);
    let cases: [(&str, &str, Limits, &[&str]); 10] = [
        ("refused/too_many_problems", &problems, defaults, &expected),
        ("refused/fatal_after_cap", &unclosed, defaults, &fatal),
        (
            "refused/too_large",
            plain,
            defaults.with_max_size(size_limit),
            &[&size_error],
        ),
        (
            "refused/too_deep",
            r#"<Border xmlns="https://artic.rs/ui"><Border/></Border>"#,
            defaults.with_max_depth(1),
            &["elements are nested more than 1 deep"],
        ),
        (
            "refused/too_many_elements",
            STACK_PANEL,
            defaults.with_max_elements(4),
            &["this file has more than 4 elements"],
        ),
        (
            "refused/over_default_element_limit",
            &over,
            defaults,
            &[&element_error],
        ),
        (
            "refused/too_many_attributes",
            r#"<Border xmlns="https://artic.rs/ui" Padding="4" Margin="2"/>"#,
            defaults.with_max_attributes(2),
            &["this element has more than 2 attributes"],
        ),
        (
            "refused/markup_too_deep",
            r#"<TextBlock xmlns="https://artic.rs/ui" Text="{A {B}}"/>"#,
            defaults.with_max_markup_depth(1),
            &["markup extensions are nested more than 1 deep"],
        ),
        (
            "refused/too_many_errors",
            r#"<Border xmlns="https://artic.rs/ui" xml:space="bad"><Border xml:space="bad"/></Border>"#,
            defaults.with_max_errors(1),
            &[space_error, "too many errors; parsing stopped after 1"],
        ),
        (
            "refused/unsupported_provider",
            r#"<Border xmlns="https://artic.rs/ui" xmlns:x="https://artic.rs/markup" Padding="{x:Type Border}"/>"#,
            defaults,
            &["`{x:Type}` comes with #84"],
        ),
    ];
    let mut sources = SourceMap::new();
    for (name, source, limits, expected) in cases {
        let file = sources.add("view.xaml", source);
        let loader = Loader::new(namespaces()).unwrap().with_limits(limits);
        let mut tree = UiTree::new();
        let errors = loader
            .load(&mut tree, &sources, file)
            .expect_err("configured limit");
        assert!(tree.is_empty(), "{name}");
        let messages: Vec<_> = errors.iter().map(|error| error.message.as_str()).collect();
        assert_eq!(messages, expected, "{name}");
        group.bench_function(name, |b| {
            b.iter_batched(
                UiTree::new,
                |mut tree| {
                    black_box(loader.load(&mut tree, &sources, black_box(file))).unwrap_err()
                },
                BatchSize::SmallInput,
            );
        });
    }
}

/// Checks and times loads at the limits and diagnostics with long lines or control characters.
fn boundary_cases(group: &mut BenchmarkGroup<'_, WallTime>, loader: &Loader) {
    let depth = Limits::default().max_depth();
    let mut sources = SourceMap::new();
    let nested = sources.add(
        "nested.xaml",
        format!(
            r#"<Border xmlns="https://artic.rs/ui">{}<TextBlock Text="Ready"/>{}</Border>"#,
            "<Border>".repeat(depth - 2),
            "</Border>".repeat(depth - 2)
        ),
    );
    let max = Limits::default().max_elements();
    let mixed_nodes = mixed_node_count(max);
    let deep_siblings = sources.add("siblings.xaml", siblings(max, DEEP));
    let flat_siblings = sources.add("panel.xaml", siblings(max, FLAT));
    let mixed = sources.add("text.xaml", mixed_text(max, FLAT));
    let deep_mixed = sources.add("nested_text.xaml", mixed_text(max, DEEP));
    for (name, file, count) in [
        ("at_depth_limit", nested, depth),
        ("at_element_limit/flat_siblings", flat_siblings, max),
        ("at_element_limit/siblings_at_depth_63", deep_siblings, max),
        ("at_element_limit/mixed_text", mixed, mixed_nodes),
        (
            "at_element_limit/mixed_text_at_depth_63",
            deep_mixed,
            mixed_nodes,
        ),
    ] {
        let mut tree = UiTree::new();
        loader.load(&mut tree, &sources, file).expect(name);
        assert_eq!(tree.len(), count, "{name}");
        group.bench_function(name, |b| {
            b.iter_batched(
                UiTree::new,
                |mut tree| {
                    loader.load(&mut tree, &sources, black_box(file)).unwrap();
                    tree
                },
                BatchSize::PerIteration,
            );
        });
    }

    let space = " ".repeat(140);
    let long = sources.add(
        "line.xaml",
        format!(r#"<Border xmlns="https://artic.rs/ui"{space}Other="2"{space}/>"#),
    );
    let controls = sources.add(
        "controls.xaml",
        "<Border xmlns=\"https://artic.rs/ui\" Other=\"\x1b\u{2028}\"/>",
    );
    let refusal = |file, expected: &str| {
        let errors = loader
            .load(&mut UiTree::new(), &sources, file)
            .expect_err("the invalid view must fail to load");
        assert_eq!(errors.len(), 1);
        assert_eq!(errors.iter().next().unwrap().message, expected);
        errors
    };
    let errors = refusal(long, "`Border` has no property `Other`");
    let rendered = errors.render(&sources);
    let shown = rendered
        .lines()
        .nth(1)
        .unwrap()
        .strip_prefix("1 | ")
        .unwrap();
    assert!(shown.starts_with('…') && shown.ends_with('…') && shown.contains("Other"));
    assert_eq!(shown.chars().count(), 240);
    group.bench_function("render_long_line", |b| {
        b.iter(|| black_box(&errors).render(black_box(&sources)));
    });

    let gap = " ".repeat(10_360);
    let duplicates = format!(r#"{gap}Padding="2""#).repeat(101);
    let text = format!(r#"<Border xmlns="https://artic.rs/ui" Padding="1"{duplicates}/>"#);
    let many = || {
        let mut sources = SourceMap::new();
        let file = sources.add("many.xaml", &text);
        let errors = loader
            .load(&mut UiTree::new(), &sources, file)
            .expect_err("duplicate padding");
        (sources, errors)
    };
    let (many_sources, errors) = many();
    assert_eq!(errors.len(), 101);
    assert!(errors.iter().take(100).all(|error| error.labels.len() == 1));
    assert_eq!(
        errors.iter().next_back().unwrap().message,
        "too many errors; parsing stopped after 100"
    );
    let rendered = errors.render(&many_sources);
    let mut lines = rendered
        .lines()
        .filter_map(|line| line.strip_prefix("1 | "));
    assert_eq!(lines.clone().count(), 201);
    assert!(lines.all(|line| line.chars().count() <= 240));
    group.bench_function("render_many_on_long_line", |b| {
        b.iter(|| black_box(&errors).render(black_box(&many_sources)));
    });

    let (first_sources, first_errors) = many();
    assert_eq!(first_errors.render(&first_sources), rendered);
    group.bench_function("render_many_on_long_line_first", |b| {
        b.iter_batched(
            many,
            |(sources, errors)| {
                let rendered = black_box(&errors).render(black_box(&sources));
                (sources, errors, rendered)
            },
            BatchSize::PerIteration,
        );
    });

    let open = "<StackPanel xmlns=\"https://artic.rs/ui\">\n";
    let entry = "  <Border Padding=\"1\" Padding=\"2\"/>\n";
    let close = "</StackPanel>";
    let short = format!("{open}{}{close}", entry.repeat(100));
    let limit = Limits::default().max_size();
    let blank = format!("{}\n", " ".repeat(63));
    let lines = (limit - open.len() - entry.len() - close.len() - 1) / blank.len();
    let large = format!("{open}{}{entry}{close}", blank.repeat(lines));
    assert!(large.len() > 900_000 && large.len() < limit);
    for (name, text, count, first) in [
        ("render_short_lines", &short, 100, 2),
        ("render_one_in_large_file", &large, 1, lines + 2),
    ] {
        let fresh = || {
            let mut sources = SourceMap::new();
            let file = sources.add("short.xaml", text);
            (sources, file)
        };
        let (sources, file) = fresh();
        let errors = loader
            .load(&mut UiTree::new(), &sources, file)
            .expect_err("duplicate padding on short lines");
        assert_eq!(errors.len(), count);
        assert!(errors.iter().all(|error| error.labels.len() == 1));
        assert_eq!(
            errors.iter().next().unwrap().message,
            "this member is set twice on the same element"
        );
        let rendered = errors.render(&sources);
        assert_eq!(
            rendered.lines().nth(1).unwrap(),
            format!("{first} | {}", entry.trim_end())
        );
        group.bench_function(name, |b| {
            b.iter_batched(
                fresh,
                |(sources, _)| {
                    let rendered = black_box(&errors).render(black_box(&sources));
                    (sources, rendered)
                },
                BatchSize::PerIteration,
            );
        });
    }

    let errors = refusal(
        controls,
        concat!(
            "malformed XML: invalid attribute at 1:36 cause a non-XML character ",
            "'\\u{1b}' found at 1:44"
        ),
    );
    let rendered = errors.render(&sources);
    assert!(rendered.contains("Other=\"\u{fffd}\u{fffd}\""));
    assert!(!rendered.contains(['\x1b', '\u{2028}']));
    group.bench_function("render_control_characters", |b| {
        b.iter(|| black_box(&errors).render(black_box(&sources)));
    });

    let span = errors.iter().next().unwrap().span;
    let messages = Diagnostics::from(Diagnostic::error(span, "bad value '\x1b'"));
    assert_eq!(messages.to_string(), "error: bad value '\\u{1b}'");
    group.bench_function("display_control_characters", |b| {
        b.iter(|| black_box(&messages).to_string());
    });
}

/// The element counts of the scaling group, each four times the one before, the last the default
/// limit.
const SCALES: [usize; 2] = [1_024, 4_096];

// Loading a view of `count` elements under one parent into a fresh tree and freeing it, for a
// panel of borders and for a text block of inline runs, whose children inherit properties.
fn siblings_scaling(c: &mut Criterion) {
    let loader = Loader::new(namespaces()).expect("no duplicate types");
    let mut sources = SourceMap::new();
    let mut group = c.benchmark_group("siblings_scaling");
    group.sample_size(10);
    for count in SCALES {
        assert!(count <= Limits::default().max_elements());
        for (name, text, nodes) in [
            ("siblings", siblings(count, FLAT), count),
            (
                "mixed_text",
                mixed_text(count, FLAT),
                mixed_node_count(count),
            ),
        ] {
            let file = sources.add(format!("{name}_{count}.xaml"), text);
            let load_and_free = |mut tree: UiTree| {
                let root = loader
                    .load(&mut tree, &sources, black_box(file))
                    .expect(name)
                    .root;
                assert_eq!(tree.len(), nodes, "{name}");
                tree.free(root);
                tree
            };
            assert!(load_and_free(UiTree::new()).is_empty(), "{name}");
            group.bench_function(BenchmarkId::new(name, count), |b| {
                b.iter_batched(UiTree::new, load_and_free, BatchSize::PerIteration);
            });
        }
    }
    group.finish();
}

criterion_group!(benches, xaml_load, siblings_scaling);
criterion_main!(benches);

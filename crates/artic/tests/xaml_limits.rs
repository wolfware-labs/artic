// The runtime loader's limits apply through layout, composition, and disposal of a view.

#![cfg(feature = "xaml-runtime")]

use artic::core::property::Affects;
use artic::core::tree::{TreeKind, UiTree};
use artic::layout::geometry::Size;
use artic::view::SourceMap;
use artic::xaml::{Limits, Loader, namespaces};
use artic_test::layout::Headless;
use std::thread;
use std::time::{Duration, Instant};

#[path = "xaml/element_limit.rs"]
mod element_limit;
use element_limit::{DEEP, FLAT, mixed_node_count, mixed_text, siblings};

/// Builds a view `depth` levels deep with a text block inside nested borders.
/// The text is the block's content.
fn nested_view(depth: usize) -> String {
    format!(
        r##"<Border xmlns="https://artic.rs/ui" Background="#334455">
            {}<TextBlock>Ready</TextBlock>{}</Border>"##,
        "<Border>".repeat(depth - 2),
        "</Border>".repeat(depth - 2),
    )
}

// A view at the supported depth completes its lifecycle on a 512 KiB thread.
#[test]
fn a_view_at_the_depth_limit_loads_lays_out_renders_and_frees() {
    thread::Builder::new()
        .stack_size(512 << 10)
        .spawn(|| {
            let depth = Limits::default().max_depth();
            let mut sources = SourceMap::new();
            let file = sources.add("view.xaml", nested_view(depth));
            let loader = Loader::new(namespaces()).expect("registered types");
            let mut layout = Headless::new();
            let root = loader
                .load(layout.tree(), &sources, file)
                .expect("supported depth")
                .root;
            assert_eq!(layout.tree().len(), depth + 1);
            let stats = layout.run(root, Size::new(200.0, 100.0), 1.0);
            assert_eq!(stats.arranged as usize, depth);
            let leaf = layout
                .tree()
                .descendants(TreeKind::Visual, root)
                .last()
                .expect("a text leaf");
            layout.tree().mark_dirty(leaf, Affects::RENDER);
            assert!(!layout.record(root).is_empty());
            assert!(!layout.tree().dirty(leaf).contains(Affects::RENDER));
            layout.tree().free(root);
            assert!(layout.tree().is_empty());
        })
        .expect("start the layout thread")
        .join()
        .expect("the view completes its lifecycle");
}

// The runtime loader refuses the first level past the default before building nodes.
#[test]
fn a_view_one_level_deeper_is_refused() {
    let depth = Limits::default().max_depth();
    let mut sources = SourceMap::new();
    let file = sources.add("view.xaml", nested_view(depth + 1));
    let loader = Loader::new(namespaces()).expect("registered types");
    let mut tree = UiTree::new();
    let errors = loader
        .load(&mut tree, &sources, file)
        .expect_err("one level over");
    assert_eq!(errors.len(), 1);
    assert_eq!(
        errors.iter().next().unwrap().message,
        format!("elements are nested more than {depth} deep")
    );
    assert!(tree.is_empty());
}

// A small configured limit exercises acceptance, refusal and reuse on the same tree.
#[test]
fn the_element_limit_applies_to_each_load() {
    let limits = Limits::default().with_max_elements(4);
    let max = limits.max_elements();
    let loader = Loader::new(namespaces()).unwrap().with_limits(limits);
    let mut sources = SourceMap::new();
    let mut tree = UiTree::new();
    for count in [max, max + 1, max] {
        let file = sources.add("view.xaml", siblings(count, FLAT));
        let result = loader.load(&mut tree, &sources, file);
        if count == max {
            let view = result.expect("exactly the configured count");
            assert_eq!(tree.len(), count);
            tree.free(view.root);
        } else {
            let errors = result.expect_err("one extra element");
            assert_eq!(errors.len(), 1);
            assert_eq!(
                errors.iter().next().unwrap().message,
                format!("this file has more than {max} elements")
            );
        }
        assert!(tree.is_empty());
    }
}

/// With four debug runs at once, each best flat time was at most 4.1 s after rounding.
/// This ceiling is about 6 times the mixed text median (3.2 s) and 38 times the siblings
/// median (0.52 s) in three runs alone, so the benchmarks still check for smaller changes.
const FLAT_CEILING: Duration = Duration::from_secs(20);

/// Compares the best of three alternating loads and frees of the same shape at two depths.
fn deep_to_flat_ratio(loader: &Loader, name: &str, views: [String; 2], nodes: usize) -> f64 {
    let mut sources = SourceMap::new();
    let [flat, deep] = views.map(|view| sources.add(name, view));
    let measure = |file| {
        let mut tree = UiTree::new();
        let started = Instant::now();
        let root = loader.load(&mut tree, &sources, file).expect(name).root;
        assert_eq!(tree.len(), nodes, "{name}");
        tree.free(root);
        let elapsed = started.elapsed();
        assert!(tree.is_empty(), "{name}");
        elapsed
    };
    let mut best_flat = Duration::MAX;
    let mut best_deep = Duration::MAX;
    for _ in 0..3 {
        best_flat = best_flat.min(measure(flat));
        best_deep = best_deep.min(measure(deep));
    }
    let ratio = best_deep.div_duration_f64(best_flat);
    eprintln!("{name} best flat {best_flat:?}, best deep {best_deep:?}, deep / flat {ratio:.6}");
    assert!(
        best_flat < FLAT_CEILING,
        "{name} best flat took {best_flat:?}"
    );
    ratio
}

// Linking children first took about 7 to 14 times as many instructions for deep views as for
// flat ones. The time ratios were 6.70 for siblings and 4.14 for mixed text. With parents first
// they are near 1, so a limit of 3 allows for noise and catches the old order.
#[test]
fn a_view_at_the_element_limit_loads_and_frees_in_time() {
    let max = Limits::default().max_elements();
    let loader = Loader::new(namespaces()).expect("registered types");
    let siblings_ratio = deep_to_flat_ratio(
        &loader,
        "siblings.xaml",
        [FLAT, DEEP].map(|depth| siblings(max, depth)),
        max,
    );
    let mixed_ratio = deep_to_flat_ratio(
        &loader,
        "mixed.xaml",
        [FLAT, DEEP].map(|depth| mixed_text(max, depth)),
        mixed_node_count(max),
    );

    assert!(siblings_ratio < 3.0, "siblings ratio {siblings_ratio}");
    assert!(mixed_ratio < 3.0, "mixed text ratio {mixed_ratio}");
}

// The default loader refuses an oversized namespace before building a node.
#[test]
fn a_namespace_of_257_bytes_is_refused_by_default() {
    let mut sources = SourceMap::new();
    let file = sources.add(
        "view.xaml",
        format!(r#"<p:Root xmlns:p="{}"/>"#, "u".repeat(257)),
    );
    let loader = Loader::new(namespaces()).expect("registered types");
    let mut tree = UiTree::new();
    let errors = loader
        .load(&mut tree, &sources, file)
        .expect_err("namespace over the default");
    assert_eq!(errors.len(), 1);
    assert_eq!(
        errors.iter().next().unwrap().message,
        "this namespace is 257 bytes, more than the limit of 256"
    );
    assert!(tree.is_empty());
}

// The loader passes the configured depth to the parser before creating nodes.
#[test]
fn with_limits_reaches_the_parser() {
    let loader = Loader::new(namespaces())
        .unwrap()
        .with_limits(Limits::default().with_max_depth(2));
    let mut sources = SourceMap::new();
    let file = sources.add("view.xaml", nested_view(3));
    let mut tree = UiTree::new();
    let errors = loader.load(&mut tree, &sources, file).unwrap_err();
    assert_eq!(errors.len(), 1);
    assert_eq!(
        errors.iter().next().unwrap().message,
        "elements are nested more than 2 deep"
    );
    assert!(tree.is_empty());
}

/// Checks the first two problems, the summary at the first omitted span and the tree cleanup.
fn assert_capped_load(source: &str, expected: [(&str, &str); 3]) {
    let mut sources = SourceMap::new();
    let file = sources.add("view.xaml", source);
    let loader = Loader::new(namespaces())
        .unwrap()
        .with_limits(Limits::default().with_max_errors(2));
    let mut tree = UiTree::new();

    let errors = loader.load(&mut tree, &sources, file).unwrap_err();
    let messages: Vec<_> = errors
        .iter()
        .map(|error| (error.message.as_str(), error.span.start))
        .collect();
    assert_eq!(
        messages,
        expected.map(|(message, at)| (message, source.find(at).unwrap()))
    );
    assert_eq!(
        errors.iter().last().unwrap().severity,
        artic_diagnostics::Severity::Note
    );
    assert!(tree.is_empty());
}

// The loader keeps the first property errors and counts the rest in a note.
#[test]
fn load_returns_at_most_max_errors_problems() {
    let source = r#"<Border xmlns="https://artic.rs/ui" One="1" Two="2" Three="3" Four="4"/>"#;
    assert_capped_load(
        source,
        [
            ("`Border` has no property `One`", "One"),
            ("`Border` has no property `Two`", "Two"),
            ("2 more problems not shown", "Three"),
        ],
    );
}

// A conversion found after checking displaces a later checker problem from the same report.
#[test]
fn checker_and_loader_problems_share_one_cap() {
    let source = r#"<Border xmlns="https://artic.rs/ui" One="1" Margin="wide" Two="2" Three="3"/>"#;
    let margin =
        r#"invalid Thickness 'wide': 'wide' is not a number; expected "4", "4,8" or "1,2,3,4""#;
    assert_capped_load(
        source,
        [
            ("`Border` has no property `One`", "One"),
            (margin, "wide"),
            ("2 more problems not shown", "Two"),
        ],
    );
}

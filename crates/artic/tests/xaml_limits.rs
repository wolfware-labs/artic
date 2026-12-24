// The runtime loader's limits apply through layout, composition, and disposal of a view.

#![cfg(feature = "xaml-runtime")]

use artic::core::property::Affects;
use artic::core::testing::best_time_ratio;
use artic::core::tree::{TreeKind, UiTree};
use artic::layout::geometry::Size;
use artic::view::SourceMap;
use artic::xaml::{Limits, Loader, namespaces};
use artic_test::layout::Headless;
use std::thread;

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

/// How many equal pieces the count check cuts the element limit into.
const PIECES: usize = 16;

/// The most the time of one side may be over the other's. Each check compares two runs that build
/// the same nodes in different ways, so the host's load reaches both alike. Loading and freeing a
/// view costs work linear in its elements and independent of its depth, so both ratios sit near 1,
/// and a quadratic term above 2.46 times the linear work at the limit (`2 / (1 - 3 / 16)`) fails the
/// count check.
const RATIO_LIMIT: f64 = 3.0;

/// A view's text and the nodes loading it builds.
struct View {
    text: String,
    nodes: usize,
}

/// A shape of view the element limit tests build, in as many elements and at as deep a level as a
/// test asks for.
#[derive(Clone, Copy, Debug)]
enum Shape {
    Siblings,
    MixedText,
}

impl Shape {
    fn view(self, elements: usize, depth: usize) -> View {
        match self {
            Shape::Siblings => View {
                text: siblings(elements, depth),
                nodes: elements,
            },
            Shape::MixedText => View {
                text: mixed_text(elements, depth),
                nodes: mixed_node_count(elements),
            },
        }
    }
}

/// Loads each view into a tree of its own, keeping all of them alive until the last is loaded, then
/// frees them one at a time.
fn load_and_free(loader: &Loader, name: &str, views: &[View]) {
    let mut sources = SourceMap::new();
    let loads: Vec<_> = views
        .iter()
        .map(|view| (sources.add(name, view.text.as_str()), view.nodes))
        .collect();
    let trees: Vec<_> = loads
        .into_iter()
        .map(|(file, nodes)| {
            let mut tree = UiTree::new();
            let root = loader.load(&mut tree, &sources, file).expect(name).root;
            assert_eq!(tree.len(), nodes, "{name}");
            (tree, root)
        })
        .collect();
    for (mut tree, root) in trees {
        tree.free(root);
        assert!(tree.is_empty(), "{name}");
    }
}

/// Compares the best of three alternating runs of `a` and `b`, and prints both views' ratio.
fn ratio_of(loader: &Loader, name: &str, a: &[View], b: &[View]) -> f64 {
    let ratio = best_time_ratio(
        3,
        || load_and_free(loader, name, a),
        || load_and_free(loader, name, b),
    );
    eprintln!("{name} ratio {ratio:.6}");
    ratio
}

// Linking children first took about 7 to 14 times as many instructions for deep views as for flat
// ones, which the depth check catches. The count check catches a parent's children costing work
// quadratic in their number: on main, one view of 4,096 siblings took 2.1 times the instructions of
// 16 views of 256, and mixed text 5.5. Both ratios are 1.00 now, so a limit of 3 allows for noise.
#[test]
fn a_view_at_the_element_limit_loads_in_linear_time() {
    let max = Limits::default().max_elements();
    assert_eq!(max % PIECES, 0, "the limit cuts into equal pieces");
    let loader = Loader::new(namespaces()).expect("registered types");
    for shape in [Shape::Siblings, Shape::MixedText] {
        let flat = [shape.view(max, FLAT)];
        let deep = [shape.view(max, DEEP)];
        let pieces: Vec<View> = (0..PIECES)
            .map(|_| shape.view(max / PIECES, FLAT))
            .collect();

        let by_depth = ratio_of(&loader, &format!("{shape:?} by depth"), &deep, &flat);
        let by_count = ratio_of(&loader, &format!("{shape:?} by count"), &flat, &pieces);

        assert!(by_depth < RATIO_LIMIT, "{shape:?} by depth {by_depth}");
        assert!(by_count < RATIO_LIMIT, "{shape:?} by count {by_count}");
    }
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

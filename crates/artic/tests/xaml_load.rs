// `artic::xaml::Loader` builds XAML views into a tree at run time, as the compiled path builds
// them, and reports their problems in the compiler's words.

#![cfg(feature = "xaml-runtime")]

use artic::controls::{Bold, Border, Run, StackPanel, TextBlock, TextElement};
use artic::core::Object;
use artic::core::tree::{NodeId, TreeKind, UiTree};
use artic::layout::geometry::{CornerRadius, Thickness};
use artic::view::{Diagnostics, LoadedView, SourceMap};
use artic::xaml::{Limits, Loader, NamespaceMap, namespaces};
use artic_diagnostics::escape_for_display;
use pretty_assertions::assert_eq;
use std::fs;
use std::path::Path;

/// The compiler's view fixtures, which the loader builds too.
const VIEWS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../artic-xaml-lang/tests/fixtures"
);

/// The parser's corpus, every file of which the loader reads without a panic.
const CORPUS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../artic-xaml/tests/fixtures");

/// A loader over artic's namespaces.
fn loader() -> Loader {
    Loader::new(namespaces()).expect("no duplicate types")
}

/// Loads `text` as the file `name` into `tree`, with the source map it renders against.
fn load_text(
    tree: &mut UiTree,
    name: &str,
    text: &str,
) -> (Result<LoadedView, Diagnostics>, SourceMap) {
    let mut sources = SourceMap::new();
    let file = sources.add(name, text);
    (loader().load(tree, &sources, file), sources)
}

/// Loads the view fixture `name` into `tree`.
fn load_view(tree: &mut UiTree, name: &str) -> (Result<LoadedView, Diagnostics>, SourceMap) {
    let text = fs::read_to_string(Path::new(VIEWS).join(name))
        .unwrap_or_else(|error| panic!("{name}: {error}"));
    load_text(tree, name, &text)
}

/// The view fixture `name`, which loads, built into `tree`.
fn loaded(tree: &mut UiTree, name: &str) -> LoadedView {
    let (result, sources) = load_view(tree, name);
    result.unwrap_or_else(|diagnostics| panic!("{name} loads:\n{}", diagnostics.render(&sources)))
}

/// The first line the diagnostics of `text` render, which fails to load as `view.xaml` and leaves
/// the tree empty.
fn first_error(text: &str) -> String {
    let mut tree = UiTree::new();
    let (result, sources) = load_text(&mut tree, "view.xaml", text);
    let rendered = result.expect_err(text).render(&sources);
    assert!(tree.is_empty(), "{text}");
    rendered.lines().next().expect("a diagnostic").to_owned()
}

/// The logical children of `node`.
fn children(tree: &UiTree, node: NodeId) -> Vec<NodeId> {
    tree.children(TreeKind::Logical, node).collect()
}

/// The node `id` as a `T`.
fn node<T: Object>(tree: &UiTree, id: NodeId) -> &T {
    tree.get_as::<T>(id).expect("a node of the expected type")
}

// A loader reads the URIs of the map it was given and no others, and one loader serves a failed
// load and then a good one, each leaving the nodes already in the tree.
#[test]
fn loader_reads_its_own_namespaces() {
    let mut map = NamespaceMap::new();
    map.alias("urn:app", &["artic_controls"]);
    let loader = Loader::new(map).expect("no duplicate types");
    let mut sources = SourceMap::new();
    let refused = sources.add("refused.xaml", r#"<Border xmlns="https://artic.rs/ui"/>"#);
    let aliased = sources.add("aliased.xaml", r#"<Border xmlns="urn:app"/>"#);
    let mut tree = UiTree::new();
    let earlier = tree.alloc(Box::new(Border::default()));

    let diagnostics = loader
        .load(&mut tree, &sources, refused)
        .expect_err("the map names no artic URI");
    let root = loader
        .load(&mut tree, &sources, aliased)
        .expect("the map's own URI")
        .root;

    let messages: Vec<&str> = diagnostics
        .iter()
        .map(|diagnostic| diagnostic.message.as_str())
        .collect();
    assert_eq!(messages, ["no namespace `https://artic.rs/ui`"]);
    assert!(tree.get_as::<Border>(root).is_some());
    assert!(tree.contains(earlier));
    assert_eq!(tree.len(), 2);
}

// A card loads with its padding, corner radius and text, the text a child of the border.
#[test]
fn border_loads_with_its_values() {
    let mut tree = UiTree::new();

    let root = loaded(&mut tree, "border.xaml").root;

    assert_card(&tree, root);
}

/// The card's border has the padding and corner radius of the fixture and holds its title.
fn assert_card(tree: &UiTree, root: NodeId) {
    let border = node::<Border>(tree, root);
    assert_eq!(border.padding.get(), Thickness::new(12.0, 8.0, 12.0, 8.0));
    assert_eq!(border.corner_radius.get(), CornerRadius::uniform(6.0));
    let [title] = children(tree, root)[..] else {
        panic!("one child")
    };
    let title = node::<TextBlock>(tree, title);
    assert_eq!(title.text.get(), "Welcome");
    assert_eq!(title.format.font_size.get(), 18.0);
}

// A file read into the caller's map builds the same card as its text.
#[test]
fn read_file_loads_the_card() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let path = dir.path().join("card.xaml");
    fs::copy(Path::new(VIEWS).join("border.xaml"), &path).expect("copy the card");
    let loader = loader();
    let mut sources = SourceMap::new();
    let mut tree = UiTree::new();

    let file = loader
        .read_file(&mut sources, &path)
        .expect("read the card");
    assert_eq!(sources.get(file).path(), path);
    let view = loader
        .load(&mut tree, &sources, file)
        .expect("load the card");
    assert_card(&tree, view.root);
}

// Reading a file keeps its text for the diagnostic when the load finds an unknown type.
#[test]
fn read_file_leaves_type_checks_to_the_load() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let path = dir.path().join("unknown.xaml");
    let text = r#"<Gizmo xmlns="https://artic.rs/ui"/>"#;
    fs::write(&path, text).expect("write the view");
    let loader = loader();
    let mut sources = SourceMap::new();
    let mut tree = UiTree::new();

    let file = loader
        .read_file(&mut sources, &path)
        .expect("read the view");
    let errors = loader
        .load(&mut tree, &sources, file)
        .expect_err("unknown type");

    assert_eq!(errors.len(), 1);
    let error = errors.iter().next().expect("one error");
    assert_eq!(error.message, "no type `Gizmo` in `https://artic.rs/ui`");
    assert_eq!(error.span.source, file);
    assert_eq!(sources.get(file).text(), text);
    assert!(tree.is_empty());
}

/// A failed read renders at the start of an empty source and leaves the earlier view intact.
fn assert_read_error(loader: &Loader, path: &Path, message: &str) {
    let mut sources = SourceMap::new();
    let earlier = sources.add("earlier.xaml", "kept");
    let mut tree = UiTree::new();
    let root = tree.alloc(Box::new(Border::default()));

    let errors = loader
        .read_file(&mut sources, path)
        .and_then(|file| loader.load(&mut tree, &sources, file))
        .expect_err("the file can't be read");

    assert_eq!(errors.len(), 1);
    let error = errors.iter().next().expect("one error");
    assert_eq!(error.message, message);
    assert_eq!((error.span.start, error.span.end), (0, 0));
    let source = sources.get(error.span.source);
    assert_eq!(source.path(), path);
    assert!(source.text().is_empty());
    let name = escape_for_display(&path.to_string_lossy()).into_owned();
    let expected = format!("{name}:1:1: error: {}", escape_for_display(message));
    assert_eq!(
        errors.render(&sources).lines().next(),
        Some(expected.as_str())
    );
    assert_eq!(sources.get(earlier).path(), Path::new("earlier.xaml"));
    assert_eq!(sources.get(earlier).text(), "kept");
    assert!(tree.contains(root));
    assert_eq!(tree.len(), 1);
}

// A missing file, a folder and invalid UTF-8 each report the underlying read error.
#[test]
fn read_file_reports_io_and_encoding_errors() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let loader = loader();
    let path = dir.path().join("view.xaml");
    for file in [path.as_path(), dir.path()] {
        let error = fs::read(file).expect_err("no readable file");
        assert_read_error(&loader, file, &format!("the view can't be read: {error}"));
    }

    fs::write(&path, [b'<', 0xff, b'>']).expect("write invalid UTF-8");
    let error = fs::read_to_string(&path).expect_err("invalid UTF-8");
    assert_read_error(&loader, &path, &format!("the view can't be read: {error}"));
}

// A file at the limit reads in full. An extra byte takes precedence over a decoding error.
#[test]
fn read_file_checks_size_before_utf8() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let path = dir.path().join("view.xaml");
    let loader = loader().with_limits(Limits::default().with_max_size(16));
    let mut sources = SourceMap::new();
    let text = "0123456789abcdef";
    fs::write(&path, text).expect("write 16 bytes");
    let file = loader.read_file(&mut sources, &path).expect("at the limit");
    assert_eq!(sources.get(file).text(), text);

    for over in ["0123456789abcdefg", "0123456789abcdeé", "0123456789abcdefé"] {
        fs::write(&path, over).expect("write more than 16 bytes");
        assert_read_error(
            &loader,
            &path,
            "the file is more than the limit of 16 bytes",
        );
    }
}

// A zero limit admits only an empty file. Removing the bound doesn't overflow the read count.
#[test]
fn read_file_handles_zero_and_unlimited_size() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let path = dir.path().join("view.xaml");
    let limits = Limits::default();
    let mut sources = SourceMap::new();
    let empty = loader().with_limits(limits.with_max_size(0));
    fs::write(&path, "").expect("write an empty file");
    let file = empty.read_file(&mut sources, &path).expect("empty file");
    assert!(sources.get(file).text().is_empty());
    fs::write(&path, "x").expect("write one byte");
    assert_read_error(&empty, &path, "the file is more than the limit of 0 bytes");

    let unlimited = loader().with_limits(limits.with_max_size(usize::MAX));
    let file = unlimited.read_file(&mut sources, &path).expect("no limit");
    assert_eq!(sources.get(file).text(), "x");
}

// Bool attributes set their values regardless of letter case.
#[test]
fn bool_values_load_in_any_letter_case() {
    let mut tree = UiTree::new();
    let text = r#"<Border xmlns="https://artic.rs/ui"
        IsEnabled="True" Focusable="TRUE" IsHitTestVisible="False"/>"#;
    let (result, sources) = load_text(&mut tree, "bool.xaml", text);
    let view = result.unwrap_or_else(|errors| panic!("{}", errors.render(&sources)));
    let interaction = &node::<Border>(&tree, view.root).interaction;

    assert!(interaction.is_enabled.get());
    assert!(interaction.focusable.get());
    assert!(!interaction.is_hit_test_visible.get());
}

// A panel's children load in document order, the nested border holding its own text.
#[test]
fn stack_panel_loads_its_children_in_order() {
    let mut tree = UiTree::new();

    let root = loaded(&mut tree, "stack_panel.xaml").root;

    assert_eq!(node::<StackPanel>(&tree, root).spacing.get(), 8.0);
    let [one, border, three] = children(&tree, root)[..] else {
        panic!("three children")
    };
    let [two] = children(&tree, border)[..] else {
        panic!("one child in the border")
    };
    assert_eq!(
        [one, two, three].map(|text| node::<TextBlock>(&tree, text).text.get()),
        ["One", "Two", "Three"]
    );
}

// The default namespace resolves each brush and its stops. Only the four nodes remain.
#[test]
fn brushes_resolve_in_the_default_namespace() {
    use artic::render::Brush;

    let mut tree = UiTree::new();
    let view = loaded(&mut tree, "values_objects.xaml");
    assert_eq!(tree.len(), 4);
    let [solid, linear, radial] = children(&tree, view.root)[..] else {
        panic!("three borders")
    };
    let background = |id| node::<Border>(&tree, id).background.get().unwrap();
    assert!(matches!(background(solid), Brush::Solid(_)));
    assert!(matches!(background(linear), Brush::Linear(brush) if brush.stops.len() == 2));
    assert!(matches!(background(radial), Brush::Radial(brush) if brush.opacity == 0.5));
}

// Each value source loads: a property element, an attached property, and text content wrapped in
// runs beside the written ones.
#[test]
fn loader_values_load_from_every_source() {
    let mut tree = UiTree::new();

    let root = loaded(&mut tree, "loader_values.xaml").root;

    assert_eq!(tree.attached(root, TextElement::FONT_SIZE), 20.0);
    let [border, block] = children(&tree, root)[..] else {
        panic!("two children")
    };
    assert_eq!(
        node::<Border>(&tree, border).layout.margin.get(),
        Thickness::new(8.0, 4.0, 8.0, 4.0)
    );
    let [hello, there, space, bold] = children(&tree, block)[..] else {
        panic!("four inlines")
    };
    assert_eq!(
        [hello, there, space].map(|run| node::<Run>(&tree, run).text.get()),
        ["Hello ", "there", " "]
    );
    let [world] = children(&tree, bold)[..] else {
        panic!("one run in the bold")
    };
    assert!(tree.get_as::<Bold>(bold).is_some());
    assert_eq!(node::<Run>(&tree, world).text.get(), "world");
}

// Each name of a view finds its element's node, in build order: children before their parent.
#[test]
fn names_find_their_nodes_in_build_order() {
    let mut tree = UiTree::new();

    let view = loaded(&mut tree, "names.xaml");

    let names: Vec<&str> = view.names.iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["empty", "Email", "Panel"]);
    let [empty, email] = children(&tree, view.root)[..] else {
        panic!("two children")
    };
    assert_eq!(view.names.get("Panel"), Some(view.root));
    assert!(tree.get_as::<StackPanel>(view.root).is_some());
    assert_eq!(view.names.get("empty"), Some(empty));
    assert!(tree.get_as::<StackPanel>(empty).is_some());
    assert_eq!(view.names.get("Email"), Some(email));
    assert!(tree.get_as::<TextBlock>(email).is_some());
}

// `x:Uid` and `x:DataType` are read and add nothing yet, and `x:FieldModifier` beside a name
// loads, the name finding its node.
#[test]
fn directives_without_a_run_time_meaning_load() {
    let text = r#"<StackPanel xmlns="https://artic.rs/ui" xmlns:x="https://artic.rs/markup" x:Uid="list" x:DataType="app::vm::List"><Border x:Name="card" x:FieldModifier="pub(crate)"/></StackPanel>"#;
    let mut tree = UiTree::new();

    let (result, sources) = load_text(&mut tree, "view.xaml", text);

    let view = result.unwrap_or_else(|diagnostics| panic!("{}", diagnostics.render(&sources)));
    let [card] = children(&tree, view.root)[..] else {
        panic!("one child")
    };
    assert_eq!(view.names.get("card"), Some(card));
    assert!(tree.get_as::<Border>(card).is_some());
}

// A name written twice is refused at its second use, in the checker's words.
#[test]
fn duplicate_name_is_refused() {
    let text = r#"<StackPanel xmlns="https://artic.rs/ui" xmlns:x="https://artic.rs/markup"><Border x:Name="card"/><Border x:Name="card"/></StackPanel>"#;
    let column = text.rfind(r#""card""#).expect("the second name") + 2;

    assert_eq!(
        first_error(text),
        format!("view.xaml:1:{column}: error: `card` names two elements")
    );
}

// `x:Class` is refused on an element other than the root, at its value.
#[test]
fn code_type_below_the_root_is_refused() {
    let text = r#"<StackPanel xmlns="https://artic.rs/ui" xmlns:x="https://artic.rs/markup"><Border x:Class="app::Card"/></StackPanel>"#;
    let column = text.find("app::Card").expect("the code type") + 1;

    assert_eq!(
        first_error(text),
        format!("view.xaml:1:{column}: error: only the root element can name the view's code type")
    );
}

// The Microsoft `x:` URI is refused with artic's own URI as the fix.
#[test]
fn microsoft_markup_uri_is_refused_with_artics() {
    let text = r#"<Border xmlns="https://artic.rs/ui" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml" x:Name="card"/>"#;
    let mut tree = UiTree::new();

    let (result, _) = load_text(&mut tree, "view.xaml", text);

    let diagnostics = result.expect_err("the Microsoft URI");
    let found: Vec<(&str, Option<&str>)> = diagnostics
        .iter()
        .map(|diagnostic| (diagnostic.message.as_str(), diagnostic.help.as_deref()))
        .collect();
    assert_eq!(
        found,
        [(
            "`http://schemas.microsoft.com/winfx/2006/xaml` isn't supported: artic's XAML language namespace has its own URI",
            Some(r#"use `xmlns:x="https://artic.rs/markup"`"#)
        )]
    );
    assert!(tree.is_empty());
}

// `x:Key` is refused until resources come.
#[test]
fn resource_key_is_refused() {
    let text =
        r#"<Border xmlns="https://artic.rs/ui" xmlns:x="https://artic.rs/markup" x:Key="card"/>"#;
    let column = text.find("x:Key").expect("the key") + 1;

    assert_eq!(
        first_error(text),
        format!("view.xaml:1:{column}: error: resources come with #111")
    );
}

// A view whose code type isn't linked into the app is reported at its `x:Class` value, and leaves
// the tree empty.
#[test]
fn unregistered_code_type_is_reported() {
    for (name, at, path) in [
        ("user_control.xaml", "2:85", "app::views::LoginView"),
        ("application.xaml", "2:85", "app::HelloApp"),
    ] {
        let mut tree = UiTree::new();

        let (result, sources) = load_view(&mut tree, name);

        let diagnostics = result.expect_err(name);
        let rendered = diagnostics.render(&sources);
        assert_eq!(
            rendered.lines().next(),
            Some(format!("{name}:{at}: error: this view names the code type `{path}`, which this load doesn't build").as_str()),
            "{rendered}"
        );
        assert_eq!(diagnostics.len(), 1, "{rendered}");
        assert!(tree.is_empty(), "{name}");
    }
}

// An unknown element, an unknown property and a refused value in one view come back together, in
// source order.
#[test]
fn three_errors_come_back_in_one_call() {
    let text = r#"<StackPanel xmlns="https://artic.rs/ui"><Gizmo/><TextBlock Glow="Red"/><Border Padding="wide"/></StackPanel>"#;
    let mut tree = UiTree::new();

    let (result, _) = load_text(&mut tree, "view.xaml", text);

    let diagnostics = result.expect_err("three errors");
    let reported: Vec<(&str, usize)> = diagnostics
        .iter()
        .map(|diagnostic| (diagnostic.message.as_str(), diagnostic.span.start))
        .collect();
    assert_eq!(
        reported,
        [
            (
                "no type `Gizmo` in `https://artic.rs/ui`",
                text.find("Gizmo").expect("the element")
            ),
            (
                "`TextBlock` has no property `Glow`",
                text.find("Glow").expect("the property")
            ),
            (
                r#"invalid Thickness 'wide': 'wide' is not a number; expected "4", "4,8" or "1,2,3,4""#,
                text.find("wide").expect("the value")
            ),
        ]
    );
    assert!(tree.is_empty());
}

// Every file of the parser's corpus loads or fails without a panic, and a failed load leaves the
// tree as it was.
#[test]
fn parser_corpus_loads_or_fails_cleanly() {
    insta::glob!(CORPUS, "**/*.xaml", |path| {
        let text =
            fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let mut tree = UiTree::new();
        let before = tree.alloc(Box::new(Border::default()));

        let (result, _) = load_text(&mut tree, &path.display().to_string(), &text);

        if result.is_err() {
            assert_eq!(
                (tree.len(), tree.contains(before)),
                (1, true),
                "{}",
                path.display()
            );
        }
    });
}

// The facade preserves the parser's summary when the markup contains one error over the cap.
#[test]
fn load_keeps_the_parser_error_summary() {
    let loader = loader().with_limits(artic::xaml::Limits::default().with_max_errors(1));
    let mut sources = SourceMap::new();
    let file = sources.add(
        "border.xaml",
        r#"<Border xmlns="https://artic.rs/ui" xml:space="bad"><Border xml:space="bad"/></Border>"#,
    );
    let mut tree = UiTree::new();
    let errors = loader.load(&mut tree, &sources, file).unwrap_err();
    let messages: Vec<_> = errors.iter().map(|error| error.message.as_str()).collect();
    assert_eq!(
        messages,
        [
            "`xml:space` must be `default` or `preserve`",
            "too many errors; parsing stopped after 1"
        ]
    );
    assert!(tree.is_empty());
}

// The parser's summary stays last when a later namespace was checked before an earlier value.
#[test]
fn load_preserves_the_order_of_capped_parse_errors() {
    let loader = loader().with_limits(artic::xaml::Limits::default().with_max_errors(2));
    let source =
        r#"<Border xmlns="https://artic.rs/ui" xml:space="bad" xmlns:xml="urn:sample" p:A="1"/>"#;
    let mut sources = SourceMap::new();
    let file = sources.add("order.xaml", source);
    let errors = loader.load(&mut UiTree::new(), &sources, file).unwrap_err();
    let messages: Vec<_> = errors.iter().map(|error| error.message.as_str()).collect();
    assert_eq!(
        messages,
        [
            "the `xml` prefix is reserved",
            "`xml:space` must be `default` or `preserve`",
            "too many errors; parsing stopped after 2"
        ]
    );
}

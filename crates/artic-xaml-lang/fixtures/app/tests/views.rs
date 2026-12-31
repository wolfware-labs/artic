// The fixture's compiled views, their named handles, and the trees the runtime loader builds.

use artic::UiType as _;
use artic::controls::{StackPanel, TextBlock, TextElement};
use artic::element::Surface;
use artic::layout::Thickness;
use artic::prelude::UiTree;
use artic::view::{SourceMap, TypeInfo};
use artic::xaml::Loader;
use artic_core::property::Precedence;
use artic_core::tree::{NodeId, TreeKind};
use artic_registry::{Registry, ValueError, ViewError};
use artic_xaml_compiler_fixture_app::views::app::FixtureApp;
use artic_xaml_compiler_fixture_app::views::login::{LoginView, login_view};
use artic_xaml_compiler_fixture_app::views::{card, docking, presets, statics, swatches};
use artic_xaml_compiler_fixture_app::{email, namespaces};
use artic_xaml_compiler_fixture_controls::{Gauge, WIDE};
use artic_xaml_compiler_fixture_docking::{Dock, Swatches};
use std::cell::Cell;
use std::path::Path;

// The view builds a border around a panel of two texts, with the markup's values.
#[test]
fn card_builds_its_tree() {
    let mut tree = UiTree::new();
    let view = card::build(&mut tree);
    assert_eq!(view.root.get(&tree).padding.get(), Thickness::uniform(8.0));
    assert_eq!(view.list.get(&tree).spacing.get(), 6.0);
    assert_eq!(view.title.get(&tree).text.get(), "Welcome");
    assert_eq!(view.title.get(&tree).format.font_size.get(), 18.0);
    assert_eq!(view.body.get(&tree).text.get(), "Signed in");
    assert!(!view.body.get(&tree).interaction.is_hit_test_visible.get());
}

// Local and inherited font sizes and the attached value match the compiled card.
#[test]
fn loaded_card_preserves_local_and_inherited_properties() {
    let mut sources = SourceMap::new();
    let file = sources.add("card.xaml", include_str!("../src/views/card.xaml"));
    let mut tree = UiTree::new();
    let loaded = Loader::new(namespaces())
        .unwrap()
        .load(&mut tree, &sources, file)
        .unwrap();
    let compiled = card::build(&mut tree);
    for (root, title, body) in [
        (compiled.root.id(), compiled.title.id(), compiled.body.id()),
        (
            loaded.root,
            loaded.names.get("title").unwrap(),
            loaded.names.get("body").unwrap(),
        ),
    ] {
        assert_eq!(TextElement::font_size(&tree, root), 16.0);
        for (node, size, source) in [
            (title, 18.0, Precedence::Local),
            (body, 16.0, Precedence::Inherited),
        ] {
            let font_size = &tree.get_as::<TextBlock>(node).unwrap().format.font_size;
            assert_eq!(font_size.get(), size);
            assert_eq!(font_size.effective_source(), source);
        }
    }
}

// A compiled card prints its named nodes identically across fresh and reused arenas.
#[test]
fn compiled_card_serialization_is_independent_of_the_arena() {
    let serialize = |tree: &mut UiTree| {
        let view = card::build(tree);
        let names = [
            ("list", view.list.id()),
            ("title", view.title.id()),
            ("body", view.body.id()),
        ];
        artic_test::serialize_tree(tree, view.root.id(), names)
    };

    let expected = serialize(&mut UiTree::new());
    assert_eq!(serialize(&mut UiTree::new()), expected);
    for name in [" #list", " #title", " #body"] {
        assert!(expected.lines().any(|line| line.ends_with(name)), "{name}");
    }
    assert!(!expected.contains("NodeId"));

    let mut reused = UiTree::new();
    let unrelated = [(); 4].map(|_| StackPanel::new().build(&mut reused));
    for node in unrelated {
        reused.free(node.id());
    }
    assert_eq!(serialize(&mut reused), expected);
}

// The handles are the root's child and that child's children, in document order.
#[test]
fn handles_are_the_named_nodes() {
    let mut tree = UiTree::new();
    let view = card::build(&mut tree);
    let children = |node| tree.children(TreeKind::Logical, node).collect::<Vec<_>>();
    assert_eq!(children(view.root.id()), [view.list.id()]);
    assert_eq!(children(view.list.id()), [view.title.id(), view.body.id()]);
}

// The build script's `compile_dir` sets `ARTIC_VIEWS_DIR` to the folder it compiled, so the app
// can find its views' sources at run time.
#[test]
fn views_dir_names_the_compiled_folder() {
    let dir = option_env!("ARTIC_VIEWS_DIR").map(Path::new);
    assert_eq!(
        dir,
        Some(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("src/views")
                .as_path()
        )
    );
}

// `create` puts the code type at the root of the tree, with the view's root content as its only
// child, the root's attributes set on it, and its own fields at their defaults.
#[test]
fn build_returns_code_type_root() {
    let mut tree = UiTree::new();

    let login = LoginView::create(&mut tree);

    let children = tree
        .children(TreeKind::Logical, login.id())
        .collect::<Vec<_>>();
    assert_eq!(tree.parent(TreeKind::Logical, login.id()), None);
    assert_eq!(children.len(), 1);
    assert_eq!(
        login.get(&tree).layout.margin.get(),
        Thickness::uniform(16.0)
    );
    assert_eq!(login.get(&tree).attempts, 0);
}

// An app that calls `hot_reload!` before `create` gets the same view with the facade's hot reload
// on, as in a workspace build, where the service loads it from the compiled folder, and off, as in
// this crate's own build, where the call does nothing and the view builds compiled. The callback
// counts through a thread-local, not a capture: with the feature off it isn't compiled, so a
// captured variable would warn as unused.
#[test]
fn create_after_hot_reload_builds_the_same_view() {
    thread_local! {
        static RELOADS: Cell<u32> = const { Cell::new(0) };
    }
    let mut tree = UiTree::new();
    artic::xaml::hot_reload!(namespaces(), |_tree, _reload| RELOADS
        .with(|count| count.set(count.get() + 1)));

    let login = LoginView::create(&mut tree);

    assert_eq!(tree.len(), 5);
    assert_eq!(tree.children(TreeKind::Logical, login.id()).count(), 1);
    assert_eq!(
        login.get(&tree).layout.margin.get(),
        Thickness::uniform(16.0)
    );
    assert_eq!(email(login.get(&tree)).get(&tree).text.get(), "Email");
    assert_eq!(
        RELOADS.with(Cell::get),
        0,
        "the view loads, so nothing is reported"
    );
}

// The code type's handles are the panel's children, in document order, with the markup's text:
// one reached from another module through its `pub(crate)` field, one through the code type's
// own module, and one `pub` field named by a keyword.
#[test]
fn code_type_handles_are_the_named_nodes() {
    let mut tree = UiTree::new();
    let login = LoginView::create(&mut tree);
    let view = login.get(&tree);
    let (email, status, kind) = (email(view), view.status(), view.ui.r#type);

    let panel = tree
        .children(TreeKind::Logical, login.id())
        .next()
        .expect("the root's content");
    let named = tree.children(TreeKind::Logical, panel).collect::<Vec<_>>();
    assert_eq!(named, [email.id(), status.id(), kind.id()]);
    assert_eq!(email.get(&tree).text.get(), "Email");
    assert_eq!(status.get(&tree).text.get(), "Signed out");
    assert_eq!(kind.get(&tree).text.get(), "Sign in");
}

/// The login view's built panel and its named nodes, by raw field name as `from_nodes` looks
/// them up, from a fresh `create`.
fn login_nodes(tree: &mut UiTree) -> (NodeId, [(&'static str, NodeId); 3]) {
    let login = LoginView::create(tree);
    let view = login.get(tree);
    let names = [
        ("email", email(view).id()),
        ("status", view.status().id()),
        ("r#type", view.ui.r#type.id()),
    ];
    let panel = tree
        .children(TreeKind::Logical, login.id())
        .next()
        .expect("the root's content");
    (panel, names)
}

/// The node `names` gives `field`, as a loader's lookup finds it.
fn named(names: &[(&str, NodeId)], field: &str) -> Option<NodeId> {
    names
        .iter()
        .find(|(name, _)| *name == field)
        .map(|(_, node)| *node)
}

// `from_nodes` fills the view with the node each field's raw name finds.
#[test]
fn from_nodes_fills_every_field() {
    let mut tree = UiTree::new();
    let (_, names) = login_nodes(&mut tree);
    let lookup = |field: &str| named(&names, field);

    let view = login_view::View::from_nodes(&tree, &lookup).expect("every name is found");

    assert_eq!(view.r#type.id(), names[2].1);
    assert_eq!(view.r#type.get(&tree).text.get(), "Sign in");
}

// `from_nodes` reports a field no node is named for, and only that one.
#[test]
fn from_nodes_reports_a_missing_name() {
    let mut tree = UiTree::new();
    let (_, names) = login_nodes(&mut tree);
    let lookup = |field: &str| named(&names[..1], field).or(named(&names[2..], field));

    let errors = login_view::View::from_nodes(&tree, &lookup).expect_err("status is missing");

    assert_eq!(errors, [ViewError::Missing { field: "status" }]);
}

// `from_nodes` reports a named node that isn't of its field's type, naming the type it takes.
#[test]
fn from_nodes_reports_a_node_of_another_type() {
    let mut tree = UiTree::new();
    let (panel, names) = login_nodes(&mut tree);
    assert!(tree.get_as::<StackPanel>(panel).is_some());
    let lookup = |field: &str| match field {
        "email" => Some(panel),
        _ => named(&names, field),
    };

    let errors = login_view::View::from_nodes(&tree, &lookup).expect_err("email isn't a text");

    assert_eq!(
        errors,
        [ViewError::WrongType {
            field: "email",
            expected: "TextBlock",
        }]
    );
}

// A field named by a keyword is looked up by its raw name, never by the name as written.
#[test]
fn from_nodes_looks_up_the_raw_name() {
    let mut tree = UiTree::new();
    let (_, names) = login_nodes(&mut tree);
    let lookup = |field: &str| match field {
        "type" => Some(names[2].1),
        _ => named(&names[..2], field),
    };

    let errors =
        login_view::View::from_nodes(&tree, &lookup).expect_err("the raw name finds nothing");

    assert_eq!(errors, [ViewError::Missing { field: "r#type" }]);
}

// The registry knows the code type by the path that defines it, and can't create it from markup.
#[test]
fn code_type_has_no_new() {
    let registry = Registry::from_link_time().expect("no duplicate types");

    let info = registry
        .type_by_rust_path("artic_xaml_compiler_fixture_app::views::login::LoginView")
        .expect("registered");

    assert!(info.new.is_none());
}

// The registry builds the code type from its view's named nodes, found by raw field name, with its
// own fields at their defaults, as a runtime loader does.
#[test]
fn code_type_builds_from_its_view() {
    let registry = Registry::from_link_time().expect("no duplicate types");
    let info = registry
        .type_by_rust_path("artic_xaml_compiler_fixture_app::views::login::LoginView")
        .expect("registered");
    let from_view = info.from_view.expect("the access feature is on");
    let mut tree = UiTree::new();
    let (_, names) = login_nodes(&mut tree);

    let built = from_view(&mut tree, &|field| named(&names, field)).expect("every name is found");

    let login = tree.get_as::<LoginView>(built).expect("a login view");
    assert_eq!(login.ui.r#type.id(), names[2].1);
    assert_eq!(login.attempts, 0);
}

// An untyped load highlights the declared code type and leaves the tree empty.
#[test]
fn load_refuses_a_view_with_a_code_type() {
    let loader = Loader::new(namespaces()).unwrap();
    let source = include_str!("../src/views/login.xaml");
    let mut sources = SourceMap::new();
    let file = sources.add("login.xaml", source);
    let mut tree = UiTree::new();

    let errors = loader
        .load(&mut tree, &sources, file)
        .expect_err("no code type requested");
    assert_eq!(errors.len(), 1);
    let error = errors.iter().next().unwrap();
    let path = LoginView::TYPE_INFO.rust_path;
    assert_eq!(
        error.message,
        format!("this view names the code type `{path}`, which this load doesn't build")
    );
    assert_eq!(&source[error.span.start..error.span.end], path);
    assert!(tree.is_empty());
}

// A wrong code type comes back with the root and property problems in source order.
#[test]
fn code_type_refusal_includes_every_checker_problem() {
    let loader = Loader::new(namespaces()).unwrap();
    let mut sources = SourceMap::new();
    let source = r#"<Border xmlns="https://artic.rs/ui" xmlns:x="https://artic.rs/markup"
        x:Class="app::Other" UnknownRoot="1"><TextBlock UnknownChild="2"/></Border>"#;
    let file = sources.add("border.xaml", source);
    let mut tree = UiTree::new();

    let errors = loader
        .load_as::<LoginView>(&mut tree, &sources, file)
        .unwrap_err();

    let mismatch = format!(
        "this view names the code type `app::Other`, not `{}`",
        LoginView::TYPE_INFO.rust_path
    );
    let problems: Vec<_> = errors
        .iter()
        .map(|error| {
            (
                error.message.as_str(),
                &source[error.span.start..error.span.end],
            )
        })
        .collect();
    assert_eq!(
        problems,
        [
            (
                "`Border` can't be the root of a view with a code type",
                source
            ),
            (mismatch.as_str(), "app::Other"),
            ("`Border` has no property `UnknownRoot`", "UnknownRoot"),
            ("`TextBlock` has no property `UnknownChild`", "UnknownChild"),
        ]
    );
    assert!(tree.is_empty());
}

// A zero diagnostic cap still reports failure at the first omitted problem.
#[test]
fn load_as_with_zero_errors_reports_failure_at_the_first_location() {
    let loader = Loader::new(namespaces())
        .unwrap()
        .with_limits(artic::xaml::Limits::default().with_max_errors(0));
    let mut sources = SourceMap::new();
    let source = r#"<Border xmlns="https://artic.rs/ui"/>"#;
    let file = sources.add("border.xaml", source);
    let mut tree = UiTree::new();
    let errors = loader
        .load_as::<LoginView>(&mut tree, &sources, file)
        .unwrap_err();
    assert_eq!(errors.len(), 1);
    let note = errors.iter().next().unwrap();
    assert_eq!(note.message, "1 more problem not shown");
    assert_eq!(note.span.start, source.find("Border").unwrap());
    assert!(errors.has_errors());
    assert!(tree.is_empty());
}

/// Loads a panel whose spacing names `path`, returning the value or every rendered diagnostic.
fn load_spacing(loader: &Loader, path: &str) -> Result<f32, String> {
    let mut sources = SourceMap::new();
    let file = sources.add(
        "panel.xaml",
        format!(
            r#"<StackPanel xmlns="https://artic.rs/ui" xmlns:x="https://artic.rs/markup"
                Spacing="{{x:Static {path}}}"/>"#
        ),
    );
    let mut tree = UiTree::new();
    let loaded = loader
        .load(&mut tree, &sources, file)
        .map_err(|errors| errors.render(&sources))?;
    let panel = tree.get_as::<StackPanel>(loaded.root).expect("the root");
    Ok(panel.spacing.get())
}

// The facade's attribute registers an item from the app itself for files loaded at run time.
#[test]
fn a_static_item_from_the_app_loads_through_the_facade() {
    let loader = Loader::new(namespaces()).expect("no duplicate types or items");
    assert_eq!(
        load_spacing(&loader, "artic_xaml_compiler_fixture_app::GAP"),
        Ok(12.0)
    );
}

// The public loader admits exposed items and reports hidden ones exactly like unknown ones.
#[test]
fn only_exposed_static_items_load_at_run_time() {
    let loader = Loader::new(namespaces()).expect("no duplicate types or items");
    let load = |name: &str| {
        load_spacing(
            &loader,
            &format!("artic_xaml_compiler_fixture_controls::{name}"),
        )
    };
    assert_eq!(load("WIDE"), Ok(36.0));
    let hidden = load("PRIVATE").expect_err("no exposure");
    let unknown = load("MISSING").expect_err("no such item");
    assert_eq!(hidden.replace("PRIVATE", "MISSING"), unknown);
    assert!(unknown.contains("unknown static item"), "{unknown}");
    assert!(unknown.contains("`#[ui_static(expose)]`"), "{unknown}");
    assert!(
        unknown.contains(
            "its crate must be linked where the view is read: name the crate once with \
             `use <crate> as _;` in the app for a file it loads"
        ),
        "{unknown}"
    );
}

// Clearing a local static value restores the grouped property's style value.
#[test]
fn clearing_a_grouped_static_value_reveals_the_style() {
    let mut tree = UiTree::new();
    let gauge = statics::build(&mut tree).root;
    let minimum = Gauge::TYPE_INFO
        .property("Minimum")
        .unwrap()
        .info
        .access
        .unwrap();
    (minimum.set_text)(&mut tree, gauge.id(), "12", Precedence::StyleSetter).unwrap();
    assert!(matches!(
        (minimum.set_text)(&mut tree, gauge.id(), "wide", Precedence::Local),
        Err(ValueError::Parse {
            expected: "f32",
            ..
        })
    ));
    assert_eq!(gauge.get(&tree).scale.minimum.get(), WIDE);
    (minimum.clear)(&mut tree, gauge.id(), Precedence::Local).unwrap();
    assert_eq!(gauge.get(&tree).scale.minimum.get(), 12.0);
}

// The loader sets the root code type, its values, and the named handles of the login view.
#[test]
fn loaded_login_builds_its_code_type() {
    let loader = Loader::new(namespaces()).expect("no duplicate types");
    let mut sources = SourceMap::new();
    let file = sources.add("login.xaml", include_str!("../src/views/login.xaml"));
    let mut tree = UiTree::new();

    let loaded = loader
        .load_as::<LoginView>(&mut tree, &sources, file)
        .unwrap_or_else(|diagnostics| {
            panic!("login.xaml loads:\n{}", diagnostics.render(&sources))
        });

    let code_type: Option<&'static TypeInfo> = loaded.code_type;
    assert!(code_type.is_some_and(|info| std::ptr::eq(info, LoginView::TYPE_INFO)));
    let login = tree
        .get_as::<LoginView>(loaded.root)
        .expect("the code type at the root");
    assert_eq!(login.layout.margin.get(), Thickness::uniform(16.0));
    assert_eq!(login.attempts, 0);
    assert_eq!(loaded.names.get("email"), Some(email(login).id()));
    assert_eq!(loaded.names.get("status"), Some(login.status().id()));
    assert_eq!(loaded.names.get("type"), Some(login.ui.r#type.id()));
}

// A code type on an Application is one by kind, so App::new takes its `create`, and it builds with
// the surface as its child in both trees.
#[test]
fn app_accepts_a_code_type() {
    let _ = artic::App::new(FixtureApp::create);
    let mut tree = UiTree::new();

    let app = FixtureApp::create(&mut tree);

    for kind in TreeKind::ALL {
        let children: Vec<_> = tree.children(kind, app.id()).collect();
        assert_eq!(children.len(), 1);
        assert!(tree.get_as::<Surface>(children[0]).is_some());
    }
}

// Attached properties written as attributes and as property elements are set on their nodes once
// built: each child's slot, and the font size the dock passes down to its texts.
#[test]
fn attached_properties_are_set_on_their_nodes() {
    let mut tree = UiTree::new();
    let view = docking::build(&mut tree);

    assert_eq!(Dock::slot(&tree, view.top), 1);
    assert_eq!(Dock::slot(&tree, view.rest), 2);
    assert_eq!(TextElement::font_size(&tree, view.root), 16.0);
    assert_eq!(view.top.get(&tree).format.font_size.get(), 16.0);
}

// The compiled node keeps both brushes and the gradient's own stop in written order.
#[test]
fn node_values_are_built_in_order() {
    use artic::render::{Brush, Color, GradientStop, LinearGradientBrush};

    let mut tree = UiTree::new();
    let view = swatches::build(&mut tree);

    let gradient = LinearGradientBrush {
        stops: [GradientStop::new(0.25, Color::rgb(255, 0, 0))].into(),
        ..LinearGradientBrush::default()
    };
    assert_eq!(
        view.root.get(&tree).brushes,
        [Brush::from(Color::rgb(0, 0, 255)), Brush::from(gradient)]
    );
}

// The loader fills the node and its nested gradient just as the compiled builder does.
#[test]
fn loaded_node_values_match_the_compiled_ones() {
    let loader = Loader::new(namespaces()).expect("no duplicate types");
    let mut sources = SourceMap::new();
    let file = sources.add("swatches.xaml", include_str!("../src/views/swatches.xaml"));
    let mut tree = UiTree::new();
    let compiled = swatches::build(&mut tree);

    let loaded = loader
        .load(&mut tree, &sources, file)
        .unwrap_or_else(|diagnostics| {
            panic!("swatches.xaml loads:\n{}", diagnostics.render(&sources))
        });

    let node = tree.get_as::<Swatches>(loaded.root).expect("swatches");
    assert_eq!(node.brushes, compiled.root.get(&tree).brushes);
}

// Both back ends replace the default brush, and only the checker reports a third brush.
#[test]
fn markup_replaces_the_default_brush() {
    use artic::render::{Brush, Color};

    let loader = Loader::new(namespaces()).expect("no duplicate types");
    let source = include_str!("../src/views/presets.xaml");
    let mut sources = SourceMap::new();
    let file = sources.add("presets.xaml", source);
    let mut tree = UiTree::new();
    let compiled = presets::build(&mut tree);
    let expected = compiled.root.get(&tree).preset.get().brushes;
    assert_eq!(
        expected,
        [
            Brush::from(Color::rgb(255, 0, 0)),
            Brush::from(Color::rgb(0, 0, 255))
        ]
    );

    let loaded = loader
        .load(&mut tree, &sources, file)
        .unwrap_or_else(|errors| panic!("presets.xaml loads:\n{}", errors.render(&sources)));
    let node = tree.get_as::<Swatches>(loaded.root).expect("swatches");
    assert_eq!(node.preset.get().brushes, expected);

    let extra = source.replace(
        "</Shades>",
        r##"<ui:SolidColorBrush Color="#FFFFFF"/></Shades>"##,
    );
    let file = sources.add("extra.xaml", extra);
    let errors = loader
        .load(&mut tree, &sources, file)
        .expect_err("one brush too many");
    assert_eq!(errors.len(), 1);
    assert_eq!(
        errors.iter().next().unwrap().message,
        "`Shades` holds more than 2 items"
    );
}

// The compiler writes optional fields and converts each brush to the collection's item type.
#[test]
fn palette_fields_and_brush_items_are_concrete() {
    use artic::render::{Brush, Color, GradientStop};

    let mut tree = UiTree::new();
    let view = docking::build(&mut tree);
    let palette = view.root.get(&tree).palette.get();
    assert_eq!(palette.revision(), 0);
    assert_eq!(palette.weight, Some(0.75));
    assert_eq!(palette.tint, None);
    assert_eq!(palette.accent, Some(Brush::from(Color::rgb(255, 0, 0))));
    let [solid, radial, Brush::Linear(linear)] = &palette.items[..] else {
        panic!("three brushes ending in a linear gradient")
    };
    assert_eq!(*solid, Brush::from(Color::rgb(0, 0, 255)));
    assert!(matches!(radial, Brush::Radial(brush) if brush.opacity == 0.5));
    assert_eq!(
        &*linear.stops,
        &[
            GradientStop::new(0.25, Color::rgb(255, 0, 0)),
            GradientStop::new(0.75, Color::rgb(0, 0, 255)),
        ]
    );
}

use artic::controls::Grid;
use artic::view::{Diagnostics, LoadedView, SourceMap};
use artic::xaml::Loader;
use artic::{NodeId, UiTree};
use artic_registry::Registry;
use artic_test::serialize_tree;
use artic_xaml_compiler_fixture_app::views::{
    app::FixtureApp, card, docking, login::LoginView, null_root::NullRootView, presets, statics,
    swatches, values,
};
use artic_xaml_compiler_fixture_app::{email, namespaces};
use artic_xaml_conformance::{APP_VIEWS, Built, CASES, Case, Compiled};
use similar::TextDiff;
use std::collections::{HashMap, HashSet};

/// Pairs a fixture app view's source with its compiled builder.
macro_rules! app_view {
    ($file:literal, $build:expr) => {
        app_view!($file, Loader::load, $build)
    };
    ($file:literal, $load:path, $build:expr) => {
        Case {
            path: concat!("artic-xaml-lang/fixtures/app/src/views/", $file),
            source: include_str!(concat!("../../app/src/views/", $file)),
            compiled: Compiled::Built($build),
            load: $load,
        }
    };
}

/// The views that the fixture app builds with its own code types and named handles.
const APP: &[Case] = &[
    app_view!("app.xaml", Loader::load_as::<FixtureApp>, |tree| Built {
        root: FixtureApp::create(tree).id(),
        names: vec![],
    }),
    app_view!("card.xaml", |tree| {
        let view = card::build(tree);
        Built {
            root: view.root.id(),
            names: vec![
                ("list", view.list.id()),
                ("title", view.title.id()),
                ("body", view.body.id()),
            ],
        }
    }),
    app_view!("docking.xaml", |tree| {
        let view = docking::build(tree);
        Built {
            root: view.root.id(),
            names: vec![("top", view.top.id()), ("rest", view.rest.id())],
        }
    }),
    app_view!("login.xaml", Loader::load_as::<LoginView>, |tree| {
        let root = LoginView::create(tree);
        let view = root.get(tree);
        Built {
            root: root.id(),
            names: vec![
                ("email", email(view).id()),
                ("status", view.status().id()),
                ("type", view.ui.r#type.id()),
            ],
        }
    }),
    app_view!("null_root.xaml", Loader::load_as::<NullRootView>, |tree| {
        Built {
            root: NullRootView::create(tree).id(),
            names: vec![],
        }
    }),
    app_view!("presets.xaml", |tree| Built {
        root: presets::build(tree).root.id(),
        names: vec![],
    }),
    app_view!("statics.xaml", |tree| Built {
        root: statics::build(tree).root.id(),
        names: vec![],
    }),
    app_view!("swatches.xaml", |tree| Built {
        root: swatches::build(tree).root.id(),
        names: vec![],
    }),
    app_view!("values.xaml", |tree| {
        let view = values::build(tree);
        Built {
            root: view.root.id(),
            names: vec![("label", view.label.id())],
        }
    }),
];

/// Lists each parser or compiler fixture that must build through both back ends.
const RESOLVES: &[&str] = &[
    "artic-xaml/tests/fixtures/valid/attribute/bool_letter_case.xaml",
    "artic-xaml/tests/fixtures/valid/attribute/normalized_value.xaml",
    "artic-xaml/tests/fixtures/valid/primitives/bool_primitive.xaml",
    "artic-xaml/tests/fixtures/valid/property-element/bool_element_text.xaml",
    "artic-xaml/tests/fixtures/valid/text/entities_and_cdata.xaml",
    "artic-xaml/tests/fixtures/valid/whitespace/between_elements.xaml",
    "artic-xaml/tests/fixtures/valid/whitespace/mixed_content.xaml",
    "artic-xaml/tests/fixtures/valid/whitespace/non_breaking_space.xaml",
    "artic-xaml/tests/fixtures/valid/whitespace/trim_and_collapse.xaml",
    "artic-xaml-lang/tests/fixtures/border.xaml",
    "artic-xaml-lang/tests/fixtures/canvas.xaml",
    "artic-xaml-lang/tests/fixtures/dock_panel.xaml",
    "artic-xaml-lang/tests/fixtures/grid.xaml",
    "artic-xaml-lang/tests/fixtures/grid_forms.xaml",
    "artic-xaml-lang/tests/fixtures/loader_values.xaml",
    "artic-xaml-lang/tests/fixtures/names.xaml",
    "artic-xaml-lang/tests/fixtures/stack_panel.xaml",
    "artic-xaml-lang/tests/fixtures/uniform_grid.xaml",
    "artic-xaml-lang/tests/fixtures/values_objects.xaml",
    "artic-xaml-lang/tests/fixtures/wrap_panel.xaml",
];

/// The diagnostic for an untyped load of a view that declares a code type.
const CODE_TYPE_REFUSAL: &str = "which this load doesn't build";

/// The reason a fixture that names an unlinked code type needs an exception.
const FOREIGN_CODE_TYPE: &str = concat!(
    "names a code type no linked crate declares; ",
    "code types are compared through the fixture app's rows"
);
/// Lists each fixture with an unlinked code type and the reason it needs an exception.
const SKIPS: &[(&str, &str)] = &[
    (
        "artic-xaml/tests/fixtures/valid/directives/all.xaml",
        FOREIGN_CODE_TYPE,
    ),
    (
        "artic-xaml/tests/fixtures/valid/example/login_view.xaml",
        FOREIGN_CODE_TYPE,
    ),
    (
        "artic-xaml-lang/tests/fixtures/application.xaml",
        FOREIGN_CODE_TYPE,
    ),
    (
        "artic-xaml-lang/tests/fixtures/user_control.xaml",
        FOREIGN_CODE_TYPE,
    ),
];

/// Reports all fixture mismatches together with their count.
fn assert_matches(problems: Vec<String>) {
    assert!(
        problems.is_empty(),
        "{} fixture mismatches:\n{}",
        problems.len(),
        problems.join("\n\n")
    );
}

/// Creates a loader with the fixture app's linked controls and namespace aliases.
fn loader() -> Loader {
    Loader::new(namespaces()).expect("unique linked types")
}

/// Loads a case into the supplied tree and retains the source map for its diagnostics.
fn load(
    loader: &Loader,
    case: &Case,
    tree: &mut UiTree,
) -> (SourceMap, Result<LoadedView, Diagnostics>) {
    let mut sources = SourceMap::new();
    let file = sources.add(case.path, case.source);
    let loaded = (case.load)(loader, tree, &sources, file);
    (sources, loaded)
}

/// Recognizes the loader's refusal to build a declared code type in an untyped load.
fn is_code_type_refusal(message: &str) -> bool {
    message.ends_with(CODE_TYPE_REFUSAL)
}

/// Removes only the loader's first refusal of the view's code type.
fn without_code_type_error(errors: Diagnostics) -> Diagnostics {
    let mut remaining = Diagnostics::new();
    let mut errors = errors.into_iter();
    for error in errors.by_ref() {
        if is_code_type_refusal(&error.message) {
            break;
        }
        remaining.push(error);
    }
    remaining.extend(errors);
    remaining
}

/// Compares loader errors with the compiler's diagnostics for refused fixtures and with
/// an empty report for `CodeType` fixtures.
fn diagnostic_problems(loader: &Loader, cases: &[Case], skips: &[(&str, &str)]) -> Vec<String> {
    let mut problems = Vec::new();
    for case in cases {
        let compiled = match case.compiled {
            Compiled::Refused(text) => text,
            Compiled::CodeType => "",
            Compiled::Built(_) => continue,
        };
        let (sources, outcome) = load(loader, case, &mut UiTree::new());
        let loaded = match outcome {
            Ok(_) => String::from("built a tree"),
            Err(errors) => {
                let errors = if skips.iter().any(|&(path, _)| path == case.path) {
                    without_code_type_error(errors)
                } else {
                    errors
                };
                let rendered = errors.render(&sources);
                if rendered == compiled {
                    continue;
                }
                rendered
            }
        };
        problems.push(format!(
            "{}\ncompiled:\n{compiled}\nloaded:\n{loaded}",
            case.path
        ));
    }
    problems
}

/// Reports differing compiled and loaded trees or a loader refusal for a compiled view.
fn tree_problems(loader: &Loader, cases: &[Case]) -> Vec<String> {
    let mut problems = Vec::new();
    for case in cases {
        let Compiled::Built(build) = case.compiled else {
            continue;
        };
        let mut compiled_tree = UiTree::new();
        let built = build(&mut compiled_tree);
        let compiled = serialize_tree(&compiled_tree, built.root, built.names);

        let mut loaded_tree = UiTree::new();
        let (sources, outcome) = load(loader, case, &mut loaded_tree);
        let view = match outcome {
            Ok(view) => view,
            Err(errors) => {
                let loaded = errors.render(&sources);
                problems.push(format!(
                    "{}\ncompiled:\n{compiled}\nloaded:\n{loaded}",
                    case.path
                ));
                continue;
            }
        };
        let loaded = serialize_tree(&loaded_tree, view.root, view.names.iter());
        if compiled != loaded {
            let diff = TextDiff::from_lines(&compiled, &loaded);
            problems.push(format!(
                "{}\n{}",
                case.path,
                diff.unified_diff()
                    .context_radius(3)
                    .header("compiled", "loaded")
            ));
        }
    }
    problems
}

/// Reports skips that no longer need an exception for a view with a code type.
fn skip_problems(loader: &Loader, cases: &[Case], skips: &[(&str, &str)]) -> Vec<String> {
    let registry = Registry::from_link_time().expect("unique linked types");
    let mut problems = Vec::new();
    for &(path, _) in skips {
        let Some(case) = cases.iter().find(|case| case.path == path) else {
            continue;
        };
        let (sources, outcome) = load(loader, case, &mut UiTree::new());
        let Err(errors) = outcome else {
            problems.push(format!("{path}: builds now; remove its SKIPS entry"));
            continue;
        };
        let rendered = errors.render(&sources);
        if let Some(refusal) = errors
            .iter()
            .find(|error| is_code_type_refusal(&error.message))
        {
            let code_type = &case.source[refusal.span.start..refusal.span.end];
            if registry.type_by_rust_path(code_type).is_some() {
                problems.push(format!(
                    "{path}: its code type is linked now; remove its SKIPS entry"
                ));
            }
        } else {
            problems.push(format!(
                "{path}: no longer fails for its SKIPS reason; remove the entry"
            ));
        }
        if matches!(case.compiled, Compiled::Refused(text) if text == rendered) {
            problems.push(format!(
                "{path}: both back ends agree now; remove its SKIPS entry"
            ));
        }
    }
    problems
}

/// Checks fixture expectations and the rows for views built by the fixture app.
fn list_problems(
    cases: &[Case],
    app: &[Case],
    resolves: &[&str],
    skips: &[(&str, &str)],
    app_views: &[&str],
) -> Vec<String> {
    let mut problems = Vec::new();
    let mut listed = HashSet::new();
    for &path in resolves.iter().chain(skips.iter().map(|(path, _)| path)) {
        if !listed.insert(path) {
            problems.push(format!("{path}: remove the duplicate list entry"));
        }
        if !cases.iter().any(|case| case.path == path) {
            problems.push(format!("{path}: remove the entry for the missing fixture"));
        }
    }
    for &(path, reason) in skips {
        if reason.trim().is_empty() {
            problems.push(format!("{path}: add a reason to its SKIPS entry"));
        }
    }
    for case in cases {
        let path = case.path;
        if resolves.contains(&path) {
            if !matches!(case.compiled, Compiled::Built(_)) {
                problems.push(format!("{path}: listed in RESOLVES but did not build"));
            }
        } else if matches!(case.compiled, Compiled::Built(_)) {
            problems.push(format!("{path}: add {path:?} to RESOLVES"));
        } else if matches!(case.compiled, Compiled::CodeType) && !listed.contains(path) {
            problems.push(format!("{path}: add ({path:?}, reason) to SKIPS"));
        }
    }
    let mut missing: HashSet<_> = app_views.iter().copied().collect();
    for case in app {
        if !missing.remove(case.path) {
            problems.push(format!("{}: stale or duplicate APP row", case.path));
        }
    }
    for &path in app_views {
        if missing.contains(path) {
            problems.push(format!("{path}: add an APP row"));
        }
    }
    problems
}

// Every failing fixture gives the same diagnostics, with the same spans, through both back ends.
#[test]
fn fixtures_fail_the_same_way_both_ways() {
    assert_matches(diagnostic_problems(&loader(), CASES, SKIPS));
}

/// Looks up a fixture by the last part of its path.
fn fixture<'a>(cases: &'a [Case], path: &str) -> &'a Case {
    cases
        .iter()
        .find(|case| case.path.ends_with(path))
        .expect(path)
}

/// Loads a view into the tree and reports the fixture path on failure.
fn load_view(case: &Case, tree: &mut UiTree) -> LoadedView {
    let (_, loaded) = load(&loader(), case, tree);
    loaded.expect(case.path)
}

/// Loads an app fixture and prints its tree with each property's effective source.
fn render_app_view(path: &str) -> String {
    let case = fixture(APP, path);
    let mut tree = UiTree::new();
    let view = load_view(case, &mut tree);
    serialize_tree(&tree, view.root, view.names.iter())
}

// A code type keeps the local null on the root itself, one level above its child's properties.
#[test]
fn the_code_type_root_sets_a_local_null() {
    let rendered = render_app_view("/null_root.xaml");
    assert!(
        rendered
            .lines()
            .any(|line| line == "  ToolTip = None (Local)"),
        "{rendered}"
    );
}

// A null must override the default even when the two back ends would agree on an unset value.
#[test]
fn the_values_view_sets_local_nulls() {
    let rendered = render_app_view("/values.xaml");
    for property in [
        "LineHeight = None (Local)",
        "ToolTip = None (Local)",
        "Width = None (Local)",
        "Width = None (Local, attached)",
    ] {
        assert!(
            rendered.lines().any(|line| line.trim() == property),
            "missing {property} in {rendered}"
        );
    }
}

// Static items set own, grouped and attached properties and fields of a value object.
#[test]
fn the_statics_view_sets_each_kind_of_property() {
    let rendered = render_app_view("/statics.xaml");
    for property in [
        "Value = 36.0 (Local)",
        "Level = 3 (Local)",
        "Active = true (Local)",
        "Style = Bars (Local)",
        "Maximum = Some(36.0) (Local)",
        "MajorTick = Tick { length: 12.0 } (Local)",
        "MinorTick = Tick { length: 36.0 } (Local)",
        "Minimum = 36.0 (Local)",
        "Ticks = 3 (Local)",
        "Marked = true (Local)",
        "Pattern = Bars (Local)",
        "Offset = Some(36.0) (Local, attached)",
        "Index = 3 (Local, attached)",
        "Pinned = true (Local, attached)",
        "Display = Bars (Local, attached)",
    ] {
        assert!(
            rendered.lines().any(|line| line.trim() == property),
            "missing {property} in {rendered}"
        );
    }
}

// Every resolving fixture builds the same tree, including named nodes, through both back ends.
#[test]
fn fixtures_build_the_same_tree_both_ways() {
    let loader = loader();
    let mut problems = tree_problems(&loader, CASES);
    problems.extend(tree_problems(&loader, APP));
    assert_matches(problems);
}

/// Finds the two distinct grids by name regardless of the order the back end returns them.
fn grid_ids<'a>(names: impl IntoIterator<Item = (&'a str, NodeId)>) -> [NodeId; 2] {
    let names: HashMap<_, _> = names.into_iter().collect();
    let ids = [names["text"], names["elements"]];
    assert_ne!(ids[0], ids[1]);
    ids
}

/// Runs the same check on the compiled and loaded grids.
fn check_grid_forms(check: impl Fn(&UiTree, [NodeId; 2])) {
    let case = fixture(CASES, "/grid_forms.xaml");
    let Compiled::Built(build) = case.compiled else {
        panic!("{} did not build", case.path);
    };
    let mut compiled_tree = UiTree::new();
    let built = build(&mut compiled_tree);
    check(&compiled_tree, grid_ids(built.names));

    let mut loaded_tree = UiTree::new();
    let view = load_view(case, &mut loaded_tree);
    check(&loaded_tree, grid_ids(view.names.iter()));
}

/// Reads both controls in the same order as their ids.
fn grids(tree: &UiTree, ids: [NodeId; 2]) -> [&Grid; 2] {
    ids.map(|id| tree.get_as::<Grid>(id).expect("a named grid"))
}

/// Compares the two grids without their names and checks both lists of tracks.
fn assert_grid_forms(tree: &UiTree, [text, elements]: [NodeId; 2]) {
    assert_eq!(
        serialize_tree(tree, text, []),
        serialize_tree(tree, elements, [])
    );

    let [text, elements] = grids(tree, [text, elements]);
    let rows = text.row_definitions.get();
    let columns = text.column_definitions.get();
    assert_eq!(rows.items.len(), 3);
    assert_eq!(columns.items.len(), 2);
    assert_eq!(rows, elements.row_definitions.get());
    assert_eq!(columns, elements.column_definitions.get());
}

// In each back end, row and column elements produce the same tracks as the short syntax.
#[test]
fn grid_forms_serialize_the_same() {
    check_grid_forms(assert_grid_forms);
}

// The lists cover the app's views, name each exception once, and pin which fixtures must build.
#[test]
fn the_lists_match_the_fixtures() {
    let mut problems = list_problems(CASES, APP, RESOLVES, SKIPS, APP_VIEWS);
    problems.extend(skip_problems(&loader(), CASES, SKIPS));
    assert_matches(problems);
}

/// A view whose loaded text differs from the compiled sample.
const TEXT: &str = r#"<TextBlock xmlns="https://artic.rs/ui" Text="loaded"/>"#;
/// A view that the loader refuses at its root type.
const UNKNOWN: &str = r#"<Gizmo xmlns="https://artic.rs/ui"/>"#;
/// A view with errors before and after its unregistered code type.
const FOREIGN_VIEW: &str = concat!(
    "<UserControl xmlns=\"https://artic.rs/ui\" xmlns:x=\"https://artic.rs/markup\"\n",
    "Glow=\"1\"\n",
    "x:Class=\"app::Missing\">\n",
    "<Gizmo/>\n",
    "</UserControl>"
);
/// A view whose only loader error is its unregistered code type.
const UNLINKED_VIEW: &str = concat!(
    "<UserControl xmlns=\"https://artic.rs/ui\" xmlns:x=\"https://artic.rs/markup\"\n",
    "x:Class=\"app::Missing\"/>"
);
/// The errors in FOREIGN_VIEW that remain after removing the code type error.
const FOREIGN_VIEW_ERRORS: &str = concat!(
    "sample.xaml:2:1: error: `UserControl` has no property `Glow`\n",
    "2 | Glow=\"1\"\n  | ^^^^ unknown property\n\n",
    "sample.xaml:4:2: error: no type `Gizmo` in `https://artic.rs/ui`\n",
    "4 | <Gizmo/>\n  |  ^^^^^ unknown type"
);
/// The complete diagnostic for the unknown root in sample.xaml.
const UNKNOWN_ERROR: &str = concat!(
    "sample.xaml:1:2: error: no type `Gizmo` in `https://artic.rs/ui`\n",
    "1 | <Gizmo xmlns=\"https://artic.rs/ui\"/>\n",
    "  |  ^^^^^ unknown type"
);
/// The compiled sample as the tree serializer prints it.
const COMPILED_TEXT: &str =
    "TextBlock artic_controls::text_block::TextBlock\n  Text = \"compiled\" (Local)\n";

/// A row with the supplied source and compiler outcome.
fn sample(path: &'static str, source: &'static str, compiled: Compiled) -> Case {
    Case {
        path,
        source,
        compiled,
        load: Loader::load,
    }
}

/// Builds a text block with one local value for comparison with the loader.
fn compiled_text(tree: &mut UiTree) -> Built {
    Built {
        root: artic::controls::TextBlock::new()
            .text("compiled")
            .build(tree)
            .id(),
        names: vec![],
    }
}

// A changed value shows the file, both headers, and the old and new lines.
#[test]
fn a_changed_tree_reports_the_diff() {
    let row = sample("sample.xaml", TEXT, Compiled::Built(compiled_text));
    assert_eq!(
        tree_problems(&loader(), &[row]),
        [concat!(
            "sample.xaml\n--- compiled\n+++ loaded\n@@ -1,2 +1,2 @@\n",
            " TextBlock artic_controls::text_block::TextBlock\n",
            "-  Text = \"compiled\" (Local)\n+  Text = \"loaded\" (Local)\n"
        )]
    );
}

// A row that builds only through the compiler reports its tree and the loader error.
#[test]
fn a_loader_refusal_reports_the_tree_and_error() {
    let row = sample("sample.xaml", UNKNOWN, Compiled::Built(compiled_text));
    assert_eq!(
        tree_problems(&loader(), &[row]),
        [format!(
            "sample.xaml\ncompiled:\n{COMPILED_TEXT}\nloaded:\n{UNKNOWN_ERROR}"
        )]
    );
}

// Different diagnostics show both complete texts under the path.
#[test]
fn different_diagnostics_report_both_texts() {
    let row = sample("sample.xaml", UNKNOWN, Compiled::Refused("compiler error"));
    assert_eq!(
        diagnostic_problems(&loader(), &[row], &[]),
        [format!(
            "sample.xaml\ncompiled:\ncompiler error\nloaded:\n{UNKNOWN_ERROR}"
        )]
    );
}

// A skip preserves errors on both sides of the code type, even when only a column differs.
#[test]
fn a_skip_still_reports_other_diagnostic_differences() {
    let compiled = concat!(
        "sample.xaml:2:1: error: `UserControl` has no property `Glow`\n",
        "2 | Glow=\"1\"\n  | ^^^^ unknown property\n\n",
        "sample.xaml:4:1: error: no type `Gizmo` in `https://artic.rs/ui`\n",
        "4 | <Gizmo/>\n  |  ^^^^^ unknown type"
    );
    let loaded = compiled.replacen("4:1:", "4:2:", 1);
    let row = sample("sample.xaml", FOREIGN_VIEW, Compiled::Refused(compiled));
    assert_eq!(
        diagnostic_problems(&loader(), &[row], &[("sample.xaml", FOREIGN_CODE_TYPE)]),
        [format!(
            "sample.xaml\ncompiled:\n{compiled}\nloaded:\n{loaded}"
        )]
    );
}

// Only a skip for this fixture removes its code type error from the comparison.
#[test]
fn the_code_type_exemption_applies_only_to_listed_skips() {
    let compiled = FOREIGN_VIEW_ERRORS;
    let missing = concat!(
        "sample.xaml:3:10: error: this view names the code type `app::Missing`, ",
        "which this load doesn't build\n",
        "3 | x:Class=\"app::Missing\">\n  |          ^^^^^^^^^^^^\n",
        "help: load the view as its code type, so the caller names the code type it builds"
    );
    let loaded = compiled.replacen("\n\n", &format!("\n\n{missing}\n\n"), 1);
    let expected = [format!(
        "sample.xaml\ncompiled:\n{compiled}\nloaded:\n{loaded}"
    )];
    let rows = [sample(
        "sample.xaml",
        FOREIGN_VIEW,
        Compiled::Refused(compiled),
    )];
    let loader = loader();
    assert_eq!(diagnostic_problems(&loader, &rows, &[]), expected);
    assert_eq!(
        diagnostic_problems(&loader, &rows, &[("other.xaml", FOREIGN_CODE_TYPE)]),
        expected
    );
    assert!(diagnostic_problems(&loader, &rows, &[("sample.xaml", FOREIGN_CODE_TYPE)]).is_empty());
}

// A skipped code type excuses only its own error when the compiler reported nothing.
#[test]
fn a_skipped_code_type_reports_other_loader_errors() {
    let loader = loader();
    let skips = &[("sample.xaml", FOREIGN_CODE_TYPE)];
    let row = sample("sample.xaml", FOREIGN_VIEW, Compiled::CodeType);
    assert_eq!(
        diagnostic_problems(&loader, &[row], skips),
        [format!(
            "sample.xaml\ncompiled:\n\nloaded:\n{FOREIGN_VIEW_ERRORS}"
        )]
    );

    let row = sample("sample.xaml", UNLINKED_VIEW, Compiled::CodeType);
    assert!(diagnostic_problems(&loader, &[row], skips).is_empty());
}

// A row that only the loader builds identifies the successful load.
#[test]
fn an_unexpected_build_reports_the_compiler_text() {
    let row = sample("sample.xaml", TEXT, Compiled::Refused("compiler error"));
    assert_eq!(
        diagnostic_problems(&loader(), &[row], &[]),
        ["sample.xaml\ncompiled:\ncompiler error\nloaded:\nbuilt a tree"]
    );
}

// Matching trees, diagnostics, and expectations leave all three problem lists empty.
#[test]
fn matching_rows_have_no_problems() {
    let loader = loader();
    let text = r#"<TextBlock xmlns="https://artic.rs/ui" Text="compiled"/>"#;
    let built = [sample("sample.xaml", text, Compiled::Built(compiled_text))];
    let refused = [sample(
        "sample.xaml",
        UNKNOWN,
        Compiled::Refused(UNKNOWN_ERROR),
    )];
    assert!(tree_problems(&loader, &built).is_empty());
    assert!(diagnostic_problems(&loader, &refused, &[]).is_empty());
    assert!(list_problems(&built, &[], &["sample.xaml"], &[], &[]).is_empty());
}

// Each invalid expectation identifies the row and the exact change to its list entry.
#[test]
fn list_rules_name_the_entry_to_fix() {
    let built = [sample("a", TEXT, Compiled::Built(compiled_text))];
    let refused = [sample("a", UNKNOWN, Compiled::Refused("error"))];
    let code_type = [sample("a", UNKNOWN, Compiled::CodeType)];
    assert_eq!(
        list_problems(&built, &[], &["a", "a"], &[], &[]),
        ["a: remove the duplicate list entry"]
    );
    assert_eq!(
        list_problems(&[], &[], &["a"], &[], &[]),
        ["a: remove the entry for the missing fixture"]
    );
    assert_eq!(
        list_problems(&code_type, &[], &[], &[("a", " ")], &[]),
        ["a: add a reason to its SKIPS entry"]
    );
    assert_eq!(
        list_problems(&refused, &[], &["a"], &[], &[]),
        ["a: listed in RESOLVES but did not build"]
    );
    assert_eq!(
        list_problems(&built, &[], &[], &[], &[]),
        ["a: add \"a\" to RESOLVES"]
    );
    assert_eq!(
        list_problems(&code_type, &[], &[], &[], &[]),
        ["a: add (\"a\", reason) to SKIPS"]
    );
}

// An extra row or a missing view identifies the path that needs an APP edit.
#[test]
fn app_rules_name_the_entry_to_fix() {
    let row = [sample("views/a.xaml", TEXT, Compiled::CodeType)];
    assert_eq!(
        list_problems(&[], &row, &[], &[], &[]),
        ["views/a.xaml: stale or duplicate APP row"]
    );
    assert_eq!(
        list_problems(&[], &[], &[], &[], &["views/a.xaml"]),
        ["views/a.xaml: add an APP row"]
    );
    let duplicate = [
        sample("views/a.xaml", TEXT, Compiled::CodeType),
        sample("views/a.xaml", TEXT, Compiled::CodeType),
    ];
    assert_eq!(
        list_problems(&[], &duplicate, &[], &[], &["views/a.xaml"]),
        ["views/a.xaml: stale or duplicate APP row"]
    );
    assert!(list_problems(&[], &row, &[], &[], &["views/a.xaml"]).is_empty());
}

// A skipped row that builds calls for removal from the skip list.
#[test]
fn a_skip_that_builds_is_stale() {
    let row = sample("sample.xaml", TEXT, Compiled::CodeType);
    assert_eq!(
        skip_problems(&loader(), &[row], &[("sample.xaml", FOREIGN_CODE_TYPE)]),
        ["sample.xaml: builds now; remove its SKIPS entry"]
    );
}

// An unrelated loader error no longer justifies the skip.
#[test]
fn a_skip_with_another_error_is_stale() {
    let row = sample("sample.xaml", UNKNOWN, Compiled::CodeType);
    assert_eq!(
        skip_problems(&loader(), &[row], &[("sample.xaml", FOREIGN_CODE_TYPE)]),
        ["sample.xaml: no longer fails for its SKIPS reason; remove the entry"]
    );
}

// A linked code type needs an app row even though loading it without a type still fails.
#[test]
fn a_skip_with_a_linked_code_type_is_stale() {
    let source = include_str!("../../app/src/views/login.xaml");
    let row = sample("sample.xaml", source, Compiled::CodeType);
    assert_eq!(
        skip_problems(&loader(), &[row], &[("sample.xaml", FOREIGN_CODE_TYPE)]),
        ["sample.xaml: its code type is linked now; remove its SKIPS entry"]
    );
}

// Even an unregistered type no longer needs a skip when both diagnostics agree.
#[test]
fn a_skip_with_matching_diagnostics_is_stale() {
    let error = concat!(
        "sample.xaml:2:10: error: this view names the code type `app::Missing`, ",
        "which this load doesn't build\n",
        "2 | x:Class=\"app::Missing\"/>\n  |          ^^^^^^^^^^^^\n",
        "help: load the view as its code type, so the caller names the code type it builds"
    );
    let row = sample("sample.xaml", UNLINKED_VIEW, Compiled::Refused(error));
    assert_eq!(
        skip_problems(&loader(), &[row], &[("sample.xaml", FOREIGN_CODE_TYPE)]),
        ["sample.xaml: both back ends agree now; remove its SKIPS entry"]
    );
}

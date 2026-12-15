use artic::UiTree;
use artic::view::{Diagnostics, LoadedView, SourceMap};
use artic::xaml::Loader;
use artic_test::serialize_tree;
use artic_view_compiler::{Extension, find_views};
use artic_xaml_compiler_fixture_app::views::{app::FixtureApp, card, docking, login::LoginView};
use artic_xaml_compiler_fixture_app::{email, namespaces};
use artic_xaml_conformance::{Built, CASES, Case, Compiled};
use similar::TextDiff;
use std::collections::{BTreeSet, HashSet};
use std::path::Path;

macro_rules! app_view {
    ($file:literal, $build:expr) => {
        Case {
            path: concat!("artic-xaml-lang/fixtures/app/src/views/", $file),
            source: include_str!(concat!("../../app/src/views/", $file)),
            compiled: Compiled::Built($build),
            load: Loader::load,
        }
    };
}

const APP: &[Case] = &[
    app_view!("app.xaml", |tree| Built {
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
    app_view!("login.xaml", |tree| {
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
];

const RESOLVES: &[&str] = &[
    "artic-xaml/tests/fixtures/valid/attribute/normalized_value.xaml",
    "artic-xaml/tests/fixtures/valid/text/entities_and_cdata.xaml",
    "artic-xaml/tests/fixtures/valid/whitespace/between_elements.xaml",
    "artic-xaml/tests/fixtures/valid/whitespace/mixed_content.xaml",
    "artic-xaml/tests/fixtures/valid/whitespace/non_breaking_space.xaml",
    "artic-xaml/tests/fixtures/valid/whitespace/trim_and_collapse.xaml",
    "artic-xaml-lang/tests/fixtures/border.xaml",
    "artic-xaml-lang/tests/fixtures/loader_values.xaml",
    "artic-xaml-lang/tests/fixtures/names.xaml",
    "artic-xaml-lang/tests/fixtures/stack_panel.xaml",
];

/// The loader diagnostic that identifies an unlinked code type.
const UNREGISTERED_TYPE: &str = "isn't a registered type";

const FOREIGN_CODE_TYPE: &str = concat!(
    "names a code type no linked crate declares; ",
    "code types are compared through the fixture app's rows"
);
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

/// Reports cases where the loader's outcome differs from the compiler's rendered diagnostics.
fn diagnostic_problems(loader: &Loader, cases: &[Case]) -> Vec<String> {
    let mut problems = Vec::new();
    for case in cases {
        let Compiled::Refused(compiled) = case.compiled else {
            continue;
        };
        if SKIPS.iter().any(|&(path, _)| path == case.path) {
            continue;
        }
        let (sources, outcome) = load(loader, case, &mut UiTree::new());
        let loaded = match outcome {
            Ok(_) => String::from("built a tree"),
            Err(errors) => {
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

/// Reports skips that no longer need an exception for an unregistered code type.
fn skip_problems(loader: &Loader, cases: &[Case], skips: &[(&str, &str)]) -> Vec<String> {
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
        if !rendered.contains(UNREGISTERED_TYPE) {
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
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .expect("a fixture under crates/artic-xaml-lang/fixtures");
    let dir = crates.join("artic-xaml-lang/fixtures/app/src/views");
    let views = find_views(&dir, Extension::new("xaml")).expect("read the fixture app's views");
    let mut missing = BTreeSet::from_iter(views);
    for case in app {
        if !missing.remove(&crates.join(case.path)) {
            problems.push(format!("{}: stale or duplicate APP row", case.path));
        }
    }
    for path in missing {
        let path = path.strip_prefix(crates).expect("an app view under crates");
        problems.push(format!("{}: add an APP row", path.display()));
    }
    problems
}

// Every failing fixture gives the same diagnostics, with the same spans, through both back ends.
#[test]
fn fixtures_fail_the_same_way_both_ways() {
    assert_matches(diagnostic_problems(&loader(), CASES));
}

// Every resolving fixture builds the same tree, including named nodes, through both back ends.
#[test]
fn fixtures_build_the_same_tree_both_ways() {
    let loader = loader();
    let mut problems = tree_problems(&loader, CASES);
    problems.extend(tree_problems(&loader, APP));
    assert_matches(problems);
}

// The lists cover the app's views, name each exception once, and pin which fixtures must build.
#[test]
fn the_lists_match_the_fixtures() {
    let mut problems = list_problems(CASES, APP, RESOLVES, SKIPS);
    problems.extend(skip_problems(&loader(), CASES, SKIPS));
    assert_matches(problems);
}

/// A view whose loaded text differs from the compiled sample.
const TEXT: &str = r#"<TextBlock xmlns="https://artic.rs/ui" Text="loaded"/>"#;
/// A view that the loader refuses at its root type.
const UNKNOWN: &str = r#"<Gizmo xmlns="https://artic.rs/ui"/>"#;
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
        diagnostic_problems(&loader(), &[row]),
        [format!(
            "sample.xaml\ncompiled:\ncompiler error\nloaded:\n{UNKNOWN_ERROR}"
        )]
    );
}

// A row that only the loader builds identifies the successful load.
#[test]
fn an_unexpected_build_reports_the_compiler_text() {
    let row = sample("sample.xaml", TEXT, Compiled::Refused("compiler error"));
    assert_eq!(
        diagnostic_problems(&loader(), &[row]),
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
    assert!(diagnostic_problems(&loader, &refused).is_empty());
    assert!(list_problems(&built, APP, &["sample.xaml"], &[]).is_empty());
}

// Each invalid expectation identifies the row and the exact change to its list entry.
#[test]
fn list_rules_name_the_entry_to_fix() {
    let built = [sample("a", TEXT, Compiled::Built(compiled_text))];
    let refused = [sample("a", UNKNOWN, Compiled::Refused("error"))];
    let code_type = [sample("a", UNKNOWN, Compiled::CodeType)];
    assert_eq!(
        list_problems(&built, APP, &["a", "a"], &[]),
        ["a: remove the duplicate list entry"]
    );
    assert_eq!(
        list_problems(&[], APP, &["a"], &[]),
        ["a: remove the entry for the missing fixture"]
    );
    assert_eq!(
        list_problems(&code_type, APP, &[], &[("a", " ")]),
        ["a: add a reason to its SKIPS entry"]
    );
    assert_eq!(
        list_problems(&refused, APP, &["a"], &[]),
        ["a: listed in RESOLVES but did not build"]
    );
    assert_eq!(
        list_problems(&built, APP, &[], &[]),
        ["a: add \"a\" to RESOLVES"]
    );
    assert_eq!(
        list_problems(&code_type, APP, &[], &[]),
        ["a: add (\"a\", reason) to SKIPS"]
    );
}

// An extra row or a missing view identifies the path that needs an APP edit.
#[test]
fn app_rules_name_the_entry_to_fix() {
    let mut rows: Vec<_> = APP
        .iter()
        .map(|row| sample(row.path, TEXT, Compiled::CodeType))
        .collect();
    rows.push(sample("stale.xaml", TEXT, Compiled::CodeType));
    assert_eq!(
        list_problems(&[], &rows, &[], &[]),
        ["stale.xaml: stale or duplicate APP row"]
    );
    let missing: std::path::PathBuf = Path::new(APP[0].path).components().collect();
    assert_eq!(
        list_problems(&[], &APP[1..], &[], &[]),
        [format!("{}: add an APP row", missing.display())]
    );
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

// Even an unregistered type no longer needs a skip when both diagnostics agree.
#[test]
fn a_skip_with_matching_diagnostics_is_stale() {
    let text = concat!(
        "<UserControl xmlns=\"https://artic.rs/ui\" xmlns:x=\"https://artic.rs/markup\"\n",
        "x:Class=\"app::Missing\"/>"
    );
    let error = concat!(
        "sample.xaml:2:10: error: `app::Missing` isn't a registered type\n",
        "2 | x:Class=\"app::Missing\"/>\n  |          ^^^^^^^^^^^^\n",
        "help: the code type's crate must be linked into the app"
    );
    let row = sample("sample.xaml", text, Compiled::Refused(error));
    assert_eq!(
        skip_problems(&loader(), &[row], &[("sample.xaml", FOREIGN_CODE_TYPE)]),
        ["sample.xaml: both back ends agree now; remove its SKIPS entry"]
    );
}

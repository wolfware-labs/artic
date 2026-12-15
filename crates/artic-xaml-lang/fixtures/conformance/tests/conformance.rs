use artic::UiTree;
use artic::view::SourceMap;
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

// Every failing fixture gives the same diagnostics, with the same spans, through both back ends.
#[test]
fn fixtures_fail_the_same_way_both_ways() {
    let loader = Loader::new(namespaces()).expect("unique linked types");
    let mut problems = Vec::new();
    for case in CASES {
        let Compiled::Refused(compiled) = case.compiled else {
            continue;
        };
        if SKIPS.iter().any(|&(path, _)| path == case.path) {
            continue;
        }
        let mut sources = SourceMap::new();
        let file = sources.add(case.path, case.source);
        let loaded = match (case.load)(&loader, &mut UiTree::new(), &sources, file) {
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
    assert_matches(problems);
}

// Every resolving fixture builds the same tree, including named nodes, through both back ends.
#[test]
fn fixtures_build_the_same_tree_both_ways() {
    let loader = Loader::new(namespaces()).expect("unique linked types");
    let mut problems = Vec::new();
    for case in CASES.iter().chain(APP) {
        let Compiled::Built(build) = case.compiled else {
            continue;
        };
        let mut compiled_tree = UiTree::new();
        let built = build(&mut compiled_tree);
        let compiled = serialize_tree(&compiled_tree, built.root, built.names);

        let mut loaded_tree = UiTree::new();
        let mut sources = SourceMap::new();
        let file = sources.add(case.path, case.source);
        let view = match (case.load)(&loader, &mut loaded_tree, &sources, file) {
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
    assert_matches(problems);
}

// The lists cover the app's views, name each exception once, and pin which fixtures must build.
#[test]
fn the_lists_match_the_fixtures() {
    let mut problems = Vec::new();
    let mut listed = HashSet::new();
    for &path in RESOLVES.iter().chain(SKIPS.iter().map(|(path, _)| path)) {
        if !listed.insert(path) {
            problems.push(format!("{path}: remove the duplicate list entry"));
        }
        if !CASES.iter().any(|case| case.path == path) {
            problems.push(format!("{path}: remove the entry for the missing fixture"));
        }
    }
    for &(path, reason) in SKIPS {
        if reason.trim().is_empty() {
            problems.push(format!("{path}: add a reason to its SKIPS entry"));
        }
    }
    for case in CASES {
        let path = case.path;
        if RESOLVES.contains(&path) {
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
    for case in APP {
        if !missing.remove(&crates.join(case.path)) {
            problems.push(format!("{}: stale or duplicate APP row", case.path));
        }
    }
    for path in missing {
        let path = path.strip_prefix(crates).expect("an app view under crates");
        problems.push(format!("{}: add an APP row", path.display()));
    }
    assert_matches(problems);
}

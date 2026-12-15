use artic::UiTree;
use artic::view::SourceMap;
use artic::xaml::Loader;
use artic_xaml_compiler_fixture_app::namespaces;
use artic_xaml_conformance::{CASES, Compiled};
use std::collections::HashSet;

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

// The lists name each exception once and pin which fixtures the compiler must build.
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
    assert_matches(problems);
}

// Compiling a view of a hand-built language: the Rust it writes, the crates it links and the
// order of its diagnostics.

mod common;

use artic_diagnostics::{SourceId, SourceMap};
use artic_registry::{AttachedPropertyInfo, AttachedTarget, StaticInfo, TypeInfo};
use artic_view::document::Document;
use artic_view::testing::{
    Built, HOST, LABEL, OPTIONS, PANEL, Unreadable, at, children, code_type, element, info, name,
    null, property, reported, static_item, unknown, visibility,
};
use artic_view_compiler::{CratePaths, compile_str};
use common::{BADGE, registry};
use std::any::TypeId;

/// Compiles the document `build` makes, with `test_ui` reached as `::ui` and the paths `edit`
/// adds.
fn compile(
    build: impl Fn(SourceId) -> Document,
    edit: impl FnOnce(&mut CratePaths),
) -> Result<String, Vec<(String, usize)>> {
    compile_named("view.view", build, edit)
}

/// Compiles the document `build` makes from a file named `path`, as [`compile`] does.
fn compile_named(
    path: &str,
    build: impl Fn(SourceId) -> Document,
    edit: impl FnOnce(&mut CratePaths),
) -> Result<String, Vec<(String, usize)>> {
    let mut sources = SourceMap::new();
    let file = sources.add(path, "");
    let mut paths = CratePaths::new();
    paths.path("test_ui", "::ui");
    edit(&mut paths);
    compile_str(&sources, file, &Built(build), &registry(), &paths).map_err(|diagnostics| {
        diagnostics
            .iter()
            .map(|diagnostic| (diagnostic.message.clone(), diagnostic.span.start))
            .collect()
    })
}

// A static item goes through the builder, except that attached setters take the whole value.
#[test]
fn static_items_use_the_registered_path_and_clone_the_item() {
    static ITEM: StaticInfo = StaticInfo::new("a::B", "f32", TypeId::of::<f32>);
    static LIMITS: TypeInfo =
        info("Limits", "test_ui::Limits").with_attached_properties(&[AttachedPropertyInfo::new(
            "Max",
            "f32",
            AttachedTarget::Any,
        )
        .with_value_type_id(TypeId::of::<f32>)]);
    let rust = compile(
        |file| Document {
            root: element(
                file,
                &OPTIONS,
                0,
                vec![
                    static_item(file, None, "Width", 10, &ITEM),
                    static_item(file, None, "Margin", 20, &ITEM),
                    static_item(file, Some(&OPTIONS), "Limit", 30, &ITEM),
                    static_item(file, Some(&LIMITS), "Max", 40, &ITEM),
                ],
            ),
        },
        |_| {},
    )
    .expect("a valid view");
    let rust = squashed(&rust).replace(",)", ")");
    assert!(rust.contains("::ui::LayoutMethods"), "{rust}");
    assert!(
        rust.contains("#[allow(clippy::clone_on_copy,reason="),
        "{rust}"
    );
    let value = "::core::clone::Clone::clone(&::a::B)";
    let expected = format!(
        ".width({value}).margin({value}).build(tree);\
         ::ui::Options::set_limit(tree,__e0.id(),::core::option::Option::Some({value}));\
         ::ui::Limits::set_max(tree,__e0.id(),{value});"
    );
    assert!(rust.contains(&expected), "{rust}");
}

// A crate alias preserves the modules on the way to an item.
#[test]
fn static_items_keep_their_module_under_a_mapped_crate() {
    static ITEM: StaticInfo = StaticInfo::new("a::m::B", "f32", TypeId::of::<f32>);
    let rust = compile(
        |file| Document {
            root: element(
                file,
                &OPTIONS,
                0,
                vec![static_item(file, None, "Width", 10, &ITEM)],
            ),
        },
        |paths| paths.path("a", "::x::a"),
    )
    .expect("a valid view");
    assert!(
        squashed(&rust)
            .replace(",)", ")")
            .contains(".width(::core::clone::Clone::clone(&::x::a::m::B))"),
        "{rust}"
    );
}

// Nulls set each whole value after the element is built, including an attached value.
#[test]
fn compiled_nulls_set_the_own_group_and_attached_values_after_building() {
    let rust = compile(
        |file| Document {
            root: element(
                file,
                &OPTIONS,
                0,
                vec![
                    null(file, None, "Width", 10),
                    null(file, None, "Margin", 20),
                    null(file, Some(&OPTIONS), "Limit", 30),
                ],
            ),
        },
        |_| {},
    )
    .expect("a valid view");
    let rust = squashed(&rust);
    assert!(
        rust.contains(concat!(
            "//view.view:1:1let__e0=::ui::Options::new().build(tree);",
            "__e0.get(tree).width.set(::core::option::Option::None);",
            "__e0.get(tree).layout.margin.set(::core::option::Option::None);",
            "::ui::Options::set_limit(tree,__e0.id(),::core::option::Option::None);"
        )),
        "{rust}"
    );
}

// A code-type root with a null needs a local handle for the assignment.
#[test]
fn a_code_type_root_with_a_null_property_is_bound_before_the_write() {
    let rust = compile(
        |file| Document {
            root: element(
                file,
                &OPTIONS,
                0,
                vec![
                    code_type(file, "app::OptionsView", 1),
                    null(file, None, "Width", 2),
                ],
            ),
        },
        |_| {},
    )
    .expect("a valid code-type root");
    let rust = squashed(&rust);
    assert!(
        rust.contains(concat!(
            "//view.view:1:1let__e0=crate::OptionsView::new(View{}).build(tree);",
            "__e0.get(tree).width.set(::core::option::Option::None);__e0}"
        )),
        "{rust}"
    );
}

// The language's errors come back in source order when it reads no document, whatever order it
// reported them in.
#[test]
fn front_end_errors_come_back_in_source_order() {
    let mut sources = SourceMap::new();
    let file = sources.add("view.view", "");

    let diagnostics = compile_str(&sources, file, &Unreadable, &registry(), &CratePaths::new())
        .expect_err("no document");

    assert_eq!(
        reported(&diagnostics),
        [at("expected an element", 0), at("expected `>`", 4)]
    );
}

/// A panel with a width, a margin and one named label.
fn form(file: SourceId) -> Document {
    let title = element(
        file,
        &LABEL,
        20,
        vec![name(file, "title", 21), property(file, "Text", 22, "Hi")],
    );
    Document {
        root: element(
            file,
            &PANEL,
            0,
            vec![
                property(file, "Width", 1, "2"),
                property(file, "Margin", 2, "1"),
                children(file, 10, vec![title]),
            ],
        ),
    }
}

// A view of a hand-built language compiles to Rust that parses, names each type
// through the crate's path, imports the group's methods and links the language's crates.
#[test]
fn hand_built_view_compiles() {
    let rust = compile(form, |_| {}).expect("a valid view");

    syn::parse_file(&rust).expect("the output parses");
    for expected in [
        "use ::artic_core::tree::{Handle, UiTree};",
        "use ::ui::LayoutMethods as _;",
        "use ::ui as _;",
        "::ui::Panel::new()",
        "pub title: Handle<::ui::Label>",
    ] {
        assert!(rust.contains(expected), "{expected} in {rust}");
    }
}

// Generated headers escape line breaks, bidirectional controls and combining marks in file names.
#[test]
fn file_name_cant_add_code() {
    let rust = compile_named("a\nfn x() {}\n.view", form, |_| {}).expect("a valid view");
    let file = syn::parse_file(&rust).expect("the output parses");
    let injected = file
        .items
        .iter()
        .any(|item| matches!(item, syn::Item::Fn(function) if function.sig.ident == "x"));
    assert!(!injected, "a newline added a function:\n{rust}");
    for (path, header) in [
        ("a\nb.view", r"a\nb.view"),
        ("a\u{202e}b.view", r"a\u{202e}b.view"),
        ("cafe\u{301}'s.view", r"cafe\u{301}'s.view"),
    ] {
        let rust = compile_named(path, form, |_| {}).expect("a valid view");
        let expected = format!("// Generated from {header}.");
        assert_eq!(rust.lines().next(), Some(expected.as_str()), "{path:?}");
    }
}

// A literal emission refuses and a type the checker reports come back in source order.
#[test]
fn diagnostics_are_sorted_across_stages() {
    fn view(file: SourceId) -> Document {
        Document {
            root: element(
                file,
                &PANEL,
                0,
                vec![
                    property(file, "Width", 2, "wide"),
                    children(file, 9, vec![unknown(file, 9, Vec::new())]),
                ],
            ),
        }
    }

    let errors = compile(view, |_| {}).expect_err("two problems");

    assert_eq!(
        errors,
        [
            ("`wide` isn't a number".to_owned(), 3),
            ("no type `Gauge`".to_owned(), 10)
        ]
    );
}

// The compiler reports all 150 unknown properties in source order, with no summary.
#[test]
fn the_compiler_reports_every_problem_in_source_order() {
    let errors = compile(
        |file| {
            let members = (1..=150)
                .rev()
                .map(|i| property(file, &format!("Unknown{i}"), 2 * i, "1"))
                .collect();
            Document {
                root: element(file, &PANEL, 0, members),
            }
        },
        |_| {},
    )
    .expect_err("unknown properties");

    assert_eq!(errors.len(), 150);
    for (i, error) in (1..=150).zip(errors) {
        assert_eq!(
            error,
            at(&format!("`Panel` has no property `Unknown{i}`"), 2 * i)
        );
    }
}

// A crate path that isn't a Rust path is reported, pointing at the paths that were set.
#[test]
fn unparseable_path_names_crate_paths() {
    let mut sources = SourceMap::new();
    let file = sources.add("view.view", "");
    let mut paths = CratePaths::new();
    paths.path("test_ui", "not a path");

    let diagnostics =
        compile_str(&sources, file, &Built(form), &registry(), &paths).expect_err("a bad path");

    let diagnostic = diagnostics.iter().next().expect("a diagnostic");
    assert!(
        diagnostic.message.contains("isn't a Rust path"),
        "{}",
        diagnostic.message
    );
    assert_eq!(
        diagnostic.help.as_deref(),
        Some("check the paths set with `CratePaths::path`")
    );
}

// The links are the language's crates and every crate given a path, each once, by crate name.
#[test]
fn links_are_the_language_crates_and_the_paths_once_sorted() {
    let rust = compile(form, |paths| {
        paths.path("zed", "::zed_path");
        paths.path("alpha", "::alpha");
    })
    .expect("a valid view");

    let links: Vec<&str> = rust
        .lines()
        .filter(|line| {
            line.starts_with("use ") && line.ends_with(" as _;") && !line.contains("Methods")
        })
        .collect();
    assert_eq!(
        links,
        [
            "use ::alpha as _;",
            "use ::ui as _;",
            "use ::zed_path as _;"
        ]
    );
}

/// `rust` without its whitespace, so a test can look for code however it's formatted.
fn squashed(rust: &str) -> String {
    rust.split_whitespace().collect()
}

/// A host whose code type is `path`, with a margin and a panel of three named labels: one
/// without a visibility, one `pub(crate)` and one `pub`.
fn login(file: SourceId, path: &str) -> Document {
    let labels = vec![
        element(file, &LABEL, 30, vec![name(file, "title", 31)]),
        element(
            file,
            &LABEL,
            40,
            vec![
                name(file, "subtitle", 41),
                visibility(file, "pub(crate)", 42),
            ],
        ),
        element(
            file,
            &LABEL,
            50,
            vec![name(file, "body", 51), visibility(file, "pub", 52)],
        ),
    ];
    let panel = element(file, &PANEL, 20, vec![children(file, 29, labels)]);
    Document {
        root: element(
            file,
            &HOST,
            0,
            vec![
                code_type(file, path, 1),
                property(file, "Margin", 2, "1"),
                children(file, 19, vec![panel]),
            ],
        ),
    }
}

// A view with a code type builds its root as that type, at `crate`, from the `View` of its named
// nodes, which has no root and gives each field its visibility; `CODE_TYPE` names the type as
// written.
#[test]
fn code_type_is_the_root() {
    let rust =
        compile(|file| login(file, "app::views::login::Login"), |_| {}).expect("a valid view");

    syn::parse_file(&rust).expect("the output parses");
    let rust = squashed(&rust);
    for expected in [
        "#[allow(dead_code,reason=\"onlyacodetype'smacroreadsit\")]pubconstCODE_TYPE:Option<&str>=Some(\"app::views::login::Login\");",
        "pubstructView{///Theelementnamed`title`.pub(super)title:Handle<::ui::Label>,///Theelementnamed`subtitle`.pub(crate)subtitle:Handle<::ui::Label>,///Theelementnamed`body`.pubbody:Handle<::ui::Label>,}",
        "pubfnbuild(tree:&mutUiTree)->Handle<crate::views::login::Login>{",
        "crate::views::login::Login::new(View{title:__e0,subtitle:__e1,body:__e2,}).margin(",
        ".child(__e3).build(tree)}",
    ] {
        assert!(rust.contains(expected), "{expected} in {rust}");
    }
    assert!(!rust.contains("root:"), "no root field in {rust}");
    assert!(
        !rust.contains("::ui::Host::new()"),
        "the root is the code type in {rust}"
    );
}

// A view with a code type names the root's type as `Root` and its content as `Members`, the field
// the code type takes in the root's place, with the crates' paths.
#[test]
fn code_type_view_names_its_root_and_members() {
    let rust = compile(
        |file| login(file, "app::views::login::Login"),
        |paths| paths.path("artic_element", "::facade::element"),
    )
    .expect("a valid view");

    let rust = squashed(&rust);
    for expected in [
        "pubtypeRoot=::ui::Host;",
        "#[allow(dead_code,reason=\"onlyacodetype'smacroreadsit\")]#[derive(Debug)]pubstructMembers{///Theroot'scontent,whichthecodetypetakesintheroot'splace.pubchild:::facade::element::Child,}",
    ] {
        assert!(rust.contains(expected), "{expected} in {rust}");
    }
}

// A code type on a root that takes no content has no members: it takes nothing in the root's place.
#[test]
fn code_type_on_a_root_without_content_has_no_members() {
    let rust = compile(
        |file| Document {
            root: element(file, &BADGE, 0, vec![code_type(file, "app::Tag", 1)]),
        },
        |_| {},
    )
    .expect("a valid view");

    let rust = squashed(&rust);
    for expected in ["pubtypeRoot=::ui::Badge;", "pubstructMembers{}"] {
        assert!(rust.contains(expected), "{expected} in {rust}");
    }
}

// A view with a code type fills its `View` from nodes found by field name, each checked to be of
// its field's type, naming `ViewError` through `artic_element`'s path, and every field's error
// reported.
#[test]
fn code_type_view_fills_its_view_from_nodes() {
    let rust = compile(
        |file| login(file, "app::views::login::Login"),
        |paths| paths.path("artic_element", "::facade::element"),
    )
    .expect("a valid view");

    syn::parse_file(&rust).expect("the output parses");
    let rust = squashed(&rust);
    for expected in [
        "use::artic_core::tree::{Handle,NodeId,UiTree};",
        "#[allow(dead_code,reason=\"onlyacodetype'smacroreadsit\")]pubfnfrom_nodes(tree:&UiTree,lookup:&dynFn(&str)->Option<NodeId>,)->Result<View,Vec<::facade::element::__private::ViewError>>{",
        "let__n0=lookup(\"title\").ok_or(::facade::element::__private::ViewError::Missing{field:\"title\",})",
        ".and_then(|node|{tree.handle::<::ui::Label>(node).ok_or(::facade::element::__private::ViewError::WrongType{field:\"title\",expected:\"Label\",})});",
        "lookup(\"subtitle\")",
        "lookup(\"body\")",
        "(Ok(__n0),Ok(__n1),Ok(__n2))=>{Ok(View{title:__n0,subtitle:__n1,body:__n2,})}",
        "(__n0,__n1,__n2)=>{Err([__n0.err(),__n1.err(),__n2.err()].into_iter().flatten().collect())}",
    ] {
        assert!(rust.contains(expected), "{expected} in {rust}");
    }
}

// A name that is a keyword is looked up by its raw field name, as the code type writes it.
#[test]
fn from_nodes_looks_up_the_raw_field_name() {
    let rust = compile(
        |file| Document {
            root: element(
                file,
                &HOST,
                0,
                vec![
                    code_type(file, "app::Tag", 1),
                    children(
                        file,
                        9,
                        vec![element(file, &LABEL, 10, vec![name(file, "type", 11)])],
                    ),
                ],
            ),
        },
        |_| {},
    )
    .expect("a valid view");

    let rust = squashed(&rust);
    for expected in [
        "lookup(\"r#type\")",
        "field:\"r#type\"",
        "Ok(View{r#type:__n0})",
    ] {
        assert!(rust.contains(expected), "{expected} in {rust}");
    }
}

// A view with a code type and no names fills an empty `View`, with its parameters unused and
// marked so.
#[test]
fn code_type_view_without_names_fills_an_empty_view() {
    let rust = compile(
        |file| Document {
            root: element(file, &BADGE, 0, vec![code_type(file, "app::Tag", 1)]),
        },
        |_| {},
    )
    .expect("a valid view");

    let rust = squashed(&rust);
    assert!(
        rust.contains("pubfnfrom_nodes(_tree:&UiTree,_lookup:&dynFn(&str)->Option<NodeId>,)->Result<View,Vec<::artic_element::__private::ViewError>>{Ok(View{})}"),
        "an empty View in {rust}"
    );
}

// A view without a code type has no `Root`, `Members` or `from_nodes`, since no code type reads
// them.
#[test]
fn view_without_a_code_type_has_no_members() {
    let rust = squashed(&compile(form, |_| {}).expect("a valid view"));

    assert!(!rust.contains("typeRoot"), "no Root in {rust}");
    assert!(!rust.contains("structMembers"), "no Members in {rust}");
    assert!(!rust.contains("from_nodes"), "no from_nodes in {rust}");
    assert!(!rust.contains("NodeId"), "no NodeId in {rust}");
}

// A view without a code type keeps its root in `View`, every field `pub` unless it writes
// another, and says it has no code type.
#[test]
fn view_without_a_code_type_keeps_its_root() {
    fn view(file: SourceId) -> Document {
        let label = element(
            file,
            &LABEL,
            20,
            vec![name(file, "title", 21), visibility(file, "pub(crate)", 22)],
        );
        let other = element(file, &LABEL, 30, vec![name(file, "body", 31)]);
        Document {
            root: element(
                file,
                &PANEL,
                0,
                vec![children(file, 10, vec![label, other])],
            ),
        }
    }

    let rust = squashed(&compile(view, |_| {}).expect("a valid view"));

    for expected in [
        "pubconstCODE_TYPE:Option<&str>=None;",
        "pubstructView{///Theview'sroot.pubroot:Handle<::ui::Panel>,///Theelementnamed`title`.pub(crate)title:Handle<::ui::Label>,///Theelementnamed`body`.pubbody:Handle<::ui::Label>,}",
        "pubfnbuild(tree:&mutUiTree)->View{",
    ] {
        assert!(rust.contains(expected), "{expected} in {rust}");
    }
}

// A code type that isn't a type's full path, starting with its crate, is reported at it.
#[test]
fn code_type_must_be_a_full_path() {
    for path in [
        "Login",
        "app::views::",
        "::app::Login",
        "app::Login<T>",
        "app login",
        " app::Login",
        "app :: Login",
        "crate::views::Login",
        "app::super::Login",
        "app::self::Login",
        "app::Self",
    ] {
        let errors = compile(|file| login(file, path), |_| {}).expect_err("not a full path");

        assert_eq!(
            errors,
            [(format!("`{path}` isn't the path of a type"), 1)],
            "{path}"
        );
    }
}

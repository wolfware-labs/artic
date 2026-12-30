// Attributes and property elements: each property becomes its builder method with the value
// written at build time, a group's through its methods trait; members the compiler doesn't
// support yet name the issue that adds them.

mod common;

use artic::controls::Grid;
use artic_core::event::Event;
use artic_core::property::Property;
use artic_diagnostics::{CappedDiagnostics, SourceMap};
use artic_macros::UiType;
use artic_registry::{Registry, RustExpr, ToRust};
use artic_view::Language;
use artic_view::document::{Member, PropertyValue};
use artic_xaml_lang::Xaml;
use common::{TEST_UI, compile, compile_as, joined, messages};
use std::str::FromStr;

/// What a test event passes its handlers.
#[derive(Debug)]
struct Pressed;

/// A value type whose `ToRust` writes Rust that doesn't parse.
#[derive(Debug, Clone, Default, PartialEq)]
struct Broken;

impl FromStr for Broken {
    type Err = String;

    fn from_str(_: &str) -> Result<Broken, String> {
        Ok(Broken)
    }
}

impl ToRust for Broken {
    fn to_rust(&self, out: &mut RustExpr) {
        out.raw("(");
    }
}

artic_core::text_value!(Broken);

/// A test type with an event and a property of the broken value type.
#[derive(Debug, UiType)]
struct Knob {
    #[ui]
    #[expect(dead_code, reason = "only the registry reads the event, by its name")]
    pressed: Event<Pressed>,
    #[ui]
    shape: Property<Broken>,
}

// A property becomes its builder method, with the literal parsed and written at build time.
#[test]
fn attribute_becomes_builder_call() {
    let rust = compile(r#"<Border xmlns="https://artic.rs/ui" Padding="4,8" CornerRadius="2"/>"#)
        .expect("a valid view");
    let joined = joined(&rust);
    assert!(
        joined.contains(".padding(::artic::layout::Thickness::"),
        "{rust}"
    );
    assert!(
        joined.contains(".corner_radius(::artic::layout::CornerRadius::"),
        "{rust}"
    );
}

// A bool attribute writes the same Rust in every letter case.
#[test]
fn bool_attributes_compile_in_any_letter_case() {
    let mixed = compile(
        r#"<Border xmlns="https://artic.rs/ui"
            IsEnabled="True" Focusable="TRUE" IsHitTestVisible="False"/>"#,
    );
    let lower = compile(
        r#"<Border xmlns="https://artic.rs/ui"
            IsEnabled="true" Focusable="true" IsHitTestVisible="false"/>"#,
    )
    .expect("lowercase bools");
    assert_eq!(mixed, Ok(lower));
}

// A group's property is called through its methods trait, imported once from its crate's path.
#[test]
fn group_property_imports_its_trait() {
    let rust =
        compile(r#"<Border xmlns="https://artic.rs/ui" Margin="1" HorizontalAlignment="Left"/>"#)
            .expect("a valid view");
    assert!(
        rust.contains("use ::artic::element::LayoutMethods as _;"),
        "{rust}"
    );
    assert_eq!(rust.matches("LayoutMethods").count(), 1, "{rust}");
    assert!(rust.contains(".margin("), "{rust}");
}

// Click-through markup sets the interaction property through its builder trait.
#[test]
fn is_hit_test_visible_becomes_builder_call() {
    let rust = compile(r#"<Border xmlns="https://artic.rs/ui" IsHitTestVisible="false"/>"#)
        .expect("a valid view");

    assert!(
        rust.contains("use ::artic::element::InteractionMethods as _;"),
        "{rust}"
    );
    assert!(
        joined(&rust).contains(".is_hit_test_visible(false)"),
        "{rust}"
    );
}

// Group traits are imported in sorted order, whatever order the document sets them in.
#[test]
fn group_imports_are_sorted() {
    let one = compile(r#"<StackPanel xmlns="https://artic.rs/ui" Margin="1" Background="Red"/>"#)
        .expect("a valid view");
    let other = compile(r#"<StackPanel xmlns="https://artic.rs/ui" Background="Red" Margin="1"/>"#)
        .expect("a valid view");
    let imports = |rust: &str| {
        rust.lines()
            .filter(|line| line.starts_with("use ") && line.contains("Methods"))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        imports(&one),
        [
            "use ::artic::controls::PanelMethods as _;",
            "use ::artic::element::LayoutMethods as _;",
        ]
    );
    assert_eq!(imports(&one), imports(&other));
}

// A negative number is written as the method's argument, so unary minus binds to the literal.
#[test]
fn negative_literal_is_an_argument() {
    let rust =
        compile(r#"<StackPanel xmlns="https://artic.rs/ui" Spacing="-4"/>"#).expect("a valid view");
    assert!(rust.contains(".spacing(-4.0_f32)"), "{rust}");
}

// A property the type and its groups don't have is reported, naming the type.
#[test]
fn unknown_property_reports_error() {
    let errors =
        compile(r#"<Border xmlns="https://artic.rs/ui" Colour="Red"/>"#).expect_err("no Colour");
    assert!(
        errors.contains("`Border` has no property `Colour`"),
        "{errors}"
    );
}

// A rejected value is reported at the attribute with the text parser's message.
#[test]
fn bad_literal_reports_error() {
    let errors = compile(r#"<Border xmlns="https://artic.rs/ui" Padding="wide"/>"#)
        .expect_err("not a thickness");
    assert!(errors.contains("for `Padding`"), "{errors}");
}

// A value type whose `ToRust` writes invalid Rust fails the build naming the property.
#[test]
fn invalid_literal_rust_reports_error() {
    let errors =
        compile(&format!(r#"<Knob xmlns="{TEST_UI}" Shape="x"/>"#)).expect_err("invalid Rust");
    assert!(
        errors.contains("the value of `Shape` was written as invalid Rust: `(`"),
        "{errors}"
    );
}

// An event handler comes with #82.
#[test]
fn event_reports_error() {
    let errors =
        compile(&format!(r#"<Knob xmlns="{TEST_UI}" Pressed="on_press"/>"#)).expect_err("an event");
    assert!(errors.contains("event handlers come with #82"), "{errors}");
}

// Each markup extension names the issue that adds it, and any other is an unknown value provider.
#[test]
fn markup_extensions_report_their_issue() {
    for (value, message) in [
        (
            "{StaticResource Accent}",
            "`{StaticResource}` comes with #112",
        ),
        ("{Binding Name}", "`{Binding}` comes with #94"),
        (
            "{DynamicResource Accent}",
            "`{DynamicResource}` comes with #113",
        ),
        (
            "{TemplateBinding Padding}",
            "`{TemplateBinding}` comes with #85",
        ),
        ("{x:Type Border}", "`{x:Type}` comes with #62"),
        ("{Localize Hello}", "unknown value provider `Localize`"),
    ] {
        let xaml = format!(
            r#"<Border xmlns="https://artic.rs/ui" xmlns:x="https://artic.rs/markup" Padding="{value}"/>"#
        );
        let errors = compile(&xaml).expect_err(value);
        assert!(errors.contains(message), "{value}: {errors}");
    }
}

/// The namespaces for a border with primitives or null values.
const NAMESPACES: &str = r#"xmlns="https://artic.rs/ui" xmlns:m="https://artic.rs/markup""#;

/// Compiles a grid with one excess row in the given wrapper.
fn excess_rows(open: &str, close: &str) {
    let mut xaml = format!(r#"<Grid {NAMESPACES}><Grid.RowDefinitions>{open}"#);
    for _ in 0..=Grid::MAX_TRACKS {
        xaml.push_str("<RowDefinition/>");
    }
    xaml.push_str(close);
    xaml.push_str("</Grid.RowDefinitions></Grid>");

    let Err(errors) = compile(&xaml) else {
        panic!("one row too many");
    };

    assert_eq!(
        messages(&errors),
        ["`RowDefinitions` holds more than 1024 items"]
    );
}

// Individual row elements obey the same limit as a list written as text.
#[test]
fn compiling_implicit_rows_refuses_one_past_the_limit() {
    excess_rows("", "");
}

// Spelling out the list leaves the limit in force.
#[test]
fn compiling_explicit_rows_refuses_one_past_the_limit() {
    excess_rows("<RowDefinitions>", "</RowDefinitions>");
}

/// A border whose property element holds `content`.
fn property_element(property: &str, content: &str) -> String {
    let owner = if property.contains('.') {
        property.to_owned()
    } else {
        format!("Border.{property}")
    };
    format!(r#"<Border {NAMESPACES}><{owner}>{content}</{owner}></Border>"#)
}

mod r#type {
    #[artic_macros::ui_static]
    pub const WIDE: f32 = 24.0;
}

#[artic_macros::ui_static(expose)]
pub static TALL: f32 = 36.0;

/// A border with a width attribute in the markup namespace.
fn width(value: &str) -> String {
    format!(r#"<Border {NAMESPACES} Width="{value}"/>"#)
}

// Any markup prefix reaches the same item by its defining path, including a raw module name.
#[test]
fn static_items_accept_decoded_paths_in_property_attributes() {
    for value in [
        "{m:Static properties::r#type::WIDE}",
        "{m:Static  properties::r#type::WIDE }",
        "{m:Static 'properties::r#type::WIDE'}",
        "{m:Static {}properties::r#type::WIDE}",
        "{m:Static properties::r#type::WID&#69;}",
    ] {
        let rust = joined(&compile(&width(value)).expect("a valid registered item"));
        assert!(
            rust.replace(",)", ")")
                .contains(".width(::core::clone::Clone::clone(&::properties::r#type::WIDE))"),
            "{rust}"
        );
    }
    let source = r#"<Border xmlns="https://artic.rs/ui" xmlns:x="https://artic.rs/markup"
        Desktop.Width="{x:Static properties::TALL}"/>"#;
    let rust = joined(&compile(source).expect("a static on an attached property"));
    assert!(
        rust.contains(concat!(
            "::core::option::Option::Some(",
            "::core::clone::Clone::clone(&::properties::TALL)"
        )),
        "{rust}"
    );
}

// An extension requires one positional text argument whose decoded value is an item path.
#[test]
fn static_items_reject_missing_extra_named_nested_and_malformed_arguments() {
    for value in [
        "{m:Static}",
        "{m:Static a::B, c}",
        "{m:Static a::B c}",
        "{m:Static a :: B}",
        "{m:Static Member=a::B}",
        "{m:Static a::B, Member=c::D}",
        "{m:Static {m:Null}}",
        "{m:Static ''}",
        "{m:Static ' a::B'}",
        "{m:Static B}",
        "{m:Static ::a::B}",
        "{m:Static a::}",
        "{m:Static crate::B}",
        "{m:Static self::B}",
        "{m:Static a::super::B}",
        "{m:Static a::Self::B}",
        "{m:Static a::r#self::B}",
        "{m:Static a::type::B}",
        "{m:Static a::B&lt;f32&gt;}",
        "{m:Static a::B()}",
        "{m:Static a:Type.Member}",
    ] {
        let source = width(value);
        let errors = compile(&source).expect_err(value);
        let column = source.find(value).unwrap() + 1;
        assert_eq!(
            messages(&errors),
            ["`{m:Static}` takes the Rust path of a `#[ui_static]` item"],
            "{value}"
        );
        assert!(
            errors.starts_with(&format!("view.xaml:1:{column}: error:")),
            "{errors}"
        );
        assert!(errors.contains(&"^".repeat(value.len())), "{errors}");
        assert!(errors.contains("help: write the Rust path"), "{errors}");
    }
}

// A path that passes the syntax check still has to match the registered spelling exactly.
#[test]
fn static_items_require_the_defining_path() {
    for path in [
        "a::B",
        "Color::RED",
        "properties::Alias::TALL",
        "properties::tall",
        "properties::WIDE",
        "properties::r#type::wide",
    ] {
        let errors = compile(&width(&format!("{{m:Static {path}}}"))).expect_err(path);
        let message = format!("no `#[ui_static]` item `{path}`");
        assert_eq!(messages(&errors), [message.as_str()]);
        assert!(errors.contains("unknown static item"), "{errors}");
        assert!(
            errors.ends_with(
                "help: mark it `#[ui_static]`, or `#[ui_static(expose)]` for a file loaded at run \
                 time; if it is already marked, its crate must be linked where the view is read: \
                 name the crate once with `use <crate> as _;` in the app for a file it loads, \
                 or in `build.rs` for a compiled view, which also needs the crate in \
                 `[build-dependencies]`"
            ),
            "{errors}"
        );
    }
}

// An item in the crate being built gets the same build-dependency hint as a type there.
#[test]
fn static_item_in_the_app_crate_names_the_build_dependency() {
    let xaml = Xaml::new(artic::xaml::namespaces()).with_app_crate("my-app");
    let errors = compile_as(
        &xaml,
        &width("{m:Static my_app::sizes::WIDE}"),
        "view.xaml",
        &artic::view::crate_paths(),
    )
    .expect_err("the app hasn't been built yet");
    assert_eq!(
        messages(&errors),
        ["no `#[ui_static]` item `my_app::sizes::WIDE`"]
    );
    assert!(
        errors.ends_with(
            "help: mark it `#[ui_static]`, or `#[ui_static(expose)]` for a file loaded at run \
             time; an item defined in `my_app` doesn't exist yet when its build script runs: \
             move `WIDE` to a library crate and add that crate to `[build-dependencies]`"
        ),
        "{errors}"
    );
}

// An item of the wrong type is refused where the extension starts.
#[test]
fn static_item_type_mismatch_points_to_the_extension() {
    let source = format!(r#"<TextBlock {NAMESPACES} Text="{{m:Static properties::TALL}}"/>"#);
    let errors = compile(&source).expect_err("Text takes a String");
    let column = source.find('{').unwrap() + 1;
    assert!(
        errors.starts_with(&format!("view.xaml:1:{column}: error:")),
        "{errors}"
    );
    assert_eq!(
        messages(&errors),
        ["`properties::TALL` is a `f32`, not the `String` `Text` takes"]
    );
    assert!(errors.ends_with("for `Text`"), "{errors}");
}

// Neither an escape nor a property element turns literal text into a static item.
#[test]
fn escaped_and_content_static_spellings_stay_text() {
    let value = "{m:Static properties::TALL}";
    let attribute = format!(r#"<Border {NAMESPACES} ToolTip="{{}}{value}"/>"#);
    let rust = compile(&attribute).expect("escaped text");
    assert!(
        rust.contains(r#"String::from("{m:Static properties::TALL}")"#),
        "{rust}"
    );
    assert_eq!(compile(&property_element("ToolTip", value)), Ok(rust));
    let errors = compile(&property_element("Width", value)).expect_err("literal text");
    let literal = compile(&width(&format!("{{}}{value}"))).expect_err("escaped literal text");
    assert_eq!(messages(&errors), messages(&literal));
}

// The outer extension and the parser keep their own errors.
#[test]
fn static_items_respect_existing_extension_syntax() {
    for (value, message) in [
        ("{ m:Static a::B }", "expected a markup extension name"),
        (
            "{Binding Path={m:Static a::B}}",
            "`{Binding}` comes with #94",
        ),
        ("{m:Null {m:Static a::B}}", "`m:Null` takes no arguments"),
    ] {
        let errors = compile(&width(value)).expect_err(value);
        assert_eq!(messages(&errors), [message]);
    }
}

// Each primitive checks its own spelling and then supplies the same text as an attribute.
#[test]
fn primitives_supply_attribute_text_to_ordinary_and_attached_properties() {
    for (property, content, text) in [
        ("ToolTip", "<m:String/>", ""),
        ("ToolTip", "<m:String></m:String>", ""),
        (
            "ToolTip",
            r#"<m:String xml:space="preserve">  a  b  </m:String>"#,
            "  a  b  ",
        ),
        (
            "ToolTip",
            "<m:String><![CDATA[a < b]]></m:String>",
            "a &lt; b",
        ),
        ("IsEnabled", "<m:Boolean>True</m:Boolean>", "True"),
        ("ToolTip", "<m:Boolean>FALSE</m:Boolean>", "FALSE"),
        ("ToolTip", "<m:Boolean>true</m:Boolean>", "true"),
        ("ZIndex", "  <m:Int32>3</m:Int32>  ", "3"),
        ("Width", "<m:Int32>3</m:Int32>", "3"),
        ("Desktop.Width", "<m:Int32>7</m:Int32>", "7"),
        ("Opacity", "<m:Double>1.5</m:Double>", "1.5"),
        ("Opacity", "<m:Double>NaN</m:Double>", "NaN"),
        ("Opacity", "<m:Double>inf</m:Double>", "inf"),
        ("Opacity", "<m:Double>1e40</m:Double>", "1e40"),
        ("IsEnabled", "<m:Boolean>false</m:Boolean>", "false"),
    ] {
        let attribute = format!(r#"<Border {NAMESPACES} {property}="{text}"/>"#);
        let expected = compile(&attribute).expect("valid attribute text");
        assert_eq!(
            compile(&property_element(property, content)),
            Ok(expected),
            "{content}"
        );
    }
}

// A primitive with invalid text reports its own parser's message and names the primitive.
#[test]
fn invalid_primitive_literals_report_their_typed_conversion_error() {
    for (ty, text, message) in [
        (
            "Int32",
            "3.5",
            "3.5".parse::<i32>().unwrap_err().to_string(),
        ),
        (
            "Int32",
            "99999999999",
            "99999999999".parse::<i32>().unwrap_err().to_string(),
        ),
        ("Int32", " ", "".parse::<i32>().unwrap_err().to_string()),
        (
            "Boolean",
            "yes",
            <bool as artic_core::Written>::from_text("yes").unwrap_err(),
        ),
        (
            "Double",
            "many",
            "many".parse::<f64>().unwrap_err().to_string(),
        ),
    ] {
        let content = format!("<m:{ty}>{text}</m:{ty}>");
        let errors = compile(&property_element("ToolTip", &content)).expect_err("a bad literal");
        assert_eq!(messages(&errors), [message.as_str()]);
        assert!(
            errors
                .lines()
                .any(|line| line.ends_with(&format!("for `m:{ty}`"))),
            "{errors}"
        );
    }
}

// A property can still refuse text that the primitive accepts, at the primitive's text.
#[test]
fn a_property_refusal_points_at_the_primitives_text() {
    let source = property_element("Visibility", "<m:Double>8</m:Double>");
    let errors = compile(&source).expect_err("8 is not a visibility");
    let attribute = compile(r#"<Border xmlns="https://artic.rs/ui" Visibility="8"/>"#).unwrap_err();
    assert_eq!(messages(&errors), messages(&attribute));
    let column = source.find(">8<").unwrap() + 2;
    assert!(
        errors.starts_with(&format!("view.xaml:1:{column}: error:")),
        "{errors}"
    );
    assert!(
        errors
            .lines()
            .any(|line| line.ends_with("for `Visibility`")),
        "{errors}"
    );
}

// A primitive must be the whole property value and contain only literal text.
#[test]
fn mixed_primitives_and_nonliteral_primitive_contents_are_refused() {
    for (content, message) in [
        (
            "<m:Int32>1</m:Int32><m:Int32>2</m:Int32>",
            "`m:Int32` is a value: write it as a property's value",
        ),
        (
            "x<m:Int32>1</m:Int32>",
            "`m:Int32` is a value: write it as a property's value",
        ),
        (
            "<m:Int32>1</m:Int32>x",
            "`m:Int32` is a value: write it as a property's value",
        ),
        (
            "<Border/><m:Int32>1</m:Int32>",
            "`m:Int32` is a value: write it as a property's value",
        ),
        (
            "<m:String><Border/></m:String>",
            "`m:String` takes only literal text",
        ),
        (
            "<m:String><m:Int32>8</m:Int32></m:String>",
            "`m:Int32` is a value: write it as a property's value",
        ),
        (
            "<m:String><m:Null/></m:String>",
            "`m:String` takes only literal text",
        ),
        (
            r#"<m:String Width="8">hello</m:String>"#,
            "`m:String` takes only literal text",
        ),
        (
            r#"<m:String m:Key="title">hello</m:String>"#,
            "resources come with #111",
        ),
    ] {
        let errors = compile(&property_element("ToolTip", content)).expect_err("invalid content");
        assert_eq!(messages(&errors), [message], "{content}");
    }
}

// A provider inside a property element needs the same diagnostic as one in content.
#[test]
fn providers_in_property_elements_report_the_element_spelling() {
    for (provider, example) in [
        ("Null", "{m:Null}"),
        ("Static", "{m:Static …}"),
        ("Type", "{m:Type …}"),
    ] {
        let source = property_element("ToolTip", &format!("<m:{provider}/>"));
        let errors = compile(&source).expect_err("a provider written as an element");
        let message = format!("`m:{provider}` is a value provider, not an element");
        assert_eq!(messages(&errors), [message.as_str()]);
        let help = format!("write it as an attribute value: `{example}`");
        assert!(errors.contains(&help), "{errors}");
    }
}

// Null applies to an optional ordinary or attached attribute, with any markup namespace prefix.
#[test]
fn the_whole_null_extension_sets_an_optional_property() {
    for value in ["{m:Null}", "{m:Null }"] {
        let source = format!(r#"<Border {NAMESPACES} ToolTip="{value}" Desktop.Width="{value}"/>"#);
        let rust = joined(&compile(&source).expect("valid nulls"));
        assert!(
            rust.contains(".interaction.tool_tip.set(::core::option::Option::None)"),
            "{rust}"
        );
        assert!(
            rust.contains("Desktop::set_width(tree,__e0.id(),::core::option::Option::None)"),
            "{rust}"
        );
    }
}

// Escaped braces in an attribute and braces written in element content remain literal text.
#[test]
fn escaped_and_content_null_spellings_remain_text() {
    let property = property_element("ToolTip", "{m:Null}");
    let escaped = "{}{m:Null}";
    let attribute = format!(r#"<Border {NAMESPACES} ToolTip="{escaped}"/>"#);
    let rust = compile(&attribute).expect("escaped text");
    assert!(rust.contains(r#"String::from("{m:Null}")"#), "{rust}");
    assert_eq!(compile(&property), Ok(rust));
}

// Null takes no arguments, and a nested null leaves the outer extension's diagnostic in charge.
#[test]
fn null_arguments_and_unsupported_outer_extensions_are_reported() {
    for (value, message) in [
        ("{ m:Null }", "expected a markup extension name"),
        ("{m:Null a}", "`m:Null` takes no arguments"),
        ("{m:Null A=b}", "`m:Null` takes no arguments"),
        ("{Binding Path={m:Null}}", "`{Binding}` comes with #94"),
        (
            "{m:Int32 3}",
            "a primitive is written as an element, `<m:Int32>3</m:Int32>`",
        ),
    ] {
        let source = format!(r#"<Border {NAMESPACES} ToolTip="{value}"/>"#);
        let errors = compile(&source).expect_err("invalid extension");
        assert_eq!(messages(&errors), [message]);
    }
}

// A value that isn't valid for its property is reported at the value, not at the attribute's name.
#[test]
fn a_bad_value_is_reported_at_the_value() {
    let errors = compile(r#"<Border xmlns="https://artic.rs/ui" Padding="wide"/>"#)
        .expect_err("a bad value");
    assert!(errors.contains(":1:46:"), "{errors}");
}

/// The elements of an explicit property, read before the checker decides what it takes.
fn property_elements(body: &str) -> Vec<&'static str> {
    let source = property_element("Background", body);
    let mut sources = SourceMap::new();
    let file = sources.add("view.xaml", source);
    let language = Xaml::new(artic::xaml::namespaces());
    let registry = Registry::from_link_time().unwrap();
    let (document, diagnostics) = language.read(&sources, file, &registry);
    assert!(diagnostics.is_empty(), "{diagnostics}");
    let root = document.unwrap().root;
    let [
        Member::Property {
            value: Ok(PropertyValue::Elements { elements, span }),
            ..
        },
    ] = root.members.as_slice()
    else {
        panic!(
            "expected one property holding elements, got {:?}",
            root.members
        );
    };
    assert!(!span.is_empty());
    elements
        .iter()
        .map(|element| element.ty.as_ref().unwrap().info.name)
        .collect()
}

// The reader keeps a single element as an element.
#[test]
fn property_holds_a_single_element() {
    assert_eq!(property_elements("<Border/>"), ["Border"]);
}

// Each element reaches the checker in written order.
#[test]
fn property_holds_several_elements() {
    assert_eq!(
        property_elements("<Border/><StackPanel/><Border/>"),
        ["Border", "StackPanel", "Border"]
    );
}

// Blank text between and around elements adds no value.
#[test]
fn property_elements_ignore_indentation() {
    assert_eq!(
        property_elements("  <Border/>\n <StackPanel/>  "),
        ["Border", "StackPanel"]
    );
}

// The first nonblank text among elements is the error, in either order.
#[test]
fn mixed_property_text_points_to_the_first_text() {
    for body in [" x<Border/>y", "<Border/>  x<Border/>y"] {
        let source = property_element("Background", body);
        let errors = compile(&source).expect_err("mixed text and elements");
        let column = source.find("x<").unwrap() + 1;
        assert_eq!(
            messages(&errors),
            ["write the value as text or as elements, not both"]
        );
        assert!(errors.contains(&format!(":1:{column}:")), "{errors}");
    }
}

// A provider written among property elements still requires the attribute form.
#[test]
fn provider_beside_an_element_keeps_its_diagnostic() {
    let source = property_element("Background", "<Border/><m:Null/>");
    let errors = compile(&source).expect_err("a misplaced provider");
    assert_eq!(
        messages(&errors),
        ["`m:Null` is a value provider, not an element"]
    );
}

/// Checks one directive before the back ends see the brush.
fn refuses_on_brush(directive: &str, expected: &str) {
    let mut namespaces = artic::xaml::namespaces();
    namespaces.alias("urn:paint", &["artic_render"]);
    let mut sources = SourceMap::new();
    let source = format!(
        r#"<Border xmlns="https://artic.rs/ui" xmlns:x="https://artic.rs/markup"
                  xmlns:r="urn:paint">
            <Border.Background><r:SolidColorBrush {directive}="card"/></Border.Background>
        </Border>"#
    );
    let at = source.find(directive).unwrap();
    let file = sources.add("view.xaml", source);
    let registry = Registry::from_link_time().unwrap();
    let (document, diagnostics) = Xaml::new(namespaces).read(&sources, file, &registry);
    assert!(diagnostics.is_empty(), "{diagnostics}");
    let mut diagnostics = CappedDiagnostics::new(usize::MAX);
    let view = artic_view::check(&document.unwrap(), &mut diagnostics);
    let diagnostics = diagnostics.finish();
    let errors = diagnostics
        .iter()
        .map(|error| (error.message.as_str(), error.span.start))
        .collect::<Vec<_>>();
    assert_eq!(errors, [(expected, at)]);
    assert!(view.names.is_empty());
}

// The checker reports `x:Name` at the directive on a brush.
#[test]
fn brush_refuses_name() {
    refuses_on_brush(
        "x:Name",
        "x:Name names an element; `SolidColorBrush` is a value",
    );
}

// The checker reports `x:Key` at the directive on a brush.
#[test]
fn brush_refuses_key() {
    refuses_on_brush("x:Key", "resources come with #111");
}

// The checker reports `x:Class` at the directive on a brush.
#[test]
fn brush_refuses_code_type() {
    refuses_on_brush(
        "x:Class",
        "`SolidColorBrush` is a value: it has no code type",
    );
}

// The checker reports `x:FieldModifier` at the directive on a brush.
#[test]
fn brush_refuses_field_visibility() {
    refuses_on_brush(
        "x:FieldModifier",
        "`SolidColorBrush` is a value: it has no field",
    );
}

// The checker reports `x:Uid` at the directive on a brush.
#[test]
fn brush_refuses_uid() {
    refuses_on_brush(
        "x:Uid",
        "`SolidColorBrush` is a value: `x:Uid` applies to an element",
    );
}

// The checker reports `x:DataType` at the directive on a brush.
#[test]
fn brush_refuses_data_type() {
    refuses_on_brush(
        "x:DataType",
        "`SolidColorBrush` is a value: `x:DataType` applies to an element",
    );
}

// A property element holding text sets the property like an attribute.
#[test]
fn property_element_text_becomes_builder_call() {
    let rust = compile(
        r#"<Border xmlns="https://artic.rs/ui"><Border.Padding>4</Border.Padding></Border>"#,
    )
    .expect("a valid view");
    assert!(rust.contains(".padding("), "{rust}");
}

// `x:Key` outside a resource dictionary comes with #111.
#[test]
fn key_reports_error() {
    let errors = compile(
        r#"<Border xmlns="https://artic.rs/ui" xmlns:x="https://artic.rs/markup" x:Key="card"/>"#,
    )
    .expect_err("a key");
    assert!(errors.contains("resources come with #111"), "{errors}");
}

// A problem is rendered at the view's path, line and column, with the line under it.
#[test]
fn diagnostic_renders_file_line_col() {
    let xaml =
        "<StackPanel xmlns=\"https://artic.rs/ui\">\n  <Border\n    Foo=\"1\"/>\n</StackPanel>";
    let errors =
        common::compile_with(xaml, "views/login.xaml", |_, _| {}).expect_err("an unknown property");
    assert_eq!(
        errors.lines().next(),
        Some("views/login.xaml:3:5: error: `Border` has no property `Foo`")
    );
    assert!(errors.contains("3 |     Foo=\"1\"/>"), "{errors}");
}

// Two problems in one view are both reported, in source order.
#[test]
fn multiple_diagnostics_reported() {
    let errors = compile(r#"<StackPanel xmlns="https://artic.rs/ui"><Border Foo="1"/><Border Bar="2"/></StackPanel>"#)
    .expect_err("two unknown properties");
    let foo = errors
        .find("`Border` has no property `Foo`")
        .expect("the first");
    let bar = errors
        .find("`Border` has no property `Bar`")
        .expect("the second");
    assert!(foo < bar, "{errors}");
}

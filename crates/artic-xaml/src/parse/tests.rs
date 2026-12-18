use super::*;
use crate::infoset::{Directive, Member, MemberKey, TypeRef, XamlNamespace, XamlNode};
use artic_diagnostics::Span;
use pretty_assertions::assert_eq;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use xmlparser::{Token, Tokenizer};

/// Parses `text`, panicking on errors, and returns the root node.
fn root(text: &str) -> XamlNode {
    let mut sources = SourceMap::new();
    let file = sources.add("test.xaml", text);
    match parse(&sources, file) {
        Ok(document) => document.root,
        Err(diagnostics) => panic!("unexpected errors: {}", diagnostics.render(&sources)),
    }
}

/// Parses `text`, expecting errors, and returns each error's message with the source text it points
/// at.
fn errors(text: &str) -> Vec<(String, &str)> {
    let mut sources = SourceMap::new();
    let file = sources.add("test.xaml", text);
    let diagnostics = parse(&sources, file).expect_err("the document has errors");
    diagnostics
        .iter()
        .map(|diagnostic| {
            (
                diagnostic.message.clone(),
                &text[diagnostic.span.start..diagnostic.span.end],
            )
        })
        .collect()
}

/// The members of an object node.
fn members(node: &XamlNode) -> &[Member] {
    match node {
        XamlNode::Object { members, .. } => members,
        other => panic!("expected an object, found {other:?}"),
    }
}

/// The member keys of an object node, in order.
fn keys(node: &XamlNode) -> Vec<MemberKey> {
    members(node)
        .iter()
        .map(|member| member.key.clone())
        .collect()
}

/// The text of a value node.
fn text(node: &XamlNode) -> &str {
    match node {
        XamlNode::Value { text, .. } => text,
        other => panic!("expected a value, found {other:?}"),
    }
}

/// The type name of an object node.
fn type_name(node: &XamlNode) -> &str {
    match node {
        XamlNode::Object { ty, .. } => &ty.name,
        other => panic!("expected an object, found {other:?}"),
    }
}

/// The id of the file the helpers above parse: the first one added to a new map.
fn first_file() -> SourceId {
    SourceMap::new().add("test.xaml", "")
}

fn property(name: &str) -> MemberKey {
    MemberKey::Property(name.to_owned())
}

/// The vocabulary most tests declare as their default namespace.
fn ui() -> XamlNamespace {
    XamlNamespace::Uri("urn:ui".into())
}

/// The namespace of an object node's type.
fn namespace(node: &XamlNode) -> &XamlNamespace {
    match node {
        XamlNode::Object { ty, .. } | XamlNode::MarkupExtension { ty, .. } => &ty.namespace,
        other => panic!("expected an object or extension, found {other:?}"),
    }
}

fn attached(
    prefix: Option<&str>,
    owner: &str,
    namespace: XamlNamespace,
    name: &str,
    span: Span,
) -> MemberKey {
    MemberKey::Attached {
        owner: TypeRef {
            prefix: prefix.map(str::to_owned),
            name: owner.to_owned(),
            namespace,
            span,
        },
        name: name.to_owned(),
    }
}

// An attribute becomes a property member holding its value.
#[test]
fn attributes_are_properties() {
    let root = root(r#"<Button xmlns="urn:ui" Width="100" Content="OK"/>"#);

    assert_eq!(type_name(&root), "Button");
    assert_eq!(keys(&root), [property("Width"), property("Content")]);
    assert_eq!(text(&members(&root)[0].value[0]), "100");
}

// `xmlns` attributes become namespace declarations, not members.
#[test]
fn xmlns_attributes_are_namespace_declarations() {
    let root = root(r#"<Page xmlns="urn:ui" xmlns:x="https://artic.rs/markup"/>"#);

    let XamlNode::Object {
        namespaces,
        members,
        ..
    } = &root
    else {
        unreachable!()
    };
    let declared: Vec<_> = namespaces
        .iter()
        .map(|namespace| (namespace.prefix.as_deref(), namespace.uri.as_str()))
        .collect();
    assert_eq!(
        declared,
        [(None, "urn:ui"), (Some("x"), "https://artic.rs/markup")]
    );
    assert!(members.is_empty());
}

// Attributes in the markup namespace are directives.
#[test]
fn markup_attributes_are_directives() {
    let root =
        root(r#"<Button xmlns="urn:ui" xmlns:x="https://artic.rs/markup" x:Name="ok" x:Key="k"/>"#);

    assert_eq!(
        keys(&root),
        [
            MemberKey::Directive(Directive::Name),
            MemberKey::Directive(Directive::Key)
        ]
    );
}

// `Owner.Name` attributes are attached members, the element's own type as owner included: only the
// registry knows whether that type has a property of the name, so the back ends decide.
#[test]
fn dotted_attributes_are_attached_properties() {
    let source = r#"<Button xmlns="urn:ui" xmlns:d="urn:dock" Grid.Row="1" d:Dock.Side="Left" Button.Width="2"/>"#;
    let root = root(source);

    let span = |owner: &str| {
        let start = source.find(owner).expect("owner in source");
        Span::new(first_file(), start, start + owner.len())
    };
    let owner_of = |member: &str| {
        let start = source.find(member).expect("member in source");
        Span::new(
            first_file(),
            start,
            start + member.find('.').expect("a dotted member"),
        )
    };
    assert_eq!(
        keys(&root),
        [
            attached(None, "Grid", ui(), "Row", span("Grid")),
            attached(
                Some("d"),
                "Dock",
                XamlNamespace::Uri("urn:dock".into()),
                "Side",
                span("d:Dock")
            ),
            attached(None, "Button", ui(), "Width", owner_of("Button.Width")),
        ]
    );
}

// `<Type.Name>` elements are dotted members, whatever their owner, with the value inside.
#[test]
fn property_elements() {
    let source = "<Button xmlns=\"urn:ui\"><Button.Content><Image/></Button.Content><Grid.Row>1</Grid.Row></Button>";
    let root = root(source);

    let owner_of = |member: &str| {
        let start = source.find(member).expect("member in source");
        Span::new(
            first_file(),
            start,
            start + member.find('.').expect("a dotted member"),
        )
    };
    assert_eq!(
        keys(&root),
        [
            attached(None, "Button", ui(), "Content", owner_of("Button.Content")),
            attached(None, "Grid", ui(), "Row", owner_of("Grid.Row")),
        ]
    );
    assert_eq!(type_name(&members(&root)[0].value[0]), "Image");
    assert_eq!(text(&members(&root)[1].value[0]), "1");
}

// Text and child objects go, in document order, into one content member after the other members.
#[test]
fn content_is_one_member_in_document_order() {
    let root = root("<Panel xmlns=\"urn:ui\">a<Image/>b<Panel.Tag>t</Panel.Tag></Panel>");

    assert!(
        matches!(&keys(&root)[..], [MemberKey::Attached { name, .. }, MemberKey::Content] if name == "Tag")
    );
    let content = &members(&root)[1].value;
    assert_eq!(content.len(), 3);
    assert_eq!(text(&content[0]), "a");
    assert_eq!(type_name(&content[1]), "Image");
    assert_eq!(text(&content[2]), "b");
}

// Entities are decoded, CDATA is kept verbatim, and adjacent text and CDATA merge into one value.
#[test]
fn text_and_cdata_merge_into_one_value() {
    let root = root("<Text xmlns=\"urn:ui\">a &amp; <![CDATA[<b> &amp;]]> c</Text>");

    let content = &members(&root)[0].value;
    assert_eq!(content.len(), 1);
    assert_eq!(text(&content[0]), "a & <b> &amp; c");
}

/// The text of a value node as written, before whitespace normalization.
fn raw(node: &XamlNode) -> &str {
    match node {
        XamlNode::Value { raw, .. } => raw,
        other => panic!("expected a value, found {other:?}"),
    }
}

// Whitespace-only text between elements adds nothing, but keeps its raw text for types whose
// whitespace is significant.
#[test]
fn raw_text_is_kept() {
    let root = root("<Panel xmlns=\"urn:ui\">\n  <Image/>\n</Panel>");

    let content = &members(&root)[0].value;
    assert_eq!((text(&content[0]), raw(&content[0])), ("", "\n  "));
    assert_eq!((text(&content[2]), raw(&content[2])), ("", "\n"));
}

// Text is trimmed at the edges of its element and collapsed; text beside a child keeps that space.
#[test]
fn element_text_is_normalized() {
    let root = root("<Text xmlns=\"urn:ui\">\n  Hello\t <Bold> world </Bold> !\n</Text>");

    let content = &members(&root)[0].value;
    assert_eq!(text(&content[0]), "Hello ");
    assert_eq!(text(&members(&content[1])[0].value[0]), "world");
    assert_eq!(text(&content[2]), " !");
}

// A property element's content is normalized at its own tags.
#[test]
fn property_element_text_is_normalized() {
    let root =
        root("<Button xmlns=\"urn:ui\"><Button.Content>\n  Click  me\n</Button.Content></Button>");

    assert_eq!(text(&members(&root)[0].value[0]), "Click me");
}

// `xml:space="preserve"` keeps text as written in its subtree, and a nested `default` restores the
// rules; the attribute itself is consumed, not a member.
#[test]
fn xml_space_preserve_and_nested_default() {
    let root = root(
        r#"<Panel xmlns="urn:ui" xml:space="preserve">  a  <Panel xml:space="default">  b  </Panel><Text>  c  </Text></Panel>"#,
    );

    let content = &members(&root)[0].value;
    assert_eq!(text(&content[0]), "  a  ");
    assert_eq!(text(&members(&content[1])[0].value[0]), "b");
    assert_eq!(text(&members(&content[2])[0].value[0]), "  c  ");
    assert_eq!(keys(&root), [MemberKey::Content]);
}

// `xml:space` accepts only `default` and `preserve`.
#[test]
fn bad_xml_space_is_an_error() {
    let found = errors(r#"<Panel xmlns="urn:ui" xml:space="keep"/>"#);

    assert_eq!(
        found,
        [(
            "`xml:space` must be `default` or `preserve`".to_owned(),
            "keep"
        )]
    );
}

// Attribute values are normalized as XML requires: whitespace characters become spaces.
#[test]
fn attribute_values_are_normalized() {
    let root = root("<Text xmlns=\"urn:ui\" Value=\"a\r\nb\tc &amp; &#10;\"/>");

    assert_eq!(text(&members(&root)[0].value[0]), "a b c & \n");
}

// Attribute values in braces are markup extensions, for directives too; `xmlns` values stay text.
#[test]
fn braced_attributes_are_markup_extensions() {
    let source = r#"<Button xmlns="urn:ui" xmlns:x="https://artic.rs/markup" xmlns:a="{urn}" Text="{Binding Name}" x:Key="{x:Type Button}" Tag="{}{x}"/>"#;
    let root = root(source);

    let XamlNode::Object { namespaces, .. } = &root else {
        unreachable!()
    };
    assert_eq!(namespaces[2].uri, "{urn}");
    let values: Vec<_> = members(&root)
        .iter()
        .map(|member| &member.value[0])
        .collect();
    assert!(matches!(values[0], XamlNode::MarkupExtension { ty, .. } if ty.name == "Binding"));
    assert!(matches!(values[1], XamlNode::MarkupExtension { ty, .. } if ty.name == "Type"));
    assert_eq!(text(values[2]), "{x}");
}

// A malformed markup extension drops its attribute, and the rest of the document is still checked.
#[test]
fn markup_extension_errors_are_collected() {
    let found = errors(
        r#"<Button xmlns="urn:ui" Text="{Binding" Tag="{A 'x}"><Button.Tag a="1"/></Button>"#,
    );

    let messages: Vec<_> = found.iter().map(|(message, _)| message.as_str()).collect();
    assert_eq!(
        messages,
        [
            "markup extension `{Binding` is never closed",
            "quoted value is never closed",
            "a property element can't have attributes",
        ]
    );
}

// Comments, the XML declaration and processing instructions are dropped.
#[test]
fn comments_and_declarations_are_dropped() {
    let root = root(
        "<?xml version=\"1.0\"?>\n<!-- top --><Panel xmlns=\"urn:ui\"><!-- inside --><?pi data?></Panel>\n",
    );

    assert_eq!(type_name(&root), "Panel");
    assert!(members(&root).is_empty());
}

// Every node and member points at the source text it came from.
#[test]
fn spans_point_at_source() {
    let source = r#"<ui:Button xmlns:ui="urn:ui" Width="100">OK<ui:Button.Tag/></ui:Button>"#;
    let root = root(source);
    let at = |span: Span| &source[span.start..span.end];

    let XamlNode::Object {
        ty,
        members,
        namespaces,
        span,
    } = &root
    else {
        unreachable!()
    };
    assert_eq!(at(*span), source);
    assert_eq!(at(ty.span), "ui:Button");
    assert_eq!(at(namespaces[0].span), r#"xmlns:ui="urn:ui""#);
    assert_eq!(at(members[0].span), "Width");
    assert_eq!(at(members[0].value[0].span()), "100");
    assert_eq!(at(members[1].span), "ui:Button.Tag");
    assert_eq!(at(members[2].span), "OK");
}

// Malformed XML stops parsing with one error at the position the tokenizer reports: for a bad
// attribute, where the attribute starts.
#[test]
fn malformed_xml_reports_span() {
    let source = "<Panel xmlns=\"urn:ui\">\n  <Image Width=100/>\n</Panel>";

    let found = errors(source);

    assert_eq!(found.len(), 1);
    assert!(found[0].0.starts_with("malformed XML"), "{}", found[0].0);
    let offset = source.find(" Width").expect("attribute in source");
    let mut sources = SourceMap::new();
    let file = sources.add("test.xaml", source);
    let diagnostics = parse(&sources, file).expect_err("malformed");
    let span = diagnostics.iter().next().expect("one error").span;
    assert_eq!((span.start, span.end), (offset, offset));
}

// Type resolution stops at the cap within the same attribute, before the next token.
#[test]
fn markup_types_stop_at_the_error_cap() {
    let source = r#"<R xmlns="https://artic.rs/ui" A="{Trigger {DataTrigger}, {EventTrigger}}"/>"#;
    let mut sources = SourceMap::new();
    let file = sources.add("test.xaml", "");
    let limits = Limits::default().with_max_errors(1);
    let mut builder = Builder::new(file, sources.get(file), limits);
    let mut tokens = Tokenizer::from(source).map(Result::unwrap).peekable();
    while let Some(token) = tokens.next() {
        assert_eq!(builder.token(token).is_err(), tokens.peek().is_none());
    }

    let errors = builder.run().unwrap_err();
    let mut errors = errors.iter();
    let first = errors.next().unwrap();
    assert!(first.message.starts_with("`Trigger` isn't supported"));
    let summary = errors.next().unwrap();
    assert_eq!(summary.message, "too many errors; parsing stopped after 1");
    assert_eq!(summary.span, first.span);
    assert!(errors.next().is_none());
}

// An out-of-order attribute keeps its token kind and location in the diagnostic.
#[test]
fn out_of_order_diagnostic_keeps_the_token_kind_and_span() {
    let mut sources = SourceMap::new();
    let file = sources.add("test.xaml", r#"<Panel xmlns="urn:ui"/>"#);
    let span = Span::new(file, 7, 12);
    let mut builder = Builder::new(file, sources.get(file), Limits::default());

    let _fatal = builder.out_of_order(span, "an attribute");
    let diagnostics = builder.run().expect_err("a recorded error");
    let errors: Vec<_> = diagnostics
        .iter()
        .map(|diagnostic| (diagnostic.message.as_str(), diagnostic.span))
        .collect();
    assert_eq!(errors, [("malformed XML: an attribute out of order", span)]);
}

/// Gives a new builder the tokens of `source` at `order`, a sequence the tokenizer never produces,
/// and returns the first error's message and the source text it points at. Only the last token may
/// be refused.
fn refused_token<'a>(source: &'a str, order: &[usize]) -> (String, &'a str) {
    let tokens: Vec<Token> = Tokenizer::from(source)
        .map(|token| token.expect("a token"))
        .collect();
    let mut sources = SourceMap::new();
    let file = sources.add("test.xaml", "");
    let mut builder = Builder::new(file, sources.get(file), Limits::default());
    let (&last, earlier) = order.split_last().expect("at least one token");
    for &index in earlier {
        assert!(builder.token(tokens[index]).is_ok(), "token {index}");
    }

    let refused = catch_unwind(AssertUnwindSafe(|| builder.token(tokens[last]).is_err()));

    assert!(refused.expect("the builder doesn't panic"), "token {last}");
    first_error(builder, source)
}

/// The first error `builder` recorded: its message and the text of `source` it points at.
fn first_error<'a>(builder: Builder<'_>, source: &'a str) -> (String, &'a str) {
    let diagnostics = builder.run().expect_err("a recorded error");
    let error = diagnostics.iter().next().expect("one error");
    (
        error.message.clone(),
        &source[error.span.start..error.span.end],
    )
}

// An attribute outside a start tag is reported at the attribute.
#[test]
fn an_attribute_without_a_start_tag_is_reported() {
    let (message, at) = refused_token(r#"<R A="1"/>"#, &[1]);

    assert_eq!(message, "malformed XML: an attribute out of order");
    assert_eq!(at, r#"A="1""#);
}

// The end of a start tag that never started is reported at that end.
#[test]
fn a_terminator_without_a_start_tag_is_reported() {
    let (message, at) = refused_token("<R/>", &[1]);

    assert_eq!(
        message,
        "malformed XML: a start-tag terminator out of order"
    );
    assert_eq!(at, "/>");
}

// An end tag with no open element is reported at the end tag.
#[test]
fn an_end_tag_without_an_open_element_is_reported() {
    let (message, at) = refused_token("<R></R>", &[2]);

    assert_eq!(message, "malformed XML: an end tag out of order");
    assert_eq!(at, "</R>");
}

// Closing with no open element is reported; no token alone gets this far, so this calls `close`.
#[test]
fn closing_without_an_open_element_is_reported() {
    let source = "<R/>";
    let Some(Ok(Token::ElementEnd { span: end, .. })) = Tokenizer::from(source).nth(1) else {
        panic!("an element end");
    };
    let mut sources = SourceMap::new();
    let file = sources.add("test.xaml", "");
    let mut builder = Builder::new(file, sources.get(file), Limits::default());

    let refused = catch_unwind(AssertUnwindSafe(|| builder.close(end).is_err()));

    assert!(refused.expect("the builder doesn't panic"));
    let (message, at) = first_error(builder, source);
    assert_eq!(message, "malformed XML: an end tag out of order");
    assert_eq!(at, "/>");
}

// Text outside every element is reported at the text.
#[test]
fn text_without_an_open_element_is_reported() {
    let (message, at) = refused_token("<R>words</R>", &[2]);

    assert_eq!(message, "malformed XML: text out of order");
    assert_eq!(at, "words");
}

// A property element left inside another, its parent closed early, is reported where it closes.
#[test]
fn a_property_element_closing_into_a_property_element_is_reported() {
    let source = r#"<R xmlns="urn:ui"><R.X><A><A.Y></A><e/>"#;

    let (message, at) = refused_token(source, &[0, 1, 2, 3, 4, 5, 6, 7, 9, 11]);

    assert_eq!(message, "malformed XML: a property element out of order");
    assert_eq!(at, "/>");
}

// Text after a complete root produces one error about the extra content.
#[test]
fn malformed_xml_after_a_valid_root_has_one_diagnostic() {
    let found = errors(r#"<Panel xmlns="urn:ui"/>extra"#);

    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].0,
        "expected one root element, found more content after it"
    );
}

// A wrong end tag points at itself and at the start tag it should close.
#[test]
fn mismatched_end_tag() {
    let source = "<Panel xmlns=\"urn:ui\"><Image></Panel>";
    let mut sources = SourceMap::new();
    let file = sources.add("test.xaml", source);

    let diagnostics = parse(&sources, file).expect_err("mismatched");

    let error = diagnostics.iter().next().expect("one error");
    assert_eq!(error.message, "expected `</Image>`, found `</Panel>`");
    assert_eq!(&source[error.span.start..error.span.end], "</Panel>");
    let opened = &error.labels[0];
    assert_eq!(&source[opened.span.start..opened.span.end], "Image");
    assert_eq!(opened.message, "opened here");
}

// An element still open at the end of the file is reported there, pointing back at its start tag.
#[test]
fn unclosed_element() {
    let source = "<Panel xmlns=\"urn:ui\"><Image/>";
    let mut sources = SourceMap::new();
    let file = sources.add("test.xaml", source);

    let diagnostics = parse(&sources, file).expect_err("unclosed");

    let error = diagnostics.iter().next().expect("one error");
    assert_eq!(error.message, "`<Panel>` is never closed");
    assert_eq!(
        (error.span.start, error.span.end),
        (source.len(), source.len())
    );
    assert_eq!(
        &source[error.labels[0].span.start..error.labels[0].span.end],
        "Panel"
    );
}

// The document needs exactly one root element, and it must be an object element.
#[test]
fn root_problems() {
    assert_eq!(
        errors("<!-- nothing -->"),
        [("expected one root element".to_owned(), "<!-- nothing -->")]
    );
    assert_eq!(
        errors("<A xmlns=\"urn:ui\"/><B/>"),
        [(
            "expected one root element, found more content after it".to_owned(),
            ""
        )]
    );
    assert_eq!(
        errors("<A.B/>"),
        [(
            "the root element can't be a property element".to_owned(),
            "A.B"
        )]
    );
}

// A DTD is rejected.
#[test]
fn dtd_is_an_error() {
    let found = errors("<!DOCTYPE Panel><Panel xmlns=\"urn:ui\"/>");

    assert_eq!(
        found,
        [(
            "DTDs aren't supported in XAML".to_owned(),
            "<!DOCTYPE Panel>"
        )]
    );
}

// Entity declarations stop at the DTD, and a custom entity by itself is unknown.
#[test]
fn entity_declarations_and_external_entities_are_refused() {
    let declared = errors(
        r#"<!DOCTYPE Root [<!ENTITY example SYSTEM "urn:example:unused">]><Root xmlns="urn:ui">&example;</Root>"#,
    );
    assert_eq!(declared.len(), 1);
    assert_eq!(declared[0].0, "DTDs aren't supported in XAML");

    let undeclared = errors(r#"<Root xmlns="urn:ui">&example;</Root>"#);
    assert_eq!(undeclared.len(), 1);
    assert!(undeclared[0].0.starts_with("unknown entity `&example;`"));
    assert_eq!(undeclared[0].1, "&example;");
}

// A member set twice, by attribute or property element, is an error pointing at both.
#[test]
fn duplicate_members() {
    let found = errors(r#"<Button xmlns="urn:ui" Width="1" Width="2" Grid.Row="1" Grid.Row="2"/>"#);
    let twice = "this member is set twice on the same element".to_owned();
    assert_eq!(found, [(twice.clone(), "Width"), (twice, "Grid.Row")]);

    let source = r#"<Button xmlns="urn:ui"><Grid.Row>1</Grid.Row><Grid.Row>2</Grid.Row></Button>"#;
    let mut sources = SourceMap::new();
    let file = sources.add("test.xaml", source);
    let diagnostics = parse(&sources, file).expect_err("duplicate");
    let error = diagnostics.iter().next().expect("one error");
    assert_eq!(&source[error.span.start..error.span.end], "Grid.Row");
    assert_eq!(
        error.span.start,
        source.rfind("<Grid.Row>").expect("the second") + 1
    );
}

// Misplaced attributes and elements are all reported, not only the first.
#[test]
fn mapping_errors_are_collected() {
    let found = errors(
        r#"<Button xmlns="urn:ui" xmlns:ui="urn:ui" ui:Width="1"><Button.Tag a="1"><Grid.Row/></Button.Tag></Button>"#,
    );

    assert_eq!(
        found,
        [
            ("`ui:Width` names no property".to_owned(), "ui:Width"),
            ("a property element can't have attributes".to_owned(), "a"),
            (
                "a property element can't contain a property element".to_owned(),
                "Grid.Row"
            ),
        ]
    );
}

// An unknown entity is an error at the entity, wherever it appears.
#[test]
fn unknown_entities_are_errors() {
    let found = errors(r#"<Text xmlns="urn:ui" Value="&nbsp;">&copy;</Text>"#);

    assert_eq!(found.len(), 2);
    assert_eq!(found[0].1, "&nbsp;");
    assert_eq!(found[1].1, "&copy;");
}

// The default namespace and the markup namespace resolve on elements, owners and extensions.
#[test]
fn default_and_markup_namespaces_resolve() {
    let root = root(
        r#"<Button xmlns="urn:ui" xmlns:x="https://artic.rs/markup" Tag="{x:Null}" Text="{Binding}"><x:String/></Button>"#,
    );

    assert_eq!(namespace(&root), &ui());
    let values: Vec<_> = members(&root)
        .iter()
        .map(|member| &member.value[0])
        .collect();
    assert_eq!(namespace(values[0]), &XamlNamespace::Markup);
    assert_eq!(namespace(values[1]), &ui());
    assert_eq!(
        namespace(&members(&root)[2].value[0]),
        &XamlNamespace::Markup
    );
}

// A `using:` prefix stands for the Rust module path after it.
#[test]
fn using_prefix_resolves_to_path() {
    let root = root(r#"<v:Card xmlns:v="using:my_app::views"/>"#);

    assert_eq!(
        namespace(&root),
        &XamlNamespace::Using("my_app::views".into())
    );
}

// An inner declaration shadows an outer one for its element and descendants, and ends with them.
#[test]
fn nested_xmlns_shadows_outer() {
    let root = root(
        r#"<v:Page xmlns:v="using:app::views"><v:Panel xmlns:v="using:app::widgets"><v:Card/></v:Panel><v:Header/></v:Page>"#,
    );

    let panel = &members(&root)[0].value[0];
    let card = &members(panel)[0].value[0];
    let header = &members(&root)[0].value[1];
    let views = XamlNamespace::Using("app::views".into());
    let widgets = XamlNamespace::Using("app::widgets".into());
    assert_eq!(
        [
            namespace(&root),
            namespace(panel),
            namespace(card),
            namespace(header)
        ],
        [&views, &widgets, &widgets, &views]
    );
}

// An element's declarations apply to the whole element, including names written before them.
#[test]
fn declarations_apply_to_their_whole_element() {
    let root = root(r#"<a:Card a:Dock.Side="Left" xmlns:a="using:app::widgets"/>"#);

    let widgets = XamlNamespace::Using("app::widgets".into());
    assert_eq!(namespace(&root), &widgets);
    assert!(
        matches!(&keys(&root)[0], MemberKey::Attached { owner, .. } if owner.namespace == widgets)
    );
}

// Directives are recognized by namespace, not by the letters of the prefix.
#[test]
fn directives_follow_the_markup_namespace() {
    let root = root(r#"<Button xmlns="urn:ui" xmlns:m="https://artic.rs/markup" m:Name="ok"/>"#);
    assert_eq!(keys(&root), [MemberKey::Directive(Directive::Name)]);

    let found = errors(r#"<Button xmlns="urn:ui" xmlns:x="urn:other" x:Name="ok"/>"#);
    assert_eq!(found, [("`x:Name` names no property".to_owned(), "x:Name")]);
}

// Two prefixes for one namespace resolve an owner to the same namespace as the element's type.
#[test]
fn prefixes_are_aliases() {
    let root = root(
        r#"<a:Button xmlns:a="urn:ui" xmlns:b="urn:ui"><b:Button.Content>x</b:Button.Content></a:Button>"#,
    );

    assert!(
        matches!(&keys(&root)[0], MemberKey::Attached { owner, .. } if owner.namespace == ui() && owner.name == "Button")
    );
}

// An undeclared prefix, or a missing default namespace, is reported once, at its first use.
#[test]
fn undeclared_prefixes_are_reported_once() {
    let found = errors(r#"<Panel><a:Card/><a:Card/><Image/></Panel>"#);

    assert_eq!(
        found,
        [
            ("no default namespace is declared".to_owned(), "Panel"),
            ("prefix `a` is not declared".to_owned(), "a"),
        ]
    );
}

/// Parses `text`, expecting errors, and returns each error's message, the text it points at, and
/// its help.
fn errors_with_help(text: &str) -> Vec<(String, &str, Option<String>)> {
    let mut sources = SourceMap::new();
    let file = sources.add("test.xaml", text);
    let diagnostics = parse(&sources, file).expect_err("the document has errors");
    diagnostics
        .iter()
        .map(|diagnostic| {
            let at = &text[diagnostic.span.start..diagnostic.span.end];
            (diagnostic.message.clone(), at, diagnostic.help.clone())
        })
        .collect()
}

// The Microsoft `x:` URI is rejected on its declaration, with the artic URI under the same prefix;
// its uses are still directives, so they add no errors.
#[test]
fn microsoft_x_uri_rejected_with_hint() {
    let found = errors_with_help(
        r#"<Button xmlns="urn:ui" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml" x:Name="ok"/>"#,
    );

    assert_eq!(
        found,
        [(
            "`http://schemas.microsoft.com/winfx/2006/xaml` isn't supported: artic's XAML language namespace has its own URI"
                .to_owned(),
            r#"xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml""#,
            Some(r#"use `xmlns:x="https://artic.rs/markup"`"#.to_owned()),
        )]
    );
}

// The WPF presentation URI is rejected with the artic UI URI.
#[test]
fn wpf_presentation_uri_rejected_with_hint() {
    let found = errors_with_help(
        r#"<Button xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"/>"#,
    );

    assert_eq!(
        found[0].0,
        "`http://schemas.microsoft.com/winfx/2006/xaml/presentation` isn't supported: artic's controls are their own vocabulary"
    );
    assert_eq!(
        found[0].2.as_deref(),
        Some(r#"use `xmlns="https://artic.rs/ui"`"#)
    );
    assert_eq!(found.len(), 1);
}

// `clr-namespace:` is rejected with a `using:` path made from the .NET namespace.
#[test]
fn clr_namespace_rejected_with_hint() {
    let found =
        errors_with_help(r#"<v:Card xmlns:v="clr-namespace:MyApp.ViewModels;assembly=MyApp"/>"#);

    assert_eq!(
        found,
        [(
            "`clr-namespace:` isn't supported: prefixes map to Rust modules, not .NET namespaces".to_owned(),
            r#"xmlns:v="clr-namespace:MyApp.ViewModels;assembly=MyApp""#,
            Some(r#"artic maps prefixes to Rust modules; for example `xmlns:v="using:my_app::view_models"`"#.to_owned()),
        )]
    );
}

// A `using:` path must be a module path from a crate name, each segment an identifier by Unicode's
// XID rules; the error points at the bad segment, as written (`Vec&lt;T&gt;` is `Vec<T>` once
// decoded).
#[test]
fn invalid_using_paths_are_errors() {
    let cases = [
        ("using:", "`using:` needs a Rust module path", ""),
        (
            "using:crate::views",
            "a `using:` path starts with a crate name",
            "crate",
        ),
        (
            "using:Self::views",
            "a `using:` path starts with a crate name",
            "Self",
        ),
        (
            "using:::app",
            "a `using:` path starts with a crate name",
            "",
        ),
        ("using:app::::views", "empty segment in a `using:` path", ""),
        ("using:app::", "empty segment in a `using:` path", ""),
        (
            "using:my-app::views",
            "`my-app` isn't a Rust identifier",
            "my-app",
        ),
        (
            "using:app::Vec&lt;T&gt;",
            "`Vec<T>` isn't a Rust identifier",
            "Vec&lt;T&gt;",
        ),
        ("using:app::type", "`type` is a Rust keyword", "type"),
        (
            "using:app::a\u{2E2F}",
            "`a\u{2E2F}` isn't a Rust identifier",
            "a\u{2E2F}",
        ),
    ];
    for (uri, message, at) in cases {
        let source = format!(r#"<v:Card xmlns:v="{uri}"/>"#);
        assert_eq!(errors(&source), [(message.to_owned(), at)], "for {uri:?}");
    }
}

// An empty URI, a reserved prefix and a prefix declared twice on one element are errors.
#[test]
fn bad_declarations_are_errors() {
    let found = errors(
        r#"<Button xmlns="urn:ui" xmlns:a="" xmlns:xml="urn:x" xmlns:b="urn:b" xmlns:b="urn:c"/>"#,
    );

    assert_eq!(
        found,
        [
            ("a namespace can't be empty".to_owned(), r#"xmlns:a="""#),
            (
                "the `xml` prefix is reserved".to_owned(),
                r#"xmlns:xml="urn:x""#
            ),
            (
                "prefix `b` is declared twice on this element".to_owned(),
                r#"xmlns:b="urn:c""#
            ),
        ]
    );
}

/// The artic namespaces the rejection tests declare: triggers are rejected only in the artic UI
/// vocabulary.
const ARTIC: &str = r#"xmlns="https://artic.rs/ui" xmlns:x="https://artic.rs/markup""#;

// Each construct of the spec's "Not supported" list is rejected at its name, in every form it can
// take, with the reason and what to write instead.
#[test]
fn unsupported_constructs_are_rejected() {
    let triggers = (
        "styles react to state with selectors",
        "use a selector with a pseudo-class, like `Button:pointerover`",
    );
    let construction = "objects are created with `Default`, then their properties are set";
    let cases = [
        (
            r#"<Button {} x:Shared="False"/>"#,
            "x:Shared",
            "each resource is created once and shared",
            "create one instance per use with a template",
        ),
        (
            r#"<Button {} x:Subclass="a::B"/>"#,
            "x:Subclass",
            "the `x:Class` struct is the view's type",
            "remove `x:Subclass`",
        ),
        (
            r#"<Button {} x:TypeArguments="x:String"/>"#,
            "x:TypeArguments",
            "no generics from XAML in v1",
            "use a concrete type, or wrap the generic type in a non-generic one in Rust",
        ),
        (
            r#"<Button {} x:FactoryMethod="new"/>"#,
            "x:FactoryMethod",
            construction,
            "set properties instead of calling a factory method",
        ),
        (
            "<Panel {}><x:Arguments/></Panel>",
            "x:Arguments",
            construction,
            "set properties instead of passing constructor arguments",
        ),
        (
            "<Panel {}><x:Code/></Panel>",
            "x:Code",
            "views' logic is Rust, not inline code",
            "put the code in the view's `#[ui_class]` struct",
        ),
        (
            r#"<Button {} Tag="{x:Reference other}"/>"#,
            "x:Reference",
            "elements refer to each other through bindings",
            "use `{Binding ElementName=name}`",
        ),
        (
            "<Style {}><Trigger/></Style>",
            "Trigger",
            triggers.0,
            triggers.1,
        ),
        (
            "<Style {}><MultiTrigger/></Style>",
            "MultiTrigger",
            triggers.0,
            triggers.1,
        ),
        (
            "<Style {}><DataTrigger/></Style>",
            "DataTrigger",
            triggers.0,
            triggers.1,
        ),
        (
            "<Style {}><MultiDataTrigger/></Style>",
            "MultiDataTrigger",
            triggers.0,
            triggers.1,
        ),
        (
            "<Style {}><EventTrigger/></Style>",
            "EventTrigger",
            triggers.0,
            triggers.1,
        ),
    ];
    for (template, construct, reason, suggestion) in cases {
        let source = template.replace("{}", ARTIC);
        let found = errors_with_help(&source);
        let message = format!("`{construct}` isn't supported: {reason}");
        assert_eq!(
            found,
            [(message, construct, Some(suggestion.to_owned()))],
            "in {source}"
        );
    }
}

// Any other name in the markup namespace is rejected with what the namespace has, whatever prefix
// it's written with.
#[test]
fn unknown_x_directive_rejected() {
    let source = format!(
        r#"<Button {ARTIC} xmlns:m="https://artic.rs/markup" x:Foo="1" Tag="{{m:Bar}}"><x:Baz/></Button>"#
    );

    let found = errors_with_help(&source);

    let messages: Vec<_> = found
        .iter()
        .map(|(message, at, _)| (message.as_str(), *at))
        .collect();
    assert_eq!(
        messages,
        [
            ("`x:Foo` isn't part of the XAML language namespace", "x:Foo"),
            ("`m:Bar` isn't part of the XAML language namespace", "m:Bar"),
            ("`x:Baz` isn't part of the XAML language namespace", "x:Baz"),
        ]
    );
    assert!(
        found[0]
            .2
            .as_deref()
            .is_some_and(|help| help.starts_with("it has directives `x:Name`"))
    );
}

// A rejected name in the markup namespace is caught under any prefix.
#[test]
fn rejections_follow_the_markup_namespace() {
    let found = errors(
        r#"<Panel xmlns="https://artic.rs/ui" xmlns:m="https://artic.rs/markup"><m:Code/></Panel>"#,
    );

    assert_eq!(
        found,
        [(
            "`x:Code` isn't supported: views' logic is Rust, not inline code".to_owned(),
            "m:Code"
        )]
    );
}

// Triggers are rejected only in the artic UI vocabulary: an app's own `Trigger` type is fine.
#[test]
fn own_trigger_types_are_allowed() {
    let root = root(
        r#"<Style xmlns="https://artic.rs/ui" xmlns:my="using:my_app::styles"><my:Trigger/></Style>"#,
    );

    assert_eq!(type_name(&members(&root)[0].value[0]), "Trigger");
}

// The table holds every construct of the spec's "Not supported" list (§4) the parser can detect;
// loose XAML of types not marked `XamlType` needs the registry.
#[test]
fn table_lists_the_spec_constructs() {
    let spec = [
        "x:Code",
        "x:Subclass",
        "x:Shared",
        "x:Arguments",
        "x:FactoryMethod",
        "x:TypeArguments",
        "x:Reference",
        "Trigger",
        "DataTrigger",
        "EventTrigger",
    ];
    for construct in spec {
        assert!(
            unsupported::UNSUPPORTED
                .iter()
                .any(|row| row.construct == construct),
            "{construct} is missing"
        );
    }
}

// The table holds constructs only: a namespace is rejected where `xmlns` is read, which knows the
// prefix its help names.
#[test]
fn table_holds_no_namespace() {
    for row in unsupported::UNSUPPORTED {
        assert!(
            row.construct.starts_with("x:") || !row.construct.contains([':', '/']),
            "{} is a namespace",
            row.construct
        );
    }
}

/// Where the visible text of `source`'s root's content starts, as the source text from there.
fn visible(source: &str) -> &str {
    let root = root(source);
    let content = members(&root)
        .iter()
        .find(|member| member.key == MemberKey::Content)
        .expect("content");
    let XamlNode::Value { trimmed, .. } = &content.value[0] else {
        panic!("text content");
    };
    &source[trimmed.start..trimmed.end]
}

// A text's visible text starts at its first character that isn't XML whitespace, in the source:
// past a CRLF, an entity or CDATA that decodes to whitespace, and not past a non-breaking space,
// which is content. Blank text has an empty visible span at its end.
#[test]
fn trimmed_span_starts_at_the_visible_text() {
    assert_eq!(visible("<A xmlns=\"urn:ui\">\r\n  Hi</A>"), "Hi");
    assert_eq!(visible("<A xmlns=\"urn:ui\">&#32;&#10;Hi</A>"), "Hi");
    assert_eq!(visible("<A xmlns=\"urn:ui\"><![CDATA[ \n]]>Hi</A>"), "Hi");
    assert_eq!(visible("<A xmlns=\"urn:ui\"><![CDATA[  Hi]]></A>"), "Hi]]>");
    assert_eq!(visible("<A xmlns=\"urn:ui\">\n&#160;Hi</A>"), "&#160;Hi");
    assert_eq!(
        visible("<A xmlns=\"urn:ui\" xml:space=\"preserve\">  \n  </A>"),
        ""
    );
}

// The repeated prefix is the main error and its first declaration supplies the secondary label.
#[test]
fn a_prefix_declared_twice_points_at_the_first() {
    let source = r#"<p:R xmlns:p="urn:first" xmlns:p="urn:second"/>"#;
    let mut sources = SourceMap::new();
    let file = sources.add("view.xaml", source);
    let errors = parse(&sources, file).expect_err("repeated prefix");
    assert_eq!(errors.len(), 1);
    let error = errors.iter().next().unwrap();
    assert_eq!(
        error.message,
        "prefix `p` is declared twice on this element"
    );
    assert_eq!(
        &source[error.span.start..error.span.end],
        r#"xmlns:p="urn:second""#
    );
    assert_eq!(error.labels.len(), 1);
    let label = &error.labels[0];
    assert_eq!(label.message, "first declared here");
    assert_eq!(
        &source[label.span.start..label.span.end],
        r#"xmlns:p="urn:first""#
    );
}

// The namespace and type of an attached owner determine its identity across prefixes.
#[test]
fn an_attached_member_through_two_prefixes_of_one_namespace_is_set_twice() {
    let found = errors(r#"<R xmlns="urn:ui" xmlns:ui="urn:ui" Grid.Row="1" ui:Grid.Row="2"/>"#);
    assert_eq!(
        found,
        [(
            "this member is set twice on the same element".to_owned(),
            "ui:Grid.Row"
        )]
    );
}

// Directives reached through aliases of the markup namespace share one identity.
#[test]
fn a_directive_through_two_markup_prefixes_is_set_twice() {
    let found = errors(
        r#"<R xmlns="urn:ui" xmlns:x="https://artic.rs/markup"
        xmlns:y="https://artic.rs/markup" x:Name="first" y:Name="second"/>"#,
    );
    assert_eq!(
        found,
        [(
            "this member is set twice on the same element".to_owned(),
            "y:Name"
        )]
    );
}

// Attribute and property-element forms of the same attached member share one first site.
#[test]
fn an_attribute_then_a_property_element_of_one_member_is_set_twice() {
    let found = errors(r#"<R xmlns="urn:ui" Grid.Row="1"><Grid.Row>2</Grid.Row></R>"#);
    assert_eq!(
        found,
        [(
            "this member is set twice on the same element".to_owned(),
            "Grid.Row"
        )]
    );
}

/// Returns the shared text of a vocabulary URI or module path.
fn shared(namespace: &XamlNamespace) -> &Arc<str> {
    match namespace {
        XamlNamespace::Uri(uri) | XamlNamespace::Using(uri) => uri,
        XamlNamespace::Markup => panic!("a declared vocabulary or module"),
    }
}

// Every type and owner reached through a prefix shares the declaration's namespace text.
#[test]
fn elements_share_their_prefix_namespace() {
    for declared in ["urn:widgets", "using:widgets"] {
        let source = format!(
            r#"<p:Root xmlns:p="{declared}" p:Owner.Property="x" Value="{{p:Binding}}">
            <p:Owner.Other>text</p:Owner.Other><p:Child/></p:Root>"#
        );
        let root = root(&source);
        let first = shared(namespace(&root));
        let [attached, extension, property, content] = members(&root) else {
            panic!("two attributes, a property element and content");
        };
        for member in [attached, property] {
            let MemberKey::Attached { owner, .. } = &member.key else {
                panic!("an attached owner");
            };
            assert!(Arc::ptr_eq(first, shared(&owner.namespace)));
        }
        let child = content
            .value
            .iter()
            .find(|node| matches!(node, XamlNode::Object { .. }))
            .expect("the child element");
        for node in [&extension.value[0], child] {
            assert!(Arc::ptr_eq(first, shared(namespace(node))));
        }
    }
}

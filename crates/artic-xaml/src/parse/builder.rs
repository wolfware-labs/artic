//! The builder that turns tokens into infoset nodes.

use super::namespace::Scopes;
use super::text::{Decoded, Kind, decode, normalize_line_endings};
use super::whitespace::{self, Space};
use super::{Fatal, FirstSet, markup, namespace, unresolved, unsupported};
use crate::Limits;
use crate::infoset::{
    Directive, Member, MemberKey, NamespaceDecl, TypeRef, XamlDocument, XamlNamespace, XamlNode,
};
use crate::namespaces::ARTIC_UI;
use artic_diagnostics::{Diagnostic, Diagnostics, LineCol, SourceFile, SourceId, Span};
use std::collections::{HashMap, HashSet};
use xmlparser::{ElementEnd, StrSpan, Token, Tokenizer};

/// Text read inside an element and not yet added to it: CDATA and text chunks run together.
struct PendingText {
    /// The decoded text so far.
    text: String,
    /// Where its first chunk starts in the source.
    start: usize,
    /// Where its last chunk ends.
    end: usize,
    /// Where its first character that isn't XML whitespace was written, once one is read.
    visible: Option<usize>,
}

/// An element whose end tag hasn't been reached yet.
struct Open {
    /// The tag name as written, to match the end tag.
    tag: String,
    /// Where the element starts.
    start: usize,
    /// The start tag's name, for "opened here" labels.
    tag_span: Span,
    /// How whitespace in its text is treated: its own `xml:space`, or its parent's.
    space: Space,
    /// Text and CDATA read since the last element boundary: the decoded text and its span.
    pending_text: Option<PendingText>,
    kind: OpenKind,
}

enum OpenKind {
    Object {
        ty: TypeRef,
        members: FirstSet,
        namespaces: Vec<NamespaceDecl>,
        content: Vec<XamlNode>,
    },
    PropertyElement {
        key: MemberKey,
        value: Vec<XamlNode>,
    },
}

/// A start tag being read. Its attributes are kept as written until the tag ends: only then are all
/// its `xmlns` declarations known, and they apply to the whole element.
struct StartTag<'a> {
    prefix: StrSpan<'a>,
    local: StrSpan<'a>,
    start: usize,
    tag_span: Span,
    attributes: Vec<Attribute<'a>>,
}

struct Attribute<'a> {
    prefix: StrSpan<'a>,
    local: StrSpan<'a>,
    value: StrSpan<'a>,
}

pub(super) struct Builder<'a> {
    file: SourceId,
    source: &'a SourceFile,
    limits: Limits,
    diagnostics: Diagnostics,
    stack: Vec<Open>,
    /// Start tags accepted so far, including property elements and elements already closed.
    elements: usize,
    scopes: Scopes<'a>,
    root: Option<XamlNode>,
    start_tag: Option<StartTag<'a>>,
    /// The prefixes already reported as undeclared, `None` for the default namespace, so that each
    /// is reported once.
    undeclared: HashSet<Option<String>>,
}

impl<'a> Builder<'a> {
    pub(super) fn new(file: SourceId, source: &'a SourceFile, limits: Limits) -> Builder<'a> {
        Builder {
            file,
            source,
            limits,
            diagnostics: Diagnostics::new(),
            stack: Vec::new(),
            elements: 0,
            scopes: Scopes::default(),
            root: None,
            start_tag: None,
            undeclared: HashSet::new(),
        }
    }

    /// Reads the whole file into its infoset, or returns every problem found.
    pub(super) fn run(mut self) -> Result<XamlDocument, Diagnostics> {
        let text: &'a str = self.source.text();
        let max = self.limits.max_size();
        if text.len() > max {
            return Err(Diagnostic::error(
                self.span(0, 0),
                format!(
                    "the file is {} bytes, more than the limit of {max}",
                    text.len()
                ),
            )
            .with_help("a caller that trusts the file raises `Limits::max_size`")
            .into());
        }
        let max_errors = self.limits.max_errors();
        for token in Tokenizer::from(text) {
            let step = match token {
                Ok(token) => self.token(token),
                Err(error) => Err(self.tokenizer_error(&error)),
            };
            if step.is_err() {
                return Err(self.diagnostics);
            }
            if self.diagnostics.len() > max_errors {
                return Err(capped_errors(self.diagnostics, max_errors));
            }
        }
        self.finish()
    }

    /// Records a tokenizer error, at the position the tokenizer reports.
    fn tokenizer_error(&mut self, error: &xmlparser::Error) -> Fatal {
        let position = error.pos();
        let byte = self.source.byte_offset(LineCol {
            line: position.row as usize,
            column: position.col as usize,
        });
        let span = self.span(byte, byte);
        let diagnostic = if self.stack.is_empty() && self.root.is_some() {
            Diagnostic::error(
                span,
                "expected one root element, found more content after it",
            )
            .with_help("only comments and processing instructions may follow the root element")
        } else {
            Diagnostic::error(span, format!("malformed XML: {error}"))
        };
        self.fatal(diagnostic)
    }

    /// Handles one token. A fatal error stops parsing: the document's structure can't be trusted
    /// after it.
    pub(super) fn token(&mut self, token: Token<'a>) -> Result<(), Fatal> {
        match token {
            Token::ElementStart {
                prefix,
                local,
                span,
            } => self.element_start(prefix, local, span),
            Token::Attribute {
                prefix,
                local,
                value,
                span,
            } => {
                let Some(start_tag) = self.start_tag.as_mut() else {
                    return Err(self.out_of_order(self.span_of(span), "an attribute"));
                };
                let max = self.limits.max_attributes();
                if start_tag.attributes.len() >= max {
                    let span = start_tag.tag_span;
                    return Err(self.fatal(
                        Diagnostic::error(
                            span,
                            format!("this element has more than {max} attributes"),
                        )
                        .with_help("a caller that trusts the file raises `Limits::max_attributes`"),
                    ));
                }
                start_tag.attributes.push(Attribute {
                    prefix,
                    local,
                    value,
                });
                Ok(())
            }
            Token::ElementEnd { end, span } => match end {
                ElementEnd::Open => self.end_start_tag(span),
                ElementEnd::Empty => {
                    self.end_start_tag(span)?;
                    self.close(span)
                }
                ElementEnd::Close(prefix, local) => self.end_tag(prefix, local, span),
            },
            Token::Text { text } => self.text(text),
            Token::Cdata { text, span } => {
                let visible =
                    whitespace::first_visible(text.as_str()).map(|index| text.start() + index);
                self.add_text(
                    normalize_line_endings(text.as_str()),
                    span.start(),
                    span.end(),
                    visible,
                )
            }
            Token::DtdStart { span, .. } | Token::EmptyDtd { span, .. } => Err(self.fatal(
                Diagnostic::error(self.span_of(span), "DTDs aren't supported in XAML")
                    .with_help("remove the `<!DOCTYPE …>` declaration"),
            )),
            Token::Declaration { .. }
            | Token::ProcessingInstruction { .. }
            | Token::Comment { .. }
            | Token::EntityDeclaration { .. }
            | Token::DtdEnd { .. } => Ok(()),
        }
    }

    fn element_start(
        &mut self,
        prefix: StrSpan<'a>,
        local: StrSpan<'a>,
        span: StrSpan<'a>,
    ) -> Result<(), Fatal> {
        self.flush_text();
        let tag_span = self.span(span.start() + 1, local.end());
        if local.as_str().contains('.') {
            let Some(parent) = self.stack.last() else {
                return Err(self.fatal(Diagnostic::error(
                    tag_span,
                    "the root element can't be a property element",
                )));
            };
            if let OpenKind::PropertyElement { .. } = parent.kind {
                return Err(self.fatal(
                    Diagnostic::error(
                        tag_span,
                        "a property element can't contain a property element",
                    )
                    .with_secondary(parent.tag_span, "inside this property element"),
                ));
            }
        }
        self.start_tag = Some(StartTag {
            prefix,
            local,
            start: span.start(),
            tag_span,
            attributes: Vec::new(),
        });
        Ok(())
    }

    /// Opens the element whose start tag just ended: binds its `xmlns` declarations, then resolves
    /// its type and attributes against them.
    fn end_start_tag(&mut self, end: StrSpan) -> Result<(), Fatal> {
        let Some(StartTag {
            prefix,
            local,
            start,
            tag_span,
            attributes,
        }) = self.start_tag.take()
        else {
            return Err(self.out_of_order(self.span_of(end), "a start-tag terminator"));
        };
        let max = self.limits.max_depth();
        if self.stack.len() >= max {
            return Err(self.fatal(
                Diagnostic::error(
                    tag_span,
                    format!("elements are nested more than {max} deep"),
                )
                .with_help(concat!(
                    "each stage that walks a view recurses once per level; ",
                    "a caller that trusts the file raises `Limits::max_depth`"
                )),
            ));
        }
        let max = self.limits.max_elements();
        if self.elements >= max {
            return Err(self.fatal(
                Diagnostic::error(tag_span, format!("this file has more than {max} elements"))
                    .with_help("a caller that trusts the file raises `Limits::max_elements`"),
            ));
        }
        self.elements += 1;
        let type_prefix = (!prefix.as_str().is_empty()).then(|| prefix.as_str().to_owned());
        let mut space = self.stack.last().map_or(Space::Default, |open| open.space);
        let kind = if let Some((owner, name)) = local.as_str().split_once('.') {
            for attribute in &attributes {
                let name_span = self.span(name_start(attribute), attribute.local.end());
                self.diagnostics.push(
                    Diagnostic::error(name_span, "a property element can't have attributes")
                        .with_secondary(tag_span, "on this property element"),
                );
            }
            let mut owner_type = TypeRef {
                prefix: type_prefix,
                name: owner.to_owned(),
                namespace: unresolved(),
                span: self.span(tag_span.start, local.start() + owner.len()),
            };
            self.resolve_type(&mut owner_type);
            let key = MemberKey::Attached {
                owner: owner_type,
                name: name.to_owned(),
            };
            OpenKind::PropertyElement {
                key,
                value: Vec::new(),
            }
        } else {
            let (namespaces, attributes) = self.declarations(attributes)?;
            let mut ty = TypeRef {
                prefix: type_prefix,
                name: local.as_str().to_owned(),
                namespace: unresolved(),
                span: tag_span,
            };
            self.resolve_type(&mut ty);
            let mut members = FirstSet::default();
            for attribute in attributes {
                if self.diagnostics.len() > self.limits.max_errors() {
                    break;
                }
                if (attribute.prefix.as_str(), attribute.local.as_str()) == ("xml", "space") {
                    if let Some(own) = self.xml_space(attribute.value) {
                        space = own;
                    }
                    continue;
                }
                let Some(member) = self.member(attribute) else {
                    continue;
                };
                members.insert(member, &mut self.diagnostics);
            }
            OpenKind::Object {
                ty,
                members,
                namespaces,
                content: Vec::new(),
            }
        };
        self.stack.push(Open {
            tag: qualified(prefix, local),
            start,
            tag_span,
            space,
            pending_text: None,
            kind,
        });
        Ok(())
    }

    /// The mode an `xml:space` value sets, or `None` after recording that it's neither `default`
    /// nor `preserve`.
    fn xml_space(&mut self, value: StrSpan) -> Option<Space> {
        match self.decode_value(value)?.text.as_str() {
            "default" => Some(Space::Default),
            "preserve" => Some(Space::Preserve),
            _ => {
                let span = self.span_of(value);
                self.diagnostics.push(Diagnostic::error(
                    span,
                    "`xml:space` must be `default` or `preserve`",
                ));
                None
            }
        }
    }

    /// Binds an object's namespace declarations and separates them from its other attributes.
    fn declarations(
        &mut self,
        attributes: Vec<Attribute<'a>>,
    ) -> Result<(Vec<NamespaceDecl>, Vec<Attribute<'a>>), Fatal> {
        let mut namespaces = Vec::new();
        let mut first_spans = HashMap::new();
        let mut others = Vec::new();
        for attribute in attributes {
            if self.diagnostics.len() > self.limits.max_errors() {
                break;
            }
            let prefix = match (attribute.prefix.as_str(), attribute.local.as_str()) {
                ("", "xmlns") => None,
                ("xmlns", prefix) => Some(prefix),
                _ => {
                    others.push(attribute);
                    continue;
                }
            };
            let span = self.span(name_start(&attribute), attribute.value.end() + 1);
            if let Some(reserved @ ("xml" | "xmlns")) = prefix {
                self.diagnostics.push(Diagnostic::error(
                    span,
                    format!("the `{reserved}` prefix is reserved"),
                ));
                continue;
            }
            if let Some(&first) = first_spans.get(&prefix) {
                let message = match &prefix {
                    Some(prefix) => format!("prefix `{prefix}` is declared twice on this element"),
                    None => "the default namespace is declared twice on this element".to_owned(),
                };
                self.diagnostics.push(
                    Diagnostic::error(span, message).with_secondary(first, "first declared here"),
                );
                continue;
            }
            let Some(uri) = self.decode_value(attribute.value) else {
                continue;
            };
            let len = uri.text.len();
            let max = self.limits.max_namespace_len();
            if len > max {
                return Err(self.fatal(
                    Diagnostic::error(
                        self.span_of(attribute.value),
                        format!("this namespace is {len} bytes, more than the limit of {max}"),
                    )
                    .with_help("a caller that trusts the file raises `Limits::max_namespace_len`"),
                ));
            }
            let namespace =
                namespace::classify(prefix, &uri, self.file, span, &mut self.diagnostics);
            first_spans.insert(prefix, span);
            self.scopes.bind(prefix, namespace);
            namespaces.push(NamespaceDecl {
                prefix: prefix.map(str::to_owned),
                uri: uri.text,
                span,
            });
        }
        Ok((namespaces, others))
    }

    /// Reads one member from an object's attribute, or records why it can't be a member.
    fn member(&mut self, attribute: Attribute<'a>) -> Option<Member> {
        let Attribute {
            prefix,
            local,
            value,
        } = attribute;
        let name_span = self.span(name_start(&attribute), local.end());
        let decoded = self.decode_value(value)?;
        let value_node = if decoded.text.starts_with('{') {
            let mut node = markup::parse(&decoded, self.file, self.limits, &mut self.diagnostics)?;
            self.resolve_node(&mut node);
            node
        } else {
            XamlNode::value(decoded.text, self.span_of(value))
        };
        let name = local.as_str();
        let key = match (prefix.as_str(), name.split_once('.')) {
            (prefix, Some((owner, property))) => {
                let mut owner_type = TypeRef {
                    prefix: (!prefix.is_empty()).then(|| prefix.to_owned()),
                    name: owner.to_owned(),
                    namespace: unresolved(),
                    span: self.span(
                        name_span.start,
                        name_span.start + prefix_len(prefix) + owner.len(),
                    ),
                };
                self.resolve_type(&mut owner_type);
                MemberKey::Attached {
                    owner: owner_type,
                    name: property.to_owned(),
                }
            }
            ("", None) => MemberKey::Property(name.to_owned()),
            (prefix, None) => {
                let prefix_span = self.span(name_span.start, name_span.start + prefix.len());
                let is_markup = prefix != "xml"
                    && self.resolve_prefix(Some(prefix), prefix_span)? == XamlNamespace::Markup;
                if !is_markup {
                    self.diagnostics.push(
                        Diagnostic::error(name_span, format!("`{prefix}:{name}` names no property")).with_help(format!(
                            "a prefixed attribute must name an attached property, like `{prefix}:Owner.{name}`"
                        )),
                    );
                    return None;
                }
                let Some(directive) = Directive::from_name(name) else {
                    let problem = unsupported::markup_problem(Some(prefix), name, name_span);
                    self.diagnostics.push(problem);
                    return None;
                };
                MemberKey::Directive(directive)
            }
        };
        Some(Member {
            key,
            value: vec![value_node],
            span: name_span,
        })
    }

    /// Decodes an attribute value, or records why it can't be decoded.
    fn decode_value(&mut self, value: StrSpan) -> Option<Decoded> {
        match decode(value.as_str(), value.start(), Kind::Attribute) {
            Ok(decoded) => Some(decoded),
            Err(error) => {
                let span = self.span(error.start, error.end);
                self.diagnostics
                    .push(Diagnostic::error(span, error.message));
                None
            }
        }
    }

    /// Resolves the namespaces of the markup extensions in `node`.
    fn resolve_node(&mut self, node: &mut XamlNode) {
        if let XamlNode::MarkupExtension {
            ty,
            positional,
            named,
            ..
        } = node
        {
            self.resolve_type(ty);
            for argument in positional
                .iter_mut()
                .chain(named.iter_mut().flat_map(|member| member.value.iter_mut()))
            {
                self.resolve_node(argument);
            }
        }
    }

    /// Resolves the type in the current scope and reports it if artic doesn't support it.
    fn resolve_type(&mut self, ty: &mut TypeRef) {
        let span = match &ty.prefix {
            Some(prefix) => self.span(ty.span.start, ty.span.start + prefix.len()),
            None => ty.span,
        };
        if let Some(namespace) = self.resolve_prefix(ty.prefix.as_deref(), span) {
            ty.namespace = namespace;
        }
        if let Some(problem) = unsupported::type_problem(ty) {
            self.diagnostics.push(problem);
        }
    }

    /// What `prefix` stands for, or `None` after reporting, once per prefix, that it's undeclared.
    fn resolve_prefix(&mut self, prefix: Option<&str>, span: Span) -> Option<XamlNamespace> {
        let bound = self.scopes.get(prefix).cloned();
        if bound.is_none() && self.undeclared.insert(prefix.map(str::to_owned)) {
            let diagnostic = match prefix {
                Some(prefix) => Diagnostic::error(span, format!("prefix `{prefix}` is not declared")).with_help(format!(
                    "declare it here or on an ancestor, like `xmlns:{prefix}=\"using:my_app::views\"`"
                )),
                None => Diagnostic::error(span, "no default namespace is declared")
                    .with_help(format!("add `xmlns=\"{ARTIC_UI}\"` to the root element")),
            };
            self.diagnostics.push(diagnostic);
        }
        bound
    }

    fn end_tag(&mut self, prefix: StrSpan, local: StrSpan, span: StrSpan) -> Result<(), Fatal> {
        let tag = qualified(prefix, local);
        let Some(open) = self.stack.last() else {
            return Err(self.out_of_order(self.span_of(span), "an end tag"));
        };
        if open.tag != tag {
            return Err(self.fatal(
                Diagnostic::error(
                    self.span_of(span),
                    format!("expected `</{}>`, found `</{tag}>`", open.tag),
                )
                .with_secondary(open.tag_span, "opened here"),
            ));
        }
        self.close(span)
    }

    /// Closes the innermost open element and hands it to its parent.
    pub(super) fn close(&mut self, end: StrSpan) -> Result<(), Fatal> {
        self.flush_text();
        let Some(open) = self.stack.pop() else {
            return Err(self.out_of_order(self.span_of(end), "an end tag"));
        };
        let span = self.span(open.start, end.end());
        match open.kind {
            OpenKind::Object {
                ty,
                members: FirstSet { mut members, .. },
                namespaces,
                mut content,
            } => {
                self.scopes.close(&namespaces);
                if open.space == Space::Default {
                    whitespace::normalize(&mut content);
                }
                if let (Some(first), Some(last)) = (content.first(), content.last()) {
                    let content_span = self.span(first.span().start, last.span().end);
                    members.push(Member {
                        key: MemberKey::Content,
                        value: content,
                        span: content_span,
                    });
                }
                let node = XamlNode::Object {
                    ty,
                    members,
                    namespaces,
                    span,
                };
                match self.stack.last_mut() {
                    Some(Open {
                        kind: OpenKind::Object { content, .. },
                        ..
                    }) => content.push(node),
                    Some(Open {
                        kind: OpenKind::PropertyElement { value, .. },
                        ..
                    }) => value.push(node),
                    None => self.root = Some(node),
                }
            }
            OpenKind::PropertyElement { key, mut value } => {
                if open.space == Space::Default {
                    whitespace::normalize(&mut value);
                }
                let member = Member {
                    key,
                    value,
                    span: open.tag_span,
                };
                let Some(Open {
                    kind: OpenKind::Object { members, .. },
                    ..
                }) = self.stack.last_mut()
                else {
                    return Err(self.out_of_order(self.span_of(end), "a property element"));
                };
                members.insert(member, &mut self.diagnostics);
            }
        }
        Ok(())
    }

    fn text(&mut self, text: StrSpan) -> Result<(), Fatal> {
        match decode(text.as_str(), text.start(), Kind::Text) {
            Ok(decoded) => {
                let visible = whitespace::first_visible(&decoded.text)
                    .map(|index| decoded.offsets.source_offset(index));
                self.add_text(decoded.text, text.start(), text.end(), visible)
            }
            Err(error) => {
                let span = self.span(error.start, error.end);
                self.diagnostics
                    .push(Diagnostic::error(span, error.message));
                Ok(())
            }
        }
    }

    /// Adds decoded text, written at bytes `start..end`, to the innermost element's pending text,
    /// with `visible` where its first character that isn't XML whitespace was written, if it has
    /// one.
    fn add_text(
        &mut self,
        text: String,
        start: usize,
        end: usize,
        visible: Option<usize>,
    ) -> Result<(), Fatal> {
        let Some(open) = self.stack.last_mut() else {
            return Err(self.out_of_order(self.span(start, end), "text"));
        };
        match &mut open.pending_text {
            Some(pending) => {
                pending.text.push_str(&text);
                pending.end = end;
                pending.visible = pending.visible.or(visible);
            }
            None => {
                open.pending_text = Some(PendingText {
                    text,
                    start,
                    end,
                    visible,
                });
            }
        }
        Ok(())
    }

    /// Moves the innermost element's pending text into its content or value.
    fn flush_text(&mut self) {
        let file = self.file;
        let Some(open) = self.stack.last_mut() else {
            return;
        };
        let Some(PendingText {
            text,
            start,
            end,
            visible,
        }) = open.pending_text.take()
        else {
            return;
        };
        let node = XamlNode::text(text, Span::new(file, start, end), visible.unwrap_or(end));
        match &mut open.kind {
            OpenKind::Object { content, .. } => content.push(node),
            OpenKind::PropertyElement { value, .. } => value.push(node),
        }
    }

    fn finish(mut self) -> Result<XamlDocument, Diagnostics> {
        let end = self.source.text().len();
        if let Some(open) = self.stack.last() {
            let diagnostic = Diagnostic::error(
                self.span(end, end),
                format!("`<{}>` is never closed", open.tag),
            )
            .with_secondary(open.tag_span, "opened here");
            let _ = self.fatal(diagnostic);
            return Err(self.diagnostics);
        }
        let Some(root) = self.root else {
            let _ = self.fatal(Diagnostic::error(
                self.span(0, end),
                "expected one root element",
            ));
            return Err(self.diagnostics);
        };
        if !self.diagnostics.is_empty() {
            return Err(self.diagnostics);
        }
        Ok(XamlDocument {
            source: self.file,
            root,
        })
    }

    pub(super) fn out_of_order(&mut self, span: Span, what: &str) -> Fatal {
        self.fatal(Diagnostic::error(
            span,
            format!("malformed XML: {what} out of order"),
        ))
    }

    fn fatal(&mut self, diagnostic: Diagnostic) -> Fatal {
        self.diagnostics
            .truncate(self.limits.max_errors().saturating_sub(1));
        self.diagnostics.push(diagnostic);
        Fatal
    }

    fn span(&self, start: usize, end: usize) -> Span {
        Span::new(self.file, start, end)
    }

    fn span_of(&self, text: StrSpan) -> Span {
        self.span(text.start(), text.end())
    }
}

/// Keeps the first errors and locates the summary at the last one kept, or the first for zero.
fn capped_errors(mut errors: Diagnostics, max: usize) -> Diagnostics {
    let span = errors
        .iter()
        .nth(max.saturating_sub(1))
        .expect("the error cap was exceeded")
        .span;
    errors.truncate(max);
    errors.push(Diagnostic::error(
        span,
        format!("too many errors; parsing stopped after {max}"),
    ));
    errors
}

/// A tag name as written: `prefix:local` or `local`.
fn qualified(prefix: StrSpan, local: StrSpan) -> String {
    if prefix.as_str().is_empty() {
        local.as_str().to_owned()
    } else {
        format!("{}:{}", prefix.as_str(), local.as_str())
    }
}

/// Where an attribute's name starts: at its prefix, if it has one.
fn name_start(attribute: &Attribute) -> usize {
    if attribute.prefix.as_str().is_empty() {
        attribute.local.start()
    } else {
        attribute.prefix.start()
    }
}

/// The length of `prefix:` in front of a name, or 0 without a prefix.
fn prefix_len(prefix: &str) -> usize {
    if prefix.is_empty() {
        0
    } else {
        prefix.len() + 1
    }
}

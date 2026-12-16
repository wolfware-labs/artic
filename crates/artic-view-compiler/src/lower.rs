//! Turning a [`CheckedView`] into Rust: each type's path, each value as an expression, and the
//! traits the setters call through.

use crate::CratePaths;
use artic_diagnostics::{Diagnostic, Diagnostics, Span};
use artic_ident::{attached_setter, is_path_keyword};
use artic_registry::{ContentInfo, ContentMethod, PropertyRef, RustExpr, TypeInfo, WriteLiteral};
use artic_view::document::{Text, TypeUse, Value};
use artic_view::{
    CheckedAttached, CheckedContent, CheckedElement, CheckedName, CheckedValue, CheckedView,
    FieldVisibility, conversion_error,
};
use std::collections::{BTreeMap, BTreeSet};
use syn::parse::Parser;
use syn::{Expr, Ident, Path, PathSegment, Visibility, parse_quote};

/// A view ready to be written.
pub(crate) struct View {
    /// The path of `artic_core`'s tree module.
    pub tree: Path,
    /// Every element, children before their parent, so element `i` is the local `__e{i}`.
    pub elements: Vec<Element>,
    /// The root's index.
    pub root: usize,
    /// The `View` fields the names give, in the order their elements are built.
    pub names: Vec<Name>,
    /// The type the view's code is, which takes the root's place.
    pub code_type: Option<CodeType>,
    /// The methods traits the setters call through, keyed by their text so they're written sorted.
    pub traits: BTreeMap<String, Path>,
    /// Every crate the language names or has a path, by its path, so the app links them.
    pub links: Vec<Path>,
}

/// A `View` field a name gives.
pub(crate) struct Name {
    /// The field.
    pub field: Ident,
    /// The named element's index.
    pub element: usize,
    /// The field's visibility.
    pub visibility: Visibility,
}

/// The type the view's code is.
pub(crate) struct CodeType {
    /// Its path in generated code, at `crate`.
    pub path: Path,
    /// Its path as the view writes it, which `CODE_TYPE` states.
    pub written: String,
    /// The root's content field, which the code type takes in the root's place: its name and its
    /// `Child` or `Children` type. `None` for a root with no content.
    pub content: Option<(Ident, Path)>,
    /// The path of `ViewError`, which `View::from_nodes` returns, through `artic_element`'s path.
    pub view_error: Path,
}

/// One element: its type, the builder methods that set its properties, and its children.
pub(crate) struct Element {
    /// The type's path in generated code.
    pub ty: Path,
    /// Where the element is written: its type's name.
    pub span: Span,
    /// The property methods, in the order the document sets them.
    pub setters: Vec<Setter>,
    /// The call that takes its children, for a type whose content is a collection.
    pub content: Option<ContentCall>,
    /// Whole property values assigned after the builder returns its handle.
    pub property_sets: Vec<PropertySet>,
    /// The attached properties set on it, each a call once it's built.
    pub attached: Vec<AttachedCall>,
}

/// A whole value assigned directly to a property after the element is built.
pub(crate) struct PropertySet {
    /// The flattened group's field, if the property belongs to one.
    pub group: Option<Ident>,
    /// The property's field.
    pub field: Ident,
    /// The expression for the whole property value.
    pub value: Expr,
}

/// A call that sets an attached property on an element once it's built:
/// `Owner::set_name(tree, element, value)`.
pub(crate) struct AttachedCall {
    /// The owner's path.
    pub owner: Path,
    /// The owner's setter, named after the property.
    pub setter: Ident,
    /// The expression that builds the value.
    pub value: Expr,
}

/// The builder method named after the content field, with the children it takes.
pub(crate) struct ContentCall {
    /// The method.
    pub method: Ident,
    /// The children, if any.
    pub children: CheckedContent,
}

/// A builder method call: `.method(value)`.
pub(crate) struct Setter {
    /// The method, named after the property's field.
    pub method: Ident,
    /// The expression that builds the value.
    pub value: Expr,
}

/// Lowers `view`, collecting every problem. The view is `None` when it has no root or a path
/// isn't a Rust path; every value is still written, so each of its problems is reported.
pub(crate) fn lower(
    view: &CheckedView,
    paths: &CratePaths,
    crates: &[&str],
) -> (Option<View>, Diagnostics) {
    let mut expr = RustExpr::new();
    for krate in paths.crates_named() {
        expr.path(krate, &paths.path_of(krate));
    }
    let mut lower = Lower {
        paths,
        expr,
        traits: BTreeMap::new(),
        diagnostics: Diagnostics::new(),
    };
    let elements: Vec<Option<Element>> = view
        .elements
        .iter()
        .map(|element| lower.element(view, element))
        .collect();
    let tree = parse_path(
        &paths.module("artic_core::tree"),
        view.span,
        &mut lower.diagnostics,
    );
    let links: Vec<Option<Path>> = crates
        .iter()
        .copied()
        .chain(paths.crates_named())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|krate| parse_path(&paths.path_of(krate), view.span, &mut lower.diagnostics))
        .collect();
    let code_type = view.code_type.as_ref().map(|written| {
        let content = view.root.and_then(|root| {
            root_content(
                view.elements[root].ty.info,
                paths,
                view.span,
                &mut lower.diagnostics,
            )
        });
        let view_error = parse_path(
            &format!("{}::ViewError", paths.module("artic_element::__private")),
            view.span,
            &mut lower.diagnostics,
        );
        code_type_path(written, &mut lower.diagnostics)
            .zip(view_error)
            .map(|(path, view_error)| CodeType {
                path,
                written: written.text.clone(),
                content,
                view_error,
            })
    });
    let names = view
        .names
        .iter()
        .map(|name| field(name, code_type.is_some()))
        .collect();
    let elements: Option<Vec<Element>> = elements.into_iter().collect();
    let links: Option<Vec<Path>> = links.into_iter().collect();
    let code_type = match code_type {
        None => Some(None),
        Some(found) => found.map(Some),
    };
    let lowered = match (view.root, tree, elements, links, code_type) {
        (Some(root), Some(tree), Some(elements), Some(links), Some(code_type)) => Some(View {
            tree,
            elements,
            root,
            names,
            code_type,
            traits: lower.traits,
            links,
        }),
        _ => None,
    };
    (lowered, lower.diagnostics)
}

/// The `View` field `name` gives: `pub(super)` by default in a view with a code type, so the
/// field is visible to the code type's module, and `pub` by default in one without.
fn field(name: &CheckedName, has_code_type: bool) -> Name {
    let visibility = match (name.visibility, has_code_type) {
        (Some(FieldVisibility::Public), _) | (None, false) => parse_quote!(pub),
        (Some(FieldVisibility::Crate), _) => parse_quote!(pub(crate)),
        (None, true) => parse_quote!(pub(super)),
    };
    Name {
        field: syn::parse_str(&name.field).expect("a field name is an identifier"),
        element: name.element,
        visibility,
    }
}

/// The path of the code type `written` names, at `crate` in place of its crate, or `None` after
/// reporting text that isn't a type's full path.
fn code_type_path(written: &Text, diagnostics: &mut Diagnostics) -> Option<Path> {
    let parsed = Path::parse_mod_style
        .parse_str(&written.text)
        .ok()
        .filter(|path| {
            !written.text.contains(char::is_whitespace)
                && path.leading_colon.is_none()
                && path.segments.len() >= 2
                && path
                    .segments
                    .iter()
                    .all(|segment| !is_path_keyword(&segment.ident.to_string()))
        });
    let Some(mut path) = parsed else {
        diagnostics.push(
            Diagnostic::error(written.span, format!("`{}` isn't the path of a type", written.text))
                .with_help("write the type's full path, starting with its crate, such as `app::views::login::LoginView`"),
        );
        return None;
    };
    path.segments[0] = PathSegment::from(Ident::new("crate", proc_macro2::Span::call_site()));
    Some(path)
}

/// The content field of a code type's root `info`, with its type at `paths`: the check let only a
/// `Child` or `Children` collection through.
fn root_content(
    info: &TypeInfo,
    paths: &CratePaths,
    span: Span,
    diagnostics: &mut Diagnostics,
) -> Option<(Ident, Path)> {
    let Some(ContentInfo::Collection {
        field,
        method: Some(method),
        ..
    }) = info.content
    else {
        return None;
    };
    let ty = match method {
        ContentMethod::Child => "artic_element::Child",
        ContentMethod::Children => "artic_element::Children",
    };
    let ty = parse_path(&paths.item(ty), span, diagnostics)?;
    Some((field_ident(field), ty))
}

/// The content call of `element`, a method named after its type's content field, or `None` when
/// the content isn't a collection.
fn content_call(element: &CheckedElement) -> Option<ContentCall> {
    let Some(ContentInfo::Collection { field, .. }) = element.ty.info.content else {
        return None;
    };
    Some(ContentCall {
        method: field_ident(field),
        children: element.content.clone(),
    })
}

/// A field's name, as the registry writes it (`r#` kept), as an identifier.
fn field_ident(field: &str) -> Ident {
    syn::parse_str(field).expect("a registry field is an identifier")
}

/// Parses `text`, built from the crates' paths, as the path of an item, or records that
/// it isn't one. The path is read as a module path, without generic arguments, since generated
/// code writes it before `::new()` and in `use` items.
fn parse_path(text: &str, span: Span, diagnostics: &mut Diagnostics) -> Option<Path> {
    let parsed = Path::parse_mod_style.parse_str(text).ok();
    if parsed.is_none() {
        diagnostics.push(
            Diagnostic::error(span, format!("`{text}` isn't a Rust path"))
                .with_help("check the paths set with `CratePaths::path`"),
        );
    }
    parsed
}

/// The walk's state.
struct Lower<'a> {
    paths: &'a CratePaths,
    /// An empty expression that knows the crates' paths, cloned for each literal.
    expr: RustExpr,
    /// The methods traits recorded so far.
    traits: BTreeMap<String, Path>,
    diagnostics: Diagnostics,
}

impl Lower<'_> {
    /// Lowers one element, or `None` when its type's path isn't a Rust path.
    fn element(&mut self, view: &CheckedView, element: &CheckedElement) -> Option<Element> {
        let ty = self.type_path(&element.ty);
        let mut setters = Vec::new();
        let mut property_sets = Vec::new();
        for (property, value) in &element.properties {
            match value {
                CheckedValue::Object(index) => self.diagnostics.push(Diagnostic::error(
                    view.elements[*index].ty.span,
                    "the compiler cannot set an object yet",
                )),
                CheckedValue::Value(value) => match value {
                    Value::Text(text) => {
                        setters.extend(self.setter(element.ty.info, *property, text))
                    }
                    Value::Null { .. } => property_sets.push(PropertySet {
                        group: property.group.map(field_ident),
                        field: field_ident(property.info.field),
                        value: parse_quote!(::core::option::Option::None),
                    }),
                },
            }
        }
        let attached = element
            .attached
            .iter()
            .filter_map(|attached| self.attached(attached))
            .collect();
        Some(Element {
            ty: ty?,
            span: element.ty.span,
            setters,
            property_sets,
            content: content_call(element),
            attached,
        })
    }

    /// The path generated code names `ty` by: at its crate's root, or in the module the document
    /// named, its crate translated through the paths.
    fn type_path(&mut self, ty: &TypeUse) -> Option<Path> {
        let text = match &ty.module {
            None => self.paths.item(ty.info.rust_path),
            Some(module) => format!("{}::{}", self.paths.module(module), ty.info.name),
        };
        parse_path(&text, ty.span, &mut self.diagnostics)
    }

    /// The setter for `property` of `info`, set to `value`, or `None` after reporting a value that
    /// can't be written.
    fn setter(&mut self, info: &TypeInfo, property: PropertyRef, value: &Text) -> Option<Setter> {
        if let Some(group) = property.group {
            self.import_group(info, group, value.span);
        }
        let value = self.literal(
            property.info.name,
            property.info.value_type,
            property.info.literal,
            value,
        )?;
        let method =
            syn::parse_str(property.info.field).expect("a registry field is an identifier");
        Some(Setter { method, value })
    }

    /// Records the methods trait of `info`'s group `field`, which its properties' setters call.
    fn import_group(&mut self, info: &TypeInfo, field: &str, span: Span) {
        let group = info
            .groups
            .iter()
            .find(|group| group.field == field)
            .expect("a property's group is one of its type's");
        let text = self.paths.item(group.methods);
        if !self.traits.contains_key(&text)
            && let Some(path) = parse_path(&text, span, &mut self.diagnostics)
        {
            self.traits.insert(text, path);
        }
    }

    /// Parses `text` for the property `name`, whose value type is `value_type`, with `write`, and
    /// returns the expression that builds the value.
    fn literal(
        &mut self,
        name: &str,
        value_type: &str,
        write: Option<WriteLiteral>,
        text: &Text,
    ) -> Option<Expr> {
        let Some(write) = write else {
            self.diagnostics.push(
                Diagnostic::error(text.span, format!("`{name}` can't be written as Rust"))
                    .with_help("build the registry with `artic-registry`'s `literals` feature"),
            );
            return None;
        };
        let mut out = self.expr.clone();
        if let Err(message) = write(&text.text, &mut out) {
            self.diagnostics.push(conversion_error(text, name, message));
            return None;
        }
        let expr = syn::parse_str(out.as_str()).ok();
        if expr.is_none() {
            self.diagnostics.push(
                Diagnostic::error(
                    text.span,
                    format!(
                        "the value of `{name}` was written as invalid Rust: `{}`",
                        out.as_str()
                    ),
                )
                .with_help(format!(
                    "`{value_type}`'s `ToRust` impl writes invalid Rust"
                )),
            );
        }
        expr
    }

    /// The call that sets `attached` on its element once it's built, or `None` when its owner's
    /// path or its value isn't valid Rust.
    fn attached(&mut self, attached: &CheckedAttached) -> Option<AttachedCall> {
        let info = attached.info;
        let owner = self.type_path(&attached.owner);
        let value = match &attached.value {
            Value::Text(text) => self.literal(
                &attached.qualified_name(),
                info.value_type,
                info.literal,
                text,
            )?,
            Value::Null { .. } => parse_quote!(::core::option::Option::None),
        };
        let setter = syn::parse_str(&attached_setter(info.name))
            .expect("an attached property's setter is an identifier");
        Some(AttachedCall {
            owner: owner?,
            setter,
            value,
        })
    }
}

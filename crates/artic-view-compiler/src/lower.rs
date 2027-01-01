//! Turning a [`CheckedView`] into Rust: each type's path, each value as an expression, and the
//! traits the setters call through.

use crate::CratePaths;
use artic_diagnostics::{Diagnostic, Diagnostics, Span};
use artic_ident::{attached_setter, is_path_keyword};
use artic_registry::{
    ContentInfo, ContentMethod, PropertyInfo, RustExpr, TypeInfo, TypeKind, WriteLiteral,
};
use artic_view::document::{StaticUse, Text, TypeUse, Value};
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
    /// Every node, children before their parent, so node `i` is the local `__e{i}`.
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
    /// Whether the builder clones an item whose type might implement Copy.
    pub has_static_item: bool,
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
    /// The property methods in document order, followed by the value collection's setter.
    pub setters: Vec<Setter>,
    /// The call that links child nodes, if the collection takes them.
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
    /// The method, named after the property or collection field.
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
        has_static_item: false,
        diagnostics: Diagnostics::new(),
    };
    let mut locals = Vec::with_capacity(view.elements.len());
    let mut elements = Vec::new();
    for element in &view.elements {
        locals.push(elements.len());
        if element.ty.info.kind != TypeKind::Value {
            elements.push(lower.element(view, element, &locals));
        }
    }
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
        .map(|name| field(name, code_type.is_some(), &locals))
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
            root: locals[root],
            names,
            code_type,
            traits: lower.traits,
            has_static_item: lower.has_static_item,
            links,
        }),
        _ => None,
    };
    (lowered, lower.diagnostics)
}

/// The `View` field `name` gives: `pub(super)` by default in a view with a code type, so the
/// field is visible to the code type's module, and `pub` by default in one without.
fn field(name: &CheckedName, has_code_type: bool, locals: &[usize]) -> Name {
    let visibility = match (name.visibility, has_code_type) {
        (Some(FieldVisibility::Public), _) | (None, false) => parse_quote!(pub),
        (Some(FieldVisibility::Crate), _) => parse_quote!(pub(crate)),
        (None, true) => parse_quote!(pub(super)),
    };
    Name {
        field: syn::parse_str(&name.field).expect("a field name is an identifier"),
        element: locals[name.element],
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

/// The builder call that links child nodes. A collection of values uses a setter instead.
fn content_call(element: &CheckedElement, locals: &[usize]) -> Option<ContentCall> {
    let Some(ContentInfo::Collection {
        field,
        method: Some(_),
        ..
    }) = element.ty.info.content
    else {
        return None;
    };
    Some(ContentCall {
        method: field_ident(field),
        children: match &element.content {
            CheckedContent::None => CheckedContent::None,
            CheckedContent::Child(child) => CheckedContent::Child(locals[*child]),
            CheckedContent::Children(children) => {
                CheckedContent::Children(children.iter().map(|&i| locals[i]).collect())
            }
        },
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
    /// Whether the walk has reached a static item.
    has_static_item: bool,
    diagnostics: Diagnostics,
}

impl Lower<'_> {
    /// Lowers one element, or `None` when its type's path isn't a Rust path.
    fn element(
        &mut self,
        view: &CheckedView,
        element: &CheckedElement,
        locals: &[usize],
    ) -> Option<Element> {
        let ty = self.type_path(&element.ty);
        let mut setters = Vec::new();
        let mut property_sets = Vec::new();
        for (property, value) in &element.properties {
            let null = matches!(value, CheckedValue::Value(Value::Null { .. }));
            if let Some(group) = property.group
                && !null
            {
                let span = match value {
                    CheckedValue::Object(index) => view.elements[*index].ty.span,
                    CheckedValue::Value(value) => value.span(),
                };
                self.import_group(element.ty.info, group, span);
            }
            let Some(mut argument) = self.value(view, property.info, value) else {
                continue;
            };
            let field = field_ident(property.info.field);
            if null {
                property_sets.push(PropertySet {
                    group: property.group.map(field_ident),
                    field,
                    value: argument,
                });
            } else {
                if matches!(value, CheckedValue::Object(_)) {
                    Self::allow_reassign(&mut argument);
                }
                setters.push(Setter {
                    method: field,
                    value: argument,
                });
            }
        }
        if let CheckedContent::Children(children) = &element.content
            && let Some(ContentInfo::Collection {
                method: None,
                field,
                convert_items,
                ..
            }) = element.ty.info.content
        {
            let items = self.value_items(view, children, convert_items);
            let mut value = parse_quote!({ [#(#items),*] });
            Self::allow_reassign(&mut value);
            setters.push(Setter {
                method: field_ident(field),
                value,
            });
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
            content: content_call(element, locals),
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

    /// The expression a builder accepts directly. A concrete field can also need a conversion
    /// or an optional wrapper before assignment.
    fn value(
        &mut self,
        view: &CheckedView,
        info: &PropertyInfo,
        value: &CheckedValue,
    ) -> Option<Expr> {
        match value {
            CheckedValue::Object(index) => self.object(view, *index),
            CheckedValue::Value(value) => match value {
                Value::Text(text) => self.literal(info.name, info.value_type, info.literal, text),
                Value::Static(item) => self.static_item(item),
                Value::Null { .. } => Some(parse_quote!(::core::option::Option::None)),
            },
        }
    }

    /// Starts from the default so unwritten fields can stay private. Assigns the written fields
    /// in order and then the collection, converting only where the target type is known.
    fn object(&mut self, view: &CheckedView, index: usize) -> Option<Expr> {
        let element = &view.elements[index];
        let ty = self.type_path(&element.ty);
        let mut assignments: Vec<syn::Stmt> = Vec::new();
        for (property, value) in &element.properties {
            let info = property.info;
            let Some(mut expr) = self.value(view, info, value) else {
                continue;
            };
            if info.convert_object && matches!(value, CheckedValue::Object(_)) {
                expr = parse_quote!(#expr.into());
            }
            if info.nullable && !matches!(value, CheckedValue::Value(Value::Null { .. })) {
                expr = parse_quote!(::core::option::Option::Some(#expr));
            }
            let field = field_ident(info.field);
            assignments.push(parse_quote!(__value.#field = #expr;));
        }
        if let CheckedContent::Children(children) = &element.content
            && let Some(ContentInfo::Collection {
                field,
                convert_items,
                ..
            }) = element.ty.info.content
        {
            let field = field_ident(field);
            let items = self.value_items(view, children, convert_items);
            assignments.push(parse_quote!(__value.#field = [#(#items),*].into();));
        }
        let ty = ty?;
        if assignments.is_empty() {
            return Some(parse_quote!(<#ty as ::core::default::Default>::default()));
        }
        Some(parse_quote!({
            let mut __value: #ty = ::core::default::Default::default();
            #(#assignments)*
            __value
        }))
    }

    /// Builds each value in order, converting it when the collection takes a family of types.
    fn value_items(
        &mut self,
        view: &CheckedView,
        children: &[usize],
        convert_items: bool,
    ) -> Vec<Expr> {
        children
            .iter()
            .filter_map(|&index| {
                let item = self.object(view, index)?;
                Some(if convert_items {
                    parse_quote!(#item.into())
                } else {
                    item
                })
            })
            .collect()
    }

    /// Allows a setter's argument to assign the fields written in markup after `Default`.
    fn allow_reassign(argument: &mut Expr) {
        if let Expr::Block(block) = argument {
            block.attrs.push(parse_quote! {
                #[allow(
                    clippy::field_reassign_with_default,
                    reason = "markup sets only the fields it writes"
                )]
            });
        }
    }

    /// Clones the registered item through the crate's mapped path and its defining modules.
    fn static_item(&mut self, item: &StaticUse) -> Option<Expr> {
        let text = self.paths.module(item.info.rust_path);
        let path = parse_path(&text, item.span, &mut self.diagnostics)?;
        self.has_static_item = true;
        Some(parse_quote!(::core::clone::Clone::clone(&#path)))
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
            Value::Static(item) => {
                let value = self.static_item(item)?;
                if info.nullable {
                    parse_quote!(::core::option::Option::Some(#value))
                } else {
                    value
                }
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use artic_diagnostics::CappedDiagnostics;
    use artic_view::document::{Document, Element as Input};
    use artic_view::testing::*;
    use quote::ToTokens;

    /// Checks the input before lowering it, keeping every diagnostic.
    fn checked(root: Input) -> (CheckedView, Diagnostics) {
        let mut diagnostics = CappedDiagnostics::new(usize::MAX);
        let view = artic_view::check(&Document { root }, &mut diagnostics);
        (view, diagnostics.finish())
    }

    static SOLID: TypeInfo = info("SolidColorBrush", "paint::SolidColorBrush")
        .with_kind(TypeKind::Value)
        .with_properties(&[PropertyInfo::new("Opacity", "opacity", "f32").with_literal(number)]);
    static SOLIDS: &[&TypeInfo] = &[&SOLID];

    /// A collection of either concrete brushes or family members.
    const fn items(convert_items: bool) -> ContentInfo {
        ContentInfo::Collection {
            field: "items",
            method: None,
            max: None,
            takes: || Some(SOLIDS),
            convert_items,
            text_wrapper: || None,
            add_child,
            add_children,
        }
    }

    /// A node that takes brushes as its content.
    static SWATCH: TypeInfo = info("Swatch", "paint::Swatch").with_content(items(true));
    static SET: TypeInfo = info("Set", "paint::Set")
        .with_kind(TypeKind::Value)
        .with_content(items(false));
    static PALETTE: TypeInfo = info("Palette", "paint::Palette")
        .with_kind(TypeKind::Value)
        .with_properties(&[
            PropertyInfo::new("Paint", "paint", "Option<Brush>")
                .with_nullable()
                .with_objects(|| SOLIDS)
                .with_object_conversion(),
            PropertyInfo::new("Weight", "weight", "Option<f32>")
                .with_nullable()
                .with_literal(number),
        ])
        .with_content(items(true));
    static PALETTES: &[&TypeInfo] = &[&PALETTE];
    static SETS: &[&TypeInfo] = &[&SET];
    static OWNER: TypeInfo = info("Owner", "paint::Owner")
        .with_properties(&[
            PropertyInfo::new("Set", "set", "Set").with_objects(|| SETS),
            PropertyInfo::new("Palette", "palette", "Palette").with_objects(|| PALETTES),
        ])
        .with_groups(&[artic_registry::PropertyGroupInfo {
            field: "finish",
            methods: "paint::FinishMethods",
            properties: &[PropertyInfo::new("Paint", "paint", "Brush")
                .with_objects(|| SOLIDS)
                .with_object_conversion()],
        }]);

    // `items` at run time gives a `SOLIDS` collection in `items` with the conversion it is given.
    #[test]
    fn items_at_run_time_hold_each_setting() {
        for convert in [false, true] {
            assert!(matches!(
                items(convert),
                ContentInfo::Collection {
                    field: "items",
                    method: None,
                    convert_items,
                    takes,
                    text_wrapper,
                    ..
                } if convert_items == convert
                    && takes().is_some_and(|types| std::ptr::eq(types, SOLIDS))
                    && text_wrapper().is_none()
            ));
        }
    }

    /// Returns the setter argument without the lint attribute on its outer block.
    fn argument(name: &str, values: Vec<Input>) -> Expr {
        let property = property_elements(file(), name, 10, values);
        let (view, errors) = checked(element(file(), &OWNER, 0, vec![property]));
        assert!(!errors.has_errors(), "{errors}");
        let (view, errors) = lower(&view, &CratePaths::new(), &[]);
        assert!(!errors.has_errors(), "{errors}");
        let view = view.unwrap();
        assert_eq!(
            view.traits.contains_key("::paint::FinishMethods"),
            name == "Paint"
        );
        let [node] = view.elements.as_array().expect("only the owner");
        let [setter] = node.setters.as_array().expect("one setter");
        let mut value = setter.value.clone();
        if let Expr::Block(block) = &mut value {
            let [attr] = block.attrs.as_array().expect("one lint attribute");
            let expected = quote::quote! {
                #[allow(
                    clippy::field_reassign_with_default,
                    reason = "markup sets only the fields it writes"
                )]
            };
            assert_eq!(attr.to_token_stream().to_string(), expected.to_string());
            block.attrs.clear();
        }
        value
    }

    /// A solid brush with one written field.
    fn solid() -> Input {
        element(
            file(),
            &SOLID,
            20,
            vec![property(file(), "Opacity", 22, "0.5")],
        )
    }

    // The generic builder accepts the concrete value. An outer conversion would have no target.
    #[test]
    fn builder_takes_the_bare_value() {
        let value = argument("Paint", vec![solid()]);
        let expected = quote::quote! {{
            let mut __value: ::paint::SolidColorBrush = ::core::default::Default::default();
            __value.opacity = 0.5_f32;
            __value
        }};
        assert_eq!(value.to_token_stream().to_string(), expected.to_string());
    }

    // An empty value needs only a default with its concrete type.
    #[test]
    fn empty_value_uses_the_typed_default() {
        let value = argument("Paint", vec![element(file(), &SOLID, 20, vec![])]);
        let expected = quote::quote! {
            <::paint::SolidColorBrush as ::core::default::Default>::default()
        };
        assert_eq!(value.to_token_stream().to_string(), expected.to_string());
    }

    // A node takes one array of converted values through a setter and no child handles.
    #[test]
    fn node_value_items_use_one_setter() {
        let items = children(file(), 10, vec![solid()]);
        let (view, errors) = checked(element(file(), &SWATCH, 0, vec![items]));
        assert!(!errors.has_errors(), "{errors}");

        let (view, errors) = lower(&view, &CratePaths::new(), &[]);

        assert!(!errors.has_errors(), "{errors}");
        let view = view.unwrap();
        let [node] = view.elements.as_array().expect("only the swatch");
        let [setter] = node.setters.as_array().expect("one setter");
        let item = argument("Paint", vec![solid()]);
        let expected = quote::quote! {
            #[allow(
                clippy::field_reassign_with_default,
                reason = "markup sets only the fields it writes"
            )]
            { [#item.into()] }
        };
        assert_eq!(setter.method, "items");
        assert_eq!(
            setter.value.to_token_stream().to_string(),
            expected.to_string()
        );
        assert!(node.content.is_none());
    }

    // A concrete collection field does have a target for the array conversion.
    #[test]
    fn collection_field_converts_the_array() {
        let value = argument("Set", vec![solid()]);
        let item = argument("Paint", vec![solid()]);
        let expected = quote::quote! {{
            let mut __value: ::paint::Set = ::core::default::Default::default();
            __value.items = [#item].into();
            __value
        }};
        assert_eq!(value.to_token_stream().to_string(), expected.to_string());
    }

    // Both a nested optional field and each item require conversion, even for one accepted type.
    #[test]
    fn family_conversions_have_concrete_targets() {
        let brush = element(file(), &SOLID, 30, vec![]);
        let palette = element(
            file(),
            &PALETTE,
            20,
            vec![
                property_elements(file(), "Paint", 25, vec![brush.clone()]),
                null(file(), None, "Weight", 40),
                children(file(), 50, vec![brush]),
            ],
        );
        let value = argument("Palette", vec![palette]);
        let item = quote::quote! {
            <::paint::SolidColorBrush as ::core::default::Default>::default().into()
        };
        let expected = quote::quote! {{
            let mut __value: ::paint::Palette = ::core::default::Default::default();
            __value.paint = ::core::option::Option::Some(#item);
            __value.weight = ::core::option::Option::None;
            __value.items = [#item].into();
            __value
        }};
        assert_eq!(value.to_token_stream().to_string(), expected.to_string());
    }

    // The group path and literal are independent diagnostics, even when both are invalid.
    #[test]
    fn a_bad_literal_does_not_hide_the_group_path() {
        let (view, _) = checked(element(
            file(),
            &PANEL,
            0,
            vec![property(file(), "Margin", 10, "wide")],
        ));
        let mut paths = CratePaths::new();
        paths.path("test_ui", "not a path");
        let (_, errors) = lower(&view, &paths, &[]);
        assert!(reported(&errors).contains(&at("`wide` isn't a number", 11)));
        assert!(
            reported(&errors).contains(&at("`not a path::LayoutMethods` isn't a Rust path", 11))
        );
    }

    // A bad item still leaves the next item to be checked at its own span.
    #[test]
    fn collection_reports_each_bad_literal() {
        let items = [20, 30].map(|at| {
            element(
                file(),
                &SOLID,
                at,
                vec![property(file(), "Opacity", at + 2, "bad")],
            )
        });
        let property = property_elements(file(), "Set", 10, items.into());
        let (view, _) = checked(element(file(), &OWNER, 0, vec![property]));
        let (_, errors) = lower(&view, &CratePaths::new(), &[]);
        assert_eq!(
            reported(&errors),
            [23, 33].map(|pos| at("`bad` isn't a number", pos))
        );
    }

    // Optional text is written as the inner literal wrapped in Some.
    #[test]
    fn optional_field_wraps_a_literal() {
        let palette = element(
            file(),
            &PALETTE,
            20,
            vec![property(file(), "Weight", 30, "2")],
        );
        let value = argument("Palette", vec![palette]);
        let expected = quote::quote! {{
            let mut __value: ::paint::Palette = ::core::default::Default::default();
            __value.weight = ::core::option::Option::Some(2.0_f32);
            __value
        }};
        assert_eq!(value.to_token_stream().to_string(), expected.to_string());
    }

    // A null value in a converting field is the bare `None`: a conversion would have no target.
    #[test]
    fn optional_converting_field_takes_a_bare_null() {
        let palette = element(file(), &PALETTE, 20, vec![null(file(), None, "Paint", 30)]);
        let value = argument("Palette", vec![palette]);
        let expected = quote::quote! {{
            let mut __value: ::paint::Palette = ::core::default::Default::default();
            __value.paint = ::core::option::Option::None;
            __value
        }};
        assert_eq!(value.to_token_stream().to_string(), expected.to_string());
    }
}

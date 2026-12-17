//! [`load`]: a view read and checked by [`check`], then built in a tree. The loader sets values
//! from the leaves up and links children from the root down.

use crate::{LoadedView, Names};
use artic_core::error::Chain;
use artic_core::property::Precedence;
use artic_core::tree::{NodeId, UiTree};
use artic_diagnostics::{CappedDiagnostics, Diagnostic, Diagnostics, SourceId, SourceMap, Span};
use artic_registry::{ContentInfo, FromView, PropertyAccess, Registry, TypeInfo, ViewError};
use artic_view::document::{Text, Value};
use artic_view::{
    CheckedContent, CheckedElement, CheckedName, CheckedView, Language, conversion_error,
    null_error,
};

/// Loads one document of `language` into `tree` and returns the loaded view: its root, the node of
/// each name it writes, and its code type. Pass the code type the caller expects, or `None` for
/// a view without one. A mismatch comes back with the checker's problems in source order,
/// before looking up the code type or building any node.
///
/// After the same checks the compiler runs, the loader creates each node before its parent.
/// It sets the node's properties and then its attached properties at `Precedence::Local`.
/// For a view with a code type, `registry` finds the type by its Rust path. Its descriptor's
/// [`from_view`](TypeInfo::from_view) creates the root from the named nodes.
/// The loader then links each parent's children in document order, starting at the root and
/// using the code type's own content when it replaces the root.
///
/// # Errors
///
/// If the language can't read a document, returns its problems unchanged. Otherwise returns up
/// to `max_errors` problems in source order, followed by a summary of any others. These include
/// the language's errors, unknown types and properties, values their types refuse with the
/// compiler's message, a code type the registry doesn't hold or can't build from a view, and each
/// field of the code type its view names no node for, or a node of another type. When the code
/// type isn't built, after its own error or an earlier one, the root's values are still checked,
/// on a node of the root's own type.
/// `tree` then holds no node this call created.
pub fn load(
    tree: &mut UiTree,
    sources: &SourceMap,
    file: SourceId,
    language: &(impl Language + ?Sized),
    registry: &Registry,
    code_type: Option<&'static TypeInfo>,
    max_errors: usize,
) -> Result<LoadedView, Diagnostics> {
    check(sources, file, language, registry, max_errors).build(tree, code_type)
}

/// Reads the file `file` of `language` and checks the document as [`load()`] does, once, keeping
/// the result for [`Checked::code_type`] and [`Checked::build`], so a caller that needs the view's
/// code type before it builds the view reads the file once. The check and the build share
/// the same limit of `max_errors` reported problems.
pub fn check<'r>(
    sources: &SourceMap,
    file: SourceId,
    language: &(impl Language + ?Sized),
    registry: &'r Registry,
    max_errors: usize,
) -> Checked<'r> {
    let (document, problems) = language.read(sources, file, registry);
    let Some(document) = document else {
        return Checked(Err(problems));
    };
    let mut diagnostics = CappedDiagnostics::new(max_errors);
    diagnostics.extend(problems);
    let view = artic_view::check(&document, &mut diagnostics);
    let missing_root_name = view.root.is_none().then(|| {
        document
            .root
            .ty
            .as_ref()
            .map_or_else(|problem| problem.diagnostic.span, |ty| ty.span)
    });
    Checked(Ok(CheckedDocument {
        registry,
        view,
        missing_root_name,
        diagnostics,
    }))
}

/// A file read by [`check()`]. Its private result keeps the checked view together with the
/// registry and collector it was checked with, or holds the language's problems unchanged
/// when it couldn't read a document.
#[derive(Debug)]
pub struct Checked<'r>(Result<CheckedDocument<'r>, Diagnostics>);

/// A document ready to build with the problems found so far.
#[derive(Debug)]
struct CheckedDocument<'r> {
    registry: &'r Registry,
    view: CheckedView,
    /// An unresolved or value root has no checked element to supply its type name's span.
    missing_root_name: Option<Span>,
    diagnostics: CappedDiagnostics,
}

/// Which code type a build may use for the root.
enum ExpectedCodeType {
    /// Use the code type the view names, if any.
    Declared,
    /// Require the view to match the caller's choice, including the absence of a code type.
    Exact(Option<&'static TypeInfo>),
}

impl Checked<'_> {
    /// Keeps the checked view if the language read a document, even one with problems.
    ///
    /// # Errors
    ///
    /// If the language could not read a document, returns its diagnostics in the order it
    /// reported them, preserving any final summary.
    pub fn require_document(self) -> Result<Self, Diagnostics> {
        self.0.map(|document| Self(Ok(document)))
    }

    /// The code type the view names, found in the registry without building the view, and no node
    /// is created. `Ok(None)` for a view without a code type; a view that has other problems still
    /// names its code type.
    ///
    /// # Errors
    ///
    /// Returns the language's diagnostics for a file it can't read as a document, which names no
    /// code type, however the file was meant, and, for a view that names a type the registry
    /// doesn't hold or can't build from a view, only the lookup problem. Use
    /// [`build_as_declared`](Checked::build_as_declared) to report the view's other problems too.
    pub fn code_type(&self) -> Result<Option<&'static TypeInfo>, Diagnostics> {
        let document = self.0.as_ref().map_err(Clone::clone)?;
        let Some(path) = &document.view.code_type else {
            return Ok(None);
        };
        view_type(document.registry, path)
            .map(|(info, _)| Some(info))
            .map_err(|problem| Diagnostics::from(*problem))
    }

    /// Builds the view into `tree`, with the caller's expected `code_type`, as [`load()`] does.
    ///
    /// # Errors
    ///
    /// As [`load()`], a code-type mismatch comes back with the checker's problems in source
    /// order. No node this call created stays in `tree`.
    pub fn build(
        self,
        tree: &mut UiTree,
        code_type: Option<&'static TypeInfo>,
    ) -> Result<LoadedView, Diagnostics> {
        self.build_view(tree, ExpectedCodeType::Exact(code_type))
            .map(|(loaded, _, _)| loaded)
    }

    /// Builds the view as [`build`](Checked::build) does with the code type the view names,
    /// or with `None` when it names none.
    ///
    /// # Errors
    ///
    /// As [`build`](Checked::build). If the registry doesn't hold the declared type or can't
    /// build it from a view, that problem comes back with the checker's problems in source
    /// order. No node this call created stays in `tree`.
    pub fn build_as_declared(self, tree: &mut UiTree) -> Result<LoadedView, Diagnostics> {
        self.build_view(tree, ExpectedCodeType::Declared)
            .map(|(loaded, _, _)| loaded)
    }

    /// Checks whether the view names `expected` and the existing node `into` can take that view.
    /// [`build_into`](Checked::build_into) checks the same conditions before changing the node.
    ///
    /// # Errors
    ///
    /// A missing or different code type comes back with the checker's problems in source order.
    /// Otherwise, reports the problems [`code_type`](Checked::code_type) and `build_into` find
    /// when `into` can't take the view: `tree` doesn't hold it, it isn't a node of the view's code
    /// type, its logical and visual children differ, or the code type can't be rebuilt in place.
    /// A view that names its code type but has other problems passes. `build_into` reports those.
    pub fn check_into(
        &self,
        tree: &UiTree,
        into: NodeId,
        expected: &'static TypeInfo,
    ) -> Result<(), Diagnostics> {
        let document = self.0.as_ref().map_err(Clone::clone)?;
        let view = &document.view;
        if let Some(problem) = code_type_refusal(view, document.missing_root_name, Some(expected)) {
            return Err(with_refusal(document.diagnostics.clone(), problem));
        }
        let info = self
            .code_type()?
            .expect("the view names the expected code type");
        can_build_into(tree, view, info, into).map_err(|problem| Diagnostics::from(*problem))
    }

    /// Builds the view into `into`, an existing node of the caller's `expected` code type.
    /// Returns the loaded view, whose root is `into`.
    ///
    /// The view is built first as [`build`](Checked::build) builds it, on a fresh node of its code
    /// type, so every problem it has is found before `into` changes. Then [`UiTree::free`] frees
    /// `into`'s children and every node they reach through child links of either tree, detaching
    /// each freed node from any surviving parent outside the view. The fresh node's children move
    /// under `into` through the code type's content. The code type's
    /// [`rebind_view`](TypeInfo::rebind_view) points `into` at the view's named nodes, the root's
    /// property and attached values are set on it, and the fresh node is freed. `into` keeps its
    /// id, its parent and its place there, the code type's own fields, and the values set on it
    /// that the view doesn't write. A code type whose content isn't a collection gets no children
    /// on the fresh node, which only that collection adds, so it has none to move.
    ///
    /// # Errors
    ///
    /// As [`build`](Checked::build), including the checker's problems alongside a code-type
    /// mismatch. After the view builds, this also reports what
    /// [`check_into`](Checked::check_into) refuses: `tree` no longer holds `into`, `into` isn't a
    /// node of the view's code type, its logical and visual children differ, or the code type
    /// has no [`rebind_view`](TypeInfo::rebind_view). The tree stays unchanged.
    pub fn build_into(
        self,
        tree: &mut UiTree,
        into: NodeId,
        expected: &'static TypeInfo,
    ) -> Result<LoadedView, Diagnostics> {
        let (fresh, view, diagnostics) =
            self.build_view(tree, ExpectedCodeType::Exact(Some(expected)))?;
        let info = fresh
            .code_type
            .expect("the view built the expected code type");
        if let Err(problem) = can_build_into(tree, &view, info, into) {
            tree.free(fresh.root);
            return Err(Diagnostics::from(*problem));
        }
        for child in tree
            .shared_children(into)
            .expect("the kept node's children were checked")
        {
            tree.free(child);
        }
        if let Some(ContentInfo::Collection { add_child, .. }) = info.content {
            for child in tree
                .shared_children(fresh.root)
                .expect("the view's root holds its content in both trees")
            {
                add_child(tree, into, child)
                    .expect("the code type's content takes back what it took on the fresh node");
            }
        }
        let rebind_view = info
            .rebind_view
            .expect("the code type's rebind_view was checked");
        assert!(
            rebind_view(tree, fresh.root, into),
            "both nodes are of the code type"
        );
        let root = view.root.expect("a view that builds has a root");
        let mut build = Build {
            tree,
            nodes: Vec::new(),
            check_passed: true,
            diagnostics,
        };
        build.values(&view.elements[root], into);
        assert!(
            !build.diagnostics.has_errors(),
            "the root's values were set on the fresh node of the same type"
        );
        tree.free(fresh.root);
        Ok(LoadedView::new(into, fresh.names, fresh.code_type))
    }

    /// Builds the view into `tree` as [`build`](Checked::build) does, and returns the loaded view
    /// with the checked view, its names taken, and the collector for replaying the root's values.
    fn build_view(
        self,
        tree: &mut UiTree,
        expected: ExpectedCodeType,
    ) -> Result<(LoadedView, CheckedView, CappedDiagnostics), Diagnostics> {
        let CheckedDocument {
            registry,
            mut view,
            missing_root_name,
            diagnostics,
        } = self.0?;
        if let ExpectedCodeType::Exact(code_type) = expected
            && let Some(problem) = code_type_refusal(&view, missing_root_name, code_type)
        {
            return Err(with_refusal(diagnostics, problem));
        }
        let mut build = Build {
            tree,
            nodes: Vec::with_capacity(view.elements.len()),
            check_passed: !diagnostics.has_errors(),
            diagnostics,
        };
        let code_type_root = view.root.filter(|_| view.code_type.is_some());
        for (index, element) in view.elements.iter().enumerate() {
            let node = if code_type_root == Some(index) {
                None
            } else {
                build.element(element)
            };
            build.nodes.push(node);
        }
        let code_type = view.code_type.as_ref().and_then(|path| {
            let built = build.code_type(&view, path, registry);
            if built.is_none() {
                build.check_root_values(&view);
            }
            built
        });
        build.link_children(&view, code_type);
        let Build {
            tree,
            nodes,
            diagnostics,
            ..
        } = build;
        match view.root.and_then(|root| nodes[root]) {
            Some(root) if !diagnostics.has_errors() => {
                let names = std::mem::take(&mut view.names)
                    .into_iter()
                    .map(|name| {
                        let node = nodes[name.element]
                            .expect("a load without errors built every named element");
                        (name.name.text, node)
                    })
                    .collect();
                Ok((
                    LoadedView::new(root, Names::new(names), code_type),
                    view,
                    diagnostics,
                ))
            }
            _ => {
                for node in nodes.into_iter().rev().flatten() {
                    if tree.contains(node) {
                        tree.free(node);
                    }
                }
                Err(diagnostics.finish())
            }
        }
    }
}

/// Checks the declared code type before looking it up or creating any part of the view.
fn code_type_refusal(
    view: &CheckedView,
    missing_root_name: Option<Span>,
    expected: Option<&TypeInfo>,
) -> Option<Diagnostic> {
    let help = "load the view as its code type, so the caller names the code type it builds";
    let problem = match (&view.code_type, expected) {
        (None, None) => return None,
        (Some(path), Some(info)) if path.text == info.rust_path => return None,
        (Some(path), None) => Diagnostic::error(
            path.span,
            format!(
                "this view names the code type `{}`, which this load doesn't build",
                path.text
            ),
        )
        .with_help(help),
        (Some(path), Some(info)) => Diagnostic::error(
            path.span,
            format!(
                "this view names the code type `{}`, not `{}`",
                path.text, info.rust_path
            ),
        )
        .with_help(help),
        (None, Some(info)) => Diagnostic::error(
            view.root
                .map(|index| view.elements[index].ty.span)
                .or(missing_root_name)
                .unwrap_or(view.span),
            format!(
                "this view has no code type; the caller loads it as `{}`",
                info.rust_path
            ),
        ),
    };
    Some(problem)
}

/// Reports the refusal alongside the problems found before looking up the code type.
fn with_refusal(mut diagnostics: CappedDiagnostics, problem: Diagnostic) -> Diagnostics {
    diagnostics.push(problem);
    diagnostics.finish()
}

/// Checks that the view's code type can be rebuilt in place and that `into` is a node of that
/// type whose logical and visual children agree. Reports any problem at the code type.
fn can_build_into(
    tree: &UiTree,
    view: &CheckedView,
    info: &'static TypeInfo,
    into: NodeId,
) -> Result<(), Box<Diagnostic>> {
    let span = view.code_type.as_ref().map_or(view.span, |path| path.span);
    let problem = |message: String| Box::new(Diagnostic::error(span, message));
    if info.rebind_view.is_none() {
        return Err(Box::new(
            Diagnostic::error(
                span,
                format!("`{}` can't be rebuilt in place", info.rust_path),
            )
            .with_help(
                "its descriptor has no `TypeInfo::rebind_view` to point a node at new named nodes",
            ),
        ));
    }
    let Some(object) = tree.get(into) else {
        return Err(problem(
            "the node to build the view into isn't in the tree".to_owned(),
        ));
    };
    if !(info.is)(object) {
        return Err(problem(format!(
            "the node to build the view into isn't a `{}`",
            info.rust_path
        )));
    }
    if tree.shared_children(into).is_err() {
        return Err(problem(
            "the node to build the view into holds different logical and visual children"
                .to_owned(),
        ));
    }
    Ok(())
}

/// The code type `path` names in `registry` and the function that creates it from a view's nodes,
/// or the problem when the registry doesn't hold it or can't build it from a view.
fn view_type(
    registry: &Registry,
    path: &Text,
) -> Result<(&'static TypeInfo, FromView), Box<Diagnostic>> {
    let info = registry.type_by_rust_path(&path.text).ok_or_else(|| {
        Box::new(
            Diagnostic::error(
                path.span,
                format!("`{}` isn't a registered type", path.text),
            )
            .with_help("the code type's crate must be linked into the app"),
        )
    })?;
    let from_view = info.from_view.ok_or_else(|| {
        Box::new(
            Diagnostic::error(
                path.span,
                format!("`{}` isn't a view's code type", path.text),
            )
            .with_help("a code type is the struct `#[ui_class]` makes from this view"),
        )
    })?;
    Ok((info, from_view))
}

/// The build's state.
struct Build<'a> {
    tree: &'a mut UiTree,
    /// Each element's node, by its index in the view, or `None` for one markup can't create.
    nodes: Vec<Option<NodeId>>,
    /// Whether the language and the checker found no error, so a child the content refuses is a
    /// problem of its own.
    check_passed: bool,
    diagnostics: CappedDiagnostics,
}

impl Build<'_> {
    /// Creates a node and sets its values, or returns `None` for a type markup can't create.
    fn element(&mut self, element: &CheckedElement) -> Option<NodeId> {
        let new = element.ty.info.new?;
        let node = new(self.tree);
        self.values(element, node);
        Some(node)
    }

    /// Sets the values of the view's root on a node of the root's own type, reporting what it
    /// refuses, then frees that node: the root's values are checked when its code type isn't built.
    /// Its children aren't added: the checker already checked them against the root's type, and
    /// freeing the node would free them with it.
    fn check_root_values(&mut self, view: &CheckedView) {
        let Some(root) = view.root else {
            return;
        };
        if let Some(stand_in) = self.element(&view.elements[root]) {
            self.tree.free(stand_in);
        }
    }

    /// Creates the code type `path` names in the place of the view's root from the named nodes, and
    /// sets the root's members on it; returns its descriptor, or `None` after reporting a code type
    /// the registry can't build, or a field its view doesn't fill. Nothing is created after an
    /// error, which may leave a name unbuilt.
    fn code_type(
        &mut self,
        view: &CheckedView,
        path: &Text,
        registry: &Registry,
    ) -> Option<&'static TypeInfo> {
        let (info, from_view) = match view_type(registry, path) {
            Ok(found) => found,
            Err(problem) => {
                self.diagnostics.push(*problem);
                return None;
            }
        };
        let root = view.root.filter(|_| !self.diagnostics.has_errors())?;
        let nodes = &self.nodes;
        let lookup = |field: &str| named(view, field).and_then(|name| nodes[name.element]);
        match from_view(self.tree, &lookup) {
            Ok(node) => {
                self.nodes[root] = Some(node);
                self.values(&view.elements[root], node);
                Some(info)
            }
            Err(errors) => {
                for error in errors {
                    let span = match &error {
                        ViewError::WrongType { field, .. } => {
                            named(view, field).map_or(path.span, |name| name.name.span)
                        }
                        _ => path.span,
                    };
                    self.diagnostics
                        .push(Diagnostic::error(span, error.to_string()));
                }
                None
            }
        }
    }

    /// The checker lists children before their parent. In reverse, every child is still a
    /// leaf when linked, so its descendants do not need to inherit through the same link again.
    fn link_children(&mut self, view: &CheckedView, code_type: Option<&'static TypeInfo>) {
        for (index, element) in view.elements.iter().enumerate().rev() {
            let Some(node) = self.nodes[index] else {
                continue;
            };
            let owner = if view.root == Some(index) {
                code_type.unwrap_or(element.ty.info)
            } else {
                element.ty.info
            };
            for &child in children(element) {
                self.add_child(view, owner, node, child);
            }
        }
    }

    /// Sets the node's ordinary properties followed by its attached properties.
    fn values(&mut self, element: &CheckedElement, node: NodeId) {
        for (property, value) in &element.properties {
            self.set_value(node, property.info.name, property.info.access, value);
        }
        for attached in &element.attached {
            self.set_value(
                node,
                &attached.qualified_name(),
                attached.info.access,
                &attached.value,
            );
        }
    }

    /// Sets the property `name` of `node` from `value` through `access`, reporting a value its type
    /// refuses.
    fn set_value(
        &mut self,
        node: NodeId,
        name: &str,
        access: Option<&'static PropertyAccess>,
        value: &Value,
    ) {
        let Some(access) = access else {
            self.diagnostics.push(
                Diagnostic::error(value.span(), format!("`{name}` can't be set at run time"))
                    .with_help("its type was registered without property access"),
            );
            return;
        };
        let result = match value {
            Value::Text(text) => (access.set_text)(self.tree, node, &text.text, Precedence::Local)
                .map_err(|error| conversion_error(text, name, error.literal_message())),
            Value::Null { span } => (access.set_null)(self.tree, node, Precedence::Local)
                .map_err(|error| null_error(*span, name, error)),
        };
        if let Err(problem) = result {
            self.diagnostics.push(problem);
        }
    }

    /// Adds the node of the view's element `child` to `node`, of the type `owner`, through
    /// `owner`'s content.
    fn add_child(
        &mut self,
        view: &CheckedView,
        owner: &'static TypeInfo,
        node: NodeId,
        child: usize,
    ) {
        let Some(child_node) = self.nodes[child] else {
            return;
        };
        let added = match owner.content {
            Some(ContentInfo::Collection { add_child, .. }) => {
                add_child(self.tree, node, child_node).map_err(|error| Chain(&error).to_string())
            }
            _ => Err("it takes no children".to_owned()),
        };
        if let Err(label) = added
            && self.check_passed
        {
            let help = if owner.from_view.is_some() {
                "a code type takes the content of the root its view was compiled with"
            } else {
                "its collection refused a child the check accepted, which `UiCollection::push_child` doesn't allow"
            };
            self.diagnostics.push(
                Diagnostic::error(
                    view.elements[child].ty.span,
                    format!("`{}` refused this child", owner.name),
                )
                .with_label(label)
                .with_help(help),
            );
        }
    }
}

/// The view's elements `element` holds as its content, by index.
fn children(element: &CheckedElement) -> &[usize] {
    match &element.content {
        CheckedContent::None => &[],
        CheckedContent::Child(child) => std::slice::from_ref(child),
        CheckedContent::Children(children) => children,
    }
}

/// The name of `view` that gives the field `field`, written raw as the code type writes it.
fn named<'v>(view: &'v CheckedView, field: &str) -> Option<&'v CheckedName> {
    view.names.iter().find(|name| name.field == field)
}

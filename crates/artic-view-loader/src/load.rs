//! [`load`]: a view read and checked by [`check`], then built in a tree. The loader sets values
//! from the leaves up and links children from the root down.

use crate::{LoadedView, Names};
use artic_core::error::Chain;
use artic_core::property::Precedence;
use artic_core::tree::{NodeId, UiTree};
use artic_diagnostics::{CappedDiagnostics, Diagnostic, Diagnostics, SourceId, SourceMap, Span};
use artic_registry::{
    ContentInfo, FromView, PropertyAccess, Registry, TypeInfo, TypeKind, ViewError,
};
use artic_view::document::{Text, Value};
use artic_view::{
    CheckedContent, CheckedElement, CheckedName, CheckedValue, CheckedView, Language,
    conversion_error, null_error, value_error,
};
use std::collections::HashSet;

/// Loads one document of `language` into `tree` and returns the loaded view: its root, the node of
/// each name it writes, and its code type. Pass the code type the caller expects, or `None` for
/// a view without one. A mismatch comes back with the checker's problems in source order,
/// before looking up the code type or building any node.
///
/// After the same checks the compiler runs, the loader creates each node before its parent.
/// It sets the node's properties from their values, then its attached properties, all at
/// `Precedence::Local`.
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

/// The file isn't a readable document, or it names a type the registry doesn't hold or can't
/// build from a view. [`build`](Checked::build) and
/// [`build_as_declared`](Checked::build_as_declared) report why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownCodeType;

/// A document ready to build with the problems found so far.
#[derive(Debug, Clone)]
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

impl<'r> Checked<'r> {
    /// Keeps the checked view if the language read a document, even one with problems.
    ///
    /// # Errors
    ///
    /// If the language could not read a document, returns its diagnostics in the order it
    /// reported them, preserving any final summary.
    pub fn require_document(self) -> Result<Self, Diagnostics> {
        self.0.map(|document| Self(Ok(document)))
    }

    /// Looks up the view's code type without building the view or reporting its problems.
    /// Returns `Ok(None)` if the view names no code type. Other problems in the view don't
    /// prevent a lookup.
    ///
    /// # Errors
    ///
    /// Returns [`UnknownCodeType`] if the file is unreadable or its code type can't be found
    /// or built from a view. Use [`build_as_declared`](Checked::build_as_declared) for the report.
    pub fn code_type(&self) -> Result<Option<&'static TypeInfo>, UnknownCodeType> {
        let document = self.0.as_ref().map_err(|_| UnknownCodeType)?;
        let Some(path) = &document.view.code_type else {
            return Ok(None);
        };
        view_type(document.registry, path)
            .map(|(info, _)| Some(info))
            .map_err(|_| UnknownCodeType)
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
        self.for_build(ExpectedCodeType::Exact(code_type))?
            .build_view(tree)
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
    ///
    /// # Security
    ///
    /// The view chooses the code type. It can name any code type in the registry and run
    /// that type's own constructor. Use this only for files you trust like the app's own code.
    /// For other files, use [`load()`] or [`build`](Checked::build) with the code type you expect.
    pub fn build_as_declared(self, tree: &mut UiTree) -> Result<LoadedView, Diagnostics> {
        self.for_build(ExpectedCodeType::Declared)?
            .build_view(tree)
            .map(|(loaded, _, _)| loaded)
    }

    /// Builds the view into nodes of the caller's `expected` code type. Skips any target inside
    /// another target's content through child links of either tree, since swapping that other
    /// target frees it. Returns one loaded view per target swapped, in `targets` order, each
    /// rooted at its target.
    ///
    /// The caller's descriptor names the expected Rust path. The target checks use the registry's
    /// descriptor for that path when present, just as the build does.
    ///
    /// Checks only the targets it swaps. Before changing any of them, it builds one copy of the
    /// view on a fresh node for each target it swaps. If a copy fails, it frees all earlier copies.
    ///
    /// [`UiTree::free`] frees the old children and every node they reach through child links of
    /// either tree, detaching them from surviving parents.
    /// The fresh node's children move under the target through the code type's content. Its
    /// [`rebind_view`](TypeInfo::rebind_view) points the target at the new named nodes. The
    /// root's property and attached values are set on the target and the fresh node is freed.
    /// The target keeps its id, parent, place, own fields and values the view doesn't write.
    /// A code type whose content isn't a collection has no children to move.
    ///
    /// # Errors
    ///
    /// As [`build`](Checked::build), including the checker's problems alongside a code-type
    /// mismatch. When the code type matches, the first target refusal follows the file's problems
    /// and any summary, for at most `max_errors + 2` entries. A target must be in `tree`, have
    /// the view's code type with [`rebind_view`](TypeInfo::rebind_view), and have the same
    /// logical and visual children. On error, the tree stays unchanged.
    ///
    /// # Panics
    ///
    /// `targets` must be nonempty and distinct. A swap sets the root's values and adds the
    /// content's children again on each target, so if a value's `FromStr` or a collection's
    /// `add_child` refuses what it accepted on the fresh copy, it panics after the tree changed.
    pub fn build_into(
        self,
        tree: &mut UiTree,
        targets: &[NodeId],
        expected: &'static TypeInfo,
    ) -> Result<Vec<LoadedView>, Diagnostics> {
        assert_targets(targets);
        let document = self.for_build(ExpectedCodeType::Exact(Some(expected)))?;
        let info = document
            .registry
            .type_by_rust_path(expected.rust_path)
            .unwrap_or(expected);
        let kept = swapped_targets(tree, targets);
        let refusal = kept
            .iter()
            .find_map(|&target| can_build_into(tree, &document.view, info, target).err());
        let mut copies = std::iter::repeat_n(document, kept.len());
        let copy = copies
            .next()
            .expect("the trees have no cycle, so one target is outside the others' content");
        let (fresh, view, diagnostics) = match copy.build_view(tree) {
            Ok(built) => built,
            Err(mut problems) => {
                if let Some(problem) = refusal {
                    problems.push(*problem);
                }
                return Err(problems);
            }
        };
        if let Some(problem) = refusal {
            tree.free(fresh.root);
            return Err(Diagnostics::from(*problem));
        }
        let mut built = Vec::with_capacity(kept.len());
        built.push((fresh, view, diagnostics));
        for copy in copies {
            match copy.build_view(tree) {
                Ok(copy) => built.push(copy),
                Err(problems) => {
                    for (fresh, _, _) in built {
                        tree.free(fresh.root);
                    }
                    return Err(problems);
                }
            }
        }
        Ok(kept
            .into_iter()
            .zip(built)
            .map(|(target, (fresh, view, diagnostics))| {
                swap_into(tree, target, fresh, view, diagnostics)
            })
            .collect())
    }

    /// Checks the caller's choice before looking up the code type or building any nodes.
    fn for_build(self, expected: ExpectedCodeType) -> Result<CheckedDocument<'r>, Diagnostics> {
        let document = self.0?;
        if let ExpectedCodeType::Exact(code_type) = expected
            && let Some(problem) =
                code_type_refusal(&document.view, document.missing_root_name, code_type)
        {
            return Err(with_refusal(document.diagnostics, problem));
        }
        Ok(document)
    }
}

impl CheckedDocument<'_> {
    /// Builds on a fresh node, returning the checked view and collector to replay root values.
    fn build_view(
        self,
        tree: &mut UiTree,
    ) -> Result<(LoadedView, CheckedView, CappedDiagnostics), Diagnostics> {
        let CheckedDocument {
            registry,
            mut view,
            diagnostics,
            ..
        } = self;
        let mut build = Build {
            tree,
            nodes: Vec::with_capacity(view.elements.len()),
            check_passed: !diagnostics.has_errors(),
            diagnostics,
        };
        let code_type_root = view.root.filter(|_| view.code_type.is_some());
        for (index, element) in view.elements.iter().enumerate() {
            let node = if code_type_root == Some(index) || element.ty.info.kind == TypeKind::Value {
                None
            } else {
                build.element(&view, element)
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
                free_remaining(tree, nodes.into_iter().rev().flatten());
                Err(diagnostics.finish())
            }
        }
    }
}

/// Checks that the caller supplied at least one target and named each only once.
fn assert_targets(targets: &[NodeId]) {
    assert!(
        !targets.is_empty(),
        "build_into requires at least one target"
    );
    let unique: HashSet<_> = targets.iter().copied().collect();
    assert_eq!(
        unique.len(),
        targets.len(),
        "build_into requires distinct targets"
    );
}

/// The targets in caller order, leaving out those another swap frees with its old content.
fn swapped_targets(tree: &UiTree, targets: &[NodeId]) -> Vec<NodeId> {
    let mut freed = HashSet::new();
    for &target in targets {
        let mut content = tree.subtree(target);
        content.remove(&target);
        freed.extend(content);
    }
    targets
        .iter()
        .copied()
        .filter(|target| !freed.contains(target))
        .collect()
}

/// Moves a freshly built view into a checked target and frees the temporary root.
fn swap_into(
    tree: &mut UiTree,
    into: NodeId,
    fresh: LoadedView,
    view: CheckedView,
    diagnostics: CappedDiagnostics,
) -> LoadedView {
    let info = fresh
        .code_type
        .expect("the view built the expected code type");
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
    build.values(&view, &view.elements[root], into);
    assert!(
        !build.diagnostics.has_errors(),
        "the root's values were set on the fresh node of the same type"
    );
    tree.free(fresh.root);
    LoadedView::new(into, fresh.names, fresh.code_type)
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

/// Frees the nodes a failed build or a collection left behind.
fn free_remaining(tree: &mut UiTree, nodes: impl IntoIterator<Item = NodeId>) {
    for node in nodes {
        if tree.contains(node) {
            tree.free(node);
        }
    }
}

/// Reports a descriptor that cannot write a value at run time.
fn missing_access(name: &str, span: Span) -> Diagnostic {
    Diagnostic::error(span, format!("`{name}` can't be set at run time"))
        .with_help("its type was registered without property access")
}

/// The build's state.
struct Build<'a> {
    tree: &'a mut UiTree,
    /// Each element's node, by its index in the view, or `None` for a value or an unbuilt node.
    nodes: Vec<Option<NodeId>>,
    /// Whether the language and the checker found no error, so a child the content refuses is a
    /// problem of its own.
    check_passed: bool,
    diagnostics: CappedDiagnostics,
}

impl Build<'_> {
    /// Creates a node and sets its values, or returns `None` for a type markup can't create.
    fn element(&mut self, view: &CheckedView, element: &CheckedElement) -> Option<NodeId> {
        let new = element.ty.info.new?;
        let node = new(self.tree);
        self.values(view, element, node);
        if matches!(
            element.ty.info.content,
            Some(ContentInfo::Collection { method: None, .. })
        ) {
            self.fill_values(view, element, node);
        }
        Some(node)
    }

    /// Stages a fresh value for each write because its owner takes it out of the tree.
    fn object(&mut self, view: &CheckedView, index: usize) -> Option<NodeId> {
        self.element(view, &view.elements[index])
    }

    /// Stages the collection's values and hands them to their owner in one batch.
    fn fill_values(&mut self, view: &CheckedView, element: &CheckedElement, node: NodeId) {
        let items = children(element);
        if !items.is_empty()
            && let Some(ContentInfo::Collection { add_children, .. }) = element.ty.info.content
        {
            let staged: Vec<_> = items
                .iter()
                .filter_map(|&item| self.object(view, item))
                .collect();
            if let Err(error) = add_children(self.tree, node, &staged) {
                free_remaining(self.tree, staged);
                self.diagnostics.push(Diagnostic::error(
                    element.ty.span,
                    Chain(&error).to_string(),
                ));
            }
        }
    }

    /// Sets the values of the view's root on a node of the root's own type, reporting what it
    /// refuses, then frees that node: the root's values are checked when its code type isn't built.
    /// Its children aren't added: the checker already checked them against the root's type, and
    /// freeing the node would free them with it.
    fn check_root_values(&mut self, view: &CheckedView) {
        let Some(root) = view.root else {
            return;
        };
        if let Some(stand_in) = self.element(view, &view.elements[root]) {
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
                self.values(view, &view.elements[root], node);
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
    fn values(&mut self, view: &CheckedView, element: &CheckedElement, node: NodeId) {
        for (property, value) in &element.properties {
            match value {
                CheckedValue::Value(value) => {
                    self.set_value(node, property.info.name, property.info.access, value)
                }
                CheckedValue::Object(index) => {
                    let span = view.elements[*index].ty.span;
                    let Some(access) = property.info.access else {
                        self.diagnostics
                            .push(missing_access(property.info.name, span));
                        continue;
                    };
                    if let Some(object) = self.object(view, *index)
                        && let Err(error) =
                            (access.set_object)(self.tree, node, object, Precedence::Local)
                    {
                        free_remaining(self.tree, [object]);
                        self.diagnostics.push(
                            Diagnostic::error(span, error.to_string())
                                .with_label(format!("for `{}`", property.info.name)),
                        );
                    }
                }
            }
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
            self.diagnostics.push(missing_access(name, value.span()));
            return;
        };
        let result = match value {
            Value::Text(text) => (access.set_text)(self.tree, node, &text.text, Precedence::Local)
                .map_err(|error| conversion_error(text, name, error.literal_message())),
            Value::Static(item) => {
                (access.set_static)(self.tree, node, item.info, Precedence::Local)
                    .map_err(|error| value_error(item.span, name, error.to_string()))
            }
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

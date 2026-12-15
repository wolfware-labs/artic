use artic_core::Object;
use artic_core::property::{Precedence, PropertyView};
use artic_core::tree::{NodeId, TreeKind, UiTree};
use artic_registry::{TypeInfo, UI_TYPES};
use std::collections::HashMap;
use std::fmt::Write;

/// Prints a subtree for comparison with another tree from the same build. The format may change
/// in any release.
///
/// Each header shows the registered type name, Rust path and sorted, escaped names supplied for
/// that node. An unregistered type prints `?`. Several matching registrations print their names
/// sorted, with their Rust paths in the same order. Each list uses `|` between entries.
/// Logical children print first, in order, then visual
/// children with no logical parent, marked with `~`. Indentation is two spaces per level.
/// A `visual:` line lists visual children when their order or membership differs. Names supplied
/// for nodes outside the subtree appear together at the end.
///
/// Fields print in visitor order when their effective source is above
/// [`Precedence::Default`]. A field whose key replaces its value with an ancestor's prints
/// `(Inherited)` even when the ancestor holds the default. A field whose key combines values
/// prints only when the node holds a level of its own. It shows the combined value with that
/// level as its source. Attached values print at every source, sorted by the whole line.
/// Attached keys with the same name do not identify their owner.
///
/// A [`NodeId`] value prints the target's path, such as `/Panel/Label[1]` or
/// `/Panel/~Part[0]`, or `outside` for a target outside the subtree. An `Option<NodeId>`
/// keeps its `Some(...)` or `None`. Other values use their ordinary [`Debug`](std::fmt::Debug)
/// output, including line breaks, nested node IDs and any ordering the type chooses.
///
/// The tree walk uses an explicit stack. Indentation and stored paths grow with depth, and
/// reading an inherited value follows its chain of sources.
///
/// # Panics
///
/// Panics if `root` is stale or a property read during the walk has been disposed.
///
/// # Examples
///
/// ```
/// use artic_core::Object;
/// use artic_core::property::PropertyVisitor;
/// use artic_core::tree::UiTree;
/// use artic_registry::{TypeInfo, is_a, register_type};
/// use artic_test::serialize_tree;
///
/// #[derive(Debug)]
/// struct Dial;
/// impl Object for Dial {
///     fn visit_properties(&self, _: &mut PropertyVisitor<'_>) {}
/// }
/// static DIAL: TypeInfo = TypeInfo::node("Dial", "widgets::Dial", is_a::<Dial>);
/// register_type!(DIAL);
///
/// let mut tree = UiTree::new();
/// let root = tree.alloc(Box::new(Dial));
/// assert_eq!(serialize_tree(&tree, root, [("volume", root)]), "Dial widgets::Dial #volume\n");
/// ```
#[must_use]
pub fn serialize_tree<'a>(
    tree: &UiTree,
    root: NodeId,
    names: impl IntoIterator<Item = (&'a str, NodeId)>,
) -> String {
    serialize_with(&UI_TYPES, tree, root, names)
}

struct Entry {
    id: NodeId,
    depth: usize,
    prefix: &'static str,
    name: String,
    rust_path: String,
    label: String,
}

struct Walk {
    entries: Vec<Entry>,
    indices: HashMap<NodeId, usize>,
}

impl Walk {
    fn label(&self, id: NodeId) -> &str {
        self.indices
            .get(&id)
            .map_or("outside", |&i| self.entries[i].label.as_str())
    }
}

fn type_names(types: &[&TypeInfo], object: &dyn Object) -> (String, String) {
    let mut matches: Vec<_> = types
        .iter()
        .filter(|ty| (ty.is)(object))
        .map(|ty| (ty.name, ty.rust_path))
        .collect();
    if matches.is_empty() {
        return ("?".into(), "?".into());
    }
    matches.sort_unstable();
    let (names, paths): (Vec<_>, Vec<_>) = matches.into_iter().unzip();
    (names.join("|"), paths.join("|"))
}

fn labels(types: &[&TypeInfo], tree: &UiTree, root: NodeId) -> Walk {
    let mut walk = Walk {
        entries: Vec::new(),
        indices: HashMap::new(),
    };
    let mut stack = vec![(root, None::<(usize, TreeKind, usize)>)];
    while let Some((id, parent)) = stack.pop() {
        let (name, rust_path) = type_names(types, tree.get(id).expect("stale node"));
        let (depth, prefix, label) = match parent {
            Some((parent, kind, index)) => {
                let parent = &walk.entries[parent];
                let prefix = if kind == TreeKind::Visual { "~" } else { "" };
                (
                    parent.depth + 1,
                    prefix,
                    format!("{}/{prefix}{name}[{index}]", parent.label),
                )
            }
            None => (0, "", format!("/{name}")),
        };
        let position = walk.entries.len();
        walk.indices.insert(id, position);
        walk.entries.push(Entry {
            id,
            depth,
            prefix,
            name,
            rust_path,
            label,
        });
        let start = stack.len();
        for kind in TreeKind::ALL {
            stack.extend(
                tree.children(kind, id)
                    .enumerate()
                    .filter(|(_, child)| {
                        !walk.indices.contains_key(child)
                            && (kind == TreeKind::Logical
                                || tree.parent(TreeKind::Logical, *child).is_none())
                    })
                    .map(|(index, child)| (child, Some((position, kind, index)))),
            );
        }
        stack[start..].reverse();
    }
    walk
}

fn write_properties(out: &mut String, tree: &UiTree, entry: &Entry, walk: &Walk, indent: &str) {
    let mut attached = Vec::new();
    tree.visit_properties(entry.id, |view| {
        let source = view.source();
        if view.is_attached() || source > Precedence::Default {
            let mut line = format!("{indent}  {} = ", view.name());
            write_value(&mut line, view, walk);
            if view.is_attached() {
                let _ = writeln!(line, " ({source:?}, attached)");
                attached.push(line);
            } else {
                let _ = writeln!(line, " ({source:?})");
                out.push_str(&line);
            }
        }
    });
    attached.sort_unstable();
    for line in attached {
        out.push_str(&line);
    }
}

fn write_value(out: &mut String, view: PropertyView<'_>, walk: &Walk) {
    if let Some(id) = view.value::<NodeId>() {
        out.push_str(walk.label(id));
    } else if let Some(optional) = view.value::<Option<NodeId>>() {
        match optional {
            Some(id) => {
                let _ = write!(out, "Some({})", walk.label(id));
            }
            None => out.push_str("None"),
        }
    } else {
        view.with_value(|value| {
            let _ = write!(out, "{value:?}");
        });
    }
}

fn serialize_with<'a>(
    types: &[&TypeInfo],
    tree: &UiTree,
    root: NodeId,
    names: impl IntoIterator<Item = (&'a str, NodeId)>,
) -> String {
    let walk = labels(types, tree, root);
    let mut by_node = HashMap::<NodeId, Vec<&str>>::new();
    for (name, id) in names {
        by_node.entry(id).or_default().push(name);
    }
    let mut out = String::new();
    for entry in &walk.entries {
        let indent = "  ".repeat(entry.depth);
        let _ = write!(
            out,
            "{indent}{}{} {}",
            entry.prefix, entry.name, entry.rust_path
        );
        if let Some(mut names) = by_node.remove(&entry.id) {
            names.sort_unstable();
            for name in names {
                let _ = write!(out, " #{}", name.escape_debug());
            }
        }
        out.push('\n');
        write_properties(&mut out, tree, entry, &walk, &indent);
        let visual = || tree.children(TreeKind::Visual, entry.id);
        if !visual().eq(tree.children(TreeKind::Logical, entry.id)) {
            let _ = write!(out, "{indent}  visual:");
            for (i, child) in visual().enumerate() {
                let separator = if i == 0 { " " } else { ", " };
                let _ = write!(out, "{separator}{}", walk.label(child));
            }
            out.push('\n');
        }
    }
    let mut outside: Vec<_> = by_node.into_values().flatten().collect();
    if !outside.is_empty() {
        outside.sort_unstable();
        let names = outside
            .into_iter()
            .map(|n| n.escape_debug().to_string())
            .collect::<Vec<_>>();
        let _ = writeln!(out, "names outside the tree: {}", names.join(", "));
    }
    out
}

#[cfg(test)]
mod tests;

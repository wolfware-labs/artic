use artic_core::Object;
use artic_core::tree::{NodeId, TreeKind, UiTree};
use artic_registry::{TypeInfo, UI_TYPES};
use std::collections::HashMap;
use std::fmt::Write;

/// Prints a subtree in traversal order, with its registered types and the supplied node names.
///
/// # Panics
///
/// Panics if `root` is stale.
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
    let mut names = Vec::new();
    let mut paths = Vec::new();
    for ty in types.iter().filter(|ty| (ty.is)(object)) {
        names.push(ty.name);
        paths.push(ty.rust_path);
    }
    if names.is_empty() {
        return ("?".into(), "?".into());
    }
    names.sort_unstable();
    paths.sort_unstable();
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
        write!(
            out,
            "{indent}{}{} {}",
            entry.prefix, entry.name, entry.rust_path
        )
        .unwrap();
        if let Some(mut names) = by_node.remove(&entry.id) {
            names.sort_unstable();
            for name in names {
                write!(out, " #{}", name.escape_debug()).unwrap();
            }
        }
        out.push('\n');
        let visual = || tree.children(TreeKind::Visual, entry.id);
        if !visual().eq(tree.children(TreeKind::Logical, entry.id)) {
            write!(out, "{indent}  visual:").unwrap();
            for (i, child) in visual().enumerate() {
                let separator = if i == 0 { " " } else { ", " };
                write!(out, "{separator}{}", walk.label(child)).unwrap();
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
        writeln!(out, "names outside the tree: {}", names.join(", ")).unwrap();
    }
    out
}

#[cfg(test)]
mod tests;

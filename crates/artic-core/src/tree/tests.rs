mod adopted;
mod attached;
mod both;
mod build_scope;
mod dirty;
mod free;
mod handle;
mod handlers;
mod inheritance;
mod links;
mod node_map;
mod objects;
mod outside;
mod pairing;
mod property;
mod structure;
mod visual_links;
mod wiring;

use crate::Object;
use crate::property::PropertyVisitor;
use crate::tree::{NodeId, UiTree};

#[derive(Debug, PartialEq, Eq)]
struct Control;

impl Object for Control {
    fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
}

/// Allocates `N` nodes and returns their ids, in order.
fn nodes<const N: usize>(tree: &mut UiTree) -> [NodeId; N] {
    std::array::from_fn(|_| tree.alloc(Box::new(Control)))
}

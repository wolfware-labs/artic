//! The cost of composing an unchanged tree, including ordering siblings by z-index.

use artic_core::Object;
use artic_core::property::PropertyVisitor;
use artic_core::tree::{NodeId, TreeKind, UiTree};
use artic_layout::geometry::Rect;
use artic_render::{Color, Compositor, Layers, Nodes, SceneBuilder, SceneItem};
use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;

#[derive(Debug)]
struct Tile(i32);

impl Object for Tile {
    fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
}

struct Tiles;

impl Nodes for Tiles {
    fn layers(&self, tree: &UiTree, node: NodeId) -> Layers {
        Layers {
            z_index: tree.get_as::<Tile>(node).unwrap().0,
            ..Layers::default()
        }
    }

    fn record(&mut self, _tree: &UiTree, _node: NodeId, builder: &mut SceneBuilder) {
        builder.fill(Rect::new(0.0, 0.0, 1.0, 1.0), Color::rgb(0, 0, 0));
    }
}

/// A row or a leaf with a position in its parent's paint order.
fn tile(tree: &mut UiTree, parent: NodeId, z_index: i32) -> NodeId {
    let node = tree.alloc(Box::new(Tile(z_index)));
    tree.add_child(TreeKind::Visual, parent, node);
    node
}

/// Compose rows of ten leaves with every fragment already available.
fn compose(c: &mut Criterion) {
    for (name, leaves, indices) in [
        ("unchanged", 1000, [0; 3]),
        ("unchanged", 10_000, [0; 3]),
        ("z_index", 1000, [-1, 0, 1]),
    ] {
        let mut tree = UiTree::new();
        let root = tree.alloc(Box::new(Tile(0)));
        for i in 0..leaves / 10 {
            let row = tile(&mut tree, root, indices[i % 3]);
            for j in 0..10 {
                tile(&mut tree, row, indices[j % 3]);
            }
        }
        let mut compositor = Compositor::default();
        compositor.compose(&mut tree, root, &mut Tiles);
        let count = 1 + leaves / 10 + leaves;
        assert_eq!(compositor.recorded() as usize, count);
        let scene = compositor.compose(&mut tree, root, &mut Tiles);
        assert_eq!(compositor.recorded(), 0);
        assert_eq!(scene.items().len(), count);
        let SceneItem::Fragment(second_leaf) = &scene.items()[3] else {
            panic!("expected the second leaf");
        };
        assert_eq!(Tiles.layers(&tree, second_leaf.node()).z_index, indices[0]);
        c.bench_function(&format!("compose/{name}/{leaves}"), |b| {
            b.iter(|| compositor.compose(&mut tree, black_box(root), &mut Tiles));
        });
    }
}

criterion_group!(benches, compose);
criterion_main!(benches);

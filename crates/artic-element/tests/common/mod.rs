#![allow(dead_code, reason = "each test binary uses part of it")]

use artic_core::Object;
use artic_core::tree::{NodeId, UiTree};
use artic_element::{Children, ElementImpl, ElementNodes, ElementTypes};
use artic_layout::geometry::Size;
use artic_layout::{LayoutManager, PixelGrid};
use artic_macros::element;
use artic_render::Shape;

/// A parent whose children share its entire box.
#[element]
#[derive(Debug)]
pub struct Board;

impl ElementImpl for Board {}

/// A parent that clips its children to a shape.
#[element]
#[derive(Debug)]
pub struct Clipped {
    shape: Option<Shape>,
}

impl Clipped {
    /// Clips descendants to `shape` in the parent's coordinates.
    pub fn to(shape: impl Into<Shape>) -> Self {
        Self {
            shape: Some(shape.into()),
            ..Self::default()
        }
    }
}

impl ElementImpl for Clipped {
    fn clip(&self, _size: Size) -> Option<Shape> {
        self.shape.clone()
    }
}

/// A visual tree and its layout.
pub struct Fixture {
    pub tree: UiTree,
    pub root: NodeId,
    layout: LayoutManager,
    types: ElementTypes,
}

impl Fixture {
    /// Adds a child to both trees before the next layout run.
    pub fn add(&mut self, parent: NodeId, element: impl Object) -> NodeId {
        let node = self.tree.alloc(Box::new(element));
        Children::add(&mut self.tree, parent, node);
        node
    }

    /// Lays out the current tree without snapping fractional offsets.
    pub fn run(&mut self, size: Size) {
        self.layout.run(
            &mut self.tree,
            &self.types,
            self.root,
            size,
            PixelGrid {
                scale: 1.0,
                snap: false,
            },
            &mut artic_text::Engine::without_fonts(),
        );
    }

    /// Reads nodes with the same type table and layout used for this tree.
    pub fn nodes(&self) -> ElementNodes<'_> {
        ElementNodes {
            types: &self.types,
            layout: &self.layout,
        }
    }
}

/// Lays out a tree with a single root.
pub fn laid_out(root: impl Object, size: Size) -> Fixture {
    let mut tree = UiTree::new();
    let root = tree.alloc(Box::new(root));
    let mut fixture = Fixture {
        tree,
        root,
        layout: LayoutManager::default(),
        types: ElementTypes::from_link_time(),
    };
    fixture.run(size);
    fixture
}

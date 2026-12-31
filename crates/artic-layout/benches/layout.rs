// What a layout pass costs in LayoutManager alone: the floor under every control's own work. The
// nodes are bare: a leaf returns its fixed size, and a stack sums its children's heights.
//
// The budget is 100 ns a node for a full relayout, so ten thousand nodes take about 1 ms of a
// 16.6 ms frame. The same tree of real controls is `cargo bench -p artic-controls --bench layout`;
// the difference between the two is what element code adds.
//
// Compare against main as the core benches do:
//
//   cargo bench -p artic-layout --bench layout -- --save-baseline main
//   cargo bench -p artic-layout --bench layout -- --baseline main
//
// Each bench checks once, before it's timed, that a pass measures the nodes it says it does.
// `attached/layout_pass` times a panel reading one attached value per child during measure
// beside the same panel reading a field on each of its 1,000 children.

use artic_core::Object;
use artic_core::property::{
    Affects, AttachedKey, Inheritance, Property, PropertyKey, PropertyVisitor,
};
use artic_core::tree::{NodeId, TreeKind, UiTree};
use artic_layout::geometry::{Rect, Size};
use artic_layout::text::{Paragraph, ParagraphStyle, StyledText, TextEngine, TextLimits};
use artic_layout::{
    ArrangeCx, LayoutManager, LayoutNodes, LayoutStats, Layoutable, MeasureCx, PixelGrid,
};
use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use std::cell::Cell;

const WINDOW: Size = Size::new(800.0, 600.0);
const GRID: PixelGrid = PixelGrid {
    scale: 1.0,
    snap: false,
};

/// A leaf of a fixed size, or a stack of its children from top to bottom, side by side when
/// `across`.
#[derive(Debug)]
enum Node {
    Leaf(Cell<Size>),
    Stack { across: bool },
}

impl Object for Node {
    fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
}

impl Layoutable for Node {
    fn measure(&self, cx: &mut MeasureCx<'_>, available: Size) -> Size {
        let across = match self {
            Node::Leaf(size) => return size.get(),
            Node::Stack { across } => *across,
        };
        let children: Vec<NodeId> = cx.children().collect();
        children.into_iter().fold(Size::ZERO, |total, child| {
            let desired = cx.measure(child, available);
            if across {
                Size::new(
                    total.width + desired.width,
                    total.height.max(desired.height),
                )
            } else {
                Size::new(
                    total.width.max(desired.width),
                    total.height + desired.height,
                )
            }
        })
    }

    fn arrange(&self, cx: &mut ArrangeCx<'_>, rect: Rect) {
        let Node::Stack { across } = self else { return };
        stack(cx, rect, *across);
    }
}

/// Places the children one after another, top to bottom, or side by side when `across`.
fn stack(cx: &mut ArrangeCx<'_>, rect: Rect, across: bool) {
    let children: Vec<NodeId> = cx.children().collect();
    let mut offset = 0.0;
    for child in children {
        let desired = cx.desired(child);
        if across {
            cx.arrange(child, Rect::new(offset, 0.0, desired.width, rect.height));
            offset += desired.width;
        } else {
            cx.arrange(child, Rect::new(0.0, offset, rect.width, desired.height));
            offset += desired.height;
        }
    }
}

struct Nodes;

impl LayoutNodes for Nodes {
    fn layoutable<'a>(&self, tree: &'a UiTree, node: NodeId) -> Option<&'a dyn Layoutable> {
        tree.get_as::<Node>(node)
            .map(|node| node as &dyn Layoutable)
    }
}

/// No text: these nodes shape none.
struct NoText;

impl TextEngine for NoText {
    fn paragraph(
        &mut self,
        _text: &StyledText,
        _paragraph: &ParagraphStyle,
        _limits: TextLimits,
    ) -> Paragraph {
        Paragraph::default()
    }
}

/// A column of rows, each of ten leaves side by side: `leaves` leaves under `leaves / 10` rows
/// under one root. Returns every node, the root first.
fn build(tree: &mut UiTree, leaves: usize) -> Vec<NodeId> {
    let root = tree.alloc(Box::new(Node::Stack { across: false }));
    let mut all = vec![root];
    for _ in 0..leaves / 10 {
        let row = tree.alloc(Box::new(Node::Stack { across: true }));
        tree.add_child(TreeKind::Visual, root, row);
        all.push(row);
        for _ in 0..10 {
            let leaf = tree.alloc(Box::new(Node::Leaf(Cell::new(Size::new(20.0, 10.0)))));
            tree.add_child(TreeKind::Visual, row, leaf);
            all.push(leaf);
        }
    }
    all
}

fn nodes(leaves: usize) -> u32 {
    (1 + leaves / 10 + leaves) as u32
}

fn run(layout: &mut LayoutManager, tree: &mut UiTree, root: NodeId) -> LayoutStats {
    layout.run(tree, &Nodes, root, WINDOW, GRID, &mut NoText)
}

// The first layout of a tree, by a manager that knows nothing about it.
fn cold(c: &mut Criterion) {
    let mut group = c.benchmark_group("floor/cold");
    for leaves in [1000, 10_000] {
        let mut tree = UiTree::new();
        let root = build(&mut tree, leaves)[0];
        assert_eq!(
            run(&mut LayoutManager::default(), &mut tree, root).measured,
            nodes(leaves)
        );
        group.bench_function(BenchmarkId::from_parameter(leaves), |b| {
            b.iter(|| run(&mut LayoutManager::default(), &mut tree, root));
        });
    }
    group.finish();
}

// A pass over a tree that hasn't changed since the last one.
fn unchanged(c: &mut Criterion) {
    let mut group = c.benchmark_group("floor/unchanged");
    for leaves in [1000, 10_000] {
        let mut tree = UiTree::new();
        let root = build(&mut tree, leaves)[0];
        let mut layout = LayoutManager::default();
        run(&mut layout, &mut tree, root);
        assert_eq!(run(&mut layout, &mut tree, root).measured, 0);
        group.bench_function(BenchmarkId::from_parameter(leaves), |b| {
            b.iter(|| run(&mut layout, &mut tree, root));
        });
    }
    group.finish();
}

// Every node changed, so every node is measured again; marking them is part of the time.
fn relayout(c: &mut Criterion) {
    let mut group = c.benchmark_group("floor/relayout");
    for leaves in [1000, 10_000] {
        let mut tree = UiTree::new();
        let all = build(&mut tree, leaves);
        let root = all[0];
        let mut layout = LayoutManager::default();
        run(&mut layout, &mut tree, root);
        let pass = |layout: &mut LayoutManager, tree: &mut UiTree| {
            for node in &all {
                LayoutManager::invalidate_measure(tree, *node);
            }
            run(layout, tree, root)
        };
        assert_eq!(pass(&mut layout, &mut tree).measured, nodes(leaves));
        group.bench_function(BenchmarkId::from_parameter(leaves), |b| {
            b.iter(|| pass(&mut layout, &mut tree));
        });
    }
    group.finish();
}

// Compare requests to lay out a row and to arrange it without a new measure.
fn parent_requests(c: &mut Criterion) {
    static POSITION: AttachedKey<bool> = AttachedKey::new(
        "Position",
        Affects::PARENT_LAYOUT,
        Inheritance::None,
        || false,
    );
    static OFFSET: AttachedKey<bool> =
        AttachedKey::new("Offset", Affects::PARENT_ARRANGE, Inheritance::None, || {
            false
        });
    parent_request(c, "floor/parent_layout", &POSITION, 1);
    parent_request(c, "floor/parent_arrange", &OFFSET, 0);
}

// An attached value invalidates one row without changing the leaf's size.
fn parent_request(c: &mut Criterion, group: &str, key: &'static AttachedKey<bool>, measured: u32) {
    let mut group = c.benchmark_group(group);
    for leaves in [1000, 10_000] {
        let mut tree = UiTree::new();
        let all = build(&mut tree, leaves);
        let root = all[0];
        let position = tree.attached_property(*all.last().expect("leaf"), key);
        let mut layout = LayoutManager::default();
        run(&mut layout, &mut tree, root);
        let mut pass = || {
            position.set(!position.get());
            run(&mut layout, &mut tree, root)
        };
        let stats = pass();
        assert_eq!(stats.measured, measured);
        assert_eq!(stats.arranged, 1);
        group.bench_function(BenchmarkId::from_parameter(leaves), |b| b.iter(&mut pass));
    }
    group.finish();
}

// One leaf grows or shrinks: it, its row and the root are measured again, and nothing else.
fn one_leaf(c: &mut Criterion) {
    let mut group = c.benchmark_group("floor/one_leaf");
    for leaves in [1000, 10_000] {
        let mut tree = UiTree::new();
        let all = build(&mut tree, leaves);
        let (root, leaf) = (all[0], *all.last().expect("a leaf"));
        let mut layout = LayoutManager::default();
        run(&mut layout, &mut tree, root);
        let pass = |layout: &mut LayoutManager, tree: &mut UiTree| {
            let Some(Node::Leaf(size)) = tree.get_as::<Node>(leaf) else {
                unreachable!("the last node is a leaf")
            };
            size.set(Size::new(size.get().width, 30.0 - size.get().height));
            LayoutManager::invalidate_measure(tree, leaf);
            run(layout, tree, root)
        };
        let stats = pass(&mut layout, &mut tree);
        assert_eq!(stats.measured, 3);
        assert!(
            stats.resized.iter().any(|resized| (
                resized.node,
                resized.previous.height,
                resized.size.height
            ) == (leaf, 10.0, 20.0)),
            "the leaf is listed with the height it had and the one it has"
        );
        group.bench_function(BenchmarkId::from_parameter(leaves), |b| {
            b.iter(|| pass(&mut layout, &mut tree));
        });
    }
    group.finish();
}

// A pass over a laid-out tree beside a detached subtree whose nodes are all queued dirty, as a
// cached page or a node not yet attached is: nothing under the root is measured.
fn detached(c: &mut Criterion) {
    let mut group = c.benchmark_group("floor/detached");
    for leaves in [1000, 10_000] {
        let mut tree = UiTree::new();
        let root = build(&mut tree, 1000)[0];
        let mut layout = LayoutManager::default();
        run(&mut layout, &mut tree, root);
        build(&mut tree, leaves);
        assert_eq!(run(&mut layout, &mut tree, root).measured, 0);
        group.bench_function(BenchmarkId::from_parameter(leaves), |b| {
            b.iter(|| run(&mut layout, &mut tree, root));
        });
    }
    group.finish();
}

const ITEMS: usize = 1000;

static SLOT: AttachedKey<usize> =
    AttachedKey::new("Slot", Affects::LAYOUT, Inheritance::None, || 0);

static VALUE: PropertyKey<usize> = PropertyKey::new("Value", Affects::LAYOUT, Inheritance::None);

/// A fixed-size child with a field for the panel to read.
#[derive(Debug)]
struct Item {
    size: Size,
    value: Property<usize>,
}

impl Object for Item {
    fn visit_properties(&self, visitor: &mut PropertyVisitor<'_>) {
        visitor.visit(&self.value);
    }
}

impl Layoutable for Item {
    fn measure(&self, _: &mut MeasureCx<'_>, _: Size) -> Size {
        self.size
    }

    fn arrange(&self, _: &mut ArrangeCx<'_>, _: Rect) {}
}

/// Where the panel reads each child's value.
#[derive(Debug)]
enum Read {
    Attached,
    Field,
}

/// A vertical stack that sums the values it reads during measure.
#[derive(Debug)]
struct Reader {
    read: Read,
    total: Cell<usize>,
}

impl Object for Reader {
    fn visit_properties(&self, _: &mut PropertyVisitor<'_>) {}
}

impl Layoutable for Reader {
    fn measure(&self, cx: &mut MeasureCx<'_>, available: Size) -> Size {
        let mut total = 0;
        let mut size = Size::ZERO;
        for child in cx.children() {
            total += match self.read {
                Read::Attached => cx.tree().attached(child, &SLOT),
                Read::Field => cx
                    .tree()
                    .get_as::<Item>(child)
                    .expect("an item")
                    .value
                    .get(),
            };
            let desired = cx.measure(child, available);
            size.width = size.width.max(desired.width);
            size.height += desired.height;
        }
        self.total.set(total);
        size
    }

    fn arrange(&self, cx: &mut ArrangeCx<'_>, rect: Rect) {
        stack(cx, rect, false);
    }
}

/// Finds the panel and its items for layout.
struct Readers;

impl LayoutNodes for Readers {
    fn layoutable<'a>(&self, tree: &'a UiTree, node: NodeId) -> Option<&'a dyn Layoutable> {
        tree.get_as::<Reader>(node)
            .map(|reader| reader as &dyn Layoutable)
            .or_else(|| {
                tree.get_as::<Item>(node)
                    .map(|item| item as &dyn Layoutable)
            })
    }
}

/// Each child holds its index in a field and twice its index in the attached property.
fn panel(tree: &mut UiTree, read: Read) -> NodeId {
    let root = tree.alloc(Box::new(Reader {
        read,
        total: Cell::new(0),
    }));
    for i in 0..ITEMS {
        let child = tree.alloc(Box::new(Item {
            size: Size::new(20.0, 10.0),
            value: Property::new(&VALUE, i),
        }));
        tree.attached_property(child, &SLOT).set(2 * i);
        tree.add_child(TreeKind::Visual, root, child);
    }
    root
}

// Measure the panel again while every child answers from its cache.
fn layout_pass(c: &mut Criterion) {
    let mut group = c.benchmark_group("attached/layout_pass");
    for (name, read, expected) in [
        (
            "attached",
            Read::Attached,
            (0..ITEMS).map(|i| 2 * i).sum::<usize>(),
        ),
        ("field", Read::Field, (0..ITEMS).sum::<usize>()),
    ] {
        let mut tree = UiTree::new();
        let root = panel(&mut tree, read);
        let mut layout = LayoutManager::default();
        layout.run(&mut tree, &Readers, root, WINDOW, GRID, &mut NoText);
        let mut pass = |tree: &mut UiTree| {
            LayoutManager::invalidate_measure(tree, root);
            layout.run(tree, &Readers, root, WINDOW, GRID, &mut NoText)
        };
        assert_eq!(pass(&mut tree).measured, 1);
        let reader = tree.get_as::<Reader>(root).expect("the panel");
        assert_eq!(reader.total.get(), expected, "{name} total");
        group.bench_function(name, |b| b.iter(|| pass(&mut tree)));
    }
    group.finish();
}

criterion_group!(
    benches,
    cold,
    unchanged,
    relayout,
    one_leaf,
    parent_requests,
    detached,
    layout_pass
);
criterion_main!(benches);

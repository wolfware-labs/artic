// The lifecycle pass raises each element's attach, detach, load, unload and size events from the
// links the tree logged and from what layout reports, once for each net change.

mod common;

use artic_core::tree::{NodeId, TreeKind, UiTree};
use artic_element::events::{
    ATTACHED_TO_VISUAL_TREE, DETACHED_FROM_VISUAL_TREE, LOADED, SIZE_CHANGED, UNLOADED,
};
use artic_element::{Children, Handled, Visibility};
use artic_layout::HorizontalAlignment;
use artic_layout::geometry::Size;
use common::{Board, Fixture, Log, laid_out, note};
use pretty_assertions::assert_eq;
use std::rc::Rc;

const SIZE: Size = Size::new(80.0, 20.0);

/// Subscribes a handler for each of the four events that carry no data on `node`, each writing
/// "<event> <name>" to `log`.
fn watch(log: &Log, tree: &mut UiTree, node: NodeId, name: &str) {
    for event in [
        &ATTACHED_TO_VISUAL_TREE,
        &DETACHED_FROM_VISUAL_TREE,
        &LOADED,
        &UNLOADED,
    ] {
        note(log, tree, event, node, format!("{} {name}", event.name()));
    }
}

/// A board added under `parent` and watched as `name`.
fn board(ui: &mut Fixture, log: &Log, parent: NodeId, name: &str) -> NodeId {
    let node = ui.add(parent, Board::default());
    watch(log, &mut ui.tree, node, name);
    node
}

/// The lines `log` holds, which it then forgets.
fn lines(log: &Log) -> Vec<String> {
    log.take()
}

// Elements that join the tree in one pass are attached outermost first, parents before their
// children and earlier siblings before later ones.
#[test]
fn attached_to_visual_tree_outermost_first() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let root = ui.root;
    let a = board(&mut ui, &log, root, "a");
    let b = board(&mut ui, &log, a, "b");
    board(&mut ui, &log, b, "c");
    board(&mut ui, &log, a, "d");

    assert!(ui.structural());

    assert_eq!(
        lines(&log),
        [
            "AttachedToVisualTree a",
            "AttachedToVisualTree b",
            "AttachedToVisualTree c",
            "AttachedToVisualTree d",
        ]
    );
    assert!(!ui.structural());
}

// A subtree built bottom-up before its root is linked logs its descendants first, and still
// attaches outermost first.
#[test]
fn a_subtree_built_off_tree_attaches_outermost_first() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let [a, b, c] = std::array::from_fn(|_| ui.tree.alloc(Box::new(Board::default())));
    for (node, name) in [(a, "a"), (b, "b"), (c, "c")] {
        watch(&log, &mut ui.tree, node, name);
    }
    Children::add(&mut ui.tree, b, c);
    Children::add(&mut ui.tree, a, b);
    Children::add(&mut ui.tree, ui.root, a);

    ui.structural();

    assert_eq!(
        lines(&log),
        [
            "AttachedToVisualTree a",
            "AttachedToVisualTree b",
            "AttachedToVisualTree c",
        ]
    );
}

// A cut subtree is detached from its deepest nodes up, and each loaded node is unloaded after
// every detach.
#[test]
fn detached_deepest_first_then_unloaded() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let a = ui.add(ui.root, Board::default());
    let b = ui.add(a, Board::default());
    let c = ui.add(b, Board::default());
    ui.run(SIZE);
    for (node, name) in [(a, "a"), (b, "b"), (c, "c")] {
        watch(&log, &mut ui.tree, node, name);
    }

    Children::remove(&mut ui.tree, ui.root, a);
    ui.structural();

    assert_eq!(
        lines(&log),
        [
            "DetachedFromVisualTree c",
            "DetachedFromVisualTree b",
            "DetachedFromVisualTree a",
            "Unloaded c",
            "Unloaded b",
            "Unloaded a",
        ]
    );
}

// An inner node relinked inside a subtree before the subtree is cut leaves with it, in one list
// from the whole subtree's deepest nodes up.
#[test]
fn a_relinked_inner_node_detaches_with_its_subtree() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let a = ui.add(ui.root, Board::default());
    let b = ui.add(a, Board::default());
    let c = ui.add(b, Board::default());
    let d = ui.add(a, Board::default());
    ui.run(SIZE);
    for (node, name) in [(a, "a"), (b, "b"), (c, "c"), (d, "d")] {
        watch(&log, &mut ui.tree, node, name);
    }

    Children::add(&mut ui.tree, d, b);
    Children::remove(&mut ui.tree, ui.root, a);
    ui.structural();

    assert_eq!(
        lines(&log),
        [
            "DetachedFromVisualTree c",
            "DetachedFromVisualTree b",
            "DetachedFromVisualTree d",
            "DetachedFromVisualTree a",
            "Unloaded c",
            "Unloaded b",
            "Unloaded d",
            "Unloaded a",
        ]
    );
}

// Two subtrees cut in one pass are all detached before any node is unloaded.
#[test]
fn every_detach_precedes_every_unload() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let x = ui.add(ui.root, Board::default());
    let x_child = ui.add(x, Board::default());
    let y = ui.add(ui.root, Board::default());
    let y_child = ui.add(y, Board::default());
    ui.run(SIZE);
    for (node, name) in [(x, "x"), (x_child, "xc"), (y, "y"), (y_child, "yc")] {
        watch(&log, &mut ui.tree, node, name);
    }

    Children::remove(&mut ui.tree, ui.root, x);
    Children::remove(&mut ui.tree, ui.root, y);
    ui.structural();

    assert_eq!(
        lines(&log),
        [
            "DetachedFromVisualTree yc",
            "DetachedFromVisualTree y",
            "DetachedFromVisualTree xc",
            "DetachedFromVisualTree x",
            "Unloaded yc",
            "Unloaded y",
            "Unloaded xc",
            "Unloaded x",
        ]
    );
}

// A loaded element that leaves the tree is detached and then unloaded.
#[test]
fn unloaded_on_detach() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let a = ui.add(ui.root, Board::default());
    ui.run(SIZE);
    watch(&log, &mut ui.tree, a, "a");

    Children::remove(&mut ui.tree, ui.root, a);
    ui.structural();

    assert_eq!(lines(&log), ["DetachedFromVisualTree a", "Unloaded a"]);
}

// An element that leaves before layout gave it a place was never loaded, so it is detached and
// not unloaded, and it loads once when it returns and is laid out.
#[test]
fn a_node_detached_before_it_loaded_is_not_unloaded() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let root = ui.root;
    let a = board(&mut ui, &log, root, "a");
    ui.structural();

    Children::remove(&mut ui.tree, ui.root, a);
    ui.structural();
    assert_eq!(
        lines(&log),
        ["AttachedToVisualTree a", "DetachedFromVisualTree a"]
    );

    Children::add(&mut ui.tree, ui.root, a);
    ui.run(SIZE);
    assert_eq!(lines(&log), ["AttachedToVisualTree a", "Loaded a"]);
}

// An element is loaded once, after the first layout that gives it a place, and not by a layout
// that follows.
#[test]
fn loaded_raised_once_after_first_layout() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let root = ui.root;
    board(&mut ui, &log, root, "a");

    ui.structural();
    assert_eq!(lines(&log), ["AttachedToVisualTree a"]);

    ui.run(SIZE);
    assert_eq!(lines(&log), ["Loaded a"]);

    ui.run(SIZE);
    ui.run(Size::new(60.0, 20.0));
    assert_eq!(lines(&log), Vec::<String>::new());
}

// A collapsed root lays out nothing, so its elements load once it is shown.
#[test]
fn loaded_waits_for_a_collapsed_root() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let root = ui.root;
    ui.tree
        .get_as::<Board>(root)
        .expect("the root is a board")
        .appearance
        .visibility
        .set(Visibility::Collapsed);
    board(&mut ui, &log, root, "a");

    ui.run(SIZE);
    assert_eq!(lines(&log), ["AttachedToVisualTree a"]);

    ui.tree
        .get_as::<Board>(root)
        .expect("the root is a board")
        .appearance
        .visibility
        .set(Visibility::Visible);
    ui.run(SIZE);
    assert_eq!(lines(&log), ["Loaded a"]);
}

// A layout of a tree the lifecycle's root doesn't hold raises no size change: its elements aren't
// attached, so they are never loaded.
#[test]
fn an_element_outside_the_root_gets_no_size_change() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let outside = ui.tree.alloc(Box::new(Board::default()));
    let child = ui.tree.alloc(Box::new(Board::default()));
    Children::add(&mut ui.tree, outside, child);
    let board = ui.tree.get_as::<Board>(child).expect("a board");
    board.layout.width.set(Some(40.0));
    board
        .layout
        .horizontal_alignment
        .set(HorizontalAlignment::Left);
    let sizes = Rc::clone(&log);
    SIZE_CHANGED.subscribe(&mut ui.tree, child, move |_, _| {
        sizes.borrow_mut().push("size changed".to_owned());
        Handled::No
    });
    ui.run_under(outside, SIZE);

    ui.tree
        .get_as::<Board>(child)
        .expect("a board")
        .layout
        .width
        .set(Some(60.0));
    let stats = ui.run_under(outside, SIZE);

    assert_eq!(stats.resized.len(), 1);
    assert_eq!(lines(&log), Vec::<String>::new());
}

// Pending elements are loaded outermost first, even when a freed node's slot puts the child ahead
// of its parent in a map.
#[test]
fn loaded_outermost_first_after_slot_reuse() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let root = ui.root;
    let gone = ui.add(root, Board::default());
    ui.structural();
    ui.tree.free(gone);
    let [child, parent] = std::array::from_fn(|_| ui.tree.alloc(Box::new(Board::default())));
    watch(&log, &mut ui.tree, child, "child");
    watch(&log, &mut ui.tree, parent, "parent");
    Children::add(&mut ui.tree, root, parent);
    Children::add(&mut ui.tree, parent, child);

    ui.run(SIZE);

    assert_eq!(
        lines(&log),
        [
            "AttachedToVisualTree parent",
            "AttachedToVisualTree child",
            "Loaded parent",
            "Loaded child",
        ]
    );
}

// A pending child moved under a parent that joined later is still loaded after it.
#[test]
fn a_pending_child_moved_under_a_later_parent_loads_after_it() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let root = ui.root;
    let child = board(&mut ui, &log, root, "child");
    ui.structural();
    let parent = board(&mut ui, &log, root, "parent");
    Children::add(&mut ui.tree, parent, child);
    lines(&log);

    ui.run(SIZE);

    assert_eq!(
        lines(&log),
        [
            "AttachedToVisualTree parent",
            "Loaded parent",
            "Loaded child"
        ]
    );
}

// The same inside one surface: the child joined before the parent it moves under.
#[test]
fn a_pending_child_moved_under_a_later_parent_in_its_surface_loads_after_it() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let root = ui.root;
    let surface = board(&mut ui, &log, root, "surface");
    let child = board(&mut ui, &log, surface, "child");
    ui.structural();
    let parent = board(&mut ui, &log, surface, "parent");
    Children::add(&mut ui.tree, parent, child);
    lines(&log);

    ui.run(SIZE);

    assert_eq!(
        lines(&log),
        [
            "AttachedToVisualTree parent",
            "Loaded surface",
            "Loaded parent",
            "Loaded child"
        ]
    );
}

// A child that an attach handler links under a laid out root loads at the next layout.
#[test]
fn a_child_an_attach_handler_links_loads_at_the_next_layout() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let a = ui.tree.alloc(Box::new(Board::default()));
    let outer = std::rc::Rc::clone(&log);
    ATTACHED_TO_VISUAL_TREE.subscribe(&mut ui.tree, a, move |cx, _| {
        let tree = cx.tree_mut();
        let child = tree.alloc(Box::new(Board::default()));
        Children::add(tree, a, child);
        note(&outer, tree, &LOADED, child, "Loaded child");
        Handled::No
    });
    let root = ui.root;
    Children::add(&mut ui.tree, root, a);

    ui.run(SIZE);
    ui.run(SIZE);

    assert_eq!(lines(&log), ["Loaded child"]);
}

// An element that leaves and comes back before it loads is pending once, so it loads once.
#[test]
fn an_element_that_leaves_and_returns_before_loading_loads_once() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let root = ui.root;
    let a = board(&mut ui, &log, root, "a");
    ui.structural();
    Children::remove(&mut ui.tree, root, a);
    ui.structural();
    Children::add(&mut ui.tree, root, a);
    ui.structural();
    lines(&log);

    ui.run(SIZE);

    assert_eq!(lines(&log), ["Loaded a"]);
}

// A subtree that moves to another surface before it loads is loaded by the surface it ends under,
// every node of it.
#[test]
fn a_pending_subtree_moved_to_another_surface_loads_with_it() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let root = ui.root;
    let first = ui.add(root, Board::default());
    let second = ui.add(root, Board::default());
    let moved = board(&mut ui, &log, second, "moved");
    board(&mut ui, &log, moved, "inner");
    ui.structural();
    ui.run_under(first, SIZE);
    lines(&log);

    Children::add(&mut ui.tree, first, moved);
    ui.run_under(second, SIZE);
    assert_eq!(lines(&log), Vec::<String>::new());
    ui.run_under(first, SIZE);

    assert_eq!(lines(&log), ["Loaded moved", "Loaded inner"]);
}

// A pending element that moves under a root laid out earlier loads in that root's next layout,
// though nothing joined the pending list.
#[test]
fn a_pending_node_moved_under_a_root_is_loaded_there() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let first = ui.add(ui.root, Board::default());
    let second = ui.add(ui.root, Board::default());
    let moved = board(&mut ui, &log, second, "moved");
    ui.run_under(first, SIZE);
    ui.run_under(first, SIZE);
    assert_eq!(lines(&log), ["AttachedToVisualTree moved"]);

    Children::add(&mut ui.tree, first, moved);
    ui.run_under(first, SIZE);

    assert_eq!(lines(&log), ["Loaded moved"]);
}

// A loaded element whose arranged size changes hears both sizes, and its first size raises none.
#[test]
fn size_changed_after_arrange_change() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let a = ui.add(ui.root, Board::default());
    let board = ui.tree.get_as::<Board>(a).expect("a board");
    board.layout.width.set(Some(40.0));
    board
        .layout
        .horizontal_alignment
        .set(HorizontalAlignment::Left);
    note(&log, &mut ui.tree, &LOADED, a, "loaded".to_owned());
    let sizes = Rc::clone(&log);
    SIZE_CHANGED.subscribe(&mut ui.tree, a, move |_, args| {
        sizes.borrow_mut().push(format!(
            "{}x{} -> {}x{}",
            args.previous.width, args.previous.height, args.size.width, args.size.height
        ));
        Handled::No
    });

    ui.run(SIZE);
    assert_eq!(lines(&log), ["loaded"]);

    ui.tree
        .get_as::<Board>(a)
        .expect("a board")
        .layout
        .width
        .set(Some(60.0));
    ui.run(SIZE);
    assert_eq!(lines(&log), ["40x20 -> 60x20"]);

    ui.run(SIZE);
    assert_eq!(lines(&log), Vec::<String>::new());
}

// A node moved inside the tree, detached and attached again before a pass, or attached and cut
// before a pass, has no net change and raises nothing.
#[test]
fn a_move_inside_the_tree_raises_nothing() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let a = ui.add(ui.root, Board::default());
    let b = ui.add(ui.root, Board::default());
    let moved = ui.add(a, Board::default());
    ui.run(SIZE);
    watch(&log, &mut ui.tree, moved, "moved");

    Children::add(&mut ui.tree, b, moved);
    ui.run(SIZE);
    assert_eq!(lines(&log), Vec::<String>::new());

    Children::remove(&mut ui.tree, b, moved);
    Children::add(&mut ui.tree, a, moved);
    ui.run(SIZE);
    assert_eq!(lines(&log), Vec::<String>::new());

    let brief = board(&mut ui, &log, a, "brief");
    Children::remove(&mut ui.tree, a, brief);
    ui.run(SIZE);
    assert_eq!(lines(&log), Vec::<String>::new());
}

// A freed element receives nothing, whether it was freed in the tree or after it was cut, and its
// descendants receive nothing either.
#[test]
fn a_freed_node_receives_nothing() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let a = ui.add(ui.root, Board::default());
    let b = ui.add(a, Board::default());
    let c = ui.add(ui.root, Board::default());
    ui.run(SIZE);
    for (node, name) in [(a, "a"), (b, "b"), (c, "c")] {
        watch(&log, &mut ui.tree, node, name);
    }

    ui.tree.free(a);
    Children::remove(&mut ui.tree, ui.root, c);
    ui.tree.free(c);
    ui.structural();

    assert_eq!(lines(&log), Vec::<String>::new());
}

// What a handler links is logged and raised by the next pass, not by the one that is running.
#[test]
fn a_handler_link_waits_for_the_next_pass() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let a = ui.add(ui.root, Board::default());
    let handler_log = Rc::clone(&log);
    ATTACHED_TO_VISUAL_TREE.subscribe(&mut ui.tree, a, move |cx, _| {
        handler_log.borrow_mut().push("attached a".to_owned());
        let tree = cx.tree_mut();
        let child = tree.alloc(Box::new(Board::default()));
        Children::add(tree, a, child);
        watch(&handler_log, tree, child, "child");
        Handled::No
    });

    assert!(ui.structural());
    assert_eq!(lines(&log), ["attached a"]);

    assert!(ui.structural());
    assert_eq!(lines(&log), ["AttachedToVisualTree child"]);

    assert!(!ui.structural());
}

// A logical link alone joins nothing: only the visual tree decides what is attached.
#[test]
fn a_logical_only_link_attaches_nothing() {
    let log = Log::default();
    let mut ui = laid_out(Board::default(), SIZE);
    let a = ui.tree.alloc(Box::new(Board::default()));
    watch(&log, &mut ui.tree, a, "a");

    ui.tree.add_child(TreeKind::Logical, ui.root, a);
    assert!(!ui.structural());

    ui.tree.add_child(TreeKind::Visual, ui.root, a);
    assert!(ui.structural());
    assert_eq!(lines(&log), ["AttachedToVisualTree a"]);
}

mod common;

use artic_core::tree::NodeId;
use artic_element::{HitCache, HitTarget, Visibility};
use artic_layout::geometry::{CornerRadius, Point, Rect, RoundedRect, Size, Thickness, Transform};
use artic_render::Shape;
use common::{Board, Clipped, Counted, Fixture, laid_out};
use pretty_assertions::assert_eq;

const SIZE: Size = Size::new(80.0, 20.0);

/// The node hit by a point in the root's parent.
fn hit(ui: &Fixture, x: f32, y: f32) -> Option<NodeId> {
    ui.nodes()
        .hit_test(&ui.tree, ui.root, Point::new(x, y))
        .map(|target| target.node)
}

/// A parent and a child filling the same rectangle.
fn pair(parent: impl artic_core::Object, child: impl artic_core::Object) -> (Fixture, NodeId) {
    let mut ui = laid_out(parent, SIZE);
    let child = ui.add(ui.root, child);
    ui.run(SIZE);
    (ui, child)
}

// Siblings at equal z-index are hit in reverse tree order.
#[test]
fn hit_test_topmost_sibling() {
    let mut ui = laid_out(Board::default(), SIZE);
    ui.add(ui.root, Board::default());
    let front = ui.add(ui.root, Board::default());
    ui.run(SIZE);

    assert_eq!(hit(&ui, 1.0, 1.0), Some(front));
}

// A higher z-index takes precedence over a later sibling.
#[test]
fn hit_test_zindex_overrides_order() {
    let mut ui = laid_out(Board::default(), SIZE);
    let raised = Board::default();
    raised.appearance.z_index.set(1);
    let front = ui.add(ui.root, raised);
    ui.add(ui.root, Board::default());
    ui.run(SIZE);

    assert_eq!(hit(&ui, 1.0, 1.0), Some(front));
}

// A clip is tested in its owner's coordinates and cuts out descendants only.
#[test]
fn hit_test_respects_clip() {
    let parent = Clipped::to(Rect::new(0.0, 0.0, 10.0, 10.0));
    parent
        .appearance
        .render_transform
        .set(Some(Transform::translate(20.0, 0.0)));
    let (ui, child) = pair(parent, Board::default());

    assert_eq!(hit(&ui, 21.0, 1.0), Some(child));
    assert_eq!(hit(&ui, 30.0, 1.0), Some(ui.root));
}

// The same corner is cut out by a rounded rectangle and by its path.
#[test]
fn hit_test_rounded_clip_corner_miss() {
    let rounded = RoundedRect::new(Rect::from_size(SIZE), CornerRadius::uniform(10.0));

    for shape in [Shape::RoundedRect(rounded), Shape::Path(rounded.path())] {
        let (ui, child) = pair(Clipped::to(shape), Board::default());

        assert_eq!(hit(&ui, 1.0, 1.0), Some(ui.root));
        assert_eq!(hit(&ui, 10.0, 10.0), Some(child));
    }
}

// Scale and rotation about (40, 10) carry (70, 10) to (40, 70).
#[test]
fn hit_test_render_transform_scale_rotate() {
    let rotated = Board::default();
    let transform = Transform::scale(2.0, 2.0).then(Transform::rotate(std::f32::consts::FRAC_PI_2));
    rotated.appearance.render_transform.set(Some(transform));
    let (ui, child) = pair(Board::default(), rotated);

    let target = ui
        .nodes()
        .hit_test(&ui.tree, ui.root, Point::new(40.0, 70.0))
        .unwrap();

    assert_eq!(target.node, child);
    assert!((target.point.x - 70.0).abs() < 0.0001);
    assert!((target.point.y - 10.0).abs() < 0.0001);
    assert_eq!(hit(&ui, 70.0, 10.0), Some(ui.root));
}

// An invisible or click-through parent also hides its child from the walk.
#[test]
fn hit_test_skips_invisible_and_not_hit_test_visible() {
    for visibility in [
        Visibility::Hidden,
        Visibility::Collapsed,
        Visibility::Visible,
    ] {
        let mut ui = laid_out(Board::default(), SIZE);
        let behind = ui.add(ui.root, Board::default());
        let front = Board::default();
        front.appearance.visibility.set(visibility);
        front
            .interaction
            .is_hit_test_visible
            .set(visibility != Visibility::Visible);
        let parent = ui.add(ui.root, front);
        ui.add(parent, Board::default());
        ui.run(SIZE);

        assert_eq!(hit(&ui, 1.0, 1.0), Some(behind));
    }
}

// Each level removes its own render transform and layout offset.
#[test]
fn hit_test_local_point() {
    let mut ui = laid_out(Board::default(), SIZE);
    let parent = Board::default();
    parent
        .appearance
        .render_transform
        .set(Some(Transform::translate(10.0, 5.0)));
    let parent = ui.add(ui.root, parent);
    let child = Board::default();
    child.layout.margin.set(Thickness::uniform(4.0));
    let node = ui.add(parent, child);
    ui.run(SIZE);

    let target = ui
        .nodes()
        .hit_test(&ui.tree, ui.root, Point::new(17.0, 11.0));

    assert_eq!(
        target,
        Some(HitTarget {
            node,
            point: Point::new(3.0, 2.0)
        })
    );
}

// The parent gets the uncovered margin after its child misses.
#[test]
fn hit_test_falls_back_to_the_parent() {
    let inset = Board::default();
    inset.layout.margin.set(Thickness::uniform(4.0));
    let (ui, child) = pair(Board::default(), inset);

    assert_eq!(hit(&ui, 4.0, 4.0), Some(child));
    assert_eq!(hit(&ui, 3.0, 4.0), Some(ui.root));
}

// An unclipped child can draw and take hits past the parent's edge.
#[test]
fn hit_test_reaches_a_child_outside_its_parent() {
    let shifted = Board::default();
    shifted
        .appearance
        .render_transform
        .set(Some(Transform::translate(5.0, 0.0)));
    let (ui, child) = pair(Board::default(), shifted);

    assert_eq!(hit(&ui, 81.0, 1.0), Some(child));
}

// A singular root transform removes its entire subtree from consideration.
#[test]
fn hit_test_misses_under_a_singular_transform() {
    let root = Board::default();
    root.appearance
        .render_transform
        .set(Some(Transform::scale(0.0, 1.0)));
    let (ui, _) = pair(root, Board::default());

    assert_eq!(hit(&ui, 40.0, 10.0), None);
}

// A new child has no rectangle until layout runs again.
#[test]
fn hit_test_skips_a_node_layout_never_arranged() {
    let mut ui = laid_out(Board::default(), SIZE);
    ui.add(ui.root, Board::default());

    assert_eq!(hit(&ui, 1.0, 1.0), Some(ui.root));
}

// Disabled and fully transparent elements still participate.
#[test]
fn hit_test_finds_a_disabled_element() {
    let disabled = Board::default();
    disabled.interaction.is_enabled.set(false);
    disabled.appearance.opacity.set(0.0);
    let (ui, child) = pair(Board::default(), disabled);

    assert_eq!(hit(&ui, 1.0, 1.0), Some(child));
}

// A subtree query uses its parent's coordinates and cannot fall back to an ancestor.
#[test]
fn hit_test_starts_at_any_root() {
    let inset = Board::default();
    inset.layout.margin.set(Thickness::uniform(4.0));
    let (ui, node) = pair(Board::default(), inset);

    let target = ui.nodes().hit_test(&ui.tree, node, Point::new(4.0, 4.0));

    assert_eq!(
        target,
        Some(HitTarget {
            node,
            point: Point::ZERO
        })
    );
    assert_eq!(ui.nodes().hit_test(&ui.tree, node, Point::ZERO), None);
}

// A nonfinite coordinate cannot identify a point on an element.
#[test]
fn hit_test_nan_point_hits_nothing() {
    let ui = laid_out(Board::default(), SIZE);

    assert_eq!(hit(&ui, f32::NAN, 1.0), None);
    assert_eq!(hit(&ui, 1.0, f32::NAN), None);
}

// Neither a nonfinite query nor an overflowing inverse mapping can reach a leaf.
#[test]
fn hit_test_rejects_nonfinite_points_before_the_leaf() {
    let (ui, child) = pair(Board::default(), Counted::everywhere());
    let leaf = ui.tree.get_as::<Counted>(child).unwrap();

    for (x, y) in [(f32::NAN, 1.0), (1.0, f32::NAN), (f32::INFINITY, 1.0)] {
        assert_eq!(hit(&ui, x, y), None);
        assert_eq!(leaf.calls.get(), 0);
    }

    let root = Board::default();
    root.appearance
        .render_transform
        .set(Some(Transform::scale(1e-20, 1e-20)));
    let (ui, child) = pair(root, Counted::everywhere());
    let leaf = ui.tree.get_as::<Counted>(child).unwrap();

    assert_eq!(hit(&ui, 1e30, 1.0), None);
    assert_eq!(leaf.calls.get(), 0);
}

// A clip that cannot be drawn excludes the child even inside its bounds.
#[test]
fn hit_test_misses_an_undrawable_clip() {
    let parent = Clipped::to(Rect::new(0.0, 0.0, f32::INFINITY, 20.0));
    let (ui, _) = pair(parent, Board::default());

    assert_eq!(hit(&ui, 1.0, 1.0), Some(ui.root));
}

// A stale root cannot hit even before layout clears its cached rectangle.
#[test]
fn hit_test_skips_a_freed_root() {
    let mut ui = laid_out(Board::default(), SIZE);
    ui.tree.free(ui.root);

    assert_eq!(hit(&ui, 1.0, 1.0), None);
}

/// The cached result at the top left of the root.
fn cached(cache: &mut HitCache, ui: &Fixture) -> Option<NodeId> {
    cache
        .hit_test(&ui.nodes(), &ui.tree, ui.root, Point::ZERO)
        .map(|target| target.node)
}

// Moving the child by a margin exposes the root at its old position.
#[test]
fn hit_test_cache_invalidated_on_arrange() {
    let (mut ui, child) = pair(Board::default(), Board::default());
    let mut cache = HitCache::default();
    assert_eq!(cached(&mut cache, &ui), Some(child));

    let board = ui.tree.get_as::<Board>(child).unwrap();
    board.layout.margin.set(Thickness::uniform(4.0));
    ui.run(SIZE);

    assert_eq!(cached(&mut cache, &ui), Some(ui.root));
}

// A repeated query reuses both hits and misses without calling the element again.
#[test]
fn hit_test_cache_answers_a_repeat_without_walking() {
    let ui = laid_out(Counted::default(), SIZE);
    let leaf = ui.tree.get_as::<Counted>(ui.root).unwrap();
    let mut cache = HitCache::default();

    for (point, expected, calls) in [
        (Point::ZERO, Some(ui.root), 1),
        (Point::new(SIZE.width, 0.0), None, 2),
    ] {
        let first = cache.hit_test(&ui.nodes(), &ui.tree, ui.root, point);
        let second = cache.hit_test(&ui.nodes(), &ui.tree, ui.root, point);

        assert_eq!(first.map(|target| target.node), expected);
        assert_eq!(second, first);
        assert_eq!(leaf.calls.get(), calls);
    }
}

// Changing paint order invalidates the answer immediately, even twice before the next frame.
#[test]
fn hit_test_cache_drops_on_a_render_change() {
    let mut ui = laid_out(Board::default(), SIZE);
    let first = ui.add(ui.root, Board::default());
    let last = ui.add(ui.root, Board::default());
    ui.run(SIZE);
    let mut cache = HitCache::default();
    assert_eq!(cached(&mut cache, &ui), Some(last));

    let board = ui.tree.get_as::<Board>(first).unwrap();
    board.appearance.z_index.set(1);
    assert_eq!(cached(&mut cache, &ui), Some(first));

    board.appearance.z_index.set(-1);
    assert_eq!(cached(&mut cache, &ui), Some(last));
}

// Render-only writes must invalidate a cached hit before the next layout.
#[test]
fn hit_test_cache_drops_on_render_only_writes() {
    let writes: [fn(&Board); 3] = [
        |board| board.interaction.is_hit_test_visible.set(false),
        |board| board.appearance.visibility.set(Visibility::Hidden),
        |board| {
            board
                .appearance
                .render_transform
                .set(Some(Transform::translate(100.0, 0.0)));
        },
    ];

    for write in writes {
        let (ui, child) = pair(Board::default(), Board::default());
        let mut cache = HitCache::default();
        assert_eq!(cached(&mut cache, &ui), Some(child));

        write(ui.tree.get_as::<Board>(child).unwrap());

        assert_eq!(cached(&mut cache, &ui), Some(ui.root));
    }
}

// A resize alone turns an old miss into a hit.
#[test]
fn hit_test_cache_drops_when_layout_moves_without_a_mark() {
    let mut ui = laid_out(Board::default(), Size::ZERO);
    let mut cache = HitCache::default();
    let generation = ui.tree.dirty_generation();
    assert_eq!(cached(&mut cache, &ui), None);

    ui.run(SIZE);

    assert_eq!(ui.tree.dirty_generation(), generation);
    assert_eq!(cached(&mut cache, &ui), Some(ui.root));
}

// Freeing a child exposes its parent, and freeing the root clears the hit without a mark.
#[test]
fn hit_test_cache_drops_on_a_structure_change() {
    let (mut ui, child) = pair(Board::default(), Board::default());
    let mut cache = HitCache::default();
    assert_eq!(cached(&mut cache, &ui), Some(child));

    ui.tree.free(child);
    assert_eq!(cached(&mut cache, &ui), Some(ui.root));

    let generation = ui.tree.dirty_generation();
    ui.tree.free(ui.root);
    assert_eq!(ui.tree.dirty_generation(), generation);
    assert_eq!(cached(&mut cache, &ui), None);
}

// Changing just the root or just the point requires a new walk.
#[test]
fn hit_test_cache_keys_on_root_and_point() {
    let inset = Board::default();
    inset.layout.margin.set(Thickness::uniform(4.0));
    let (ui, child) = pair(Board::default(), inset);
    let mut cache = HitCache::default();
    assert_eq!(cached(&mut cache, &ui), Some(ui.root));

    assert_eq!(
        cache.hit_test(&ui.nodes(), &ui.tree, child, Point::ZERO),
        None
    );
    let hit = cache.hit_test(&ui.nodes(), &ui.tree, child, Point::new(5.0, 6.0));

    assert_eq!(
        hit,
        Some(HitTarget {
            node: child,
            point: Point::new(1.0, 2.0)
        })
    );
}

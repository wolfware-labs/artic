// The pipeline for one surface, without a host: layout, the accessibility pass, composition and
// presenting.

mod common;

use artic_core::testing::scripted;
use artic_core::tree::{NodeId, TreeKind, UiTree};
use artic_element::{ElementTypes, SizeToContent};
use artic_layout::geometry::{Size, Transform};
use artic_platform::{Axes, Clock, Frame, FrameServices, FrameStats, Pipeline, StageTimes};
use artic_render::{
    Layer, RenderError, Renderer, Scene, SceneItem, SurfaceId, SurfaceView, TargetKind,
};
use common::{
    Context, Counter, Label, Recorder, column, engine, id, ids, info, label, leaf, pixels, sent,
    target,
};
use pretty_assertions::assert_eq;
use static_assertions::assert_impl_all;
use std::time::Duration;

assert_impl_all!(Frame: Send);

const SURFACE: SurfaceId = SurfaceId::new(1);

/// One frame of `SURFACE`, 64 by 64 at scale 1, lending `reader` as the accessibility connection.
fn read_frame(pipeline: &mut Pipeline, tree: &mut UiTree, root: NodeId, reader: &mut Context) {
    let types = ElementTypes::from_link_time();
    let mut text = engine();
    let clock = Clock::frozen();
    let mut services = FrameServices::new(&types, &mut text, &clock);
    services.accessibility = Some(reader);
    pipeline.prepare(
        tree,
        root,
        SURFACE,
        &info(64, 64, 1.0),
        &mut services,
        Axes::NONE,
    );
}

/// A host context on which a screen reader reads `surface`.
fn reading(surface: SurfaceId) -> Context {
    Context {
        reading: vec![surface],
        ..Context::default()
    }
}

// A node's own transform applies first, in its own coordinates, and its layout offset after it.
#[test]
fn layout_offset_applies_after_render_transform() {
    let mut tree = UiTree::new();
    let top = leaf(&mut tree, 20.0);
    let turned = leaf(&mut tree, 10.0);
    let (root, _) = column(&mut tree, &[top.id, turned.id]);
    turned.turn.set(true);

    let frame = Pipeline::new().prepare(
        &mut tree,
        root,
        SURFACE,
        &info(64, 64, 1.0),
        &mut FrameServices::new(
            &ElementTypes::from_link_time(),
            &mut engine(),
            &Clock::frozen(),
        ),
        Axes::NONE,
    );

    let expected = Transform::scale(2.0, 2.0).then(Transform::translate(0.0, 20.0));
    assert!(
        frame
            .scene()
            .items()
            .contains(&SceneItem::Push(Layer::Transform(expected)))
    );
}

// An element draws with the size layout arranged it at, in logical units.
#[test]
fn render_cx_has_the_arranged_size() {
    let mut tree = UiTree::new();
    let child = leaf(&mut tree, 20.0);
    let (root, _) = column(&mut tree, &[child.id]);

    Pipeline::new().prepare(
        &mut tree,
        root,
        SURFACE,
        &info(128, 128, 2.0),
        &mut FrameServices::new(
            &ElementTypes::from_link_time(),
            &mut engine(),
            &Clock::frozen(),
        ),
        Axes::NONE,
    );

    let seen = tree.get_as::<common::Leaf>(child.id).unwrap().seen.get();
    assert_eq!(seen, Some(Size::new(64.0, 20.0)));
}

// A first frame lays out and records every node, and presenting it marks it rendered.
#[test]
fn first_frame_does_all_the_work() {
    let mut tree = UiTree::new();
    let child = leaf(&mut tree, 20.0);
    let (root, _) = column(&mut tree, &[child.id]);
    let mut pipeline = Pipeline::new();
    let mut buffer = pixels();

    let frame = pipeline.prepare(
        &mut tree,
        root,
        SURFACE,
        &info(64, 64, 1.0),
        &mut FrameServices::new(
            &ElementTypes::from_link_time(),
            &mut engine(),
            &Clock::frozen(),
        ),
        Axes::NONE,
    );
    let stats = pipeline
        .present(&mut Counter::default(), frame, target(&mut buffer))
        .unwrap();

    assert_eq!(
        stats,
        FrameStats {
            measured: 2,
            arranged: 2,
            recorded: 2,
            rendered: true,
            times: StageTimes::default(),
        }
    );
}

/// Reports a fixed target wait once the renderer has drawn.
struct Waiting {
    counter: Counter,
    wait: Duration,
}

impl Renderer for Waiting {
    fn accepts(&self, kind: TargetKind) -> bool {
        self.counter.accepts(kind)
    }

    fn render(&mut self, scene: &Scene, surface: SurfaceView<'_>) -> Result<(), RenderError> {
        self.counter.render(scene, surface)
    }

    fn waited(&self) -> Duration {
        assert_eq!(self.counter.rendered.get(), 1);
        self.wait
    }
}

// Only layout, composition and rendering are timed, and rendering excludes the target wait.
#[test]
fn stage_times_exclude_the_target_wait() {
    let ms = Duration::from_millis;
    for (wait, expected) in [(3, 4), (9, 0)] {
        let mut tree = UiTree::new();
        let root = leaf(&mut tree, 20.0).id;
        let types = ElementTypes::from_link_time();
        let mut text = engine();
        let clock = scripted(&[0, 2, 10, 15, 20, 27]);
        let mut services = FrameServices::new(&types, &mut text, &clock);
        let mut pipeline = Pipeline::new();
        let frame = pipeline.prepare(
            &mut tree,
            root,
            SURFACE,
            &info(64, 64, 1.0),
            &mut services,
            Axes::NONE,
        );
        assert_eq!(
            frame.stats().times,
            StageTimes {
                layout: ms(2),
                record: ms(5),
                render: Duration::ZERO,
            }
        );
        let mut renderer = Waiting {
            counter: Counter::default(),
            wait: ms(wait),
        };
        let stats = pipeline
            .present(&mut renderer, frame, target(&mut pixels()))
            .unwrap();
        assert_eq!(
            stats.times,
            StageTimes {
                layout: ms(2),
                record: ms(5),
                render: ms(expected),
            }
        );
    }
}

// A frame made of two layouts and one composition counts what both laid out and their times, and
// the next frame starts from nothing.
#[test]
fn compose_sums_the_stats_of_every_layout_since_the_last_compose() {
    let ms = Duration::from_millis;
    let mut tree = UiTree::new();
    let child = leaf(&mut tree, 20.0);
    let (root, _) = column(&mut tree, &[child.id]);
    let types = ElementTypes::from_link_time();
    let mut text = engine();
    let clock = scripted(&[0, 2, 10, 15, 20, 27, 30, 31, 40, 44]);
    let mut services = FrameServices::new(&types, &mut text, &clock);
    let mut pipeline = Pipeline::new();
    let surface = info(64, 64, 1.0);

    let first = pipeline.layout(&mut tree, root, &surface, &mut services, Axes::NONE);
    child.height.set(30.0);
    let second = pipeline.layout(&mut tree, root, &surface, &mut services, Axes::NONE);
    let frame = pipeline.compose(&mut tree, root, SURFACE, &surface, &mut services);

    assert!(second.measured > 0 && second.arranged > 0);
    assert_eq!(
        (frame.stats().measured, frame.stats().arranged),
        (
            first.measured + second.measured,
            first.arranged + second.arranged
        )
    );
    assert_eq!(
        frame.stats().times,
        StageTimes {
            layout: ms(7),
            record: ms(7),
            render: Duration::ZERO,
        }
    );

    let third = pipeline.layout(&mut tree, root, &surface, &mut services, Axes::NONE);
    let next = pipeline.compose(&mut tree, root, SURFACE, &surface, &mut services);

    assert_eq!((third.measured, third.arranged), (0, 0));
    assert_eq!((next.stats().measured, next.stats().arranged), (0, 0));
    assert_eq!(next.stats().times.layout, ms(1));
}

// Redrawing presents the last scene again without layout or recording, and there's nothing to
// redraw before the first frame.
#[test]
fn redraw_presents_the_last_scene() {
    let mut tree = UiTree::new();
    let (root, _) = column(&mut tree, &[]);
    let mut pipeline = Pipeline::new();
    let mut renderer = Counter::default();
    let mut buffer = pixels();
    assert!(
        pipeline
            .redraw(
                &mut renderer,
                SURFACE,
                &info(64, 64, 1.0),
                target(&mut buffer)
            )
            .is_none()
    );
    let frame = pipeline.prepare(
        &mut tree,
        root,
        SURFACE,
        &info(64, 64, 1.0),
        &mut FrameServices::new(
            &ElementTypes::from_link_time(),
            &mut engine(),
            &Clock::frozen(),
        ),
        Axes::NONE,
    );
    pipeline
        .present(&mut renderer, frame, target(&mut buffer))
        .unwrap();

    let stats = pipeline
        .redraw(
            &mut renderer,
            SURFACE,
            &info(64, 64, 1.0),
            target(&mut buffer),
        )
        .unwrap()
        .unwrap();

    assert_eq!(
        stats,
        FrameStats {
            rendered: true,
            ..FrameStats::default()
        }
    );
    assert_eq!(renderer.rendered.get(), 2);
}

// A scene the renderer failed to draw isn't kept for redraws: only a presented scene is.
#[test]
fn failed_present_keeps_no_scene() {
    let mut tree = UiTree::new();
    let (root, _) = column(&mut tree, &[]);
    let mut pipeline = Pipeline::new();
    let mut renderer = Counter::default();
    *renderer.fail.borrow_mut() = Some(artic_render::RenderError::SurfaceLost);
    let mut buffer = pixels();
    let frame = pipeline.prepare(
        &mut tree,
        root,
        SURFACE,
        &info(64, 64, 1.0),
        &mut FrameServices::new(
            &ElementTypes::from_link_time(),
            &mut engine(),
            &Clock::frozen(),
        ),
        Axes::NONE,
    );

    assert!(
        pipeline
            .present(&mut renderer, frame, target(&mut buffer))
            .is_err()
    );

    assert!(
        pipeline
            .redraw(
                &mut renderer,
                SURFACE,
                &info(64, 64, 1.0),
                target(&mut buffer)
            )
            .is_none()
    );
}

// A surface measured before its window opens, in the size its content axes get, answers the
// first frame's measures from the cache.
#[test]
fn measure_before_open_serves_the_first_frame() {
    let mut tree = UiTree::new();
    let child = leaf(&mut tree, 20.0);
    let (root, _) = column(&mut tree, &[child.id]);
    let types = ElementTypes::from_link_time();
    let mut text = engine();
    let clock = Clock::frozen();
    let mut services = FrameServices::new(&types, &mut text, &clock);
    let mut pipeline = Pipeline::new();

    let desired = pipeline.measure(
        &mut tree,
        root,
        Size::new(f32::INFINITY, f32::INFINITY),
        &mut services,
    );
    let frame = pipeline.prepare(
        &mut tree,
        root,
        SURFACE,
        &info(64, 64, 1.0),
        &mut services,
        Axes::BOTH,
    );

    assert_eq!(desired, Size::new(10.0, 20.0));
    assert_eq!(frame.stats().measured, 0);
}

// A SizeToContent value names the axes content sizes.
#[test]
fn axes_from_size_to_content() {
    assert_eq!(
        Axes::from(SizeToContent::Height),
        Axes {
            width: false,
            height: true
        }
    );
    assert_eq!(Axes::from(SizeToContent::WidthAndHeight), Axes::BOTH);
    assert_eq!(Axes::from(SizeToContent::Manual), Axes::NONE);
}

// A node layout left out isn't drawn, and neither is its subtree.
#[test]
fn nodes_not_laid_out_are_not_drawn() {
    let mut tree = UiTree::new();
    let shown = leaf(&mut tree, 20.0);
    let hidden = leaf(&mut tree, 20.0);
    let under = leaf(&mut tree, 20.0);
    tree.add_child(TreeKind::Visual, hidden.id, under.id);
    tree.get_as::<common::Leaf>(hidden.id)
        .unwrap()
        .collapsed
        .set(true);
    let (root, _) = column(&mut tree, &[shown.id, hidden.id]);

    Pipeline::new().prepare(
        &mut tree,
        root,
        SURFACE,
        &info(64, 64, 1.0),
        &mut FrameServices::new(
            &ElementTypes::from_link_time(),
            &mut engine(),
            &Clock::frozen(),
        ),
        Axes::NONE,
    );

    let seen = |id| tree.get_as::<common::Leaf>(id).unwrap().seen.get();
    assert_eq!(
        (seen(shown.id), seen(hidden.id), seen(under.id)),
        (Some(Size::new(64.0, 20.0)), None, None)
    );
}

// A node whose layout result was replaced is recorded again, even when its size stays the same.
#[test]
fn replaced_result_is_recorded_again() {
    let mut tree = UiTree::new();
    let (node, text) = label(&mut tree, "short");
    let (root, _) = column(&mut tree, &[node]);
    let types = ElementTypes::from_link_time();
    let mut engine = Recorder::default();
    let mut pipeline = Pipeline::new();
    pipeline.prepare(
        &mut tree,
        root,
        SURFACE,
        &info(256, 64, 1.0),
        &mut FrameServices::new(&types, &mut engine, &Clock::frozen()),
        Axes::NONE,
    );
    tree.get_as::<Label>(node).unwrap().drawn.set(None);
    text.set("words".to_owned());

    let stats = pipeline
        .prepare(
            &mut tree,
            root,
            SURFACE,
            &info(256, 64, 1.0),
            &mut FrameServices::new(&types, &mut engine, &Clock::frozen()),
            Axes::NONE,
        )
        .stats();

    assert!(stats.recorded >= 1);
    let drawn = tree.get_as::<Label>(node).unwrap().drawn.get();
    assert_eq!(drawn, Some(Size::new(8.0 * 5.0, 16.0)));
}

// While a screen reader reads the surface, its first frame hands over the whole tree, a frame with
// nothing changed hands over nothing, and a changed node goes alone.
#[test]
fn reader_gets_the_whole_tree_then_only_changes() {
    let mut tree = UiTree::new();
    let (node, text) = label(&mut tree, "short");
    let other = leaf(&mut tree, 10.0);
    let (root, _) = column(&mut tree, &[node, other.id]);
    let mut pipeline = Pipeline::new();
    let mut reader = reading(SURFACE);
    read_frame(&mut pipeline, &mut tree, root, &mut reader);
    read_frame(&mut pipeline, &mut tree, root, &mut reader);
    text.set("words".to_owned());

    read_frame(&mut pipeline, &mut tree, root, &mut reader);

    let [(first_surface, first), (surface, changed)] = &reader.accessibility_updates[..] else {
        panic!(
            "expected two updates, got {}",
            reader.accessibility_updates.len()
        );
    };
    assert_eq!((*first_surface, *surface), (SURFACE, SURFACE));
    assert_eq!(first.tree.as_ref().map(|tree| tree.root), Some(id(root)));
    assert_eq!(sent(first), ids(&[root, node, other.id]));
    assert_eq!(
        (changed.tree.is_none(), sent(changed)),
        (true, ids(&[node]))
    );
}

// A surface no screen reader reads gets no update, and frames drawn meanwhile don't use up the
// whole tree its reader gets first.
#[test]
fn unread_surface_gets_nothing_until_read() {
    let mut tree = UiTree::new();
    let child = leaf(&mut tree, 10.0);
    let (root, _) = column(&mut tree, &[child.id]);
    let mut pipeline = Pipeline::new();
    let mut reader = reading(SurfaceId::new(2));
    read_frame(&mut pipeline, &mut tree, root, &mut reader);
    assert!(reader.accessibility_updates.is_empty());
    reader.reading = vec![SURFACE];

    read_frame(&mut pipeline, &mut tree, root, &mut reader);

    let [(_, update)] = &reader.accessibility_updates[..] else {
        panic!(
            "expected one update, got {}",
            reader.accessibility_updates.len()
        );
    };
    assert_eq!(
        (update.tree.is_some(), sent(update)),
        (true, ids(&[root, child.id]))
    );
}

// After a request for the whole tree, the next frame hands it over again, though nothing changed.
#[test]
fn requested_whole_tree_is_sent_again() {
    let mut tree = UiTree::new();
    let child = leaf(&mut tree, 10.0);
    let (root, _) = column(&mut tree, &[child.id]);
    let mut pipeline = Pipeline::new();
    let mut reader = reading(SURFACE);
    read_frame(&mut pipeline, &mut tree, root, &mut reader);

    pipeline.request_full_accessibility();
    read_frame(&mut pipeline, &mut tree, root, &mut reader);

    let [_, (_, again)] = &reader.accessibility_updates[..] else {
        panic!(
            "expected two updates, got {}",
            reader.accessibility_updates.len()
        );
    };
    assert_eq!(
        (again.tree.is_some(), sent(again)),
        (true, ids(&[root, child.id]))
    );
}

// The services' Debug shows whether an accessibility connection is lent.
#[test]
fn services_debug_shows_the_connection() {
    let types = ElementTypes::from_link_time();
    let mut text = engine();
    let mut reader = reading(SURFACE);
    let clock = Clock::frozen();
    let mut services = FrameServices::new(&types, &mut text, &clock);
    let unlent = format!("{services:?}");

    services.accessibility = Some(&mut reader);
    let lent = format!("{services:?}");

    assert!(unlent.contains("accessibility: false"), "{unlent}");
    assert!(lent.contains("accessibility: true"), "{lent}");
}

// Border puts its one child inside its padding and outline, and draws its chrome around it.

mod common;

use artic_controls::{Border, StackPanel, TextBlock};
use artic_core::tree::{NodeId, TreeKind, UiTree};
use artic_element::{Child, ElementTypes, RenderCx, Visibility};
use artic_layout::geometry::{CornerRadius, Point, Rect, RoundedRect, Size, Thickness};
use artic_layout::text::TextWrapping;
use artic_registry::{ContentInfo, ContentMethod, UiType, ValueError};
use artic_render::{
    BoxShadow, Brush, Color, Command, Compositor, Layer, Layers, Nodes, SceneBuilder, SceneItem,
    Shape,
};
use artic_test::layout::{Fixed, Headless, Invariants, strategy};
use proptest::prelude::*;

const WINDOW: Size = Size::new(200.0, 300.0);

fn border(thickness: Thickness, padding: Thickness) -> Border {
    let border = Border::default();
    border.border_thickness.set(thickness);
    border.padding.set(padding);
    border
}

// Border asks for its child's size plus the thickness and padding on each side.
#[test]
fn border_measure_includes_padding_and_thickness() {
    let mut layout = Headless::new();
    let child = layout.add("child", Fixed::new(50.0, 20.0));
    let root = layout.parent(
        "border",
        border(Thickness::new(1.0, 2.0, 3.0, 4.0), Thickness::uniform(10.0)),
        &[child],
    );

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(root, Size::new(74.0, 46.0));
}

// A surface sized to content measures an overlay's wrapped text at the content width.
#[test]
fn surface_overlay_wraps_to_content_width() {
    let wrapped = || {
        let block = TextBlock::default();
        block
            .text
            .set("The quick brown fox jumps over the lazy dog".to_owned());
        block.text_wrapping.set(TextWrapping::Wrap);
        block
    };
    let mut layout = Headless::new();
    let content = layout.add("content", Fixed::new(50.0, 20.0));
    let surface = layout.add("surface", artic_element::Surface::default());
    Child::set(layout.tree(), surface, Some(content));
    let text = layout.add("text", wrapped());
    let overlay = layout.parent("overlay", Border::default(), &[text]);
    layout.tree().add_child(TreeKind::Visual, surface, overlay);
    let reference = layout.add("reference", wrapped());

    layout.run(reference, Size::new(50.0, 300.0), 1.0);
    let wrapped_size = layout
        .manager()
        .desired(reference)
        .expect("reference was measured");
    layout.run(surface, Size::new(f32::INFINITY, 300.0), 1.0);

    assert!(wrapped_size.height > 20.0);
    layout.assert_desired(surface, Size::new(50.0, 20.0));
    layout.assert_desired(overlay, wrapped_size);
    layout.assert_desired(text, wrapped_size);
}

// Border offers its child the space inside its thickness and padding: wrapped text breaks as it
// does alone in that width.
#[test]
fn border_offers_its_child_the_space_inside_its_chrome() {
    let wrapped = || {
        let text = TextBlock::default();
        text.text
            .set("The quick brown fox jumps over the lazy dog".to_owned());
        text.text_wrapping.set(TextWrapping::Wrap);
        text
    };
    let mut layout = Headless::new();
    let child = layout.add("text", wrapped());
    let root = layout.parent(
        "border",
        border(Thickness::uniform(10.0), Thickness::uniform(20.0)),
        &[child],
    );
    let alone = layout.add("alone", wrapped());

    layout.run(root, WINDOW, 1.0);
    let inside = layout.manager().desired(child).expect("measured");
    layout.run(alone, Size::new(140.0, 300.0), 1.0);

    assert_eq!(inside, layout.manager().desired(alone).expect("measured"));
}

// The child is arranged inside the outline and the padding.
#[test]
fn border_arranges_child_inside_padding() {
    let mut layout = Headless::new();
    let child = layout.add("child", Fixed::new(50.0, 20.0));
    let root = layout.parent(
        "border",
        border(Thickness::new(1.0, 2.0, 3.0, 4.0), Thickness::uniform(10.0)),
        &[child],
    );

    layout.run(root, WINDOW, 1.0);

    layout.assert_rect(child, Rect::new(11.0, 12.0, 176.0, 274.0));
}

// Without a child, Border asks for its thickness and padding.
#[test]
fn border_without_a_child_is_its_chrome() {
    let mut layout = Headless::new();
    let root = layout.add(
        "border",
        border(Thickness::uniform(2.0), Thickness::uniform(3.0)),
    );

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(root, Size::new(10.0, 10.0));
}

// Thickness and padding larger than the box leave the child a zero size at an origin inside it.
#[test]
fn thick_border_and_padding_stay_non_negative() {
    let mut layout = Headless::new();
    let child = layout.add("child", Fixed::new(5.0, 5.0));
    let outer = border(Thickness::uniform(30.0), Thickness::uniform(30.0));
    outer.layout.width.set(Some(40.0));
    outer.layout.height.set(Some(40.0));
    let root = layout.parent("border", outer, &[child]);

    layout.run(root, WINDOW, 1.0);

    layout.assert_rect(child, Rect::new(40.0, 40.0, 0.0, 0.0));
}

// With infinite space the child is offered infinity, and Border asks for a finite size.
#[test]
fn border_measure_with_infinite_space() {
    let mut layout = Headless::new();
    let child = layout.add("child", Fixed::new(50.0, 20.0));
    let root = layout.parent(
        "border",
        border(Thickness::uniform(1.0), Thickness::uniform(2.0)),
        &[child],
    );

    layout.run(root, Size::new(f32::INFINITY, f32::INFINITY), 1.0);

    layout.assert_desired(root, Size::new(56.0, 26.0));
}

// Negative, NaN and infinite sides of thickness or padding count as 0.
#[test]
fn border_ignores_invalid_sides() {
    for side in [-5.0, f32::NAN, f32::INFINITY] {
        let mut layout = Headless::new();
        let child = layout.add("child", Fixed::new(50.0, 20.0));
        let root = layout.parent(
            "border",
            border(Thickness::uniform(side), Thickness::uniform(side)),
            &[child],
        );

        layout.run(root, WINDOW, 1.0);

        layout.assert_desired(root, Size::new(50.0, 20.0));
        layout.assert_rect(child, Rect::new(0.0, 0.0, 200.0, 300.0));
    }
}

// A collapsed child takes no part: Border asks for its chrome only.
#[test]
fn collapsed_child_leaves_the_chrome() {
    let mut layout = Headless::new();
    let hidden = StackPanel::default();
    hidden.appearance.visibility.set(Visibility::Collapsed);
    let child = layout.add("child", hidden);
    let root = layout.parent(
        "border",
        border(Thickness::uniform(2.0), Thickness::uniform(3.0)),
        &[child],
    );

    layout.run(root, WINDOW, 1.0);

    layout.assert_desired(root, Size::new(10.0, 10.0));
}

// The child field is the type's content, taken by the `child` method.
#[test]
fn border_child_is_its_content() {
    assert!(matches!(
        <Border as UiType>::TYPE_INFO.content,
        Some(ContentInfo::Collection {
            field: "child",
            method: Some(ContentMethod::Child),
            ..
        })
    ));
}

// Content takes one child; a second one is refused.
#[test]
fn border_takes_one_child() {
    let Some(ContentInfo::Collection { add_child, .. }) = <Border as UiType>::TYPE_INFO.content
    else {
        panic!("collection content");
    };
    let mut tree = UiTree::new();
    let border = tree.alloc(Box::new(Border::default()));
    let first = tree.alloc(Box::new(StackPanel::default()));
    let second = tree.alloc(Box::new(StackPanel::default()));

    assert_eq!(add_child(&mut tree, border, first), Ok(()));
    assert!(matches!(
        add_child(&mut tree, border, second),
        Err(ValueError::OneChildOnly)
    ));
}

// Border adds nothing to accessibility: a generic container.
#[test]
fn border_accesskit_node() {
    common::assert_container(Border::default());
}

const SIZE: Size = Size::new(40.0, 30.0);

/// Composes one Border root of `SIZE`, with an optional child of the same size.
struct OneSize(ElementTypes);

impl Nodes for OneSize {
    fn layers(&self, tree: &UiTree, node: NodeId) -> Layers {
        tree.get(node)
            .and_then(|object| self.0.element(object))
            .map_or_else(Layers::default, |element| Layers {
                clip: element.clip(SIZE),
                ..element.layers(SIZE)
            })
    }

    fn record(&mut self, tree: &UiTree, node: NodeId, builder: &mut SceneBuilder) {
        if let Some(element) = tree.get(node).and_then(|object| self.0.element(object)) {
            element.render(&mut RenderCx::new(tree, node, SIZE, None), builder);
        }
    }
}

fn compose(border: Border, child: bool) -> Vec<SceneItem> {
    let mut tree = UiTree::new();
    let root = tree.alloc(Box::new(border));
    if child {
        let leaf = tree.alloc(Box::new(StackPanel::default()));
        Child::set(&mut tree, root, Some(leaf));
    }
    Compositor::default()
        .compose(
            &mut tree,
            root,
            &mut OneSize(ElementTypes::from_link_time()),
        )
        .items()
        .to_vec()
}

// At equal z-index the surface overlay draws after its content.
#[test]
fn surface_overlay_draws_after_the_content() {
    let mut tree = UiTree::new();
    let surface = tree.alloc(Box::new(artic_element::Surface::default()));
    let colors = [Color::rgb(100, 0, 0), Color::rgb(0, 100, 0)];
    let [content, overlay] = colors.map(|color| {
        let border = Border::default();
        border.background.set(Some(color.into()));
        tree.alloc(Box::new(border))
    });
    Child::set(&mut tree, surface, Some(content));
    tree.add_child(TreeKind::Visual, surface, overlay);

    let mut compositor = Compositor::default();
    let scene = compositor.compose(
        &mut tree,
        surface,
        &mut OneSize(ElementTypes::from_link_time()),
    );
    let brushes: Vec<_> = scene
        .items()
        .iter()
        .filter_map(|item| match item {
            SceneItem::Fragment(fragment) => match fragment.commands().first() {
                Some(Command::Fill { brush, .. }) => Some(brush.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect();

    assert_eq!(brushes, colors.map(Brush::from));
}

fn commands(border: Border) -> Vec<Command> {
    compose(border, false)
        .into_iter()
        .find_map(|item| match item {
            SceneItem::Fragment(fragment) => Some(fragment.commands().to_vec()),
            _ => None,
        })
        .unwrap_or_default()
}

fn chrome() -> Border {
    let border = Border::default();
    border
        .border_thickness
        .set(Thickness::new(1.0, 2.0, 3.0, 4.0));
    border.corner_radius.set(CornerRadius::uniform(6.0));
    border
}

fn outline() -> RoundedRect {
    RoundedRect::new(Rect::from_size(SIZE), CornerRadius::uniform(6.0))
        .fitted_for_border(Thickness::new(1.0, 2.0, 3.0, 4.0))
}

// The shadow, the background and the ring are drawn in that order, all from one outline.
#[test]
fn border_draws_shadow_background_then_ring() {
    let border = chrome();
    let shadow = BoxShadow::new(Point::new(0.0, 2.0), 4.0, Color::rgba(0, 0, 0, 64));
    border.box_shadow.set(Some(shadow.clone()));
    border
        .background
        .set(Some(Color::rgb(255, 255, 255).into()));
    border.border_brush.set(Some(Color::rgb(0, 0, 0).into()));

    assert_eq!(
        commands(border),
        [
            Command::BoxShadow {
                rect: outline(),
                shadow
            },
            Command::Fill {
                shape: Shape::Path(outline().path()),
                brush: Brush::from(Color::rgb(255, 255, 255))
            },
            Command::Fill {
                shape: Shape::Path(outline().ring(Thickness::new(1.0, 2.0, 3.0, 4.0))),
                brush: Brush::from(Color::rgb(0, 0, 0))
            },
        ]
    );
}

// A brush with every side zero, or sides with no brush, draws no ring.
#[test]
fn no_ring_without_brush_or_width() {
    let zero = Border::default();
    zero.border_brush.set(Some(Color::rgb(0, 0, 0).into()));

    assert_eq!(commands(zero), []);
    assert_eq!(commands(chrome()), []);
}

// Sides that are all invalid count as zero, so a brush alone draws no ring.
#[test]
fn invalid_thickness_draws_no_ring() {
    let border = Border::default();
    border
        .border_thickness
        .set(Thickness::new(-1.0, f32::NAN, f32::INFINITY, -0.5));
    border.border_brush.set(Some(Color::rgb(0, 0, 0).into()));

    assert_eq!(commands(border), []);
}

// The child and its subtree are clipped to the inside of the outline.
#[test]
fn border_clips_to_the_inner_shape() {
    let items = compose(chrome(), true);

    assert!(items.contains(&SceneItem::Push(Layer::Clip(Shape::Path(
        outline().inner(Thickness::new(1.0, 2.0, 3.0, 4.0))
    )))));
}

// The rounded corner excludes the child but leaves the border's own bounds intact.
#[test]
fn border_clip_misses_its_rounded_corner() {
    let mut layout = Headless::new();
    let child = layout.add("child", Fixed::new(50.0, 20.0));
    let border = Border::default();
    border.corner_radius.set(CornerRadius::uniform(10.0));
    let root = layout.parent("border", border, &[child]);
    layout.run(root, WINDOW, 1.0);

    let corner = layout.hit_test(root, Point::new(1.0, 1.0));
    let inside = layout.hit_test(root, Point::new(10.0, 10.0));

    assert_eq!(corner.unwrap().node, root);
    assert_eq!(inside.unwrap().node, child);
}

// Without a drawn child, the compositor pushes no clip.
#[test]
fn no_clip_without_a_drawn_child() {
    let items = compose(chrome(), false);

    assert!(
        !items
            .iter()
            .any(|item| matches!(item, SceneItem::Push(Layer::Clip(_))))
    );
}

proptest! {
    // Any thickness and padding, available size and scale: the answer is the same from a fresh
    // manager, and the child stays inside the border.
    #[test]
    fn border_invariants_hold(
        sides in proptest::array::uniform8(0.0..80.0f32),
        child in (0.0..300.0f32, 0.0..300.0f32),
        available in strategy::available(),
        scale in strategy::scale(),
    ) {
        let mut layout = Headless::new();
        let leaf = layout.add("child", Fixed::new(child.0, child.1));
        let [l, t, r, b, pl, pt, pr, pb] = sides;
        let root = layout.parent("border", border(Thickness::new(l, t, r, b), Thickness::new(pl, pt, pr, pb)), &[leaf]);

        Invariants::default().contained().assert(&mut layout, root, available, scale);
    }
}

// The builder gives a border its one child.
#[test]
fn child_builder_sets_the_child() {
    let mut tree = UiTree::new();
    let leaf = Border::new().build(&mut tree);

    let border = Border::new()
        .padding(Thickness::uniform(2.0))
        .child(leaf)
        .build(&mut tree);

    assert_eq!(Child::get(&tree, border.id()), Some(leaf.id()));
}

// A child that already has a parent moves to the border being built, as it does for a panel.
#[test]
fn child_builder_moves_a_child_from_its_parent() {
    let mut tree = UiTree::new();
    let leaf = Border::new().build(&mut tree);
    let old = Border::new().child(leaf).build(&mut tree);

    let new = Border::new().child(leaf).build(&mut tree);

    assert_eq!(Child::get(&tree, old.id()), None);
    assert_eq!(tree.parent(TreeKind::Visual, leaf.id()), Some(new.id()));
}

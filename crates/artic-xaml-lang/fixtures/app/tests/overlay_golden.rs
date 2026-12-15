// The diagnostics alert over the last good view in a window.

#![cfg(all(feature = "hot-reload", debug_assertions))]

use artic::controls::TextBlock;
use artic::element::{ElementTypes, Surface};
use artic::layout::VerticalAlignment;
use artic::layout::geometry::Thickness;
use artic::prelude::*;
use artic::render::{Color, PhysicalSize};
use artic::xaml::testing::show_overlay;
use artic_test::golden::render_tree;

// Two diagnostic lines share a red alert at the top of the window above the last good view.
#[test]
fn hot_reload_overlay() {
    let mut tree = UiTree::new();
    let content = TextBlock::new()
        .text("Last good view")
        .foreground(Color::rgb(110, 110, 110))
        .vertical_alignment(VerticalAlignment::Center)
        .margin(Thickness::uniform(8.0))
        .build(&mut tree);
    let surface = Surface::new().child(content).build(&mut tree).id();
    show_overlay(
        &mut tree,
        surface,
        "views/app.xaml:4:7: error: unknown property 'Tint'\nviews/card.xaml:2:3: error: expected a value",
    );

    if let Err(reason) = artic_vello::testing::with_renderer(|renderer| {
        let image = render_tree(
            renderer,
            &mut tree,
            surface,
            &ElementTypes::from_link_time(),
            PhysicalSize {
                width: 400,
                height: 160,
            },
            1.0,
        )
        .expect("the overlay renders");
        artic_test::golden!("hot_reload_overlay").assert(&image);
    }) {
        artic_test::require::no_gpu(reason);
    }
}

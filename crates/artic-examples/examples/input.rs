// Prints each pointer, wheel, key and text event the window receives, one per line.
// Move the cursor, click, scroll or type in the window. Close it to stop.
//
// Run with `cargo run -p artic-examples --example input`.

use artic::controls::{Border, TextBlock};
use artic_core::error::Chain;
use artic_core::tree::{TreeKind, UiTree};
use artic_element::{Application, Desktop, Surface};
use artic_examples::Report;
use artic_layout::geometry::Thickness;
use artic_layout::text::TextWrapping;
use artic_platform::{
    AppHandler, Host as _, HostContext, HostEvent, Runner, SurfaceInfo, SurfaceLoss, Waker,
};
use artic_render::{Color, Renderer, SurfaceId, Target};
use std::time::Duration;

/// Prints the window's input before passing it to the runner.
struct LogInput<R>(Runner<R>);

impl<R: Renderer> AppHandler for LogInput<R> {
    fn started(&mut self, cx: &mut dyn HostContext, waker: Waker) {
        self.0.started(cx, waker);
    }

    fn woken(&mut self, cx: &mut dyn HostContext) {
        self.0.woken(cx);
    }

    fn idle(&mut self, cx: &mut dyn HostContext) -> Option<Duration> {
        self.0.idle(cx)
    }

    fn surface_changed(&mut self, cx: &mut dyn HostContext, surface: SurfaceId, info: SurfaceInfo) {
        self.0.surface_changed(cx, surface, info);
    }

    fn surface_lost(&mut self, cx: &mut dyn HostContext, surface: SurfaceId, loss: SurfaceLoss) {
        self.0.surface_lost(cx, surface, loss);
    }

    fn event(&mut self, cx: &mut dyn HostContext, event: HostEvent) {
        if matches!(
            event,
            HostEvent::Pointer { .. }
                | HostEvent::PointerWheel { .. }
                | HostEvent::Key { .. }
                | HostEvent::TextInput { .. }
        ) {
            println!("{event:?}");
        }
        self.0.event(cx, event);
    }

    fn frame(
        &mut self,
        cx: &mut dyn HostContext,
        surface: SurfaceId,
        target: Target<'_>,
        time: Duration,
    ) {
        self.0.frame(cx, surface, target, time);
    }
}

fn main() -> Result<(), Report> {
    let mut tree = UiTree::new();
    let application = tree.alloc(Box::new(Application::default()));
    let surface = Surface::default();
    surface.title.set("artic input".to_owned());
    let surface = tree.alloc(Box::new(surface));
    let border = Border::default();
    border.padding.set(Thickness::uniform(24.0));
    border
        .background
        .set(Some(Color::rgb(244, 246, 248).into()));
    let border = tree.alloc(Box::new(border));
    let prompt = TextBlock::default();
    prompt.text.set(
        "Click, scroll or type here. The terminal prints each event and any text you type."
            .to_owned(),
    );
    prompt.text_wrapping.set(TextWrapping::Wrap);
    let prompt = tree.alloc(Box::new(prompt));
    for kind in TreeKind::ALL {
        tree.add_child(kind, application, surface);
        tree.add_child(kind, surface, border);
        tree.add_child(kind, border, prompt);
    }
    Desktop::set_width(&mut tree, surface, Some(440.0));
    Desktop::set_height(&mut tree, surface, Some(240.0));

    let mut runner = Runner::new(
        tree,
        artic_vello::Renderer::new()?,
        Box::new(artic_text::Engine::system()),
        application,
    );
    runner
        .hooks()
        .on_error(|error| eprintln!("{}", Chain(error)));
    artic_winit::Host::new()?.run(LogInput(runner))?;
    Ok(())
}

#[cfg(test)]
mod common;

#[cfg(test)]
mod tests {
    use super::*;

    // The input wrapper forwards the runner's idle answer.
    #[test]
    fn input_forwards_idle() {
        common::check_idle(LogInput);
    }
}

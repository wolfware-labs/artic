// A renderer, a host context and a border reader shared by the facade's tests and benches.
#![allow(dead_code, reason = "each test binary uses part of it")]

use artic::controls::Border;
use artic::core::tree::{Handle, UiTree};
use artic::layout::geometry::Thickness;
use artic::render::{RenderError, Renderer, Scene, SurfaceId, SurfaceView, TargetKind};
use artic_platform::HostContext;

/// A renderer that draws nothing, on pixel buffers.
#[derive(Debug)]
pub struct Blank;

impl Renderer for Blank {
  fn accepts(&self, kind: TargetKind) -> bool {
    kind == TargetKind::Pixels
  }

  fn render(&mut self, _scene: &Scene, _surface: SurfaceView<'_>) -> Result<(), RenderError> {
    Ok(())
  }

  fn surface_lost(&mut self, _surface: SurfaceId) {}
}

/// A host context with no capabilities, which nothing is asked of.
pub struct Idle;

impl HostContext for Idle {
  fn request_frame(&mut self, _surface: SurfaceId) {}

  fn exit(&mut self) {}
}

/// The padding of the border at `handle`.
pub fn padding(tree: &UiTree, handle: Handle<Border>) -> Thickness {
  tree.get_as::<Border>(handle.id()).expect("a border").padding.get()
}

/// Whether `read` returns `count` within two seconds, read every 10 ms.
pub fn reaches(count: usize, read: fn() -> usize) -> bool {
  let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
  while read() != count {
    if std::time::Instant::now() >= deadline {
      return false;
    }
    std::thread::sleep(std::time::Duration::from_millis(10));
  }
  true
}

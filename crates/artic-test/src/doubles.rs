//! A renderer and a host context that do nothing, for tests and benches that run an app without
//! drawing or asking its host for anything.

use artic_platform::HostContext;
use artic_render::{RenderError, Renderer, Scene, SurfaceId, SurfaceView, TargetKind};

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
#[derive(Debug)]
pub struct Idle;

impl HostContext for Idle {
    fn request_frame(&mut self, _surface: SurfaceId) {}

    fn exit(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    // The blank renderer draws on pixel buffers only.
    #[test]
    fn blank_accepts_only_pixels() {
        assert!(Blank.accepts(TargetKind::Pixels));
        assert!(!Blank.accepts(TargetKind::Handles) && !Blank.accepts(TargetKind::Custom));
    }
}

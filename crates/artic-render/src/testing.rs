//! Renderers for tests, which draw without a GPU.

use crate::{
  Brush, Color, Command, PixelFormat, RenderError, Renderer, Scene, SceneItem, SolidColorBrush, SurfaceView, Target, TargetKind,
};

/// Fills `Pixels` targets with the color of the scene's first solid fill, ignoring layers, or with
/// transparent black when the scene has none.
#[derive(Debug)]
pub struct FirstColor;

impl Renderer for FirstColor {
  fn accepts(&self, kind: TargetKind) -> bool {
    kind == TargetKind::Pixels
  }

  fn render(&mut self, scene: &Scene, surface: SurfaceView<'_>) -> Result<(), RenderError> {
    let Target::Pixels(buffer) = surface.target else {
      return Err(RenderError::Unsupported(surface.target.kind()));
    };
    if buffer.format != PixelFormat::Rgba8 {
      return Err(RenderError::UnsupportedFormat(buffer.format));
    }
    let color = scene.items().iter().find_map(|item| match item {
      SceneItem::Fragment(fragment) => fragment.commands().iter().find_map(|command| match command {
        Command::Fill {
          brush: Brush::Solid(SolidColorBrush { color, .. }),
          ..
        } => Some(*color),
        _ => None,
      }),
      _ => None,
    });
    let Color { r, g, b, a } = color.unwrap_or_default();
    for pixel in buffer.data.as_chunks_mut::<4>().0 {
      *pixel = [r, g, b, a];
    }
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::{PhysicalSize, PixelBuffer, SurfaceId};
  use pretty_assertions::assert_eq;

  // A scene with no fill paints every pixel transparent black.
  #[test]
  fn a_scene_without_a_fill_paints_transparent() {
    let mut data = [9_u8; 8];
    let buffer = PixelBuffer {
      data: &mut data,
      stride: 8,
      format: PixelFormat::Rgba8,
    };
    let surface = SurfaceView {
      id: SurfaceId::new(1),
      size: PhysicalSize::new(2, 1),
      scale: 1.0,
      target: Target::Pixels(buffer),
    };

    FirstColor.render(&Scene::record(|_| {}), surface).expect("renders");

    assert_eq!(data, [0; 8]);
  }
}

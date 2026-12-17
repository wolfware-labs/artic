//! One surface's frames: layout, the accessibility pass, composition and presenting, without a
//! host.

use crate::{AccessTree, Accessibility, Axes, SurfaceInfo};
use artic_core::time::Clock;
use artic_core::tree::{NodeId, TreeKind, UiTree};
use artic_element::{ElementNodes, ElementTypes};
use artic_layout::geometry::Size;
use artic_layout::text::TextEngine;
use artic_layout::{LayoutManager, PixelGrid};
use artic_render::{
    Compositor, Layers, Nodes, PhysicalSize, RenderError, Renderer, Scene, SceneBuilder, SurfaceId,
    SurfaceView, Target,
};
use std::collections::HashSet;
use std::fmt::{self, Debug, Formatter};
use std::time::Duration;

/// Time spent in each stage. Redraws and frames without a clock report zero for every stage.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StageTimes {
    /// Time measuring and arranging the tree.
    pub layout: Duration,
    /// Time composing the scene, including recording changed nodes.
    pub record: Duration,
    /// CPU time in the renderer, excluding the wait for its target.
    pub render: Duration,
}

/// Measures one stage with the host's clock when available.
fn timed<T>(clock: Option<&Clock>, run: impl FnOnce() -> T) -> (T, Duration) {
    let Some(clock) = clock else {
        return (run(), Duration::ZERO);
    };
    let start = clock.now();
    let result = run();
    (result, clock.now().saturating_sub(start))
}

/// What one frame did, for tests and the debug overlay.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameStats {
    /// The nodes measured, rather than answered from layout's cache.
    pub measured: u32,
    /// The nodes arranged, rather than skipped as unchanged.
    pub arranged: u32,
    /// The nodes whose drawing was recorded again.
    pub recorded: u32,
    /// Whether the frame reached the renderer.
    pub rendered: bool,
    /// How long the stages took.
    pub times: StageTimes,
}

/// A frame laid out and composed, waiting to be presented.
///
/// It owns its scene and borrows nothing from the tree, so it's `Send`: a render thread can take it
/// over without the API changing.
#[derive(Debug)]
pub struct Frame {
    surface: SurfaceId,
    size: PhysicalSize,
    scale: f32,
    scene: Scene,
    stats: FrameStats,
    clock: Option<Clock>,
}

impl Frame {
    /// The composed scene.
    #[must_use]
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// What laying out and composing it did. `rendered` is false until it's presented.
    #[must_use]
    pub fn stats(&self) -> FrameStats {
        self.stats
    }
}

/// Each surface borrows the runner's element table and text engine, plus the host's clock and
/// accessibility connection when available. Elements resolve the same way and a font keeps one
/// identity in every window.
#[non_exhaustive]
pub struct FrameServices<'a> {
    /// The host's source of monotonic time for this frame.
    pub clock: Option<&'a Clock>,
    /// The element table.
    pub types: &'a ElementTypes,
    /// The text engine.
    pub text: &'a mut dyn TextEngine,
    /// The host's accessibility connection, when it has one; the frame builds no accessibility tree
    /// without it.
    pub accessibility: Option<&'a mut dyn Accessibility>,
}

impl<'a> FrameServices<'a> {
    /// The services of a frame with no clock or accessibility connection.
    #[must_use]
    pub fn new(types: &'a ElementTypes, text: &'a mut dyn TextEngine) -> Self {
        Self {
            types,
            text,
            clock: None,
            accessibility: None,
        }
    }
}

impl Debug for FrameServices<'_> {
    /// Shows the element table and whether a connection is lent; neither the engine nor the
    /// connection need implement `Debug`.
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FrameServices")
            .field("types", &self.types)
            .field("clock", &self.clock)
            .field("accessibility", &self.accessibility.is_some())
            .finish_non_exhaustive()
    }
}

/// Draws one surface's frames.
///
/// It keeps the surface's layout results, recorded drawings and accessibility tree between frames,
/// so each frame redoes only what changed, and the last scene it presented, for a redraw the OS
/// asks for. Each surface has its own, since the caches drop what isn't under the root they last
/// worked on.
#[derive(Debug, Default)]
pub struct Pipeline {
    layout: LayoutManager,
    compositor: Compositor,
    access: AccessTree,
    stale: HashSet<NodeId>,
    last: Option<Scene>,
}

impl Pipeline {
    /// A pipeline that hasn't drawn yet.
    #[must_use]
    pub fn new() -> Pipeline {
        Pipeline::default()
    }

    /// Lays out `root`'s visual subtree in the surface's logical size, hands what changed in its
    /// accessibility tree to the host, and composes it.
    ///
    /// Layout measures only what changed; composition records only render-dirty nodes, the nodes
    /// layout resized since they were last recorded, including while hidden, and those whose layout
    /// result was set or dropped. On the `content` axes, which the surface's content sizes, layout
    /// offers `∞`, so the root takes its desired size there. Layout shapes text with `services`'
    /// engine. While `services` lends an accessibility connection on which a screen reader reads
    /// the surface, the pipeline's [`AccessTree`] builds the update and hands it over when it holds
    /// anything: the whole tree the first time and after
    /// [`request_full_accessibility`](Self::request_full_accessibility), otherwise only what
    /// changed.
    pub fn prepare(
        &mut self,
        tree: &mut UiTree,
        root: NodeId,
        surface: SurfaceId,
        info: &SurfaceInfo,
        services: &mut FrameServices<'_>,
        content: Axes,
    ) -> Frame {
        let fit = |sizes: bool, device: u32| {
            if sizes {
                f32::INFINITY
            } else {
                device as f32 / info.scale
            }
        };
        let available = Size::new(
            fit(content.width, info.size.width),
            fit(content.height, info.size.height),
        );
        let grid = PixelGrid {
            scale: info.scale,
            snap: true,
        };
        let (layout, elapsed) = timed(services.clock, || {
            self.layout.run(
                tree,
                services.types,
                root,
                available,
                grid,
                &mut *services.text,
            )
        });
        self.stale.extend(layout.resized);
        self.stale.extend(layout.results);
        self.stale
            .retain(|node| tree.is_within(TreeKind::Visual, *node, root));
        let elements = ElementNodes {
            types: services.types,
            layout: &self.layout,
        };
        if let Some(accessibility) = services.accessibility.as_deref_mut()
            && accessibility.is_active(surface)
            && let Some(update) = self
                .access
                .update(tree, root, &elements, &self.stale, info.scale)
        {
            accessibility.update(surface, update);
        }
        let mut nodes = PipelineNodes {
            elements,
            stale: &mut self.stale,
        };
        let (scene, record) = timed(services.clock, || {
            self.compositor.compose(tree, root, &mut nodes)
        });
        Frame {
            surface,
            size: info.size,
            scale: info.scale,
            scene,
            clock: services.clock.cloned(),
            stats: FrameStats {
                times: StageTimes {
                    layout: elapsed,
                    record,
                    render: Duration::ZERO,
                },
                measured: layout.measured,
                arranged: layout.arranged,
                recorded: self.compositor.recorded(),
                rendered: false,
            },
        }
    }

    /// Makes the next accessibility update the whole tree, as a screen reader that starts reading
    /// the surface needs.
    pub fn request_full_accessibility(&mut self) {
        self.access.request_full();
    }

    /// Measures `root`'s visual subtree in `available` without arranging it, as before its window
    /// opens or when its window's description is rebuilt, and returns the size it wants. The next
    /// [`prepare`](Pipeline::prepare) in the same available size answers from the cache.
    pub fn measure(
        &mut self,
        tree: &mut UiTree,
        root: NodeId,
        available: Size,
        services: &mut FrameServices<'_>,
    ) -> Size {
        self.layout
            .measure(tree, services.types, root, available, &mut *services.text)
    }

    /// Renders `frame` on `target` and, once it's drawn, keeps its scene for a later
    /// [`redraw`](Pipeline::redraw).
    ///
    /// # Errors
    ///
    /// Returns what the renderer returned when it fails.
    pub fn present(
        &mut self,
        renderer: &mut impl Renderer,
        frame: Frame,
        target: Target<'_>,
    ) -> Result<FrameStats, RenderError> {
        let Frame {
            surface,
            size,
            scale,
            scene,
            mut stats,
            clock,
        } = frame;
        let (result, elapsed) = timed(clock.as_ref(), || {
            renderer.render(
                &scene,
                SurfaceView {
                    id: surface,
                    size,
                    scale,
                    target,
                },
            )
        });
        result?;
        stats.times.render = elapsed.saturating_sub(renderer.waited());
        self.last = Some(scene);
        stats.rendered = true;
        Ok(stats)
    }

    /// Renders the last presented scene again, for a redraw the OS asked for with nothing changed,
    /// or returns `None` if nothing was presented yet.
    ///
    /// # Errors
    ///
    /// The inner result is what the renderer returned.
    pub fn redraw(
        &mut self,
        renderer: &mut impl Renderer,
        surface: SurfaceId,
        info: &SurfaceInfo,
        target: Target<'_>,
    ) -> Option<Result<FrameStats, RenderError>> {
        let scene = self.last.as_ref()?;
        let surface = SurfaceView {
            id: surface,
            size: info.size,
            scale: info.scale,
            target,
        };
        Some(renderer.render(scene, surface).map(|()| FrameStats {
            rendered: true,
            ..FrameStats::default()
        }))
    }
}

/// Composes the elements as [`ElementNodes`] does, and records again the nodes layout resized
/// since their last recording.
struct PipelineNodes<'a> {
    elements: ElementNodes<'a>,
    stale: &'a mut HashSet<NodeId>,
}

impl Nodes for PipelineNodes<'_> {
    fn layers(&self, tree: &UiTree, node: NodeId) -> Layers {
        self.elements.layers(tree, node)
    }

    fn record(&mut self, tree: &UiTree, node: NodeId, builder: &mut SceneBuilder) {
        self.stale.remove(&node);
        self.elements.record(tree, node, builder);
    }

    fn stale(&self, node: NodeId) -> bool {
        self.stale.contains(&node)
    }
}

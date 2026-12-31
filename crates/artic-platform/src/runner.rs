//! The frame pipeline's `AppHandler`: which host surface shows which `Surface`, when each one
//! draws, and what a frame runs.

use crate::{
    Accessibility, AppHandler, Axes, Error, FrameServices, FrameStats, Hooks, HostContext,
    HostEvent, LogicalSize, Pipeline, SurfaceInfo, SurfaceLoss, WakeClaim, Waker, WindowDesc,
};
use artic_core::dispatcher::{Dispatcher, WakeTaken};
use artic_core::reactive::flush_effects;
use artic_core::time::Clock;
use artic_core::tree::{NodeId, TreeKind, UiTree};
use artic_element::{
    Chrome, Desktop, ElementTypes, InputRouter, Lifecycle, Surface, TemplateLimits,
};
use artic_layout::geometry::Size;
use artic_layout::text::TextEngine;
use artic_render::{RenderError, Renderer, SurfaceId, Target, TargetKind};
use std::collections::HashSet;
use std::fmt::{self, Debug, Formatter};
use std::time::Duration;

/// The most passes one settle runs. Each pass drains, reconciles the surfaces and raises what the
/// pass before it caused, so reaching the cap means app code keeps changing the tree in reply to
/// its own changes. The runner then reports [`Error::Unsettled`] and leaves what is left to the
/// next host call. It is the value of the control templates' pass limit.
const PASSES: u32 = 64;

/// The most layouts one frame runs for the lifecycle handlers' writes. Each is an incremental
/// layout of the surface, so a chain of handlers that each add a node whose own `Loaded` adds
/// another shows eight levels in its first frame and the rest in the frames after. A deeper chain
/// on every frame is a feedback loop, which the runner reports as [`Error::Unsettled`].
const FRAME_ROUNDS: u32 = 8;

/// Drives a tree's frames from a host: it presents the open [`Surface`]s of the tree's
/// [`Application`](artic_element::Application), asks for a frame when something changed, and runs
/// each frame's stages.
///
/// Build it with the tree, a renderer, a text engine and the root node, an `Application` or a code
/// type of one, register hooks, and hand it to [`run`](crate::run()). After every call from the
/// host it reconciles the surfaces with the host: a surface opened is presented, one closed or
/// taken out of the tree is taken down, and one whose title, size or chrome changed is updated.
pub struct Runner<R> {
    tree: UiTree,
    renderer: R,
    services: Services,
    hooks: Hooks,
    application: NodeId,
    bound: Vec<Bound>,
    surfaces: Vec<NodeId>,
    checked: Option<u64>,
    spare: Vec<Spare>,
    lost: HashSet<NodeId>,
    departing: Vec<Bound>,
    lifecycle: Lifecycle,
    wake: Option<WakeClaim>,
}

/// The element table, text engine and host clock shared by the surface pipelines.
struct Services {
    clock: Clock,
    types: ElementTypes,
    text: Box<dyn TextEngine>,
}

impl Services {
    fn borrow(&mut self) -> FrameServices<'_> {
        FrameServices::new(&self.types, &mut *self.text, &self.clock)
    }
}

/// A `Surface` the host presents, and what the runner knows about it.
struct Bound {
    id: SurfaceId,
    node: NodeId,
    presentation: Presentation,
    info: Option<SurfaceInfo>,
    needs_frame: bool,
    suspended: bool,
    too_large: bool,
    pipeline: Pipeline,
    input: InputRouter,
}

impl Bound {
    /// Marks the surface as needing a frame and asks the host for one.
    fn mark(&mut self, cx: &mut dyn HostContext) {
        self.needs_frame = true;
        cx.request_frame(self.id);
    }
}

/// The place in `bound` of the surface `surface` names, unless it is suspended: the one that
/// takes input and frames.
fn live(bound: &[Bound], surface: SurfaceId) -> Option<usize> {
    bound
        .iter()
        .position(|bound| bound.id == surface && !bound.suspended)
}

/// How the host shows a bound surface: a window the runner opened, with the description it last
/// sent, or a host surface lent to it.
enum Presentation {
    Window { applied: WindowDesc },
    Lent,
}

impl Presentation {
    /// Whether the surface is a window the runner opened.
    fn is_window(&self) -> bool {
        matches!(self, Presentation::Window { .. })
    }

    /// The axes `root`'s window sizes to its content on: those its `Desktop.SizeToContent` names,
    /// or none for a lent surface, which fills the host surface.
    fn content(&self, tree: &UiTree, root: NodeId) -> Axes {
        match self {
            Presentation::Window { .. } => {
                Axes::from(tree.attached(root, Desktop::SIZE_TO_CONTENT))
            }
            Presentation::Lent => Axes::NONE,
        }
    }
}

/// A host surface no `Surface` holds yet, on a host without windows.
struct Spare {
    id: SurfaceId,
    info: Option<SurfaceInfo>,
}

/// A surface's `Desktop` settings, as one reconcile reads them.
struct Settings {
    width: Option<f32>,
    height: Option<f32>,
    content: Axes,
    chrome: Chrome,
}

impl Settings {
    /// Reads `node`'s settings, its own or inherited.
    fn of(tree: &UiTree, node: NodeId) -> Settings {
        Settings {
            width: tree.attached(node, Desktop::WIDTH),
            height: tree.attached(node, Desktop::HEIGHT),
            content: Axes::from(tree.attached(node, Desktop::SIZE_TO_CONTENT)),
            chrome: tree.attached(node, Desktop::CHROME),
        }
    }

    /// What the surface's content is measured in to size its window, or `None` when it sizes no
    /// axis: `∞` on the axes it sizes. On the others it's the set size while the host hasn't been
    /// sent it in `applied`, and otherwise `host`'s, the window's current logical size, so a window
    /// the user resized is measured as the frame lays it out; either falls back on the other.
    fn available(&self, host: Option<Size>, applied: LogicalSize) -> Option<Size> {
        let axis = |content: bool, set: Option<f32>, host: Option<f32>, applied: Option<f32>| {
            if content {
                f32::INFINITY
            } else if set == applied {
                host.or(set).unwrap_or(f32::INFINITY)
            } else {
                set.or(host).unwrap_or(f32::INFINITY)
            }
        };
        (self.content != Axes::NONE).then(|| {
            Size::new(
                axis(
                    self.content.width,
                    self.width,
                    host.map(|size| size.width),
                    applied.width,
                ),
                axis(
                    self.content.height,
                    self.height,
                    host.map(|size| size.height),
                    applied.height,
                ),
            )
        })
    }

    /// The window titled `title`, sized to `desired` on the axes its content sizes.
    fn desc(&self, title: String, desired: Option<Size>) -> WindowDesc {
        let axis = |content: bool, set: Option<f32>, desired: Option<f32>| {
            if content { desired } else { set }
        };
        WindowDesc {
            title,
            size: LogicalSize {
                width: axis(
                    self.content.width,
                    self.width,
                    desired.map(|size| size.width),
                ),
                height: axis(
                    self.content.height,
                    self.height,
                    desired.map(|size| size.height),
                ),
            },
            chrome: self.chrome,
            resizable: Axes {
                width: !self.content.width,
                height: !self.content.height,
            },
        }
    }
}

impl<R: Renderer> Runner<R> {
    /// A runner for `tree`, drawing with `renderer` the surfaces of `application`, the app's root,
    /// and shaping text with `text`, which every surface shares.
    ///
    /// # Panics
    ///
    /// Panics if `application` isn't a node of `tree`.
    #[must_use]
    #[track_caller]
    pub fn new(tree: UiTree, renderer: R, text: Box<dyn TextEngine>, application: NodeId) -> Self {
        assert!(
            tree.contains(application),
            "node {application:?} isn't in the tree"
        );
        Runner {
            tree,
            renderer,
            services: Services {
                clock: Clock::frozen(),
                types: ElementTypes::from_link_time(),
                text,
            },
            hooks: Hooks::default(),
            application,
            bound: Vec::new(),
            surfaces: Vec::new(),
            checked: None,
            spare: Vec::new(),
            lost: HashSet::new(),
            departing: Vec::new(),
            lifecycle: Lifecycle::new(application),
            wake: None,
        }
    }

    /// The application whose surfaces this runner presents.
    #[must_use]
    pub fn application(&self) -> NodeId {
        self.application
    }

    /// The hooks each frame runs.
    pub fn hooks(&mut self) -> &mut Hooks {
        &mut self.hooks
    }

    /// Gives the runner the wake hook `claim` holds, claimed before the app was built, so the
    /// runner hands it the host's waker when the loop starts instead of claiming the hook then.
    pub fn hold_wake(&mut self, claim: WakeClaim) {
        self.wake = Some(claim);
    }

    pub(crate) fn claim_wake(&mut self) -> Result<&WakeClaim, WakeTaken> {
        let claim = match self.wake.take() {
            Some(claim) => claim,
            None => WakeClaim::take()?,
        };
        Ok(self.wake.insert(claim))
    }

    fn drain() {
        loop {
            Dispatcher::run_pending();
            flush_effects();
            if Dispatcher::is_idle() {
                break;
            }
        }
    }

    fn mark_all(&mut self, cx: &mut dyn HostContext, except: Option<SurfaceId>) {
        for bound in self.bound.iter_mut().filter(|bound| !bound.suspended) {
            bound.needs_frame = true;
            if Some(bound.id) != except {
                cx.request_frame(bound.id);
            }
        }
    }

    /// Takes the bound surface at `index` out of the list and queues it in `departing`, with its
    /// router and pipeline, which its exits need. It raises nothing: the settle loop runs the
    /// exits of the surfaces that went (`end_inputs`). Every removal of a bound surface goes
    /// through here.
    fn unbind(&mut self, index: usize) {
        let bound = self.bound.remove(index);
        self.departing.push(bound);
    }

    /// Ends the hovers of the surfaces that stopped taking input, raising `PointerExited` on the
    /// elements their pointers were over: the queued surfaces that went, which it drops, and the
    /// suspended ones. The queue is taken first, so a handler that removes a surface lands in the
    /// next pass. Returns whether any router held a hover, that is whether app code may have run.
    fn end_inputs(&mut self) -> bool {
        let mut ended = false;
        for mut bound in std::mem::take(&mut self.departing) {
            let nodes = bound.pipeline.nodes(&self.services.types);
            ended |= bound.input.end_hovers(&mut self.tree, &nodes);
        }
        for bound in self
            .bound
            .iter_mut()
            .filter(|bound| bound.suspended && bound.input.is_hovering())
        {
            let nodes = bound.pipeline.nodes(&self.services.types);
            ended |= bound.input.end_hovers(&mut self.tree, &nodes);
        }
        ended
    }

    /// Settles what the host call changed: drains the dispatcher, runs the after-drain hooks,
    /// marks every surface for a pending write, and reconciles the surfaces with the host, then
    /// ends the hovers of the surfaces that stopped taking input and raises the lifecycle events
    /// of the links made. App code runs in those last two steps, so the loop goes round again, to
    /// drain what it did and reconcile what it changed, as long as a pass raised anything. The
    /// hooks run in the first pass only.
    ///
    /// The loop runs at most [`PASSES`] passes. When the last one still raised something, the
    /// runner reports [`Error::Unsettled`] once and returns, asking for no frame and posting no
    /// wake for what is left: the links it logged are raised by the next host call.
    fn settle(&mut self, cx: &mut dyn HostContext) {
        for pass in 0..PASSES {
            Self::drain();
            if pass == 0 {
                for hook in &mut self.hooks.after_drain {
                    hook(&mut self.tree);
                }
            }
            Self::drain();
            if self.tree.take_pending() {
                self.mark_all(cx, None);
            }
            self.reconcile(cx);
            let ended = self.end_inputs();
            let linked = self.lifecycle.structural(&mut self.tree);
            if !(ended || linked) {
                return;
            }
        }
        self.report(&Error::Unsettled { passes: PASSES });
    }

    fn reconcile(&mut self, cx: &mut dyn HostContext) {
        self.check_surfaces();
        let shown: Vec<NodeId> = self
            .surfaces
            .iter()
            .copied()
            .filter(|node| {
                self.tree
                    .get_as::<Surface>(*node)
                    .is_some_and(|surface| surface.is_open.get())
            })
            .collect();
        self.lost.retain(|node| shown.contains(node));
        let mut index = 0;
        while index < self.bound.len() {
            if shown.contains(&self.bound[index].node) {
                index += 1;
                continue;
            }
            let (presentation, id, info) = {
                let bound = &self.bound[index];
                (bound.presentation.is_window(), bound.id, bound.info)
            };
            self.unbind(index);
            match (presentation, cx.windows()) {
                (true, Some(windows)) => windows.close(id),
                _ => self.spare.push(Spare { id, info }),
            }
        }
        for index in 0..self.surfaces.len() {
            let node = self.surfaces[index];
            let settings = Settings::of(&self.tree, node);
            if !shown.contains(&node) || self.lost.contains(&node) {
                continue;
            }
            match self.bound.iter().position(|bound| bound.node == node) {
                Some(index) => self.update(cx, index, &settings),
                None => self.present(cx, node, &settings),
            }
        }
        if shown.iter().all(|node| self.lost.contains(node)) {
            cx.exit();
        }
    }

    fn present(&mut self, cx: &mut dyn HostContext, node: NodeId, settings: &Settings) {
        if let Some(windows) = cx.windows() {
            let mut pipeline = Pipeline::new();
            let desired = settings
                .available(None, LogicalSize::default())
                .map(|available| {
                    self.apply_templates(node);
                    pipeline.measure(&mut self.tree, node, available, &mut self.services.borrow())
                });
            let desc = settings.desc(self.title(node), desired);
            let id = windows.open(&desc);
            self.bound.push(Bound {
                id,
                node,
                presentation: Presentation::Window { applied: desc },
                info: None,
                needs_frame: true,
                suspended: false,
                too_large: false,
                pipeline,
                input: InputRouter::default(),
            });
        } else if !self.spare.is_empty() {
            let Spare { id, info } = self.spare.remove(0);
            self.bound.push(Bound {
                id,
                node,
                presentation: Presentation::Lent,
                info,
                needs_frame: true,
                suspended: false,
                too_large: false,
                pipeline: Pipeline::new(),
                input: InputRouter::default(),
            });
            if info.is_some() {
                cx.request_frame(id);
            }
        }
    }

    fn update(&mut self, cx: &mut dyn HostContext, index: usize, settings: &Settings) {
        let Some(windows) = cx.windows() else {
            return;
        };
        let node = self.bound[index].node;
        let title = self.title(node);
        let bound = &self.bound[index];
        let Presentation::Window { applied } = &bound.presentation else {
            return;
        };
        let host = bound.info.map(|info| {
            Size::new(
                info.size.width as f32 / info.scale,
                info.size.height as f32 / info.scale,
            )
        });
        let available = settings.available(host, applied.size);
        if available.is_some() {
            self.apply_templates(node);
        }
        let bound = &mut self.bound[index];
        let Presentation::Window { applied } = &mut bound.presentation else {
            return;
        };
        let desired = available.map(|available| {
            bound
                .pipeline
                .measure(&mut self.tree, node, available, &mut self.services.borrow())
        });
        let desc = settings.desc(title, desired);
        if *applied != desc {
            windows.update(bound.id, &desc);
            *applied = desc;
        }
    }

    fn run_before_layout(
        &mut self,
        cx: &mut dyn HostContext,
        surface: SurfaceId,
        root: NodeId,
        info: &SurfaceInfo,
        time: Duration,
    ) {
        Self::drain();
        for hook in &mut self.hooks.before_layout {
            hook(&mut self.tree, root, info, time);
        }
        self.apply_and_drain(root);
        self.mark_written(cx, surface);
    }

    /// Applies the templates under `root` and drains what that queued, as every stage that ran app
    /// code does before it reads what the code wrote.
    fn apply_and_drain(&mut self, root: NodeId) {
        self.apply_templates(root);
        Self::drain();
    }

    /// Marks every surface for what app code wrote, when the pending flag says it wrote anything.
    /// The surface being drawn keeps its mark as it was, so it is drawn with the writes and its next
    /// frame is not a full one.
    fn mark_written(&mut self, cx: &mut dyn HostContext, surface: SurfaceId) {
        if self.tree.take_pending() {
            self.mark_all(cx, Some(surface));
        }
    }

    /// Applies the templates under `root`, which the runner does before anything measures a
    /// surface, for a frame and to size a window to its content; the style pass will join here
    /// (#110). It does not drain: it also runs inside the reconcile, which walks the surfaces by
    /// index, so the effects it queues run in the next drain and its marks set the pending flag
    /// that already asks for a frame.
    fn apply_templates(&mut self, root: NodeId) {
        artic_element::apply_templates(
            &mut self.tree,
            &self.services.types,
            root,
            TemplateLimits::default(),
        );
    }

    /// Lays the surface at `index` out for a frame and raises what the layout calls for, and lays
    /// it out again while the handlers it ran changed the tree, at most [`FRAME_ROUNDS`] layouts.
    /// Returns whether the frame goes on: when a handler closed the window, took it out of the
    /// application or freed its root, nothing is composed.
    ///
    /// A layout whose events raised none, or whose handlers changed nothing, ends the rounds, so a
    /// frame whose events have no effect lays out once. After handlers that wrote, the runner
    /// drains, checks the surface again as `render` did before the rounds, applies the templates,
    /// drains again and marks every surface for the writes. The surface drawn keeps its mark as it was, since
    /// `draw` clears it once it composes, so what the handlers wrote is drawn now and the next
    /// frame is not a full one. At the cap the pending flag stays set for the settle, which asks
    /// for the frame that lays the last writes out.
    fn lay_out(
        &mut self,
        cx: &mut dyn HostContext,
        index: usize,
        root: NodeId,
        info: &SurfaceInfo,
    ) -> bool {
        let content = self.bound[index].presentation.content(&self.tree, root);
        for round in 1..=FRAME_ROUNDS {
            let bound = &mut self.bound[index];
            let stats = bound.pipeline.layout(
                &mut self.tree,
                root,
                info,
                &mut self.services.borrow(),
                content,
            );
            let before = (
                self.tree.dirty_generation(),
                self.tree.structure_generation(),
            );
            let nodes = bound.pipeline.nodes(&self.services.types);
            let raised = self
                .lifecycle
                .laid_out(&mut self.tree, root, &nodes, &stats.resized);
            if !raised {
                return true;
            }
            Self::drain();
            if !self.still_shown(root) {
                return false;
            }
            self.apply_and_drain(root);
            let after = (
                self.tree.dirty_generation(),
                self.tree.structure_generation(),
            );
            if after == before {
                return true;
            }
            if round < FRAME_ROUNDS {
                let surface = self.bound[index].id;
                self.mark_written(cx, surface);
            }
        }
        self.report(&Error::Unsettled {
            passes: FRAME_ROUNDS,
        });
        true
    }

    /// Whether `root` is still a surface of the application and open, after app code ran: checks
    /// the application's shape again when the structure changed, which panics on a shape that is
    /// broken.
    fn still_shown(&mut self, root: NodeId) -> bool {
        self.check_surfaces();
        let open = self
            .tree
            .get_as::<Surface>(root)
            .is_some_and(|surface| surface.is_open.get());
        self.surfaces.contains(&root) && open
    }

    fn draw(
        &mut self,
        index: usize,
        root: NodeId,
        info: &SurfaceInfo,
        target: Target<'_>,
        accessibility: Option<&mut dyn Accessibility>,
    ) -> Option<Result<FrameStats, RenderError>> {
        let bound = &mut self.bound[index];
        if !bound.needs_frame {
            return bound
                .pipeline
                .redraw(&mut self.renderer, bound.id, info, target);
        }
        bound.needs_frame = false;
        let mut services = self.services.borrow();
        services.accessibility = accessibility.map(|lent| lent as &mut dyn Accessibility);
        let frame = bound
            .pipeline
            .compose(&mut self.tree, root, bound.id, info, &mut services);
        Some(bound.pipeline.present(&mut self.renderer, frame, target))
    }

    fn after_frame(
        &mut self,
        cx: &mut dyn HostContext,
        index: usize,
        root: NodeId,
        drawn: Result<FrameStats, RenderError>,
    ) -> Option<Error> {
        let failure = match drawn {
            Ok(stats) => {
                self.bound[index].too_large = false;
                let bound = &mut self.bound[index];
                if let Some(info) = bound.info {
                    let nodes = bound.pipeline.nodes(&self.services.types);
                    bound
                        .input
                        .refresh(&mut self.tree, &nodes, root, info.scale);
                }
                for hook in &mut self.hooks.after_present {
                    hook(&self.tree, root, &stats);
                }
                None
            }
            Err(error) => self.failed(cx, index, error),
        };
        let wants = self
            .hooks
            .wants_frame
            .iter_mut()
            .fold(false, |wants, hook| hook() | wants);
        if wants && !self.bound[index].too_large {
            self.bound[index].mark(cx);
        }
        failure
    }

    fn check_surfaces(&mut self) {
        let generation = self.tree.structure_generation();
        if self.checked == Some(generation) {
            return;
        }
        let surfaces: Vec<NodeId> = self
            .tree
            .children(TreeKind::Logical, self.application)
            .collect();
        for node in &surfaces {
            assert!(
                self.tree.get_as::<Surface>(*node).is_some(),
                "the Application's child {node:?} isn't a Surface; an Application holds only Surfaces"
            );
            assert!(
                self.tree.parent(TreeKind::Visual, *node) == Some(self.application),
                "the Surface {node:?} isn't a visual child of the Application; each Surface is a logical and visual child of it, so no surface draws inside another"
            );
        }
        for root in &surfaces {
            let nested = self
                .tree
                .descendants(TreeKind::Visual, *root)
                .find(|node| self.tree.get_as::<Surface>(*node).is_some());
            if let Some(nested) = nested {
                panic!(
                    "the Surface {nested:?} is inside the Surface {root:?}; no surface draws inside another"
                );
            }
        }
        self.surfaces = surfaces;
        self.checked = Some(generation);
    }

    fn title(&self, node: NodeId) -> String {
        self.tree
            .get_as::<Surface>(node)
            .map(|surface| surface.title.get())
            .unwrap_or_default()
    }

    fn failed(
        &mut self,
        cx: &mut dyn HostContext,
        index: usize,
        error: RenderError,
    ) -> Option<Error> {
        match error {
            RenderError::SurfaceLost => {
                self.renderer.surface_lost(self.bound[index].id);
                self.bound[index].mark(cx);
                None
            }
            RenderError::SurfaceTooLarge { .. } => {
                if !std::mem::replace(&mut self.bound[index].too_large, true) {
                    self.report(&Error::Render(error));
                }
                None
            }
            error => Some(self.fail(cx, Error::Render(error))),
        }
    }

    fn fail(&mut self, cx: &mut dyn HostContext, error: Error) -> Error {
        self.report(&error);
        cx.exit();
        error
    }

    fn report(&mut self, error: &Error) {
        for hook in &mut self.hooks.on_error {
            hook(error);
        }
    }

    pub(crate) fn accepts(&self, kind: TargetKind) -> bool {
        self.renderer.accepts(kind)
    }

    pub(crate) fn render_frame(
        &mut self,
        cx: &mut dyn HostContext,
        surface: SurfaceId,
        target: Target<'_>,
        time: Duration,
    ) -> Option<Error> {
        let failure = self.render(cx, surface, target, time);
        self.settle(cx);
        failure
    }

    fn render(
        &mut self,
        cx: &mut dyn HostContext,
        surface: SurfaceId,
        target: Target<'_>,
        time: Duration,
    ) -> Option<Error> {
        let index = live(&self.bound, surface)?;
        let info = self.bound[index].info?;
        let root = self.bound[index].node;
        self.run_before_layout(cx, surface, root, &info, time);
        if !self.still_shown(root) {
            return None;
        }
        if self.bound[index].needs_frame && !self.lay_out(cx, index, root, &info) {
            return None;
        }
        let drawn = self.draw(index, root, &info, target, cx.accessibility())?;
        self.after_frame(cx, index, root, drawn)
    }
}

impl<R: Renderer> AppHandler for Runner<R> {
    fn started(&mut self, cx: &mut dyn HostContext, waker: Waker) {
        match self.claim_wake().map(|claim| claim.connect(waker)) {
            Ok(()) => {
                Dispatcher::set_clock(cx.clock());
                self.services.clock = cx.clock();
                self.renderer.set_clock(self.services.clock.clone());
                self.settle(cx);
            }
            Err(taken) => {
                self.fail(cx, Error::WakeTaken(taken));
            }
        }
    }

    fn woken(&mut self, cx: &mut dyn HostContext) {
        self.settle(cx);
    }

    fn idle(&mut self, cx: &mut dyn HostContext) -> Option<Duration> {
        Dispatcher::run_idle();
        self.settle(cx);
        if Dispatcher::has_background_work() {
            Some(Duration::ZERO)
        } else {
            Dispatcher::next_deadline()
        }
    }

    fn surface_changed(&mut self, cx: &mut dyn HostContext, surface: SurfaceId, info: SurfaceInfo) {
        if let Some(bound) = self.bound.iter_mut().find(|bound| bound.id == surface) {
            bound.info = Some(info);
            bound.suspended = false;
            bound.mark(cx);
        } else if let Some(spare) = self.spare.iter_mut().find(|spare| spare.id == surface) {
            spare.info = Some(info);
        } else {
            self.spare.push(Spare {
                id: surface,
                info: Some(info),
            });
        }
        self.settle(cx);
    }

    fn surface_lost(&mut self, cx: &mut dyn HostContext, surface: SurfaceId, loss: SurfaceLoss) {
        self.renderer.surface_lost(surface);
        let index = self.bound.iter().position(|bound| bound.id == surface);
        match (index, loss) {
            (Some(index), SurfaceLoss::Suspended) => self.bound[index].suspended = true,
            (Some(index), SurfaceLoss::Gone) => {
                self.lost.insert(self.bound[index].node);
                self.unbind(index);
            }
            (None, SurfaceLoss::Gone) => self.spare.retain(|spare| spare.id != surface),
            (None, SurfaceLoss::Suspended) => {}
        }
        self.settle(cx);
    }

    fn event(&mut self, cx: &mut dyn HostContext, event: HostEvent) {
        match event {
            HostEvent::CloseRequested { surface } => {
                if let Some(bound) = self.bound.iter().find(|bound| bound.id == surface)
                    && let Some(node) = self.tree.get_as::<Surface>(bound.node)
                {
                    node.is_open.set(false);
                }
            }
            HostEvent::AccessibilityRequested { surface } => {
                if let Some(bound) = self.bound.iter_mut().find(|bound| bound.id == surface) {
                    bound.pipeline.request_full_accessibility();
                    if !bound.suspended {
                        bound.mark(cx);
                    }
                }
            }
            HostEvent::Pointer { surface, pointer } => {
                if let Some(index) = live(&self.bound, surface)
                    && let Some(info) = self.bound[index].info
                {
                    let bound = &mut self.bound[index];
                    let nodes = bound.pipeline.nodes(&self.services.types);
                    bound
                        .input
                        .pointer(&mut self.tree, &nodes, bound.node, &pointer, info.scale);
                }
            }
            HostEvent::PointerWheel { surface, wheel } => {
                if let Some(index) = live(&self.bound, surface)
                    && let Some(info) = self.bound[index].info
                {
                    let bound = &mut self.bound[index];
                    let nodes = bound.pipeline.nodes(&self.services.types);
                    bound
                        .input
                        .wheel(&mut self.tree, &nodes, bound.node, &wheel, info.scale);
                }
            }
            HostEvent::Key { surface, key } => {
                if let Some(index) = live(&self.bound, surface) {
                    let bound = &mut self.bound[index];
                    bound
                        .input
                        .key(&mut self.tree, &self.services.types, bound.node, &key);
                }
            }
            HostEvent::TextInput { surface, text } => {
                if let Some(index) = live(&self.bound, surface) {
                    let bound = &mut self.bound[index];
                    bound
                        .input
                        .text(&mut self.tree, &self.services.types, bound.node, &text);
                }
            }
            HostEvent::Suspended | HostEvent::Resumed => {}
        }
        self.settle(cx);
    }

    fn frame(
        &mut self,
        cx: &mut dyn HostContext,
        surface: SurfaceId,
        target: Target<'_>,
        time: Duration,
    ) {
        self.render_frame(cx, surface, target, time);
    }
}

impl<R> Debug for Runner<R> {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Runner")
            .field("surfaces", &self.bound.len())
            .field("hooks", &self.hooks)
            .finish_non_exhaustive()
    }
}

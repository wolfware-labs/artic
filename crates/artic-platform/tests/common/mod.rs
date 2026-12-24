// Elements, a renderer, a host context and accesskit ids shared by the pipeline, runner and
// accessibility tests.
#![allow(dead_code, reason = "each test binary uses part of it")]

use accesskit::TreeUpdate;
use artic_core::Object;
use artic_core::property::{Affects, Inheritance, Property, PropertyKey, PropertyVisitor};
use artic_core::tree::{NodeId, TreeKind, UiTree};
use artic_element::{AccessCx, Application, Element, RenderCx, Surface};
use artic_layout::geometry::{Rect, Size, Transform};
use artic_layout::text::{
    FontFamily, GlyphRun, Line, Paragraph, ParagraphStyle, StyledText, TextEngine, TextLimits,
    TextStyle,
};
use artic_layout::{ArrangeCx, Layoutable, MeasureCx};
use artic_platform::{
    Accessibility, Clock, Code, DisplayId, HostContext, Key, KeyState, KeyValue, Modifiers, Runner,
    SurfaceInfo, Waker, WindowDesc, Windows,
};
use artic_render::{
    Color, Layers, PhysicalSize, PixelBuffer, PixelFormat, RenderError, Renderer, Scene,
    SceneBuilder, SurfaceId, SurfaceView, Target, TargetKind,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

static VISIBLE: PropertyKey<bool> = PropertyKey::new("Visible", Affects::RENDER, Inheritance::None);
static HEIGHT: PropertyKey<f32> = PropertyKey::new("Height", Affects::LAYOUT, Inheritance::None);
static COLOR: PropertyKey<u32> = PropertyKey::new("Color", Affects::RENDER, Inheritance::None);
static TURN: PropertyKey<bool> = PropertyKey::new("Turn", Affects::RENDER, Inheritance::None);
static TEXT: PropertyKey<String> = PropertyKey::new("Text", Affects::LAYOUT, Inheritance::None);

/// Stacks its children from top to bottom, each as wide as itself; draws nothing.
#[derive(Debug)]
pub struct Column {
    visible: Property<bool>,
}

impl Object for Column {
    fn visit_properties(&self, visitor: &mut PropertyVisitor<'_>) {
        visitor.visit(&self.visible);
    }
}

impl Layoutable for Column {
    fn measure(&self, cx: &mut MeasureCx<'_>, available: Size) -> Size {
        let children: Vec<NodeId> = cx.children().collect();
        children.iter().fold(Size::ZERO, |total, child| {
            let size = cx.measure(*child, Size::new(available.width, f32::INFINITY));
            Size::new(total.width.max(size.width), total.height + size.height)
        })
    }

    fn arrange(&self, cx: &mut ArrangeCx<'_>, rect: Rect) {
        let children: Vec<NodeId> = cx.children().collect();
        let mut y = 0.0;
        for child in children {
            let height = cx.desired(child).height;
            cx.arrange(child, Rect::new(0.0, y, rect.width, height));
            y += height;
        }
    }
}

impl Element for Column {
    fn render(&self, _cx: &mut RenderCx<'_>, _scene: &mut SceneBuilder) {}

    fn accessibility(&self, _cx: &AccessCx<'_>) -> accesskit::Node {
        accesskit::Node::new(accesskit::Role::GenericContainer)
    }

    fn layers(&self, _size: Size) -> Layers {
        Layers {
            visible: self.visible.get(),
            ..Layers::default()
        }
    }
}

artic_element::element_type!(Column);

/// A block `height` tall that fills its box with `color`, turned by a scale of 2 when `turn` is
/// set.
#[derive(Debug)]
pub struct Leaf {
    height: Property<f32>,
    color: Property<u32>,
    turn: Property<bool>,
    pub seen: Cell<Option<Size>>,
    pub collapsed: Cell<bool>,
}

impl Object for Leaf {
    fn visit_properties(&self, visitor: &mut PropertyVisitor<'_>) {
        visitor.visit(&self.height);
        visitor.visit(&self.color);
        visitor.visit(&self.turn);
    }
}

impl Layoutable for Leaf {
    fn measure(&self, _cx: &mut MeasureCx<'_>, _available: Size) -> Size {
        Size::new(10.0, self.height.get())
    }

    fn arrange(&self, _cx: &mut ArrangeCx<'_>, _rect: Rect) {}

    fn collapsed(&self) -> bool {
        self.collapsed.get()
    }
}

impl Element for Leaf {
    fn render(&self, cx: &mut RenderCx<'_>, scene: &mut SceneBuilder) {
        self.seen.set(Some(cx.size()));
        let color = self.color.get();
        let [_, r, g, b] = color.to_be_bytes();
        scene.fill(Rect::from_size(cx.size()), Color::rgb(r, g, b));
    }

    fn accessibility(&self, _cx: &AccessCx<'_>) -> accesskit::Node {
        accesskit::Node::new(accesskit::Role::GenericContainer)
    }

    fn layers(&self, _size: Size) -> Layers {
        Layers {
            transform: self.turn.get().then(|| Transform::scale(2.0, 2.0)),
            ..Layers::default()
        }
    }
}

artic_element::element_type!(Leaf);

/// Text-like content of a fixed area. `Down` is as wide as offered, up to 100, and as tall as its
/// area needs at that width, as lines wrap; `Across` is the same turned, as columns of vertical
/// text wrap.
#[derive(Debug)]
pub enum Wrap {
    Down,
    Across,
}

impl Object for Wrap {
    fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
}

impl Layoutable for Wrap {
    fn measure(&self, _cx: &mut MeasureCx<'_>, available: Size) -> Size {
        match self {
            Wrap::Down => {
                let width = available.width.min(100.0);
                Size::new(width, 1000.0 / width)
            }
            Wrap::Across => {
                let height = available.height.min(100.0);
                Size::new(1000.0 / height, height)
            }
        }
    }

    fn arrange(&self, _cx: &mut ArrangeCx<'_>, _rect: Rect) {}
}

impl Element for Wrap {
    fn render(&self, _cx: &mut RenderCx<'_>, _scene: &mut SceneBuilder) {}

    fn accessibility(&self, _cx: &AccessCx<'_>) -> accesskit::Node {
        accesskit::Node::new(accesskit::Role::GenericContainer)
    }
}

artic_element::element_type!(Wrap);

/// A leaf's id and the properties a test changes.
#[derive(Debug, Clone, Copy)]
pub struct LeafHandles {
    pub id: NodeId,
    pub height: Property<f32>,
    pub color: Property<u32>,
    pub turn: Property<bool>,
}

/// Allocates a visible panel holding `children`, and returns it with its visibility.
pub fn column(tree: &mut UiTree, children: &[NodeId]) -> (NodeId, Property<bool>) {
    let visible = Property::new(&VISIBLE, true);
    let id = tree.alloc(Box::new(Column { visible }));
    for child in children {
        tree.add_child(TreeKind::Visual, id, *child);
    }
    (id, visible)
}

/// Allocates a black leaf `height` tall.
pub fn leaf(tree: &mut UiTree, height: f32) -> LeafHandles {
    let (height, color, turn) = (
        Property::new(&HEIGHT, height),
        Property::new(&COLOR, 0),
        Property::new(&TURN, false),
    );
    let id = tree.alloc(Box::new(Leaf {
        height,
        color,
        turn,
        seen: Cell::new(None),
        collapsed: Cell::new(false),
    }));
    LeafHandles {
        id,
        height,
        color,
        turn,
    }
}

/// A renderer for pixel buffers that counts renders and lost surfaces, and fails once on demand.
#[derive(Debug, Clone, Default)]
pub struct Counter {
    pub clocks: Rc<RefCell<Vec<Clock>>>,
    pub rendered: Rc<Cell<u32>>,
    pub lost: Rc<RefCell<Vec<SurfaceId>>>,
    pub fail: Rc<RefCell<Option<RenderError>>>,
}

impl Renderer for Counter {
    fn set_clock(&mut self, clock: Clock) {
        self.clocks.borrow_mut().push(clock);
    }

    fn accepts(&self, kind: TargetKind) -> bool {
        kind == TargetKind::Pixels
    }

    fn render(&mut self, _scene: &Scene, _surface: SurfaceView<'_>) -> Result<(), RenderError> {
        if let Some(error) = self.fail.borrow_mut().take() {
            return Err(error);
        }
        self.rendered.set(self.rendered.get() + 1);
        Ok(())
    }

    fn surface_lost(&mut self, surface: SurfaceId) {
        self.lost.borrow_mut().push(surface);
    }
}

/// A host context that logs what the runner asks for and opens windows numbered from 1. A screen
/// reader reads the surfaces in `reading`, and the accessibility updates it is handed are kept.
#[derive(Debug)]
pub struct Context {
    pub clock: Clock,
    pub frames: Vec<SurfaceId>,
    pub exited: bool,
    pub opened: Vec<WindowDesc>,
    pub updated: Vec<(SurfaceId, WindowDesc)>,
    pub closed: Vec<SurfaceId>,
    pub windowless: bool,
    pub reading: Vec<SurfaceId>,
    pub accessibility_updates: Vec<(SurfaceId, TreeUpdate)>,
}

impl Default for Context {
    fn default() -> Self {
        Self {
            clock: Clock::frozen(),
            frames: Vec::new(),
            exited: false,
            opened: Vec::new(),
            updated: Vec::new(),
            closed: Vec::new(),
            windowless: false,
            reading: Vec::new(),
            accessibility_updates: Vec::new(),
        }
    }
}

impl Context {
    /// Forgets the frames asked for and the accessibility updates handed over so far.
    pub fn clear(&mut self) {
        self.frames.clear();
        self.accessibility_updates.clear();
    }
}

impl HostContext for Context {
    fn request_frame(&mut self, surface: SurfaceId) {
        self.frames.push(surface);
    }

    fn exit(&mut self) {
        self.exited = true;
    }

    fn clock(&self) -> Clock {
        self.clock.clone()
    }

    fn windows(&mut self) -> Option<&mut dyn Windows> {
        if self.windowless { None } else { Some(self) }
    }

    fn accessibility(&mut self) -> Option<&mut dyn Accessibility> {
        Some(self)
    }
}

impl Accessibility for Context {
    fn is_active(&self, surface: SurfaceId) -> bool {
        self.reading.contains(&surface)
    }

    fn update(&mut self, surface: SurfaceId, update: TreeUpdate) {
        self.accessibility_updates.push((surface, update));
    }
}

impl Windows for Context {
    fn open(&mut self, desc: &WindowDesc) -> SurfaceId {
        self.opened.push(desc.clone());
        SurfaceId::new(self.opened.len() as u64)
    }

    fn update(&mut self, surface: SurfaceId, desc: &WindowDesc) {
        self.updated.push((surface, desc.clone()));
    }

    fn close(&mut self, surface: SurfaceId) {
        self.closed.push(surface);
    }
}

/// Allocates an Application holding one Surface per `(title, content)`, each showing its content,
/// and returns the application and the surfaces in order.
pub fn application(tree: &mut UiTree, surfaces: &[(&str, NodeId)]) -> (NodeId, Vec<NodeId>) {
    let application = tree.alloc(Box::new(Application::default()));
    let nodes = surfaces
        .iter()
        .map(|(title, content)| {
            let surface = Surface::default();
            surface.title.set((*title).to_owned());
            let node = tree.alloc(Box::new(surface));
            for kind in TreeKind::ALL {
                tree.add_child(kind, application, node);
                tree.add_child(kind, node, *content);
            }
            node
        })
        .collect();
    (application, nodes)
}

/// A runner over a one-window tree drawing with `renderer`.
pub fn one_window(renderer: Counter) -> Runner<Counter> {
    one_window_with(renderer, |_, _| {})
}

/// Like [`one_window`], after `prepare` changed the tree that holds the window's surface, the
/// second argument, to subscribe handlers, for example.
pub fn one_window_with(
    renderer: Counter,
    prepare: impl FnOnce(&mut UiTree, NodeId),
) -> Runner<Counter> {
    let mut tree = UiTree::new();
    let (root, _) = column(&mut tree, &[]);
    let (application, surfaces) = application(&mut tree, &[("main", root)]);
    prepare(&mut tree, surfaces[0]);
    Runner::new(tree, renderer, Box::new(engine()), application)
}

/// A runner over a tree with `count` windows, each showing one leaf, drawing with `renderer`,
/// after `prepare` changed the tree, to subscribe handlers, for example. `prepare` gets the
/// windows' surfaces and their leaves, in order.
pub fn windows_with(
    renderer: Counter,
    count: usize,
    prepare: impl FnOnce(&mut UiTree, &[NodeId], &[LeafHandles]),
) -> Runner<Counter> {
    let mut tree = UiTree::new();
    let leaves: Vec<LeafHandles> = (0..count).map(|_| leaf(&mut tree, 20.0)).collect();
    let roots: Vec<(NodeId, String)> = leaves
        .iter()
        .enumerate()
        .map(|(number, leaf)| (column(&mut tree, &[leaf.id]).0, format!("window {number}")))
        .collect();
    let contents: Vec<(&str, NodeId)> = roots
        .iter()
        .map(|(root, title)| (title.as_str(), *root))
        .collect();
    let (application, surfaces) = application(&mut tree, &contents);
    prepare(&mut tree, &surfaces, &leaves);
    Runner::new(tree, renderer, Box::new(engine()), application)
}

/// The raw event of the `a` key going down.
pub fn key_a() -> Key {
    Key {
        logical: KeyValue::Character("a".into()),
        physical: Code::KeyA,
        state: KeyState::Down,
        repeat: false,
        modifiers: Modifiers::default(),
    }
}

/// Adds an after-drain hook to `runner` and returns how many times it ran.
pub fn count_after_drain(runner: &mut Runner<Counter>) -> Rc<Cell<u64>> {
    let runs = Rc::new(Cell::new(0));
    let hook_runs = Rc::clone(&runs);
    runner
        .hooks()
        .after_drain(move |_| hook_runs.set(hook_runs.get() + 1));
    runs
}

/// A waker that counts its wakes in `wakes`.
pub fn counting(wakes: &Arc<AtomicUsize>) -> Waker {
    let wakes = Arc::clone(wakes);
    Waker::new(move || {
        wakes.fetch_add(1, Ordering::Relaxed);
    })
}

/// The Surface element of `node`.
pub fn surface(tree: &UiTree, node: NodeId) -> &Surface {
    tree.get_as::<Surface>(node).expect("a Surface")
}

/// A surface `width` by `height` device pixels at `scale`.
pub fn info(width: u32, height: u32, scale: f32) -> SurfaceInfo {
    SurfaceInfo {
        size: PhysicalSize { width, height },
        scale,
        display: DisplayId::new(1),
        refresh_rate: Some(60.0),
    }
}

/// A 64 by 64 RGBA buffer.
pub fn pixels() -> Vec<u8> {
    vec![0; 64 * 64 * 4]
}

/// `pixels` as a frame target.
pub fn target(pixels: &mut [u8]) -> Target<'_> {
    Target::Pixels(PixelBuffer {
        data: pixels,
        stride: 64 * 4,
        format: PixelFormat::Rgba8,
    })
}

/// Sets `property`, for hooks that capture a property handle.
pub fn set_color(property: Property<u32>, color: u32) {
    property.set(color);
}

/// Sets a panel's visibility, for hooks that capture the handle `column` returns.
pub fn set_visible(property: Property<bool>, visible: bool) {
    property.set(visible);
}

/// The text engine the pipeline and runner tests shape with: only the test font.
pub fn engine() -> artic_text::Engine {
    artic_text::Engine::with_fonts([artic_test_fonts::REGULAR])
}

/// A text engine that shares, with every clone, the list of text it was asked to shape, and
/// answers with a paragraph with no lines or glyphs, 8 wide per character and 16 tall.
#[derive(Debug, Clone, Default)]
pub struct Recorder {
    pub asked: Rc<RefCell<Vec<String>>>,
}

impl TextEngine for Recorder {
    fn paragraph(
        &mut self,
        text: &StyledText,
        _paragraph: &ParagraphStyle,
        _limits: TextLimits,
    ) -> Paragraph {
        self.asked.borrow_mut().push(text.text().to_owned());
        let size = Size::new(8.0 * text.text().chars().count() as f32, 16.0);
        Paragraph::new(size, Vec::<Line>::new(), Vec::<GlyphRun>::new())
    }
}

/// A line of text, as wide and tall as the paragraph the engine makes of it, which it keeps as its
/// layout result and notes the size of when it draws. Its accessibility node is a label with the
/// text as its value.
#[derive(Debug)]
pub struct Label {
    text: Property<String>,
    pub drawn: Cell<Option<Size>>,
}

impl Object for Label {
    fn visit_properties(&self, visitor: &mut PropertyVisitor<'_>) {
        visitor.visit(&self.text);
    }
}

impl Layoutable for Label {
    fn measure(&self, cx: &mut MeasureCx<'_>, _available: Size) -> Size {
        let text = StyledText::plain(self.text.get(), TextStyle::new(FontFamily::default(), 16.0));
        let paragraph = cx
            .text()
            .paragraph(&text, &ParagraphStyle::default(), TextLimits::NONE);
        let size = paragraph.size();
        cx.set_measured(paragraph);
        size
    }

    fn arrange(&self, _cx: &mut ArrangeCx<'_>, _rect: Rect) {}
}

impl Element for Label {
    fn render(&self, cx: &mut RenderCx<'_>, _scene: &mut SceneBuilder) {
        self.drawn
            .set(cx.layout_result::<Paragraph>().map(Paragraph::size));
    }

    fn accessibility(&self, _cx: &AccessCx<'_>) -> accesskit::Node {
        let mut node = accesskit::Node::new(accesskit::Role::Label);
        node.set_value(self.text.get());
        node
    }
}

artic_element::element_type!(Label);

/// Allocates a label showing `text`, and returns it with its text.
pub fn label(tree: &mut UiTree, text: &str) -> (NodeId, Property<String>) {
    let text = Property::new(&TEXT, text.to_owned());
    let id = tree.alloc(Box::new(Label {
        text,
        drawn: Cell::new(None),
    }));
    (id, text)
}

/// The accesskit id of `node`, written out rather than taken from the pass.
pub fn id(node: NodeId) -> accesskit::NodeId {
    accesskit::NodeId(node.to_bits())
}

/// The ids of the nodes `update` sends, sorted.
pub fn sent(update: &TreeUpdate) -> Vec<accesskit::NodeId> {
    let mut ids: Vec<_> = update.nodes.iter().map(|(id, _)| *id).collect();
    ids.sort();
    ids
}

/// The accesskit ids of `nodes`, sorted, to compare with [`sent`].
pub fn ids(nodes: &[NodeId]) -> Vec<accesskit::NodeId> {
    let mut ids: Vec<_> = nodes.iter().copied().map(id).collect();
    ids.sort();
    ids
}

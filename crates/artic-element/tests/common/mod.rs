#![allow(dead_code, reason = "each test binary uses part of it")]

use artic_core::Object;
use artic_core::input::{
    Modifiers, PhysicalPoint, Pointer, PointerButtons, PointerId, PointerKind, PointerPhase,
    PointerWheel, WheelDelta,
};
use artic_core::property::PropertyVisitor;
use artic_core::tree::{NodeId, UiTree};
use artic_element::{
    AccessCx, Children, Element, ElementImpl, ElementNodes, ElementTypes, EventCx, Handled,
    HitTestCx, HitTestResult, InputEvent, InputRouter, Lifecycle, RenderCx, RoutedEvent,
};
use artic_layout::geometry::{Point, Rect, Size};
use artic_layout::{ArrangeCx, LayoutManager, LayoutStats, Layoutable, MeasureCx, PixelGrid};
use artic_macros::element;
use artic_render::{SceneBuilder, Shape};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// A parent whose children share its entire box.
#[element]
#[derive(Debug)]
pub struct Board;

impl ElementImpl for Board {}

/// A parent that clips its children to a shape.
#[element]
#[derive(Debug)]
pub struct Clipped {
    shape: Option<Shape>,
}

impl Clipped {
    /// Clips descendants to `shape` in the parent's coordinates.
    pub fn to(shape: impl Into<Shape>) -> Self {
        Self {
            shape: Some(shape.into()),
            ..Self::default()
        }
    }
}

impl ElementImpl for Clipped {
    fn clip(&self, _size: Size) -> Option<Shape> {
        self.shape.clone()
    }
}

/// A leaf that counts each test, including misses.
#[derive(Debug, Default)]
pub struct Counted {
    /// How many times hit_test ran.
    pub calls: Cell<u32>,
    /// Whether every call hits, even for a point outside the leaf.
    everywhere: bool,
}

impl Counted {
    /// Creates a leaf that accepts every point it receives.
    #[must_use]
    pub fn everywhere() -> Self {
        Self {
            everywhere: true,
            ..Self::default()
        }
    }
}

impl Object for Counted {
    fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
}

impl Layoutable for Counted {
    fn measure(&self, _cx: &mut MeasureCx<'_>, available: Size) -> Size {
        available
    }

    fn arrange(&self, _cx: &mut ArrangeCx<'_>, _rect: Rect) {}
}

impl Element for Counted {
    fn render(&self, _cx: &mut RenderCx<'_>, _scene: &mut SceneBuilder) {}

    fn hit_test(&self, cx: &HitTestCx<'_>, point: Point) -> HitTestResult {
        self.calls.set(self.calls.get() + 1);
        if self.everywhere {
            HitTestResult::Hit
        } else {
            cx.bounds_test(point)
        }
    }

    fn accessibility(&self, _cx: &AccessCx<'_>) -> accesskit::Node {
        accesskit::Node::new(accesskit::Role::GenericContainer)
    }
}

artic_element::element_type!(Counted);

pub mod key;

/// What the elements and handlers of a test wrote, in order.
pub type Log = Rc<RefCell<Vec<String>>>;

/// A leaf that writes `"<name> on_event <variant> from <source>"` to a log for each input event it
/// receives, naming the variant of the event and, in `Debug` form, the node it was raised on, and
/// handles the event when asked to.
#[element]
#[derive(Debug)]
pub struct Reacting {
    log: Log,
    name: &'static str,
    handles: bool,
}

impl Reacting {
    /// A leaf called `name` that writes to `log`, and handles each event if `handles` is true.
    pub fn named(log: &Log, name: &'static str, handles: bool) -> Self {
        Self {
            log: Rc::clone(log),
            name,
            handles,
            ..Self::default()
        }
    }
}

impl ElementImpl for Reacting {
    fn on_event(&mut self, cx: &mut EventCx<'_>, event: &InputEvent<'_>) -> Handled {
        self.log.borrow_mut().push(format!(
            "{} on_event {} from {:?}",
            self.name,
            variant(event),
            cx.source()
        ));
        if self.handles {
            Handled::Yes
        } else {
            Handled::No
        }
    }
}

/// The name of the variant `event` is, for a log line. A variant added later reads "Other".
pub fn variant(event: &InputEvent<'_>) -> &'static str {
    match event {
        InputEvent::PointerPressed(_) => "PointerPressed",
        InputEvent::PointerReleased(_) => "PointerReleased",
        InputEvent::PointerMoved(_) => "PointerMoved",
        InputEvent::PointerWheel(_) => "PointerWheel",
        InputEvent::PointerEntered(_) => "PointerEntered",
        InputEvent::PointerExited(_) => "PointerExited",
        InputEvent::KeyDown(_) => "KeyDown",
        InputEvent::KeyUp(_) => "KeyUp",
        InputEvent::TextInput(_) => "TextInput",
        _ => "Other",
    }
}

/// A mouse event of `phase` at the physical point `x`, `y`.
pub fn mouse(phase: PointerPhase, x: f32, y: f32) -> Pointer {
    Pointer {
        id: PointerId::MOUSE,
        kind: PointerKind::Mouse,
        phase,
        position: PhysicalPoint { x, y },
        buttons: PointerButtons::default(),
        pressure: None,
        tilt: None,
        modifiers: Modifiers::default(),
    }
}

/// A count shared by the nodes and handlers of one case.
pub type Calls = Rc<Cell<usize>>;

/// Subscribes a handler on `node` that appends `text` to `log` and leaves the event unhandled.
pub fn note<A: 'static>(
    log: &Log,
    tree: &mut UiTree,
    event: &'static RoutedEvent<A>,
    node: NodeId,
    text: impl Into<String>,
) {
    let (log, text) = (Rc::clone(log), text.into());
    event.subscribe(tree, node, move |_, _| {
        log.borrow_mut().push(text.clone());
        Handled::No
    });
}

/// Subscribes a handler on each of `nodes` that counts the calls of `event` into `calls`.
pub fn listen<A: 'static>(
    ui: &mut Fixture,
    nodes: &[NodeId],
    event: &'static RoutedEvent<A>,
    calls: &Calls,
) {
    for &node in nodes {
        let calls = Rc::clone(calls);
        event.subscribe(&mut ui.tree, node, move |_, _| {
            calls.set(calls.get() + 1);
            Handled::No
        });
    }
}

/// A visual tree, its layout, the router that sends it input and the lifecycle pass that raises
/// what the links and the layout report. The root is the node the tree counts as attached.
pub struct Fixture {
    pub tree: UiTree,
    pub root: NodeId,
    layout: LayoutManager,
    types: ElementTypes,
    router: InputRouter,
    lifecycle: Lifecycle,
}

impl Fixture {
    /// Adds a child to both trees before the next layout run.
    pub fn add(&mut self, parent: NodeId, element: impl Object) -> NodeId {
        let node = self.tree.alloc(Box::new(element));
        Children::add(&mut self.tree, parent, node);
        node
    }

    /// Lays out the current tree without snapping fractional offsets, then raises the lifecycle
    /// events the layout and the links since the last pass call for.
    pub fn run(&mut self, size: Size) -> LayoutStats {
        self.run_under(self.root, size)
    }

    /// Lays out the tree below `root` as `run` does, as one surface of a larger tree.
    pub fn run_under(&mut self, root: NodeId, size: Size) -> LayoutStats {
        let stats = self.lay_out_under(root, size);
        self.raise_under(root, &stats);
        stats
    }

    /// Lays out the tree below `root` and raises nothing, so a bench can time the events apart.
    pub fn lay_out_under(&mut self, root: NodeId, size: Size) -> LayoutStats {
        self.layout.run(
            &mut self.tree,
            &self.types,
            root,
            size,
            PixelGrid {
                scale: 1.0,
                snap: false,
            },
            &mut artic_text::Engine::without_fonts(),
        )
    }

    /// Raises the lifecycle events that a layout of `root` which reported `stats` calls for, and
    /// returns whether it raised any.
    pub fn raise_under(&mut self, root: NodeId, stats: &LayoutStats) -> bool {
        let nodes = ElementNodes {
            types: &self.types,
            layout: &self.layout,
        };
        self.lifecycle
            .laid_out(&mut self.tree, root, &nodes, &stats.resized)
    }

    /// Raises the attach, detach and unload events the links since the last pass call for, with no
    /// layout, and returns whether it raised any.
    pub fn structural(&mut self) -> bool {
        self.lifecycle.structural(&mut self.tree)
    }

    /// Sends the router a mouse event of `phase` at the physical point `x`, `y`, at scale 1.
    pub fn router_pointer(&mut self, phase: PointerPhase, x: f32, y: f32) -> Handled {
        self.router_event(mouse(phase, x, y))
    }

    /// Sends the router `pointer` at scale 1.
    pub fn router_event(&mut self, pointer: Pointer) -> Handled {
        self.router_event_at(pointer, 1.0)
    }

    /// Sends the router `pointer` at `scale`.
    pub fn router_event_at(&mut self, pointer: Pointer, scale: f32) -> Handled {
        let nodes = ElementNodes {
            types: &self.types,
            layout: &self.layout,
        };
        self.router
            .pointer(&mut self.tree, &nodes, self.root, &pointer, scale)
    }

    /// Tells the router its surface is lost, so every hover ends, and returns whether it exited
    /// anything.
    pub fn router_end_hovers(&mut self) -> bool {
        let nodes = ElementNodes {
            types: &self.types,
            layout: &self.layout,
        };
        self.router.end_hovers(&mut self.tree, &nodes)
    }

    /// Whether the router holds a pointer that is over an element.
    pub fn router_is_hovering(&self) -> bool {
        self.router.is_hovering()
    }

    /// Tells the router a frame was drawn at `scale`, so it checks what each pointer is over.
    pub fn router_refresh(&mut self, scale: f32) {
        let nodes = ElementNodes {
            types: &self.types,
            layout: &self.layout,
        };
        self.router
            .refresh(&mut self.tree, &nodes, self.root, scale);
    }

    /// Sends the router one line of wheel at the physical point `x`, `y`, at scale 1.
    pub fn router_wheel(&mut self, x: f32, y: f32) -> Handled {
        let nodes = ElementNodes {
            types: &self.types,
            layout: &self.layout,
        };
        let wheel = PointerWheel {
            delta: WheelDelta::Lines { x: 0.0, y: 1.0 },
            position: PhysicalPoint { x, y },
            modifiers: Modifiers::default(),
        };
        self.router
            .wheel(&mut self.tree, &nodes, self.root, &wheel, 1.0)
    }

    /// Reads nodes with the same type table and layout used for this tree.
    pub fn nodes(&self) -> ElementNodes<'_> {
        ElementNodes {
            types: &self.types,
            layout: &self.layout,
        }
    }
}

/// Lays out a tree with a single root.
pub fn laid_out(root: impl Object, size: Size) -> Fixture {
    let mut tree = UiTree::new();
    let root = tree.alloc(Box::new(root));
    let mut fixture = Fixture {
        tree,
        root,
        layout: LayoutManager::default(),
        types: ElementTypes::from_link_time(),
        router: InputRouter::default(),
        lifecycle: Lifecycle::new(root),
    };
    fixture.run(size);
    fixture
}

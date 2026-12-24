//! The routed events raised for input, and the arguments their handlers receive.
//!
//! An input event comes as a `Preview*` event that tunnels from the surface root to the element
//! it is for, then the event itself, which bubbles back; both run over one route
//! ([`RoutedEvent::raise_with_preview`]), so a preview handled on the way down stops the event.
//! [`PointerEntered`](POINTER_ENTERED) and [`PointerExited`](POINTER_EXITED) are direct: bubbling
//! them would tell every ancestor that the pointer had just entered it. The focus events bubble,
//! so a container can watch focus move inside it.
//!
//! | Event | Strategy | Args | Raised |
//! | --- | --- | --- | --- |
//! | `PreviewPointerPressed` | Tunnel | [`PointerEventArgs`] | a pointer or touch goes down |
//! | `PointerPressed` | Bubble | [`PointerEventArgs`] | after its preview |
//! | `PreviewPointerReleased` | Tunnel | [`PointerEventArgs`] | a pointer or touch goes up |
//! | `PointerReleased` | Bubble | [`PointerEventArgs`] | after its preview |
//! | `PreviewPointerMoved` | Tunnel | [`PointerEventArgs`] | a pointer moves |
//! | `PointerMoved` | Bubble | [`PointerEventArgs`] | after its preview |
//! | `PreviewPointerWheel` | Tunnel | [`PointerWheelEventArgs`] | a wheel turns over an element |
//! | `PointerWheel` | Bubble | [`PointerWheelEventArgs`] | after its preview |
//! | `PreviewKeyDown` | Tunnel | [`KeyEventArgs`] | a key goes down |
//! | `KeyDown` | Bubble | [`KeyEventArgs`] | after its preview |
//! | `PreviewKeyUp` | Tunnel | [`KeyEventArgs`] | a key goes up |
//! | `KeyUp` | Bubble | [`KeyEventArgs`] | after its preview |
//! | `PreviewTextInput` | Tunnel | [`TextInputEventArgs`] | text is entered |
//! | `TextInput` | Bubble | [`TextInputEventArgs`] | after its preview |
//! | `PointerEntered` | Direct | [`PointerEventArgs`] | the pointer moves onto an element |
//! | `PointerExited` | Direct | [`PointerEventArgs`] | the pointer stops being over an element |
//! | `GotFocus` | Bubble | [`RoutedEventArgs`] | an element takes focus |
//! | `LostFocus` | Bubble | [`RoutedEventArgs`] | an element loses focus |
//!
//! The rows are the descriptors below, in the same order; a test keeps them equal.

use artic_core::input::{Key, Modifiers, Pointer, PointerWheel, TextInput, WheelDelta};
use artic_core::tree::NodeId;
use artic_layout::geometry::Point;

use crate::{RoutedEvent, RoutingStrategy};

/// What the handlers of a pointer event receive.
#[derive(Debug, Clone, PartialEq)]
pub struct PointerEventArgs {
    /// The raw event, in device pixels, with the pointer's id, kind, buttons and modifiers.
    pub pointer: Pointer,
    /// The pointer's position in logical pixels, in the coordinates of the surface root's parent.
    pub position: Point,
    positions: Vec<(NodeId, Point)>,
}

impl PointerEventArgs {
    /// Arguments for `pointer` at `position`, with a position for no node yet.
    #[must_use]
    pub fn new(pointer: Pointer, position: Point) -> Self {
        Self {
            pointer,
            position,
            positions: Vec::new(),
        }
    }

    /// These arguments with the pointer's position in each of `positions`' nodes, in the
    /// coordinates of that node.
    #[must_use]
    pub(crate) fn with_positions(self, positions: Vec<(NodeId, Point)>) -> Self {
        Self { positions, ..self }
    }

    /// The pointer's position in the coordinates of `node`, or `None` for a node the event lists
    /// no position for, or one that was freed or is no longer arranged. An event lists the
    /// surface root down to its source, and for an enter or an exit the chain the pointer left
    /// too. A node on both lists of an enter or an exit, one moved under another
    /// parent, reads its position in its coordinates as it is arranged now.
    #[must_use]
    pub fn position_in(&self, node: NodeId) -> Option<Point> {
        position_of(&self.positions, node)
    }
}

/// The position listed for `node` in `positions`, if any.
fn position_of(positions: &[(NodeId, Point)], node: NodeId) -> Option<Point> {
    positions
        .iter()
        .find(|(listed, _)| *listed == node)
        .map(|&(_, position)| position)
}

/// What the handlers of a wheel event receive.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct PointerWheelEventArgs {
    /// The scroll distance, as the host sent it. Positive y scrolls down.
    pub delta: WheelDelta,
    /// The pointer's position in logical pixels, in the coordinates of the surface root's parent.
    pub position: Point,
    /// The modifiers held during the event.
    pub modifiers: Modifiers,
    positions: Vec<(NodeId, Point)>,
}

impl PointerWheelEventArgs {
    /// Arguments for `wheel` at `position`, with a position for no node yet.
    #[must_use]
    pub fn new(wheel: PointerWheel, position: Point) -> Self {
        Self {
            delta: wheel.delta,
            position,
            modifiers: wheel.modifiers,
            positions: Vec::new(),
        }
    }

    /// These arguments with the pointer's position in each of `positions`' nodes, in the
    /// coordinates of that node.
    #[must_use]
    pub(crate) fn with_positions(self, positions: Vec<(NodeId, Point)>) -> Self {
        Self { positions, ..self }
    }

    /// The pointer's position in the coordinates of `node`, or `None` for a node the event lists
    /// no position for, or one that was freed or not arranged before the wheel was routed. A
    /// wheel lists the surface root down to its target.
    #[must_use]
    pub fn position_in(&self, node: NodeId) -> Option<Point> {
        position_of(&self.positions, node)
    }
}

/// What the handlers of a key event receive.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct KeyEventArgs {
    /// The raw key event.
    pub key: Key,
}

impl KeyEventArgs {
    /// Arguments for `key`.
    #[must_use]
    pub fn new(key: Key) -> Self {
        Self { key }
    }
}

/// What the handlers of a text event receive.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct TextInputEventArgs {
    /// The raw text the host reported.
    pub input: TextInput,
}

impl TextInputEventArgs {
    /// Arguments for `input`.
    #[must_use]
    pub fn new(input: TextInput) -> Self {
        Self { input }
    }
}

/// What the handlers of an event that carries no data receive.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct RoutedEventArgs {}

/// One input event delivered to an element's [`on_event`](crate::Element::on_event): the
/// arguments of the main phase of one of the events above.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum InputEvent<'a> {
    /// A [`POINTER_PRESSED`].
    PointerPressed(&'a PointerEventArgs),
    /// A [`POINTER_RELEASED`].
    PointerReleased(&'a PointerEventArgs),
    /// A [`POINTER_MOVED`].
    PointerMoved(&'a PointerEventArgs),
    /// A [`POINTER_WHEEL`].
    PointerWheel(&'a PointerWheelEventArgs),
    /// A [`POINTER_ENTERED`].
    PointerEntered(&'a PointerEventArgs),
    /// A [`POINTER_EXITED`].
    PointerExited(&'a PointerEventArgs),
    /// A [`KEY_DOWN`].
    KeyDown(&'a KeyEventArgs),
    /// A [`KEY_UP`].
    KeyUp(&'a KeyEventArgs),
    /// A [`TEXT_INPUT`].
    TextInput(&'a TextInputEventArgs),
}

/// Raised first when a pointer or touch goes down, tunneling to the element under it.
pub static PREVIEW_POINTER_PRESSED: RoutedEvent<PointerEventArgs> =
    RoutedEvent::new("PreviewPointerPressed", RoutingStrategy::Tunnel);

/// Raised after [`PREVIEW_POINTER_PRESSED`], bubbling from the element under the pointer.
pub static POINTER_PRESSED: RoutedEvent<PointerEventArgs> =
    RoutedEvent::new("PointerPressed", RoutingStrategy::Bubble);

/// Raised first when a pointer or touch goes up, tunneling to the element under it.
pub static PREVIEW_POINTER_RELEASED: RoutedEvent<PointerEventArgs> =
    RoutedEvent::new("PreviewPointerReleased", RoutingStrategy::Tunnel);

/// Raised after [`PREVIEW_POINTER_RELEASED`], bubbling from the element under the pointer.
pub static POINTER_RELEASED: RoutedEvent<PointerEventArgs> =
    RoutedEvent::new("PointerReleased", RoutingStrategy::Bubble);

/// Raised first when a pointer moves, tunneling to the element under it.
pub static PREVIEW_POINTER_MOVED: RoutedEvent<PointerEventArgs> =
    RoutedEvent::new("PreviewPointerMoved", RoutingStrategy::Tunnel);

/// Raised after [`PREVIEW_POINTER_MOVED`], bubbling from the element under the pointer.
pub static POINTER_MOVED: RoutedEvent<PointerEventArgs> =
    RoutedEvent::new("PointerMoved", RoutingStrategy::Bubble);

/// Raised first when a wheel turns, tunneling to the element under the pointer.
pub static PREVIEW_POINTER_WHEEL: RoutedEvent<PointerWheelEventArgs> =
    RoutedEvent::new("PreviewPointerWheel", RoutingStrategy::Tunnel);

/// Raised after [`PREVIEW_POINTER_WHEEL`], bubbling from the element under the pointer.
pub static POINTER_WHEEL: RoutedEvent<PointerWheelEventArgs> =
    RoutedEvent::new("PointerWheel", RoutingStrategy::Bubble);

/// Raised first when a key goes down, tunneling to the surface root.
pub static PREVIEW_KEY_DOWN: RoutedEvent<KeyEventArgs> =
    RoutedEvent::new("PreviewKeyDown", RoutingStrategy::Tunnel);

/// Raised after [`PREVIEW_KEY_DOWN`], bubbling from the surface root.
pub static KEY_DOWN: RoutedEvent<KeyEventArgs> =
    RoutedEvent::new("KeyDown", RoutingStrategy::Bubble);

/// Raised first when a key goes up, tunneling to the surface root.
pub static PREVIEW_KEY_UP: RoutedEvent<KeyEventArgs> =
    RoutedEvent::new("PreviewKeyUp", RoutingStrategy::Tunnel);

/// Raised after [`PREVIEW_KEY_UP`], bubbling from the surface root.
pub static KEY_UP: RoutedEvent<KeyEventArgs> = RoutedEvent::new("KeyUp", RoutingStrategy::Bubble);

/// Raised first when text is entered, tunneling to the surface root.
pub static PREVIEW_TEXT_INPUT: RoutedEvent<TextInputEventArgs> =
    RoutedEvent::new("PreviewTextInput", RoutingStrategy::Tunnel);

/// Raised after [`PREVIEW_TEXT_INPUT`], bubbling from the surface root.
pub static TEXT_INPUT: RoutedEvent<TextInputEventArgs> =
    RoutedEvent::new("TextInput", RoutingStrategy::Bubble);

/// Raised on an element the pointer is over and wasn't over before.
pub static POINTER_ENTERED: RoutedEvent<PointerEventArgs> =
    RoutedEvent::new("PointerEntered", RoutingStrategy::Direct);

/// Raised on an element the pointer was over and no longer is.
pub static POINTER_EXITED: RoutedEvent<PointerEventArgs> =
    RoutedEvent::new("PointerExited", RoutingStrategy::Direct);

/// Raised on an element that takes focus. Nothing raises it until the focus manager does.
pub static GOT_FOCUS: RoutedEvent<RoutedEventArgs> =
    RoutedEvent::new("GotFocus", RoutingStrategy::Bubble);

/// Raised on an element that loses focus. Nothing raises it until the focus manager does.
pub static LOST_FOCUS: RoutedEvent<RoutedEventArgs> =
    RoutedEvent::new("LostFocus", RoutingStrategy::Bubble);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Application;
    use artic_core::input::{PhysicalPoint, PointerButtons, PointerId, PointerKind, PointerPhase};
    use artic_core::tree::UiTree;
    use pretty_assertions::assert_eq;

    /// The name and strategy of each descriptor named, in that order.
    macro_rules! routes {
        ($($event:ident),+ $(,)?) => {
            vec![$(($event.name().to_owned(), format!("{:?}", $event.strategy()))),+]
        };
    }

    /// The name and strategy of each row of this module's rustdoc table, read from the source.
    fn documented() -> Vec<(String, String)> {
        include_str!("events.rs")
            .lines()
            .filter_map(|line| line.strip_prefix("//! |"))
            .filter_map(|row| {
                let mut cells = row.split('|').map(str::trim);
                let name = cells.next()?.strip_prefix('`')?.strip_suffix('`')?;
                Some((name.to_owned(), cells.next()?.to_owned()))
            })
            .collect()
    }

    // The rustdoc table lists every descriptor with its name and strategy, in the order they are
    // declared, so an event added or rerouted without the table fails here.
    #[test]
    fn the_table_lists_every_event_with_its_route() {
        let declared = routes![
            PREVIEW_POINTER_PRESSED,
            POINTER_PRESSED,
            PREVIEW_POINTER_RELEASED,
            POINTER_RELEASED,
            PREVIEW_POINTER_MOVED,
            POINTER_MOVED,
            PREVIEW_POINTER_WHEEL,
            POINTER_WHEEL,
            PREVIEW_KEY_DOWN,
            KEY_DOWN,
            PREVIEW_KEY_UP,
            KEY_UP,
            PREVIEW_TEXT_INPUT,
            TEXT_INPUT,
            POINTER_ENTERED,
            POINTER_EXITED,
            GOT_FOCUS,
            LOST_FOCUS,
        ];

        assert_eq!(documented(), declared);
    }

    // Arguments built with no positions have none for any node.
    #[test]
    fn position_in_is_none_when_no_positions_were_given() {
        let node = UiTree::new().alloc(Box::new(Application::default()));
        let pointer = Pointer {
            id: PointerId::MOUSE,
            kind: PointerKind::Mouse,
            phase: PointerPhase::Move,
            position: PhysicalPoint { x: 2.0, y: 4.0 },
            buttons: PointerButtons::default(),
            pressure: None,
            tilt: None,
            modifiers: Modifiers::default(),
        };
        let args = PointerEventArgs::new(pointer, Point::new(1.0, 2.0));

        assert_eq!(args.position_in(node), None);
    }
}

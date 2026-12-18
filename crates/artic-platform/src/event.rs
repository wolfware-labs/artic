//! Events a host reports.

use crate::{Key, Pointer, PointerWheel, TextInput};
use artic_render::SurfaceId;

/// Something that happened, reported to [`AppHandler::event`](crate::AppHandler::event).
///
/// Surface facts (size, scale, display, refresh rate) aren't events: they arrive through
/// [`AppHandler::surface_changed`](crate::AppHandler::surface_changed). A host reports raw input
/// for the surface that received it. Other events, such as color scheme changes, can follow.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum HostEvent {
    /// A pointer moved, entered, left or changed state.
    Pointer {
        /// The surface that received the input.
        surface: SurfaceId,
        /// The pointer's change and current state.
        pointer: Pointer,
    },
    /// A wheel or trackpad scrolled.
    PointerWheel {
        /// The surface that received the input.
        surface: SurfaceId,
        /// The scroll distance and pointer position.
        wheel: PointerWheel,
    },
    /// A key was pressed or released.
    Key {
        /// The surface that received the input.
        surface: SurfaceId,
        /// The key's meaning, location and state.
        key: Key,
    },
    /// A key press produced text.
    TextInput {
        /// The surface that received the input.
        surface: SurfaceId,
        /// The text to insert.
        text: TextInput,
    },
    /// The user asked to close the surface's window, such as with its close button. The window
    /// stays open until artic closes it or exits.
    CloseRequested {
        /// The window's surface.
        surface: SurfaceId,
    },
    /// The app went to the background. Its surfaces were reported lost first, as
    /// [`SurfaceLoss::Suspended`](crate::SurfaceLoss::Suspended).
    Suspended,
    /// The app came back to the foreground. Its surfaces are reported again after this.
    Resumed,
    /// A screen reader started reading the surface. The next frame hands it the whole tree, through
    /// [`HostContext::accessibility`](crate::HostContext::accessibility).
    AccessibilityRequested {
        /// The window's surface.
        surface: SurfaceId,
    },
}

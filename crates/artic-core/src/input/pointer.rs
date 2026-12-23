//! Positions, pointer contacts and wheel deltas in a surface's coordinate system.

use super::Modifiers;

/// A position in device pixels relative to the surface's top left corner.
/// Hosts pass the platform's values through unchanged, non-finite ones included;
/// the code that lays out or hit-tests filters them.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PhysicalPoint {
    /// Distance to the right in device pixels.
    pub x: f32,
    /// Distance down in device pixels.
    pub y: f32,
}

impl PhysicalPoint {
    /// Whether both coordinates are finite. Hosts pass non-finite values through, as the type's
    /// doc says.
    #[must_use]
    pub fn is_finite(&self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

/// Identifies a pointer across events in one interaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PointerId(pub u64);

impl PointerId {
    /// The mouse pointer, with the ID used by Pointer Events.
    pub const MOUSE: Self = Self(1);
}

/// The device that produced a pointer event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PointerKind {
    /// A mouse or a device acting as one.
    Mouse,
    /// A pen or stylus.
    Pen,
    /// A touch contact.
    Touch,
}

/// The button whose state changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PointerButton {
    /// The primary button, usually the left mouse button.
    Primary,
    /// The secondary button, usually the right mouse button.
    Secondary,
    /// The auxiliary button, usually the middle mouse button.
    Auxiliary,
    /// The back button.
    Back,
    /// The forward button.
    Forward,
    /// Another button, identified by the host's number.
    Other(u16),
}

/// The named buttons held down after a pointer event.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct PointerButtons {
    /// The primary button is down.
    pub primary: bool,
    /// The secondary button is down.
    pub secondary: bool,
    /// The auxiliary button is down.
    pub auxiliary: bool,
    /// The back button is down.
    pub back: bool,
    /// The forward button is down.
    pub forward: bool,
}

impl PointerButtons {
    /// Records a press or release. [Other buttons](PointerButton::Other) leave the set unchanged.
    pub fn set(&mut self, button: PointerButton, pressed: bool) {
        let held = match button {
            PointerButton::Primary => &mut self.primary,
            PointerButton::Secondary => &mut self.secondary,
            PointerButton::Auxiliary => &mut self.auxiliary,
            PointerButton::Back => &mut self.back,
            PointerButton::Forward => &mut self.forward,
            PointerButton::Other(_) => return,
        };
        *held = pressed;
    }
}

/// What changed for a pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PointerPhase {
    /// A button went down.
    Down(PointerButton),
    /// The pointer moved.
    Move,
    /// A button went up.
    Up(PointerButton),
    /// The interaction ended without a release.
    Cancel,
    /// The pointer entered the surface.
    Enter,
    /// The pointer left the surface.
    Leave,
}

/// A pen's tilt in degrees, as in Pointer Events.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tilt {
    /// Tilt along the x axis (`tiltX`).
    pub x: f32,
    /// Tilt along the y axis (`tiltY`).
    pub y: f32,
}

/// An update from a pointer over a surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pointer {
    /// Which pointer produced this event.
    pub id: PointerId,
    /// The kind of pointing device.
    pub kind: PointerKind,
    /// The change this event reports.
    pub phase: PointerPhase,
    /// The pointer's position in device pixels.
    pub position: PhysicalPoint,
    /// The named buttons held after this change.
    pub buttons: PointerButtons,
    /// Pressure from zero to one, when available.
    pub pressure: Option<f32>,
    /// Pen tilt, when available.
    pub tilt: Option<Tilt>,
    /// The modifiers held during this event.
    /// A host reports none while its surface lacks keyboard focus.
    pub modifiers: Modifiers,
}

/// How far to scroll the view, in the units the device reports.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WheelDelta {
    /// A delta in lines, whose size the scrollable control chooses.
    Lines {
        /// Lines to the right.
        x: f32,
        /// Lines down.
        y: f32,
    },
    /// A precise delta in physical pixels.
    Pixels {
        /// Device pixels to the right.
        x: f32,
        /// Device pixels down.
        y: f32,
    },
}

/// A scroll from a wheel or trackpad.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointerWheel {
    /// The scroll distance. Positive y scrolls down.
    pub delta: WheelDelta,
    /// Where the pointer was when the user scrolled.
    pub position: PhysicalPoint,
    /// The modifiers held during this event.
    /// A host reports none while its surface lacks keyboard focus.
    pub modifiers: Modifiers,
}

#[cfg(test)]
mod tests {
    use super::*;

    // Each named button changes its own flag on press and release. Other buttons leave it alone.
    #[test]
    fn pointer_buttons_track_each_button() {
        let none = PointerButtons::default();
        let mut buttons = none;
        for (button, held) in [
            (
                PointerButton::Primary,
                PointerButtons {
                    primary: true,
                    ..none
                },
            ),
            (
                PointerButton::Secondary,
                PointerButtons {
                    secondary: true,
                    ..none
                },
            ),
            (
                PointerButton::Auxiliary,
                PointerButtons {
                    auxiliary: true,
                    ..none
                },
            ),
            (PointerButton::Back, PointerButtons { back: true, ..none }),
            (
                PointerButton::Forward,
                PointerButtons {
                    forward: true,
                    ..none
                },
            ),
        ] {
            buttons.set(button, true);
            assert_eq!(buttons, held);
            buttons.set(PointerButton::Other(3), true);
            assert_eq!(buttons, held);
            buttons.set(PointerButton::Other(3), false);
            assert_eq!(buttons, held);
            buttons.set(button, false);
            assert_eq!(buttons, none);
        }
    }

    // A point is finite only when both coordinates are: each one alone makes it not finite.
    #[test]
    fn a_physical_point_is_finite_only_with_both_coordinates_finite() {
        let at = |x, y| PhysicalPoint { x, y };

        assert!(at(1.0, 2.0).is_finite());
        assert!(!at(f32::NAN, 2.0).is_finite());
        assert!(!at(1.0, f32::NAN).is_finite());
        assert!(!at(f32::INFINITY, 2.0).is_finite());
        assert!(!at(1.0, f32::NEG_INFINITY).is_finite());
    }
}

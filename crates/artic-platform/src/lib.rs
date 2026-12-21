//! The host seam: how artic talks to whatever drives the screen.
//!
//! - [`Host`] owns the event loop and runs an [`AppHandler`], artic's side of it.
//! - [`HostContext`] is handed to every [`AppHandler`] call: frames, exiting, and the capabilities,
//!   such as [`Windows`] and [`Accessibility`], each `None` on hosts without it. [`WindowDesc`] is
//!   what a [`Windows`] host opens.
//! - [`SurfaceInfo`], [`DisplayId`] and [`HostEvent`] are what a host reports, and [`Waker`] wakes
//!   its loop from other threads.
//! - [`Pipeline`] draws one surface's frames, and [`Runner`] presents an `Application`'s surfaces
//!   and drives their frames from a host through [`run()`], with [`Hooks`] for the stages above the
//!   platform.
//! - [`AccessTree`] builds one surface's accessibility tree, and each frame only what changed in
//!   it.
//!
//! This crate has no backend dependencies; adapter crates such as `artic-winit` implement it. The
//! design is `docs/design/host.md`.

mod accessibility;
mod error;
mod event;
mod hooks;
mod host;
mod pipeline;
mod run;
mod runner;
mod surface;
mod waker;
mod window;

pub use accessibility::AccessTree;
pub use artic_core::input::{
    Code, Key, KeyState, KeyValue, Modifiers, NamedKey, PhysicalPoint, Pointer, PointerButton,
    PointerButtons, PointerId, PointerKind, PointerPhase, PointerWheel, TextInput, Tilt,
    WheelDelta,
};
pub use artic_core::time::Clock;
pub use artic_element::Chrome;
pub use error::Error;
pub use event::HostEvent;
pub use hooks::Hooks;
pub use host::{Accessibility, AppHandler, Host, HostContext, Windows};
pub use pipeline::{Frame, FrameServices, FrameStats, Pipeline, StageTimes};
pub use run::run;
pub use runner::Runner;
pub use surface::{DisplayId, SurfaceInfo, SurfaceLoss};
pub use waker::{WakeClaim, Waker};
pub use window::{Axes, LogicalSize, WindowDesc};

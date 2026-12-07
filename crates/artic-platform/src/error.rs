//! Why running a host failed.

use artic_core::dispatcher::WakeTaken;
use artic_render::{RenderError, TargetKind};

/// Why [`run`](crate::run()) failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The renderer can't draw on the kind of target the host offers.
    #[error("the renderer can't draw on {0:?} targets, which is what the host offers")]
    Unsupported(TargetKind),
    /// A frame failed to render.
    #[error("a frame failed to render")]
    Render(#[source] RenderError),
    /// Another wake hook, such as another app's runner's, was live when this runner claimed its
    /// own.
    #[error("the runner couldn't install the dispatcher's wake hook")]
    WakeTaken(#[source] WakeTaken),
    /// The host's loop failed.
    #[error("the host failed")]
    Host(#[source] Box<dyn std::error::Error + Send + Sync>),
}

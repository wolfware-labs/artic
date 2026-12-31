//! What the runner reports: why running a host failed, and what it noticed and went on from.

use artic_core::dispatcher::WakeTaken;
use artic_render::{RenderError, TargetKind};

/// What the runner reports to its `on_error` hooks and [`run`](crate::run()) returns: why a run
/// failed, and what the runner noticed and went on from.
///
/// More reports can join, so a match names the ones it handles and keeps an arm for the rest.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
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
    /// Lifecycle handlers kept changing the tree, so a loop that raises their events stopped
    /// instead of running on. It is no failure: the runner goes on, and the events still waiting
    /// are raised by the next host call or frame. Only the `on_error` hooks hear of it.
    #[error("lifecycle events did not settle within {passes} passes")]
    Unsettled {
        /// How many passes the loop ran.
        passes: u32,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    // The report for a loop that reached its cap names how many passes it ran.
    #[test]
    fn unsettled_names_the_passes_it_ran() {
        let error = Error::Unsettled { passes: 8 };

        assert_eq!(
            error.to_string(),
            "lifecycle events did not settle within 8 passes"
        );
    }
}

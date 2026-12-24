// The renderer the GPU tests share, or why this machine can't run them.

use artic_test::require;
use artic_vello::{Renderer, testing};

/// Runs the test on the shared renderer, applying the suite's GPU requirement if it cannot start.
pub fn with_renderer(test: impl FnOnce(&mut Renderer)) {
    if let Err(reason) = testing::with_renderer(test) {
        require::no_gpu(reason);
    }
}

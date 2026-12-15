//! A shared GPU renderer for offscreen tests.

use crate::{Error, Renderer};
use artic_core::error::Chain;
use std::sync::{Mutex, OnceLock, PoisonError};

/// Runs `test` with the renderer the tests share, one test at a time.
///
/// # Errors
///
/// Returns the reason when no usable GPU adapter is available.
///
/// # Panics
///
/// When the renderer finds an adapter but cannot open its device or build its pipelines.
pub fn with_renderer(test: impl FnOnce(&mut Renderer)) -> Result<(), String> {
    static RENDERER: OnceLock<Mutex<Result<Renderer, String>>> = OnceLock::new();
    let shared = RENDERER.get_or_init(|| Mutex::new(start(Renderer::new())));
    let mut renderer = shared.lock().unwrap_or_else(PoisonError::into_inner);
    match renderer.as_mut() {
        Ok(renderer) => {
            test(renderer);
            Ok(())
        }
        Err(reason) => Err(reason.clone()),
    }
}

/// Checks a renderer opened with the test's settings.
///
/// # Errors
///
/// Returns the reason when no usable GPU adapter is available.
///
/// # Panics
///
/// When the renderer finds an adapter but cannot open its device or build its pipelines.
pub fn start(opened: Result<Renderer, Error>) -> Result<Renderer, String> {
    match opened {
        Ok(renderer) => {
            eprintln!("using {renderer:?}");
            Ok(renderer)
        }
        Err(error @ (Error::Adapter(_) | Error::UnsupportedAdapter(_))) => {
            Err(Chain(&error).to_string())
        }
        Err(error) => panic!("the renderer failed to start: {}", Chain(&error)),
    }
}

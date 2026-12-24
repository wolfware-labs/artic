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
    shared_renderer(&mut renderer).map(test)
}

fn shared_renderer(stored: &mut Result<Renderer, String>) -> Result<&mut Renderer, String> {
    stored.as_mut().map_err(|reason| reason.clone())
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

#[cfg(test)]
mod tests {
    use super::*;
    use vello::wgpu::RequestAdapterError;

    // An unavailable adapter reports both the renderer's message and the cause.
    #[test]
    fn missing_adapter_reports_the_cause() {
        let error = Error::Adapter(RequestAdapterError::EnvNotSet);

        assert_eq!(
            start(Err(error)).unwrap_err(),
            "no GPU adapter is available: WGPU_ADAPTER_NAME not set"
        );
    }

    // An unsupported adapter names the adapter the test cannot use.
    #[test]
    fn unsupported_adapter_reports_its_name() {
        let error = Error::UnsupportedAdapter("WARP".into());

        assert_eq!(
            start(Err(error)).unwrap_err(),
            "vello can't run on the WARP adapter"
        );
    }

    // An invalid adapter selection fails the test instead of skipping it.
    #[test]
    #[should_panic(expected = "the renderer failed to start: `WGPU_ADAPTER_NAME` is `missing`")]
    fn unknown_adapter_name_panics() {
        let error = Error::NoAdapterNamed {
            wanted: "missing".into(),
            available: Vec::new(),
        };

        let _ = start(Err(error));
    }

    // Each test gets the same reason when the shared renderer could not start.
    #[test]
    fn shared_failure_keeps_the_reason() {
        let mut stored = Err("no adapter".into());

        assert_eq!(shared_renderer(&mut stored).unwrap_err(), "no adapter");
        assert_eq!(stored.unwrap_err(), "no adapter");
    }
}

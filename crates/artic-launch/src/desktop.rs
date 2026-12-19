use artic::{App, Report};

/// Runs `app` on the calling thread with the desktop host and renderer.
/// Call this from the main thread.
///
/// # Errors
///
/// Returns an error if the host or renderer can't start or if [`artic::run`] fails.
pub fn run(app: App) -> Result<(), Report> {
    let host = artic_winit::Host::new()?;
    let renderer = artic_vello::Renderer::new()?;
    artic::run(host, renderer, app)?;
    Ok(())
}

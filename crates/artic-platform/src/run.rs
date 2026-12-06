//! Running a runner on a host.

use crate::{AppHandler, Error, Host, HostContext, HostEvent, Runner, SurfaceInfo, SurfaceLoss, Waker};
use artic_render::{Renderer, SurfaceId, Target};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

/// Runs `runner` on `host`, after checking that its renderer can draw on what the host offers.
///
/// # Errors
///
/// Returns [`Error::Unsupported`] before starting if the renderer can't draw on the host's
/// targets. Once a host whose `run` blocks until the loop ends returns, [`Error::WakeTaken`] if
/// another runner's wake hook, on any thread, was live when the loop started, which ends it, or
/// [`Error::Render`] with the first frame that failed, or else [`Error::Host`] with the host's own
/// error; the runner's error comes first when both happen, since it ended the loop. A host whose
/// `run` returns at once returns `Ok(())`, and failures that come later reach only the `on_error`
/// hooks. A caller that hands the runner to [`Host::run`] itself gets only the host's error, and
/// the runner's through `on_error`.
pub fn run<H: Host, R: Renderer + 'static>(host: H, runner: Runner<R>) -> Result<(), Error> {
  let kind = host.targets();
  if !runner.accepts(kind) {
    return Err(Error::Unsupported(kind));
  }
  let failure = Rc::new(RefCell::new(None));
  let ended = host.run(Reporting {
    runner,
    failure: Rc::clone(&failure),
  });
  if let Some(error) = failure.take() {
    return Err(error);
  }
  ended.map_err(|error| Error::Host(Box::new(error)))
}

/// The runner as `run` hands it to the host: it passes every call on and keeps the first error that
/// ended the loop, a refused start or a failed frame, for `run` to return.
struct Reporting<R> {
  runner: Runner<R>,
  failure: Rc<RefCell<Option<Error>>>,
}

impl<R: Renderer> AppHandler for Reporting<R> {
  fn started(&mut self, cx: &mut dyn HostContext, waker: Waker) {
    let failure = self.runner.start(cx, waker);
    self.keep(failure);
  }

  fn woken(&mut self, cx: &mut dyn HostContext) {
    self.runner.woken(cx);
  }

  fn surface_changed(&mut self, cx: &mut dyn HostContext, surface: SurfaceId, info: SurfaceInfo) {
    self.runner.surface_changed(cx, surface, info);
  }

  fn surface_lost(&mut self, cx: &mut dyn HostContext, surface: SurfaceId, loss: SurfaceLoss) {
    self.runner.surface_lost(cx, surface, loss);
  }

  fn event(&mut self, cx: &mut dyn HostContext, event: HostEvent) {
    self.runner.event(cx, event);
  }

  fn frame(&mut self, cx: &mut dyn HostContext, surface: SurfaceId, target: Target<'_>, time: Duration) {
    let failure = self.runner.render_frame(cx, surface, target, time);
    self.keep(failure);
  }
}

impl<R> Reporting<R> {
  /// Keeps `failure` for `run` to return, unless an earlier one ended the loop first.
  fn keep(&self, failure: Option<Error>) {
    if let Some(error) = failure {
      self.failure.borrow_mut().get_or_insert(error);
    }
  }
}

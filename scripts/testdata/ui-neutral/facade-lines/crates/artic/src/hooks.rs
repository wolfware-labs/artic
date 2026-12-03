#[cfg(not(feature = "xaml-hot-reload"))]
pub(crate) fn register() {}
#[cfg(feature = "xaml-hot-reload")]
pub(crate) fn register() {
  runner.hooks().after_drain(crate::xaml::reload::reload_due);
}

#[cfg(not(feature = "xaml-hot-reload"))]
pub(crate) fn register() {}
#[cfg(feature = "xaml-hot-reload")]
pub(crate) fn register() {
  crate::xaml::reload::register(runner);
}

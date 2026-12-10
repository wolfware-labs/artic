#[cfg(feature = "xaml-hot-reload")]
pub(crate) use crate::xaml::reload::BuildGuard;
#[cfg(not(feature = "xaml-hot-reload"))]
pub(crate) fn register() {}
#[cfg(feature = "xaml-hot-reload")]
pub(crate) fn register() {
    crate::xaml::reload::register(runner, build);
}

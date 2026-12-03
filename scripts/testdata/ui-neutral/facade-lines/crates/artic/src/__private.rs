#[cfg(not(feature = "xaml-hot-reload"))]
pub fn create_view() {}
#[cfg(feature = "xaml-hot-reload")]
pub fn create_view() {
  crate::xaml::reload::create_view(tree, file, build)
}

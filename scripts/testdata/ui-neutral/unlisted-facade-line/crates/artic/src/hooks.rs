#[cfg(not(feature = "xaml-hot-reload"))] fn register() {}
  runner.hooks().after_drain(crate::xaml::reload::other);

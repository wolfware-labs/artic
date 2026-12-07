#[cfg(not(feature = "xaml-hot-reload"))] fn register() {}
    runner.hooks().after_drain(crate::xaml::reload::other);
    crate::xaml::reload::register(runner);
pub(crate) use crate::xaml::reload::Other;
crate::xaml::reload::register(runner, build);
    y; crate::xaml::reload::register(runner, build);

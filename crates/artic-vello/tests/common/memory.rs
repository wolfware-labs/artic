use vello::wgpu::Backends;

/// Vulkan reports allocator usage after drawing. It is the default backend on Linux.
pub fn expects_report() -> bool {
    Backends::from_env().map_or(cfg!(target_os = "linux"), |b| b == Backends::VULKAN)
}

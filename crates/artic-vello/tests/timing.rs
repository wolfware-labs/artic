mod common;
#[path = "common/memory.rs"]
mod memory;

use artic_render::Renderer as _;
use artic_test::{golden, require, scenes};
use artic_vello::{Renderer, Settings, testing};
use std::io::Write;
use std::time::Duration;

// A caller can turn timestamps on and back off before opening the device.
#[test]
fn settings_toggle_gpu_timing() {
    let settings = Settings::default();
    assert!(!settings.gpu_timing);
    let settings = settings.with_gpu_timing(true);
    assert!(settings.gpu_timing);
    assert!(!settings.with_gpu_timing(false).gpu_timing);
}

// The opened adapter identifies the GPU used for the run.
#[test]
fn adapter_has_a_name() {
    common::with_renderer(|renderer| {
        assert!(
            !renderer.adapter_info().name.is_empty(),
            "the adapter must identify itself"
        );
    });
}

// Opening the default renderer leaves GPU timing off.
#[test]
fn timing_is_opt_in() {
    common::with_renderer(|renderer| {
        assert!(!renderer.gpu_timing());
        assert_eq!(renderer.take_gpu_time(), None);
    });
}

// Pixel readback completes the GPU work and never waits for a swapchain.
#[test]
fn timed_pixels_report_the_gpu_work() {
    let settings = Settings::default().with_gpu_timing(true);
    let mut renderer = match testing::start(Renderer::with_settings(settings)) {
        Ok(renderer) => renderer,
        Err(reason) => return require::no_gpu(reason),
    };
    assert_eq!(renderer.take_gpu_time(), None);
    let scene = scenes::box_shadow();
    let enabled = renderer.gpu_timing();
    for _ in 0..2 {
        golden::render(&mut renderer, &scene, scenes::SIZE, 1.0).expect("renders");
        assert_eq!(renderer.waited(), Duration::ZERO);
        let time = renderer.take_gpu_time();
        if !cfg!(target_os = "macos") {
            assert_eq!(time.is_some(), enabled);
        }
        assert_eq!(renderer.take_gpu_time(), None);
        if let Some(span) = time {
            assert!(span > Duration::ZERO);
        }
        writeln!(std::io::stderr(), "gpu_timing={enabled} draw_time={time:?}")
            .expect("report GPU time");
    }
    let memory = renderer.gpu_memory();
    writeln!(std::io::stderr(), "gpu_memory={memory:?}").expect("report GPU memory");
    if memory::expects_report() {
        assert!(
            memory.is_some_and(|bytes| bytes > 0),
            "the allocator must reserve GPU memory"
        );
    }
}

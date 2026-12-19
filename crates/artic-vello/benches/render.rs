// What a frame drawn into CPU pixels costs at 4K and 5K: two box shadow scenes scaled to the
// frame's width, drawn by vello and read back. A 5K frame takes more than one vello pass, so this
// is the bench that shows what the band split costs. The gpu_timed cases also read the draw's
// timestamps. gpu_memory measures reading the allocator report after drawing.
// adapter_info reads the selected device and driver identity.
// renderer/open measures opening and dropping a renderer with and without timestamp queries.
//
// It needs a GPU: without a usable adapter it skips, as the goldens do, and registers nothing. CI's
// Benches job draws each size once on lavapipe, which checks the frame but times nothing; compare
// on a machine with a GPU:
//
//   cargo bench -p artic-vello --bench render -- --save-baseline main
//   cargo bench -p artic-vello --bench render -- --baseline main
//
// Each scene checks once at each size, before timing, that the background is white, the shadow
// is visible and the two top corners cast different shadows only for unequal radii.

#[path = "../tests/common/memory.rs"]
mod memory;

use artic_core::error::Chain;
use artic_layout::geometry::CornerRadius;
use artic_render::{
    PhysicalSize, PixelBuffer, PixelFormat, Renderer as _, Scene, SurfaceId, SurfaceView, Target,
};
use artic_test::{require, scenes};
use artic_vello::{Error, Renderer, Settings};
use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use std::hint::black_box;

const SIZES: [PhysicalSize; 2] = [PhysicalSize::new(3840, 2160), PhysicalSize::new(5120, 2880)];

/// The renderer, or `None` after skipping through [`require::no_gpu`] when there's no usable
/// adapter. Skip the timed cases when the adapter lacks timestamp queries.
fn renderer(settings: Settings) -> Option<Renderer> {
    match Renderer::with_settings(settings) {
        Ok(renderer) if settings.gpu_timing && !renderer.gpu_timing() => {
            eprintln!("skipping GPU timing because the device has no timestamp queries");
            None
        }
        Ok(renderer) => Some(renderer),
        Err(error @ (Error::Adapter(_) | Error::UnsupportedAdapter(_))) => {
            require::no_gpu(Chain(&error));
            None
        }
        Err(error) => panic!("the renderer failed to start: {}", Chain(&error)),
    }
}

/// Draws `scene` into `data`, a frame of `size`, scaled so the scene spans its width.
fn draw(renderer: &mut Renderer, scene: &Scene, size: PhysicalSize, data: &mut [u8]) {
    let scale = size.width as f32 / scenes::SIZE.width as f32;
    let target = Target::Pixels(PixelBuffer {
        data,
        stride: size.width as usize * 4,
        format: PixelFormat::Rgba8,
    });
    let view = SurfaceView {
        id: SurfaceId::new(1),
        size,
        scale,
        target,
    };
    renderer.render(scene, view).expect("renders");
}

/// Samples the shadow just outside the card's left and right edges near its top corners.
fn check_frame(data: &[u8], size: PhysicalSize, unequal: bool) {
    assert_eq!(
        data[..4],
        [255; 4],
        "the top left pixel is the scene's white"
    );
    let scale = size.width / scenes::SIZE.width;
    let row = 16 * scale * size.width;
    let blue = |x: u32| data[(row + x) as usize * 4 + 2];
    let x = 15 * scale;
    let left = blue(x);
    let right = blue(size.width - 1 - x);
    assert!(
        left < 246 && right < 246,
        "the shadow must be darker than the blue card and the white background"
    );
    assert_eq!(
        left.abs_diff(right) > 1,
        unequal,
        "the shadow must follow the corner radii, got {left} and {right}"
    );
}

// Draw both scenes at each size and repeat the uniform scene with GPU timing when available.
fn render_to_pixels(c: &mut Criterion) {
    let Some(mut plain) = renderer(Settings::default()) else {
        return;
    };
    let mut timed = renderer(Settings::default().with_gpu_timing(true));
    let uniform = scenes::box_shadow();
    let unequal = scenes::box_shadow_with_radii(CornerRadius::new(0.0, 4.0, 8.0, 12.0));
    let mut group = c.benchmark_group("render_to_pixels");
    group.sample_size(20);
    for size in SIZES {
        let mut data = vec![0; size.width as usize * size.height as usize * 4];
        let dimensions = format!("{}x{}", size.width, size.height);
        for (id, scene, unequal_corners) in [
            (BenchmarkId::from_parameter(&dimensions), &uniform, false),
            (
                BenchmarkId::new("unequal_radii", &dimensions),
                &unequal,
                true,
            ),
        ] {
            draw(&mut plain, scene, size, &mut data);
            check_frame(&data, size, unequal_corners);
            group.bench_function(id, |b| {
                b.iter(|| draw(&mut plain, scene, black_box(size), black_box(&mut data)));
            });
        }
        if let Some(renderer) = &mut timed {
            draw(renderer, &uniform, size, &mut data);
            check_frame(&data, size, false);
            assert!(
                renderer.take_gpu_time().is_some(),
                "a timed draw must supply a GPU interval"
            );
            group.bench_function(BenchmarkId::new("gpu_timed", &dimensions), |b| {
                b.iter(|| {
                    draw(renderer, &uniform, black_box(size), black_box(&mut data));
                    renderer.take_gpu_time()
                });
            });
        }
    }
    group.finish();
    assert!(
        !plain.adapter_info().name.is_empty(),
        "the adapter must identify itself"
    );
    c.bench_function("adapter_info", |b| b.iter(|| plain.adapter_info()));
    if memory::expects_report() {
        assert!(
            plain.gpu_memory().is_some(),
            "the allocator must report GPU memory"
        );
        c.bench_function("gpu_memory", |b| b.iter(|| plain.gpu_memory()));
    } else {
        eprintln!("skipping gpu_memory because the benchmark requires Vulkan");
    }
}

// Check each configuration before timing a fresh device and its teardown.
fn open(c: &mut Criterion) {
    let mut group = c.benchmark_group("renderer/open");
    group.sample_size(10);
    for (name, settings, expected) in [
        ("default", Settings::default(), false),
        (
            "gpu_timing",
            Settings::default().with_gpu_timing(true),
            true,
        ),
    ] {
        let Some(probe) = renderer(settings) else {
            break;
        };
        assert_eq!(probe.gpu_timing(), expected, "timing for {name}");
        drop(probe);
        group.bench_function(name, |b| {
            b.iter(|| Renderer::with_settings(black_box(settings)).expect("the device opens"));
        });
    }
    group.finish();
}

criterion_group!(benches, render_to_pixels, open);
criterion_main!(benches);

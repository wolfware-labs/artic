// Measure a fresh desktop process from spawn until its first solid fill reaches X11.
// Run with `cargo bench -p artic-launch-fixture-app --bench startup`. Read startup_cold_ms
// here and startup_warm_ms from the Criterion median of the ten warm launches.
// In test mode the one warm launch checks the pixel and the child cleanup.

#[cfg(target_os = "linux")]
mod common;

#[cfg(target_os = "linux")]
fn startup(c: &mut criterion::Criterion) {
    use common::{Display, SAMPLES, prepare, warm};
    use std::time::Duration;

    let Some(display) = Display::connect() else {
        return;
    };
    let mut launch = |cold| {
        display
            .launch_once(env!("CARGO_BIN_EXE_minimal-window"), cold)
            .expect("the minimal window draws its first frame")
    };
    let test = !std::env::args_os().any(|arg| arg == "--bench")
        || std::env::args_os().any(|arg| arg == "--test" || arg == "--list");
    if let Some(cold) = prepare(test, &mut launch) {
        println!("startup_cold_ms={:.3}", cold.as_secs_f64() * 1000.0);
    }
    let mut group = c.benchmark_group("startup");
    group
        .sampling_mode(criterion::SamplingMode::Flat)
        .sample_size(SAMPLES)
        .warm_up_time(Duration::from_nanos(1))
        .measurement_time(Duration::from_millis(1));
    group.bench_function("minimal_window", |b| {
        b.iter_custom(|iterations| warm(iterations, &mut launch))
    });
    group.finish();
}

#[cfg(target_os = "linux")]
criterion::criterion_group!(benches, startup);
#[cfg(target_os = "linux")]
criterion::criterion_main!(benches);

#[cfg(not(target_os = "linux"))]
fn main() {}

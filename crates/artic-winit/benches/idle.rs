// What the desktop loop pays before sleeping and when the next turn begins. The driver runs
// the app's idle callback with one fake window. It waits for an event or a timer, or asks for
// another turn at once after reporting that the app closed the window. The next turn either
// reaches the deadline or interrupts the wait.
//
//   cargo bench -p artic-winit --bench idle -- --save-baseline main
//   cargo bench -p artic-winit --bench idle -- --baseline main
//
// Before timing, the bench checks the wait decisions against the driver's clock origin and
// checks that only a reached deadline wakes the app. No case sleeps or opens a native window.

use artic_winit::testing::OneWindow;
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use std::time::{Duration, Instant};
use winit::event::StartCause;
use winit::event_loop::ControlFlow;

/// A timer deadline measured from the start of the driver.
const DELAY: Duration = Duration::from_millis(10);

/// Idle turns with no work due, a pending timer or a window closed by the app.
fn wait(c: &mut Criterion) {
    let mut window = OneWindow::new();
    assert_eq!(window.wait(), ControlFlow::Wait);
    c.bench_function("idle/wait", |b| b.iter(|| window.wait()));

    let start = Instant::now();
    let mut window = OneWindow::starting_at(start, Some(DELAY));
    assert_eq!(window.wait(), ControlFlow::WaitUntil(start + DELAY));
    c.bench_function("idle/wait_until", |b| b.iter(|| window.wait()));

    let mut window = OneWindow::closing_at_idle(start);
    assert_eq!(window.wait(), ControlFlow::WaitUntil(start));
    c.bench_function("idle/wait_reported", |b| {
        b.iter_batched(
            || OneWindow::closing_at_idle(start),
            |mut window| (window.wait(), window),
            BatchSize::SmallInput,
        )
    });
}

/// A timer wakes the app. An event that interrupts the wait leaves the timer pending.
fn begin_turn(c: &mut Criterion) {
    let start = Instant::now();
    let mut window = OneWindow::starting_at(start, Some(DELAY));
    let canceled = StartCause::WaitCancelled {
        start,
        requested_resume: Some(start + DELAY),
    };
    let reached = StartCause::ResumeTimeReached {
        start,
        requested_resume: start + DELAY,
    };
    window.begin_turn(canceled);
    assert_eq!(window.wakes(), 0);
    window.begin_turn(reached);
    assert_eq!(window.wakes(), 1);

    c.bench_function("idle/wait_canceled", |b| {
        b.iter(|| window.begin_turn(black_box(canceled)))
    });
    c.bench_function("idle/resume_time_reached", |b| {
        b.iter(|| window.begin_turn(black_box(reached)))
    });
}

criterion_group!(idle, wait, begin_turn);
criterion_main!(idle);

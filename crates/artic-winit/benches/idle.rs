// What the desktop loop pays before sleeping and when the next turn begins. One fake window
// stays open throughout. The driver runs the app's idle callback and chooses whether to wait
// for an event or a timer. The next turn either reaches the deadline or interrupts that wait.
//
//   cargo bench -p artic-winit --bench idle -- --save-baseline main
//   cargo bench -p artic-winit --bench idle -- --baseline main
//
// Before timing, the bench checks both wait decisions against the driver's clock origin and
// checks that only a reached deadline wakes the app. No case sleeps or opens a native window.

use artic_winit::testing::OneWindow;
use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use std::time::{Duration, Instant};
use winit::event::StartCause;
use winit::event_loop::ControlFlow;

/// A timer deadline measured from the start of the driver.
const DELAY: Duration = Duration::from_millis(10);

/// An idle turn with no work due, then one with a pending timer.
fn wait(c: &mut Criterion) {
    let mut window = OneWindow::new();
    assert_eq!(window.wait(), ControlFlow::Wait);
    c.bench_function("idle/wait", |b| b.iter(|| window.wait()));

    let start = Instant::now();
    let mut window = OneWindow::starting_at(start, Some(DELAY));
    assert_eq!(window.wait(), ControlFlow::WaitUntil(start + DELAY));
    c.bench_function("idle/wait_until", |b| b.iter(|| window.wait()));
}

/// A timer wakes the app. An event that interrupts the wait leaves the timer pending.
fn new_events(c: &mut Criterion) {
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
    window.new_events(canceled);
    assert_eq!(window.wakes(), 0);
    window.new_events(reached);
    assert_eq!(window.wakes(), 1);

    c.bench_function("idle/wait_canceled", |b| {
        b.iter(|| window.new_events(black_box(canceled)))
    });
    c.bench_function("idle/resume_time_reached", |b| {
        b.iter(|| window.new_events(black_box(reached)))
    });
}

criterion_group!(idle, wait, new_events);
criterion_main!(idle);

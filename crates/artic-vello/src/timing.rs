//! Nonblocking timestamp queries around vello's draw calls.

use std::sync::{Mutex, PoisonError, mpsc};
use std::time::Duration;
use vello::wgpu::{self, BufferUsages, Device, Queue};

const SLOTS: usize = 3;
const PAIR_BYTES: u64 = 16;

#[derive(Default)]
enum State {
    #[default]
    Free,
    Pending,
    Ready(Option<Duration>),
}

/// Retires completed frames in submission order, even when callbacks arrive out of order.
#[derive(Default)]
struct Ring {
    slots: [State; SLOTS],
    next: usize,
    oldest: usize,
    latest: Option<Duration>,
    unread: Option<Duration>,
}

impl Ring {
    /// Reserves the next slot, skipping this frame when all are busy.
    fn claim(&mut self) -> Option<usize> {
        let index = self.next;
        if !matches!(self.slots[index], State::Free) {
            return None;
        }
        self.slots[index] = State::Pending;
        self.next = (index + 1) % SLOTS;
        Some(index)
    }

    /// Marks a completed or failed mapping for the next read.
    fn ready(&mut self, index: usize, span: Option<Duration>) {
        self.slots[index] = State::Ready(span);
    }

    /// Frees completed slots and keeps the last valid measurement.
    fn read(&mut self) -> Option<Duration> {
        while let State::Ready(span) = self.slots[self.oldest] {
            if span.is_some() {
                self.latest = span;
                self.unread = span;
            }
            self.slots[self.oldest] = State::Free;
            self.oldest = (self.oldest + 1) % SLOTS;
        }
        self.latest
    }

    /// Takes the newest measurement once, leaving the last reading available.
    fn take(&mut self) -> Option<Duration> {
        self.unread.take()
    }
}

/// Converts device ticks to elapsed time. A reset or wrap leaves the frame untimed.
fn elapsed(start: u64, end: u64, period: f32) -> Option<Duration> {
    let nanos = end.checked_sub(start)? as f64 * f64::from(period);
    Duration::try_from_secs_f64(nanos / 1e9)
        .ok()
        .filter(|span| !span.is_zero())
}

/// One frame's queries and the buffers that carry the two counters back to the CPU.
struct Slot {
    query: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
}

impl Slot {
    /// Allocates a pair of timestamps and their buffers once per slot.
    fn new(device: &Device) -> Self {
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: PAIR_BYTES,
                usage,
                mapped_at_creation: false,
            })
        };
        Self {
            query: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: None,
                ty: wgpu::QueryType::Timestamp,
                count: 2,
            }),
            resolve: buffer(BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC),
            readback: buffer(BufferUsages::COPY_DST | BufferUsages::MAP_READ),
        }
    }

    /// Submits a timestamp in an empty pass before or after the scene's work.
    fn stamp(&self, device: &Device, queue: &Queue, end: bool) {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let (first, last) = if end {
            (None, Some(1))
        } else {
            (Some(0), None)
        };
        drop(encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: None,
            timestamp_writes: Some(wgpu::ComputePassTimestampWrites {
                query_set: &self.query,
                beginning_of_pass_write_index: first,
                end_of_pass_write_index: last,
            }),
        }));
        if end {
            encoder.resolve_query_set(&self.query, 0..2, &self.resolve, 0);
            encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.readback, 0, PAIR_BYTES);
        }
        queue.submit([encoder.finish()]);
    }

    /// Reads both counters from a successful mapping.
    fn span(&self, period: f32) -> Option<Duration> {
        let bytes = self.readback.slice(..).get_mapped_range().ok()?;
        let start = u64::from_ne_bytes(bytes[..8].try_into().ok()?);
        let end = u64::from_ne_bytes(bytes[8..].try_into().ok()?);
        elapsed(start, end, period)
    }
}

/// Three independent query pairs let the renderer submit frames during readback.
pub(crate) struct GpuTimer {
    slots: [Slot; SLOTS],
    ring: Ring,
    period: f32,
    sender: mpsc::Sender<(usize, bool)>,
    receiver: Mutex<mpsc::Receiver<(usize, bool)>>,
}

impl GpuTimer {
    /// Allocates queries only on a device opened with timestamp support.
    pub(crate) fn new(device: &Device, queue: &Queue) -> Option<Self> {
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let (sender, receiver) = mpsc::channel();
        Some(Self {
            slots: std::array::from_fn(|_| Slot::new(device)),
            ring: Ring::default(),
            period: queue.get_timestamp_period(),
            sender,
            receiver: Mutex::new(receiver),
        })
    }

    /// Processes available callbacks without waiting for the GPU.
    pub(crate) fn poll(&mut self, device: &Device) -> Option<Duration> {
        let _ = device.poll(wgpu::PollType::Poll);
        let receiver = self
            .receiver
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        for (index, mapped) in receiver.try_iter() {
            let slot = &self.slots[index];
            let span = if mapped {
                let span = slot.span(self.period);
                slot.readback.unmap();
                span
            } else {
                None
            };
            self.ring.ready(index, span);
        }
        self.ring.read()
    }

    /// Polls for completed draws and takes the newest unread measurement.
    pub(crate) fn take(&mut self, device: &Device) -> Option<Duration> {
        self.poll(device);
        self.ring.take()
    }

    /// Starts the frame's interval if the ring has space.
    pub(crate) fn begin(&mut self, device: &Device, queue: &Queue) -> Option<usize> {
        self.poll(device);
        let index = self.ring.claim()?;
        self.slots[index].stamp(device, queue, false);
        Some(index)
    }

    /// Closes the interval and starts readback, or releases a failed draw's slot.
    pub(crate) fn finish(&mut self, device: &Device, queue: &Queue, index: usize, drawn: bool) {
        if !drawn {
            self.ring.ready(index, None);
            return;
        }
        let slot = &self.slots[index];
        slot.stamp(device, queue, true);
        let sender = self.sender.clone();
        slot.readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = sender.send((index, result.is_ok()));
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Three pending frames leave no slot for a fourth until the oldest result is read.
    #[test]
    fn a_busy_ring_skips_the_frame() {
        let mut ring = Ring::default();
        let first = ring.claim().unwrap();
        let second = ring.claim().unwrap();
        let third = ring.claim().unwrap();
        assert_eq!(ring.claim(), None);
        ring.ready(second, Some(Duration::from_nanos(2)));
        assert_eq!(ring.read(), None);
        assert_eq!(ring.claim(), None);
        ring.ready(first, Some(Duration::from_nanos(1)));
        assert_eq!(ring.read(), Some(Duration::from_nanos(2)));
        assert_eq!(ring.take(), Some(Duration::from_nanos(2)));
        assert_eq!(ring.take(), None);
        assert_eq!(ring.claim(), Some(first));
        assert_eq!(ring.claim(), Some(second));
        assert_eq!(ring.claim(), None);
        assert_eq!(ring.take(), None);
        ring.ready(third, None);
        assert_eq!(ring.read(), Some(Duration::from_nanos(2)));
        assert_eq!(ring.take(), None);
        assert_eq!(ring.claim(), Some(third));
    }

    // Equal intervals from separate draws each count once, even after reading the latest value.
    #[test]
    fn equal_intervals_are_separate_measurements() {
        let mut ring = Ring::default();
        let span = Some(Duration::from_nanos(7));
        for _ in 0..2 {
            let slot = ring.claim().unwrap();
            ring.ready(slot, span);
            assert_eq!(ring.read(), span);
            assert_eq!(ring.take(), span);
            assert_eq!(ring.take(), None);
            assert_eq!(ring.read(), span);
        }
    }

    // Repeated or reversed counters and a zero period yield no measurement.
    #[test]
    fn only_positive_intervals_count() {
        assert_eq!(elapsed(4, 4, 1.0), None);
        assert_eq!(elapsed(5, 4, 1.0), None);
        assert_eq!(elapsed(4, 5, 0.0), None);
        assert_eq!(elapsed(4, 8, 1.5), Some(Duration::from_nanos(6)));
    }
}

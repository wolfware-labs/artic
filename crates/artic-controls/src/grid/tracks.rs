use artic_layout::{GridLength, finite};
use std::num::NonZeroUsize;

/// A contiguous, nonempty run of tracks.
#[derive(Clone, Copy)]
pub(super) struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    /// Clamps the first track and the exclusive end to the axis.
    pub(super) fn new(index: usize, length: NonZeroUsize, count: usize) -> Self {
        let start = index.min(count - 1);
        Self {
            start,
            end: start.saturating_add(length.get()).min(count),
        }
    }
}

/// One child's position within the grid.
#[derive(Clone, Copy)]
pub(super) struct Cell {
    pub columns: Span,
    pub rows: Span,
}

/// The strongest constraint in a span wins. Auto needs unconstrained space.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    Fixed,
    Star,
    Auto,
}

/// A track's sizing rule, content minimum, share of the extra space and resolved length.
struct Track {
    kind: Kind,
    minimum: f32,
    share: f32,
    size: f32,
}

impl Track {
    /// A star on an unbounded axis keeps its weight for arrange but measures as Auto.
    fn new(length: GridLength, available: f32) -> Self {
        let (kind, minimum, share) = match length {
            GridLength::Fixed(value) => (Kind::Fixed, finite::usable(value), 0.0),
            GridLength::Auto => (Kind::Auto, 0.0, 0.0),
            GridLength::Star(weight) => {
                let kind = if available.is_infinite() {
                    Kind::Auto
                } else {
                    Kind::Star
                };
                (kind, 0.0, finite::usable(weight))
            }
        };
        Self {
            kind,
            minimum,
            share,
            size: if kind == Kind::Star {
                f32::INFINITY
            } else {
                minimum
            },
        }
    }

    /// The track's length after sharing the remaining space.
    fn length(&self, extra: f32) -> f32 {
        finite::add(self.minimum, self.share * extra)
    }
}

/// Length committed to fixed tracks and Auto content.
fn minimum(tracks: &[Track]) -> f32 {
    tracks
        .iter()
        .map(|track| track.minimum)
        .fold(0.0, finite::add)
}

/// Converts raw weights to fractions without overflowing their sum.
fn star_shares(tracks: &mut [Track]) {
    let largest = tracks.iter().map(|track| track.share).fold(0.0, f32::max);
    if largest > 0.0 {
        let total: f32 = tracks.iter().map(|track| track.share / largest).sum();
        for track in tracks {
            track.share = (track.share / largest) / total;
        }
    }
}

/// All tracks along one axis, with at least one track even without definitions.
pub(super) struct Axis {
    tracks: Vec<Track>,
    available: f32,
    star_requirement: f32,
    spans: Vec<Vec<(usize, Span, f32)>>,
}

impl Axis {
    /// Starts fixed tracks at their usable length and assigns each star its weight fraction.
    pub(super) fn new(lengths: impl Iterator<Item = GridLength>, available: f32) -> Self {
        let mut tracks: Vec<_> = lengths
            .map(|length| Track::new(length, available))
            .collect();
        if tracks.is_empty() {
            tracks.push(Track::new(GridLength::default(), available));
        }
        star_shares(&mut tracks);
        Self {
            tracks,
            available,
            star_requirement: 0.0,
            spans: Vec::new(),
        }
    }

    /// The number of tracks, counting an implicit track.
    pub(super) fn len(&self) -> usize {
        self.tracks.len()
    }

    /// Auto takes precedence over Star, then Fixed.
    pub(super) fn kind(&self, span: Span) -> Kind {
        self.tracks[span.start..span.end]
            .iter()
            .fold(Kind::Fixed, |kind, track| kind.max(track.kind))
    }

    /// The length a child can use across all the tracks in its span.
    pub(super) fn constraint(&self, span: Span, kind: Kind) -> f32 {
        if kind == Kind::Auto {
            return f32::INFINITY;
        }
        self.tracks[span.start..span.end]
            .iter()
            .map(|track| track.size)
            .fold(0.0, finite::add)
    }

    /// Grows single tracks immediately and groups longer spans by length, keeping each child's
    /// index in document order to break ties.
    pub(super) fn grow(&mut self, index: usize, span: Span, desired: f32) {
        let count = span.end - span.start;
        if count == 1 {
            let track = &mut self.tracks[span.start];
            if track.kind == Kind::Auto {
                track.minimum = track.minimum.max(desired);
            }
        } else {
            if self.spans.len() < count {
                self.spans.resize_with(count, Vec::new);
            }
            self.spans[count - 1].push((index, span, desired));
        }
    }

    /// Splits each span's unmet demand equally over its Auto tracks, shortest spans first.
    fn grow_spans(&mut self) {
        for group in &mut self.spans {
            group.sort_by_key(|&(index, _, _)| index);
        }
        for (_, span, desired) in std::mem::take(&mut self.spans).into_iter().flatten() {
            let tracks = &mut self.tracks[span.start..span.end];
            let excess = desired - minimum(tracks);
            if excess <= 0.0 {
                continue;
            }
            let autos = tracks
                .iter()
                .filter(|track| track.kind == Kind::Auto)
                .count();
            if autos == 0 {
                continue;
            }
            let share = excess / autos as f32;
            for track in tracks.iter_mut().filter(|track| track.kind == Kind::Auto) {
                track.minimum = finite::add(track.minimum, share);
            }
        }
    }

    /// Spreads the spans first, then splits the remaining length among the stars.
    pub(super) fn resolve(&mut self) {
        self.grow_spans();
        if self.available.is_finite() {
            let extra = (self.available - minimum(&self.tracks)).max(0.0);
            for track in &mut self.tracks {
                track.size = track.length(extra);
            }
        }
    }

    /// The smallest total star space that would fit a child in this span.
    pub(super) fn require(&mut self, span: Span, desired: f32) {
        let tracks = &self.tracks[span.start..span.end];
        let share: f32 = tracks.iter().map(|track| track.share).sum();
        if share > 0.0 {
            let fixed = minimum(tracks);
            let requirement = (desired - fixed).max(0.0) / share;
            if requirement.is_finite() {
                self.star_requirement = self.star_requirement.max(requirement);
            }
        }
    }

    /// Fixed and Auto lengths plus as much of the star requirement as fits.
    pub(super) fn desired(&self) -> f32 {
        let minimum = minimum(&self.tracks);
        let extra = (self.available - minimum).max(0.0);
        finite::add(minimum, self.star_requirement.min(extra))
    }

    /// Returns the near edge of each track and the far edge of the final track.
    pub(super) fn offsets(&self, size: f32) -> Vec<f32> {
        let extra = (size - minimum(&self.tracks)).max(0.0);
        let mut offsets = Vec::with_capacity(self.tracks.len() + 1);
        let mut start = 0.0;
        for track in &self.tracks {
            offsets.push(start);
            start = finite::add(start, track.length(extra));
        }
        offsets.push(start);
        offsets
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use GridLength::{Fixed, Star};

    // Overflow in one requirement leaves the other children's finite requirements intact.
    #[test]
    fn skips_nonfinite_requirement() {
        let mut axis = Axis::new([Star(1e-30), Star(1.0)].into_iter(), 200.0);
        axis.require(Span { start: 1, end: 2 }, 50.0);
        axis.require(Span { start: 0, end: 1 }, f32::MAX);
        assert_eq!(axis.desired(), 50.0);
    }

    // A fixed part of a span contributes to the requested width before star shares apply.
    #[test]
    fn requirement_discounts_fixed_tracks() {
        let mut axis = Axis::new([Fixed(40.0), Star(1.0), Star(1.0)].into_iter(), 200.0);
        axis.require(Span { start: 0, end: 2 }, 100.0);
        assert_eq!(axis.desired(), 160.0);
    }
}

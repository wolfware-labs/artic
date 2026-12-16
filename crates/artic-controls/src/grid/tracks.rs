use artic_layout::{GridLength, finite};

/// One child's position within the grid.
pub(super) struct Cell {
    pub column: usize,
    pub row: usize,
}

/// A row or column and the minimum length it needs.
#[derive(Clone, Copy)]
struct Track {
    length: GridLength,
    minimum: f32,
}

/// All tracks along one axis, with at least one track even without definitions.
pub(super) struct Axis {
    tracks: Vec<Track>,
}

impl Axis {
    /// Starts fixed tracks at their usable length.
    pub(super) fn new(lengths: impl Iterator<Item = GridLength>) -> Self {
        let mut tracks: Vec<_> = lengths
            .map(|length| Track {
                length,
                minimum: match length {
                    GridLength::Fixed(value) => finite::usable(value),
                    _ => 0.0,
                },
            })
            .collect();
        if tracks.is_empty() {
            tracks.push(Track {
                length: GridLength::default(),
                minimum: 0.0,
            });
        }
        Self { tracks }
    }

    /// The number of tracks, counting an implicit track.
    pub(super) fn len(&self) -> usize {
        self.tracks.len()
    }

    /// The available length for a child on this track.
    pub(super) fn constraint(&self, index: usize, available: f32) -> f32 {
        let track = self.tracks[index];
        match track.length {
            GridLength::Fixed(_) => track.minimum,
            GridLength::Auto => f32::INFINITY,
            GridLength::Star(_) => available,
        }
    }

    /// Records the largest child where content determines the track length.
    pub(super) fn grow(&mut self, index: usize, desired: f32) {
        let track = &mut self.tracks[index];
        if !matches!(track.length, GridLength::Fixed(_)) {
            track.minimum = track.minimum.max(desired);
        }
    }

    /// The total length needed by the tracks.
    pub(super) fn desired(&self) -> f32 {
        self.tracks
            .iter()
            .map(|track| track.minimum)
            .fold(0.0, finite::add)
    }

    /// Returns the near edge of each track and the far edge of the final track.
    pub(super) fn offsets(&self, size: f32) -> Vec<f32> {
        let mut offsets = Vec::with_capacity(self.tracks.len() + 1);
        let mut start = 0.0;
        for track in &self.tracks {
            offsets.push(start);
            let length = match track.length {
                GridLength::Star(_) => size,
                _ => track.minimum,
            };
            start = finite::add(start, length);
        }
        offsets.push(start);
        offsets
    }
}

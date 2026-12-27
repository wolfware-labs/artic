//! What the scaling groups of the core benches share.

/// The sizes of a scaling group, each four times the one before: work linear in the size takes
/// about four times the instructions at each step.
pub const SCALES: [usize; 3] = [1_024, 4_096, 16_384];

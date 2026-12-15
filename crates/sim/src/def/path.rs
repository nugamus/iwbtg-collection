//! Paths (docs/ARCHITECTURE.md, M8). `crates/format` fills it.

use crate::num::Real;

/// One path. `path::advance` is the only code that reads it.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PathDef {
    /// Package path id.
    pub name: String,
    /// Points as (x, y, speed factor); the factor scales `path_speed` (100 = full speed, #1802).
    pub points: Vec<(Real, Real, Real)>,
    /// Closed path: the last point connects to the first.
    pub closed: bool,
    /// Smooth (curved) path, followed along its cut points (`crate::path`, #1802).
    pub smooth: bool,
    /// Smoothing precision: how many times each curve piece is cut in half.
    pub precision: u32,
}

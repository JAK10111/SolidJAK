// SPDX-License-Identifier: MIT
//! The adaptive roughing planner of MitCad (github.com/mitcad/Mitcad, 0.97.0, commit f6dbc104),
//! MIT, see LICENSE. Taken over for Solid JAK with only the modules the planner needs and without
//! their tests; what was changed is listed in README.md. Millimetres and mm/min.

#![allow(dead_code)]

pub mod geom;
pub mod ops;
pub mod stock;
pub mod stop;
pub mod tool;
pub mod toolpath;

pub use geom::{Contour, Region, Vertex};
pub use tool::{Cutting, EntryFeeds, Tool, ToolShape};
pub use toolpath::{Motion, Move, Toolpath};

/// A triangle mesh (mm).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TriMesh {
    pub vertices: Vec<[f64; 3]>,
    /// Indices into `vertices`.
    pub triangles: Vec<[u32; 3]>,
}

/// Why an operation or a post run could not be made: `message` says it
/// in words for the person using the app; `at`, when the refusal is about
/// a place (a lead or an extension that runs into the part, mitcad#3079),
/// that place in work coordinates, for the caller to show (the message
/// never gives coordinates); `detail` the same sentence for agents and the
/// log, where theirs is worded otherwise (a height without its unit,
/// mitcad#6648).
#[derive(Clone, Debug, PartialEq)]
pub struct CamError {
    pub message: String,
    pub at: Option<[f64; 3]>,
    pub detail: Option<String>,
    /// There is only nothing to cut where the operation was asked to: of
    /// several areas the others can still be cut.
    pub nothing: bool,
}

/// What an operation that was made tells about a place in it (mitcad#6644):
/// `message` for the person, without coordinates; `at` the place in work
/// coordinates, for the caller to show; `detail` the same sentence with the
/// coordinates, for agents and the log.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedNote {
    pub message: String,
    pub detail: String,
    pub at: [f64; 3],
}

// (A place's coordinates are finite numbers: an error equals itself.)
impl Eq for CamError {}

impl CamError {
    pub fn new(message: impl Into<String>) -> Self {
        CamError {
            message: message.into(),
            at: None,
            detail: None,
            nothing: false,
        }
    }

    /// The refusal of an area with nothing to cut in it.
    pub fn nothing(message: impl Into<String>) -> Self {
        CamError {
            nothing: true,
            ..CamError::new(message)
        }
    }

    /// The refusal about the place `at` (work coordinates).
    pub fn placed_at(mut self, at: [f64; 3]) -> Self {
        self.at = Some(at);
        self
    }

    /// The refusal with `detail` for agents and the log (mitcad#6648).
    pub fn detailed(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

impl std::fmt::Display for CamError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CamError {}

/// Solid JAK: the area of `region` that stays `by` off its outlines (mm), in its separate parts.
pub fn inset(region: &Region, by: f64) -> Vec<Region> {
    ops::roughing::regions_of(&ops::pocket::shape_offset(&ops::pocket::region_shape(region), by))
}

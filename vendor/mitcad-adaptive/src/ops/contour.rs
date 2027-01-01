// SPDX-License-Identifier: MIT
//! What pockets and the planner share with MitCad's contours.

use cavalier_contours::polyline::{PlineSource, Polyline};
use cavalier_contours::shape_algorithms::Shape;
use serde::{Deserialize, Serialize};

use super::Depths;
use crate::CamError;
use crate::geom::Contour;

/// The last depths of a contour cut finer (Finishing Stepdowns
/// and Finishing Stepdown).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FinishingStepdowns {
    /// Finishing Stepdowns: how many (0 or more).
    pub count: u32,
    /// Finishing Stepdown: how deep each (mm).
    pub stepdown: f64,
}

/// Multiple Finishing Passes on a contour: `passes` passes in
/// all beside each closed outline, the final one at the wall (the tool's
/// radius plus the stock to leave), the others each `stepover` further out
/// into the waste, cut outermost first.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FinishingPasses {
    /// Number of Finishing Passes (1 or more).
    pub passes: u32,
    /// The stepover between the finishing passes (mm).
    pub stepover: f64,
}

fn pline_contour(p: &Polyline<f64>, reverse: bool) -> Contour {
    let c = Contour::from_pline(p);
    if reverse && p.vertex_count() > 1 {
        c.reversed()
    } else {
        c
    }
}

/// The outlines of an offset shape, reversed when `reverse`. An outline
/// that shrank to a point is left out; one that shrank to a line is kept
/// (the tool running along it clears the middle).
pub(crate) fn shape_loops(shape: &Shape<f64>, reverse: bool) -> Vec<Contour> {
    shape
        .ccw_plines
        .iter()
        .chain(shape.cw_plines.iter())
        .filter(|p| p.polyline.vertex_count() > 1 && p.polyline.path_length() > 1e-3)
        .map(|p| pline_contour(&p.polyline, reverse))
        .collect()
}

/// The depths of a cut, top to bottom: its last ones the finishing
/// stepdowns, those above them even at the step down (a Contour's and a
/// Pocket's Finishing Stepdowns).
pub(crate) fn finer_levels(
    d: Depths,
    stepdowns: Option<FinishingStepdowns>,
) -> Result<Vec<f64>, CamError> {
    let Some(f) = stepdowns.filter(|f| f.count > 0) else {
        return d.levels();
    };
    if f.count > 100 {
        return Err(CamError::new(
            "An operation has 0 to 100 finishing stepdowns.",
        ));
    }
    if !(f.stepdown.is_finite() && f.stepdown > 0.0) {
        return Err(CamError::new(
            "The finishing stepdown must be more than zero.",
        ));
    }
    // The whole cut checked as without them first.
    d.levels()?;
    let finishing = f.stepdown * f64::from(f.count);
    let total = d.top - d.bottom;
    if finishing > total + 1e-6 {
        return Err(CamError::new(
            "The finishing stepdowns go deeper than the cut: make them fewer or smaller.",
        ));
    }
    let mut out = if finishing < total - 1e-6 {
        Depths {
            bottom: d.bottom + finishing,
            ..d
        }
        .levels()?
    } else {
        Vec::new()
    };
    out.extend(
        (0..f.count)
            .rev()
            .map(|k| d.bottom + f.stepdown * f64::from(k)),
    );
    Ok(out)
}

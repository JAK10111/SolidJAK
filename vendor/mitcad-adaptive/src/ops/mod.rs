// SPDX-License-Identifier: MIT
//! What the planner needs of MitCad's operations.

use serde::{Deserialize, Serialize};

use crate::CamError;
use crate::geom::POS_EPS;
use crate::tool::{Cutting, Tool, ToolShape};

pub mod adaptive;
pub mod contour;
pub mod entry;
pub(crate) mod path;
pub mod pocket;
pub mod pocket_outside;
pub mod roughing;
pub mod surface;
pub(crate) mod zlevel;

pub use adaptive::{Adaptive, EarlierCut, engagement_of_depth};
pub use entry::Entry;
pub use pocket::PocketOp;
pub use roughing::{Roughing3dOp, Told, roughing_after, roughing_told};
pub use surface::Surface;

/// The depths an operation cuts between: from `top` down to `bottom` in
/// passes of at most `step_down`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Depths {
    /// Z of the material's top where the cut starts.
    pub top: f64,
    /// Z of the final floor.
    pub bottom: f64,
    /// The deepest pass (mm), more than zero.
    pub step_down: f64,
}

impl Depths {
    /// The Z of each pass, top to bottom, the passes equal in depth.
    pub fn levels(&self) -> Result<Vec<f64>, CamError> {
        let total = self.top - self.bottom;
        if !(self.top.is_finite() && self.bottom.is_finite()) {
            return Err(CamError::new("The depths must be numbers."));
        }
        if total <= 0.0 {
            return Err(CamError::new("The bottom must be below the top."));
        }
        if !(self.step_down.is_finite() && self.step_down > 0.0) {
            return Err(CamError::new("The step down must be more than zero."));
        }
        // A depth a hair over a whole number of steps (a stock top a
        // bounding box's tolerance above the part, 0.0000001 mm) is that
        // many passes, not one more (mitcad#3011): the slack is a length,
        // the position tolerance, but never more than a thousandth of a
        // very short step, so no pass runs noticeably deeper than the step.
        let slack = POS_EPS.min(self.step_down * 1e-3);
        let n = ((total - slack) / self.step_down).ceil().max(1.0) as usize;
        Ok((1..=n)
            .map(|i| {
                if i == n {
                    self.bottom
                } else {
                    self.top - total * i as f64 / n as f64
                }
            })
            .collect())
    }
}

/// The heights the tool moves at between cuts.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Heights {
    /// Rapids between features and at the start and end, clear of the
    /// stock and the clamps.
    pub clearance: f64,
    /// Rapids end here above the material before a plunge at the plunge
    /// feed; between `top` and `clearance`. The tool lifts here between
    /// passes.
    pub retract: f64,
    /// Feed Height (LK4a): where the rapid down before a plunge or an
    /// entry ends, the feed starting there; between `top` and `retract`.
    /// None: at `retract`, as before (files without it unchanged).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feed: Option<f64>,
}

impl Heights {
    pub fn validate(&self, top: f64) -> Result<(), CamError> {
        if !(self.clearance.is_finite() && self.retract.is_finite()) {
            return Err(CamError::new("The heights must be numbers."));
        }
        if self.retract < top {
            return Err(CamError::new(
                "The retract height must not be below the top.",
            ));
        }
        if self.clearance < self.retract {
            return Err(CamError::new(
                "The clearance height must not be below the retract height.",
            ));
        }
        if let Some(feed) = self.feed {
            if !feed.is_finite() {
                return Err(CamError::new("The heights must be numbers."));
            }
            if feed < top - 1e-9 {
                return Err(CamError::new("The feed height must not be below the top."));
            }
            if feed > self.retract + 1e-9 {
                return Err(CamError::new(
                    "The feed height must not be above the retract height.",
                ));
            }
        }
        Ok(())
    }

    /// Where the rapid down before a plunge or an entry ends (LK4a): the
    /// Feed Height, else the retract height.
    pub fn approach(&self) -> f64 {
        self.feed.unwrap_or(self.retract)
    }
}

/// Which way the tool runs along a wall, for a clockwise spindle (M3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// The cutter's edge meets the material at full chip thickness: the
    /// material on the right of the travel. The usual choice on rigid
    /// machines and for finishing.
    #[default]
    Climb,
    /// The material on the left of the travel.
    Conventional,
}

/// What every milling operation needs of its tool and speeds.
pub(crate) fn check_mill(tool: &Tool, cutting: &Cutting, depths: &Depths) -> Result<(), CamError> {
    check_cutter(tool, cutting, depths, false)
}

/// [`check_mill`], with a V-bit (an engraving cutter or a chamfer mill)
/// also taken when `v_bit`: its tip traces a line, as Contour on the line
/// does (mitcad#2589).
pub(crate) fn check_cutter(
    tool: &Tool,
    cutting: &Cutting,
    depths: &Depths,
    v_bit: bool,
) -> Result<(), CamError> {
    tool.validate().map_err(CamError::new)?;
    cutting.validate().map_err(CamError::new)?;
    let traces = v_bit && matches!(tool.shape, ToolShape::VBit { .. });
    if !tool.shape.flat_bottom() && !traces {
        return Err(CamError::new(
            "The operation needs a flat or bull nose end mill; this tool's end is not flat.",
        ));
    }
    if depths.step_down > tool.flute_length + 1e-9 {
        return Err(CamError::new(
            "The step down is deeper than the tool's flutes are long.",
        ));
    }
    if depths.top - depths.bottom > tool.length + 1e-9 {
        return Err(CamError::new(
            "The cut is deeper than the tool sticks out of its holder.",
        ));
    }
    Ok(())
}


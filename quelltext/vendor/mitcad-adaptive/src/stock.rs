// SPDX-License-Identifier: MIT
//! The end of a tool as a height above its tip.

use crate::tool::{Tool, ToolShape, Undercut};

/// The cutting end's profile above its tip.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Profile {
    Flat,
    Ball,
    /// A flat middle to `flat` from the axis, then a quarter round of
    /// `corner`.
    Bull {
        flat: f64,
        corner: f64,
    },
    /// Flat to `tip` from the axis, then rising `slope` mm per mm.
    Cone {
        tip: f64,
        slope: f64,
    },
}

/// A tool's cutting end as the simulation sweeps it (the module's
/// documentation).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cutter {
    pub radius: f64,
    profile: Profile,
    /// An undercut tool's head and stem: at a feed it takes off only what
    /// it takes from above ([`Cutter::whole`] for a rapid).
    undercut: Option<Undercut>,
}

impl Cutter {
    pub fn of(tool: &Tool) -> Cutter {
        let radius = tool.radius().max(0.0);
        let cone = |tip: f64, angle: f64| {
            let half = (angle.clamp(1.0, 179.0) / 2.0).to_radians();
            Profile::Cone {
                tip: tip.clamp(0.0, radius),
                slope: 1.0 / half.tan(),
            }
        };
        let profile = match tool.shape {
            ToolShape::FlatEndMill => Profile::Flat,
            ToolShape::BallEndMill => Profile::Ball,
            ToolShape::BullNose { corner_radius } => {
                let corner = corner_radius.clamp(0.0, radius);
                if corner > 0.0 {
                    Profile::Bull {
                        flat: radius - corner,
                        corner,
                    }
                } else {
                    Profile::Flat
                }
            }
            ToolShape::Drill { point_angle } => cone(0.0, point_angle),
            ToolShape::VBit {
                angle,
                tip_diameter,
            } => cone(tip_diameter / 2.0, angle),
            ToolShape::Lollipop { .. } => Profile::Ball,
            ToolShape::Dovetail { .. } => Profile::Flat,
        };
        Cutter {
            radius,
            profile,
            undercut: tool.undercut(),
        }
    }

    /// The cutting end's height above the tip at `r` from the axis (`r`
    /// taken within the radius).
    pub fn height(&self, r: f64) -> f64 {
        let r = r.clamp(0.0, self.radius);
        match self.profile {
            Profile::Flat => 0.0,
            Profile::Ball => self.radius - (self.radius * self.radius - r * r).max(0.0).sqrt(),
            Profile::Bull { flat, corner } => {
                if r <= flat {
                    0.0
                } else {
                    let d = r - flat;
                    corner - (corner * corner - d * d).max(0.0).sqrt()
                }
            }
            Profile::Cone { tip, slope } => (r - tip).max(0.0) * slope,
        }
    }
}

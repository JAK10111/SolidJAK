// SPDX-License-Identifier: MIT
//! Offset pocketing: a region (an outline with islands) is cleared down
//! to its floor by loops of the tool center at equal offsets from the
//! walls, from the middle outwards, so that every loop but the first cuts
//! at most the stepover. The last loop is the wall's (the tool radius
//! plus the stock to leave from it).
//!
//! Coverage: two loops `stepover` apart leave a flat floor between them
//! while `stepover` is at most the width the tool's end cuts flat (its
//! diameter for a flat end mill, the diameter less twice the corner
//! radius for a bull nose: wider loops leave ridges up to the corner
//! radius high, mitcad#2591); at a corner of angle `a` the loops are
//! `stepover / sin(a / 2)` apart along its bisector, so the default
//! stepover (40 % of that width) clears corners down to about 47 degrees.
//! When the next loop at a full stepover vanishes, loops at a quarter of
//! that width follow until nothing is left farther than that from the
//! last one: the middle is cleared too. The walls and islands keep the
//! tool's outside radius (and the stock to leave) whatever its end.

use cavalier_contours::core::math::Vector2;
use cavalier_contours::polyline::{PlineSource, Polyline};
use cavalier_contours::shape_algorithms::Shape;
use serde::{Deserialize, Serialize};

use super::adaptive::{Adaptive, adaptive_pocket_in};
use super::contour::{FinishingPasses, FinishingStepdowns, finer_levels, shape_loops};
use super::entry::{Entry, EntrySpace, enter};
use super::path::{self, Path};
use super::{Depths, Direction, Heights, check_mill};
use crate::CamError;
use crate::geom::{Contour, POS_EPS, Region};
use crate::tool::{Cutting, Tool, ToolShape, fmt_mm};
use crate::toolpath::{PathBuilder, Toolpath};

/// The distance between a pocket's loops when it sets none, as a share of
/// the width the tool's end cuts flat (3D roughing's pockets: of its
/// diameter); the operation panels show it (mitcad#2813).
pub const DEFAULT_STEPOVER_SHARE: f64 = 0.4;

/// A pocket operation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PocketOp {
    pub region: Region,
    /// The distance between loops (mm); at most the width the tool's end
    /// cuts flat ([`Tool::flat_width`]). `None`: 40 % of that width.
    #[serde(default)]
    pub stepover: Option<f64>,
    #[serde(default)]
    pub direction: Direction,
    pub depths: Depths,
    pub heights: Heights,
    /// Material left on the walls and islands (mm).
    #[serde(default)]
    pub stock_to_leave: f64,
    pub cutting: Cutting,
    /// How the tool goes down where a cut starts in the material.
    #[serde(default)]
    pub entry: Entry,
    /// Clear with an engagement-limited path instead of the offset
    /// loops (`stepover` is then not used).
    #[serde(default)]
    pub adaptive: Option<Adaptive>,
    /// The walls as their own passes (Finishing Passes, Finish
    /// Feedrate, Repeat Finishing Pass, Finishing Overlap); none: the last
    /// roughing loop is the wall's.
    #[serde(flatten)]
    pub finish: PocketFinishing,
}

/// A pocket's finishing: the walls' passes after the roughing loops, with
/// the side of the tool. Left out, the toolpath is the one made before.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PocketFinishing {
    /// Finishing Passes: `passes` loops round the walls,
    /// `stepover` apart, the last at the wall; the roughing loops stop
    /// `passes × stepover` short of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finishing: Option<FinishingPasses>,
    /// Finish Feedrate: the wall loops' feed (mm/min); none: the
    /// cutting feed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finish_feed: Option<f64>,
    /// Repeat Finishing Pass: round each wall a second time.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub repeat_finishing: bool,
    /// Finishing Overlap: how far each wall loop runs on past its
    /// start (mm), so the start leaves no mark.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub finishing_overlap: f64,
    /// Finishing Stepdowns and Finishing Stepdown: the last
    /// depths finer, those above even at the step down.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finishing_stepdowns: Option<FinishingStepdowns>,
    /// Order by Step: the roughing at every depth, then each
    /// finishing pass down through every depth; off, each depth roughed
    /// and finished before the next.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub order_by_step: bool,
    /// Stock Contours: the stock's outline in the work plane (its
    /// lowest and highest corner). The region's outer outline is then
    /// open: the area round its islands out to the stock is cleared from
    /// the outside in ([`super::pocket_outside`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stock_contours: Option<[[f64; 2]; 2]>,
    /// With `stock_contours`: how much farther outside the stock the tool
    /// comes down and the outermost cuts start (Stock Offset,
    /// mm); none, 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stock_offset: Option<f64>,
    /// Predrill Positions of an adaptive clearing: where a hole is drilled
    /// for the tool to go down, trusted. A closed area with one in it is
    /// gone down into there, straight, at the plunge feed, and cleared from
    /// there out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub predrill: Vec<[f64; 2]>,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

impl PocketFinishing {
    /// The finishing passes and their stepover, (0, 0) without; refused in
    /// words when out of range.
    pub(crate) fn passes(&self) -> Result<(u32, f64), CamError> {
        if !self.finish_feed.is_none_or(|f| f.is_finite() && f > 0.0) {
            return Err(CamError::new("The finish feedrate must be more than zero."));
        }
        if !(self.finishing_overlap.is_finite() && self.finishing_overlap >= 0.0) {
            return Err(CamError::new("The finishing overlap must be zero or more."));
        }
        let Some(f) = self.finishing else {
            return Ok((0, 0.0));
        };
        if !(1..=100).contains(&f.passes) {
            return Err(CamError::new("A pocket has 1 to 100 finishing passes."));
        }
        if !(f.stepover.is_finite() && f.stepover > 0.0) {
            return Err(CamError::new(
                "The finishing passes' stepover must be more than zero.",
            ));
        }
        Ok((f.passes, f.stepover))
    }
}

impl PocketOp {
    /// The distance between the loops of the pocket: its stepover, or 40 %
    /// of the width the tool's end cuts flat.
    pub fn stepover_for(&self, tool: &Tool) -> f64 {
        self.stepover_across(tool.flat_width())
    }

    /// The distance between loops spaced for a floor `width` wide under
    /// the tool ([`Room::width`]).
    fn stepover_across(&self, width: f64) -> f64 {
        self.stepover.unwrap_or(width * DEFAULT_STEPOVER_SHARE)
    }
}

/// A tool whose end has no flat (a bull nose whose corner radius is its
/// whole radius) cannot clear a pocket's floor, as a ball end mill cannot
/// (mitcad#2591); the others without a flat refused in [`check_mill`]'s
/// words.
pub(crate) fn check_flat_end(tool: &Tool) -> Result<(), CamError> {
    // A corner radius beyond the radius is the tool's own error.
    tool.validate().map_err(CamError::new)?;
    if tool.flat_width() > 1e-6 {
        return Ok(());
    }
    let message = if matches!(tool.shape, ToolShape::BullNose { .. }) {
        "The operation needs an end mill with a flat end; this bull nose's corner radius is its \
         whole radius, so its end is round like a ball end mill's."
    } else {
        "The operation needs a flat or bull nose end mill; this tool's end is not flat."
    };
    Err(CamError::new(message))
}

/// Where a pocket's tool center may go: inside `region` and at least
/// `clear` from its outlines. A pocket's own is its region with the
/// tool's radius and the stock to leave kept from the walls ([`Room::of`]);
/// 3D roughing gives the area its center may go at a level itself, kept a
/// margin from its edges, so that the boundary's islands and inward
/// corners hold however narrow they are next to the tool (mitcad#1829).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Room<'a> {
    pub region: &'a Region,
    pub clear: f64,
    /// The width of floor the tool cuts flat, which spaces the loops: a
    /// pocket's is the tool's flat width (mitcad#2591); 3D roughing, which
    /// takes the tool as its cylinder, gives the diameter.
    pub width: f64,
    /// Rest machining: what operations before cut of the floor.
    pub rest: Option<&'a super::adaptive::Rest>,
    /// Where an area too small for the tool is told, and left for a smaller
    /// one; without it such an area refuses the pocket.
    pub left: Option<&'a Left>,
}

/// What is told of a 3D level's pockets: the places of areas left uncut, as
/// too small for the tool, and how far a cut goes over the load.
#[derive(Debug, Default)]
pub(crate) struct Left {
    places: std::sync::Mutex<Vec<Spot>>,
    /// Places a cut was left out at, as it would go well over the load.
    tight: std::sync::Mutex<Vec<Spot>>,
    over: std::sync::Mutex<f64>,
    /// The smallest cutting radius taken in place of the one asked for.
    radius: std::sync::Mutex<Option<f64>>,
}

/// A place left uncut, with the box of the part of the tool's room it is
/// in where that is known: a plan tried from another start tells another
/// place of it.
type Spot = ([f64; 3], Option<[[f64; 2]; 2]>);

impl Left {
    /// The most a cut may go over the load, a share of it, where no plan
    /// within it is found: a little is told, more is refused.
    pub(crate) const MOST_OVER: f64 = 0.3;

    pub(crate) fn add(&self, at: [f64; 3]) {
        self.add_spot((at, None));
    }

    /// `at`, in the part of the tool's room `walls` round it.
    pub(crate) fn add_in(&self, at: [f64; 3], walls: &Shape<f64>) {
        let v = Vector2::new(at[0], at[1]);
        let part = walls
            .ccw_plines
            .iter()
            .filter_map(|p| {
                let away = match p.polyline.winding_number(v) {
                    0 => p.polyline.closest_point(v, 1e-9)?.distance,
                    _ => 0.0,
                };
                Some((away, p.polyline.extents()?))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, b)| [[b.min_x, b.min_y], [b.max_x, b.max_y]]);
        self.add_spot((at, part));
    }

    fn add_spot(&self, spot: Spot) {
        self.places
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(spot);
    }

    /// A cut at `at` was left out, as it would go over the load.
    pub(crate) fn add_tight(&self, at: [f64; 3]) {
        self.tight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((at, None));
    }

    /// The places told of so far where a cut was left out, taken off it.
    pub(crate) fn take_tight(&self) -> Vec<[f64; 3]> {
        let mut tight = self
            .tight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        tight.drain(..).map(|(at, _)| at).collect()
    }

    /// A cut taken goes this share of the load over it.
    pub(crate) fn add_over(&self, share: f64) {
        let mut over = self
            .over
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *over = over.max(share);
    }

    /// All that `other` tells too.
    pub(crate) fn add_all(&self, other: &Left) {
        for at in other
            .places
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
        {
            self.add_spot(*at);
        }
        for (at, _) in other
            .tight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
        {
            self.add_tight(*at);
        }
        self.add_over(other.over());
        if let Some(radius) = other.radius() {
            self.add_radius(radius);
        }
    }

    /// A level was cleared with this smaller cutting radius.
    pub(crate) fn add_radius(&self, radius: f64) {
        let mut least = self
            .radius
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *least = Some(least.map_or(radius, |r| r.min(radius)));
    }

    pub(crate) fn radius(&self) -> Option<f64> {
        *self
            .radius
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn over(&self) -> f64 {
        *self
            .over
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The places, the highest first, each told once (a plan is tried more
    /// than once): those of one part of the tool's room on a level, or
    /// within `near` of each other there, together.
    fn spots(told: &std::sync::Mutex<Vec<Spot>>, near: f64) -> Vec<Spot> {
        let mut told = told
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        told.sort_by(|(a, _), (b, _)| {
            b[2].total_cmp(&a[2])
                .then(a[0].total_cmp(&b[0]))
                .then(a[1].total_cmp(&b[1]))
        });
        let mut out: Vec<Spot> = Vec::new();
        for p in told {
            if !out
                .iter()
                .any(|q| (q.0[2] - p.0[2]).abs() < 1e-6 && same_area(q, &p, near))
            {
                out.push(p);
            }
        }
        out
    }

    pub(crate) fn places(&self, near: f64) -> Vec<[f64; 3]> {
        Left::spots(&self.places, near)
            .iter()
            .map(|s| s.0)
            .collect()
    }

    /// The areas as they are seen from above, for the notes: one left on
    /// several levels once, at its highest.
    pub(crate) fn areas(&self, near: f64) -> Vec<[f64; 3]> {
        Left::from_above(&self.places, near)
    }

    /// The places where a cut was left out, as [`Left::areas`].
    pub(crate) fn tight_areas(&self, near: f64) -> Vec<[f64; 3]> {
        Left::from_above(&self.tight, near)
    }

    fn from_above(told: &std::sync::Mutex<Vec<Spot>>, near: f64) -> Vec<[f64; 3]> {
        let mut out: Vec<Spot> = Vec::new();
        for p in Left::spots(told, near) {
            if !out.iter().any(|q| same_area(q, &p, near)) {
                out.push(p);
            }
        }
        out.iter().map(|s| s.0).collect()
    }
}

/// Whether two places left are of one area: each in the other's part of the
/// tool's room, or `near` it.
fn same_area(a: &Spot, b: &Spot, near: f64) -> bool {
    let within = |p: [f64; 3], part: &Option<[[f64; 2]; 2]>| {
        part.is_some_and(|[lo, hi]| (0..2).all(|i| p[i] >= lo[i] - 1e-3 && p[i] <= hi[i] + 1e-3))
    };
    (a.0[0] - b.0[0]).hypot(a.0[1] - b.0[1]) < near || (within(a.0, &b.1) && within(b.0, &a.1))
}

impl<'a> Room<'a> {
    /// The room of a pocket: its region, the tool's radius and the stock
    /// to leave from the walls.
    pub(crate) fn of(op: &'a PocketOp, tool: &Tool) -> Room<'a> {
        Room {
            region: &op.region,
            clear: tool.radius() + op.stock_to_leave,
            width: tool.flat_width(),
            rest: None,
            left: None,
        }
    }
}

/// One loop of the pocket at one depth, with its distance from the walls.
#[derive(Clone, Debug, PartialEq)]
pub struct PocketLoop {
    pub contour: Contour,
    /// The offset from the outlines of the region the tool's center keeps
    /// inside (mm): the pocket's region unless 3D roughing gives its own.
    pub offset: f64,
}

/// The loops of a pocket at one depth in cutting order (the innermost
/// first), each oriented for the operation's direction.
pub fn pocket_loops(op: &PocketOp, tool: &Tool) -> Result<Vec<PocketLoop>, CamError> {
    check_flat_end(tool)?;
    loops_in(op, tool, Room::of(op, tool))
}

/// The pocket's stepover across a floor `width` wide, refused in words
/// when out of range; with the stock to leave checked.
pub(crate) fn checked_stepover(op: &PocketOp, tool: &Tool, width: f64) -> Result<f64, CamError> {
    let stepover = op.stepover_across(width);
    if !(stepover.is_finite() && stepover > 0.0) {
        return Err(CamError::new("The stepover must be more than zero."));
    }
    if stepover > tool.diameter + 1e-9 {
        return Err(CamError::new(
            "The stepover must not be more than the tool's diameter.",
        ));
    }
    if stepover > width + 1e-9 {
        // Loops farther apart than the flat of a bull nose's end leave
        // ridges on the floor between them (mitcad#2591).
        return Err(CamError::new(format!(
            "The stepover must not be more than the flat of the tool's end, {} mm (its diameter \
             less twice its corner radius): wider passes leave ridges on the floor between them.",
            fmt_mm(width)
        )));
    }
    if !(op.stock_to_leave.is_finite() && op.stock_to_leave >= 0.0) {
        return Err(CamError::new("The stock to leave must be zero or more."));
    }
    Ok(stepover)
}

/// The loops of a pocket whose tool center keeps inside `room`.
pub(crate) fn loops_in(
    op: &PocketOp,
    tool: &Tool,
    room: Room,
) -> Result<Vec<PocketLoop>, CamError> {
    op.region.validate().map_err(CamError::new)?;
    room.region.validate().map_err(CamError::new)?;
    let stepover = checked_stepover(op, tool, room.width)?;
    let (passes, finish_step) = op.finish.passes()?;
    let shape = region_shape(room.region);
    let first = room.clear;
    let mut rings: Vec<(f64, Shape<f64>)> = Vec::new();
    // The finishing passes' loops, the wall's first; the roughing loops
    // from beyond the last of them. A finishing loop with no room (a
    // narrow pocket) ends them; the wall's must fit.
    for k in 0..passes {
        let d = first + finish_step * f64::from(k);
        let s = islands::region_offset(&shape, d);
        if is_empty(&s) {
            break;
        }
        rings.push((d, s));
    }
    let mut d = first + finish_step * f64::from(passes);
    // A quarter of the flat width: what is left round the middle is within
    // the flat of the last loop's end.
    let small = room.width * 0.25;
    loop {
        crate::stop::check()?;
        let s = islands::region_offset(&shape, d);
        if is_empty(&s) {
            break;
        }
        rings.push((d, s));
        d += stepover;
    }
    if rings.is_empty() {
        return Err(CamError::new("The tool does not fit into the pocket."));
    }
    // The middle: loops at a quarter of the flat width (half the radius
    // of a flat end mill) until nothing is left beyond the reach of the
    // last one.
    let mut last = rings.last().expect("a ring").0;
    loop {
        crate::stop::check()?;
        let s = islands::region_offset(&shape, last + small);
        if is_empty(&s) || small < POS_EPS {
            break;
        }
        last += small;
        rings.push((last, s));
    }
    // The pocket may fall into parts (a waist narrower than the tool): each
    // part, the area within one of the wall loops, is cleared on its own
    // before the next.
    let walls: Vec<Contour> = rings[0]
        .1
        .ccw_plines
        .iter()
        .map(|p| Contour::from_pline(&p.polyline))
        .collect();
    rings.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut parts: Vec<Vec<PocketLoop>> = vec![Vec::new(); walls.len().max(1)];
    for (offset, s) in &rings {
        // Cutting outwards leaves the material outside each loop round the
        // middle and inside each loop round an island: the shape's own
        // orientations put it on the right (climb).
        for contour in shape_loops(s, false) {
            let probe = contour.vertices[0].pos();
            let part = walls
                .iter()
                .position(|w| w.contains(probe) || on_outline(w, probe))
                .unwrap_or(0);
            let contour = if op.direction == Direction::Conventional {
                contour.reversed()
            } else {
                contour
            };
            parts[part].push(PocketLoop {
                contour,
                offset: *offset,
            });
        }
    }
    Ok(parts.into_iter().flatten().collect())
}

fn on_outline(c: &Contour, p: [f64; 2]) -> bool {
    c.vertices
        .iter()
        .any(|v| (v.x - p[0]).hypot(v.y - p[1]) <= 1e-6)
}

/// The region's outlines as the offsets take them: islands that overlap
/// or nest made one first (mitcad#5747, [`islands::offset_shape`]).
pub(crate) fn region_shape(region: &Region) -> Shape<f64> {
    islands::offset_shape(region)
}

pub(crate) fn is_empty(s: &Shape<f64>) -> bool {
    s.ccw_plines.iter().all(|p| p.polyline.vertex_count() < 2)
}

/// The shape's offset `d` in from its outlines (out where `d` is
/// negative), as every operation that offsets closed outlines takes it:
/// Pocket's rings ([`islands::region_offset`]), which find where pieces
/// cross whatever their length (mitcad#5770, mitcad#5918).
pub(crate) fn shape_offset(shape: &Shape<f64>, d: f64) -> Shape<f64> {
    islands::region_offset(shape, d)
}

/// An open outline's offset `d` to its left (its right where `d` is
/// negative), crossings found as [`shape_offset`] finds them
/// ([`islands::open_offset`], mitcad#5918).
pub(crate) fn open_offset(p: &Polyline<f64>, d: f64) -> Vec<Polyline<f64>> {
    islands::open_offset(p, d)
}

/// Whether the tool center can go straight from `a` to `b` inside the
/// region kept `clear` from its walls (the wall loop's offset less a
/// hair), without crossing any of its outlines.
pub(crate) fn link_inside(allowed: &Shape<f64>, a: [f64; 2], b: [f64; 2]) -> bool {
    let mut seg = Polyline::new();
    cavalier_contours::polyline::PlineSourceMut::add(&mut seg, a[0], a[1], 0.0);
    cavalier_contours::polyline::PlineSourceMut::add(&mut seg, b[0], b[1], 0.0);
    let all = allowed.ccw_plines.iter().chain(allowed.cw_plines.iter());
    let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let inside = |p: [f64; 2]| {
        let outer = allowed
            .ccw_plines
            .iter()
            .any(|o| Contour::from_pline(&o.polyline).contains(p));
        let hole = allowed
            .cw_plines
            .iter()
            .any(|h| Contour::from_pline(&h.polyline).contains(p));
        outer && !hole
    };
    if !(inside(a) && inside(b) && inside(mid)) {
        return false;
    }
    for p in all {
        let found = seg.find_intersects(&p.polyline);
        if !found.basic_intersects.is_empty() || !found.overlapping_intersects.is_empty() {
            return false;
        }
    }
    true
}

/// Whether a circle of the tool center (`c`, `radius`) stays inside the
/// region and `wall` from its outlines.
pub(crate) fn pocket_fits(region: &Region, wall: f64, c: [f64; 2], radius: f64) -> bool {
    path::inside_region(region, c) && path::region_distance(region, c) >= wall + radius - 1e-6
}

/// The toolpath of a pocket operation.
pub fn pocket(op: &PocketOp, tool: &Tool) -> Result<Toolpath, CamError> {
    check_flat_end(tool)?;
    if let Some(op) = super::adaptive::dev_clip(op)? {
        return pocket_in(&op, tool, Room::of(&op, tool));
    }
    let path = pocket_in(op, tool, Room::of(op, tool))?;
    checked(op, tool, path, op.depths.top)
}

/// The offset loops' toolpath checked against the pocket's region below
/// `top`, the top of its material (mitcad#5747,
/// [`islands::check_clearance`]): refused at the place where it would
/// cut into a wall or an island. Adaptive clearing and Stock Contours,
/// which clear from outside the region's outline, keep their own checks.
fn checked(op: &PocketOp, tool: &Tool, path: Toolpath, top: f64) -> Result<Toolpath, CamError> {
    if op.adaptive.is_none() && op.finish.stock_contours.is_none() {
        islands::check_clearance(&op.region, Room::of(op, tool).clear, top, &path)?;
    }
    Ok(path)
}

/// The toolpath of a pocket whose tool center keeps inside `room`; the
/// operation's region is the material it clears.
pub(crate) fn pocket_in(op: &PocketOp, tool: &Tool, room: Room) -> Result<Toolpath, CamError> {
    if let Some(stock) = op.finish.stock_contours {
        if let Some(a) = &op.adaptive {
            return super::adaptive::adaptive_outside_in(op, tool, a, stock, room.rest);
        }
        return super::pocket_outside::outside_in(op, tool, stock);
    }
    if let Some(a) = &op.adaptive {
        return adaptive_pocket_in(op, tool, a, room);
    }
    check_mill(tool, &op.cutting, &op.depths)?;
    op.heights.validate(op.depths.top)?;
    op.entry.validate()?;
    let levels = finer_levels(op.depths, op.finish.finishing_stepdowns)?;
    let loops = loops_in(op, tool, room)?;
    let stepover = op.stepover_across(room.width);
    let wall = room.clear;
    // What is cut in turn: a depth and its loops. Each depth roughed and
    // finished before the next; by step, the roughing at every depth, then
    // each finishing pass, the outermost first, at every depth.
    let (passes, finish_step) = op.finish.passes()?;
    let pass_of = |l: &PocketLoop| -> Option<u32> {
        let k = ((l.offset - wall) / finish_step).round();
        (passes > 0 && l.offset < wall + finish_step * f64::from(passes) - 1e-9).then_some(k as u32)
    };
    let mut steps: Vec<(usize, Vec<&PocketLoop>)> = Vec::new();
    if op.finish.order_by_step && passes > 0 {
        for li in 0..levels.len() {
            steps.push((li, loops.iter().filter(|l| pass_of(l).is_none()).collect()));
        }
        for k in (0..passes).rev() {
            for li in 0..levels.len() {
                steps.push((li, loops.iter().filter(|l| pass_of(l) == Some(k)).collect()));
            }
        }
    } else {
        for li in 0..levels.len() {
            steps.push((li, loops.iter().collect()));
        }
    }
    let allowed = islands::region_offset(&region_shape(room.region), (wall - 1e-4).max(0.0));
    let feed = op.cutting.feed;
    let fits = |c: [f64; 2], radius: f64| pocket_fits(room.region, wall, c, radius);
    let space = EntrySpace {
        helix_fits: &fits,
        min_ramp: tool.radius(),
        max_helix_step: None,
    };
    let mut b = PathBuilder::new();
    let mut entered = false;
    for (li, group) in steps {
        crate::stop::check()?;
        let z = levels[li];
        let top = if li == 0 {
            op.depths.top
        } else {
            levels[li - 1]
        };
        let mut first = true;
        for l in group {
            let at = b
                .at()
                .map(|p| [p[0], p[1]])
                .unwrap_or(l.contour.vertices[0].pos());
            let c = l.contour.started_near(at);
            let start = c.vertices[0].pos();
            let here = b.at();
            // A short link inside the pocket is cut at the floor: it never
            // crosses more than two stepovers of material and never a wall.
            let linked = !first
                && here.is_some_and(|h| {
                    let gap = (h[0] - start[0]).hypot(h[1] - start[1]);
                    gap <= stepover * 2.0 + POS_EPS && link_inside(&allowed, [h[0], h[1]], start)
                });
            if linked {
                b.line([start[0], start[1], z], feed);
            } else {
                // Up and over, then down by the entry (a straight plunge
                // needs a center-cutting end mill; a ramp runs along the
                // loop, a helix beside its start). Inside the pocket the
                // retract height is clear of everything (nothing stands
                // above the top there); the way in comes down from the
                // clearance.
                let hop = if entered {
                    op.heights.retract
                } else {
                    op.heights.clearance
                };
                b.retract_to(start, hop);
                b.rapid([start[0], start[1], op.heights.approach()]);
                enter(
                    &mut b,
                    &op.entry,
                    &Path::of(&c),
                    top,
                    z,
                    op.cutting.entry_feeds(),
                    &space,
                );
                entered = true;
            }
            // A wall's loop (the last finishing pass, or the last loop
            // without them) at the finish feed, twice round with Repeat
            // Finishing Pass and on past its start by the overlap.
            if (l.offset - wall).abs() < 1e-9 {
                let f = &op.finish;
                let at_wall = f.finish_feed.unwrap_or(feed);
                if f.repeat_finishing || f.finishing_overlap > 1e-9 {
                    let base = Path::of(&c);
                    let mut cut = base.clone();
                    if f.repeat_finishing {
                        cut = cut.joined(&base);
                    }
                    let overlap = f.finishing_overlap.min(base.length());
                    if overlap > 1e-9 {
                        cut = cut.joined(&base.slice(0.0, overlap));
                    }
                    cut.cut(&mut b, z, z, at_wall);
                } else {
                    b.follow(&c, z, at_wall);
                }
            } else {
                b.follow(&c, z, feed);
            }
            first = false;
        }
    }
    let end = b.at().expect("the tool is placed");
    b.rapid([end[0], end[1], op.heights.clearance]);
    Ok(b.finish())
}

/// Several pockets of one operation cut level by level (Order
/// by Depth): every pocket at a depth before any goes deeper, each with
/// its own depths; off, each pocket is cut to its bottom before the next.
pub fn pockets_by_depth(ops: &[PocketOp], tool: &Tool) -> Result<Toolpath, CamError> {
    let mut levels = Vec::new();
    for op in ops {
        levels.push(finer_levels(op.depths, op.finish.finishing_stepdowns)?);
    }
    let mut zs: Vec<f64> = levels.iter().flatten().copied().collect();
    zs.sort_by(|a, b| b.total_cmp(a));
    zs.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    let mut out = Toolpath::default();
    for z in zs {
        for (op, own) in ops.iter().zip(&levels) {
            let Some(k) = own.iter().position(|l| (l - z).abs() < 1e-9) else {
                continue;
            };
            // One depth of this pocket, from the one above it (cut already).
            let top = if k == 0 { op.depths.top } else { own[k - 1] };
            let mut one = op.clone();
            one.depths = Depths {
                top,
                bottom: own[k],
                step_down: top - own[k],
            };
            one.finish.finishing_stepdowns = None;
            // Checked below the pocket's own top: its islands stand up to
            // there, whatever depth this pass starts from.
            check_flat_end(tool)?;
            let path = pocket_in(&one, tool, Room::of(&one, tool))?;
            out.moves
                .extend(checked(&one, tool, path, op.depths.top)?.moves);
        }
    }
    Ok(out)
}

// Overlapping islands made one before the offsets, and the check of the
// finished toolpath against the region (mitcad#5747).
#[path = "pocket_islands.rs"]
mod islands;
// The default font's y as one island round which every pocket is made
// (mitcad#5770).
// What the offsets make of a refused pocket's region, in words.
// Crossings of pieces a few micrometres long found in every operation
// that offsets outlines (mitcad#5918).


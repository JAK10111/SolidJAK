// SPDX-License-Identifier: MIT
//! 3D roughing by levels (docs/cam.md, "3-axis machining"): the stock
//! round the bodies is cleared level by level from the top down, each
//! level a pocket of what is left of the boundary where the tool may go
//! at that height, cleared by the offset loops of [`super::pocket`] or
//! the adaptive clearing of [`super::adaptive`].
//!
//! - **Where the tool may go:** a flat or bull nose end mill is taken as
//!   the cylinder of its radius grown by the stock to leave (a bull nose
//!   lies inside it), dropped onto the bodies at the nodes of a grid over
//!   the boundary; at a level the tool's center may be where that
//!   cylinder, its end raised by the stock to leave, rests no higher than
//!   the level, inside the boundary. The edges of that area are found
//!   exactly at each crossing of the grid ([`super::zlevel`]); the grid is
//!   fine enough that a chord between two of them stays within the
//!   tolerance of the edge. Where two of them lie on the boundary, the
//!   boundary's corners between them are put back, so that the chord
//!   does not cut an inward corner of the boundary or a corner of an
//!   island.
//! - **The pocket of a level:** the tool's center is kept inside that area
//!   itself, the tolerance and a half (the chords and the points left out)
//!   from its edges, so the tool stays at least the stock to leave from the
//!   bodies, to the side and below, and its center inside the boundary,
//!   off islands narrower than the tool too (mitcad#1829: grown by the
//!   tool's radius into walls and kept the radius off them again, the
//!   area was closed and those opened to the center). The material the
//!   pocket clears, which adaptive clearing measures, is the area grown by
//!   the tool's radius.
//! - **Stock to leave:** the same on the walls and the floors, unless the
//!   floors have their own (`floor_stock`): the cylinder grows by the
//!   walls' and its end is raised by the floors'.
//! - **Levels:** at most the step down apart from the top to the bottom,
//!   and at each level floor of the bodies raised by the floors' stock to
//!   leave, so flat floors keep exactly that. Each level's pocket
//!   comes down from the level above (by the entry), whose area holds it.
//! - **Boundary:** where the tool's center goes, the stock's outline
//!   usually; the box round the bodies grown by the tool's radius when
//!   none is given.

use cavalier_contours::polyline::{PlineSource, Polyline};
use cavalier_contours::shape_algorithms::Shape;
use serde::{Deserialize, Serialize};

use super::adaptive::settled::{On, asked, carried, setting};
use super::adaptive::{
    Adaptive, EarlierCut, Hops, Rest, Ways, engagement_of_depth, holds, level_from_outside,
    most_engaged, no_more_left, nothing_left, room_outside, runs_into, wall_laps, where_it_cuts,
};
use super::entry::Entry;
use super::path::{Area, Edges, Path, dist2, seg_distance};
use super::pocket::{Left, PocketOp, Room, is_empty, pocket_in, region_shape, shape_offset};
use super::surface::{Surface, SurfaceCutter};
use super::zlevel::{Grid, TOLERANCE, check_surface_op, free_chains, grid_step, simplified_loop};
use super::{Depths, Direction, Heights, check_mill};
use crate::CamError;
use crate::geom::{Contour, Region, Segment, Vertex};
use crate::stock::Cutter;
use crate::tool::{Cutting, Tool};
use crate::toolpath::{Motion, Move, PathBuilder, Toolpath, move_length, move_points};

/// A 3D roughing operation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Roughing3dOp {
    /// Where the tool's center goes: the stock's outline usually; the box
    /// round the bodies grown by the tool's radius when none.
    #[serde(default)]
    pub boundary: Option<Region>,
    /// The pockets' stepover; 40 % of the diameter when none.
    #[serde(default)]
    pub stepover: Option<f64>,
    #[serde(default)]
    pub direction: Direction,
    pub depths: Depths,
    pub heights: Heights,
    /// Material left on the bodies' walls (mm), and on their floors when
    /// `floor_stock` is none.
    #[serde(default)]
    pub stock_to_leave: f64,
    /// Material left on the floors (mm), when not the walls'.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor_stock: Option<f64>,
    pub cutting: Cutting,
    #[serde(default)]
    pub entry: Entry,
    /// Clear each level with an engagement-limited path instead of the
    /// offset loops.
    #[serde(default)]
    pub adaptive: Option<Adaptive>,
    /// How far the levels' edges may be from the exact ones between their
    /// points (mm); 0.01 when none.
    #[serde(default)]
    pub tolerance: Option<f64>,
    /// With Adaptive, the stock's box (lowest and highest corner): a level's
    /// areas that reach out of it are cleared from the air beside the stock
    /// in, with no helix; those closed all round get the entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stock_contours: Option<[[f64; 2]; 2]>,
    /// How much larger than its box the stock may be (mm).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stock_offset: Option<f64>,
    /// With Adaptive, the levels deepest first (Fine Stepdown, mm): as few
    /// deep ones as the step down allows, and after each one up again, at
    /// most this far at a time and at each level floor, only where the
    /// deeper cuts left material. None: every level whole, from the top.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fine_step_down: Option<f64>,
    /// With Adaptive, the levels deepest first also without a fine
    /// stepdown: up again only at the level floors.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deep_first: bool,
    /// With Adaptive, a level that cuts no deeper than [`SHALLOW`] of the
    /// tool's diameter takes [`SHALLOW_LOAD`] of it in width, where the load
    /// asked for is less: the skin over a part, a floor just under the top.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wide_where_shallow: bool,
    /// Solid JAK: Predrill Positions, as [`super::pocket::PocketFinishing::predrill`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub predrill: Vec<[f64; 2]>,
}

/// How deep a cut counts as shallow, and how wide it is taken then (of the
/// tool's diameter).
const SHALLOW: f64 = 0.1;
const SHALLOW_LOAD: f64 = 0.5;

impl Roughing3dOp {
    /// Adaptive clearing's settings for a level `deep` under the material's
    /// top.
    fn adaptive_at(&self, deep: f64, tool: &Tool) -> Option<Adaptive> {
        let a = self.adaptive?;
        let (d, wide) = (tool.diameter, SHALLOW_LOAD * tool.diameter);
        let shallow = self.wide_where_shallow && deep <= SHALLOW * d + 1e-6;
        Some(match shallow && a.radial_depth(d / 2.0) < wide {
            true => Adaptive {
                max_engagement: engagement_of_depth(wide, d / 2.0),
                ..a
            },
            false => a,
        })
    }
}

/// A closed outline through the points of `indices`, those closer than
/// 0.01 µm to the one before left out; none without area.
pub(crate) fn outline(points: &[[f64; 2]], indices: &[usize]) -> Option<Contour> {
    let mut vertices: Vec<Vertex> = Vec::new();
    for &i in indices {
        let p = points[i];
        if vertices
            .last()
            .is_none_or(|v| (v.x - p[0]).hypot(v.y - p[1]) > 1e-5)
        {
            vertices.push(Vertex::line(p[0], p[1]));
        }
    }
    while vertices.len() > 1 {
        let (first, last) = (vertices[0], vertices[vertices.len() - 1]);
        if (first.x - last.x).hypot(first.y - last.y) > 1e-5 {
            break;
        }
        vertices.pop();
    }
    let contour = Contour::closed(vertices);
    (contour.vertices.len() >= 3 && contour.validate().is_ok()).then_some(contour)
}

/// An offset's polyline as an outline, its repeated points left out;
/// none without area.
fn cleaned(p: &Polyline<f64>) -> Option<Contour> {
    let p = p.remove_repeat_pos(1e-5).unwrap_or_else(|| p.clone());
    let mut contour = Contour::from_pline(&p);
    while contour.vertices.len() > 1 {
        let (first, last) = (
            contour.vertices[0],
            contour.vertices[contour.vertices.len() - 1],
        );
        if (first.x - last.x).hypot(first.y - last.y) > 1e-5 {
            break;
        }
        contour.vertices.pop();
    }
    // An open speck, which an offset leaves where outlines all but touch,
    // encloses nothing. (A longer open one is kept, and the region refused:
    // it may be a wall's.)
    let speck = || {
        let first = contour.vertices[0];
        let near = |v: &Vertex| (v.x - first.x).hypot(v.y - first.y) < 1e-3;
        contour.vertices.iter().all(near)
    };
    if contour.vertices.is_empty() || (!contour.closed && speck()) {
        return None;
    }
    contour.validate().is_ok().then_some(contour)
}

/// The regions of a shape: each outer outline with the holes inside it
/// (in the smallest outer one that holds them).
pub(crate) fn regions_of(shape: &Shape<f64>) -> Vec<Region> {
    let outers: Vec<Contour> = shape
        .ccw_plines
        .iter()
        .filter_map(|p| cleaned(&p.polyline))
        .collect();
    let mut regions: Vec<Region> = outers
        .iter()
        .map(|c| Region::new(c.clone(), Vec::new()))
        .collect();
    for hole in shape.cw_plines.iter().filter_map(|p| cleaned(&p.polyline)) {
        let probe = hole.vertices[0].pos();
        let holder = outers
            .iter()
            .enumerate()
            .filter(|(_, o)| o.contains(probe))
            .min_by(|a, b| a.1.area().abs().total_cmp(&b.1.area().abs()))
            .map(|(i, _)| i);
        if let Some(i) = holder {
            regions[i].islands.push(hole);
        }
    }
    regions
}

/// The outline of `outlines` (each as its segments) that `p` lies on, no
/// farther than `near`, and the segment nearest to it.
fn on_outline(outlines: &[Vec<Segment>], p: [f64; 2], near: f64) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize, f64)> = None;
    for (k, segments) in outlines.iter().enumerate() {
        for (i, s) in segments.iter().enumerate() {
            let d = seg_distance(s, p);
            if d <= near && best.is_none_or(|b| d < b.2) {
                best = Some((k, i, d));
            }
        }
    }
    best.map(|(k, i, _)| (k, i))
}

/// A loop of the free area with the boundary's corners put back: where
/// two points next to each other lie on different segments of the same
/// outline of the boundary (`outlines`), the area's edge runs along the
/// outline between them, through the corners the straight way between
/// them cuts (an inward corner of the boundary, a corner of an island).
/// The shorter way round is taken when it is no longer than `reach` and
/// its corners are `free`.
pub(crate) fn along_boundary(
    points: &[[f64; 2]],
    outlines: &[Vec<Segment>],
    free: &dyn Fn([f64; 2]) -> bool,
    reach: f64,
) -> Vec<[f64; 2]> {
    let n = points.len();
    let places: Vec<Option<(usize, usize)>> = points
        .iter()
        .map(|&p| on_outline(outlines, p, 1e-5))
        .collect();
    let mut out: Vec<[f64; 2]> = Vec::with_capacity(n);
    for (i, (&a, &here)) in points.iter().zip(&places).enumerate() {
        let b = points[(i + 1) % n];
        out.push(a);
        let (Some((ka, sa)), Some((kb, sb))) = (here, places[(i + 1) % n]) else {
            continue;
        };
        if ka != kb || sa == sb {
            continue;
        }
        let segments = &outlines[ka];
        let m = segments.len();
        // The corners from `a` to `b` forwards (the starts of the segments
        // after a's up to b's) and backwards (a's segment's start down to
        // the one after b's).
        let forward: Vec<[f64; 2]> = (1..=(sb + m - sa) % m)
            .map(|j| segments[(sa + j) % m].start)
            .collect();
        let backward: Vec<[f64; 2]> = (0..(sa + m - sb) % m)
            .map(|j| segments[(sa + m - j) % m].start)
            .collect();
        let length = |via: &[[f64; 2]]| {
            let mut at = a;
            let mut total = 0.0;
            for &q in via.iter().chain(std::iter::once(&b)) {
                total += dist2(at, q);
                at = q;
            }
            total
        };
        let via = if length(forward.as_slice()) <= length(backward.as_slice()) {
            forward
        } else {
            backward
        };
        if length(via.as_slice()) > reach || !via.iter().all(|&q| free(q)) {
            continue;
        }
        for q in via {
            if out.last().is_none_or(|&last| dist2(last, q) > 1e-5) && dist2(q, b) > 1e-5 {
                out.push(q);
            }
        }
    }
    out
}

/// How close to the stock's edge the bodies count as reaching it, and how
/// far past them the stock is then taken to reach (mm, twice this).
const PAST: f64 = 0.25;

/// Whether some of the region `r` lies in the box from `lo` to `hi`,
/// looked at every `step` or closer to 200 times across.
fn reaches_into(r: &Region, lo: [f64; 2], hi: [f64; 2], step: f64) -> bool {
    let edges = Edges::of(r);
    let step = step.max((hi[0] - lo[0]).max(hi[1] - lo[1]) / 200.0);
    let n = [0, 1].map(|k| (((hi[k] - lo[k]) / step) as usize).max(1));
    (0..n[1]).any(|j| {
        (0..n[0]).any(|i| {
            edges.inside([
                lo[0] + (i as f64 + 0.5) * (hi[0] - lo[0]) / n[0] as f64,
                lo[1] + (j as f64 + 0.5) * (hi[1] - lo[1]) / n[1] as f64,
            ])
        })
    })
}

/// `make` of each of `items`, in their order, several at a time: no level
/// needs another's path.
fn side_by_side<T: Sync, R: Send>(items: &[T], make: impl Fn(&T) -> R + Sync) -> Vec<R> {
    // A pocket works on two or three threads itself.
    side_by_side_of(items, 3, make)
}

/// Solid JAK: how many levels are planned at once: all processors but one, which
/// the window keeps (MitCad: a third of them; measured here, a level keeps
/// one processor busy, not three). The path does not depend on it.
fn at_once() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1).max(1))
}

/// [`side_by_side`] of items that take `threads` threads each.
fn side_by_side_of<T: Sync, R: Send>(
    items: &[T],
    threads: usize,
    make: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let workers = std::thread::available_parallelism()
        .map_or(1, |n| n.get() / threads.max(1))
        .clamp(1, items.len().max(1));
    if workers == 1 {
        return items.iter().map(make).collect();
    }
    let next = AtomicUsize::new(0);
    let mut made: Vec<(usize, R)> = std::thread::scope(|scope| {
        let work = || {
            let mut mine = Vec::new();
            loop {
                let k = next.fetch_add(1, Ordering::Relaxed);
                let Some(item) = items.get(k) else { break mine };
                mine.push((k, make(item)));
            }
        };
        let others: Vec<_> = (0..workers).map(|_| scope.spawn(carried(work))).collect();
        others
            .into_iter()
            .flat_map(|t| t.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    });
    made.sort_by_key(|m| m.0);
    made.into_iter().map(|m| m.1).collect()
}

/// A deep level and the ones up from it: the height the material starts
/// at, and the levels in the order they are cut, the deepest first.
#[derive(Debug, PartialEq)]
struct DeepStep {
    top: f64,
    levels: Vec<f64>,
}

/// The levels from `bottom` up to under `top`: at each of `flats` between
/// them, and at most `fine` apart.
fn levels_up(top: f64, bottom: f64, flats: &[f64], fine: f64) -> Vec<f64> {
    let mut fixed: Vec<f64> = flats
        .iter()
        .copied()
        .filter(|&z| z > bottom + 1e-3 && z < top - 1e-3)
        .collect();
    fixed.sort_by(f64::total_cmp);
    fixed.push(top);
    let mut out = vec![bottom];
    let mut from = bottom;
    for to in fixed {
        let n = ((to - from) / fine - 1e-6).ceil().max(1.0) as usize;
        out.extend((1..=n).map(|i| from + (to - from) * i as f64 / n as f64));
        from = to;
    }
    // The last one is the top itself.
    out.pop();
    out
}

/// The deep levels that take the least time: at most the step down apart,
/// on a floor of the part (`flats`) where that saves clearing it twice.
/// `room` is how long clearing all the tool has room for at a height takes
/// (minutes), and `ways_down` how long the helixes at a height take that
/// nothing cut deeper saves (from a height, at a height, the level below).
fn deep_steps(
    depths: &Depths,
    flats: &[f64],
    fine: f64,
    room: &dyn Fn(f64) -> f64,
    ways_down: &dyn Fn(f64, f64, Option<f64>) -> f64,
) -> Vec<DeepStep> {
    // What is cleared on the way up takes a little longer.
    const UP: f64 = 1.3;
    let (top, bottom) = (depths.top, depths.bottom);
    let n = (((top - bottom) / 0.5).ceil() as usize).clamp(1, 200);
    let mut at: Vec<f64> = (0..=n)
        .map(|i| top + (bottom - top) * i as f64 / n as f64)
        .chain(flats.iter().copied())
        .collect();
    at.sort_by(|a, b| b.total_cmp(a));
    at.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    // The least time down to each height, and the one before it.
    let mut best = vec![(f64::INFINITY, 0usize); at.len()];
    best[0].0 = 0.0;
    for j in 1..at.len() {
        for i in 0..j {
            let deep = at[i] - at[j];
            if deep > depths.step_down * (1.0 + 1e-9) + 1e-6 {
                continue;
            }
            // (The fine steps between two floors open no new pockets.)
            let up = levels_up(at[i], at[j], flats, f64::INFINITY);
            let highest = levels_up(at[i], at[j], flats, fine)
                .last()
                .copied()
                .unwrap_or(at[j]);
            let (low, high) = (room(at[j]), room(highest));
            let mut below = None;
            let mut helixes = 0.0;
            for &z in &up {
                helixes += ways_down(at[i], z, below);
                below = Some(z);
            }
            // (A visit more costs a little; of equal ones the most even.)
            let cost = low
                + UP * (high - low)
                + helixes
                + 0.05 * (1.0 + (deep / depths.step_down).powi(2));
            if best[i].0 + cost < best[j].0 {
                best[j] = (best[i].0 + cost, i);
            }
        }
    }
    let mut steps = Vec::new();
    let mut j = at.len() - 1;
    while j > 0 {
        let i = best[j].1;
        steps.push(DeepStep {
            top: at[i],
            levels: levels_up(at[i], at[j], flats, fine),
        });
        j = i;
    }
    steps.reverse();
    steps
}

/// How many nodes each closed area of the nodes no higher than `z` has that
/// holds none no higher than `below`: `open` nodes are outside the stock.
fn new_areas(rests: &[f64], nx: usize, z: f64, below: Option<f64>, open: &[bool]) -> Vec<usize> {
    let free = |n: usize| rests[n] <= z + 1e-9;
    let mut seen = vec![false; rests.len()];
    let mut out = Vec::new();
    let mut stack = Vec::new();
    for start in 0..rests.len() {
        if seen[start] || !free(start) {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let (mut count, mut known) = (0usize, false);
        while let Some(n) = stack.pop() {
            count += 1;
            known |= open[n] || below.is_some_and(|b| rests[n] <= b + 1e-9);
            let i = n % nx;
            for m in [
                (i > 0).then(|| n - 1),
                (i + 1 < nx).then_some(n + 1),
                n.checked_sub(nx),
                (n + nx < rests.len()).then_some(n + nx),
            ]
            .into_iter()
            .flatten()
            {
                if !seen[m] && free(m) {
                    seen[m] = true;
                    stack.push(m);
                }
            }
        }
        if !known {
            out.push(count);
        }
    }
    out
}

/// What a level's pocket is cleared with: the pocket and its room.
type Pocket = (PocketOp, Region);

/// A level's height and its pockets; none where there is nothing to clear.
type Level = (f64, Option<Vec<Pocket>>);

/// Clears a pocket, or only what is left of it.
type Clear<'a> =
    dyn Fn(&Pocket, Option<&Rest>, Option<&Left>) -> Result<Toolpath, CamError> + Sync + 'a;

/// How many pockets may be worked on at a time: each takes its turn, so
/// that levels and their pockets made side by side do not ask for more
/// threads than there are.
struct Turns {
    free: std::sync::Mutex<usize>,
    freed: std::sync::Condvar,
}

/// A turn taken, given back when it goes (also where the work panics).
struct Turn<'a>(&'a Turns);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        *self.0.free.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        self.0.freed.notify_all();
    }
}

impl Turns {
    fn new(count: usize) -> Turns {
        Turns {
            free: std::sync::Mutex::new(count.max(1)),
            freed: std::sync::Condvar::new(),
        }
    }

    /// `work` when one of the turns is free.
    fn take<R>(&self, work: impl FnOnce() -> R) -> R {
        let mut free = self.free.lock().unwrap_or_else(|e| e.into_inner());
        while *free < 1 {
            free = self.freed.wait(free).unwrap_or_else(|e| e.into_inner());
        }
        *free -= 1;
        drop(free);
        let _turn = Turn(self);
        work()
    }

    /// A turn, when one is free beside the one kept for what is waited for;
    /// none once it is not `wanted` (asked again after
    /// [`Turns::look_again`]).
    fn spare(&self, wanted: impl Fn() -> bool) -> Option<Turn<'_>> {
        let mut free = self.free.lock().unwrap_or_else(|e| e.into_inner());
        while wanted() {
            if *free >= 2 {
                *free -= 1;
                return Some(Turn(self));
            }
            free = self.freed.wait(free).unwrap_or_else(|e| e.into_inner());
        }
        None
    }

    fn look_again(&self) {
        let _free = self.free.lock().unwrap_or_else(|e| e.into_inner());
        self.freed.notify_all();
    }
}

/// Things made ahead of their time by other threads, while there are turns
/// to spare: each is made once, there or where it is asked for first.
struct Ahead<'a, R> {
    made: std::sync::Mutex<Vec<Made<R>>>,
    done: std::sync::Condvar,
    turns: &'a Turns,
}

enum Made<R> {
    /// Nobody has begun it.
    Open,
    Begun,
    Done(R),
}

impl<'a, R> Ahead<'a, R> {
    fn new(count: usize, turns: &'a Turns) -> Ahead<'a, R> {
        Ahead {
            made: std::sync::Mutex::new((0..count).map(|_| Made::Open).collect()),
            done: std::sync::Condvar::new(),
            turns,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Made<R>>> {
        self.made.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether nobody had begun number `n`: it is the caller's now.
    fn begin(&self, n: usize) -> bool {
        let mut made = self.lock();
        let open = matches!(made[n], Made::Open);
        if open {
            made[n] = Made::Begun;
        }
        drop(made);
        if open {
            self.turns.look_again();
        }
        open
    }

    /// Makes what is still open, one after the other, each when there is a
    /// turn to spare for it.
    fn work(&self, next: &std::sync::atomic::AtomicUsize, make: impl Fn(usize) -> R) {
        loop {
            let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if n >= self.lock().len() {
                return;
            }
            let wanted = || matches!(self.lock()[n], Made::Open);
            let Some(_turn) = self.turns.spare(wanted) else {
                continue;
            };
            if self.begin(n) {
                // (Told also where it panics, or who asks would wait on.)
                struct Told<'a, 'b, R>(&'a Ahead<'b, R>, usize, Option<R>);
                impl<R> Drop for Told<'_, '_, R> {
                    fn drop(&mut self) {
                        self.0.lock()[self.1] = self.2.take().map_or(Made::Open, Made::Done);
                        self.0.done.notify_all();
                    }
                }
                let mut told = Told(self, n, None);
                told.2 = Some(make(n));
            }
        }
    }

    /// Number `n`, made here if nobody has begun it.
    fn get(&self, n: usize, make: impl Fn() -> R) -> R {
        loop {
            if self.begin(n) {
                return make();
            }
            let mut made = self.lock();
            while matches!(made[n], Made::Begun) {
                made = self.done.wait(made).unwrap_or_else(|e| e.into_inner());
            }
            if let Made::Done(_) = made[n]
                && let Made::Done(it) = std::mem::replace(&mut made[n], Made::Begun)
            {
                return it;
            }
        }
    }

    /// None of the open ones is wanted any more.
    fn close(&self) {
        for made in self.lock().iter_mut() {
            if matches!(made, Made::Open) {
                *made = Made::Begun;
            }
        }
        self.turns.look_again();
    }
}

/// A level planned on a guess: what would be left if the levels before it had
/// cut all the tool reaches.
struct Guessed<'a> {
    guess: &'a Rest,
    /// A pocket's plan on it, good where no more is left than that.
    plan: &'a (dyn Fn(usize) -> Option<Early> + Sync),
    /// Told of a pocket whose plan is not asked for.
    not_wanted: &'a (dyn Fn(usize) + Sync),
}

/// One deep level and the ones up from it, each only on what those before
/// it left. The pockets of a level need nothing of each other's: they are
/// made side by side, in the `turns` there are.
#[allow(clippy::too_many_arguments)]
fn up_from(
    op: &Roughing3dOp,
    tool: &Tool,
    margin: f64,
    stock: Option<[[f64; 2]; 2]>,
    levels: &[Level],
    before: &[EarlierCut],
    clear: &Clear,
    left: &Left,
    turns: &Turns,
) -> Result<Toolpath, CamError> {
    let told = asked("MITCAD_ADAPTIVE_TIMES");
    let levels: Vec<(f64, &Vec<Pocket>)> = levels
        .iter()
        .filter_map(|(z, pockets)| pockets.as_ref().map(|p| (*z, p)))
        .collect();
    let cut = |path: &Toolpath, z: f64| {
        let mut cuts = before.to_vec();
        if !path.moves.is_empty() {
            cuts.push(EarlierCut { tool, path });
        }
        (!cuts.is_empty()).then(|| Rest::at(&cuts, z, 0.0))
    };
    // A pocket's path on what is left, and what it tells.
    let make = |z: f64, pocket: &Pocket, rest: Option<&Rest>| {
        let told = Left::default();
        left_in(op, tool, margin, stock, z, pocket, rest, clear, &told).map(|made| (made, told))
    };
    // A level on what those before it left.
    let step = |path: &mut Toolpath, k: usize, ahead: Option<Guessed>| -> Result<(), CamError> {
        let (z, pockets) = levels[k];
        let t0 = std::time::Instant::now();
        let real = cut(path, z);
        let rest = real.as_ref();
        let numbered: Vec<usize> = (0..pockets.len()).collect();
        let kept = std::sync::atomic::AtomicUsize::new(0);
        let made = side_by_side_of(&numbered, 1, |&n| {
            if let (Some(ahead), Some(rest), Some(a)) = (&ahead, rest, &pockets[n].0.adaptive) {
                let (pocket, guess) = (&pockets[n].0, ahead.guess);
                if !turns.take(|| no_more_left(pocket, tool, stock, [guess, rest])) {
                    (ahead.not_wanted)(n);
                } else if let Some(((laps, made), told)) = (ahead.plan)(n) {
                    let whole = Toolpath {
                        moves: laps.moves.iter().chain(&made.moves).cloned().collect(),
                        ..Toolpath::default()
                    };
                    let allowed = most_engaged(a, tool.radius());
                    if turns.take(|| holds(pocket, tool, stock, [guess, rest], &whole, allowed)) {
                        kept.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        left.add_all(&told);
                        return Ok((laps, made));
                    }
                }
            }
            turns
                .take(|| make(z, &pockets[n], rest))
                .map(|(made, told)| {
                    left.add_all(&told);
                    made
                })
        });
        if told {
            let (n, t) = (pockets.len(), t0.elapsed().as_secs_f64());
            let kept = kept.into_inner();
            eprintln!("level {z:.2}: {n} pockets, {kept} of them made early, {t:.1} s");
        }
        for made in made {
            let (laps, made) = made?;
            let mut laps = laps.moves;
            if let (Some(at), Some(s)) = (path.moves.last(), laps.first().map(Move::to)) {
                // From where the tool is, not down from the clearance (the
                // two moves the laps begin with).
                let mut b = PathBuilder::starting_at(at.to());
                b.retract_to([s[0], s[1]], op.heights.retract);
                laps.splice(..2, b.finish().moves);
            }
            path.moves.extend(laps);
            if !made.moves.is_empty() {
                up(path, op.heights.clearance);
                path.moves.extend(made.moves);
            }
        }
        Ok(())
    };
    let areas = |k: usize| levels[k].1.iter().map(|p| p.0.region.clone()).collect();
    let mut path = Toolpath::default();
    if !levels.is_empty() {
        step(&mut path, 0, None)?;
    }
    let guesses: Vec<Option<Rest>> = match levels.len() {
        0..=2 => levels.iter().map(|_| None).collect(),
        _ => (0..levels.len())
            .map(|k| {
                let deep = cut(&path, levels[k].0).filter(|_| k > 0)?;
                Some(match k {
                    1 => deep,
                    _ => deep.guess(areas(k - 1), areas(0)),
                })
            })
            .collect(),
    };
    // The levels up from the deepest are planned side by side on the
    // guesses, while those before them are made.
    let jobs: Vec<(usize, usize)> = (1..levels.len())
        .filter(|&k| guesses[k].is_some())
        .flat_map(|k| (0..levels[k].1.len()).map(move |n| (k, n)))
        .collect();
    // (One that fails is made when its turn comes.)
    let plan = |j: usize| {
        let (k, n) = jobs[j];
        make(levels[k].0, &levels[k].1[n], guesses[k].as_ref()).ok()
    };
    let ahead: Ahead<Option<Early>> = Ahead::new(jobs.len(), turns);
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        struct Close<'a, 'b, R>(&'a Ahead<'b, R>);
        impl<R> Drop for Close<'_, '_, R> {
            fn drop(&mut self) {
                self.0.close();
            }
        }
        let _close = Close(&ahead);
        let workers = std::thread::available_parallelism().map_or(1, |n| n.get());
        for _ in 0..workers.min(jobs.len()) {
            scope.spawn(carried(|| ahead.work(&next, &plan)));
        }
        for (k, guess) in guesses.iter().enumerate().skip(1) {
            let first = jobs.partition_point(|j| j.0 < k);
            let of_level = |n: usize| ahead.get(first + n, || turns.take(|| plan(first + n)));
            let not_wanted = |n: usize| {
                ahead.begin(first + n);
            };
            let guessed = guess.as_ref().map(|guess| Guessed {
                guess,
                plan: &of_level,
                not_wanted: &not_wanted,
            });
            step(&mut path, k, guessed)?;
        }
        Ok::<(), CamError>(())
    })?;
    up(&mut path, op.heights.clearance);
    Ok(path)
}

/// The deep steps are made side by side, each as if those above it had cut
/// all of theirs. Where one above left an area to a smaller tool, a pocket
/// below that would run into what stands there is left too, and told.
fn not_under_left(
    steps: &mut [Vec<Level>],
    made: &mut [Toolpath],
    before: &[EarlierCut],
    tool: &Tool,
    stock: Option<[[f64; 2]; 2]>,
    left: &Left,
    make: &dyn Fn(&Vec<Level>) -> Result<Toolpath, CamError>,
) -> Result<(), CamError> {
    // (A step's first level is its deepest. As they were: what stands in a
    // pocket left here stands over the steps below it too.)
    let floors: Vec<Option<Level>> = steps.iter().map(|s| s.first().cloned()).collect();
    for k in 1..steps.len() {
        let Some((top, Some(over))) = &floors[k - 1] else {
            continue;
        };
        let top = *top;
        if !left
            .places(tool.radius())
            .iter()
            .any(|p| p[2] >= top - 1e-6)
        {
            continue;
        }
        let cuts: Vec<EarlierCut> = made[..k]
            .iter()
            .filter(|path| !path.moves.is_empty())
            .map(|path| EarlierCut { tool, path })
            .chain(before.iter().copied())
            .collect();
        let rest = Rest::at(&cuts, top, 0.0);
        while let Some(p) =
            (over.iter()).find_map(|(op, _)| runs_into(op, tool, stock, &rest, &made[k]))
        {
            left.add([p[0], p[1], steps[k].first().map_or(top, |l| l.0)]);
            let mut fewer = false;
            for pockets in steps[k].iter_mut().filter_map(|l| l.1.as_mut()) {
                let before = pockets.len();
                pockets.retain(|(_, room)| !Area::of_region(room).contains(p));
                fewer |= pockets.len() < before;
            }
            if !fewer {
                // (On its way between two of them.)
                made[k] = Toolpath::default();
                break;
            }
            made[k] = make(&steps[k])?;
        }
    }
    Ok(())
}

/// The most levels a fine stepdown may give, and with them those down floors
/// with a little fall.
const MOST_FINE: f64 = 500.0;

/// The floors `wide` with the heights `falling` gives down floors with a
/// little fall, those at most `apart` one below the other: farther apart,
/// twice as far each time, where all levels together would be more than
/// [`MOST_FINE`], and none of them when even a step down apart they are. How
/// far apart they are then, where that is more than asked. The floors are
/// raised by `lift` to be levels, and `fine` is the fine stepdown.
fn with_falling(
    wide: &[f64],
    lift: f64,
    depths: &Depths,
    fine: f64,
    apart: f64,
    falling: &dyn Fn(f64) -> Vec<f64>,
) -> (Vec<f64>, Option<f64>) {
    // (Refused later on.)
    let fine = if fine > 0.0 { fine } else { f64::INFINITY };
    let mut by = apart;
    loop {
        let mut floors = wide.to_vec();
        for z in falling(by) {
            if floors.iter().all(|f| (f - z).abs() > 0.3 * by) {
                floors.push(z);
            }
        }
        let raised: Vec<f64> = floors.iter().map(|f| f + lift).collect();
        let levels = levels_up(depths.top, depths.bottom, &raised, fine).len();
        // (No falling floor: nothing to put farther apart.)
        if levels as f64 <= MOST_FINE || floors.len() == wide.len() {
            return (floors, (by > apart).then_some(by));
        }
        if by >= depths.step_down {
            return (wide.to_vec(), Some(depths.step_down.max(apart)));
        }
        by = (2.0 * by).min(depths.step_down);
    }
}

/// A pocket's laps and what comes after them, with what they tell.
type Early = ((Toolpath, Toolpath), Left);

/// What a level at `z` cuts in one of its pockets on what is left of it,
/// `first`: laps along the walls where that is no thicker than the load,
/// then the rest.
#[allow(clippy::too_many_arguments)]
fn left_in(
    op: &Roughing3dOp,
    tool: &Tool,
    margin: f64,
    stock: Option<[[f64; 2]; 2]>,
    z: f64,
    pocket: &Pocket,
    first: Option<&Rest>,
    clear: &Clear,
    left: &Left,
) -> Result<(Toolpath, Toolpath), CamError> {
    let Some(a) = &pocket.0.adaptive else {
        return Err(CamError::new("The fine stepdown needs Adaptive Clearing."));
    };
    crate::stop::check()?;
    let (feed, over) = (
        op.cutting.feed,
        a.no_engagement_feed.unwrap_or(op.cutting.feed),
    );
    // (Dev, `MITCAD_ADAPTIVE_TIMES`: how long each part takes.)
    let mut clock = std::time::Instant::now();
    let mut times = [0.0; 6];
    let mut took = |k: usize| {
        times[k] = clock.elapsed().as_secs_f64();
        clock = std::time::Instant::now();
    };
    let cut = |path| [EarlierCut { tool, path }];
    took(0);
    let room = Room {
        region: &pocket.1,
        clear: margin,
        width: tool.diameter,
        rest: first,
        left: Some(left),
    };
    let mut laps = wall_laps(&pocket.0, tool, a, stock, room);
    took(1);
    let mut lapped = Toolpath::default();
    if !laps.is_empty() {
        let mut hops = Hops::new(&pocket.0, tool, stock, room);
        let mut b = PathBuilder::new();
        // The nearest next.
        while !laps.is_empty() {
            let from = b.at();
            let near = |l: &Path| match (from, l.start()) {
                (Some(p), Some(s)) => dist2([p[0], p[1]], s),
                _ => 0.0,
            };
            let next = (0..laps.len())
                .min_by(|&i, &j| near(&laps[i]).total_cmp(&near(&laps[j])))
                .unwrap_or(0);
            let lap = laps.swap_remove(next);
            let Some(s) = lap.start() else { continue };
            let lift = a.lift_height.max(0.2);
            match from {
                Some(p) if near(&lap) < 20.0 * tool.diameter && hops.clear([p[0], p[1]], s) => {
                    b.line([p[0], p[1], z + lift], over);
                    b.line([s[0], s[1], z + lift], over);
                }
                Some(_) => b.retract_to(s, op.heights.retract),
                None => {
                    b.rapid([s[0], s[1], op.heights.clearance]);
                    b.rapid([s[0], s[1], op.heights.approach()]);
                }
            }
            b.line([s[0], s[1], z], op.cutting.plunge_feed);
            lap.cut(&mut b, z, z, feed);
            hops.cut(&lap);
        }
        lapped = b.finish();
    }
    took(2);
    // What the laps left.
    let rest = match first {
        _ if lapped.moves.is_empty() => None,
        Some(first) => Some(first.and(&cut(&lapped), z)),
        None => Some(Rest::at(&cut(&lapped), z, 0.0)),
    };
    let rest = rest.as_ref().or(first);
    let room = Room { rest, ..room };
    let done = rest.is_some() && nothing_left(&pocket.0, tool, stock, room);
    took(3);
    if done {
        tell_times(z, &times);
        return Ok((lapped, Toolpath::default()));
    }
    let told = Left::default();
    let first_try = clear(pocket, rest, Some(&told));
    if let (Ok(path), Some(_)) = (&first_try, rest)
        && rounds_wanted()
        && let Some((path, told)) = better_rounds(op, tool, stock, pocket, room, clear, a, path)
    {
        left.add_all(&told);
        took(4);
        tell_times(z, &times);
        return Ok((lapped, path));
    }
    left.add_all(&told);
    let made = match first_try {
        // What is left has no way down beside it: the whole of it.
        Err(e) if rest.is_some() => {
            if asked("MITCAD_ADAPTIVE_TIMES") {
                eprintln!("pocket at {z:.2} on what is left: {e} {:?}", e.at);
            }
            clear(pocket, None, Some(left)).inspect_err(|e| {
                if asked("MITCAD_ADAPTIVE_TIMES") {
                    let b = Area::of_region(&pocket.1).bounds();
                    eprintln!("pocket at {z:.2} refused: {e} {:?} room {b:.1?}", e.at);
                }
            })?
        }
        made => made?,
    };
    took(4);
    let motion = a.motion.unwrap_or(Motion::at_rapid(5000.0));
    let made = in_turn(
        made,
        z,
        tool.radius(),
        op.heights.retract,
        op.cutting.plunge_feed,
        motion,
    );
    took(5);
    tell_times(z, &times);
    Ok((lapped, made))
}

/// Dev knob `MITCAD_ADAPTIVE_ROUNDS` ("1" on).
fn rounds_wanted() -> bool {
    setting("MITCAD_ADAPTIVE_ROUNDS").is_ok_and(|v| v != "0")
}

/// How many times the tool goes down to the floor `z` in `path`.
fn downs(path: &Toolpath, z: f64) -> usize {
    let mut at = f64::INFINITY;
    let mut n = 0;
    for m in &path.moves {
        let to = m.to()[2];
        n += usize::from(to < z + 1e-6 && at > z + 1e-6);
        at = to;
    }
    n
}

/// A level's pocket planned as if whole, cut only where something stands,
/// where that is steadier than `made`, planned on what stands alone (which
/// starts from every side of it, and breaks up where the cuts meet).
#[allow(clippy::too_many_arguments)]
fn better_rounds(
    op: &Roughing3dOp,
    tool: &Tool,
    stock: Option<[[f64; 2]; 2]>,
    pocket: &Pocket,
    room: Room,
    clear: &Clear,
    a: &Adaptive,
    made: &Toolpath,
) -> Option<(Toolpath, Left)> {
    let z = pocket.0.depths.bottom;
    let was = downs(made, z);
    if was < 3 {
        return None;
    }
    let told = Left::default();
    let whole = clear(pocket, None, Some(&told)).ok()?;
    let ways = Ways {
        lift: a.lift_height.max(0.2),
        over: a.no_engagement_feed.unwrap_or(op.cutting.feed),
        plunge: op.cutting.plunge_feed,
        retract: op.heights.retract,
        clearance: op.heights.clearance,
    };
    let allowed = most_engaged(a, tool.radius());
    let path = where_it_cuts(&pocket.0, tool, stock, room, &whole, ways, allowed);
    let motion = a.motion.unwrap_or(Motion::at_rapid(5000.0));
    let cost = |p: &Toolpath| 60.0 * p.machine_duration(motion) + DOWN * downs(p, z) as f64;
    if asked("MITCAD_ADAPTIVE_TIMES") {
        let is = path.as_ref().map(|p| (downs(p, z), cost(p)));
        eprintln!(
            "rounds {z:.2}: {was} downs {:.1}, whole {} downs, as rounds {is:.1?}",
            cost(made),
            downs(&whole, z)
        );
    }
    let path = path.filter(|p| cost(p) < cost(made))?;
    Some((path, told))
}

/// What a way down to the floor counts for besides its time (s).
const DOWN: f64 = 1.0;

fn tell_times(z: f64, times: &[f64; 6]) {
    if asked("MITCAD_ADAPTIVE_TIMES") {
        let [cuts, laps, hops, left, clear, turn] = times;
        eprintln!(
            "pocket at {z:.2}: cuts {cuts:.2} laps {laps:.2} hops {hops:.2} left {left:.2} clear {clear:.2} turn {turn:.2}"
        );
    }
}

/// A piece of a level's path on its floor, with the way to it.
struct Pass {
    /// The moves from the pass before to this one, off the floor.
    way: Vec<Move>,
    /// How many of them, from the end, come down onto the floor, and where
    /// the first of those begins.
    down: usize,
    from: [f64; 3],
    /// Its moves on the floor, from `start` to `end`.
    cut: Vec<Move>,
    end: [f64; 3],
}

/// The places the tool sweeps, on a coarse grid (a little more than it
/// does): two passes that share none change nothing for each other.
struct Swept {
    lo: [f64; 2],
    g: f64,
    nx: usize,
    ny: usize,
}

impl Swept {
    fn of(&self, from: [f64; 3], moves: &[Move], r: f64) -> Vec<u64> {
        let mut out = vec![0u64; (self.nx * self.ny).div_ceil(64)];
        let r = r + self.g;
        let mut p = from;
        for m in moves {
            for q in move_points(p, m, 0.01 * r) {
                let n = ((dist2([p[0], p[1]], [q[0], q[1]]) / self.g).ceil() as usize).max(1);
                for k in 0..=n {
                    let t = k as f64 / n as f64;
                    let c = [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t];
                    let cell = |v: f64, k: usize| (v - self.lo[k]) / self.g;
                    let (j0, j1) = (cell(c[1] - r, 1).ceil().max(0.0), cell(c[1] + r, 1).floor());
                    for j in j0 as usize..=(j1.max(0.0) as usize).min(self.ny - 1) {
                        let dy = self.lo[1] + j as f64 * self.g - c[1];
                        let w = (r * r - dy * dy).max(0.0).sqrt();
                        let i0 = cell(c[0] - w, 0).ceil().max(0.0) as usize;
                        let i1 = (cell(c[0] + w, 0).floor().max(0.0) as usize).min(self.nx - 1);
                        for i in i0..=i1 {
                            let n = j * self.nx + i;
                            out[n / 64] |= 1 << (n % 64);
                        }
                    }
                }
                p = q;
            }
        }
        out
    }
}

/// The passes of a level at `z` in another order where that shortens the
/// ways between them: on both sides of what stands in the middle in turn,
/// over it at the retract height, instead of back along the same side each
/// time. Two passes that sweep the same floor keep their order, so each one
/// meets just what it met before.
fn in_turn(path: Toolpath, z: f64, r: f64, retract: f64, plunge: f64, motion: Motion) -> Toolpath {
    let on = |v: f64| (v - z).abs() < 1e-6;
    let mut passes: Vec<Pass> = Vec::new();
    let mut way: Vec<([f64; 3], Move)> = Vec::new();
    let mut cut: Vec<Move> = Vec::new();
    let Some(first) = path.moves.first().map(Move::to) else {
        return path;
    };
    let mut at = first;
    let mut close = |way: &mut Vec<([f64; 3], Move)>, cut: &mut Vec<Move>, end: [f64; 3]| {
        let down = way
            .iter()
            .rev()
            .take_while(|(from, m)| !matches!(m, Move::Rapid { .. }) && m.to()[2] < from[2] - 1e-9)
            .count();
        let from = way.get(way.len() - down).map_or(end, |w| w.0);
        passes.push(Pass {
            way: way.drain(..).map(|w| w.1).collect(),
            down,
            from,
            cut: std::mem::take(cut),
            end,
        });
    };
    for m in &path.moves {
        let to = m.to();
        if on(at[2]) && on(to[2]) && !matches!(m, Move::Rapid { .. }) {
            cut.push(*m);
        } else {
            if !cut.is_empty() {
                close(&mut way, &mut cut, at);
            }
            way.push((at, *m));
        }
        at = to;
    }
    if !cut.is_empty() {
        close(&mut way, &mut cut, at);
    }
    let n = passes.len();
    if !(4..=1500).contains(&n) || passes[1..].iter().any(|p| p.down == 0) {
        return path;
    }
    // What each pass sweeps (with its way down), and the way to it.
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    let mut p = first;
    for m in &path.moves {
        for q in move_points(p, m, 0.1 * r) {
            for k in 0..2 {
                lo[k] = lo[k].min(q[k]);
                hi[k] = hi[k].max(q[k]);
            }
        }
        p = m.to();
    }
    let g = (0.1 * r).max(((hi[0] - lo[0]) * (hi[1] - lo[1]) / 2e5).sqrt());
    let lo = lo.map(|v| v - r - 2.0 * g);
    let count = |k: usize| ((hi[k] + r - lo[k]) / g).ceil() as usize + 2;
    let swept = Swept {
        lo,
        g,
        nx: count(0),
        ny: count(1),
    };
    let mut before = first;
    let mut floors = Vec::with_capacity(n);
    let mut ways = Vec::with_capacity(n);
    for p in &passes {
        let own: Vec<Move> = p.way[p.way.len() - p.down..]
            .iter()
            .chain(&p.cut)
            .cloned()
            .collect();
        floors.push(swept.of(p.from, &own, r));
        ways.push(swept.of(before, &p.way, r));
        before = p.end;
    }
    let share = |a: &[u64], b: &[u64]| a.iter().zip(b).any(|(a, b)| a & b != 0);
    // Which ones before it each pass, and the way to it, needs cut.
    let needs: Vec<Vec<usize>> = (0..n)
        .map(|j| (0..j).filter(|&i| share(&floors[i], &floors[j])).collect())
        .collect();
    let way_needs: Vec<Vec<usize>> = (0..n)
        .map(|j| (0..j).filter(|&i| share(&floors[i], &ways[j])).collect())
        .collect();
    // From rest to rest.
    let time = |length: f64, feed: f64| {
        let v = feed / 60.0;
        if length > v * v / motion.accel {
            length / v + v / motion.accel
        } else {
            2.0 * (length / motion.accel).sqrt()
        }
    };
    let same = |j: usize| {
        let mut at = passes[j - 1].end;
        let (mut length, mut feed) = (0.0, 0.0_f64);
        for m in &passes[j].way {
            length += move_length(at, m);
            feed = feed.max(match m {
                Move::Line { feed, .. } | Move::Arc { feed, .. } => *feed,
                _ => motion.rapid,
            });
            at = m.to();
        }
        time(length, feed.max(1.0))
    };
    let hop = |i: usize, j: usize| {
        let (a, b) = (passes[i].end, passes[j].from);
        2.0 * time(retract - z, motion.rapid)
            + time(dist2([a[0], a[1]], [b[0], b[1]]), motion.rapid)
    };
    let old: f64 = (1..n).map(same).sum();
    let mut order = vec![0usize];
    let mut done = vec![false; n];
    done[0] = true;
    let mut total = 0.0;
    let mut here = 0;
    while order.len() < n {
        let next = (1..n)
            .filter(|&j| !done[j] && needs[j].iter().all(|&i| done[i]))
            .map(|j| {
                let straight = j == here + 1 && way_needs[j].iter().all(|&i| done[i]);
                (if straight { same(j) } else { hop(here, j) }, j)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((t, j)) = next else { return path };
        total += t;
        done[j] = true;
        order.push(j);
        here = j;
    }
    if total > 0.98 * old {
        return path;
    }
    let mut b: Vec<Move> = Vec::with_capacity(path.moves.len());
    b.push(path.moves[0]);
    let mut done = vec![false; n];
    let mut last: Option<usize> = None;
    for j in order {
        let p = &passes[j];
        match last {
            None => b.extend(p.way.iter().skip(1).cloned()),
            Some(i) if j == i + 1 && way_needs[j].iter().all(|&i| done[i]) => {
                b.extend(p.way.iter().cloned());
            }
            Some(i) => {
                let (a, to) = (passes[i].end, p.from);
                b.push(Move::Rapid {
                    to: [a[0], a[1], retract],
                });
                b.push(Move::Rapid {
                    to: [to[0], to[1], retract],
                });
                if to[2] < retract - 1e-9 {
                    b.push(Move::Line { to, feed: plunge });
                }
                b.extend(p.way[p.way.len() - p.down..].iter().cloned());
            }
        }
        b.extend(p.cut.iter().cloned());
        done[j] = true;
        last = Some(j);
    }
    // (What came after the last pass went up to the clearance: the caller's.)
    Toolpath { moves: b, ..path }
}

/// Straight up to `z` at the path's end.
fn up(path: &mut Toolpath, z: f64) {
    if let Some(at) = path.moves.last().map(Move::to)
        && at[2] < z - 1e-9
    {
        path.moves.push(Move::Rapid {
            to: [at[0], at[1], z],
        });
    }
}

/// The ways straight down of `path` that end or begin above floor the path
/// itself has cut before (its height map as it goes), at the feed `fast` to
/// a quarter millimetre above it (a millimetre where something stands), the
/// rest as they were: beside the stock's box too, where a jaw may stand, but
/// for where the tool has cut before.
fn quick_down(
    path: &mut Toolpath,
    before: &[EarlierCut],
    r: f64,
    top: f64,
    stock: [[f64; 2]; 2],
    fast: f64,
    cutting: f64,
) {
    // The box with a little round it, for where the tool comes in from.
    let [lo, hi] = [stock[0].map(|v| v - 4.0 * r), stock[1].map(|v| v + 4.0 * r)];
    let g = (r / 20.0).max(((hi[0] - lo[0]) * (hi[1] - lo[1]) / 4e6).sqrt());
    let nx = ((hi[0] - lo[0]) / g).ceil() as usize + 1;
    let ny = ((hi[1] - lo[1]) / g).ceil() as usize + 1;
    let mut heights = vec![top as f32; nx * ny];
    // The cells under a tool of the radius `r` at `p`: `each` with the
    // row's range, and how far off the row is.
    let under = |p: [f64; 2], r: f64, each: &mut dyn FnMut(std::ops::Range<usize>, f64)| {
        let row = |y: f64| (y - lo[1]) / g;
        let (j0, j1) = ((row(p[1] - r)).ceil().max(0.0), row(p[1] + r).floor());
        let mut j = j0;
        while j <= j1 && (j as usize) < ny {
            let dy = lo[1] + j * g - p[1];
            let w = (r * r - dy * dy).max(0.0).sqrt();
            let i0 = ((p[0] - w - lo[0]) / g).ceil().max(0.0);
            let i1 = ((p[0] + w - lo[0]) / g).floor().min(nx as f64 - 1.0);
            if i1 >= i0 {
                let from = j as usize * nx;
                each(from + i0 as usize..from + i1 as usize + 1, dy);
            }
            j += 1.0;
        }
    };
    // Takes a move out of the heights, by a tool of the radius `r`: a flat
    // end, or one as high that far from its middle as `end` is.
    let carve = |heights: &mut [f32], from: [f64; 3], m: &Move, r: f64, end: Option<&Cutter>| {
        let to = m.to();
        let mut p = from;
        for q in move_points(from, m, 0.01 * r) {
            let q = if dist2([from[0], from[1]], [to[0], to[1]]) < 1e-9 {
                to
            } else {
                q
            };
            let n = ((dist2([p[0], p[1]], [q[0], q[1]]) / (r / 16.0)).ceil() as usize).max(1);
            for k in 1..=n {
                let t = k as f64 / n as f64;
                let c = [0, 1, 2].map(|i| p[i] + (q[i] - p[i]) * t);
                if c[2] < top {
                    let z = c[2] as f32;
                    under([c[0], c[1]], r, &mut |cells, dy| match end {
                        None => {
                            for h in &mut heights[cells] {
                                *h = h.min(z);
                            }
                        }
                        Some(end) => {
                            for n in cells {
                                let dx = lo[0] + (n % nx) as f64 * g - c[0];
                                let z = c[2] + end.height(dx.hypot(dy));
                                heights[n] = heights[n].min(z as f32);
                            }
                        }
                    });
                }
            }
            p = q;
        }
    };
    for cut in before {
        let cutter = Cutter::of(cut.tool);
        let mut at: Option<[f64; 3]> = None;
        for m in &cut.path.moves {
            if let Some(from) = at.replace(m.to()) {
                carve(&mut heights, from, m, cutter.radius, Some(&cutter));
            }
        }
    }
    let mut out: Vec<Move> = Vec::with_capacity(path.moves.len());
    let mut at: Option<[f64; 3]> = None;
    for m in path.moves.drain(..) {
        let to = m.to();
        let Some(from) = at.replace(to) else {
            out.push(m);
            continue;
        };
        if let Move::Line { feed, .. } = m
            && dist2([from[0], from[1]], [to[0], to[1]]) < 1e-9
            && to[2] < from[2] - 0.5
        {
            let mut stands = f32::NEG_INFINITY;
            // Out over the box, where nothing was cut.
            let mut aside = (0..2).any(|k| to[k] - r < lo[k] || to[k] + r > hi[k]);
            under([to[0], to[1]], r, &mut |cells, _| {
                for n in cells {
                    stands = stands.max(heights[n]);
                    let c = [lo[0] + (n % nx) as f64 * g, lo[1] + (n / nx) as f64 * g];
                    let off = (0..2).any(|k| c[k] < stock[0][k] - g || c[k] > stock[1][k] + g);
                    aside |= off && heights[n] >= top as f32;
                }
            });
            if aside {
                out.push(m);
                carve(&mut heights, from, &m, r, None);
                continue;
            }
            let stands = f64::from(stands);
            let clear = stands <= to[2] + 1e-4;
            let stop = if clear { to[2] + 0.25 } else { stands + 1.0 };
            if stop < from[2] - 0.25 {
                out.push(Move::Line {
                    to: [to[0], to[1], stop],
                    feed: fast,
                });
                out.push(Move::Line {
                    to,
                    feed: if clear { cutting } else { feed },
                });
            } else {
                out.push(m);
            }
        } else {
            out.push(m);
        }
        let last = *out.last().unwrap_or(&m);
        carve(&mut heights, from, &last, r, None);
    }
    path.moves = out;
}

/// The toolpath of a 3D roughing.
pub fn roughing(op: &Roughing3dOp, surface: &Surface, tool: &Tool) -> Result<Toolpath, CamError> {
    roughing_told(op, surface, tool).map(|made| made.0)
}

/// What a 3D roughing with a fine stepdown has to tell of its path.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Told {
    /// The places of the areas left uncut, too narrow for the tool.
    pub left: Vec<[f64; 3]>,
    /// The places too tight for a cut within the load (a slot little wider
    /// than the tool), left uncut.
    pub tight: Vec<[f64; 3]>,
    /// The most a cut goes over the load, a share of it: 0 where all keep
    /// to it, as nearly always.
    pub over: f64,
    /// The smallest cutting radius taken where the Minimum Cutting Radius
    /// left the tool no way to keep its load; none where it is kept to.
    pub radius: Option<f64>,
    /// Without a fine stepdown: the floors too small for a level of their
    /// own (a tenth of the tool's area), with how much metal the levels
    /// leave on each (mm), where it is more than a quarter of the step
    /// down, the default fine stepdown.
    pub floors: Vec<([f64; 3], f64)>,
    /// How far apart (mm) the levels down floors with a little fall are,
    /// where a twelfth of the tool apart they would be too many: up to that
    /// much is left on those floors.
    pub farther: Option<f64>,
}

/// [`roughing`], with what there is to tell of it: with a fine stepdown an
/// area the tool has no room to go down into by its helix (of the Minimum
/// Ramp Diameter, a fifth of the tool's when not given), or too narrow for
/// its load, is left for a smaller tool.
pub fn roughing_told(
    op: &Roughing3dOp,
    surface: &Surface,
    tool: &Tool,
) -> Result<(Toolpath, Told), CamError> {
    roughing_after(op, surface, tool, &[])
}

/// [`roughing_told`] on what `before` left (rest machining, with Adaptive):
/// each level only where material stands, the tool come down to where the
/// floor is cut already or beside the stock, else by its entry. No moves
/// where nothing is left that the tool can take.
pub fn roughing_after(
    op: &Roughing3dOp,
    surface: &Surface,
    tool: &Tool,
    before: &[EarlierCut],
) -> Result<(Toolpath, Told), CamError> {
    let radius = op.adaptive.map_or(0.0, |a| a.min_cutting_radius);
    with_one_radius(radius, |radius| {
        let mut op = op.clone();
        if let Some(a) = &mut op.adaptive {
            a.min_cutting_radius = radius;
        }
        roughing_once(&op, surface, tool, before)
    })
}

/// What `make` gives with the Minimum Cutting Radius `radius`; where a level
/// needs a smaller one, all of them again with that. A level cut with it
/// goes farther into the corners than those over it, and the tool's side
/// would run into what they left there.
fn with_one_radius<T>(
    mut radius: f64,
    make: impl Fn(f64) -> Result<(T, Told), CamError>,
) -> Result<(T, Told), CamError> {
    let mut taken = None;
    loop {
        let (made, told) = make(radius)?;
        match told.radius {
            Some(smaller) if smaller < radius - 1e-9 => {
                radius = smaller;
                taken = Some(smaller);
            }
            _ => {
                return Ok((
                    made,
                    Told {
                        radius: taken,
                        ..told
                    },
                ));
            }
        }
    }
}

/// [`roughing_after`] with the Minimum Cutting Radius given on every level
/// that keeps its load with it.
fn roughing_once(
    op: &Roughing3dOp,
    surface: &Surface,
    tool: &Tool,
    before: &[EarlierCut],
) -> Result<(Toolpath, Told), CamError> {
    let resting = !before.is_empty();
    if resting && op.adaptive.is_none() {
        return Err(CamError::new(
            "Only an adaptive roughing takes what earlier operations left.",
        ));
    }
    let mut op = op.clone();
    if op.deep_first && op.adaptive.is_some() {
        op.fine_step_down.get_or_insert(op.depths.step_down);
    }
    let _settled = On::set(op.fine_step_down.is_some() && op.adaptive.is_some());
    if let (Some(a), true, Entry::Helix { radius, .. }) = (
        &mut op.adaptive,
        op.fine_step_down.is_some() || resting,
        op.entry,
    ) {
        a.min_ramp_diameter
            .get_or_insert((0.2 * tool.diameter).min(2.0 * radius));
    }
    let op = &op;
    let left = Left::default();
    check_mill(tool, &op.cutting, &op.depths)?;
    op.heights.validate(op.depths.top)?;
    op.entry.validate()?;
    if let Some(a) = &op.adaptive {
        a.validate()?;
        // (Each level is planned on its own: more would take hours.)
        let high = op.depths.top - op.depths.bottom;
        if op
            .fine_step_down
            .is_some_and(|fine| fine > 0.0 && fine < op.depths.step_down && high / fine > MOST_FINE)
        {
            return Err(CamError::new(
                "The Fine Stepdown gives more than 500 levels: set a larger one.",
            ));
        }
    }
    let tolerance = op.tolerance.unwrap_or(TOLERANCE);
    // To the sides the walls' stock to leave, below the floors'.
    let side = op.stock_to_leave;
    let lift = op.floor_stock.unwrap_or(side);
    for stock in [side, lift] {
        check_surface_op(surface, tolerance, stock, op.heights.retract)?;
    }
    // With the levels deepest first the stock to leave is square to the
    // surface, as thick on a slope as on a wall and a floor; else, and with
    // a stock of the floors' own, what the cylinder leaves to the side and
    // below, more on a slope.
    let envelope = if op.fine_step_down.is_some() && op.adaptive.is_some() && lift == side {
        SurfaceCutter::flat(tool.radius())
            .under_shank_of(tool)
            .grown(lift)
    } else {
        SurfaceCutter::flat(tool.radius())
            .under_shank_of(tool)
            .wider(side)
    };
    let (smin, smax) = surface.bounds();
    let offset = op.stock_offset.unwrap_or(0.0);
    if !(offset.is_finite() && offset >= 0.0) {
        return Err(CamError::new("The stock offset must be zero or more."));
    }
    // From outside the stock in: its box grown by the Stock Offset, as large
    // as the stock may be (all of that is cut within the load, the laps
    // along the walls too), taken a little past the bodies where they reach
    // its edge with what is left on them, so that the material round them
    // stays one piece (more air counted as stock).
    let stock = match (&op.adaptive, op.stock_contours) {
        (Some(_), Some([lo, hi])) => {
            if !(lo[0] < hi[0] && lo[1] < hi[1]) {
                return Err(CamError::new("The stock's outline is empty."));
            }
            let past = (0..2)
                .flat_map(|k| [lo[k] - (smin[k] - lift), smax[k] + lift - hi[k]])
                .fold(f64::NEG_INFINITY, f64::max);
            let by = if past > -PAST { past + 2.0 * PAST } else { 0.0 };
            let by = by + offset;
            Some([[lo[0] - by, lo[1] - by], [hi[0] + by, hi[1] + by]])
        }
        (None, Some(_)) => {
            return Err(CamError::new(
                "Stock Contours on 3D Roughing needs Adaptive Clearing.",
            ));
        }
        _ => None,
    };
    let boundary = match (&op.boundary, stock, &op.adaptive) {
        (Some(region), ..) => {
            region.validate().map_err(CamError::new)?;
            region.clone()
        }
        (None, Some([lo, hi]), Some(a)) => {
            // (As far out as the widest load needs to come in.)
            let a = op.adaptive_at(0.0, tool).unwrap_or(*a);
            let by = room_outside(&a, tool.radius(), [lo, hi], 0.0) + 1.5 * tolerance;
            Region::new(
                Contour::rectangle([lo[0] - by, lo[1] - by], [hi[0] + by, hi[1] + by]),
                Vec::new(),
            )
        }
        _ => {
            let r = tool.radius();
            Region::new(
                Contour::rectangle([smin[0] - r, smin[1] - r], [smax[0] + r, smax[1] + r]),
                Vec::new(),
            )
        }
    };
    let area = Area::of_region(&boundary);
    let (bmin, bmax) = area
        .bounds()
        .ok_or_else(|| CamError::new("The boundary encloses no area."))?;
    let step = grid_step(envelope.radius, tolerance);
    let grid = Grid::covering(bmin, bmax, step)?;
    let outlines: Vec<Vec<Segment>> = std::iter::once(&boundary.outer)
        .chain(&boundary.islands)
        .map(|c| c.segments())
        .collect();
    // Where the cylinder rests at each node (above everything outside the
    // boundary).
    let rows: Vec<usize> = (0..grid.ny).collect();
    let rests: Vec<f64> = side_by_side_of(&rows, 1, |&j| {
        if crate::stop::asked() {
            return vec![f64::INFINITY; grid.nx];
        }
        (0..grid.nx)
            .map(|i| {
                let p = grid.node(i, j);
                if area.contains(p) {
                    surface
                        .drop_cutter(&envelope, p)
                        .map_or(f64::NEG_INFINITY, |c| c.z + lift)
                } else {
                    f64::INFINITY
                }
            })
            .collect::<Vec<f64>>()
    })
    .concat();
    crate::stop::check()?;
    // (Deepest first: not for floors smaller than a tenth of the tool, which
    // the fine steps leave less than one of on.)
    let small = 0.1 * std::f64::consts::PI * tool.radius().powi(2);
    let mut under_metal = Vec::new();
    let mut farther = None;
    let floors = if let (Some(fine), Some(_)) = (op.fine_step_down, &op.adaptive) {
        // A wide floor with a little fall too: no more than a twelfth of the
        // tool is left on it, unless that takes too many levels.
        let falling = |apart: f64| surface.falling_floors(40.0 * small, apart);
        let wide = surface.wide_flats(small);
        let apart = tool.diameter / 12.0;
        let (floors, by) = with_falling(&wide, lift, &op.depths, fine, apart, &falling);
        farther = by;
        floors
    } else {
        surface.flats()
    };
    crate::stop::check()?;
    let flats: Vec<f64> = floors
        .into_iter()
        .map(|flat| flat + lift)
        .filter(|&z| z < op.depths.top - 1e-6 && z > op.depths.bottom + 1e-6)
        .collect();
    let margin = 1.5 * tolerance;
    // A level's pockets on the material from `above` down: the pocket, and
    // where the tool's center may go. None where it may go nowhere: deeper
    // levels have less room still.
    let pockets_at = |above: f64, z: f64| -> Option<Vec<(PocketOp, Region)>> {
        if crate::stop::asked() {
            return None;
        }
        let blocked: Vec<bool> = rests.iter().map(|&rest| rest > z + 1e-9).collect();
        if blocked.iter().all(|&b| b) {
            return None;
        }
        let free = |p: [f64; 2]| !surface.rests_above(&envelope, p, z + 1e-9 - lift);
        let test = |p: [f64; 2]| !area.contains(p) || !free(p);
        let loops: Vec<Polyline<f64>> = free_chains(&grid, &blocked, &test, 1e-6)
            .iter()
            .filter(|c| c.closed)
            .map(|c| along_boundary(&c.points, &outlines, &free, 3.0 * step))
            .filter_map(|points| outline(&points, &simplified_loop(&points, tolerance / 2.0)))
            .map(|c| c.to_pline())
            .collect();
        if loops.is_empty() {
            return None;
        }
        let mut pockets = Vec::new();
        // The pocket keeps the tool's center inside that area itself, the
        // margin off its edges (mitcad#1829). Grown by the tool's radius
        // into walls and kept the radius off them again, the area would be
        // closed: an island of the boundary narrower than the tool and the
        // boundary's inward corners would open to the center.
        for region in regions_of(&Shape::from_plines(loops)) {
            // Room for the tool at all.
            if is_empty(&shape_offset(&region_shape(&region), margin)) {
                continue;
            }
            // The material the tool can reach from there, which adaptive
            // clearing measures its engagement on.
            let grown = shape_offset(&region_shape(&region), -tool.radius());
            let material = regions_of(&grown)
                .into_iter()
                .max_by(|a, b| a.outer.area().abs().total_cmp(&b.outer.area().abs()))
                .unwrap_or_else(|| region.clone());
            let level = PocketOp {
                region: material,
                stepover: op.stepover,
                direction: op.direction,
                depths: Depths {
                    top: above,
                    bottom: z,
                    step_down: above - z,
                },
                heights: op.heights,
                // The room keeps the margin.
                stock_to_leave: 0.0,
                cutting: op.cutting,
                entry: op.entry,
                adaptive: op.adaptive_at(above - z, tool),
                finish: super::pocket::PocketFinishing {
                    predrill: op.predrill.clone(),
                    ..Default::default()
                },
            };
            // Nothing of it in the stock itself (the bodies fill it there).
            if let Some([lo, hi]) = op.stock_contours
                && !reaches_into(&level.region, lo, hi, tool.radius() / 20.0)
            {
                continue;
            }
            pockets.push((level, region));
        }
        Some(pockets)
    };
    let clear = |(level, region): &Pocket, rest: Option<&Rest>, left: Option<&Left>| {
        // The loops are spaced for the tool's diameter: the levels are
        // rough, the tool taken as its cylinder (a bull nose's floor
        // ridges are left for the finishing, mitcad#2591).
        let room = Room {
            region,
            clear: margin,
            width: tool.diameter,
            rest,
            left,
        };
        if let (Some(a), Some(stock)) = (&level.adaptive, stock)
            && let Some(made) = level_from_outside(level, tool, a, stock, 0.0, room)
        {
            return made;
        }
        pocket_in(level, tool, room)
    };
    // The steps' levels, each step from its deepest level up, on what those
    // before left.
    let by_steps = |mut steps: Vec<Vec<Level>>| -> Result<Toolpath, CamError> {
        let mut path = Toolpath::default();
        // A pocket works on two or three threads itself.
        let turns = Turns::new(at_once());
        let make = |levels: &Vec<Level>| {
            up_from(
                op, tool, margin, stock, levels, before, &clear, &left, &turns,
            )
        };
        let mut made = side_by_side_of(&steps, 1, make)
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;
        not_under_left(&mut steps, &mut made, before, tool, stock, &left, &make)?;
        for made in made {
            path.moves.extend(made.moves);
        }
        if let Some(a) = &op.adaptive {
            let feed = op.cutting.feed;
            quick_down(
                &mut path,
                before,
                tool.radius(),
                op.depths.top,
                match stock {
                    Some(stock) => stock,
                    None => [
                        bmin.map(|v| v - tool.radius()),
                        bmax.map(|v| v + tool.radius()),
                    ],
                },
                a.no_engagement_feed.unwrap_or(feed).max(feed),
                feed,
            );
        }
        Ok(path)
    };
    let mut path = Toolpath::default();
    if let (Some(_), Some(fine)) = (&op.adaptive, op.fine_step_down) {
        if !(fine.is_finite() && fine > 0.0) {
            return Err(CamError::new("The fine stepdown must be more than zero."));
        }
        op.depths.levels()?;
        let t0 = std::time::Instant::now();
        // Outside the stock: in the air.
        let open: Vec<bool> = match stock {
            Some([lo, hi]) => {
                let r = tool.radius();
                grid.nodes()
                    .iter()
                    .map(|p| {
                        p[0] < lo[0] - r || p[0] > hi[0] + r || p[1] < lo[1] - r || p[1] > hi[1] + r
                    })
                    .collect()
            }
            None => vec![false; rests.len()],
        };
        let mut sorted: Vec<f64> = rests
            .iter()
            .zip(&open)
            .filter(|(_, o)| !**o)
            .map(|(&rest, _)| rest)
            .collect();
        sorted.sort_by(f64::total_cmp);
        let load = op.adaptive.map_or(1.0, |a| a.radial_depth(tool.radius()));
        let minutes = grid.h * grid.h / load / op.cutting.feed;
        let room = |z: f64| sorted.partition_point(|&rest| rest <= z + 1e-9) as f64 * minutes;
        // A helix down into each area nothing leads into (one too small for
        // it, less).
        let known = std::cell::RefCell::new(std::collections::HashMap::new());
        let ways_down = |from: f64, z: f64, below: Option<f64>| {
            let Entry::Helix { radius, angle } = op.entry else {
                return 0.0;
            };
            let key = (z.to_bits(), below.map(f64::to_bits));
            let mut known = known.borrow_mut();
            let areas = known
                .entry(key)
                .or_insert_with(|| new_areas(&rests, grid.nx, z, below, &open));
            let around = std::f64::consts::PI * radius * radius / (grid.h * grid.h);
            let share: f64 = areas.iter().map(|&n| (n as f64 / around).min(1.0)).sum();
            let feed = op.cutting.ramp_feed.unwrap_or(op.cutting.plunge_feed);
            share * (from - z) / angle.to_radians().sin().max(1e-3) / feed
        };
        let steps = deep_steps(&op.depths, &flats, fine, &room, &ways_down);
        if asked("MITCAD_ADAPTIVE_TIMES") {
            eprintln!("deep steps: {steps:.2?}");
        }
        // No fine steps: the metal on the floors too small for a level.
        if fine >= op.depths.step_down - 1e-9 {
            let most = op.depths.step_down / 4.0;
            for [x, y, flat] in surface.small_flats(small) {
                let (at, z) = ([x, y], flat + lift);
                let inside = z < op.depths.top - 1e-6 && z > op.depths.bottom + 1e-6;
                if !inside
                    || !area.contains(at)
                    || surface.rests_above(&envelope, at, z + 1e-9 - lift)
                {
                    continue;
                }
                let above = steps
                    .iter()
                    .flat_map(|s| s.levels.iter().copied())
                    .filter(|l| *l >= z - 1e-6)
                    .fold(op.depths.top, f64::min);
                let cut = resting && Rest::at(before, z + most, 0.0).cut_over(at);
                if above - z > most && !cut {
                    under_metal.push(([x, y, z], above - z));
                }
            }
        }
        // Where the tool may go at each level, none needing another's.
        let heights: Vec<(f64, f64)> = steps
            .iter()
            .flat_map(|s| s.levels.iter().map(|&z| (s.top, z)))
            .collect();
        let mut areas =
            side_by_side_of(&heights, 1, |&(top, z)| (z, pockets_at(top, z))).into_iter();
        let steps: Vec<Vec<Level>> = steps
            .iter()
            .map(|s| areas.by_ref().take(s.levels.len()).collect())
            .collect();
        if asked("MITCAD_ADAPTIVE_TIMES") {
            eprintln!(
                "areas of {} levels: {:.1} s",
                heights.len(),
                t0.elapsed().as_secs_f64()
            );
        }
        path = by_steps(steps)?;
    } else {
        let mut levels = op.depths.levels()?;
        for &z in &flats {
            if levels.iter().all(|l| (l - z).abs() > 1e-3) {
                levels.push(z);
            }
        }
        levels.sort_by(|a, b| b.total_cmp(a));
        let mut made: Vec<Level> = Vec::new();
        let mut above = op.depths.top;
        for &z in &levels {
            let Some(here) = pockets_at(above, z) else {
                break;
            };
            made.push((z, Some(here)));
            above = z;
        }
        if resting {
            path = by_steps(made.into_iter().map(|level| vec![level]).collect())?;
        } else {
            let pockets: Vec<Pocket> = made.into_iter().flat_map(|l| l.1).flatten().collect();
            for made in side_by_side(&pockets, |pocket| clear(pocket, None, None)) {
                path.moves.extend(made?.moves);
            }
        }
    }
    crate::stop::check()?;
    if path.moves.is_empty() && !resting {
        return Err(CamError::nothing(
            "The 3D roughing has nothing to clear between its top and bottom.",
        ));
    }
    let told = Told {
        left: left.areas(tool.diameter),
        tight: left.tight_areas(tool.diameter),
        over: left.over(),
        radius: left.radius(),
        floors: under_metal,
        farther,
    };
    Ok((path, told))
}


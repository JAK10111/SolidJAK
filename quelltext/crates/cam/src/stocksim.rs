//! Solid JAK 7: the simulation with material removal, like Fusion's AKTIONEN → Simulieren.
//!
//! - [`Timeline`]: every operation's toolpath as points with the time the machine reaches
//!   them (rapids at the machine's rapid speed, cuts at their feed, tool changes), so a play
//!   bar can run the program at any speed and jump anywhere.
//! - [`ZMap`]: the stock as a height map (one Z per cell). Moving the tool along the timeline
//!   lowers the cells under it – what is left is the part as it would come off the machine.
//!   Rapids that take material off are collisions (Fusion: „Kollision“); cuts below the model
//!   are marked as damage to the part.
//! - [`ZMap::surface`]: triangles of the stock for the 3D view.

use crate::machine::Machine;
use crate::program::{Section, Stock};
use crate::surface::{Cutter, TriMesh};
use crate::tool::{Tool, ToolKind};

/// How far (mm) a cut may reach sideways past the model's triangles before it counts as
/// „Teil verletzt“: the facets of round faces lie up to the mesh's chord tolerance inside the
/// true surface. Deeper than 0,05 mm counts too (see `stamp`).
pub const TOUCH: f64 = 0.05;
use crate::toolpath::{Move, P3};

pub mod compare;
mod dexel;
pub use dexel::SideDexels;

/// One point of the timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub p: P3,
    /// Seconds from the start of the program.
    pub t: f64,
    pub rapid: bool,
    /// Index into [`Timeline::sections`].
    pub section: u16,
    /// Feed on the way to this point, mm/min.
    pub feed: f64,
    /// 22: Zeile im G-Code (ab 0), aus der dieser Punkt kommt; 0 ohne G-Code.
    pub line: u32,
}

/// One operation on the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub name: String,
    pub tool: Tool,
    /// 17 Teil 4: so tief darf die Bearbeitung gewollt ins Modell (Fase, Entgraten, Gravieren),
    /// ohne „Teil verletzt“, mm.
    pub allow_cut: f64,
    /// Steps `first..end` belong to it.
    pub first: usize,
    pub end: usize,
    pub t0: f64,
    pub t1: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Timeline {
    pub steps: Vec<Step>,
    pub sections: Vec<Part>,
    pub total: f64,
}

impl Timeline {
    /// The program's sections one after the other, sampled every `step` mm (made coarser when
    /// the program would need more than `max` points).
    pub fn build(m: &Machine, sections: &[Section], clearance: f64, step: f64, max: usize) -> Result<Timeline, String> {
        // Length first, to pick a step that fits.
        let mut length = 0.0;
        for s in sections {
            let (r, c, _) = s.toolpath.lengths([0.0, 0.0, clearance]);
            length += r + c;
        }
        let step = step.max(length / max.max(1000) as f64).max(0.01);
        let mut tl = Timeline::default();
        let mut at: Option<P3> = None;
        let mut t = 0.0;
        let mut prev_tool = None;
        for (si, s) in sections.iter().enumerate() {
            if si > u16::MAX as usize {
                return Err("Simulation: zu viele Bearbeitungen".into());
            }
            if prev_tool.is_some_and(|n| n != s.tool.number) {
                t += m.tool_change_seconds;
            }
            prev_tool = Some(s.tool.number);
            let first_xy = s.toolpath.moves.iter().find_map(|mv| match mv {
                Move::Rapid(p) | Move::Linear { to: p, .. } | Move::Arc { to: p, .. } => Some([p[0], p[1]]),
                Move::Drill { x, y, .. } => Some([*x, *y]),
            });
            let start = at.map(|a| [a[0], a[1], clearance]).unwrap_or_else(|| {
                let xy = first_xy.unwrap_or([0.0, 0.0]);
                [xy[0], xy[1], clearance]
            });
            let first = tl.steps.len();
            let t0 = t;
            tl.steps.push(Step { p: start, t, rapid: true, section: si as u16, feed: m.rapid, line: 0 });
            let mut cur = start;
            let rapid_feed = m.rapid.max(1.0);
            let push = |tl: &mut Timeline, p: P3, rapid: bool, feed: f64, cur: &mut P3, t: &mut f64| -> Result<(), String> {
                if rapid {
                    // 9.4: Eilgang je Achse.
                    *t += m.rapid_minutes([p[0] - cur[0], p[1] - cur[1], p[2] - cur[2]]) * 60.0;
                } else {
                    let d = ((p[0] - cur[0]).powi(2) + (p[1] - cur[1]).powi(2) + (p[2] - cur[2]).powi(2)).sqrt();
                    *t += d / feed.max(1.0) * 60.0;
                }
                *cur = p;
                if tl.steps.len() >= max.saturating_mul(2) {
                    return Err("Simulation: zu viele Punkte".into());
                }
                tl.steps.push(Step { p, t: *t, rapid, section: si as u16, feed, line: 0 });
                Ok(())
            };
            for mv in &s.toolpath.expanded().moves {
                match *mv {
                    Move::Rapid(to) | Move::Linear { to, .. } => {
                        let (rapid, feed) = match mv {
                            Move::Linear { feed, .. } => (false, *feed),
                            _ => (true, rapid_feed),
                        };
                        let l = ((to[0] - cur[0]).powi(2) + (to[1] - cur[1]).powi(2) + (to[2] - cur[2]).powi(2)).sqrt();
                        let n = ((l / step).ceil() as usize).max(1);
                        let a = cur;
                        for i in 1..=n {
                            let k = i as f64 / n as f64;
                            let p = if i == n { to } else { [a[0] + (to[0] - a[0]) * k, a[1] + (to[1] - a[1]) * k, a[2] + (to[2] - a[2]) * k] };
                            push(&mut tl, p, rapid, feed, &mut cur, &mut t)?;
                        }
                    }
                    Move::Arc { to, center, clockwise, feed } => {
                        let a = cur;
                        let r = (a[0] - center[0]).hypot(a[1] - center[1]);
                        let a0 = (a[1] - center[1]).atan2(a[0] - center[0]);
                        let a1 = (to[1] - center[1]).atan2(to[0] - center[0]);
                        let mut sweep = if clockwise { a0 - a1 } else { a1 - a0 };
                        sweep = sweep.rem_euclid(std::f64::consts::TAU);
                        if sweep < 1e-12 {
                            sweep = std::f64::consts::TAU;
                        }
                        let len = (r * sweep).hypot(to[2] - a[2]);
                        let n = ((len / step).ceil() as usize).max(1);
                        let sign = if clockwise { -1.0 } else { 1.0 };
                        for i in 1..=n {
                            let k = i as f64 / n as f64;
                            let p = if i == n {
                                to
                            } else {
                                let ang = a0 + sign * sweep * k;
                                [center[0] + r * ang.cos(), center[1] + r * ang.sin(), a[2] + (to[2] - a[2]) * k]
                            };
                            push(&mut tl, p, false, feed, &mut cur, &mut t)?;
                        }
                    }
                    Move::Drill { .. } => return Err("Simulation: Bohrzyklus nicht aufgelöst".into()),
                }
            }
            at = Some(cur);
            let end = tl.steps.len();
            tl.sections.push(Part { name: s.name.clone(), tool: s.tool.clone(), allow_cut: s.allow_cut, first, end, t0, t1: t });
        }
        tl.total = t;
        Ok(tl)
    }

    /// A2: the timeline from the G-code as the machine gets it ([`crate::ncread`]): with the
    /// moves between operations (up to the machine top, tool change, XY at the top, `G43`) and
    /// the way home at the end. `marks[i]`: line of section `i`'s title in the G-code (from
    /// [`crate::post::mach4::sim_text`]); moves before the first mark belong to section 0.
    pub fn from_nc(m: &Machine, sections: &[Section], run: &crate::ncread::NcRun, marks: &[usize], step: f64, max: usize) -> Result<Timeline, String> {
        use crate::ncread::NcEvent;
        if sections.is_empty() || marks.len() != sections.len() {
            return Err("Simulation: G-Code und Bearbeitungen passen nicht zusammen".into());
        }
        let length: f64 = run
            .moves
            .iter()
            .map(|mv| match mv.arc {
                Some((c, _)) => {
                    let r = (mv.from[0] - c[0]).hypot(mv.from[1] - c[1]);
                    (r * std::f64::consts::PI).hypot(mv.to[2] - mv.from[2])
                }
                None => crate::toolpath::dist(mv.from, mv.to),
            })
            .sum();
        let step = step.max(length / max.max(1000) as f64).max(0.01);
        let section_of = |line: usize| marks.iter().rposition(|&l| l <= line).unwrap_or(0);
        // A4: Zeit je Bewegung mit Beschleunigung, gleichmäßig auf ihre Punkte verteilt.
        let dur = crate::time::durations(m, run);
        let mut tl = Timeline::default();
        let mut t = 0.0;
        let mut cur = run.moves.first().map(|mv| mv.from).unwrap_or([0.0; 3]);
        let mut si = 0usize;
        let mut first = 0usize;
        let mut t0 = 0.0;
        tl.steps.push(Step { p: cur, t, rapid: true, section: 0, feed: m.rapid, line: 0 });
        let mut events = run.events.iter().peekable();
        let mut changes_seen = 0usize;
        for (k, mv) in run.moves.iter().enumerate() {
            while let Some(NcEvent::ToolChange { before, .. }) = events.peek() {
                if *before > k {
                    break;
                }
                // The first tool is put in before the program starts (touched off by hand).
                if changes_seen > 0 {
                    t += m.tool_change_seconds;
                }
                changes_seen += 1;
                events.next();
            }
            let s_new = section_of(mv.line).min(sections.len() - 1);
            while s_new > si {
                let end = tl.steps.len();
                tl.sections.push(Part { name: sections[si].name.clone(), tool: sections[si].tool.clone(), allow_cut: sections[si].allow_cut, first, end, t0, t1: t });
                si += 1;
                first = end;
                t0 = t;
            }
            if crate::toolpath::dist(cur, mv.from) > 1e-6 {
                // A jump (tool length): the tip moves without the machine moving.
                cur = mv.from;
            }
            let push = |tl: &mut Timeline, p: P3, cur: &mut P3, t: &mut f64, dt: f64| -> Result<(), String> {
                *t += dt;
                *cur = p;
                if tl.steps.len() >= max.saturating_mul(2) {
                    return Err("Simulation: zu viele Punkte".into());
                }
                tl.steps.push(Step { p, t: *t, rapid: mv.rapid, section: si as u16, feed: if mv.rapid { m.rapid } else { mv.feed }, line: mv.line as u32 });
                Ok(())
            };
            match mv.arc {
                None => {
                    let a = cur;
                    let to = mv.to;
                    let n = ((crate::toolpath::dist(a, to) / step).ceil() as usize).max(1);
                    for i in 1..=n {
                        let q = i as f64 / n as f64;
                        let p = if i == n { to } else { [a[0] + (to[0] - a[0]) * q, a[1] + (to[1] - a[1]) * q, a[2] + (to[2] - a[2]) * q] };
                        push(&mut tl, p, &mut cur, &mut t, dur[k] / n as f64)?;
                    }
                }
                Some((center, clockwise)) => {
                    let a = cur;
                    let to = mv.to;
                    let r = (a[0] - center[0]).hypot(a[1] - center[1]);
                    let a0 = (a[1] - center[1]).atan2(a[0] - center[0]);
                    let a1 = (to[1] - center[1]).atan2(to[0] - center[0]);
                    let mut sweep = if clockwise { a0 - a1 } else { a1 - a0 };
                    sweep = sweep.rem_euclid(std::f64::consts::TAU);
                    if sweep < 1e-12 {
                        sweep = std::f64::consts::TAU;
                    }
                    let len = (r * sweep).hypot(to[2] - a[2]);
                    let n = ((len / step).ceil() as usize).max(1);
                    let sign = if clockwise { -1.0 } else { 1.0 };
                    for i in 1..=n {
                        let q = i as f64 / n as f64;
                        let p = if i == n {
                            to
                        } else {
                            let ang = a0 + sign * sweep * q;
                            [center[0] + r * ang.cos(), center[1] + r * ang.sin(), a[2] + (to[2] - a[2]) * q]
                        };
                        push(&mut tl, p, &mut cur, &mut t, dur[k] / n as f64)?;
                    }
                }
            }
        }
        let end = tl.steps.len();
        tl.sections.push(Part { name: sections[si].name.clone(), tool: sections[si].tool.clone(), allow_cut: sections[si].allow_cut, first, end, t0, t1: t });
        // Sections without any move of their own (should not happen) still get an entry.
        while tl.sections.len() < sections.len() {
            let i = tl.sections.len();
            tl.sections.push(Part { name: sections[i].name.clone(), tool: sections[i].tool.clone(), allow_cut: sections[i].allow_cut, first: end, end, t0: t, t1: t });
        }
        tl.total = t;
        Ok(tl)
    }

    /// The last step reached at time `t` (seconds).
    pub fn index_at(&self, t: f64) -> usize {
        match self.steps.binary_search_by(|s| s.t.total_cmp(&t)) {
            Ok(i) => i,
            Err(0) => 0,
            Err(i) => i - 1,
        }
    }

    /// The tool position at time `t`, between two steps.
    pub fn position_at(&self, t: f64) -> Option<(P3, usize)> {
        if self.steps.is_empty() {
            return None;
        }
        let i = self.index_at(t);
        let a = self.steps[i];
        let Some(b) = self.steps.get(i + 1) else { return Some((a.p, i)) };
        let k = if b.t > a.t { ((t - a.t) / (b.t - a.t)).clamp(0.0, 1.0) } else { 1.0 };
        Some(([a.p[0] + (b.p[0] - a.p[0]) * k, a.p[1] + (b.p[1] - a.p[1]) * k, a.p[2] + (b.p[2] - a.p[2]) * k], i))
    }
}

/// The shape of a tool for removing material: a mill ([`Cutter`]) or a point (drill, countersink,
/// chamfer mill).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SimCutter {
    pub radius: f64,
    corner: f64,
    /// The cone of pointed tools (27: with a flat or a ball tip for engravers).
    cone: Option<crate::tool::Cone>,
    /// 8 / Stufe B: the holder as cylinders above the tip (from the tool's holder shape, else
    /// the collet nut estimated from the name).
    pub holder: Option<HolderRings>,
    /// 8: a shank wider than the cutter: radius and how far above the tip it starts.
    pub shank: Option<(f64, f64)>,
    /// Stufe B: spindle nose (gauge plane) above the tip: holder projection + stick-out.
    pub gauge: f64,
    /// 17 Teil 4: so tief darf diese Bearbeitung gewollt ins Modell ([`Part::allow_cut`]).
    pub allow_cut: f64,
    /// 25: Schneidenlänge ab der Spitze – darüber schneidet nichts, dort darf kein Material sein.
    pub flute: f64,
}

impl SimCutter {
    /// 17 Teil 4: the cutter of a timeline part, with how deep it may cut the model on purpose.
    pub fn of_part(p: &Part) -> SimCutter {
        SimCutter { allow_cut: p.allow_cut.max(0.0), ..SimCutter::of(&p.tool) }
    }

    pub fn of(tool: &Tool) -> SimCutter {
        let r = tool.radius().max(0.01);
        let (corner, cone) = match tool.kind {
            k if k.pointed() => (0.0, tool.cone()),
            ToolKind::BallEndMill => (r, None),
            ToolKind::BullNoseEndMill => (tool.corner_radius.clamp(0.0, r), None),
            _ => (0.0, None),
        };
        // 8 / Stufe B: holder and shank. The holder's face at the stick-out above the tip; its
        // shape from the holder library, else (only a name) the collet nut by the ER size in the
        // name (ER11 … ER40, else ER20 as on JAK's BT30-ER20), 60 mm long.
        let start = tool.stickout.max(tool.flute_length);
        let holder = (tool.stickout > 0.0).then(|| match &tool.holder_shape {
            Some(h) if !h.segments.is_empty() => HolderRings::of(h, start, r),
            _ => HolderRings::estimated(holder_radius(&tool.holder).max(r), start),
        });
        let sr = tool.shank_diameter / 2.0;
        let shank = (sr > r + 0.01 && tool.flute_length > 0.0).then_some((sr, tool.flute_length));
        let gauge = tool.holder_shape.as_ref().filter(|h| !h.segments.is_empty()).map_or(crate::kinematics::MachineModel::jak_v22().holder_projection, |h| h.gauge_length()) + tool.stickout;
        SimCutter { radius: r, corner, cone, holder, shank, gauge, allow_cut: 0.0, flute: if tool.flute_length > 0.0 { tool.flute_length } else { f64::INFINITY } }
    }

    /// Height of the tool's surface above its tip at distance `d` from the axis.
    pub fn height(&self, d: f64) -> Option<f64> {
        if d > self.radius {
            return None;
        }
        match self.cone {
            Some(c) => Some(c.height(d)),
            None => Cutter::new(self.radius, self.corner).height(d),
        }
    }

    /// [`SimCutter::height`] with `d` held to the radius (for the sweep, where rounding can put
    /// `d` a hair outside).
    #[inline]
    pub fn h(&self, d: f64) -> f64 {
        let d = d.min(self.radius);
        match self.cone {
            Some(c) => c.height(d),
            None => {
                let flat = self.radius - self.corner;
                if d <= flat {
                    0.0
                } else {
                    let e = (d - flat).min(self.corner);
                    self.corner - (self.corner * self.corner - e * e).max(0.0).sqrt()
                }
            }
        }
    }

    /// A flat end mill (no corner radius, no point).
    pub fn is_flat(&self) -> bool {
        self.cone.is_none() && self.corner <= 1e-9
    }
}

/// Stufe B: the holder of a [`SimCutter`] as up to [`crate::holder::MAX_SEGMENTS`] cylinders:
/// (radius, from, to) in mm above the tool tip. Kept in a fixed list so `SimCutter` stays `Copy`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HolderRings {
    n: usize,
    rings: [(f64, f64, f64); crate::holder::MAX_SEGMENTS],
    /// Only estimated from the holder's name (no shape in the library).
    pub estimated: bool,
}

impl HolderRings {
    /// The holder `h` with its lower face `start` mm above the tip; no ring thinner than the
    /// cutter radius `r`.
    pub fn of(h: &crate::holder::Holder, start: f64, r: f64) -> Self {
        let mut out = HolderRings { n: 0, rings: [(0.0, 0.0, 0.0); crate::holder::MAX_SEGMENTS], estimated: false };
        for (rad, a, b) in h.rings().into_iter().take(crate::holder::MAX_SEGMENTS) {
            out.rings[out.n] = (rad.max(r), start + a, start + b);
            out.n += 1;
        }
        out
    }

    /// One cylinder of radius `rad` from `start`, 60 mm long (the old estimate).
    pub fn estimated(rad: f64, start: f64) -> Self {
        let mut rings = [(0.0, 0.0, 0.0); crate::holder::MAX_SEGMENTS];
        rings[0] = (rad, start, start + 60.0);
        HolderRings { n: 1, rings, estimated: true }
    }

    pub fn iter(&self) -> impl Iterator<Item = (f64, f64, f64)> + '_ {
        self.rings[..self.n].iter().copied()
    }

    /// Height of the holder's lower face above the tip.
    pub fn bottom(&self) -> f64 {
        self.iter().map(|r| r.1).fold(f64::INFINITY, f64::min)
    }

    /// Height of the holder's top (the gauge face) above the tip.
    pub fn top(&self) -> f64 {
        self.iter().map(|r| r.2).fold(0.0, f64::max)
    }
}

/// 8: radius (mm) of the collet nut by the holder's name: ER11 9,5 · ER16 14 · ER20 17 · ER25 21 ·
/// ER32 25 · ER40 31; unknown: 17 (JAK's BT30-ER20). Outside diameters of standard nuts.
pub fn holder_radius(name: &str) -> f64 {
    let n = name.to_ascii_uppercase();
    for (k, r) in [("ER11", 9.5), ("ER16", 14.0), ("ER20", 17.0), ("ER25", 21.0), ("ER32", 25.0), ("ER40", 31.0)] {
        if n.contains(k) {
            return r;
        }
    }
    17.0
}

/// 25: Schnitt tiefer als die Schneide lang ist.
pub const TOO_DEEP: &str = "Schnitt tiefer als die Schneidenlänge";
/// 25: ein Eilgang geht durch Material.
pub const RAPID_HIT: &str = "Kollision im Eilgang";

/// A place where the simulation found something wrong.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub t: f64,
    pub p: P3,
    pub section: u16,
    /// „Kollision im Eilgang“, „Teil verletzt“, „Halter berührt Rohteil“ or „Schaft berührt
    /// Rohteil“.
    pub what: &'static str,
}

/// Samples per side of a [`ZMap`] tile.
pub const TILE: usize = 32;

/// 17 Teil 3: keys of [`ZMap::compare_key`] (besides `u16::MAX - 1`, into the part).
pub const CMP_OK: u16 = 0;
/// Rest material up to 0,5 mm.
pub const CMP_REST_NEAR: u16 = 1;
/// Rest material up to 2 mm.
pub const CMP_REST_MID: u16 = 2;
/// More than 2 mm left (also stock beside the part that is still there).
pub const CMP_REST_FAR: u16 = 3;
/// Cut through beside the part: nothing left.
pub const CMP_GONE: u16 = 4;
/// Never cut.
pub const CMP_UNCUT: u16 = u16::MAX;

/// 17 Teil 3: the „Vergleich“ class of `e` mm material over the part.
pub fn cmp_class(e: f32, tol: f32) -> u16 {
    if e <= tol {
        CMP_OK
    } else if e <= 0.5 {
        CMP_REST_NEAR
    } else if e <= 2.0 {
        CMP_REST_MID
    } else {
        CMP_REST_FAR
    }
}

/// One tile of the stock: [`TILE`] × [`TILE`] samples, made only where a tool cut.
#[derive(Clone, Debug)]
struct Tile {
    z: Vec<f32>,
    /// Which section cut the sample last (`u16::MAX`: never cut).
    by: Vec<u16>,
    /// Highest model Z under each sample (−∞: no model), to spot damage to the part.
    model: Vec<f32>,
    /// 28: samples right on a wall of the model (index, sorted) and the wall's top there: `model`
    /// has the lowest height within [`TOUCH`], the foot of the wall.
    walls: Vec<(u16, f32)>,
    damaged: Vec<bool>,
    /// Bumped whenever a sample of the tile changes.
    rev: u64,
}

/// What one sweep of the tool did.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Swept {
    /// Most material taken off a sample (mm).
    pub most: f64,
    /// Where along the move (0 … 1) that was.
    pub most_at: f64,
    /// Where along the move the model was first cut.
    pub hurt_at: Option<f64>,
    /// 25: Where along the move material higher than the flutes was first cut.
    pub deep_at: Option<f64>,
    /// 29: Material taken off, mm³ (what every sample lost × its square).
    pub volume: f64,
}

/// The stock as a height map: one Z per sample point, `g` mm apart.
///
/// Solid JAK 8: the samples are kept in tiles of [`TILE`] × [`TILE`]. A tile is only made when a
/// tool first cuts into it – until then it is the untouched top of the stock. So the samples can
/// be fine (down to 0,05 mm) where the tools work, and the walls come out smooth, without the
/// memory of a fine grid over the whole stock. The model under a tile is read when the tile is
/// made.
#[derive(Clone, Debug)]
pub struct ZMap {
    pub x0: f64,
    pub y0: f64,
    /// Ende des Rohteils in X und Y; der letzte Messpunkt kann knapp daneben liegen.
    edge: [f64; 2],
    pub g: f64,
    /// Samples in X and Y.
    pub nx: usize,
    pub ny: usize,
    pub top: f64,
    pub bottom: f64,
    /// Tiles in X and Y.
    pub tx: usize,
    pub ty: usize,
    tiles: Vec<Option<Box<Tile>>>,
    mesh: Option<std::sync::Arc<TriMesh>>,
    /// 27: the model stands at each of these places (several equal parts); empty: where it is.
    places: Vec<[f64; 2]>,
    buf: Vec<u32>,
    /// Bumped whenever a sample changes (the view rebuilds its triangles then).
    pub revision: u64,
    /// 9: the Spannmittel as boxes in work coordinates; the tool, its shank and holder are
    /// checked against them.
    pub fixture: Vec<crate::fixture::Aabb>,
    /// Stufe B: what moves with Z above (and beside) the holder – spindle housing, nose ring,
    /// Z slide – as boxes round the spindle axis; checked against stock and Spannmittel.
    pub spindle: Option<std::sync::Arc<SpindleShape>>,
    /// 11.6: fixed machine parts beside the spindle (Z plate with rails and BF12, stopper):
    /// `[x0, x1, y0, y1, z0, z1]`, X/Y relative to the tool axis, Z in work coordinates.
    pub fixed: Vec<[f64; 6]>,
    /// 14: stock carried over from the setup before (turned over): the top of every sample
    /// before this setup cuts (`None`: the stock's top everywhere) …
    start: Option<std::sync::Arc<Vec<f32>>>,
    /// … and where the material of the sample ends below (what the setup before took from the
    /// other side). Cut down to there, the sample is gone (top = stock bottom).
    floor: Option<std::sync::Arc<Vec<f32>>>,
    /// 20: Seitenstäbchen für ein glattes Bild (nur in der Simulationsansicht, siehe
    /// [`ZMap::enable_sides`]).
    sides: Option<Box<SideDexels>>,
}

/// 22: ein gemerkter Abtrag (siehe [`ZMap::snapshot`]).
#[derive(Clone, Debug)]
pub struct ZMapSnap {
    tiles: Vec<Option<Box<Tile>>>,
    sides: Option<Box<SideDexels>>,
}

/// Stufe B: the spindle and everything that moves with Z, as boxes in work directions relative
/// to the spindle axis at the gauge plane: `[x0, x1, y0, y1, z0, z1]`, z up from the gauge plane
/// (the face the holder's flange sits against). Made from the machine STEP (component „7 Z-Achse“),
/// see [`SpindleShape::from_triangles`]; the app reads it from JAK's machine STEP.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpindleShape {
    pub boxes: Vec<[f64; 6]>,
}

impl SpindleShape {
    /// Slices the triangles (model coordinates of the machine as drawn at home) every `slice`
    /// mm from `below` under to `above` over the gauge plane, each slice the bounding rectangle
    /// of all triangles reaching into it (conservative), grown by `extra` mm; slices with the
    /// same rectangle are merged. Model → work directions as in [`crate::kinematics::table_shift`]:
    /// work X = model Y, work Y = −model X.
    pub fn from_triangles(tris: &[[P3; 3]], model: &crate::kinematics::MachineModel, below: f64, above: f64, slice: f64, extra: f64) -> SpindleShape {
        let n = (((above + below) / slice).ceil() as usize).max(1);
        let mut rect = vec![[f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY]; n];
        let nose = model.spindle_nose;
        for t in tris {
            let w: Vec<P3> = t.iter().map(|p| [p[1] - nose[1], -(p[0] - nose[0]), p[2] - nose[2]]).collect();
            let zmin = w.iter().map(|q| q[2]).fold(f64::INFINITY, f64::min);
            let zmax = w.iter().map(|q| q[2]).fold(f64::NEG_INFINITY, f64::max);
            if zmax < -below || zmin > above {
                continue;
            }
            let i0 = (((zmin + below) / slice).floor().max(0.0) as usize).min(n - 1);
            // Upper end exclusive: a face up to a slice border ends in the slice below it. A flat
            // face lying exactly on a border adds nothing (its side faces carry the outline).
            let up = ((zmax + below) / slice).ceil() - 1.0;
            if up < i0 as f64 {
                continue;
            }
            let i1 = (up as usize).min(n - 1);
            let xs = w.iter().map(|q| q[0]);
            let ys = w.iter().map(|q| q[1]);
            let (x0, x1) = (xs.clone().fold(f64::INFINITY, f64::min), xs.fold(f64::NEG_INFINITY, f64::max));
            let (y0, y1) = (ys.clone().fold(f64::INFINITY, f64::min), ys.fold(f64::NEG_INFINITY, f64::max));
            for r in &mut rect[i0..=i1] {
                r[0] = r[0].min(x0);
                r[1] = r[1].max(x1);
                r[2] = r[2].min(y0);
                r[3] = r[3].max(y1);
            }
        }
        let mut boxes: Vec<[f64; 6]> = Vec::new();
        for (i, r) in rect.iter().enumerate() {
            if !r[0].is_finite() {
                continue;
            }
            let z0 = -below + i as f64 * slice;
            let b = [r[0] - extra, r[1] + extra, r[2] - extra, r[3] + extra, z0, z0 + slice];
            match boxes.last_mut() {
                Some(l) if (l[5] - z0).abs() < 1e-9 && (0..4).all(|k| (l[k] - b[k]).abs() < 1e-6) => l[5] = b[5],
                _ => boxes.push(b),
            }
        }
        let round = |v: f64| (v * 10.0).round() / 10.0;
        SpindleShape { boxes: boxes.into_iter().map(|b| b.map(round)).collect() }
    }

    /// Lowest point above the gauge plane (negative: parts hang below it).
    pub fn bottom(&self) -> f64 {
        self.boxes.iter().map(|b| b[4]).fold(f64::INFINITY, f64::min)
    }
}


/// The x-range of the capsule (segment `a`–`b` in XY grown by `r`) on the row `y`.
fn capsule_row(a: [f64; 2], b: [f64; 2], r: f64, y: f64) -> Option<(f64, f64)> {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for c in [a, b] {
        let dy = y - c[1];
        if dy.abs() <= r {
            let w = (r * r - dy * dy).max(0.0).sqrt();
            lo = lo.min(c[0] - w);
            hi = hi.max(c[0] + w);
        }
    }
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l = dx.hypot(dy);
    if l > 1e-12 {
        // 0 ≤ s ≤ 1 along, |perp| ≤ r across; both linear in x on this row.
        let range = |c0: f64, c1: f64, lo: f64, hi: f64| -> Option<(f64, f64)> {
            if c1.abs() < 1e-15 {
                return (c0 >= lo && c0 <= hi).then_some((f64::NEG_INFINITY, f64::INFINITY));
            }
            let (p, q) = ((lo - c0) / c1, (hi - c0) / c1);
            Some((p.min(q), p.max(q)))
        };
        let s = range(((-a[0]) * dx + (y - a[1]) * dy) / (l * l), dx / (l * l), 0.0, 1.0);
        let p = range(((-a[0]) * dy - (y - a[1]) * dx) / l, dy / l, -r, r);
        if let (Some(s), Some(p)) = (s, p) {
            let (l0, h0) = (s.0.max(p.0), s.1.min(p.1));
            if l0 <= h0 && l0.is_finite() && h0.is_finite() {
                lo = lo.min(l0);
                hi = hi.max(h0);
            }
        }
    }
    (lo <= hi).then_some((lo, hi))
}

impl ZMap {
    /// 25: a number that changes with the remaining material (for remembering results).
    pub fn fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for v in [self.x0, self.y0, self.edge[0], self.edge[1], self.g, self.top, self.bottom] {
            v.to_bits().hash(&mut h);
        }
        (self.nx, self.ny).hash(&mut h);
        for j in 0..self.ny {
            for i in 0..self.nx {
                self.at(i, j).to_bits().hash(&mut h);
            }
        }
        for v in [&self.start, &self.floor].into_iter().flatten() {
            v.iter().for_each(|z| z.to_bits().hash(&mut h));
        }
        h.finish()
    }

    /// Attach the current part to a freshly carried stock before the first cut.
    pub fn with_model(mut self, mesh: Option<std::sync::Arc<TriMesh>>) -> Self {
        self.mesh = mesh;
        // A carried map can already have populated tiles. Refresh their model
        // samples without losing the material removed by the preceding setup.
        for i in 0..self.tiles.len() {
            if let Some(mut old) = self.tiles[i].take() {
                self.make_tile(i);
                if let Some(new) = self.tiles[i].as_mut() {
                    std::mem::swap(&mut new.model, &mut old.model);
                    std::mem::swap(&mut new.walls, &mut old.walls);
                }
                self.tiles[i] = Some(old);
            }
        }
        self
    }
    /// The stock box with samples about `cell` mm apart (coarser when the box would need more
    /// than `max_cells` samples), never finer than 0,05 mm (the damage check needs that).
    pub fn new(stock: &Stock, cell: f64, max_cells: usize, model: Option<std::sync::Arc<TriMesh>>) -> ZMap {
        let (w, h) = (stock.max[0] - stock.min[0], stock.max[1] - stock.min[1]);
        let g = cell.max((w * h / max_cells.max(100) as f64).sqrt()).max(TOUCH);
        let nx = (w / g).ceil() as usize + 1;
        let ny = (h / g).ceil() as usize + 1;
        let (tx, ty) = (nx.div_ceil(TILE), ny.div_ceil(TILE));
        ZMap {
            x0: stock.min[0],
            y0: stock.min[1],
            edge: [stock.max[0], stock.max[1]],
            g,
            nx,
            ny,
            top: stock.max[2],
            bottom: stock.min[2],
            tx,
            ty,
            tiles: vec![None; tx * ty],
            mesh: model.filter(|m| !m.is_empty()),
            places: Vec::new(),
            buf: Vec::new(),
            revision: 0,
            fixture: Vec::new(),
            spindle: None,
            fixed: Vec::new(),
            start: None,
            floor: None,
            sides: None,
        }
    }

    /// 17 Teil 4: the stock box where every sample's column of material comes from `column`
    /// (`Some((bottom, top))` in work Z, `None`: no material there). Used for a round stock
    /// (outside the cylinder, inside the tube: nothing) and for the stock „Aus Körper“.
    pub fn with_columns(stock: &Stock, cell: f64, max_cells: usize, model: Option<std::sync::Arc<TriMesh>>, mut column: impl FnMut(f64, f64) -> Option<(f64, f64)>) -> ZMap {
        let mut m = ZMap::new(stock, cell, max_cells, model);
        let (top, bottom) = (m.top as f32, m.bottom as f32);
        let mut start = vec![top; m.nx * m.ny];
        let mut floor = vec![bottom; m.nx * m.ny];
        let mut changed = vec![false; m.tx * m.ty];
        let mut any = false;
        for j in 0..m.ny {
            for i in 0..m.nx {
                let (x, y) = (m.x0 + i as f64 * m.g, m.y0 + j as f64 * m.g);
                let idx = j * m.nx + i;
                let (t, f) = match column(x, y) {
                    Some((lo, hi)) if hi > lo + 1e-4 => ((hi as f32).clamp(bottom, top), (lo as f32).clamp(bottom, top)),
                    _ => (bottom, bottom),
                };
                start[idx] = t;
                floor[idx] = f;
                if t != top || f != bottom {
                    changed[(j / TILE) * m.tx + i / TILE] = true;
                    any = true;
                }
            }
        }
        if !any {
            return m;
        }
        m.start = Some(std::sync::Arc::new(start));
        m.floor = floor.iter().any(|f| *f > bottom).then(|| std::sync::Arc::new(floor));
        for (ti, c) in changed.into_iter().enumerate() {
            if c {
                m.make_tile(ti);
            }
        }
        m
    }

    /// 17 Teil 4: the stock as its shape (work coordinates): a box is the plain [`ZMap::new`],
    /// a cylinder or tube has no material outside its circle (and inside the tube's bore).
    /// Before, the simulation always started from the box round it.
    pub fn of_shape(stock: &Stock, shape: Option<&crate::StockShape>, cell: f64, max_cells: usize, model: Option<std::sync::Arc<TriMesh>>) -> ZMap {
        match shape {
            Some(&crate::StockShape::Cylinder { center, radius, z0, z1 }) => {
                ZMap::with_columns(stock, cell, max_cells, model, |x, y| ((x - center[0]).hypot(y - center[1]) <= radius + 1e-9).then_some((z0, z1)))
            }
            Some(&crate::StockShape::Tube { center, radius, inner_radius, z0, z1 }) => ZMap::with_columns(stock, cell, max_cells, model, |x, y| {
                let d = (x - center[0]).hypot(y - center[1]);
                (d <= radius + 1e-9 && d >= inner_radius - 1e-9).then_some((z0, z1))
            }),
            _ => ZMap::new(stock, cell, max_cells, model),
        }
    }

    /// 17 Teil 4: the stock „Aus Körper“: every column from the body's lowest to its highest
    /// point there (`solid` in work coordinates). Through holes are empty; a hollow inside the
    /// body is not seen (one column holds one piece of material).
    pub fn of_solid(stock: &Stock, solid: &TriMesh, cell: f64, max_cells: usize, model: Option<std::sync::Arc<TriMesh>>) -> ZMap {
        let flipped = TriMesh::new(solid.tris.iter().map(|t| [[t[0][0], t[0][1], -t[0][2]], [t[2][0], t[2][1], -t[2][2]], [t[1][0], t[1][1], -t[1][2]]]).collect());
        // A needle like the model's samples: steep walls are not read too wide.
        let point = Cutter::new(0.001, 0.0);
        let (mut b1, mut b2) = (Vec::new(), Vec::new());
        ZMap::with_columns(stock, cell, max_cells, model, |x, y| {
            let hi = solid.drop_with(point, x, y, &mut b1)?;
            let lo = -flipped.drop_with(point, x, y, &mut b2)?;
            Some((lo, hi))
        })
    }

    /// 27: several equal parts: `one` (the uncut stock of the first part, whose box is `first`)
    /// at each of the `places`; `stock` is the box round all of them, between them is air. The
    /// model stands at the same places.
    pub fn repeated(one: &ZMap, first: &Stock, places: &[[f64; 2]], stock: &Stock, cell: f64, max_cells: usize, model: Option<std::sync::Arc<TriMesh>>) -> ZMap {
        const EDGE: f64 = 1e-6;
        let column = |x: f64, y: f64| -> Option<(f64, f64)> {
            let inside = x >= first.min[0] - EDGE && x <= first.max[0] + EDGE && y >= first.min[1] - EDGE && y <= first.max[1] + EDGE;
            if !inside {
                return None;
            }
            let i = (((x - one.x0) / one.g).round().max(0.0) as usize).min(one.nx - 1);
            let j = (((y - one.y0) / one.g).round().max(0.0) as usize).min(one.ny - 1);
            Some((f64::from(one.base_floor(i, j)), f64::from(one.at(i, j)))).filter(|(lo, hi)| hi > lo)
        };
        let mut m = ZMap::with_columns(stock, cell, max_cells, None, |x, y| {
            // The last sample can lie just beside the box, as in [`ZMap::new`].
            let (x, y) = (x.min(stock.max[0]), y.min(stock.max[1]));
            places.iter().filter_map(|d| column(x - d[0], y - d[1])).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
        });
        m.places = places.to_vec();
        m.with_model(model.filter(|m| !m.is_empty()))
    }

    /// 14: the stock of a setup that goes on from `prev` (Fusion „Rohteil aus vorherigem
    /// Setup“): every sample of `stock` (this setup's work coordinates) looks up the column of
    /// `prev` it came from. `to_prev` turns a work point of this setup into one of `prev`'s
    /// (with a half turn the column is upside down). What `prev` cut from its top is now under
    /// this setup's samples (their floor); a column cut through is gone.
    pub fn carried(prev: &ZMap, to_prev: impl Fn(P3) -> P3, stock: &Stock, cell: f64, max_cells: usize, model: Option<std::sync::Arc<TriMesh>>) -> ZMap {
        let mut m = ZMap::new(stock, cell, max_cells, model);
        let (top, bottom) = (m.top as f32, m.bottom as f32);
        let mut start = vec![top; m.nx * m.ny];
        let mut floor = vec![bottom; m.nx * m.ny];
        let p0 = to_prev([0.0, 0.0, 0.0]);
        let p1 = to_prev([0.0, 0.0, 1.0]);
        let k = p1[2] - p0[2];
        let x1 = prev.x0 + (prev.nx - 1) as f64 * prev.g;
        let y1 = prev.y0 + (prev.ny - 1) as f64 * prev.g;
        let mut changed = vec![false; m.tx * m.ty];
        // 16: das Teil liegt jetzt auf der Seite – eine Säule hier geht quer durch die Säulen
        // davor. Längs der Säule nachsehen, wo noch Material ist: von oben das erste, von unten
        // das letzte. (Was dazwischen seitlich gefräst ist, kennt eine Säule nicht.)
        if k.abs() < 0.5 {
            let dz = m.g.max(0.05);
            let steps = (((top - bottom) as f64) / dz).ceil().max(1.0) as usize;
            let material = |q: P3| -> bool {
                if !(q[0] >= prev.x0 - 1e-6 && q[1] >= prev.y0 - 1e-6 && q[0] <= x1 + 1e-6 && q[1] <= y1 + 1e-6) {
                    return false;
                }
                let pi = (((q[0] - prev.x0) / prev.g).round().max(0.0) as usize).min(prev.nx - 1);
                let pj = (((q[1] - prev.y0) / prev.g).round().max(0.0) as usize).min(prev.ny - 1);
                let (lo, hi) = (prev.base_floor(pi, pj) as f64, prev.at(pi, pj) as f64);
                hi > lo + 1e-4 && q[2] >= lo - 1e-6 && q[2] <= hi + 1e-6
            };
            for j in 0..m.ny {
                for i in 0..m.nx {
                    let (x, y) = (m.x0 + i as f64 * m.g, m.y0 + j as f64 * m.g);
                    let idx = j * m.nx + i;
                    let mut hit: Option<(f64, f64)> = None;
                    for s in 0..=steps {
                        let z = (bottom as f64 + s as f64 * dz).min(top as f64);
                        if material(to_prev([x, y, z])) {
                            hit = Some(hit.map_or((z, z), |(a, b)| (a.min(z), b.max(z))));
                        }
                    }
                    let (t, f) = match hit {
                        Some((a, b)) => (((b + dz / 2.0) as f32).min(top), ((a - dz / 2.0) as f32).max(bottom)),
                        None => (bottom, bottom),
                    };
                    start[idx] = t;
                    floor[idx] = f;
                    if t != top {
                        changed[(j / TILE) * m.tx + i / TILE] = true;
                    }
                }
            }
            m.start = Some(std::sync::Arc::new(start));
            m.floor = floor.iter().any(|f| *f > bottom).then(|| std::sync::Arc::new(floor));
            for (ti, c) in changed.into_iter().enumerate() {
                if c {
                    m.make_tile(ti);
                }
            }
            return m;
        }
        for j in 0..m.ny {
            for i in 0..m.nx {
                let (x, y) = (m.x0 + i as f64 * m.g, m.y0 + j as f64 * m.g);
                let q = to_prev([x, y, 0.0]);
                let idx = j * m.nx + i;
                // Column of `prev` there: [lo, hi] in its Z; nothing outside its stock.
                let inside = q[0] >= prev.x0 - 1e-6 && q[1] >= prev.y0 - 1e-6 && q[0] <= x1 + 1e-6 && q[1] <= y1 + 1e-6;
                let (lo, hi) = if inside {
                    let pi = (((q[0] - prev.x0) / prev.g).round().max(0.0) as usize).min(prev.nx - 1);
                    let pj = (((q[1] - prev.y0) / prev.g).round().max(0.0) as usize).min(prev.ny - 1);
                    (prev.base_floor(pi, pj), prev.at(pi, pj))
                } else {
                    (0.0, 0.0)
                };
                // This setup's Z of prev's Z: z = (zp − p0) / k.
                let (a, b) = (((lo as f64) - p0[2]) / k, ((hi as f64) - p0[2]) / k);
                let (nlo, nhi) = (a.min(b) as f32, a.max(b) as f32);
                let (t, f) = if !inside || hi <= lo + 1e-4 || nhi <= bottom + 1e-4 {
                    (bottom, bottom)
                } else {
                    (nhi.min(top), nlo.max(bottom))
                };
                start[idx] = t;
                floor[idx] = f;
                if t != top {
                    changed[(j / TILE) * m.tx + i / TILE] = true;
                }
            }
        }
        m.start = Some(std::sync::Arc::new(start));
        m.floor = floor.iter().any(|f| *f > bottom).then(|| std::sync::Arc::new(floor));
        for (ti, c) in changed.into_iter().enumerate() {
            if c {
                m.make_tile(ti);
            }
        }
        m
    }

    /// 14: Z of sample `(i, j)` before any cut of this setup.
    fn base(&self, i: usize, j: usize) -> f32 {
        self.start.as_ref().map_or(self.top as f32, |s| s[j * self.nx + i])
    }

    /// 14: lowest Z of the material of sample `(i, j)` (the stock's bottom, or what the setup
    /// before left from the other side).
    pub fn base_floor(&self, i: usize, j: usize) -> f32 {
        self.floor.as_ref().map_or(self.bottom as f32, |f| f[j * self.nx + i])
    }

    /// 26: so viel höher als die Unterkante des Rohteils beginnt das Material (Setup davor hat die
    /// ganze Seite abgefräst, die jetzt unten liegt): um so viel sinkt das Teil im Schraubstock
    /// tiefer, vom Werkstück aus gesehen stehen Backen und Blöcke höher. 0: eigenes Rohteil.
    pub fn sunk(&self) -> f64 {
        let Some(floor) = &self.floor else { return 0.0 };
        let mut low = f32::INFINITY;
        for (k, f) in floor.iter().enumerate() {
            if *f < low && self.base(k % self.nx, k / self.nx) > f + 1e-3 {
                low = *f;
            }
        }
        let d = f64::from(low) - self.bottom;
        if d.is_finite() && d > 0.005 { d } else { 0.0 }
    }

    /// 14: carried over from a setup before.
    pub fn is_carried(&self) -> bool {
        self.start.is_some()
    }

    /// The stock as it was, before any cut (the model under the tiles is kept).
    pub fn reset(&mut self) {
        let (nx, tx, top) = (self.nx, self.tx, self.top as f32);
        let start = self.start.clone();
        for (ti, t) in self.tiles.iter_mut().enumerate() {
            let Some(t) = t else { continue };
            let (bi, bj) = ((ti % tx) * TILE, (ti / tx) * TILE);
            for (k, z) in t.z.iter_mut().enumerate() {
                let (i, j) = (bi + k % TILE, bj + k / TILE);
                *z = match &start {
                    Some(s) if i < nx && j * nx + i < s.len() => s[j * nx + i],
                    _ => top,
                };
            }
            t.by.iter_mut().for_each(|b| *b = u16::MAX);
            t.damaged.iter_mut().for_each(|d| *d = false);
            t.rev += 1;
        }
        self.reset_sides();
        self.revision += 1;
    }

    /// Z of sample `(i, j)`.
    pub fn at(&self, i: usize, j: usize) -> f32 {
        match &self.tiles[(j / TILE) * self.tx + i / TILE] {
            Some(t) => t.z[(j % TILE) * TILE + i % TILE],
            None => self.base(i, j),
        }
    }

    /// Z at the sample nearest to `(x, y)`.
    pub fn z_near(&self, x: f64, y: f64) -> f32 {
        let i = (((x - self.x0) / self.g).round().max(0.0) as usize).min(self.nx - 1);
        let j = (((y - self.y0) / self.g).round().max(0.0) as usize).min(self.ny - 1);
        self.at(i, j)
    }

    /// Colour key of sample `(i, j)`: `u16::MAX` uncut, `u16::MAX - 1` damaged, else the section.
    pub fn key(&self, i: usize, j: usize) -> u16 {
        match &self.tiles[(j / TILE) * self.tx + i / TILE] {
            Some(t) => {
                let k = (j % TILE) * TILE + i % TILE;
                if t.damaged[k] { u16::MAX - 1 } else { t.by[k] }
            }
            None => u16::MAX,
        }
    }

    /// 17 Teil 3: colour key for Fusion's „Vergleich“ (stock against the model) – one of the
    /// `CMP_*` keys: in tolerance (`tol`), rest material in three steps, into the part, nothing
    /// left (cut through beside the part), never cut.
    pub fn compare_key(&self, i: usize, j: usize, tol: f32) -> u16 {
        let Some(t) = &self.tiles[(j / TILE) * self.tx + i / TILE] else { return CMP_UNCUT };
        let k = (j % TILE) * TILE + i % TILE;
        if t.damaged[k] {
            return self.hurt_key(i, j);
        }
        let (z, m) = (t.z[k], t.model[k]);
        // 28: Genau auf einer Wand des Teils ist jede Höhe bis zu ihrer Oberkante im Maß.
        let wall = t.walls.binary_search_by_key(&(k as u16), |w| w.0).ok().map(|w| t.walls[w].1);
        if !m.is_finite() {
            return if z <= self.bottom as f32 + 1e-3 {
                CMP_GONE
            } else if wall.is_some_and(|w| z - w <= tol) {
                CMP_OK
            } else {
                CMP_REST_FAR
            };
        }
        // 30: an Schrägen senkrecht zur Fläche gemessen, nicht in Z.
        self.deviation(i, j).map_or(CMP_OK, |e| cmp_class(e, tol))
    }

    /// 17 Teil 3: the model's height in cell `(i, j)`, if its tile was made and the part is there.
    pub fn model_at(&self, i: usize, j: usize) -> Option<f32> {
        let t = self.tiles[(j / TILE) * self.tx + i / TILE].as_ref()?;
        let m = t.model[(j % TILE) * TILE + i % TILE];
        m.is_finite().then_some(m)
    }

    /// Revision of tile `(ti, tj)` (0: never cut).
    /// 22 (JAK 24.12.: Simulation schneller): der Abtrag bis hierher, zum Zurückholen.
    pub fn snapshot(&self) -> ZMapSnap {
        ZMapSnap { tiles: self.tiles.clone(), sides: self.sides.clone() }
    }

    /// 22: einen Zwischenstand aus [`ZMap::snapshot`] zurückholen. Alle Kacheln bekommen eine
    /// neue Nummer (die Ansicht baut sie neu), wie nach [`ZMap::reset`].
    pub fn restore(&mut self, s: &ZMapSnap) {
        let top = self.tiles.iter().chain(&s.tiles).flatten().map(|t| t.rev).max().unwrap_or(0);
        self.tiles = s.tiles.clone();
        for t in self.tiles.iter_mut().flatten() {
            t.rev = top + 1;
        }
        self.sides = s.sides.clone();
        self.revision += 1;
    }

    pub fn tile_rev(&self, ti: usize, tj: usize) -> u64 {
        self.tiles[tj * self.tx + ti].as_ref().map_or(0, |t| t.rev)
    }

    /// Tiles made so far (where a tool cut).
    pub fn tiles_made(&self) -> usize {
        self.tiles.iter().filter(|t| t.is_some()).count()
    }

    fn model_z(mesh: &TriMesh, places: &[[f64; 2]], x: f64, y: f64, buf: &mut Vec<u32>) -> f64 {
        let mut at = |x: f64, y: f64| mesh.drop_with(Cutter::new(0.001, 0.0), x, y, buf).unwrap_or(f64::NEG_INFINITY);
        if places.is_empty() {
            return at(x, y);
        }
        places
            .iter()
            .map(|d| [x - d[0], y - d[1]])
            .filter(|q| (0..2).all(|k| q[k] >= mesh.min[k] - 0.01 && q[k] <= mesh.max[k] + 0.01))
            .map(|q| at(q[0], q[1]))
            .fold(f64::NEG_INFINITY, f64::max)
    }

    /// Makes tile `ti` (index into `tiles`) and reads the model under it.
    fn make_tile(&mut self, ti: usize) {
        let n = TILE * TILE;
        let mut model = vec![f32::NEG_INFINITY; n];
        let mut walls = Vec::new();
        if let Some(mesh) = self.mesh.clone() {
            let (bi, bj) = ((ti % self.tx) * TILE, (ti / self.tx) * TILE);
            // The model's surface from above (a needle, so steep walls are not read too high),
            // one sample farther all round to see walls next to the tile.
            let w = TILE + 2;
            let mut m0 = vec![f64::NEG_INFINITY; w * w];
            for b in 0..w {
                for a in 0..w {
                    let x = self.x0 + (bi as f64 + a as f64 - 1.0) * self.g;
                    let y = self.y0 + (bj as f64 + b as f64 - 1.0) * self.g;
                    m0[b * w + a] = Self::model_z(&mesh, &self.places, x, y, &mut self.buf);
                }
            }
            // A sample on or right next to a vertical wall belongs to both sides: take the lowest
            // model Z within `TOUCH` sideways, so a cut along the wall is not counted as damage
            // (a round hole's wall is made of flat facets, a 2D pocket mills the true circle).
            // Only where the neighbours differ: elsewhere the lowest is the sample itself.
            let dirs: Vec<(f64, f64)> = (0..8)
                .map(|k| {
                    let a = std::f64::consts::FRAC_PI_4 * k as f64;
                    (TOUCH * a.cos(), TOUCH * a.sin())
                })
                .collect();
            for b in 0..TILE {
                for a in 0..TILE {
                    let c = m0[(b + 1) * w + a + 1];
                    let (mut lo, mut hi) = (c, c);
                    for (da, db) in [(0, 0), (1, 0), (2, 0), (0, 1), (2, 1), (0, 2), (1, 2), (2, 2)] {
                        let v = m0[(b + db) * w + a + da];
                        lo = lo.min(v);
                        hi = hi.max(v);
                    }
                    let (mut z, mut wall) = (c, c);
                    if hi - lo > 0.01 || (hi.is_finite() != lo.is_finite()) {
                        let x = self.x0 + (bi + a) as f64 * self.g;
                        let y = self.y0 + (bj + b) as f64 * self.g;
                        for &(dx, dy) in &dirs {
                            let v = Self::model_z(&mesh, &self.places, x + dx, y + dy, &mut self.buf);
                            z = z.min(v);
                            wall = wall.max(v);
                        }
                    }
                    if wall > z + 0.01 {
                        walls.push(((b * TILE + a) as u16, wall as f32));
                    }
                    if z.is_finite() {
                        model[b * TILE + a] = z as f32;
                    }
                }
            }
        }
        let mut z = vec![self.top as f32; n];
        if self.start.is_some() {
            let (bi, bj) = ((ti % self.tx) * TILE, (ti / self.tx) * TILE);
            for (k, v) in z.iter_mut().enumerate() {
                let (i, j) = (bi + k % TILE, bj + k / TILE);
                if i < self.nx && j < self.ny {
                    *v = self.base(i, j);
                }
            }
        }
        self.tiles[ti] = Some(Box::new(Tile { z, by: vec![u16::MAX; n], model, walls, damaged: vec![false; n], rev: 1 }));
    }

    /// The tool tip at `p`: lowers the samples under it. Returns the most material taken off a
    /// sample (mm) and whether the model was cut.
    pub fn stamp(&mut self, c: &SimCutter, p: P3, section: u16) -> (f64, bool) {
        let s = self.sweep(c, p, p, section);
        (s.most, s.hurt_at.is_some())
    }

    /// The tool moving straight from `a` to `b`: every sample is lowered to the lowest the tool
    /// reaches over it anywhere along the move (the true swept shape, not a row of stamps – so
    /// the walls come out smooth).
    pub fn sweep(&mut self, c: &SimCutter, a: P3, b: P3, section: u16) -> Swept {
        if self.sides.is_some() {
            self.cut_sides(c, a, b);
        }
        let mut out = Swept::default();
        if a[2] >= self.top && b[2] >= self.top {
            return out;
        }
        // A hair inside the radius, the same for every move: a sample right on the tool's edge
        // must not count as cut by one move and as untouched by the next.
        let r = c.radius - 1e-6;
        let (dx, dy, dz) = (b[0] - a[0], b[1] - a[1], b[2] - a[2]);
        let l2 = dx * dx + dy * dy;
        let (g, x0, y0) = (self.g, self.x0, self.y0);
        let jlo = (((a[1].min(b[1]) - r - y0) / g).ceil().max(0.0)) as usize;
        let jhi = ((a[1].max(b[1]) + r - y0) / g).floor();
        if jhi < 0.0 {
            return out;
        }
        let jhi = (jhi as usize).min(self.ny - 1);
        let flat = c.is_flat();
        let r2 = r * r;
        let top = self.top as f32;
        let bottom = self.bottom;
        let mut changed = false;
        for j in jlo..=jhi {
            let y = y0 + j as f64 * g;
            let Some((xl, xr)) = capsule_row([a[0], a[1]], [b[0], b[1]], r, y) else { continue };
            let ilo = (((xl - x0) / g).ceil().max(0.0)) as usize;
            let ihi = (xr - x0) / g;
            if ihi < 0.0 {
                continue;
            }
            let ihi = (ihi.floor() as usize).min(self.nx - 1);
            for i in ilo..=ihi {
                let x = x0 + i as f64 * g;
                let (px, py) = (x - a[0], y - a[1]);
                let q0 = px * px + py * py;
                // The part of the move where the sample is under the tool (t0 … t1), and the
                // lowest Z the tool's surface reaches over it there.
                let (t0, t1) = if l2 < 1e-18 {
                    if q0 > r2 {
                        continue;
                    }
                    (0.0, 1.0)
                } else {
                    let s = px * dx + py * dy;
                    let disc = s * s - l2 * (q0 - r2);
                    if disc < 0.0 {
                        continue;
                    }
                    let sq = disc.sqrt();
                    let (t0, t1) = (((s - sq) / l2).max(0.0), ((s + sq) / l2).min(1.0));
                    if t0 > t1 {
                        continue;
                    }
                    (t0, t1)
                };
                let low_t = if dz < 0.0 { t1 } else { t0 };
                let zlow = a[2] + low_t * dz;
                // Quick out: the tool's tip does not get below what is there.
                let ti = (j / TILE) * self.tx + i / TILE;
                let k = (j % TILE) * TILE + i % TILE;
                let cur = self.tiles[ti].as_ref().map_or_else(|| if self.start.is_some() { self.base(i, j) } else { top }, |t| t.z[k]);
                if zlow >= cur as f64 {
                    continue;
                }
                let d_at = |t: f64| {
                    let (ex, ey) = (px - t * dx, py - t * dy);
                    (ex * ex + ey * ey).sqrt()
                };
                let (z, t) = if flat {
                    (zlow, low_t)
                } else if dz.abs() < 1e-9 {
                    let t = if l2 < 1e-18 { 0.0 } else { ((px * dx + py * dy) / l2).clamp(t0, t1) };
                    (a[2] + c.h(d_at(t)), t)
                } else if l2 < 1e-18 {
                    (zlow + c.h(q0.sqrt()), low_t)
                } else {
                    // f(t) = z(t) + h(d(t)) is convex for all our tool shapes: golden section.
                    let f = |t: f64| a[2] + t * dz + c.h(d_at(t));
                    let (mut lo, mut hi) = (t0, t1);
                    const K: f64 = 0.381_966_011_250_105_1;
                    let mut m1 = lo + K * (hi - lo);
                    let mut m2 = hi - K * (hi - lo);
                    let (mut f1, mut f2) = (f(m1), f(m2));
                    for _ in 0..22 {
                        if f1 < f2 {
                            hi = m2;
                            m2 = m1;
                            f2 = f1;
                            m1 = lo + K * (hi - lo);
                            f1 = f(m1);
                        } else {
                            lo = m1;
                            m1 = m2;
                            f1 = f2;
                            m2 = hi - K * (hi - lo);
                            f2 = f(m2);
                        }
                        if hi - lo < 1e-6 {
                            break;
                        }
                    }
                    let (fe0, fe1) = (f(t0), f(t1));
                    let (mut best, mut bt) = if f1 < f2 { (f1, m1) } else { (f2, m2) };
                    if fe0 < best {
                        (best, bt) = (fe0, t0);
                    }
                    if fe1 < best {
                        (best, bt) = (fe1, t1);
                    }
                    (best, bt)
                };
                let mut zt = z.max(bottom) as f32;
                if zt >= cur {
                    continue;
                }
                // 14: down to what the setup before left from below: the column is gone.
                if self.floor.is_some() && zt <= self.base_floor(i, j) + 1e-4 {
                    zt = bottom as f32;
                }
                if self.tiles[ti].is_none() {
                    self.make_tile(ti);
                }
                let Some(tile) = self.tiles[ti].as_mut() else { continue };
                let taken = (tile.z[k] - zt) as f64;
                out.volume += taken * g * g;
                // 23 (JAK 25.12.): die letzte Reihe der Messpunkte liegt oft knapp neben dem
                // Rohteil – dort ist nichts, womit der Eilgang zusammenstoßen könnte.
                if taken > out.most && x <= self.edge[0] + 1e-6 && y <= self.edge[1] + 1e-6 {
                    out.most = taken;
                    out.most_at = t;
                }
                tile.z[k] = zt;
                // 21 (Analyse D1): wo zwei Bearbeitungen aneinanderstoßen, nimmt die zweite oft
                // nur Hundertstel – die Farbe wechselte dann Punkt für Punkt (Rauschen). Die
                // Farbe gehört der, die wirklich abgetragen hat (ab 0,01 mm).
                if taken >= 0.01 || tile.by[k] == u16::MAX {
                    tile.by[k] = section;
                }
                tile.rev += 1;
                changed = true;
                // 25: Material höher als die Schneide wird vom Schaft gedrückt statt geschnitten.
                if taken > 0.05 && cur as f64 > a[2] + t * dz + c.flute + 0.05 && out.deep_at.is_none_or(|h| t < h) {
                    out.deep_at = Some(t);
                }
                // 17 Teil 4: Fase, Entgraten, Gravieren dürfen so tief ins Modell wie gewollt.
                if zt < tile.model[k] - 0.05 - c.allow_cut as f32 {
                    tile.damaged[k] = true;
                    if out.hurt_at.is_none_or(|h| t < h) {
                        out.hurt_at = Some(t);
                    }
                }
            }
        }
        if changed {
            self.revision += 1;
        }
        out
    }

    /// Runs the timeline's steps `from + 1 ..= to` (the tool moving between them), noting
    /// problems. Steps in a straight line are swept as one move.
    pub fn run(&mut self, tl: &Timeline, cutters: &[SimCutter], from: usize, to: usize, problems: &mut Vec<Problem>) {
        let to = to.min(tl.steps.len().saturating_sub(1));
        let mut i = from + 1;
        while i <= to {
            let a = tl.steps[i - 1];
            let b0 = tl.steps[i];
            // Grow the move over the following steps while they go on in the same direction.
            let mut e = i;
            let u = [b0.p[0] - a.p[0], b0.p[1] - a.p[1], b0.p[2] - a.p[2]];
            let lu = (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt();
            if lu > 1e-9 {
                while e < to {
                    let n = tl.steps[e + 1];
                    if n.section != b0.section || n.rapid != b0.rapid {
                        break;
                    }
                    let v = [n.p[0] - tl.steps[e].p[0], n.p[1] - tl.steps[e].p[1], n.p[2] - tl.steps[e].p[2]];
                    let lv = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                    if lv < 1e-9 {
                        e += 1;
                        continue;
                    }
                    let cr = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
                    let sin = (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt() / (lu * lv);
                    let cos = (u[0] * v[0] + u[1] * v[1] + u[2] * v[2]) / (lu * lv);
                    if cos < 0.0 || sin > 1e-7 {
                        break;
                    }
                    e += 1;
                }
            }
            let b = tl.steps[e];
            if let Some(c) = cutters.get(b.section as usize) {
                // 14: ein Eilgang, der eine Wand nur streift (Einfahren direkt neben einer
                // geräumten Bahn, Rundung des G-Codes auf 0,001 mm, Bögen als Sehnen), ist keine
                // Kollision: gezählt wird, was 0,03 mm innerhalb des Fräsers liegt.
                let s = if b.rapid {
                    let mut inner = *c;
                    inner.radius = (c.radius - 0.03).max(0.5 * c.radius);
                    let si = self.sweep(&inner, a.p, b.p, b.section);
                    let so = self.sweep(c, a.p, b.p, b.section);
                    Swept { hurt_at: si.hurt_at.or(so.hurt_at), deep_at: si.deep_at.or(so.deep_at), ..si }
                } else {
                    self.sweep(c, a.p, b.p, b.section)
                };
                let at = |k: f64| [a.p[0] + (b.p[0] - a.p[0]) * k, a.p[1] + (b.p[1] - a.p[1]) * k, a.p[2] + (b.p[2] - a.p[2]) * k];
                let when = |k: f64| a.t + (b.t - a.t) * k;
                if b.rapid && s.most > 0.05 {
                    let t = when(s.most_at);
                    if problems.last().is_none_or(|q| q.what != RAPID_HIT || t - q.t > 1.0) {
                        problems.push(Problem { t, p: at(s.most_at), section: b.section, what: RAPID_HIT });
                    }
                }
                if let Some(h) = s.hurt_at {
                    let t = when(h);
                    if problems.last().is_none_or(|q| q.what != "Teil verletzt" || t - q.t > 1.0) {
                        problems.push(Problem { t, p: at(h), section: b.section, what: "Teil verletzt" });
                    }
                }
                if let Some(h) = s.deep_at {
                    let t = when(h);
                    if problems.iter().rev().take(4).all(|q| q.what != TOO_DEEP || t - q.t > 1.0) {
                        problems.push(Problem { t, p: at(h), section: b.section, what: TOO_DEEP });
                    }
                }
                // 8: holder and shank, along the move every 2 mm (after the cut: what is left).
                if c.holder.is_some() || c.shank.is_some() || self.spindle.is_some() || !self.fixed.is_empty() {
                    let l = ((b.p[0] - a.p[0]).powi(2) + (b.p[1] - a.p[1]).powi(2) + (b.p[2] - a.p[2]).powi(2)).sqrt();
                    let n = ((l / 2.0).ceil() as usize).max(1);
                    for k in 1..=n {
                        let f = k as f64 / n as f64;
                        if let Some(what) = self.holder_problem(c, at(f)).or_else(|| self.spindle_problem(c, at(f))).or_else(|| self.fixed_problem(at(f))) {
                            let t = when(f);
                            if problems.iter().rev().take(4).all(|q| q.what != what || t - q.t > 1.0) {
                                problems.push(Problem { t, p: at(f), section: b.section, what });
                            }
                            break;
                        }
                    }
                }
                // 9: tool, shank and holder against the Spannmittel, every 2 mm.
                if !self.fixture.is_empty() {
                    let l = ((b.p[0] - a.p[0]).powi(2) + (b.p[1] - a.p[1]).powi(2) + (b.p[2] - a.p[2]).powi(2)).sqrt();
                    let n = ((l / 2.0).ceil() as usize).max(1);
                    for k in 0..=n {
                        let f = k as f64 / n as f64;
                        if let Some(what) = self.fixture_problem(c, at(f)) {
                            let t = when(f);
                            if problems.iter().rev().take(4).all(|q| q.what != what || t - q.t > 1.0) {
                                problems.push(Problem { t, p: at(f), section: b.section, what });
                            }
                            break;
                        }
                    }
                }
            }
            i = e + 1;
        }
    }

    /// Stufe B: does the spindle (housing, nose ring, Z slide) touch the stock or the
    /// Spannmittel with the tool tip at `p`? Stock is looked at every 2 mm under each box.
    pub fn spindle_problem(&self, c: &SimCutter, p: P3) -> Option<&'static str> {
        let sp = self.spindle.as_ref()?;
        let x1g = self.x0 + (self.nx.max(1) - 1) as f64 * self.g;
        let y1g = self.y0 + (self.ny.max(1) - 1) as f64 * self.g;
        for b in &sp.boxes {
            let (bx0, bx1, by0, by1) = (p[0] + b[0], p[0] + b[1], p[1] + b[2], p[1] + b[3]);
            let (bz0, bz1) = (p[2] + c.gauge + b[4], p[2] + c.gauge + b[5]);
            if self.fixture.iter().any(|f| f.min[0] < bx1 && f.max[0] > bx0 && f.min[1] < by1 && f.max[1] > by0 && f.min[2] < bz1 && f.max[2] > bz0) {
                return Some("Spindel berührt Spannmittel");
            }
            if bz0 >= self.top - 0.05 || self.nx == 0 {
                continue;
            }
            let (ax0, ax1, ay0, ay1) = (bx0.max(self.x0), bx1.min(x1g), by0.max(self.y0), by1.min(y1g));
            if ax0 > ax1 || ay0 > ay1 {
                continue;
            }
            let step = 2.0f64.max(self.g);
            let nxs = ((ax1 - ax0) / step).ceil() as usize;
            let nys = ((ay1 - ay0) / step).ceil() as usize;
            for i in 0..=nxs {
                let x = (ax0 + i as f64 * step).min(ax1);
                for j in 0..=nys {
                    let y = (ay0 + j as f64 * step).min(ay1);
                    if self.z_near(x, y) as f64 > bz0 + 0.05 {
                        return Some("Spindel berührt Rohteil");
                    }
                }
            }
        }
        None
    }

    /// 11.6: does the stock or the Spannmittel (moving with the table) reach the fixed parts
    /// beside the spindle with the tool tip at `p`? Stock looked at every 2 mm.
    pub fn fixed_problem(&self, p: P3) -> Option<&'static str> {
        let x1g = self.x0 + (self.nx.max(1) - 1) as f64 * self.g;
        let y1g = self.y0 + (self.ny.max(1) - 1) as f64 * self.g;
        for b in &self.fixed {
            let (bx0, bx1, by0, by1, bz0, bz1) = (p[0] + b[0], p[0] + b[1], p[1] + b[2], p[1] + b[3], b[4], b[5]);
            if self.fixture.iter().any(|f| f.min[0] < bx1 && f.max[0] > bx0 && f.min[1] < by1 && f.max[1] > by0 && f.min[2] < bz1 && f.max[2] > bz0) {
                return Some("Spannmittel stößt an feste Z-Platte");
            }
            if bz0 >= self.top - 0.05 || self.nx == 0 {
                continue;
            }
            let (ax0, ax1, ay0, ay1) = (bx0.max(self.x0), bx1.min(x1g), by0.max(self.y0), by1.min(y1g));
            if ax0 > ax1 || ay0 > ay1 {
                continue;
            }
            let step = 2.0f64.max(self.g);
            let nxs = ((ax1 - ax0) / step).ceil() as usize;
            let nys = ((ay1 - ay0) / step).ceil() as usize;
            for i in 0..=nxs {
                let x = (ax0 + i as f64 * step).min(ax1);
                for j in 0..=nys {
                    let y = (ay0 + j as f64 * step).min(ay1);
                    if self.z_near(x, y) as f64 > bz0 + 0.05 {
                        return Some("Rohteil stößt an feste Z-Platte");
                    }
                }
            }
        }
        None
    }

    /// 9: does the tool at `p` (cutter up to the holder, shank, holder 60 mm long) touch the
    /// Spannmittel?
    pub fn fixture_problem(&self, c: &SimCutter, p: P3) -> Option<&'static str> {
        let up = c.holder.map(|h| h.bottom()).or(c.shank.map(|s| s.1)).unwrap_or(40.0);
        let tool_up = c.shank.map_or(up, |s| s.1.min(up));
        let hit = |r: f64, z0: f64, z1: f64| self.fixture.iter().any(|b| b.hits_cylinder(p[0], p[1], r, p[2] + z0, p[2] + z1));
        if hit(c.radius, 0.0, tool_up) {
            return Some("Werkzeug berührt Spannmittel");
        }
        if let Some((r, a)) = c.shank
            && hit(r, a, up)
        {
            return Some("Schaft berührt Spannmittel");
        }
        if let Some(h) = c.holder
            && h.iter().any(|(r, a, b)| hit(r, a, b))
        {
            return Some("Halter berührt Spannmittel");
        }
        None
    }

    /// 8: does a cylinder (radius `rad` round the tool axis at `p`, from `above` over the tip
    /// upwards) touch the stock? Looked at on 3 rings of 16 points and the axis.
    pub fn cylinder_hits(&self, p: P3, rad: f64, above: f64) -> bool {
        let bottom = p[2] + above;
        if bottom >= self.top - 0.05 {
            return false;
        }
        let x1 = self.x0 + (self.nx - 1) as f64 * self.g;
        let y1 = self.y0 + (self.ny - 1) as f64 * self.g;
        let hit = |x: f64, y: f64| x >= self.x0 && y >= self.y0 && x <= x1 && y <= y1 && self.z_near(x, y) as f64 > bottom + 0.05;
        if hit(p[0], p[1]) {
            return true;
        }
        for k in 1..=3 {
            let rr = rad * k as f64 / 3.0;
            for a in 0..16 {
                let t = std::f64::consts::TAU * a as f64 / 16.0;
                if hit(p[0] + rr * t.cos(), p[1] + rr * t.sin()) {
                    return true;
                }
            }
        }
        false
    }

    /// 8: holder and shank of `c` at `p`: what they touch, if anything.
    pub fn holder_problem(&self, c: &SimCutter, p: P3) -> Option<&'static str> {
        if let Some(h) = c.holder
            && h.iter().any(|(r, a, _)| self.cylinder_hits(p, r, a))
        {
            return Some("Halter berührt Rohteil");
        }
        if let Some((r, a)) = c.shank
            && self.cylinder_hits(p, r, a)
        {
            return Some("Schaft berührt Rohteil");
        }
        None
    }

    /// Volume taken off so far, cm³.
    pub fn removed_cm3(&self) -> f64 {
        let cell = self.g * self.g;
        let top = self.top;
        if self.start.is_some() {
            // 14: from what this setup started with.
            let mut sum = 0.0;
            for (ti, t) in self.tiles.iter().enumerate() {
                let Some(t) = t else { continue };
                let (bi, bj) = ((ti % self.tx) * TILE, (ti / self.tx) * TILE);
                for (k, z) in t.z.iter().enumerate() {
                    let (i, j) = (bi + k % TILE, bj + k / TILE);
                    if i < self.nx && j < self.ny {
                        sum += (self.base(i, j) as f64 - *z as f64).max(0.0);
                    }
                }
            }
            return sum * cell / 1000.0;
        }
        self.tiles.iter().flatten().map(|t| t.z.iter().map(|z| (top - *z as f64).max(0.0)).sum::<f64>()).sum::<f64>() * cell / 1000.0
    }

    /// The smooth normal at sample `(i, j)` (Sobel over the neighbours).
    pub fn normal(&self, i: usize, j: usize) -> [f32; 3] {
        let (mx, my) = (self.nx - 1, self.ny - 1);
        let z = |a: isize, b: isize| {
            let ii = (i as isize + a).clamp(0, mx as isize) as usize;
            let jj = (j as isize + b).clamp(0, my as isize) as usize;
            self.at(ii, jj)
        };
        let gx = (z(1, -1) + 2.0 * z(1, 0) + z(1, 1)) - (z(-1, -1) + 2.0 * z(-1, 0) + z(-1, 1));
        let gy = (z(-1, 1) + 2.0 * z(0, 1) + z(1, 1)) - (z(-1, -1) + 2.0 * z(0, -1) + z(1, -1));
        let s = 8.0 * self.g as f32;
        let n = [-gx / s, -gy / s, 1.0];
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        [n[0] / l, n[1] / l, n[2] / l]
    }

    /// The triangles of tile `(ti, tj)`'s top surface, every `stride`-th sample: 3 points, their
    /// normals and a colour key (see [`ZMap::key`]). A tile that is flat all over (untouched, or
    /// one floor) gives two triangles.
    pub fn tile_surface(&self, ti: usize, tj: usize, stride: usize, out: &mut impl FnMut([[f32; 3]; 3], [[f32; 3]; 3], u16)) {
        self.tile_surface_keyed(ti, tj, stride, &|i, j| self.key(i, j), false, out);
    }

    /// [`ZMap::tile_surface`] with the colour keys from `key` (17 Teil 3: „Vergleich“).
    ///
    /// `walls_by_top`: a steep quad (a wall) takes its top's key instead of its floor's – for
    /// „Vergleich“: the wall is the side of the higher column (the part's side face, or rest
    /// standing there), the floor beside it says nothing about it.
    pub fn tile_surface_keyed(&self, ti: usize, tj: usize, stride: usize, key: &dyn Fn(usize, usize) -> u16, walls_by_top: bool, out: &mut impl FnMut([[f32; 3]; 3], [[f32; 3]; 3], u16)) {
        let s = stride.clamp(1, TILE);
        let (i0, j0) = (ti * TILE, tj * TILE);
        if i0 >= self.nx - 1 || j0 >= self.ny - 1 {
            return;
        }
        let i1 = (i0 + TILE).min(self.nx - 1);
        let j1 = (j0 + TILE).min(self.ny - 1);
        let px = |i: usize| (self.x0 + i as f64 * self.g) as f32;
        let py = |j: usize| (self.y0 + j as f64 * self.g) as f32;
        // Flat all over?
        let z00 = self.at(i0, j0);
        let k00 = key(i0, j0);
        let mut flat = true;
        'f: for j in j0..=j1 {
            for i in i0..=i1 {
                if self.at(i, j) != z00 || (i < i1 && j < j1 && key(i, j) != k00) {
                    flat = false;
                    break 'f;
                }
            }
        }
        let up = [0.0f32, 0.0, 1.0];
        if flat {
            let (a, b, c, d) = ([px(i0), py(j0), z00], [px(i1), py(j0), z00], [px(i1), py(j1), z00], [px(i0), py(j1), z00]);
            out([a, b, c], [up; 3], k00);
            out([a, c, d], [up; 3], k00);
            return;
        }
        let mut is: Vec<usize> = (i0..i1).step_by(s).collect();
        is.push(i1);
        let mut js: Vec<usize> = (j0..j1).step_by(s).collect();
        js.push(j1);
        for wj in js.windows(2) {
            for wi in is.windows(2) {
                let (ia, ib, ja, jb) = (wi[0], wi[1], wj[0], wj[1]);
                let (za, zb, zc, zd) = (self.at(ia, ja), self.at(ib, ja), self.at(ib, jb), self.at(ia, jb));
                // Colour: the lowest corner's (a wall takes its floor's colour) – or, with
                // `walls_by_top`, a wall (steeper than 45° over the quad) its highest corner's.
                let corners = [(za, ia, ja), (zb, ib, ja), (zc, ib, jb), (zd, ia, jb)];
                let lo = corners.iter().copied().fold(corners[0], |m, c| if c.0 < m.0 { c } else { m });
                let hi = corners.iter().copied().fold(corners[0], |m, c| if c.0 > m.0 { c } else { m });
                let span = ((ib - ia).max(jb - ja)) as f32 * self.g as f32;
                let (_, ki, kj) = if walls_by_top && hi.0 - lo.0 > span { hi } else { lo };
                let kk = key(ki, kj);
                let pa = [px(ia), py(ja), za];
                let pb = [px(ib), py(ja), zb];
                let pc = [px(ib), py(jb), zc];
                let pd = [px(ia), py(jb), zd];
                let (na, nb, nc, nd) = (self.normal(ia, ja), self.normal(ib, ja), self.normal(ib, jb), self.normal(ia, jb));
                // Split along the diagonal whose ends are closer in height: no saw teeth along
                // walls that run diagonally through the grid.
                if (za - zc).abs() <= (zb - zd).abs() {
                    out([pa, pb, pc], [na, nb, nc], kk);
                    out([pa, pc, pd], [na, nc, nd], kk);
                } else {
                    out([pa, pb, pd], [na, nb, nd], kk);
                    out([pb, pc, pd], [nb, nc, nd], kk);
                }
            }
        }
    }

    /// The stock's four sides: down from the edge of the height map to the bottom (runs of the
    /// same height in one quad).
    pub fn sides(&self, out: &mut impl FnMut([[f32; 3]; 3], [f32; 3])) {
        let bottom = self.bottom as f32;
        let px = |i: usize| (self.x0 + i as f64 * self.g) as f32;
        let py = |j: usize| (self.y0 + j as f64 * self.g) as f32;
        let mut edge = |pts: &dyn Fn(usize) -> ([f32; 2], f32), n: usize, normal: [f32; 3], flip: bool| {
            let mut k = 0;
            while k + 1 < n {
                let (p, zp) = pts(k);
                let mut e = k + 1;
                while e + 1 < n && pts(e).1 == zp && pts(e + 1).1 == zp {
                    e += 1;
                }
                let (q, zq) = pts(e);
                if zp > bottom + 1e-4 || zq > bottom + 1e-4 {
                    let (a, b, c, d) = ([p[0], p[1], bottom], [q[0], q[1], bottom], [q[0], q[1], zq], [p[0], p[1], zp]);
                    if flip {
                        out([a, c, b], normal);
                        out([a, d, c], normal);
                    } else {
                        out([a, b, c], normal);
                        out([a, c, d], normal);
                    }
                }
                k = e;
            }
        };
        let (mx, my) = (self.nx - 1, self.ny - 1);
        edge(&|i| ([px(i), py(0)], self.at(i, 0)), self.nx, [0.0, -1.0, 0.0], false);
        edge(&|i| ([px(i), py(my)], self.at(i, my)), self.nx, [0.0, 1.0, 0.0], true);
        edge(&|j| ([px(mx), py(j)], self.at(mx, j)), self.ny, [1.0, 0.0, 0.0], false);
        edge(&|j| ([px(0), py(j)], self.at(0, j)), self.ny, [-1.0, 0.0, 0.0], true);
    }

    /// 17 Teil 3: the sides for „Vergleich“, in up to three bands per run, each with its key.
    /// Where the part reaches the stock's side (the cell just inside has model – the edge nodes
    /// themselves lie on the side face): below the part's lowest Z extra stock (by its height),
    /// up to the part's top there its own side face (in tolerance, to one raster cell), above it
    /// the column's rest. Elsewhere the whole side takes the column's key (stock beside the part).
    /// The height map knows only heights: an undercut or a side face that is not vertical is not
    /// seen.
    pub fn sides_compare(&self, tol: f32, out: &mut impl FnMut([[f32; 3]; 3], [f32; 3], u16)) {
        let bottom = self.bottom as f32;
        let part_bottom = self.mesh.as_ref().map_or(bottom, |m| (m.min[2] as f32).max(bottom));
        let below = cmp_class(part_bottom - bottom, tol);
        let px = |i: usize| (self.x0 + i as f64 * self.g) as f32;
        let py = |j: usize| (self.y0 + j as f64 * self.g) as f32;
        // One node: XY, height, the part's top there (if it reaches the side), the column's key.
        type Node = ([f32; 2], f32, Option<f32>, u16);
        let mut edge = |pts: &dyn Fn(usize) -> Node, n: usize, normal: [f32; 3], flip: bool| {
            let mut quad = |p: [f32; 2], q: [f32; 2], (p0, p1): (f32, f32), (q0, q1): (f32, f32), key: u16| {
                if p1 - p0 <= 1e-4 && q1 - q0 <= 1e-4 {
                    return;
                }
                let (a, b, c, d) = ([p[0], p[1], p0], [q[0], q[1], q0], [q[0], q[1], q1], [p[0], p[1], p1]);
                if flip {
                    out([a, c, b], normal, key);
                    out([a, d, c], normal, key);
                } else {
                    out([a, b, c], normal, key);
                    out([a, c, d], normal, key);
                }
            };
            let mut k = 0;
            while k + 1 < n {
                let (p, zp, mp, kp) = pts(k);
                let mut e = k + 1;
                let same = |x: Node| x.1 == zp && x.2 == mp && x.3 == kp;
                while e + 1 < n && same(pts(e)) && same(pts(e + 1)) {
                    e += 1;
                }
                let (q, zq, mq, _) = pts(e);
                match (mp, mq) {
                    (Some(mp), Some(mq)) => {
                        let (lp, lq) = (part_bottom.min(zp), part_bottom.min(zq));
                        let (tp, tq) = (mp.clamp(lp, zp), mq.clamp(lq, zq));
                        quad(p, q, (bottom, lp), (bottom, lq), below);
                        quad(p, q, (lp, tp), (lq, tq), CMP_OK);
                        quad(p, q, (tp, zp), (tq, zq), kp);
                    }
                    _ => quad(p, q, (bottom, zp), (bottom, zq), kp),
                }
                k = e;
            }
        };
        let (mx, my) = (self.nx - 1, self.ny - 1);
        let (i1, j1, im, jm) = (1.min(mx), 1.min(my), mx.saturating_sub(1), my.saturating_sub(1));
        let node = |i: usize, j: usize, ci: usize, cj: usize| -> Node { ([px(i), py(j)], self.at(i, j), self.model_at(ci, cj), self.compare_key(ci, cj, tol)) };
        edge(&|i| node(i, 0, i, j1), self.nx, [0.0, -1.0, 0.0], false);
        edge(&|i| node(i, my, i, jm), self.nx, [0.0, 1.0, 0.0], true);
        edge(&|j| node(mx, j, im, j), self.ny, [1.0, 0.0, 0.0], false);
        edge(&|j| node(0, j, i1, j), self.ny, [-1.0, 0.0, 0.0], true);
    }

    /// All triangles of the stock (top surface and sides) as before Solid JAK 8, for tests.
    pub fn surface(&self, stride: usize) -> Vec<([[f32; 3]; 3], [f32; 3], u16)> {
        let mut v = Vec::new();
        for tj in 0..self.ty {
            for ti in 0..self.tx {
                self.tile_surface(ti, tj, stride, &mut |p, n, k| v.push((p, n[0], k)));
            }
        }
        self.sides(&mut |p, n| v.push((p, n, u16::MAX)));
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tool::ToolLibrary;
    use crate::toolpath::Toolpath;

    fn section(tool: Tool, moves: Vec<Move>) -> Section {
        Section { name: "Test".into(), kind: "2D-Tasche", tool, spindle_rpm: 1000.0, coolant: crate::tool::Coolant::Off, toolpath: Toolpath { moves }, min_z: -5.0, before: Vec::new(), pattern: None, allow_cut: 0.0, share: Default::default(), paced: None }
    }

    #[test]
    fn a_slot_is_cut_and_a_rapid_through_stock_is_a_collision() {
        let lib = ToolLibrary::standard(4150.0);
        let t = lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && t.diameter == 6.0).unwrap().clone();
        let stock = Stock { min: [0.0, 0.0, -10.0], max: [50.0, 30.0, 0.0] };
        let moves = vec![
            Move::Rapid([10.0, 15.0, 5.0]),
            Move::Linear { to: [10.0, 15.0, -2.0], feed: 100.0 },
            Move::Linear { to: [40.0, 15.0, -2.0], feed: 600.0 },
            Move::Rapid([40.0, 15.0, 5.0]),
            // Rapid through the stock: collision.
            Move::Rapid([45.0, 5.0, -1.0]),
        ];
        let m = Machine::jak_mill();
        let tl = Timeline::build(&m, &[section(t.clone(), moves)], 15.0, 0.5, 1_000_000).unwrap();
        // 30 mm at 600 mm/min = 3 s of the cut.
        assert!(tl.total > 3.0 && tl.total < 10.0, "{}", tl.total);
        let mut z = ZMap::new(&stock, 0.25, 100_000, None);
        let mut probs = Vec::new();
        z.run(&tl, &[SimCutter::of(&t)], 0, tl.steps.len() - 1, &mut probs);
        let cell = |x: f64, y: f64| z.z_near(x, y);
        assert!((cell(25.0, 15.0) + 2.0).abs() < 1e-4, "in der Nut");
        assert!((cell(25.0, 17.75) + 2.0).abs() < 1e-4, "am Rand der Nut");
        assert!(cell(25.0, 19.0).abs() < 1e-4, "daneben unberührt");
        assert_eq!(probs.iter().filter(|p| p.what == RAPID_HIT).count(), 1, "{probs:?}");
        // Volume: slot 30 × 6 × 2 plus round ends ≈ 0,36 + 0,057 cm³ (plus the collision).
        assert!(z.removed_cm3() > 0.38, "{}", z.removed_cm3());
        // Half way through the cut the tool is half way.
        let (p, _) = tl.position_at(tl.steps.iter().find(|s| (s.p[0] - 25.0).abs() < 0.3 && !s.rapid).unwrap().t).unwrap();
        assert!((p[0] - 25.0).abs() < 0.3);
        let tris = z.surface(2);
        assert!(tris.len() > 1000);
        assert!(tris.iter().any(|(_, _, k)| *k == 0), "the cut is coloured by its operation");
    }

    #[test]
    fn drill_point_and_damage() {
        let lib = ToolLibrary::standard(4150.0);
        let d = lib.tools.iter().find(|t| t.kind == ToolKind::Drill).unwrap().clone();
        let c = SimCutter::of(&d);
        assert!(c.height(d.radius()).unwrap() > 0.5, "point");
        let stock = Stock { min: [0.0, 0.0, -10.0], max: [20.0, 20.0, 0.0] };
        // The model fills the stock up to Z −5: drilling to −8 hurts it.
        let model = TriMesh::new(vec![[[-1.0, -1.0, -5.0], [21.0, -1.0, -5.0], [21.0, 21.0, -5.0]], [[-1.0, -1.0, -5.0], [21.0, 21.0, -5.0], [-1.0, 21.0, -5.0]]]);
        let mut z = ZMap::new(&stock, 0.2, 100_000, Some(std::sync::Arc::new(model)));
        let (_, hurt) = z.stamp(&c, [10.0, 10.0, -3.0], 0);
        assert!(!hurt);
        let (_, hurt) = z.stamp(&c, [10.0, 10.0, -8.0], 0);
        assert!(hurt);
    }

    #[test]
    fn compare_colours_rest_ok_and_damage() {
        let lib = ToolLibrary::standard(4150.0);
        let t = lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && t.diameter == 6.0).unwrap().clone();
        let c = SimCutter::of(&t);
        let stock = Stock { min: [0.0, 0.0, -10.0], max: [40.0, 20.0, 0.0] };
        // The part's top at −2 over X 0 … 30; beside it (X > 30) no part.
        let model = TriMesh::new(vec![[[0.0, 0.0, -2.0], [30.0, 0.0, -2.0], [30.0, 20.0, -2.0]], [[0.0, 0.0, -2.0], [30.0, 20.0, -2.0], [0.0, 20.0, -2.0]]]);
        let mut z = ZMap::new(&stock, 0.2, 200_000, Some(std::sync::Arc::new(model)));
        let (x0, y0, g) = (z.x0, z.y0, z.g);
        let ij = |x: f64, y: f64| (((x - x0) / g).round() as usize, ((y - y0) / g).round() as usize);
        // Down to −2 (on the part), −1,7 (0,3 left), −1 (1 left), into the part at −3, and
        // through beside the part.
        for (x, zz) in [(5.0, -2.0), (10.0, -1.7), (15.0, -1.0), (20.0, -3.0), (36.0, -10.0)] {
            z.stamp(&c, [x, 10.0, zz], 0);
        }
        let k = |x: f64| {
            let (i, j) = ij(x, 10.0);
            z.compare_key(i, j, 0.05)
        };
        assert_eq!(k(5.0), CMP_OK);
        assert_eq!(k(10.0), CMP_REST_NEAR);
        assert_eq!(k(15.0), CMP_REST_MID);
        assert_eq!(k(20.0), u16::MAX - 1);
        assert_eq!(k(36.0), CMP_GONE);
        let (i, j) = ij(25.0, 10.0);
        assert_eq!(z.compare_key(i, j, 0.05), CMP_REST_MID, "uncut stock in a made tile: 2 mm over the part");
    }

    /// 30: Der Vergleich nennt die schlimmsten Stellen, misst an Schrägen senkrecht zur Fläche und
    /// sagt, was unter dem Mauszeiger ist.
    #[test]
    fn compare_report_names_the_worst_places() {
        use super::compare::{CMP_HURT_MID, CMP_HURT_NEAR};
        let lib = ToolLibrary::standard(4150.0);
        let t = lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && t.diameter == 6.0).unwrap().clone();
        let c = SimCutter::of(&t);
        let stock = Stock { min: [0.0, 0.0, -10.0], max: [64.0, 32.0, 0.0] };
        // Oben eben auf −2 bis X 40, danach unter 45° hinunter bis X 48 (Z −10).
        let q = |a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]| [[a, b, c], [a, c, d]];
        let mut tri = q([0.0, 0.0, -2.0], [40.0, 0.0, -2.0], [40.0, 32.0, -2.0], [0.0, 32.0, -2.0]).to_vec();
        tri.extend(q([40.0, 0.0, -2.0], [48.0, 0.0, -10.0], [48.0, 32.0, -10.0], [40.0, 32.0, -2.0]));
        let mut z = ZMap::new(&stock, 0.2, 400_000, Some(std::sync::Arc::new(TriMesh::new(tri))));
        // Eben auf Maß, an drei Stellen verschieden tief hinein.
        for k in 0..=6 {
            z.sweep(&c, [3.0, 2.0 + 4.0 * k as f64, -2.0], [37.0, 2.0 + 4.0 * k as f64, -2.0], 0);
        }
        for (x, d) in [(8.0, 0.08), (18.0, 0.3), (28.0, 0.9)] {
            z.stamp(&c, [x, 10.0, -2.0 - d], 0);
        }
        // Die Schräge: Stufe auf −6 bei X 44 … 50: bei X 45 ist die Fläche auf −7: 1 mm in Z darüber.
        z.stamp(&c, [47.0, 16.0, -6.0], 0);
        let ij = |x: f64, y: f64| (((x - z.x0) / z.g).round() as usize, ((y - z.y0) / z.g).round() as usize);
        let key = |x: f64, y: f64| {
            let (i, j) = ij(x, y);
            z.compare_key(i, j, 0.05)
        };
        assert_eq!([key(8.0, 10.0), key(18.0, 10.0), key(28.0, 10.0)], [CMP_HURT_NEAR, CMP_HURT_MID, u16::MAX - 1]);
        let (i, j) = ij(45.0, 16.0);
        let e = z.deviation(i, j).unwrap();
        assert!((e - 0.5f32.sqrt()).abs() < 0.08, "1 mm in Z an 45° sind 0,71 mm: {e}");
        let r = z.compare(0.05);
        let hurt = r.most_hurt.unwrap();
        assert!((hurt.off + 0.9).abs() < 0.02 && (hurt.at[0] - 28.0).abs() < 3.1, "{hurt:?}");
        assert!(r.most_rest.is_some() && r.ok > 700.0 && r.rest[2] > 0.0, "{r:?}");
        assert!(r.share() > 0.3 && r.share() < 0.95, "{}", r.share());
        // Der Strahl von schräg oben trifft die Stelle, und der Text passt.
        let (i, j, p) = z.hit([28.0, -40.0, 47.1], [0.0, 1.0, -1.0]).unwrap();
        assert!((p[1] - 10.0).abs() < 0.3, "{p:?}");
        assert_eq!(z.say(i, j, 0.05), "0,90 mm ins Teil gefräst");
        assert!(z.hit([28.0, -40.0, 50.0], [0.0, -1.0, -1.0]).is_none());
        let (i, j) = ij(12.0, 2.0);
        assert_eq!(z.say(i, j, 0.05), "im Maß (0,00 mm)");
    }

    /// 28: Liegt eine Wand der Tasche genau auf einer Reihe von Messpunkten, ist sie im Maß, sobald
    /// der Fräser an ihr entlang gefahren ist, und nicht „Rest“, weil dort noch Rohteil steht.
    #[test]
    fn a_wall_on_the_samples_is_in_tolerance() {
        let lib = ToolLibrary::standard(4150.0);
        let t = lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && t.diameter == 6.0).unwrap().clone();
        let c = SimCutter::of(&t);
        let stock = Stock { min: [0.0, 0.0, -10.0], max: [40.0, 20.0, 0.0] };
        // Teil bis Z −1, Tasche X 10 … 30, Y 5 … 15 bis Z −6.
        let quad = |a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]| [[a, b, c], [a, c, d]];
        let flat = |x: [f64; 2], y: [f64; 2], z: f64| quad([x[0], y[0], z], [x[1], y[0], z], [x[1], y[1], z], [x[0], y[1], z]);
        let mut tris = Vec::new();
        for (x, y, z) in [([0.0, 40.0], [0.0, 5.0], -1.0), ([0.0, 40.0], [15.0, 20.0], -1.0), ([0.0, 10.0], [5.0, 15.0], -1.0), ([30.0, 40.0], [5.0, 15.0], -1.0), ([10.0, 30.0], [5.0, 15.0], -6.0)] {
            tris.extend(flat(x, y, z));
        }
        for y in [5.0, 15.0] {
            tris.extend(quad([10.0, y, -6.0], [30.0, y, -6.0], [30.0, y, -1.0], [10.0, y, -1.0]));
        }
        let mut z = ZMap::new(&stock, 0.2, 200_000, Some(std::sync::Arc::new(TriMesh::new(tris))));
        let (x0, y0, g) = (z.x0, z.y0, z.g);
        let j = ((15.0 - y0) / g).round() as usize;
        assert!((y0 + j as f64 * g - 15.0).abs() < 1e-9, "die Wand liegt auf den Messpunkten");
        let i = |x: f64| ((x - x0) / g).round() as usize;
        // Oben auf −1 geplant, aber nur bis X 25; dann links an der hinteren Wand entlang.
        for y in [2.0, 7.0, 12.0, 17.0] {
            z.sweep(&c, [0.0, y, -1.0], [22.0, y, -1.0], 0);
        }
        z.sweep(&c, [13.0, 12.0, -6.0], [16.0, 12.0, -6.0], 1);
        let key = |z: &ZMap, x: f64, dj: isize| z.compare_key(i(x), j.wrapping_add_signed(dj), 0.05);
        assert!((z.at(i(14.0), j) + 1.0).abs() < 1e-3, "auf der Wand steht das Teil bis −1");
        assert_eq!(key(&z, 14.0, 0), CMP_OK, "gefräste Wand");
        assert_eq!(key(&z, 14.0, -2), CMP_OK, "Boden davor");
        assert_eq!(key(&z, 22.0, -2), CMP_REST_FAR, "nicht ausgeräumt");
        assert_eq!(key(&z, 25.2, 0), CMP_REST_MID, "1 mm über der Oberkante der Wand");
        // Eine Bahn genau bis an die Wand ist kein Schaden.
        assert!(!(0..z.nx).any(|i| z.compare_key(i, j, 0.05) == u16::MAX - 1));
    }

    /// 17 Teil 3: die Außenseiten beim Vergleich – dieselbe Fläche wie ohne, nur in Bänder
    /// geteilt: vorne über dem Teil (X 5 … 25, das Teil reicht bis an die Seite) unten die
    /// Seitenfläche des Teils (im Maß, bis −2), darüber 1 mm Rest; neben dem Teil (X > 30) ganz
    /// Rest; wo nie gefräst wurde: nie bearbeitet.
    #[test]
    fn compare_sides_cover_the_same_area_in_bands() {
        let stock = Stock { min: [0.0, 0.0, -10.0], max: [40.0, 20.0, 0.0] };
        // A 30 × 20 block from −10 up to −2 (its side faces on the stock's front, back and left).
        let (a, b) = ([0.0, 0.0], [30.0, 20.0]);
        let q = |p: [[f64; 2]; 4], z: f64| -> Vec<[[f64; 3]; 3]> {
            let v = p.map(|c| [c[0], c[1], z]);
            vec![[v[0], v[1], v[2]], [v[0], v[2], v[3]]]
        };
        let mut tris = q([[a[0], a[1]], [b[0], a[1]], [b[0], b[1]], [a[0], b[1]]], -2.0);
        tris.extend(q([[a[0], a[1]], [a[0], b[1]], [b[0], b[1]], [b[0], a[1]]], -10.0));
        let mut z = ZMap::new(&stock, 0.5, 200_000, Some(std::sync::Arc::new(TriMesh::new(tris))));
        let lib = ToolLibrary::standard(4150.0);
        let t = lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && t.diameter == 6.0).unwrap().clone();
        let c = SimCutter::of(&t);
        for x in [5.0, 10.0, 15.0, 20.0, 25.0] {
            z.stamp(&c, [x, 0.0, -1.0], 0);
        }
        z.stamp(&c, [36.0, 0.0, -0.5], 0);
        let area = |t: &[[f32; 3]; 3]| {
            let (a, b) = ([t[1][0] - t[0][0], t[1][1] - t[0][1], t[1][2] - t[0][2]], [t[2][0] - t[0][0], t[2][1] - t[0][1], t[2][2] - t[0][2]]);
            let c = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
            0.5 * (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt()
        };
        let mut plain = 0.0;
        z.sides(&mut |t, _| plain += area(&t));
        let mut by = std::collections::BTreeMap::<u16, f32>::new();
        z.sides_compare(0.05, &mut |t, _, k| *by.entry(k).or_default() += area(&t));
        let total: f32 = by.values().sum();
        assert!(plain > 1150.0 && plain < 1200.0, "{plain}");
        assert!((total - plain).abs() < 1e-2, "{total} {plain} {by:?}");
        // The part's own side face where the tiles were made (cells only get their model there):
        // front X 0 … 30 and left Y 0 … 16, 8 mm high – about (30 + 16) × 8 mm².
        let ok = by.get(&CMP_OK).copied().unwrap_or(0.0);
        assert!(ok > 330.0 && ok < 400.0, "{by:?}");
        // 1 mm rest over it, the side beside the part, and the uncut rest.
        assert!(by.contains_key(&CMP_REST_MID) && by.contains_key(&CMP_REST_FAR) && by.contains_key(&CMP_UNCUT), "{by:?}");
    }
}

#[cfg(test)]
mod carry_tests {
    use super::*;
    use crate::tool::ToolLibrary;

    /// 14: Rohteil aus Setup 1 gewendet (um X) in Setup 2: ein Schlitz ganz durch ist auch in
    /// Setup 2 offen, eine 3 mm tiefe Tasche liegt jetzt unten (oben ist dort noch Material bis
    /// 7 mm tief). Fräst Setup 2 dort 8 mm tief, ist die Säule weg (Durchbruch zur Tasche).
    #[test]
    fn a_turned_over_stock_keeps_what_the_first_setup_cut() {
        let lib = ToolLibrary::standard(4150.0);
        let t = lib.tools.iter().find(|t| t.kind == crate::tool::ToolKind::FlatEndMill && t.diameter == 6.0).unwrap().clone();
        let c = SimCutter::of(&t);
        let stock = Stock { min: [0.0, 0.0, -10.0], max: [60.0, 40.0, 0.0] };
        let mut a = ZMap::new(&stock, 0.25, 1_000_000, None);
        // Tasche 3 tief bei X 10…20, Y 15…25; Schlitz ganz durch bei X 45, Y 5…35.
        for y in [15.0, 18.0, 21.0, 25.0] {
            a.sweep(&c, [10.0, y, -3.0], [20.0, y, -3.0], 0);
        }
        a.sweep(&c, [45.0, 5.0, -11.0], [45.0, 35.0, -11.0], 0);
        let flip = |p: P3| [p[0], 40.0 - p[1], -10.0 - p[2]];
        let mut b = ZMap::carried(&a, flip, &stock, 0.25, 1_000_000, None);
        let z = |m: &ZMap, x: f64, y: f64| m.z_near(x, y) as f64;
        assert!(b.is_carried());
        assert!((z(&b, 45.0, 20.0) + 10.0).abs() < 1e-6, "Schlitz offen: {}", z(&b, 45.0, 20.0));
        assert!(z(&b, 15.0, 20.0).abs() < 1e-6 && z(&b, 30.0, 20.0).abs() < 1e-6, "oben voll");
        // Tasche liegt in Setup 2 bei Y 40−25…40−15 unten: Boden der Säule bei −7.
        let (i, j) = ((15.0 / b.g).round() as usize, (20.0 / b.g).round() as usize);
        assert!((b.base_floor(i, j) as f64 + 7.0).abs() < 1e-4, "{}", b.base_floor(i, j));
        assert!((b.base_floor((30.0 / b.g) as usize, j) as f64 + 10.0).abs() < 1e-4);
        // Setup 2 fräst 5 tief: Material bleibt (−5 über −7) …
        b.sweep(&c, [15.0, 20.0, -5.0], [15.0, 20.0, -5.0], 1);
        assert!((z(&b, 15.0, 20.0) + 5.0).abs() < 1e-6);
        // … 8 tief: Durchbruch, die Säule ist weg.
        b.sweep(&c, [15.0, 20.0, -8.0], [15.0, 20.0, -8.0], 1);
        assert!((z(&b, 15.0, 20.0) + 10.0).abs() < 1e-6, "{}", z(&b, 15.0, 20.0));
        // Abgetragen in Setup 2 nur, was Setup 2 genommen hat (≈ π·3²·… um die Säule), nicht der Schlitz.
        assert!(b.removed_cm3() < 0.4, "{}", b.removed_cm3());
        b.reset();
        assert!((z(&b, 45.0, 20.0) + 10.0).abs() < 1e-6 && z(&b, 15.0, 20.0).abs() < 1e-6);
    }

    /// 26: Setup 1 hat die ganze Oberseite 1 mm abgefräst, sie liegt jetzt unten: das Teil sinkt
    /// 1 mm tiefer in den Schraubstock. Bleibt irgendwo die alte Höhe stehen, liegt es darauf.
    #[test]
    fn a_part_milled_all_over_sits_lower_after_turning_it() {
        let lib = ToolLibrary::standard(4150.0);
        let t = lib.tools.iter().find(|t| t.kind == crate::tool::ToolKind::FlatEndMill && t.diameter == 6.0).unwrap().clone();
        let c = SimCutter::of(&t);
        let stock = Stock { min: [0.0, 0.0, -10.0], max: [30.0, 20.0, 0.0] };
        let flip = |p: P3| [p[0], 20.0 - p[1], -10.0 - p[2]];
        let mut a = ZMap::new(&stock, 0.25, 1_000_000, None);
        assert_eq!(a.sunk(), 0.0);
        assert_eq!(ZMap::carried(&a, flip, &stock, 0.25, 1_000_000, None).sunk(), 0.0);
        let mut y = 0.0;
        while y < 16.0 {
            a.sweep(&c, [-5.0, y, -1.0], [35.0, y, -1.0], 0);
            y += 4.0;
        }
        assert_eq!(ZMap::carried(&a, flip, &stock, 0.25, 1_000_000, None).sunk(), 0.0, "ein Streifen steht noch");
        a.sweep(&c, [-5.0, 16.0, -1.0], [35.0, 16.0, -1.0], 0);
        a.sweep(&c, [-5.0, 20.0, -1.0], [35.0, 20.0, -1.0], 0);
        let b = ZMap::carried(&a, flip, &stock, 0.25, 1_000_000, None);
        assert!((b.sunk() - 1.0).abs() < 1e-4, "{}", b.sunk());
    }

    /// 16: Teil auf die Seite gelegt (Vorderseite oben): ein Rohteil 60 × 40 × 10 aus Setup 1
    /// steht jetzt 60 breit, 10 tief, 40 hoch. Ein Schlitz, den Setup 1 bei X 45 ganz durch
    /// gefräst hat, geht jetzt von oben bis unten durch: dort ist keine Säule mehr; daneben steht
    /// das Material von unten bis oben.
    #[test]
    fn a_stock_laid_on_its_side_keeps_a_slot_cut_through() {
        let lib = ToolLibrary::standard(4150.0);
        let t = lib.tools.iter().find(|t| t.kind == crate::tool::ToolKind::FlatEndMill && t.diameter == 6.0).unwrap().clone();
        let c = SimCutter::of(&t);
        let stock = Stock { min: [0.0, 0.0, -10.0], max: [60.0, 40.0, 0.0] };
        let mut a = ZMap::new(&stock, 0.25, 1_000_000, None);
        a.sweep(&c, [45.0, -5.0, -11.0], [45.0, 45.0, -11.0], 0);
        // Vorderseite oben: Setup (x, y, z) = Modell (x, z, −y); Rohteil neu X 0…60, Y 0…10,
        // Z −40…0 → Modell y = −z_neu, Modell z = y_neu − 10.
        let to_prev = |p: P3| [p[0], -p[2], p[1] - 10.0];
        let side = Stock { min: [0.0, 0.0, -40.0], max: [60.0, 10.0, 0.0] };
        let b = ZMap::carried(&a, to_prev, &side, 0.25, 1_000_000, None);
        let z = |x: f64, y: f64| b.z_near(x, y) as f64;
        assert!((z(45.0, 5.0) + 40.0).abs() < 1e-6, "Schlitz geht durch: {}", z(45.0, 5.0));
        assert!(z(20.0, 5.0).abs() < 0.2, "daneben voll: {}", z(20.0, 5.0));
        let (i, j) = ((20.0 / b.g).round() as usize, (5.0 / b.g).round() as usize);
        assert!((b.base_floor(i, j) as f64 + 40.0).abs() < 0.2, "{}", b.base_floor(i, j));
    }
}

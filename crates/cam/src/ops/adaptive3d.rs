//! 29: Adaptives Schruppen mit dem Rechenkern aus MitCad 0.97.0 (`vendor/mitcad-adaptive`, MIT).
//!
//! Erst tief: möglichst wenige Ebenen mit der vollen Tiefenzustellung, danach in feinen Stufen
//! wieder hoch, nur wo an Schrägen noch Material steht. Auf jeder Ebene fährt der Fräser so, dass
//! er nie mehr als die eingestellte Breite nimmt, auch nicht an Wänden und in Ecken; offene
//! Bereiche werden von außen angefahren, geschlossene über eine Helix.

use mitcad_adaptive::geom::{Contour, Region, Vertex};
use mitcad_adaptive::ops::adaptive::TransitionType;
use mitcad_adaptive::ops::roughing::{Roughing3dOp, Told};
use mitcad_adaptive::ops::{Adaptive, Depths, Direction, Entry, Heights, Surface, engagement_of_depth, roughing_after};
use mitcad_adaptive::tool::{Cutting, Tool as PlanTool, ToolShape};
use mitcad_adaptive::toolpath::{Motion, Move as PlanMove, Toolpath as PlanPath};

use crate::geom2d::{Path2, Seg};
use crate::program::Setup;
use crate::surface::TriMesh;
use crate::tool::{Tool, ToolKind};
use crate::toolpath::{Move, Toolpath};

type P2 = [f64; 2];

/// Was der Rechenkern von der Maschine weiß.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    /// Vorschub auf Wegen, auf denen sicher nichts geschnitten wird, mm/min.
    pub air: f64,
    pub motion: Motion,
}

impl Pace {
    pub fn of(m: &crate::machine::Machine, feed: f64) -> Pace {
        let rapids = m.rapids();
        let accel = m.accel.map_or(Motion::ACCEL, |a| a[0].min(a[1]));
        Pace { air: m.max_feed.max(feed), motion: Motion { accel, tolerance: Motion::TOLERANCE, rapid: rapids[0].min(rapids[1]) } }
    }
}

/// Eine Aufgabe für den Rechenkern, unabhängig davon, ob sie aus einem Modell (3D) oder aus
/// Ketten (2D) kommt.
pub struct Job<'a> {
    pub what: &'a str,
    pub mesh: &'a TriMesh,
    pub top: f64,
    pub bottom: f64,
    pub stepdown: f64,
    pub stepover: f64,
    /// Feine Tiefenzustellung beim Hochgehen, mm; `None`: ein Viertel der Tiefenzustellung.
    pub fine: Option<f64>,
    pub side: f64,
    pub floor: f64,
    pub tolerance: f64,
    pub ramp_angle: f64,
    pub climb: bool,
    pub feed: f64,
    pub plunge: f64,
    pub pace: Pace,
    /// Wo die Werkzeugmitte hin darf; leer: im Rohteil und so weit daneben, wie es braucht.
    pub regions: Vec<Region>,
    /// Kasten, in dem Material steht; `None`: alles im Bereich ist Material (geschlossen).
    pub stock: Option<[P2; 2]>,
    /// Von Schnitt zu Schnitt im Bogen (Ein-/Ausfahren an) statt geradeaus.
    pub smooth: bool,
    /// Vorbohrpositionen: dort geht es senkrecht hinein.
    pub predrill: &'a [P2],
}

/// Das Werkzeug für den Rechenkern. Er rechnet mit dem Zylinder; Kugel- und Radiusfräser liegen
/// ganz darin, können also nirgends tiefer ins Teil. Schneiden- und Auskraglänge prüft Solid JAK
/// selbst vor der Ausgabe (mit verständlicher Meldung), darum hier nie zu kurz.
fn plan_tool(t: &Tool, deep: f64, stepdown: f64) -> PlanTool {
    let mut p = PlanTool::flat_end_mill(t.number, t.diameter);
    p.name = "Fräser".into();
    p.flutes = t.flutes.max(1);
    p.flute_length = t.flute_length.max(stepdown + 1e-6);
    p.length = t.stickout.max(t.flute_length).max(deep + 1.0).max(p.flute_length);
    if t.kind == ToolKind::BullNoseEndMill && t.corner_radius > 1e-6 {
        p.shape = ToolShape::BullNose { corner_radius: t.corner_radius.min(0.95 * t.radius()) };
    }
    p
}

/// Waagrechte Wege laufen mindestens mit dem Schnittvorschub `feed` (die Runde am Fuß der Helix
/// käme sonst mit dem Eintauchvorschub).
fn moves(p: &PlanPath, feed: f64, tp: &mut Toolpath) {
    let mut z = f64::NAN;
    tp.moves.extend(p.moves.iter().map(|m| {
        let level = (m.to()[2] - z).abs() < 1e-9;
        z = m.to()[2];
        let f = |v: f64| if level { v.max(feed) } else { v };
        match *m {
            PlanMove::Rapid { to } => Move::Rapid(to),
            PlanMove::Line { to, feed } => Move::Linear { to, feed: f(feed) },
            PlanMove::Arc { to, center, ccw, feed } => Move::Arc { to, center, clockwise: !ccw, feed: f(feed) },
        }
    }));
}

/// Eine gerechnete Bahn (leer: nichts zu tun) und was der Rechenkern dabei stehen ließ.
#[derive(Clone, Debug, Default)]
pub struct Planned {
    pub toolpath: Toolpath,
    pub warnings: Vec<String>,
    /// Stellen ohne Platz für die Helix oder zu eng für die eingestellte Breite.
    pub left: Vec<[f64; 3]>,
}

/// Rechnet die Bahn.
pub fn plan(su: &Setup, tool: &Tool, j: &Job) -> Result<Planned, String> {
    let what = j.what;
    let mut tri = mitcad_adaptive::TriMesh::default();
    for t in &j.mesh.tris {
        let n = tri.vertices.len() as u32;
        tri.vertices.extend_from_slice(t);
        tri.triangles.push([n, n + 1, n + 2]);
    }
    let surface = Surface::new(&tri).map_err(|e| german(what, &e.message, tool))?;
    let r = tool.radius();
    let t = plan_tool(tool, j.top - j.bottom, j.stepdown);
    let op = Roughing3dOp {
        boundary: None,
        stepover: None,
        direction: if j.climb { Direction::Climb } else { Direction::Conventional },
        depths: Depths { top: j.top, bottom: j.bottom, step_down: j.stepdown },
        heights: Heights { clearance: su.clearance.max(su.retract), retract: su.retract, feed: None },
        stock_to_leave: j.side,
        floor_stock: Some(j.floor),
        cutting: Cutting { spindle_rpm: 0.0, feed: j.feed, plunge_feed: j.plunge, ramp_feed: Some(j.plunge) },
        entry: Entry::Helix { radius: 0.95 * r, angle: j.ramp_angle.clamp(0.5, 45.0) },
        adaptive: Some(Adaptive {
            max_engagement: engagement_of_depth(j.stepover.min(1.98 * r), r),
            min_cutting_radius: 0.1 * tool.diameter,
            no_engagement_feed: Some(j.pace.air.max(j.feed)),
            lift_height: LIFT,
            transition_type: if j.smooth { TransitionType::Smooth } else { TransitionType::StraightLine },
            motion: Some(j.pace.motion),
            ..Adaptive::default()
        }),
        // Der Rechenkern bleibt 1,5 × Toleranz von der Wand weg.
        tolerance: Some((0.75 * j.tolerance).clamp(0.005, 0.05)),
        stock_contours: j.stock,
        stock_offset: None,
        fine_step_down: Some(j.fine.unwrap_or(j.stepdown / 4.0).clamp(0.05, j.stepdown)),
        deep_first: true,
        wide_where_shallow: true,
        predrill: j.predrill.to_vec(),
    };
    let mut tp = Toolpath::default();
    let mut told = Told::default();
    let mut refused: Vec<String> = Vec::new();
    let runs: Vec<Option<Region>> = if j.regions.is_empty() { vec![None] } else { j.regions.iter().cloned().map(Some).collect() };
    for region in runs {
        let op = Roughing3dOp { boundary: region, ..op.clone() };
        match roughing_after(&op, &surface, &t, &[]) {
            Ok((p, s)) => {
                moves(&p, j.feed, &mut tp);
                told.left.extend(s.left);
                told.tight.extend(s.tight);
                told.over = told.over.max(s.over);
                told.floors.extend(s.floors);
                told.farther = match (told.farther, s.farther) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (a, b) => a.or(b),
                };
            }
            Err(e) if e.nothing => {}
            Err(e) => refused.push(german(what, &e.message, tool)),
        }
    }
    if tp.moves.is_empty()
        && let Some(e) = refused.pop()
    {
        return Err(e);
    }
    refused.sort();
    refused.dedup();
    let mut warnings = refused;
    if told.over > 0.05 {
        warnings.push(format!("An einer Stelle nimmt der Fräser bis zu {:.0} % mehr als die eingestellte Breite (geht dort nicht anders)", 100.0 * told.over));
    }
    if !tp.moves.is_empty() {
        let at = tp.last_point().unwrap_or([0.0; 3]);
        if at[2] < su.clearance - 1e-9 {
            tp.moves.push(Move::Rapid([at[0], at[1], su.clearance]));
        }
    }
    let mut left = told.left;
    left.extend(told.tight);
    Ok(Planned { toolpath: tp, warnings, left })
}

/// So hoch hebt der Fräser auf Wegen im schon Geräumten vom Boden ab, mm.
const LIFT: f64 = 0.3;

/// Die Meldungen des Rechenkerns, auf Deutsch.
fn german(what: &str, e: &str, tool: &Tool) -> String {
    let text = match e {
        mitcad_adaptive::stop::STOPPED => "abgebrochen".to_owned(),
        _ if e.contains("more than 500 levels") => "Feine Tiefenzustellung zu klein (über 500 Ebenen) – größer wählen".to_owned(),
        _ if e.contains("no surfaces") || e.contains("nothing") || e.contains("does not fit") || e.contains("no room") || e.contains("too narrow") || e.contains("no area") => {
            format!("nichts zu schruppen – Werkzeug Ø{:.1} kommt nirgends zwischen Obere Höhe und Endhöhe hin", tool.diameter)
        }
        _ => format!("die Bahn ließ sich nicht rechnen ({e})"),
    };
    format!("{what}: {text}")
}

/// Zusammenhängende Gebiete aus geschlossenen Zügen: außen, darin Inseln (gerade/ungerade).
pub fn regions(loops: Vec<Vec<P2>>) -> Vec<Region> {
    nested(loops.iter().map(|l| Contour::polygon(l)).collect())
}

/// Wie [`regions`], mit Bögen.
pub fn nested(loops: Vec<Contour>) -> Vec<Region> {
    let loops: Vec<Contour> = loops.into_iter().filter(|l| l.vertices.len() >= 2 && l.area().abs() > 1e-4).collect();
    let around: Vec<Vec<usize>> = (0..loops.len()).map(|k| (0..loops.len()).filter(|j| *j != k && loops[*j].contains(loops[k].vertices[0].pos())).collect()).collect();
    (0..loops.len())
        .filter(|k| around[*k].len() % 2 == 0)
        .map(|k| {
            let islands = (0..loops.len()).filter(|j| around[*j].len() == around[k].len() + 1 && around[*j].contains(&k)).map(|j| loops[j].clone()).collect();
            Region::new(loops[k].clone(), islands)
        })
        .collect()
}

/// Der Kasten `lo…hi` ohne die Gebiete `areas`; Inseln in ihnen gehören dazu.
pub fn outside(areas: &[Region], lo: P2, hi: P2) -> Vec<Region> {
    let mut out = vec![Region::new(Contour::rectangle(lo, hi), areas.iter().map(|a| a.outer.clone()).collect())];
    out.extend(areas.iter().flat_map(|a| a.islands.iter().map(|i| Region::new(i.clone(), Vec::new()))));
    out
}

/// Ein geschlossener Zug mit seinen Bögen (Bögen über 180° in Teilen).
pub fn contour(p: &Path2) -> Contour {
    let mut v: Vec<Vertex> = Vec::new();
    let mut at = p.start;
    for s in &p.segs {
        match *s {
            Seg::Line { to } => {
                v.push(Vertex::line(at[0], at[1]));
                at = to;
            }
            Seg::Arc { to, center, cw } => {
                let (a, b) = ((at[1] - center[1]).atan2(at[0] - center[0]), (to[1] - center[1]).atan2(to[0] - center[0]));
                let mut sweep = if cw { (a - b).rem_euclid(std::f64::consts::TAU) } else { (b - a).rem_euclid(std::f64::consts::TAU) };
                if sweep < 1e-9 {
                    sweep = std::f64::consts::TAU;
                }
                let n = (sweep / std::f64::consts::FRAC_PI_2 - 1e-9).ceil().max(1.0) as usize;
                let sign = if cw { -1.0 } else { 1.0 };
                let r = (at[0] - center[0]).hypot(at[1] - center[1]);
                let bulge = sign * (sweep / n as f64 / 4.0).tan();
                for k in 0..n {
                    let q = a + sign * sweep * k as f64 / n as f64;
                    let c = if k == 0 { at } else { [center[0] + r * q.cos(), center[1] + r * q.sin()] };
                    v.push(Vertex::new(c[0], c[1], bulge));
                }
                at = to;
            }
        }
    }
    v.dedup_by(|b, a| (a.x - b.x).hypot(a.y - b.y) < 1e-7);
    if v.len() > 1 && (v[0].x - v[v.len() - 1].x).hypot(v[0].y - v[v.len() - 1].y) < 1e-7 {
        v.pop();
    }
    Contour::closed(v)
}

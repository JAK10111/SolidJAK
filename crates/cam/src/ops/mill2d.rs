//! 2D milling: `2D-Kontur`, `2D-Tasche`, `Nut`, `Bohrfräsen` and `2D-Fase`.
//!
//! All of them climb mill (`Gleichlauf`) by default with the spindle turning clockwise (M3):
//! outside contours run clockwise, pockets and inside contours counter-clockwise. The tool
//! never plunges straight into material: it ramps down along the path (contour, pocket ring,
//! chamfer), zig-zags down along a line (slot, pocket lines) or goes down a helix (bore).
//! Straight plunges only happen in air or in material already cleared at the level above.
//! Exception (as in Fusion): behind a rectangular „Haltesteg“ the tool goes straight down by at
//! most one stepdown; triangular tabs go up and down at a slope instead.

use super::{MAX_RAMP_PASSES, follow, levels, ramp_closed, ramp_line, ramp_slope};
use crate::linking::{Linking, RampKind, Rest, end_tangent, exit_along, lead_free, lead_in, lead_out, start_on_longest_line, start_tangent};
use crate::geom2d::{self, P2, Path2, Shape};
use crate::program::{BoreParams, ChamferParams, CircularParams, ContourParams, EngraveParams, PocketParams, Setup, Side, SlotParams, Tabs, ThreadParams};
use crate::tool::{Tool, ToolKind};
use crate::toolpath::Toolpath;

/// A computed 2D operation: the toolpath and warnings for the user.
pub struct Out {
    pub toolpath: Toolpath,
    pub warnings: Vec<String>,
}

fn depth_range(s: &Setup, top: Option<f64>, depth: f64, what: &str) -> Result<(f64, f64), String> {
    if !depth.is_finite() || depth <= 0.0 {
        return Err(format!("{what}: Tiefe muss größer als 0 sein"));
    }
    let top = top.unwrap_or(s.stock.top());
    if !top.is_finite() {
        return Err(format!("{what}: Oberkante ist keine Zahl"));
    }
    if top >= s.retract {
        return Err(format!("{what}: Oberkante liegt nicht unter der Rückzugshöhe"));
    }
    Ok((top, top - depth))
}

fn stepdown_of(p: Option<f64>, tool: f64, what: &str) -> Result<f64, String> {
    let v = p.unwrap_or(tool);
    if !v.is_finite() || v <= 0.0 {
        return Err(format!("{what}: Zustellung muss größer als 0 sein"));
    }
    Ok(v)
}

fn stock_to_leave(a: f64, what: &str) -> Result<f64, String> {
    if !a.is_finite() || a < 0.0 {
        return Err(format!("{what}: Aufmaß darf nicht negativ sein"));
    }
    Ok(a)
}

fn at(p: P2, z: f64) -> [f64; 3] {
    [p[0], p[1], z]
}

/// `2D-Kontur`: the tool runs along the outline beside it (outside/inside) or on it, in even
/// stepdowns, ramping from one level to the next along the contour.
pub fn contour(s: &Setup, tool: &Tool, p: &ContourParams, feed: f64, plunge: f64, tool_stepdown: f64, links: Option<&Links>) -> Result<Out, String> {
    const W: &str = "2D-Kontur";
    let (top, bottom) = depth_range(s, p.top, p.depth, W)?;
    let stepdown = stepdown_of(p.stepdown, tool_stepdown, W)?;
    let a = stock_to_leave(p.stock_to_leave, W)?;
    let r = tool.radius();
    let d = match p.side {
        Side::Outside => r + a,
        Side::Inside => -(r + a),
        Side::On => 0.0,
    };
    // Stufe B: zu enge Stellen wie in Fusion auslassen (Material bleibt) – oder mit Ort melden.
    let (path, spots) = p.shape.offset_checked(d)?.ok_or_else(|| format!("{W}: Werkzeug Ø{:.1} ist zu groß für die Innenkontur", tool.diameter))?;
    if !spots.is_empty() && !p.skip_narrow {
        let first = geom2d::too_narrow_at(d, &spots[0]);
        let more = if spots.len() > 1 { format!(" (und {} weitere Stelle(n))", spots.len() - 1) } else { String::new() };
        return Err(format!("{W}: {first}{more}. Kleineren Fräser nehmen oder „Zu enge Stellen auslassen“ einschalten – dann bleibt dort Material stehen."));
    }
    // Counter-clockwise from `offset`; climb milling outside runs clockwise.
    let ccw = match p.side {
        Side::Outside => !p.climb,
        Side::Inside | Side::On => p.climb,
    };
    let path = if ccw { path } else { path.reversed() };
    // Stufe B: Haltestege an Punkten – der Anfang der Bahn (Einfahren) kommt in die Mitte der
    // größten Lücke zwischen zwei Stegen, damit kein Steg über den Anfang geht.
    let path = match &p.tabs {
        Some(t) if !t.points.is_empty() => start_between_tabs(&path, &t.points),
        _ => path,
    };
    let mut warnings = Vec::new();
    // 17: Verbindung (Ein-/Ausfahren, Rampentyp). 22 (JAK 24.12.): auch mit Haltestegen.
    let tp = match links {
        Some(lk) => contour_linked(s, &path, ccw, p.side, r, top, bottom, stepdown, p.ramp_angle, feed, plunge, lk, p.tabs.as_ref(), &mut warnings)?,
        _ => {
            let mut tp = Toolpath::default();
            contour_levels(s, &mut tp, &path, p, r, top, bottom, stepdown, feed, plunge)?;
            tp
        }
    };
    for sp in &spots {
        warnings.push(format!(
            "Ausgelassen bei X {} Y {}: etwa {} mm erreicht der Fräser Ø{} dort nicht – da bleibt Material stehen",
            fmt_mm((sp.at[0] * 10.0).round() / 10.0),
            fmt_mm((sp.at[1] * 10.0).round() / 10.0),
            fmt_mm((sp.size * 10.0).round() / 10.0),
            fmt_mm(tool.diameter)
        ));
    }
    if let Some(t) = &p.tabs {
        let plan = tab_pieces(&path, t, r, bottom, top)?;
        let n = (plan.0.len() - 1) / 3;
        warnings.push(format!("{n} Haltestege, {} mm breit und {} mm hoch", fmt_mm(t.width), fmt_mm(t.height)));
    }
    if p.side == Side::Inside && matches!(p.shape, Shape::Rect { corner_radius, .. } if corner_radius < r + a - 1e-9) {
        warnings.push(format!("Innenecken bekommen den Radius {:.2} mm (Werkzeugradius + Aufmaß)", r + a));
    }
    Ok(Out { toolpath: tp, warnings })
}

/// The contour's levels as before 17: ramp down along the path from level to level (with tabs
/// where there are some), one lap at each.
#[allow(clippy::too_many_arguments)]
fn contour_levels(s: &Setup, tp: &mut Toolpath, path: &Path2, p: &ContourParams, r: f64, top: f64, bottom: f64, stepdown: f64, feed: f64, plunge: f64) -> Result<(), String> {
    let start = path.start;
    tp.rapid(at(start, s.clearance));
    tp.rapid(at(start, s.retract));
    tp.line(at(start, top), plunge);
    let mut z_prev = top;
    // 6c+: Haltestege – the path cut into pieces: free, tab (up half), tab (down half), free …
    let plan = match &p.tabs {
        Some(t) => Some(tab_pieces(path, t, r, bottom, top)?),
        None => None,
    };
    // 19 (JAK 05.12.: jede Ebene fuhr Rampenrunde + Runde): each level ramps only as long as
    // the ramp angle needs, then goes round once from the ramp's end; the next level starts
    // there.
    let triangular = p.tabs.as_ref().is_some_and(|t| t.triangular);
    let mut cur: Vec<(Path2, Piece)> = match &plan {
        Some((pieces, _)) => pieces.clone(),
        None => vec![(path.clone(), Piece::Free)],
    };
    for z in levels(top, bottom, stepdown) {
        let tab_z = match &plan {
            Some((_, tz)) if z < tz - 1e-9 => *tz,
            _ => f64::NEG_INFINITY,
        };
        cur = level_lap(tp, &cur, z_prev, z, tab_z, p.ramp_angle, feed, plunge, triangular)?;
        z_prev = z;
    }
    // Straight up where the tool stands.
    let end = cur.first().map_or(start, |(q, _)| q.start);
    tp.rapid(at(end, s.clearance));
    Ok(())
}

/// 17: what a 2D operation gets from its tab „Verbindung“: the settings and the stock before
/// it (to see where a lead arc is free).
pub struct Links<'a> {
    pub linking: &'a Linking,
    pub rest: Option<&'a Rest>,
}

/// 17: the contour with leads and the ramp type of its „Verbindung“.
///
/// Every level: if the lead-in arc is free (the stock there is gone already – beside the stock
/// or cleared by an operation before), down beside the wall in the air and in on the arc; else
/// (as before 17) down the ramp along the path from the level above. Rampentyp „Eintauchen“:
/// straight down at the arc's start (or the path's), as Fusion does, with a warning where that
/// is in material. At the end of a level that is followed by a lead-in, and at the last level:
/// out on the lead-out arc where it is free, else on along the path and up (no mark where the
/// tool lifts off).
#[allow(clippy::too_many_arguments)]
fn contour_linked(
    s: &Setup,
    path: &Path2,
    ccw: bool,
    side: Side,
    r: f64,
    top: f64,
    bottom: f64,
    stepdown: f64,
    ramp: f64,
    feed: f64,
    plunge: f64,
    lk: &Links,
    tabs: Option<&crate::program::Tabs>,
    warnings: &mut Vec<String>,
) -> Result<Toolpath, String> {
    let l = lk.linking;
    let (lin, lout) = (&l.lead_in, l.out());
    let plunge_mode = l.ramp == Some(RampKind::Plunge);
    // Mit Haltestegen bleibt der Anfang in der Mitte der größten Lücke zwischen zwei Stegen.
    let path = if (lin.on || lout.on) && tabs.is_none() { start_on_longest_line(path) } else { path.clone() };
    // 22: Haltestege – die Bahn in Stücke (frei, Steg hoch, Steg runter …), ab `tab_top` darunter.
    let (plan, tab_top) = match tabs {
        Some(t) => {
            let (pieces, tz) = tab_pieces(&path, t, r, bottom, top)?;
            (Some(pieces), tz)
        }
        None => (None, f64::NEG_INFINITY),
    };
    let triangular = tabs.is_some_and(|t| t.triangular);
    let tab_z = |z: f64| if z < tab_top - 1e-9 { tab_top } else { f64::NEG_INFINITY };
    let s0 = path.start;
    // The lead goes to the side away from the wall: outside a part (and on the line) away
    // from it, inside a hole into it.
    let left = match side {
        Side::Inside => ccw,
        Side::Outside | Side::On => !ccw,
    };
    let (t_in, t_out) = (start_tangent(&path), end_tangent(&path));
    let band = path.polyline_step(0.5);
    let zs = levels(top, bottom, stepdown);
    // 25: die Mitte des Fräsers darf beim Ein- und Ausfahren nie über die Bahn hinaus zur Wand hin –
    // sonst schneidet der Bogen ins Teil (Loch nur wenig größer als zwei Fräserradien).
    let wall_side = path.is_closed().then(|| {
        let fine = path.polyline_step(0.1);
        let inside = side == Side::Inside;
        move |q: P2| fine.contains(q) == inside || fine.distance(q) <= 0.005
    });
    let off_wall = |lp: &crate::linking::LeadPath| wall_side.as_ref().is_none_or(|ok| lp.pts.iter().all(|q| ok([q[0], q[1]])));
    // 25: Haltestege – ein Bogen (oder das Ausfahren entlang der Bahn) nur im freien Stück am
    // Bahnanfang, nie durch einen Steg.
    let total = path.length();
    let ends = plan.as_ref().map(|p| (p.first().map_or(0.0, |x| x.0.length()), p.last().map_or(0.0, |x| x.0.length())));
    let off_tabs = |lp: &crate::linking::LeadPath| {
        ends.is_none_or(|(a, b)| {
            lp.pts.iter().filter(|q| q[2] < tab_top - 1e-9).all(|q| {
                let u = param_of(&path, [q[0], q[1]]);
                u <= a || u >= total - b
            })
        })
    };
    let fits = |lp: &crate::linking::LeadPath| off_wall(lp) && off_tabs(lp);
    let free_in = |z: f64| {
        let lp = lead_in(lin, s0, t_in, left, z, feed);
        lin.on && fits(&lp) && lk.rest.is_some_and(|rest| lead_free(rest, &lp, r, &band, true))
    };
    let free_out = |z: f64| {
        let lp = lead_out(lout, s0, t_out, left, z, feed);
        lout.on && fits(&lp) && lk.rest.is_some_and(|rest| lead_free(rest, &lp, r, &band, false))
    };
    let in_material = |p: P2, z: f64| lk.rest.is_some_and(|rest| !rest.free([p[0], p[1], s.retract], [p[0], p[1], z], r, -0.02));
    let mut tp = Toolpath::default();
    tp.rapid(at(s0, s.clearance));
    // Where the tool is after a level: on the path's start at that level (ramp on from there)
    // or off it (lead-out, exit) – then the next level comes in from above.
    let mut on_start: Option<f64> = None;
    let mut plunged_in_material = false;
    // 19: the path as the tool stands on it (it starts where the tool is).
    let whole = plan.clone().unwrap_or_else(|| vec![(path.clone(), Piece::Free)]);
    let mut cur = whole.clone();
    // Einmal rundum auf Höhe z (über die Stege), von der Bahnanfang aus.
    let lap = |tp: &mut Toolpath, z: f64| {
        let mut cz = z;
        for (piece, kind) in &whole {
            draw_piece(tp, piece, *kind, z, z, &mut cz, tab_z(z), feed, plunge, triangular);
        }
    };
    for (k, &z) in zs.iter().enumerate() {
        let lead_here = lin.on && ((plunge_mode && fits(&lead_in(lin, s0, t_in, left, z, feed))) || free_in(z));
        if lead_here {
            let lp = lead_in(lin, s0, t_in, left, z, feed);
            if plunge_mode && in_material([lp.start[0], lp.start[1]], lp.start[2]) {
                plunged_in_material = true;
            }
            tp.rapid([lp.start[0], lp.start[1], s.retract]);
            tp.line(lp.start, plunge);
            tp.moves.extend(lp.moves);
            lap(&mut tp, z);
            cur = whole.clone();
        } else if plunge_mode {
            if in_material(s0, z) {
                plunged_in_material = true;
            }
            tp.rapid(at(s0, s.retract));
            tp.line(at(s0, z), plunge);
            lap(&mut tp, z);
            cur = whole.clone();
        } else {
            let from = match on_start {
                Some(zp) => zp,
                None => {
                    cur = whole.clone();
                    // First ramp of the operation from the Rampen-Sicherheitshöhe (in the air
                    // above the top), later ones from the level above (cleared).
                    let z0 = if k == 0 { (top + l.ramp_clearance).min(s.retract) } else { zs[k - 1] };
                    tp.rapid(at(s0, s.retract));
                    tp.line(at(s0, z0), plunge);
                    z0
                }
            };
            // 19: ramp only as long as the angle needs, then once round from its end.
            cur = level_lap(&mut tp, &cur, from, z, tab_z(z), ramp, feed, plunge, triangular)?;
        }
        let last = k + 1 == zs.len();
        let next_lead = !last && lin.on && (plunge_mode || free_in(zs[k + 1]));
        if last || next_lead || plunge_mode {
            // Leads and the exit start at the path's start: on there (cut already).
            let mut cz = tp.last_point().map_or(z, |q| q[2]);
            for (piece, kind) in &cur {
                if geom2d::dist(tp.last_point().map_or(s0, |q| [q[0], q[1]]), s0) < 1e-6 {
                    break;
                }
                draw_piece(&mut tp, piece, *kind, z, z, &mut cz, tab_z(z), feed, plunge, triangular);
            }
            cur = whole.clone();
            if lout.on && ((plunge_mode && fits(&lead_out(lout, s0, t_out, left, z, feed))) || free_out(z)) {
                tp.moves.extend(lead_out(lout, s0, t_out, left, z, feed).moves);
            } else if lout.on {
                // Not free: on along the path (cut already) and up, a lead's length.
                let mut len = (lout.radius * lout.sweep.to_radians() + lout.linear).max(r);
                if let Some((a, _)) = ends.filter(|_| z < tab_top - 1e-9) {
                    len = len.min(a);
                }
                if len > 1e-3 {
                    exit_along(&mut tp, &path, z, len, (len * 0.5).min(s.retract - z), feed);
                }
            }
            let e = tp.last_point().unwrap_or(at(s0, z));
            tp.rapid([e[0], e[1], s.retract]);
            on_start = None;
        } else {
            on_start = Some(z);
        }
    }
    let e = tp.last_point().unwrap_or(at(s0, s.retract));
    tp.rapid([e[0], e[1], s.clearance]);
    if plunged_in_material {
        warnings.push("Rampentyp „Eintauchen“: das Werkzeug taucht senkrecht ins Material ein – nur mit über Mitte schneidendem Fräser".into());
    }
    Ok(tp)
}

fn fmt_mm(x: f64) -> String {
    let s = format!("{x:.2}");
    s.trim_end_matches('0').trim_end_matches('.').replace('.', ",")
}

/// Which part of a contour a piece is (6c+).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
    Free,
    /// First half of a tab: the tool goes up onto it.
    Up,
    /// Second half: the tool comes down behind it.
    Down,
}

/// 6c+: tabs placed „Nach Abstand“ along the tool path: `n` = path length ÷ spacing (rounded
/// up), centred in equal gaps so the path's start (where it ramps in) lies between two tabs.
/// Each tab is the web width plus the tool diameter long on the tool path, so the web left
/// standing is `width` wide. Returns the pieces and the Z of the tab top.
pub fn tab_pieces(path: &Path2, t: &Tabs, r: f64, bottom: f64, top: f64) -> Result<(Vec<(Path2, Piece)>, f64), String> {
    const W: &str = "2D-Kontur";
    let by_points = !t.points.is_empty();
    if !(t.width > 0.0 && t.height > 0.0 && (by_points || t.spacing > 0.0)) || !t.width.is_finite() || !t.height.is_finite() || !(by_points || t.spacing.is_finite()) {
        return Err(format!("{W}: Haltestege brauchen Breite, Höhe und Abstand größer als 0"));
    }
    let tab_z = bottom + t.height;
    if tab_z >= top - 1e-9 {
        return Err(format!("{W}: Haltesteghöhe {} mm ist nicht kleiner als die Tiefe {} mm. Haltesteghöhe kleiner machen.", fmt_mm(t.height), fmt_mm(top - bottom)));
    }
    let l = path.length();
    let half = t.width / 2.0 + r;
    let centres: Vec<f64> = if by_points {
        // Stufe B: „An Punkten“ – je Punkt die nächste Stelle der Bahn.
        let mut c: Vec<f64> = t.points.iter().map(|&q| param_of(path, q)).collect();
        c.sort_by(f64::total_cmp);
        for (i, w) in c.windows(2).enumerate() {
            if w[1] - w[0] < 2.0 * half + 0.5 {
                return Err(format!("{W}: Haltesteg {} und {} liegen zu nah beieinander (Bahn {} mm, nötig mindestens {} mm). Einen Punkt weiter weg setzen oder Haltestege schmaler machen.", i + 1, i + 2, fmt_mm(w[1] - w[0]), fmt_mm(2.0 * half + 0.5)));
            }
        }
        if c.len() > 1 && l - c[c.len() - 1] + c[0] < 2.0 * half + 0.5 {
            return Err(format!("{W}: der erste und der letzte Haltesteg liegen zu nah beieinander. Einen Punkt weiter weg setzen."));
        }
        if c.iter().any(|&x| x - half < 1e-3 || x + half > l - 1e-3) {
            return Err(format!("{W}: ein Haltesteg liegt über dem Einfahrpunkt der Bahn – Punkte etwas verschieben"));
        }
        c
    } else {
        let n = (l / t.spacing - 1e-9).ceil().max(1.0) as usize;
        let gap = l / n as f64;
        if 2.0 * half >= gap * 0.8 {
            return Err(format!("{W}: {n} Haltestege passen nicht auf die Kontur ({} mm). Haltestegabstand größer oder Haltestege schmaler machen.", fmt_mm(l)));
        }
        (0..n).map(|i| (i as f64 + 0.5) * gap).collect()
    };
    let n = centres.len();
    let mut cuts = Vec::with_capacity(3 * n);
    for &c in &centres {
        cuts.extend([c - half, c, c + half]);
    }
    let parts = path.split(&cuts);
    if parts.len() != 3 * n + 1 {
        return Err(format!("{W}: Haltestege konnten nicht auf die Kontur gelegt werden"));
    }
    let pieces = parts
        .into_iter()
        .enumerate()
        .map(|(i, p)| {
            let k = match i % 3 {
                1 => Piece::Up,
                2 => Piece::Down,
                _ => Piece::Free,
            };
            (p, k)
        })
        .collect();
    Ok((pieces, tab_z))
}

/// Stufe B: arc length along `path` of the point nearest to `q`.
pub fn param_of(path: &Path2, q: P2) -> f64 {
    let mut best = (f64::INFINITY, 0.0);
    let mut done = 0.0;
    let mut at = path.start;
    for s in &path.segs {
        let (d, along, l) = match *s {
            geom2d::Seg::Line { to } => {
                let (vx, vy) = (to[0] - at[0], to[1] - at[1]);
                let l = vx.hypot(vy);
                let k = if l > 1e-12 { (((q[0] - at[0]) * vx + (q[1] - at[1]) * vy) / (l * l)).clamp(0.0, 1.0) } else { 0.0 };
                let p = [at[0] + vx * k, at[1] + vy * k];
                (geom2d::dist(p, q), k * l, l)
            }
            geom2d::Seg::Arc { to, center, cw } => {
                let r = geom2d::dist(at, center);
                let total = geom2d::sweep(at, to, center, cw);
                let a0 = (at[1] - center[1]).atan2(at[0] - center[0]);
                let aq = (q[1] - center[1]).atan2(q[0] - center[0]);
                let mut k = if cw { a0 - aq } else { aq - a0 };
                k = k.rem_euclid(std::f64::consts::TAU);
                // Outside the arc: the nearer end.
                let k = if k <= total {
                    k
                } else if (std::f64::consts::TAU - k) < (k - total) {
                    0.0
                } else {
                    total
                };
                let ang = if cw { a0 - k } else { a0 + k };
                let p = [center[0] + r * ang.cos(), center[1] + r * ang.sin()];
                (geom2d::dist(p, q), r * k, r * total)
            }
        };
        if d < best.0 {
            best = (d, done + along);
        }
        done += l;
        at = s.to();
    }
    best.1
}

/// Stufe B: the closed `path` starting in the middle of the largest gap between the tabs at
/// `points` (same shape and direction).
fn start_between_tabs(path: &Path2, points: &[[f64; 2]]) -> Path2 {
    let l = path.length();
    let mut c: Vec<f64> = points.iter().map(|&q| param_of(path, q)).collect();
    c.sort_by(f64::total_cmp);
    let mut best = (l - c[c.len() - 1] + c[0], (c[c.len() - 1] + (l - c[c.len() - 1] + c[0]) / 2.0) % l);
    for w in c.windows(2) {
        if w[1] - w[0] > best.0 {
            best = (w[1] - w[0], (w[0] + w[1]) / 2.0);
        }
    }
    let m = best.1;
    if m < 1e-3 || m > l - 1e-3 {
        return path.clone();
    }
    let parts = path.split(&[m]);
    if parts.len() != 2 {
        return path.clone();
    }
    let mut segs = parts[1].segs.clone();
    segs.extend(parts[0].segs.iter().cloned());
    Path2 { start: parts[1].start, segs }
}

/// Follows `piece` going from `z0` to `z1` evenly along its length.
fn follow_sloped(tp: &mut Toolpath, piece: &Path2, z0: f64, z1: f64, feed: f64) {
    let lens = piece.seg_lengths();
    let total: f64 = lens.iter().sum::<f64>().max(1e-12);
    let mut done = 0.0;
    for (s, l) in piece.segs.iter().zip(&lens) {
        done += l;
        let z = z0 + (z1 - z0) * (done / total).min(1.0);
        match *s {
            geom2d::Seg::Line { to } => tp.line([to[0], to[1], z], feed),
            geom2d::Seg::Arc { to, center, cw } => tp.arc([to[0], to[1], z], center, cw, feed),
        }
    }
}

/// 19: the closed path's pieces cut at arc length `at` (from the first piece's start): the
/// pieces before the cut and from it on. A cut inside a tab moves on to the tab's end (a tab's
/// halves belong together).
fn cut_pieces(pieces: &[(Path2, Piece)], at: f64) -> (Vec<(Path2, Piece)>, Vec<(Path2, Piece)>) {
    let mut acc = 0.0;
    let split_at = |i: usize| (pieces[..i].to_vec(), pieces[i..].to_vec());
    for (i, (p, kind)) in pieces.iter().enumerate() {
        let l = p.length();
        if at <= acc + 1e-6 {
            return split_at(i);
        }
        if at < acc + l - 1e-6 {
            return match kind {
                Piece::Free => {
                    let parts = p.split(&[at - acc]);
                    if parts.len() == 2 {
                        let mut head = pieces[..i].to_vec();
                        head.push((parts[0].clone(), Piece::Free));
                        let mut tail = vec![(parts[1].clone(), Piece::Free)];
                        tail.extend_from_slice(&pieces[i + 1..]);
                        (head, tail)
                    } else {
                        split_at(i + 1)
                    }
                }
                Piece::Up => split_at((i + 2).min(pieces.len())),
                Piece::Down => split_at(i + 1),
            };
        }
        acc += l;
    }
    split_at(pieces.len())
}

/// 19: one level of a contour (6c+ with Haltestege, 17 without): down from `z_from` to `z_to`
/// along the closed pieces only as long as the ramp angle needs (whole laps first if one is too
/// short; over a tab never below `tab_z`), then once round at `z_to` from where the ramp ended –
/// one lap per level and the ramp, instead of a ramp lap and a lap (JAK 05.12.). The tool
/// stands at the first piece's start at `z_from`; returns the pieces starting where it stands
/// at the end (the ramp's end, at `z_to`). `tab_z` = −∞: no tabs at this level.
#[allow(clippy::too_many_arguments)]
fn level_lap(tp: &mut Toolpath, pieces: &[(Path2, Piece)], z_from: f64, z_to: f64, tab_z: f64, ramp: f64, feed: f64, plunge: f64, triangular: bool) -> Result<Vec<(Path2, Piece)>, String> {
    let total: f64 = pieces.iter().map(|(p, _)| p.length()).sum();
    let depth = (z_from - z_to).max(0.0);
    let ramp_len = if depth > 1e-9 { depth / ramp_slope(ramp)? } else { 0.0 };
    if total < 1e-6 {
        if let Some((p, _)) = pieces.first() {
            tp.line([p.start[0], p.start[1], z_to], plunge);
        }
        return Ok(pieces.to_vec());
    }
    let full = (ramp_len / total + 1e-9).floor();
    if full > MAX_RAMP_PASSES as f64 {
        return Err(format!("Rampe bräuchte über {MAX_RAMP_PASSES} Umläufe, Rampenwinkel größer wählen"));
    }
    let (head, tail) = cut_pieces(pieces, ramp_len - full * total);
    let z_at = |s: f64| if ramp_len > 1e-12 { (z_from - depth * s / ramp_len).max(z_to) } else { z_to };
    // The ramp: whole laps, then up to the cut; then round at z_to from the cut to the cut.
    let ramp_seq = (0..full as usize).flat_map(|_| pieces.iter()).chain(head.iter());
    let mut cur = z_from;
    let mut done = 0.0;
    for (piece, kind) in ramp_seq {
        let l = piece.length();
        let (a, b) = (z_at(done), z_at(done + l));
        done += l;
        draw_piece(tp, piece, *kind, a, b, &mut cur, tab_z, feed, plunge, triangular);
    }
    let mut rot = tail;
    rot.extend(head);
    for (piece, kind) in &rot {
        draw_piece(tp, piece, *kind, z_to, z_to, &mut cur, tab_z, feed, plunge, triangular);
    }
    Ok(rot)
}

/// 6c+: one piece of a contour level going from `lin0` to `lin1` (where there is no tab); over a
/// tab never below `tab_z`. `cur` is the tool's height before and after.
#[allow(clippy::too_many_arguments)]
fn draw_piece(tp: &mut Toolpath, piece: &Path2, kind: Piece, lin0: f64, lin1: f64, cur: &mut f64, tab_z: f64, feed: f64, plunge: f64, triangular: bool) {
    let start = piece.start;
    match (kind, triangular) {
        (Piece::Free, _) => {
            if *cur > lin0 + 1e-9 {
                tp.line([start[0], start[1], lin0], plunge);
            }
            follow_sloped(tp, piece, lin0, lin1, feed);
            *cur = lin1;
        }
        (Piece::Up, false) => {
            if *cur < tab_z - 1e-9 {
                tp.line([start[0], start[1], tab_z], feed);
            }
            follow_sloped(tp, piece, lin0.max(tab_z), lin1.max(tab_z), feed);
            *cur = lin1.max(tab_z);
        }
        (Piece::Up, true) => {
            follow_sloped(tp, piece, *cur, lin1.max(tab_z), feed);
            *cur = lin1.max(tab_z);
        }
        (Piece::Down, false) => {
            follow_sloped(tp, piece, *cur, lin1.max(tab_z), feed);
            *cur = lin1.max(tab_z);
        }
        (Piece::Down, true) => {
            follow_sloped(tp, piece, *cur, lin1, feed);
            *cur = lin1;
        }
    }
}

/// Largest inward offset of the tool centre path before an analytic shape vanishes.
fn inset(shape: &Shape) -> Option<f64> {
    match shape {
        Shape::Circle { diameter, .. } => Some(diameter / 2.0),
        Shape::Rect { min, max, .. } => Some(((max[0] - min[0]) / 2.0).min((max[1] - min[1]) / 2.0)),
        Shape::Slot { width, .. } => Some(width / 2.0),
        Shape::Polygon { .. } => None,
    }
}

/// `2D-Tasche`: clears the inside of a shape down to the depth.
///
/// Circle, rectangle and slot: rings from the middle outwards (`Versatzschruppen`), entering
/// down a ramp on the innermost ring. Polygon: lines along X (`Zeilen`), entering with a
/// zig-zag ramp, and a ring along the wall at every level.
pub fn pocket(s: &Setup, tool: &Tool, p: &PocketParams, feed: f64, plunge: f64, tool_stepdown: f64, tool_stepover: f64, links: Option<&Links>) -> Result<Out, String> {
    const W: &str = "2D-Tasche";
    let (top, bottom) = depth_range(s, p.top, p.depth, W)?;
    let stepdown = stepdown_of(p.stepdown, tool_stepdown, W)?;
    let a = stock_to_leave(p.stock_to_leave, W)?;
    let frac = p.stepover.unwrap_or(tool_stepover);
    let sharp_corners = matches!(p.shape, Shape::Polygon { .. } | Shape::Rect { .. });
    // With sharp-cornered rings the corners are covered only up to a stepover of √2 · r.
    let max_frac = if sharp_corners { 0.65 } else { 0.9 };
    if !frac.is_finite() || frac < 0.05 || frac > max_frac {
        return Err(format!("{W}: seitliche Zustellung muss zwischen 5 % und {:.0} % liegen", max_frac * 100.0));
    }
    let r = tool.radius();
    let so = frac * tool.diameter;
    let mut warnings = Vec::new();
    if let Shape::Rect { corner_radius, .. } = p.shape
        && corner_radius < r + a - 1e-9
    {
        warnings.push(format!("Ecken der Tasche bekommen den Radius {:.2} mm (Werkzeugradius + Aufmaß)", r + a));
    }
    let too_small = || format!("{W}: Werkzeug Ø{:.1} passt nicht in die Tasche (Nut oder kleineres Werkzeug verwenden)", tool.diameter);
    let tp = match inset(&p.shape) {
        Some(h) => {
            // Tool centre rings: from the wall (inset m0) to the middle.
            let m0 = h - r - a;
            if m0 <= 1e-6 {
                return Err(too_small());
            }
            let m_in = m0.min(0.5 * r);
            let n = ((m0 - m_in) / so - 1e-9).ceil().max(0.0) as usize;
            let mut rings: Vec<Path2> = Vec::with_capacity(n + 1);
            for i in (0..=n).rev() {
                let t = if n == 0 { 0.0 } else { (m0 - m_in) * i as f64 / n as f64 };
                let ring = p.shape.offset(-(r + a + t))?.ok_or_else(too_small)?;
                rings.push(ring);
            }
            rings_pocket(s, &rings, top, bottom, stepdown, p.ramp_angle, feed, plunge, r, links, &mut warnings)?
        }
        None => {
            let boundary = p.shape.offset(-(r + a)).map_err(|e| format!("{W}: {e}"))?.ok_or_else(too_small)?;
            lines_pocket(s, &boundary, so, top, bottom, stepdown, p.ramp_angle, feed, plunge, r, links, &mut warnings)?
        }
    };
    Ok(Out { toolpath: tp, warnings })
}

/// Rings from the inside out (`rings[0]` innermost), each starting where the link from the
/// previous one arrives.
#[allow(clippy::too_many_arguments)]
fn rings_pocket(
    s: &Setup,
    rings: &[Path2],
    top: f64,
    bottom: f64,
    stepdown: f64,
    ramp: f64,
    feed: f64,
    plunge: f64,
    r: f64,
    links: Option<&Links>,
    warnings: &mut Vec<String>,
) -> Result<Toolpath, String> {
    let Some(inner) = rings.first() else {
        return Err("2D-Tasche: keine Bahn berechnet".into());
    };
    let l = links.map(|k| k.linking);
    let plunge_mode = l.is_some_and(|l| l.ramp == Some(RampKind::Plunge));
    let mut tp = Toolpath::default();
    let start = inner.start;
    tp.rapid(at(start, s.clearance));
    let mut z_prev = l.map_or(top, |l| (top + l.ramp_clearance).min(s.retract));
    // 17: the wall ring (the last) on lead arcs from the cleared inside.
    let wall = (rings.len() >= 2).then(|| &rings[rings.len() - 1]);
    let leads = wall.and_then(|w| wall_leads(w, l, r, feed));
    for z in levels(top, bottom, stepdown) {
        // Down in air (first level) or in the level above, already cleared.
        tp.rapid(at(start, s.retract));
        if plunge_mode {
            tp.line(at(start, z), plunge);
        } else {
            tp.line(at(start, z_prev), plunge);
            ramp_closed(&mut tp, inner, z_prev, z, ramp, feed)?;
        }
        follow(&mut tp, inner, z, feed);
        let n = rings.len();
        for (i, ring) in rings[1..].iter().enumerate() {
            let is_wall = i + 2 == n;
            match (&leads, is_wall) {
                (Some((li, lo)), true) => {
                    let lp = lead_in(li, ring.start, start_tangent(ring), true_left(ring), z, feed);
                    tp.line(lp.start, feed);
                    tp.moves.extend(lp.moves);
                    follow(&mut tp, ring, z, feed);
                    if let Some(lo) = lo {
                        tp.moves.extend(lead_out(lo, ring.start, end_tangent(ring), true_left(ring), z, feed).moves);
                    }
                }
                _ => {
                    tp.line(at(ring.start, z), feed);
                    follow(&mut tp, ring, z, feed);
                }
            }
        }
        let end = tp.last_point().unwrap_or(at(start, z));
        tp.rapid([end[0], end[1], s.retract]);
        z_prev = z;
    }
    let end = tp.last_point().unwrap_or(at(start, s.retract));
    tp.rapid([end[0], end[1], s.clearance]);
    if plunge_mode {
        warnings.push("Rampentyp „Eintauchen“: das Werkzeug taucht senkrecht ins Material ein – nur mit über Mitte schneidendem Fräser".into());
    }
    Ok(tp)
}

/// Counter-clockwise (inside on the left)?
fn true_left(path: &Path2) -> bool {
    let pts = path.polyline_step(1.0).pts;
    let n = pts.len();
    let a: f64 = (0..n).map(|i| pts[i][0] * pts[(i + 1) % n][1] - pts[(i + 1) % n][0] * pts[i][1]).sum();
    a > 0.0
}

/// 17: the lead-in and lead-out (if any) of a pocket's wall ring that stay inside it – there
/// the pocket is cleared at the level before the wall pass – with the lead-in's start at least
/// a tool radius inside (so coming down to it cuts nothing of the wall). `None`: no lead-in fits
/// (the wall is then entered as before).
fn wall_leads(wall: &Path2, l: Option<&Linking>, r: f64, feed: f64) -> Option<(crate::linking::Lead, Option<crate::linking::Lead>)> {
    let l = l?;
    if !l.lead_in.on {
        return None;
    }
    let poly = wall.polyline_step(0.25);
    let left = true_left(wall);
    let inside = |pts: &[[f64; 3]]| pts.iter().all(|q| poly.contains([q[0], q[1]]));
    let li = lead_in(&l.lead_in, wall.start, start_tangent(wall), left, 0.0, feed);
    if !inside(&li.pts) || poly.distance([li.start[0], li.start[1]]) < r - 0.05 {
        return None;
    }
    let lo = l.out();
    let out_ok = lo.on && inside(&lead_out(lo, wall.start, end_tangent(wall), left, 0.0, feed).pts);
    Some((l.lead_in.clone(), out_ok.then(|| lo.clone())))
}

/// One cut along X at height `y` from `x0` to `x1` (tool centre), part of a polygon pocket.
#[derive(Clone, Copy, Debug)]
struct Span {
    y: f64,
    x0: f64,
    x1: f64,
    line: usize,
}

#[allow(clippy::too_many_arguments)]
fn lines_pocket(
    s: &Setup,
    boundary: &Path2,
    so: f64,
    top: f64,
    bottom: f64,
    stepdown: f64,
    ramp: f64,
    feed: f64,
    plunge: f64,
    r: f64,
    links: Option<&Links>,
    warnings: &mut Vec<String>,
) -> Result<Toolpath, String> {
    let l = links.map(|k| k.linking);
    let plunge_mode = l.is_some_and(|l| l.ramp == Some(RampKind::Plunge));
    // 17: with leads the wall starts in the middle of its longest straight piece.
    let moved;
    let boundary = if l.is_some_and(|l| l.lead_in.on) {
        moved = start_on_longest_line(boundary);
        &moved
    } else {
        boundary
    };
    let leads = wall_leads(boundary, l, r, feed);
    let (lo, hi) = boundary.bounds();
    let n = ((hi[1] - lo[1]) / so - 1e-9).ceil().max(1.0) as usize;
    let mut spans = Vec::new();
    for k in 1..n {
        let y = lo[1] + (hi[1] - lo[1]) * k as f64 / n as f64;
        let xs = boundary.crossings_at(y);
        for &[x0, x1] in xs.as_chunks::<2>().0 {
            if x1 - x0 > 1e-6 {
                spans.push(Span { y, x0, x1, line: k });
            }
        }
    }
    let region = boundary.polyline();
    let mut tp = Toolpath::default();
    let ring_start = boundary.start;
    let first = spans.first().map(|sp| [sp.x0, sp.y]).unwrap_or(ring_start);
    tp.rapid(at(first, s.clearance));
    let mut z_prev = l.map_or(top, |l| (top + l.ramp_clearance).min(s.retract));
    let mut plunged_short = false;
    for z in levels(top, bottom, stepdown) {
        let mut done = vec![false; spans.len()];
        while let Some(i) = done.iter().position(|d| !d) {
            // A new chain: down in the cleared level above, ramp into this level on the span.
            let sp = spans[i];
            let (a, b) = ([sp.x0, sp.y], [sp.x1, sp.y]);
            tp.rapid(at(a, s.retract));
            let mut here = if plunge_mode {
                // 17: Rampentyp „Eintauchen“.
                tp.line(at(a, z), plunge);
                a
            } else {
                tp.line(at(a, z_prev), plunge);
                if b[0] - a[0] < 1e-3 {
                    plunged_short = true;
                }
                let end = ramp_line(&mut tp, a, b, z_prev, z, ramp, feed)?;
                if end == a { b } else { a }
            };
            tp.line(at(here, z), feed);
            done[i] = true;
            let mut cur = i;
            // Zig-zag on to the next line while the link stays inside the pocket.
            loop {
                let c = spans[cur];
                let next = spans.iter().enumerate().filter(|(j, n)| !done[*j] && n.line == c.line + 1).find_map(|(j, n)| {
                    let ends = [[n.x0, n.y], [n.x1, n.y]];
                    let near = if geom2d::dist(here, ends[0]) <= geom2d::dist(here, ends[1]) { 0 } else { 1 };
                    let e = ends[near];
                    let inside = (0..=10).all(|t| {
                        let t = t as f64 / 10.0;
                        region.contains([here[0] + (e[0] - here[0]) * t, here[1] + (e[1] - here[1]) * t])
                    });
                    (inside && (e[0] - here[0]).abs() <= 2.0 * so).then_some((j, e, ends[1 - near]))
                });
                let Some((j, e, other)) = next else { break };
                tp.line(at(e, z), feed);
                tp.line(at(other, z), feed);
                here = other;
                done[j] = true;
                cur = j;
            }
            tp.rapid(at(here, s.retract));
        }
        match &leads {
            // 17: the wall on a lead arc from the cleared inside (down there through the cleared
            // pocket), out on one.
            Some((li, lo)) => {
                let left = true_left(boundary);
                let lp = lead_in(li, ring_start, start_tangent(boundary), left, z, feed);
                tp.rapid([lp.start[0], lp.start[1], s.retract]);
                tp.line(lp.start, plunge);
                tp.moves.extend(lp.moves);
                follow(&mut tp, boundary, z, feed);
                if let Some(lo) = lo {
                    tp.moves.extend(lead_out(lo, ring_start, end_tangent(boundary), left, z, feed).moves);
                }
            }
            // The wall: ramp down along the ring from the level above, then one lap.
            None => {
                tp.rapid(at(ring_start, s.retract));
                tp.line(at(ring_start, z_prev), plunge);
                ramp_closed(&mut tp, boundary, z_prev, z, ramp, feed)?;
                follow(&mut tp, boundary, z, feed);
            }
        }
        let e = tp.last_point().unwrap_or(at(ring_start, z));
        tp.rapid([e[0], e[1], s.retract]);
        z_prev = z;
    }
    let e = tp.last_point().unwrap_or(at(ring_start, s.retract));
    tp.rapid([e[0], e[1], s.clearance]);
    if plunged_short {
        warnings.push("2D-Tasche: an sehr kurzen Stellen taucht das Werkzeug senkrecht ein (Fräser muss über Mitte schneiden)".into());
    }
    if plunge_mode {
        warnings.push("Rampentyp „Eintauchen“: das Werkzeug taucht senkrecht ins Material ein – nur mit über Mitte schneidendem Fräser".into());
    }
    Ok(tp)
}

/// `Nut`: a slot as wide as the tool along the line `a`–`b`, zig-zagging down level by level.
pub fn slot(s: &Setup, tool: &Tool, p: &SlotParams, feed: f64, plunge: f64, tool_stepdown: f64) -> Result<Out, String> {
    const W: &str = "Nut";
    let (top, bottom) = depth_range(s, p.top, p.depth, W)?;
    // Full width cutting: half the tool's stepdown unless given.
    let stepdown = stepdown_of(p.stepdown, tool_stepdown * 0.5, W)?;
    if [p.a, p.b].iter().flatten().any(|v| !v.is_finite()) {
        return Err(format!("{W}: ungültige Koordinate"));
    }
    let mut tp = Toolpath::default();
    tp.rapid(at(p.a, s.clearance));
    tp.rapid(at(p.a, s.retract));
    tp.line(at(p.a, top), plunge);
    let mut here = p.a;
    let mut z_prev = top;
    for z in levels(top, bottom, stepdown) {
        let other = if here == p.a { p.b } else { p.a };
        let end = ramp_line(&mut tp, here, other, z_prev, z, p.ramp_angle, feed)?;
        let far = if end == p.a { p.b } else { p.a };
        tp.line(at(far, z), feed);
        here = far;
        z_prev = z;
    }
    tp.rapid(at(here, s.clearance));
    let mut warnings = Vec::new();
    if geom2d::dist(p.a, p.b) < tool.diameter {
        warnings.push(format!("{W}: kürzer als der Werkzeugdurchmesser, die Rampe wird sehr steil gefahren"));
    }
    Ok(Out { toolpath: tp, warnings })
}

/// 25: so viel kleiner als der Fräserradius muss der Kreis der Mitte sein, damit in der Mitte
/// sicher nichts stehen bleibt (mm).
const CORE_FREE: f64 = 0.01;

/// `Bohrfräsen`: per hole a helix down at the hole's wall, a full circle at the bottom, back to
/// the middle and up.
pub fn bore(s: &Setup, tool: &Tool, p: &BoreParams, feed: f64, plunge: f64, tool_stepdown: f64) -> Result<Out, String> {
    const W: &str = "Bohrfräsen";
    if p.holes.is_empty() {
        return Err(format!("{W}: keine Bohrung ausgewählt"));
    }
    if !p.diameter.is_finite() || p.diameter <= 0.0 {
        return Err(format!("{W}: Bohrungsdurchmesser muss größer als 0 sein"));
    }
    let (top, bottom) = depth_range(s, p.top, p.depth, W)?;
    let a = stock_to_leave(p.stock_to_leave, W)?;
    let pitch = stepdown_of(p.pitch, tool_stepdown, W)?;
    let r = tool.radius();
    let rho = p.diameter / 2.0 - r - a;
    if rho < 0.05 {
        return Err(format!("{W}: Werkzeug Ø{:.1} ist für die Bohrung Ø{:.1} zu groß (Bohrer verwenden)", tool.diameter, p.diameter));
    }
    let mut warnings = Vec::new();
    if rho > r + 1e-9 {
        warnings.push(format!(
            "{W}: in der Mitte bleibt ein Kern Ø{:.2} mm stehen (fällt bei Durchgangsbohrungen heraus, sonst 2D-Tasche Kreis verwenden)",
            2.0 * (rho - r)
        ));
    }
    if p.holes.iter().flatten().any(|v| !v.is_finite()) {
        return Err(format!("{W}: ungültige Koordinate"));
    }
    let holes = super::drilling::nearest_order(&p.holes);
    let mut tp = Toolpath::default();
    tp.rapid(at([holes[0][0] + rho, holes[0][1]], s.clearance));
    for &c in &holes {
        let wall = [c[0] + rho, c[1]];
        tp.rapid(at(wall, s.retract));
        tp.line(at(wall, top), plunge);
        // Counter-clockwise inside a hole: climb milling. Two half turns per revolution.
        let turns = ((top - bottom) / pitch - 1e-9).ceil().max(1.0) as usize;
        let halves = 2 * turns;
        let opposite = [c[0] - rho, c[1]];
        for i in 1..=halves {
            let z = top - (top - bottom) * i as f64 / halves as f64;
            let to = if i % 2 == 1 { opposite } else { wall };
            tp.arc(at(to, z), c, false, feed);
        }
        tp.arc(at(opposite, bottom), c, false, feed);
        tp.arc(at(wall, bottom), c, false, feed);
        if rho > r - CORE_FREE {
            // 25: hier steht (oder stünde fast) ein Kern – nie quer hindurch zur Mitte. In der
            // geräumten Rinne weiter und dabei hoch, dann ist der Fräser von der Wand weg.
            let up = (0.5 * r).min(s.retract - bottom);
            tp.arc(at(opposite, bottom + up), c, false, feed);
            tp.rapid(at(opposite, s.retract));
        } else {
            tp.line(at(c, bottom), feed);
            tp.rapid(at(c, s.retract));
        }
    }
    let last = tp.last_point().unwrap_or([0.0, 0.0, s.retract]);
    tp.rapid([last[0], last[1], s.clearance]);
    Ok(Out { toolpath: tp, warnings })
}

/// `2D-Fase`: a chamfer along the top edge of a shape with a chamfer mill or countersink.
///
/// For a cone with half angle α, chamfer width w (measured flat) and tip offset e (how far
/// the tip goes below the chamfer, so the weak point is not used): the tip runs at
/// `top − w / tan α − e`, and the tool axis `e · tan α` off the edge (outside for an
/// outside edge, inside for a pocket or hole edge).
pub fn chamfer(s: &Setup, tool: &Tool, p: &ChamferParams, feed: f64, plunge: f64, links: Option<&Links>) -> Result<Out, String> {
    const W: &str = "2D-Fase";
    if !tool.kind.chamfers() {
        return Err(format!("{W}: braucht einen Fasenfräser oder Senker"));
    }
    let half = tool.tip_angle / 2.0;
    if !(5.0..=85.0).contains(&half) {
        return Err(format!("{W}: Spitzenwinkel {:.0}° des Werkzeugs ist nicht verwendbar", tool.tip_angle));
    }
    if !p.width.is_finite() || p.width <= 0.0 {
        return Err(format!("{W}: Fasenbreite muss größer als 0 sein"));
    }
    if !p.tip_offset.is_finite() || p.tip_offset < 0.0 {
        return Err(format!("{W}: Spitzenabstand darf nicht negativ sein"));
    }
    let tan = half.to_radians().tan();
    let top = p.top.unwrap_or(s.stock.top());
    let tip_z = top - p.width / tan - p.tip_offset;
    let side_off = p.tip_offset * tan;
    if p.width + side_off > tool.radius() + 1e-9 {
        return Err(format!(
            "{W}: Fase {:.2} mm plus Spitzenabstand braucht einen Kegel Ø{:.2}, das Werkzeug hat Ø{:.2}",
            p.width,
            2.0 * (p.width + side_off),
            tool.diameter
        ));
    }
    let d = match p.side {
        Side::Outside => side_off,
        Side::Inside => -side_off,
        Side::On => return Err(format!("{W}: Seite außen oder innen wählen")),
    };
    let path = p.shape.offset(d)?.ok_or_else(|| format!("{W}: Form zu klein"))?;
    let ccw = match p.side {
        Side::Outside => !p.climb,
        _ => p.climb,
    };
    let path = if ccw { path } else { path.reversed() };
    // 17 Teil 4: mit „Verbindung“ wie die 2D-Kontur – Ein-/Ausfahrbogen, wo frei, sonst die
    // Rampe entlang der Bahn; eine Ebene (die Fase).
    if let Some(lk) = links {
        let mut warnings = Vec::new();
        let side = if p.side == Side::Inside { Side::Inside } else { Side::Outside };
        let tp = contour_linked(s, &path, ccw, side, tool.radius(), top, tip_z, f64::INFINITY, p.ramp_angle, feed, plunge, lk, None, &mut warnings)?;
        return Ok(Out { toolpath: tp, warnings });
    }
    let mut tp = Toolpath::default();
    tp.rapid(at(path.start, s.clearance));
    tp.rapid(at(path.start, s.retract));
    tp.line(at(path.start, top), plunge);
    ramp_closed(&mut tp, &path, top, tip_z, p.ramp_angle, feed)?;
    follow(&mut tp, &path, tip_z, feed);
    tp.rapid(at(path.start, s.clearance));
    Ok(Out { toolpath: tp, warnings: Vec::new() })
}

/// Ein voller Kreis um `c` mit Radius `rho` auf Höhe `z`, Start und Ende bei `c + (rho, 0)`.
fn full_circle(tp: &mut Toolpath, c: P2, rho: f64, z: f64, cw: bool, feed: f64) {
    tp.arc(at([c[0] - rho, c[1]], z), c, cw, feed);
    tp.arc(at([c[0] + rho, c[1]], z), c, cw, feed);
}

/// 10: `Kreisförmig` – wie Fusion: runde Löcher (innen) oder Zapfen (außen) in ganzen Kreisen
/// auf Maß. Je Tiefenstufe:
/// - **Loch:** Helix auf dem kleinsten Kreis nach unten, dann Kreise nach außen bis zum Fertigmaß
///   (gegen den Uhrzeigersinn = Gleichlauf innen), zurück in die Mitte.
/// - **Zapfen:** Helix auf dem äußersten Ring (Rohteil-Ø) nach unten, dann Kreise nach innen
///   bis zum Fertigmaß (im Uhrzeigersinn = Gleichlauf außen), zurück auf den äußersten Ring.
pub fn circular(s: &Setup, tool: &Tool, p: &CircularParams, feed: f64, plunge: f64, tool_stepdown: f64, tool_stepover: f64) -> Result<Out, String> {
    const W: &str = "Kreisförmig";
    if p.holes.is_empty() {
        return Err(format!("{W}: keine Bohrung bzw. kein Zapfen ausgewählt"));
    }
    if p.holes.iter().flatten().any(|v| !v.is_finite()) {
        return Err(format!("{W}: ungültige Koordinate"));
    }
    if !p.diameter.is_finite() || p.diameter <= 0.0 {
        return Err(format!("{W}: Durchmesser muss größer als 0 sein"));
    }
    let (top, bottom) = depth_range(s, p.top, p.depth, W)?;
    let stepdown = stepdown_of(p.stepdown, tool_stepdown, W)?;
    let so = stepdown_of(p.stepover, tool_stepover.max(0.05), W)?.min(tool.diameter * 0.95);
    let a = stock_to_leave(p.stock_to_leave, W)?;
    let r = tool.radius();
    let mut warnings = Vec::new();
    let holes = super::drilling::nearest_order(&p.holes);
    let mut tp = Toolpath::default();
    if !p.boss {
        let end = p.diameter / 2.0 - r - a;
        if end < 0.05 {
            return Err(format!("{W}: Werkzeug Ø{:.1} ist für das Loch Ø{:.1} zu groß (kleineres Werkzeug oder Bohren)", tool.diameter, p.diameter));
        }
        let n = (end / so - 1e-9).ceil().max(1.0) as usize;
        let mut radii: Vec<f64> = (1..=n).map(|i| end * i as f64 / n as f64).collect();
        // 25: der erste Kreis darf nicht größer sein als der Fräserradius, sonst bleibt in der
        // Mitte ein Kern stehen (und der Fräser führe am Ende hindurch).
        let first = 0.9 * r;
        if radii[0] > first {
            let n = ((end - first) / so - 1e-9).ceil().max(1.0) as usize;
            radii = (0..=n).map(|i| first + (end - first) * i as f64 / n as f64).collect();
        }
        let r0 = radii[0];
        let cw = !p.climb;
        let tan = p.ramp_angle.clamp(0.5, 45.0).to_radians().tan();
        let per_turn = (std::f64::consts::TAU * r0 * tan).min(stepdown).max(0.02);
        for &c in &holes {
            tp.rapid(at([c[0] + r0, c[1]], s.clearance));
            tp.rapid(at([c[0] + r0, c[1]], s.retract));
            tp.line(at([c[0] + r0, c[1]], top), plunge);
            let mut z_prev = top;
            for z in super::levels(top, bottom, stepdown) {
                // Helix von z_prev nach z auf r0 (halbe Umdrehungen).
                let halves = (2.0 * (z_prev - z) / per_turn - 1e-9).ceil().max(1.0) as usize;
                for i in 1..=halves {
                    let zz = z_prev - (z_prev - z) * i as f64 / halves as f64;
                    let to = if i % 2 == 1 { [c[0] - r0, c[1]] } else { [c[0] + r0, c[1]] };
                    tp.arc(at(to, zz), c, cw, plunge.max(feed * 0.5));
                }
                if halves % 2 == 1 {
                    tp.arc(at([c[0] + r0, c[1]], z), c, cw, feed);
                }
                full_circle(&mut tp, c, r0, z, cw, feed);
                for &ri in &radii[1..] {
                    tp.line(at([c[0] + ri, c[1]], z), feed);
                    full_circle(&mut tp, c, ri, z, cw, feed);
                }
                // Für die nächste Stufe zurück auf den kleinsten Kreis (innen ist schon frei).
                tp.line(at([c[0] + r0, c[1]], z), feed);
                z_prev = z;
            }
            tp.line(at(c, bottom), feed);
            tp.rapid(at(c, s.retract));
        }
    } else {
        let end = p.diameter / 2.0 + r + a;
        let outer = p.outer.unwrap_or(p.diameter + 2.0 * tool.diameter);
        if outer <= p.diameter {
            return Err(format!("{W}: Rohteil-Ø {:.1} muss größer sein als der Zapfen-Ø {:.1}", outer, p.diameter));
        }
        // Außen anfangen: die Werkzeugkante steht auf dem Rohteil-Ø. Ringe nach innen bis zum Fertigmaß.
        let start = outer / 2.0 + r;
        let n = ((start - end) / so - 1e-9).ceil().max(1.0) as usize;
        let radii: Vec<f64> = (1..=n).map(|i| start - (start - end) * i as f64 / n as f64).collect();
        let r0 = radii[0];
        let cw = p.climb;
        let tan = p.ramp_angle.clamp(0.5, 45.0).to_radians().tan();
        let per_turn = (std::f64::consts::TAU * r0 * tan).min(stepdown).max(0.02);
        for &c in &holes {
            tp.rapid(at([c[0] + r0, c[1]], s.clearance));
            tp.rapid(at([c[0] + r0, c[1]], s.retract));
            tp.line(at([c[0] + r0, c[1]], top), plunge);
            let mut z_prev = top;
            for z in super::levels(top, bottom, stepdown) {
                // Wie beim Loch: auf dem äußersten Ring per Helix nach unten – nie senkrecht ins
                // Volle, auch wenn um den Zapfen noch Rohteil steht.
                let halves = (2.0 * (z_prev - z) / per_turn - 1e-9).ceil().max(1.0) as usize;
                for i in 1..=halves {
                    let zz = z_prev - (z_prev - z) * i as f64 / halves as f64;
                    let to = if i % 2 == 1 { [c[0] - r0, c[1]] } else { [c[0] + r0, c[1]] };
                    tp.arc(at(to, zz), c, cw, plunge.max(feed * 0.5));
                }
                if halves % 2 == 1 {
                    tp.arc(at([c[0] + r0, c[1]], z), c, cw, feed);
                }
                full_circle(&mut tp, c, r0, z, cw, feed);
                for &ri in &radii[1..] {
                    tp.line(at([c[0] + ri, c[1]], z), feed);
                    full_circle(&mut tp, c, ri, z, cw, feed);
                }
                // Für die nächste Stufe zurück auf den äußersten Ring (außen ist schon frei).
                tp.line(at([c[0] + r0, c[1]], z), feed);
                z_prev = z;
            }
            tp.rapid(at([c[0] + r0, c[1]], s.retract));
        }
        warnings.push(format!(
            "{W}: Zapfen – geräumt wird ein Ring bis Ø{:.1} (Rohteil-Ø). Was außerhalb steht, bleibt (Planen/Adaptiv dafür)",
            outer
        ));
    }
    let last = tp.last_point().unwrap_or([0.0, 0.0, s.retract]);
    tp.rapid([last[0], last[1], s.clearance]);
    Ok(Out { toolpath: tp, warnings })
}

/// 10: Gewindetiefe (radial) nach ISO für metrisches Regelgewinde: innen (D − D1)/2 = 0,5413·P,
/// außen (d − d3)/2 = 0,6134·P.
pub fn thread_height(pitch: f64, internal: bool) -> f64 {
    if internal { 0.541_27 * pitch } else { 0.613_43 * pitch }
}

/// 10: `Gewinde` – Gewindefräsen mit einem Einzahn-Gewindefräser. Das Werkzeug läuft auf einer
/// Schraubenlinie (je Umdrehung eine Steigung), im Gleichlauf:
/// - **Innen, Rechtsgewinde:** von unten nach oben gegen den Uhrzeigersinn (G3).
/// - **Außen, Rechtsgewinde:** von oben nach unten im Uhrzeigersinn (G2).
///
/// Linksgewinde fährt die Höhe andersherum. Mehrere radiale Durchgänge gehen von der Kernloch-
/// bzw. Bolzenkante bis auf volle Gewindetiefe. Z der Bahn ist die Höhe der Zahnmitte.
pub fn thread(s: &Setup, tool: &Tool, p: &ThreadParams, feed: f64, plunge: f64) -> Result<Out, String> {
    const W: &str = "Gewinde";
    if tool.kind != ToolKind::ThreadMill {
        return Err(format!("{W}: braucht einen Gewindefräser (jetzt {} T{})", tool.kind.label(), tool.number));
    }
    if p.holes.is_empty() {
        return Err(format!("{W}: keine Bohrung bzw. kein Zapfen ausgewählt"));
    }
    if p.holes.iter().flatten().any(|v| !v.is_finite()) {
        return Err(format!("{W}: ungültige Koordinate"));
    }
    if !(p.pitch.is_finite() && p.pitch >= 0.2 && p.pitch <= 6.0) {
        return Err(format!("{W}: Steigung 0,2 bis 6 mm"));
    }
    if !(p.diameter.is_finite() && p.diameter > p.pitch) {
        return Err(format!("{W}: Nenndurchmesser muss größer als die Steigung sein"));
    }
    if !(1..=10).contains(&p.passes) {
        return Err(format!("{W}: 1 bis 10 radiale Durchgänge"));
    }
    let (top, bottom) = depth_range(s, p.top, p.depth, W)?;
    let r = tool.radius();
    let h = thread_height(p.pitch, p.internal);
    let mut warnings = Vec::new();
    // Radius der Werkzeugmitte bei voller Tiefe.
    let full = if p.internal { p.diameter / 2.0 - r } else { p.diameter / 2.0 - h + r };
    if p.internal {
        let minor = p.diameter - 2.0 * h;
        if tool.diameter >= minor - 0.2 {
            return Err(format!("{W}: Gewindefräser Ø{:.2} passt nicht ins Kernloch Ø{:.2} (M{}×{})", tool.diameter, minor, p.diameter, p.pitch));
        }
        warnings.push(format!("{W}: Kernloch Ø{:.2} vorher bohren (z. B. Bohrer Ø{:.1})", minor, p.diameter - p.pitch));
    }
    if p.depth > tool.flute_length + 1e-9 {
        warnings.push(format!("{W}: Gewindelänge {:.1} mm ist länger als die Schneidenlänge {:.1} mm", p.depth, tool.flute_length));
    }
    // Radien je Durchgang: von der Kante (0 Tiefe) gleichmäßig bis voll.
    let radii: Vec<f64> = (1..=p.passes)
        .map(|k| {
            let rest = h * (1.0 - k as f64 / p.passes as f64);
            if p.internal { full - rest } else { full + rest }
        })
        .collect();
    // Gleichlauf: innen CCW, außen CW. Rechtsgewinde: CCW hinauf ist rechtsgängig, CW hinunter auch.
    let cw = !p.internal;
    let upward = p.internal == p.right_hand;
    let turns = ((top - bottom) / p.pitch - 1e-9).ceil().max(1.0) as usize;
    let span = turns as f64 * p.pitch;
    // Auf ganze Umdrehungen gerundet wird nach oben (Luft über dem Material), nie tiefer als
    // die Endhöhe – sonst könnte es in den Tisch gehen.
    let (z0, z1) = if upward { (bottom, bottom + span) } else { (bottom + span, bottom) };
    let holes = super::drilling::nearest_order(&p.holes);
    let mut tp = Toolpath::default();
    for &c in &holes {
        // Anfahrpunkt: innen die Lochmitte, außen neben dem Bolzen.
        let park = if p.internal { c } else { [c[0] + p.diameter / 2.0 + r + 1.0, c[1]] };
        tp.rapid(at(park, s.clearance));
        tp.rapid(at(park, s.retract));
        for &rho in &radii {
            tp.line(at(park, z0), plunge);
            // 21 (Analyse R4): tangential auf einem Halbkreis hinein und hinaus (wie Fusion),
            // statt gerade radial – kein Absatz im Gewinde. Mitte zwischen Anfahrpunkt und Bahn.
            let on = [c[0] + rho, c[1]];
            let mid = [(park[0] + on[0]) / 2.0, (park[1] + on[1]) / 2.0];
            if (on[0] - park[0]).abs() > 1e-6 {
                tp.arc(at(on, z0), mid, false, feed);
            } else {
                tp.line(at(on, z0), plunge);
            }
            for i in 1..=2 * turns {
                let z = z0 + (z1 - z0) * i as f64 / (2 * turns) as f64;
                let to = if i % 2 == 1 { [c[0] - rho, c[1]] } else { [c[0] + rho, c[1]] };
                tp.arc(at(to, z), c, cw, feed);
            }
            if (on[0] - park[0]).abs() > 1e-6 {
                tp.arc(at(park, z1), mid, false, feed);
            } else {
                tp.line(at(park, z1), plunge);
            }
        }
        tp.rapid(at(park, s.retract));
    }
    let last = tp.last_point().unwrap_or([0.0, 0.0, s.retract]);
    tp.rapid([last[0], last[1], s.clearance]);
    Ok(Out { toolpath: tp, warnings })
}

/// 10: `Gravieren` – die Werkzeugspitze fährt genau auf der Kette (wie 2D-Kontur „Auf der
/// Linie“), in Tiefenstufen. Mit Gravierstichel, Fasenfräser oder Senker wird die Gravur oben so
/// breit wie der Kegel in dieser Höhe, mit einem Schaftfräser so breit wie das Werkzeug.
pub fn engrave(s: &Setup, tool: &Tool, p: &EngraveParams, feed: f64, plunge: f64, tool_stepdown: f64) -> Result<Out, String> {
    const W: &str = "Gravieren";
    if !tool.kind.engraves() {
        return Err(format!("{W}: braucht einen Gravierstichel, Fasenfräser, Senker oder kleinen Schaftfräser (jetzt {} T{})", tool.kind.label(), tool.number));
    }
    if !(p.depth.is_finite() && p.depth > 0.0 && p.depth <= 10.0) {
        return Err(format!("{W}: Gravurtiefe 0 bis 10 mm"));
    }
    let cp = ContourParams {
        shape: p.shape.clone(),
        side: Side::On,
        top: p.top,
        depth: p.depth,
        stepdown: p.stepdown.or(Some(tool_stepdown.max(0.05))),
        stock_to_leave: 0.0,
        ramp_angle: p.ramp_angle,
        climb: p.climb,
        tabs: None,
        skip_narrow: false,
    };
    let mut out = contour(s, tool, &cp, feed, plunge, tool_stepdown, None)?;
    if let Some(cone) = tool.cone() {
        // 27: die Breite selbst ist kein Warnzeichen wert; der Dialog zeigt sie bei der Tiefe.
        if 2.0 * cone.radius_at(p.depth) > tool.diameter {
            out.warnings.push(format!("{W}: so tief wird die Gravur breiter als das Werkzeug Ø{:.1}", tool.diameter));
        }
    }
    Ok(out)
}

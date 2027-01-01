//! 17 Teil 4: Entgraten (Fusion „Deburr“ aus der Manufacturing Extension) für 3 Achsen.
//!
//! Eine kleine Fase an scharfen Außenkanten des Modells mit einem Fasenfräser oder Senker. Anders
//! als die 2D-Fase (eine waagrechte Kette auf einer Höhe) folgt Entgraten den Kanten des Modells
//! im Raum: schräge Kanten, Kanten auf verschiedenen Höhen, Lochkanten auf der Oberseite – alles
//! in einer Bearbeitung.
//!
//! So rechnet es (Kegel mit halbem Spitzenwinkel β, Fasenbreite w, Spitzenabstand e):
//! - Die Kanten kommen aus dem feinen CAM-Netz: Dreieckskanten zwischen zwei Flächen mit einem
//!   Knick ab „Kleinster Knick“. Angeklickte Kanten wählen davon die aus, die auf ihnen liegen.
//! - Je Punkt P der Kante: Richtung u zur Luft (waagrecht, zwischen den beiden Flächen), die
//!   Werkzeugachse `e · tan β` neben P in Richtung u; berührt der Kegel dort P, liegt seine Spitze
//!   `e` unter P. Von da geht er `w / tan β` tiefer – an einer senkrechten Wand mit waagrechter
//!   Oberseite genau die 2D-Fase (flach w, senkrecht w / tan β).
//! - Geprüft wird mit Nadelproben rund um die Achse: steht vorher etwas anderes höher als P
//!   (Innenecke, enger Spalt, Kante von oben verdeckt), wird die Stelle ausgelassen; ebenso, wenn
//!   der abgesenkte Kegel weiter als w neben der Kante ins Teil schneiden würde.

use crate::ops::mill2d::Out;
use crate::program::Setup;
use crate::surface::{Cutter, TriMesh};
use crate::tool::Tool;
use crate::toolpath::{P3, Toolpath};
use std::collections::HashMap;

/// Entgraten.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DeburrParams {
    /// Die angeklickten Kanten (Werkzeugkoordinaten, je Kante ihre Punkte). Leer mit [`DeburrParams::all`].
    pub edges: Vec<Vec<P3>>,
    /// Alle scharfen Kanten, an die das Werkzeug von oben kommt.
    pub all: bool,
    /// Fasenbreite, flach gemessen (mm).
    pub width: f64,
    /// Spitzenabstand: so weit fährt die Spitze unter die Fase (mm).
    pub tip_offset: f64,
    /// Kleinster Knick zwischen den beiden Flächen einer Kante (Grad).
    pub min_angle: f64,
    pub climb: bool,
    pub tolerance: f64,
}

impl Default for DeburrParams {
    fn default() -> Self {
        DeburrParams { edges: Vec::new(), all: false, width: 0.3, tip_offset: 0.5, min_angle: 30.0, climb: true, tolerance: 0.01 }
    }
}

/// So weit darf eine Netzkante von einer angeklickten Kante weg liegen (die angeklickte kommt aus
/// dem gröberen Anzeige-Netz), mm.
const PICK_TOL: f64 = 0.35;
/// Abstand der Punkte entlang einer Kante, mm.
const STEP: f64 = 0.4;

#[derive(Clone, Copy, Debug)]
struct Seg {
    a: P3,
    b: P3,
    /// Die Normalen der beiden Flächen an der Kante (nach außen).
    n1: P3,
    n2: P3,
}

/// Ein Punkt der Kante mit der Richtung zur Luft.
#[derive(Clone, Copy, Debug)]
struct Station {
    p: P3,
    u: [f64; 2],
}

enum Verdict {
    Ok(P3),
    Blocked,
    Gouge,
}

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: P3, b: P3) -> P3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn unit(a: P3) -> Option<P3> {
    let l = dot(a, a).sqrt();
    (l > 1e-12).then(|| [a[0] / l, a[1] / l, a[2] / l])
}
fn key(p: P3) -> [i64; 3] {
    [(p[0] * 1e5).round() as i64, (p[1] * 1e5).round() as i64, (p[2] * 1e5).round() as i64]
}

/// Die scharfen Kanten des Netzes: Dreieckskanten zwischen zwei Dreiecken verschiedener Flächen
/// (ohne Flächennummern: jeder Knick) mit einem Knick ab `min_angle`.
fn feature_segments(mesh: &TriMesh, min_angle: f64) -> Vec<Seg> {
    let mut map: HashMap<([i64; 3], [i64; 3]), Vec<(u32, P3, P3)>> = HashMap::new();
    for (i, t) in mesh.tris.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let (ka, kb) = (key(a), key(b));
            if ka == kb {
                continue;
            }
            let e = if ka <= kb { (ka, kb) } else { (kb, ka) };
            map.entry(e).or_default().push((i as u32, a, b));
        }
    }
    let faces = mesh.faces.len() == mesh.tris.len();
    let cos_min = min_angle.to_radians().cos();
    let normal = |i: u32| {
        let t = &mesh.tris[i as usize];
        unit(cross(sub(t[1], t[0]), sub(t[2], t[0])))
    };
    let mut out = Vec::new();
    for (_, ts) in map {
        if ts.len() != 2 {
            continue;
        }
        let ((i, a, b), (j, a2, _)) = (ts[0], ts[1]);
        if faces && mesh.faces[i as usize] == mesh.faces[j as usize] {
            continue;
        }
        let (Some(n1), Some(mut n2)) = (normal(i), normal(j)) else { continue };
        // Richtig gedreht laufen zwei Nachbardreiecke die gemeinsame Kante gegenläufig; laufen
        // sie gleich, zeigt eine Normale nach innen – umdrehen (der Knick stimmt dann wieder).
        if key(a2) == key(a) {
            n2 = [-n2[0], -n2[1], -n2[2]];
        }
        if dot(n1, n2) > cos_min {
            continue;
        }
        out.push(Seg { a, b, n1, n2 });
    }
    // Gleiche Reihenfolge bei jedem Lauf (die HashMap hat keine).
    out.sort_by(|x, y| key(x.a).cmp(&key(y.a)).then(key(x.b).cmp(&key(y.b))));
    out
}

fn dist_point_seg(p: P3, a: P3, b: P3) -> f64 {
    let d = sub(b, a);
    let l2 = dot(d, d);
    let s = if l2 > 1e-18 { (dot(sub(p, a), d) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let q = [a[0] + s * d[0], a[1] + s * d[1], a[2] + s * d[2]];
    dot(sub(p, q), sub(p, q)).sqrt()
}

fn dist_xy_seg(p: [f64; 2], a: P3, b: P3) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let s = if l2 > 1e-18 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (p[0] - a[0] - s * dx).hypot(p[1] - a[1] - s * dy)
}

/// Die Segmente zu Linien verbunden (gleiche Richtung, offene zuerst ab ihren Enden, dann die
/// geschlossenen). Rückgabe: (Segmente in Reihenfolge, geschlossen).
fn chain(segs: &[Seg]) -> Vec<(Vec<Seg>, bool)> {
    let mut at: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
    for (i, s) in segs.iter().enumerate() {
        at.entry(key(s.a)).or_default().push(i);
        at.entry(key(s.b)).or_default().push(i);
    }
    let mut used = vec![false; segs.len()];
    let mut out = Vec::new();
    let walk = |start: usize, from: P3, used: &mut Vec<bool>| -> (Vec<Seg>, bool) {
        let mut line = Vec::new();
        let mut cur = start;
        let mut p = from;
        loop {
            used[cur] = true;
            let s = segs[cur];
            let s = if key(s.a) == key(p) { s } else { Seg { a: s.b, b: s.a, ..s } };
            p = s.b;
            line.push(s);
            let next = at.get(&key(p)).filter(|v| v.len() == 2).and_then(|v| v.iter().copied().find(|&k| !used[k]));
            match next {
                Some(n) => cur = n,
                None => break,
            }
        }
        let closed = line.len() > 2 && key(line[0].a) == key(line[line.len() - 1].b);
        (line, closed)
    };
    // Offene Linien: an einem Ende anfangen (Punkt mit nicht genau 2 Segmenten).
    for i in 0..segs.len() {
        if used[i] {
            continue;
        }
        for end in [segs[i].a, segs[i].b] {
            if !used[i] && at.get(&key(end)).is_some_and(|v| v.len() != 2) {
                out.push(walk(i, end, &mut used));
            }
        }
    }
    for i in 0..segs.len() {
        if !used[i] {
            out.push(walk(i, segs[i].a, &mut used));
        }
    }
    out
}

/// Richtung zur Luft (waagrecht): die Winkelhalbierende der beiden Flächen, sonst quer zur
/// Kante; welche Seite Luft ist, sagt das Netz (dort misst die Nadel tiefer oder nichts) – die
/// Drehrichtung der Dreiecke ist nicht verlässlich.
fn air_dir(s: &Seg, mesh: &TriMesh, eps: f64, buf: &mut Vec<u32>) -> Option<[f64; 2]> {
    let m = [s.n1[0] + s.n2[0], s.n1[1] + s.n2[1]];
    let l = m[0].hypot(m[1]);
    let t = [s.b[0] - s.a[0], s.b[1] - s.a[1]];
    let tl = t[0].hypot(t[1]);
    let mut u = if l > 0.05 {
        [m[0] / l, m[1] / l]
    } else if tl > 1e-9 {
        [-t[1] / tl, t[0] / tl]
    } else {
        return None;
    };
    let needle = Cutter::new(0.001, 0.0);
    let c = [(s.a[0] + s.b[0]) / 2.0, (s.a[1] + s.b[1]) / 2.0];
    let h = |x: f64, y: f64, buf: &mut Vec<u32>| mesh.drop_with(needle, x, y, buf).unwrap_or(f64::NEG_INFINITY);
    let (hp, hm) = (h(c[0] + u[0] * eps, c[1] + u[1] * eps, buf), h(c[0] - u[0] * eps, c[1] - u[1] * eps, buf));
    if hp > hm + 1e-6 {
        u = [-u[0], -u[1]];
    } else if (hp - hm).abs() <= 1e-6 {
        // Beide Seiten gleich hoch: keine Kante mit Luft daneben (von oben gesehen).
        return None;
    }
    Some(u)
}

/// Die Punkte einer Linie; an Ecken (u dreht) Zwischenrichtungen um den Eckpunkt.
fn stations(line: &[Seg], closed: bool, mesh: &TriMesh, eps: f64, steep: &mut usize) -> Vec<Station> {
    let mut buf = Vec::new();
    let mut out: Vec<Station> = Vec::new();
    let mut last_u: Option<[f64; 2]> = None;
    for s in line {
        let d = sub(s.b, s.a);
        let len = dot(d, d).sqrt();
        let xy = d[0].hypot(d[1]);
        // Steiler als ~70°: von oben nicht zu entgraten.
        if len < 1e-9 || xy < 0.35 * len {
            *steep += 1;
            last_u = None;
            continue;
        }
        let Some(u) = air_dir(s, mesh, eps, &mut buf) else {
            last_u = None;
            continue;
        };
        if let Some(lu) = last_u {
            // Ecke: um den Punkt herum (die kurze Richtung).
            let a0 = lu[1].atan2(lu[0]);
            let mut da = u[1].atan2(u[0]) - a0;
            while da > std::f64::consts::PI {
                da -= 2.0 * std::f64::consts::PI;
            }
            while da < -std::f64::consts::PI {
                da += 2.0 * std::f64::consts::PI;
            }
            if da.abs() > 0.1 && da.abs() < 3.0 {
                let n = (da.abs() / 0.2).ceil() as usize;
                for k in 1..n {
                    let a = a0 + da * k as f64 / n as f64;
                    out.push(Station { p: s.a, u: [a.cos(), a.sin()] });
                }
            }
        }
        let n = (len / STEP).ceil().max(1.0) as usize;
        for k in 0..=n {
            if k == n && (closed || !std::ptr::eq(s, line.last().unwrap())) {
                // Der Endpunkt kommt mit dem nächsten Segment (geschlossen: mit dem ersten).
                continue;
            }
            let f = k as f64 / n as f64;
            out.push(Station { p: [s.a[0] + f * d[0], s.a[1] + f * d[1], s.a[2] + f * d[2]], u });
        }
        last_u = Some(u);
    }
    out
}

/// Prüft und rechnet die Werkzeugstellung für einen Punkt.
#[allow(clippy::too_many_arguments)]
fn place(mesh: &TriMesh, st: &Station, near: &[Seg], radius: f64, tan: f64, rho0: f64, e: f64, w: f64, tol: f64, buf: &mut Vec<u32>) -> Verdict {
    let needle = Cutter::new(0.001, 0.0);
    let q = [st.p[0] + st.u[0] * rho0, st.p[1] + st.u[1] * rho0];
    let z_e = st.p[2] - e;
    let z_l = z_e - w / tan;
    let cone = |d: f64| d / tan;
    let rings = ((radius / (w / 2.0).max(0.15)).ceil() as usize).clamp(4, 16);
    let mut blocked = false;
    let mut gouge = false;
    let mut probe = |x: f64, y: f64, d: f64| {
        let Some(h) = mesh.drop_with(needle, x, y, buf) else { return };
        // Die Nadel hat 0,001 mm Radius: direkt neben einer Wand misst sie deren Oberkante.
        if h - cone(d) > z_e + tol + 0.002 / tan {
            blocked = true;
        }
        if h > z_l + cone(d) + tol {
            let off = near.iter().map(|s| dist_xy_seg([x, y], s.a, s.b)).fold(f64::INFINITY, f64::min);
            if off > w + 2.0 * tol + 0.02 {
                gouge = true;
            }
        }
    };
    probe(q[0], q[1], 0.0);
    for i in 1..=rings {
        let r = radius * i as f64 / rings as f64;
        let m = ((2.0 * std::f64::consts::PI * r / 0.25).ceil() as usize).clamp(12, 48);
        for k in 0..m {
            let a = 2.0 * std::f64::consts::PI * k as f64 / m as f64;
            probe(q[0] + r * a.cos(), q[1] + r * a.sin(), r);
        }
    }
    if blocked {
        Verdict::Blocked
    } else if gouge {
        Verdict::Gouge
    } else {
        Verdict::Ok([q[0], q[1], z_l])
    }
}

/// Punkte einer Bahn, die fast auf einer Geraden liegen, weg (3D, Toleranz `tol`).
fn simplify(pts: &[P3], tol: f64) -> Vec<P3> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    while let Some((i, j)) = stack.pop() {
        let (mut best, mut at) = (0.0, 0);
        for k in i + 1..j {
            let d = dist_point_seg(pts[k], pts[i], pts[j]);
            if d > best {
                (best, at) = (d, k);
            }
        }
        if best > tol {
            keep[at] = true;
            stack.push((i, at));
            stack.push((at, j));
        }
    }
    pts.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}

/// 17 Teil 4: Entgraten.
pub fn deburr(s: &Setup, tool: &Tool, p: &DeburrParams, mesh: &TriMesh, feed: f64, plunge: f64) -> Result<Out, String> {
    const W: &str = "Entgraten";
    if !tool.kind.chamfers() {
        return Err(format!("{W}: braucht einen Fasenfräser oder Senker"));
    }
    let half = tool.tip_angle / 2.0;
    if !(5.0..=85.0).contains(&half) {
        return Err(format!("{W}: Spitzenwinkel {:.0}° des Werkzeugs ist nicht verwendbar", tool.tip_angle));
    }
    if !(p.width.is_finite() && p.width > 0.0 && p.width <= 20.0) {
        return Err(format!("{W}: Fasenbreite 0 bis 20 mm"));
    }
    if !(p.tip_offset.is_finite() && (0.0..=20.0).contains(&p.tip_offset)) {
        return Err(format!("{W}: Spitzenabstand 0 bis 20 mm"));
    }
    if !(p.min_angle.is_finite() && (5.0..=175.0).contains(&p.min_angle)) {
        return Err(format!("{W}: Kleinster Knick 5 bis 175°"));
    }
    if !p.all && p.edges.iter().all(|e| e.len() < 2) {
        return Err(format!("{W}: keine Kante ausgewählt (Kanten anklicken oder „Alle scharfen Kanten“)"));
    }
    let tan = half.to_radians().tan();
    let rho0 = p.tip_offset * tan;
    let radius = tool.radius();
    if p.width + rho0 > radius + 1e-9 {
        return Err(format!("{W}: Fase {:.2} mm plus Spitzenabstand braucht einen Kegel Ø{:.2}, das Werkzeug hat Ø{:.2}", p.width, 2.0 * (p.width + rho0), tool.diameter));
    }
    let tol = p.tolerance.clamp(0.001, 0.1);
    let mut segs = feature_segments(mesh, p.min_angle);
    if !p.all {
        segs.retain(|sg| {
            let m = [(sg.a[0] + sg.b[0]) / 2.0, (sg.a[1] + sg.b[1]) / 2.0, (sg.a[2] + sg.b[2]) / 2.0];
            p.edges.iter().any(|e| e.windows(2).any(|w| dist_point_seg(m, w[0], w[1]) <= PICK_TOL))
        });
    }
    if segs.is_empty() {
        return Err(format!(
            "{W}: keine scharfe Kante gefunden{} (Knick zwischen den Flächen kleiner als {:.0}°?)",
            if p.all { "" } else { " an der Auswahl" },
            p.min_angle
        ));
    }
    let lines = chain(&segs);
    let mut steep = 0usize;
    let mut blocked = 0usize;
    let mut gouged = 0usize;
    let mut runs: Vec<Vec<(P3, [f64; 2])>> = Vec::new();
    for (line, closed) in &lines {
        let sts = stations(line, *closed, mesh, (0.5 * p.width).max(0.05), &mut steep);
        if sts.is_empty() {
            continue;
        }
        // Segmente nahe jedem Punkt (für „neben der Kante“).
        let reach = radius + p.width + 0.5;
        let verdicts: Vec<Verdict> = {
            let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 16);
            let chunk = sts.len().div_ceil(threads).max(1);
            std::thread::scope(|sc| {
                let parts: Vec<_> = sts
                    .chunks(chunk)
                    .map(|c| {
                        let line = &line[..];
                        sc.spawn(move || {
                            let mut buf = Vec::new();
                            c.iter()
                                .map(|st| {
                                    let near: Vec<Seg> = line.iter().copied().filter(|sg| dist_xy_seg([st.p[0], st.p[1]], sg.a, sg.b) <= reach).collect();
                                    place(mesh, st, &near, radius, tan, rho0, p.tip_offset, p.width, tol, &mut buf)
                                })
                                .collect::<Vec<_>>()
                        })
                    })
                    .collect();
                parts.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
            })
        };
        // Läufe aus den guten Stellen; geschlossen: über den Anfang hinweg.
        let n = verdicts.len();
        let first_bad = verdicts.iter().position(|v| !matches!(v, Verdict::Ok(_)));
        for v in &verdicts {
            match v {
                Verdict::Blocked => blocked += 1,
                Verdict::Gouge => gouged += 1,
                Verdict::Ok(_) => {}
            }
        }
        let (start, wrap) = match (first_bad, closed) {
            (None, true) => (0, true),
            (Some(b), true) => (b, false),
            _ => (0, false),
        };
        let mut cur: Vec<(P3, [f64; 2])> = Vec::new();
        for k in 0..n {
            let i = (start + k) % n;
            match verdicts[i] {
                Verdict::Ok(q) => cur.push((q, sts[i].u)),
                _ => {
                    if cur.len() >= 2 {
                        runs.push(std::mem::take(&mut cur));
                    }
                    cur.clear();
                }
            }
        }
        if wrap && cur.len() >= 2 {
            let f = cur[0];
            cur.push(f);
        }
        if cur.len() >= 2 {
            runs.push(cur);
        }
    }
    if runs.is_empty() {
        return Err(format!(
            "{W}: an keiner Stelle möglich – das Werkzeug kommt nicht an die Kanten ({} verdeckt/Innenecke, {} würde ins Teil schneiden, {} zu steil)",
            blocked, gouged, steep
        ));
    }
    // Richtung: Gleichlauf = Material rechts (Spindel M3), also die Luft (u) links der
    // Fahrtrichtung d: d × u > 0.
    for r in runs.iter_mut() {
        let side: f64 = r.windows(2).map(|w| {
            let d = [w[1].0[0] - w[0].0[0], w[1].0[1] - w[0].0[1]];
            let u = w[0].1;
            d[0] * u[1] - d[1] * u[0]
        }).sum();
        if (side > 0.0) != p.climb {
            r.reverse();
        }
    }
    let runs: Vec<Vec<P3>> = runs.into_iter().map(|r| r.into_iter().map(|(q, _)| q).collect::<Vec<P3>>()).collect();
    let runs: Vec<Vec<P3>> = runs.into_iter().map(|r| simplify(&r, tol)).collect();
    // Reihenfolge: jeweils der nächste Anfang (geschlossene dürfen überall anfangen).
    let mut left: Vec<Vec<P3>> = runs;
    let mut order: Vec<Vec<P3>> = Vec::new();
    let mut at = [s.stock.min[0], s.stock.min[1]];
    while !left.is_empty() {
        let mut best = (f64::INFINITY, 0usize, 0usize);
        for (i, r) in left.iter().enumerate() {
            let closed = r.len() > 2 && dist_point_seg(r[0], r[r.len() - 1], r[r.len() - 1]) < 1e-6;
            let cands: Vec<usize> = if closed { (0..r.len() - 1).collect() } else { vec![0] };
            for k in cands {
                let d = (r[k][0] - at[0]).hypot(r[k][1] - at[1]);
                if d < best.0 {
                    best = (d, i, k);
                }
            }
        }
        let mut r = left.swap_remove(best.1);
        if best.2 > 0 {
            r.pop();
            r.rotate_left(best.2);
            let f = r[0];
            r.push(f);
        }
        at = [r[r.len() - 1][0], r[r.len() - 1][1]];
        order.push(r);
    }
    let mut tp = Toolpath::default();
    let (clear, retract) = (s.clearance, s.retract);
    for (k, r) in order.iter().enumerate() {
        let f = r[0];
        if k == 0 {
            tp.rapid([f[0], f[1], clear]);
        }
        tp.rapid([f[0], f[1], retract]);
        tp.line(f, plunge);
        for q in &r[1..] {
            tp.line(*q, feed);
        }
        let l = r[r.len() - 1];
        tp.rapid([l[0], l[1], retract]);
    }
    if let Some(l) = tp.last_point() {
        tp.rapid([l[0], l[1], clear]);
    }
    let mut warnings = Vec::new();
    if blocked > 0 {
        warnings.push(format!("{blocked} Stelle(n) ausgelassen: Werkzeug kommt dort nicht an die Kante (Innenecke, zu eng oder von oben verdeckt)"));
    }
    if gouged > 0 {
        warnings.push(format!("{gouged} Stelle(n) ausgelassen: dort würde der Kegel neben der Kante ins Teil schneiden"));
    }
    if steep > 0 {
        warnings.push("senkrechte oder sehr steile Kanten ausgelassen (von oben mit 3 Achsen nicht zu entgraten)".into());
    }
    Ok(Out { toolpath: tp, warnings })
}

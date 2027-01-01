//! 17 Teil 4: Bahn bearbeiten (Fusion Manufacturing Extension „Werkzeugweg bearbeiten“).
//!
//! Nach dem Rechnen einer Bearbeitung werden ihre Änderungen der Reihe nach angewendet – auch nach
//! jedem Neuberechnen (andere Höhen, anderes Werkzeug, Modell geändert):
//! - **Durchgang löschen**: der Durchgang, der dem angeklickten Punkt am nächsten liegt.
//! - **Einstieg verschieben**: ein geschlossener Durchgang auf einer Höhe beginnt am angeklickten
//!   Punkt; seine Rampe (wie lang, wie tief) wandert mit.
//! - **Richtung umkehren**: der Durchgang läuft andersherum (aus Gleichlauf wird Gegenlauf);
//!   bei einem geschlossenen Durchgang mit Rampe wird die Rampe andersherum neu gelegt.
//! - **Kürzen**: nur innerhalb (oder außerhalb) einer geschlossenen Kette bleibt die Bahn.
//! - **Stück löschen** (22): das Stück eines Durchgangs zwischen zwei angeklickten Punkten fällt
//!   weg; hinter der Lücke geht es von oben wieder hinein.
//!
//! Ein **Durchgang** ist ein Stück Bahn zwischen zwei Eilgängen (bei Bohren: ein Loch). Bei 2D und
//! beim 3D-Schruppen ist außerdem jede Ebene ein eigener Durchgang (eine Ebene endet, wo die Bahn
//! nach einem waagrechten Stück wieder abwärts geht). Die Verbindungen dazwischen baut Bahn
//! bearbeiten neu, wo zwei Durchgänge nicht mehr aneinander hängen: hoch auf die Rückzugshöhe,
//! hinüber, hinab. Bearbeitete Durchgänge werden als Geraden ausgegeben (Bögen in Stücken mit
//! höchstens 0,002 mm Sehnenfehler); unveränderte behalten ihre Bögen.

use crate::geom2d::{Path2, Shape};
use crate::toolpath::{Move, P3, Toolpath};

/// Eine Änderung an der Bahn.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PathEdit {
    /// Den Durchgang löschen, der `at` (Werkstück) am nächsten liegt.
    DeletePass { at: P3 },
    /// Den geschlossenen Durchgang bei `at` dort beginnen lassen.
    MoveEntry { at: P3 },
    /// Den Durchgang bei `at` andersherum fahren.
    Reverse { at: P3 },
    /// Nur innerhalb (`keep_inside`) bzw. außerhalb der Kette behalten.
    Trim { shape: Shape, keep_inside: bool },
    /// 22 (JAK 24.12.): das Stück eines Durchgangs zwischen zwei angeklickten Punkten löschen
    /// (der Rest davor und dahinter bleibt; dahinter geht es von oben wieder hinein).
    DeletePiece { from: P3, to: P3 },
}

impl PathEdit {
    pub fn label(&self) -> String {
        let at = |p: &P3| format!("X {} Y {} Z {}", mm(p[0]), mm(p[1]), mm(p[2]));
        match self {
            PathEdit::DeletePass { at: p } => format!("Durchgang löschen · {}", at(p)),
            PathEdit::MoveEntry { at: p } => format!("Einstieg verschieben · {}", at(p)),
            PathEdit::Reverse { at: p } => format!("Richtung umkehren · {}", at(p)),
            PathEdit::Trim { shape, keep_inside } => format!("Kürzen · {} {} behalten", if *keep_inside { "innerhalb" } else { "außerhalb" }, shape.label()),
            PathEdit::DeletePiece { from, to } => format!("Stück löschen · {} bis {}", at(from), at(to)),
        }
    }

    /// Mit dem Nullpunkt verschieben (wie die Geometrie der Bearbeitung).
    pub fn shift(&mut self, d: P3) {
        match self {
            PathEdit::DeletePass { at } | PathEdit::MoveEntry { at } | PathEdit::Reverse { at } => {
                (0..3).for_each(|i| at[i] += d[i]);
            }
            PathEdit::Trim { shape, .. } => shape.shift(d),
            PathEdit::DeletePiece { from, to } => {
                (0..3).for_each(|i| from[i] += d[i]);
                (0..3).for_each(|i| to[i] += d[i]);
            }
        }
    }
}

fn mm(x: f64) -> String {
    let s = format!("{:.2}", x);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    let s = if s == "-0" { "0" } else { s };
    s.replace('.', ",")
}

/// So weit darf der angeklickte Punkt von einem Durchgang weg liegen, mm.
pub const PICK: f64 = 3.0;
/// Sehnenfehler, wenn Bögen bearbeiteter Durchgänge zu Geraden werden, mm.
const CHORD: f64 = 0.002;
const EPS: f64 = 1e-6;

/// Wie ein Durchgang anfängt.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Entry {
    /// `start` ist ein Punkt in der Luft, den die Bahn im Eilgang erreicht hat (wie gerechnet).
    Rapid,
    /// `start` ist der erste Schnittpunkt; von der Rückzugshöhe mit Eintauchvorschub hinab, wo
    /// die Bahn auch vorher eintauchte (gleicher Umlauf).
    Plunge,
    /// Wie `Plunge`, aber an einer neuen Stelle – dort ist vielleicht noch Material (Hinweis).
    NewPlunge,
}

/// Ein Durchgang: wo er beginnt und seine Bewegungen.
#[derive(Clone, Debug)]
struct Pass {
    start: P3,
    moves: Vec<Move>,
    entry: Entry,
}

impl Pass {
    fn is_drill(&self) -> bool {
        matches!(self.moves.first(), Some(Move::Drill { .. }))
    }
    fn end(&self) -> P3 {
        self.moves.last().map(end_of).unwrap_or(self.start)
    }
}

fn end_of(m: &Move) -> P3 {
    match *m {
        Move::Rapid(p) => p,
        Move::Linear { to, .. } | Move::Arc { to, .. } => to,
        Move::Drill { x, y, retract, .. } => [x, y, retract],
    }
}

fn same(a: P3, b: P3) -> bool {
    (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3 && (a[2] - b[2]).abs() < 1e-3
}

fn xy_len(a: P3, b: P3) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

/// Die Durchgänge der Bahn. `levels`: jede Ebene ein eigener Durchgang.
fn passes(tp: &Toolpath, levels: bool) -> Vec<Pass> {
    let mut out: Vec<Pass> = Vec::new();
    let mut cur: Option<P3> = None;
    let mut open = false;
    let mut last_flat = false;
    for m in &tp.moves {
        match m {
            Move::Rapid(p) => {
                open = false;
                cur = Some(*p);
            }
            Move::Drill { x, y, retract, .. } => {
                out.push(Pass { start: [*x, *y, *retract], moves: vec![m.clone()], entry: Entry::Rapid });
                open = false;
                cur = Some(end_of(m));
            }
            Move::Linear { .. } | Move::Arc { .. } => {
                let to = end_of(m);
                let from = cur.unwrap_or(to);
                if !open {
                    out.push(Pass { start: from, moves: Vec::new(), entry: Entry::Rapid });
                    open = true;
                } else if levels && last_flat && to[2] < from[2] - EPS {
                    out.push(Pass { start: from, moves: Vec::new(), entry: Entry::NewPlunge });
                }
                last_flat = (to[2] - from[2]).abs() < EPS && (matches!(m, Move::Arc { .. }) || xy_len(from, to) > EPS);
                if let Some(p) = out.last_mut() {
                    p.moves.push(m.clone());
                }
                cur = Some(to);
            }
        }
    }
    out
}

/// Die Punkte eines Durchgangs (Bögen in Stücke mit höchstens `tol` Sehnenfehler) mit dem
/// Vorschub der Bewegung, die dort ankommt. Der erste Punkt ist der Anfang (Vorschub 0).
fn points(p: &Pass, tol: f64) -> Vec<(P3, f64)> {
    let mut out = vec![(p.start, 0.0)];
    let mut at = p.start;
    for m in &p.moves {
        match *m {
            Move::Linear { to, feed } => {
                out.push((to, feed));
                at = to;
            }
            Move::Arc { to, center, clockwise, feed } => {
                let r = (at[0] - center[0]).hypot(at[1] - center[1]);
                let a0 = (at[1] - center[1]).atan2(at[0] - center[0]);
                let mut a1 = (to[1] - center[1]).atan2(to[0] - center[0]);
                if clockwise {
                    while a1 >= a0 - 1e-12 {
                        a1 -= std::f64::consts::TAU;
                    }
                } else {
                    while a1 <= a0 + 1e-12 {
                        a1 += std::f64::consts::TAU;
                    }
                }
                let da = if r > tol { 2.0 * (1.0 - tol / r).acos() } else { 1.0 };
                let n = (((a1 - a0).abs() / da.max(1e-3)).ceil() as usize).max(2);
                for k in 1..=n {
                    let t = k as f64 / n as f64;
                    let a = a0 + (a1 - a0) * t;
                    let q = if k == n { to } else { [center[0] + r * a.cos(), center[1] + r * a.sin(), at[2] + (to[2] - at[2]) * t] };
                    out.push((q, feed));
                }
                at = to;
            }
            Move::Drill { x, y, bottom, .. } => {
                out.push(([x, y, bottom], 0.0));
                at = end_of(m);
            }
            Move::Rapid(q) => at = q,
        }
    }
    out
}

fn from_points(start: P3, pts: &[(P3, f64)], entry: Entry) -> Pass {
    Pass { start, moves: pts.iter().map(|(q, f)| Move::Linear { to: *q, feed: *f }).collect(), entry }
}

fn dist_seg(p: P3, a: P3, b: P3) -> (f64, f64) {
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let l2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
    let t = if l2 > 1e-18 { (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1] + (p[2] - a[2]) * d[2]) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let q = [a[0] + d[0] * t, a[1] + d[1] * t, a[2] + d[2] * t];
    (((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt(), t)
}

/// Senkrecht abwärts am Anfang (gleiche X/Y wie der Anfang): wie viele Punkte dazugehören.
fn plunge_len(pts: &[(P3, f64)]) -> usize {
    let s = pts[0].0;
    let mut k = 1;
    while k < pts.len() && (pts[k].0[0] - s[0]).abs() < 1e-6 && (pts[k].0[1] - s[1]).abs() < 1e-6 && pts[k].0[2] < pts[k - 1].0[2] + 1e-9 {
        k += 1;
    }
    k
}

/// Die Linie, an der man einen Durchgang anklickt: ohne den Weg aus der Luft hinab (sonst
/// gewinnt bei Ebenen die obere), beim Loch von oben bis zum Grund.
fn pick_line(p: &Pass) -> Vec<P3> {
    let pts = points(p, 0.05);
    let k = if p.entry == Entry::Rapid && !p.is_drill() { plunge_len(&pts) } else { 1 };
    pts[k - 1..].iter().map(|q| q.0).collect()
}

/// Welcher Durchgang `at` am nächsten liegt, und wie weit weg.
fn nearest(ps: &[Pass], at: P3) -> Option<(usize, f64)> {
    let mut best: Option<(usize, f64)> = None;
    for (i, p) in ps.iter().enumerate() {
        let l = pick_line(p);
        let d = if l.len() == 1 { dist_seg(at, l[0], l[0]).0 } else { l.windows(2).map(|w| dist_seg(at, w[0], w[1]).0).fold(f64::INFINITY, f64::min) };
        if best.is_none_or(|(_, b)| d < b) {
            best = Some((i, d));
        }
    }
    best
}

/// Ein geschlossener Durchgang: (senkrecht hinab,) Rampe entlang des Umlaufs, ein Umlauf auf
/// einer Höhe.
struct Ring {
    /// Der Umlauf, geschlossen (erster = letzter Punkt), auf Höhe `z`.
    pts: Vec<(P3, f64)>,
    z: f64,
    /// Rampe: wie tief, wie lang (waagrecht) und mit welchem Vorschub.
    drop: f64,
    ramp_len: f64,
    ramp_feed: f64,
}

const NOT_RING: &str = "geht nur bei geschlossenen Durchgängen (ein Umlauf auf einer Höhe, davor höchstens eine Rampe auf dem Umlauf)";

fn ring_of(p: &Pass) -> Result<Ring, &'static str> {
    if p.is_drill() {
        return Err("geht bei einem Loch nicht");
    }
    let pts = points(p, CHORD);
    let k = plunge_len(&pts);
    // Rampe: abwärts, bis die Höhe bleibt.
    let mut r = k - 1;
    while r + 1 < pts.len() && pts[r + 1].0[2] < pts[r].0[2] - 1e-9 && xy_len(pts[r].0, pts[r + 1].0) > 1e-9 {
        r += 1;
    }
    let ring: Vec<(P3, f64)> = pts[r..].to_vec();
    let z = ring[0].0[2];
    let len: f64 = ring.windows(2).map(|w| xy_len(w[0].0, w[1].0)).sum();
    if ring.len() < 4 || len < 1e-3 || !same(ring[0].0, ring[ring.len() - 1].0) || ring.iter().any(|(q, _)| (q[2] - z).abs() > 1e-4) {
        return Err(NOT_RING);
    }
    let ramp = &pts[k - 1..=r];
    // Die Rampe muss auf dem Umlauf liegen (Helix der Kontur), sonst kann sie nicht mitwandern.
    let flat = |q: P3| [q[0], q[1], 0.0];
    let on_ring = |q: P3| ring.windows(2).map(|w| dist_seg(flat(q), flat(w[0].0), flat(w[1].0)).0).fold(f64::INFINITY, f64::min) < 0.01;
    if !ramp.iter().all(|(q, _)| on_ring(*q)) {
        return Err(NOT_RING);
    }
    Ok(Ring {
        z,
        drop: ramp[0].0[2] - z,
        ramp_len: ramp.windows(2).map(|w| xy_len(w[0].0, w[1].0)).sum(),
        ramp_feed: ramp.get(1).map_or(0.0, |q| q.1),
        pts: ring,
    })
}

/// Der Umlauf ab der Stelle, die `at` am nächsten liegt (geschlossen, erster = letzter Punkt).
fn rotate(ring: &[(P3, f64)], at: P3) -> Vec<(P3, f64)> {
    let (mut best, mut seg, mut tt) = (f64::INFINITY, 0usize, 0.0);
    for (i, w) in ring.windows(2).enumerate() {
        let (d, t) = dist_seg(at, w[0].0, w[1].0);
        if d < best {
            (best, seg, tt) = (d, i, t);
        }
    }
    let (a, b) = (ring[seg].0, ring[seg + 1].0);
    let q = [a[0] + (b[0] - a[0]) * tt, a[1] + (b[1] - a[1]) * tt, a[2] + (b[2] - a[2]) * tt];
    let n = ring.len() - 1;
    let mut r = vec![(q, 0.0)];
    r.extend_from_slice(&ring[seg + 1..=n]);
    r.extend_from_slice(&ring[1..=seg]);
    r.push((q, ring[seg + 1].1));
    r.dedup_by(|b, a| same(a.0, b.0));
    r
}

/// Andersherum: gleiche Punkte rückwärts, jede Bewegung behält ihren Vorschub.
fn reversed(pts: &[(P3, f64)]) -> Vec<(P3, f64)> {
    let m = pts.len() - 1;
    (0..=m).map(|j| (pts[m - j].0, if j == 0 { 0.0 } else { pts[m - j + 1].1 })).collect()
}

/// Ein geschlossener Durchgang aus Umlauf `ring` (beginnt und endet am Einstieg) und der Rampe
/// von `r`: die Rampe läuft auf dem Umlauf und endet am Einstieg.
fn with_ramp(r: &Ring, ring: Vec<(P3, f64)>) -> Pass {
    let q = ring[0].0;
    if r.drop < 1e-6 || r.ramp_len < 1e-6 {
        return from_points(q, &ring[1..], Entry::Plunge);
    }
    // Vom Einstieg rückwärts den Umlauf entlang, bis die Rampe lang genug ist.
    let n = ring.len() - 1;
    let mut back = vec![(q, 0.0)];
    let mut d = 0.0;
    let mut i = n;
    loop {
        let (a, b) = (ring[i].0, ring[i - 1].0);
        let l = xy_len(a, b);
        if d + l >= r.ramp_len - 1e-9 {
            let t = if l > 1e-12 { (r.ramp_len - d) / l } else { 0.0 };
            back.push(([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, r.z], r.ramp_len));
            break;
        }
        d += l;
        back.push((b, d));
        i = if i == 1 { n } else { i - 1 };
    }
    // Vorwärts, mit Höhe: oben am Anfang der Rampe, am Einstieg auf Umlaufhöhe.
    let ramp: Vec<P3> = back.iter().rev().map(|(p, dd)| [p[0], p[1], r.z + r.drop * dd / r.ramp_len]).collect();
    let mut pts: Vec<(P3, f64)> = ramp[1..].iter().map(|p| (*p, r.ramp_feed)).collect();
    pts.extend_from_slice(&ring[1..]);
    pts.dedup_by(|b, a| same(a.0, b.0));
    from_points(ramp[0], &pts, Entry::Plunge)
}

fn move_entry(p: &Pass, at: P3) -> Result<Pass, &'static str> {
    let r = ring_of(p)?;
    let ring = rotate(&r.pts, at);
    Ok(with_ramp(&r, ring))
}

fn reverse(p: &Pass) -> Result<Pass, &'static str> {
    if p.is_drill() {
        return Err("ein Loch hat keine Richtung");
    }
    if let Ok(r) = ring_of(p) {
        let ring = reversed(&r.pts);
        return Ok(with_ramp(&r, ring));
    }
    // Offener Durchgang: rückwärts, am bisherigen Ende senkrecht hinab.
    let pts = points(p, CHORD);
    let k = if p.entry == Entry::Rapid { plunge_len(&pts) } else { 1 };
    let cut = &pts[k - 1..];
    if cut.len() < 2 {
        return Err("der Durchgang hat keine Schnittbewegung");
    }
    let rev = reversed(cut);
    Ok(from_points(rev[0].0, &rev[1..], Entry::NewPlunge))
}

/// Teile eines Durchgangs innerhalb/außerhalb der Kette. Ein Teil, das mitten auf der Bahn
/// beginnt, kommt senkrecht von oben auf seinen Anfang.
fn trim(p: &Pass, path: &Path2, keep_inside: bool) -> Vec<Pass> {
    let poly = path.polyline();
    let keep = |q: P3| poly.contains([q[0], q[1]]) == keep_inside;
    if let Some(Move::Drill { x, y, .. }) = p.moves.first() {
        return if keep([*x, *y, 0.0]) { vec![p.clone()] } else { Vec::new() };
    }
    let pts = points(p, CHORD);
    let lerp = |a: P3, b: P3, t: f64| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
    let mut out = Vec::new();
    let mut crossed = false;
    let mut cur: Vec<(P3, f64)> = Vec::new();
    let mut orig = keep(pts[0].0);
    let finish = |cur: &mut Vec<(P3, f64)>, orig: bool, out: &mut Vec<Pass>| {
        if cur.len() >= 2 && cur.windows(2).any(|w| !same(w[0].0, w[1].0)) {
            out.push(if orig { from_points(p.start, &cur[1..], p.entry) } else { from_points(cur[0].0, &cur[1..], Entry::NewPlunge) });
        }
        cur.clear();
    };
    if orig {
        cur.push(pts[0]);
    }
    // Jedes Stück in kleinen Schritten abtasten (eine Gerade kann durch die Kette hindurch und
    // wieder hinaus laufen, ohne dass ein Endpunkt drin liegt); Grenzen durch Halbieren.
    for w in pts.windows(2) {
        let (a, b) = (w[0].0, w[1].0);
        let n = ((xy_len(a, b) / 0.3).ceil() as usize).max(1);
        let (mut t0, mut k0) = (0.0, keep(a));
        for s in 1..=n {
            let t1 = s as f64 / n as f64;
            let k1 = keep(if s == n { b } else { lerp(a, b, t1) });
            if k1 != k0 {
                crossed = true;
                let (mut lo, mut hi) = (t0, t1);
                for _ in 0..30 {
                    let m = 0.5 * (lo + hi);
                    if keep(lerp(a, b, m)) == k0 {
                        lo = m;
                    } else {
                        hi = m;
                    }
                }
                if k0 {
                    cur.push((lerp(a, b, lo), w[1].1));
                    finish(&mut cur, orig, &mut out);
                } else {
                    cur.push((lerp(a, b, hi), 0.0));
                }
                orig = false;
                k0 = k1;
            }
            t0 = t1;
        }
        if k0 {
            cur.push(w[1]);
        }
    }
    if !crossed {
        // Ganz drin (unverändert, mit Bögen) oder ganz draußen.
        return if keep(pts[0].0) { vec![p.clone()] } else { Vec::new() };
    }
    finish(&mut cur, orig, &mut out);
    out
}

/// 22: der Durchgang ohne das Stück zwischen den Stellen, die `a` und `b` am nächsten liegen
/// (in Fahrtrichtung geordnet): das Teil davor wie bisher, das dahinter kommt von oben.
fn cut_out(p: &Pass, a: P3, b: P3) -> Vec<Pass> {
    if p.is_drill() {
        return Vec::new();
    }
    let pts = points(p, CHORD);
    // Weg entlang des Durchgangs bis zur nächsten Stelle.
    let mut len = vec![0.0f64; pts.len()];
    for k in 1..pts.len() {
        len[k] = len[k - 1] + crate::toolpath::dist(pts[k - 1].0, pts[k].0);
    }
    let lerp = |q0: P3, q1: P3, t: f64| [q0[0] + (q1[0] - q0[0]) * t, q0[1] + (q1[1] - q0[1]) * t, q0[2] + (q1[2] - q0[2]) * t];
    let place = |at: P3| -> (usize, f64) {
        let mut best = (0usize, 0.0f64, f64::INFINITY);
        for k in 0..pts.len().saturating_sub(1) {
            let (d, t) = dist_seg(at, pts[k].0, pts[k + 1].0);
            if d < best.2 {
                best = (k, t, d);
            }
        }
        (best.0, best.1)
    };
    let (mut pa, mut pb) = (place(a), place(b));
    let s_of = |(k, t): (usize, f64)| len[k] + t * (len[(k + 1).min(len.len() - 1)] - len[k]);
    if s_of(pa) > s_of(pb) {
        std::mem::swap(&mut pa, &mut pb);
    }
    let mut out = Vec::new();
    // Davor: bis zur ersten Stelle.
    let qa = lerp(pts[pa.0].0, pts[(pa.0 + 1).min(pts.len() - 1)].0, pa.1);
    let mut before: Vec<(P3, f64)> = pts[1..=pa.0].to_vec();
    before.push((qa, pts[(pa.0 + 1).min(pts.len() - 1)].1));
    if s_of(pa) > 1e-3 {
        out.push(from_points(p.start, &before, p.entry));
    }
    // Dahinter: ab der zweiten Stelle, von oben.
    let qb = lerp(pts[pb.0].0, pts[(pb.0 + 1).min(pts.len() - 1)].0, pb.1);
    let after: Vec<(P3, f64)> = pts[(pb.0 + 1).min(pts.len() - 1)..].to_vec();
    if len[len.len() - 1] - s_of(pb) > 1e-3 && !after.is_empty() {
        out.push(from_points(qb, &after, Entry::NewPlunge));
    }
    out
}

/// Wo die Bahn schon war: je Zelle (0,5 mm) die tiefste Höhe.
#[derive(Default)]
struct Visited {
    low: std::collections::HashMap<(i64, i64), f64>,
}

impl Visited {
    const CELL: f64 = 0.5;

    fn key(x: f64, y: f64) -> (i64, i64) {
        ((x / Self::CELL).floor() as i64, (y / Self::CELL).floor() as i64)
    }

    fn add(&mut self, pts: &[(P3, f64)]) {
        let mut put = |q: P3| {
            let e = self.low.entry(Self::key(q[0], q[1])).or_insert(f64::INFINITY);
            *e = e.min(q[2]);
        };
        if let Some(first) = pts.first() {
            put(first.0);
        }
        for w in pts.windows(2) {
            let (a, b) = (w[0].0, w[1].0);
            let n = ((xy_len(a, b) / (0.5 * Self::CELL)).ceil() as usize).max(1);
            for k in 1..=n {
                let t = k as f64 / n as f64;
                put([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]);
            }
        }
    }

    /// Ob die Bahn neben `p` (bis etwa eine Zelle) schon mindestens so tief war.
    fn reached(&self, p: P3) -> bool {
        let (i, j) = Self::key(p[0], p[1]);
        (-1..=1).any(|di| (-1..=1).any(|dj| self.low.get(&(i + di, j + dj)).is_some_and(|z| *z <= p[2] + 1e-3)))
    }
}

/// Wendet die Änderungen an. `retract`/`clearance`: Höhen der Bearbeitung, `plunge`: Vorschub
/// fürs Eintauchen, `levels`: jede Ebene ein eigener Durchgang. Rückgabe: neue Bahn und Hinweise.
pub fn apply(tp: &Toolpath, edits: &[PathEdit], retract: f64, clearance: f64, plunge: f64, levels: bool) -> (Toolpath, Vec<String>) {
    if edits.is_empty() {
        return (tp.clone(), Vec::new());
    }
    let mut ps = passes(tp, levels);
    // Wo die gerechnete Bahn selbst senkrecht eintaucht (dort ist es in Ordnung).
    let mut been = Visited::default();
    for p in ps.iter().filter(|p| p.entry == Entry::Rapid && !p.is_drill()) {
        let pts = points(p, 0.05);
        been.add(&pts[plunge_len(&pts) - 1..plunge_len(&pts)]);
    }
    let mut notes = Vec::new();
    let pick = |ps: &[Pass], at: P3, what: &str, notes: &mut Vec<String>| -> Option<usize> {
        match nearest(ps, at) {
            Some((i, d)) if d <= PICK => Some(i),
            _ => {
                notes.push(format!("Bahn bearbeiten: {what} – bei X {} Y {} Z {} liegt kein Durchgang mehr (Bahn hat sich geändert?)", mm(at[0]), mm(at[1]), mm(at[2])));
                None
            }
        }
    };
    for e in edits {
        match e {
            PathEdit::DeletePass { at } => {
                if let Some(i) = pick(&ps, *at, "Durchgang löschen", &mut notes) {
                    ps.remove(i);
                }
            }
            PathEdit::MoveEntry { at } => {
                if let Some(i) = pick(&ps, *at, "Einstieg verschieben", &mut notes) {
                    match move_entry(&ps[i], *at) {
                        Ok(p) => ps[i] = p,
                        Err(w) => notes.push(format!("Bahn bearbeiten: Einstieg verschieben {w}")),
                    }
                }
            }
            PathEdit::Reverse { at } => {
                if let Some(i) = pick(&ps, *at, "Richtung umkehren", &mut notes) {
                    match reverse(&ps[i]) {
                        Ok(p) => ps[i] = p,
                        Err(w) => notes.push(format!("Bahn bearbeiten: Richtung umkehren {w}")),
                    }
                }
            }
            PathEdit::DeletePiece { from, to } => {
                if let Some(i) = pick(&ps, *from, "Stück löschen", &mut notes) {
                    if nearest(&ps, *to).is_none_or(|(j, d)| j != i || d > PICK) {
                        notes.push(format!("Bahn bearbeiten: Stück löschen – Anfang und Ende müssen auf demselben Durchgang liegen (bei X {} Y {} Z {})", mm(to[0]), mm(to[1]), mm(to[2])));
                    } else {
                        let rest = cut_out(&ps[i], *from, *to);
                        ps.splice(i..=i, rest);
                    }
                }
            }
            PathEdit::Trim { shape, keep_inside } => {
                let path = match shape.outline() {
                    Ok(p) => p,
                    Err(e) => {
                        notes.push(format!("Bahn bearbeiten: Kürzen – {e}"));
                        continue;
                    }
                };
                let before = !ps.is_empty();
                ps = ps.iter().flat_map(|p| trim(p, &path, *keep_inside)).collect();
                if ps.is_empty() && before {
                    notes.push("Bahn bearbeiten: nach dem Kürzen bleibt nichts von der Bahn".into());
                }
            }
        }
    }
    // Neu verbinden, wo zwei Durchgänge nicht mehr aneinander hängen: hoch, hinüber, hinab.
    // Wo der Fräser dabei senkrecht eintaucht, ohne dass ein Durchgang davor dort schon so tief
    // war, kommt ein Hinweis (das Material darüber ist dann noch da).
    let mut out = Toolpath::default();
    let mut at: Option<P3> = None;
    let mut prev_drill = false;
    let mut fresh: Vec<P3> = Vec::new();
    for p in &ps {
        let s = p.start;
        let joined = (p.entry != Entry::Rapid && at.is_some_and(|e| same(e, s))) || (prev_drill && p.is_drill());
        if !joined {
            let hs = retract.max(s[2]);
            let travel = match at {
                None => clearance.max(hs),
                Some(e) => hs.max(e[2]),
            };
            if let Some(e) = at
                && e[2] < travel - 1e-9
            {
                out.rapid([e[0], e[1], travel]);
            }
            out.rapid([s[0], s[1], travel]);
            if travel > hs + 1e-9 {
                out.rapid([s[0], s[1], hs]);
            }
            if hs > s[2] + 1e-9 {
                match p.entry {
                    Entry::Rapid => out.rapid(s),
                    _ => out.line(s, plunge),
                }
            }
            if p.entry != Entry::Rapid && !been.reached(s) {
                fresh.push(s);
            }
        }
        been.add(&points(p, 0.05));
        out.moves.extend(p.moves.iter().cloned());
        at = Some(p.end());
        prev_drill = p.is_drill();
    }
    if let Some(e) = at {
        out.rapid([e[0], e[1], clearance.max(e[2])]);
    }
    if let Some(f) = fresh.first() {
        notes.push(format!(
            "Bahn bearbeiten: der Fräser taucht jetzt an {} Stelle(n) senkrecht ins Material ein (z. B. X {} Y {} Z {}) – diese Bearbeitung war dort vorher nicht so tief; prüfen, ob dort schon Platz ist (vorgebohrt, Bearbeitung davor)",
            fresh.len(),
            mm(f[0]),
            mm(f[1]),
            mm(f[2])
        ));
    }
    (out, notes)
}

/// 17 Teil 4: die Durchgänge einer Bahn als Linien (zum Anklicken und Hervorheben im Fenster).
pub fn pass_lines(tp: &Toolpath, levels: bool) -> Vec<Vec<P3>> {
    passes(tp, levels).iter().map(pick_line).collect()
}

/// Welcher Durchgang (Nummer in [`pass_lines`]) `at` am nächsten liegt, höchstens [`PICK`] weg.
pub fn pass_at(tp: &Toolpath, levels: bool, at: P3) -> Option<usize> {
    nearest(&passes(tp, levels), at).filter(|(_, d)| *d <= PICK).map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(z: f64) -> Toolpath {
        let mut t = Toolpath::default();
        t.rapid([0.0, 0.0, 10.0]);
        t.rapid([0.0, 0.0, 5.0]);
        t.line([0.0, 0.0, z], 50.0);
        for q in [[10.0, 0.0], [10.0, 10.0], [0.0, 10.0], [0.0, 0.0]] {
            t.line([q[0], q[1], z], 200.0);
        }
        t.rapid([0.0, 0.0, 5.0]);
        t
    }

    fn two_squares() -> Toolpath {
        let mut t = square(-1.0);
        t.moves.extend(square(-2.0).moves.into_iter().skip(1));
        t.rapid([0.0, 0.0, 10.0]);
        t
    }

    fn cuts(t: &Toolpath) -> Vec<P3> {
        t.moves.iter().filter_map(|m| if let Move::Linear { to, .. } = m { Some(*to) } else { None }).collect()
    }

    fn no_diagonal_rapid_down(t: &Toolpath) {
        let mut at: Option<P3> = None;
        for m in &t.moves {
            if let (Move::Rapid(p), Some(a)) = (m, at) {
                assert!(p[2] >= a[2] - 1e-9 || xy_len(a, *p) < 1e-9, "Eilgang schräg hinab: {a:?} → {p:?}");
            }
            at = Some(end_of(m));
        }
    }

    #[test]
    fn delete_the_nearest_pass() {
        let (t, notes) = apply(&two_squares(), &[PathEdit::DeletePass { at: [5.0, 0.0, -2.0] }], 5.0, 10.0, 50.0, true);
        assert!(notes.is_empty(), "{notes:?}");
        let c = cuts(&t);
        assert!(c.iter().all(|q| q[2] > -1.0 - 1e-9), "nur Z −1 bleibt: {c:?}");
        no_diagonal_rapid_down(&t);
        // Weit weg: Hinweis, nichts geändert.
        let (t2, notes) = apply(&two_squares(), &[PathEdit::DeletePass { at: [50.0, 50.0, -2.0] }], 5.0, 10.0, 50.0, true);
        assert_eq!(notes.len(), 1);
        assert_eq!(cuts(&t2).len(), cuts(&two_squares()).len());
    }

    #[test]
    fn move_the_entry_and_reverse() {
        let (t, notes) = apply(&square(-1.0), &[PathEdit::MoveEntry { at: [10.0, 4.0, -1.0] }], 5.0, 10.0, 50.0, true);
        // Neue Stelle zum senkrechten Eintauchen: Hinweis.
        assert!(notes.len() == 1 && notes[0].contains("senkrecht"), "{notes:?}");
        no_diagonal_rapid_down(&t);
        let c = cuts(&t);
        assert!(same(c[0], [10.0, 4.0, -1.0]), "taucht bei X 10 Y 4 ein: {:?}", c[0]);
        assert!(same(*c.last().unwrap(), [10.0, 4.0, -1.0]), "und kommt dort wieder an");
        let len = |c: &[P3]| c.windows(2).map(|w| xy_len(w[0], w[1])).sum::<f64>();
        assert!((len(&c) - 40.0).abs() < 1e-6, "{}", len(&c));
        let (r, notes) = apply(&square(-1.0), &[PathEdit::Reverse { at: [5.0, 0.0, -1.0] }], 5.0, 10.0, 50.0, true);
        // Umgekehrt taucht er an derselben Stelle ein wie vorher: kein Hinweis.
        assert!(notes.is_empty(), "{notes:?}");
        let c = cuts(&r);
        // Vorher gegen den Uhrzeiger (0,0 → 10,0 → 10,10), jetzt im Uhrzeiger: nach dem
        // Eintauchen zuerst nach Y 10.
        assert!(same(c[0], [0.0, 0.0, -1.0]) && same(c[1], [0.0, 10.0, -1.0]), "umgekehrt: {:?}", &c[..3]);
    }

    #[test]
    fn trim_keeps_the_inside_and_comes_down_where_it_starts() {
        let mut t = Toolpath::default();
        t.rapid([0.0, 0.0, 5.0]);
        t.line([0.0, 0.0, -1.0], 50.0);
        t.line([20.0, 0.0, -1.0], 200.0);
        t.rapid([20.0, 0.0, 5.0]);
        let box_ = Shape::Rect { min: [5.0, -5.0], max: [15.0, 5.0], corner_radius: 0.0 };
        let (out, notes) = apply(&t, &[PathEdit::Trim { shape: box_.clone(), keep_inside: true }], 5.0, 10.0, 50.0, true);
        let c = cuts(&out);
        assert!(c.iter().all(|q| q[0] > 4.99 && q[0] < 15.01), "{c:?}");
        assert!((c.first().unwrap()[0] - 5.0).abs() < 1e-3 && (c.last().unwrap()[0] - 15.0).abs() < 1e-3);
        assert!(notes.iter().any(|n| n.contains("senkrecht")), "{notes:?}");
        no_diagonal_rapid_down(&out);
        // Außerhalb: zwei Stücke.
        let (out, _) = apply(&t, &[PathEdit::Trim { shape: box_, keep_inside: false }], 5.0, 10.0, 50.0, true);
        let c = cuts(&out);
        assert!(c.iter().all(|q| q[0] < 5.01 || q[0] > 14.99), "{c:?}");
        assert_eq!(passes(&out, true).len(), 2);
    }

    /// Kontur mit Helix: Ebene −1,5 und −3 hängen aneinander (zwei Durchgänge). Einstieg
    /// verschieben nimmt die Rampe mit, Umkehren legt sie andersherum.
    #[test]
    fn helix_levels_are_passes_and_the_ramp_moves_along() {
        let c = [20.0, 20.0];
        let mut t = Toolpath::default();
        t.rapid([25.0, 20.0, 15.0]);
        t.rapid([25.0, 20.0, 5.0]);
        t.line([25.0, 20.0, 0.0], 80.0);
        for (x, z) in [(15.0, -0.75), (25.0, -1.5), (15.0, -1.5), (25.0, -1.5), (15.0, -2.25), (25.0, -3.0), (15.0, -3.0), (25.0, -3.0)] {
            t.moves.push(Move::Arc { to: [x, 20.0, z], center: c, clockwise: false, feed: 250.0 });
        }
        t.rapid([25.0, 20.0, 15.0]);
        assert_eq!(passes(&t, true).len(), 2);
        assert_eq!(passes(&t, false).len(), 1);
        // Ebene 1 löschen: Ebene 2 taucht senkrecht bei Z −1,5 ein (Hinweis).
        let (d, notes) = apply(&t, &[PathEdit::DeletePass { at: [20.0, 25.0, -1.5] }], 5.0, 15.0, 80.0, true);
        assert!(notes.iter().any(|n| n.contains("senkrecht") && n.contains("Z -1,5")), "{notes:?}");
        assert!(cuts(&d).iter().all(|q| q[2] < -1.5 + 1e-9), "{:?}", cuts(&d));
        no_diagonal_rapid_down(&d);
        // Einstieg der Ebene 2 nach X 20 Y 15 (unten auf dem Kreis): Rampe endet dort auf −3.
        let (m, notes) = apply(&t, &[PathEdit::MoveEntry { at: [20.0, 15.0, -3.0] }], 5.0, 15.0, 80.0, true);
        assert!(notes.is_empty(), "{notes:?}");
        no_diagonal_rapid_down(&m);
        let ps = passes(&m, true);
        assert_eq!(ps.len(), 2, "Ebene 1 unverändert, Ebene 2 neu");
        let p2 = points(&ps[1], CHORD);
        let k = plunge_len(&p2);
        let p2 = &p2[k - 1..];
        let at_level = p2.iter().position(|(q, _)| (q[2] + 3.0).abs() < 1e-6).unwrap();
        assert!(xy_len(p2[at_level].0, [20.0, 15.0, 0.0]) < 1e-3, "Rampe endet am neuen Einstieg: {:?}", p2[at_level].0);
        assert!((p2[0].0[2] + 1.5).abs() < 1e-6, "Rampe beginnt auf −1,5: {:?}", p2[0].0);
        let ramp: f64 = p2[..=at_level].windows(2).map(|w| xy_len(w[0].0, w[1].0)).sum();
        assert!((ramp - std::f64::consts::PI * 10.0).abs() < 0.05, "Rampe wie vorher eine Runde: {ramp}");
        // Umkehren: Ebene 2 läuft im Uhrzeiger (Fläche negativ), Rampe auch.
        let (r, notes) = apply(&t, &[PathEdit::Reverse { at: [20.0, 25.0, -3.0] }], 5.0, 15.0, 80.0, true);
        assert!(notes.is_empty(), "{notes:?}");
        no_diagonal_rapid_down(&r);
        let ps = passes(&r, true);
        let p2 = points(&ps[1], CHORD);
        let k = plunge_len(&p2);
        let p2 = &p2[k - 1..];
        let area: f64 = p2.windows(2).map(|w| w[0].0[0] * w[1].0[1] - w[1].0[0] * w[0].0[1]).sum::<f64>() / 2.0;
        assert!(area < -100.0, "im Uhrzeiger: {area}");
        assert!((p2[0].0[2] + 1.5).abs() < 1e-6 && (p2.last().unwrap().0[2] + 3.0).abs() < 1e-6);
        // Ebene 1 gelöscht und Ebene 2 umgekehrt (in der App so gefunden): dann taucht er bei
        // Z −1,5 ins Volle – Hinweis, auch wenn die Ebene eine Rampe hat.
        let both = [PathEdit::DeletePass { at: [20.0, 25.0, -1.5] }, PathEdit::Reverse { at: [20.0, 25.0, -3.0] }];
        let (_, notes) = apply(&t, &both, 5.0, 15.0, 80.0, true);
        assert!(notes.iter().any(|n| n.contains("senkrecht") && n.contains("Z -1,5")), "{notes:?}");
    }
}

//! Kontur aus dem Modell (wie Fusion „Taschenauswahl“): aus einer angeklickten Kante wird die
//! geschlossene Kette in derselben Ebene gesucht und als Form erkannt – Kreis, Langloch,
//! Rechteck, sonst Polygon (Bögen als kurze Strecken).
//!
//! Eingabe sind die Kanten eines Körpers als Punktzüge (Weltkoordinaten, mm), so wie das
//! Anzeigenetz sie liefert. Ausgabe in Rohteil-Koordinaten: `origin` ist die linke vordere obere
//! Ecke des Rohteils (X nach rechts, Y nach hinten, Z0 = Oberkante).
use crate::geom2d::{P2, Shape};

type P3 = [f64; 3];

/// Was aus der angeklickten Kante wurde.
#[derive(Clone, Debug, PartialEq)]
pub struct PickedContour {
    /// Erkannte Form in Rohteil-Koordinaten.
    pub shape: Shape,
    /// Z der Kette relativ zur Rohteil-Oberkante (≤ 0: unterhalb).
    pub z: f64,
    /// Anzahl der Kanten der Kette.
    pub edges: usize,
}

fn d2(a: P3, b: P3) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Kreis durch drei Punkte (2D): Mitte und Radius.
fn circle3(a: P2, b: P2, c: P2) -> Option<(P2, f64)> {
    let d = 2.0 * (a[0] * (b[1] - c[1]) + b[0] * (c[1] - a[1]) + c[0] * (a[1] - b[1]));
    if d.abs() < 1e-12 {
        return None;
    }
    let sq = |p: P2| p[0] * p[0] + p[1] * p[1];
    let ux = (sq(a) * (b[1] - c[1]) + sq(b) * (c[1] - a[1]) + sq(c) * (a[1] - b[1])) / d;
    let uy = (sq(a) * (c[0] - b[0]) + sq(b) * (a[0] - c[0]) + sq(c) * (b[0] - a[0])) / d;
    let r = ((a[0] - ux).powi(2) + (a[1] - uy).powi(2)).sqrt();
    Some(([ux, uy], r))
}

/// Ein Kantenstück der Kette: gerade oder Bogen (Mitte, Radius).
#[derive(Clone, Debug)]
enum Piece {
    Line(P2, P2),
    Arc(P2, f64),
}

fn piece(points: &[P2], tol: f64) -> Option<Piece> {
    let (&a, &b) = (points.first()?, points.last()?);
    let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
    let off_line = |p: &P2| {
        if len < 1e-9 {
            return f64::INFINITY;
        }
        ((b[0] - a[0]) * (a[1] - p[1]) - (a[0] - p[0]) * (b[1] - a[1])).abs() / len
    };
    if points.len() == 2 || points.iter().all(|p| off_line(p) <= tol) {
        return Some(Piece::Line(a, b));
    }
    let m = points[points.len() / 2];
    // Geschlossener Kreis: Anfang = Ende, dann drei verteilte Punkte nehmen.
    let (p, q, r) = if len < tol { (points[0], points[points.len() / 3], points[2 * points.len() / 3]) } else { (a, m, b) };
    let (c, rad) = circle3(p, q, r)?;
    let on = points.iter().all(|p| (((p[0] - c[0]).powi(2) + (p[1] - c[1]).powi(2)).sqrt() - rad).abs() <= tol.max(rad * 0.01));
    on.then_some(Piece::Arc(c, rad))
}

/// Sucht die geschlossene Kette, zu der Kante `start` gehört (alle Kanten auf gleicher Höhe,
/// Enden verbunden) und erkennt die Form. `origin` = linke vordere obere Rohteil-Ecke (Welt).
pub fn contour_from_edge(edges: &[Vec<P3>], start: usize, origin: P3) -> Result<PickedContour, String> {
    let first = edges.get(start).filter(|e| e.len() >= 2).ok_or("Diese Kante gibt es nicht.")?;
    let z = first[0][2];
    let size = edges.iter().flatten().fold(0.0_f64, |m, p| m.max(p[0].abs()).max(p[1].abs()).max(p[2].abs())).max(1.0);
    let tol = (size * 1e-4).max(1e-3);
    if first.iter().any(|p| (p[2] - z).abs() > tol * 10.0) {
        return Err("Die Kante liegt nicht waagerecht. Bitte eine Kante am Rand der Tasche/des Lochs (oben oder unten) wählen.".into());
    }
    let flat: Vec<usize> = (0..edges.len()).filter(|i| edges[*i].len() >= 2 && edges[*i].iter().all(|p| (p[2] - z).abs() <= tol * 10.0)).collect();
    // Kette aufbauen: vom Ende der letzten Kante die nächste passende suchen.
    let mut chain: Vec<Vec<P3>> = vec![first.clone()];
    let mut used = vec![start];
    let join = tol * 50.0;
    for _ in 0..flat.len() {
        let (head, tail) = (chain[0][0], *chain.last().and_then(|e| e.last()).ok_or("leer")?);
        if d2(head, tail) <= join {
            break;
        }
        let next = flat.iter().filter(|i| !used.contains(i)).find_map(|&i| {
            let e = &edges[i];
            if d2(e[0], tail) <= join {
                Some((i, e.clone()))
            } else if d2(*e.last()?, tail) <= join {
                Some((i, e.iter().rev().copied().collect()))
            } else {
                None
            }
        });
        let Some((i, e)) = next else {
            return Err("Die Kontur ist nicht geschlossen (offene Kette). Offene Konturen kommen später.".into());
        };
        used.push(i);
        chain.push(e);
    }
    let (head, tail) = (chain[0][0], *chain.last().and_then(|e| e.last()).ok_or("leer")?);
    if d2(head, tail) > join {
        return Err("Die Kontur ist nicht geschlossen.".into());
    }
    let to2 = |p: &P3| [p[0] - origin[0], p[1] - origin[1]];
    let pieces: Vec<Piece> = chain.iter().filter_map(|e| piece(&e.iter().map(to2).collect::<Vec<_>>(), tol * 20.0)).collect();
    if pieces.len() != chain.len() {
        return Err("Form nicht erkannt.".into());
    }
    let zrel = z - origin[2];
    let n = chain.len();
    let shape = recognise(&pieces, &chain, &to2, tol * 20.0);
    shape.validate()?;
    Ok(PickedContour { shape, z: zrel, edges: n })
}

/// 9.2: Konturen einer angeklickten waagerechten Fläche (Fusion „Taschen“ / „Flächenkontur“):
/// alle geschlossenen Ketten ihres Randes, die äußere zuerst, dann die Inseln (Löcher in der
/// Fläche). `edges`/`edge_faces` wie im Anzeigenetz (Weltkoordinaten), `face` die Flächennummer.
pub fn face_contours(edges: &[Vec<P3>], edge_faces: &[Vec<u32>], face: u32, origin: P3) -> Result<Vec<PickedContour>, String> {
    let mine: Vec<Vec<P3>> = edges
        .iter()
        .zip(edge_faces)
        .filter(|(e, f)| f.contains(&face) && e.len() >= 2)
        .map(|(e, _)| e.clone())
        .collect();
    if mine.is_empty() {
        return Err("Zu dieser Fläche gibt es keine Kanten.".into());
    }
    let z = mine[0][0][2];
    let size = edges.iter().flatten().fold(0.0_f64, |m, p| m.max(p[0].abs()).max(p[1].abs()).max(p[2].abs())).max(1.0);
    let tol = (size * 1e-4).max(1e-3);
    if mine.iter().flatten().any(|p| (p[2] - z).abs() > tol * 10.0) {
        return Err("Die Fläche liegt nicht waagerecht. Bitte einen Taschenboden oder eine waagerechte Fläche anklicken.".into());
    }
    let mut used = vec![false; mine.len()];
    let mut out: Vec<PickedContour> = Vec::new();
    for i in 0..mine.len() {
        if used[i] {
            continue;
        }
        let c = contour_from_edge(&mine, i, origin)?;
        let outline = c.shape.outline()?.polyline_step(0.1);
        for (k, e) in mine.iter().enumerate() {
            if used[k] {
                continue;
            }
            let m = e[e.len() / 2];
            if outline.distance([m[0] - origin[0], m[1] - origin[1]]) <= tol * 200.0 {
                used[k] = true;
            }
        }
        used[i] = true;
        out.push(c);
    }
    let area = |c: &PickedContour| c.shape.bounds().map_or(0.0, |(lo, hi)| (hi[0] - lo[0]) * (hi[1] - lo[1]));
    out.sort_by(|a, b| area(b).total_cmp(&area(a)));
    Ok(out)
}

/// 6c2: ein Loch (Bohrung) im Modell, wie Fusion es beim Anklicken einer Lochfläche erkennt.
/// Rohteil-Koordinaten: Mitte, Durchmesser, Z oben und unten (Lochboden).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hole {
    pub center: P2,
    pub diameter: f64,
    pub top: f64,
    pub bottom: f64,
}

impl Hole {
    /// Ob der Punkt (Rohteil-Koordinaten) auf der Lochwand oder dem Lochrand liegt.
    pub fn touches(&self, p: P3) -> bool {
        let r = self.diameter / 2.0;
        let tol = (r * 0.06).max(0.05);
        let d = ((p[0] - self.center[0]).powi(2) + (p[1] - self.center[1]).powi(2)).sqrt();
        (d - r).abs() <= tol && p[2] >= self.bottom - tol && p[2] <= self.top + tol
    }

    pub fn same_diameter(&self, other: &Hole) -> bool {
        (self.diameter - other.diameter).abs() <= 0.01
    }
}

/// 6c2: alle runden geschlossenen Ketten des Körpers als Löcher. Gleiche Mitte und gleicher
/// Durchmesser in verschiedenen Höhen sind dasselbe Loch (oben = höchste, Boden = tiefste Kette).
/// Sortiert nach Y, dann X.
pub fn holes(edges: &[Vec<P3>], origin: P3) -> Vec<Hole> {
    let mut out: Vec<Hole> = Vec::new();
    for (i, e) in edges.iter().enumerate() {
        // Gerade Kanten (2 Punkte) gehören nie zu einem Kreis aus einem Stück; Kreise bestehen
        // im Anzeigenetz aus Bögen mit vielen Punkten.
        if e.len() < 3 {
            continue;
        }
        let Ok(c) = contour_from_edge(edges, i, origin) else { continue };
        let Shape::Circle { center, diameter } = c.shape else { continue };
        let same = |h: &Hole| ((h.center[0] - center[0]).powi(2) + (h.center[1] - center[1]).powi(2)).sqrt() <= 0.01 && (h.diameter - diameter).abs() <= 0.01;
        match out.iter_mut().find(|h| same(h)) {
            Some(h) => {
                h.top = h.top.max(c.z);
                h.bottom = h.bottom.min(c.z);
            }
            None => out.push(Hole { center, diameter, top: c.z, bottom: c.z }),
        }
    }
    out.sort_by(|a, b| a.center[1].total_cmp(&b.center[1]).then(a.center[0].total_cmp(&b.center[0])));
    out
}

/// Nachbarstücke zusammenfassen, die zum selben Bogen (gleiche Mitte, gleicher Radius) gehören –
/// das Modell teilt Kreise und Bögen oft in mehrere Kanten.
fn merged(pieces: &[Piece], tol: f64) -> Vec<Piece> {
    let same_arc = |a: &Piece, b: &Piece| match (a, b) {
        (Piece::Arc(c1, r1), Piece::Arc(c2, r2)) => {
            ((c1[0] - c2[0]).powi(2) + (c1[1] - c2[1]).powi(2)).sqrt() <= tol * 5.0 && (r1 - r2).abs() <= tol * 5.0
        }
        _ => false,
    };
    let mut out: Vec<Piece> = Vec::new();
    for p in pieces {
        if out.last().is_some_and(|l| same_arc(l, p)) {
            continue;
        }
        out.push(p.clone());
    }
    if out.len() > 1 && same_arc(&out[0], &out[out.len() - 1]) {
        out.pop();
    }
    out
}

/// Form über die Lage aller Punkte prüfen (unabhängig davon, wie das Netz die Kanten teilt):
/// Kreis, achsparalleles Langloch, achsparalleles Rechteck.
fn by_points(pts: &[P2], tol: f64) -> Option<Shape> {
    if pts.len() < 3 {
        return None;
    }
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in pts {
        lo = [lo[0].min(p[0]), lo[1].min(p[1])];
        hi = [hi[0].max(p[0]), hi[1].max(p[1])];
    }
    let (w, h) = (hi[0] - lo[0], hi[1] - lo[1]);
    let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    let dist = |p: &P2, q: P2| ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt();
    let tol = tol.max(w.max(h) * 2e-3);
    // Kreis
    if (w - h).abs() <= tol && pts.iter().all(|p| (dist(p, c) - w / 2.0).abs() <= tol) {
        // Die Netzpunkte liegen genau auf dem Kreis: ihr mittlerer Abstand ist der Radius.
        let r = pts.iter().map(|p| dist(p, c)).sum::<f64>() / pts.len() as f64;
        let round = |v: f64| (v * 1e4).round() / 1e4;
        return Some(Shape::Circle { center: [round(c[0]), round(c[1])], diameter: round(2.0 * r) });
    }
    // Langloch (achsparallel): alle Punkte im Abstand Breite/2 von der Mittellinie A–B.
    let (r, a, b) = if w > h { (h / 2.0, [lo[0] + h / 2.0, c[1]], [hi[0] - h / 2.0, c[1]]) } else { (w / 2.0, [c[0], lo[1] + w / 2.0], [c[0], hi[1] - w / 2.0]) };
    let seg = |p: &P2| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l2 = dx * dx + dy * dy;
        let t = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
        dist(p, [a[0] + t * dx, a[1] + t * dy])
    };
    if dist(&a, b) > tol && pts.iter().all(|p| (seg(p) - r).abs() <= tol) {
        let r = pts.iter().map(seg).sum::<f64>() / pts.len() as f64;
        let round = |v: f64| (v * 1e4).round() / 1e4;
        return Some(Shape::Slot { a: [round(a[0]), round(a[1])], b: [round(b[0]), round(b[1])], width: round(2.0 * r) });
    }
    // Rechteck (scharfe Ecken): alle Punkte auf dem Rand, alle vier Ecken getroffen.
    let on_edge = |p: &P2| (p[0] - lo[0]).abs() <= tol || (p[0] - hi[0]).abs() <= tol || (p[1] - lo[1]).abs() <= tol || (p[1] - hi[1]).abs() <= tol;
    let corners = [lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]];
    if pts.iter().all(on_edge) && corners.iter().all(|k| pts.iter().any(|p| dist(p, *k) <= tol)) {
        return Some(Shape::Rect { min: lo, max: hi, corner_radius: 0.0 });
    }
    None
}

fn recognise(pieces: &[Piece], chain: &[Vec<P3>], to2: &dyn Fn(&P3) -> P2, tol: f64) -> Shape {
    let all: Vec<P2> = chain.iter().flat_map(|e| e.iter().map(to2)).collect();
    if let Some(shape) = by_points(&all, tol) {
        return shape;
    }
    let per_edge = pieces;
    let pieces = &merged(pieces, tol);
    let arcs: Vec<(P2, f64)> = pieces.iter().filter_map(|p| if let Piece::Arc(c, r) = p { Some((*c, *r)) } else { None }).collect();
    let lines: Vec<(P2, P2)> = pieces.iter().filter_map(|p| if let Piece::Line(a, b) = p { Some((*a, *b)) } else { None }).collect();
    let same = |a: P2, b: P2| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt() <= tol * 5.0;
    // Kreis: nur Bögen mit gleicher Mitte und gleichem Radius.
    if lines.is_empty() && !arcs.is_empty() && arcs.iter().all(|(c, r)| same(*c, arcs[0].0) && (r - arcs[0].1).abs() <= tol * 5.0) {
        return Shape::Circle { center: arcs[0].0, diameter: 2.0 * arcs[0].1 };
    }
    // Langloch: zwei gleich große Bögen mit verschiedener Mitte + zwei Geraden.
    if arcs.len() == 2 && lines.len() == 2 && (arcs[0].1 - arcs[1].1).abs() <= tol * 5.0 && !same(arcs[0].0, arcs[1].0) {
        return Shape::Slot { a: arcs[0].0, b: arcs[1].0, width: arcs[0].1 + arcs[1].1 };
    }
    // Rechteck: vier achsparallele Geraden.
    let axis = |(a, b): &(P2, P2)| (a[0] - b[0]).abs() <= tol || (a[1] - b[1]).abs() <= tol;
    let pts: Vec<P2> = chain.iter().flat_map(|e| e.iter().map(to2)).collect();
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in &pts {
        lo = [lo[0].min(p[0]), lo[1].min(p[1])];
        hi = [hi[0].max(p[0]), hi[1].max(p[1])];
    }
    if arcs.is_empty() && lines.len() == 4 && lines.iter().all(axis) {
        return Shape::Rect { min: lo, max: hi, corner_radius: 0.0 };
    }
    // Rechteck mit gleich runden Ecken: 4 achsparallele Geraden + 4 gleiche Viertelbögen.
    if arcs.len() == 4 && lines.len() == 4 && lines.iter().all(axis) && arcs.iter().all(|(_, r)| (r - arcs[0].1).abs() <= tol * 5.0) {
        return Shape::Rect { min: lo, max: hi, corner_radius: arcs[0].1 };
    }
    // Sonst: Polygon. 19 (JAK 06.12.: Radien gefräst als Facetten): eine Kante, die ein
    // echter Kreisbogen ist, wird mit ihrer Mitte und ihrem Radius fein abgetastet (≤ 1 µm vom
    // Bogen) – der Versatz macht daraus wieder G2/G3. Andere Kanten mit ihren Punkten.
    let mut points: Vec<P2> = Vec::new();
    for (e, pc) in chain.iter().zip(per_edge) {
        let ep: Vec<P2> = e.iter().map(to2).collect();
        let fine = match pc {
            Piece::Arc(c, r) => fine_arc(&ep, *c, *r),
            Piece::Line(..) => None,
        };
        for p in fine.unwrap_or(ep) {
            if points.last().is_none_or(|q| ((q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2)).sqrt() > 1e-4) {
                points.push(p);
            }
        }
    }
    if points.len() > 1 {
        let (a, b) = (points[0], points[points.len() - 1]);
        if ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt() <= tol {
            points.pop();
        }
    }
    Shape::Polygon { points }
}

/// 19: the edge `ep` as fine points on its arc (centre `c`, radius `r`), if all its points lie on
/// it within 0,01 mm (else it is no true arc – a spline – and keeps its own points).
fn fine_arc(ep: &[P2], c: P2, r: f64) -> Option<Vec<P2>> {
    use crate::geom2d::{arc_step, dist};
    let (a, b) = (*ep.first()?, *ep.last()?);
    if ep.len() < 3 || dist(a, b) < 1e-6 || !ep.iter().all(|p| (dist(*p, c) - r).abs() <= 0.01) {
        return None;
    }
    let ang = |p: P2| (p[1] - c[1]).atan2(p[0] - c[0]);
    let a0 = ang(a);
    let ccw_to = |p: P2| (ang(p) - a0).rem_euclid(std::f64::consts::TAU);
    // Which way round: the middle of the edge lies on the way from a to b.
    let mid = ep[ep.len() / 2];
    let ccw = ccw_to(mid) < ccw_to(b);
    let sw = if ccw { ccw_to(b) } else { std::f64::consts::TAU - ccw_to(b) };
    let n = (sw / arc_step(r, 0.001)).ceil().clamp(1.0, 20_000.0) as usize;
    let sign = if ccw { 1.0 } else { -1.0 };
    let mut out = Vec::with_capacity(n + 1);
    out.push(a);
    for i in 1..n {
        let t = a0 + sign * sw * i as f64 / n as f64;
        out.push([c[0] + r * t.cos(), c[1] + r * t.sin()]);
    }
    out.push(b);
    Some(out)
}

/// 17 Teil 4: „Ausgewählter Punkt“ auf einer geraden (oder beliebigen nicht runden) Kante: ihr
/// Anfang, ihr Ende oder ihre Mitte (nach Länge) – was dem Klickpunkt `click` am nächsten ist.
pub fn point_on_edge(edge: &[P3], click: P3) -> Option<(P3, &'static str)> {
    let (first, last) = (*edge.first()?, *edge.last()?);
    if edge.len() < 2 {
        return None;
    }
    let len = |a: P3, b: P3| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
    let total: f64 = edge.windows(2).map(|w| len(w[0], w[1])).sum();
    // The middle by length along the polyline.
    let mut mid = first;
    let mut run = 0.0;
    for w in edge.windows(2) {
        let l = len(w[0], w[1]);
        if run + l >= total / 2.0 && l > 0.0 {
            let t = (total / 2.0 - run) / l;
            mid = [w[0][0] + (w[1][0] - w[0][0]) * t, w[0][1] + (w[1][1] - w[0][1]) * t, w[0][2] + (w[1][2] - w[0][2]) * t];
            break;
        }
        run += l;
    }
    let closed = len(first, last) <= total * 1e-6;
    let mut cands = vec![(mid, "Kantenmitte")];
    if !closed {
        cands.push((first, "Kantenende"));
        cands.push((last, "Kantenende"));
    }
    cands.into_iter().min_by(|a, b| len(a.0, click).total_cmp(&len(b.0, click)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arc(c: P2, r: f64, a0: f64, a1: f64, z: f64) -> Vec<P3> {
        (0..=24).map(|i| {
            let a = a0 + (a1 - a0) * f64::from(i) / 24.0;
            [c[0] + r * a.cos(), c[1] + r * a.sin(), z]
        }).collect()
    }

    #[test]
    fn floor_face_with_an_island() {
        // Boden einer Tasche 40 × 30 bei Z −5 (Fläche 3) mit einer runden Insel Ø10 in der Mitte.
        let z = -5.0;
        let mut edges = vec![
            vec![[0.0, 0.0, z], [40.0, 0.0, z]],
            vec![[40.0, 0.0, z], [40.0, 30.0, z]],
            vec![[40.0, 30.0, z], [0.0, 30.0, z]],
            vec![[0.0, 30.0, z], [0.0, 0.0, z]],
        ];
        edges.push(arc([20.0, 15.0], 5.0, 0.0, std::f64::consts::TAU, z));
        // Eine Kante einer anderen Fläche (oben).
        edges.push(vec![[0.0, 0.0, 0.0], [40.0, 0.0, 0.0]]);
        let faces = vec![vec![3, 1], vec![3, 2], vec![3, 4], vec![3, 5], vec![3, 6], vec![1, 7]];
        let got = face_contours(&edges, &faces, 3, [0.0, 0.0, 0.0]).unwrap();
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(matches!(got[0].shape, Shape::Rect { .. }), "{:?}", got[0].shape);
        assert!(matches!(got[1].shape, Shape::Circle { .. }), "{:?}", got[1].shape);
        assert!((got[0].z + 5.0).abs() < 1e-9);
        // Eine schräge Fläche geht nicht.
        let slanted = vec![vec![[0.0, 0.0, 0.0], [10.0, 0.0, -3.0]]];
        assert!(face_contours(&slanted, &[vec![9]], 9, [0.0; 3]).is_err());
    }

    #[test]
    fn circle_hole_in_plate() {
        use std::f64::consts::PI;
        // Platte 100 × 50 × 10 (Welt 0…100, 0…50, 0…10), Loch Ø25 bei 50/25, zwei Halbkreis-Kanten oben.
        let edges = vec![
            vec![[0.0, 0.0, 10.0], [100.0, 0.0, 10.0]],
            arc([50.0, 25.0], 12.5, 0.0, PI, 10.0),
            arc([50.0, 25.0], 12.5, PI, 2.0 * PI, 10.0),
        ];
        let c = contour_from_edge(&edges, 1, [0.0, 0.0, 10.0]).unwrap();
        let Shape::Circle { center, diameter } = c.shape else { panic!("{:?}", c.shape) };
        assert!((center[0] - 50.0).abs() < 1e-6 && (center[1] - 25.0).abs() < 1e-6);
        assert!((diameter - 25.0).abs() < 1e-6);
        assert!(c.z.abs() < 1e-9);
    }

    #[test]
    fn coarse_circle_keeps_exact_diameter() {
        use std::f64::consts::PI;
        // 7 Punkte pro Halbkreis: die äußersten Punkte treffen die Rundung nicht.
        let edges = vec![
            (0..=7).map(|i| { let a = PI * f64::from(i) / 7.0; [50.0 + 12.5 * a.cos(), 25.0 + 12.5 * a.sin(), 0.0] }).collect(),
            (0..=7).map(|i| { let a = PI + PI * f64::from(i) / 7.0; [50.0 + 12.5 * a.cos(), 25.0 + 12.5 * a.sin(), 0.0] }).collect::<Vec<_>>(),
        ];
        let c = contour_from_edge(&edges, 0, [0.0; 3]).unwrap();
        let Shape::Circle { diameter, .. } = c.shape else { panic!("{:?}", c.shape) };
        assert!((diameter - 25.0).abs() < 1e-3, "{diameter}");
    }

    #[test]
    fn slot_and_offset_origin() {
        use std::f64::consts::PI;
        // Langloch senkrecht: Mitten (20,15) und (20,35), Breite 8, unten auf Z = −5; Rohteil-Ecke bei (−10,−10,0).
        let z = -5.0;
        let edges = vec![
            arc([20.0, 35.0], 4.0, 0.0, PI, z),
            vec![[16.0, 35.0, z], [16.0, 15.0, z]],
            arc([20.0, 15.0], 4.0, PI, 2.0 * PI, z),
            vec![[24.0, 15.0, z], [24.0, 35.0, z]],
        ];
        let c = contour_from_edge(&edges, 2, [-10.0, -10.0, 0.0]).unwrap();
        let Shape::Slot { a, b, width } = c.shape else { panic!("{:?}", c.shape) };
        let mut ys = [a[1], b[1]];
        ys.sort_by(f64::total_cmp);
        assert!((a[0] - 30.0).abs() < 1e-6 && (ys[0] - 25.0).abs() < 1e-6 && (ys[1] - 45.0).abs() < 1e-6);
        assert!((width - 8.0).abs() < 1e-6);
        assert!((c.z + 5.0).abs() < 1e-9);
    }

    #[test]
    fn slot_with_split_arc() {
        use std::f64::consts::PI;
        // Wie im Modell: der obere Bogen ist in zwei Kanten geteilt (5 Kanten).
        let z = 10.0;
        let edges = vec![
            vec![[11.0, 35.0, z], [11.0, 15.0, z]],
            arc([15.0, 15.0], 4.0, PI, 2.0 * PI, z),
            vec![[19.0, 15.0, z], [19.0, 35.0, z]],
            arc([15.0, 35.0], 4.0, 0.0, PI / 2.0, z),
            arc([15.0, 35.0], 4.0, PI / 2.0, PI, z),
        ];
        let c = contour_from_edge(&edges, 0, [0.0, 0.0, 10.0]).unwrap();
        let Shape::Slot { a, b, width } = c.shape else { panic!("{:?}", c.shape) };
        assert!((width - 8.0).abs() < 1e-6 && (a[0] - 15.0).abs() < 1e-6 && (b[0] - 15.0).abs() < 1e-6);
        assert_eq!(c.edges, 5);
    }

    #[test]
    fn slot_with_tiny_arc_piece() {
        use std::f64::consts::PI;
        // Wie im echten Modell: ein Bogenstück hat nur zwei Punkte (sieht aus wie eine Gerade).
        let z = 10.0;
        let a = arc([15.0, 35.0], 4.0, 0.0, PI, z);
        let edges = vec![
            vec![[11.0, 35.0, z], [11.0, 15.0, z]],
            arc([15.0, 15.0], 4.0, PI, 2.0 * PI, z),
            vec![[19.0, 15.0, z], [19.0, 35.0, z]],
            vec![a[0], a[1]],
            a[1..].to_vec(),
        ];
        let c = contour_from_edge(&edges, 2, [0.0, 0.0, 10.0]).unwrap();
        assert!(matches!(c.shape, Shape::Slot { .. }), "{:?}", c.shape);
    }

    #[test]
    fn holes_in_a_plate_with_top_and_bottom() {
        use std::f64::consts::PI;
        // Platte 150 × 80 × 10 (Welt Z 0…10), zwei Löcher Ø6,6 durch bei 15/40 und 135/40, ein
        // Sackloch Ø4 bei 75/10 bis Z 4. Ursprung oben links vorne (0, 0, 10).
        let mut edges = vec![vec![[0.0, 0.0, 10.0], [150.0, 0.0, 10.0]], vec![[0.0, 0.0, 0.0], [150.0, 0.0, 0.0]]];
        for (c, d, zs) in [([15.0, 40.0], 6.6, [10.0, 0.0]), ([135.0, 40.0], 6.6, [10.0, 0.0]), ([75.0, 10.0], 4.0, [10.0, 4.0])] {
            for z in zs {
                edges.push(arc(c, d / 2.0, 0.0, PI, z));
                edges.push(arc(c, d / 2.0, PI, 2.0 * PI, z));
            }
        }
        let h = holes(&edges, [0.0, 0.0, 10.0]);
        assert_eq!(h.len(), 3, "{h:?}");
        assert!((h[0].diameter - 4.0).abs() < 1e-6 && (h[0].bottom + 6.0).abs() < 1e-9, "{:?}", h[0]);
        assert!((h[1].center[0] - 15.0).abs() < 1e-6 && (h[1].top).abs() < 1e-9 && (h[1].bottom + 10.0).abs() < 1e-9);
        assert!(h[1].same_diameter(&h[2]) && !h[0].same_diameter(&h[1]));
        // Ein Punkt auf der Lochwand (angeklickte Fläche) findet das Loch.
        assert!(h[2].touches([135.0 + 3.29, 40.0, -5.0]));
        assert!(!h[2].touches([135.0, 40.0, -5.0]), "die Mitte ist keine Wand");
        assert!(!h[0].touches([75.0 + 2.0, 10.0, -8.0]), "unter dem Sacklochboden");
    }

    #[test]
    fn rectangle_and_open_chain() {
        let z = 0.0;
        let edges = vec![
            vec![[0.0, 0.0, z], [30.0, 0.0, z]],
            vec![[30.0, 0.0, z], [30.0, 20.0, z]],
            vec![[30.0, 20.0, z], [0.0, 20.0, z]],
            vec![[0.0, 20.0, z], [0.0, 0.0, z]],
        ];
        let c = contour_from_edge(&edges, 0, [0.0, 0.0, 0.0]).unwrap();
        assert_eq!(c.shape, Shape::Rect { min: [0.0, 0.0], max: [30.0, 20.0], corner_radius: 0.0 });
        assert!(contour_from_edge(&edges[..2], 0, [0.0; 3]).is_err(), "offene Kette");
        assert!(contour_from_edge(&edges, 9, [0.0; 3]).is_err());
    }

    /// 17 Teil 4: Ausgewählter Punkt auf einer Kante – nahe am Ende das Ende, sonst die Mitte.
    #[test]
    fn a_point_on_an_edge_is_its_nearer_end_or_its_middle() {
        let e = vec![[0.0, 0.0, 5.0], [6.0, 0.0, 5.0], [10.0, 0.0, 5.0]];
        assert_eq!(point_on_edge(&e, [1.0, 0.2, 5.0]), Some(([0.0, 0.0, 5.0], "Kantenende")));
        assert_eq!(point_on_edge(&e, [9.0, 0.0, 5.0]), Some(([10.0, 0.0, 5.0], "Kantenende")));
        let (m, what) = point_on_edge(&e, [4.6, 0.0, 5.0]).unwrap();
        assert_eq!(what, "Kantenmitte");
        assert!((m[0] - 5.0).abs() < 1e-12 && m[1] == 0.0 && m[2] == 5.0, "{m:?}");
        assert_eq!(point_on_edge(&e[..1], [0.0; 3]), None);
    }
}

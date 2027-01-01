//! Solid JAK 17, Teil 2: Fusions Reiter „Geometrie“ der 3D-Strategien –
//! **Bearbeitungsgrenze** (Keine, Begrenzungsrahmen, Silhouette, Auswahl) mit
//! **Werkzeugeingrenzung** (Werkzeug innen, Werkzeugmitte auf Grenze, Werkzeug außen) und
//! **Zusätzlichem Versatz**, **Neigung** (Von/Bis Neigungswinkel) und **Flächen meiden**.
//!
//! Die Grenze schränkt ein, wo die Werkzeugmitte hin darf ([`Region`]). Schruppen und
//! HSC-Kontur planen damit von vornherein (Raster), die anderen Schlicht-Strategien schneiden
//! ihre Bahnen daran ab ([`Active::clip_runs`]) – genau an der Grenze, nicht nur am nächsten
//! Punkt.

use crate::geom2d::{Polyline, Shape};
use crate::program::Stock;
use crate::surface::{Cutter, TriMesh};
use crate::toolpath::P3;

/// Fusions „Begrenzungsmodus“.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum BoundaryMode {
    /// „Keine“: das ganze Rohteil.
    #[default]
    None,
    /// „Begrenzungsrahmen“: das Rechteck um das Modell (von oben).
    BoundingBox,
    /// „Silhouette“: der Schatten des Modells von oben.
    Silhouette,
    /// „Auswahl“: gewählte geschlossene Ketten (eine Kette in einer anderen ist ausgespart).
    Selection,
}

impl BoundaryMode {
    pub const ALL: [BoundaryMode; 4] = [BoundaryMode::None, BoundaryMode::BoundingBox, BoundaryMode::Silhouette, BoundaryMode::Selection];

    pub fn label(self) -> &'static str {
        match self {
            BoundaryMode::None => "Keine",
            BoundaryMode::BoundingBox => "Begrenzungsrahmen",
            BoundaryMode::Silhouette => "Silhouette",
            BoundaryMode::Selection => "Auswahl",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            BoundaryMode::None => "none",
            BoundaryMode::BoundingBox => "box",
            BoundaryMode::Silhouette => "silhouette",
            BoundaryMode::Selection => "selection",
        }
    }

    pub fn from_key(k: &str) -> Option<BoundaryMode> {
        BoundaryMode::ALL.into_iter().find(|m| m.key() == k)
    }
}

/// Fusions „Werkzeugeingrenzung“.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Containment {
    /// „Werkzeug innen“: das ganze Werkzeug bleibt in der Grenze.
    Inside,
    /// „Werkzeugmitte auf Grenze“.
    #[default]
    Center,
    /// „Werkzeug außen“: die Werkzeugkante darf bis an die Grenze von außen.
    Outside,
}

impl Containment {
    pub const ALL: [Containment; 3] = [Containment::Inside, Containment::Center, Containment::Outside];

    pub fn label(self) -> &'static str {
        match self {
            Containment::Inside => "Werkzeug innen",
            Containment::Center => "Werkzeugmitte auf Grenze",
            Containment::Outside => "Werkzeug außen",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Containment::Inside => "inside",
            Containment::Center => "center",
            Containment::Outside => "outside",
        }
    }

    pub fn from_key(k: &str) -> Option<Containment> {
        Containment::ALL.into_iter().find(|m| m.key() == k)
    }
}

/// Die Einschränkungen einer 3D-Bearbeitung.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Limits {
    pub mode: BoundaryMode,
    pub containment: Containment,
    /// „Zusätzlicher Versatz“, mm: positiv nach außen, bei „Werkzeug innen“ nach innen (wie
    /// Fusion).
    pub offset: f64,
    /// „Auswahl“: die Ketten (Werkstückkoordinaten).
    #[cfg_attr(feature = "serde", serde(default))]
    pub shapes: Vec<Shape>,
    /// „Neigung“: nur Flächen mit Neigung von … bis … Grad (0 waagerecht, 90 senkrecht).
    #[cfg_attr(feature = "serde", serde(default))]
    pub slope: Option<[f64; 2]>,
    /// „Flächen meiden“: Flächen des Modells (Nummern wie beim Anklicken).
    #[cfg_attr(feature = "serde", serde(default))]
    pub avoid: Vec<u32>,
    /// Abstand zu den gemiedenen Flächen, mm.
    #[cfg_attr(feature = "serde", serde(default))]
    pub avoid_gap: f64,
    /// 17 Teil 4, Ecken: nur wo das Referenzwerkzeug Rest lässt (beim Rechnen gesetzt, nicht
    /// gespeichert).
    #[cfg_attr(feature = "serde", serde(skip))]
    pub rest: Option<std::sync::Arc<RestMap>>,
}

/// 17 Teil 4, Ecken: wo das Referenzwerkzeug Rest lässt ([`crate::ops::corner::rest_map`]).
#[derive(Clone, Debug, PartialEq)]
pub struct RestMap {
    /// Wohin die Werkzeugmitte darf (bis an den Rest).
    pub region: Region,
    /// Je Rasterpunkt (Raster von `region`): wie hoch die Spitze dort höchstens steht, damit die
    /// Schneide noch Rest berührt, Werkstück-Z (−∞: keiner). Höher braucht das Werkzeug nicht.
    pub top: Vec<f32>,
}

impl RestMap {
    /// Whether the tool tip may be at `p`: near rest and not above it.
    pub fn allows(&self, p: P3) -> bool {
        if !self.region.allows(p[0], p[1]) {
            return false;
        }
        match &self.region {
            Region::Raster { x0, y0, g, nx, .. } => {
                let i = ((p[0] - x0) / g).round() as usize;
                let j = ((p[1] - y0) / g).round() as usize;
                self.top.get(j * nx + i).is_some_and(|t| p[2] <= *t as f64 + 0.05)
            }
            _ => true,
        }
    }
}

impl Limits {
    /// Nothing limited (as before 17).
    pub fn is_empty(&self) -> bool {
        self.mode == BoundaryMode::None && self.slope.is_none() && self.avoid.is_empty() && self.rest.is_none()
    }

    pub fn check(&self) -> Result<(), String> {
        if !(self.offset.is_finite() && self.offset.abs() <= 100.0) {
            return Err("Zusätzlicher Versatz −100 bis 100 mm".into());
        }
        if self.mode == BoundaryMode::Selection && self.shapes.is_empty() {
            return Err("Bearbeitungsgrenze „Auswahl“: erst eine geschlossene Kette am Modell anklicken".into());
        }
        if let Some([a, b]) = self.slope
            && !(a.is_finite() && b.is_finite() && (0.0..=90.0).contains(&a) && (0.0..=90.0).contains(&b) && a <= b)
        {
            return Err("Neigung: Von und Bis zwischen 0° und 90°, Von nicht größer als Bis".into());
        }
        if !(self.avoid_gap.is_finite() && (0.0..=50.0).contains(&self.avoid_gap)) {
            return Err("Flächen meiden: Abstand 0 bis 50 mm".into());
        }
        Ok(())
    }

    /// The limits ready to use for the `tool` (`cut`: the strategy's cutter, grown by the stock
    /// to leave – the surface the tool rides on).
    pub fn active<'a>(&self, mesh: &'a TriMesh, stock: &Stock, tool: Cutter, cut: Cutter) -> Result<Active<'a>, String> {
        self.check()?;
        let region = Region::new(self, mesh, stock, tool.radius)?;
        let avoid = if self.avoid.is_empty() {
            None
        } else {
            if mesh.faces.len() != mesh.tris.len() {
                return Err("Flächen meiden: das Modell kennt seine Flächen nicht (Teil neu öffnen)".into());
            }
            let tris: Vec<[P3; 3]> = mesh.tris.iter().zip(&mesh.faces).filter(|(_, f)| self.avoid.contains(f)).map(|(t, _)| *t).collect();
            if tris.is_empty() {
                return Err("Flächen meiden: die gewählten Flächen gibt es am Modell nicht mehr – neu anklicken".into());
            }
            Some(TriMesh::new(tris))
        };
        Ok(Active { region, rest: self.rest.clone(), slope: self.slope, avoid, gap: self.avoid_gap, tool, cut, mesh })
    }
}

/// Where the tool centre may go: the boundary moved by the containment and the offset.
#[derive(Clone, Debug, PartialEq)]
pub enum Region {
    All,
    /// Rectangle `lo`–`hi`, the centre allowed up to `d` outside it (negative: inside).
    Rect { lo: [f64; 2], hi: [f64; 2], d: f64 },
    /// Signed distance (mm, negative inside) to the boundary on a raster; allowed up to `d`.
    Raster { x0: f64, y0: f64, g: f64, nx: usize, ny: usize, sd: Vec<f32>, d: f64 },
}

impl Region {
    pub fn new(l: &Limits, mesh: &TriMesh, stock: &Stock, r: f64) -> Result<Region, String> {
        let d = match l.containment {
            Containment::Inside => -(r + l.offset),
            Containment::Center => l.offset,
            Containment::Outside => r + l.offset,
        };
        match l.mode {
            BoundaryMode::None => Ok(Region::All),
            BoundaryMode::BoundingBox => {
                if mesh.is_empty() {
                    return Err("Begrenzungsrahmen: im Setup ist kein Modell".into());
                }
                Ok(Region::Rect { lo: [mesh.min[0], mesh.min[1]], hi: [mesh.max[0], mesh.max[1]], d })
            }
            BoundaryMode::Silhouette | BoundaryMode::Selection => {
                let polys: Vec<Polyline> = l.shapes.iter().filter_map(|s| s.offset(0.0).ok().flatten()).map(|p| p.polyline_step(0.1)).collect();
                if l.mode == BoundaryMode::Silhouette && mesh.is_empty() {
                    return Err("Silhouette: im Setup ist kein Modell".into());
                }
                // The raster over the stock (and the model), with room for the offset.
                let m = d.abs() + 2.0;
                let (mut lo, mut hi) = ([stock.min[0], stock.min[1]], [stock.max[0], stock.max[1]]);
                if !mesh.is_empty() {
                    lo = [lo[0].min(mesh.min[0]), lo[1].min(mesh.min[1])];
                    hi = [hi[0].max(mesh.max[0]), hi[1].max(mesh.max[1])];
                }
                let (lo, hi) = ([lo[0] - m, lo[1] - m], [hi[0] + m, hi[1] + m]);
                let area = (hi[0] - lo[0]) * (hi[1] - lo[1]);
                let g = (area / 4_000_000.0).sqrt().max(0.1).min(0.5);
                let nx = ((hi[0] - lo[0]) / g).ceil() as usize + 1;
                let ny = ((hi[1] - lo[1]) / g).ceil() as usize + 1;
                let inside: Vec<bool> = (0..nx * ny)
                    .map(|k| {
                        let q = [lo[0] + (k % nx) as f64 * g, lo[1] + (k / nx) as f64 * g];
                        match l.mode {
                            BoundaryMode::Silhouette => mesh.covers(q[0], q[1]),
                            _ => polys.iter().filter(|p| p.contains(q)).count() % 2 == 1,
                        }
                    })
                    .collect();
                if !inside.iter().any(|i| *i) {
                    return Err(match l.mode {
                        BoundaryMode::Silhouette => "Silhouette: das Modell wirft keinen Schatten".into(),
                        _ => "Bearbeitungsgrenze „Auswahl“: die Ketten schließen keine Fläche ein".into(),
                    });
                }
                let din = crate::ops::mill3d::distance(&inside, nx, ny, g);
                let outside: Vec<bool> = inside.iter().map(|i| !i).collect();
                let dout = crate::ops::mill3d::distance(&outside, nx, ny, g);
                let half = g / 2.0;
                let sd = (0..nx * ny).map(|k| if inside[k] { -(din[k] - half).max(0.0) as f32 } else { (dout[k] - half).max(0.0) as f32 }).collect();
                Ok(Region::Raster { x0: lo[0], y0: lo[1], g, nx, ny, sd, d })
            }
        }
    }

    /// Whether the tool centre may be at `(x, y)`.
    pub fn allows(&self, x: f64, y: f64) -> bool {
        match self {
            Region::All => true,
            Region::Rect { lo, hi, d } => {
                let dx = (lo[0] - x).max(x - hi[0]);
                let dy = (lo[1] - y).max(y - hi[1]);
                let sd = if dx <= 0.0 && dy <= 0.0 { dx.max(dy) } else { dx.max(0.0).hypot(dy.max(0.0)) };
                sd <= *d + 1e-9
            }
            Region::Raster { x0, y0, g, nx, ny, sd, d } => {
                let i = ((x - x0) / g).round();
                let j = ((y - y0) / g).round();
                if i < 0.0 || j < 0.0 || i >= *nx as f64 || j >= *ny as f64 {
                    return false;
                }
                sd[j as usize * nx + i as usize] as f64 <= *d + 1e-6
            }
        }
    }
}

/// [`Limits`] ready for one strategy.
pub struct Active<'a> {
    region: Region,
    rest: Option<std::sync::Arc<RestMap>>,
    slope: Option<[f64; 2]>,
    avoid: Option<TriMesh>,
    gap: f64,
    tool: Cutter,
    cut: Cutter,
    mesh: &'a TriMesh,
}

impl Active<'_> {
    /// 23: so weit darf die Werkzeugmitte über den Rand der Grenze hinaus, mm (0: gar nicht).
    pub fn over(&self) -> f64 {
        match self.region {
            Region::All => 0.0,
            Region::Rect { d, .. } | Region::Raster { d, .. } => d.max(0.0),
        }
    }

    /// 29: keine Einschränkung in X/Y.
    pub fn anywhere(&self) -> bool {
        matches!(self.region, Region::All) && self.rest.is_none()
    }

    /// 20: Restbearbeitung (Ecken) aktiv.
    pub fn has_rest(&self) -> bool {
        self.rest.is_some()
    }

    /// 22: nur die Bearbeitungsgrenze (ohne den Rest von Ecken).
    pub fn bound_ok(&self, x: f64, y: f64) -> bool {
        self.region.allows(x, y)
    }

    /// Whether the tool centre may be at `(x, y)` (the boundary only).
    pub fn xy_ok(&self, x: f64, y: f64) -> bool {
        self.region.allows(x, y) && self.rest.as_ref().is_none_or(|r| r.region.allows(x, y))
    }

    /// Slope (degrees from horizontal) of the surface the tool rides on at `(x, y)`.
    fn slope_at(&self, x: f64, y: f64, buf: &mut Vec<u32>) -> Option<f64> {
        let h = (self.cut.radius * 0.25).clamp(0.05, 0.5);
        let z = |dx: f64, dy: f64, buf: &mut Vec<u32>| self.mesh.drop_with(self.cut, x + dx, y + dy, buf);
        let (a, b, c, d) = (z(-h, 0.0, buf)?, z(h, 0.0, buf)?, z(0.0, -h, buf)?, z(0.0, h, buf)?);
        Some(((b - a) / (2.0 * h)).hypot((d - c) / (2.0 * h)).atan().to_degrees())
    }

    /// Whether the tool may cut at `p` (tool tip): inside the boundary, on a slope in range and
    /// not within the gap of a face to avoid.
    pub fn ok(&self, p: P3, buf: &mut Vec<u32>) -> bool {
        self.rest.as_ref().is_none_or(|r| r.allows(p)) && self.xy_ok(p[0], p[1]) && self.ok_but_rest(p, buf)
    }

    /// [`Self::ok`] without the rest of Ecken (17 Teil 4).
    fn ok_but_rest(&self, p: P3, buf: &mut Vec<u32>) -> bool {
        if !self.region.allows(p[0], p[1]) {
            return false;
        }
        if let Some([lo, hi]) = self.slope {
            match self.slope_at(p[0], p[1], buf) {
                Some(a) if a >= lo - 1e-6 && a <= hi + 1e-6 => {}
                Some(_) => return false,
                None => {
                    if lo > 1e-6 {
                        return false;
                    }
                }
            }
        }
        if let Some(av) = &self.avoid
            && let Some(t) = av.drop_with(self.tool.grown(self.gap), p[0], p[1], buf)
            && p[2] < t + self.gap + 1e-6
        {
            return false;
        }
        true
    }

    /// The runs cut where the tool may not cut: checked every `step` mm along every piece,
    /// and where it changes the exact place found by halving. Pieces shorter than `step` go.
    /// 17 Teil 4, Ecken: a gap that only leaves the rest (boundary, slope and faces to avoid
    /// still fine) and is at most two tool diameters long is cut through – the run is a finished
    /// path there anyway, and a retract for every short gap would cost far more.
    pub fn clip_runs(&self, runs: Vec<Vec<P3>>, step: f64) -> Vec<Vec<P3>> {
        let mut buf = Vec::new();
        let step = step.clamp(0.02, 2.0);
        let bridge = if self.rest.is_some() { 4.0 * self.tool.radius } else { 0.0 };
        let mut out: Vec<Vec<P3>> = Vec::new();
        let lerp = |a: P3, b: P3, t: f64| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
        let dist = |a: P3, b: P3| (b[0] - a[0]).hypot(b[1] - a[1]).hypot(b[2] - a[2]);
        for run in runs {
            if run.is_empty() {
                continue;
            }
            // Places along the run: (segment, t); the parts where the tool may cut.
            let mut parts: Vec<((usize, f64), (usize, f64))> = Vec::new();
            let mut open: Option<(usize, f64)> = None;
            let mut was = self.ok(run[0], &mut buf);
            if was {
                open = Some((0, 0.0));
            }
            for (wi, w) in run.windows(2).enumerate() {
                let (a, b) = (w[0], w[1]);
                let n = ((dist(a, b) / step).ceil() as usize).max(1);
                let mut t_prev = 0.0;
                for k in 1..=n {
                    let t = k as f64 / n as f64;
                    let now = self.ok(lerp(a, b, t), &mut buf);
                    if now != was {
                        // Halve between t_prev and t for the place it changes.
                        let (mut lo, mut hi) = (t_prev, t);
                        for _ in 0..12 {
                            let m = (lo + hi) / 2.0;
                            if self.ok(lerp(a, b, m), &mut buf) == was {
                                lo = m;
                            } else {
                                hi = m;
                            }
                        }
                        if was {
                            if let Some(s) = open.take() {
                                parts.push((s, (wi, lo)));
                            }
                        } else {
                            open = Some((wi, hi));
                        }
                        was = now;
                    }
                    t_prev = t;
                }
            }
            if let Some(s) = open {
                parts.push((s, (run.len().saturating_sub(2), 1.0)));
            }
            let at = |(wi, t): (usize, f64)| if run.len() == 1 { run[0] } else { lerp(run[wi], run[wi + 1], t) };
            // The run between two places (both included).
            let between = |a: (usize, f64), b: (usize, f64)| -> Vec<P3> {
                let mut v = vec![at(a)];
                for k in a.0 + 1..=b.0 {
                    v.push(run[k]);
                }
                v.push(at(b));
                v.dedup_by(|q, p| dist(*p, *q) < 1e-9);
                v
            };
            // Short gaps that fail only for the rest: cut through.
            if bridge > 0.0 && parts.len() > 1 {
                let mut merged: Vec<((usize, f64), (usize, f64))> = vec![parts[0]];
                for &(s, e) in &parts[1..] {
                    let last = merged.len() - 1;
                    let gap = between(merged[last].1, s);
                    let len: f64 = gap.windows(2).map(|w| dist(w[0], w[1])).sum();
                    let fine = len <= bridge
                        && gap.windows(2).all(|w| {
                            let n = ((dist(w[0], w[1]) / step).ceil() as usize).max(1);
                            (0..=n).all(|k| self.ok_but_rest(lerp(w[0], w[1], k as f64 / n as f64), &mut buf))
                        });
                    if fine {
                        merged[last].1 = e;
                    } else {
                        merged.push((s, e));
                    }
                }
                parts = merged;
            }
            // A closed run (ring) cut at its seam: the last part goes on into the first one.
            let mut pieces: Vec<Vec<P3>> = Vec::new();
            let closed = run.len() > 2 && dist(run[0], run[run.len() - 1]) < 1e-6;
            if closed && parts.len() > 1 {
                let (first, last) = (parts[0], parts[parts.len() - 1]);
                let end = (run.len() - 2, 1.0);
                let (g1, g2) = (between(last.1, end), between((0, 0.0), first.0));
                let len: f64 = g1.windows(2).chain(g2.windows(2)).map(|w| dist(w[0], w[1])).sum();
                let fine = len <= bridge.max(1e-6)
                    && g1.windows(2).chain(g2.windows(2)).all(|w| {
                        let n = ((dist(w[0], w[1]) / step).ceil() as usize).max(1);
                        (0..=n).all(|k| self.ok_but_rest(lerp(w[0], w[1], k as f64 / n as f64), &mut buf))
                    });
                if fine {
                    let mut ring = between(last.0, end);
                    ring.extend(between((0, 0.0), first.1).into_iter().skip(1));
                    pieces.push(ring);
                    parts = parts[1..parts.len() - 1].to_vec();
                }
            }
            pieces.extend(parts.into_iter().map(|(s, e)| between(s, e)));
            for piece in pieces {
                let len: f64 = piece.windows(2).map(|w| dist(w[0], w[1])).sum();
                if piece.len() >= 2 && len >= step.min(0.1) {
                    out.push(piece);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plate() -> TriMesh {
        // A 40 × 20 block, 10 high, at X 0…40, Y 0…20.
        TriMesh::new(crate::surface::tests::block([0.0, 0.0, -10.0], [40.0, 20.0, 0.0]))
    }

    fn stock() -> Stock {
        Stock { min: [-5.0, -5.0, -10.0], max: [45.0, 25.0, 2.0] }
    }

    #[test]
    fn containment_moves_the_boundary_by_the_tool_radius() {
        let m = plate();
        let mut l = Limits { mode: BoundaryMode::BoundingBox, ..Limits::default() };
        for (c, inside_edge) in [(Containment::Inside, false), (Containment::Center, true), (Containment::Outside, true)] {
            l.containment = c;
            let r = Region::new(&l, &m, &stock(), 3.0).unwrap();
            assert_eq!(r.allows(0.0, 10.0), inside_edge, "{c:?}");
            assert!(r.allows(20.0, 10.0));
        }
        l.containment = Containment::Outside;
        let r = Region::new(&l, &m, &stock(), 3.0).unwrap();
        assert!(r.allows(-2.9, 10.0) && !r.allows(-3.1, 10.0));
        l.containment = Containment::Inside;
        l.offset = 1.0;
        let r = Region::new(&l, &m, &stock(), 3.0).unwrap();
        assert!(r.allows(4.1, 10.0) && !r.allows(3.9, 10.0));
        // Silhouette on the raster: the same within a raster cell.
        l.mode = BoundaryMode::Silhouette;
        l.offset = 0.0;
        l.containment = Containment::Outside;
        let r = Region::new(&l, &m, &stock(), 3.0).unwrap();
        assert!(r.allows(-2.6, 10.0) && !r.allows(-3.5, 10.0));
    }

    #[test]
    fn selection_with_an_island_and_clipped_runs() {
        let m = plate();
        let l = Limits {
            mode: BoundaryMode::Selection,
            shapes: vec![
                Shape::Rect { min: [0.0, 0.0], max: [40.0, 20.0], corner_radius: 0.0 },
                Shape::Circle { center: [20.0, 10.0], diameter: 8.0 },
            ],
            ..Limits::default()
        };
        let a = l.active(&m, &stock(), Cutter::new(3.0, 0.0), Cutter::new(3.0, 0.0)).unwrap();
        assert!(a.xy_ok(10.0, 10.0) && !a.xy_ok(20.0, 10.0) && !a.xy_ok(-1.0, 10.0));
        // A line across at Y 10: two pieces, cut at the island's edge (X 16 and 24).
        let runs = a.clip_runs(vec![vec![[-10.0, 10.0, 0.0], [50.0, 10.0, 0.0]]], 0.5);
        assert_eq!(runs.len(), 2, "{runs:?}");
        assert!((runs[0][0][0] - 0.0).abs() < 0.3 && (runs[0][1][0] - 16.0).abs() < 0.3, "{runs:?}");
        assert!((runs[1][0][0] - 24.0).abs() < 0.3 && (runs[1][1][0] - 40.0).abs() < 0.3, "{runs:?}");
    }

    #[test]
    fn slope_keeps_only_the_steep_or_the_flat() {
        // A ramp: Z rises 1 per 1 in X (45°) from X 10 to 20, flat before and after.
        let tris = vec![
            [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 20.0, 0.0]],
            [[0.0, 0.0, 0.0], [10.0, 20.0, 0.0], [0.0, 20.0, 0.0]],
            [[10.0, 0.0, 0.0], [20.0, 0.0, 10.0], [20.0, 20.0, 10.0]],
            [[10.0, 0.0, 0.0], [20.0, 20.0, 10.0], [10.0, 20.0, 0.0]],
            [[20.0, 0.0, 10.0], [30.0, 0.0, 10.0], [30.0, 20.0, 10.0]],
            [[20.0, 0.0, 10.0], [30.0, 20.0, 10.0], [20.0, 20.0, 10.0]],
        ];
        let m = TriMesh::new(tris);
        let ball = Cutter::new(1.0, 1.0);
        let st = Stock { min: [0.0, 0.0, -1.0], max: [30.0, 20.0, 11.0] };
        let steep = Limits { slope: Some([30.0, 90.0]), ..Limits::default() };
        let a = steep.active(&m, &st, ball, ball).unwrap();
        let mut buf = Vec::new();
        let z = |x: f64| m.drop(ball, x, 10.0).unwrap();
        assert!(a.ok([15.0, 10.0, z(15.0)], &mut buf));
        assert!(!a.ok([5.0, 10.0, z(5.0)], &mut buf) && !a.ok([25.0, 10.0, z(25.0)], &mut buf));
    }

    #[test]
    fn faces_to_avoid_keep_the_tool_away() {
        // Two faces side by side at Z 0: face 0 (X 0…10), face 1 (X 10…20) to avoid, gap 1.
        let tris = vec![
            [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 10.0, 0.0]],
            [[0.0, 0.0, 0.0], [10.0, 10.0, 0.0], [0.0, 10.0, 0.0]],
            [[10.0, 0.0, 0.0], [20.0, 0.0, 0.0], [20.0, 10.0, 0.0]],
            [[10.0, 0.0, 0.0], [20.0, 10.0, 0.0], [10.0, 10.0, 0.0]],
        ];
        let m = TriMesh::with_faces(tris, vec![0, 0, 1, 1]);
        let st = Stock { min: [0.0, 0.0, -1.0], max: [20.0, 10.0, 1.0] };
        let l = Limits { avoid: vec![1], avoid_gap: 1.0, ..Limits::default() };
        let c = Cutter::new(2.0, 0.0);
        let a = l.active(&m, &st, c, c).unwrap();
        let mut buf = Vec::new();
        // Tool Ø4 at X 5: its edge at X 7, 3 mm from face 1 – fine; at X 7.5 within the 1 mm gap.
        assert!(a.ok([5.0, 5.0, 0.0], &mut buf));
        assert!(!a.ok([7.5, 5.0, 0.0], &mut buf));
        assert!(!a.ok([15.0, 5.0, 0.0], &mut buf));
    }
}

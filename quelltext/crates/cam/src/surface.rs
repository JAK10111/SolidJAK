//! Solid JAK 7: the model as a triangle mesh for 3D strategies, and the „drop cutter“: how low
//! the tool tip may go at a point (x, y) without cutting into the model.
//!
//! Coordinates are work coordinates (mm), like the toolpaths.

use crate::toolpath::P3;

/// The shape of a milling cutter seen from the side: radius and corner radius.
/// Flat end mill: `corner = 0`; ball: `corner = radius`; bull nose in between.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cutter {
    pub radius: f64,
    pub corner: f64,
}

impl Cutter {
    pub fn new(radius: f64, corner: f64) -> Cutter {
        let radius = radius.max(0.001);
        Cutter { radius, corner: corner.clamp(0.0, radius) }
    }

    /// The cutter grown by `d` all round (for stock to leave): its tip lies `d` lower.
    pub fn grown(self, d: f64) -> Cutter {
        Cutter::new(self.radius + d, self.corner + d)
    }

    /// Height of the cutter's surface above its tip at distance `d` from its axis (`None`
    /// outside the cutter).
    pub fn height(self, d: f64) -> Option<f64> {
        if d > self.radius + 1e-12 {
            return None;
        }
        let flat = self.radius - self.corner;
        if d <= flat {
            return Some(0.0);
        }
        let e = (d - flat).min(self.corner);
        Some(self.corner - (self.corner * self.corner - e * e).max(0.0).sqrt())
    }
}

/// The model's triangles with a grid over XY for quick lookups.
#[derive(Clone, Default)]
pub struct TriMesh {
    pub tris: Vec<[P3; 3]>,
    pub min: P3,
    pub max: P3,
    cell: f64,
    nx: usize,
    ny: usize,
    bins: Vec<Vec<u32>>,
    /// 15: per triangle its XY box and highest Z (quick rejects in [`TriMesh::drop_with`]).
    boxes: Vec<[f64; 5]>,
    /// 17: per triangle the model face it belongs to (empty: not known).
    pub faces: Vec<u32>,
}

impl PartialEq for TriMesh {
    fn eq(&self, o: &TriMesh) -> bool {
        self.tris == o.tris
    }
}

impl std::fmt::Debug for TriMesh {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TriMesh({} Dreiecke, {:?} … {:?})", self.tris.len(), self.min, self.max)
    }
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

impl TriMesh {
    /// The mesh from triangles; degenerate ones are dropped.
    pub fn new(tris: Vec<[P3; 3]>) -> TriMesh {
        Self::with_faces(tris, Vec::new())
    }

    /// 17: the mesh from triangles and the model face of each (`faces` empty or one per
    /// triangle); degenerate ones are dropped with their face.
    pub fn with_faces(tris: Vec<[P3; 3]>, faces: Vec<u32>) -> TriMesh {
        let keep_faces = faces.len() == tris.len();
        let good = |t: &[P3; 3]| {
            t.iter().all(|p| p.iter().all(|c| c.is_finite())) && {
                let n = cross(sub(t[1], t[0]), sub(t[2], t[0]));
                dot(n, n) > 1e-18
            }
        };
        let faces: Vec<u32> = if keep_faces { tris.iter().zip(&faces).filter(|(t, _)| good(t)).map(|(_, f)| *f).collect() } else { Vec::new() };
        let tris: Vec<[P3; 3]> = tris.into_iter().filter(good).collect();
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for p in tris.iter().flatten() {
            for i in 0..3 {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
        if tris.is_empty() {
            return TriMesh::default();
        }
        // About 4 triangles per cell on average, cells not below 0.5 mm.
        let area = ((max[0] - min[0]) * (max[1] - min[1])).max(1.0);
        let cell = (area / (tris.len() as f64 / 4.0).max(1.0)).sqrt().clamp(0.5, 50.0);
        let nx = (((max[0] - min[0]) / cell).floor() as usize + 1).min(2000);
        let ny = (((max[1] - min[1]) / cell).floor() as usize + 1).min(2000);
        let cell = cell.max((max[0] - min[0]) / nx as f64).max((max[1] - min[1]) / ny as f64);
        let boxes = tris
            .iter()
            .map(|t| {
                [
                    t[0][0].min(t[1][0]).min(t[2][0]),
                    t[0][1].min(t[1][1]).min(t[2][1]),
                    t[0][0].max(t[1][0]).max(t[2][0]),
                    t[0][1].max(t[1][1]).max(t[2][1]),
                    t[0][2].max(t[1][2]).max(t[2][2]),
                ]
            })
            .collect();
        let mut m = TriMesh { tris, min, max, cell, nx, ny, bins: vec![Vec::new(); nx * ny], boxes, faces };
        for (i, t) in m.tris.iter().enumerate() {
            let lo = [t[0][0].min(t[1][0]).min(t[2][0]), t[0][1].min(t[1][1]).min(t[2][1])];
            let hi = [t[0][0].max(t[1][0]).max(t[2][0]), t[0][1].max(t[1][1]).max(t[2][1])];
            let (x0, y0) = m.index(lo);
            let (x1, y1) = m.index(hi);
            for y in y0..=y1 {
                for x in x0..=x1 {
                    m.bins[y * m.nx + x].push(i as u32);
                }
            }
        }
        m
    }

    pub fn is_empty(&self) -> bool {
        self.tris.is_empty()
    }

    fn index(&self, p: [f64; 2]) -> (usize, usize) {
        let x = ((p[0] - self.min[0]) / self.cell).floor().clamp(0.0, (self.nx - 1) as f64) as usize;
        let y = ((p[1] - self.min[1]) / self.cell).floor().clamp(0.0, (self.ny - 1) as f64) as usize;
        (x, y)
    }

    /// Triangles whose box meets the square of half size `r` around (x, y).
    fn near(&self, x: f64, y: f64, r: f64, out: &mut Vec<u32>) {
        out.clear();
        if self.tris.is_empty() || x + r < self.min[0] || x - r > self.max[0] || y + r < self.min[1] || y - r > self.max[1] {
            return;
        }
        let (x0, y0) = self.index([x - r, y - r]);
        let (x1, y1) = self.index([x + r, y + r]);
        for yy in y0..=y1 {
            for xx in x0..=x1 {
                out.extend_from_slice(&self.bins[yy * self.nx + xx]);
            }
        }
        if (x1 > x0) || (y1 > y0) {
            out.sort_unstable();
            out.dedup();
        }
    }

    /// The lowest Z the tip of `c` may have at (x, y) without cutting into the model; `None`
    /// where no triangle lies under the cutter.
    pub fn drop(&self, c: Cutter, x: f64, y: f64) -> Option<f64> {
        let mut buf = Vec::new();
        self.drop_with(c, x, y, &mut buf)
    }

    /// [`TriMesh::drop`] with a reusable buffer.
    pub fn drop_with(&self, c: Cutter, x: f64, y: f64, buf: &mut Vec<u32>) -> Option<f64> {
        self.near(x, y, c.radius, buf);
        let mut best: Option<f64> = None;
        fn put(best: &mut Option<f64>, t: f64) {
            if t.is_finite() {
                *best = Some(best.map_or(t, |b: f64| b.max(t)));
            }
        }
        let r = c.radius;
        let r2 = r * r;
        // 23: höher als „höchster Punkt des Dreiecks minus Werkzeugform an seiner nächsten Stelle“
        // hebt ein Dreieck die Spitze nie. Das mit der höchsten Grenze zuerst: danach fallen fast
        // alle anderen ohne Rechnen weg (gleiches Ergebnis, viel schneller).
        let limit = |i: u32| -> Option<f64> {
            let bx = &self.boxes[i as usize];
            let dx = (bx[0] - x).max(0.0).max(x - bx[2]);
            let dy = (bx[1] - y).max(0.0).max(y - bx[3]);
            let q = dx * dx + dy * dy;
            // Quick reject: triangle box farther than r.
            (q <= r2).then(|| bx[4] - c.height(q.sqrt()).unwrap_or(0.0) + 1e-9)
        };
        let mut first = (f64::NEG_INFINITY, 0);
        for (k, &i) in buf.iter().enumerate() {
            if let Some(l) = limit(i)
                && l > first.0
            {
                first = (l, k);
            }
        }
        if first.1 > 0 {
            buf.swap(0, first.1);
        }
        for &i in buf.iter() {
            let t = &self.tris[i as usize];
            if limit(i).is_none_or(|l| best.is_some_and(|b| b >= l)) {
                continue;
            }
            // Vertices.
            for v in t {
                let d = ((v[0] - x).powi(2) + (v[1] - y).powi(2)).sqrt();
                if let Some(h) = c.height(d) {
                    put(&mut best, v[2] - h);
                }
            }
            // Facet.
            if let Some(z) = facet(c, t, x, y) {
                put(&mut best, z);
            }
            // Edges.
            for k in 0..3 {
                if let Some(z) = edge(c, t[k], t[(k + 1) % 3], x, y) {
                    put(&mut best, z);
                }
            }
        }
        best
    }

    /// Z of every upward horizontal face (flat floors and tops), highest first, without repeats
    /// closer than 0,005 mm.
    pub fn flat_levels(&self) -> Vec<f64> {
        let mut zs: Vec<f64> = self
            .tris
            .iter()
            .filter_map(|t| {
                let n = cross(sub(t[1], t[0]), sub(t[2], t[0]));
                let l = dot(n, n).sqrt();
                (n[2] / l > 0.9999).then(|| (t[0][2] + t[1][2] + t[2][2]) / 3.0)
            })
            .collect();
        zs.sort_by(|a, b| b.total_cmp(a));
        zs.dedup_by(|a, b| (*a - *b).abs() < 0.005);
        zs
    }

    /// 23 (JAK 25.12.): ob das Werkzeug mit der Mitte (x, y) wirklich auf dem Modell aufliegt.
    /// Steht es genau einen Radius neben einer Wand, entscheidet sonst die Rundung der Zahlen, ob
    /// es deren obere oder nur deren untere Kante berührt – und die Bahn taucht neben dem Teil ab.
    pub fn rests(&self, c: Cutter, x: f64, y: f64, buf: &mut Vec<u32>) -> bool {
        const HAIR: f64 = 0.01;
        self.near(x, y, 0.0, buf);
        if buf.iter().any(|&i| inside_xy(&self.tris[i as usize], x, y, 1e-9)) {
            return true;
        }
        c.radius > 2.0 * HAIR && self.drop_with(Cutter::new(c.radius - HAIR, (c.corner - HAIR).max(0.0)), x, y, buf).is_some()
    }

    /// Whether (x, y) lies over the model (inside a triangle's shadow).
    pub fn covers(&self, x: f64, y: f64) -> bool {
        let mut buf = Vec::new();
        self.near(x, y, 0.0, &mut buf);
        buf.iter().any(|&i| inside_xy(&self.tris[i as usize], x, y, 1e-9))
    }
}

fn inside_xy(t: &[P3; 3], x: f64, y: f64, eps: f64) -> bool {
    let d = |a: P3, b: P3| (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
    let (d0, d1, d2) = (d(t[0], t[1]), d(t[1], t[2]), d(t[2], t[0]));
    let neg = d0 < -eps || d1 < -eps || d2 < -eps;
    let pos = d0 > eps || d1 > eps || d2 > eps;
    !(neg && pos)
}

/// Contact of the cutter with the inside of the triangle's plane.
fn facet(c: Cutter, t: &[P3; 3], x: f64, y: f64) -> Option<f64> {
    let mut n = cross(sub(t[1], t[0]), sub(t[2], t[0]));
    let l = dot(n, n).sqrt();
    n = [n[0] / l, n[1] / l, n[2] / l];
    if n[2] < 0.0 {
        n = [-n[0], -n[1], -n[2]];
    }
    if n[2] < 1e-9 {
        return None;
    }
    let ring = c.radius - c.corner;
    let h = (n[0] * n[0] + n[1] * n[1]).sqrt();
    let u = if h > 1e-12 { [-n[0] / h, -n[1] / h] } else { [0.0, 0.0] };
    let base = [x + ring * u[0], y + ring * u[1], 0.0];
    let tip = (c.corner - dot(n, sub(base, t[0]))) / n[2] - c.corner;
    // Contact point on the plane.
    let q = [base[0] - c.corner * n[0], base[1] - c.corner * n[1]];
    inside_xy(t, q[0], q[1], 1e-12).then_some(tip)
}

/// Contact of the cutter with the edge a–b: exact for flat cutters, otherwise sampled finely
/// and refined.
fn edge(c: Cutter, a: P3, b: P3, x: f64, y: f64) -> Option<f64> {
    let d = [b[0] - a[0], b[1] - a[1]];
    let len2 = d[0] * d[0] + d[1] * d[1];
    if len2 < 1e-18 {
        return None;
    }
    // Part of the edge whose XY lies within the cutter radius: solve |a + s d - p| = r.
    let f = [a[0] - x, a[1] - y];
    let bq = 2.0 * (f[0] * d[0] + f[1] * d[1]);
    let cq = f[0] * f[0] + f[1] * f[1] - c.radius * c.radius;
    let disc = bq * bq - 4.0 * len2 * cq;
    if disc < 0.0 {
        return None;
    }
    let sq = disc.sqrt();
    let s0 = ((-bq - sq) / (2.0 * len2)).max(0.0);
    let s1 = ((-bq + sq) / (2.0 * len2)).min(1.0);
    if s0 > s1 {
        return None;
    }
    let at = |s: f64| -> f64 {
        let px = a[0] + s * d[0] - x;
        let py = a[1] + s * d[1] - y;
        let z = a[2] + s * (b[2] - a[2]);
        match c.height((px * px + py * py).sqrt()) {
            Some(h) => z - h,
            None => f64::NEG_INFINITY,
        }
    };
    if c.corner <= 1e-12 {
        return Some(at(s0).max(at(s1)));
    }
    if c.corner >= c.radius - 1e-12 {
        // 23: Kugelfräser genau statt durch Abtasten: in der senkrechten Ebene der Kante ist die
        // Kugel ein Kreis; er berührt die Gerade dort, wo seine Steigung gleich ihrer ist. `at` ist
        // konkav – liegt die Stelle außerhalb, ist es das nähere Ende.
        let l = len2.sqrt();
        let mid = -bq / (2.0 * len2);
        let rho = sq / (2.0 * l);
        let m = (b[2] - a[2]) / l;
        let s = mid + rho * m / (1.0 + m * m).sqrt() / l;
        return Some(at(s.clamp(s0, s1)));
    }
    let span = (s1 - s0) * len2.sqrt();
    let n = ((span / (c.radius / 12.0)).ceil() as usize).clamp(2, 400);
    let mut best = (f64::NEG_INFINITY, s0);
    for i in 0..=n {
        let s = s0 + (s1 - s0) * i as f64 / n as f64;
        let v = at(s);
        if v > best.0 {
            best = (v, s);
        }
    }
    // Refine around the best sample (golden section).
    let step = (s1 - s0) / n as f64;
    let (mut lo, mut hi) = ((best.1 - step).max(s0), (best.1 + step).min(s1));
    for _ in 0..30 {
        let m1 = lo + (hi - lo) * 0.382;
        let m2 = lo + (hi - lo) * 0.618;
        if at(m1) < at(m2) {
            lo = m1;
        } else {
            hi = m2;
        }
    }
    Some(best.0.max(at((lo + hi) / 2.0)))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A box from `lo` to `hi` as 12 triangles.
    pub fn block(lo: P3, hi: P3) -> Vec<[P3; 3]> {
        let p = |i: usize| [if i & 1 == 0 { lo[0] } else { hi[0] }, if i & 2 == 0 { lo[1] } else { hi[1] }, if i & 4 == 0 { lo[2] } else { hi[2] }];
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]];
        quads.iter().flat_map(|q| [[p(q[0]), p(q[1]), p(q[2])], [p(q[0]), p(q[2]), p(q[3])]]).collect()
    }

    #[test]
    fn cutter_heights() {
        let ball = Cutter::new(3.0, 3.0);
        assert_eq!(ball.height(0.0), Some(0.0));
        assert!((ball.height(3.0).unwrap() - 3.0).abs() < 1e-12);
        let flat = Cutter::new(3.0, 0.0);
        assert_eq!(flat.height(2.9), Some(0.0));
        assert_eq!(flat.height(3.1), None);
        let bull = Cutter::new(3.0, 1.0);
        assert_eq!(bull.height(2.0), Some(0.0));
        assert!((bull.height(3.0).unwrap() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn drop_onto_a_block() {
        // Block 20 × 20 × 10, top Z 10.
        let m = TriMesh::new(block([0.0, 0.0, 0.0], [20.0, 20.0, 10.0]));
        let flat = Cutter::new(3.0, 0.0);
        let ball = Cutter::new(3.0, 3.0);
        // Over the top.
        assert!((m.drop(flat, 10.0, 10.0).unwrap() - 10.0).abs() < 1e-9);
        assert!((m.drop(ball, 10.0, 10.0).unwrap() - 10.0).abs() < 1e-9);
        // Beside the block, the flat cutter overlapping 1 mm: still on top.
        assert!((m.drop(flat, -2.0, 10.0).unwrap() - 10.0).abs() < 1e-9);
        // Ball at 2 mm outside: touches the top edge, tip at 10 − (3 − √5).
        let z = m.drop(ball, -2.0, 10.0).unwrap();
        assert!((z - (10.0 - (3.0 - 5f64.sqrt()))).abs() < 1e-6, "{z}");
        // Far away: nothing under the cutter.
        assert!(m.drop(flat, -10.0, 10.0).is_none());
        assert_eq!(m.flat_levels(), vec![10.0]);
        assert!(m.covers(5.0, 5.0) && !m.covers(-1.0, 5.0));
    }

    #[test]
    fn ball_on_a_slope() {
        // A ramp rising 1 in 2 along X: z = x/2 (plane through (0,0,0), (40,0,20), (0,40,0)).
        let tris = vec![[[0.0, 0.0, 0.0], [40.0, 0.0, 20.0], [40.0, 40.0, 20.0]], [[0.0, 0.0, 0.0], [40.0, 40.0, 20.0], [0.0, 40.0, 0.0]]];
        let m = TriMesh::new(tris);
        let r = 3.0;
        let z = m.drop(Cutter::new(r, r), 20.0, 20.0).unwrap();
        // Ball centre at distance r from the plane: tip = 10 + r(√(1+¼) − 1).
        let want = 10.0 + r * ((1.25f64).sqrt() - 1.0);
        assert!((z - want).abs() < 1e-6, "{z} {want}");
        let zf = m.drop(Cutter::new(r, 0.0), 20.0, 20.0).unwrap();
        assert!((zf - 11.5).abs() < 1e-6, "flat: uphill rim {zf}");
    }
}

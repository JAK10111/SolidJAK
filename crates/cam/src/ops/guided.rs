//! 23 (JAK 24.12.): Strategien mit Leitkurven – die in Fusion noch fehlten:
//!
//! - **Projektion** (Fusion „Trace“): die Werkzeugspitze fährt gewählte Kanten im Raum ab, mit
//!   axialem Versatz und mehreren Tiefen. Kennt das Modell nicht (soll hineinschneiden).
//! - **Materialeinfahrt** („Ramp“): wie 3D-Kontur, aber die Bahn sinkt entlang der Wand
//!   stetig von Ebene zu Ebene, statt in jeder Ebene neu einzutauchen.
//! - **Morph**: Bahnen längs zweier Kurven, die von der einen in die andere übergehen.
//! - **Blend**: Bahnen quer, von der einen Kurve zur anderen.
//! - **Leitkurven** („Flow“): Bahnen in der Richtung einer gewählten Fläche mit vier Seiten.
//! - **Morph-Spirale**: eine Spirale, die sich von der Mitte bis zum Umriss aufweitet.
//! - **Geodätische Linie**: Bahnen mit gleichem Abstand zu den gewählten Kurven, auf der Fläche
//!   gemessen.
//!
//! Bis auf die Projektion kommt jedes Z aus dem Drop-Cutter: das Modell wird nicht verletzt.
use super::*;

/// Die Strategien dieses Moduls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum GuidedPattern {
    Trace,
    Ramp,
    MorphedSpiral,
    Morph,
    Flow,
    Blend,
    Geodesic,
}

impl GuidedPattern {
    pub const ALL: [GuidedPattern; 7] =
        [GuidedPattern::Trace, GuidedPattern::Ramp, GuidedPattern::MorphedSpiral, GuidedPattern::Morph, GuidedPattern::Flow, GuidedPattern::Blend, GuidedPattern::Geodesic];

    pub fn label(self) -> &'static str {
        match self {
            GuidedPattern::Trace => "Projektion",
            GuidedPattern::Ramp => "Materialeinfahrt",
            GuidedPattern::MorphedSpiral => "Morph-Spirale",
            GuidedPattern::Morph => "Morph",
            GuidedPattern::Flow => "Leitkurven",
            GuidedPattern::Blend => "Blend",
            GuidedPattern::Geodesic => "Geodätische Linie",
        }
    }

    pub fn command(self) -> &'static str {
        match self {
            GuidedPattern::Trace => "cam.trace",
            GuidedPattern::Ramp => "cam.ramp",
            GuidedPattern::MorphedSpiral => "cam.morphed_spiral",
            GuidedPattern::Morph => "cam.morph",
            GuidedPattern::Flow => "cam.flow",
            GuidedPattern::Blend => "cam.blend",
            GuidedPattern::Geodesic => "cam.geodesic",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct GuidedParams {
    pub pattern: GuidedPattern,
    /// Angeklickte Kanten (Werkstück-Koordinaten); aneinanderstoßende werden verbunden.
    pub curves: Vec<Vec<P3>>,
    /// Leitkurven: die Nummer der gewählten Fläche.
    pub face: Option<u32>,
    pub top: Option<f64>,
    pub bottom: Option<f64>,
    /// Abstand der Bahnen (Materialeinfahrt: Tiefe je Umlauf). `None`: des Werkzeugs.
    pub stepover: Option<f64>,
    pub tolerance: f64,
    pub stock_to_leave: f64,
    /// Gleichlauf (Materialeinfahrt, Morph-Spirale, geschlossene Kurven).
    pub climb: bool,
    /// Hin und zurück (Morph, Leitkurven, Blend).
    pub both_ways: bool,
    /// Leitkurven: quer statt längs zur Fläche.
    pub across: bool,
    /// So weit fahren die Bahnen mindestens über die Kurven hinaus, mm. Von selbst geht es so weit
    /// hinaus, bis das Werkzeug die Fläche am Rand berührt ([`Rider::reach`]).
    pub overlap: f64,
    /// Projektion: Versatz der Spitze zur Kante, negativ = hinein, mm.
    pub axial_offset: f64,
    /// Projektion: Tiefe je Durchgang; `None`: des Werkzeugs.
    pub stepdown: Option<f64>,
    /// Materialeinfahrt: nur Wände, die mindestens so steil sind (Grad).
    pub min_slope: f64,
    /// Geodätische Linie: so weit von den Kurven weg; `None`: die ganze Fläche.
    pub distance: Option<f64>,
}

impl GuidedParams {
    pub fn new(pattern: GuidedPattern) -> Self {
        GuidedParams {
            pattern,
            curves: Vec::new(),
            face: None,
            top: None,
            bottom: None,
            stepover: None,
            tolerance: 0.01,
            stock_to_leave: 0.0,
            climb: true,
            both_ways: true,
            across: false,
            overlap: 0.0,
            axial_offset: 0.0,
            stepdown: None,
            min_slope: 30.0,
            distance: None,
        }
    }
}

type P2 = [f64; 2];

const MAX_ROWS: usize = 20_000;
/// Steiler zählt für den Bahnabstand nicht mehr (tan 76°): Wände sind für Materialeinfahrt.
const STEEPEST: f64 = 4.0;
/// Wo die Bahnen nach dem Weg auf der Fläche verteilt werden, zählt es bis hier (tan 87°): der
/// letzte Rest eines Bogens, der senkrecht ausläuft.
const STEEP_ROW: f64 = 20.0;

fn dist3(a: P3, b: P3) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn mix3(a: P3, b: P3, t: f64) -> P3 {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn mix(a: P2, b: P2, t: f64) -> P2 {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

fn dist(a: P2, b: P2) -> f64 {
    d2(a, b).sqrt()
}

/// Kanten, deren Enden zusammenstoßen, zu Linien verbunden: (Punkte, geschlossen). Geschlossene
/// Linien wiederholen den ersten Punkt am Ende.
pub fn join_curves(curves: &[Vec<P3>]) -> Vec<(Vec<P3>, bool)> {
    const JOIN: f64 = 0.05;
    let mut left: Vec<Vec<P3>> = curves
        .iter()
        .map(|c| {
            let mut c: Vec<P3> = c.iter().copied().filter(|p| p.iter().all(|v| v.is_finite())).collect();
            c.dedup_by(|a, b| dist3(*a, *b) < 1e-7);
            c
        })
        .filter(|c| c.len() >= 2)
        .collect();
    let mut out = Vec::new();
    while !left.is_empty() {
        let mut line = left.remove(0);
        loop {
            let (head, tail) = (line[0], line[line.len() - 1]);
            if line.len() > 2 && dist3(head, tail) <= JOIN {
                break;
            }
            let near = |c: &Vec<P3>, p: P3| (dist3(c[0], p) <= JOIN, dist3(c[c.len() - 1], p) <= JOIN);
            if let Some((i, rev)) = left.iter().enumerate().find_map(|(i, c)| match near(c, tail) {
                (true, _) => Some((i, false)),
                (_, true) => Some((i, true)),
                _ => None,
            }) {
                let mut c = left.remove(i);
                if rev {
                    c.reverse();
                }
                line.extend(c.into_iter().skip(1));
            } else if let Some((i, rev)) = left.iter().enumerate().find_map(|(i, c)| match near(c, head) {
                (_, true) => Some((i, false)),
                (true, _) => Some((i, true)),
                _ => None,
            }) {
                let mut c = left.remove(i);
                if rev {
                    c.reverse();
                }
                c.pop();
                c.extend(line);
                line = c;
            } else {
                break;
            }
        }
        let closed = line.len() > 3 && dist3(line[0], line[line.len() - 1]) <= JOIN;
        if closed {
            let n = line.len() - 1;
            line[n] = line[0];
        }
        out.push((line, closed));
    }
    out
}

/// Länge der Linie von oben gesehen bis zu jedem Punkt.
fn lengths(l: &[P2]) -> Vec<f64> {
    let mut v = vec![0.0];
    for w in l.windows(2) {
        v.push(v[v.len() - 1] + dist(w[0], w[1]));
    }
    v
}

/// `n + 1` Punkte mit gleichem Abstand entlang der Linie.
fn resample(l: &[P2], n: usize) -> Vec<P2> {
    let s = lengths(l);
    let total = s[s.len() - 1];
    let mut k = 0;
    (0..=n)
        .map(|i| {
            let want = total * i as f64 / n as f64;
            while k + 2 < l.len() && s[k + 1] < want {
                k += 1;
            }
            let d = s[k + 1] - s[k];
            mix(l[k], l[k + 1], if d > 1e-12 { ((want - s[k]) / d).clamp(0.0, 1.0) } else { 0.0 })
        })
        .collect()
}

fn xy(l: &[P3]) -> Vec<P2> {
    let mut v: Vec<P2> = l.iter().map(|p| [p[0], p[1]]).collect();
    v.dedup_by(|a, b| d2(*a, *b) < 1e-16);
    v
}

fn nearest_on(l: &[P2], p: P2) -> P2 {
    let mut best = (f64::INFINITY, l[0]);
    for w in l.windows(2) {
        let (dx, dy) = (w[1][0] - w[0][0], w[1][1] - w[0][1]);
        let q = dx * dx + dy * dy;
        let t = if q > 1e-18 { (((p[0] - w[0][0]) * dx + (p[1] - w[0][1]) * dy) / q).clamp(0.0, 1.0) } else { 0.0 };
        let c = mix(w[0], w[1], t);
        let d = d2(c, p);
        if d < best.0 {
            best = (d, c);
        }
    }
    best.1
}

/// Was alle Strategien am Modell brauchen.
struct Rider<'a> {
    su: &'a Setup,
    mesh: &'a TriMesh,
    cut: Cutter,
    lift: f64,
    top: f64,
    bottom: f64,
    tol: f64,
    /// So weit darf die Mitte neben das Rohteil.
    over: f64,
}

impl Rider<'_> {
    fn z(&self, q: P2, buf: &mut Vec<u32>) -> Option<f64> {
        let t = self.mesh.drop_with(self.cut, q[0], q[1], buf)?;
        self.mesh.rests(self.cut, q[0], q[1], buf).then(|| (t + self.lift).max(self.bottom))
    }

    /// Wo das Werkzeug mit der Mitte `q` die Fläche berührt, von `q` aus gesehen (von oben). In
    /// einer Ebene unter dem Schaftfräser: 0.
    fn touch(&self, q: P2, buf: &mut Vec<u32>) -> Option<P2> {
        const D: f64 = 0.05;
        let mut h = |x: f64, y: f64| self.mesh.drop_with(self.cut, q[0] + x, q[1] + y, buf);
        let slope = |a: Option<f64>, m: f64, b: Option<f64>| match (a, b) {
            (Some(a), Some(b)) => (b - a) / (2.0 * D),
            (Some(a), None) => (m - a) / D,
            (None, Some(b)) => (b - m) / D,
            (None, None) => 0.0,
        };
        let m = h(0.0, 0.0)?;
        let g = [slope(h(-D, 0.0), m, h(D, 0.0)), slope(h(0.0, -D), m, h(0.0, D))];
        let up = g[0].hypot(g[1]);
        if up < 1e-9 {
            return Some([0.0; 2]);
        }
        let flat = self.cut.radius - self.cut.corner;
        let sin = up / up.hypot(1.0);
        let r = flat * (sin / 0.02).min(1.0) + self.cut.corner * sin;
        Some([g[0] / up * r, g[1] / up * r])
    }

    /// 23 (JAK 25.12.): so weit muss die Mitte am Rand `e` in Richtung `u` (Länge 1) über die
    /// Kante hinaus, damit das Werkzeug die Fläche bis zur Kante berührt: 0 auf ebenen und nach
    /// außen ansteigenden Flächen, bis zum Radius, wo die Fläche am Rand senkrecht ausläuft.
    /// `m`: quer zur Kante nach außen (Länge 1); schräg dazu geht es entsprechend weiter.
    fn reach(&self, e: P2, u: P2, m: P2, buf: &mut Vec<u32>) -> f64 {
        const N: usize = 24;
        const NEAR: f64 = 0.02;
        let lean = dot(u, m).max(0.3);
        let far = self.cut.radius * 0.995 / lean;
        let mut prev: Option<(f64, f64)> = None;
        for k in 0..=N {
            let s = far * k as f64 / N as f64;
            let q = [e[0] + u[0] * s, e[1] + u[1] * s];
            // Wie weit vor der Kante die Berührstelle noch liegt (negativ).
            let Some(at) = self.touch(q, buf).map(|t| s * lean + dot(t, m)) else { return prev.map_or(0.0, |p| p.0) };
            if at >= -NEAR {
                return match prev {
                    Some((s0, a0)) if at - a0 > 1e-9 => s0 + (s - s0) * ((-NEAR - a0) / (at - a0)).clamp(0.0, 1.0),
                    _ => s,
                };
            }
            prev = Some((s, at));
        }
        far
    }

    /// [`reach`](Self::reach) entlang einer Kurve, geglättet (nie weniger als gebraucht); mindestens
    /// der Überlauf. `u`: die Richtung hinaus an jedem Punkt.
    fn reaches(&self, l: &[P2], u: &[P2], least: f64, closed: bool) -> Vec<f64> {
        let mut buf = Vec::new();
        let raw: Vec<f64> = l.iter().zip(u).map(|(e, u)| self.reach(*e, *u, *u, &mut buf).max(least)).collect();
        let n = raw.len() as i64;
        let long = lengths(l).last().copied().unwrap_or(0.0);
        let w = ((1.0 / (long / n.max(1) as f64).max(1e-6)).ceil() as i64).clamp(1, 20);
        // Nicht über eine scharfe Ecke hinweg (dort steht der Punkt zweimal, siehe `framed`): die
        // Seite nebenan braucht oft gar keinen Überstand.
        let corner = |i: i64| -> bool {
            let (a, b) = (i.rem_euclid(n) as usize, (i + 1).rem_euclid(n) as usize);
            dist(l[a], l[b]) < 1e-9 && dot(u[a], u[b]) < 0.94
        };
        let near = |i: i64| -> (i64, i64) {
            let may = |k: i64| closed || (0..n).contains(&k);
            let (mut a, mut b) = (i, i);
            while a > i - w && may(a - 1) && !corner(a - 1) {
                a -= 1;
            }
            while b < i + w && may(b + 1) && !corner(b) {
                b += 1;
            }
            (a, b)
        };
        let at = |v: &[f64], k: i64| v[k.rem_euclid(n) as usize];
        let most: Vec<f64> = (0..n).map(|i| { let (a, b) = near(i); (a..=b).map(|k| at(&raw, k)).fold(0.0, f64::max) }).collect();
        (0..n).map(|i| { let (a, b) = near(i); (a..=b).map(|k| at(&most, k)).sum::<f64>() / (b - a + 1) as f64 }).collect()
    }

    /// Eine offene Bahn an beiden Enden so weit verlängert, dass der Rand sauber wird. `rims`: die
    /// Richtung der Kante am Anfang und am Ende.
    fn lengthen(&self, l: &[P2], rims: [P2; 2], least: f64, buf: &mut Vec<u32>) -> Vec<P2> {
        if l.len() < 2 {
            return l.to_vec();
        }
        let mut end = |from: P2, to: P2, rim: P2| {
            let u = away(from, to);
            let d = self.reach(to, u, square(rim, u), buf).max(least);
            (d > 1e-6).then(|| [to[0] + u[0] * d, to[1] + u[1] * d])
        };
        let (a, b) = (end(l[1], l[0], rims[0]), end(l[l.len() - 2], l[l.len() - 1], rims[1]));
        a.into_iter().chain(l.iter().copied()).chain(b).collect()
    }

    /// Bahnen mit gleichem Abstand über die Fläche gemessen: die Stellen `t` zwischen 0 und 1.
    /// `at(c, t)`: der Punkt der Spalte `c` (von `cols`) bei `t`; es zählt die weiteste Spalte.
    fn places(&self, cols: usize, at: &(dyn Fn(usize, f64) -> P2 + Sync), so: f64) -> Result<Vec<f64>, String> {
        const MAX: usize = 4000;
        let long = (0..cols).map(|c| (0..32).map(|k| dist(at(c, k as f64 / 32.0), at(c, (k + 1) as f64 / 32.0))).sum::<f64>()).fold(0.0, f64::max);
        let n = ((long / (so / 4.0).clamp(0.02, 0.2)).ceil() as usize).clamp(32, MAX);
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 8);
        // Je Spalte der Weg von Stelle zu Stelle, über die Kerne verteilt.
        let most = std::thread::scope(|sc| {
            let jobs: Vec<_> = (0..cores)
                .map(|w| {
                    sc.spawn(move || {
                        let (mut m, mut buf) = (vec![0.0f64; n], Vec::new());
                        for c in (w..cols).step_by(cores) {
                            let mut prev = at(c, 0.0);
                            let mut pz = self.z(prev, &mut buf);
                            for (k, m) in m.iter_mut().enumerate() {
                                let q = at(c, (k + 1) as f64 / n as f64);
                                let z = self.z(q, &mut buf);
                                let flat = dist(prev, q);
                                let dz = pz.zip(z).map_or(0.0, |(a, b)| (a - b).abs().min(STEEP_ROW * flat));
                                *m = m.max(flat.hypot(dz));
                                (prev, pz) = (q, z);
                            }
                        }
                        m
                    })
                })
                .collect();
            let mut most = vec![0.0f64; n];
            for v in jobs.into_iter().filter_map(|j| j.join().ok()) {
                most.iter_mut().zip(v).for_each(|(a, b)| *a = a.max(b));
            }
            most
        });
        let mut sum = vec![0.0];
        for m in &most {
            sum.push(sum[sum.len() - 1] + m);
        }
        let total = sum[n];
        let rows = too_many((total / so - 1e-9).ceil() as usize)?;
        let mut k = 0;
        Ok((0..=rows)
            .map(|i| {
                let want = total * i as f64 / rows as f64;
                while k + 1 < n && sum[k + 1] < want {
                    k += 1;
                }
                let d = sum[k + 1] - sum[k];
                (k as f64 + if d > 1e-12 { ((want - sum[k]) / d).clamp(0.0, 1.0) } else { 0.0 }) / n as f64
            })
            .collect())
    }

    /// Eine Linie von oben aufs Modell gelegt; geteilt, wo nichts unter dem Werkzeug ist, wo das
    /// Modell über der Oberen Höhe liegt und neben dem Rohteil.
    fn lay(&self, pts: &[P2], runs: &mut Vec<Vec<P3>>) {
        let s = &self.su.stock;
        let o = self.over + 1e-9;
        let mut buf = Vec::new();
        let mut run: Vec<P3> = Vec::new();
        let mut flush = |run: &mut Vec<P3>, buf: &mut Vec<u32>| {
            if run.len() >= 2 {
                runs.push(detail(self.mesh, self.cut, self.lift, self.bottom, run, self.tol, buf));
            }
            run.clear();
        };
        for q in pts {
            let inside = q[0] >= s.min[0] - o && q[0] <= s.max[0] + o && q[1] >= s.min[1] - o && q[1] <= s.max[1] + o;
            match self.z(*q, &mut buf).filter(|z| inside && *z <= self.top + 1e-9) {
                Some(z) => run.push([q[0], q[1], z]),
                None => flush(&mut run, &mut buf),
            }
        }
        flush(&mut run, &mut buf);
    }

    /// Viele Linien, über die Kerne verteilt, in der gleichen Reihenfolge.
    fn lay_all(&self, rows: &[Vec<P2>]) -> Vec<Vec<P3>> {
        let n = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 8);
        let part = rows.len().div_ceil(n).max(1);
        std::thread::scope(|sc| {
            let jobs: Vec<_> = rows
                .chunks(part)
                .map(|c| {
                    sc.spawn(move || {
                        let mut runs = Vec::new();
                        c.iter().for_each(|r| self.lay(r, &mut runs));
                        runs
                    })
                })
                .collect();
            jobs.into_iter().flat_map(|j| j.join().unwrap_or_default()).collect()
        })
    }
}

/// Die Richtung von `from` nach `to`, Länge 1.
fn away(from: P2, to: P2) -> P2 {
    let n = dist(from, to).max(1e-9);
    [(to[0] - from[0]) / n, (to[1] - from[1]) / n]
}

fn dot(a: P2, b: P2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

/// Quer zur Kantenrichtung `rim`, auf der Seite von `u`; läuft `u` fast an der Kante entlang: `u`.
fn square(rim: P2, u: P2) -> P2 {
    let l = rim[0].hypot(rim[1]);
    if l < 1e-9 {
        return u;
    }
    let m = [-rim[1] / l, rim[0] / l];
    let c = dot(m, u);
    if c.abs() < 0.2 { u } else { [m[0] * c.signum(), m[1] * c.signum()] }
}

/// Quer zu einer Kurve hinaus, an jedem Punkt auf der Seite von `u`.
fn squares(l: &[P2], u: &[P2], closed: bool) -> Vec<P2> {
    let n = l.len();
    let ring = closed && n > 2 && dist(l[0], l[n - 1]) < 1e-9;
    (0..n)
        .map(|i| {
            let a = if i > 0 { l[i - 1] } else if ring { l[n - 2] } else { l[0] };
            let b = if i + 1 < n { l[i + 1] } else if ring { l[1] } else { l[n - 1] };
            square([b[0] - a[0], b[1] - a[1]], u[i])
        })
        .collect()
}

/// Eine Randlinie (Material links) mit der Richtung nach außen an jedem Punkt. An scharfen Ecken
/// nach außen steht der Punkt zweimal da, mit der Richtung jeder Seite. Geschlossen: ohne den
/// ersten Punkt noch einmal am Ende.
fn framed(l: &[P2], closed: bool, step: f64) -> (Vec<P2>, Vec<P2>) {
    let l: Vec<P2> = {
        let mut v = l.to_vec();
        v.dedup_by(|a, b| dist(*a, *b) < 1e-7);
        v
    };
    let k = l.len() - 1;
    let right = |i: usize| {
        let u = away(l[i], l[i + 1]);
        [u[1], -u[0]]
    };
    let (mut pts, mut out) = (Vec::new(), Vec::new());
    let last = if closed { k - 1 } else { k };
    for i in 0..=last {
        let before = if i > 0 { Some(right(i - 1)) } else { closed.then(|| right(k - 1)) };
        let after = if i < k { Some(right(i)) } else { closed.then(|| right(0)) };
        match (before, after) {
            (Some(a), Some(b)) if dot(a, b) < 0.94 && a[0] * b[1] - a[1] * b[0] > 0.0 => {
                pts.extend([l[i], l[i]]);
                out.extend([a, b]);
            }
            (Some(a), Some(b)) => {
                let m = [a[0] + b[0], a[1] + b[1]];
                pts.push(l[i]);
                out.push(if m[0].hypot(m[1]) > 1e-3 { away([0.0; 2], m) } else { a });
            }
            (Some(a), None) | (None, Some(a)) => {
                pts.push(l[i]);
                out.push(a);
            }
            (None, None) => {}
        }
        if i < k {
            let n = ((dist(l[i], l[i + 1]) / step).ceil() as usize).max(1);
            for j in 1..n {
                pts.push(mix(l[i], l[i + 1], j as f64 / n as f64));
                out.push(right(i));
            }
        }
    }
    (pts, out)
}

/// Der Umriss des Modells von oben (auch um Durchbrüche herum), Material links:
/// (Linie, geschlossen).
fn outline(mesh: &TriMesh) -> Vec<(Vec<P2>, bool)> {
    use std::collections::HashMap;
    let key3 = |p: P3| [(p[0] * 1e4).round() as i64, (p[1] * 1e4).round() as i64, (p[2] * 1e4).round() as i64];
    let key = |p: P2| [(p[0] * 1e4).round() as i64, (p[1] * 1e4).round() as i64];
    // Kanten zwischen einem Dreieck, das nach oben zeigt, und einem, das es nicht tut.
    let mut count: HashMap<_, (usize, P2, P2)> = HashMap::new();
    for t in &mesh.tris {
        let q = [[t[0][0], t[0][1]], [t[1][0], t[1][1]], [t[2][0], t[2][1]]];
        let up = (q[1][0] - q[0][0]) * (q[2][1] - q[0][1]) - (q[1][1] - q[0][1]) * (q[2][0] - q[0][0]);
        if up <= 1e-9 {
            continue;
        }
        for k in 0..3 {
            let (a, b) = (key3(t[k]), key3(t[(k + 1) % 3]));
            if a != b {
                count.entry(if a < b { (a, b) } else { (b, a) }).or_insert((0, q[k], q[(k + 1) % 3])).0 += 1;
            }
        }
    }
    let tip = Cutter::new(0.001, 0.0);
    let mut buf = Vec::new();
    let mut edges: Vec<(P2, P2)> = count
        .into_values()
        .filter(|(n, a, b)| *n == 1 && key(*a) != key(*b))
        .map(|(_, a, b)| (a, b))
        // Wirklich am Rand: gleich daneben ist nichts mehr.
        .filter(|(a, b)| {
            let (m, u) = (mix(*a, *b, 0.5), away(*a, *b));
            mesh.drop_with(tip, m[0] + u[1] * 0.01, m[1] - u[0] * 0.01, &mut buf).is_none()
        })
        .collect();
    edges.sort_by_key(|(a, b)| (key(*a), key(*b)));
    edges.dedup_by_key(|(a, b)| (key(*a), key(*b)));
    let mut from: HashMap<[i64; 2], Vec<usize>> = HashMap::new();
    let mut into: HashMap<[i64; 2], usize> = HashMap::new();
    for (i, (a, b)) in edges.iter().enumerate() {
        from.entry(key(*a)).or_default().push(i);
        *into.entry(key(*b)).or_default() += 1;
    }
    let mut used = vec![false; edges.len()];
    let mut lines = Vec::new();
    // Zuerst, wo eine offene Linie anfängt; was übrig bleibt, sind Ringe.
    let starts: Vec<usize> = (0..edges.len()).filter(|i| !into.contains_key(&key(edges[*i].0))).chain(0..edges.len()).collect();
    for s in starts {
        if used[s] {
            continue;
        }
        used[s] = true;
        let mut l = vec![edges[s].0, edges[s].1];
        while let Some(i) = from.get(&key(l[l.len() - 1])).and_then(|v| v.iter().copied().find(|i| !used[*i])) {
            used[i] = true;
            l.push(edges[i].1);
        }
        let ring = key(l[0]) == key(l[l.len() - 1]);
        lines.push((l, ring));
    }
    lines
}

/// Jeder Punkt um seinen Wert in seine Richtung verschoben.
fn pushed(l: &[P2], u: &[P2], d: &[f64]) -> Vec<P2> {
    l.iter().zip(u).zip(d).map(|((q, u), d)| [q[0] + u[0] * d, q[1] + u[1] * d]).collect()
}

/// Rechnet eine Strategie dieses Moduls.
#[allow(clippy::too_many_arguments)]
pub fn guided(su: &Setup, tool: &Tool, p: &GuidedParams, mesh: Option<&TriMesh>, feed: f64, plunge: f64, stepover: f64, stepdown: f64, lim: Option<&Limits>) -> Result<Out, String> {
    if p.pattern == GuidedPattern::Trace {
        return trace(su, tool, p, mesh, feed, plunge, stepdown);
    }
    let mesh = mesh.filter(|m| !m.is_empty()).ok_or("im Setup ist kein Modell (3D braucht das Modell)")?;
    let c = cutter(tool)?;
    let so = p.stepover.unwrap_or(if p.pattern == GuidedPattern::Ramp { stepdown } else { stepover });
    if !(so >= 0.01 && so <= 2.0 * c.radius.max(5.0)) {
        return Err("Zustellung zwischen 0,01 mm und dem Werkzeugdurchmesser".into());
    }
    if !(p.stock_to_leave >= 0.0) {
        return Err("Aufmaß darf nicht negativ sein".into());
    }
    if !(0.0..=100.0).contains(&p.overlap) {
        return Err("Überlauf: 0 bis 100 mm".into());
    }
    let bottom = p.bottom.unwrap_or(mesh.min[2]);
    let top = p.top.unwrap_or(su.stock.top());
    if !(bottom < top) {
        return Err("Endhöhe muss unter der Oberen Höhe liegen".into());
    }
    let cut = c.grown(p.stock_to_leave);
    let act = limits(p.pattern.label(), lim, mesh, su, c, cut)?;
    let act = act.as_ref();
    let rd = Rider { su, mesh, cut, lift: p.stock_to_leave, top, bottom, tol: p.tolerance.clamp(0.001, 1.0), over: (p.overlap + 1e-6).max(cut.radius).max(beyond(lim, c.radius)) };
    let step = (c.radius / 4.0).clamp(0.05, 0.5);
    let mut warnings = Vec::new();
    let mut link = p.both_ways;
    let mut runs = match p.pattern {
        GuidedPattern::Morph | GuidedPattern::Blend => {
            let (a, b, closed) = pair(&p.curves, step)?;
            if p.pattern == GuidedPattern::Morph { along(&rd, &a, &b, closed, so, p)? } else { over_to(&rd, &a, &b, closed, so, step, p)? }
        }
        GuidedPattern::Flow => flow(&rd, so, step, p)?,
        GuidedPattern::MorphedSpiral => {
            link = true;
            spiral(&rd, so, step, p)?
        }
        GuidedPattern::Geodesic => {
            link = true;
            geodesic(&rd, so, p, act)?
        }
        GuidedPattern::Ramp => {
            link = false;
            ramp(&rd, so, p, act, &mut warnings)?
        }
        GuidedPattern::Trace => unreachable!(),
    };
    if let Some(a) = act {
        runs = a.clip_runs(runs, step);
    }
    runs.retain(|r| r.len() >= 2);
    if runs.is_empty() {
        return Err("keine Bahn – das Modell liegt nicht unter dem Bereich (Höhen und Bearbeitungsgrenze prüfen)".into());
    }
    let near = if p.pattern == GuidedPattern::Geodesic { so.min(c.radius) } else { so };
    let tp = follow_runs_with(su, &runs, mesh, cut, p.stock_to_leave, bottom, rd.tol, near, step, feed, plunge, link, act, true);
    Ok(Out { toolpath: tp, warnings })
}

/// Projektion: so tief darf es gewollt ins Teil gehen (die Simulation meldet erst mehr).
pub fn trace_depth(p: &GuidedParams) -> f64 {
    (-p.axial_offset).max(0.0) + 0.2
}

/// Projektion: die Spitze entlang der Kanten.
fn trace(su: &Setup, tool: &Tool, p: &GuidedParams, mesh: Option<&TriMesh>, feed: f64, plunge: f64, stepdown: f64) -> Result<Out, String> {
    let lines = join_curves(&p.curves);
    if lines.is_empty() {
        return Err("erst Kanten am Modell anklicken".into());
    }
    let deep = p.axial_offset;
    if !(deep.is_finite() && deep.abs() <= 100.0) {
        return Err("Axialer Versatz: −100 bis 100 mm".into());
    }
    let levels = if deep < 0.0 { crate::ops::levels(0.0, deep, p.stepdown.unwrap_or(stepdown)) } else { vec![deep] };
    if levels.len() > 1000 {
        return Err("über 1000 Durchgänge – Tiefe je Durchgang größer wählen".into());
    }
    let tol = p.tolerance.clamp(0.001, 1.0);
    let mut pen = Pen { tp: Toolpath::default(), at: [lines[0].0[0][0], lines[0].0[0][1], su.clearance], feed, plunge };
    pen.rapid(pen.at);
    for (mut line, closed) in lines {
        // Geschlossen: Gleichlauf = im Uhrzeigersinn um die Kante.
        if closed && (area(&xy(&line)) > 0.0) == p.climb {
            line.reverse();
        }
        let mut line = simplify_open3(&line, tol);
        let mut first = true;
        for z in &levels {
            let s = line[0];
            let start = [s[0], s[1], s[2] + z];
            if first {
                pen.reposition([s[0], s[1]], su.retract, su.retract);
            } else if !closed && !p.both_ways {
                pen.rapid([pen.at[0], pen.at[1], su.retract]);
                pen.reposition([s[0], s[1]], su.retract, su.retract);
            }
            first = false;
            pen.line(start, plunge);
            for q in line.iter().skip(1) {
                pen.line([q[0], q[1], q[2] + z], feed);
            }
            if !closed && p.both_ways {
                line.reverse();
            }
        }
        pen.rapid([pen.at[0], pen.at[1], su.retract]);
    }
    pen.rapid([pen.at[0], pen.at[1], su.clearance]);
    let mut warnings = Vec::new();
    // Auf schrägen Flächen, in Ecken und neben Wänden schneidet der Fräser tiefer als seine Spitze.
    if let (Some(m), Ok(c)) = (mesh, cutter(tool)) {
        let mut buf = Vec::new();
        let worst = pen
            .tp
            .moves
            .iter()
            .filter_map(|m| if let Move::Linear { to, .. } = m { Some(*to) } else { None })
            .filter_map(|q| m.drop_with(c, q[0], q[1], &mut buf).map(|t| (t - q[2], q)))
            .max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((d, q)) = worst.filter(|(d, _)| *d > trace_depth(p) + 0.05) {
            let n = |v: f64| format!("{v:.2}").replace('.', ",");
            warnings.push(format!("der Fräser schneidet bei X {} Y {} bis zu {} mm tief ins Teil, nicht nur {} mm (schräge Fläche oder Wand daneben) – kleineren oder spitzeren Fräser nehmen", n(q[0]), n(q[1]), n(d), n((-deep).max(0.0))));
        }
    }
    Ok(Out { toolpath: pen.tp, warnings })
}

/// Die zwei Leitkurven, gleich gerichtet und mit gleich vielen Punkten.
fn pair(curves: &[Vec<P3>], step: f64) -> Result<(Vec<P2>, Vec<P2>, bool), String> {
    let l = join_curves(curves);
    if l.len() != 2 {
        return Err(format!("braucht genau zwei getrennte Kurven (gewählt: {}) – Kanten, die sich berühren, zählen als eine", l.len()));
    }
    if l[0].1 != l[1].1 {
        return Err("eine Kurve ist geschlossen, die andere offen – bitte zwei gleiche wählen".into());
    }
    let closed = l[0].1;
    let (a, mut b) = (xy(&l[0].0), xy(&l[1].0));
    if a.len() < 2 || b.len() < 2 {
        return Err("eine der Kurven steht senkrecht – von oben ist sie nur ein Punkt".into());
    }
    if closed {
        if (area(&a) > 0.0) != (area(&b) > 0.0) {
            b.reverse();
        }
        b.pop();
        // Anfang der zweiten Kurve gegenüber dem Anfang der ersten.
        let s = nearest_on(&[b.clone(), vec![b[0]]].concat(), a[0]);
        let k = (0..b.len())
            .min_by(|i, j| {
                let off = |i: usize| dist(b[i], s) + dist(s, b[(i + 1) % b.len()]) - dist(b[i], b[(i + 1) % b.len()]);
                off(*i).total_cmp(&off(*j))
            })
            .unwrap_or(0);
        let mut r = vec![s];
        r.extend((1..=b.len()).map(|i| b[(k + i) % b.len()]));
        r.push(s);
        b = r;
    } else {
        let (a0, a1, b0, b1) = (a[0], a[a.len() - 1], b[0], b[b.len() - 1]);
        if dist(a0, b1) + dist(a1, b0) < dist(a0, b0) + dist(a1, b1) {
            b.reverse();
        }
    }
    let len = lengths(&a).last().copied().unwrap_or(0.0).max(lengths(&b).last().copied().unwrap_or(0.0));
    let n = ((len / step).ceil() as usize).clamp(2, 200_000);
    Ok((resample(&a, n), resample(&b, n), closed))
}

/// Lange gerade Stücke in höchstens `step` lange teilen.
fn fine(l: &[P2], step: f64) -> Vec<P2> {
    let mut v = vec![l[0]];
    for w in l.windows(2) {
        let n = ((dist(w[0], w[1]) / step).ceil() as usize).max(1);
        v.extend((1..=n).map(|k| mix(w[0], w[1], k as f64 / n as f64)));
    }
    v
}

fn too_many(n: usize) -> Result<usize, String> {
    if n > MAX_ROWS { Err(format!("über {MAX_ROWS} Bahnen – Zustellung größer wählen")) } else { Ok(n.max(1)) }
}

/// Morph: Bahnen längs, von `a` bis `b`.
fn along(rd: &Rider, a: &[P2], b: &[P2], closed: bool, so: f64, p: &GuidedParams) -> Result<Vec<Vec<P3>>, String> {
    let (a, b) = widened(rd, a, b, closed, p.overlap)?;
    let every = (a.len() / 60).max(1);
    let at = |c: usize, t: f64| mix(a[c * every], b[c * every], t);
    let mut buf = Vec::new();
    let e = a.len() - 1;
    let rims = [away(a[0], b[0]), away(a[e], b[e])];
    let mut rows = Vec::new();
    for (j, t) in rd.places((a.len() - 1) / every + 1, &at, so)?.into_iter().enumerate() {
        let mut row: Vec<P2> = a.iter().zip(&b).map(|(q, r)| mix(*q, *r, t)).collect();
        if closed {
            if (area(&row) > 0.0) == p.climb {
                row.reverse();
            }
        } else {
            row = rd.lengthen(&row, rims, p.overlap, &mut buf);
            if p.both_ways && j % 2 == 1 {
                row.reverse();
            }
        }
        rows.push(fine(&row, 0.5));
    }
    Ok(rd.lay_all(&rows))
}

/// Die beiden Kurven so weit auseinandergerückt, dass das Werkzeug beide Ränder berührt.
fn widened(rd: &Rider, a: &[P2], b: &[P2], closed: bool, overlap: f64) -> Result<(Vec<P2>, Vec<P2>), String> {
    if a.iter().zip(b).map(|(q, r)| dist(*q, *r)).fold(0.0, f64::max) < 1e-6 {
        return Err("die beiden Kurven liegen von oben gesehen aufeinander".into());
    }
    let (ua, ub): (Vec<P2>, Vec<P2>) = a.iter().zip(b).map(|(q, r)| (away(*r, *q), away(*q, *r))).unzip();
    let (ua, ub) = (squares(a, &ua, closed), squares(b, &ub, closed));
    Ok((pushed(a, &ua, &rd.reaches(a, &ua, overlap, closed)), pushed(b, &ub, &rd.reaches(b, &ub, overlap, closed))))
}

/// Blend: Bahnen quer, von `a` nach `b`.
fn over_to(rd: &Rider, a: &[P2], b: &[P2], closed: bool, so: f64, step: f64, p: &GuidedParams) -> Result<Vec<Vec<P3>>, String> {
    let mut buf = Vec::new();
    let (a, b) = if closed {
        (a.to_vec(), b.to_vec())
    } else {
        let rims = [away(a[0], b[0]), away(a[a.len() - 1], b[b.len() - 1])];
        (rd.lengthen(a, rims, p.overlap, &mut buf), rd.lengthen(b, rims, p.overlap, &mut buf))
    };
    // Verlängert wird oft nur eine Kurve: wieder gleich viele Punkte.
    let n = (lengths(&a).last().copied().unwrap_or(0.0).max(lengths(&b).last().copied().unwrap_or(0.0)) / step).ceil().clamp(2.0, 200_000.0) as usize;
    let (a, b) = (resample(&a, n), resample(&b, n));
    let (a, b) = widened(rd, &a, &b, closed, p.overlap)?;
    let on = |l: &[P2], t: f64| {
        let x = t * n as f64;
        let k = (x.floor() as usize).min(n - 1);
        mix(l[k], l[k + 1], x - k as f64)
    };
    // Der Abstand zählt entlang der beiden Kurven und dazwischen.
    let at = |c: usize, t: f64| mix(on(&a, t), on(&b, t), c as f64 / 16.0);
    let places = rd.places(17, &at, so)?;
    let last = places.len() - 1;
    let rows: Vec<Vec<P2>> = places
        .into_iter()
        .take(if closed { last } else { last + 1 })
        .enumerate()
        .map(|(i, t)| {
            let mut row = fine(&[on(&a, t), on(&b, t)], step);
            if p.both_ways && i % 2 == 1 {
                row.reverse();
            }
            row
        })
        .filter(|r| dist(r[0], r[r.len() - 1]) > 1e-6)
        .collect();
    Ok(rd.lay_all(&rows))
}

/// Die Ränder einer Fläche des Modells (geschlossene Linien), der längste zuerst.
fn face_edges(mesh: &TriMesh, face: u32) -> Vec<Vec<P3>> {
    use std::collections::HashMap;
    type K = [i64; 3];
    let key = |p: P3| -> K { [(p[0] * 1e4).round() as i64, (p[1] * 1e4).round() as i64, (p[2] * 1e4).round() as i64] };
    let mut count: HashMap<(K, K), (usize, P3, P3)> = HashMap::new();
    for (t, _) in mesh.tris.iter().zip(&mesh.faces).filter(|(_, f)| **f == face) {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let (ka, kb) = (key(a), key(b));
            if ka != kb {
                count.entry(if ka < kb { (ka, kb) } else { (kb, ka) }).or_insert((0, a, b)).0 += 1;
            }
        }
    }
    let mut edges: Vec<((K, K), P3, P3)> = count.into_iter().filter(|(_, (n, ..))| *n == 1).map(|(k, (_, a, b))| (k, a, b)).collect();
    edges.sort_by_key(|e| e.0);
    let mut at: HashMap<K, Vec<usize>> = HashMap::new();
    for (i, (_, a, b)) in edges.iter().enumerate() {
        at.entry(key(*a)).or_default().push(i);
        at.entry(key(*b)).or_default().push(i);
    }
    let mut used = vec![false; edges.len()];
    let mut loops = Vec::new();
    for s in 0..edges.len() {
        if used[s] {
            continue;
        }
        used[s] = true;
        let mut l = vec![edges[s].1, edges[s].2];
        while let Some(i) = at.get(&key(l[l.len() - 1])).and_then(|v| v.iter().copied().find(|i| !used[*i])) {
            used[i] = true;
            let (a, b) = (edges[i].1, edges[i].2);
            l.push(if key(a) == key(l[l.len() - 1]) { b } else { a });
        }
        if l.len() > 3 && key(l[0]) == key(l[l.len() - 1]) {
            loops.push(l);
        }
    }
    let len = |l: &Vec<P3>| l.windows(2).map(|w| dist3(w[0], w[1])).sum::<f64>();
    loops.sort_by(|a, b| len(b).total_cmp(&len(a)));
    loops
}

/// Die vier deutlichsten Ecken eines geschlossenen Umrisses (Stellen in der Punktliste).
fn corners(l: &[P3]) -> Option<[usize; 4]> {
    let n = l.len() - 1;
    let mut s = vec![0.0];
    for w in l.windows(2) {
        s.push(s[s.len() - 1] + dist3(w[0], w[1]));
    }
    let total = s[n];
    let look = total * 0.01;
    let at = |want: f64| -> P3 {
        let want = want.rem_euclid(total);
        let k = s.partition_point(|v| *v <= want).clamp(1, n) - 1;
        let d = s[k + 1] - s[k];
        mix3(l[k], l[k + 1], if d > 1e-12 { (want - s[k]) / d } else { 0.0 })
    };
    let mut turns: Vec<(f64, usize)> = (0..n)
        .map(|i| {
            let (a, b, c) = (at(s[i] - look), l[i], at(s[i] + look));
            let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - b[0], c[1] - b[1], c[2] - b[2]]);
            let dot = u[0] * v[0] + u[1] * v[1] + u[2] * v[2];
            let m = dist3(a, b) * dist3(b, c);
            (if m > 1e-15 { (dot / m).clamp(-1.0, 1.0).acos().to_degrees() } else { 0.0 }, i)
        })
        .collect();
    turns.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut got: Vec<usize> = Vec::new();
    for (t, i) in turns {
        if t < 25.0 || got.len() == 4 {
            break;
        }
        let far = |j: &usize| {
            let d = (s[i] - s[*j]).abs();
            d.min(total - d) > 2.5 * look
        };
        if got.iter().all(far) {
            got.push(i);
        }
    }
    got.sort_unstable();
    got.try_into().ok()
}

/// Leitkurven: Bahnen in Richtung der Fläche, zwischen ihren vier Seiten aufgespannt (Coons).
fn flow(rd: &Rider, so: f64, step: f64, p: &GuidedParams) -> Result<Vec<Vec<P3>>, String> {
    let face = p.face.ok_or("erst eine Fläche am Modell anklicken")?;
    if rd.mesh.faces.len() != rd.mesh.tris.len() {
        return Err("die Flächen des Modells sind nicht bekannt".into());
    }
    let mut loops = face_edges(rd.mesh, face);
    if loops.is_empty() {
        return Err("die gewählte Fläche hat keinen geschlossenen Rand (oder gibt es nicht mehr) – neu anklicken".into());
    }
    let outer = loops.remove(0);
    let flat = area(&xy(&outer)).abs();
    let long: f64 = outer.windows(2).map(|w| dist3(w[0], w[1])).sum();
    if flat < 1e-4 * long * long {
        return Err("die Fläche steht senkrecht – von oben kommt der Fräser nicht hin (Materialeinfahrt oder 3D-Kontur nehmen)".into());
    }
    let c = corners(&outer).ok_or("die Fläche hat keine vier Ecken – dafür Morph-Spirale oder Geodätische Linie nehmen")?;
    let n = outer.len() - 1;
    let side = |from: usize, to: usize| -> Vec<P3> {
        let k = (to + n - from) % n;
        (0..=k).map(|i| outer[(from + i) % n]).collect()
    };
    let mut s: Vec<Vec<P3>> = (0..4).map(|i| side(c[i], c[(i + 1) % 4])).collect();
    let len = |l: &Vec<P3>| l.windows(2).map(|w| dist3(w[0], w[1])).sum::<f64>();
    // Längs: die Bahnen laufen entlang der längeren Seiten.
    if (len(&s[0]) + len(&s[2]) < len(&s[1]) + len(&s[3])) != p.across {
        s.rotate_left(1);
    }
    let flat: Vec<Vec<P2>> = s.iter().map(|l| xy(l)).collect();
    if flat.iter().any(|l| l.len() < 2) {
        return Err("eine Seite der Fläche steht senkrecht – dafür Parallel oder Geodätische Linie nehmen".into());
    }
    let long = flat.iter().map(|l| lengths(l).last().copied().unwrap_or(0.0)).fold(0.0, f64::max);
    let m = ((long / step).ceil() as usize).clamp(4, 100_000);
    // a: v = 0, b: v = 1 (beide u aufwärts); l: u = 0, r: u = 1 (beide v aufwärts).
    let rev = |l: &Vec<P2>| l.iter().rev().copied().collect::<Vec<_>>();
    let (a, r, b, l) = (resample(&flat[0], m), resample(&flat[1], 1000), resample(&rev(&flat[2]), m), resample(&rev(&flat[3]), 1000));
    let pt = |i: usize, v: f64| -> P2 {
        let u = i as f64 / m as f64;
        let on = |c: &[P2]| {
            let x = v * 1000.0;
            let k = (x.floor() as usize).min(999);
            mix(c[k], c[k + 1], x - k as f64)
        };
        let (pl, pr) = (on(&l), on(&r));
        let mut q = [0.0; 2];
        for k in 0..2 {
            q[k] = (1.0 - v) * a[i][k] + v * b[i][k] + (1.0 - u) * pl[k] + u * pr[k]
                - ((1.0 - u) * (1.0 - v) * a[0][k] + u * (1.0 - v) * a[m][k] + (1.0 - u) * v * b[0][k] + u * v * b[m][k]);
        }
        q
    };
    // Neben der ersten und letzten Bahn so weit weiter, bis das Werkzeug den Rand berührt:
    // v von −1 bis 0 und von 1 bis 2.
    const NEXT: f64 = 1.0 / 200.0;
    let sides = |v: f64, inner: f64| -> (Vec<P2>, Vec<P2>, Vec<f64>) {
        let edge: Vec<P2> = (0..=m).map(|i| pt(i, v)).collect();
        let u: Vec<P2> = (0..=m).map(|i| away(pt(i, inner), edge[i])).collect();
        let u = squares(&edge, &u, false);
        let d = rd.reaches(&edge, &u, p.overlap, false);
        (edge, u, d)
    };
    let (low, high) = (sides(0.0, NEXT), sides(1.0, 1.0 - NEXT));
    let put = |(e, u, d): &(Vec<P2>, Vec<P2>, Vec<f64>), i: usize, k: f64| [e[i][0] + u[i][0] * d[i] * k, e[i][1] + u[i][1] * d[i] * k];
    let wide = |i: usize, v: f64| -> P2 {
        if v < 0.0 {
            put(&low, i, -v)
        } else if v > 1.0 {
            put(&high, i, v - 1.0)
        } else {
            pt(i, v)
        }
    };
    let every = (m / 60).max(1);
    let rows = rd.places(m / every + 1, &|c, t| wide(c * every, t * 3.0 - 1.0), so)?;
    let holes: Vec<Vec<P2>> = loops.iter().map(|l| xy(l)).collect();
    let in_hole = |q: P2| holes.iter().any(|h| inside(h, q));
    let mut buf = Vec::new();
    let mut out = Vec::new();
    for (j, t) in rows.into_iter().enumerate() {
        let v = t * 3.0 - 1.0;
        let line: Vec<P2> = (0..=m).map(|i| wide(i, v)).collect();
        let rims = [0, m].map(|i| away(wide(i, v - NEXT), wide(i, v + NEXT)));
        let mut line = fine(&rd.lengthen(&line, rims, p.overlap, &mut buf), 0.5);
        if p.both_ways && j % 2 == 1 {
            line.reverse();
        }
        // Löcher in der Fläche auslassen.
        out.extend(line.split(|q| in_hole(*q)).filter(|s| s.len() >= 2).map(<[P2]>::to_vec));
    }
    Ok(rd.lay_all(&out))
}

fn inside(poly: &[P2], p: P2) -> bool {
    let mut c = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
            c = !c;
        }
    }
    c
}

/// Der Punkt, von dem aus man den ganzen Umriss (gegen den Uhrzeigersinn) sieht, möglichst weit
/// weg von allen Seiten: (Punkt, Abstand zur nächsten Seitenlinie).
fn heart(b: &[P2]) -> (P2, f64) {
    let edges: Vec<(P2, P2)> = b.windows(2).filter(|w| dist(w[0], w[1]) > 1e-9).map(|w| {
        let l = dist(w[0], w[1]);
        (w[0], [(w[1][0] - w[0][0]) / l, (w[1][1] - w[0][1]) / l])
    }).collect();
    let room = |q: P2| edges.iter().map(|(a, u)| u[0] * (q[1] - a[1]) - u[1] * (q[0] - a[0])).fold(f64::INFINITY, f64::min);
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for q in b {
        for k in 0..2 {
            lo[k] = lo[k].min(q[k]);
            hi[k] = hi[k].max(q[k]);
        }
    }
    let mut mid = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    let mut half = [(hi[0] - lo[0]) / 2.0, (hi[1] - lo[1]) / 2.0];
    let mut best = (mid, room(mid));
    // Der Abstand ist konkav: immer enger um den besten Punkt suchen.
    for _ in 0..12 {
        for i in -8i32..=8 {
            for j in -8i32..=8 {
                let q = [mid[0] + half[0] * f64::from(i) / 8.0, mid[1] + half[1] * f64::from(j) / 8.0];
                let r = room(q);
                if r > best.1 + 1e-9 {
                    best = (q, r);
                }
            }
        }
        mid = best.0;
        half = [half[0] / 2.5, half[1] / 2.5];
    }
    best
}

/// Morph-Spirale: von der Mitte nach außen, jede Windung näher an der Form des Umrisses.
fn spiral(rd: &Rider, so: f64, step: f64, p: &GuidedParams) -> Result<Vec<Vec<P3>>, String> {
    let l = join_curves(&p.curves);
    let mut b = match l.as_slice() {
        [(c, true)] => xy(c),
        [] => return Err("erst den Umriss am Modell anklicken (geschlossene Kette)".into()),
        [_] => return Err("der Umriss ist nicht geschlossen – die fehlenden Kanten dazu anklicken".into()),
        _ => return Err("braucht genau einen geschlossenen Umriss".into()),
    };
    if area(&b) < 0.0 {
        b.reverse();
    }
    if b.first() != b.last() {
        b.push(b[0]);
    }
    let (c, room) = heart(&b);
    if room < 0.02 * area(&b).abs().sqrt() {
        return Err("der Umriss ist zu verwinkelt für eine Spirale (kein Punkt sieht alle Seiten) – dafür HSC-Kontur oder Geodätische Linie nehmen".into());
    }
    // Der Umriss so weit hinaus, bis das Werkzeug den Rand berührt.
    let (b, u) = framed(&b, true, step);
    let mut b = pushed(&b, &u, &rd.reaches(&b, &u, p.overlap, true));
    b.push(b[0]);
    let s = lengths(&b);
    let total = s[s.len() - 1];
    let rays = resample(&b, 72);
    let places = rd.places(72, &|k, t| mix(c, rays[k], t), so)?;
    // Außen eine ganze Runde auf dem Umriss.
    let n = places.len() - 1;
    let laps = n as f64;
    let mut pts: Vec<P2> = Vec::new();
    let mut t: f64 = 0.0;
    let on = |q: f64| {
        let w = q.rem_euclid(1.0) * total;
        let k = s.partition_point(|v| *v <= w).clamp(1, b.len() - 1) - 1;
        let d = s[k + 1] - s[k];
        mix(b[k], b[k + 1], if d > 1e-12 { (w - s[k]) / d } else { 0.0 })
    };
    let size = |t: f64| {
        let x = t.min(laps);
        let k = (x.floor() as usize).min(n - 1);
        places[k] + (places[k + 1] - places[k]) * (x - k as f64)
    };
    let at = |t: f64| -> P2 { mix(c, on(t), size(t)) };
    while t < laps + 1.0 {
        pts.push(at(t));
        if pts.len() > 3_000_000 {
            return Err("zu viele Punkte – Zustellung größer wählen".into());
        }
        let r = size(t).max(0.02);
        t += (step / (total * r)).min(1.0 / 24.0);
    }
    pts.push(at(laps + 1.0));
    // Nach außen wachsend gegen den Uhrzeigersinn: das Material liegt rechts = Gleichlauf.
    if !p.climb {
        let m = pts.len();
        // Gegenlauf: dieselbe Bahn von außen nach innen läuft im Uhrzeigersinn.
        pts = (0..m).map(|i| pts[m - 1 - i]).collect();
    }
    let mut runs = Vec::new();
    rd.lay(&pts, &mut runs);
    Ok(runs)
}

/// Geodätische Linie: Höhenlinien des Abstands zu den Kurven, über die Fläche gemessen.
fn geodesic(rd: &Rider, so: f64, p: &GuidedParams, act: Option<&Active>) -> Result<Vec<Vec<P3>>, String> {
    use std::cmp::Reverse;
    let lines = join_curves(&p.curves);
    if lines.is_empty() {
        return Err("erst eine oder mehrere Kanten am Modell anklicken – von ihnen aus wird der Abstand gemessen".into());
    }
    let g = grid_step(rd.su, (so / 2.0).min(rd.cut.radius / 4.0).max(0.05));
    if g > so * 0.75 {
        return Err(format!("Zustellung zu klein für dieses große Rohteil (Raster {} mm)", format!("{g:.2}").replace('.', ",")));
    }
    let s = &rd.su.stock;
    let o = rd.over;
    let mut grid = Grid::new(rd.mesh, rd.cut, rd.lift, [s.min[0] - o, s.min[1] - o], [s.max[0] + o, s.max[1] + o], g)?;
    if let Some(a) = act {
        grid.restrict(|x, y| a.xy_ok(x, y));
    }
    let (nx, ny) = (grid.nx, grid.ny);
    let z: Vec<f64> = grid.z.iter().map(|t| t.max(rd.bottom)).collect();
    // Mit Aufmaß liegt eine ebene Oberseite um das Aufmaß über der oberen Höhe: der Abstand läuft
    // trotzdem darüber (gefahren wird dort nicht, das prüft `lay`).
    let mut ok: Vec<bool> = (0..nx * ny).map(|k| grid.inside[k] && grid.z[k].is_finite() && z[k] <= rd.top + rd.lift + 1e-9).collect();
    // Nur über dem Teil; über seinen Rand hinaus geht es unten mit eigenen Bahnen.
    let mut buf = Vec::new();
    let tip = Cutter::new(0.001, 0.0);
    for k in 0..nx * ny {
        ok[k] = ok[k] && rd.mesh.drop_with(tip, grid.x0 + (k % nx) as f64 * g, grid.y0 + (k / nx) as f64 * g, &mut buf).is_some();
    }
    // Start: die Knoten dicht an den Kurven mit ihrem genauen Abstand.
    let mut t = vec![f64::INFINITY; nx * ny];
    let mut heap = std::collections::BinaryHeap::new();
    let flat: Vec<Vec<P2>> = lines.iter().map(|(l, _)| xy(l)).filter(|l| l.len() >= 2).collect();
    if flat.is_empty() {
        return Err("die gewählten Kanten stehen senkrecht – von oben sind sie nur ein Punkt".into());
    }
    for q in flat.iter().flat_map(|l| fine(l, g)) {
        let (ci, cj) = (((q[0] - grid.x0) / g).round() as i64, ((q[1] - grid.y0) / g).round() as i64);
        for (i, j) in (-3..=3).flat_map(|a| (-3..=3).map(move |b| (ci + a, cj + b))) {
            if i < 0 || j < 0 || i >= nx as i64 || j >= ny as i64 {
                continue;
            }
            let k = j as usize * nx + i as usize;
            // Noch einmal für jeden Punkt in der Nähe: das kleinste bleibt.
            if ok[k] {
                t[k] = t[k].min(dist(q, [grid.x0 + i as f64 * g, grid.y0 + j as f64 * g]));
            }
        }
    }
    let mut buf = Vec::new();
    for k in 0..nx * ny {
        if t[k].is_finite() {
            let at = [grid.x0 + (k % nx) as f64 * g, grid.y0 + (k / nx) as f64 * g];
            let q = flat.iter().map(|l| nearest_on(l, at)).min_by(|a, b| d2(*a, at).total_cmp(&d2(*b, at))).unwrap_or(at);
            let dz = rd.z(q, &mut buf).map_or(0.0, |zq| (z[k] - zq).abs().min(STEEPEST * dist(q, at)));
            t[k] = dist(q, at).hypot(dz);
            heap.push(Reverse((t[k].to_bits(), k)));
        }
    }
    if heap.is_empty() {
        return Err("die gewählten Kanten liegen nicht auf der bearbeiteten Fläche (Höhen und Bearbeitungsgrenze prüfen)".into());
    }
    const STEPS: [(i64, i64); 16] = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1), (2, 1), (2, -1), (-2, 1), (-2, -1), (1, 2), (1, -2), (-1, 2), (-1, -2)];
    while let Some(Reverse((tb, k))) = heap.pop() {
        let tk = f64::from_bits(tb);
        if tk > t[k] {
            continue;
        }
        let (i, j) = ((k % nx) as i64, (k / nx) as i64);
        for (di, dj) in STEPS {
            let (a, b) = (i + di, j + dj);
            if a < 0 || b < 0 || a >= nx as i64 || b >= ny as i64 {
                continue;
            }
            let q = b as usize * nx + a as usize;
            if !ok[q] {
                continue;
            }
            let nt = tk + (di as f64 * g).hypot(dj as f64 * g).hypot(z[q] - z[k]);
            if nt < t[q] {
                t[q] = nt;
                heap.push(Reverse((nt.to_bits(), q)));
            }
        }
    }
    let reach = t.iter().copied().filter(|v| v.is_finite()).fold(0.0, f64::max).min(p.distance.unwrap_or(f64::INFINITY));
    let n = too_many((reach / so).floor() as usize + 1)?;
    // Linie `t = c` als Rand von „näher als c“; was dabei am Rand des Bereichs entlangläuft, weg.
    let f: Vec<f64> = t.iter().map(|v| if v.is_finite() { -v } else { -1e12 }).collect();
    let known = |q: P2| {
        let (i, j) = (((q[0] - grid.x0) / g).floor().max(0.0) as usize, ((q[1] - grid.y0) / g).floor().max(0.0) as usize);
        let (i, j) = (i.min(nx - 2), j.min(ny - 2));
        [j * nx + i, j * nx + i + 1, (j + 1) * nx + i, (j + 1) * nx + i + 1].iter().all(|k| t[*k].is_finite())
    };
    let mut groups: Vec<Vec<(Vec<P3>, bool)>> = Vec::new();
    let ride = |pts: &[P2], closed: bool, group: &mut Vec<(Vec<P3>, bool)>| {
        let mut runs = Vec::new();
        rd.lay(pts, &mut runs);
        let whole = closed && runs.len() == 1 && runs[0].first().zip(runs[0].last()).is_some_and(|(a, b)| dist3(*a, *b) < 1e-6);
        group.extend(runs.into_iter().map(|r| (r, whole)));
    };
    // Die erste Bahn auf den Kurven selbst.
    let mut first = Vec::new();
    for l in &flat {
        let closed = lines.len() == 1 && lines[0].1;
        ride(&fine(l, 0.5), closed, &mut first);
    }
    groups.push(first);
    for k in 1..n {
        let c = k as f64 * so + 1e-7;
        let mut group = Vec::new();
        for l in iso_loops(&f, nx, ny, grid.x0, grid.y0, g, -c) {
            let m = l.pts.len();
            let keep: Vec<bool> = l.pts.iter().map(|q| known(*q)).collect();
            match keep.iter().position(|k| !*k) {
                None => {
                    let mut ring = simplify_closed(&l.pts, (rd.tol * 0.5).max(g * 0.05));
                    if ring.len() >= 3 {
                        ring.push(ring[0]);
                        ride(&fine(&ring, 0.5), true, &mut group);
                    }
                }
                Some(s0) => {
                    let mut cur: Vec<P2> = Vec::new();
                    for i in 1..=m {
                        let k = (s0 + i) % m;
                        if keep[k] {
                            cur.push(l.pts[k]);
                        } else {
                            if cur.len() >= 3 {
                                ride(&fine(&simplify_open(&cur, (rd.tol * 0.5).max(g * 0.05)), 0.5), false, &mut group);
                            }
                            cur.clear();
                        }
                    }
                }
            }
        }
        groups.push(group);
    }
    // Über den Rand des Teils hinaus, bis das Werkzeug die Fläche dort berührt.
    let limit = p.distance.unwrap_or(f64::INFINITY);
    let near = |q: P2| -> f64 {
        let (ci, cj) = (((q[0] - grid.x0) / g).round() as i64, ((q[1] - grid.y0) / g).round() as i64);
        (-2..=2)
            .flat_map(|a| (-2..=2).map(move |b| (ci + a, cj + b)))
            .filter(|(i, j)| *i >= 0 && *j >= 0 && *i < nx as i64 && *j < ny as i64)
            .map(|(i, j)| t[j as usize * nx + i as usize])
            .fold(f64::INFINITY, f64::min)
    };
    for (l, closed) in outline(rd.mesh) {
        let (pts, u) = framed(&l, closed, 0.5);
        let d = rd.reaches(&pts, &u, p.overlap, closed);
        let from: Vec<f64> = pts.iter().map(|q| near(*q)).collect();
        let need: Vec<bool> = (0..pts.len()).map(|i| d[i] > 0.02 && from[i] <= limit).collect();
        // Ringe an einer Lücke beginnen, sonst zerfällt ein Stück am Anfang der Liste.
        let n = pts.len();
        let turn = if closed { need.iter().position(|k| !*k).unwrap_or(0) } else { 0 };
        let mut part: Vec<usize> = Vec::new();
        for k in 0..=n {
            let i = (turn + k) % n;
            if k < n && need[i] {
                part.push(i);
                continue;
            }
            if part.len() >= 2 {
                if closed && part.len() == n {
                    part.push(part[0]);
                }
                let every = (part.len() / 60).max(1);
                let at = |i: usize, t: f64| [pts[i][0] + u[i][0] * d[i] * t, pts[i][1] + u[i][1] * d[i] * t];
                let cols: Vec<usize> = part.iter().copied().step_by(every).collect();
                for (k, t) in rd.places(cols.len(), &|c, t| at(cols[c], t), so)?.into_iter().enumerate() {
                    let mut group = Vec::new();
                    for run in part.split(|i| from[*i] + k as f64 * so > limit + 1e-9).filter(|r| r.len() >= 2) {
                        let line: Vec<P2> = run.iter().map(|i| at(*i, t)).collect();
                        ride(&fine(&line, 0.5), closed && run.len() == n + 1, &mut group);
                    }
                    groups.push(group);
                }
            }
            part.clear();
        }
    }
    for (r, closed) in groups.iter_mut().flatten() {
        if *closed {
            r.pop();
        }
    }
    let start = [s.min[0], s.min[1]];
    Ok(order_runs(groups, start))
}

/// Materialeinfahrt: die Wände Ebene für Ebene wie 3D-Kontur, dazwischen stetig sinkend. Der
/// Rand der tieferen Ebene ist auch auf jeder Höhe darüber frei: rückt ein Punkt zu nah an die
/// Wand, geht er so weit zu ihm hin, bis er frei ist.
fn ramp(rd: &Rider, so: f64, p: &GuidedParams, act: Option<&Active>, warnings: &mut Vec<String>) -> Result<Vec<Vec<P3>>, String> {
    if !(0.0..=89.0).contains(&p.min_slope) {
        return Err("Kontaktwinkel: 0 bis 89°".into());
    }
    let r = rd.cut.radius;
    let g = (r / 8.0).clamp(0.1, 0.5);
    let e = r + 2.0 * g;
    let s = &rd.su.stock;
    let (lo, hi) = ([s.min[0] - e, s.min[1] - e], [s.max[0] + e, s.max[1] + e]);
    let grid = Grid::new(rd.mesh, rd.cut, rd.lift, lo, hi, g)?;
    let steep = p.min_slope.max(1.0).to_radians().tan();
    let mut zs = Vec::new();
    let mut z = rd.top - so;
    while z > rd.bottom + 1e-6 {
        zs.push(z);
        z -= so;
        if zs.len() > MAX_ROWS {
            return Err("zu viele Ebenen – Zustellung größer wählen".into());
        }
    }
    zs.push(rd.bottom);
    let rings = |z: f64| -> Vec<Vec<P2>> {
        let allowed: Vec<bool> = grid.z.iter().zip(&grid.inside).map(|(t, i)| *i && *t <= z + 1e-9).collect();
        if !allowed.iter().any(|a| *a) {
            return Vec::new();
        }
        exact_loops(&grid, &allowed, rd.mesh, rd.cut, rd.lift, &|t| t <= z + 1e-9)
            .into_iter()
            .filter(|l| !l.pts.iter().any(|q| q[0] < lo[0] + 1.5 * g || q[1] < lo[1] + 1.5 * g || q[0] > hi[0] - 1.5 * g || q[1] > hi[1] - 1.5 * g))
            .filter_map(|l| {
                let mut pts = simplify_closed(&l.pts, rd.tol.max(g * 0.05));
                if pts.len() < 3 || area(&pts).abs() < 1e-6 {
                    return None;
                }
                keep_out(&mut pts, rd.mesh, rd.cut, rd.lift, &|t| t <= z + rd.tol * 0.5);
                if !p.climb {
                    pts.reverse();
                }
                pts.push(pts[0]);
                Some(pts)
            })
            .collect()
    };
    // Die Ringe aller Ebenen, über die Kerne verteilt.
    let n = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 8);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut levels: Vec<(usize, Vec<Vec<P2>>)> = std::thread::scope(|sc| {
        let jobs: Vec<_> = (0..n)
            .map(|_| {
                sc.spawn(|| {
                    let mut out = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(z) = zs.get(i) else { return out };
                        out.push((i, rings(*z)));
                    }
                })
            })
            .collect();
        jobs.into_iter().flat_map(|j| j.join().unwrap_or_default()).collect()
    });
    levels.sort_by_key(|l| l.0);
    let mut buf = Vec::new();
    let mut free = |q: P2, z: f64| rd.mesh.drop_with(rd.cut, q[0], q[1], &mut buf).is_none_or(|t| t + rd.lift <= z + rd.tol * 0.5);
    let max_shift = |dz: f64| 1.5 * dz / steep + 3.0 * g;
    // Offene Ketten: (Ring der letzten Ebene, Höhe, Bahn bis hier, Stücke).
    struct Chain {
        ring: Vec<P2>,
        z: f64,
        run: Vec<P3>,
        done: Vec<Vec<P3>>,
        steep_end: Option<Vec<bool>>,
    }
    let mut open: Vec<Chain> = Vec::new();
    let mut out: Vec<Vec<P3>> = Vec::new();
    let turn = |ring: &[P2], at: P2| -> Vec<P2> {
        // Ring fein geteilt, beginnt am nächsten Punkt zu `at`.
        let f = fine(ring, 0.5);
        let n = f.len() - 1;
        let k = (0..n).min_by(|a, b| d2(f[*a], at).total_cmp(&d2(f[*b], at))).unwrap_or(0);
        (0..=n).map(|i| f[(k + i) % n]).collect()
    };
    // Am Ende einer Kette eine ganze Runde auf der letzten Höhe.
    let close = |mut c: Chain, out: &mut Vec<Vec<P3>>| {
        let at = c.run.last().map_or(c.ring[0], |q| [q[0], q[1]]);
        let ring = turn(&c.ring, at);
        for q in &ring {
            // Nur wo die Wand davor steil genug war.
            let good = c.steep_end.as_ref().is_none_or(|st| {
                let n = st.len();
                (0..n).min_by(|a, b| d2(c.ring[*a], *q).total_cmp(&d2(c.ring[*b], *q))).is_none_or(|k| st[k])
            });
            if good {
                c.run.push([q[0], q[1], c.z]);
            } else if !c.run.is_empty() {
                c.done.push(std::mem::take(&mut c.run));
            }
        }
        c.done.push(c.run);
        out.extend(c.done.into_iter().filter(|r| r.len() >= 2).map(|r| simplify_open3(&r, rd.tol * 0.5)));
    };
    for (&z, (_, mut now)) in zs.iter().zip(levels) {
        let mut next: Vec<Chain> = Vec::new();
        for mut c in std::mem::take(&mut open) {
            // Der Ring darunter: gleiche Richtung, überall nah genug.
            let shift = max_shift(c.z - z);
            let probe = resample(&c.ring, 60);
            let fit = now
                .iter()
                .enumerate()
                .filter(|(_, n)| (area(n) > 0.0) == (area(&c.ring) > 0.0))
                .map(|(i, n)| {
                    let mut d: Vec<f64> = probe.iter().map(|q| dist(nearest_on(n, *q), *q)).chain(resample(n, 60).iter().map(|q| dist(nearest_on(&c.ring, *q), *q))).collect();
                    d.sort_by(f64::total_cmp);
                    (i, d[d.len() / 2])
                })
                .filter(|(_, d)| *d <= shift)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            let Some((i, _)) = fit else {
                close(c, &mut out);
                continue;
            };
            let below = now.swap_remove(i);
            let at = c.run.last().map_or(c.ring[0], |q| [q[0], q[1]]);
            let ring = turn(&below, at);
            let len = lengths(&ring);
            let total = len[len.len() - 1].max(1e-9);
            let dz = c.z - z;
            let ups: Vec<P2> = ring.iter().map(|q| nearest_on(&c.ring, *q)).collect();
            let mut st: Vec<bool> = ring.iter().zip(&ups).map(|(q, up)| dist(*up, *q) * steep <= dz + 0.1 * g * steep).collect();
            // Kurze flache (dann kurze steile) Stücke wie ihre Nachbarn: kein Abheben für wenige mm.
            for (what, short) in [(false, 2.0 * r), (true, r)] {
                let mut i = 0;
                while i < st.len() {
                    let end = (i..st.len()).find(|k| st[*k] != st[i]).unwrap_or(st.len());
                    if st[i] == what && end - i < st.len() && len[end - 1] - len[i] < short {
                        st[i..end].fill(!what);
                    }
                    i = end;
                }
            }
            for (((q, l), up), good) in ring.iter().zip(&len).zip(&ups).zip(&st) {
                let t = l / total;
                let zq = c.z - dz * t;
                let (up, good) = (*up, *good);
                if !good {
                    if c.run.len() >= 2 {
                        c.done.push(std::mem::take(&mut c.run));
                    }
                    c.run.clear();
                    continue;
                }
                let want = mix(up, *q, t);
                let spot = if free(want, zq) {
                    want
                } else {
                    let (mut a, mut b) = (0.0, 1.0);
                    for _ in 0..14 {
                        let m = (a + b) / 2.0;
                        if free(mix(want, *q, m), zq) { b = m } else { a = m }
                    }
                    mix(want, *q, b)
                };
                let here = [spot[0], spot[1], zq];
                // Gerade Stücke nachprüfen (Ecken): sonst den Umweg über den tieferen Ring.
                if let Some(prev) = c.run.last().copied() {
                    safe_chord(prev, here, &below, &mut free, 0, &mut c.run);
                }
                c.run.push(here);
            }
            next.push(Chain { ring: ring.clone(), z, run: c.run, done: c.done, steep_end: Some(st) });
        }
        // Neue Wände beginnen mit einer Runde auf ihrer ersten Höhe.
        for ring in now {
            let ring = fine(&ring, 0.5);
            // Ob die Wand hier steil genug ist, sagt der Weg nach außen: eine Höhenstufe höher.
            let h = so.min(1.0);
            let good = ring.iter().step_by((ring.len() / 60).max(1)).filter(|q| {
                let k = 8;
                (0..k).any(|i| {
                    let a = std::f64::consts::TAU * i as f64 / k as f64;
                    let d = h / steep;
                    !free([q[0] + d * a.cos(), q[1] + d * a.sin()], z + 0.5 * h)
                })
            });
            let any = good.count() > 0;
            next.push(Chain { run: if any { ring.iter().map(|q| [q[0], q[1], z]).collect() } else { Vec::new() }, done: Vec::new(), steep_end: (!any).then(|| vec![false; ring.len()]), ring, z });
        }
        open = next;
    }
    for c in open {
        close(c, &mut out);
    }
    out.retain(|r| r.windows(2).map(|w| dist3(w[0], w[1])).sum::<f64>() > 0.5 * r_min(g));
    if out.is_empty() {
        return Err("keine Wand zwischen Oberer Höhe und Endhöhe (oder alle flacher als der Kontaktwinkel)".into());
    }
    if act.is_some_and(Active::has_rest) {
        warnings.push("Restbearbeitung gilt hier nicht".into());
    }
    Ok(out)
}

fn r_min(g: f64) -> f64 {
    g.max(0.1)
}

/// Prüft das gerade Stück `a`–`b` (Enden frei) und legt Zwischenpunkte zum tieferen Ring hin ein,
/// wo es durch die Wand ginge.
fn safe_chord(a: P3, b: P3, below: &[P2], free: &mut dyn FnMut(P2, f64) -> bool, depth: u32, out: &mut Vec<P3>) {
    let l = dist([a[0], a[1]], [b[0], b[1]]);
    if depth > 8 || l < 0.02 {
        return;
    }
    let bad = [0.25, 0.5, 0.75].into_iter().find(|t| {
        let q = mix3(a, b, *t);
        !free([q[0], q[1]], q[2])
    });
    let Some(_) = bad else { return };
    let m = mix3(a, b, 0.5);
    let want = [m[0], m[1]];
    let safe = nearest_on(below, want);
    let (mut lo, mut hi) = (0.0, 1.0);
    if free(want, m[2]) {
        hi = 0.0;
    }
    if hi > 0.0 {
        for _ in 0..12 {
            let k = (lo + hi) / 2.0;
            if free(mix(want, safe, k), m[2]) { hi = k } else { lo = k }
        }
    }
    let q = mix(want, safe, hi);
    let mid = [q[0], q[1], m[2]];
    safe_chord(a, mid, below, free, depth + 1, out);
    out.push(mid);
    safe_chord(mid, b, below, free, depth + 1, out);
}

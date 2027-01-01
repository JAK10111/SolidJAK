//! 29: Probeteile zum Nachmessen des Adaptiv-Schruppens.
#![allow(dead_code)]

use solidjak_cam::load::{self, Summary};
use solidjak_cam::program::Rough3DParams;
use solidjak_cam::stocksim::SimCutter;
use solidjak_cam::surface::TriMesh;
use solidjak_cam::*;

type P3 = [f64; 3];

/// Name, Fräser, Tiefe, Breite.
pub const FAELLE: &[(&str, f64, f64, f64)] = &[
    ("kegel", 10.0, 10.0, 2.5),
    ("tasche", 10.0, 10.0, 2.5),
    ("nut", 10.0, 10.0, 2.5),
    ("huegel", 10.0, 10.0, 2.5),
    ("stern", 10.0, 6.0, 2.0),
    ("kegel", 6.0, 6.0, 1.0),
    ("tasche", 6.0, 6.0, 1.0),
    ("nut", 6.0, 6.0, 1.0),
];

fn quad(t: &mut Vec<[P3; 3]>, a: P3, b: P3, c: P3, d: P3) {
    t.push([a, b, c]);
    t.push([a, c, d]);
}

/// Höhenfeld `h` über Quadraten der Kante `s`, glatt verbunden (Schrägen bleiben Schrägen).
fn smooth(h: &dyn Fn(f64, f64) -> f64, lo: [f64; 2], hi: [f64; 2], s: f64) -> Vec<[P3; 3]> {
    let (nx, ny) = (((hi[0] - lo[0]) / s).round() as usize, ((hi[1] - lo[1]) / s).round() as usize);
    let p = |i: usize, j: usize| {
        let (x, y) = (lo[0] + i as f64 * s, lo[1] + j as f64 * s);
        [x, y, h(x, y)]
    };
    let mut t = Vec::new();
    for j in 0..ny {
        for i in 0..nx {
            quad(&mut t, p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1));
        }
    }
    t
}

/// Senkrechte Wand über dem geschlossenen Zug `l` von `z0` bis `z1`.
fn wall(t: &mut Vec<[P3; 3]>, l: &[[f64; 2]], z0: f64, z1: f64) {
    for k in 0..l.len() {
        let (a, b) = (l[k], l[(k + 1) % l.len()]);
        quad(t, [a[0], a[1], z0], [b[0], b[1], z0], [b[0], b[1], z1], [a[0], a[1], z1]);
    }
}

fn circle(c: [f64; 2], r: f64, n: usize) -> Vec<[f64; 2]> {
    (0..n).map(|k| k as f64 / n as f64 * std::f64::consts::TAU).map(|a| [c[0] + r * a.cos(), c[1] + r * a.sin()]).collect()
}

fn rounded(lo: [f64; 2], hi: [f64; 2], r: f64) -> Vec<[f64; 2]> {
    let mut v = Vec::new();
    for (k, c) in [[hi[0] - r, hi[1] - r], [lo[0] + r, hi[1] - r], [lo[0] + r, lo[1] + r], [hi[0] - r, lo[1] + r]].into_iter().enumerate() {
        for i in 0..=16 {
            let a = (k as f64 + i as f64 / 16.0) * std::f64::consts::FRAC_PI_2;
            v.push([c[0] + r * a.cos(), c[1] + r * a.sin()]);
        }
    }
    v
}

/// Fläche auf Höhe `z` zwischen zwei Zügen gleicher Punktzahl oder als Fächer um `c`.
fn fan(t: &mut Vec<[P3; 3]>, l: &[[f64; 2]], c: [f64; 2], z: f64) {
    for k in 0..l.len() {
        let (a, b) = (l[k], l[(k + 1) % l.len()]);
        t.push([[c[0], c[1], z], [a[0], a[1], z], [b[0], b[1], z]]);
    }
}

/// Fläche auf Höhe `z` zwischen `inner` und dem Rechteck `lo…hi` (vom Mittelpunkt `c` nach außen).
fn frame(t: &mut Vec<[P3; 3]>, inner: &[[f64; 2]], c: [f64; 2], lo: [f64; 2], hi: [f64; 2], z: f64) {
    let out = |p: [f64; 2]| {
        let d = [p[0] - c[0], p[1] - c[1]];
        let k = |v: f64, l: f64, h: f64| if v > 1e-12 { h / v } else if v < -1e-12 { l / v } else { f64::INFINITY };
        let f = k(d[0], lo[0] - c[0], hi[0] - c[0]).min(k(d[1], lo[1] - c[1], hi[1] - c[1]));
        [c[0] + d[0] * f, c[1] + d[1] * f]
    };
    for k in 0..inner.len() {
        let (a, b) = (inner[k], inner[(k + 1) % inner.len()]);
        let (oa, ob) = (out(a), out(b));
        quad(t, [a[0], a[1], z], [oa[0], oa[1], z], [ob[0], ob[1], z], [b[0], b[1], z]);
        // Die Ecke des Rechtecks zwischen zwei Strahlen.
        for cx in [lo[0], hi[0]] {
            for cy in [lo[1], hi[1]] {
                let on = |p: [f64; 2]| (p[0] - cx).abs() < 1e-9 || (p[1] - cy).abs() < 1e-9;
                if on(oa) && on(ob) && (oa[0] - ob[0]).abs() > 1e-9 && (oa[1] - ob[1]).abs() > 1e-9 {
                    t.push([[oa[0], oa[1], z], [cx, cy, z], [ob[0], ob[1], z]]);
                }
            }
        }
    }
}

/// Teil und Rohteil (2 mm seitlich, 1 mm oben), Z 0 = Rohteil oben.
pub fn teil(name: &str) -> (TriMesh, Setup) {
    let mut t = Vec::new();
    let (size, base): (P3, f64) = match name {
        // Kegel Ø56 → Ø20, 20 hoch, auf einer Platte 90 × 70 × 8.
        "kegel" => {
            let (c, n) = ([47.0, 37.0], 180);
            let (a, b) = (circle(c, 28.0, n), circle(c, 10.0, n));
            for k in 0..n {
                let j = (k + 1) % n;
                quad(&mut t, [a[k][0], a[k][1], -21.0], [a[j][0], a[j][1], -21.0], [b[j][0], b[j][1], -1.0], [b[k][0], b[k][1], -1.0]);
            }
            fan(&mut t, &b, c, -1.0);
            frame(&mut t, &a, c, [2.0, 2.0], [92.0, 72.0], -21.0);
            ([94.0, 74.0, 29.0], -21.0)
        }
        // Tasche 54 × 36 × 12 mit Eckenradius 7 und Insel Ø12.
        "tasche" => {
            let c = [47.0, 32.0];
            let w = rounded([20.0, 14.0], [74.0, 50.0], 7.0);
            let i = circle(c, 6.0, 72);
            frame(&mut t, &w, c, [2.0, 2.0], [92.0, 62.0], -1.0);
            wall(&mut t, &w, -13.0, -1.0);
            wall(&mut t, &i, -13.0, -1.0);
            fan(&mut t, &i, c, -1.0);
            frame(&mut t, &i, c, [20.0, 14.0], [74.0, 50.0], -13.0);
            ([94.0, 64.0, 21.0], -1.0)
        }
        // Nut 70 × 14 × 10, Ecken scharf.
        "nut" => {
            let (lo, hi) = ([12.0, 20.0], [82.0, 34.0]);
            let l = [[lo[0], lo[1]], [hi[0], lo[1]], [hi[0], hi[1]], [lo[0], hi[1]]];
            quad(&mut t, [2.0, 2.0, -1.0], [92.0, 2.0, -1.0], [92.0, lo[1], -1.0], [2.0, lo[1], -1.0]);
            quad(&mut t, [2.0, hi[1], -1.0], [92.0, hi[1], -1.0], [92.0, 52.0, -1.0], [2.0, 52.0, -1.0]);
            quad(&mut t, [2.0, lo[1], -1.0], [lo[0], lo[1], -1.0], [lo[0], hi[1], -1.0], [2.0, hi[1], -1.0]);
            quad(&mut t, [hi[0], lo[1], -1.0], [92.0, lo[1], -1.0], [92.0, hi[1], -1.0], [hi[0], hi[1], -1.0]);
            wall(&mut t, &l, -11.0, -1.0);
            quad(&mut t, [lo[0], lo[1], -11.0], [hi[0], lo[1], -11.0], [hi[0], hi[1], -11.0], [lo[0], hi[1], -11.0]);
            ([94.0, 54.0, 17.0], -1.0)
        }
        // Sanfte Freiform: Hügel und Mulde.
        "huegel" => {
            let h = |x: f64, y: f64| -9.0 + 7.5 * (-((x - 32.0).powi(2) + (y - 30.0).powi(2)) / 260.0).exp() - 6.0 * (-((x - 68.0).powi(2) + (y - 34.0).powi(2)) / 200.0).exp();
            t = smooth(&h, [2.0, 2.0], [92.0, 62.0], 1.0);
            ([94.0, 64.0, 21.0], -15.0)
        }
        // Fünfzackiger Stern als Insel, 12 hoch: enge Kerben, spitze Ecken.
        "stern" => {
            let c = [47.0, 47.0];
            let l: Vec<[f64; 2]> = (0..10).map(|k| (k as f64 / 10.0 * std::f64::consts::TAU, if k % 2 == 0 { 34.0 } else { 15.0 })).map(|(a, r)| [c[0] + r * a.cos(), c[1] + r * a.sin()]).collect();
            fan(&mut t, &l, c, -1.0);
            wall(&mut t, &l, -13.0, -1.0);
            quad(&mut t, [2.0, 2.0, -13.0], [92.0, 2.0, -13.0], [92.0, 92.0, -13.0], [2.0, 92.0, -13.0]);
            ([94.0, 94.0, 21.0], -13.0)
        }
        // Platte mit einem Loch Ø8, 12 tief („senkung“: oben Ø20, nach unten enger).
        "loch" | "senkung" => {
            let (c, n) = ([47.0, 32.0], 72);
            let (a, b) = (circle(c, if name == "loch" { 4.0 } else { 10.0 }, n), circle(c, 4.0, n));
            frame(&mut t, &a, c, [2.0, 2.0], [92.0, 62.0], -1.0);
            for k in 0..n {
                let j = (k + 1) % n;
                quad(&mut t, [b[k][0], b[k][1], -13.0], [b[j][0], b[j][1], -13.0], [a[j][0], a[j][1], -1.0], [a[k][0], a[k][1], -1.0]);
            }
            fan(&mut t, &b, c, -13.0);
            ([94.0, 64.0, 21.0], -1.0)
        }
        _ => panic!("{name}?"),
    };
    let _ = base;
    // Seiten der Platte.
    let (lo, hi) = ([2.0, 2.0], [size[0] - 2.0, size[1] - 2.0]);
    let l = [[lo[0], lo[1]], [hi[0], lo[1]], [hi[0], hi[1]], [lo[0], hi[1]]];
    let edge = match name {
        "huegel" => -9.5,
        "kegel" => -21.0,
        "stern" => -13.0,
        _ => -1.0,
    };
    wall(&mut t, &l, -size[2], edge);
    quad(&mut t, [lo[0], lo[1], -size[2]], [hi[0], lo[1], -size[2]], [hi[0], hi[1], -size[2]], [lo[0], hi[1], -size[2]]);
    (TriMesh::new(t), Setup::new("Setup1", size))
}

pub struct Ergebnis {
    pub minutes: f64,
    pub load: Summary,
    pub nominal: f64,
    pub warnings: Vec<String>,
    pub gouge: f64,
    pub rest_max: f64,
    pub problems: Vec<String>,
}

impl Ergebnis {
    pub fn zeile(&self) -> String {
        format!(
            "{:6.1} min | Luft {:4.1} % von {:6.1} m | {:4} Eilgänge | Spitze {:.2}× bei {:.1?}, 99 %: {:.2}× | Rest max {:.1} | im Teil {:.3} | Meldungen {}",
            self.minutes,
            100.0 * self.load.air_mm / self.load.cut_mm.max(1e-9),
            self.load.cut_mm / 1000.0,
            self.load.rapids,
            self.load.peak / self.nominal,
            self.load.peak_at,
            self.load.p99 / self.nominal,
            self.rest_max,
            self.gouge,
            self.problems.len()
        )
    }
}

pub fn programm(name: &str, d: f64, sd: f64, so: f64) -> (NcProgram, TriMesh, ToolLibrary) {
    let (mesh, setup) = teil(name);
    let lib = ToolLibrary::standard(4150.0);
    let p = Rough3DParams { adaptive: true, top: None, bottom: None, stepdown: Some(sd), stepover: Some(so), stock_radial: 0.3, stock_axial: 0.2, tolerance: 0.02, ramp_angle: 2.0, climb: true, fine_stepdown: None };
    let mut op = Operation::new("Adaptiv", super::common::flat(&lib, d), OperationKind::Rough3D(p));
    op.linking = Some(linking::Linking::standard(d));
    (super::common::program(setup, vec![op]), mesh, lib)
}

pub fn rechnen(name: &str, d: f64, sd: f64, so: f64) -> Ergebnis {
    let (p, mesh, lib) = programm(name, d, sd, so);
    let c = p.compute_with(&lib, Some(&mesh)).unwrap_or_else(|e| panic!("{name}: {e}"));
    messen(&p, &c, &mesh, sd * so)
}

pub fn messen(p: &NcProgram, c: &program::Computed, mesh: &TriMesh, nominal: f64) -> Ergebnis {
    let tool = &c.sections[0].tool;
    let cutter = SimCutter::of(tool);
    let mut rest = linking::Rest::new(&p.setup.stock);
    let bites = load::measure(&c.sections[0].toolpath, &mut rest, &cutter);
    let load = load::summary(&bites, tool.radius());
    let minutes = time::estimate(p, c, &Default::default()).0.seconds / 60.0;
    // Fertiges Teil gegen das Modell (Nadel an jedem halben Millimeter, mit Abstand zu Wänden).
    let probe = surface::Cutter::new(0.02, 0.0);
    let (mut gouge, mut rest_max) = (0.0f64, 0.0f64);
    let s = &p.setup.stock;
    let mut y = s.min[1] + 0.25;
    while y < s.max[1] {
        let mut x = s.min[0] + 0.25;
        while x < s.max[0] {
            if let (Some(m), Some(h)) = (mesh.drop(probe, x, y), rest.height_at(x, y)) {
                gouge = gouge.max(m - h);
                rest_max = rest_max.max(h - m);
            }
            x += 0.5;
        }
        y += 0.5;
    }
    Ergebnis { minutes, load, nominal, warnings: c.warnings.clone(), gouge, rest_max, problems: super::common::problems(p, c, mesh) }
}

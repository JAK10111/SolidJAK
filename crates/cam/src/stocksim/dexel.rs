//! Solid JAK 20 (JAK 13.12.: „in der Simulation soll es dort, wo gefräst wird, sauber
//! aussehen und nicht so abgehackt“): Tri-Dexel für die Anzeige des Rohteils.
//!
//! Die Höhenkarte ([`ZMap`]) sind die Stäbchen von oben: sie weiß an jedem Rasterpunkt, wie
//! hoch das Material steht, aber nicht, wo genau zwischen zwei Rasterpunkten eine Wand steht.
//! Deshalb sahen runde und schräge Wände stufig und gestreift aus. Hier kommen Stäbchen in X
//! und in Y dazu ([`SideDexels`]): jedes ist eine waagrechte Linie durch das Rohteil, auf der
//! steht, von wo bis wo noch Material ist – auf ±0,001 mm genau, wie der Fräser es abgeschnitten
//! hat. Daraus baut [`ZMap::tile_mesh`] eine geschlossene, glatte Oberfläche (Surface Nets):
//! je Würfelzelle ein Punkt aus den genauen Schnittpunkten ihrer Kanten, Normalen über die
//! Nachbarflächen gemittelt, an Kanten über 40° nicht (die Kante bleibt scharf).
//!
//! Die Prüfungen (Kollision, Teil verletzt, Vergleich, Abtrag) rechnen weiter mit der
//! Höhenkarte – die Stäbchen sind nur für das Bild.

use super::*;

/// Höchstens so viele Seitenstäbchen (sonst weiter auseinander).
const MAX_RAYS: usize = 6_000_000;
/// Abstand der Seitenstäbchen, den sie möglichst haben (mm).
const RAY_STEP: f64 = 0.1;
/// Kanten mit mehr Knick als diesem bleiben scharf (Normalen nicht gemittelt).
const CREASE_COS: f32 = 0.766; // cos 40°

/// Material auf einem Stäbchen: aufsteigende, getrennte Abschnitte `[von, bis]`.
type Ray = Vec<[f32; 2]>;

/// Stäbchen in X (bei jedem `s`-ten Raster-Y, auf Höhen `z0 + k·h`) und in Y (bei jedem `s`-ten
/// Raster-X).
#[derive(Clone, Debug)]
pub struct SideDexels {
    /// Jede `s`-te Rasterlinie hat ein Stäbchen; `s` teilt [`TILE`].
    pub s: usize,
    /// Abstand der Höhen = `s · g`.
    pub h: f64,
    pub z0: f64,
    /// Höhen `0 .. nz` (alle ≤ Oberkante des Rohteils).
    pub nz: usize,
    /// Stäbchen je Höhe in X-Richtung (eins je `s`-ter Rasterzeile) und in Y-Richtung.
    pub nyr: usize,
    pub nxr: usize,
    xr: Vec<Ray>,
    yr: Vec<Ray>,
    /// So, wie sie vor dem ersten Schnitt waren (zum Zurücksetzen).
    init: std::sync::Arc<(Vec<Ray>, Vec<Ray>)>,
}

impl SideDexels {
    /// Das Stäbchen in X auf Rasterzeile `j` (Vielfaches von `s`), Höhe `k`.
    pub fn x_ray(&self, j: usize, k: usize) -> Option<&[[f32; 2]]> {
        (j.is_multiple_of(self.s) && k < self.nz).then(|| self.xr[k * self.nyr + j / self.s].as_slice())
    }

    /// Das Stäbchen in Y auf Rasterspalte `i` (Vielfaches von `s`), Höhe `k`.
    pub fn y_ray(&self, i: usize, k: usize) -> Option<&[[f32; 2]]> {
        (i.is_multiple_of(self.s) && k < self.nz).then(|| self.yr[k * self.nxr + i / self.s].as_slice())
    }

    /// Wie viele Stäbchen insgesamt.
    pub fn count(&self) -> usize {
        self.xr.len() + self.yr.len()
    }
}

impl SimCutter {
    /// 20: Halbmesser des Werkzeugs `h` mm über seiner Spitze (darüber so breit wie sein Radius –
    /// wie die Höhenkarte rechnet: über dem Werkzeug bleibt nichts).
    pub fn radius_at(&self, h: f64) -> f64 {
        if h < 0.0 {
            return 0.0;
        }
        match self.cone {
            Some(c) => c.radius_at(h).min(self.radius),
            None => {
                let c = self.corner;
                if h >= c {
                    self.radius
                } else {
                    let flat = self.radius - c;
                    flat + (c * c - (c - h) * (c - h)).max(0.0).sqrt()
                }
            }
        }
    }

    /// 20: ab dieser Höhe über der Spitze hat das Werkzeug seinen vollen Radius.
    pub fn full_height(&self) -> f64 {
        match self.cone {
            Some(c) => c.height(self.radius),
            None => self.corner,
        }
    }
}

/// Wo eine Kreisscheibe (Mitte `c`, Radius `r`) die Zeile `y` schneidet.
fn disk_row(c: [f64; 2], r: f64, y: f64) -> Option<(f64, f64)> {
    let dy = y - c[1];
    if r <= 0.0 || dy.abs() > r {
        return None;
    }
    let w = (r * r - dy * dy).max(0.0).sqrt();
    Some((c[0] - w, c[0] + w))
}

/// Wo ein konvexes Vieleck (Punkte der Reihe nach) die Zeile `y` schneidet.
fn poly_row(pts: &[[f64; 2]], y: f64) -> Option<(f64, f64)> {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let n = pts.len();
    for k in 0..n {
        let (p, q) = (pts[k], pts[(k + 1) % n]);
        let (dp, dq) = (p[1] - y, q[1] - y);
        if dp * dq > 0.0 {
            continue;
        }
        if (q[1] - p[1]).abs() < 1e-15 {
            lo = lo.min(p[0].min(q[0]));
            hi = hi.max(p[0].max(q[0]));
        } else {
            let x = p[0] + (y - p[1]) * (q[0] - p[0]) / (q[1] - p[1]);
            lo = lo.min(x);
            hi = hi.max(x);
        }
    }
    (lo <= hi).then_some((lo, hi))
}

fn union(a: Option<(f64, f64)>, b: Option<(f64, f64)>) -> Option<(f64, f64)> {
    match (a, b) {
        (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
        (a, None) => a,
        (None, b) => b,
    }
}

/// Wo die konvexe Hülle zweier Kreisscheiben die Zeile `y` schneidet – das ist genau, was eine
/// Scheibe überstreicht, deren Mitte und Radius sich gleichmäßig von der ersten zur zweiten
/// ändern.
pub(crate) fn hull_row(c0: [f64; 2], r0: f64, c1: [f64; 2], r1: f64, y: f64) -> Option<(f64, f64)> {
    let (dx, dy) = (c1[0] - c0[0], c1[1] - c0[1]);
    let d = dx.hypot(dy);
    if d <= (r0 - r1).abs() + 1e-12 {
        return if r0 >= r1 { disk_row(c0, r0, y) } else { disk_row(c1, r1, y) };
    }
    if (r0 - r1).abs() < 1e-12 {
        return capsule_row(c0, c1, r0, y);
    }
    let u = [dx / d, dy / d];
    let p = [-u[1], u[0]];
    let cphi = (r0 - r1) / d;
    let sphi = (1.0 - cphi * cphi).max(0.0).sqrt();
    let n1 = [cphi * u[0] + sphi * p[0], cphi * u[1] + sphi * p[1]];
    let n2 = [cphi * u[0] - sphi * p[0], cphi * u[1] - sphi * p[1]];
    let quad = [
        [c0[0] + r0 * n1[0], c0[1] + r0 * n1[1]],
        [c1[0] + r1 * n1[0], c1[1] + r1 * n1[1]],
        [c1[0] + r1 * n2[0], c1[1] + r1 * n2[1]],
        [c0[0] + r0 * n2[0], c0[1] + r0 * n2[1]],
    ];
    union(union(disk_row(c0, r0, y), disk_row(c1, r1, y)), poly_row(&quad, y))
}

/// Was das Werkzeug (Spitze von `a` nach `b`, Koordinaten (u, v, z)) auf der Höhe `z` in der
/// Zeile `v` wegnimmt: der Bereich in u. `full`: der Bereich, wo es mit vollem Radius schneidet
/// (schon ausgerechnet, für Höhen über `max(z) + volle Höhe`).
fn swept_row(c: &SimCutter, r: f64, a: P3, b: P3, z: f64, v: f64) -> Option<(f64, f64)> {
    let (za, zb) = (a[2], b[2]);
    let dz = zb - za;
    if z < za.min(zb) {
        return None;
    }
    let hf = c.full_height();
    if z >= za.max(zb) + hf {
        return capsule_row([a[0], a[1]], [b[0], b[1]], r, v);
    }
    // Der Teil der Bewegung, wo die Spitze unter `z` ist.
    let (s0, s1) = if dz.abs() < 1e-12 {
        (0.0, 1.0)
    } else {
        let sz = (z - za) / dz;
        if dz > 0.0 { (0.0, sz.min(1.0)) } else { (sz.max(0.0), 1.0) }
    };
    if s0 > s1 {
        return None;
    }
    let at = |s: f64| [a[0] + s * (b[0] - a[0]), a[1] + s * (b[1] - a[1])];
    let rad = |s: f64| c.radius_at(z - (za + s * dz)).min(r);
    if c.is_flat() {
        return capsule_row(at(s0), at(s1), r, v);
    }
    if dz.abs() < 1e-12 {
        return capsule_row(at(0.0), at(1.0), rad(0.0), v);
    }
    // Radius ändert sich mit der Höhe der Spitze: in Stücken, je Stück die Hülle der Endscheiben.
    let span = ((s1 - s0) * dz).abs();
    let n = ((span / (hf / 8.0).max(0.01)).ceil() as usize).clamp(1, 64);
    let mut out = None;
    for k in 0..n {
        let sa = s0 + (s1 - s0) * k as f64 / n as f64;
        let sb = s0 + (s1 - s0) * (k + 1) as f64 / n as f64;
        out = union(out, hull_row(at(sa), rad(sa), at(sb), rad(sb), v));
    }
    out
}

/// Nimmt `[lo, hi]` aus dem Stäbchen. Gibt zurück, wo sich etwas geändert hat.
fn subtract(ray: &mut Ray, lo: f32, hi: f32) -> Option<(f32, f32)> {
    if !ray.iter().any(|iv| iv[1] > lo && iv[0] < hi) {
        return None;
    }
    let mut changed = (f32::INFINITY, f32::NEG_INFINITY);
    let mut out: Ray = Vec::with_capacity(ray.len() + 1);
    for &iv in ray.iter() {
        if iv[1] <= lo || iv[0] >= hi {
            out.push(iv);
            continue;
        }
        changed.0 = changed.0.min(iv[0].max(lo));
        changed.1 = changed.1.max(iv[1].min(hi));
        if iv[0] < lo {
            out.push([iv[0], lo]);
        }
        if iv[1] > hi {
            out.push([hi, iv[1]]);
        }
    }
    *ray = out;
    Some(changed)
}

/// 20: der Punkt, der am besten auf allen Ebenen (Punkt, Normale) liegt, mit etwas Zug zu `c`
/// (wo die Ebenen ihn nicht festlegen, z. B. entlang einer Kante). `None`: keine Normalen.
fn qef(hits: &[([f64; 3], Option<[f64; 3]>)], c: [f64; 3]) -> Option<[f64; 3]> {
    const W: f64 = 0.05;
    let mut m = [[0.0f64; 3]; 3];
    let mut r = [0.0f64; 3];
    let mut any = false;
    for (p, n) in hits {
        let Some(n) = n else { continue };
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if !(l > 1e-12) {
            continue;
        }
        let n = [n[0] / l, n[1] / l, n[2] / l];
        let d = n[0] * (p[0] - c[0]) + n[1] * (p[1] - c[1]) + n[2] * (p[2] - c[2]);
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += n[i] * n[j];
            }
            r[i] += n[i] * d;
        }
        any = true;
    }
    if !any {
        return None;
    }
    for (i, row) in m.iter_mut().enumerate() {
        row[i] += W;
    }
    // Gelöst relativ zu `c` (Cramer).
    let det = |m: &[[f64; 3]; 3]| m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    let d0 = det(&m);
    if d0.abs() < 1e-18 {
        return None;
    }
    let mut x = [0.0; 3];
    for (k, xk) in x.iter_mut().enumerate() {
        let mut mk = m;
        for i in 0..3 {
            mk[i][k] = r[i];
        }
        *xk = det(&mk) / d0;
    }
    Some([c[0] + x[0], c[1] + x[1], c[2] + x[2]])
}

impl ZMap {
    /// 20: Seitenstäbchen anlegen (für die Anzeige). Vor dem ersten Schnitt aufrufen; sie gehen
    /// von der Rohteilform aus (auch Zylinder, „Aus Körper“, aus dem Setup davor).
    pub fn enable_sides(&mut self) {
        let (g, w, d) = (self.g, (self.nx - 1) as f64 * self.g, (self.ny - 1) as f64 * self.g);
        let height = (self.top - self.bottom).max(0.0);
        let mut s = 1usize;
        while (s as f64) * g < RAY_STEP * 0.75 && s < TILE {
            s *= 2;
        }
        let count = |s: usize| {
            let h = s as f64 * g;
            let nz = (height / h).floor() as usize + 1;
            nz * ((self.ny - 1) / s + 1 + (self.nx - 1) / s + 1)
        };
        while count(s) > MAX_RAYS && s < TILE {
            s *= 2;
        }
        let h = s as f64 * g;
        let nz = (height / h + 1e-9).floor() as usize + 1;
        let (nyr, nxr) = ((self.ny - 1) / s + 1, (self.nx - 1) / s + 1);
        let (x0, y0) = (self.x0 as f32, self.y0 as f32);
        let (x1, y1) = ((self.x0 + w) as f32, (self.y0 + d) as f32);
        let mut xr: Vec<Ray> = Vec::with_capacity(nz * nyr);
        let mut yr: Vec<Ray> = Vec::with_capacity(nz * nxr);
        let shaped = self.start.is_some() || self.floor.is_some();
        // Material auf einer Linie aus den Säulen: drin, wo Boden ≤ z < Oberkante; die Grenzen
        // in der Mitte zwischen zwei Rasterpunkten.
        let line = |n: usize, z: f32, col: &dyn Fn(usize) -> (f32, f32), at: &dyn Fn(usize) -> f32, lo: f32, hi: f32| -> Ray {
            let mut out: Ray = Vec::new();
            let mut open: Option<f32> = None;
            for i in 0..n {
                let (f, t) = col(i);
                let inside = z >= f - 1e-5 && z < t;
                match (inside, open) {
                    (true, None) => open = Some(if i == 0 { lo } else { at(i) - (g as f32) / 2.0 }),
                    (false, Some(o)) => {
                        out.push([o, at(i) - (g as f32) / 2.0]);
                        open = None;
                    }
                    _ => {}
                }
            }
            if let Some(o) = open {
                out.push([o, hi]);
            }
            out
        };
        for k in 0..nz {
            let z = (self.bottom + k as f64 * h) as f32;
            for jr in 0..nyr {
                let j = jr * s;
                xr.push(if shaped {
                    line(self.nx, z, &|i| (self.base_floor(i, j), self.base(i, j)), &|i| (self.x0 + i as f64 * g) as f32, x0, x1)
                } else if z < self.top as f32 {
                    vec![[x0, x1]]
                } else {
                    Vec::new()
                });
            }
            for ir in 0..nxr {
                let i = ir * s;
                yr.push(if shaped {
                    line(self.ny, z, &|j| (self.base_floor(i, j), self.base(i, j)), &|j| (self.y0 + j as f64 * g) as f32, y0, y1)
                } else if z < self.top as f32 {
                    vec![[y0, y1]]
                } else {
                    Vec::new()
                });
            }
        }
        let init = std::sync::Arc::new((xr.clone(), yr.clone()));
        self.sides = Some(Box::new(SideDexels { s, h, z0: self.bottom, nz, nyr, nxr, xr, yr, init }));
    }

    /// 20: die Seitenstäbchen, wenn angelegt.
    pub fn side_dexels(&self) -> Option<&SideDexels> {
        self.sides.as_deref()
    }

    /// 20: Seitenstäbchen wie vor dem ersten Schnitt.
    pub(super) fn reset_sides(&mut self) {
        if let Some(sd) = self.sides.as_mut() {
            sd.xr = sd.init.0.clone();
            sd.yr = sd.init.1.clone();
        }
    }

    /// 20: die Bewegung von `a` nach `b` aus den Seitenstäbchen schneiden; geänderte Kacheln
    /// bekommen eine neue Nummer (die Anzeige baut sie neu).
    pub(super) fn cut_sides(&mut self, c: &SimCutter, a: P3, b: P3) {
        let Some(mut sd) = self.sides.take() else { return };
        let r = c.radius - 1e-6;
        let hf = c.full_height();
        let zlo = a[2].min(b[2]);
        let zfull = a[2].max(b[2]) + hf;
        let kmin = (((zlo - sd.z0) / sd.h).ceil().max(0.0)) as usize;
        let mut touched: Vec<(usize, usize, usize, usize)> = Vec::new();
        if kmin < sd.nz {
            let (g, s) = (self.g, sd.s);
            // In X: Zeilen y; (u, v) = (x, y).
            let (vlo, vhi) = (a[1].min(b[1]) - r, a[1].max(b[1]) + r);
            let jr0 = (((vlo - self.y0) / (g * s as f64)).ceil().max(0.0)) as usize;
            let jr1 = ((((vhi - self.y0) / (g * s as f64)).floor()).max(-1.0) as isize).min(sd.nyr as isize - 1);
            let jrs: Vec<usize> = if jr1 >= jr0 as isize { (jr0..=jr1 as usize).collect() } else { Vec::new() };
            let full_x: Vec<Option<(f64, f64)>> = jrs.iter().map(|&jr| capsule_row([a[0], a[1]], [b[0], b[1]], r, self.y0 + (jr * s) as f64 * g)).collect();
            // In Y: Spalten x; (u, v) = (y, x).
            let (ulo, uhi) = (a[0].min(b[0]) - r, a[0].max(b[0]) + r);
            let ir0 = (((ulo - self.x0) / (g * s as f64)).ceil().max(0.0)) as usize;
            let ir1 = ((((uhi - self.x0) / (g * s as f64)).floor()).max(-1.0) as isize).min(sd.nxr as isize - 1);
            let irs: Vec<usize> = if ir1 >= ir0 as isize { (ir0..=ir1 as usize).collect() } else { Vec::new() };
            let (ay, by) = ([a[1], a[0], a[2]], [b[1], b[0], b[2]]);
            let full_y: Vec<Option<(f64, f64)>> = irs.iter().map(|&ir| capsule_row([ay[0], ay[1]], [by[0], by[1]], r, self.x0 + (ir * s) as f64 * g)).collect();
            // Von oben gefräst ist das Material über jedem Punkt ein Stück [Boden, Oberkante]:
            // ist ein Stäbchen leer, sind es die darüber auch (nicht bei gewendetem Rohteil).
            let stop_empty = self.floor.is_none();
            for (n, &jr) in jrs.iter().enumerate() {
                let y = self.y0 + (jr * s) as f64 * g;
                for k in kmin..sd.nz {
                    let ray = &mut sd.xr[k * sd.nyr + jr];
                    if ray.is_empty() {
                        if stop_empty {
                            break;
                        }
                        continue;
                    }
                    let z = sd.z0 + k as f64 * sd.h;
                    let range = if z >= zfull { full_x[n] } else { swept_row(c, r, a, b, z, y) };
                    let Some((lo, hi)) = range else { continue };
                    if let Some((c0, c1)) = subtract(ray, lo as f32, hi as f32) {
                        let i0 = (((c0 as f64 - self.x0) / g).floor() - 1.0).max(0.0) as usize;
                        let i1 = ((((c1 as f64 - self.x0) / g).ceil() + 1.0).max(0.0) as usize).min(self.nx - 1);
                        touched.push((i0, i1, jr * s, jr * s));
                    }
                }
            }
            for (n, &ir) in irs.iter().enumerate() {
                let x = self.x0 + (ir * s) as f64 * g;
                for k in kmin..sd.nz {
                    let ray = &mut sd.yr[k * sd.nxr + ir];
                    if ray.is_empty() {
                        if stop_empty {
                            break;
                        }
                        continue;
                    }
                    let z = sd.z0 + k as f64 * sd.h;
                    let range = if z >= zfull { full_y[n] } else { swept_row(c, r, ay, by, z, x) };
                    let Some((lo, hi)) = range else { continue };
                    if let Some((c0, c1)) = subtract(ray, lo as f32, hi as f32) {
                        let j0 = (((c0 as f64 - self.y0) / g).floor() - 1.0).max(0.0) as usize;
                        let j1 = ((((c1 as f64 - self.y0) / g).ceil() + 1.0).max(0.0) as usize).min(self.ny - 1);
                        touched.push((ir * s, ir * s, j0, j1));
                    }
                }
            }
        }
        self.sides = Some(sd);
        if touched.is_empty() {
            return;
        }
        let mut tiles: Vec<usize> = Vec::new();
        for (i0, i1, j0, j1) in touched {
            for tj in j0 / TILE..=j1 / TILE {
                for ti in i0 / TILE..=i1 / TILE {
                    tiles.push(tj * self.tx + ti);
                }
            }
        }
        tiles.sort_unstable();
        tiles.dedup();
        for ti in tiles {
            if self.tiles[ti].is_none() {
                self.make_tile(ti);
            }
            if let Some(t) = self.tiles[ti].as_mut() {
                t.rev += 1;
            }
        }
        self.revision += 1;
    }

    /// 20: die glatte Oberfläche der Kachel `(ti, tj)` aus Höhenkarte und Seitenstäbchen
    /// (Surface Nets, siehe Modulbeschreibung): 3 Punkte, ihre Normalen und ein Farbschlüssel.
    /// `stride`: Gitterweite in Rasterpunkten (mindestens die der Stäbchen). Ohne Stäbchen wie
    /// [`ZMap::tile_surface_keyed`].
    pub fn tile_mesh(&self, ti: usize, tj: usize, stride: usize, key: &dyn Fn(usize, usize) -> u16, walls_by_top: bool, out: &mut impl FnMut([[f32; 3]; 3], [[f32; 3]; 3], u16)) {
        self.tile_mesh_grown(ti, tj, stride, [false; 4], key, walls_by_top, out);
    }

    /// Wie [`ZMap::tile_mesh`]; `grow` (links, rechts, vorne, hinten): dort eine Gitterweite über
    /// die Kachel hinaus zeichnen. Für Kacheln neben einer mit anderer Schrittweite (die Ansicht
    /// zeichnet weit weg gröber): sonst bliebe dazwischen ein feiner Spalt.
    #[allow(clippy::too_many_arguments)]
    pub fn tile_mesh_grown(&self, ti: usize, tj: usize, stride: usize, grow: [bool; 4], key: &dyn Fn(usize, usize) -> u16, walls_by_top: bool, out: &mut impl FnMut([[f32; 3]; 3], [[f32; 3]; 3], u16)) {
        let Some(sd) = self.sides.as_deref() else {
            self.tile_surface_keyed(ti, tj, stride, key, walls_by_top, out);
            return;
        };
        let q = stride.max(sd.s).next_power_of_two().min(TILE);
        let l = q / sd.s; // Stäbchen-Höhen je Gitterhöhe
        let hz = q as f64 * self.g;
        let (i0, j0) = (ti * TILE, tj * TILE);
        if i0 >= self.nx || j0 >= self.ny {
            return;
        }
        let g = self.g;
        let x_end = self.x0 + (self.nx - 1) as f64 * g;
        let y_end = self.y0 + (self.ny - 1) as f64 * g;
        // Gitterlinien: Vielfache von q, das letzte Raster dazu, zwei weitere je Seite (Rand
        // für die Normalen), außerhalb des Rohteils „Geister“ mit der Säule am Rand.
        let lines = |start: usize, n: usize| -> (Vec<isize>, usize, usize) {
            let last = n as isize - 1;
            let own_end = (start + TILE).min(n) as isize; // eigene Linien: start ≤ I < own_end
            let qi = q as isize;
            let mut v: Vec<isize> = Vec::new();
            let mut a = start as isize - 3 * qi; // davor (unter 0: Geister)
            while a < own_end + 3 * qi && a <= last {
                v.push(a);
                a += qi;
            }
            if own_end + 3 * qi > last && *v.last().unwrap_or(&-1) < last {
                v.push(last);
            }
            if v.last() == Some(&last) {
                v.push(last + qi);
                v.push(last + 2 * qi);
            }
            let first = v.iter().position(|&x| x >= start as isize).unwrap_or(0);
            let end = v.iter().position(|&x| x >= own_end).unwrap_or(v.len());
            (v, first, end)
        };
        let (xs, mut ax0, mut ax1) = lines(i0, self.nx);
        let (ys, mut by0, mut by1) = lines(j0, self.ny);
        if grow[0] {
            ax0 -= 1;
        }
        if grow[1] && ax1 + 2 < xs.len() {
            ax1 += 1;
        }
        if grow[2] {
            by0 -= 1;
        }
        if grow[3] && by1 + 2 < ys.len() {
            by1 += 1;
        }
        let (na, nb) = (xs.len(), ys.len());
        if na < 2 || nb < 2 {
            return;
        }
        let ci = |a: usize| xs[a].clamp(0, self.nx as isize - 1) as usize;
        let cj = |b: usize| ys[b].clamp(0, self.ny as isize - 1) as usize;
        let px = |a: usize| self.x0 + xs[a] as f64 * g;
        let py = |b: usize| self.y0 + ys[b] as f64 * g;
        // Säulen: (Boden, Oberkante).
        let mut col = vec![(0f32, 0f32); na * nb];
        let (mut zlo, mut zhi) = (f32::INFINITY, f32::NEG_INFINITY);
        let mut flat = true;
        let (f00, t00, k00) = (self.base_floor(ci(0), cj(0)), self.at(ci(0), cj(0)), key(ci(0), cj(0)));
        for b in 0..nb {
            for a in 0..na {
                let (i, j) = (ci(a), cj(b));
                let t = self.at(i, j);
                let f = if t <= self.bottom as f32 + 1e-6 { self.bottom as f32 } else { self.base_floor(i, j) };
                col[b * na + a] = (f, t);
                if t > f {
                    zlo = zlo.min(f);
                    zhi = zhi.max(t);
                }
                if t != t00 || f != f00 || key(i, j) != k00 {
                    flat = false;
                }
            }
        }
        if flat {
            if t00 <= f00 {
                return;
            }
            // Ebene Kachel: ein Fächer um die Mitte, dessen Rand genau die Punkte der
            // Nachbarkacheln trifft (gleiche Rechnung wie unten, sonst gäbe es feine Risse).
            let z = t00;
            let cx = |a: usize| ((((0.0 + px(a)) + px(a + 1)) + px(a)) + px(a + 1)) / 4.0;
            let cy = |b: usize| ((((0.0 + py(b)) + py(b)) + py(b + 1)) + py(b + 1)) / 4.0;
            let vx = |a: usize| cx(a).clamp(self.x0, x_end) as f32;
            let vy = |b: usize| cy(b).clamp(self.y0, y_end) as f32;
            let (a0, a1, b0, b1) = (ax0 - 1, ax1 - 1, by0 - 1, by1 - 1);
            let mut ring: Vec<[f32; 3]> = Vec::new();
            for a in a0..a1 {
                ring.push([vx(a), vy(b0), z]);
            }
            for b in b0..b1 {
                ring.push([vx(a1), vy(b), z]);
            }
            for a in (a0 + 1..=a1).rev() {
                ring.push([vx(a), vy(b1), z]);
            }
            for b in (b0 + 1..=b1).rev() {
                ring.push([vx(a0), vy(b), z]);
            }
            let m = [(vx(a0) + vx(a1)) / 2.0, (vy(b0) + vy(b1)) / 2.0, z];
            let up = [0.0f32, 0.0, 1.0];
            for k in 0..ring.len() {
                out([m, ring[k], ring[(k + 1) % ring.len()]], [up; 3], k00);
            }
            return;
        }
        if zlo > zhi {
            return;
        }
        // Höhen: Vielfache von hz über dem Boden, nur wo die Kachel etwas hat, und eine darüber.
        let kmax_all = ((self.top - sd.z0) / hz + 1e-9).floor() as isize; // ≤ Oberkante
        let k_lo = ((((zlo as f64) - sd.z0) / hz).floor() as isize - 1).max(-1);
        let k_hi = ((((zhi as f64) - sd.z0) / hz).ceil() as isize + 1).min(kmax_all + 1);
        if k_hi <= k_lo {
            return;
        }
        let nk = (k_hi - k_lo + 1) as usize;
        let zk = |k: usize| sd.z0 + (k_lo + k as isize) as f64 * hz;
        let inside = |a: usize, b: usize, k: usize| -> bool {
            let (f, t) = col[b * na + a];
            let z = zk(k) as f32;
            z >= f - 1e-5 && z < t
        };
        let mut ins = vec![false; na * nb * nk];
        for k in 0..nk {
            for b in 0..nb {
                for a in 0..na {
                    ins[(k * nb + b) * na + a] = inside(a, b, k);
                }
            }
        }
        let is_in = |a: usize, b: usize, k: usize| ins[(k * nb + b) * na + a];
        // Schnittpunkte auf den Gitterkanten.
        let dexel_k = |k: usize| -> Option<usize> {
            let kk = k_lo + k as isize;
            (kk >= 0 && (kk as usize) * l < sd.nz).then_some(kk as usize * l)
        };
        // Auf einem Stäbchen: das Ende des Abschnitts, in dem `from` liegt (Richtung +), oder der
        // Anfang des Abschnitts, in dem `to` liegt (Richtung −), wenn es zwischen beiden liegt.
        let ray_cross = |ray: &[[f32; 2]], u0: f64, u1: f64, in_first: bool| -> Option<f64> {
            let tol = 1e-4;
            if in_first {
                ray.iter().find(|iv| (iv[0] as f64) <= u0 + tol && (iv[1] as f64) >= u0 - tol).map(|iv| iv[1] as f64).filter(|e| *e >= u0 - tol && *e <= u1 + tol)
            } else {
                ray.iter().find(|iv| (iv[0] as f64) <= u1 + tol && (iv[1] as f64) >= u1 - tol).map(|iv| iv[0] as f64).filter(|e| *e >= u0 - tol && *e <= u1 + tol)
            }
        };
        // Ersatz, wenn ein Stäbchen fehlt: aus den Höhen der beiden Säulen.
        let by_heights = |c0: (f32, f32), c1: (f32, f32), z: f64, in_first: bool| -> f64 {
            let (t0, t1) = (c0.1 as f64, c1.1 as f64);
            let tt = if in_first { (t0 - z) / (t0 - t1) } else { (z - t0) / (t1 - t0) };
            if tt.is_finite() { tt.clamp(0.0, 1.0) } else { 0.5 }
        };
        // 20: Normalen an den Schnittpunkten (für scharfe Kanten): aus den Nachbarstäbchen bzw. den
        // Nachbarsäulen, je Richtung die flachere einseitige Steigung (an einer Kante bleibt so
        // jede Fläche für sich).
        let s_i = sd.s as isize;
        let near_end = |ray: &[[f32; 2]], u: f64, is_end: bool, dmax: f64| -> Option<f64> {
            let mut best: Option<f64> = None;
            for iv in ray {
                let c = if is_end { iv[1] } else { iv[0] } as f64;
                if (c - u).abs() <= dmax && best.is_none_or(|b| (c - u).abs() < (b - u).abs()) {
                    best = Some(c);
                }
            }
            best
        };
        let flatter = |a: Option<f64>, b: Option<f64>| -> f64 {
            match (a, b) {
                (Some(a), Some(b)) => {
                    if a.abs() <= b.abs() { a } else { b }
                }
                (Some(a), None) => a,
                (None, Some(b)) => b,
                (None, None) => 0.0,
            }
        };
        let hs = sd.s as f64 * g;
        // Stäbchen in X (`yrays`: false) bzw. Y (true) auf Rasterlinie `line`, Höhe `dk`.
        let ray_at = |yrays: bool, line: isize, dk: isize| -> Option<&[[f32; 2]]> {
            let n = if yrays { self.nx } else { self.ny } as isize;
            if line < 0 || line >= n || dk < 0 || line % s_i != 0 {
                return None;
            }
            if yrays { sd.y_ray(line as usize, dk as usize) } else { sd.x_ray(line as usize, dk as usize) }
        };
        // Normale an einem Schnittpunkt `u` auf dem Stäbchen (Linie `line`, Höhe `dk`). `None`:
        // auf keinem Nachbarstäbchen daneben ein passender Punkt (die Wand läuft fast längs des
        // Stäbchens) – dann sagt die Normale nichts.
        let ray_normal = |yrays: bool, line: usize, dk: usize, u: f64, is_end: bool| -> Option<[f64; 3]> {
            let (line, dk) = (line as isize, dk as isize);
            let side = |l: isize, k: isize, d: f64| ray_at(yrays, l, k).and_then(|r| near_end(r, u, is_end, d));
            let (lp, lm) = (side(line + s_i, dk, 4.0 * hs), side(line - s_i, dk, 4.0 * hs));
            if lp.is_none() && lm.is_none() {
                return None;
            }
            let dl = flatter(lp.map(|v| (v - u) / hs), lm.map(|v| (u - v) / hs));
            let dz = flatter(side(line, dk + 1, 4.0 * sd.h).map(|v| (v - u) / sd.h), side(line, dk - 1, 4.0 * sd.h).map(|v| (u - v) / sd.h));
            Some(if yrays { [-dl, 1.0, -dz] } else { [1.0, -dl, -dz] })
        };
        let col_normal = |i: usize, j: usize| -> [f64; 3] {
            let t = self.at(i, j) as f64;
            let d = |ii: isize, jj: isize| -> Option<f64> {
                (ii >= 0 && jj >= 0 && (ii as usize) < self.nx && (jj as usize) < self.ny).then(|| self.at(ii as usize, jj as usize) as f64)
            };
            let (ii, jj) = (i as isize, j as isize);
            let tx = flatter(d(ii + 1, jj).map(|v| (v - t) / g), d(ii - 1, jj).map(|v| (t - v) / g));
            let ty = flatter(d(ii, jj + 1).map(|v| (v - t) / g), d(ii, jj - 1).map(|v| (t - v) / g));
            [-tx, -ty, 1.0]
        };
        // Schnittpunkt und (wenn bekannt) Normale.
        let x_cross = |a: usize, b: usize, k: usize| -> ([f64; 3], Option<[f64; 3]>) {
            let (u0, u1) = (px(a), px(a + 1));
            let z = zk(k);
            let in_first = is_in(a, b, k);
            let j = cj(b);
            let dk = dexel_k(k);
            let ray = (ys[b] >= 0 && ys[b] < self.ny as isize).then(|| dk.and_then(|dk| sd.x_ray(j, dk))).flatten();
            match ray.and_then(|r| ray_cross(r, u0, u1, in_first)) {
                Some(x) => ([x, py(b), z], dk.and_then(|dk| ray_normal(false, j, dk, x, in_first))),
                None => ([u0 + (u1 - u0) * by_heights(col[b * na + a], col[b * na + a + 1], z, in_first), py(b), z], None),
            }
        };
        let y_cross = |a: usize, b: usize, k: usize| -> ([f64; 3], Option<[f64; 3]>) {
            let (u0, u1) = (py(b), py(b + 1));
            let z = zk(k);
            let in_first = is_in(a, b, k);
            let i = ci(a);
            let dk = dexel_k(k);
            let ray = (xs[a] >= 0 && xs[a] < self.nx as isize).then(|| dk.and_then(|dk| sd.y_ray(i, dk))).flatten();
            match ray.and_then(|r| ray_cross(r, u0, u1, in_first)) {
                Some(y) => ([px(a), y, z], dk.and_then(|dk| ray_normal(true, i, dk, y, in_first))),
                None => ([px(a), u0 + (u1 - u0) * by_heights(col[b * na + a], col[(b + 1) * na + a], z, in_first), z], None),
            }
        };
        let z_cross = |a: usize, b: usize, k: usize| -> ([f64; 3], Option<[f64; 3]>) {
            let (f, t) = col[b * na + a];
            let (z0, z1) = (zk(k), zk(k + 1));
            let top = (t as f64) > z0 - 1e-6 && (t as f64) <= z1 + 1e-6;
            let z = if top { t as f64 } else { f as f64 };
            let n = if top { col_normal(ci(a), cj(b)) } else { [0.0, 0.0, 1.0] };
            ([px(a), py(b), z.clamp(z0, z1)], Some(n))
        };
        // Je Zelle mit Vorzeichenwechsel ein Punkt. Nur Ober- oder Unterseite: Mittel der
        // Schnittpunkte (genau wie die ebenen Kacheln). Mit Wand: der Punkt, der am besten auf
        // allen Tangentialebenen liegt (Dual Contouring), leicht zum Mittel gezogen – so liegen
        // Kanten (Wand trifft Boden oder Oberseite) scharf auf der Kante statt abgeschrägt.
        let (ca, cb, ck) = (na - 1, nb - 1, nk - 1);
        let mut vid = vec![u32::MAX; ca * cb * ck];
        let mut verts: Vec<[f64; 3]> = Vec::new();
        let mut hits: Vec<([f64; 3], Option<[f64; 3]>)> = Vec::with_capacity(12);
        for k in 0..ck {
            for b in 0..cb {
                for a in 0..ca {
                    let mut any_in = false;
                    let mut any_out = false;
                    for (da, db, dk) in [(0, 0, 0), (1, 0, 0), (0, 1, 0), (1, 1, 0), (0, 0, 1), (1, 0, 1), (0, 1, 1), (1, 1, 1)] {
                        if is_in(a + da, b + db, k + dk) {
                            any_in = true;
                        } else {
                            any_out = true;
                        }
                    }
                    if !(any_in && any_out) {
                        continue;
                    }
                    hits.clear();
                    for (db, dk) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        if is_in(a, b + db, k + dk) != is_in(a + 1, b + db, k + dk) {
                            hits.push(x_cross(a, b + db, k + dk));
                        }
                    }
                    for (da, dk) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        if is_in(a + da, b, k + dk) != is_in(a + da, b + 1, k + dk) {
                            hits.push(y_cross(a + da, b, k + dk));
                        }
                    }
                    let walls = hits.len();
                    for (da, db) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        if is_in(a + da, b + db, k) != is_in(a + da, b + db, k + 1) {
                            hits.push(z_cross(a + da, b + db, k));
                        }
                    }
                    let mut sum = [0.0f64; 3];
                    for (q, _) in &hits {
                        sum[0] += q[0];
                        sum[1] += q[1];
                        sum[2] += q[2];
                    }
                    let n = hits.len() as f64;
                    let mut p = [sum[0] / n, sum[1] / n, sum[2] / n];
                    if walls > 0 {
                        if let Some(v) = qef(&hits, p) {
                            let lo = [px(a), py(b), zk(k)];
                            let hi = [px(a + 1), py(b + 1), zk(k + 1)];
                            p = [v[0].clamp(lo[0], hi[0]), v[1].clamp(lo[1], hi[1]), v[2].clamp(lo[2], hi[2])];
                        }
                    }
                    // Geister: auf den Rohteilrand.
                    p[0] = p[0].clamp(self.x0, x_end);
                    p[1] = p[1].clamp(self.y0, y_end);
                    p[2] = p[2].max(self.bottom);
                    vid[(k * cb + b) * ca + a] = verts.len() as u32;
                    verts.push(p);
                }
            }
        }
        let cell = |a: usize, b: usize, k: usize| -> u32 { vid[(k * cb + b) * ca + a] };
        // Vierecke: je Gitterkante mit Vorzeichenwechsel die vier Zellen drum herum.
        struct Quad {
            v: [u32; 4],
            n: [f32; 3],
            key: u16,
            own: bool,
        }
        let mut quads: Vec<Quad> = Vec::new();
        let mut push = |mut v: [u32; 4], axis: usize, out_dir: f64, key: u16, own: bool, verts: &[[f64; 3]]| {
            if v.contains(&u32::MAX) {
                return;
            }
            let p = |k: usize| verts[v[k] as usize];
            let d1 = [p(2)[0] - p(0)[0], p(2)[1] - p(0)[1], p(2)[2] - p(0)[2]];
            let d2 = [p(3)[0] - p(1)[0], p(3)[1] - p(1)[1], p(3)[2] - p(1)[2]];
            let mut n = [d1[1] * d2[2] - d1[2] * d2[1], d1[2] * d2[0] - d1[0] * d2[2], d1[0] * d2[1] - d1[1] * d2[0]];
            if n[axis] * out_dir < 0.0 {
                v.reverse();
                n = [-n[0], -n[1], -n[2]];
            }
            let ln = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            if ln < 1e-18 {
                return;
            }
            quads.push(Quad { v, n: [(n[0] / ln) as f32, (n[1] / ln) as f32, (n[2] / ln) as f32], key, own });
        };
        let own_a = |a: usize| a >= ax0 && a < ax1;
        let own_b = |b: usize| b >= by0 && b < by1;
        for k in 1..ck {
            for b in 1..cb {
                for a in 0..ca {
                    // Kante in X von (a, b, k) nach (a+1, b, k).
                    let (i0n, i1n) = (is_in(a, b, k), is_in(a + 1, b, k));
                    if i0n != i1n {
                        let v = [cell(a, b - 1, k - 1), cell(a, b, k - 1), cell(a, b, k), cell(a, b - 1, k)];
                        let (ka, kb) = (ci(a), ci(a + 1));
                        let inner = if i0n { ka } else { kb };
                        let outer = if i0n { kb } else { ka };
                        let kk = key(if walls_by_top { inner } else { outer }, cj(b));
                        push(v, 0, if i0n { 1.0 } else { -1.0 }, kk, own_a(a) && own_b(b), &verts);
                    }
                }
            }
        }
        for k in 1..ck {
            for b in 0..cb {
                for a in 1..ca {
                    let (i0n, i1n) = (is_in(a, b, k), is_in(a, b + 1, k));
                    if i0n != i1n {
                        let v = [cell(a - 1, b, k - 1), cell(a - 1, b, k), cell(a, b, k), cell(a, b, k - 1)];
                        let (ka, kb) = (cj(b), cj(b + 1));
                        let inner = if i0n { ka } else { kb };
                        let outer = if i0n { kb } else { ka };
                        let kk = key(ci(a), if walls_by_top { inner } else { outer });
                        push(v, 1, if i0n { 1.0 } else { -1.0 }, kk, own_a(a) && own_b(b), &verts);
                    }
                }
            }
        }
        for k in 0..ck {
            for b in 1..cb {
                for a in 1..ca {
                    let (i0n, i1n) = (is_in(a, b, k), is_in(a, b, k + 1));
                    // Die Unterseite des Rohteils sieht man nicht.
                    if i0n != i1n && k_lo + k as isize >= 0 {
                        let v = [cell(a - 1, b - 1, k), cell(a, b - 1, k), cell(a, b, k), cell(a - 1, b, k)];
                        push(v, 2, if i0n { 1.0 } else { -1.0 }, key(ci(a), cj(b)), own_a(a) && own_b(b), &verts);
                    }
                }
            }
        }
        // Normalen je Punkt: Mittel der anliegenden Vierecke, die weniger als 40° abknicken.
        let mut first = vec![u32::MAX; verts.len()];
        let mut next = vec![u32::MAX; quads.len() * 4];
        for (qi, qd) in quads.iter().enumerate() {
            for c in 0..4 {
                let v = qd.v[c] as usize;
                next[qi * 4 + c] = first[v];
                first[v] = (qi * 4 + c) as u32;
            }
        }
        let vnormal = |v: u32, n0: [f32; 3]| -> [f32; 3] {
            let mut s = [0.0f32; 3];
            let mut e = first[v as usize];
            while e != u32::MAX {
                let qn = quads[e as usize / 4].n;
                if qn[0] * n0[0] + qn[1] * n0[1] + qn[2] * n0[2] >= CREASE_COS {
                    s[0] += qn[0];
                    s[1] += qn[1];
                    s[2] += qn[2];
                }
                e = next[e as usize];
            }
            let ls = (s[0] * s[0] + s[1] * s[1] + s[2] * s[2]).sqrt();
            if ls < 1e-12 { n0 } else { [s[0] / ls, s[1] / ls, s[2] / ls] }
        };
        let f = |p: [f64; 3]| [p[0] as f32, p[1] as f32, p[2] as f32];
        for qd in quads.iter().filter(|q| q.own) {
            let p: Vec<[f64; 3]> = qd.v.iter().map(|&v| verts[v as usize]).collect();
            let n: Vec<[f32; 3]> = qd.v.iter().map(|&v| vnormal(v, qd.n)).collect();
            let d02 = (0..3).map(|k| (p[0][k] - p[2][k]).powi(2)).sum::<f64>();
            let d13 = (0..3).map(|k| (p[1][k] - p[3][k]).powi(2)).sum::<f64>();
            if d02 <= d13 {
                out([f(p[0]), f(p[1]), f(p[2])], [n[0], n[1], n[2]], qd.key);
                out([f(p[0]), f(p[2]), f(p[3])], [n[0], n[2], n[3]], qd.key);
            } else {
                out([f(p[0]), f(p[1]), f(p[3])], [n[0], n[1], n[3]], qd.key);
                out([f(p[1]), f(p[2]), f(p[3])], [n[1], n[2], n[3]], qd.key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tool::ToolLibrary;
    use std::collections::HashMap;

    fn tool(kind: ToolKind, d: f64) -> SimCutter {
        let lib = ToolLibrary::standard(4150.0);
        let t = lib.tools.iter().filter(|t| t.kind == kind).min_by(|a, b| (a.diameter - d).abs().total_cmp(&(b.diameter - d).abs())).unwrap();
        SimCutter::of(t)
    }

    /// Kreis um `(cx, cy)` mit Radius `r` auf Höhe `z`, in Sehnen von 0,5 mm (wie die Zeitachse).
    fn circle(z: &mut ZMap, c: &SimCutter, cx: f64, cy: f64, r: f64, zz: f64) {
        let n = ((2.0 * std::f64::consts::PI * r) / 0.5).ceil() as usize;
        let p = |k: usize| {
            let a = 2.0 * std::f64::consts::PI * k as f64 / n as f64;
            [cx + r * a.cos(), cy + r * a.sin(), zz]
        };
        for k in 0..n {
            z.sweep(c, p(k), p(k + 1), 0);
        }
    }

    fn all_tris(z: &ZMap, stride: usize) -> Vec<([[f32; 3]; 3], [[f32; 3]; 3], u16)> {
        let mut v = Vec::new();
        for tj in 0..z.ty {
            for ti in 0..z.tx {
                z.tile_mesh(ti, tj, stride, &|i, j| z.key(i, j), false, &mut |p, n, k| v.push((p, n, k)));
            }
        }
        v
    }

    #[test]
    fn radius_at_follows_the_tool() {
        let f = tool(ToolKind::FlatEndMill, 6.0);
        assert!((f.radius_at(0.0) - f.radius).abs() < 1e-12 && f.full_height() == 0.0);
        let b = tool(ToolKind::BallEndMill, 6.0);
        assert!(b.radius_at(0.0).abs() < 1e-9);
        assert!((b.radius_at(b.radius) - b.radius).abs() < 1e-9);
        // Kugel: in Höhe h ist der Radius √(2rh − h²).
        let h = 0.7;
        assert!((b.radius_at(h) - (2.0 * b.radius * h - h * h).sqrt()).abs() < 1e-9);
    }

    #[test]
    fn hull_row_is_the_swept_disc() {
        // Zwei Scheiben, Radius wächst: jeder Punkt einer Zwischenscheibe liegt im Bereich.
        let (c0, r0, c1, r1) = ([0.0, 0.0], 0.5, [4.0, 1.0], 2.0);
        for k in 0..=40 {
            let y = -2.5 + k as f64 * 0.125;
            let row = hull_row(c0, r0, c1, r1, y);
            for m in 0..=100 {
                let s = m as f64 / 100.0;
                let c = [c0[0] + s * (c1[0] - c0[0]), c0[1] + s * (c1[1] - c0[1])];
                let r = r0 + s * (r1 - r0);
                if let Some((lo, hi)) = disk_row(c, r, y) {
                    let (a, b) = row.expect("Zeile muss etwas haben");
                    assert!(a <= lo + 1e-9 && b >= hi - 1e-9, "y {y} s {s}: [{lo}, {hi}] nicht in [{a}, {b}]");
                }
            }
        }
    }

    #[test]
    fn round_pocket_wall_sits_where_the_tool_left_it() {
        let stock = Stock { min: [0.0, 0.0, 0.0], max: [40.0, 40.0, 12.0] };
        let mut z = ZMap::new(&stock, 0.05, 4_000_000, None);
        z.enable_sides();
        let c = tool(ToolKind::FlatEndMill, 6.0);
        let r = c.radius;
        circle(&mut z, &c, 20.0, 20.0, 8.0, 6.0);
        let want = 8.0 + r;
        let tris = all_tris(&z, 1);
        let mut n = 0;
        let mut worst: f64 = 0.0;
        for (p, nn, _) in &tris {
            for (q, m) in p.iter().zip(nn) {
                // Nur die Außenwand, nicht der Rand oben und unten.
                if q[2] < 7.0 || q[2] > 11.0 || m[2].abs() > 0.2 {
                    continue;
                }
                let d = ((q[0] as f64 - 20.0).powi(2) + (q[1] as f64 - 20.0).powi(2)).sqrt();
                if d < 8.0 {
                    continue; // die Insel in der Mitte
                }
                worst = worst.max((d - want).abs());
                n += 1;
            }
        }
        assert!(n > 1000, "{n}");
        assert!(worst < 0.01, "Wand bis {worst} mm daneben");
        // Scharfe Kanten: oben (Z 12) und am Boden (Z 6) liegen Punkte genau auf der Kante.
        for edge in [12.0f32, 6.0] {
            let on = tris.iter().flat_map(|(p, _, _)| p.iter()).filter(|q| (q[2] - edge).abs() < 1e-3 && ((((q[0] as f64 - 20.0).powi(2) + (q[1] as f64 - 20.0).powi(2)).sqrt()) - want).abs() < 0.01).count();
            assert!(on > 300, "Kante bei Z {edge}: {on} Punkte darauf");
        }
        // Die Wand ist glatt: Nachbarnormalen auf der Wand knicken kaum.
        let walls: Vec<_> = tris.iter().filter(|(p, n, _)| p.iter().all(|q| q[2] > 7.0 && q[2] < 11.0) && n.iter().all(|m| m[2].abs() < 0.2)).collect();
        assert!(!walls.is_empty());
        for (p, n, _) in &walls {
            let d = ((p[0][0] as f64 - 20.0).powi(2) + (p[0][1] as f64 - 20.0).powi(2)).sqrt();
            if d < 8.0 {
                continue;
            }
            // Normale zeigt zur Mitte (Wand der Tasche), ohne Streifen.
            let to_c = [(20.0 - p[0][0] as f64) / d, (20.0 - p[0][1] as f64) / d];
            for m in n {
                let dot = m[0] as f64 * to_c[0] + m[1] as f64 * to_c[1];
                assert!(dot > 0.99, "Normale {m:?} bei {:?}", p[0]);
            }
        }
    }

    #[test]
    fn no_gaps_between_tiles() {
        let stock = Stock { min: [0.0, 0.0, 0.0], max: [30.0, 25.0, 10.0] };
        let mut z = ZMap::new(&stock, 0.05, 4_000_000, None);
        z.enable_sides();
        let c = tool(ToolKind::FlatEndMill, 6.0);
        circle(&mut z, &c, 12.0, 11.0, 5.0, 5.0);
        let b = tool(ToolKind::BallEndMill, 6.0);
        z.sweep(&b, [3.0, 22.0, 8.0], [27.0, 4.0, 6.5], 0);
        // Durch bis unten.
        z.sweep(&c, [20.0, 3.0, -1.0], [28.0, 3.0, -1.0], 0);
        for stride in [1, 2, 4] {
            let tris = all_tris(&z, stride);
            let key = |p: [f32; 3]| (p[0].to_bits(), p[1].to_bits(), p[2].to_bits());
            let mut edges: HashMap<((u32, u32, u32), (u32, u32, u32)), i32> = HashMap::new();
            for (p, _, _) in &tris {
                for k in 0..3 {
                    let (a, b) = (key(p[k]), key(p[(k + 1) % 3]));
                    if a == b {
                        continue;
                    }
                    let e = if a < b { (a, b) } else { (b, a) };
                    *edges.entry(e).or_default() += 1;
                }
            }
            let on_rim = |p: (u32, u32, u32)| {
                let (x, y, zz) = (f32::from_bits(p.0) as f64, f32::from_bits(p.1) as f64, f32::from_bits(p.2) as f64);
                // Unterseite (durchgefräst) und Außenwände zeichnet die Ansicht nicht hiermit.
                zz <= z.bottom + 1e-6 || x <= z.x0 + 1e-6 || y <= z.y0 + 1e-6 || x >= z.x0 + (z.nx - 1) as f64 * z.g - 1e-6 || y >= z.y0 + (z.ny - 1) as f64 * z.g - 1e-6
            };
            let open: Vec<_> = edges.iter().filter(|(e, n)| **n % 2 == 1 && !(on_rim(e.0) && on_rim(e.1))).collect();
            assert!(open.is_empty(), "Schrittweite {stride}: {} offene Kanten, z. B. {:?}", open.len(), open.iter().take(3).map(|(e, n)| (f32::from_bits(e.0 .0), f32::from_bits(e.0 .1), f32::from_bits(e.0 .2), **n)).collect::<Vec<_>>());
        }
    }

    #[test]
    fn reset_brings_the_sides_back() {
        let stock = Stock { min: [0.0, 0.0, 0.0], max: [20.0, 20.0, 10.0] };
        let mut z = ZMap::new(&stock, 0.05, 4_000_000, None);
        z.enable_sides();
        let before = z.side_dexels().unwrap().x_ray(200, 50).unwrap().to_vec();
        let c = tool(ToolKind::FlatEndMill, 6.0);
        z.sweep(&c, [-5.0, 10.0, 2.0], [25.0, 10.0, 2.0], 0);
        assert!(z.side_dexels().unwrap().x_ray(200, 50).unwrap().is_empty(), "Nut quer durch");
        z.reset();
        assert_eq!(z.side_dexels().unwrap().x_ray(200, 50).unwrap(), before.as_slice());
    }
}

#[cfg(test)]
mod bench {
    use super::*;
    use crate::tool::ToolLibrary;

    /// `cargo test --release -p solidjak-cam bench_sides -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_sides() {
        let lib = ToolLibrary::standard(4150.0);
        let t = lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && t.diameter == 6.0).unwrap();
        let c = SimCutter::of(t);
        let stock = Stock { min: [0.0, 0.0, 0.0], max: [80.0, 50.0, 12.0] };
        // Schlangenlinien in 0,5-mm-Schritten (wie Bögen in Sehnen), 3 Tiefen.
        let mut moves: Vec<(P3, P3)> = Vec::new();
        for zz in [10.0, 8.0, 6.0] {
            let mut y = 10.0;
            let mut dir = 1.0;
            while y <= 40.0 {
                let (xa, xb) = if dir > 0.0 { (10.0, 70.0) } else { (70.0, 10.0) };
                let n = 120;
                for k in 0..n {
                    let f0 = k as f64 / n as f64;
                    let f1 = (k + 1) as f64 / n as f64;
                    let wob = |f: f64| 0.3 * (f * 40.0).sin();
                    moves.push(([xa + (xb - xa) * f0, y + wob(f0), zz], [xa + (xb - xa) * f1, y + wob(f1), zz]));
                }
                y += 2.0;
                dir = -dir;
            }
        }
        for sides in [false, true] {
            let mut z = ZMap::new(&stock, 0.05, 4_000_000, None);
            if sides {
                z.enable_sides();
            }
            let t0 = std::time::Instant::now();
            for (a, b) in &moves {
                z.sweep(&c, *a, *b, 0);
            }
            let cut = t0.elapsed();
            let t1 = std::time::Instant::now();
            let mut n = 0usize;
            for tj in 0..z.ty {
                for ti in 0..z.tx {
                    z.tile_mesh(ti, tj, 1, &|i, j| z.key(i, j), false, &mut |_, _, _| n += 1);
                }
            }
            eprintln!("Stäbchen {sides}: {} Bewegungen, schneiden {:?}, Netz {:?}, {} Dreiecke, {} Stäbchen", moves.len(), cut, t1.elapsed(), n, z.side_dexels().map_or(0, |d| d.count()));
        }
    }
}

//! 30: Vergleich fertiges Teil gegen Modell: Abweichung an jeder Stelle, Zusammenfassung mit der
//! schlimmsten Stelle, und die Stelle unter dem Mauszeiger.

use super::{CMP_GONE, CMP_OK, CMP_REST_FAR, CMP_REST_MID, CMP_REST_NEAR, CMP_UNCUT, TILE, ZMap};
use crate::surface::Cutter;

/// Ins Teil gefräst: höchstens 0,1 mm, höchstens 0,5 mm (tiefer: `u16::MAX - 1`).
pub const CMP_HURT_NEAR: u16 = 5;
pub const CMP_HURT_MID: u16 = 6;

/// Die Farbklasse für `e` mm ins Teil (positiv).
pub fn hurt_class(e: f32) -> u16 {
    if e <= 0.1 {
        CMP_HURT_NEAR
    } else if e <= 0.5 {
        CMP_HURT_MID
    } else {
        u16::MAX - 1
    }
}

/// Eine Stelle und ihre Abweichung, mm (+ Rest, − ins Teil).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub at: [f64; 3],
    pub off: f32,
}

/// Der Vergleich von oben gesehen; Flächen in mm².
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub ok: f64,
    /// Rest bis 0,5 mm, bis 2 mm, darüber (auch nie bearbeitet).
    pub rest: [f64; 3],
    pub hurt: f64,
    /// Größter Rest und tiefste Stelle im Teil.
    pub most_rest: Option<Spot>,
    pub most_hurt: Option<Spot>,
}

impl Report {
    /// Anteil der Teilfläche im Maß, 0…1.
    pub fn share(&self) -> f64 {
        let all = self.ok + self.rest.iter().sum::<f64>() + self.hurt;
        if all > 0.0 { self.ok / all } else { 0.0 }
    }
}

impl ZMap {
    /// Steigung des Modells an `(i, j)`: je Achse zur flacheren Seite hin (neben einer Wand zählt
    /// der Boden davor, nicht die Wand).
    fn slope(&self, i: usize, j: usize, m: f32) -> f32 {
        let axis = |a: Option<(usize, usize)>, b: Option<(usize, usize)>| -> f32 {
            [a, b].into_iter().flatten().filter_map(|(i, j)| self.model_at(i, j)).map(|n| (n - m).abs()).fold(f32::INFINITY, f32::min)
        };
        let x = axis(i.checked_sub(1).map(|i| (i, j)), (i + 1 < self.nx).then_some((i + 1, j)));
        let y = axis(j.checked_sub(1).map(|j| (i, j)), (j + 1 < self.ny).then_some((i, j + 1)));
        let g = self.g as f32;
        let part = |v: f32| if v.is_finite() { (v / g).powi(2) } else { 0.0 };
        (1.0 + part(x) + part(y)).sqrt()
    }

    /// Abweichung vom Modell an `(i, j)`, senkrecht zur Fläche gemessen, mm: + Rest, − ins Teil.
    /// `None`: hier ist kein Teil, oder die Kachel ist nie bearbeitet.
    pub fn deviation(&self, i: usize, j: usize) -> Option<f32> {
        let t = self.tiles[(j / TILE) * self.tx + i / TILE].as_ref()?;
        let k = (j % TILE) * TILE + i % TILE;
        let (z, m) = (t.z[k], t.model[k]);
        if !m.is_finite() {
            return None;
        }
        // Genau auf einer Wand des Teils ist jede Höhe bis zu ihrer Oberkante im Maß.
        let wall = t.walls.binary_search_by_key(&(k as u16), |w| w.0).ok().map(|w| t.walls[w].1);
        let e = if z < m { z - m } else { (z - wall.unwrap_or(m)).max(0.0) };
        Some(if e.abs() < 1e-3 { 0.0 } else { e / self.slope(i, j, m) })
    }

    /// Farbe einer Stelle, an der der Fräser zu tief war (`damaged`), nach der Tiefe.
    pub(super) fn hurt_key(&self, i: usize, j: usize) -> u16 {
        hurt_class(-self.deviation(i, j).unwrap_or(f32::NEG_INFINITY).min(0.0))
    }

    /// Fasst den Vergleich zusammen.
    pub fn compare(&self, tol: f32) -> Report {
        let mut r = Report::default();
        let cell = self.g * self.g;
        let probe = Cutter::new(0.001, 0.0);
        let mut buf = Vec::new();
        for tj in 0..self.ty {
            for ti in 0..self.tx {
                let (i0, j0) = (ti * TILE, tj * TILE);
                let (i1, j1) = ((i0 + TILE).min(self.nx), (j0 + TILE).min(self.ny));
                if self.tiles[tj * self.tx + ti].is_none() {
                    // Nie bearbeitet: ein Blick auf die Mitte der Kachel genügt.
                    let (i, j) = ((i0 + i1) / 2, (j0 + j1) / 2);
                    let (x, y) = (self.x0 + i as f64 * self.g, self.y0 + j as f64 * self.g);
                    let Some(m) = self.mesh.as_ref().and_then(|m| self.places_or_origin().iter().filter_map(|p| m.drop_with(probe, x - p[0], y - p[1], &mut buf)).max_by(f64::total_cmp)) else { continue };
                    let area = ((i1 - i0) * (j1 - j0)) as f64 * cell;
                    self.count(&mut r, [x, y], self.at(i, j) - m as f32, tol, area, false);
                    continue;
                }
                for j in j0..j1 {
                    for i in i0..i1 {
                        let Some(e) = self.deviation(i, j) else { continue };
                        let hurt = self.key(i, j) == u16::MAX - 1;
                        self.count(&mut r, [self.x0 + i as f64 * self.g, self.y0 + j as f64 * self.g], e, tol, cell, hurt);
                    }
                }
            }
        }
        r
    }

    fn places_or_origin(&self) -> &[[f64; 2]] {
        if self.places.is_empty() { &[[0.0, 0.0]] } else { &self.places }
    }

    fn count(&self, r: &mut Report, [x, y]: [f64; 2], e: f32, tol: f32, area: f64, hurt: bool) {
        let spot = || Spot { at: [x, y, self.z_near(x, y) as f64], off: e };
        if hurt {
            r.hurt += area;
            if r.most_hurt.is_none_or(|m| e < m.off) {
                r.most_hurt = Some(spot());
            }
            return;
        }
        match super::cmp_class(e, tol) {
            CMP_OK => r.ok += area,
            CMP_REST_NEAR => r.rest[0] += area,
            CMP_REST_MID => r.rest[1] += area,
            _ => r.rest[2] += area,
        }
        if e > tol && r.most_rest.is_none_or(|m| e > m.off) {
            r.most_rest = Some(spot());
        }
    }

    /// Wo der Strahl `o + t·d` zuerst auf das Rohteil trifft (Werkstück-Koordinaten).
    pub fn hit(&self, o: [f64; 3], d: [f64; 3]) -> Option<(usize, usize, [f64; 3])> {
        let hi = [self.x0 + (self.nx - 1) as f64 * self.g, self.y0 + (self.ny - 1) as f64 * self.g, self.top];
        let lo = [self.x0, self.y0, self.bottom];
        let (mut t0, mut t1) = (0.0f64, f64::INFINITY);
        for k in 0..3 {
            if d[k].abs() < 1e-12 {
                if o[k] < lo[k] || o[k] > hi[k] {
                    return None;
                }
                continue;
            }
            let (a, b) = ((lo[k] - o[k]) / d[k], (hi[k] - o[k]) / d[k]);
            (t0, t1) = (t0.max(a.min(b)), t1.min(a.max(b)));
        }
        let len = d.iter().map(|v| v * v).sum::<f64>().sqrt();
        if t0 > t1 || !(len > 0.0) {
            return None;
        }
        let n = (((t1 - t0) * len / (0.5 * self.g)).ceil() as usize).min(200_000);
        (0..=n).find_map(|k| {
            let t = t0 + (t1 - t0) * k as f64 / n.max(1) as f64;
            let p = [o[0] + t * d[0], o[1] + t * d[1], o[2] + t * d[2]];
            let i = (((p[0] - self.x0) / self.g).round().max(0.0) as usize).min(self.nx - 1);
            let j = (((p[1] - self.y0) / self.g).round().max(0.0) as usize).min(self.ny - 1);
            let (z, floor) = (self.at(i, j) as f64, self.base_floor(i, j) as f64);
            (z > floor + 1e-3 && p[2] <= z + 1e-6 && p[2] >= floor - self.g).then_some((i, j, p))
        })
    }

    /// Text für die Stelle unter dem Mauszeiger.
    pub fn say(&self, i: usize, j: usize, tol: f32) -> String {
        let mm = |v: f32| format!("{v:.2}").replace('.', ",");
        match self.compare_key(i, j, tol) {
            CMP_UNCUT => "nie bearbeitet".into(),
            CMP_GONE => "neben dem Teil, ganz durch".into(),
            _ => match self.deviation(i, j) {
                None => "neben dem Teil, Material steht noch".into(),
                Some(e) if self.key(i, j) == u16::MAX - 1 => format!("{} mm ins Teil gefräst", mm(-e)),
                Some(e) if e > tol => format!("{} mm Rest", mm(e)),
                Some(e) => format!("im Maß ({}{} mm)", if e > 0.0 { "+" } else { "" }, mm(e)),
            },
        }
    }
}

const _: () = assert!(CMP_REST_FAR < CMP_GONE && CMP_GONE < CMP_HURT_NEAR);

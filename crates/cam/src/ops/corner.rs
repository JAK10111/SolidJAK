//! 17 Teil 4: Ecken (Fusion „Corner“ aus der Manufacturing Extension), 3 Achsen.
//!
//! Ein größeres **Referenzwerkzeug** hat vorher geschlichtet; in Innenecken, Kehlen und engen
//! Stellen bleibt bei ihm Material stehen (sein Radius). Ecken sucht genau diese Stellen und
//! schlichtet nur dort mit dem kleineren Werkzeug – steil in Z-Ebenen, flach als Ringe oder
//! parallel (wie Steil & Flach, aber auf den Rest begrenzt).
//!
//! So wird der Rest gefunden (Höhenraster von oben):
//! - je Rasterpunkt q die tiefste Spitze des Referenzwerkzeugs (Drop-Cutter) `zr(q)`;
//! - was das Referenzwerkzeug überall stehen lässt, ist die untere Hülle seiner Formen:
//!   `S(p) = min über q (zr(q) + h(|p − q|))` (h = Höhe seiner Schneide über der Spitze);
//! - Rest = `S(p) − Modell(p)` (Nadel von oben); ab „Rest ab“ zählt die Stelle.
//! - Die Werkzeugmitte darf dorthin, wo sie bis auf ihren Radius (+ eine Rasterweite) an Rest
//!   kommt ([`Region::Raster`]), und nur so tief/hoch, dass ihre Schneide den Rest berührt:
//!   Spitze ≤ `S(c) − h_Werkzeug(|c − p|)` für eine Stelle c mit Rest.
//!
//! Raster: das Referenzwerkzeug steht nur auf Rasterpunkten. Neben einer steilen Wand liegt der
//! nächste Punkt oft schon zu nah an der Wand (das Werkzeug fährt oben drüber), der übernächste
//! zu weit weg – ohne Ausgleich sähe es aus, als bliebe an jeder Wand Rest bis oben. Darum zählt
//! jede Stellung so, als dürfte sie sich bis zu einer Rasterweite seitlich schieben. Die erkannte
//! Kehle wird dadurch etwa eine Rasterweite schmaler; das Werkzeug fährt ohnehin seinen Radius
//! darüber hinaus.

use crate::limits::{Region, RestMap};
use crate::program::Stock;
use crate::surface::{Cutter, TriMesh};

/// Wo das Referenzwerkzeug Rest lässt, als erlaubter Bereich für die Mitte des Werkzeugs mit
/// Radius `r`. Rückgabe: Restkarte, dickster Rest (mm), Anteil der Fläche mit Rest.
pub fn rest_map(mesh: &TriMesh, stock: &Stock, reference: Cutter, tool: Cutter, rest_min: f64) -> Result<(RestMap, f64, f64), String> {
    if mesh.is_empty() {
        return Err("Ecken: im Setup ist kein Modell".into());
    }
    let (rr, r) = (reference.radius, tool.radius);
    // Raster: fein genug für die Hülle (R/6), höchstens 250 000 Punkte.
    let m = rr + r + 1.0;
    let (lo, hi) = ([stock.min[0].min(mesh.min[0]) - m, stock.min[1].min(mesh.min[1]) - m], [stock.max[0].max(mesh.max[0]) + m, stock.max[1].max(mesh.max[1]) + m]);
    let area = (hi[0] - lo[0]) * (hi[1] - lo[1]);
    let g = (rr / 6.0).clamp(0.1, 1.0).max((area / 250_000.0).sqrt());
    let nx = ((hi[0] - lo[0]) / g).ceil() as usize + 1;
    let ny = ((hi[1] - lo[1]) / g).ceil() as usize + 1;
    let n = nx * ny;
    let xy = |k: usize| [lo[0] + (k % nx) as f64 * g, lo[1] + (k / nx) as f64 * g];
    let needle = Cutter::new(0.001, 0.0);
    // Drop-Cutter auf allen Kernen: Referenz und Nadel je Punkt.
    let threads = std::thread::available_parallelism().map_or(1, |t| t.get()).clamp(1, 16);
    let chunk = n.div_ceil(threads).max(1);
    let (zr, zn): (Vec<f64>, Vec<f64>) = std::thread::scope(|sc| {
        let parts: Vec<_> = (0..n)
            .step_by(chunk)
            .map(|s| {
                sc.spawn(move || {
                    let mut buf = Vec::new();
                    (s..(s + chunk).min(n))
                        .map(|k| {
                            let p = xy(k);
                            (mesh.drop_with(reference, p[0], p[1], &mut buf).unwrap_or(f64::NEG_INFINITY), mesh.drop_with(needle, p[0], p[1], &mut buf).unwrap_or(f64::NEG_INFINITY))
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        parts.into_iter().flat_map(|h| h.join().unwrap_or_default()).unzip()
    });
    // Die Hülle: Versätze innerhalb des Referenzradius (+ eine Rasterweite Ausgleich) mit der
    // Höhe seiner Schneide.
    let reach = ((rr + g) / g).floor() as i64;
    let mut offs: Vec<(i64, i64, f64)> = Vec::new();
    for dj in -reach..=reach {
        for di in -reach..=reach {
            let d = (di as f64).hypot(dj as f64) * g;
            if let Some(h) = reference.height((d - g).max(0.0)) {
                offs.push((di, dj, h));
            }
        }
    }
    // Die Hülle S je Punkt (−∞: kein Modell darunter).
    let env: Vec<f64> = std::thread::scope(|sc| {
        let (zr, zn, offs) = (&zr, &zn, &offs);
        let parts: Vec<_> = (0..n)
            .step_by(chunk)
            .map(|s| {
                sc.spawn(move || {
                    (s..(s + chunk).min(n))
                        .map(|k| {
                            if zn[k] == f64::NEG_INFINITY {
                                return f64::NEG_INFINITY;
                            }
                            let (i, j) = ((k % nx) as i64, (k / nx) as i64);
                            let mut s_min = f64::INFINITY;
                            for &(di, dj, h) in offs {
                                let (a, b) = (i + di, j + dj);
                                // Außerhalb des Rasters ist kein Modell: dort kommt das Werkzeug hinunter.
                                let z = if a < 0 || b < 0 || a >= nx as i64 || b >= ny as i64 { f64::NEG_INFINITY } else { zr[b as usize * nx + a as usize] };
                                s_min = s_min.min(z + h);
                                if s_min <= zn[k] {
                                    break;
                                }
                            }
                            s_min
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        parts.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    });
    let rest: Vec<f64> = env.iter().zip(&zn).map(|(s, z)| if *z == f64::NEG_INFINITY { 0.0 } else { (s - z).max(0.0) }).collect();
    let has_rest: Vec<bool> = rest.iter().map(|t| *t > rest_min).collect();
    let count = has_rest.iter().filter(|b| **b).count();
    let thickest = rest.iter().copied().fold(0.0, f64::max);
    let model_cells = zn.iter().filter(|z| **z > f64::NEG_INFINITY).count().max(1);
    // Abstand jedes Punkts zum nächsten Rest (Rest selbst: 0).
    let no_rest: Vec<bool> = has_rest.iter().map(|b| !b).collect();
    let dist = crate::ops::mill3d::distance(&no_rest, nx, ny, g);
    let sd: Vec<f32> = dist.iter().map(|d| *d as f32).collect();
    // Je Punkt: wie hoch die Spitze höchstens steht, damit die Schneide noch Rest berührt.
    let near = ((r + g) / g).ceil() as i64;
    let top: Vec<f32> = (0..n)
        .map(|k| {
            if dist[k] > r + g {
                return f32::NEG_INFINITY;
            }
            let (i, j) = ((k % nx) as i64, (k / nx) as i64);
            let mut t = f64::NEG_INFINITY;
            for dj in -near..=near {
                for di in -near..=near {
                    let (a, b) = (i + di, j + dj);
                    if a < 0 || b < 0 || a >= nx as i64 || b >= ny as i64 || (di as f64).hypot(dj as f64) * g > r + g + 1e-9 {
                        continue;
                    }
                    let q = b as usize * nx + a as usize;
                    if has_rest[q]
                        && let Some(h) = tool.height(((di as f64).hypot(dj as f64) * g - g).max(0.0))
                    {
                        t = t.max(env[q] - h);
                    }
                }
            }
            t as f32
        })
        .collect();
    let region = Region::Raster { x0: lo[0], y0: lo[1], g, nx, ny, sd, d: r + g };
    Ok((RestMap { region, top }, if count > 0 { thickest } else { 0.0 }, count as f64 / model_cells as f64))
}

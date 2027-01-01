//! Solid JAK 7: 3D strategies on the model mesh, like Fusion's FRÄSEN → 3D ▾:
//!
//! - **Adaptives 3D-Schruppen** / **3D-Versatz-Schruppen (Tasche)** ([`rough`]): the stock is
//!   taken off in Z levels (Maximale Schrupp-Tiefenzustellung, plus the Z of every flat face).
//!   In each level the tool goes round in loops at a fixed distance from the wall it may not
//!   pass (model + Aufmaß), from the inside out: it enters each closed area with a helix and
//!   then widens it by the side step, so it cuts at most one side step sideways and never
//!   plunges straight into material. „Adaptiv“ uses a small side step and the full depth
//!   (Fusion's „Optimale Zustellung“).
//!   Solid JAK 8: „Adaptiv“ keeps the load even ([`wave_level`]): after the helix the tool
//!   goes round in waves that spread from the entry through the area, each one side step
//!   farther – measured inside the area (round islands and corners), not as offsets from the
//!   wall. So it never slots through the middle of a long area and never takes a wide cut where
//!   offsets from two walls meet; the last wave runs along the wall.
//! - **Parallel** ([`parallel`]): lines across the part at a side step, the tool riding on
//!   the model (drop cutter).
//! - **Flach** ([`flat`]): only the flat floors, each at its Z, in lines and a pass round the
//!   edge.
//! - Solid JAK 8 ([`surface`]): **3D-Kontur** (Z levels along the steep walls, the tool
//!   touching them: waterlines), **Spirale** (one spiral from a centre outwards) and **Radial**
//!   (spokes from a centre), the last two riding on the model like Parallel.
//!
//! Every Z comes from [`TriMesh::drop`], so the tool never cuts into the model (with the
//! Aufmaß left on it).

use super::mill2d::Out;
use crate::geom2d::Shape;
use crate::limits::{Active, Limits};
use crate::linking::Lead;
use crate::program::{Adaptive2DParams, Flat3DParams, Parallel3DParams, ProjectParams, Rough3DParams, Setup, Surface3DParams, SurfacePattern};
use crate::surface::{Cutter, TriMesh};
use crate::tool::{Tool, ToolKind};
use crate::toolpath::{Move, P3, Toolpath};

#[path = "guided.rs"]
pub mod guided;

/// 17: the operation's limits ready for this strategy (`None`: nothing limited).
fn limits<'a>(what: &str, lim: Option<&Limits>, mesh: &'a TriMesh, su: &Setup, tool: Cutter, cut: Cutter) -> Result<Option<Active<'a>>, String> {
    lim.filter(|l| !l.is_empty()).map(|l| l.active(mesh, &su.stock, tool, cut)).transpose().map_err(|e| format!("{what}: {e}"))
}

/// 23: so weit darf die Werkzeugmitte bei „Werkzeug außen“ (oder positivem Versatz) über das
/// Rohteil hinaus, mm.
fn beyond(lim: Option<&Limits>, r: f64) -> f64 {
    use crate::limits::{BoundaryMode, Containment};
    lim.filter(|l| l.mode != BoundaryMode::None)
        .map_or(0.0, |l| match l.containment {
            Containment::Inside => -(r + l.offset),
            Containment::Center => l.offset,
            Containment::Outside => r + l.offset,
        })
        .max(0.0)
}

/// 23: Bearbeitungsgrenze „Silhouette“: nur, wo das Werkzeug auf dem Teil aufliegt.
fn part_only(lim: Option<&Limits>) -> bool {
    lim.is_some_and(|l| l.mode == crate::limits::BoundaryMode::Silhouette)
}

/// 23: Höhe der Spitze, wo das Werkzeug wirklich auf dem Modell aufliegt ([`TriMesh::rests`]).
fn riding(mesh: &TriMesh, cut: Cutter, q: [f64; 2], buf: &mut Vec<u32>) -> Option<f64> {
    let t = mesh.drop_with(cut, q[0], q[1], buf)?;
    mesh.rests(cut, q[0], q[1], buf).then_some(t)
}

/// The cutter of a milling tool.
pub fn cutter(tool: &Tool) -> Result<Cutter, String> {
    let r = tool.radius();
    match tool.kind {
        ToolKind::FlatEndMill | ToolKind::FaceMill | ToolKind::ThreadMill => Ok(Cutter::new(r, 0.0)),
        ToolKind::BallEndMill => Ok(Cutter::new(r, r)),
        ToolKind::BullNoseEndMill => Ok(Cutter::new(r, tool.corner_radius)),
        _ => Err(format!("3D geht nur mit Fräsern, nicht mit {} T{}", tool.kind.label(), tool.number)),
    }
}

/// Tool-centre positions on a grid with the lowest tip Z at each.
struct Grid {
    x0: f64,
    y0: f64,
    g: f64,
    nx: usize,
    ny: usize,
    /// Lowest tip Z (−∞: nothing under the tool).
    z: Vec<f64>,
    /// Inside the region the tool centre may use.
    inside: Vec<bool>,
}

impl Grid {
    /// The grid over `lo…hi` (plus 2 cells of border, never inside), spacing `g`.
    fn new(mesh: &TriMesh, cut: Cutter, lift: f64, lo: [f64; 2], hi: [f64; 2], g: f64) -> Result<Grid, String> {
        Grid::where_needed(mesh, cut, lift, lo, hi, g, &|_| true)
    }

    /// 29: wie [`Grid::new`]; wo `need` nein sagt, kommt das Werkzeug nicht hin (spart Rechnen).
    fn where_needed(mesh: &TriMesh, cut: Cutter, lift: f64, lo: [f64; 2], hi: [f64; 2], g: f64, need: &dyn Fn([f64; 2]) -> bool) -> Result<Grid, String> {
        let nx = ((hi[0] - lo[0]) / g).ceil() as usize + 5;
        let ny = ((hi[1] - lo[1]) / g).ceil() as usize + 5;
        if nx * ny > 2_000_000 {
            return Err("Fläche zu groß für dieses Raster (Toleranz größer wählen)".into());
        }
        let (x0, y0) = (lo[0] - 2.0 * g, lo[1] - 2.0 * g);
        let inside: Vec<bool> = (0..nx * ny)
            .map(|k| {
                let (x, y) = (x0 + (k % nx) as f64 * g, y0 + (k / nx) as f64 * g);
                x >= lo[0] - 1e-9 && x <= hi[0] + 1e-9 && y >= lo[1] - 1e-9 && y <= hi[1] + 1e-9
            })
            .collect();
        // 15: the drops spread over the processor cores (row blocks), same result as one by one.
        let at = |k: usize| [x0 + (k % nx) as f64 * g, y0 + (k / nx) as f64 * g];
        let mut z = vec![f64::NEG_INFINITY; nx * ny];
        let asked: Vec<usize> = (0..nx * ny).filter(|k| inside[*k]).filter(|k| need(at(*k)) || { z[*k] = f64::INFINITY; false }).collect();
        let pts: Vec<[f64; 2]> = asked.iter().map(|k| at(*k)).collect();
        let found = drops(mesh, cut, &pts);
        for (k, t) in asked.into_iter().zip(found) {
            if let Some(t) = t {
                z[k] = t + lift;
            }
        }
        Ok(Grid { x0, y0, g, nx, ny, z, inside })
    }

    /// 17: the tool centre only where `ok` says (Bearbeitungsgrenze).
    fn restrict(&mut self, ok: impl Fn(f64, f64) -> bool) {
        for k in 0..self.nx * self.ny {
            if self.inside[k] {
                let q = self.xy(k);
                if !ok(q[0], q[1]) {
                    self.inside[k] = false;
                }
            }
        }
    }

    fn xy(&self, k: usize) -> [f64; 2] {
        [self.x0 + (k % self.nx) as f64 * self.g, self.y0 + (k / self.nx) as f64 * self.g]
    }
}

/// 15: drop-cutter at many points, spread over the processor cores (same result as one by one).
fn drops(mesh: &TriMesh, cut: Cutter, pts: &[[f64; 2]]) -> Vec<Option<f64>> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 16);
    if threads == 1 || pts.len() < 2000 {
        let mut buf = Vec::new();
        return pts.iter().map(|q| mesh.drop_with(cut, q[0], q[1], &mut buf)).collect();
    }
    let chunk = pts.len().div_ceil(threads);
    std::thread::scope(|sc| {
        let parts: Vec<_> = pts
            .chunks(chunk)
            .map(|c| {
                sc.spawn(move || {
                    let mut buf = Vec::new();
                    c.iter().map(|q| mesh.drop_with(cut, q[0], q[1], &mut buf)).collect::<Vec<_>>()
                })
            })
            .collect();
        parts.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    })
}

/// Exact Euclidean distance (mm) of every allowed node to the nearest node that is not.
pub(crate) fn distance(allowed: &[bool], nx: usize, ny: usize, g: f64) -> Vec<f64> {
    const INF: f64 = 1e20;
    let mut f: Vec<f64> = allowed.iter().map(|a| if *a { INF } else { 0.0 }).collect();
    // 1D squared distance transform (Felzenszwalb & Huttenlocher).
    fn dt(f: &[f64], out: &mut [f64]) {
        let n = f.len();
        let mut v = vec![0usize; n];
        let mut z = vec![0f64; n + 1];
        let mut k = 0usize;
        z[0] = f64::NEG_INFINITY;
        z[1] = f64::INFINITY;
        for q in 1..n {
            loop {
                let p = v[k];
                let s = ((f[q] + (q * q) as f64) - (f[p] + (p * p) as f64)) / (2.0 * (q as f64 - p as f64));
                if s <= z[k] && k > 0 {
                    k -= 1;
                    continue;
                }
                if s <= z[k] {
                    // k == 0: replace.
                    v[0] = q;
                    z[0] = f64::NEG_INFINITY;
                    z[1] = f64::INFINITY;
                    break;
                }
                k += 1;
                v[k] = q;
                z[k] = s;
                z[k + 1] = f64::INFINITY;
                break;
            }
        }
        k = 0;
        for (q, o) in out.iter_mut().enumerate() {
            while z[k + 1] < q as f64 {
                k += 1;
            }
            let p = v[k];
            *o = (q as f64 - p as f64).powi(2) + f[p];
        }
    }
    let mut col = vec![0.0; ny];
    let mut colo = vec![0.0; ny];
    for i in 0..nx {
        for j in 0..ny {
            col[j] = f[j * nx + i];
        }
        dt(&col, &mut colo);
        for j in 0..ny {
            f[j * nx + i] = colo[j];
        }
    }
    let mut row = vec![0.0; nx];
    for j in 0..ny {
        let r = &mut f[j * nx..(j + 1) * nx];
        row.copy_from_slice(r);
        dt(&row, r);
    }
    f.iter().map(|d| d.sqrt() * g).collect()
}

/// A closed loop of the iso line `f = c`, oriented with `f ≥ c` on its right, and one node on
/// its high side.
struct Loop {
    pts: Vec<[f64; 2]>,
    node: usize,
}

/// 23: auf welcher Seite der Strecke von Zellenkante `a` nach `b` der Punkt `h` liegt (Zelle 0…1;
/// Kanten: unten, rechts, oben, links). Mit den Kantenmitten: die genauen Schnittpunkte können
/// beide auf derselben Ecke liegen – dann war die Richtung Zufall, der Ring riss auf und wurde
/// mit einer geraden Linie quer durchs Teil geschlossen (3D-Kontur, Kegel mittig im Raster).
fn turn_in_cell(a: usize, b: usize, h: [f64; 2]) -> f64 {
    const MID: [[f64; 2]; 4] = [[0.5, 0.0], [1.0, 0.5], [0.5, 1.0], [0.0, 0.5]];
    let (p, q) = (MID[a], MID[b]);
    (q[0] - p[0]) * (h[1] - p[1]) - (q[1] - p[1]) * (h[0] - p[0])
}

/// Marching squares: closed loops of `f = c` (the border of the grid must be below `c`).
fn iso_loops(f: &[f64], nx: usize, ny: usize, x0: f64, y0: f64, g: f64, c: f64) -> Vec<Loop> {
    // Edge ids: horizontal (i,j)-(i+1,j): j*nx+i; vertical (i,j)-(i,j+1): nx*ny + j*nx+i.
    let hi = |i: usize, j: usize| f[j * nx + i] >= c;
    let cross_pt = |a: usize, b: usize| -> [f64; 2] {
        let (fa, fb) = (f[a], f[b]);
        let t = if (fb - fa).abs() < 1e-12 { 0.5 } else { ((c - fa) / (fb - fa)).clamp(0.0, 1.0) };
        let (pa, pb) = ([(a % nx) as f64, (a / nx) as f64], [(b % nx) as f64, (b / nx) as f64]);
        [x0 + (pa[0] + t * (pb[0] - pa[0])) * g, y0 + (pa[1] + t * (pb[1] - pa[1])) * g]
    };
    // Segment: from edge, to edge, a high node next to it.
    let mut next: std::collections::HashMap<usize, (usize, usize)> = std::collections::HashMap::new();
    let edge_nodes = |e: usize| -> (usize, usize) {
        if e < nx * ny {
            (e, e + 1)
        } else {
            let k = e - nx * ny;
            (k, k + nx)
        }
    };
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            let b = [hi(i, j), hi(i + 1, j), hi(i + 1, j + 1), hi(i, j + 1)];
            let n = b.iter().filter(|x| **x).count();
            if n == 0 || n == 4 {
                continue;
            }
            let e = [j * nx + i, nx * ny + j * nx + i + 1, (j + 1) * nx + i, nx * ny + j * nx + i];
            let corner = [[i as f64, j as f64], [i as f64 + 1.0, j as f64], [i as f64 + 1.0, j as f64 + 1.0], [i as f64, j as f64 + 1.0]];
            let node = [j * nx + i, j * nx + i + 1, (j + 1) * nx + i + 1, (j + 1) * nx + i];
            let crossing: Vec<usize> = (0..4).filter(|k| b[*k] != b[(*k + 1) % 4]).collect();
            // Pairs of edges and the high reference point (grid units) of each segment.
            let mut segs: Vec<(usize, usize, [f64; 2], usize)> = Vec::new();
            if crossing.len() == 2 {
                let hs: Vec<usize> = (0..4).filter(|k| b[*k]).collect();
                let mut h = [0.0, 0.0];
                for k in &hs {
                    h[0] += corner[*k][0] / hs.len() as f64;
                    h[1] += corner[*k][1] / hs.len() as f64;
                }
                segs.push((crossing[0], crossing[1], h, node[hs[0]]));
            } else {
                let m = (f[node[0]] + f[node[1]] + f[node[2]] + f[node[3]]) / 4.0;
                let center = [i as f64 + 0.5, j as f64 + 0.5];
                // Corner k sits between edges (k+3)%4 and k.
                let cut = |k: usize| ((k + 3) % 4, k);
                let high_center = m >= c;
                let hn = (0..4).find(|k| b[*k]).unwrap_or(0);
                for k in 0..4 {
                    let cut_this = if high_center { !b[k] } else { b[k] };
                    if cut_this {
                        let (a, bb) = cut(k);
                        let href = if b[k] { corner[k] } else { center };
                        let hnode = if b[k] { node[k] } else { node[hn] };
                        segs.push((a, bb, href, hnode));
                    }
                }
            }
            for (a, bb, h, hnode) in segs {
                let (ea, eb) = (e[a], e[bb]);
                // High side on the right: cross((b−a), (h−a)) < 0.
                let cr = turn_in_cell(a, bb, [h[0] - i as f64, h[1] - j as f64]);
                if cr < 0.0 {
                    next.insert(ea, (eb, hnode));
                } else {
                    next.insert(eb, (ea, hnode));
                }
            }
        }
    }
    let mut loops = Vec::new();
    let mut keys: Vec<usize> = next.keys().copied().collect();
    keys.sort_unstable();
    let mut used = std::collections::HashSet::new();
    for start in keys {
        if used.contains(&start) {
            continue;
        }
        let mut pts = Vec::new();
        let mut e = start;
        let mut node = None;
        loop {
            if !used.insert(e) {
                break;
            }
            let (a, b) = edge_nodes(e);
            pts.push(cross_pt(a, b));
            match next.get(&e) {
                Some((n, h)) => {
                    node.get_or_insert(*h);
                    e = *n;
                }
                None => break,
            }
        }
        if pts.len() >= 3
            && let Some(node) = node
        {
            loops.push(Loop { pts, node });
        }
    }
    loops
}

/// 20: Ränder des erlaubten Bereichs genau statt im Raster. `ok(Spitzenhöhe)`: darf das Werkzeug
/// hier hin (−∞: nichts darunter). Auf jeder Rasterkante zwischen erlaubt und nicht erlaubt wird
/// die Stelle mit Drop-Cutter auf 1/1024 Rasterweite gesucht (der Punkt auf der erlaubten Seite);
/// vorher lag die Bahn im Raster und ging in Stufen um runde Wände (JAK 13.12.: in der
/// Simulation sah man die Stufen als Streifen – die Bahn hatte sie wirklich, ±0,18 mm bei T2).
/// Sattelzellen: die Mitte gilt als nicht erlaubt. Wie [`iso_loops`]: erlaubte Seite rechts.
fn exact_loops(grid: &Grid, allowed: &[bool], mesh: &TriMesh, cut: Cutter, lift: f64, ok: &(dyn Fn(f64) -> bool + Sync)) -> Vec<Loop> {
    let (nx, ny) = (grid.nx, grid.ny);
    let edge_nodes = |e: usize| -> (usize, usize) {
        if e < nx * ny {
            (e, e + 1)
        } else {
            let k = e - nx * ny;
            (k, k + nx)
        }
    };
    // Alle Kanten mit Wechsel, ihre genaue Stelle (über die Kerne verteilt).
    let mut edges: Vec<usize> = Vec::new();
    for j in 0..ny {
        for i in 0..nx {
            let k = j * nx + i;
            if i + 1 < nx && allowed[k] != allowed[k + 1] {
                edges.push(k);
            }
            if j + 1 < ny && allowed[k] != allowed[k + nx] {
                edges.push(nx * ny + k);
            }
        }
    }
    let find = |e: usize, buf: &mut Vec<u32>| -> [f64; 2] {
        let (a, b) = edge_nodes(e);
        let (inn, out) = if allowed[a] { (a, b) } else { (b, a) };
        let (pi, po) = (grid.xy(inn), grid.xy(out));
        if !grid.inside[out] || !grid.inside[inn] {
            return [(pi[0] + po[0]) / 2.0, (pi[1] + po[1]) / 2.0];
        }
        let (mut lo, mut hi) = (0.0f64, 1.0f64);
        for _ in 0..10 {
            let m = (lo + hi) / 2.0;
            let (x, y) = (pi[0] + m * (po[0] - pi[0]), pi[1] + m * (po[1] - pi[1]));
            let t = mesh.drop_with(cut, x, y, buf).map_or(f64::NEG_INFINITY, |t| t + lift);
            if ok(t) {
                lo = m;
            } else {
                hi = m;
            }
        }
        [pi[0] + lo * (po[0] - pi[0]), pi[1] + lo * (po[1] - pi[1])]
    };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 16);
    let found: Vec<[f64; 2]> = if threads == 1 || edges.len() < 400 {
        let mut buf = Vec::new();
        edges.iter().map(|e| find(*e, &mut buf)).collect()
    } else {
        let chunk = edges.len().div_ceil(threads);
        std::thread::scope(|sc| {
            let parts: Vec<_> = edges
                .chunks(chunk)
                .map(|c| {
                    let find = &find;
                    sc.spawn(move || {
                        let mut buf = Vec::new();
                        c.iter().map(|e| find(*e, &mut buf)).collect::<Vec<_>>()
                    })
                })
                .collect();
            parts.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
        })
    };
    let at: std::collections::HashMap<usize, [f64; 2]> = edges.iter().copied().zip(found).collect();
    let cross = |e: usize| -> [f64; 2] {
        at.get(&e).copied().unwrap_or_else(|| {
            let (a, b) = edge_nodes(e);
            let (pa, pb) = (grid.xy(a), grid.xy(b));
            [(pa[0] + pb[0]) / 2.0, (pa[1] + pb[1]) / 2.0]
        })
    };
    let mut next: std::collections::HashMap<usize, (usize, usize)> = std::collections::HashMap::new();
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            let node = [j * nx + i, j * nx + i + 1, (j + 1) * nx + i + 1, (j + 1) * nx + i];
            let b = node.map(|k| allowed[k]);
            let n = b.iter().filter(|x| **x).count();
            if n == 0 || n == 4 {
                continue;
            }
            let e = [j * nx + i, nx * ny + j * nx + i + 1, (j + 1) * nx + i, nx * ny + j * nx + i];
            let corner = node.map(|k| grid.xy(k));
            let crossing: Vec<usize> = (0..4).filter(|k| b[*k] != b[(*k + 1) % 4]).collect();
            let mut segs: Vec<(usize, usize, [f64; 2], usize)> = Vec::new();
            if crossing.len() == 2 {
                let hs: Vec<usize> = (0..4).filter(|k| b[*k]).collect();
                let mut h = [0.0, 0.0];
                for k in &hs {
                    h[0] += corner[*k][0] / hs.len() as f64;
                    h[1] += corner[*k][1] / hs.len() as f64;
                }
                segs.push((crossing[0], crossing[1], h, node[hs[0]]));
            } else {
                // Sattel: jede erlaubte Ecke für sich.
                for k in 0..4 {
                    if b[k] {
                        segs.push(((k + 3) % 4, k, corner[k], node[k]));
                    }
                }
            }
            for (a, bb, h, hnode) in segs {
                let (ea, eb) = (e[a], e[bb]);
                let cr = turn_in_cell(a, bb, [(h[0] - corner[0][0]) / grid.g, (h[1] - corner[0][1]) / grid.g]);
                if cr < 0.0 {
                    next.insert(ea, (eb, hnode));
                } else {
                    next.insert(eb, (ea, hnode));
                }
            }
        }
    }
    let mut loops = Vec::new();
    let mut keys: Vec<usize> = next.keys().copied().collect();
    keys.sort_unstable();
    let mut used = std::collections::HashSet::new();
    for start in keys {
        if used.contains(&start) {
            continue;
        }
        let mut pts = Vec::new();
        let mut e = start;
        let mut node = None;
        loop {
            if !used.insert(e) {
                break;
            }
            pts.push(cross(e));
            match next.get(&e) {
                Some((n, h)) => {
                    node.get_or_insert(*h);
                    e = *n;
                }
                None => break,
            }
        }
        if pts.len() >= 3
            && let Some(node) = node
        {
            loops.push(Loop { pts, node });
        }
    }
    loops
}

/// 20: zwischen zwei Punkten einer Bahn aus [`exact_loops`] kann die gerade Strecke an einer nach
/// außen gewölbten Stelle (um eine Außenecke herum) ein wenig in den verbotenen Bereich schneiden:
/// an der Mitte und den Vierteln prüfen und bei Bedarf einen Randpunkt dazwischen setzen (auf
/// 0,1 µm), bis keine mehr hineinschneidet. Nach dem Vereinfachen aufrufen.
fn keep_out(pts: &mut Vec<[f64; 2]>, mesh: &TriMesh, cut: Cutter, lift: f64, ok: &dyn Fn(f64) -> bool) {
    let mut buf = Vec::new();
    let mut free = |q: [f64; 2], buf: &mut Vec<u32>| ok(mesh.drop_with(cut, q[0], q[1], buf).map_or(f64::NEG_INFINITY, |t| t + lift));
    fn refine(a: [f64; 2], b: [f64; 2], depth: u32, out: &mut Vec<[f64; 2]>, buf: &mut Vec<u32>, free: &mut dyn FnMut([f64; 2], &mut Vec<u32>) -> bool) {
        let l = (b[0] - a[0]).hypot(b[1] - a[1]);
        if depth > 8 || l < 1e-3 {
            return;
        }
        // Erlaubte Seite: rechts.
        let n = [(b[1] - a[1]) / l, -(b[0] - a[0]) / l];
        for f in [0.5, 0.25, 0.75] {
            let m = [a[0] + f * (b[0] - a[0]), a[1] + f * (b[1] - a[1])];
            if free(m, buf) {
                continue;
            }
            let at = |t: f64| [m[0] + t * n[0], m[1] + t * n[1]];
            let (mut lo, mut hi) = (0.0f64, l.min(1.0));
            if !free(at(hi), buf) {
                return;
            }
            while hi - lo > 1e-4 {
                let t = (lo + hi) / 2.0;
                if free(at(t), buf) {
                    hi = t;
                } else {
                    lo = t;
                }
            }
            let p = at(hi);
            refine(a, p, depth + 1, out, buf, free);
            out.push(p);
            refine(p, b, depth + 1, out, buf, free);
            return;
        }
    }
    let n = pts.len();
    let mut out = Vec::with_capacity(n);
    for k in 0..n {
        let (a, b) = (pts[k], pts[(k + 1) % n]);
        out.push(a);
        refine(a, b, 0, &mut out, &mut buf, &mut free);
    }
    *pts = out;
}

/// 22 (D2): genaue Prüfung für die Wandrunde. `lim`: Werkzeugmitte in der Grenze (billig),
/// `hit`: an XY auf Höhe Z nichts im Weg (Drop-Cutter bzw. Abstand zu den Ketten).
#[derive(Clone, Copy)]
struct Exact<'a> {
    lim: &'a (dyn Fn([f64; 2]) -> bool + Sync),
    hit: &'a (dyn Fn([f64; 2], f64) -> bool + Sync),
}

/// 22 (D2, JAK 13.12.): die Wandrunde beim Schruppen lag im Raster – je nach Lage bis ≈ 2
/// Rasterweiten vor der Wand (an JAKs Platte 1,2 mm mehr als das Aufmaß, die Wand sah eckig
/// aus). Der Ring (erlaubte Seite rechts, dicht wie aus dem Raster) wird grob vereinfacht, jeder
/// Eckpunkt nach außen bis genau an die Wand geschoben (Bisektion bis `reach`); kommt bis dorthin
/// keine Wand (Rand des Rohteils, Luft, Grenze), bleibt er. Dazwischen wird nachgelegt, bis jede
/// Strecke höchstens `tol` von der Wand weg ist und keine hineinschneidet.
fn snap_ring(ring: &[[f64; 2]], reach: f64, tol: f64, ex: Exact, z: f64) -> Vec<[f64; 2]> {
    snap_path(ring, true, reach, tol, ex, z)
}

/// [`snap_ring`] auch für ein offenes Stück (Ecken: nach dem Zuschneiden auf den Rest).
fn snap_path(ring: &[[f64; 2]], closed: bool, reach: f64, tol: f64, ex: Exact, z: f64) -> Vec<[f64; 2]> {
    const GAP: f64 = 0.01;
    let free = |q: [f64; 2]| (ex.lim)(q) && (ex.hit)(q, z);
    // Punkt `p` (frei) entlang `nn` (nach außen, Länge 1) an die Wand.
    let snap = |p: [f64; 2], nn: [f64; 2]| -> [f64; 2] {
        let at = |s: f64| [p[0] + s * nn[0], p[1] + s * nn[1]];
        let mut sl = reach;
        if !(ex.lim)(at(reach)) {
            let (mut lo, mut hi) = (0.0f64, reach);
            for _ in 0..12 {
                let m = (lo + hi) / 2.0;
                if (ex.lim)(at(m)) {
                    lo = m;
                } else {
                    hi = m;
                }
            }
            sl = lo;
        }
        if sl <= 1e-9 || (ex.hit)(at(sl), z) {
            return p;
        }
        let (mut lo, mut hi) = (0.0f64, sl);
        for _ in 0..10 {
            let m = (lo + hi) / 2.0;
            if (ex.hit)(at(m), z) {
                lo = m;
            } else {
                hi = m;
            }
        }
        // 0,01 mm vor der Wand: so schneidet eine Strecke um eine Außenecke erst bei einem Pfeil
        // über 0,01 mm hinein (sonst würde bis auf Tausendstel nachgelegt).
        at((lo - GAP).max(0.0))
    };
    let left = |a: [f64; 2], b: [f64; 2]| -> Option<[f64; 2]> {
        let (tx, ty) = (b[0] - a[0], b[1] - a[1]);
        let l = tx.hypot(ty);
        (l > 1e-12).then(|| [-ty / l, tx / l])
    };
    let coarse = if closed { simplify_closed(ring, (0.5 * reach / 3.0).max(tol)) } else { simplify_open(ring, (0.5 * reach / 3.0).max(tol)) };
    let n = coarse.len();
    if n < if closed { 3 } else { 2 } {
        return ring.to_vec();
    }
    let verts: Vec<[f64; 2]> = (0..n)
        .map(|i| {
            let p = coarse[i];
            let (a, b) = if closed {
                (coarse[(i + n - 1) % n], coarse[(i + 1) % n])
            } else {
                (coarse[i.saturating_sub(1)], coarse[(i + 1).min(n - 1)])
            };
            match left(a, b) {
                Some(nn) if free(p) => snap(p, nn),
                _ => p,
            }
        })
        .collect();
    fn refine(a: [f64; 2], b: [f64; 2], depth: u32, out: &mut Vec<[f64; 2]>, tol: f64, free: &dyn Fn([f64; 2]) -> bool, snap: &dyn Fn([f64; 2], [f64; 2]) -> [f64; 2]) {
        const GAP: f64 = 0.01;
        let l = (b[0] - a[0]).hypot(b[1] - a[1]);
        if depth > 10 || l < 2.0 * tol.max(0.005) {
            return;
        }
        let nn = [-(b[1] - a[1]) / l, (b[0] - a[0]) / l];
        let m = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let q = if free(m) {
            let q = snap(m, nn);
            if (q[0] - m[0]).hypot(q[1] - m[1]) <= tol {
                return;
            }
            q
        } else {
            // Die Strecke schneidet in die Wand (Außenecke): nach innen, bis frei (+ 0,01 mm).
            let at = |t: f64| [m[0] - t * nn[0], m[1] - t * nn[1]];
            // 23 (JAK 25.12.): schrittweise suchen – neben dem Teil ist oft weniger als 1 mm Platz
            // (schmaler Streifen Rohteil); vorher blieb die schräge Strecke dann im Teil stehen.
            const STEP: f64 = 0.05;
            let Some(k) = (1..=20).find(|k| free(at(STEP * f64::from(*k)))) else {
                return;
            };
            let (mut lo, mut hi) = (STEP * f64::from(k - 1), STEP * f64::from(k));
            while hi - lo > 1e-4 {
                let t = (lo + hi) / 2.0;
                if free(at(t)) {
                    hi = t;
                } else {
                    lo = t;
                }
            }
            let q = at(hi + GAP);
            if free(q) { q } else { at(hi) }
        };
        refine(a, q, depth + 1, out, tol, free, snap);
        out.push(q);
        refine(q, b, depth + 1, out, tol, free, snap);
    }
    let mut out = Vec::with_capacity(2 * n);
    let segs = if closed { n } else { n - 1 };
    for k in 0..segs {
        let (a, b) = (verts[k], verts[(k + 1) % n]);
        out.push(a);
        refine(a, b, 0, &mut out, tol, &free, &snap);
    }
    if !closed {
        out.push(verts[n - 1]);
    }
    // 23: Sicherheitsnetz – schneidet doch noch eine Strecke mehr als 0,03 mm in die Wand, gilt
    // die Runde aus dem Raster (die hält sicher Abstand).
    let m = out.len();
    let cuts = (0..if closed { m } else { m - 1 }).any(|k| {
        let (a, b) = (out[k], out[(k + 1) % m]);
        let l = (b[0] - a[0]).hypot(b[1] - a[1]);
        let steps = (l / 0.5).ceil() as usize;
        (1..steps).any(|i| {
            let t = i as f64 / steps as f64;
            let q = [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
            let back = [q[0] + 0.03 * (b[1] - a[1]) / l, q[1] - 0.03 * (b[0] - a[0]) / l];
            !(ex.hit)(q, z) && !(ex.hit)(back, z)
        })
    });
    if cuts {
        return if closed { simplify_closed(ring, tol) } else { simplify_open(ring, tol) };
    }
    out
}

/// Douglas–Peucker auf einem offenen Stück (Anfang und Ende bleiben).
fn simplify_open(pts: &[[f64; 2]], tol: f64) -> Vec<[f64; 2]> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        let (pa, pb) = (pts[a], pts[b]);
        let (dx, dy) = (pb[0] - pa[0], pb[1] - pa[1]);
        let l = dx.hypot(dy);
        let (mut far, mut fd) = (0usize, -1.0f64);
        for (i, q) in pts.iter().enumerate().take(b).skip(a + 1) {
            let d = if l < 1e-12 { (q[0] - pa[0]).hypot(q[1] - pa[1]) } else { ((q[0] - pa[0]) * dy - (q[1] - pa[1]) * dx).abs() / l };
            if d > fd {
                (far, fd) = (i, d);
            }
        }
        if fd > tol {
            keep[far] = true;
            stack.push((a, far));
            stack.push((far, b));
        }
    }
    pts.iter().zip(&keep).filter(|(_, k)| **k).map(|(p, _)| *p).collect()
}

/// Douglas–Peucker on a closed loop (keeps the first point).
fn simplify_closed(pts: &[[f64; 2]], tol: f64) -> Vec<[f64; 2]> {
    if pts.len() < 4 {
        return pts.to_vec();
    }
    let mut v = pts.to_vec();
    v.push(pts[0]);
    let mut keep = vec![false; v.len()];
    keep[0] = true;
    let last = v.len() - 1;
    keep[last] = true;
    // Split at the farthest point from the start so both halves are open.
    let far = (1..last).max_by(|a, b| d2(v[*a], v[0]).total_cmp(&d2(v[*b], v[0]))).unwrap_or(1);
    keep[far] = true;
    dp(&v, 0, far, tol, &mut keep);
    dp(&v, far, last, tol, &mut keep);
    v.iter().zip(&keep).take(last).filter(|(_, k)| **k).map(|(p, _)| *p).collect()
}

fn d2(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)
}

fn seg_dist(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let l2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if l2 < 1e-18 { 0.0 } else { (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / l2).clamp(0.0, 1.0) };
    d2(p, [a[0] + t * ab[0], a[1] + t * ab[1]]).sqrt()
}

fn dp(v: &[[f64; 2]], i: usize, j: usize, tol: f64, keep: &mut [bool]) {
    if j <= i + 1 {
        return;
    }
    let (mut far, mut fd) = (i, -1.0);
    for k in i + 1..j {
        let d = seg_dist(v[k], v[i], v[j]);
        if d > fd {
            (far, fd) = (k, d);
        }
    }
    if fd > tol {
        keep[far] = true;
        dp(v, i, far, tol, keep);
        dp(v, far, j, tol, keep);
    }
}

/// Douglas–Peucker on an open 3D polyline.
fn simplify_open3(v: &[P3], tol: f64) -> Vec<P3> {
    if v.len() < 3 {
        return v.to_vec();
    }
    let mut keep = vec![false; v.len()];
    keep[0] = true;
    keep[v.len() - 1] = true;
    fn rec(v: &[P3], i: usize, j: usize, tol: f64, keep: &mut [bool]) {
        if j <= i + 1 {
            return;
        }
        let (a, b) = (v[i], v[j]);
        // Deviation measured in XY and, at the same XY, in Z (a steep wall is a large Z error
        // even close to the chord).
        let ab = [b[0] - a[0], b[1] - a[1]];
        let l2 = ab[0] * ab[0] + ab[1] * ab[1];
        let (mut far, mut fd) = (i, -1.0);
        for k in i + 1..j {
            let p = v[k];
            let t = if l2 < 1e-18 { 0.5 } else { (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / l2).clamp(0.0, 1.0) };
            let q = [a[0] + t * ab[0] - p[0], a[1] + t * ab[1] - p[1]];
            let dz = (a[2] + t * (b[2] - a[2]) - p[2]).abs();
            let d = (q[0] * q[0] + q[1] * q[1]).sqrt().max(dz);
            if d > fd {
                (far, fd) = (k, d);
            }
        }
        if fd > tol {
            keep[far] = true;
            rec(v, i, far, tol, keep);
            rec(v, far, j, tol, keep);
        }
    }
    rec(v, 0, v.len() - 1, tol, &mut keep);
    v.iter().zip(&keep).filter(|(_, k)| **k).map(|(p, _)| *p).collect()
}

fn area(p: &[[f64; 2]]) -> f64 {
    let mut a = 0.0;
    for i in 0..p.len() {
        let (u, v) = (p[i], p[(i + 1) % p.len()]);
        a += u[0] * v[1] - v[0] * u[1];
    }
    a / 2.0
}

/// Connected components (4-neighbours) of `f ≥ c`; −1 elsewhere.
fn components(f: &[f64], nx: usize, ny: usize, c: f64) -> (Vec<i32>, usize) {
    let mut lab = vec![-1i32; f.len()];
    let mut n = 0usize;
    let mut stack = Vec::new();
    for s in 0..f.len() {
        if f[s] < c || lab[s] >= 0 {
            continue;
        }
        lab[s] = n as i32;
        stack.push(s);
        while let Some(k) = stack.pop() {
            let (i, j) = (k % nx, k / nx);
            let mut visit = |q: usize| {
                if f[q] >= c && lab[q] < 0 {
                    lab[q] = n as i32;
                    stack.push(q);
                }
            };
            if i > 0 {
                visit(k - 1);
            }
            if i + 1 < nx {
                visit(k + 1);
            }
            if j > 0 {
                visit(k - nx);
            }
            if j + 1 < ny {
                visit(k + nx);
            }
        }
        n += 1;
    }
    (lab, n)
}

/// Writes moves and keeps track of where the tool is.
struct Pen {
    tp: Toolpath,
    at: P3,
    feed: f64,
    plunge: f64,
}

impl Pen {
    fn rapid(&mut self, p: P3) {
        self.tp.moves.push(Move::Rapid(p));
        self.at = p;
    }
    fn line(&mut self, p: P3, feed: f64) {
        if (p[0] - self.at[0]).abs() + (p[1] - self.at[1]).abs() + (p[2] - self.at[2]).abs() < 1e-9 {
            return;
        }
        self.tp.moves.push(Move::Linear { to: p, feed });
        self.at = p;
    }
    fn arc(&mut self, p: P3, center: [f64; 2], cw: bool, feed: f64) {
        self.tp.moves.push(Move::Arc { to: p, center, clockwise: cw, feed });
        self.at = p;
    }
    /// Up to `safe`, over to above `p`, down to `z_low` quickly (all in air).
    fn reposition(&mut self, p: [f64; 2], safe: f64, z_low: f64) {
        if self.at[2] < safe {
            self.rapid([self.at[0], self.at[1], safe]);
        }
        self.rapid([p[0], p[1], safe]);
        if z_low < safe {
            self.rapid([p[0], p[1], z_low]);
        }
    }
}

/// Settings of [`rough`] resolved from the parameters and the tool.
struct RoughLevel<'a> {
    grid: &'a Grid,
    pen: &'a mut Pen,
    stepover: f64,
    /// Tool radius.
    r: f64,
    ramp: f64,
    climb: bool,
    safe: f64,
    plunged: &'a mut bool,
    /// 17 Teil 4: Vorbohrpositionen (X/Y) – dort senkrecht hinein statt Helix.
    predrill: &'a [[f64; 2]],
    /// 17 Teil 4: Ein- und Ausfahrbogen (Reiter Verbindung) an jeder Welle, wo im Geräumten Platz ist.
    leads: Option<(Lead, Lead)>,
    /// 21 (Analyse A6/B6): Bereiche, zu eng zum Hineinkommen (X/Y, Z) – Hinweis am Ende.
    small: &'a mut Vec<([f64; 2], f64)>,
    /// 22 (D2): genaue Prüfung (Werkzeugmitte an XY auf Höhe Z erlaubt?) für die Wandrunde.
    exact: Option<Exact<'a>>,
    /// 22: Nuten nur knapp breiter als der Fräser (X/Y) – Hinweis am Ende.
    slots: &'a mut Vec<[f64; 2]>,
    /// 22: das Rohteil in X/Y – ein Bereich, der darüber hinaus reicht, ist keine Nut.
    stock: Option<([f64; 2], [f64; 2])>,
}

/// 17 Teil 4: Bögen aus der Verbindung (nur wenn Einfahren an ist).
fn leads_of(links: Option<&crate::linking::Linking>) -> Option<(Lead, Lead)> {
    links.filter(|l| l.lead_in.on && l.lead_in.radius > 0.0).map(|l| (l.lead_in.clone(), l.out().clone()))
}

/// Material, das vor dem Schruppen schon weg ist.
#[derive(Clone, Copy)]
pub struct Start<'a> {
    pub rest: &'a crate::linking::Rest,
    /// Wer es weggenommen hat („das Setup davor hat“), für den Hinweis.
    pub who: &'static str,
}

impl Start<'_> {
    pub const SETUP: &'static str = "das Setup davor hat";
    pub const OPS: &'static str = "die Bearbeitungen davor haben";

    fn nothing(self) -> Out {
        Out { toolpath: Toolpath::default(), warnings: vec![format!("hier ist nichts mehr zu schruppen – {} das Material schon weggenommen", self.who)] }
    }
}

/// Adaptives 3D-Schruppen / 3D-Versatz-Schruppen.
#[allow(clippy::too_many_arguments)]
pub fn rough(su: &Setup, tool: &Tool, p: &Rough3DParams, mesh: &TriMesh, feed: f64, plunge: f64, stepdown: f64, stepover: f64, lim: Option<&Limits>, links: Option<&crate::linking::Linking>, start: Option<Start>, pace: super::adaptive3d::Pace) -> Result<Out, String> {
    let predrill: &[[f64; 2]] = links.map_or(&[], |l| &l.predrill);
    let leads = leads_of(links);
    let what = if p.adaptive { "Adaptives 3D-Schruppen" } else { "3D-Versatz-Schruppen" };
    if mesh.is_empty() {
        return Err(format!("{what}: im Setup ist kein Modell (3D braucht das Modell)"));
    }
    let c = cutter(tool)?;
    let r = c.radius;
    let top = p.top.unwrap_or(su.stock.top());
    let bottom = p.bottom.unwrap_or(mesh.min[2]);
    if !(bottom < top) {
        return Err(format!("{what}: Endhöhe muss unter der Oberen Höhe liegen"));
    }
    let stepdown = p.stepdown.unwrap_or(stepdown);
    if !(stepdown >= 0.05) {
        return Err(format!("{what}: Maximale Schrupp-Tiefenzustellung mindestens 0,05 mm"));
    }
    let so = p.stepover.unwrap_or(stepover);
    if !(so > 0.0 && so <= 2.0 * r) {
        return Err(format!("{what}: Zustellung zwischen 0 und dem Werkzeugdurchmesser"));
    }
    if p.stock_radial < 0.0 || p.stock_axial < 0.0 {
        return Err(format!("{what}: Aufmaß darf nicht negativ sein"));
    }
    if p.adaptive {
        return adaptive(su, tool, p, mesh, [feed, plunge, stepdown, so], top, bottom, lim, predrill, leads.is_some(), start, pace);
    }
    let tol = p.tolerance.clamp(0.001, 1.0);
    let g = (r / 6.0).clamp(0.15, 1.0).min(so / 2.0).max(0.1);
    let grow = p.stock_radial + g / 2.0;
    let cut = c.grown(grow);
    // Sideways the grown cutter keeps the radial stock (+ half a cell), upwards the axial.
    let lift = p.stock_axial;
    // Tool centre may go 0,8 r beyond the stock: the outermost loop just takes the edge off.
    let e = 0.8 * r;
    let lo = [su.stock.min[0] - e, su.stock.min[1] - e];
    let hi = [su.stock.max[0] + e, su.stock.max[1] + e];
    let mut grid = Grid::new(mesh, cut, lift, lo, hi, g)?;
    // 17: Bearbeitungsgrenze – the tool centre stays in it.
    if let Some(a) = limits(what, lim, mesh, su, c, cut)? {
        grid.restrict(|x, y| a.xy_ok(x, y));
    }
    // Levels: every stepdown and every flat face (with the axial stock).
    let mut zs = Vec::new();
    let mut z = top - stepdown;
    while z > bottom + 1e-6 {
        zs.push(z);
        z -= stepdown;
    }
    zs.push(bottom);
    for l in mesh.flat_levels() {
        let lz = l + p.stock_axial;
        if lz > bottom + 1e-6 && lz < top - 1e-6 && zs.iter().all(|z| (z - lz).abs() > 0.05) {
            zs.push(lz);
        }
    }
    zs.sort_by(|a, b| b.total_cmp(a));
    // 22 (D2): genaue Prüfung für die Wandrunde: Werkzeug mit genau dem seitlichen Aufmaß, nur
    // wo die vier Rasterpunkte drumherum in der Grenze liegen.
    let ex_cut = c.grown(p.stock_radial);
    let ex_lim = |q: [f64; 2]| -> bool {
        let (fx, fy) = ((q[0] - grid.x0) / g, (q[1] - grid.y0) / g);
        if fx < 0.0 || fy < 0.0 || fx >= (grid.nx - 1) as f64 || fy >= (grid.ny - 1) as f64 {
            return false;
        }
        let k = fy as usize * grid.nx + fx as usize;
        grid.inside[k] && grid.inside[k + 1] && grid.inside[k + grid.nx] && grid.inside[k + grid.nx + 1]
    };
    // Die Höhe an einer Stelle hängt nicht von der Ebene ab; an senkrechten Wänden fragt jede
    // Ebene dieselben Stellen ab → gemerkt.
    let ex_seen: std::sync::Mutex<std::collections::HashMap<(u64, u64), Option<f64>>> = Default::default();
    let ex_hit = |q: [f64; 2], z: f64| -> bool {
        let key = (q[0].to_bits(), q[1].to_bits());
        let known = ex_seen.lock().ok().and_then(|m| m.get(&key).copied());
        let t = known.unwrap_or_else(|| {
            thread_local! { static BUF: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) }; }
            let t = BUF.with(|b| mesh.drop_with(ex_cut, q[0], q[1], &mut b.borrow_mut()));
            if let Ok(mut m) = ex_seen.lock() {
                m.insert(key, t);
            }
            t
        });
        t.is_none_or(|t| t + lift <= z + 1e-9)
    };
    let exact = Exact { lim: &ex_lim, hit: &ex_hit };
    let mut pen = Pen { tp: Toolpath::default(), at: [0.0, 0.0, su.clearance], feed, plunge };
    let mut warnings = Vec::new();
    let mut plunged = false;
    let mut small: Vec<([f64; 2], f64)> = Vec::new();
    let mut slots: Vec<[f64; 2]> = Vec::new();
    let mut z_prev = top;
    let mut first = true;
    for &z in &zs {
        let mut allowed: Vec<bool> = grid.z.iter().zip(&grid.inside).map(|(t, i)| *i && *t <= z + 1e-9).collect();
        // 21 (Analyse R7): Rohteil aus dem Setup davor (gewendet) – nur wo in dieser Ebene noch
        // Material ist (bis Werkzeugradius daneben). Vorher fuhr Setup 2 über alles, was Setup 1
        // schon weggenommen hatte (59 min Luft).
        if let Some(Start { rest: st, .. }) = start {
            let mat: Vec<bool> = (0..grid.nx * grid.ny)
                .map(|k| {
                    let q = grid.xy(k);
                    st.column_at(q[0], q[1]).is_some_and(|(lo, hi)| hi > z + 0.05 && lo < z_prev - 0.05)
                })
                .collect();
            let empty: Vec<bool> = mat.iter().map(|m| !m).collect();
            let to_mat = distance(&empty, grid.nx, grid.ny, g);
            for (k, a) in allowed.iter_mut().enumerate() {
                // Material, das der Fräser hier auch wirklich erreicht (eine Rasterweite tief
                // im Schneidbereich) – das Aufmaß, das schon an den Wänden steht, zählt nicht.
                *a = *a && (mat[k] || to_mat[k] <= r - g);
            }
        }
        if !allowed.iter().any(|a| *a) {
            z_prev = z;
            continue;
        }
        let d = distance(&allowed, grid.nx, grid.ny, g);
        let dmax = d.iter().copied().fold(0.0, f64::max);
        // Iso levels: g (the wall), then every side step inwards.
        let mut cs = vec![g * 0.999];
        while cs.last().is_some_and(|c| c + so < dmax) {
            let c = cs[cs.len() - 1] + so;
            cs.push(c);
        }
        if first {
            pen.rapid([pen.at[0], pen.at[1], su.clearance]);
            first = false;
        }
        let mut lv = RoughLevel { grid: &grid, pen: &mut pen, stepover: so, r, ramp: p.ramp_angle, climb: p.climb, safe: su.retract, plunged: &mut plunged, predrill, leads: leads.clone(), small: &mut small, exact: Some(exact), slots: &mut slots, stock: Some(([su.stock.min[0], su.stock.min[1]], [su.stock.max[0], su.stock.max[1]])) };
        rough_level(&mut lv, &d, &cs, z_prev, z, tol)?;
        z_prev = z;
    }
    if plunged {
        warnings.push("An sehr engen Stellen taucht das Werkzeug senkrecht ein (kein Platz für eine Helix)".into());
    }
    small_note(&small, tool, &mut warnings);
    slot_note(&slots, "mit halbem Vorschub", tool, &mut warnings);
    if pen.tp.moves.is_empty() {
        // 21 (R7): Rohteil aus dem Setup davor schon so weit weg – kein Fehler, nur ein Hinweis.
        if let Some(s) = start {
            return Ok(s.nothing());
        }
        return Err(format!("{what}: nichts zu schruppen – das Werkzeug kommt nirgends zwischen Obere Höhe und Endhöhe hin"));
    }
    pen.rapid([pen.at[0], pen.at[1], su.clearance]);
    Ok(Out { toolpath: pen.tp, warnings })
}

/// 29: Adaptives 3D-Schruppen über [`super::adaptive3d`]: Bearbeitungsgrenze und ein aus dem Setup
/// davor übernommenes Rohteil werden zu Gebieten für die Werkzeugmitte.
#[allow(clippy::too_many_arguments)]
fn adaptive(su: &Setup, tool: &Tool, p: &Rough3DParams, mesh: &TriMesh, [feed, plunge, stepdown, stepover]: [f64; 4], top: f64, bottom: f64, lim: Option<&Limits>, predrill: &[[f64; 2]], smooth: bool, start: Option<Start>, pace: super::adaptive3d::Pace) -> Result<Out, String> {
    const W: &str = "Adaptives 3D-Schruppen";
    let c = cutter(tool)?;
    let r = c.radius;
    let bounds = limits(W, lim, mesh, su, c, c.grown(p.stock_radial))?.filter(|a| !a.anywhere());
    let mut top = top;
    let mut regions = Vec::new();
    if bounds.is_some() || start.is_some() {
        // So weit daneben, wie der Rechenkern zum Anfahren von außen braucht.
        let e = 2.0 * r + 3.0;
        let lo = [su.stock.min[0] - e, su.stock.min[1] - e];
        let hi = [su.stock.max[0] + e, su.stock.max[1] + e];
        let mut g = (r / 8.0).clamp(0.1, 0.4);
        while ((hi[0] - lo[0]) / g + 5.0) * ((hi[1] - lo[1]) / g + 5.0) > 2_000_000.0 {
            g *= 1.25;
        }
        let nx = ((hi[0] - lo[0]) / g).ceil() as usize + 5;
        let ny = ((hi[1] - lo[1]) / g).ceil() as usize + 5;
        let (x0, y0) = (lo[0] - 2.0 * g, lo[1] - 2.0 * g);
        let xy = |k: usize| [x0 + (k % nx) as f64 * g, y0 + (k / nx) as f64 * g];
        let rim = |k: usize| k % nx < 2 || k % nx + 2 >= nx || k / nx < 2 || k / nx + 2 >= ny;
        let mut ok: Vec<bool> = (0..nx * ny).map(|k| !rim(k) && bounds.as_ref().is_none_or(|a| a.xy_ok(xy(k)[0], xy(k)[1]))).collect();
        if let Some(Start { rest: st, who }) = start {
            // Nur wo vom Rohteil noch etwas über dem fertigen Teil steht (Fräserbreite daneben).
            // 30: das Aufmaß an den Wänden ist kein Rest.
            let probe = Cutter::new(if who == Start::SETUP { 0.01 } else { p.stock_radial + 0.1 }, 0.0);
            let mut highest = f64::NEG_INFINITY;
            let empty: Vec<bool> = (0..nx * ny)
                .map(|k| {
                    let q = xy(k);
                    let Some((_, h)) = st.column_at(q[0], q[1]) else { return true };
                    let floor = mesh.drop(probe, q[0], q[1]).unwrap_or(bottom).max(bottom);
                    let there = h > floor + p.stock_axial.max(p.stock_radial) + 0.1;
                    if there {
                        highest = highest.max(h);
                    }
                    !there
                })
                .collect();
            if highest <= bottom + 1e-6 {
                return Ok(Start { rest: st, who }.nothing());
            }
            top = top.min(highest + 0.1);
            let to = distance(&empty, nx, ny, g);
            for (k, o) in ok.iter_mut().enumerate() {
                *o = *o && (!empty[k] || to[k] <= 2.0 * r + 3.0);
            }
        }
        if !ok.iter().any(|o| *o) {
            return Err(format!("{W}: nichts zu schruppen – die Bearbeitungsgrenze lässt keinen Platz für das Werkzeug"));
        }
        let d = distance(&ok, nx, ny, g);
        let loops = iso_loops(&d, nx, ny, x0, y0, g, g * 0.999).into_iter().map(|l| simplify_closed(&l.pts, g * 0.25)).collect();
        regions = super::adaptive3d::regions(loops);
    }
    let job = super::adaptive3d::Job {
        what: W,
        mesh,
        top,
        bottom,
        stepdown,
        stepover,
        fine: p.fine_stepdown,
        side: p.stock_radial,
        floor: p.stock_axial,
        tolerance: p.tolerance,
        ramp_angle: p.ramp_angle,
        climb: p.climb,
        feed,
        plunge,
        pace,
        regions,
        stock: Some([[su.stock.min[0], su.stock.min[1]], [su.stock.max[0], su.stock.max[1]]]),
        predrill,
        smooth,
    };
    let mut out = super::adaptive3d::plan(su, tool, &job)?;
    // 29: enge Stellen (Nut kaum breiter als der Fräser), die der Rechenkern stehen lässt.
    if !out.left.is_empty() || out.toolpath.moves.is_empty() {
        let g = (r / 25.0).clamp(0.1, 0.3).max(((su.stock.max[0] - su.stock.min[0]) * (su.stock.max[1] - su.stock.min[1]) / 1_500_000.0).sqrt());
        let side = c.grown(p.stock_radial);
        // Was auf einer Ebene stehen bleibt, bleibt auch darunter stehen: von dort an bis ganz unten.
        let mut zs: Vec<f64> = out.left.iter().map(|q| q[2]).collect();
        let first = zs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        zs.extend(super::levels(top, bottom, stepdown).into_iter().filter(|z| out.left.is_empty() || *z < first));
        zs.sort_by(|a, b| b.total_cmp(a));
        zs.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
        let rest = left_standing(su, tool, start.map(|s| s.rest), &out.toolpath);
        // Nur wo auf einer dieser Ebenen noch Material über freiem Platz steht (sonst rechnet das
        // Raster minutenlang an fertigen Absätzen).
        let needle = Cutter::new(0.01, 0.0);
        let need = |q: [f64; 2]| {
            let Some(h) = rest.height_at(q[0], q[1]) else { return false };
            let h = h.min(top);
            if !zs.iter().any(|z| h > z + 0.2) {
                return false;
            }
            let floor = mesh.drop(needle, q[0], q[1]).map_or(f64::NEG_INFINITY, |t| t + p.stock_axial);
            zs.iter().any(|z| h > z + 0.2 && floor <= z + 1e-6)
        };
        let grid = Grid::where_needed(mesh, c.grown(p.stock_radial + (g / 2.0).min(0.05)), p.stock_axial, [su.stock.min[0], su.stock.min[1]], [su.stock.max[0], su.stock.max[1]], g, &need)?;
        let allowed = |q: [f64; 2]| bounds.as_ref().is_none_or(|a| a.xy_ok(q[0], q[1]));
        let hit = |q: [f64; 2], z: f64| -> bool {
            thread_local! { static BUF: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) }; }
            BUF.with(|b| mesh.drop_with(side, q[0], q[1], &mut b.borrow_mut())).is_none_or(|t| t + p.stock_axial <= z + 1e-9)
        };
        let spots = (!out.left.is_empty()).then(|| out.left.clone());
        let n = Narrow { grid, exact: Exact { lim: &allowed, hit: &hit }, spots, zs, top, load: stepdown * stepover, stepdown, stepover, ramp: p.ramp_angle, climb: p.climb, feed, plunge, tolerance: p.tolerance, predrill };
        narrow(su, tool, n, rest, &mut out)?;
    }
    let out = Out { toolpath: out.toolpath, warnings: out.warnings };
    if out.toolpath.moves.is_empty() {
        if let Some(s) = start {
            return Ok(s.nothing());
        }
        return Err(format!("{W}: nichts zu schruppen – das Werkzeug kommt nirgends zwischen Obere Höhe und Endhöhe hin"));
    }
    Ok(out)
}

/// 9.2: Adaptives 2D-Schruppen. The area comes from the chains instead of a model: inside them
/// (even-odd, a chain inside another is an island), or with „Rohteilkonturen“ the stock outside
/// them. Every Z step it is cleared in the same even-load waves as the adaptive 3D roughing.
#[allow(clippy::too_many_arguments)]
pub fn adaptive2d(su: &Setup, tool: &Tool, p: &Adaptive2DParams, shapes: &[Shape], feed: f64, plunge: f64, stepdown: f64, stepover: f64, links: Option<&crate::linking::Linking>, pace: super::adaptive3d::Pace) -> Result<Out, String> {
    let predrill: &[[f64; 2]] = links.map_or(&[], |l| &l.predrill);
    const W: &str = "Adaptives 2D-Schruppen";
    let c = cutter(tool)?;
    let r = c.radius;
    let top = p.top.unwrap_or(su.stock.top());
    if !(p.depth > 0.0) {
        return Err(format!("{W}: Tiefe muss größer als 0 sein"));
    }
    let bottom = top - p.depth;
    let stepdown = p.stepdown.unwrap_or(stepdown);
    if !(stepdown >= 0.05) {
        return Err(format!("{W}: Maximale Schrupp-Tiefenzustellung mindestens 0,05 mm"));
    }
    let so = p.stepover.unwrap_or(stepover);
    if !(so > 0.0 && so <= 2.0 * r) {
        return Err(format!("{W}: Optimale Last zwischen 0 und dem Werkzeugdurchmesser"));
    }
    if p.stock_to_leave < 0.0 {
        return Err(format!("{W}: Aufmaß darf nicht negativ sein"));
    }
    if shapes.is_empty() {
        return Err(format!("{W}: keine Kette ausgewählt"));
    }
    let mut chains = Vec::with_capacity(shapes.len());
    for sh in shapes {
        sh.validate().map_err(|e| format!("{W}: {e}"))?;
        chains.push(super::adaptive3d::contour(&sh.outline().map_err(|e| format!("{W}: {e}"))?));
    }
    // 29: Bereich in den Ketten (eine Kette in einer anderen ist eine Insel) oder, mit
    // Rohteilkonturen, das Rohteil außerhalb der Ketten; die Werkzeugmitte bleibt Radius + Aufmaß
    // von den Ketten weg. Gerechnet wird über einem ebenen Boden mit demselben Kern wie in 3D.
    let wall = r + p.stock_to_leave;
    let (smin, smax) = (su.stock.min, su.stock.max);
    let far = 4.0 * r + 10.0;
    let mut areas = super::adaptive3d::nested(chains);
    if p.stock_contours {
        areas = super::adaptive3d::outside(&areas, [smin[0] - far, smin[1] - far], [smax[0] + far, smax[1] + far]);
    }
    let mut regions: Vec<_> = areas.iter().flat_map(|a| mitcad_adaptive::inset(a, wall)).collect();
    if regions.is_empty() {
        return Err(format!("{W}: Werkzeug Ø{:.1} passt nicht in den Bereich (kleineres Werkzeug oder weniger Aufmaß)", tool.diameter));
    }
    // Immer zum nächsten Bereich (Start bei X/Y-Minimum).
    let middle = |g: &mitcad_adaptive::Region| g.outer.bounds().map_or([0.0; 2], |(a, b)| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]);
    let mut at = [smin[0], smin[1]];
    let mut sorted = Vec::with_capacity(regions.len());
    while !regions.is_empty() {
        let k = (0..regions.len()).min_by(|a, b| d2(middle(&regions[*a]), at).total_cmp(&d2(middle(&regions[*b]), at))).unwrap_or(0);
        let g = regions.swap_remove(k);
        at = middle(&g);
        sorted.push(g);
    }
    // 29: rundum geschlossene Nuten bis zum anderthalbfachen Fräser: dort ist [`screw`] oft
    // schneller als der Rechenkern. Beides wird gerechnet, das Schnellere genommen.
    let slot = |g: &mitcad_adaptive::Region| {
        g.outer.bounds().is_some_and(|(a, b)| a[0] > smin[0] && a[1] > smin[1] && b[0] < smax[0] && b[1] < smax[1]) && mitcad_adaptive::inset(g, if stepdown <= SHALLOW * 2.0 * r + 1e-9 { 0.85 } else { 0.5 } * r).is_empty()
    };
    let floor = {
        let (mut lo, mut hi) = ([smin[0] - far, smin[1] - far], [smax[0] + far, smax[1] + far]);
        for (a, b) in sorted.iter().filter_map(|g| g.outer.bounds()) {
            lo = [lo[0].min(a[0] - far), lo[1].min(a[1] - far)];
            hi = [hi[0].max(b[0] + far), hi[1].max(b[1] + far)];
        }
        let q = |x: f64, y: f64| [x, y, bottom];
        TriMesh::new(vec![[q(lo[0], lo[1]), q(hi[0], lo[1]), q(hi[0], hi[1])], [q(lo[0], lo[1]), q(hi[0], hi[1]), q(lo[0], hi[1])]])
    };
    let job = |regions| super::adaptive3d::Job {
        what: W,
        mesh: &floor,
        top,
        bottom,
        stepdown,
        stepover: so,
        // Senkrechte Wände: beim Hochgehen bleibt nichts zu tun.
        fine: Some(stepdown),
        side: 0.0,
        floor: 0.0,
        tolerance: p.tolerance,
        ramp_angle: p.ramp_angle,
        climb: p.climb,
        feed,
        plunge,
        pace,
        regions,
        stock: Some([[smin[0], smin[1]], [smax[0], smax[1]]]),
        predrill,
        smooth: leads_of(links).is_some(),
    };
    // 16: „Nach Tiefe sortieren“ an: alle Bereiche Ebene für Ebene; aus: ein Bereich nach dem
    // anderen ganz bis unten.
    let core = |areas: &[mitcad_adaptive::Region]| -> Result<super::adaptive3d::Planned, String> {
        let mut job = job(areas.to_vec());
        if !(p.order_by_depth && areas.len() > 1) {
            return super::adaptive3d::plan(su, tool, &job);
        }
        let mut all = super::adaptive3d::Planned::default();
        let mut from = top;
        for z in super::levels(top, bottom, stepdown) {
            (job.top, job.bottom) = (from, z);
            let o = super::adaptive3d::plan(su, tool, &job)?;
            all.toolpath.moves.extend(o.toolpath.moves);
            all.warnings.extend(o.warnings);
            from = z;
        }
        all.warnings.dedup();
        Ok(all)
    };
    // 29: Bereiche kaum breiter als der Fräser lässt der Rechenkern stehen.
    let rest = |areas: &[mitcad_adaptive::Region], out: &mut super::adaptive3d::Planned| -> Result<(), String> {
        let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
        for (a, b) in areas.iter().filter_map(|g| g.outer.bounds()) {
            lo = [lo[0].min(a[0]), lo[1].min(a[1])];
            hi = [hi[0].max(b[0]), hi[1].max(b[1])];
        }
        (lo, hi) = ([lo[0].max(smin[0]), lo[1].max(smin[1])], [hi[0].min(smax[0]), hi[1].min(smax[1])]);
        if !(lo[0] <= hi[0] && lo[1] <= hi[1]) {
            return Ok(());
        }
        let g = (r / 25.0).clamp(0.1, 0.3).max(((hi[0] - lo[0]) * (hi[1] - lo[1]) / 1_000_000.0).sqrt());
        let (x0, y0) = (lo[0] - 2.0 * g, lo[1] - 2.0 * g);
        let (nx, ny) = (((hi[0] - lo[0]) / g).ceil() as usize + 5, ((hi[1] - lo[1]) / g).ceil() as usize + 5);
        let within = |q: [f64; 2]| areas.iter().any(|a| a.outer.contains(q) && !a.islands.iter().any(|i| i.contains(q)));
        let inside: Vec<bool> = (0..nx * ny).map(|k| within([x0 + (k % nx) as f64 * g, y0 + (k / nx) as f64 * g])).collect();
        let grid = Grid { x0, y0, g, nx, ny, z: vec![f64::NEG_INFINITY; nx * ny], inside };
        let hit = |q: [f64; 2], _z: f64| within(q);
        let n = Narrow { grid, exact: Exact { lim: &|_| true, hit: &hit }, spots: None, zs: vec![bottom], top, load: stepdown * so, stepdown, stepover: so, ramp: p.ramp_angle, climb: p.climb, feed, plunge, tolerance: p.tolerance, predrill };
        let rest = left_standing(su, tool, None, &out.toolpath);
        narrow(su, tool, n, rest, out)
    };
    let (slots, wide): (Vec<_>, Vec<_>) = sorted.iter().cloned().partition(slot);
    let mut out = super::adaptive3d::Planned::default();
    if !wide.is_empty() {
        out = core(&wide)?;
        rest(&wide, &mut out)?;
    }
    for g in slots.chunks(1) {
        let mut a = super::adaptive3d::Planned::default();
        rest(g, &mut a)?;
        let mut b = core(g)?;
        rest(g, &mut b)?;
        let quick = |t: &super::adaptive3d::Planned| if t.toolpath.moves.is_empty() { f64::INFINITY } else { minutes(&t.toolpath, feed, plunge, pace.air) };
        let best = if quick(&a) <= quick(&b) { a } else { b };
        out.toolpath.moves.extend(best.toolpath.moves);
        out.warnings.extend(best.warnings);
    }
    if out.toolpath.moves.is_empty() {
        return Err(format!("{W}: nichts zu schruppen – Werkzeug Ø{:.1} hat in dem Bereich keinen Platz. {}", tool.diameter, out.warnings.join(" ")));
    }
    Ok(Out { toolpath: out.toolpath, warnings: out.warnings })
}

/// 29: ungefähre Laufzeit zum Vergleichen, min (Rampen mit `plunge`, ohne Beschleunigung).
fn minutes(tp: &Toolpath, feed: f64, plunge: f64, rapid: f64) -> f64 {
    let mut at: Option<P3> = None;
    let mut t = 0.0;
    for m in &tp.expanded().moves {
        let (to, v) = match *m {
            Move::Rapid(p) => (p, rapid),
            Move::Linear { to, feed: f } | Move::Arc { to, feed: f, .. } => {
                let down = at.is_some_and(|a| to[2] < a[2] - 1e-6);
                (to, if down && (f - feed).abs() < 1e-9 { plunge } else { f })
            }
            Move::Drill { .. } => continue,
        };
        t += at.map_or(0.0, |a| crate::load::points(a, m, 0.5).into_iter().fold((0.0, a), |(l, a), q| (l + crate::toolpath::dist(a, q), q)).0) / v.max(1.0);
        at = Some(to);
    }
    t
}

/// 30: bis zu dieser Tiefe (Anteil am Durchmesser) darf eine Nut mit voller Breite gefräst werden.
const SHALLOW: f64 = 0.1;

/// 29: was [`narrow`] braucht.
struct Narrow<'a> {
    /// Tiefste Spitze je Werkzeugmitte.
    grid: Grid,
    exact: Exact<'a>,
    /// Nur Bereiche an diesen Stellen; `None`: alle, die noch stehen.
    spots: Option<Vec<P3>>,
    /// Ebenen, von oben nach unten.
    zs: Vec<f64>,
    top: f64,
    /// Spanquerschnitt der Einstellung (Tiefe × Breite), mm².
    load: f64,
    stepdown: f64,
    stepover: f64,
    ramp: f64,
    climb: bool,
    feed: f64,
    plunge: f64,
    tolerance: f64,
    predrill: &'a [[f64; 2]],
}

/// 29: was nach `tp` vom Rohteil noch steht.
fn left_standing(su: &Setup, tool: &Tool, start: Option<&crate::linking::Rest>, tp: &Toolpath) -> crate::linking::Rest {
    let mut rest = start.cloned().unwrap_or_else(|| crate::linking::Rest::new(&su.stock));
    rest.cut_path(&crate::stocksim::SimCutter::of(tool), tp);
    rest
}

/// 29: Stellen, die der Rechenkern stehen lässt, weil dort keine Helix hineinpasst oder er die
/// eingestellte Breite nicht einhalten kann (Nut kaum breiter als der Fräser): wie bisher mit
/// Rampe an der Wand entlang bzw. mit Trochoiden, aber in so kleinen Tiefen, dass auch die volle
/// Fräserbreite nicht mehr Last macht als die Einstellung.
fn narrow(su: &Setup, tool: &Tool, n: Narrow, mut rest: crate::linking::Rest, out: &mut super::adaptive3d::Planned) -> Result<(), String> {
    let grid = &n.grid;
    let (nx, ny, g) = (grid.nx, grid.ny, grid.g);
    let r = tool.radius();
    let sc = crate::stocksim::SimCutter::of(tool);
    // 30: eine flache Nut (höchstens ein Zehntel des Durchmessers tief) verträgt die volle Breite;
    // der Vorschub nach Last fährt dort langsamer. Vorher brauchte sie dafür mehrere Runden.
    let deep = (n.load / (2.0 * r)).max(if n.stepdown <= SHALLOW * 2.0 * r + 1e-9 { n.stepdown } else { 0.0 }).max(0.2);
    let mut pen = Pen { tp: Toolpath::default(), at: [0.0, 0.0, su.clearance], feed: n.feed, plunge: n.plunge };
    let (mut small, mut slots, mut plunged) = (Vec::new(), Vec::new(), false);
    for &z in &n.zs {
        let height = |k: usize| rest.height_at(grid.xy(k)[0], grid.xy(k)[1]).unwrap_or(f64::NEG_INFINITY).min(n.top);
        let mask: Vec<f64> = (0..nx * ny).map(|k| if grid.inside[k] && grid.z[k] <= z + 1e-9 && height(k) > z + 0.2 { 1.0 } else { 0.0 }).collect();
        let (lab, count) = components(&mask, nx, ny, 0.5);
        for comp in 0..count {
            let nodes: Vec<usize> = (0..nx * ny).filter(|k| lab[*k] == comp as i32).collect();
            if let Some(spots) = &n.spots
                && !spots.iter().any(|s| s[2] > z - 1e-6 && nodes.iter().any(|k| d2(grid.xy(*k), [s[0], s[1]]) <= (0.6 * r) * (0.6 * r)))
            {
                continue;
            }
            // Ein Loch kaum größer als der Fräser: kein Platz für Späne, winzige Rampen. Bohren.
            let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
            for q in nodes.iter().map(|k| grid.xy(*k)) {
                (lo, hi) = ([lo[0].min(q[0]), lo[1].min(q[1])], [hi[0].max(q[0]), hi[1].max(q[1])]);
            }
            if hi[0] - lo[0] < 0.32 * r && hi[1] - lo[1] < 0.32 * r {
                small.push(([(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0], z));
                continue;
            }
            let from = nodes.iter().map(|k| height(*k)).fold(f64::NEG_INFINITY, f64::max);
            let only: Vec<bool> = lab.iter().map(|l| *l == comp as i32).collect();
            let d = distance(&only, nx, ny, g);
            let mut z_prev = from;
            let before = pen.tp.moves.len();
            if before == 0 {
                pen.rapid([pen.at[0], pen.at[1], su.clearance]);
            }
            if let Some((q, tight)) = screw(&mut pen, &n, &d, from, z, deep, r, su.retract) {
                if tight && !slots.iter().any(|p: &[f64; 2]| d2(*p, q) < 25.0) {
                    slots.push(q);
                }
                continue;
            }
            for zl in super::levels(from, z, deep) {
                let mut lv = RoughLevel { grid, pen: &mut pen, stepover: n.stepover, r, ramp: n.ramp, climb: n.climb, safe: su.retract, plunged: &mut plunged, predrill: n.predrill, leads: None, small: &mut small, exact: Some(n.exact), slots: &mut slots, stock: Some(([su.stock.min[0], su.stock.min[1]], [su.stock.max[0], su.stock.max[1]])) };
                if wave_level(&mut lv, &d, z_prev, zl, n.tolerance.clamp(0.001, 1.0)).is_err() {
                    // Zu eng für jede Rampe: stehen lassen und sagen.
                    pen.tp.moves.truncate(before);
                    small.push((grid.xy(nodes[0]), z));
                    break;
                }
                z_prev = zl;
            }
        }
        let done = std::mem::take(&mut pen.tp);
        rest.cut_path(&sc, &done);
        if done.moves.iter().any(|m| !matches!(m, Move::Rapid(_))) {
            out.toolpath.moves.extend(done.moves);
            pen.rapid([pen.at[0], pen.at[1], su.clearance]);
            out.toolpath.moves.append(&mut pen.tp.moves);
        }
    }
    if plunged {
        out.warnings.push("An sehr engen Stellen taucht das Werkzeug senkrecht ein (kein Platz für eine Helix)".into());
    }
    // Je Stelle einmal, mit der tiefsten Ebene.
    let mut once: Vec<([f64; 2], f64)> = Vec::new();
    for (q, z) in small {
        match once.iter_mut().find(|(p, _)| d2(*p, q) < 1.0) {
            Some(o) => o.1 = o.1.min(z),
            None => once.push((q, z)),
        }
    }
    small_note(&once, tool, &mut out.warnings);
    slot_note(&slots, &format!("deshalb in kleinen Tiefen von höchstens {} mm", format!("{deep:.2}").replace('.', ",")), tool, &mut out.warnings);
    Ok(())
}

/// 29: Bereich `d`, den eine Runde an der Wand ganz abdeckt (Nut, Schlitz, Loch kaum breiter als
/// der Fräser): in einem Zug wie eine Schraube an der Wand hinunter, je Runde höchstens `deep` und
/// höchstens der Rampenwinkel, unten eine ebene Runde. Steht etwas in der Mitte (ringförmige Nut),
/// geht nach jeder Runde außen eine um die Mitte. `None`: passt hier nicht; sonst eine
/// Stelle darin und ob der Bereich schmaler als eine Zustellung ist (fast Vollnut).
#[allow(clippy::too_many_arguments)]
fn screw(pen: &mut Pen, n: &Narrow, d: &[f64], from: f64, z: f64, deep: f64, r: f64, safe: f64) -> Option<([f64; 2], bool)> {
    let grid = &n.grid;
    let (nx, ny, g) = (grid.nx, grid.ny, grid.g);
    if from <= z || d.iter().copied().fold(0.0, f64::max) > 0.9 * r {
        return None;
    }
    let len = |v: &[[f64; 2]]| (0..v.len()).map(|i| d2(v[i], v[(i + 1) % v.len()]).sqrt()).sum::<f64>();
    let mut rings: Vec<Vec<[f64; 2]>> = iso_loops(d, nx, ny, grid.x0, grid.y0, g, g * 0.999)
        .into_iter()
        .map(|l| snap_ring(&l.pts, 3.0 * g, n.tolerance.clamp(0.001, 1.0).max(g * 0.05), n.exact, z))
        .filter(|v| v.len() >= 3 && area(v).abs() >= 1e-6)
        .collect();
    if rings.is_empty() {
        return None;
    }
    rings.sort_by(|a, b| area(b).abs().total_cmp(&area(a).abs()));
    if !n.climb {
        rings.iter_mut().for_each(|v| v.reverse());
    }
    // Beginn: am Vorbohrpunkt, sonst mitten auf der längsten geraden Strecke (nicht in einer Ecke).
    let start = |v: &mut Vec<[f64; 2]>, at: Option<[f64; 2]>| {
        let k = match at {
            Some(q) => (0..v.len()).min_by(|a, b| d2(v[*a], q).total_cmp(&d2(v[*b], q)))?,
            None => {
                let k = (0..v.len()).max_by(|a, b| d2(v[*a], v[(*a + 1) % v.len()]).total_cmp(&d2(v[*b], v[(*b + 1) % v.len()])))?;
                let (a, b) = (v[k], v[(k + 1) % v.len()]);
                if d2(a, b) > 1.0 {
                    v.insert(k + 1, [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]);
                    k + 1
                } else {
                    k
                }
            }
        };
        v.rotate_left(k);
        Some(())
    };
    let near = n.predrill.iter().copied().find(|q| rings[0].iter().any(|p| d2(*p, *q) < r * r));
    start(&mut rings[0], near)?;
    // Von Runde zu Runde geradeaus, wenn der Weg in der Nut bleibt.
    let mut at = rings[0][0];
    for v in rings.iter_mut().skip(1) {
        start(v, Some(at))?;
        let to = v[0];
        let steps = (d2(at, to).sqrt() / (0.5 * g)).ceil().max(1.0) as usize;
        if !(0..=steps).all(|k| {
            let t = k as f64 / steps as f64;
            let q = [at[0] + (to[0] - at[0]) * t, at[1] + (to[1] - at[1]) * t];
            (n.exact.lim)(q) && (n.exact.hit)(q, z)
        }) {
            return None;
        }
        at = to;
    }
    let outer = &rings[0];
    let round = len(outer);
    let tan = n.ramp.clamp(0.5, 45.0).to_radians().tan();
    let step = deep.min(round * tan);
    let turns = ((from - z) / step).ceil().max(1.0);
    if turns > 2000.0 {
        return None;
    }
    let step = (from - z) / turns;
    pen.reposition(outer[0], safe, from + 0.5);
    pen.line([outer[0][0], outer[0][1], from], pen.plunge);
    let mut zl = from;
    let last = turns as usize;
    for t in 0..=last {
        let to = if t >= last { z } else { from - step * (t + 1) as f64 };
        // Am Anfang der Runde mit der Rampe hinunter, danach eben: was die Rampe stehen lässt,
        // nimmt die nächste Runde mit, die Tiefe des Schnitts bleibt überall dieselbe.
        let slope = ((zl - to) / tan).min(round);
        let mut gone = 0.0;
        for i in 0..outer.len() {
            let (a, b) = (outer[i], outer[(i + 1) % outer.len()]);
            let l = d2(a, b).sqrt();
            if gone < slope && gone + l > slope + 1e-6 {
                let t = (slope - gone) / l;
                pen.line([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, to], pen.feed);
            }
            gone += l;
            let zq = if gone >= slope - 1e-6 || i + 1 == outer.len() { to } else { zl + (to - zl) * gone / slope };
            pen.line([b[0], b[1], zq], pen.feed);
        }
        zl = to;
        for v in rings.iter().skip(1) {
            for q in v.iter().chain(v.first()) {
                pen.line([q[0], q[1], zl], pen.feed);
            }
        }
        if rings.len() > 1 {
            for v in rings.iter().skip(1).rev().skip(1) {
                pen.line([v[0][0], v[0][1], zl], pen.feed);
            }
            pen.line([outer[0][0], outer[0][1], zl], pen.feed);
        }
    }
    Some((outer[0], 2.0 * d.iter().copied().fold(0.0, f64::max) < n.stepover))
}

/// One Z level of [`rough`]: components of `d ≥ c_k` form a tree; inner ones first (helix in),
/// then outwards.
fn rough_level(lv: &mut RoughLevel, d: &[f64], cs: &[f64], z_prev: f64, z: f64, tol: f64) -> Result<(), String> {
    let gr = lv.grid;
    let (nx, ny, g) = (gr.nx, gr.ny, gr.g);
    // Components per iso level and their loops.
    let mut labels = Vec::with_capacity(cs.len());
    let mut counts = Vec::with_capacity(cs.len());
    for &c in cs {
        let (l, n) = components(d, nx, ny, c);
        labels.push(l);
        counts.push(n);
    }
    // Loops per (level, component).
    let mut loops: Vec<Vec<Vec<Vec<[f64; 2]>>>> = counts.iter().map(|n| vec![Vec::new(); *n]).collect();
    // 22 (D2): die genauen Wandrunden je Bereich der äußersten Ebene.
    let mut exact0: Vec<Vec<Vec<[f64; 2]>>> = vec![Vec::new(); counts.first().copied().unwrap_or(0)];
    for (k, &c) in cs.iter().enumerate() {
        for l in iso_loops(d, nx, ny, gr.x0, gr.y0, g, c) {
            let comp = labels[k][l.node];
            if comp < 0 {
                continue;
            }
            // 22 (D2): an der Wand nach der Runde im Raster noch eine genau an der Wand (sie nimmt
            // nur den Rest bis aufs Aufmaß, höchstens ≈ 2 Rasterweiten – die Last bleibt klein).
            if k == 0
                && let Some(ex) = lv.exact
            {
                let mut e = snap_ring(&l.pts, 3.0 * g, tol.max(g * 0.05), ex, z);
                if e.len() >= 3 && area(&e).abs() >= 1e-6 {
                    if !lv.climb {
                        e.reverse();
                    }
                    exact0[comp as usize].push(e);
                }
            }
            let mut pts = simplify_closed(&l.pts, tol.max(g * 0.05));
            if pts.len() < 3 || area(&pts).abs() < 1e-6 {
                continue;
            }
            if !lv.climb {
                pts.reverse();
            }
            loops[k][comp as usize].push(pts);
        }
    }
    // Children of each node: components of the next level inside it.
    let mut children: Vec<Vec<Vec<usize>>> = counts.iter().map(|n| vec![Vec::new(); *n]).collect();
    let mut rep: Vec<Vec<usize>> = counts.iter().map(|n| vec![usize::MAX; *n]).collect();
    for k in 0..cs.len() {
        for (node, &l) in labels[k].iter().enumerate() {
            if l >= 0 && rep[k][l as usize] == usize::MAX {
                rep[k][l as usize] = node;
            }
        }
    }
    for k in 1..cs.len() {
        for comp in 0..counts[k] {
            let node = rep[k][comp];
            let parent = labels[k - 1][node];
            if parent >= 0 {
                children[k - 1][parent as usize].push(comp);
            }
        }
    }
    // Post-order: deepest first.
    for root in 0..counts[0] {
        let mut order = Vec::new();
        post_order(&children, 0, root, &mut order);
        let mut need_entry = true;
        for &(k, comp) in &order {
            let leaf = children[k][comp].is_empty();
            if leaf {
                // Helix at the node of greatest distance in this component.
                let (mut best, mut bd) = (rep[k][comp], -1.0);
                for (node, &l) in labels[k].iter().enumerate() {
                    if l == comp as i32 && d[node] > bd {
                        (best, bd) = (node, d[node]);
                    }
                }
                let c = gr.xy(best);
                helix(lv, c, bd - g, z_prev, z)?;
                need_entry = false;
            }
            for pass in 0..2 {
            let mut rings = if pass == 0 { loops[k][comp].clone() } else if k == 0 { exact0[comp].clone() } else { Vec::new() };
            while !rings.is_empty() {
                // Nearest ring first.
                let at = [lv.pen.at[0], lv.pen.at[1]];
                let (ri, vi) = rings
                    .iter()
                    .enumerate()
                    .flat_map(|(ri, r)| r.iter().enumerate().map(move |(vi, p)| (ri, vi, d2(*p, at))))
                    .min_by(|a, b| a.2.total_cmp(&b.2))
                    .map(|(ri, vi, _)| (ri, vi))
                    .unwrap_or((0, 0));
                let mut ring = rings.swap_remove(ri);
                ring.rotate_left(vi);
                let start = ring[0];
                let near = d2(start, at).sqrt() <= 3.0 * lv.stepover + 2.0 * g && !need_entry && straight_ok(gr, d, at, start);
                if near {
                    lv.pen.line([start[0], start[1], z], lv.pen.feed);
                    cut_ring(lv.pen, &ring, z);
                } else {
                    // Up, over, and down along the ring itself (Profil-Rampe).
                    lv.pen.reposition(start, lv.safe, z_prev + 0.5);
                    ramp_ring(lv.pen, &ring, z_prev + 0.5, z, lv.ramp)?;
                }
                need_entry = false;
            }
            }
        }
        // Next root: away from this one through the air.
        lv.pen.rapid([lv.pen.at[0], lv.pen.at[1], lv.safe]);
    }
    Ok(())
}

/// 8: distance (mm) from `src` to every node of the area `inside`, measured inside it (round
/// walls and islands). Fast marching (the eikonal equation |∇t| = 1), so the waves come out
/// round, not as polygons (every corner of a polygon wave is a little load peak). −1: not reached.
fn geodesic(inside: &[bool], nx: usize, ny: usize, g: f64, src: usize) -> Vec<f64> {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    let n = inside.len();
    let mut t = vec![f64::INFINITY; n];
    let mut fixed = vec![false; n];
    let mut heap = BinaryHeap::new();
    t[src] = 0.0;
    heap.push(Reverse((0u64, src)));
    while let Some(Reverse((tb, k))) = heap.pop() {
        if fixed[k] || f64::from_bits(tb) > t[k] {
            continue;
        }
        fixed[k] = true;
        let (i, j) = ((k % nx) as i64, (k / nx) as i64);
        for (di, dj) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)] {
            let (a, b) = (i + di, j + dj);
            if a < 0 || b < 0 || a >= nx as i64 || b >= ny as i64 {
                continue;
            }
            let q = b as usize * nx + a as usize;
            if !inside[q] || fixed[q] {
                continue;
            }
            // Upwind: the smaller fixed neighbour in X and in Y.
            let fx = |t: &[f64], i, j| if fixed[(j as usize) * nx + i as usize] { t[(j as usize) * nx + i as usize] } else { f64::INFINITY };
            let x1 = if a > 0 && inside[q - 1] { fx(&t, a - 1, b) } else { f64::INFINITY };
            let x2 = if a + 1 < nx as i64 && inside[q + 1] { fx(&t, a + 1, b) } else { f64::INFINITY };
            let y1 = if b > 0 && inside[q - nx] { fx(&t, a, b - 1) } else { f64::INFINITY };
            let y2 = if b + 1 < ny as i64 && inside[q + nx] { fx(&t, a, b + 1) } else { f64::INFINITY };
            let (p, r) = (x1.min(x2), y1.min(y2));
            let nt = if (p - r).abs() >= g || !p.is_finite() || !r.is_finite() {
                p.min(r) + g
            } else {
                (p + r + (2.0 * g * g - (p - r) * (p - r)).sqrt()) / 2.0
            };
            if nt < t[q] {
                t[q] = nt;
                heap.push(Reverse((nt.to_bits(), q)));
            }
        }
    }
    t.iter().map(|v| if v.is_finite() { *v } else { -1.0 }).collect()
}

/// 8: One Z level of the adaptive roughing. Waves of equal geodesic distance run out from the
/// deepest point of each area (after a helix there), so the side load stays at the stepover
/// everywhere, corners included. Only the *front* of each wave is cut: where a wave runs along
/// a wall that earlier waves passed already, it is left out. The fronts are cut in an order
/// that keeps the tool near (a front waits until the fronts of the wave before it nearby are
/// cut); between fronts the tool moves straight at feed when close, otherwise it lifts just
/// above the level before (all cleared there) and comes down onto a path cut already. The
/// last wave runs once round all walls.
fn wave_level(lv: &mut RoughLevel, d: &[f64], z_prev: f64, z: f64, tol: f64) -> Result<(), String> {
    let gr = lv.grid;
    let (nx, ny, g) = (gr.nx, gr.ny, gr.g);
    let so = lv.stepover;
    let (labels, n) = components(d, nx, ny, g * 0.999);
    // Lift for links: just above the level before (everything allowed there is cleared above it).
    let hop = (z_prev + 0.2).min(lv.safe);
    for comp in 0..n {
        let inside: Vec<bool> = labels.iter().map(|l| *l == comp as i32).collect();
        let (mut src, mut bd) = (usize::MAX, -1.0);
        for (k, &l) in labels.iter().enumerate() {
            if l == comp as i32 && d[k] > bd {
                (src, bd) = (k, d[k]);
            }
        }
        // A few nodes only (a corner of the grid's border): nothing to cut there. 21: inmitten
        // des Teils (Loch, enge Stelle) wird es gemeldet – vorher blieb das ohne Hinweis stehen.
        if src == usize::MAX || inside.iter().filter(|i| **i).count() < 4 {
            if src != usize::MAX {
                let (i, j) = (src % nx, src / nx);
                if i > 2 && j > 2 && i + 3 < nx && j + 3 < ny {
                    let q = gr.xy(src);
                    match lv.small.iter_mut().find(|(p, _)| (p[0] - q[0]).hypot(p[1] - q[1]) < 2.0) {
                        Some(e) => e.1 = e.1.min(z),
                        None => lv.small.push((q, z)),
                    }
                }
            }
            continue;
        }
        // 17 Teil 4: Vorbohrposition in diesem Bereich (mit etwas Platz zur Wand): die Wellen
        // gehen von dort aus, hinein senkrecht ins vorgebohrte Loch.
        let pre = lv.predrill.iter().find_map(|q| {
            let (ix, iy) = (((q[0] - gr.x0) / g).round(), ((q[1] - gr.y0) / g).round());
            if ix < 0.0 || iy < 0.0 || ix >= nx as f64 || iy >= ny as f64 {
                return None;
            }
            let k = iy as usize * nx + ix as usize;
            (inside[k] && d[k] >= g).then_some(k)
        });
        let src = pre.unwrap_or(src);
        let room = if pre.is_some() { 0.0 } else { bd - g };
        let t = geodesic(&inside, nx, ny, g, src);
        let tmax = t.iter().copied().fold(0.0, f64::max);
        let f: Vec<f64> = t.iter().zip(&inside).map(|(t, i)| if *i && *t >= 0.0 { -*t } else { -1e9 }).collect();
        // 22 (D2): die Wandrunde genau an die Wand (statt im Raster bis ≈ 2 g davor).
        let exact = lv.exact;
        let snap = |pts: &[[f64; 2]]| match exact {
            Some(ex) => snap_ring(pts, 3.0 * g, tol.max(g * 0.05), ex, z),
            None => simplify_closed(pts, tol.max(g * 0.05)),
        };
        let wall_loops: Vec<Vec<[f64; 2]>> = iso_loops(&f, nx, ny, gr.x0, gr.y0, g, -(tmax + g + 0.000_731 * g)).into_iter().map(|l| l.pts).collect();
        let walls: Vec<Vec<[f64; 2]>> = wall_loops.iter().map(|l| simplify_closed(l, tol.max(g * 0.05))).filter(|r| r.len() >= 3 && area(r).abs() >= 1e-6).collect();
        // Genau an die Wand nur, wo die Runde auch gefahren wird.
        let snapped = || -> Vec<Vec<[f64; 2]>> { wall_loops.iter().map(|l| snap(l)).filter(|r| r.len() >= 3 && area(r).abs() >= 1e-6).collect() };
        let perimeter: f64 = walls.iter().map(|r| (0..r.len()).map(|i| d2(r[i], r[(i + 1) % r.len()]).sqrt()).sum::<f64>()).sum();
        let surface = inside.iter().filter(|i| **i).count() as f64 * g * g;
        // Mean half width (a strip of width w and length L: area w·L, border 2·L).
        if bd <= 0.5 * so + g || surface <= 0.5 * so * perimeter.max(1e-9) {
            // Narrower than a side step (e.g. the strip round a part): once along the walls,
            // in at the ramp angle along the loop.
            // 22 (JAK 24.12.: Nuten knapp breiter als der Fräser): ringsum geschlossen (nicht
            // der Streifen am Rand des Rohteils) und schmaler als eine Zustellung = fast Vollnut
            // → halber Vorschub, und es wird gemeldet.
            let closed = (0..nx * ny).filter(|k| inside[*k]).all(|k| {
                let (i, j) = (k % nx, k / nx);
                let q = gr.xy(k);
                i > 2 && j > 2 && i + 3 < nx && j + 3 < ny && lv.stock.is_none_or(|(lo, hi)| q[0] > lo[0] && q[0] < hi[0] && q[1] > lo[1] && q[1] < hi[1])
            });
            let slot = closed && 2.0 * bd < so;
            let feed = lv.pen.feed;
            if slot {
                lv.pen.feed = 0.5 * feed;
                let q = gr.xy(src);
                if !lv.slots.iter().any(|p| (p[0] - q[0]).hypot(p[1] - q[1]) < 5.0) {
                    lv.slots.push(q);
                }
            }
            for mut ring in walls.clone() {
                if !lv.climb {
                    ring.reverse();
                }
                lv.pen.reposition(ring[0], lv.safe, z_prev + 0.5);
                ramp_ring(lv.pen, &ring, z_prev + 0.5, z, lv.ramp)?;
            }
            // 22 (D2): dann genau an der Wand (nur noch der dünne Rest).
            for mut ring in snapped() {
                if !lv.climb {
                    ring.reverse();
                }
                lv.pen.reposition(ring[0], lv.safe, z + 0.5);
                ramp_ring(lv.pen, &ring, z + 0.5, z, lv.ramp)?;
            }
            lv.pen.feed = feed;
            lv.pen.rapid([lv.pen.at[0], lv.pen.at[1], lv.safe]);
            continue;
        }
        // 12: tight areas (slot up to ~1,75 × the tool): trochoids along the middle instead of
        // waves – small loops that move on by the side step, so the tool never slots and the
        // path stays one smooth line; then once along the walls.
        if bd - g >= 0.2 * lv.r && bd <= 0.75 * lv.r {
            trochoid_area(lv, &inside, d, z_prev, z, tol)?;
            for pass in [walls.clone(), snapped()] {
                for mut ring in pass {
                    if !lv.climb {
                        ring.reverse();
                    }
                    lv.pen.reposition(ring[0], lv.safe, z + 0.5);
                    ramp_ring(lv.pen, &ring, z + 0.5, z, lv.ramp)?;
                }
            }
            lv.pen.rapid([lv.pen.at[0], lv.pen.at[1], lv.safe]);
            continue;
        }
        let rr = room.min(0.5 * lv.r);
        if pre.is_some() {
            let c = gr.xy(src);
            lv.pen.reposition(c, lv.safe, z_prev + 0.5);
            lv.pen.line([c[0], c[1], z], lv.pen.plunge);
        } else {
            helix(lv, gr.xy(src), room, z_prev, z)?;
        }
        let mut cs = Vec::new();
        let mut c = rr.max(0.0) + so;
        while c < tmax - 0.25 * so {
            cs.push(c);
            c += so;
        }
        let node = |p: [f64; 2]| -> Option<usize> {
            let ix = ((p[0] - gr.x0) / g).round();
            let iy = ((p[1] - gr.y0) / g).round();
            if ix < 0.0 || iy < 0.0 || ix >= nx as f64 || iy >= ny as f64 {
                return None;
            }
            Some(iy as usize * nx + ix as usize)
        };
        let in_area = |p: [f64; 2]| node(p).is_some_and(|k| inside[k]);
        let line_in_area = |a: [f64; 2], b: [f64; 2]| {
            let steps = ((d2(a, b).sqrt() / (g * 0.5)).ceil() as usize).max(1);
            (0..=steps).all(|i| {
                let k = i as f64 / steps as f64;
                in_area([a[0] + k * (b[0] - a[0]), a[1] + k * (b[1] - a[1])])
            })
        };
        // For rapids just above the level before: a little away from the walls (there the
        // skin of half a cell is left).
        let line_clear = |a: [f64; 2], b: [f64; 2]| {
            let steps = ((d2(a, b).sqrt() / (g * 0.5)).ceil() as usize).max(1);
            (0..=steps).all(|i| {
                let k = i as f64 / steps as f64;
                node([a[0] + k * (b[0] - a[0]), a[1] + k * (b[1] - a[1])]).is_some_and(|n| inside[n] && d[n] >= 2.0 * g)
            })
        };
        let rings_at = |c: f64, wall: bool| -> Vec<Vec<[f64; 2]>> {
            // A hair off the grid's distances (multiples of the cell), so no node lies exactly on
            // the line (that broke the loops into pieces).
            iso_loops(&f, nx, ny, gr.x0, gr.y0, g, -(c + 0.000_731 * g))
                .into_iter()
                .filter_map(|l| {
                    let mut pts = if wall { snap(&l.pts) } else { simplify_closed(&l.pts, tol.max(g * 0.05)) };
                    if pts.len() < 3 || area(&pts).abs() < 1e-6 {
                        return None;
                    }
                    if !lv.climb {
                        pts.reverse();
                    }
                    Some(pts)
                })
                .collect()
        };
        // Fronts: the pieces of each wave that are not on a wall cut by earlier waves.
        struct Front {
            wave: usize,
            pts: Vec<[f64; 2]>,
            lo: [f64; 2],
            hi: [f64; 2],
            done: bool,
        }
        let mut fronts: Vec<Front> = Vec::new();
        let mut push = |wave: usize, pts: Vec<[f64; 2]>| {
            if pts.len() < 2 {
                return;
            }
            let mut lo = [f64::MAX; 2];
            let mut hi = [f64::MIN; 2];
            for p in &pts {
                lo = [lo[0].min(p[0]), lo[1].min(p[1])];
                hi = [hi[0].max(p[0]), hi[1].max(p[1])];
            }
            fronts.push(Front { wave, pts, lo, hi, done: false });
        };
        for (w, &c) in cs.iter().enumerate() {
            for ring in rings_at(c, false) {
                let m = ring.len();
                // On a wall passed before: geodesic distance well under this wave's.
                let old: Vec<bool> = ring.iter().map(|p| node(*p).is_some_and(|k| t[k] >= 0.0 && t[k] < c - 0.75 * so)).collect();
                let Some(first_old) = old.iter().position(|o| *o) else {
                    // The whole ring is front: closed, once round.
                    let mut pts = ring.clone();
                    pts.push(ring[0]);
                    push(w, pts);
                    continue;
                };
                // Runs of front points, cyclic, starting after an old point; one old point on
                // each side so the cut reaches the wall.
                // Towards an old point at most one side step (a long straight wall is one edge
                // after simplifying; its far end must not come along).
                let toward = |from: [f64; 2], to: [f64; 2]| {
                    let l = d2(from, to).sqrt();
                    if l <= so {
                        to
                    } else {
                        let k = so / l;
                        [from[0] + k * (to[0] - from[0]), from[1] + k * (to[1] - from[1])]
                    }
                };
                let mut run: Vec<[f64; 2]> = Vec::new();
                for s in 1..=m {
                    let i = (first_old + s) % m;
                    if old[i] {
                        if let Some(&e) = run.last() {
                            run.push(toward(e, ring[i]));
                            push(w, std::mem::take(&mut run));
                        }
                    } else {
                        if run.is_empty() {
                            run.push(toward(ring[i], ring[(i + m - 1) % m]));
                        }
                        run.push(ring[i]);
                    }
                }
            }
        }
        // The last wave: the whole area once round along its walls. 22 (D2): dann noch einmal
        // genau an der Wand (nimmt nur den dünnen Rest, den das Raster stehen lässt).
        let last = cs.len();
        for ring in rings_at(tmax + g, false) {
            let mut pts = ring.clone();
            pts.push(ring[0]);
            push(last, pts);
        }
        if exact.is_some() {
            for ring in rings_at(tmax + g, true) {
                let mut pts = ring.clone();
                pts.push(ring[0]);
                push(last + 1, pts);
            }
        }
        // A front waits for the fronts of the wave before it that lie next to it.
        let reach = 1.5 * so + 2.0 * g;
        let deps: Vec<Vec<usize>> = (0..fronts.len())
            .map(|i| {
                let a = &fronts[i];
                (0..fronts.len())
                    .filter(|&j| {
                        let b = &fronts[j];
                        if a.wave >= last {
                            return b.wave < a.wave;
                        }
                        b.wave + 1 == a.wave && b.lo[0] <= a.hi[0] + reach && a.lo[0] <= b.hi[0] + reach && b.lo[1] <= a.hi[1] + reach && a.lo[1] <= b.hi[1] + reach
                    })
                    .collect()
            })
            .collect();
        // Points on cut paths (for coming down where everything is cleared), in buckets.
        let bucket = (2.0 * so).max(4.0 * g);
        let key = |p: [f64; 2]| (((p[0] - gr.x0) / bucket).floor() as i64, ((p[1] - gr.y0) / bucket).floor() as i64);
        let mut cut: std::collections::HashMap<(i64, i64), Vec<[f64; 2]>> = Default::default();
        let add_cut = |cut: &mut std::collections::HashMap<(i64, i64), Vec<[f64; 2]>>, a: [f64; 2], b: [f64; 2]| {
            let steps = ((d2(a, b).sqrt() / (2.0 * g)).ceil() as usize).max(1);
            for i in 0..=steps {
                let k = i as f64 / steps as f64;
                let p = [a[0] + k * (b[0] - a[0]), a[1] + k * (b[1] - a[1])];
                cut.entry(key(p)).or_default().push(p);
            }
        };
        let hc = gr.xy(src);
        for i in 0..16 {
            let a = std::f64::consts::TAU * i as f64 / 16.0;
            let p = [hc[0] + rr.max(0.0) * a.cos(), hc[1] + rr.max(0.0) * a.sin()];
            add_cut(&mut cut, hc, p);
        }
        // 17 Teil 4: Ein-/Ausfahrbogen an einer Welle (Fusion: horizontaler Ein-/Ausfahrradius).
        // Der Bogen liegt auf der geräumten Seite (dort, wo die Welle herkommt: kleineres t),
        // beginnt bzw. endet mindestens eine seitliche Zustellung neben der Welle (dort ist kein
        // Eingriff) und läuft tangential in die Welle hinein bzw. heraus. Nur wo der ganze Bogen
        // im Bereich liegt und sein äußerer Teil schon geräumt ist; sonst wie bisher.
        // Rückgabe: anderes Ende des Bogens, Mitte, im Uhrzeigersinn, Punkte zum Merken.
        let lead_arc = |cut: &std::collections::HashMap<(i64, i64), Vec<[f64; 2]>>, p0: [f64; 2], u: [f64; 2], lead: &Lead, entry: bool| -> Option<([f64; 2], [f64; 2], bool, Vec<[f64; 2]>)> {
            let ul = u[0].hypot(u[1]);
            if !lead.on || lead.radius <= 0.0 || ul < 1e-9 {
                return None;
            }
            let u = [u[0] / ul, u[1] / ul];
            let left = [-u[1], u[0]];
            let tt = |q: [f64; 2]| node(q).filter(|k| inside[*k] && t[*k] >= 0.0).map(|k| t[k]);
            let e = 1.5 * g;
            let (tl, tr) = (tt([p0[0] + e * left[0], p0[1] + e * left[1]]), tt([p0[0] - e * left[0], p0[1] - e * left[1]]));
            let n_left = match (tl, tr) {
                (Some(a), Some(b)) => a <= b,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => return None,
            };
            let n = if n_left { left } else { [-left[0], -left[1]] };
            let th = lead.sweep.clamp(10.0, 180.0).to_radians();
            let near_cut_l = |p: [f64; 2]| {
                let (bx, by) = key(p);
                (-1..=1).any(|jx| (-1..=1).any(|jy| cut.get(&(bx + jx, by + jy)).is_some_and(|v| v.iter().any(|q| d2(*q, p) <= (0.6 * so).powi(2)))))
            };
            let mut radii = vec![lead.radius.max(so)];
            if lead.radius > so + 1e-9 {
                radii.push(so.max(2.0 * g));
            }
            for rr in radii {
                let c = [p0[0] + rr * n[0], p0[1] + rr * n[1]];
                // Punkt bei Winkel φ (0 = p0); Einfahren: −θ … 0, Ausfahren: 0 … θ.
                let at = |phi: f64| [c[0] + rr * (-phi.cos() * n[0] + phi.sin() * u[0]), c[1] + rr * (-phi.cos() * n[1] + phi.sin() * u[1])];
                let steps = ((rr * th / (0.5 * g)).ceil() as usize).clamp(8, 400);
                let pts: Vec<[f64; 2]> = (0..=steps).map(|k| at(if entry { -th } else { 0.0 } + th * k as f64 / steps as f64)).collect();
                if !pts.iter().all(|q| in_area(*q)) {
                    continue;
                }
                // 25: das Raster allein lässt den Bogen bis zu einer halben Zelle in die Wand
                // tauchen: genau prüfen (0,02 mm zur geräumten Seite hin, denn p0 liegt schon
                // genau an der Wand).
                if let Some(ex) = exact
                    && !pts.iter().all(|q| {
                        let q = [q[0] + 0.02 * n[0], q[1] + 0.02 * n[1]];
                        (ex.lim)(q) && (ex.hit)(q, z)
                    })
                {
                    continue;
                }
                // Der äußere Teil (weiter als eine halbe Zustellung neben der Welle) muss geräumt sein.
                let far = |q: &[f64; 2]| ((q[0] - p0[0]) * n[0] + (q[1] - p0[1]) * n[1]) >= 0.5 * so;
                if !pts.iter().filter(|q| far(q)).all(|q| near_cut_l(*q)) {
                    continue;
                }
                let other = if entry { pts[0] } else { pts[pts.len() - 1] };
                // Links von der Fahrtrichtung = gegen den Uhrzeiger.
                return Some((other, c, !n_left, pts));
            }
            None
        };
        let first_dir = |pts: &[[f64; 2]]| pts.windows(2).find(|w| d2(w[0], w[1]) > 1e-12).map(|w| [w[1][0] - w[0][0], w[1][1] - w[0][1]]);
        let last_dir = |pts: &[[f64; 2]]| pts.windows(2).rev().find(|w| d2(w[0], w[1]) > 1e-12).map(|w| [w[1][0] - w[0][0], w[1][1] - w[0][1]]);
        let mut left = fronts.len();
        while left > 0 {
            let at = [lv.pen.at[0], lv.pen.at[1]];
            let pick = (0..fronts.len())
                .filter(|&i| !fronts[i].done && deps[i].iter().all(|&j| fronts[j].done))
                .min_by(|&a, &b| d2(fronts[a].pts[0], at).total_cmp(&d2(fronts[b].pts[0], at)))
                .or_else(|| (0..fronts.len()).find(|&i| !fronts[i].done));
            let Some(i) = pick else { break };
            fronts[i].done = true;
            left -= 1;
            let pts = std::mem::take(&mut fronts[i].pts);
            let start = pts[0];
            let down = (lv.pen.at[2] - z).abs() < 1e-9;
            let dist = d2(at, start).sqrt();
            // Through cleared room: every point near a path cut at this level.
            let near_cut = |cut: &std::collections::HashMap<(i64, i64), Vec<[f64; 2]>>, p: [f64; 2]| {
                let (bx, by) = key(p);
                (-1..=1).any(|jx| (-1..=1).any(|jy| cut.get(&(bx + jx, by + jy)).is_some_and(|v| v.iter().any(|q| d2(*q, p) <= (0.6 * so).powi(2)))))
            };
            let through_cut = |cut: &std::collections::HashMap<(i64, i64), Vec<[f64; 2]>>, a: [f64; 2], b: [f64; 2]| {
                let steps = ((d2(a, b).sqrt() / (g * 0.5)).ceil() as usize).max(1);
                (0..steps).all(|i| {
                    let k = i as f64 / steps as f64;
                    let p = [a[0] + k * (b[0] - a[0]), a[1] + k * (b[1] - a[1])];
                    in_area(p) && near_cut(cut, p)
                })
            };
            // 17 Teil 4: Einfahrbogen – angefahren wird dann sein Anfang statt der Welle.
            let arc_in = lv.leads.as_ref().and_then(|(li, _)| first_dir(&pts).and_then(|u| lead_arc(&cut, start, u, li, true)));
            let goal = arc_in.as_ref().map_or(start, |a| a.0);
            let arc_into = |pen: &mut Pen, cut: &mut std::collections::HashMap<(i64, i64), Vec<[f64; 2]>>| {
                if let Some((_, c, cw, pts)) = &arc_in {
                    pen.arc([start[0], start[1], z], *c, *cw, pen.feed);
                    for w in pts.windows(2) {
                        add_cut(cut, w[0], w[1]);
                    }
                }
            };
            if down && dist <= 2.0 * so + 2.0 * g && through_cut(&cut, at, goal) {
                // Close by: straight over at feed.
                lv.pen.line([goal[0], goal[1], z], lv.pen.feed);
                arc_into(lv.pen, &mut cut);
            } else if down && arc_in.is_none() && dist <= 2.0 * so + 2.0 * g && through_cut(&cut, at, start) {
                lv.pen.line([start[0], start[1], z], lv.pen.feed);
            } else {
                // Down onto a cut path next to the start (cleared to Z there), else plunge.
                let entry_near = |cut: &std::collections::HashMap<(i64, i64), Vec<[f64; 2]>>, p: [f64; 2]| -> Option<[f64; 2]> {
                    let (bx, by) = key(p);
                    let mut entry: Option<([f64; 2], f64)> = None;
                    for jx in -1..=1 {
                        for jy in -1..=1 {
                            for q in cut.get(&(bx + jx, by + jy)).into_iter().flatten() {
                                let dq = d2(*q, p);
                                if dq <= (2.0 * so + 2.0 * g).powi(2) && entry.is_none_or(|e| dq < e.1) && line_in_area(*q, p) {
                                    entry = Some((*q, dq));
                                }
                            }
                        }
                    }
                    entry.map(|e| e.0)
                };
                // Mit Bogen nur, wenn neben seinem Anfang eine geräumte Bahn ist (dort hinab).
                let (with_arc, entry) = match arc_in.as_ref().and_then(|_| entry_near(&cut, goal)) {
                    Some(e) => (true, Some(e)),
                    None => (false, entry_near(&cut, start)),
                };
                let first = if with_arc { goal } else { start };
                let target = entry.unwrap_or(first);
                if line_clear(at, target) && lv.pen.at[2] <= hop + 1e-9 {
                    lv.pen.rapid([at[0], at[1], hop]);
                    lv.pen.rapid([target[0], target[1], hop]);
                } else {
                    lv.pen.reposition(target, lv.safe, hop);
                }
                if entry.is_some() {
                    // On a cut path: cleared down to Z there.
                    lv.pen.rapid([target[0], target[1], z + 0.1]);
                    lv.pen.line([target[0], target[1], z], lv.pen.plunge);
                    lv.pen.line([first[0], first[1], z], lv.pen.feed);
                    if with_arc {
                        arc_into(lv.pen, &mut cut);
                    }
                } else {
                    ramp_open(lv.pen, &pts, hop, z, lv.ramp);
                }
            }
            let start = pts[0];
            let mut prev = start;
            for p in pts.iter().skip(1) {
                lv.pen.line([p[0], p[1], z], lv.pen.feed);
                add_cut(&mut cut, prev, *p);
                prev = *p;
            }
            // 17 Teil 4: Ausfahrbogen ins Geräumte.
            if let Some((_, lo)) = lv.leads.as_ref()
                && let Some(u) = last_dir(&pts)
                && let Some((end, c, cw, arc)) = lead_arc(&cut, prev, u, lo, false)
            {
                lv.pen.arc([end[0], end[1], z], c, cw, lv.pen.feed);
                for w in arc.windows(2) {
                    add_cut(&mut cut, w[0], w[1]);
                }
            }
        }
        lv.pen.rapid([lv.pen.at[0], lv.pen.at[1], lv.safe]);
    }
    Ok(())
}

/// 12: Trochoidal clearing of a tight area (`inside`, distances `d` to its border). Its middle
/// line is found piece by piece (the longest geodesic path through what is not covered yet);
/// along each the tool enters with a helix and goes round in loops of the local room (at most
/// the tool radius) that move on by the side step – climb: counter-clockwise (material outside
/// the loop on the right of the tool, M3). What the loops leave at the walls the caller takes
/// off once round.
fn trochoid_area(lv: &mut RoughLevel, inside: &[bool], d: &[f64], z_prev: f64, z: f64, tol: f64) -> Result<(), String> {
    let gr = lv.grid;
    let (nx, ny, g) = (gr.nx, gr.ny, gr.g);
    let so = lv.stepover;
    let cap = lv.r;
    let mut covered = vec![false; inside.len()];
    for _piece in 0..64 {
        let cand: Vec<bool> = inside.iter().zip(&covered).map(|(i, c)| *i && !*c).collect();
        // The deepest node left, then the two ends of the longest path through it.
        let Some(a0) = (0..cand.len()).filter(|&k| cand[k]).max_by(|&a, &b| d[a].total_cmp(&d[b])) else { break };
        if d[a0] - g < 0.2 * lv.r || cand.iter().filter(|c| **c).count() < 4 {
            break;
        }
        let far = |from: usize| -> (usize, Vec<f64>) {
            let t = geodesic(&cand, nx, ny, g, from);
            let k = (0..t.len()).max_by(|&a, &b| t[a].total_cmp(&t[b])).unwrap_or(from);
            (k, t)
        };
        let (b, _) = far(a0);
        let (c, _) = far(b);
        // From c to b along the middle: the cheapest way where a step costs more the nearer it
        // is to the border (a plain shortest way would hug the walls).
        let top = d[a0].max(g);
        let w = |q: usize| (top / d[q].max(0.25 * g)).powi(2);
        let path = {
            use std::cmp::Reverse;
            use std::collections::BinaryHeap;
            let mut cost = vec![f64::INFINITY; cand.len()];
            let mut from = vec![usize::MAX; cand.len()];
            let mut heap = BinaryHeap::new();
            cost[b] = 0.0;
            heap.push(Reverse((0u64, b)));
            while let Some(Reverse((cb, k))) = heap.pop() {
                if f64::from_bits(cb) > cost[k] {
                    continue;
                }
                if k == c {
                    break;
                }
                let (i, j) = ((k % nx) as i64, (k / nx) as i64);
                for di in -1i64..=1 {
                    for dj in -1i64..=1 {
                        let (x, y) = (i + di, j + dj);
                        if (di == 0 && dj == 0) || x < 0 || y < 0 || x >= nx as i64 || y >= ny as i64 {
                            continue;
                        }
                        let q = y as usize * nx + x as usize;
                        if !cand[q] {
                            continue;
                        }
                        let step = if di != 0 && dj != 0 { std::f64::consts::SQRT_2 } else { 1.0 } * g;
                        let nc = cost[k] + step * 0.5 * (w(k) + w(q));
                        if nc < cost[q] {
                            cost[q] = nc;
                            from[q] = k;
                            heap.push(Reverse((nc.to_bits(), q)));
                        }
                    }
                }
            }
            let mut path = vec![c];
            let mut k = c;
            while from[k] != usize::MAX && path.len() <= cand.len() {
                k = from[k];
                path.push(k);
            }
            path
        };
        // Only where there is room for a loop (the ends run out into the corners).
        let raw: Vec<f64> = path.iter().map(|&k| (d[k] - g).min(cap)).collect();
        let Some(first) = raw.iter().position(|v| *v >= 0.2 * lv.r) else { continue };
        let last = raw.iter().rposition(|v| *v >= 0.2 * lv.r).unwrap_or(first);
        let path = &path[first..=last];
        // After the first piece only branches worth a line of loops (a corner left over is
        // taken by the pass along the walls).
        if _piece > 0 && (path.len() as f64) * g < 2.0 * lv.r {
            for &k in path {
                covered[k] = true;
            }
            continue;
        }
        let room = &raw[first..=last];
        // Cover what the loops reach (and a cell more), so the next piece takes the rest.
        for (pi, &pk) in path.iter().enumerate() {
            let reach = room[pi].max(0.0) + g;
            let (ci, cj) = ((pk % nx) as i64, (pk / nx) as i64);
            let n = (reach / g).ceil() as i64;
            for di in -n..=n {
                for dj in -n..=n {
                    let (a, bb) = (ci + di, cj + dj);
                    if a < 0 || bb < 0 || a >= nx as i64 || bb >= ny as i64 {
                        continue;
                    }
                    if ((di * di + dj * dj) as f64).sqrt() * g <= reach {
                        covered[bb as usize * nx + a as usize] = true;
                    }
                }
            }
        }
        // In with the helix where the line is widest, from there loops to the one end; then back
        // over the cleared middle and loops to the other end.
        let room_at = |p: [f64; 2]| -> f64 {
            let ix = ((p[0] - gr.x0) / g).round();
            let iy = ((p[1] - gr.y0) / g).round();
            if ix < 0.0 || iy < 0.0 || ix >= nx as f64 || iy >= ny as f64 {
                return 0.0;
            }
            let k = iy as usize * nx + ix as usize;
            if !inside[k] {
                return 0.0;
            }
            // The distance at the nearest node, less the way to it and a cell.
            (d[k] - 1.75 * g).min(cap).max(0.0)
        };
        let widest = room.iter().copied().fold(0.0, f64::max);
        let mid = room.iter().position(|v| *v >= 0.95 * widest).unwrap_or(0);
        let all: Vec<[f64; 2]> = path.iter().map(|&k| gr.xy(k)).collect();
        let simple = |pts: &[[f64; 2]]| -> Vec<[f64; 2]> {
            if pts.len() <= 2 {
                return pts.to_vec();
            }
            let mut keep = vec![false; pts.len()];
            keep[0] = true;
            keep[pts.len() - 1] = true;
            dp(pts, 0, pts.len() - 1, tol.max(0.5 * g), &mut keep);
            (0..pts.len()).filter(|&i| keep[i]).map(|i| pts[i]).collect()
        };
        let forward = simple(&all[mid..]);
        let back: Vec<[f64; 2]> = all[..=mid].iter().rev().copied().collect();
        let back = simple(&back);
        let start = all[mid];
        let bore = room[mid].max(0.0).min(0.5 * lv.r);
        helix(lv, start, room[mid].max(0.0), z_prev, z)?;
        let hop = (z_prev + 0.2).min(lv.safe);
        for (n, line) in [forward, back].into_iter().enumerate() {
            let len: f64 = line.windows(2).map(|w| d2(w[0], w[1]).sqrt()).sum();
            if line.len() < 2 || len < g {
                continue;
            }
            // Point and direction at the length u along the line.
            let at = |u: f64| -> ([f64; 2], [f64; 2]) {
                let mut left = u;
                let last = line.len() - 2;
                for (i, w) in line.windows(2).enumerate() {
                    let l = d2(w[0], w[1]).sqrt();
                    if left <= l || i == last {
                        let k = if l > 1e-12 { (left / l).clamp(0.0, 1.0) } else { 0.0 };
                        let p = [w[0][0] + k * (w[1][0] - w[0][0]), w[0][1] + k * (w[1][1] - w[0][1])];
                        let dir = if l > 1e-12 { [(w[1][0] - w[0][0]) / l, (w[1][1] - w[0][1]) / l] } else { [1.0, 0.0] };
                        return (p, dir);
                    }
                    left -= l;
                }
                (line[0], [1.0, 0.0])
            };
            // Loops: the first starts behind the start (cleared by the helix), each turn the
            // centre moves on by the side step and the loop grows by at most that much; one more
            // turn at the end.
            const N: usize = 24;
            let turns = (len / so).ceil() as usize + 1;
            let (_, dir0) = at(0.0);
            let a0 = dir0[1].atan2(dir0[0]) + std::f64::consts::PI;
            let sign = if lv.climb { 1.0 } else { -1.0 };
            let first_r = if n == 0 { bore } else { room_at(line[0]) };
            let loop_pt = |i: usize| -> [f64; 3] {
                let th = std::f64::consts::TAU * i as f64 / N as f64;
                let u = (so * i as f64 / N as f64).min(len);
                let (p, _) = at(u);
                let rt = room_at(p).min(first_r + so * i as f64 / N as f64);
                let a = a0 + sign * th;
                [p[0] + rt * a.cos(), p[1] + rt * a.sin(), z]
            };
            if n > 0 {
                // Over the cleared middle to the start of the second half.
                let q = loop_pt(0);
                // 23 (JAK 25.12.): flach nur, wo der gerade Weg frei ist – sonst oben drüber
                // (um eine Ecke herum streifte er das Teil).
                let from = [lv.pen.at[0], lv.pen.at[1]];
                let steps = ((d2(from, [q[0], q[1]]).sqrt() / (g * 0.5)).ceil() as usize).max(1);
                let clear = (0..=steps).all(|i| {
                    let k = i as f64 / steps as f64;
                    let (x, y) = (from[0] + k * (q[0] - from[0]), from[1] + k * (q[1] - from[1]));
                    let (ix, iy) = (((x - gr.x0) / g).round(), ((y - gr.y0) / g).round());
                    ix >= 0.0 && iy >= 0.0 && ix < nx as f64 && iy < ny as f64 && {
                        let k = iy as usize * nx + ix as usize;
                        inside[k] && d[k] >= 2.0 * g
                    }
                });
                if clear {
                    lv.pen.rapid([from[0], from[1], hop]);
                    lv.pen.rapid([q[0], q[1], hop]);
                } else {
                    lv.pen.reposition([q[0], q[1]], lv.safe, hop);
                }
                lv.pen.line(q, lv.pen.plunge);
            }
            for i in 0..=turns * N {
                lv.pen.line(loop_pt(i), lv.pen.feed);
            }
        }
        lv.pen.rapid([lv.pen.at[0], lv.pen.at[1], lv.safe]);
    }
    Ok(())
}

/// Down at the ramp angle from `z_from` to `z` along an open path, back and forth, ending at
/// its start at `z`.
fn ramp_open(pen: &mut Pen, pts: &[[f64; 2]], z_from: f64, z: f64, angle: f64) {
    let slope = angle.clamp(0.5, 45.0).to_radians().tan();
    pen.rapid([pts[0][0], pts[0][1], z_from]);
    let mut zc = z_from;
    // Indices forth and back: 0 1 … n-1 … 1 0 1 …
    let n = pts.len();
    let mut i = 0usize;
    let mut fwd = true;
    let mut guard = 0;
    while zc > z + 1e-9 && guard < 100_000 && n > 1 {
        let j = if fwd { i + 1 } else { i - 1 };
        let l = d2(pts[i], pts[j]).sqrt();
        zc = (zc - l * slope).max(z);
        pen.line([pts[j][0], pts[j][1], zc], pen.feed);
        i = j;
        if i == n - 1 {
            fwd = false;
        } else if i == 0 {
            fwd = true;
        }
        guard += 1;
    }
    // Back to the start at z.
    while i > 0 {
        i -= 1;
        pen.line([pts[i][0], pts[i][1], z], pen.feed);
    }
}

fn post_order(children: &[Vec<Vec<usize>>], k: usize, comp: usize, out: &mut Vec<(usize, usize)>) {
    if let Some(ch) = children.get(k).and_then(|c| c.get(comp)) {
        for &c in ch {
            post_order(children, k + 1, c, out);
        }
    }
    out.push((k, comp));
}

/// The straight way a–b stays where the tool may be (distance field > 0).
fn straight_ok(gr: &Grid, d: &[f64], a: [f64; 2], b: [f64; 2]) -> bool {
    let n = ((d2(a, b).sqrt() / (gr.g * 0.5)).ceil() as usize).max(1);
    (0..=n).all(|i| {
        let t = i as f64 / n as f64;
        let p = [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
        let ix = ((p[0] - gr.x0) / gr.g).round();
        let iy = ((p[1] - gr.y0) / gr.g).round();
        if ix < 0.0 || iy < 0.0 || ix >= gr.nx as f64 || iy >= gr.ny as f64 {
            return false;
        }
        d[iy as usize * gr.nx + ix as usize] > 0.0
    })
}

fn cut_ring(pen: &mut Pen, ring: &[[f64; 2]], z: f64) {
    for p in ring.iter().skip(1).chain(std::iter::once(&ring[0])) {
        pen.line([p[0], p[1], z], pen.feed);
    }
}

/// Down along the ring at the ramp angle from `z_from` to `z`, then once round at `z`.
fn ramp_ring(pen: &mut Pen, ring: &[[f64; 2]], z_from: f64, z: f64, angle: f64) -> Result<(), String> {
    let slope = angle.clamp(0.5, 45.0).to_radians().tan();
    let n = ring.len();
    pen.rapid([ring[0][0], ring[0][1], z_from]);
    let mut zc = z_from;
    let mut i = 0usize;
    let mut guard = 0usize;
    while zc > z + 1e-9 {
        let (a, b) = (ring[i % n], ring[(i + 1) % n]);
        let l = d2(a, b).sqrt();
        zc = (zc - l * slope).max(z);
        pen.line([b[0], b[1], zc], pen.feed);
        i += 1;
        guard += 1;
        if guard > 200_000 {
            return Err("Rampe zu lang (Rampenwinkel größer wählen)".into());
        }
    }
    // Once round at z from here.
    let k = i % n;
    for s in 1..=n {
        let p = ring[(k + s) % n];
        pen.line([p[0], p[1], z], pen.feed);
    }
    Ok(())
}

/// Helix down at `c` (room `room` mm for the tool centre round it) from `z_from` to `z`.
fn helix(lv: &mut RoughLevel, c: [f64; 2], room: f64, z_from: f64, z: f64) -> Result<(), String> {
    let rr = room.min(0.5 * lv.r);
    let start_z = z_from + 0.5;
    if rr < 0.05 {
        lv.pen.reposition(c, lv.safe, start_z);
        lv.pen.line([c[0], c[1], z], lv.pen.plunge);
        *lv.plunged = true;
        return Ok(());
    }
    let s = [c[0] + rr, c[1]];
    lv.pen.reposition(s, lv.safe, start_z);
    let per_turn = std::f64::consts::TAU * rr * lv.ramp.clamp(0.5, 45.0).to_radians().tan();
    let turns = ((start_z - z) / per_turn).ceil().max(1.0) as usize;
    if turns > 2000 {
        return Err("Helix bräuchte über 2000 Umdrehungen (Rampenwinkel größer wählen)".into());
    }
    let cw = lv.climb;
    let dz = (start_z - z) / (2 * turns) as f64;
    let mut zc = start_z;
    let o = [c[0] - rr, c[1]];
    for _ in 0..turns {
        zc -= dz;
        lv.pen.arc([o[0], o[1], zc], c, cw, lv.pen.feed);
        zc -= dz;
        lv.pen.arc([s[0], s[1], zc.max(z)], c, cw, lv.pen.feed);
    }
    // Once round at z.
    lv.pen.arc([o[0], o[1], z], c, cw, lv.pen.feed);
    lv.pen.arc([s[0], s[1], z], c, cw, lv.pen.feed);
    Ok(())
}

/// Parallel: lines across the part, the tool riding on the model.
pub fn parallel(su: &Setup, tool: &Tool, p: &Parallel3DParams, mesh: &TriMesh, feed: f64, plunge: f64, stepover: f64, lim: Option<&Limits>) -> Result<Out, String> {
    const W: &str = "Parallel";
    if mesh.is_empty() {
        return Err(format!("{W}: im Setup ist kein Modell (3D braucht das Modell)"));
    }
    let c = cutter(tool)?;
    let so = p.stepover.unwrap_or(stepover);
    if !(so >= 0.01 && so <= 2.0 * c.radius) {
        return Err(format!("{W}: Zustellung zwischen 0,01 mm und dem Werkzeugdurchmesser"));
    }
    if p.stock_to_leave < 0.0 {
        return Err(format!("{W}: Aufmaß darf nicht negativ sein"));
    }
    let bottom = p.bottom.unwrap_or(mesh.min[2]);
    let top = p.top.unwrap_or(su.stock.top());
    let tol = p.tolerance.clamp(0.001, 1.0);
    let cut = c.grown(p.stock_to_leave);
    let lift = p.stock_to_leave;
    let (lo, hi) = if p.silhouette { ([mesh.min[0], mesh.min[1]], [mesh.max[0], mesh.max[1]]) } else { ([su.stock.min[0], su.stock.min[1]], [su.stock.max[0], su.stock.max[1]]) };
    // 23 (JAK 24.12.: Streifen am Rand): „Werkzeug außen“ darf über das Rohteil hinaus – vorher
    // hörte die Fräsermitte am Rohteilrand auf und ein flacher Fräser ließ dort Stufen stehen.
    let over = if p.silhouette { 0.0 } else { beyond(lim, c.radius) };
    let (slo, shi) = (lo, hi);
    let (lo, hi) = ([lo[0] - over, lo[1] - over], [hi[0] + over, hi[1] + over]);
    let only_part = part_only(lim);
    let in_stock = |q: [f64; 2]| q[0] >= slo[0] - 1e-9 && q[0] <= shi[0] + 1e-9 && q[1] >= slo[1] - 1e-9 && q[1] <= shi[1] + 1e-9;
    let a = p.angle.to_radians();
    let (dv, nv) = ([a.cos(), a.sin()], [-a.sin(), a.cos()]);
    let corners = [[lo[0], lo[1]], [hi[0], lo[1]], [hi[0], hi[1]], [lo[0], hi[1]]];
    let proj = |p: [f64; 2], v: [f64; 2]| p[0] * v[0] + p[1] * v[1];
    let (n0, n1) = corners.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), q| (a.min(proj(*q, nv)), b.max(proj(*q, nv))));
    let (s0, s1) = corners.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), q| (a.min(proj(*q, dv)), b.max(proj(*q, dv))));
    let step = (c.radius / 4.0).clamp(0.05, 0.5);
    let lines = ((n1 - n0) / so).ceil() as usize + 1;
    if lines > 20_000 {
        return Err(format!("{W}: über 20000 Bahnen – Zustellung größer wählen"));
    }
    let mut buf = Vec::new();
    let mut runs: Vec<Vec<P3>> = Vec::new();
    let samples = ((s1 - s0) / step).ceil() as usize + 1;
    let at = |li: usize, si: usize| -> [f64; 2] {
        let off = (n0 + li as f64 * so).min(n1);
        let s = (s0 + si as f64 * step).min(s1);
        [dv[0] * s + nv[0] * off, dv[1] * s + nv[1] * off]
    };
    // Höhen aller Linien (None: außerhalb, über der Oberen Höhe).
    let mut rows: Vec<Vec<Option<f64>>> = Vec::with_capacity(lines);
    for li in 0..lines {
        let mut row = Vec::with_capacity(samples);
        for si in 0..samples {
            let q = at(li, si);
            let in_box = q[0] >= lo[0] - 1e-9 && q[0] <= hi[0] + 1e-9 && q[1] >= lo[1] - 1e-9 && q[1] <= hi[1] + 1e-9;
            let ok = in_box && (!p.silhouette || mesh.covers(q[0], q[1]));
            // Neben dem Rohteil nur, wo das Werkzeug das Teil noch berührt (kein Eintauchen daneben).
            // 23 (JAK 25.12.): „Silhouette“ fräst das Teil, nicht das Rohteil daneben bis zur Endhöhe.
            let z = if ok { riding(mesh, cut, q, &mut buf).map(|t| (t + lift).max(bottom)).or_else(|| (!only_part && in_stock(q)).then_some(bottom)) } else { None }.filter(|z| *z <= top + 1e-9);
            row.push(z);
        }
        rows.push(row);
    }
    // 22 (JAK 24.12.): ganz eben = gleiche Höhe wie die Nachbarn auf der Linie und auf den
    // Linien daneben. Längere ebene Stücke (ab 2 × Ø, mind. 5 mm) fällt weg, je ein Punkt
    // Überlappung bleibt; kürzere werden durchfahren (ein Rückzug kostete mehr).
    let flat = |li: usize, si: usize| -> bool {
        let Some(z) = rows[li][si] else { return false };
        let mut nb = [None; 4];
        if si > 0 {
            nb[0] = rows[li][si - 1];
        }
        if si + 1 < samples {
            nb[1] = rows[li][si + 1];
        }
        if li > 0 {
            nb[2] = rows[li - 1][si];
        }
        if li + 1 < lines {
            nb[3] = rows[li + 1][si];
        }
        nb.iter().flatten().all(|v| (v - z).abs() < 1e-3)
    };
    let min_gap = ((2.0 * tool.diameter).max(5.0) / step).ceil() as usize;
    let mut skipped = 0.0f64;
    for li in 0..lines {
        let mut run: Vec<P3> = Vec::new();
        let flush = |run: &mut Vec<P3>, runs: &mut Vec<Vec<P3>>| {
            if run.len() >= 2 {
                runs.push(simplify_open3(run, tol));
            }
            run.clear();
        };
        // Welche Punkte wegfallen: lange ebene Stücke (ohne ihre beiden Enden).
        let mut drop_pt = vec![false; samples];
        if p.skip_flat {
            let mut si = 0;
            while si < samples {
                if !flat(li, si) {
                    si += 1;
                    continue;
                }
                let start = si;
                while si < samples && flat(li, si) {
                    si += 1;
                }
                if si - start >= min_gap {
                    for d in drop_pt.iter_mut().take(si - 1).skip(start + 1) {
                        *d = true;
                    }
                    skipped += (si - start) as f64 * step * so;
                }
            }
        }
        for si in 0..samples {
            let Some(z) = rows[li][si].filter(|_| !drop_pt[si]) else {
                flush(&mut run, &mut runs);
                continue;
            };
            let q = at(li, si);
            let here = [q[0], q[1], z];
            if let Some(&prev) = run.last() {
                refine(mesh, cut, lift, bottom, prev, here, tol, 0, &mut run, &mut buf);
            }
            run.push(here);
        }
        flush(&mut run, &mut runs);
    }
    let mut warnings = Vec::new();
    if skipped >= 1.0 {
        warnings.push(format!("ebene Flächen (ca. {:.0} cm²) weggelassen – die mit 3D ▾ → Flach schlichten (oder Häkchen „Ebene Flächen weglassen“ aus)", skipped / 100.0));
    }
    // 17: Bearbeitungsgrenze, Neigung, Flächen meiden.
    let act = limits(W, lim, mesh, su, c, cut)?;
    if let Some(a) = &act {
        runs = a.clip_runs(runs, step);
    }
    // Zigzag ordering: reverse every other run whose line index is odd (by direction of travel).
    let mut ordered: Vec<Vec<P3>> = Vec::new();
    let mut last_off: Option<f64> = None;
    let mut flip = false;
    for r in runs {
        let off = proj([r[0][0], r[0][1]], nv);
        if last_off.is_some_and(|o| (o - off).abs() > 1e-6) {
            flip = !flip;
        }
        last_off = Some(off);
        let mut r = r;
        if p.both_ways && flip {
            r.reverse();
        }
        ordered.push(r);
    }
    if p.both_ways {
        // Within a reversed line the runs come in reverse order too.
        let mut i = 0;
        while i < ordered.len() {
            let off = proj([ordered[i][0][0], ordered[i][0][1]], nv);
            let mut j = i + 1;
            while j < ordered.len() && (proj([ordered[j][0][0], ordered[j][0][1]], nv) - off).abs() < 1e-6 {
                j += 1;
            }
            if j - i > 1 && ordered[i].len() >= 2 {
                let dir = proj([ordered[i][1][0], ordered[i][1][1]], dv) - proj([ordered[i][0][0], ordered[i][0][1]], dv);
                if dir < 0.0 {
                    ordered[i..j].reverse();
                }
            }
            i = j;
        }
    }
    if ordered.is_empty() {
        if skipped >= 1.0 {
            return Err(format!("{W}: keine Bahn – hier ist alles eben. Dafür 3D ▾ → Flach nehmen (oder Häkchen „Ebene Flächen weglassen“ aus)"));
        }
        return Err(format!("{W}: keine Bahn – das Modell liegt nicht unter dem Bereich"));
    }
    let tp = follow_runs(su, &ordered, mesh, cut, lift, bottom, tol, so, step, feed, plunge, p.both_ways, act.as_ref());
    Ok(Out { toolpath: tp, warnings })
}

/// The runs one after the other: linked along the model when the next starts close by (`link`),
/// else up, over and down.
#[allow(clippy::too_many_arguments)]
fn follow_runs(su: &Setup, ordered: &[Vec<P3>], mesh: &TriMesh, cut: Cutter, lift: f64, bottom: f64, tol: f64, so: f64, step: f64, feed: f64, plunge: f64, link_ok: bool, act: Option<&Active>) -> Toolpath {
    follow_runs_with(su, ordered, mesh, cut, lift, bottom, tol, so, step, feed, plunge, link_ok, act, false)
}

/// [`follow_runs`]; `low`: 22 (JAK 24.12., HSC-Kontur/Hohlkehle: weniger Rückzüge) – zum
/// nächsten Stück nur so hoch wie nötig (1 mm Abstand ringsum zum Modell unter der geraden
/// Strecke, höchstens Rückzugshöhe) statt immer auf die Rückzugshöhe; was vom Schruppen noch
/// steht, prüft danach die Verbindungsprüfung (fährt dort höher).
#[allow(clippy::too_many_arguments)]
fn follow_runs_with(su: &Setup, ordered: &[Vec<P3>], mesh: &TriMesh, cut: Cutter, lift: f64, bottom: f64, tol: f64, so: f64, step: f64, feed: f64, plunge: f64, link_ok: bool, act: Option<&Active>, low: bool) -> Toolpath {
    let mut buf = Vec::new();
    let mut pen = Pen { tp: Toolpath::default(), at: [ordered[0][0][0], ordered[0][0][1], su.clearance], feed, plunge };
    pen.rapid(pen.at);
    for (i, run) in ordered.iter().enumerate() {
        let s = run[0];
        let near = i > 0 && link_ok && d2([pen.at[0], pen.at[1]], [s[0], s[1]]).sqrt() <= so * 1.5 + step;
        // Along the model to the next line – 17: not over what the limits left out (a steep
        // wall, a face to avoid, outside the boundary).
        let link = near.then(|| {
            let a = pen.at;
            let n = ((d2([a[0], a[1]], [s[0], s[1]]).sqrt() / step).ceil() as usize).max(1);
            let mut link = vec![a];
            // 23: nie tiefer als die beiden Enden – neben dem Teil und über Löchern tauchte die
            // Verbindung sonst bis auf die Endhöhe ab.
            let bottom = bottom.max(a[2].min(s[2]));
            for k in 1..=n {
                let t = k as f64 / n as f64;
                let q = [a[0] + t * (s[0] - a[0]), a[1] + t * (s[1] - a[1])];
                let z = if k == n { s[2] } else { mesh.drop_with(cut, q[0], q[1], &mut buf).map_or(bottom, |t| (t + lift).max(bottom)) };
                let here = [q[0], q[1], z];
                let prev = link[link.len() - 1];
                refine(mesh, cut, lift, bottom, prev, here, tol, 0, &mut link, &mut buf);
                link.push(here);
            }
            link
        });
        let link = link.filter(|l| act.is_none_or(|a| l.iter().all(|q| a.ok(*q, &mut buf))));
        if let Some(link) = link {
            for q in link.iter().skip(1) {
                pen.line(*q, feed);
            }
        } else if low && i > 0 {
            let a = pen.at;
            let l = d2([a[0], a[1]], [s[0], s[1]]).sqrt();
            let n = ((l / step.max(0.2)).ceil() as usize).max(1);
            // Mit 1 mm Abstand ringsum (das Aufmaß vom Schruppen steht noch an den Wänden).
            let wide = cut.grown(1.0);
            let mut high = a[2].max(s[2]);
            for k in 0..=n {
                let t = k as f64 / n as f64;
                let q = [a[0] + t * (s[0] - a[0]), a[1] + t * (s[1] - a[1])];
                if let Some(z) = mesh.drop_with(wide, q[0], q[1], &mut buf) {
                    high = high.max(z + lift);
                }
            }
            let z = (high + 1.0).min(su.retract);
            if z > a[2] + 1e-9 {
                pen.rapid([a[0], a[1], z]);
            }
            pen.rapid([s[0], s[1], z.max(pen.at[2])]);
            // Im Eilgang nur bis 1 mm über den Anfang und mit 1 mm Abstand ringsum zum Modell,
            // den Rest mit Eintauchvorschub.
            let side = mesh.drop_with(wide, s[0], s[1], &mut buf).map_or(f64::NEG_INFINITY, |t| t + lift);
            let above = (s[2] + 1.0).max(side).min(pen.at[2]);
            if above < pen.at[2] - 1e-9 {
                pen.rapid([s[0], s[1], above]);
            }
            pen.line(s, plunge);
        } else {
            pen.reposition([s[0], s[1]], su.retract, su.retract);
            pen.line(s, plunge);
        }
        for q in run.iter().skip(1) {
            pen.line(*q, feed);
        }
    }
    pen.rapid([pen.at[0], pen.at[1], su.clearance]);
    pen.tp
}

/// 8: `3D-Kontur`, `Spirale`, `Radial`.
pub fn surface(su: &Setup, tool: &Tool, p: &Surface3DParams, mesh: &TriMesh, feed: f64, plunge: f64, stepover: f64, lim: Option<&Limits>) -> Result<Out, String> {
    let w = p.pattern.label();
    if mesh.is_empty() {
        return Err(format!("{w}: im Setup ist kein Modell (3D braucht das Modell)"));
    }
    let c = cutter(tool)?;
    let so = p.stepover.unwrap_or(stepover);
    if !(so >= 0.01 && so <= 2.0 * c.radius.max(5.0)) {
        return Err(format!("{w}: Zustellung zwischen 0,01 mm und dem Werkzeugdurchmesser"));
    }
    if p.stock_to_leave < 0.0 {
        return Err(format!("{w}: Aufmaß darf nicht negativ sein"));
    }
    let bottom = p.bottom.unwrap_or(mesh.min[2]);
    let top = p.top.unwrap_or(su.stock.top());
    if !(bottom < top) {
        return Err(format!("{w}: Endhöhe muss unter der Oberen Höhe liegen"));
    }
    let tol = p.tolerance.clamp(0.001, 1.0);
    let cut = c.grown(p.stock_to_leave);
    let lift = p.stock_to_leave;
    // 17: Bearbeitungsgrenze, Neigung, Flächen meiden.
    let act = limits(w, lim, mesh, su, c, cut)?;
    let act = act.as_ref();
    match p.pattern {
        SurfacePattern::Contour => return waterlines(su, p, mesh, cut, lift, top, bottom, so, tol, feed, plunge, act),
        SurfacePattern::Scallop => return scallop(su, p, mesh, c, cut, lift, top, bottom, so, tol, feed, plunge, act),
        SurfacePattern::Pencil => return pencil(su, p, mesh, c, cut, lift, top, bottom, so, tol, feed, plunge, act),
        // 17 Teil 4: wird in `compute` aus 3D-Kontur und HSC-Kontur zusammengesetzt.
        SurfacePattern::SteepShallow | SurfacePattern::Corner => return Err(format!("{w}: wird aus 3D-Kontur und HSC-Kontur zusammengesetzt")),
        _ => {}
    }
    // Spirale / Radial: centre and reach.
    let mid = p.center.unwrap_or([(mesh.min[0] + mesh.max[0]) / 2.0, (mesh.min[1] + mesh.max[1]) / 2.0]);
    let reach = p.radius.unwrap_or_else(|| {
        [[mesh.min[0], mesh.min[1]], [mesh.max[0], mesh.min[1]], [mesh.max[0], mesh.max[1]], [mesh.min[0], mesh.max[1]]]
            .iter()
            .map(|q| d2(*q, mid).sqrt())
            .fold(0.0, f64::max)
    });
    if !(reach > so) {
        return Err(format!("{w}: Radius muss größer als die Zustellung sein"));
    }
    let step = (c.radius / 4.0).clamp(0.05, 0.5);
    let mut buf = Vec::new();
    let lo = [su.stock.min[0], su.stock.min[1]];
    let hi = [su.stock.max[0], su.stock.max[1]];
    // 23: „Werkzeug außen“ auch über den Rohteilrand (wie Parallel).
    let over = beyond(lim, c.radius);
    let reach = if p.radius.is_none() { reach + over } else { reach };
    // Sample a planar path into runs on the model (inside the stock box, not above the top).
    let only_part = part_only(lim);
    let mut on_model = |pts: &[[f64; 2]], runs: &mut Vec<Vec<P3>>| {
        let mut run: Vec<P3> = Vec::new();
        for q in pts {
            let inside = q[0] >= lo[0] - 1e-9 && q[0] <= hi[0] + 1e-9 && q[1] >= lo[1] - 1e-9 && q[1] <= hi[1] + 1e-9;
            let near = q[0] >= lo[0] - over - 1e-9 && q[0] <= hi[0] + over + 1e-9 && q[1] >= lo[1] - over - 1e-9 && q[1] <= hi[1] + over + 1e-9;
            let t = riding(mesh, cut, *q, &mut buf);
            let z = t.map_or(bottom, |t| (t + lift).max(bottom));
            if !(inside && !only_part || near && t.is_some()) || z > top + 1e-9 {
                if run.len() >= 2 {
                    runs.push(simplify_open3(&run, tol));
                }
                run.clear();
                continue;
            }
            let here = [q[0], q[1], z];
            if let Some(&prev) = run.last() {
                refine(mesh, cut, lift, bottom, prev, here, tol, 0, &mut run, &mut buf);
            }
            run.push(here);
        }
        if run.len() >= 2 {
            runs.push(simplify_open3(&run, tol));
        }
    };
    let mut runs: Vec<Vec<P3>> = Vec::new();
    match p.pattern {
        SurfacePattern::Spiral => {
            // Archimedean spiral r = so·θ/2π, points every `step` mm along it.
            let mut pts = vec![mid];
            let mut th: f64 = 0.0;
            let k = so / std::f64::consts::TAU;
            loop {
                let r = k * th;
                if r > reach {
                    break;
                }
                // dθ for an arc of `step`: ds = √(r² + k²) dθ.
                th += step / (r * r + k * k).sqrt();
                let r = k * th;
                pts.push([mid[0] + r * th.cos(), mid[1] + r * th.sin()]);
                if pts.len() > 3_000_000 {
                    return Err(format!("{w}: zu viele Punkte – Zustellung größer wählen"));
                }
            }
            on_model(&pts, &mut runs);
        }
        SurfacePattern::Radial => {
            let n = ((std::f64::consts::TAU * reach / so).ceil() as usize).max(3);
            if n > 50_000 {
                return Err(format!("{w}: über 50000 Speichen – Zustellung größer wählen"));
            }
            let inner = so.min(reach * 0.5);
            let m = (((reach - inner) / step).ceil() as usize).max(1);
            for i in 0..n {
                let a = std::f64::consts::TAU * i as f64 / n as f64;
                let mut pts: Vec<[f64; 2]> = (0..=m)
                    .map(|k| {
                        let r = inner + (reach - inner) * k as f64 / m as f64;
                        [mid[0] + r * a.cos(), mid[1] + r * a.sin()]
                    })
                    .collect();
                // Out and in by turns.
                if i % 2 == 1 {
                    pts.reverse();
                }
                on_model(&pts, &mut runs);
            }
        }
        SurfacePattern::Contour | SurfacePattern::Scallop | SurfacePattern::Pencil | SurfacePattern::SteepShallow | SurfacePattern::Corner => unreachable!(),
    }
    if let Some(a) = act {
        runs = a.clip_runs(runs, step);
    }
    if runs.is_empty() {
        return Err(format!("{w}: keine Bahn – das Modell liegt nicht unter dem Bereich"));
    }
    let tp = follow_runs(su, &runs, mesh, cut, lift, bottom, tol, so, step, feed, plunge, true, act);
    Ok(Out { toolpath: tp, warnings: Vec::new() })
}

/// 8: 3D-Kontur: in each Z level (every `so` from the top down) the tool goes round the walls
/// it may just touch – the edge of where its centre may be at that Z. Loops along the outside
/// of the area looked at (not a wall) are left out; with `min_slope` only the steep parts.
#[allow(clippy::too_many_arguments)]
fn waterlines(su: &Setup, p: &Surface3DParams, mesh: &TriMesh, cut: Cutter, lift: f64, top: f64, bottom: f64, so: f64, tol: f64, feed: f64, plunge: f64, act: Option<&Active>) -> Result<Out, String> {
    let r = cut.radius;
    let g = (r / 8.0).clamp(0.1, 0.5).min(tol.max(0.1) * 5.0).max(0.1);
    let e = r + 2.0 * g;
    let lo = [su.stock.min[0] - e, su.stock.min[1] - e];
    let hi = [su.stock.max[0] + e, su.stock.max[1] + e];
    let grid = Grid::new(mesh, cut, lift, lo, hi, g)?;
    let (nx, ny) = (grid.nx, grid.ny);
    let steep = p.min_slope.clamp(0.0, 89.0).to_radians().tan();
    // Slope of the tip surface at a node (central differences).
    let slope = |k: usize| -> f64 {
        let (i, j) = (k % nx, k / nx);
        if i == 0 || j == 0 || i + 1 >= nx || j + 1 >= ny {
            return f64::INFINITY;
        }
        let z = |q: usize| grid.z[q];
        let (a, b, c2, d) = (z(k - 1), z(k + 1), z(k - nx), z(k + nx));
        if ![a, b, c2, d].iter().all(|v| v.is_finite()) {
            return f64::INFINITY;
        }
        ((b - a) / (2.0 * g)).hypot((d - c2) / (2.0 * g))
    };
    let mut zs = Vec::new();
    let mut z = top - so;
    while z > bottom + 1e-6 {
        zs.push(z);
        z -= so;
    }
    zs.push(bottom);
    let mut pen = Pen { tp: Toolpath::default(), at: [0.0, 0.0, su.clearance], feed, plunge };
    let mut any = false;
    // 22: genaue Prüfung für Ecken (Grenze ohne Rest, Drop-Cutter gemerkt wie beim Schruppen).
    let wl_lim = |q: [f64; 2]| -> bool { q[0] >= lo[0] && q[0] <= hi[0] && q[1] >= lo[1] && q[1] <= hi[1] && act.is_none_or(|a| a.bound_ok(q[0], q[1])) };
    let wl_seen: std::sync::Mutex<std::collections::HashMap<(u64, u64), Option<f64>>> = Default::default();
    let wl_hit = |q: [f64; 2], z: f64| -> bool {
        let key = (q[0].to_bits(), q[1].to_bits());
        let known = wl_seen.lock().ok().and_then(|m| m.get(&key).copied());
        let t = known.unwrap_or_else(|| {
            let mut buf = Vec::new();
            let t = mesh.drop_with(cut, q[0], q[1], &mut buf);
            if let Ok(mut m) = wl_seen.lock() {
                m.insert(key, t);
            }
            t
        });
        t.is_none_or(|t| t + lift <= z + 1e-9)
    };
    let wl_exact = Exact { lim: &wl_lim, hit: &wl_hit };
    for &z in &zs {
        let allowed: Vec<bool> = grid.z.iter().zip(&grid.inside).map(|(t, i)| *i && *t <= z + 1e-9).collect();
        if !allowed.iter().any(|a| *a) {
            continue;
        }
        // 20: der Rand genau (vorher eine Rasterweite innen, in Stufen). Bei der Restbearbeitung
        // (Ecken) wie bisher: dort entscheidet die Restkarte je Punkt, und genau an der Wand
        // wechselt sie ständig (aus 30 Stücken würden 160) – noch nicht umgestellt.
        let exact = !act.is_some_and(|a| a.has_rest());
        let found = if exact {
            exact_loops(&grid, &allowed, mesh, cut, lift, &|t| t <= z + 1e-9)
        } else {
            let d = distance(&allowed, nx, ny, g);
            iso_loops(&d, nx, ny, grid.x0, grid.y0, g, g * 0.999)
        };
        for l in found {
            // Along the edge of the area looked at: not a wall of the model.
            let border = l.pts.iter().any(|q| q[0] < lo[0] + 1.5 * g || q[1] < lo[1] + 1.5 * g || q[0] > hi[0] - 1.5 * g || q[1] > hi[1] - 1.5 * g);
            if border {
                continue;
            }
            let mut pts = simplify_closed(&l.pts, tol.max(g * 0.05));
            if pts.len() < 3 || area(&pts).abs() < 1e-6 {
                continue;
            }
            if exact {
                keep_out(&mut pts, mesh, cut, lift, &|t| t <= z + 1e-9);
            }
            if !p.climb {
                pts.reverse();
            }
            // Only the steep pieces: split where the wall is flatter than `min_slope`. The wall
            // is outwards from the loop (the area the tool may not enter): look one cell out.
            let wall_steep = |q: [f64; 2]| -> bool {
                if steep <= 0.0 {
                    return true;
                }
                // 22: die steilste Stelle draußen (vorher die höchste – beim Schaftfräser ist die
                // Fläche seiner Spitze eine Stufe, oben eben: dort Neigung 0, die Wand fiel weg).
                let (ci, cj) = (((q[0] - grid.x0) / g).round() as i64, ((q[1] - grid.y0) / g).round() as i64);
                let mut most = f64::NEG_INFINITY;
                for dj in -2..=2 {
                    for di in -2..=2 {
                        let (i, j) = (ci + di, cj + dj);
                        if i < 0 || j < 0 || i >= nx as i64 || j >= ny as i64 {
                            continue;
                        }
                        let k = j as usize * nx + i as usize;
                        if !allowed[k] && grid.z[k].is_finite() {
                            most = most.max(slope(k));
                        }
                    }
                }
                most >= steep
            };
            let n = pts.len();
            let keep: Vec<bool> = pts.iter().map(|q| wall_steep(*q)).collect();
            let mut runs: Vec<Vec<P3>> = Vec::new();
            if keep.iter().all(|k| *k) {
                let mut ring: Vec<P3> = pts.iter().map(|q| [q[0], q[1], z]).collect();
                ring.push(ring[0]);
                runs.push(ring);
            } else if let Some(s0) = (0..n).find(|i| !keep[*i]) {
                let mut cur: Vec<P3> = Vec::new();
                for k in 1..=n {
                    let i = (s0 + k) % n;
                    if keep[i] {
                        cur.push([pts[i][0], pts[i][1], z]);
                    } else if cur.len() >= 2 {
                        runs.push(std::mem::take(&mut cur));
                    } else {
                        cur.clear();
                    }
                }
                if cur.len() >= 2 {
                    runs.push(cur);
                }
            }
            let runs = match act {
                Some(a) => a.clip_runs(runs, g.max(0.2)),
                None => runs,
            };
            // 22 (JAK 24.12.: Ecken genau): bei Ecken lag die Bahn im Raster (bis eine
            // Rasterweite vor der Wand). Erst auf den Rest zuschneiden (am Raster – genau an der
            // Wand wechselt die Restkarte ständig), dann jedes Stück genau an die Wand schieben.
            let runs: Vec<Vec<P3>> = if exact {
                runs
            } else {
                runs.into_iter()
                    .map(|run| {
                        let mut xy: Vec<[f64; 2]> = run.iter().map(|q| [q[0], q[1]]).collect();
                        // Erlaubte Seite rechts (bei Gegenlauf umgedreht).
                        if !p.climb {
                            xy.reverse();
                        }
                        let mut s = snap_path(&xy, false, 2.0 * g, tol.max(g * 0.05), wl_exact, z);
                        if !p.climb {
                            s.reverse();
                        }
                        s.into_iter().map(|q| [q[0], q[1], z]).collect()
                    })
                    .collect()
            };
            for run in runs {
                any = true;
                let s = run[0];
                pen.reposition([s[0], s[1]], su.retract, (z + 1.0).min(su.retract));
                pen.line(s, plunge);
                for q in run.iter().skip(1) {
                    pen.line(*q, feed);
                }
            }
        }
    }
    if !any {
        return Err("3D-Kontur: keine Wand zwischen Oberer Höhe und Endhöhe (oder alle flacher als der Neigungswinkel)".into());
    }
    pen.rapid([pen.at[0], pen.at[1], su.clearance]);
    Ok(Out { toolpath: pen.tp, warnings: Vec::new() })
}

/// 25: how far apart (mm) a straight piece is checked against the model. With only the quarter
/// points a 13 mm piece over a stepped flank cut 0,46 mm into the part between two of them.
const LOOK: f64 = 0.1;

/// Into how many parts a piece of length `len` is divided to look at it, at least `least`.
fn looks(len: f64, least: usize) -> usize {
    ((len / LOOK).ceil() as usize).clamp(least, 1000)
}

/// Inserts points between `a` and `b` (not included) until the straight move between them no
/// longer dips into the model by more than `tol` (steep walls between two samples).
#[allow(clippy::too_many_arguments)]
fn refine(mesh: &TriMesh, cut: Cutter, lift: f64, bottom: f64, a: P3, b: P3, tol: f64, depth: u32, out: &mut Vec<P3>, buf: &mut Vec<u32>) {
    let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
    if depth > 16 || len < 0.002 {
        return;
    }
    // The middle and the quarter points, and on a longer piece every [`LOOK`] mm: a bump may sit
    // between them.
    let n = looks(len, 4);
    let mut worst: Option<([f64; 2], f64, f64)> = None;
    for k in 1..n {
        let t = k as f64 / n as f64;
        let q = [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
        let z = mesh.drop_with(cut, q[0], q[1], buf).map_or(bottom, |t| (t + lift).max(bottom));
        let over = z - (a[2] + t * (b[2] - a[2]));
        if over > tol && worst.is_none_or(|w| over > w.2) {
            worst = Some((q, z, over));
        }
    }
    // 8: a steep piece (a cliff between the two points) is always split: the cliff may lie
    // between the points looked at, where none of them sees it.
    let dz = (b[2] - a[2]).abs();
    let cliff = dz > tol && dz > 2.0 * len;
    let (m, zm) = match worst {
        Some((q, z, _)) if !cliff => (q, z),
        None if !cliff => return,
        _ => {
            let m = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
            (m, mesh.drop_with(cut, m[0], m[1], buf).map_or(bottom, |t| (t + lift).max(bottom)))
        }
    };
    let mid = [m[0], m[1], zm];
    refine(mesh, cut, lift, bottom, a, mid, tol, depth + 1, out, buf);
    out.push(mid);
    refine(mesh, cut, lift, bottom, mid, b, tol, depth + 1, out, buf);
}

/// Flach: the flat floors, each at its Z.
/// 19: `rest` (Restmaterial vor dieser Bearbeitung) – Horizontal fährt mit Rampe ein und meldet
/// Material über der Fläche.
#[allow(clippy::too_many_arguments)]
pub fn flat(su: &Setup, tool: &Tool, p: &Flat3DParams, mesh: &TriMesh, feed: f64, plunge: f64, stepover: f64, lim: Option<&Limits>, rest: Option<&crate::linking::Rest>) -> Result<Out, String> {
    #[allow(non_snake_case)]
    let W: &str = if p.horizontal { "Horizontal" } else { "Flach" };
    if p.horizontal && !(1..=50).contains(&p.passes) {
        return Err(format!("{W}: 1 bis 50 Durchgänge"));
    }
    if p.horizontal && p.passes > 1 && !(p.pass_step >= 0.01 && p.pass_step <= 50.0) {
        return Err(format!("{W}: Abstand der Durchgänge 0,01 bis 50 mm"));
    }
    if mesh.is_empty() {
        return Err(format!("{W}: im Setup ist kein Modell (3D braucht das Modell)"));
    }
    let c = cutter(tool)?;
    let so = p.stepover.unwrap_or(stepover);
    if !(so >= 0.01 && so <= 2.0 * c.radius) {
        return Err(format!("{W}: Zustellung zwischen 0,01 mm und dem Werkzeugdurchmesser"));
    }
    if p.stock_radial < 0.0 || p.stock_axial < 0.0 {
        return Err(format!("{W}: Aufmaß darf nicht negativ sein"));
    }
    let top = p.top.unwrap_or(su.stock.top());
    let bottom = p.bottom.unwrap_or(mesh.min[2]);
    let tol = p.tolerance.clamp(0.001, 1.0);
    let g = (c.radius / 8.0).clamp(0.1, 0.5).min(so / 2.0).max(0.05);
    let grow = p.stock_radial + g / 2.0;
    let cut = c.grown(grow);
    // Sideways the grown cutter keeps the radial stock (+ half a cell), upwards the axial.
    let lift = p.stock_axial;
    let lo = [su.stock.min[0], su.stock.min[1]];
    let hi = [su.stock.max[0], su.stock.max[1]];
    let mut grid = Grid::new(mesh, cut, lift, lo, hi, g)?;
    // 17: Bearbeitungsgrenze.
    if let Some(a) = limits(W, lim, mesh, su, c, cut)? {
        grid.restrict(|x, y| a.xy_ok(x, y));
    }
    let levels: Vec<f64> = mesh.flat_levels().into_iter().map(|l| l + p.stock_axial).filter(|z| *z >= bottom - 1e-6 && *z <= top + 1e-6).collect();
    if levels.is_empty() {
        return Err(format!("{W}: keine flache Fläche zwischen Oberer Höhe und Endhöhe"));
    }
    let band = tol.max(0.02);
    let mut pen = Pen { tp: Toolpath::default(), at: [lo[0], lo[1], su.clearance], feed, plunge };
    pen.rapid(pen.at);
    let mut any = false;
    // 19: Horizontal – das Restmaterial, mitgeführt mit dem, was diese Bearbeitung schon räumt.
    let mut hz = HorizontalEntry { rest: rest.cloned(), cutter: crate::stocksim::SimCutter::of(tool), r: c.radius, done: 0, worst: None };
    for z in levels {
        let allowed: Vec<bool> = grid.z.iter().zip(&grid.inside).map(|(t, i)| *i && (*t - z).abs() <= band).collect();
        if !allowed.iter().any(|a| *a) {
            continue;
        }
        any = true;
        let d = distance(&allowed, grid.nx, grid.ny, g);
        if p.horizontal {
            horizontal_level(&mut pen, su, &grid, &d, z, so, tol, p, feed, &mut hz)?;
            continue;
        }
        // Rows every side step, runs along X where the tool sits on this floor.
        let rows = ((grid.ny as f64 * g) / so).ceil() as usize + 1;
        let mut runs: Vec<([f64; 2], [f64; 2])> = Vec::new();
        for ri in 0..rows {
            let y = grid.y0 + 2.0 * g + ri as f64 * so;
            let j = ((y - grid.y0) / g).round() as usize;
            if j >= grid.ny {
                break;
            }
            let mut i = 0;
            while i < grid.nx {
                if d[j * grid.nx + i] > 0.0 {
                    let s = i;
                    while i < grid.nx && d[j * grid.nx + i] > 0.0 {
                        i += 1;
                    }
                    let (a, b) = (grid.xy(j * grid.nx + s), grid.xy(j * grid.nx + i - 1));
                    if (b[0] - a[0]) > 1e-9 {
                        runs.push((a, b));
                    }
                } else {
                    i += 1;
                }
            }
        }
        // Zigzag.
        let mut flip = false;
        let mut last_y = None;
        for (a, b) in runs {
            if last_y.is_some_and(|y: f64| (y - a[1]).abs() > 1e-9) {
                flip = !flip;
            }
            last_y = Some(a[1]);
            let (s, e) = if flip { (b, a) } else { (a, b) };
            let near = d2([pen.at[0], pen.at[1]], s).sqrt() <= so * 1.5 + g && (pen.at[2] - z).abs() < 1e-9 && straight_ok(&grid, &d, [pen.at[0], pen.at[1]], s);
            if near {
                pen.line([s[0], s[1], z], feed);
            } else {
                pen.reposition(s, su.retract, su.retract);
                pen.line([s[0], s[1], z], plunge);
            }
            pen.line([e[0], e[1], z], feed);
        }
        // Round the edge of each floor.
        // 20: der Rand der Fläche genau (vorher eine Rasterweite innen, in Stufen).
        for l in exact_loops(&grid, &allowed, mesh, cut, lift, &|t| (t - z).abs() <= band) {
            let mut ring = simplify_closed(&l.pts, tol.max(g * 0.05));
            keep_out(&mut ring, mesh, cut, lift, &|t| (t - z).abs() <= band);
            if ring.len() < 3 {
                continue;
            }
            let start = ring[0];
            pen.reposition(start, su.retract, su.retract);
            pen.line([start[0], start[1], z], plunge);
            cut_ring(&mut pen, &ring, z);
        }
        pen.rapid([pen.at[0], pen.at[1], su.retract]);
    }
    if !any {
        return Err(format!("{W}: das Werkzeug kommt auf keine flache Fläche (zu groß oder Aufmaß zu groß)"));
    }
    pen.rapid([pen.at[0], pen.at[1], su.clearance]);
    let mut warnings = Vec::new();
    if let Some((over, q)) = hz.worst {
        let mm = |x: f64| format!("{x:.1}").replace('.', ",");
        warnings.push(format!(
            "Achtung: über der Fläche liegt noch bis zu {} mm Material (z. B. bei X {} Y {} Z {}) – Horizontal schlichtet nur die flachen Flächen und fährt dort mit der Rampe durchs volle Material. Vorher schruppen (z. B. Adaptiv) oder „Anzahl Durchgänge“ erhöhen (die Tiefenzustellung zählt erst ab 2 Durchgängen)",
            mm(over),
            mm(q[0]),
            mm(q[1]),
            mm(q[2])
        ));
    }
    Ok(Out { toolpath: pen.tp, warnings })
}

/// Grid spacing for the 15 strategies: `want`, but coarse enough for at most 400000 nodes.
fn grid_step(su: &Setup, want: f64) -> f64 {
    let a = (su.stock.max[0] - su.stock.min[0]).max(1.0) * (su.stock.max[1] - su.stock.min[1]).max(1.0);
    want.max((a / 400_000.0).sqrt()).clamp(0.02, 1.0)
}

/// 15: the shortest way (mm) over the surface `z` from every allowed node to the edge of the
/// allowed area (Dijkstra over 16 neighbours, steps measured in 3D). Not allowed: 0.
fn surface_distance(allowed: &[bool], z: &[f64], nx: usize, ny: usize, g: f64) -> Vec<f64> {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    const STEPS: [(i64, i64); 16] = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1), (2, 1), (2, -1), (-2, 1), (-2, -1), (1, 2), (1, -2), (-1, 2), (-1, -2)];
    let n = allowed.len();
    let mut t = vec![f64::INFINITY; n];
    let mut heap = BinaryHeap::new();
    for k in 0..n {
        if !allowed[k] {
            t[k] = 0.0;
            continue;
        }
        let (i, j) = (k % nx, k / nx);
        let edge = i == 0 || j == 0 || i + 1 == nx || j + 1 == ny || !allowed[k - 1] || !allowed[k + 1] || !allowed[k - nx] || !allowed[k + nx];
        if edge {
            t[k] = 0.0;
            heap.push(Reverse((0u64, k)));
        }
    }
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
            if !allowed[q] {
                continue;
            }
            let (dx, dy, dz) = (di as f64 * g, dj as f64 * g, z[q] - z[k]);
            let nt = tk + (dx * dx + dy * dy + dz * dz).sqrt();
            if nt < t[q] {
                t[q] = nt;
                heap.push(Reverse((nt.to_bits(), q)));
            }
        }
    }
    t
}

/// Rotates a closed ring to start at the point nearest `at` (first point repeated at the end).
fn ring_from(ring: &[P3], at: [f64; 2]) -> Vec<P3> {
    let k = (0..ring.len()).min_by(|a, b| d2([ring[*a][0], ring[*a][1]], at).total_cmp(&d2([ring[*b][0], ring[*b][1]], at))).unwrap_or(0);
    let mut out: Vec<P3> = ring[k..].iter().chain(ring[..k].iter()).copied().collect();
    out.push(out[0]);
    out
}

/// Orders runs greedily by the nearest start (closed rings rotated, open runs may be reversed).
fn order_runs(groups: Vec<Vec<(Vec<P3>, bool)>>, start: [f64; 2]) -> Vec<Vec<P3>> {
    let mut at = start;
    let mut out = Vec::new();
    for mut g in groups {
        while !g.is_empty() {
            let mut best = (0, f64::INFINITY, false);
            for (i, (r, closed)) in g.iter().enumerate() {
                if *closed {
                    let d = r.iter().map(|q| d2([q[0], q[1]], at)).fold(f64::INFINITY, f64::min);
                    if d < best.1 {
                        best = (i, d, false);
                    }
                } else {
                    let (a, b) = (r[0], r[r.len() - 1]);
                    let (da, db) = (d2([a[0], a[1]], at), d2([b[0], b[1]], at));
                    if da < best.1 {
                        best = (i, da, false);
                    }
                    if db < best.1 {
                        best = (i, db, true);
                    }
                }
            }
            let (mut r, closed) = g.swap_remove(best.0);
            if closed {
                r = ring_from(&r, at);
            } else if best.2 {
                r.reverse();
            }
            let e = r[r.len() - 1];
            at = [e[0], e[1]];
            out.push(r);
        }
    }
    out
}

/// Fills in the Z detail between the points of a run and thins it out again. Where nothing is
/// under the tool (a through hole) the straight line is kept: no dive to the Endhöhe.
fn detail(mesh: &TriMesh, cut: Cutter, lift: f64, bottom: f64, pts: &[P3], tol: f64, buf: &mut Vec<u32>) -> Vec<P3> {
    // The points have their exact Z already: thin them out first, then check every straight
    // piece against the surface (thinning may move the line sideways by up to `tol` – on a
    // steep slope that is much more in Z).
    let thin = simplify_open3(pts, tol);
    let mut out: Vec<P3> = Vec::with_capacity(thin.len());
    for &q in &thin {
        if let Some(&prev) = out.last() {
            refine_air(mesh, cut, lift, bottom, prev, q, tol, 0, &mut out, buf);
        }
        out.push(q);
    }
    out
}

/// [`refine`], but a point with nothing under the tool is no reason to go down.
#[allow(clippy::too_many_arguments)]
fn refine_air(mesh: &TriMesh, cut: Cutter, lift: f64, bottom: f64, a: P3, b: P3, tol: f64, depth: u32, out: &mut Vec<P3>, buf: &mut Vec<u32>) {
    let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
    if depth > 16 || len < 0.002 {
        return;
    }
    let at = |t: f64, buf: &mut Vec<u32>| {
        let q = [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
        let lerp = a[2] + t * (b[2] - a[2]);
        (q, mesh.drop_with(cut, q[0], q[1], buf).map_or(lerp, |z| (z + lift).max(bottom)), lerp)
    };
    // Where the piece climbs steeply the surface may bend sharply anywhere along it (a ball
    // riding up over an edge): look at 9 points instead of 3.
    let dz = (b[2] - a[2]).abs();
    let n = looks(len, if dz > tol && dz > len { 10 } else { 4 });
    let mut worst: Option<([f64; 2], f64, f64)> = None;
    for k in 1..n {
        let (q, z, l) = at(k as f64 / n as f64, buf);
        if z > l + tol && worst.is_none_or(|w| z - l > w.1 - w.2) {
            worst = Some((q, z, l));
        }
    }
    // As in refine: a very steep piece is always split (a cliff may lie between the points).
    let cliff = dz > tol && dz > 2.0 * len;
    let (m, zm) = match worst {
        Some((q, z, _)) => (q, z),
        None if cliff => {
            let (q, z, _) = at(0.5, buf);
            (q, z)
        }
        None => return,
    };
    let mid = [m[0], m[1], zm];
    refine_air(mesh, cut, lift, bottom, a, mid, tol, depth + 1, out, buf);
    out.push(mid);
    refine_air(mesh, cut, lift, bottom, mid, b, tol, depth + 1, out, buf);
}

/// 15: HSC-Kontur (Fusion „Scallop“): rings with the same distance between them measured over
/// the surface (not in XY), from the edge of the area inwards – on steep slopes they lie closer
/// in XY, so the cusp height stays about the same. The distance is measured on the surface the
/// tool centre moves on. Where the surface is steeper than 80° (walls) the rings are left out:
/// those are for 3D-Kontur.
#[allow(clippy::too_many_arguments)]
fn scallop(su: &Setup, p: &Surface3DParams, mesh: &TriMesh, c: Cutter, cut: Cutter, lift: f64, top: f64, bottom: f64, so: f64, tol: f64, feed: f64, plunge: f64, act: Option<&Active>) -> Result<Out, String> {
    let w = p.pattern.label();
    let g = grid_step(su, (so / 2.0).min(c.radius / 4.0).max(0.05));
    if g > so * 0.75 {
        return Err(format!("{w}: Zustellung zu klein für dieses große Rohteil (Raster {g:.2} mm)"));
    }
    // 23 (JAK 25.12.): „Werkzeug außen“ auch über den Rohteilrand (wie Parallel).
    let over = act.map_or(0.0, |a| a.over());
    let lo = [su.stock.min[0] - over, su.stock.min[1] - over];
    let hi = [su.stock.max[0] + over, su.stock.max[1] + over];
    let mut grid = Grid::new(mesh, cut, lift, lo, hi, g).map_err(|e| format!("{w}: {e}"))?;
    // 17: Bearbeitungsgrenze – the rings start at it.
    if let Some(a) = act {
        grid.restrict(|x, y| a.xy_ok(x, y));
    }
    let (nx, ny) = (grid.nx, grid.ny);
    let z: Vec<f64> = grid.z.iter().map(|t| t.max(bottom)).collect();
    // Only where the model is under the tool: the rings start at the outline of the model and
    // at the edges of through holes (no going down into empty holes).
    let mut buf = Vec::new();
    let allowed: Vec<bool> = (0..nx * ny)
        .map(|k| {
            let q = grid.xy(k);
            grid.inside[k] && grid.z[k].is_finite() && z[k] <= top + 1e-9 && mesh.rests(cut, q[0], q[1], &mut buf)
        })
        .collect();
    if !allowed.iter().any(|a| *a) {
        return Err(format!("{w}: kein Modell unter dem Werkzeug unterhalb der Oberen Höhe"));
    }
    let f = surface_distance(&allowed, &z, nx, ny, g);
    let fmax = f.iter().copied().filter(|v| v.is_finite()).fold(0.0, f64::max);
    if fmax / so > 20_000.0 {
        return Err(format!("{w}: über 20000 Bahnen – Zustellung größer wählen"));
    }
    let steep = 80f64.to_radians().tan();
    // Slope at every node (steepest step to a neighbour); a point is steep when all four
    // nodes round it are – so only the cells a wall runs through, not the floor in front.
    let slope: Vec<f64> = (0..nx * ny)
        .map(|k| {
            let (i, j) = (k % nx, k / nx);
            if i == 0 || j == 0 || i + 1 == nx || j + 1 == ny {
                return 0.0;
            }
            // Largest step to a neighbour: a wall shows even when it is only a few cells high.
            [k + 1, k - 1, k + nx, k - nx].iter().map(|q| (z[*q] - z[k]).abs() / g).fold(0.0, f64::max)
        })
        .collect();
    let steep_at = |q: [f64; 2]| {
        let (fi, fj) = (((q[0] - grid.x0) / g).floor().max(0.0) as usize, ((q[1] - grid.y0) / g).floor().max(0.0) as usize);
        let (i, j) = (fi.min(nx - 2), fj.min(ny - 2));
        [j * nx + i, j * nx + i + 1, (j + 1) * nx + i, (j + 1) * nx + i + 1].iter().all(|k| slope[*k] > steep)
    };
    // All rings of all levels first (cheap), then each ring on the model – spread over the
    // processor cores, in the same order as one by one.
    let mut rings: Vec<(usize, Vec<[f64; 2]>)> = Vec::new();
    let mut k = 0usize;
    loop {
        let level = 1e-7 + k as f64 * so;
        if level > fmax {
            break;
        }
        for l in iso_loops(&f, nx, ny, grid.x0, grid.y0, g, level) {
            let mut ring2 = simplify_closed(&l.pts, (tol * 0.5).max(g * 0.02));
            if ring2.len() < 3 {
                continue;
            }
            // Iso lines have the far (higher) side on the right: Gleichlauf with M3.
            if !p.climb {
                ring2.reverse();
            }
            rings.push((k, ring2));
        }
        k += 1;
    }
    let on_model = |ring2: &[[f64; 2]]| -> (Vec<(Vec<P3>, bool)>, bool) {
        let mut buf = Vec::new();
        let mut runs: Vec<(Vec<P3>, bool)> = Vec::new();
        let pts: Vec<(P3, bool)> = ring2
            .iter()
            // Wo das Werkzeug das Teil nicht berührt: auslassen wie eine Wand, nicht hinab bis zur Endhöhe.
            .map(|q| match riding(mesh, cut, *q, &mut buf) {
                Some(t) => ([q[0], q[1], (t + lift).max(bottom)], steep_at(*q)),
                None => ([q[0], q[1], bottom], true),
            })
            .collect();
        match pts.iter().position(|(_, s)| *s) {
            None => {
                let mut closed: Vec<P3> = pts.iter().map(|(q, _)| *q).collect();
                closed.push(closed[0]);
                let mut done = detail(mesh, cut, lift, bottom, &closed, tol, &mut buf);
                done.pop();
                if done.len() >= 3 {
                    runs.push((done, true));
                }
                (runs, false)
            }
            Some(first) => {
                // Open pieces between the steep points.
                let m = pts.len();
                let mut cur: Vec<P3> = Vec::new();
                for i in 1..=m {
                    let (q, s) = pts[(first + i) % m];
                    if s {
                        if cur.len() >= 2 {
                            runs.push((detail(mesh, cut, lift, bottom, &cur, tol, &mut buf), false));
                        }
                        cur.clear();
                    } else {
                        cur.push(q);
                    }
                }
                if cur.len() >= 2 {
                    runs.push((detail(mesh, cut, lift, bottom, &cur, tol, &mut buf), false));
                }
                (runs, true)
            }
        }
    };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 16);
    let done: Vec<(Vec<(Vec<P3>, bool)>, bool)> = if threads == 1 || rings.len() < 4 {
        rings.iter().map(|(_, r)| on_model(r)).collect()
    } else {
        // Rings dealt out by turns so every core gets long and short ones.
        std::thread::scope(|sc| {
            let on_model = &on_model;
            let rings = &rings;
            let parts: Vec<_> = (0..threads)
                .map(|t| sc.spawn(move || (t..rings.len()).step_by(threads).map(|i| (i, on_model(&rings[i].1))).collect::<Vec<_>>()))
                .collect();
            let mut all: Vec<(usize, (Vec<(Vec<P3>, bool)>, bool))> = parts.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect();
            all.sort_by_key(|(i, _)| *i);
            all.into_iter().map(|(_, r)| r).collect()
        })
    };
    if done.len() != rings.len() {
        return Err(format!("{w}: Rechnung abgebrochen"));
    }
    let steep_left = done.iter().any(|(_, s)| *s);
    let mut groups: Vec<Vec<(Vec<P3>, bool)>> = Vec::new();
    let mut last = usize::MAX;
    for ((lv, _), (runs, _)) in rings.iter().zip(done) {
        if runs.is_empty() {
            continue;
        }
        if *lv != last {
            groups.push(Vec::new());
            last = *lv;
        }
        if let Some(g) = groups.last_mut() {
            g.extend(runs);
        }
    }
    if groups.is_empty() {
        return Err(format!("{w}: keine Bahn im Bereich"));
    }
    let ordered = order_runs(groups, lo);
    let step = (c.radius / 4.0).clamp(0.05, 0.5);
    let ordered = match act {
        Some(a) => a.clip_runs(ordered, step),
        None => ordered,
    };
    if ordered.is_empty() {
        return Err(format!("{w}: keine Bahn – Neigung oder gemiedene Flächen lassen nichts übrig"));
    }
    let tp = follow_runs_with(su, &ordered, mesh, cut, lift, bottom, tol, so, step, feed, plunge, true, act, true);
    let mut warnings = Vec::new();
    if steep_left {
        warnings.push("steile Wände (über 80°) ausgelassen – dort mit 3D-Kontur schlichten".into());
    }
    Ok(Out { toolpath: tp, warnings })
}

/// Zhang–Suen thinning of a mask to lines one node wide, then corner nodes a diagonal can stand
/// in for are taken out (so a line never has a little triangle in it).
fn thin(mask: &mut [bool], nx: usize, ny: usize) {
    let at = |m: &[bool], i: i64, j: i64| i >= 0 && j >= 0 && i < nx as i64 && j < ny as i64 && m[j as usize * nx + i as usize];
    loop {
        let mut changed = false;
        for pass in 0..2 {
            let mut del = Vec::new();
            for j in 0..ny as i64 {
                for i in 0..nx as i64 {
                    if !at(mask, i, j) {
                        continue;
                    }
                    // P2..P9 clockwise from north.
                    let p = [at(mask, i, j + 1), at(mask, i + 1, j + 1), at(mask, i + 1, j), at(mask, i + 1, j - 1), at(mask, i, j - 1), at(mask, i - 1, j - 1), at(mask, i - 1, j), at(mask, i - 1, j + 1)];
                    let b = p.iter().filter(|v| **v).count();
                    let a = (0..8).filter(|k| !p[*k] && p[(k + 1) % 8]).count();
                    let (c1, c2) = if pass == 0 { (!(p[0] && p[2] && p[4]), !(p[2] && p[4] && p[6])) } else { (!(p[0] && p[2] && p[6]), !(p[0] && p[4] && p[6])) };
                    if (2..=6).contains(&b) && a == 1 && c1 && c2 {
                        del.push(j as usize * nx + i as usize);
                    }
                }
            }
            changed |= !del.is_empty();
            for k in del {
                mask[k] = false;
            }
        }
        if !changed {
            break;
        }
    }
    for j in 0..ny as i64 {
        for i in 0..nx as i64 {
            if !at(mask, i, j) {
                continue;
            }
            let (n, e, s, w) = (at(mask, i, j + 1), at(mask, i + 1, j), at(mask, i, j - 1), at(mask, i - 1, j));
            let (ne, se, sw, nw) = (at(mask, i + 1, j + 1), at(mask, i + 1, j - 1), at(mask, i - 1, j - 1), at(mask, i - 1, j + 1));
            if (n && e && !sw) || (e && s && !nw) || (s && w && !ne) || (w && n && !se) {
                mask[j as usize * nx + i as usize] = false;
            }
        }
    }
}

/// Lines of a one-node-wide mask (8 neighbours): open lines end at ends and forks, closed rings
/// come back to where they started.
fn trace(mask: &[bool], nx: usize, ny: usize) -> Vec<(Vec<usize>, bool)> {
    use std::collections::HashSet;
    let nb = |k: usize| -> Vec<usize> {
        let (i, j) = ((k % nx) as i64, (k / nx) as i64);
        let mut v = Vec::new();
        for dj in -1..=1i64 {
            for di in -1..=1i64 {
                let (a, b) = (i + di, j + dj);
                if (di, dj) != (0, 0) && a >= 0 && b >= 0 && a < nx as i64 && b < ny as i64 && mask[b as usize * nx + a as usize] {
                    v.push(b as usize * nx + a as usize);
                }
            }
        }
        v
    };
    let key = |a: usize, b: usize| (a.min(b), a.max(b));
    let mut used: HashSet<(usize, usize)> = HashSet::new();
    let mut out = Vec::new();
    let walk = |s: usize, first: usize, used: &mut HashSet<(usize, usize)>| -> (Vec<usize>, bool) {
        let mut line = vec![s, first];
        used.insert(key(s, first));
        let (mut prev, mut cur) = (s, first);
        loop {
            let n = nb(cur);
            if n.len() != 2 {
                return (line, false);
            }
            let next = if n[0] == prev { n[1] } else { n[0] };
            if used.contains(&key(cur, next)) {
                return (line, next == s);
            }
            used.insert(key(cur, next));
            line.push(next);
            if next == s {
                line.pop();
                return (line, true);
            }
            (prev, cur) = (cur, next);
        }
    };
    let nodes: Vec<usize> = (0..mask.len()).filter(|k| mask[*k]).collect();
    for &k in &nodes {
        let n = nb(k);
        if n.len() == 2 {
            continue;
        }
        for q in n {
            if !used.contains(&key(k, q)) {
                out.push(walk(k, q, &mut used));
            }
        }
    }
    for &k in &nodes {
        let n = nb(k);
        if n.len() == 2 && !used.contains(&key(k, n[0])) {
            out.push(walk(k, n[0], &mut used));
        }
    }
    out
}

/// 15: Hohlkehle (Fusion „Pencil“): one pass along every inner corner and groove the tool
/// touches on both sides at once. Found as a kink in the surface the tool centre moves on
/// (at least `crease` degrees), thinned to a line, then each point is moved across the line
/// to the bottom of the kink.
#[allow(clippy::too_many_arguments)]
fn pencil(su: &Setup, p: &Surface3DParams, mesh: &TriMesh, c: Cutter, cut: Cutter, lift: f64, top: f64, bottom: f64, so: f64, tol: f64, feed: f64, plunge: f64, act: Option<&Active>) -> Result<Out, String> {
    let w = p.pattern.label();
    if !(p.crease >= 1.0 && p.crease <= 120.0) {
        return Err(format!("{w}: Knickwinkel zwischen 1° und 120°"));
    }
    let g = grid_step(su, (c.radius / 6.0).max(0.03));
    let lo = [su.stock.min[0], su.stock.min[1]];
    let hi = [su.stock.max[0], su.stock.max[1]];
    let grid = Grid::new(mesh, cut, lift, lo, hi, g).map_err(|e| format!("{w}: {e}"))?;
    let (nx, ny) = (grid.nx, grid.ny);
    let kink_min = p.crease.to_radians();
    // Not next to places with nothing under the tool (through holes, beside the model): a
    // hole made of flat facets has small inner corners that are no real fillet.
    let not_void: Vec<bool> = (0..nx * ny).map(|k| !(grid.inside[k] && !grid.z[k].is_finite())).collect();
    let void_d = distance(&not_void, nx, ny, g);
    let ok = |k: usize| grid.inside[k] && grid.z[k].is_finite() && grid.z[k] >= bottom - 1e-9 && grid.z[k] <= top + 1e-9 && void_d[k] >= c.radius * 0.5;
    let mut mask = vec![false; nx * ny];
    for j in 1..ny - 1 {
        for i in 1..nx - 1 {
            let k = j * nx + i;
            if !ok(k) {
                continue;
            }
            for (di, dj) in [(1i64, 0i64), (0, 1), (1, 1), (1, -1)] {
                let d = (dj * nx as i64 + di) as isize;
                let (a, b) = ((k as isize - d) as usize, (k as isize + d) as usize);
                if !ok(a) || !ok(b) {
                    continue;
                }
                let len = g * ((di * di + dj * dj) as f64).sqrt();
                let kink = ((grid.z[b] - grid.z[k]) / len).atan() - ((grid.z[k] - grid.z[a]) / len).atan();
                if kink >= kink_min {
                    mask[k] = true;
                    break;
                }
            }
        }
    }
    thin(&mut mask, nx, ny);
    let mut buf = Vec::new();
    let min_len = (3.0 * g).max(c.radius * 0.25);
    let mut runs: Vec<(Vec<P3>, bool)> = Vec::new();
    for (line, closed) in trace(&mask, nx, ny) {
        let xy: Vec<[f64; 2]> = line.iter().map(|k| grid.xy(*k)).collect();
        let len: f64 = xy.windows(2).map(|v| d2(v[0], v[1]).sqrt()).sum();
        if len < min_len || xy.len() < 2 {
            continue;
        }
        // Each point across the line to where the surface bends most.
        let m = xy.len();
        let mut pts: Vec<P3> = Vec::with_capacity(m);
        for i in 0..m {
            let (a, b) = if closed { (xy[(i + m - 1) % m], xy[(i + 1) % m]) } else { (xy[i.saturating_sub(1)], xy[(i + 1).min(m - 1)]) };
            let (tx, ty) = (b[0] - a[0], b[1] - a[1]);
            let tl = (tx * tx + ty * ty).sqrt().max(1e-12);
            let nrm = [-ty / tl, tx / tl];
            let n_s = 16;
            let ds = 3.0 * g / n_s as f64;
            let samples: Vec<([f64; 2], f64)> = (0..=n_s)
                .map(|s| {
                    let off = -1.5 * g + s as f64 * ds;
                    let q = [xy[i][0] + nrm[0] * off, xy[i][1] + nrm[1] * off];
                    // Nothing under the tool: +∞, never the bottom of a kink.
                    (q, mesh.drop_with(cut, q[0], q[1], &mut buf).map_or(f64::INFINITY, |t| (t + lift).max(bottom)))
                })
                .collect();
            if samples.iter().any(|s| !s.1.is_finite()) {
                continue;
            }
            let best = (1..n_s).max_by(|x, y| {
                let dd = |s: usize| samples[s - 1].1 + samples[s + 1].1 - 2.0 * samples[s].1;
                dd(*x).total_cmp(&dd(*y))
            });
            let Some(b) = best else { continue };
            // A floor running into a wall: the surface stays level on one side and rises on the
            // other – find where it starts to rise (to within 1/64 of a sample step).
            let (zb, rise_up, rise_down) = (samples[b].1, samples[b + 1].1 - samples[b].1, samples[b - 1].1 - samples[b].1);
            let level = tol * 0.25;
            let (q, zq) = if rise_up > level && rise_down.abs() <= level || rise_down > level && rise_up.abs() <= level {
                let dir = if rise_up > level { 1.0 } else { -1.0 };
                let (mut a, mut e) = (0.0, ds);
                for _ in 0..6 {
                    let m = (a + e) / 2.0;
                    let qm = [samples[b].0[0] + nrm[0] * dir * m, samples[b].0[1] + nrm[1] * dir * m];
                    let zm = mesh.drop_with(cut, qm[0], qm[1], &mut buf).map_or(bottom, |t| (t + lift).max(bottom));
                    if zm <= zb + level {
                        a = m;
                    } else {
                        e = m;
                    }
                }
                // A little back from the wall: round an outside corner the straight piece
                // between two points would otherwise cut the corner (sagging chord).
                let m = a - (g * g / (4.0 * c.radius) + tol * 0.25);
                let qm = [samples[b].0[0] + nrm[0] * dir * m, samples[b].0[1] + nrm[1] * dir * m];
                (qm, mesh.drop_with(cut, qm[0], qm[1], &mut buf).map_or(bottom, |t| (t + lift).max(bottom)))
            } else {
                samples[b]
            };
            if zq <= top + 1e-9 {
                pts.push([q[0], q[1], zq]);
            }
        }
        if pts.len() < 2 {
            continue;
        }
        if closed {
            let mut cl = pts.clone();
            cl.push(pts[0]);
            let mut done = detail(mesh, cut, lift, bottom, &cl, tol, &mut buf);
            done.pop();
            if done.len() >= 3 {
                runs.push((done, true));
            }
        } else {
            runs.push((detail(mesh, cut, lift, bottom, &pts, tol, &mut buf), false));
        }
    }
    if runs.is_empty() {
        return Err(format!("{w}: keine Kehle gefunden (Werkzeug zu klein für die Ecken oder Knickwinkel zu groß)"));
    }
    // 22 (JAK 24.12.): mehrere Durchgänge – je Seite neben der Kehle im Abstand der
    // Zustellung (in XY gemessen), jede Stelle mit Drop-Cutter aufs Modell gelegt. Punkte, die
    // an einer Innenecke näher als der Abstand an die Kehle rücken oder eine steile Wand hinauf
    // müssten, fallen weg.
    let passes = p.pencil_passes.clamp(1, 20);
    if passes > 1 {
        let base: Vec<(Vec<P3>, bool)> = runs.clone();
        let mut extra: Vec<(Vec<P3>, bool)> = Vec::new();
        for k in 1..passes {
            let off = k as f64 * so;
            for (run, closed) in &base {
                let n = run.len();
                if n < 2 {
                    continue;
                }
                let line: Vec<[f64; 2]> = run.iter().map(|q| [q[0], q[1]]).collect();
                let near_line = |q: [f64; 2]| -> f64 {
                    let m = if *closed { n } else { n - 1 };
                    (0..m).map(|i| seg_dist(q, line[i], line[(i + 1) % n])).fold(f64::INFINITY, f64::min)
                };
                for side in [1.0, -1.0] {
                    let mut cur: Vec<P3> = Vec::new();
                    let mut pieces: Vec<Vec<P3>> = Vec::new();
                    for i in 0..n {
                        let (a, b) = if *closed { (line[(i + n - 1) % n], line[(i + 1) % n]) } else { (line[i.saturating_sub(1)], line[(i + 1).min(n - 1)]) };
                        let (tx, ty) = (b[0] - a[0], b[1] - a[1]);
                        let tl = tx.hypot(ty);
                        let q = (tl > 1e-12).then(|| [line[i][0] - side * ty / tl * off, line[i][1] + side * tx / tl * off]);
                        // Nicht über eine steile Wand hinauf (dort käme der Fräser oben aufs Teil):
                        // höchstens 75° Anstieg gegenüber der Kehle.
                        let base = run[i][2];
                        let z = q
                            .filter(|q| near_line(*q) >= 0.9 * off)
                            .and_then(|q| mesh.drop_with(cut, q[0], q[1], &mut buf).map(|t| (q, (t + lift).max(bottom))))
                            .filter(|(_, z)| *z <= top + 1e-9 && *z - base <= 3.73 * off);
                        match z {
                            Some((q, z)) => cur.push([q[0], q[1], z]),
                            None => {
                                if cur.len() >= 2 {
                                    pieces.push(std::mem::take(&mut cur));
                                }
                                cur.clear();
                            }
                        }
                    }
                    let whole = *closed && pieces.is_empty() && cur.len() == n;
                    if cur.len() >= 2 {
                        pieces.push(cur);
                    }
                    for pc in pieces {
                        if whole {
                            let mut cl = pc.clone();
                            cl.push(pc[0]);
                            let mut done = detail(mesh, cut, lift, bottom, &cl, tol, &mut buf);
                            done.pop();
                            if done.len() >= 3 {
                                extra.push((done, true));
                            }
                        } else {
                            extra.push((detail(mesh, cut, lift, bottom, &pc, tol, &mut buf), false));
                        }
                    }
                }
            }
        }
        runs.extend(extra);
    }
    let ordered = order_runs(vec![runs], lo);
    let step = (c.radius / 4.0).clamp(0.05, 0.5);
    let ordered = match act {
        Some(a) => a.clip_runs(ordered, step),
        None => ordered,
    };
    if ordered.is_empty() {
        return Err(format!("{w}: keine Bahn – Bearbeitungsgrenze oder gemiedene Flächen lassen nichts übrig"));
    }
    let tp = follow_runs_with(su, &ordered, mesh, cut, lift, bottom, tol, so, step, feed, plunge, true, act, true);
    Ok(Out { toolpath: tp, warnings: Vec::new() })
}

/// 15: Projizieren (Fusion „Project“): the chain is laid onto the model from above – the tool
/// centre runs along it in XY, each point as low as the tool can go there, plus the axial
/// offset (negative: into the surface). Where the model lies above the Obere Höhe the path is
/// cut off; nothing under the tool: on the Endhöhe.
pub fn project(su: &Setup, tool: &Tool, p: &ProjectParams, mesh: &TriMesh, feed: f64, plunge: f64, stepover: f64) -> Result<Out, String> {
    const W: &str = "Projizieren";
    if mesh.is_empty() {
        return Err(format!("{W}: im Setup ist kein Modell (3D braucht das Modell)"));
    }
    let c = cutter(tool)?;
    if !(p.axial_offset.is_finite() && p.axial_offset.abs() <= 20.0) {
        return Err(format!("{W}: Axialer Versatz −20 bis 20 mm"));
    }
    let top = p.top.unwrap_or(su.stock.top());
    let bottom = p.bottom.unwrap_or(mesh.min[2] + p.axial_offset.min(0.0));
    if !(bottom < top) {
        return Err(format!("{W}: Endhöhe muss unter der Oberen Höhe liegen"));
    }
    let tol = p.tolerance.clamp(0.001, 1.0);
    let path = p.shape.outline().map_err(|e| format!("{W}: {e}"))?;
    let step = (c.radius / 4.0).clamp(0.05, 0.5);
    let mut xy = path.points(step);
    if xy.len() < 2 {
        return Err(format!("{W}: die Kette ist zu kurz"));
    }
    // Closed: drop the repeated end point.
    if xy.len() > 2 && d2(xy[0], xy[xy.len() - 1]) < 1e-12 {
        xy.pop();
    }
    if !p.climb {
        xy.reverse();
    }
    let lift = p.axial_offset;
    let mut buf = Vec::new();
    let pts: Vec<(P3, bool)> = xy
        .iter()
        .map(|q| {
            let z = mesh.drop_with(c, q[0], q[1], &mut buf).map_or(bottom, |t| (t + lift).max(bottom));
            ([q[0], q[1], z], z <= top + 1e-9)
        })
        .collect();
    let mut runs: Vec<(Vec<P3>, bool)> = Vec::new();
    match pts.iter().position(|(_, ok)| !*ok) {
        None => {
            let mut cl: Vec<P3> = pts.iter().map(|(q, _)| *q).collect();
            cl.push(cl[0]);
            let mut done = detail(mesh, c, lift, bottom, &cl, tol, &mut buf);
            done.pop();
            runs.push((done, true));
        }
        Some(first) => {
            let m = pts.len();
            let mut cur: Vec<P3> = Vec::new();
            for i in 1..=m {
                let (q, ok) = pts[(first + i) % m];
                if ok {
                    cur.push(q);
                } else {
                    if cur.len() >= 2 {
                        runs.push((detail(mesh, c, lift, bottom, &cur, tol, &mut buf), false));
                    }
                    cur.clear();
                }
            }
            if cur.len() >= 2 {
                runs.push((detail(mesh, c, lift, bottom, &cur, tol, &mut buf), false));
            }
        }
    }
    if runs.is_empty() {
        return Err(format!("{W}: die Kette liegt ganz über der Oberen Höhe"));
    }
    // One chain: keep its direction (no reversing of open pieces).
    let ordered: Vec<Vec<P3>> = runs.into_iter().map(|(mut r, closed)| {
        if closed {
            r.push(r[0]);
        }
        r
    }).collect();
    let mut warnings = Vec::new();
    if p.axial_offset < 0.0 {
        warnings.push(format!("fährt gewollt {} mm in die Fläche (Axialer Versatz negativ)", format!("{:.2}", -p.axial_offset).replace('.', ",")));
    }
    let tp = follow_runs(su, &ordered, mesh, c, lift, bottom, tol, stepover.max(step), step, feed, plunge, false, None);
    Ok(Out { toolpath: tp, warnings })
}

/// 19: wie Horizontal einfährt: das Restmaterial vor der Bearbeitung (mit dem, was sie selbst
/// schon geräumt hat) und das Höchste, was über einer Fläche stand.
struct HorizontalEntry {
    rest: Option<crate::linking::Rest>,
    cutter: crate::stocksim::SimCutter,
    r: f64,
    /// So viele Bewegungen der Bahn sind schon ins Restmaterial geschnitten.
    done: usize,
    /// Am meisten Material über der Fläche (mm) und wo.
    worst: Option<(f64, P3)>,
}

impl HorizontalEntry {
    /// Wie hoch über dem Ring noch Material steht (−∞: keins); `None`: unbekannt.
    fn top_over(&mut self, tp: &Toolpath, ring: &[[f64; 2]]) -> Option<f64> {
        let rest = self.rest.as_mut()?;
        if tp.moves.len() > self.done {
            // Die neuen Bewegungen (ab dem Punkt davor) ins Restmaterial.
            let from = self.done.saturating_sub(1);
            let part = Toolpath { moves: tp.moves[from..].to_vec() };
            rest.cut_path(&self.cutter, &part);
            self.done = tp.moves.len();
        }
        let n = ring.len();
        Some((0..n).map(|i| rest.highest(ring[i], ring[(i + 1) % n], self.r)).fold(f64::NEG_INFINITY, f64::max))
    }
}

/// 15: Horizontal on one flat level: rings every `so` from the edge of the area the tool may
/// stand on inwards, cut from the innermost out (like Taschenräumen), so the edge ring comes
/// last. With several passes the same rings again `pass_step` higher first.
///
/// 19 (JAK 06.12.: „taucht bis nach unten ein“): where it starts a ring from above it no
/// longer plunges straight down but ramps along the ring (2°) from 0,5 mm over the material
/// (the stock left by the operations before and its own rings); material over the face gives a
/// warning (`hz.worst`).
#[allow(clippy::too_many_arguments)]
fn horizontal_level(pen: &mut Pen, su: &Setup, grid: &Grid, d: &[f64], z: f64, so: f64, tol: f64, p: &Flat3DParams, feed: f64, hz: &mut HorizontalEntry) -> Result<(), String> {
    const RAMP: f64 = 2.0;
    let g = grid.g;
    let dmax = d.iter().copied().fold(0.0, f64::max);
    let mut levels: Vec<Vec<Vec<[f64; 2]>>> = Vec::new();
    let mut k = 0;
    loop {
        let c = g * 0.999 + k as f64 * so;
        if c > dmax {
            break;
        }
        let rings: Vec<Vec<[f64; 2]>> = iso_loops(d, grid.nx, grid.ny, grid.x0, grid.y0, g, c).into_iter().map(|l| simplify_closed(&l.pts, tol.max(g * 0.05))).filter(|r| r.len() >= 3).collect();
        if !rings.is_empty() {
            levels.push(rings);
        }
        k += 1;
    }
    for pass in (0..p.passes.max(1)).rev() {
        let zp = z + pass as f64 * p.pass_step;
        for rings in levels.iter().rev() {
            let mut left: Vec<&Vec<[f64; 2]>> = rings.iter().collect();
            while !left.is_empty() {
                let at = [pen.at[0], pen.at[1]];
                let (mut bi, mut bk, mut bd) = (0, 0, f64::INFINITY);
                for (i, r) in left.iter().enumerate() {
                    for (k, q) in r.iter().enumerate() {
                        let dd = d2(*q, at);
                        if dd < bd {
                            (bi, bk, bd) = (i, k, dd);
                        }
                    }
                }
                let r = left.swap_remove(bi);
                let ring: Vec<[f64; 2]> = r[bk..].iter().chain(r[..bk].iter()).copied().collect();
                let s = ring[0];
                let near = bd.sqrt() <= so * 1.5 + g && (pen.at[2] - zp).abs() < 1e-9 && straight_ok(grid, d, at, s);
                if near {
                    pen.line([s[0], s[1], zp], feed);
                    cut_ring(pen, &ring, zp);
                    continue;
                }
                // Ramp in from just above the material over the ring (unknown: from the top
                // of the stock).
                let over = hz.top_over(&pen.tp, &ring).unwrap_or(su.stock.top());
                if over > zp + 0.05 && hz.worst.is_none_or(|(w, _)| over - zp > w) {
                    hz.worst = Some((over - zp, [s[0], s[1], zp]));
                }
                let z_from = (over.max(zp) + 0.5).min(su.retract);
                pen.reposition(s, su.retract, z_from);
                ramp_ring(pen, &ring, z_from, zp, RAMP)?;
            }
        }
    }
    pen.rapid([pen.at[0], pen.at[1], su.retract]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_field_and_loops_of_a_square() {
        // 10 × 10 allowed nodes in a 14 × 14 grid.
        let (nx, ny) = (14, 14);
        let allowed: Vec<bool> = (0..nx * ny).map(|k| (2..12).contains(&(k % nx)) && (2..12).contains(&(k / nx))).collect();
        let d = distance(&allowed, nx, ny, 1.0);
        assert_eq!(d[2 * nx + 2], 1.0);
        assert_eq!(d[6 * nx + 6], 5.0);
        let loops = iso_loops(&d, nx, ny, 0.0, 0.0, 1.0, 0.999);
        assert_eq!(loops.len(), 1);
        // High side on the right → clockwise.
        assert!(area(&loops[0].pts) < 0.0, "clockwise");
        let (_, n) = components(&d, nx, ny, 3.0);
        assert_eq!(n, 1);
    }

    #[test]
    fn simplify_keeps_corners() {
        let mut sq = Vec::new();
        for i in 0..10 {
            sq.push([i as f64, 0.0]);
        }
        for i in 0..10 {
            sq.push([10.0, i as f64]);
        }
        for i in 0..10 {
            sq.push([10.0 - i as f64, 10.0]);
        }
        for i in 0..10 {
            sq.push([0.0, 10.0 - i as f64]);
        }
        let s = simplify_closed(&sq, 0.01);
        assert_eq!(s.len(), 4, "{s:?}");
    }
}

/// 21 (Analyse 13.12., A3): `2D-Tasche` mit Inseln – wie Fusions 2D-Tasche: Ringe parallel zur
/// Wand und zu den Inseln (Versatzschruppen), in jedem Bereich von innen nach außen, der letzte
/// Ring an Wand und Inseln entlang (Gleichlauf). Die Inseln bleiben stehen.
///
/// Die Ringe sind Höhenlinien des Abstands zur Kontur: in einem Raster (≤ 0,1 mm) mit Exakt-
/// Abstand zu den Ketten nahe der Wand, innen Euklidischer Abstand im Raster. Wo die Ringe die
/// Mitte eines Bereichs nicht erreichen, kommt ein Ring um die Mitte dazu.
///
/// 22 (JAK 24.12.): jede Insel mit ihrer Oberkante (`f64::INFINITY`: unbekannt, über die
/// ganze Tiefe). Über einer niedrigeren Insel wird die ganze Tasche geräumt, ab ihrer Oberkante
/// bleibt sie stehen – vorher stand jede Insel über die ganze Tiefe (über ihr blieb Material).
#[allow(clippy::too_many_arguments)]
pub fn pocket_islands(su: &Setup, tool: &Tool, p: &crate::program::PocketParams, islands: &[(Shape, f64)], feed: f64, plunge: f64, tool_stepdown: f64, tool_stepover: f64) -> Result<Out, String> {
    let top = p.top.unwrap_or(su.stock.top());
    if !(p.depth.is_finite() && p.depth > 0.0) {
        return Err("2D-Tasche: Tiefe muss größer als 0 sein".into());
    }
    let bottom = top - p.depth;
    let stepdown = p.stepdown.unwrap_or(tool_stepdown);
    if !(stepdown.is_finite() && stepdown > 0.0) {
        return Err("2D-Tasche: Zustellung muss größer als 0 sein".into());
    }
    // Abschnitte zwischen den Oberkanten der Inseln (jede Oberkante wird eine Ebene).
    let mut cuts: Vec<f64> = islands.iter().map(|(_, t)| *t).filter(|t| *t < top - 0.05 && *t > bottom + 0.05).collect();
    cuts.sort_by(|a, b| b.total_cmp(a));
    cuts.dedup_by(|a, b| (*a - *b).abs() < 0.05);
    let mut bounds = vec![top];
    bounds.extend(cuts);
    bounds.push(bottom);
    let mut tp = Toolpath::default();
    let mut warnings: Vec<String> = Vec::new();
    for w in bounds.windows(2) {
        let (hi, lo) = (w[0], w[1]);
        let zs = super::levels(hi, lo, stepdown);
        let active: Vec<Shape> = islands.iter().filter(|(_, t)| *t > lo + 1e-6).map(|(sh, _)| sh.clone()).collect();
        let o = pocket_core(su, tool, p, &active, feed, plunge, tool_stepover, &zs, hi)?;
        tp.moves.extend(o.toolpath.moves);
        for m in o.warnings {
            if !warnings.contains(&m) {
                warnings.push(m);
            }
        }
    }
    Ok(Out { toolpath: tp, warnings })
}

/// [`pocket_islands`] für einen Abschnitt: Ebenen `zs`, von `z_start` aus, diese Inseln.
#[allow(clippy::too_many_arguments)]
fn pocket_core(su: &Setup, tool: &Tool, p: &crate::program::PocketParams, islands: &[Shape], feed: f64, plunge: f64, tool_stepover: f64, zs: &[f64], z_start: f64) -> Result<Out, String> {
    const W: &str = "2D-Tasche";
    if !(p.stock_to_leave.is_finite() && p.stock_to_leave >= 0.0) {
        return Err(format!("{W}: Aufmaß darf nicht negativ sein"));
    }
    let frac = p.stepover.unwrap_or(tool_stepover);
    if !(frac.is_finite() && (0.05..=0.65).contains(&frac)) {
        return Err(format!("{W}: seitliche Zustellung muss zwischen 5 % und 65 % liegen"));
    }
    let r = tool.radius();
    let so = frac * tool.diameter;
    let a = p.stock_to_leave;
    let wall = r + a;
    let mut shapes = vec![p.shape.clone()];
    shapes.extend(islands.iter().cloned());
    let mut lines = Vec::with_capacity(shapes.len());
    for sh in &shapes {
        sh.validate().map_err(|e| format!("{W}: {e}"))?;
        lines.push(sh.outline().map_err(|e| format!("{W}: {e}"))?.polyline_step(0.3));
    }
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for q in &lines[0].pts {
        lo = [lo[0].min(q[0]), lo[1].min(q[1])];
        hi = [hi[0].max(q[0]), hi[1].max(q[1])];
    }
    let mut g = (so / 4.0).min(0.1);
    while ((hi[0] - lo[0]) / g + 6.0) * ((hi[1] - lo[1]) / g + 6.0) > 3_000_000.0 {
        g *= 1.25;
    }
    let nx = ((hi[0] - lo[0]) / g).ceil() as usize + 6;
    let ny = ((hi[1] - lo[1]) / g).ceil() as usize + 6;
    let (x0, y0) = (lo[0] - 3.0 * g, lo[1] - 3.0 * g);
    let node = |k: usize| [x0 + (k % nx) as f64 * g, y0 + (k / nx) as f64 * g];
    // Innen: in der Außenkette, in keiner Insel.
    let mut inside = vec![false; nx * ny];
    for j in 0..ny {
        let y = y0 + j as f64 * g;
        // Waagrechte Schnitte statt Punkt-in-Polygon für jeden Knoten.
        let mut xs: Vec<f64> = lines.iter().flat_map(|l| l.crossings_at(y)).collect();
        xs.sort_by(f64::total_cmp);
        for i in 0..nx {
            let x = x0 + i as f64 * g;
            inside[j * nx + i] = xs.iter().filter(|c| **c < x).count() % 2 == 1;
        }
    }
    let mut d = distance(&inside, nx, ny, g);
    // Nahe der Wand genau: Abstand zu den Ketten (Strecken in Fächern zu 2 mm).
    let bucket = 2.0;
    let (bx, by) = (((hi[0] - lo[0]) / bucket).ceil() as usize + 3, ((hi[1] - lo[1]) / bucket).ceil() as usize + 3);
    let mut fan: Vec<Vec<([f64; 2], [f64; 2])>> = vec![Vec::new(); bx * by];
    let cell = |q: [f64; 2]| (((q[0] - lo[0]) / bucket + 1.0).clamp(0.0, (bx - 1) as f64) as usize, ((q[1] - lo[1]) / bucket + 1.0).clamp(0.0, (by - 1) as f64) as usize);
    for l in &lines {
        let n = l.pts.len();
        for s in 0..n {
            let (pa, pb) = (l.pts[s], l.pts[(s + 1) % n]);
            let (ca, cb) = (cell(pa), cell(pb));
            for cy in ca.1.min(cb.1)..=ca.1.max(cb.1) {
                for cx in ca.0.min(cb.0)..=ca.0.max(cb.0) {
                    fan[cy * bx + cx].push((pa, pb));
                }
            }
        }
    }
    let band = wall + 4.0 * g;
    for k in 0..nx * ny {
        if !inside[k] || d[k] > band {
            continue;
        }
        let q = node(k);
        let reach = ((d[k] + 2.0 * g) / bucket).ceil() as isize + 1;
        let (cx, cy) = cell(q);
        let mut best = f64::MAX;
        for yy in (cy as isize - reach).max(0)..=(cy as isize + reach).min(by as isize - 1) {
            for xx in (cx as isize - reach).max(0)..=(cx as isize + reach).min(bx as isize - 1) {
                for (pa, pb) in &fan[yy as usize * bx + xx as usize] {
                    best = best.min(seg_dist(q, *pa, *pb));
                }
            }
        }
        if best < f64::MAX {
            d[k] = best;
        }
    }
    if !d.iter().any(|v| *v >= wall) {
        return Err(format!("{W}: Werkzeug Ø{:.1} passt nicht in die Tasche (Nut oder kleineres Werkzeug verwenden)", tool.diameter));
    }
    // Ringe: Höhenlinien d = Wand + k · Zustellung.
    struct Ring {
        level: usize,
        pts: Vec<[f64; 2]>,
    }
    let to_ring = |l: Loop, level: usize| -> Option<Ring> {
        // Bereich rechts → umdrehen: Wand links vom Werkzeug… Gleichlauf heißt Material rechts,
        // also Bereich links.
        let mut pts = simplify_closed(&l.pts, 0.004);
        if pts.len() < 3 {
            return None;
        }
        pts.reverse();
        Some(Ring { level, pts })
    };
    let mut rings: Vec<Ring> = Vec::new();
    let mut level = 0;
    loop {
        // Kleiner krummer Zuschlag: keine Höhenlinie genau auf Knoten (sonst zerfällt sie).
        let c = wall + level as f64 * so + 0.000_731 * g;
        let ls = iso_loops(&d, nx, ny, x0, y0, g, c);
        if ls.is_empty() {
            break;
        }
        rings.extend(ls.into_iter().filter_map(|l| to_ring(l, level)));
        level += 1;
    }
    // Mitte nicht erreicht? Abstand jedes Knotens zur nächsten Bahn; wo mehr als der Radius
    // (bis auf das Aufmaß soll alles weg), kommt ein Ring knapp unter dem Höchstwert dazu.
    let mut warnings = Vec::new();
    // Was ein runder Fräser überhaupt erreichen kann (scharfe Innenecken nicht): höchstens den
    // Radius von einer erlaubten Mittelpunktstelle weg.
    let not_center: Vec<bool> = d.iter().map(|v| *v < wall).collect();
    let to_center = distance(&not_center, nx, ny, g);
    for _ in 0..4 {
        let mut free = vec![true; nx * ny];
        for rg in &rings {
            let n = rg.pts.len();
            for s in 0..n {
                let (pa, pb) = (rg.pts[s], rg.pts[(s + 1) % n]);
                let steps = (seg_dist(pa, pb, pb) / (g * 0.5)).ceil().max(1.0) as usize;
                for t in 0..=steps {
                    let f = t as f64 / steps as f64;
                    let q = [pa[0] + (pb[0] - pa[0]) * f, pa[1] + (pb[1] - pa[1]) * f];
                    let (i, j) = (((q[0] - x0) / g).round() as usize, ((q[1] - y0) / g).round() as usize);
                    if i < nx && j < ny {
                        free[j * nx + i] = false;
                    }
                }
            }
        }
        let to_path = distance(&free, nx, ny, g);
        let miss: Vec<usize> = (0..nx * ny).filter(|k| inside[*k] && d[*k] > a + 0.05 && to_center[*k] <= r - 2.0 * g && to_path[*k] > r - 0.6 * g).collect();
        if miss.is_empty() {
            break;
        }
        // Je Fehlstelle der höchste Punkt; ein Ring um ihn knapp darunter.
        let k = *miss.iter().max_by(|x, y| d[**x].total_cmp(&d[**y])).unwrap_or(&miss[0]);
        let top_d = d[k];
        let c = (top_d - 0.4 * r).max(wall) + 0.000_731 * g;
        let q = node(k);
        let mut best: Option<Loop> = None;
        let mut best_area = f64::MAX;
        for l in iso_loops(&d, nx, ny, x0, y0, g, c) {
            let poly = crate::geom2d::Polyline { pts: l.pts.clone() };
            if !poly.contains(q) {
                continue;
            }
            let n = l.pts.len();
            let area = (0..n).map(|i| l.pts[i][0] * l.pts[(i + 1) % n][1] - l.pts[(i + 1) % n][0] * l.pts[i][1]).sum::<f64>().abs() / 2.0;
            if area < best_area {
                best_area = area;
                best = Some(l);
            }
        }
        let lvl = ((c - wall) / so).floor() as usize;
        match best.and_then(|l| to_ring(l, lvl + 1)) {
            Some(rg) => rings.push(rg),
            None => {
                warnings.push(format!("In der Tasche bleibt bei X{:.1} Y{:.1} ein Rest stehen (zu eng für das Werkzeug)", q[0], q[1]));
                break;
            }
        }
    }
    // Reihenfolge: von innen nach außen, ein Ring erst, wenn die Ringe innen daneben gefräst sind.
    let n = rings.len();
    let sample = |rg: &Ring| -> Vec<[f64; 2]> {
        let k = rg.pts.len().div_ceil(200).max(1);
        rg.pts.iter().step_by(k).copied().collect()
    };
    let samples: Vec<Vec<[f64; 2]>> = rings.iter().map(sample).collect();
    let near = |i: usize, j: usize| -> bool {
        let pj = &rings[j].pts;
        let m = pj.len();
        samples[i].iter().any(|q| (0..m).any(|s| seg_dist(*q, pj[s], pj[(s + 1) % m]) < so * 1.3 + 2.0 * g))
    };
    let mut inner: Vec<Vec<usize>> = vec![Vec::new(); n];
    for i in 0..n {
        for j in 0..n {
            if rings[j].level > rings[i].level && near(j, i) {
                inner[i].push(j);
            }
        }
    }
    let mut order = Vec::with_capacity(n);
    let mut done = vec![false; n];
    let mut pos = rings.iter().max_by_key(|rg| rg.level).map(|rg| rg.pts[0]).unwrap_or([0.0, 0.0]);
    for _ in 0..n {
        let next = (0..n)
            .filter(|i| !done[*i] && inner[*i].iter().all(|j| done[*j]))
            .min_by(|x, y| {
                let dx = rings[*x].pts.iter().map(|q| d2(*q, pos)).fold(f64::MAX, f64::min);
                let dy = rings[*y].pts.iter().map(|q| d2(*q, pos)).fold(f64::MAX, f64::min);
                dx.total_cmp(&dy)
            })
            .or_else(|| (0..n).find(|i| !done[*i]));
        let Some(i) = next else { break };
        done[i] = true;
        // Am Ring beim nächsten Punkt beginnen.
        let rg = &mut rings[i];
        let s = (0..rg.pts.len()).min_by(|x, y| d2(rg.pts[*x], pos).total_cmp(&d2(rg.pts[*y], pos))).unwrap_or(0);
        rg.pts.rotate_left(s);
        pos = rg.pts[0];
        order.push(i);
    }
    let paths: Vec<crate::geom2d::Path2> = rings
        .iter()
        .map(|rg| {
            let mut segs: Vec<crate::geom2d::Seg> = rg.pts[1..].iter().map(|q| crate::geom2d::Seg::Line { to: *q }).collect();
            segs.push(crate::geom2d::Seg::Line { to: rg.pts[0] });
            crate::geom2d::Path2 { start: rg.pts[0], segs }.fit_arcs(0.01)
        })
        .collect();
    // Gerade Verbindung nur über ein Band (≤ 1,5 Zustellungen) und ganz im Bereich.
    let in_region = |q: [f64; 2]| -> bool {
        let (i, j) = ((q[0] - x0) / g, (q[1] - y0) / g);
        if i < 0.0 || j < 0.0 {
            return false;
        }
        let (i, j) = (i.round() as usize, j.round() as usize);
        i < nx && j < ny && d[j * nx + i] >= wall - 1.5 * g
    };
    let straight = |pa: [f64; 2], pb: [f64; 2]| -> bool {
        let l = d2(pa, pb).sqrt();
        if l > 1.5 * so + 2.0 * g {
            return false;
        }
        let steps = (l / (g * 0.5)).ceil().max(1.0) as usize;
        (0..=steps).all(|t| {
            let f = t as f64 / steps as f64;
            in_region([pa[0] + (pb[0] - pa[0]) * f, pa[1] + (pb[1] - pa[1]) * f])
        })
    };
    let mut pen = Pen { tp: Toolpath::default(), at: [paths[order[0]].start[0], paths[order[0]].start[1], su.clearance], feed, plunge };
    pen.rapid(pen.at);
    let mut z_prev = z_start;
    let mut plunged = false;
    for &z in zs {
        let mut first = true;
        for &i in &order {
            let path = &paths[i];
            let st = path.start;
            if !first && straight([pen.at[0], pen.at[1]], st) {
                pen.line([st[0], st[1], z], feed);
            } else {
                // Neu ansetzen: hoch, rüber, bis über die letzte Ebene, dann mit Rampe am Ring.
                let up = su.retract.max(z_prev);
                pen.rapid([pen.at[0], pen.at[1], up]);
                pen.rapid([st[0], st[1], up]);
                let above = (z_prev + 1.0).min(up);
                pen.rapid([st[0], st[1], above]);
                pen.line([st[0], st[1], z_prev], plunge);
                let mut tp = std::mem::take(&mut pen.tp);
                // Kleiner Ring (kürzer als ein Werkzeugumfang): Helix daneben, wo Platz ist.
                let h = 0.5 * r;
                let d_at = |q: [f64; 2]| {
                    let (i, j) = (((q[0] - x0) / g).round().max(0.0) as usize, ((q[1] - y0) / g).round().max(0.0) as usize);
                    if i < nx && j < ny { d[j * nx + i] } else { 0.0 }
                };
                let helix = (path.length() < std::f64::consts::PI * tool.diameter)
                    .then(|| [[-h, 0.0], [h, 0.0], [0.0, -h], [0.0, h]].into_iter().map(|o| [st[0] + o[0], st[1] + o[1]]).find(|cq| d_at(*cq) >= wall + h + 2.0 * g))
                    .flatten()
                    .map(|cq| {
                        // Kreis um cq, der durch st geht (Anfang bei st).
                        let a = (st[1] - cq[1]).atan2(st[0] - cq[0]);
                        let opp = [cq[0] - h * a.cos(), cq[1] - h * a.sin()];
                        crate::geom2d::Path2 { start: st, segs: vec![crate::geom2d::Seg::Arc { to: opp, center: cq, cw: false }, crate::geom2d::Seg::Arc { to: st, center: cq, cw: false }] }
                    });
                let ramp_path = helix.as_ref().unwrap_or(path);
                if super::ramp_closed(&mut tp, ramp_path, z_prev, z, p.ramp_angle, feed).is_err() {
                    tp.line([st[0], st[1], z], plunge);
                    plunged = true;
                }
                pen.at = tp.last_point().unwrap_or([st[0], st[1], z]);
                pen.tp = tp;
                if (pen.at[0] - st[0]).abs() + (pen.at[1] - st[1]).abs() > 1e-6 {
                    pen.line([st[0], st[1], z], feed);
                }
            }
            first = false;
            let mut tp = std::mem::take(&mut pen.tp);
            super::follow(&mut tp, path, z, feed);
            pen.tp = tp;
            pen.at = [path.end()[0], path.end()[1], z];
        }
        z_prev = z;
    }
    pen.rapid([pen.at[0], pen.at[1], su.clearance]);
    if plunged {
        warnings.push("An einem sehr kleinen Ring taucht das Werkzeug senkrecht ein (keine Rampe möglich)".into());
    }
    Ok(Out { toolpath: pen.tp, warnings })
}

/// 22: Nuten nur knapp breiter als der Fräser – dort fräst er fast als Vollnut.
fn slot_note(slots: &[[f64; 2]], how: &str, tool: &Tool, warnings: &mut Vec<String>) {
    if slots.is_empty() {
        return;
    }
    let list: Vec<String> = slots.iter().take(6).map(|q| format!("X{:.1} Y{:.1}", q[0], q[1])).collect();
    let more = if slots.len() > 6 { format!(" und {} weitere", slots.len() - 6) } else { String::new() };
    warnings.push(format!(
        "{} Nut(en) nur knapp breiter als Ø{:.1} – dort fast Vollnut, {how}: {}{more}. Besser: kleinerer Fräser (dann normale Last) oder 2D ▾ → Nut.",
        slots.len(),
        tool.diameter,
        list.join(", ")
    ));
}

/// 21 (Analyse A6/B6): Stellen, an die das Werkzeug nicht hinkommt (Loch, enge Stelle) – sie
/// bleiben stehen; sagen, wo und was hilft.
fn small_note(small: &[([f64; 2], f64)], tool: &Tool, warnings: &mut Vec<String>) {
    if small.is_empty() {
        return;
    }
    let list: Vec<String> = small.iter().take(6).map(|(q, z)| format!("X{:.1} Y{:.1} (bis Z{:.1})", q[0], q[1], z)).collect();
    let more = if small.len() > 6 { format!(" und {} weitere", small.len() - 6) } else { String::new() };
    warnings.push(format!(
        "{} Stelle(n) zu eng für eine Rampe mit Ø{:.1} – dort bleibt Material stehen: {}{more}. Das seitliche Aufmaß zählt mit (Fräser + 2 × Aufmaß muss hineinpassen). Löcher: BOHREN ▾ → Bohrungserkennung legt Bohren bzw. Kreisförmig selbst an.",
        small.len(),
        tool.diameter,
        list.join(", ")
    ));
}

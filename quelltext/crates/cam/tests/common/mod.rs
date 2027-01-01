//! Gemeinsame Hilfen für die Tests ab Update 22 (aus `update21.rs` übernommen).
#![allow(dead_code, unused_imports)]

use solidjak_cam::linking::Linking;
use solidjak_cam::program::{Rough3DParams, Surface3DParams, SurfacePattern};
use solidjak_cam::stocksim::{SimCutter, Timeline, ZMap};
use solidjak_cam::surface::TriMesh;
use solidjak_cam::*;

pub type P3 = [f64; 3];

/// Ein Teil als Höhenfeld: über jedem Rasterquadrat (Kante `s`) eine waagrechte Fläche auf
/// `h(x, y)` (None: kein Teil), dazu die senkrechten Wände zwischen verschieden hohen
/// Nachbarn. Für Drop-Cutter und Simulation reicht das (Wände in Stufen von `s`).
pub fn height_mesh(h: &dyn Fn(f64, f64) -> Option<f64>, lo: [f64; 2], hi: [f64; 2], s: f64, bottom: f64) -> TriMesh {
    let nx = ((hi[0] - lo[0]) / s).round() as usize;
    let ny = ((hi[1] - lo[1]) / s).round() as usize;
    let cell = |i: isize, j: isize| -> f64 {
        if i < 0 || j < 0 || i >= nx as isize || j >= ny as isize {
            return bottom;
        }
        h(lo[0] + (i as f64 + 0.5) * s, lo[1] + (j as f64 + 0.5) * s).unwrap_or(bottom)
    };
    let mut t: Vec<[P3; 3]> = Vec::new();
    let quad = |t: &mut Vec<[P3; 3]>, a: P3, b: P3, c: P3, d: P3| {
        t.push([a, b, c]);
        t.push([a, c, d]);
    };
    for j in 0..ny as isize {
        for i in 0..nx as isize {
            let z = cell(i, j);
            let (x0, y0) = (lo[0] + i as f64 * s, lo[1] + j as f64 * s);
            let (x1, y1) = (x0 + s, y0 + s);
            if z > bottom {
                quad(&mut t, [x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]);
            }
            // Wände nach +X und +Y (und an den Rändern nach −X/−Y).
            let zx = cell(i + 1, j);
            if (zx - z).abs() > 1e-9 {
                let (a, b) = (z.min(zx), z.max(zx));
                quad(&mut t, [x1, y0, a], [x1, y1, a], [x1, y1, b], [x1, y0, b]);
            }
            let zy = cell(i, j + 1);
            if (zy - z).abs() > 1e-9 {
                let (a, b) = (z.min(zy), z.max(zy));
                quad(&mut t, [x0, y1, a], [x1, y1, a], [x1, y1, b], [x0, y1, b]);
            }
            if i == 0 && z > bottom {
                quad(&mut t, [x0, y0, bottom], [x0, y1, bottom], [x0, y1, z], [x0, y0, z]);
            }
            if j == 0 && z > bottom {
                quad(&mut t, [x0, y0, bottom], [x1, y0, bottom], [x1, y0, z], [x0, y0, z]);
            }
        }
    }
    TriMesh::new(t)
}

/// JAKs Platte (Analyse 13.12.): 80 × 50 × 10, Zapfen Ø24 × 10 mit Bohrung Ø8 durch, zwei
/// Durchgangslöcher Ø6,6; Rohteil +2 seitlich, +1 oben → Rohteil 84 × 54 × 21, Z 0 oben.
pub fn jak_plate() -> (TriMesh, Setup) {
    let h = |x: f64, y: f64| -> Option<f64> {
        let (px, py) = (x - 2.0, y - 2.0);
        if !(0.0..=80.0).contains(&px) || !(0.0..=50.0).contains(&py) {
            return None;
        }
        let r = |cx: f64, cy: f64| (px - cx).hypot(py - cy);
        if r(40.0, 25.0) < 4.0 || r(12.0, 25.0) < 3.3 || r(68.0, 25.0) < 3.3 {
            return None;
        }
        Some(if r(40.0, 25.0) <= 12.0 { -1.0 } else { -11.0 })
    };
    let mesh = height_mesh(&h, [0.0, 0.0], [84.0, 54.0], 0.25, -21.0);
    let su = Setup::new("Setup1", [84.0, 54.0, 21.0]);
    (mesh, su)
}

pub fn program(su: Setup, ops: Vec<Operation>) -> NcProgram {
    NcProgram { number: 1, name: "t".into(), comment: String::new(), machine: Machine::jak_mill(), setup: su, operations: ops }
}

/// Simuliert und gibt die Meldungen (Kollision im Eilgang, Teil verletzt …).
pub fn problems(p: &NcProgram, c: &program::Computed, mesh: &TriMesh) -> Vec<String> {
    let (run, marks) = solidjak_cam::ncread::of_program(p, c, &Default::default()).unwrap();
    let tl = Timeline::from_nc(&p.machine, &c.sections, &run, &marks, 0.5, 3_000_000).unwrap();
    let cut: Vec<SimCutter> = tl.sections.iter().map(|s| SimCutter::of(&s.tool)).collect();
    let mut z = ZMap::new(&p.setup.stock, 0.1, 4_000_000, Some(std::sync::Arc::new(mesh.clone())));
    let mut probs = Vec::new();
    z.run(&tl, &cut, 0, tl.steps.len(), &mut probs);
    probs.iter().map(|pr| format!("{} bei {:?}", pr.what, pr.p)).collect()
}

pub fn flat(lib: &ToolLibrary, d: f64) -> u32 {
    lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && (t.diameter - d).abs() < 1e-9).unwrap().number
}
pub fn ball(lib: &ToolLibrary, d: f64) -> u32 {
    lib.tools.iter().find(|t| t.kind == ToolKind::BallEndMill && (t.diameter - d).abs() < 1e-9).unwrap().number
}

pub fn adaptive(lib: &ToolLibrary, d: f64) -> Operation {
    let mut op = Operation::new(
        "Adaptiv",
        flat(lib, d),
        OperationKind::Rough3D(Rough3DParams { adaptive: true, top: None, bottom: None, stepdown: None, stepover: Some(d * 0.25), stock_radial: 0.3, stock_axial: 0.2, tolerance: 0.02, ramp_angle: 2.0, climb: true, fine_stepdown: None }),
    );
    op.linking = Some(Linking::standard(d));
    op
}


/// Höhe des Restmaterials nach der Simulation an Punkten.
pub fn heights_after(p: &NcProgram, c: &program::Computed, pts: &[[f64; 2]]) -> Vec<f32> {
    let (run, marks) = solidjak_cam::ncread::of_program(p, c, &Default::default()).unwrap();
    let tl = Timeline::from_nc(&p.machine, &c.sections, &run, &marks, 0.5, 3_000_000).unwrap();
    let cut: Vec<SimCutter> = tl.sections.iter().map(|s| SimCutter::of(&s.tool)).collect();
    let mut z = ZMap::new(&p.setup.stock, 0.1, 4_000_000, None);
    z.run(&tl, &cut, 0, tl.steps.len(), &mut Vec::new());
    pts.iter().map(|q| z.z_near(q[0], q[1])).collect()
}

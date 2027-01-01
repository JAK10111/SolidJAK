//! Solid JAK 20: die 3D-Kontur liegt genau an runden Wänden (vorher in Rasterstufen).

use solidjak_cam::program::{Surface3DParams, SurfacePattern};
use solidjak_cam::surface::TriMesh;
use solidjak_cam::*;

type P3 = [f64; 3];

fn block(lo: P3, hi: P3) -> Vec<[P3; 3]> {
    let p = |i: usize| [if i & 1 == 0 { lo[0] } else { hi[0] }, if i & 2 == 0 { lo[1] } else { hi[1] }, if i & 4 == 0 { lo[2] } else { hi[2] }];
    let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]];
    quads.iter().flat_map(|q| [[p(q[0]), p(q[1]), p(q[2])], [p(q[0]), p(q[2]), p(q[3])]]).collect()
}

/// Platte 60 × 40 × 10 mit rundem Zapfen R 12 × 5 (Mitte 35/25), 256 Facetten.
fn boss_part() -> TriMesh {
    let mut t = block([5.0, 5.0, -17.0], [65.0, 45.0, -7.0]);
    let (c, r, n) = ([35.0, 25.0], 12.0, 256);
    let p = |i: usize, z: f64| {
        let a = std::f64::consts::TAU * i as f64 / n as f64;
        [c[0] + r * a.cos(), c[1] + r * a.sin(), z]
    };
    for i in 0..n {
        let (a0, a1, b0, b1) = (p(i, -7.0), p(i + 1, -7.0), p(i, -2.0), p(i + 1, -2.0));
        t.push([a0, a1, b1]);
        t.push([a0, b1, b0]);
        t.push([[c[0], c[1], -2.0], b0, b1]);
    }
    TriMesh::new(t)
}

#[test]
fn contour_3d_runs_round_a_round_boss_without_steps() {
    let lib = ToolLibrary::standard(4150.0);
    let mesh = boss_part();
    let t = lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && t.diameter == 6.0).unwrap();
    let op = Operation::new(
        "3D-Kontur",
        t.number,
        OperationKind::Surface3D(Surface3DParams {
            pattern: SurfacePattern::Contour,
            top: None,
            bottom: None,
            stepover: Some(1.0),
            min_slope: 0.0,
            center: None,
            radius: None,
            tolerance: 0.01,
            stock_to_leave: 0.0,
            climb: true,
            crease: 20.0,
            steep_stepdown: None,
            shallow_parallel: false,
            avoid_flat: false,
            ref_tool: None,
            rest_min: 0.0,
            pencil_passes: 1,
        }),
    );
    let prog = NcProgram { number: 3001, name: "Test".into(), comment: String::new(), machine: Machine::jak_mill(), setup: Setup::new("Setup1", [70.0, 50.0, 17.0]), operations: vec![op] };
    let c = prog.compute_with(&lib, Some(&mesh)).unwrap();
    let tp = &c.sections[0].toolpath;
    let mut ds = Vec::new();
    for m in &tp.moves {
        if let Move::Linear { to, .. } = m {
            // Höhen am Zapfen, nur die Bahn um ihn herum.
            let d = (to[0] - 35.0).hypot(to[1] - 25.0);
            if to[2] < -2.5 && to[2] > -6.5 && d < 20.0 {
                ds.push(d);
            }
        }
    }
    assert!(ds.len() > 100, "{}", ds.len());
    let (lo, hi) = ds.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), d| (a.min(*d), b.max(*d)));
    // Werkzeugmitte 15 mm von der Mitte (Facetten: 12 · cos(π/256) innen, also bis 1 µm weniger).
    assert!(lo > 15.0 - 0.012 && hi < 15.0 + 0.012, "Abstand {lo} … {hi} statt 15");
}

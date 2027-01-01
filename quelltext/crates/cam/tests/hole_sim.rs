use solidjak_cam::geom2d::Shape;
use solidjak_cam::program::PocketParams;
use solidjak_cam::stocksim::{SimCutter, TILE, Timeline, ZMap};
use solidjak_cam::surface::TriMesh;
use solidjak_cam::*;

fn plate_with_hole(n: usize, c: [f64; 2], r: f64) -> TriMesh {
    let mut t = Vec::new();
    let pt = |i: usize, rr: f64, z: f64| {
        let a = std::f64::consts::TAU * (i % n) as f64 / n as f64;
        [c[0] + rr * a.cos(), c[1] + rr * a.sin(), z]
    };
    for i in 0..n {
        let (a, b) = (pt(i, r, 0.0), pt(i + 1, r, 0.0));
        let (qa, qb) = (pt(i, 300.0, 0.0), pt(i + 1, 300.0, 0.0));
        t.push([a, b, qb]);
        t.push([a, qb, qa]);
        let (ad, bd) = (pt(i, r, -10.0), pt(i + 1, r, -10.0));
        t.push([a, ad, bd]);
        t.push([a, bd, b]);
    }
    TriMesh::new(t)
}

#[test]
fn pocket_in_tessellated_hole() {
    // (Facets, pocket Ø, expect damage)
    let lib = ToolLibrary::standard(4150.0);
    let tool = lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && t.diameter == 10.0).unwrap();
    for (n, d, bad) in [(64, 40.0, false), (128, 40.0, false), (512, 40.0, false), (128, 41.0, true), (128, 40.4, true)] {
        let mesh = plate_with_hole(n, [75.0, 40.0], 20.0);
        let mut setup = Setup::new("Setup1", [150.0, 80.0, 10.0]);
        let _ = &mut setup;
        let p = NcProgram {
            number: 1, name: "t".into(), comment: String::new(), machine: Machine::jak_mill(), setup,
            operations: vec![Operation::new("2D-Tasche1", tool.number, OperationKind::Pocket2D(PocketParams { open_sides: false,
                shape: Shape::Circle { center: [75.0, 40.0], diameter: d }, top: None, depth: 10.0,
                stepdown: Some(2.0), stepover: None, stock_to_leave: 0.0, ramp_angle: 2.0 }))],
        };
        let c = p.compute_with(&lib, Some(&mesh)).unwrap();
        let tl = Timeline::build(&p.machine, &c.sections, p.setup.clearance, 0.5, 2_000_000).unwrap();
        let mut z = ZMap::new(&p.setup.stock, 0.25, 200_000, Some(std::sync::Arc::new(mesh.clone())));
        let mut probs = Vec::new();
        let cutters: Vec<SimCutter> = tl.sections.iter().map(|s| SimCutter::of(&s.tool)).collect();
        z.run(&tl, &cutters, 0, tl.steps.len() - 1, &mut probs);
        let sag = 20.0 * (1.0 - (std::f64::consts::PI / n as f64).cos());
        println!("n={n} Ø{d} Sehnenfehler={sag:.3} mm  Probleme={}", probs.len());
        assert_eq!(!probs.is_empty(), bad, "n={n} Ø{d}: {} Probleme", probs.len());
    }
}

/// Solid JAK 8: dieselbe Tasche mit feinem Raster (0,05 mm). Die runde Wand ist glatt: jeder
/// Punkt innerhalb Ø40 − 0,1 ist auf Tiefe, jeder außerhalb Ø40 + 0,1 unberührt, und das Loch
/// meldet keinen Fehlalarm. Nur die Kacheln, in denen gefräst wird, werden angelegt.
#[test]
fn fine_grid_gives_a_smooth_round_wall() {
    let lib = ToolLibrary::standard(4150.0);
    let tool = lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && t.diameter == 10.0).unwrap();
    let mesh = std::sync::Arc::new(plate_with_hole(256, [75.0, 40.0], 20.0));
    let setup = Setup::new("Setup1", [150.0, 80.0, 10.0]);
    let p = NcProgram {
        number: 1, name: "t".into(), comment: String::new(), machine: Machine::jak_mill(), setup,
        operations: vec![Operation::new("2D-Tasche1", tool.number, OperationKind::Pocket2D(PocketParams { open_sides: false,
            shape: Shape::Circle { center: [75.0, 40.0], diameter: 40.0 }, top: None, depth: 10.0,
            stepdown: Some(2.0), stepover: None, stock_to_leave: 0.0, ramp_angle: 2.0 }))],
    };
    let c = p.compute_with(&lib, Some(&mesh)).unwrap();
    let tl = Timeline::build(&p.machine, &c.sections, p.setup.clearance, 0.5, 2_000_000).unwrap();
    let t0 = std::time::Instant::now();
    let mut z = ZMap::new(&p.setup.stock, 0.05, 6_000_000, Some(mesh.clone()));
    assert!((z.g - 0.05).abs() < 1e-9, "Raster {}", z.g);
    let mut probs = Vec::new();
    let cutters: Vec<SimCutter> = tl.sections.iter().map(|s| SimCutter::of(&s.tool)).collect();
    z.run(&tl, &cutters, 0, tl.steps.len() - 1, &mut probs);
    println!("fein: {:.2} s, {} von {} Kacheln", t0.elapsed().as_secs_f64(), z.tiles_made(), z.tx * z.ty);
    assert!(probs.is_empty(), "{probs:?}");
    let (stock_bottom, stock_top) = (p.setup.stock.min[2] as f32, p.setup.stock.max[2] as f32);
    let mut worst_in: f32 = stock_bottom;
    for j in 0..z.ny {
        for i in 0..z.nx {
            let (x, y) = (z.x0 + i as f64 * z.g, z.y0 + j as f64 * z.g);
            let r = (x - 75.0).hypot(y - 40.0);
            let h = z.at(i, j);
            if r < 19.9 {
                worst_in = worst_in.max(h);
            } else if r > 20.1 {
                assert_eq!(h, stock_top, "außerhalb bei r={r:.3}");
            }
        }
    }
    assert!(worst_in <= -10.0 + 1e-3, "innen nicht auf Tiefe: {worst_in}");
    // Nur um die Tasche herum fein (Ø40 + Werkzeug): weit unter der Hälfte der Kacheln.
    assert!(z.tiles_made() * 4 < z.tx * z.ty, "{} von {}", z.tiles_made(), z.tx * z.ty);
    // Die Oberfläche hat für die unberührten Kacheln nur 2 Dreiecke.
    let tris = z.surface(1);
    assert!(tris.len() < z.tiles_made() * 2 * TILE * TILE + (z.tx * z.ty) * 2 + 4 * (z.nx + z.ny), "{}", tris.len());
}

/// Solid JAK 8: Halter-Kollision. Dieselbe Tasche Ø40 × 10, aber der Fräser ragt nur 8 mm aus
/// der Spannzange: die Spannmutter (ER32, Ø50) stößt unten auf das Rohteil neben der Tasche.
/// Mit 40 mm Ausspannlänge passt es.
#[test]
fn holder_hits_the_stock_when_the_tool_is_too_short() {
    let mut lib = ToolLibrary::standard(4150.0);
    let number = lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && t.diameter == 10.0).unwrap().number;
    for (stickout, hits) in [(8.0, true), (40.0, false)] {
        let mut t = lib.get(number).unwrap().clone();
        t.stickout = stickout;
        t.flute_length = t.flute_length.min(stickout);
        lib.put(t);
        let setup = Setup::new("Setup1", [150.0, 80.0, 10.0]);
        let p = NcProgram {
            number: 1, name: "t".into(), comment: String::new(), machine: Machine::jak_mill(), setup,
            operations: vec![Operation::new("2D-Tasche1", number, OperationKind::Pocket2D(PocketParams { open_sides: false,
                shape: Shape::Circle { center: [75.0, 40.0], diameter: 40.0 }, top: None, depth: 10.0,
                stepdown: Some(2.0), stepover: None, stock_to_leave: 0.0, ramp_angle: 2.0 }))],
        };
        let c = p.compute_with(&lib, None).unwrap();
        let tl = Timeline::build(&p.machine, &c.sections, p.setup.clearance, 0.5, 2_000_000).unwrap();
        let mut z = ZMap::new(&p.setup.stock, 0.25, 200_000, None);
        let mut probs = Vec::new();
        let cutters: Vec<SimCutter> = tl.sections.iter().map(|s| SimCutter::of(&s.tool)).collect();
        z.run(&tl, &cutters, 0, tl.steps.len() - 1, &mut probs);
        let holder = probs.iter().filter(|q| q.what == "Halter berührt Rohteil").count();
        println!("Ausspannlänge {stickout}: {holder} Halter-Meldungen, {:?}", probs.first());
        assert_eq!(holder > 0, hits, "Ausspannlänge {stickout}: {probs:?}");
    }
}

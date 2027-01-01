//! Solid JAK Stufe A3: 2D-Strategien schützen das Modell nicht (wie Fusion). Die Berechnung
//! warnt deshalb, wenn eine 2D-Bahn ins Teil fräst – JAKs Fall vom 26.11.2026: Platte mit
//! Zapfen, Adaptives 2D mit nur dem Außenrand („Flächenkontur“) räumt den Zapfen weg.

use solidjak_cam::geom2d::Shape;
use solidjak_cam::program::{Adaptive2DParams, ContourParams, Side, model_gouge};
use solidjak_cam::surface::TriMesh;
use solidjak_cam::*;

/// Box from `lo` to `hi` as 12 triangles.
fn block(lo: [f64; 3], hi: [f64; 3]) -> Vec<[[f64; 3]; 3]> {
    let p = |i: usize| [if i & 1 == 0 { lo[0] } else { hi[0] }, if i & 2 == 0 { lo[1] } else { hi[1] }, if i & 4 == 0 { lo[2] } else { hi[2] }];
    let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]];
    quads.iter().flat_map(|q| [[p(q[0]), p(q[1]), p(q[2])], [p(q[0]), p(q[2]), p(q[3])]]).collect()
}

/// Platte 80 × 50 (Z −22 … −10) mit Zapfen Ø24 (Z −10 … 0) bei 40/25 – Rohteil 80 × 50 × 22.
fn plate_with_boss() -> TriMesh {
    let mut t = block([0.0, 0.0, -22.0], [80.0, 50.0, -10.0]);
    let (c, r, n) = ([40.0, 25.0], 12.0, 128);
    let pt = |i: usize, z: f64| {
        let a = std::f64::consts::TAU * (i % n) as f64 / n as f64;
        [c[0] + r * a.cos(), c[1] + r * a.sin(), z]
    };
    for i in 0..n {
        let (a, b) = (pt(i, 0.0), pt(i + 1, 0.0));
        t.push([[c[0], c[1], 0.0], a, b]);
        let (ad, bd) = (pt(i, -10.0), pt(i + 1, -10.0));
        t.push([a, ad, bd]);
        t.push([a, bd, b]);
    }
    TriMesh::new(t)
}

fn program(op: Operation) -> NcProgram {
    NcProgram { number: 1, name: "A3".into(), comment: String::new(), machine: Machine::jak_mill(), setup: Setup::new("Setup1", [80.0, 50.0, 22.0]), operations: vec![op] }
}

fn mill(lib: &ToolLibrary, d: f64) -> u32 {
    lib.tools.iter().filter(|t| t.kind == ToolKind::FlatEndMill).min_by(|a, b| (a.diameter - d).abs().total_cmp(&(b.diameter - d).abs())).unwrap().number
}

fn adaptive(outline_only: bool, lib: &ToolLibrary) -> NcProgram {
    let p = Adaptive2DParams { open_sides: false,
        shape: Shape::Rect { min: [0.0, 0.0], max: [80.0, 50.0], corner_radius: 0.0 },
        top: None,
        depth: 10.0,
        stepdown: Some(2.0),
        stepover: Some(2.0),
        stock_to_leave: 0.0,
        ramp_angle: 2.0,
        climb: true,
        stock_contours: false,
        tolerance: 0.01,
        order_by_depth: false,
    };
    let mut op = Operation::new("Adaptiv", mill(lib, 12.0), OperationKind::Adaptive2D(p));
    if !outline_only {
        op.more_shapes.push(Shape::Circle { center: [40.0, 25.0], diameter: 24.0 });
    }
    program(op)
}

#[test]
fn outline_only_warns_that_the_boss_is_milled_away() {
    let lib = ToolLibrary::standard(4150.0);
    let mesh = plate_with_boss();
    let c = adaptive(true, &lib).compute_with(&lib, Some(&mesh)).unwrap();
    let w: Vec<_> = c.warnings.iter().filter(|w| w.contains("ins Teil")).collect();
    assert_eq!(w.len(), 1, "{:?}", c.warnings);
    // Bis zur Plattenoberseite gefräst: der Zapfen (10 mm hoch) ist weg.
    let g = model_gouge(&c.sections[0].toolpath, lib.get(mill(&lib, 12.0)).unwrap(), &mesh).unwrap();
    assert!((g.depth - 10.0).abs() < 0.2, "Tiefe {}", g.depth);
    // Werkzeugmitte höchstens einen Fräserradius (6) neben dem Zapfen (R12).
    assert!(((g.at[0] - 40.0).powi(2) + (g.at[1] - 25.0).powi(2)).sqrt() < 18.0, "Stelle {:?}", g.at);
}

#[test]
fn boss_as_island_gives_no_warning() {
    let lib = ToolLibrary::standard(4150.0);
    let mesh = plate_with_boss();
    let c = adaptive(false, &lib).compute_with(&lib, Some(&mesh)).unwrap();
    assert!(!c.warnings.iter().any(|w| w.contains("ins Teil")), "{:?}", c.warnings);
}

#[test]
fn contour_touching_the_boss_wall_is_fine_one_mm_closer_is_not() {
    let lib = ToolLibrary::standard(4150.0);
    let mesh = plate_with_boss();
    for (d, bad) in [(24.0, false), (22.0, true)] {
        let p = ContourParams {
            shape: Shape::Circle { center: [40.0, 25.0], diameter: d },
            side: Side::Outside,
            top: None,
            depth: 10.0,
            stepdown: Some(2.0),
            stock_to_leave: 0.0,
            ramp_angle: 2.0,
            climb: true,
            tabs: None,
            skip_narrow: false,
        };
        let c = program(Operation::new("Kontur", mill(&lib, 10.0), OperationKind::Contour2D(p))).compute_with(&lib, Some(&mesh)).unwrap();
        let hit = c.warnings.iter().any(|w| w.contains("ins Teil"));
        assert_eq!(hit, bad, "Ø{d}: {:?}", c.warnings);
    }
}

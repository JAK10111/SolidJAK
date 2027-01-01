//! Solid JAK Update 10: Kreisförmig, Gewinde, Gravieren – geprüft an den Bahnen selbst
//! (Radien, Höhen, Drehrichtung) und am G-Code.

use solidjak_cam::kinematics::sample;
use solidjak_cam::post::mach4::{Mach4Options, post};
use solidjak_cam::program::{CircularParams, EngraveParams, ThreadParams};
use solidjak_cam::toolpath::Move;
use solidjak_cam::*;

fn lib() -> ToolLibrary {
    ToolLibrary::standard(4150.0)
}

fn tool(lib: &ToolLibrary, kind: ToolKind, d: f64) -> u32 {
    lib.tools.iter().filter(|t| t.kind == kind).min_by(|a, b| (a.diameter - d).abs().total_cmp(&(b.diameter - d).abs())).unwrap().number
}

fn program(op: Operation) -> NcProgram {
    NcProgram { number: 1, name: "U10".into(), comment: String::new(), machine: Machine::jak_mill(), setup: Setup::new("Setup1", [80.0, 50.0, 20.0]), operations: vec![op] }
}

/// Größter/kleinster Abstand der Schnittpunkte von `c` in XY und tiefstes Z.
fn radii(tp: &Toolpath, c: [f64; 2]) -> (f64, f64, f64) {
    let pts = sample(tp, [c[0], c[1], 20.0], 0.2, 2_000_000).unwrap();
    let (mut lo, mut hi, mut zmin) = (f64::MAX, 0.0_f64, f64::MAX);
    for (p, rapid) in pts {
        if rapid {
            continue;
        }
        let d = ((p[0] - c[0]).powi(2) + (p[1] - c[1]).powi(2)).sqrt();
        lo = lo.min(d);
        hi = hi.max(d);
        zmin = zmin.min(p[2]);
    }
    (lo, hi, zmin)
}

#[test]
fn circular_hole_reaches_size_with_climb_arcs() {
    let lib = lib();
    let t = tool(&lib, ToolKind::FlatEndMill, 8.0);
    let d = lib.get(t).unwrap().diameter;
    let p = CircularParams {
        holes: vec![[40.0, 25.0]],
        diameter: 30.0,
        boss: false,
        outer: None,
        top: None,
        depth: 6.0,
        stepdown: Some(2.0),
        stepover: Some(3.0),
        stock_to_leave: 0.0,
        ramp_angle: 3.0,
        climb: true,
    };
    let prog = program(Operation::new("K", t, OperationKind::Circular(p)));
    let c = prog.compute(&lib).unwrap();
    let tp = &c.sections[0].toolpath;
    let (_, hi, zmin) = radii(tp, [40.0, 25.0]);
    assert!((hi - (15.0 - d / 2.0)).abs() < 0.01, "Fertigradius {hi}");
    assert!((zmin + 6.0).abs() < 1e-6, "Tiefe {zmin}");
    // Innen Gleichlauf = gegen den Uhrzeigersinn: alle Bögen G3.
    assert!(tp.moves.iter().all(|m| !matches!(m, Move::Arc { clockwise: true, .. })));
    let g = &post(&prog, &c, &Mach4Options::default())[0].content;
    assert!(g.contains("G3") && !g.contains("G2 "), "nur G3 erwartet");
}

#[test]
fn circular_boss_ends_outside_the_boss() {
    let lib = lib();
    let t = tool(&lib, ToolKind::FlatEndMill, 10.0);
    let d = lib.get(t).unwrap().diameter;
    let p = CircularParams {
        holes: vec![[40.0, 25.0]],
        diameter: 20.0,
        boss: true,
        outer: Some(40.0),
        top: None,
        depth: 5.0,
        stepdown: Some(2.5),
        stepover: Some(4.0),
        stock_to_leave: 0.2,
        ramp_angle: 3.0,
        climb: true,
    };
    let c = program(Operation::new("Z", t, OperationKind::Circular(p))).compute(&lib).unwrap();
    let tp = &c.sections[0].toolpath;
    let (lo, hi, zmin) = radii(tp, [40.0, 25.0]);
    assert!((lo - (10.0 + d / 2.0 + 0.2)).abs() < 0.01, "innerster Radius {lo}");
    assert!(hi + d / 2.0 >= 20.0 - 1e-6, "räumt bis zum Rohteil-Ø 40 ({hi})");
    // Nie senkrecht ins Volle: jede Absenkung unter die Obere Höhe ist ein Bogen (Helix).
    let mut z = 1e9;
    for m in &tp.moves {
        if let Move::Linear { to, .. } = m {
            assert!(!(to[2] < z - 1e-9 && to[2] < -1e-9), "senkrechte Absenkung nach Z {}", to[2]);
        }
        z = match m {
            Move::Rapid(p) => p[2],
            Move::Linear { to, .. } | Move::Arc { to, .. } => to[2],
            Move::Drill { .. } => z,
        };
    }
    assert!((zmin + 5.0).abs() < 1e-6);
    // Außen Gleichlauf = im Uhrzeigersinn.
    assert!(tp.moves.iter().all(|m| !matches!(m, Move::Arc { clockwise: false, .. })));
}

#[test]
fn thread_m10_inside_is_a_right_hand_helix_upwards() {
    let lib = lib();
    let t = tool(&lib, ToolKind::ThreadMill, 7.9);
    let r = lib.get(t).unwrap().diameter / 2.0;
    let p = ThreadParams { holes: vec![[40.0, 25.0]], diameter: 10.0, pitch: 1.5, internal: true, right_hand: true, top: None, depth: 12.0, passes: 2 };
    let c = program(Operation::new("G", t, OperationKind::Thread(p))).compute(&lib).unwrap();
    let tp = &c.sections[0].toolpath;
    let (_, hi, zmin) = radii(tp, [40.0, 25.0]);
    assert!((hi - (5.0 - r)).abs() < 1e-6, "volle Tiefe: Werkzeug reicht bis Ø10 ({hi})");
    assert!((zmin + 12.0).abs() < 1e-6, "12 mm = 8 Steigungen ({zmin})");
    // Gegen den Uhrzeigersinn, Z steigt je halbe Umdrehung um P/2.
    let arcs: Vec<(f64, bool)> = tp.moves.iter().filter_map(|m| if let Move::Arc { to, clockwise, .. } = m { Some((to[2], *clockwise)) } else { None }).collect();
    assert!(arcs.iter().all(|a| !a.1));
    assert!(arcs.windows(2).take(15).all(|w| (w[1].0 - w[0].0 - 0.75).abs() < 1e-9), "Steigung 1,5 je Umdrehung");
    assert!(c.warnings.iter().any(|w| w.contains("Kernloch")), "{:?}", c.warnings);
    // 13 mm = 8,67 Steigungen → 9 Umdrehungen, aber nie unter die Endhöhe.
    let p13 = ThreadParams { holes: vec![[40.0, 25.0]], diameter: 10.0, pitch: 1.5, internal: true, right_hand: true, top: None, depth: 13.0, passes: 1 };
    let c = program(Operation::new("G", t, OperationKind::Thread(p13))).compute(&lib).unwrap();
    let (_, _, zmin) = radii(&c.sections[0].toolpath, [40.0, 25.0]);
    assert!((zmin + 13.0).abs() < 1e-6, "nicht tiefer als die Endhöhe ({zmin})");
}

#[test]
fn thread_needs_a_thread_mill_and_fits_the_core_hole() {
    let lib = lib();
    let mill = tool(&lib, ToolKind::FlatEndMill, 8.0);
    let p = ThreadParams { holes: vec![[40.0, 25.0]], diameter: 10.0, pitch: 1.5, internal: true, right_hand: true, top: None, depth: 10.0, passes: 1 };
    let e = program(Operation::new("G", mill, OperationKind::Thread(p.clone()))).compute(&lib).unwrap_err();
    assert!(e.contains("Gewindefräser"), "{e}");
    let big = tool(&lib, ToolKind::ThreadMill, 7.9);
    let small = ThreadParams { diameter: 6.0, pitch: 1.0, ..p };
    let e = program(Operation::new("G", big, OperationKind::Thread(small))).compute(&lib).unwrap_err();
    assert!(e.contains("passt nicht"), "{e}");
}

#[test]
fn thread_outside_runs_clockwise_downwards() {
    let lib = lib();
    let t = tool(&lib, ToolKind::ThreadMill, 7.9);
    let p = ThreadParams { holes: vec![[40.0, 25.0]], diameter: 20.0, pitch: 2.5, internal: false, right_hand: true, top: None, depth: 10.0, passes: 1 };
    let c = program(Operation::new("A", t, OperationKind::Thread(p))).compute(&lib).unwrap();
    // Die Gewindebögen um die Bolzenmitte (21: dazu je ein Halbkreis hinein und hinaus).
    let all: Vec<(f64, bool, [f64; 2])> = c.sections[0].toolpath.moves.iter().filter_map(|m| if let Move::Arc { to, clockwise, center, .. } = m { Some((to[2], *clockwise, *center)) } else { None }).collect();
    let arcs: Vec<(f64, bool)> = all.iter().filter(|a| (a.2[0] - 40.0).abs() < 1e-9 && (a.2[1] - 25.0).abs() < 1e-9).map(|a| (a.0, a.1)).collect();
    assert_eq!(all.len(), arcs.len() + 2, "tangential hinein und hinaus");
    assert!(arcs.iter().all(|a| a.1), "außen Gleichlauf = G2");
    assert!(arcs.windows(2).all(|w| w[1].0 < w[0].0), "Rechtsgewinde außen von oben nach unten");
}

#[test]
fn engrave_follows_the_line_at_depth() {
    let lib = lib();
    let t = tool(&lib, ToolKind::ChamferMill, 10.0);
    let p = EngraveParams { shape: Shape::Rect { min: [10.0, 10.0], max: [70.0, 40.0], corner_radius: 3.0 }, top: None, depth: 0.3, stepdown: None, ramp_angle: 2.0, climb: true };
    let c = program(Operation::new("Gr", t, OperationKind::Engrave(p))).compute(&lib).unwrap();
    let pts = sample(&c.sections[0].toolpath, [40.0, 25.0, 20.0], 0.2, 2_000_000).unwrap();
    let zmin = pts.iter().filter(|p| !p.1).map(|p| p.0[2]).fold(f64::MAX, f64::min);
    assert!((zmin + 0.3).abs() < 1e-6);
    // Spitze auf der Linie: kein Schnittpunkt weiter als 0,01 vom Rechteckrand weg (Ecken mit Radius ausgenommen).
    for (p, rapid) in pts {
        if rapid || p[2] > -0.29 {
            continue;
        }
        let on_x = (p[0] - 10.0).abs() < 0.01 || (p[0] - 70.0).abs() < 0.01;
        let on_y = (p[1] - 10.0).abs() < 0.01 || (p[1] - 40.0).abs() < 0.01;
        let corner = (p[0] < 13.0 || p[0] > 67.0) && (p[1] < 13.0 || p[1] > 37.0);
        assert!(on_x || on_y || corner, "neben der Linie: {p:?}");
    }
    // 27: eine richtige Gravur ist keine Warnung wert (die Breite steht im Dialog) …
    assert!(!c.warnings.iter().any(|w| w.contains("breit")), "{:?}", c.warnings);
    // … eine breiter als das Werkzeug schon.
    let deep = EngraveParams { shape: Shape::Rect { min: [10.0, 10.0], max: [70.0, 40.0], corner_radius: 3.0 }, top: None, depth: 8.0, stepdown: Some(2.0), ramp_angle: 2.0, climb: true };
    let c = program(Operation::new("Gr", t, OperationKind::Engrave(deep))).compute(&lib).unwrap();
    assert!(c.warnings.iter().any(|w| w.contains("breiter als das Werkzeug")), "{:?}", c.warnings);
}

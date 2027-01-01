//! Update 25: Fehler aus der Prüfung von Update 24.

mod common;

use solidjak_cam::linking::Linking;
use solidjak_cam::post::mach4::{Mach4Options, post};
use solidjak_cam::program::*;
use solidjak_cam::stocksim::{self, SimCutter, Timeline, ZMap};
use solidjak_cam::toolpath::DrillCycle;
use solidjak_cam::*;

const C: [f64; 2] = [40.0, 30.0];

fn lib() -> ToolLibrary {
    ToolLibrary::standard(4150.0)
}

fn number(kind: ToolKind, d: f64) -> u32 {
    lib().tools.iter().find(|t| t.kind == kind && (t.diameter - d).abs() < 1e-9).map(|t| t.number).unwrap_or_else(|| panic!("{kind:?} Ø{d}"))
}

fn flat(d: f64) -> u32 {
    number(ToolKind::FlatEndMill, d)
}

fn prog(operations: Vec<Operation>) -> NcProgram {
    NcProgram { number: 1, name: "t".into(), comment: String::new(), machine: Machine::jak_mill(), setup: Setup::new("S", [80.0, 60.0, 20.0]), operations }
}

fn fresh(p: &NcProgram) -> ZMap {
    ZMap::new(&p.setup.stock, 0.1, 4_000_000, None)
}

/// Rechnen und prüfen wie bei der NC-Ausgabe: streift ein Eilgang einen Rest, noch einmal mit
/// mehr Abstand.
fn check(p: &NcProgram) -> Result<Computed, String> {
    let c = p.compute(&lib())?;
    match preflight::check(p, &c, &Mach4Options::default(), fresh(p)) {
        Err(e) if preflight::rapid_hit(&e) => {
            let c = p.compute_guarded(&lib(), None, None, true)?;
            preflight::check(p, &c, &Mach4Options::default(), fresh(p)).map(|()| c)
        }
        r => r.map(|()| c),
    }
}

fn circle(d: f64) -> Shape {
    Shape::Circle { center: C, diameter: d }
}

fn contour(shape: Shape, side: Side, depth: f64, stepdown: f64, tabs: Option<Tabs>) -> OperationKind {
    OperationKind::Contour2D(ContourParams { shape, side, top: None, depth, stepdown: Some(stepdown), stock_to_leave: 0.0, ramp_angle: 2.0, climb: true, tabs, skip_narrow: false })
}

fn pocket(d: f64, depth: f64) -> OperationKind {
    OperationKind::Pocket2D(PocketParams { shape: circle(d), top: None, depth, stepdown: None, stepover: None, stock_to_leave: 0.0, ramp_angle: 2.0, open_sides: false })
}

fn drill(tool: u32, depth: f64, cycle: DrillCycle, chip_back: f64, through: bool) -> Operation {
    let kind = DrillParams { holes: vec![C], top: None, depth, tip_through: through, cycle, peck: None, chip_back, optimize_order: true, breakthrough: if through { 0.5 } else { 0.0 } };
    Operation::new("Bohren", tool, OperationKind::Drilling(kind))
}

/// Alle Punkte der Vorschubwege eines Abschnitts (Bögen fein geteilt).
fn cut_points(c: &Computed) -> Vec<[f64; 3]> {
    let mut out = Vec::new();
    let mut at = [0.0; 3];
    for m in c.sections.iter().flat_map(|s| s.toolpath.expanded().moves) {
        match m {
            Move::Rapid(p) => at = p,
            Move::Linear { to, .. } => {
                out.extend((0..=20).map(|k| std::array::from_fn(|i| at[i] + (to[i] - at[i]) * f64::from(k) / 20.0)));
                at = to;
            }
            Move::Arc { to, center, clockwise, .. } => {
                let r = (at[0] - center[0]).hypot(at[1] - center[1]);
                let a0 = (at[1] - center[1]).atan2(at[0] - center[0]);
                let a1 = (to[1] - center[1]).atan2(to[0] - center[0]);
                let sign = if clockwise { -1.0 } else { 1.0 };
                let mut sweep = (sign * (a1 - a0)).rem_euclid(std::f64::consts::TAU);
                if sweep < 1e-9 {
                    sweep = std::f64::consts::TAU;
                }
                for k in 0..=60 {
                    let t = f64::from(k) / 60.0;
                    let a = a0 + sign * sweep * t;
                    out.push([center[0] + r * a.cos(), center[1] + r * a.sin(), at[2] + (to[2] - at[2]) * t]);
                }
                at = to;
            }
            Move::Drill { .. } => unreachable!(),
        }
    }
    out
}

/// Wie weit ein Fräser vom Radius `r` über den Kreis Ø`d` hinausschneidet.
fn beyond(c: &Computed, d: f64, r: f64) -> f64 {
    cut_points(c).iter().filter(|p| p[2] < -1e-6).map(|p| (p[0] - C[0]).hypot(p[1] - C[1]) + r - d / 2.0).fold(f64::NEG_INFINITY, f64::max)
}

#[test]
fn a_bore_wider_than_twice_the_cutter_never_crosses_its_core() {
    for (d, hole, depth) in [(8.0, 30.0, 19.0), (6.0, 20.0, 15.0), (8.0, 18.0, 19.0), (6.0, 12.5, 10.0)] {
        let p = prog(vec![Operation::new("Bohrfräsen", flat(d), OperationKind::Bore(BoreParams { holes: vec![C], diameter: hole, top: None, depth, pitch: None, stock_to_leave: 0.0 }))]);
        let c = check(&p).unwrap_or_else(|e| panic!("Ø{d} in Ø{hole}: {e}"));
        let ring = (hole - d) / 2.0;
        for q in cut_points(&c).iter().filter(|q| q[2] < -1e-6) {
            let rho = (q[0] - C[0]).hypot(q[1] - C[1]);
            assert!(rho > d / 2.0 - 0.02 && rho < ring + 0.01, "Ø{d} in Ø{hole}: Fräsermitte bei {rho:.2} mm auf Z{:.2}", q[2]);
        }
    }
}

#[test]
fn leads_of_an_inside_contour_stay_off_the_wall() {
    for d in [5.0, 8.0, 10.0, 12.0] {
        for ratio in [1.3, 1.5, 1.8, 1.9, 1.95, 2.0, 2.1, 3.0] {
            let mut op = Operation::new("Kontur", flat(d), contour(circle(d * ratio), Side::Inside, 6.0, 2.0, None));
            op.linking = Some(Linking::standard(d));
            let c = check(&prog(vec![op])).unwrap_or_else(|e| panic!("Ø{d} × {ratio}: {e}"));
            let w = beyond(&c, d * ratio, d / 2.0);
            assert!(w < 0.011, "Ø{d} in Ø{:.2}: {w:.3} mm in die Wand", d * ratio);
        }
    }
}

#[test]
fn adaptive_clearing_stays_inside_a_narrow_circle() {
    for (d, hole) in [(6.0, 8.86), (5.0, 8.2), (8.0, 13.0)] {
        for part in [0.1, 0.2, 0.3, 0.45] {
            let kind = Adaptive2DParams {
                shape: circle(hole), top: None, depth: 3.3, stepdown: Some(1.0), stepover: Some(d * part), stock_to_leave: 0.0, ramp_angle: 3.0,
                climb: true, stock_contours: false, tolerance: 0.02, order_by_depth: false, open_sides: false,
            };
            let mut op = Operation::new("Adaptiv", flat(d), OperationKind::Adaptive2D(kind));
            op.linking = Some(Linking::standard(d));
            let c = check(&prog(vec![op])).unwrap_or_else(|e| panic!("Ø{d} in Ø{hole}: {e}"));
            let w = beyond(&c, hole, d / 2.0);
            assert!(w < 0.03, "Ø{d} in Ø{hole}, Zustellung {part}: {w:.3} mm in die Wand");
        }
    }
}

/// Mit und ohne Anfahrbögen bleibt am Teil dasselbe stehen: kein Haltesteg wird angeschnitten.
#[test]
fn leads_never_cut_a_holding_tab() {
    for (d, part, stepdown, width, spacing, climb) in [(10.0, 32.74, 0.58, 2.58, 22.02, false), (12.0, 32.56, 1.29, 3.64, 20.91, true), (8.0, 25.0, 1.5, 4.0, 34.0, true)] {
        for triangular in [false, true] {
            let tabs = Tabs { width, height: 3.776, spacing, triangular, points: vec![] };
            let left = |linking: Option<Linking>| {
                let mut op = Operation::new("Kontur", flat(d), contour(circle(part), Side::Outside, 9.44, stepdown, Some(tabs.clone())));
                if let OperationKind::Contour2D(c) = &mut op.kind {
                    c.climb = climb;
                    c.ramp_angle = 5.0;
                }
                op.linking = linking;
                let p = prog(vec![op]);
                let c = p.compute(&lib()).unwrap();
                let tl = Timeline::build(&p.machine, &c.sections, p.setup.clearance, 0.25, 1_500_000).unwrap();
                let cutters: Vec<SimCutter> = tl.sections.iter().map(SimCutter::of_part).collect();
                let mut z = fresh(&p);
                z.run(&tl, &cutters, 0, tl.steps.len(), &mut Vec::new());
                z
            };
            let (with, without) = (left(Some(Linking::standard(d))), left(None));
            for j in 0..with.ny {
                for i in 0..with.nx {
                    let q = [with.x0 + i as f64 * with.g, with.y0 + j as f64 * with.g];
                    let rho = (q[0] - C[0]).hypot(q[1] - C[1]) - part / 2.0;
                    // Der Bereich dicht am Teil, wo der Steg es hält.
                    if (0.1..0.6).contains(&rho) {
                        let gone = without.at(i, j) - with.at(i, j);
                        assert!(gone < 0.3, "Ø{d} um Ø{part}, Abstand {spacing}, dreieckig {triangular}: Steg bei {q:.1?} um {gone:.2} mm angeschnitten");
                    }
                }
            }
        }
    }
}

#[test]
fn what_jak_does_every_day_is_not_blocked() {
    // Durchgangsloch ohne eingetragenes Spannmittel.
    check(&prog(vec![drill(number(ToolKind::Drill, 8.5), 20.0, DrillCycle::ChipBreak, 0.1, true)])).expect("Durchgangsloch");
    // Viel zu tief bleibt gesperrt.
    assert!(check(&prog(vec![drill(number(ToolKind::Drill, 8.5), 30.0, DrillCycle::ChipBreak, 0.1, true)])).is_err());
    // Ein kurzer Fräser unten in einer schon geräumten Tasche.
    let mut low = contour(circle(40.0), Side::Inside, 2.0, 2.0, None);
    if let OperationKind::Contour2D(c) = &mut low {
        c.top = Some(-14.0);
    }
    let deep = Operation::new("Unten", flat(6.0), low);
    check(&prog(vec![Operation::new("Tasche", flat(10.0), pocket(58.0, 14.0)), deep])).expect("geräumte Tasche");
}

#[test]
fn a_cut_deeper_than_the_flutes_is_still_refused() {
    let t = lib().tools.into_iter().find(|t| t.kind == ToolKind::FlatEndMill && t.diameter == 6.0).unwrap();
    let depth = (t.flute_length + 2.0).min(19.0);
    assert!(depth > t.flute_length + 0.5);
    let e = check(&prog(vec![Operation::new("K", t.number, contour(circle(30.0), Side::Outside, depth, depth, None))])).expect_err("zu tief");
    assert!(e.contains(stocksim::TOO_DEEP) || e.contains("über Schneidenlänge") || e.contains("Schaft"), "{e}");
}

/// Ein Bogen, dessen Anfang und Ende gerundet gleich sind, wäre für Mach4 ein Vollkreis.
#[test]
fn no_arc_starts_and_ends_at_the_same_rounded_point() {
    let mut tested = 0;
    for step in [0.0003, 0.0008, 0.0012, 0.005] {
        let mut s = check(&prog(vec![Operation::new("K", flat(6.0), pocket(30.0, 1.0))])).unwrap();
        let sec = &mut s.sections[0];
        let from = [C[0] + 7.0, C[1], -1.0];
        let a = step / 7.0;
        sec.toolpath.moves = vec![
            Move::Rapid([from[0], from[1], 5.0]),
            Move::Linear { to: from, feed: 100.0 },
            Move::Arc { to: [C[0] + 7.0 * f64::cos(a), C[1] + 7.0 * f64::sin(a), -1.0], center: C, clockwise: false, feed: 100.0 },
            Move::Linear { to: [C[0], C[1], -1.0], feed: 100.0 },
            Move::Rapid([C[0], C[1], 5.0]),
        ];
        let p = prog(vec![]);
        let code = post(&p, &s, &Mach4Options::default())[0].content.clone();
        assert!(!code.lines().any(|l| l.contains("G3 ") || l.contains("G2 ")), "{step}: {code}");
        preflight::check(&p, &s, &Mach4Options::default(), fresh(&p)).unwrap_or_else(|e| panic!("{step}: {e}"));
        tested += 1;
    }
    assert_eq!(tested, 4);
}

/// Tiefbohren mit Rückzug 0: der Eilgang zurück ins Loch endet über dem Grund.
#[test]
fn deep_drilling_never_rapids_onto_the_bottom() {
    let c = check(&prog(vec![drill(number(ToolKind::Drill, 5.0), 15.0, DrillCycle::Deep, 0.0, false)])).expect("Tiefbohren");
    let mut deepest = 0.0_f64;
    for m in c.sections[0].toolpath.expanded().moves {
        match m {
            Move::Rapid(p) => assert!(p[2] > deepest + 0.09 || p[2] >= 0.0, "Eilgang auf Z{} bei Tiefe {deepest}", p[2]),
            Move::Linear { to, .. } => deepest = deepest.min(to[2]),
            _ => {}
        }
    }
    assert!(deepest < -14.9);
}

/// Eine Tasche hinter einer engen Stelle fiel ohne ein Wort weg (207 mm² blieben stehen).
#[test]
fn a_region_behind_a_narrow_neck_is_never_left_out_silently() {
    let points = vec![
        [41.13, 12.104], [33.987, 3.469], [28.4, 12.149], [20.534, 16.718], [24.826, 25.807], [26.264, 37.77], [35.851, 29.449], [47.509, 32.724], [41.772, 21.471],
    ];
    let shape = Shape::Polygon { points };
    let e = shape.offset(-6.0).expect_err("ein Teil der Tasche ist nicht erreichbar");
    assert!(e.contains("zu eng"), "{e}");
    assert!(shape.offset(-2.0).is_ok());
}

/// Über gestufte Flanken lief ein 13 mm langes Bahnstück der HSC-Kontur 0,46 mm im Teil.
#[test]
fn a_flat_cutter_finishing_a_stepped_flank_stays_out_of_the_part() {
    let base = -6.26;
    let h = |x: f64, y: f64| -> Option<f64> {
        let dome = (x - 22.56_f64).hypot(y - 19.22);
        let cone = (x - 20.32_f64).hypot(y - 13.78);
        let mut z = base;
        if dome < 7.35 {
            z = f64::max(z, base + (7.35 * 7.35 - dome * dome).sqrt() * 7.13 / 8.0);
        }
        if cone < 5.9 {
            z = f64::max(z, base + 1.64 * (1.0 - cone / 5.9));
        }
        if (x - 21.03).abs() < 5.78 && (y - 7.06).abs() < 4.05 {
            z = f64::max(z, base + 3.36);
        }
        Some(z.min(-0.5))
    };
    let mesh = common::height_mesh(&h, [0.0, 0.0], [36.0, 28.0], 1.0, -15.0);
    for (d, leave) in [(10.0, 0.21), (8.0, 0.0), (10.0, 0.0)] {
        let kind = Surface3DParams {
            pattern: SurfacePattern::Scallop, top: None, bottom: None, stepover: Some(1.0), min_slope: 0.0, center: None, radius: None, tolerance: 0.02,
            stock_to_leave: leave, climb: true, crease: 20.0, steep_stepdown: None, shallow_parallel: false, avoid_flat: false, ref_tool: None, rest_min: 0.0, pencil_passes: 1,
        };
        let mut p = prog(vec![Operation::new("HSC", flat(d), OperationKind::Surface3D(kind))]);
        p.setup = Setup::new("S", [36.0, 28.0, 15.0]);
        p.setup.model_z = Some([-15.0, -0.5]);
        let c = p.compute_with(&lib(), Some(&mesh)).unwrap();
        let cutter = surface::Cutter::new(d / 2.0, 0.0);
        let mut at = [0.0; 3];
        for m in c.sections[0].toolpath.expanded().moves {
            let (to, cuts) = match m {
                Move::Rapid(q) => (q, false),
                Move::Linear { to, .. } | Move::Arc { to, .. } => (to, true),
                Move::Drill { .. } => unreachable!(),
            };
            let l = (to[0] - at[0]).hypot(to[1] - at[1]);
            // Kürzere Stücke stehen an senkrechten Stufen, dort sagt die Höhe nichts.
            if cuts && l > 0.01 {
                for k in 0..=(l / 0.05).ceil() as usize {
                    let t = k as f64 / (l / 0.05).ceil();
                    let q: [f64; 3] = std::array::from_fn(|i| at[i] + (to[i] - at[i]) * t);
                    let floor = mesh.drop(cutter, q[0], q[1]).unwrap_or(f64::NEG_INFINITY);
                    assert!(q[2] > floor - 0.12, "Ø{d}, Aufmaß {leave}: {:.3} mm im Teil bei {q:.2?}", floor - q[2]);
                }
            }
            at = to;
        }
    }
}

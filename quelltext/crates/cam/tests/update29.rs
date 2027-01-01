//! Update 29: Adaptiv-Schruppen neu (Last nachgemessen, kürzer als in Update 28), Vorschub nach
//! Last und in der Luft, falscher Loch-Hinweis.
mod common;
#[path = "common/teile.rs"]
mod teile;

use solidjak_cam::program::{Adaptive2DParams, ContourParams, FacingParams, PocketParams, Rough3DParams, Side, Surface3DParams, SurfacePattern};
use solidjak_cam::stocksim::SimCutter;
use solidjak_cam::toolpath::{Move, Toolpath};
use solidjak_cam::*;

/// Laufzeit der Probeteile in Update 28, min (dieselbe Maschine, dieselben Einstellungen, am
/// 2026-12-30 mit dem Quelltext von 28 gemessen).
const IN_28: &[(&str, f64)] = &[("kegel", 136.2), ("tasche", 88.3), ("nut", 62.2), ("huegel", 74.5), ("stern", 205.7)];

/// Ein Probeteil mit Ø10: Last, Laufzeit, Simulation, Teil unverletzt, nichts vergessen.
fn part(name: &str) {
    let (_, d, sd, so) = *teile::FAELLE.iter().find(|f| f.0 == name && f.1 == 10.0).unwrap();
    let r = teile::rechnen(name, d, sd, so);
    eprintln!("{name}: {}", r.zeile());
    assert!(r.load.peak <= 1.3 * r.nominal, "Last {:.2}× bei {:?}", r.load.peak / r.nominal, r.load.peak_at);
    assert!(r.load.p99 <= 1.1 * r.nominal, "Last (99 %) {:.2}×", r.load.p99 / r.nominal);
    let old = IN_28.iter().find(|f| f.0 == name).unwrap().1;
    assert!(r.minutes < 0.6 * old, "{:.1} min, in Update 28 {old} min", r.minutes);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert!(r.gouge < 0.01, "{:.3} mm im Teil", r.gouge);
    assert!(!r.warnings.iter().any(|w| w.contains("Loch/Vertiefung")), "{:?}", r.warnings);
}

#[test]
fn cone_is_faster_and_never_overloaded() {
    part("kegel");
}
#[test]
fn pocket_is_faster_and_never_overloaded() {
    part("tasche");
}
#[test]
fn slot_is_faster_and_never_overloaded() {
    part("nut");
}
#[test]
fn hill_is_faster_and_never_overloaded() {
    part("huegel");
}
#[test]
fn star_is_faster_and_never_overloaded() {
    part("stern");
}

fn rough(d: f64, adaptive: bool, fine: Option<f64>) -> Operation {
    let lib = ToolLibrary::standard(4150.0);
    Operation::new("Schruppen", common::flat(&lib, d), OperationKind::Rough3D(Rough3DParams { adaptive, top: None, bottom: None, stepdown: Some(10.0), stepover: Some(2.5), stock_radial: 0.3, stock_axial: 0.2, tolerance: 0.02, ramp_angle: 2.0, climb: true, fine_stepdown: fine }))
}

fn surface(pattern: SurfacePattern) -> Surface3DParams {
    Surface3DParams {
        pattern,
        top: None,
        bottom: None,
        stepover: Some(1.0),
        min_slope: 45.0,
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
    }
}

fn hole_notes(name: &str, op: Operation) -> Vec<String> {
    let (mesh, su) = teile::teil(name);
    let c = common::program(su, vec![op]).compute_with(&ToolLibrary::standard(4150.0), Some(&mesh)).unwrap_or_else(|e| panic!("{name}: {e}"));
    c.warnings.into_iter().filter(|w| w.contains("Loch/Vertiefung")).collect()
}

/// Die Treppe am Kegel (nach oben schmaler) ist kein Loch; ein Loch und eine Senkung, in die der
/// Fräser nicht kommt, werden weiter gemeldet.
#[test]
fn hole_note_only_for_holes() {
    for op in [rough(10.0, false, None), rough(10.0, true, Some(10.0))] {
        let w = hole_notes("kegel", op);
        assert!(w.is_empty(), "{w:?}");
    }
    for name in ["loch", "senkung"] {
        let w = hole_notes(name, rough(12.0, false, None));
        assert!(w.iter().any(|w| w.contains("X47") && w.contains("Y32")), "{name}: {w:?}");
    }
}

/// Alle Punkte einer Bahn mit Eilgang-Kennung.
fn ends(tp: &Toolpath) -> Vec<([f64; 3], bool)> {
    tp.moves.iter().filter_map(|m| match m {
        Move::Rapid(p) => Some((*p, true)),
        Move::Linear { to, .. } | Move::Arc { to, .. } => Some((*to, false)),
        Move::Drill { .. } => None,
    }).collect()
}

/// Bearbeitungen am Block 80 × 60 × 20 mit einer Tasche und außen herum.
fn operations(lib: &ToolLibrary) -> Vec<Operation> {
    let t = common::flat(lib, 6.0);
    let mut contour = Operation::new(
        "Kontur",
        t,
        OperationKind::Contour2D(ContourParams {
            shape: Shape::Rect { min: [10.0, 10.0], max: [70.0, 50.0], corner_radius: 4.0 },
            depth: 6.0,
            stepdown: Some(3.0),
            side: Side::Outside,
            top: None,
            stock_to_leave: 0.0,
            ramp_angle: 2.0,
            climb: true,
            tabs: None,
            skip_narrow: false,
        }),
    );
    contour.linking = Some(linking::Linking::standard(6.0));
    let mut pocket = Operation::new("Tasche", t, OperationKind::Pocket2D(PocketParams { open_sides: false, shape: Shape::Rect { min: [25.0, 20.0], max: [55.0, 40.0], corner_radius: 4.0 }, top: None, depth: 4.0, stepdown: Some(2.0), stepover: Some(0.4), stock_to_leave: 0.0, ramp_angle: 2.0 }));
    pocket.linking = Some(linking::Linking::standard(6.0));
    let mut waves = Operation::new(
        "Adaptiv",
        t,
        OperationKind::Adaptive2D(Adaptive2DParams { open_sides: false, shape: Shape::Rect { min: [15.0, 15.0], max: [65.0, 45.0], corner_radius: 4.0 }, top: Some(-1.0), depth: 6.0, stepdown: Some(6.0), stepover: Some(1.2), stock_to_leave: 0.0, ramp_angle: 2.0, climb: true, stock_contours: false, tolerance: 0.02, order_by_depth: false }),
    );
    waves.linking = Some(linking::Linking::standard(6.0));
    let face = Operation::new("Planen", t, OperationKind::Facing(FacingParams { top: None, depth: 1.0, stepdown: None, stepover: None, overrun: 2.0 }));
    vec![face, contour, pocket, waves]
}

/// „Vorschub anpassen“ ändert nur Vorschübe: dieselben Eilgänge, dieselben Ecken, neue Punkte nur
/// auf der alten Bahn. Schneller als eingestellt nur ohne Schnitt oder (Adaptiv) bei wenig Last.
#[test]
fn feed_adaption_keeps_the_path() {
    let lib = ToolLibrary::standard(4150.0);
    let su = Setup::new("S", [80.0, 60.0, 20.0]);
    let run = |on: bool| {
        let mut p = common::program(su.clone(), operations(&lib));
        p.operations.iter_mut().for_each(|o| o.adapt_feed = on);
        let c = p.compute(&lib).unwrap();
        let s = time::estimate(&p, &c, &Default::default()).0.seconds;
        (p, c, s)
    };
    let (p, on, fast) = run(true);
    let (_, off, slow) = run(false);
    for (a, b) in on.sections.iter().zip(&off.sections) {
        eprintln!("{}: {:?}\n  aus: {:?}", a.name, a.share, b.share);
    }
    eprintln!("{:.1} statt {:.1} min", fast / 60.0, slow / 60.0);
    assert!(fast < 0.9 * slow, "{fast:.0} s statt {slow:.0} s");
    let mut rest = linking::Rest::new(&p.setup.stock);
    for (a, b) in on.sections.iter().zip(&off.sections) {
        let (pa, pb) = (ends(&a.toolpath), ends(&b.toolpath));
        assert_eq!(pa.iter().filter(|q| q.1).count(), pb.iter().filter(|q| q.1).count(), "{}: Eilgänge", a.name);
        let mut k = 0;
        for q in &pb {
            let n = pa[k..].iter().position(|x| x == q);
            k += n.unwrap_or_else(|| panic!("{}: Punkt {q:?} fehlt", a.name)) + 1;
        }
        // Zwischenpunkte liegen auf der alten Bahn.
        let fine: Vec<[f64; 3]> = b.toolpath.moves.iter().scan([0.0, 0.0, 15.0], |at, m| {
            let v = load::points(*at, m, 0.05);
            *at = v.last().copied().unwrap_or(*at);
            Some(v)
        }).flatten().collect();
        for (q, _) in pa.iter().filter(|q| !pb.contains(q)) {
            let d = fine.iter().map(|f| ((f[0] - q[0]).powi(2) + (f[1] - q[1]).powi(2) + (f[2] - q[2]).powi(2)).sqrt()).fold(f64::INFINITY, f64::min);
            assert!(d < 0.03, "{}: {q:?} liegt {d:.3} neben der Bahn", a.name);
        }
        let adaptive = a.name == "Adaptiv";
        let feed = lib.get(a.tool.number).unwrap().cutting.feed;
        for b in load::measure(&a.toolpath, &mut rest, &SimCutter::of(&a.tool)) {
            if !b.rapid && b.volume > 0.02 * b.len() {
                let most = if adaptive { 1.5 } else { 1.0 };
                assert!(b.feed <= most * feed + 1.0, "{}: F{} im Material bei {:?}", a.name, b.feed, b.to);
            }
        }
        // Hinunter nie schneller als der Z-Eilgang.
        let mut at = [0.0, 0.0, 15.0];
        for m in &a.toolpath.moves {
            if let Move::Linear { to, feed } = m {
                let l = toolpath::dist(at, *to);
                assert!((to[2] - at[2]).abs() / l.max(1e-9) * feed <= p.machine.rapids()[2] + 1.0);
            }
            at = (Toolpath { moves: vec![m.clone()] }).last_point().unwrap_or(at);
        }
    }
}

/// 3D-Schlichten nach dem Schruppen: in der Luft schneller, auf der Fläche der alte Vorschub.
#[test]
fn finishing_keeps_its_feed_on_the_surface() {
    let lib = ToolLibrary::standard(4150.0);
    let (mesh, su) = teile::teil("huegel");
    let kind = OperationKind::Surface3D(Surface3DParams { stepover: Some(1.0), ..surface(SurfacePattern::Scallop) });
    let mut fine = Operation::new("Schlichten", common::ball(&lib, 6.0), kind);
    fine.linking = Some(linking::Linking::standard(6.0));
    let p = common::program(su, vec![rough(10.0, false, None), fine]);
    let c = p.compute_with(&lib, Some(&mesh)).unwrap();
    let mut rest = linking::Rest::new(&p.setup.stock);
    rest.cut_path(&SimCutter::of(&c.sections[0].tool), &c.sections[0].toolpath);
    let s = &c.sections[1];
    let feed = s.tool.cutting.feed;
    for b in load::measure(&s.toolpath, &mut rest, &SimCutter::of(&s.tool)) {
        assert!(b.rapid || b.volume <= 0.02 * b.len() || b.feed <= feed + 1.0, "F{} bei {:?}", b.feed, b.to);
    }
    assert!(common::problems(&p, &c, &mesh).is_empty());
}

/// Nuten in 2D: jede Breite schneller als in Update 28 und die Last bleibt klein.
#[test]
fn closed_slots_are_faster_than_before() {
    let lib = ToolLibrary::standard(4150.0);
    // Breite, Tiefe je Ebene, Minuten in Update 28 (gemessen wie [`IN_28`]).
    for (w, d, old) in [(10.4, 1.0, 4.5), (11.0, 1.0, 9.7), (14.0, 1.0, 6.9), (16.0, 1.0, 11.8), (11.0, 6.0, 15.8), (14.0, 6.0, 13.3), (18.0, 6.0, 15.5)] {
        let op = Operation::new("Nut", common::flat(&lib, 10.0), OperationKind::Adaptive2D(Adaptive2DParams { shape: Shape::Rect { min: [10.0, 10.0], max: [70.0, 10.0 + w], corner_radius: 0.0 }, top: None, depth: 3.0 * d, stepdown: Some(d), stepover: None, stock_to_leave: 0.0, ramp_angle: 2.0, climb: true, stock_contours: false, tolerance: 0.01, order_by_depth: true, open_sides: false }));
        let p = common::program(Setup::new("S", [80.0, 60.0, 20.0]), vec![op]);
        let c = p.compute(&lib).unwrap();
        let min = time::estimate(&p, &c, &Default::default()).0.seconds / 60.0;
        let mut rest = linking::Rest::new(&p.setup.stock);
        let tool = &c.sections[0].tool;
        let bites = load::measure(&c.sections[0].toolpath, &mut rest, &SimCutter::of(tool));
        let sum = load::summary(&bites, tool.radius());
        let nominal = d * tool.cutting.stepover * tool.diameter;
        eprintln!("Nut {w} × 3 × {d}: {min:.1} min (28: {old}), Spitze {:.2}×", sum.peak / nominal);
        assert!(min < old, "Nut {w}: {min:.1} min, in Update 28 {old}");
        if d <= 0.1 * tool.diameter {
            // 30: flache Schritte dürfen in voller Breite gehen, dafür langsamer: gezählt wird der Span je Minute (Stücke ab 0,25 mm, darunter zählt nur das Raster).
            let chips = bites.iter().filter(|b| !b.rapid && b.len() > 0.25).map(|b| b.volume / b.len() * b.feed).fold(0.0, f64::max);
            assert!(chips <= 1.1 * 1.5 * nominal * tool.cutting.feed && sum.peak <= 1.05 * d * tool.diameter, "Nut {w} × {d}: {chips:.0} mm³/min");
        } else {
            assert!(sum.peak <= 1.35 * nominal, "Nut {w} × {d}: Last {:.2}×", sum.peak / nominal);
        }
        // Der Boden ist überall erreicht.
        for x in [16.0, 40.0, 64.0] {
            assert!((rest.height_at(x, 10.0 + w / 2.0).unwrap() + 3.0 * d).abs() < 0.02);
        }
    }
}

/// 29: Ändert sich eine Bearbeitung, bleiben die davor gerechnet; das Ergebnis ist dasselbe wie
/// ganz neu gerechnet, auch nach einer Änderung an der ersten.
#[test]
fn earlier_operations_are_not_computed_again() {
    let (mut program, mesh, lib) = teile::programm("tasche", 10.0, 10.0, 2.5);
    let mut second = program.operations[0].clone();
    second.name = "Zweite".into();
    program.operations.push(second);
    let time = |p: &NcProgram| {
        let t = std::time::Instant::now();
        let c = p.compute_with(&lib, Some(&mesh)).expect("Bahn");
        (t.elapsed(), c)
    };
    let (first, a) = time(&program);
    program.operations[1].name = "Umbenannt".into();
    let (again, b) = time(&program);
    assert!(a.sections[0].toolpath == b.sections[0].toolpath);
    assert!(a.sections[1].toolpath == b.sections[1].toolpath);
    assert_eq!(b.sections[1].name, "Umbenannt");
    assert!(again < first.mul_f64(0.8), "erst {first:?}, dann {again:?}");
    // „Vorschub anpassen“ und „Bahn bearbeiten“ ändern nicht die Bahn der Strategie.
    program.operations[1].adapt_feed = !program.operations[1].adapt_feed;
    let (quick, _) = time(&program);
    assert!(quick < first.mul_f64(0.5), "erst {first:?}, dann {quick:?}");
    // Eine Änderung vorn gilt für alles dahinter.
    program.operations[1].adapt_feed = program.operations[0].adapt_feed;
    program.operations.remove(0);
    let (_, c) = time(&program);
    assert_eq!(c.sections.len(), 1);
    assert!(c.sections[0].toolpath == a.sections[0].toolpath, "ohne die erste schneidet die zweite wie die erste");
}

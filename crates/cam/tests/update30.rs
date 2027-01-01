//! Update 30: „Nur Restmaterial“ – ein kleiner Fräser räumt nur, was der große stehen ließ.
mod common;
#[path = "common/teile.rs"]
mod teile;

use solidjak_cam::linking::Rest;
use solidjak_cam::program::{Computed, Adaptive2DParams, PocketParams, Rough3DParams};
use solidjak_cam::stocksim::SimCutter;
use solidjak_cam::surface::TriMesh;
use solidjak_cam::toolpath::{Move, Toolpath};
use solidjak_cam::*;

fn lib() -> ToolLibrary {
    ToolLibrary::standard(4150.0)
}

fn rough(d: f64, adaptive: bool, stepdown: f64, stepover: f64) -> Operation {
    Operation::new(
        &format!("Schruppen Ø{d}"),
        common::flat(&lib(), d),
        OperationKind::Rough3D(Rough3DParams { adaptive, top: None, bottom: None, stepdown: Some(stepdown), stepover: Some(stepover), stock_radial: 0.3, stock_axial: 0.2, tolerance: 0.02, ramp_angle: 2.0, climb: true, fine_stepdown: None }),
    )
}

const RECT: Shape = Shape::Rect { min: [15.0, 12.0], max: [65.0, 48.0], corner_radius: 2.5 };

fn pocket(d: f64) -> Operation {
    Operation::new(&format!("Tasche Ø{d}"), common::flat(&lib(), d), OperationKind::Pocket2D(PocketParams { open_sides: false, shape: RECT, top: None, depth: 6.0, stepdown: Some(2.0), stepover: Some(0.4), stock_to_leave: 0.0, ramp_angle: 2.0 }))
}

fn waves(d: f64) -> Operation {
    Operation::new(
        &format!("Adaptiv Ø{d}"),
        common::flat(&lib(), d),
        OperationKind::Adaptive2D(Adaptive2DParams { shape: RECT, top: None, depth: 6.0, stepdown: Some(3.0), stepover: Some(0.25 * d), stock_to_leave: 0.0, ramp_angle: 2.0, climb: true, stock_contours: false, tolerance: 0.02, order_by_depth: false, open_sides: false }),
    )
}

/// Weg im Vorschub, mm.
fn feed_mm(tp: &Toolpath) -> f64 {
    let mut at = None;
    let mut l = 0.0;
    for m in &tp.moves {
        if let Some(mut a) = at
            && !matches!(m, Move::Rapid(_))
        {
            for b in load::points(a, m, 0.5) {
                l += toolpath::dist(a, b);
                a = b;
            }
        }
        at = (Toolpath { moves: vec![m.clone()] }).last_point();
    }
    l
}

struct Both {
    full: Computed,
    rest: Computed,
}

/// Erst `big`, dann `small`: einmal ganz, einmal nur Restmaterial. Prüft, was immer gelten muss:
/// am Ende steht (bis auf hauchdünne Reste) dasselbe Material, kein Eilgang im Material, nie mehr
/// Last als ohne Häkchen, Prüfung vor der Ausgabe bestanden.
fn both(su: &Setup, mesh: Option<&TriMesh>, big: Operation, small: Operation) -> Both {
    let lib = lib();
    let mut only = small.clone();
    only.only_rest = true;
    let run = |op: Operation| common::program(su.clone(), vec![big.clone(), op]).compute_with(&lib, mesh).unwrap();
    let t = std::time::Instant::now();
    let full = run(small);
    let first = t.elapsed();
    let rest = run(only.clone());
    eprintln!("Rechenzeit: ganz {:.1} s, nur Rest {:.1} s", first.as_secs_f64(), (t.elapsed() - first).as_secs_f64());
    assert!(rest.blockers.is_empty(), "{:?}", rest.blockers);
    assert_eq!(full.sections[0], rest.sections[0], "die große Bearbeitung bleibt, wie sie ist");
    let after = |c: &Computed| {
        let mut m = Rest::new(&su.stock);
        let c0 = SimCutter::of(&c.sections[0].tool);
        m.cut_path(&c0, &c.sections[0].toolpath);
        let bites = load::measure(&c.sections[1].toolpath, &mut m, &SimCutter::of(&c.sections[1].tool));
        (m, bites)
    };
    let ((a, fb), (b, rb)) = (after(&full), after(&rest));
    // Stehen gebliebenes, das die ganze Bahn weggenommen hätte: höchstens ein Hauch an der Wand.
    let (mut more, mut worst) = (0usize, 0.0f64);
    let g = a.cell();
    let (nx, ny) = ((su.stock.size()[0] / g) as usize, (su.stock.size()[1] / g) as usize);
    for j in 0..=ny {
        for i in 0..=nx {
            let (x, y) = (su.stock.min[0] + i as f64 * g, su.stock.min[1] + j as f64 * g);
            let (Some(p), Some(q)) = (a.height_at(x, y), b.height_at(x, y)) else { continue };
            // Adaptiv 3D plant um den Rest herum neu und kommt dabei auch einmal in eine Kerbe, die
            // die ganze Bahn stehen ließ; ob das Teil heil bleibt, prüft die Simulation unten.
            let planned_anew = matches!(only.kind, OperationKind::Rough3D(Rough3DParams { adaptive: true, .. }));
            assert!(planned_anew || q >= p - 0.03, "bei {x:.2} {y:.2} nimmt das Restmaterial mehr weg: {q:.3} statt {p:.3}");
            if q > p + 0.06 {
                // Eine Rasterweite daneben ist es schon weg: dünner als das Raster.
                let thin = [[g, 0.0], [-g, 0.0], [0.0, g], [0.0, -g]].iter().any(|d| b.height_at(x + d[0], y + d[1]).is_some_and(|h| h <= p + 0.06));
                if !thin {
                    more += 1;
                    worst = worst.max(q - p);
                }
            }
        }
    }
    assert_eq!(more, 0, "{more} Stellen vergessen, bis {worst:.2} mm hoch");
    let most = |v: &[load::Bite]| v.iter().filter(|b| !b.rapid).map(|b| b.volume / b.len().max(0.1)).fold(0.0, f64::max);
    assert!(most(&rb) <= 1.05 * most(&fb) + 0.05, "Last {:.2} statt höchstens {:.2} mm²", most(&rb), most(&fb));
    let hit = rb.iter().filter(|b| b.rapid && b.volume > 0.05).count();
    assert_eq!(hit, 0, "Eilgang im Material");
    if !rest.sections[1].toolpath.moves.is_empty() {
        let none = TriMesh::new(Vec::new());
        let p = common::problems(&common::program(su.clone(), vec![]), &rest, mesh.unwrap_or(&none));
        assert!(p.is_empty(), "{p:?}");
    }
    Both { full, rest }
}

fn shorter(name: &str, b: &Both, at_most: f64) {
    let (f, r) = (&b.full.sections[1], &b.rest.sections[1]);
    let (lf, lr) = (feed_mm(&f.toolpath), feed_mm(&r.toolpath));
    let min = |c: &Computed| time::estimate(&common::program(Setup::new("s", [90.0, 90.0, 20.0]), vec![]), c, &Default::default()).0.seconds / 60.0;
    eprintln!("{name}: Weg {lf:.0} → {lr:.0} mm, beide Fräser zusammen {:.1} → {:.1} min; {:?}", min(&b.full), min(&b.rest), b.rest.warnings);
    assert!(lr <= at_most * lf, "{name}: {lr:.0} von {lf:.0} mm");
    assert!(lr > 0.0, "{name}: gar nichts mehr");
}

fn block() -> Setup {
    Setup::new("Setup1", [80.0, 60.0, 20.0])
}

#[test]
fn pocket_only_the_corners() {
    shorter("2D-Tasche", &both(&block(), None, pocket(12.0), pocket(5.0)), 0.25);
}

/// An der schon fertigen Wand geht es nur mit Schnittvorschub: der Fräser hebt darum ab und fährt
/// zur nächsten Ecke, statt langsam an der Wand entlang.
#[test]
fn finished_walls_are_not_followed_from_corner_to_corner() {
    let b = both(&block(), None, pocket(10.0), pocket(5.0));
    shorter("Nur Ecken", &b, 0.15);
    let laps = 3.0 * 2.0 * (45.0 + 31.0);
    let l = feed_mm(&b.rest.sections[1].toolpath);
    assert!(l < 0.6 * laps, "{l:.0} mm, drei Runden sind {laps:.0} mm");
}

#[test]
fn adaptive_2d_only_the_corners() {
    shorter("Adaptiv 2D", &both(&block(), None, waves(12.0), waves(5.0)), 0.25);
}

#[test]
fn rough_3d_star_adaptive() {
    let (mesh, su) = teile::teil("stern");
    shorter("Stern adaptiv", &both(&su, Some(&mesh), rough(12.0, true, 6.0, 2.5), rough(5.0, true, 4.0, 0.8)), 0.4);
}

#[test]
fn rough_3d_pocket_adaptive() {
    let (mesh, su) = teile::teil("tasche");
    shorter("Tasche adaptiv", &both(&su, Some(&mesh), rough(12.0, true, 6.0, 3.0), rough(6.0, true, 6.0, 1.5)), 0.4);
}

#[test]
fn rough_3d_pocket_offset() {
    let (mesh, su) = teile::teil("tasche");
    shorter("Tasche Versatz", &both(&su, Some(&mesh), rough(12.0, false, 3.0, 6.0), rough(6.0, false, 3.0, 2.4)), 0.4);
}

#[test]
fn rough_3d_slot_offset() {
    let (mesh, su) = teile::teil("nut");
    shorter("Nut Versatz", &both(&su, Some(&mesh), rough(12.0, false, 3.0, 5.0), rough(5.0, false, 2.0, 1.6)), 0.5);
}

/// Derselbe Fräser noch einmal: nichts mehr da, keine Bahn, verständlicher Hinweis, kein Fehler.
#[test]
fn nothing_left_is_said_and_not_milled() {
    let mut p = pocket(6.0);
    p.only_rest = true;
    let c = common::program(block(), vec![pocket(6.0), p]).compute_with(&lib(), None).unwrap();
    assert!(c.sections[1].toolpath.moves.is_empty(), "{:?}", c.sections[1].toolpath.moves.len());
    assert!(c.warnings.iter().any(|w| w.contains("kein Restmaterial")), "{:?}", c.warnings);
}

/// Als erste Bearbeitung gibt es keinen Rest: die Bahn bleibt dieselbe.
#[test]
fn first_operation_is_unchanged() {
    let mut p = pocket(6.0);
    let a = common::program(block(), vec![p.clone()]).compute_with(&lib(), None).unwrap();
    p.only_rest = true;
    let b = common::program(block(), vec![p]).compute_with(&lib(), None).unwrap();
    assert_eq!(a.sections[0].toolpath, b.sections[0].toolpath);
    assert!(b.warnings.iter().any(|w| w.contains("spart hier nichts")), "{:?}", b.warnings);
}

/// Laufzeit, tiefster Schnitt und größter Spanquerschnitt × Vorschub (mm³/min) einer 2D-Bahn.
fn shallow(shape: Shape, more: Vec<Shape>, depth: f64) -> (f64, f64, f64) {
    let mut op = Operation::new(
        "Nut",
        common::flat(&lib(), 10.0),
        OperationKind::Adaptive2D(Adaptive2DParams { shape, top: None, depth, stepdown: Some(1.0), stepover: Some(4.0), stock_to_leave: 0.0, ramp_angle: 2.0, climb: true, stock_contours: false, tolerance: 0.01, order_by_depth: false, open_sides: false }),
    );
    op.more_shapes = more;
    let p = common::program(Setup::new("Setup1", [120.0, 90.0, 20.0]), vec![op]);
    let c = p.compute_with(&lib(), None).unwrap();
    let min = time::estimate(&p, &c, &Default::default()).0.seconds / 60.0;
    let mut rest = Rest::new(&p.setup.stock);
    let bites = load::measure(&c.sections[0].toolpath, &mut rest, &SimCutter::of(&c.sections[0].tool));
    let deep = bites.iter().filter(|b| !b.rapid).map(|b| b.depth).fold(0.0, f64::max);
    let chips = bites.iter().filter(|b| !b.rapid && b.len() > 0.1).map(|b| b.volume / b.len() * b.feed).fold(0.0, f64::max);
    (min, deep, chips)
}

/// Flache enge Nuten und Ringnuten: schneller als in Update 28 (Minuten dort gemessen am
/// 2026-12-31, gleiche Maschine und Einstellung), nie tiefer als die Ebene, und nie mehr Span je
/// Minute, als die Einstellung (1 mm tief, 4 mm breit, höchstens anderthalbfacher Vorschub) macht.
#[test]
fn shallow_narrow_slots_beat_28() {
    let ring = |inner: f64| (Shape::Circle { center: [60.0, 45.0], diameter: 80.0 }, vec![Shape::Circle { center: [60.0, 45.0], diameter: inner }]);
    let slot = |w: f64| (Shape::Rect { min: [10.0, 10.0], max: [70.0, 10.0 + w], corner_radius: 0.0 }, Vec::new());
    let tool = lib().tools.into_iter().find(|t| t.number == common::flat(&lib(), 10.0)).unwrap();
    let most = 4.0 * 1.5 * tool.cutting.feed;
    for (name, (a, b), depth, old) in [("Nut 10,4", slot(10.4), 3.0, 4.5), ("Nut 11", slot(11.0), 3.0, 9.7), ("Nut 15", slot(15.0), 3.0, 12.1), ("Ring 15", ring(50.0), 1.0, 9.3), ("Ring 12", ring(56.0), 1.0, 10.5), ("Ring 20", ring(40.0), 1.0, 12.3)] {
        let (min, deep, chips) = shallow(a, b, depth);
        eprintln!("{name}: {min:.1} min (28: {old}), {deep:.2} mm tief, {chips:.0} mm³/min von {most:.0}");
        assert!(min < old, "{name}: {min:.1} statt {old} min");
        assert!(deep <= 1.02, "{name}: {deep:.2} mm auf einmal");
        assert!(chips <= 1.1 * most, "{name}: {chips:.0} mm³/min");
    }
}

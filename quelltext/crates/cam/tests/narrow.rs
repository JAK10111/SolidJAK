//! Stufe B (JAK 28.11.): Konturen, die stellenweise zu eng für den Versatz sind, werden wie in
//! Fusion gerechnet: kleine Innenrundungen werden einfach mit dem Fräserradius gerundet, eine
//! Kerbe schmaler als der Fräser wird mit Ort gemeldet oder auf Wunsch ausgelassen.

use solidjak_cam::geom2d::{P2, Shape};
use solidjak_cam::program::ContourParams;
use solidjak_cam::*;

/// L-Form 60 × 40 mit Innenecke bei (30, 20), die Ecke mit R1 aus 8 kurzen Kanten gerundet.
fn l_with_small_fillet() -> Shape {
    let mut pts: Vec<P2> = vec![[0.0, 0.0], [60.0, 0.0], [60.0, 20.0]];
    // Innenecke: von (31,20) nach (30,21) um den Mittelpunkt (31,21), R1.
    for k in 0..=8 {
        let a = -std::f64::consts::FRAC_PI_2 - std::f64::consts::FRAC_PI_2 * k as f64 / 8.0;
        pts.push([31.0 + a.cos(), 21.0 + a.sin()]);
    }
    pts.extend([[30.0, 40.0], [0.0, 40.0]]);
    Shape::Polygon { points: pts }
}

/// Rechteck 60 × 40 mit einer Kerbe oben: 3 mm breit (X 28,5 … 31,5), 10 mm tief.
fn notched() -> Shape {
    Shape::Polygon { points: vec![[0.0, 0.0], [60.0, 0.0], [60.0, 40.0], [31.5, 40.0], [31.5, 30.0], [28.5, 30.0], [28.5, 40.0], [0.0, 40.0]] }
}

#[test]
fn small_inner_rounding_is_just_rounded_by_the_tool() {
    // Innen Versatz −2,5 (Fräser Ø5 innen) – bisher Fehler „zu eng“.
    let s = l_with_small_fillet();
    let (path, spots) = s.offset_checked(-2.5).unwrap().unwrap();
    assert!(spots.is_empty(), "{spots:?}");
    let poly = s.outline().unwrap().polyline();
    for q in path.points(0.2) {
        let d = poly.distance(q);
        assert!(d > 2.5 - 0.01, "zu nah: {q:?} {d}");
    }
    // Die Ecke wird erreicht: ein Bahnpunkt liegt ≈ 2,5 mm von der Innenecke weg (mit R1-Ecke ≈ 3,5 vom Eckpunkt).
    let near = path.points(0.1).iter().map(|q| ((q[0] - 31.0).powi(2) + (q[1] - 21.0).powi(2)).sqrt()).fold(f64::INFINITY, f64::min);
    assert!(near < 3.6, "{near}");
    // Shape::offset geht jetzt auch ohne Fehler.
    assert!(s.offset(-2.5).is_ok());
}

#[test]
fn notch_narrower_than_the_tool_is_found_with_its_place() {
    let s = notched();
    let (path, spots) = s.offset_checked(2.5).unwrap().unwrap();
    assert_eq!(spots.len(), 1, "{spots:?}");
    let sp = spots[0];
    assert!((sp.at[0] - 30.0).abs() < 2.0 && sp.at[1] > 30.0 && sp.at[1] < 45.0, "Ort {:?}", sp.at);
    // Bahn geht über die Kerbe hinweg, nirgends näher als 2,5 an der Kontur.
    let poly = s.outline().unwrap().polyline();
    assert!(path.points(0.2).iter().all(|q| poly.distance(*q) > 2.5 - 0.01));
    // Shape::offset (ohne Auslassen) nennt den Ort.
    let e = s.offset(2.5).unwrap_err();
    assert!(e.contains("X 30") && e.contains("zu eng"), "{e}");
}

#[test]
fn contour_reports_or_skips_the_notch() {
    let lib = ToolLibrary::standard(4150.0);
    let t = lib.tools.iter().filter(|t| t.kind == ToolKind::FlatEndMill).min_by(|a, b| (a.diameter - 5.0).abs().total_cmp(&(b.diameter - 5.0).abs())).unwrap();
    assert!((t.diameter - 5.0).abs() < 1.01, "Fräser um Ø5: {}", t.diameter);
    let prog = |skip: bool| NcProgram {
        number: 1,
        name: "B".into(),
        comment: String::new(),
        machine: Machine::jak_mill(),
        setup: Setup::new("S", [80.0, 60.0, 6.4]),
        operations: vec![Operation::new(
            "Kontur",
            t.number,
            OperationKind::Contour2D(ContourParams { shape: notched(), side: Side::Outside, top: None, depth: 6.4, stepdown: Some(0.7), stock_to_leave: 0.0, ramp_angle: 2.0, climb: true, tabs: None, skip_narrow: skip }),
        )],
    };
    let e = prog(false).compute(&lib).unwrap_err();
    assert!(e.contains("auslassen") && e.contains("X 30"), "{e}");
    let c = prog(true).compute(&lib).unwrap();
    assert!(c.warnings.iter().any(|w| w.contains("Ausgelassen bei X 30 Y")), "{:?}", c.warnings);
}

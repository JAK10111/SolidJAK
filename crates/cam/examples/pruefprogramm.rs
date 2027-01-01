//! Stufe A1: Prüfprogramm für JAKs Fräse – von Solid JAK selbst über den echten Mach4-Post
//! erzeugt, damit genau der G-Code geprüft wird, der später läuft. Alles in der Luft: das
//! Werkzeug kommt nie tiefer als Z +15 über den Werkstück-Nullpunkt.
//!
//! `cargo run -p solidjak-cam --example pruefprogramm -- <ausgabe.tap>`

use solidjak_cam::geom2d::Shape;
use solidjak_cam::post::mach4::{Mach4Options, post};
use solidjak_cam::program::ContourParams;
use solidjak_cam::*;

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "9001_PRUEFPROGRAMM.tap".into());
    let lib = ToolLibrary::standard(4150.0);
    let mill = |d: f64| lib.tools.iter().filter(|t| t.kind == ToolKind::FlatEndMill).min_by(|a, b| (a.diameter - d).abs().total_cmp(&(b.diameter - d).abs())).unwrap().number;
    let mut setup = Setup::new("Pruefung", [80.0, 50.0, 10.0]);
    // Hoch genug: alles über Z +15.
    setup.clearance = 40.0;
    setup.retract = 30.0;
    let rect = ContourParams {
        shape: Shape::Rect { min: [0.0, 0.0], max: [80.0, 50.0], corner_radius: 0.0 },
        side: Side::Outside,
        top: Some(20.0),
        depth: 5.0,
        stepdown: Some(5.0),
        stock_to_leave: 0.0,
        ramp_angle: 2.0,
        climb: true,
        tabs: None,
        skip_narrow: false,
    };
    let circle = ContourParams { shape: Shape::Circle { center: [40.0, 25.0], diameter: 40.0 }, side: Side::Inside, ..rect.clone() };
    let mut a = Operation::new("Pruefung Rechteck 80x50 in der Luft", mill(12.0), OperationKind::Contour2D(rect));
    a.feed = Some(600.0);
    a.plunge_feed = Some(300.0);
    a.coolant = Some(Coolant::Off);
    let mut b = Operation::new("Pruefung Kreis D40 in der Luft", mill(8.0), OperationKind::Contour2D(circle));
    b.feed = Some(600.0);
    b.plunge_feed = Some(300.0);
    b.coolant = Some(Coolant::Off);
    let program = NcProgram {
        number: 9001,
        name: "PRUEFPROGRAMM".into(),
        comment: "NUR LUFT - NIE TIEFER ALS Z15 UEBER NULLPUNKT".into(),
        machine: Machine::jak_mill(),
        setup,
        operations: vec![a, b],
    };
    let computed = program.compute(&lib).unwrap_or_else(|e| panic!("{e}"));
    for s in &computed.sections {
        assert!(s.min_z >= 15.0 - 1e-9, "{}: tiefstes Z {}", s.name, s.min_z);
    }
    let stock = stocksim::ZMap::new(&program.setup.stock, 0.1, 4_000_000, None);
    preflight::check(&program, &computed, &Mach4Options::default(), stock).expect("NC-Prüfung fehlgeschlagen");
    let files = post(&program, &computed, &Mach4Options::default());
    std::fs::write(&out, &files[0].content).expect("schreiben");
    let (total, _) = time::estimate(&program, &computed, &Mach4Options::default());
    println!("{out}: {} Zeilen, Zeit {}", files[0].content.lines().count(), time::format(total.seconds));
    for w in &computed.warnings {
        println!("Hinweis: {w}");
    }
}

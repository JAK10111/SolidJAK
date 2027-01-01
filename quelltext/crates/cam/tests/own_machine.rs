//! 31: eine eigene Maschine, nur aus Verfahrwegen, Tisch und Spindellage.

use solidjak_cam::fixture::FixtureSetup;
use solidjak_cam::kinematics::{MachineModel, work_home_gauge};
use solidjak_cam::machine::{Frame, Travel};
use solidjak_cam::program::FacingParams;
use solidjak_cam::post::mach4::Mach4Options;
use solidjak_cam::stocksim::ZMap;
use solidjak_cam::{Machine, NcProgram, Operation, OperationKind, Setup, ToolKind, ToolLibrary, checklist, preflight};

/// Die JAK Fräse, nur mit den Zahlen beschrieben, die jeder an seiner Fräse messen kann.
fn jak_in_numbers() -> Machine {
    Machine { name: "Eigene".into(), frame: Some(Frame { table: [750.0, 400.0], spindle: [-5.5, -5.5, 688.0], head: 0.0 }), ..Machine::jak_mill() }
}

fn close(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6)
}

#[test]
fn the_numbers_describe_the_drawn_mill_exactly() {
    let (drawn, own) = (MachineModel::jak_v22(), jak_in_numbers().model());
    assert!(own.validate().is_ok() && jak_in_numbers().doubts().is_empty());
    assert_eq!(drawn.table(), own.table());
    let mut plain = Setup::new("S", [80.0, 50.0, 20.0]);
    for x in [None, Some(0.0), Some(500.0)] {
        plain.fixture = x.map(|x| FixtureSetup { x: Some(x), ..FixtureSetup::new("wabeco_40592") });
        for gauge in [100.0, 137.5] {
            let (a, b) = (work_home_gauge(&drawn, &plain, gauge), work_home_gauge(&own, &plain, gauge));
            assert!(close(a, b), "{a:?} {b:?}");
        }
        assert_eq!(plain.fixture_boxes(drawn.table()), plain.fixture_boxes(own.table()));
    }
}

fn plate(machine: Machine) -> (NcProgram, ToolLibrary) {
    let lib = ToolLibrary::standard(machine.max_rpm);
    let tool = lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && t.diameter == 10.0).unwrap().number;
    let mut setup = Setup::new("S", [200.0, 100.0, 20.0]);
    setup.stock.min[2] = -20.0;
    setup.stock.max[2] = 0.0;
    let op = Operation::new("Planen", tool, OperationKind::Facing(FacingParams { top: None, depth: 0.5, stepdown: None, stepover: None, overrun: 2.0 }));
    (NcProgram { number: 1, name: "t".into(), comment: String::new(), machine, setup, operations: vec![op] }, lib)
}

fn checked(machine: Machine) -> Result<Vec<checklist::Point>, String> {
    let (p, lib) = plate(machine);
    let c = p.compute(&lib)?;
    preflight::check(&p, &c, &Mach4Options::default(), ZMap::new(&p.setup.stock, 1.0, 1_000_000, None))?;
    Ok(checklist::points(&p, &c))
}

#[test]
fn travel_and_table_of_the_own_machine_count() {
    // Eine Tischfräse: 300 × 180 mm Verfahrweg über einem Tisch von 400 × 240 mm.
    let small = Machine {
        name: "Klein".into(),
        x: Travel { min: 0.0, max: 300.0 },
        y: Travel { min: 0.0, max: 180.0 },
        z: Travel { min: -150.0, max: 0.0 },
        frame: Some(Frame { table: [400.0, 240.0], spindle: [50.0, 30.0, 250.0], head: 60.0 }),
        ..Machine::jak_mill()
    };
    let points = checked(small.clone()).unwrap();
    let own = points.iter().find(|p| p.title == "Maschine").unwrap();
    assert!(own.attention && own.lines[0].contains("X 0 bis 300") && own.lines[0].contains("400 × 240"), "{own:?}");
    assert!(checked(Machine::jak_mill()).unwrap().iter().all(|p| p.title != "Maschine"), "bei der JAK Fräse bleibt das Blatt gleich");
    // Zu kurz in X, zu kurz in Z, oder die Spindel reicht nicht bis zum Teil hinunter.
    let short = |m: Machine| checked(m).unwrap_err();
    let e = short(Machine { x: Travel { min: 0.0, max: 200.0 }, ..small.clone() });
    assert!(e.contains("Achse X") && e.contains("0.000 bis 200.000"), "{e}");
    let e = short(Machine { z: Travel { min: -100.0, max: 0.0 }, ..small.clone() });
    assert!(e.contains("Achse Z"), "{e}");
    // Dieselben Wege, aber die Spindel steht bei Maschinen-Null weiter links: rechts fehlt Weg.
    let e = short(Machine { frame: Some(Frame { spindle: [-60.0, 30.0, 250.0], ..small.frame.unwrap() }), ..small.clone() });
    assert!(e.contains("Achse X"), "{e}");
}

#[test]
fn odd_numbers_are_named() {
    let m = jak_in_numbers();
    let f = m.frame.unwrap();
    for bad in [Frame { table: [0.0, 400.0], ..f }, Frame { spindle: [0.0, 0.0, -3.0], ..f }, Frame { spindle: [f64::NAN, 0.0, 100.0], ..f }, Frame { head: -1.0, ..f }] {
        assert!(bad.check().is_err(), "{bad:?}");
    }
    let doubts = |m: Machine| m.doubts().join(" ");
    assert!(doubts(Machine { x: Travel { min: -750.0, max: 0.0 }, ..m.clone() }).contains("In X erreicht die Spindel den Tisch nie"));
    assert!(doubts(Machine { y: Travel { min: 10.0, max: 400.0 }, ..m.clone() }).contains("Maschinen-Null liegt in Y"));
    assert!(doubts(Machine { z: Travel { min: -100.0, max: 0.0 }, ..m }).contains("300 mm"));
}

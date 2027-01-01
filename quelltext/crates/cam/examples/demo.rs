//! Writes a demo program on a 130 × 64 × 12 mm plate:
//! face with the Ø12 end mill, pocket 60 × 30 R6 2 mm deep and an outside contour with the Ø10,
//! two Ø12 holes milled with the Ø8, chamfer the pocket edge, drill two Ø5 holes.
//! Manual tool change. Output: the .tap file and the setup sheet.
//!
//! `cargo run -p solidjak-cam --example demo -- <Ordner>`

use solidjak_cam::post::mach4::{Mach4Options, post};
use solidjak_cam::program::{BoreParams, ChamferParams, ContourParams, DrillParams, FacingParams, PocketParams};
use solidjak_cam::toolpath::DrillCycle;
use solidjak_cam::*;

fn find(lib: &ToolLibrary, kind: ToolKind, d: f64) -> Result<u32, String> {
    lib.tools.iter().find(|t| t.kind == kind && t.diameter == d).map(|t| t.number).ok_or_else(|| format!("{} Ø{d} fehlt", kind.label()))
}

fn run() -> Result<(), String> {
    let dir = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let machine = Machine::jak_mill();
    let lib = ToolLibrary::standard(machine.max_rpm);
    let m12 = find(&lib, ToolKind::FlatEndMill, 12.0)?;
    let m10 = find(&lib, ToolKind::FlatEndMill, 10.0)?;
    let m8 = find(&lib, ToolKind::FlatEndMill, 8.0)?;
    let d5 = find(&lib, ToolKind::Drill, 5.0)?;
    let chamfer = lib.tools.iter().find(|t| t.kind == ToolKind::ChamferMill).map(|t| t.number).ok_or("Fasenfräser fehlt")?;
    let pocket = Shape::Rect { min: [35.0, 17.0], max: [95.0, 47.0], corner_radius: 6.0 };
    let program = NcProgram {
        number: 1003,
        name: "Demo 2D".into(),
        comment: "Solid JAK Testprogramm - erst in der Luft fahren".into(),
        machine,
        setup: Setup::new("Setup1", [130.0, 64.0, 12.0]),
        operations: vec![
            Operation::new(
                "Planen1",
                m12,
                OperationKind::Facing(FacingParams { top: None, depth: 0.5, stepdown: None, stepover: None, overrun: 2.0 }),
            ),
            Operation::new(
                "Tasche1",
                m10,
                OperationKind::Pocket2D(PocketParams { open_sides: false,
                    shape: pocket.clone(),
                    top: Some(-0.5),
                    depth: 2.0,
                    stepdown: None,
                    stepover: None,
                    stock_to_leave: 0.0,
                    ramp_angle: 2.0,
                }),
            ),
            Operation::new(
                "Kontur1",
                m10,
                OperationKind::Contour2D(ContourParams {
                    shape: Shape::Rect { min: [0.0, 0.0], max: [130.0, 64.0], corner_radius: 5.0 },
                    side: Side::Outside,
                    top: Some(-0.5),
                    depth: 3.0,
                    stepdown: None,
                    stock_to_leave: 0.0,
                    ramp_angle: 2.0,
                    climb: true,
                    tabs: None,
                    skip_narrow: false,
                }),
            ),
            Operation::new(
                "Bohrfraesen1",
                m8,
                OperationKind::Bore(BoreParams {
                    holes: vec![[15.0, 32.0], [115.0, 32.0]],
                    diameter: 12.0,
                    top: Some(-0.5),
                    depth: 4.0,
                    pitch: Some(0.8),
                    stock_to_leave: 0.0,
                }),
            ),
            Operation::new(
                "Fase1",
                chamfer,
                OperationKind::Chamfer2D(ChamferParams {
                    shape: pocket,
                    side: Side::Inside,
                    top: Some(-0.5),
                    width: 0.5,
                    tip_offset: 0.5,
                    ramp_angle: 2.0,
                    climb: true,
                }),
            ),
            Operation::new(
                "Bohren1",
                d5,
                OperationKind::Drilling(DrillParams {
                    holes: vec![[50.0, 8.0], [80.0, 8.0]],
                    top: Some(-0.5),
                    depth: 6.0,
                    tip_through: false,
                    cycle: DrillCycle::ChipBreak,
                    peck: None,
                    chip_back: 0.1,
                    optimize_order: true,
                    breakthrough: 0.0,
                }),
            ),
        ],
    };
    let computed = program.compute(&lib)?;
    for w in &computed.warnings {
        eprintln!("Warnung: {w}");
    }
    let stock = stocksim::ZMap::new(&program.setup.stock, 0.1, 4_000_000, None);
    preflight::check(&program, &computed, &Mach4Options::default(), stock)?;
    for f in post(&program, &computed, &Mach4Options::default()) {
        let path = std::path::Path::new(&dir).join(&f.name);
        std::fs::write(&path, f.content).map_err(|e| format!("{}: {e}", path.display()))?;
        println!("{}", path.display());
    }
    let sheet = std::path::Path::new(&dir).join(format!("{}_Einrichteblatt.html", program.number));
    std::fs::write(&sheet, setup_sheet::html(&[setup_sheet::Sheet { program: &program, computed: &computed, model: None, locked: None }])).map_err(|e| format!("{}: {e}", sheet.display()))?;
    println!("{}", sheet.display());
    let t = time::program(&program.machine, &computed.sections, program.setup.clearance);
    println!("Bearbeitungszeit (geschätzt): {}", time::format(t.seconds));
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("Fehler: {e}");
        std::process::exit(1);
    }
}

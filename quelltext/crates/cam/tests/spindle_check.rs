//! Stufe B: die Spindel über der Plananlage wird gegen Rohteil und Spannmittel geprüft.

use solidjak_cam::kinematics::MachineModel;
use solidjak_cam::stocksim::{SimCutter, SpindleShape, ZMap};
use solidjak_cam::*;

/// Ein Quader als Dreiecke (nur die Ecken zählen für die Kästen).
fn cuboid(min: [f64; 3], max: [f64; 3]) -> Vec<[[f64; 3]; 3]> {
    let c = |i: usize| [if i & 1 == 0 { min[0] } else { max[0] }, if i & 2 == 0 { min[1] } else { max[1] }, if i & 4 == 0 { min[2] } else { max[2] }];
    vec![[c(0), c(1), c(2)], [c(5), c(6), c(7)], [c(0), c(3), c(4)], [c(3), c(5), c(6)]]
}

#[test]
fn spindle_boxes_follow_the_work_directions() {
    let m = MachineModel::jak_v22();
    let n = m.spindle_nose;
    // Gehäuse 100 (Modell-X) × 120 (Modell-Y), 10 bis 90 über der Plananlage.
    let tris = cuboid([n[0] - 50.0, n[1] - 60.0, n[2] + 10.0], [n[0] + 50.0, n[1] + 60.0, n[2] + 90.0]);
    let s = SpindleShape::from_triangles(&tris, &m, 20.0, 100.0, 5.0, 0.0);
    assert_eq!(s.boxes.len(), 1, "{:?}", s.boxes);
    let b = s.boxes[0];
    // Werk-X = Modell-Y (±60), Werk-Y = −Modell-X (±50).
    assert_eq!([b[0], b[1], b[2], b[3]], [-60.0, 60.0, -50.0, 50.0]);
    assert_eq!([b[4], b[5]], [10.0, 90.0]);
}

#[test]
fn spindle_touching_the_stock_is_reported() {
    let setup = Setup::new("Setup1", [150.0, 80.0, 60.0]);
    let mut z = ZMap::new(&setup.stock, 0.25, 400_000, None);
    let lib = ToolLibrary::standard(4150.0);
    let mut tool = lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && t.diameter == 10.0).unwrap().clone();
    tool.stickout = 20.0;
    let c = SimCutter::of(&tool);
    assert!((c.gauge - 89.78).abs() < 1e-9);
    // Gehäuse ±60 × ±50, ab 5 über der Plananlage.
    z.spindle = Some(std::sync::Arc::new(SpindleShape { boxes: vec![[-60.0, 60.0, -50.0, 50.0, 5.0, 90.0]] }));
    // Spitze 100 tief neben dem Rohteil: Gehäuseunterkante bei Z −100 + 89,78 + 5 = −5,22 < 0 → berührt.
    assert_eq!(z.spindle_problem(&c, [200.0, 40.0, -100.0]), Some("Spindel berührt Rohteil"));
    // Spitze 90 tief: Unterkante bei +4,78 über der Oberkante → frei.
    assert_eq!(z.spindle_problem(&c, [200.0, 40.0, -90.0]), None);
    // Weit weg vom Rohteil: frei.
    assert_eq!(z.spindle_problem(&c, [300.0, 40.0, -100.0]), None);
    // Ohne Spindelform keine Prüfung.
    z.spindle = None;
    assert_eq!(z.spindle_problem(&c, [200.0, 40.0, -100.0]), None);
}

#[test]
fn fixed_z_plate_matches_jak_measurement() {
    // 11.6: Platte mit Z-Schienen und BF12 + Fangeisen, Unterkante 428 über dem Tisch (JAK
    // 01.12.2026), hinter der Spindel (Werk +Y = zur Säule), Vorderkante 68,5 hinter der Achse.
    let m = MachineModel::jak_v22();
    let f = m.fixed_near_spindle();
    assert_eq!(f.len(), 1);
    let b = f[0];
    assert!((b[4] - 428.0).abs() < 1e-9, "{b:?}");
    assert!((b[2] - 68.5).abs() < 0.05 && (b[3] - 159.2).abs() < 0.05, "{b:?}");
    assert!((b[0] + 93.0).abs() < 0.05 && (b[1] - 97.5).abs() < 0.05, "{b:?}");
}

#[test]
fn tall_stock_under_the_fixed_plate_is_reported() {
    // Rohteil 150 × 80, Oberkante Z 0; Tisch 440 darunter → Platte (ab 428 über Tisch) bei Z −12.
    let setup = Setup::new("Setup1", [150.0, 80.0, 60.0]);
    let mut z = ZMap::new(&setup.stock, 0.25, 400_000, None);
    let table_z = setup.stock.min[2] - 380.0;
    z.fixed = MachineModel::jak_v22().fixed_near_spindle().into_iter().map(|b| [b[0], b[1], b[2], b[3], table_z + b[4], table_z + b[5]]).collect();
    // Werkzeug vorne am Rohteil: die Platte liegt 68,5…159,2 dahinter (+Y) über dem Rohteil.
    let p = [75.0, -20.0, 5.0];
    assert_eq!(z.fixed_problem(p), Some("Rohteil stößt an feste Z-Platte"));
    // Weit vor dem Rohteil (Platte endet vor dem Rohteil): frei.
    assert_eq!(z.fixed_problem([75.0, -200.0, 5.0]), None);
    // Niedriges Rohteil: Tisch 60 unter der Oberkante → Platte 368 darüber, frei.
    z.fixed = MachineModel::jak_v22().fixed_near_spindle().into_iter().map(|b| [b[0], b[1], b[2], b[3], setup.stock.min[2] + b[4], setup.stock.min[2] + b[5]]).collect();
    assert_eq!(z.fixed_problem(p), None);
}

//! Solid JAK 28: der Hinweis auf vergessene Löcher.

mod common;
use common::*;
use solidjak_cam::program::{DrillParams, FacingParams};
use solidjak_cam::toolpath::DrillCycle;
use solidjak_cam::*;

/// Teil 100 × 60 × 15 mit zwei Durchgangslöchern im Rohteil 110 × 70 × 24: 1 mm darüber, 8 mm
/// Rest zum Spannen darunter. Unter dem Teil ist nur Abfall, ein durchgebohrtes Loch ist fertig.
#[test]
fn a_drilled_through_hole_is_done_even_with_stock_left_below_the_part() {
    let lib = ToolLibrary::standard(4150.0);
    let holes = [[25.0, 35.0], [85.0, 35.0]];
    let h = |x: f64, y: f64| -> Option<f64> {
        let inside = (5.0..=105.0).contains(&x) && (5.0..=65.0).contains(&y);
        let hole = holes.iter().any(|c| (x - c[0]).hypot(y - c[1]) < 4.25);
        (inside && !hole).then_some(-1.0)
    };
    let mesh = height_mesh(&h, [5.0, 5.0], [105.0, 65.0], 0.25, -16.0);
    let mill = lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && t.diameter == 10.0).unwrap().number;
    let drill = lib.tools.iter().find(|t| t.kind == ToolKind::Drill && t.diameter == 8.5).unwrap().number;
    let face = Operation::new("Planen1", mill, OperationKind::Facing(FacingParams { top: None, depth: 1.0, stepdown: None, stepover: None, overrun: 2.0 }));
    let bore = |holes: &[[f64; 2]]| {
        let kind = OperationKind::Drilling(DrillParams {
            holes: holes.to_vec(),
            top: Some(-1.0),
            depth: 15.0,
            tip_through: true,
            cycle: DrillCycle::ChipBreak,
            peck: None,
            chip_back: 0.1,
            optimize_order: true,
            breakthrough: 0.5,
        });
        Operation::new("Bohren1", drill, kind)
    };
    let note = |ops: Vec<Operation>| {
        let c = program(Setup::new("Setup1", [110.0, 70.0, 24.0]), ops).compute_with(&lib, Some(&mesh)).unwrap();
        c.warnings.into_iter().find(|w| w.contains("räumt in diesem Setup noch keine Bearbeitung aus"))
    };
    assert_eq!(note(vec![face.clone(), bore(&holes)]), None);
    // Ohne Bohren bleiben beide gemeldet, bis zur Unterkante des Teils.
    let open = note(vec![face.clone()]).expect("Hinweis");
    assert!(open.starts_with("Hinweis: 2 Loch") && open.contains("X25.0") && open.contains("X85.0") && open.contains("bis Z-16.0"), "{open}");
    // Eins vergessen: nur dieses.
    let one = note(vec![face, bore(&holes[..1])]).expect("Hinweis");
    assert!(one.starts_with("Hinweis: 1 Loch") && one.contains("X85.0"), "{one}");
}

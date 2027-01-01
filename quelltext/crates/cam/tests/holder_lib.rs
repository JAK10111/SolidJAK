//! Stufe B: Halterbibliothek. JAKs gemessener BT30-ER20-70 in der Bibliothek, an den
//! Werkzeugen, in der Kollisionsprüfung und in der Spindel-Länge (G28-Höhe der Simulation).

use solidjak_cam::kinematics::MachineModel;
use solidjak_cam::stocksim::{SimCutter, ZMap};
use solidjak_cam::*;

#[test]
fn standard_library_gives_jak_holder_to_tools_it_can_clamp() {
    let lib = ToolLibrary::standard(4150.0);
    assert_eq!(lib.holders.len(), 1);
    let h = lib.holder("bt30-er20-70").expect("JAKs Halter in der Bibliothek");
    assert!((h.gauge_length() - 69.78).abs() < 1e-9);
    for t in &lib.tools {
        if t.shank_diameter <= 13.0 {
            assert_eq!(t.holder, "BT30-ER20-70", "T{}", t.number);
            assert_eq!(t.holder_shape.as_ref(), Some(h), "T{}", t.number);
        } else {
            assert!(t.holder_shape.is_none(), "T{} Schaft {} passt nicht in ER20", t.number, t.shank_diameter);
        }
    }
}

#[test]
fn changing_a_holder_updates_the_tools_that_use_it() {
    let mut lib = ToolLibrary::standard(4150.0);
    let mut h = lib.holders[0].clone();
    h.segments[1].lower_diameter = 40.0;
    h.segments[1].upper_diameter = 40.0;
    let n = lib.put_holder(h.clone()).unwrap();
    assert!(n > 0);
    assert!(lib.tools.iter().filter(|t| t.holder == h.name).all(|t| t.holder_shape.as_ref() == Some(&h)));
    // Ein ungültiger Halter wird abgelehnt und ändert nichts.
    let mut bad = h.clone();
    bad.segments.clear();
    assert!(lib.put_holder(bad).is_err());
    assert_eq!(lib.holder(&h.name), Some(&h));
}

#[test]
fn older_libraries_without_holders_get_jak_holder() {
    let json = r#"{"name":"Alt","tools":[]}"#;
    let lib = ToolLibrary::from_json(json).unwrap();
    assert_eq!(lib.holders, Holder::standard());
}

/// Ein Block (0…150 × 0…80, Oberkante Z 0, 60 tief) und ein Werkzeug rechts daneben, Achse 18 mm
/// von der Wand, Spitze bei Z −60, Ausspannlänge 20. Die Spannmutter (Ø33,78) bleibt frei, der
/// Körper (Ø38,06, ab 49,78 über der Spitze = Z −10,22) ragt 1,03 mm in den Block. Mit nur dem
/// Namen schätzte die Simulation früher eine Mutter Ø34 und meldete nichts.
#[test]
fn the_holder_body_is_checked_not_only_the_nut() {
    let setup = Setup::new("Setup1", [150.0, 80.0, 60.0]);
    let z = ZMap::new(&setup.stock, 0.25, 400_000, None);
    let lib = ToolLibrary::standard(4150.0);
    let mut tool = lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && t.diameter == 10.0).unwrap().clone();
    tool.stickout = 20.0;
    tool.flute_length = 20.0;
    let p = [168.0, 40.0, -60.0];
    let c = SimCutter::of(&tool);
    let rings = c.holder.unwrap();
    assert!(!rings.estimated);
    assert!((rings.bottom() - 20.0).abs() < 1e-9 && (rings.top() - 89.78).abs() < 1e-9);
    assert_eq!(z.holder_problem(&c, p), Some("Halter berührt Rohteil"));
    // 2 mm weiter weg ist alles frei.
    assert_eq!(z.holder_problem(&c, [170.5, 40.0, -60.0]), None);
    // Nur der Name (ohne Form): geschätzte Mutter, der Körper wird nicht gesehen.
    tool.holder_shape = None;
    let c = SimCutter::of(&tool);
    assert!(c.holder.unwrap().estimated);
    assert_eq!(z.holder_problem(&c, p), None);
}

#[test]
fn the_spindle_length_uses_the_holders_projection() {
    let m = MachineModel::jak_v22();
    let lib = ToolLibrary::standard(4150.0);
    let tool = lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && t.diameter == 10.0).unwrap();
    assert!((m.tool_gauge(tool) - (69.78 + tool.stickout)).abs() < 1e-9);
    let mut bare = tool.clone();
    bare.holder_shape = None;
    assert!((m.tool_gauge(&bare) - (m.holder_projection + tool.stickout)).abs() < 1e-9);
}

#[test]
fn fusion_import_keeps_overall_and_shoulder_length() {
    let json = r#"{"data":[{"type":"flat end mill","description":"Fräser 8","unit":"millimeters","BMC":"carbide",
       "geometry":{"DC":8,"NOF":4,"LCF":20,"LB":31.5,"OAL":60,"SFDM":8,"RE":0,"shoulder-length":24},
       "post-process":{"number":3}}]}"#;
    let r = solidjak_cam::fusion_import::import(json, "Test").unwrap();
    let t = &r.library.tools[0];
    assert_eq!(t.stickout, 31.5);
    assert_eq!(t.overall(), 60.0);
    assert!(!t.overall_estimated());
    assert_eq!(t.shoulder(), 24.0);
}

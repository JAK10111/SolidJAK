//! 31 (JAK): Ohne eingetragene Fräse gibt es keinen G-Code, mit ihr schon, und ein Teil von einer
//! anderen Fräse wird abgelehnt. Eigenes Testprogramm, weil die Sperre für das ganze Programm gilt.

use serde_json::{Value, json};
use solidcraft_engine::cam::Machine;
use solidcraft_engine::{Session, cmd::own_machine};

/// Eine große Portalfräse.
fn portal(travel_x: f64) -> Value {
    json!({"kind": "own", "name": "Portal", "x": [0, travel_x], "y": [0, 400], "z": [-180, 0], "table": [700, 500], "spindle": [0, 0, 200], "head": 80, "keep": true})
}

fn part(s: &mut Session) {
    s.execute("cam.setup", &json!({"size": [60, 40, 12], "number": 1003, "program_name": "Platte"})).unwrap();
    let lib = s.execute("cam.tool_library", &json!({})).unwrap();
    let t = lib["tools"].as_array().unwrap().iter().find(|t| t["kind"] == "Schaftfräser" && t["diameter"] == 10.0).unwrap()["number"].clone();
    s.execute("cam.face", &json!({"tool": t, "depth": 0.5})).unwrap();
}

#[test]
fn g_code_needs_the_machine_of_this_computer() {
    solidcraft_engine_app::install();
    let file = std::env::temp_dir().join(format!("solidjak-sperre-{}", std::process::id())).join("maschine.json");
    own_machine::use_file(file.clone());
    own_machine::require(true);
    let post = |s: &mut Session| s.execute("cam.post", &json!({})).map_err(|e| e.to_string());
    let probe = |s: &mut Session| s.execute("cam.probe_wcs", &json!({"what": "corner"})).map_err(|e| e.to_string());

    // Nichts eingetragen: keine Datei, sondern eine Meldung, die sagt, wo es weitergeht.
    let mut old = Session::default();
    part(&mut old);
    for refused in [post(&mut old), probe(&mut old)] {
        let why = refused.expect_err("ohne Fräse kein G-Code");
        assert!(why.contains("kennt deine Fräse noch nicht") && why.contains("Maschinenbibliothek"), "{why}");
    }

    // Eingetragen und behalten: ein neues Teil hat sie schon, und es gibt G-Code.
    let mut s = Session::default();
    s.execute("cam.machine_library", &portal(600.0)).unwrap();
    assert_eq!(own_machine::get().map(|m| m.name), Some("Portal".to_owned()));
    let mut new = Session::default();
    part(&mut new);
    assert_eq!(new.execute("cam.machine_library", &json!({})).unwrap()["machine"]["name"], "Portal");
    let code = post(&mut new).expect("mit Fräse gibt es G-Code");
    assert!(code["files"][0]["content"].as_str().is_some_and(|c| c.contains("G21")));
    probe(&mut new).expect("mit Fräse gibt es das Antast-Makro");

    // Das alte Teil steht noch auf der anderen Fräse. Ein Druck, und es passt.
    let why = post(&mut old).expect_err("Teil von einer anderen Fräse");
    assert!(why.contains("Meine Fräse nehmen"), "{why}");
    old.execute("cam.machine_library", &json!({"take_own": true})).unwrap();
    post(&mut old).expect("jetzt passt die Fräse");

    // Zu kurzer Weg: die Prüfung rechnet mit der eingetragenen Fräse und lehnt ab.
    new.execute("cam.machine_library", &portal(30.0)).unwrap();
    let why = post(&mut new).expect_err("60 mm Teil auf 30 mm Weg");
    assert!(why.contains('X'), "{why}");

    // Die JAK Fräse eingetragen: Teile von früher laufen wie bisher.
    own_machine::put(&Machine::jak_mill()).unwrap();
    let mut jak = Session::default();
    part(&mut jak);
    post(&mut jak).expect("JAK Fräse");
    std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
}

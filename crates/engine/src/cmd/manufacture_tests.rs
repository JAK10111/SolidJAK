//! The Manufacture commands (`cam.*`): the demo plate of the CAM core, built through commands.

use serde_json::{Value, json};

use crate::Session;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    match s.execute(id, &p) {
        Ok(v) => v,
        Err(e) => panic!("{id}: {e}"),
    }
}

/// The T number of the first tool of `kind` (German label) and diameter `d` (any with `None`).
fn tool(s: &mut Session, kind: &str, d: Option<f64>) -> u64 {
    let lib = run(s, "cam.tool_library", json!({}));
    let tools = lib["tools"].as_array().cloned().unwrap_or_default();
    tools
        .iter()
        .find(|t| t["kind"] == kind && d.is_none_or(|d| t["diameter"].as_f64() == Some(d)))
        .and_then(|t| t["number"].as_u64())
        .unwrap_or_else(|| panic!("{kind} {d:?} not in the library"))
}

fn demo(s: &mut Session) {
    run(s, "cam.setup", json!({"size": [130, 64, 12], "number": 1003, "program_name": "Demo 2D"}));
    let (m12, m10, m8) = (tool(s, "Schaftfräser", Some(12.0)), tool(s, "Schaftfräser", Some(10.0)), tool(s, "Schaftfräser", Some(8.0)));
    let d5 = tool(s, "Bohrer", Some(5.0));
    let chamfer = tool(s, "Fasenfräser", None);
    let pocket = json!({"type": "rect", "min": [35, 17], "max": [95, 47], "corner_radius": 6});
    run(s, "cam.face", json!({"tool": m12, "depth": 0.5}));
    run(s, "cam.pocket", json!({"tool": m10, "shape": pocket, "top": -0.5, "depth": 2}));
    run(
        s,
        "cam.contour",
        json!({"tool": m10, "shape": {"type": "rect", "min": [0, 0], "max": [130, 64], "corner_radius": 5}, "side": "outside", "top": -0.5, "depth": 3}),
    );
    run(s, "cam.bore", json!({"tool": m8, "holes": [[15, 32], [115, 32]], "diameter": 12, "top": -0.5, "depth": 4, "pitch": 0.8}));
    run(s, "cam.chamfer", json!({"tool": chamfer, "shape": pocket, "side": "inside", "top": -0.5, "width": 0.5}));
    run(s, "cam.drill", json!({"tool": d5, "holes": [[50, 8], [80, 8]], "top": -0.5, "depth": 6}));
}

#[test]
fn the_demo_plate_posts_through_the_commands() {
    let mut s = Session::default();
    demo(&mut s);
    let ops = run(&mut s, "cam.operations", json!({}));
    let names: Vec<&str> = ops["operations"].as_array().map(|a| a.iter().filter_map(|o| o["name"].as_str()).collect()).unwrap_or_default();
    assert_eq!(names, ["Planen1", "Tasche1", "Kontur1", "Bohrfraesen1", "Fase1", "Bohren1"]);
    let sim = run(&mut s, "cam.simulate", json!({}));
    assert_eq!(sim["sections"].as_array().map(Vec::len), Some(6));
    assert!(sim["seconds"].as_f64().is_some_and(|t| t > 60.0), "{sim}");
    let posted = run(&mut s, "cam.post", json!({}));
    let code = posted["files"][0]["content"].as_str().unwrap_or_default();
    assert!(code.starts_with('%') || code.contains("(1003)"), "{code}");
    for needle in ["G91.1", "M6", "G43 Z", " H1", "G28 G91 Z0.", "M3", "M30"] {
        assert!(code.contains(needle), "{needle} missing");
    }
    // Same program as the core's demo, so the same G-code as the file run on the mill.
    assert!(code.contains("G2") || code.contains("G3"));
    let sheet = run(&mut s, "cam.setup_sheet", json!({}));
    assert!(sheet["html"].as_str().is_some_and(|h| h.contains("Planen1")));
}

#[test]
fn an_operation_that_does_not_compute_changes_nothing() {
    let mut s = Session::default();
    demo(&mut s);
    let before = s.cam.clone();
    // A tool that is not in the library, a pocket narrower than the tool, a stepdown far too small.
    let m10 = tool(&mut s, "Schaftfräser", Some(10.0));
    let d5 = tool(&mut s, "Bohrer", Some(5.0));
    for (id, p) in [
        ("cam.face", json!({"tool": 999, "depth": 1})),
        ("cam.pocket", json!({"tool": m10, "shape": {"type": "circle", "center": [10, 10], "diameter": 6}, "depth": 1})),
        ("cam.face", json!({"tool": m10, "depth": 1000, "stepdown": 0.001})),
        ("cam.contour", json!({"tool": d5, "shape": {"type": "circle", "center": [10, 10], "diameter": 20}, "depth": 1})),
        ("cam.drill", json!({"tool": d5, "holes": [], "depth": 1})),
        ("cam.drill", json!({"tool": d5, "holes": [[1e12, 0]], "depth": 1})),
        ("cam.pocket", json!({"tool": m10, "shape": {"type": "polygon", "points": [[0, 0], [10, 0]]}, "depth": 1})),
        ("cam.setup", json!({"size": [0, 10, 10]})),
        ("cam.setup", json!({"wcs": 60})),
    ] {
        assert!(s.execute(id, &p).is_err(), "{id} {p}");
        assert_eq!(s.cam, before, "{id} {p} changed the program");
    }
}

#[test]
fn replace_remove_and_reorder() {
    let mut s = Session::default();
    demo(&mut s);
    let m8 = tool(&mut s, "Schaftfräser", Some(8.0));
    run(&mut s, "cam.face", json!({"tool": m8, "depth": 0.3, "replace": 0}));
    let ops = run(&mut s, "cam.operations", json!({}));
    assert_eq!(ops["operations"][0]["tool"].as_u64(), Some(m8));
    assert_eq!(ops["operations"][0]["name"], "Planen1");
    run(&mut s, "cam.operation", json!({"index": 5, "action": "up"}));
    run(&mut s, "cam.operation", json!({"index": 0, "action": "remove"}));
    let ops = run(&mut s, "cam.operations", json!({}));
    let names: Vec<&str> = ops["operations"].as_array().map(|a| a.iter().filter_map(|o| o["name"].as_str()).collect()).unwrap_or_default();
    assert_eq!(names, ["Tasche1", "Kontur1", "Bohrfraesen1", "Bohren1", "Fase1"]);
    run(&mut s, "cam.operation", json!({"index": 0, "action": "disable"}));
    let sim = run(&mut s, "cam.simulate", json!({}));
    assert_eq!(sim["sections"].as_array().map(Vec::len), Some(4));
}

#[test]
fn a_cam_file_opens_as_it_was_saved() {
    let mut s = Session::default();
    demo(&mut s);
    let dir = std::env::temp_dir().join(format!("solidjak_cam_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("demo.jakcam").to_string_lossy().to_string();
    run(&mut s, "cam.save", json!({"path": path}));
    let saved = s.cam.clone();
    let mut t = Session::default();
    let opened = run(&mut t, "cam.open", json!({"path": path}));
    assert_eq!(opened["operations"].as_u64(), Some(6));
    assert_eq!(t.cam, saved);
    let tap = dir.join("1003.tap").to_string_lossy().to_string();
    let posted = run(&mut t, "cam.post", json!({"path": tap}));
    assert_eq!(posted["written"][0].as_str(), Some(tap.as_str()));
    assert!(std::fs::read_to_string(&tap).is_ok_and(|c| c.contains("M30")));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(t.execute("cam.open", &json!({"text": "{\"nope\": 1}"})).is_err());
}

#[test]
fn the_machine_and_tools_can_be_changed() {
    let mut s = Session::default();
    let m = run(&mut s, "cam.machine_library", json!({"max_rpm": 24000, "post": {"stop_with_m0": true}}));
    assert_eq!(m["machine"]["max_rpm"].as_f64(), Some(24000.0));
    assert_eq!(m["post"]["stop_with_m0"], true);
    assert!(s.execute("cam.machine_library", &json!({"max_rpm": -1})).is_err());
    assert!(s.execute("cam.machine_library", &json!({"x": [10, 0]})).is_err());
    let lib = run(&mut s, "cam.tool_library", json!({}));
    let first = lib["tools"][0]["tool"].clone();
    let mut changed = first.clone();
    changed["number"] = json!(77);
    changed["description"] = json!("Mein Fräser");
    let lib = run(&mut s, "cam.tool_library", json!({"put": changed}));
    assert!(lib["tools"].as_array().is_some_and(|t| t.iter().any(|t| t["number"] == 77)));
    let lib = run(&mut s, "cam.tool_library", json!({"remove": 77}));
    assert!(!lib["tools"].as_array().is_some_and(|t| t.iter().any(|t| t["number"] == 77)));
}

/// 6a: Setup wie Fusion – Körper als Modell, relative Quadergröße, Nullpunkt auf einem Box-Punkt.
#[test]
fn setup_from_a_body_with_stock_offsets_and_a_box_point() {
    let mut s = Session::default();
    run(&mut s, "solid.box", json!({"length": 155.665, "width": 20, "height": 9}));
    let body = s.world_state().expect("world").bodies.first().map(|b| b.name.clone()).expect("a body");
    let r = run(
        &mut s,
        "cam.setup",
        json!({"body": body, "stock": {"mode": "relative_box", "offset_mode": "sides_top_bottom", "side": 1, "top": 1, "bottom": 0}, "origin": {"mode": "stock_box_point", "point": [0, 0, 2]}, "wcs_call": 0}),
    );
    let su = &r["setup"];
    let (min, max) = (su["stock"]["min"].as_array().cloned().expect("min"), su["stock"]["max"].as_array().cloned().expect("max"));
    let f = |v: &Value| v.as_f64().expect("number");
    assert!((f(&max[0]) - f(&min[0]) - 157.665).abs() < 1e-6 && (f(&max[1]) - f(&min[1]) - 22.0).abs() < 1e-6 && (f(&max[2]) - f(&min[2]) - 10.0).abs() < 1e-6, "{su}");
    assert!(f(&max[2]).abs() < 1e-9 && f(&min[0]).abs() < 1e-9, "origin links vorne oben: {su}");
    assert_eq!(su["wcs"], 54);
    // A pocket at model X 20 / Y 10, then the origin moves to the middle of the top: the pocket stays.
    let m = tool(&mut s, "Schaftfräser", Some(5.0));
    let o = su["origin_world"].as_array().cloned().expect("origin");
    let (cx, cy) = (20.0 - f(&o[0]), 10.0 - f(&o[1]));
    run(&mut s, "cam.pocket", json!({"tool": m, "shape": {"type": "circle", "center": [cx, cy], "diameter": 8}, "depth": 2}));
    let r = run(&mut s, "cam.setup", json!({"origin": {"point": [1, 1, 2]}}));
    let o = r["setup"]["origin_world"].as_array().cloned().expect("origin");
    let ops = run(&mut s, "cam.operations", json!({}));
    let c = &ops["operations"][0]["operation"]["kind"]["Pocket2D"]["shape"]["Circle"]["center"];
    assert!((f(&c[0]) + f(&o[0]) - 20.0).abs() < 1e-6 && (f(&c[1]) + f(&o[1]) - 10.0).abs() < 1e-6, "{c} {o:?}");
    run(&mut s, "cam.simulate", json!({}));
    // Cylinder and tube are possible stocks too.
    let r = run(&mut s, "cam.setup", json!({"stock": {"mode": "relative_cylinder", "side": 2}}));
    assert!(r["setup"]["stock_shape"]["Cylinder"].is_object(), "{}", r["setup"]);
    assert!(s.execute("cam.setup", &json!({"stock": {"mode": "fixed_tube", "diameter": 30, "length": 12, "inner_diameter": 40}})).is_err());
    assert!(s.execute("cam.setup", &json!({"body": "Gibtsnicht"})).is_err());
    assert!(s.execute("cam.setup", &json!({"wcs_call": 7})).is_err());
}

/// 6c: a 2D-Tasche with two chains and Fusion's heights („Von … + Versatz“) instead of top/depth.
#[test]
fn pocket_with_two_chains_and_heights() {
    let mut s = Session::default();
    run(&mut s, "cam.setup", json!({"size": [100, 60, 10]}));
    let m6 = tool(&mut s, "Schaftfräser", Some(6.0));
    let a = json!({"type": "rect", "min": [10, 10], "max": [40, 30], "corner_radius": 4});
    let b = json!({"type": "circle", "center": [70, 40], "diameter": 20});
    let heights = json!({
        "clearance": {"from": "retract", "offset": 10}, "retract": {"from": "stock_top", "offset": 3},
        "top": {"from": "stock_top", "offset": 0}, "bottom": {"from": "contour", "offset": -0.5}, "contour_z": -2
    });
    let r = run(&mut s, "cam.pocket", json!({"tool": m6, "shapes": [a, b], "heights": heights}));
    assert_eq!(r["name"], "Tasche1");
    let ops = run(&mut s, "cam.operations", json!({}));
    let op = &ops["operations"][0]["operation"];
    assert_eq!(op["more_shapes"].as_array().map(Vec::len), Some(1));
    assert_eq!(op["heights"]["bottom"]["from"], "contour");
    let sim = run(&mut s, "cam.simulate", json!({}));
    assert!((sim["sections"][0]["min_z"].as_f64().unwrap() + 2.5).abs() < 1e-9, "{sim}");
    // A reference the height can't use is refused with the height's name.
    let bad = s.execute("cam.pocket", &json!({"tool": m6, "shapes": [a], "heights": {"retract": {"from": "retract"}}}));
    assert!(bad.unwrap_err().to_string().contains("Rückzugshöhe"));
    // Several chains only where there is a shape.
    let bad = s.execute("cam.drill", &json!({"tool": m6, "holes": [[5, 5]], "depth": 1, "shapes": [a, b]}));
    assert!(bad.is_err());
}

/// 6c2: Bohren mit Höhen (Lochboden) und Durchbruchtiefe, Planen bis zur Endhöhe.
#[test]
fn drill_with_breakthrough_and_face_with_heights() {
    let mut s = Session::default();
    run(&mut s, "cam.setup", json!({"size": [100, 60, 10]}));
    let m6 = tool(&mut s, "Schaftfräser", Some(6.0));
    let heights = json!({"bottom": {"from": "contour", "offset": 0}, "contour_z": -10});
    let lib = run(&mut s, "cam.tool_library", json!({}));
    let drill = lib["tools"].as_array().and_then(|a| a.iter().find(|t| t["kind"] == "Bohrer")).and_then(|t| t["number"].as_u64());
    if let Some(dr) = drill {
        run(&mut s, "cam.drill", json!({"tool": dr, "holes": [[20, 30], [80, 30]], "heights": heights, "tip_through": true, "breakthrough": 0.5}));
        let ops = run(&mut s, "cam.operations", json!({}));
        assert_eq!(ops["operations"][0]["operation"]["kind"]["Drilling"]["breakthrough"].as_f64(), Some(0.5), "{ops}");
        assert!(s.execute("cam.drill", &json!({"tool": dr, "holes": [[1, 1]], "depth": 1, "breakthrough": -1})).is_err());
    }
    run(&mut s, "cam.face", json!({"tool": m6, "heights": {"bottom": {"from": "stock_top", "offset": -1.5}}}));
    let sim = run(&mut s, "cam.simulate", json!({}));
    let last = sim["sections"].as_array().and_then(|a| a.last()).cloned().unwrap_or_default();
    assert!((last["min_z"].as_f64().unwrap_or(0.0) + 1.5).abs() < 1e-9, "{sim}");
}

/// 7: 3D am Modell des Setups: Adaptiv, Flach, Parallel; ohne Modell klare Meldung.
#[test]
fn three_d_strategies_use_the_setup_model() {
    let mut s = Session::default();
    run(&mut s, "solid.box", json!({"length": 60, "width": 40, "height": 20}));
    run(&mut s, "solid.box", json!({"length": 30, "width": 20, "height": 8, "corner": [15, 10, 12], "operation": "cut"}));
    let lib = run(&mut s, "cam.tool_library", json!({}));
    let find = |kind: &str, d: f64| lib["tools"].as_array().and_then(|a| a.iter().find(|t| t["kind"] == kind && t["diameter"] == d)).and_then(|t| t["number"].as_u64());
    let flat6 = find("Schaftfräser", 6.0).or_else(|| find("FlatEndMill", 6.0));
    let ball6 = find("Kugelfräser", 6.0).or_else(|| find("BallEndMill", 6.0));
    // Ohne Modell: Fehler mit Hinweis aufs Setup.
    run(&mut s, "cam.setup", json!({"size": [70, 50, 22]}));
    if let Some(t) = flat6 {
        let e = s.execute("cam.adaptive3d", &json!({"tool": t})).unwrap_err().to_string();
        assert!(e.contains("Modell"), "{e}");
    }
    let body = s.world_state().unwrap().bodies[0].name.clone();
    run(&mut s, "cam.setup", json!({"body": body, "stock": {"mode": "relative_box", "offset_mode": "sides_top_bottom", "side": 3, "top": 1, "bottom": 0}}));
    if let (Some(f), Some(b)) = (flat6, ball6) {
        run(&mut s, "cam.adaptive3d", json!({"tool": f, "stepover": 1.5, "stepdown": 2, "stock_radial": 0.3, "stock_axial": 0.2}));
        run(&mut s, "cam.flat", json!({"tool": f}));
        run(&mut s, "cam.parallel", json!({"tool": b, "stepover": 1.0}));
        let sim = run(&mut s, "cam.simulate", json!({}));
        assert_eq!(sim["sections"].as_array().map(Vec::len), Some(3), "{sim}");
    }
}

/// 17 Teil 2: Verbindung und 3D-Einschränkungen über die Befehle – gespeichert, beim
/// Rückgängig-machen wieder weg, Fehler mit Hinweis.
#[test]
fn linking_and_limits_through_the_commands() {
    let mut s = Session::default();
    run(&mut s, "solid.box", json!({"length": 60, "width": 40, "height": 20}));
    let body = s.world_state().unwrap().bodies[0].name.clone();
    run(&mut s, "cam.setup", json!({"body": body, "stock": {"mode": "relative_box", "offset_mode": "sides_top_bottom", "side": 3, "top": 1, "bottom": 0}}));
    let m6 = tool(&mut s, "Schaftfräser", Some(6.0));
    let linking = json!({"retract": "minimum", "safe_distance": 1.5, "keep_down": true, "stay_down": 30,
        "lead_in": {"on": true, "radius": 3, "sweep": 90, "linear": 1, "perpendicular": false, "vertical": 0}, "lead_out": {"on": true, "radius": 3}, "ramp": "auto"});
    run(&mut s, "cam.contour", json!({"tool": m6, "shape": {"type": "rect", "min": [0, 0], "max": [60, 40], "corner_radius": 0}, "side": "outside", "depth": 3, "linking": linking}));
    let op = s.cam.as_ref().unwrap().program.operations[0].clone();
    let l = op.linking.expect("Verbindung gespeichert");
    assert_eq!(l.retract, crate::cam::linking::Retract::Minimum);
    assert!((l.safe_distance - 1.5).abs() < 1e-12 && (l.lead_in.linear - 1.0).abs() < 1e-12 && !l.same_out);
    // Ein falscher Wert: Fehler mit dem Namen des Feldes.
    let e = s.execute("cam.contour", &json!({"tool": m6, "shape": {"type": "circle", "center": [30, 20], "diameter": 10}, "side": "inside", "depth": 1, "linking": {"retract": "halb"}})).unwrap_err().to_string();
    assert!(e.contains("Rückzugsart"), "{e}");
    // 3D: Bearbeitungsgrenze und Neigung; bei 2D gibt es das nicht.
    run(&mut s, "cam.parallel", json!({"tool": m6, "stepover": 2, "skip_flat": false, "limits": {"mode": "silhouette", "containment": "inside", "offset": 0.5, "slope": [0, 45]}}));
    let lim = s.cam.as_ref().unwrap().program.operations[1].limits.clone().expect("Grenzen gespeichert");
    assert_eq!(lim.mode, crate::cam::limits::BoundaryMode::Silhouette);
    assert_eq!(lim.slope, Some([0.0, 45.0]));
    let e = s.execute("cam.pocket", &json!({"tool": m6, "shape": {"type": "circle", "center": [30, 20], "diameter": 20}, "depth": 1, "limits": {"mode": "box"}})).unwrap_err().to_string();
    assert!(e.contains("3D"), "{e}");
    // Das CAM-Modell kennt seine Flächen (für Flächen meiden).
    // 22/23: der Quader ist oben ganz eben – Parallel sagt, was stattdessen zu tun ist.
    let e = s.execute("cam.parallel", &json!({"tool": m6, "stepover": 2, "limits": {"mode": "silhouette", "containment": "inside", "offset": 0.5}})).unwrap_err().to_string();
    assert!(e.contains("alles eben"), "{e}");
    let m = s.cam.as_ref().unwrap().model.clone().expect("Modell");
    assert_eq!(m.faces.len(), m.tris.len());
    run(&mut s, "cam.parallel", json!({"tool": m6, "stepover": 2, "skip_flat": false, "replace": 1, "limits": {"mode": "none", "avoid": [m.faces[0]], "avoid_gap": 0.5}}));
}

/// 23: keine Platzhalter mehr – jeder CAM-Befehl tut etwas, und falsche Eingaben sagen, was fehlt.
#[test]
fn guided_strategies_and_probing_say_what_is_missing() {
    let mut s = Session::default();
    run(&mut s, "solid.box", json!({"length": 60, "width": 40, "height": 10}));
    run(&mut s, "cam.setup", json!({"body": "Body1", "stock": {"mode": "relative_box", "offset_mode": "sides_top_bottom", "side": 0, "top": 1, "bottom": 0}, "origin": {"mode": "stock_box_point", "point": [0, 0, 2]}}));
    let ball = tool(&mut s, "Kugelfräser", Some(6.0));
    for (id, needs) in [("cam.trace", "edges"), ("cam.morph", "edges"), ("cam.blend", "edges"), ("cam.morphed_spiral", "edges"), ("cam.geodesic", "edges"), ("cam.flow", "face")] {
        let e = s.execute(id, &json!({"tool": ball})).unwrap_err().to_string();
        assert!(e.contains(needs), "{id}: {e}");
    }
    let edge = json!([[[0, 0, -1], [60, 0, -1]], [[0, 40, -1], [60, 40, -1]]]);
    run(&mut s, "cam.morph", json!({"tool": ball, "edges": edge, "stepover": 1, "stock_to_leave": 0.2}));
    assert!(s.execute("cam.morph", &json!({"tool": ball, "edges": edge, "stepover": -1})).is_err());
    assert_eq!(s.cam.as_ref().map(|c| c.program.operations.len()), Some(1));
    // Speichern und öffnen.
    let p = std::env::temp_dir().join(format!("solidjak23_{}.jakcam", std::process::id()));
    let path = p.to_string_lossy().to_string();
    run(&mut s, "cam.save", json!({"path": path}));
    let before = s.cam.as_ref().map(|c| c.program.operations.clone());
    run(&mut s, "cam.open", json!({"path": path}));
    let _ = std::fs::remove_file(&p);
    assert_eq!(s.cam.as_ref().map(|c| c.program.operations.clone()), before);
    // WKS antasten: ein Makro, das Programm bleibt.
    let v = run(&mut s, "cam.probe_wcs", json!({"what": "plate", "plate": 12.5}));
    assert_eq!(v["name"], "m1031.mcs");
    assert!(v["content"].as_str().is_some_and(|c| c.contains("set(5223, newZ)") && c.contains("(12.5)")), "{v}");
    assert!(s.execute("cam.probe_wcs", &json!({"search": 0.1})).is_err());
    assert_eq!(s.cam.as_ref().map(|c| c.program.operations.clone()), before);
}

#[test]
fn bad_setup_cannot_write_or_return_nc_even_when_inactive() {
    let mut s=Session::default();
    run(&mut s,"cam.setup",json!({"size":[60,30,10]}));
    let t=tool(&mut s,"Schaftfräser",Some(8.0));
    run(&mut s,"cam.face",json!({"tool":t,"depth":0.5}));
    let cam=s.cam.as_mut().unwrap();
    let mut invalid=cam.program.clone();
    invalid.machine.x.max=1.;
    cam.setups=vec![cam.program.clone(),invalid];
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.tap");
    std::fs::write(&path,"bestehende Datei").unwrap();
    for args in [json!({"setups":"all"}), json!({"setups":"all","path":path})] {
        let e=s.execute("cam.post",&args).unwrap_err();
        assert!(e.to_string().contains("Achse X"),"{e}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(),"bestehende Datei");
    }
    s.cam.as_mut().unwrap().activate(1).unwrap();
    assert!(s.execute("cam.post",&json!({"path":path})).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(),"bestehende Datei");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn invalid_cam_file_preserves_the_open_program() {
    let mut s = Session::default();
    demo(&mut s);
    let old = s.cam.clone();
    let mut invalid = serde_json::to_value(&old).unwrap();
    invalid["active"] = json!(999);
    assert!(s.execute("cam.open", &json!({"text": invalid.to_string()})).is_err());
    assert_eq!(s.cam, old);
}

#[test]
fn saving_a_design_does_not_destroy_an_unreadable_cam_file() {
    let dir = tempfile::tempdir().unwrap();
    let design = dir.path().join("test.sc");
    let file = design.with_extension("jakcam");
    std::fs::write(&file, "broken").unwrap();
    let mut s = Session::default();
    let mut answer = json!({});
    crate::cmd::manufacture::save_beside(&mut s,design.to_str().unwrap(),&mut answer);
    assert!(answer["warnings"][0].as_str().unwrap().contains("nicht lesbar"));
    assert_eq!(std::fs::read_to_string(file).unwrap(), "broken");
}

/// 25: die Maschine gilt für alle Setups, und ein Fehler ändert gar nichts.
#[test]
fn the_machine_is_the_same_in_every_setup_and_a_bad_value_changes_nothing() {
    let mut s = Session::default();
    demo(&mut s);
    run(&mut s, "cam.setup_new", json!({}));
    run(&mut s, "cam.machine_library", json!({"max_feed": 1234.0}));
    let all = s.cam.as_ref().expect("cam").all();
    assert!(all.len() > 1 && all.iter().all(|p| p.machine.max_feed == 1234.0));
    let was = s.cam.clone();
    for bad in [json!({"max_feed": 900.0, "min_rpm": 9000, "max_rpm": 100}), json!({"max_feed": 900.0, "x": [10, 0]}), json!({"max_feed": 900.0, "post": {"line_numbers": "nein"}})] {
        assert!(s.execute("cam.machine_library", &bad).is_err(), "{bad}");
        assert_eq!(s.cam, was, "{bad}");
    }
}

/// 25: unsinnige Werkzeugmaße werden mit einem Grund abgelehnt.
#[test]
fn a_tool_with_impossible_sizes_is_refused() {
    let mut s = Session::default();
    let lib = run(&mut s, "cam.tool_library", json!({}));
    let tools: Vec<Value> = lib["tools"].as_array().expect("tools").iter().map(|t| t["tool"].clone()).collect();
    for t in &tools {
        run(&mut s, "cam.tool_library", json!({"put": t}));
    }
    for (key, value) in [
        ("flute_length", json!(-5.0)),
        ("flute_length", json!(0.0)),
        ("stickout", json!(0.0)),
        ("shank_diameter", json!(-1.0)),
        ("overall_length", json!(-1.0)),
        ("shoulder_length", json!(-1.0)),
        ("corner_radius", json!(-0.1)),
        ("corner_radius", json!(400.0)),
        ("tip_angle", json!(-90.0)),
        ("flutes", json!(0)),
        ("length_offset", json!(0)),
    ] {
        let mut t = tools[0].clone();
        t[key] = value;
        assert!(s.execute("cam.tool_library", &json!({"put": t})).is_err(), "{key}");
    }
}

/// 25: eine beschädigte CAM-Datei neben dem Teil wird gemeldet und bleibt unverändert.
#[test]
fn a_broken_cam_file_beside_the_design_is_said() {
    use crate::cmd::manufacture::{beside_path, load_beside};
    let dir = std::env::temp_dir().join(format!("solidjak-25-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let design = dir.join("Teil.solidcraft").to_string_lossy().into_owned();
    let mut s = Session { path: Some(design.clone()), ..Default::default() };
    assert_eq!(load_beside(&mut s), None);
    std::fs::write(beside_path(&design), "{\"program\": 3").expect("write");
    let mut s = Session { path: Some(design.clone()), ..Default::default() };
    assert!(matches!(load_beside(&mut s), Some(Err(e)) if e.contains("nicht lesbar")));
    assert_eq!(load_beside(&mut s), None, "nur einmal gemeldet");
    assert_eq!(std::fs::read_to_string(beside_path(&design)).expect("read"), "{\"program\": 3");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 25: das gemerkte Prüfergebnis gilt nur für dieselben Bahnen; Name und Nummer dürfen anders sein.
#[test]
fn a_remembered_check_follows_the_program() {
    let mut s = Session::default();
    demo(&mut s);
    let first = crate::cmd::manufacture::post_job(&mut s, false, None).expect("job").run().expect("run");
    assert_eq!(first.len(), 1);
    let code = |v: &Value| v["files"][0]["content"].as_str().unwrap_or_default().to_string();
    let a = code(&run(&mut s, "cam.post", json!({})));
    run(&mut s, "cam.nc_program", json!({"number": 4711, "comment": "NEUER KOMMENTAR"}));
    let b = code(&run(&mut s, "cam.post", json!({})));
    assert!(b.contains("4711") && b.contains("NEUER KOMMENTAR"));
    let moves = |c: &str| c.lines().filter(|l| l.contains(" X") || l.contains(" Z")).map(|l| l.split_once(' ').map_or(l, |x| x.1).to_string()).collect::<Vec<_>>();
    assert_eq!(moves(&a), moves(&b));
    run(&mut s, "cam.machine_library", json!({"max_rpm": 1000}));
    let slow = code(&run(&mut s, "cam.post", json!({})));
    let fastest = |c: &str| c.split_whitespace().filter_map(|w| w.strip_prefix('S')?.trim_end_matches('.').parse::<f64>().ok()).fold(0.0, f64::max);
    assert!(fastest(&b) > 1000.0 && fastest(&slow) <= 1000.0 && fastest(&slow) > 0.0, "die neue Grenze gilt sofort: {} dann {}", fastest(&b), fastest(&slow));
}

/// 27: nach einem Fräserbruch: nur der Rest ab einer Zeile, mit vollem Anfang (Werkzeug, Spindel).
#[test]
fn the_rest_of_a_program_after_a_broken_cutter() {
    let mut s = Session::default();
    demo(&mut s);
    let whole = run(&mut s, "cam.post", json!({}));
    let code = whole["files"][0]["content"].as_str().unwrap_or_default().to_string();
    let lines: Vec<&str> = code.lines().collect();
    let next = lines.iter().position(|l| l.to_uppercase().contains("KONTUR1") && l.starts_with('N')).unwrap_or_else(|| panic!("{code}"));
    // Mitten in der Tasche davor: die N-Nummer, wie sie an der Steuerung steht.
    let number = |i: usize| lines[i].trim_start_matches('N').split_whitespace().next().and_then(|n| n.parse::<u32>().ok());
    let at = (0..next - 10).rev().find_map(number).expect("N-Nummer");
    let rest = run(&mut s, "cam.post", json!({"resume": {"line": at}}));
    assert_eq!(rest["resume"]["name"], "Tasche1 (weiter)", "{}", rest["resume"]);
    let part = rest["files"][0]["content"].as_str().unwrap_or_default().to_uppercase();
    for (has, words) in [(true, "TASCHE1"), (true, "KONTUR1"), (true, "BOHREN1"), (true, "M6"), (true, "M3"), (true, "M30"), (false, "PLANEN1")] {
        assert_eq!(part.contains(words), has, "{words}\n{part}");
    }
    assert!(part.lines().count() < code.lines().count());
    // Eine Zeile, die es nicht gibt, sagt das.
    let e = s.execute("cam.post", &json!({"resume": {"line": 999_999}})).expect_err("keine Zeile").to_string();
    assert!(e.contains("Zeile"), "{e}");
}

/// 27: mehrere gleiche Teile: programmiert wird eins, gefräst werden alle.
#[test]
fn several_equal_parts_in_one_program() {
    let mut s = Session::default();
    demo(&mut s);
    let one = run(&mut s, "cam.post", json!({}));
    run(&mut s, "cam.setup", json!({"parts": {"nx": 2, "ny": 2, "dx": 140, "dy": 74}}));
    let sim = run(&mut s, "cam.simulate", json!({}));
    assert_eq!(sim["sections"].as_array().map(Vec::len), Some(24), "{sim}");
    let all = run(&mut s, "cam.post", json!({}));
    let code = |v: &Value| v["files"][0]["content"].as_str().unwrap_or_default().to_string();
    let (one, all) = (code(&one), code(&all));
    assert!(all.contains("4 GLEICHE TEILE"), "{}", all.lines().take(12).collect::<Vec<_>>().join("\n"));
    let changes = |c: &str| c.lines().filter(|l| l.contains(" M6")).count();
    assert_eq!(changes(&one), changes(&all), "Werkzeug für Werkzeug: nicht mehr Wechsel als bei einem Teil");
    let far = |c: &str, axis: char| c.split_whitespace().filter_map(|w| w.strip_prefix(axis)?.parse::<f64>().ok()).fold(f64::MIN, f64::max);
    assert!((far(&all, 'X') - far(&one, 'X') - 140.0).abs() < 0.01 && (far(&all, 'Y') - far(&one, 'Y') - 74.0).abs() < 0.01);
    // Teil für Teil: öfter wechseln.
    run(&mut s, "cam.setup", json!({"parts": {"nx": 2, "ny": 2, "dx": 140, "dy": 74, "order": "by_part"}}));
    assert!(changes(&code(&run(&mut s, "cam.post", json!({})))) > changes(&one));
    // Zu eng wird abgelehnt und ändert nichts; null ist wieder ein Teil.
    let e = s.execute("cam.setup", &json!({"parts": {"nx": 2, "ny": 1, "dx": 100, "dy": 0}})).expect_err("zu eng").to_string();
    assert!(e.contains("mindestens 130 mm"), "{e}");
    assert_eq!(s.cam.as_ref().and_then(|c| c.program.setup.parts.as_ref()).map(|p| p.count()), Some(4));
    run(&mut s, "cam.setup", json!({"parts": null}));
    assert_eq!(code(&run(&mut s, "cam.post", json!({}))), one, "wie vorher");
}

fn own_vises() {
    crate::cmd::vises::use_dir(std::env::temp_dir().join(format!("solidjak-vises-{}", std::process::id())));
}

/// 27: ein eigener Schraubstock aus Maßen: in der Bibliothek, im Setup, und im Setup auch noch,
/// wenn ihn die Bibliothek nicht mehr kennt.
#[test]
fn an_own_vise_from_measures() {
    use crate::cmd::vises;
    own_vises();
    let mut s = Session::default();
    run(&mut s, "solid.box", json!({"length": 60, "width": 40, "height": 20}));
    let m = json!({"jaw_width": 125, "jaw_height": 40, "max_open": 150, "floor": 55, "fixed_jaw": 35, "loose_jaw": 45, "length": 380, "width": 140});
    let made = run(&mut s, "cam.vise", json!({"name": "Test Maße 125", "measures": m}));
    let key = made["key"].as_str().unwrap_or_default().to_string();
    assert!(key.starts_with("eigen_test_ma"), "{made}");
    assert!(s.execute("cam.vise", &json!({"name": "test maße 125", "measures": m})).is_err(), "der Name ist vergeben");
    assert!(vises::library().iter().any(|v| v.key == key && v.name == "Test Maße 125"));
    let listed = run(&mut s, "cam.fixture_library", json!({}));
    assert!(listed.to_string().contains("Test Maße 125"));
    run(&mut s, "cam.setup", json!({"body": "Body1", "fixture": {"vise": key, "blocks": 25}, "stock": {"mode": "relative_box", "offset_mode": "none"}, "origin": {"mode": "stock_box_point", "point": [1, 1, 2]}}));
    let vise = |s: &Session| s.cam.as_ref().and_then(|c| c.program.setup.fixture.as_ref()).and_then(|f| f.vise()).expect("Schraubstock");
    assert_eq!((vise(&s).jaw_width, vise(&s).max_open), (125.0, 150.0));
    // Ohne Bild: Kästen aus den Maßen, die lose Backe eigens.
    let picture = crate::cmd::manufacture::vise_meshes(&vise(&s)).expect("Bild");
    assert!(picture.fixed.triangles.len() == 24 && picture.loose.triangles.len() == 12);
    run(&mut s, "cam.vise", json!({"remove": key}));
    assert!(vises::find(&key).is_none());
    run(&mut s, "cam.setup", json!({"fixture": {"vise": key, "blocks": 10}}));
    assert_eq!(vise(&s).name, "Test Maße 125");
}

/// 27: ein eigener Schraubstock aus gezeichneten Körpern: drei Klicks (hier Strahlen) genügen.
#[test]
fn an_own_vise_from_clicked_faces() {
    use crate::cmd::vises;
    own_vises();
    let mut s = Session::default();
    for (name, corner, size) in [("Bett", [0, 0, 0], [300, 110, 40]), ("Fest", [20, 5, 40], [30, 100, 50]), ("Lose", [120, 5, 40], [25, 100, 50]), ("Spindel", [145, 47, 52], [150, 16, 16])] {
        run(&mut s, "solid.box", json!({"corner": corner, "length": size[0], "width": size[1], "height": size[2], "operation": "new", "body_name": name}));
    }
    // Der Strahl auf die feste Backe kommt aus der Lücke, der auf die lose auch.
    let p = json!({
        "name": "Gezeichnet 100", "bodies": [], "max_open": 160,
        "fixed": [[80, 50, 70], [-1, 0, 0]], "floor": [[80, 50, 70], [0, 0, -1]], "loose": [[80, 50, 70], [1, 0, 0]],
    });
    let made = run(&mut s, "cam.vise", p.clone());
    assert_eq!((made["jaw_width"].as_f64().map(f64::round), made["jaw_height"].as_f64().map(f64::round), made["drawn_open"].as_f64().map(f64::round)), (Some(100.0), Some(50.0), Some(70.0)), "{made}");
    let v = vises::find(made["key"].as_str().unwrap_or_default()).expect("gespeichert");
    assert!((v.fixed_jaw - 30.0).abs() < 1e-6 && (v.loose_jaw - 175.0).abs() < 1e-6, "die Spindel fährt mit: {v:?}");
    // Das Bild kommt genauso aus der Datei zurück, im Schraubstock-Bezug.
    let m = crate::cmd::manufacture::vise_meshes(&v).expect("Bild");
    assert_eq!((m.fixed.triangles.len(), m.loose.triangles.len()), (24, 24));
    let low = |m: &solidcraft_geom::Mesh, k: usize| m.positions.iter().map(|p| [p.x, p.y, p.z][k]).fold(f64::MAX, f64::min);
    assert!((low(&m.loose, 0) - 70.0).abs() < 1e-3 && (low(&m.fixed, 0) + 50.0).abs() < 1e-3 && (low(&m.fixed, 2) + 40.0).abs() < 1e-3);
    // Falsche Fläche: abgelehnt, mit Grund, nichts gespeichert.
    let mut wrong = p;
    wrong["name"] = json!("Falsch");
    wrong["floor"] = json!([[80, 50, 500], [0, 0, 1]]);
    assert!(s.execute("cam.vise", &wrong).expect_err("trifft nichts").to_string().contains("trifft nichts"));
    wrong["floor"] = json!([[30, 50, 500], [0, 0, -1]]);
    let e = s.execute("cam.vise", &wrong).expect_err("Backe oben").to_string();
    assert!(e.contains("Oberseite einer Backe"), "{e}");
    assert!(vises::own().iter().all(|v| v.name != "Falsch"));
}

/// 29: „Vorschub anpassen“ und „Feine Tiefenzustellung“ kommen über die Befehle an; wer eine
/// Bearbeitung ersetzt, ohne sie zu nennen, behält das Häkchen. Der Luftanteil ist messbar.
#[test]
fn adapted_feed_and_fine_steps_through_the_commands() {
    let mut s = Session::default();
    run(&mut s, "solid.box", json!({"length": 60, "width": 40, "height": 20}));
    run(&mut s, "cam.setup", json!({"body": "Body1", "stock": {"mode": "relative_box", "offset_mode": "sides_top_bottom", "side": 6, "top": 3}, "origin": {"mode": "stock_box_point", "point": [0, 0, 2]}}));
    let t = tool(&mut s, "Schaftfräser", Some(10.0));
    run(&mut s, "cam.adaptive3d", json!({"tool": t, "name": "A", "stepdown": 10, "stepover": 2.5, "fine_stepdown": 1.5}));
    let op = |s: &Session| s.cam.as_ref().and_then(|c| c.program.operations.first().cloned()).expect("Bearbeitung");
    assert!(op(&s).adapt_feed, "neu: an");
    let solidjak_cam::OperationKind::Rough3D(p) = op(&s).kind else { panic!("{:?}", op(&s).kind) };
    assert_eq!(p.fine_stepdown, Some(1.5));
    let sim = run(&mut s, "cam.simulate", json!({}));
    let air = sim["sections"][0]["air_percent"].as_f64().expect("Luftanteil");
    assert!((0.0..=60.0).contains(&air), "{sim}");
    run(&mut s, "cam.adaptive3d", json!({"tool": t, "replace": 0, "adapt_feed": false, "stepdown": 10, "stepover": 2.5}));
    assert!(!op(&s).adapt_feed);
    run(&mut s, "cam.adaptive3d", json!({"tool": t, "replace": 0, "stepdown": 8, "stepover": 2.5}));
    assert!(!op(&s).adapt_feed, "das Häkchen bleibt aus");
}

/// 30: „Nur Restmaterial“ kommt über die Befehle an, bleibt beim Ersetzen, kürzt die Bahn des
/// kleinen Fräsers und geht nur bei Strategien, die räumen.
#[test]
fn only_rest_through_the_commands() {
    let mut s = Session::default();
    run(&mut s, "solid.box", json!({"length": 60, "width": 40, "height": 20}));
    run(&mut s, "cam.setup", json!({"body": "Body1", "stock": {"mode": "relative_box", "offset_mode": "sides_top_bottom", "side": 2, "top": 1}, "origin": {"mode": "stock_box_point", "point": [0, 0, 2]}}));
    let shape = json!({"type": "rect", "min": [12, 12], "max": [52, 32], "corner_radius": 2.5});
    let (big, small) = (tool(&mut s, "Schaftfräser", Some(10.0)), tool(&mut s, "Schaftfräser", Some(5.0)));
    run(&mut s, "cam.pocket", json!({"tool": big, "name": "Groß", "shape": shape, "depth": 4}));
    let length = |s: &mut Session| run(s, "cam.simulate", json!({}))["sections"][1]["seconds"].as_f64().expect("Zeit");
    run(&mut s, "cam.pocket", json!({"tool": small, "name": "Klein", "shape": shape, "depth": 4}));
    let all = length(&mut s);
    run(&mut s, "cam.pocket", json!({"tool": small, "name": "Klein", "replace": 1, "only_rest": true, "shape": shape, "depth": 4}));
    let rest = length(&mut s);
    assert!(rest < 0.6 * all, "{rest} statt {all} s");
    let on = |s: &Session| s.cam.as_ref().is_some_and(|c| c.program.operations[1].only_rest);
    assert!(on(&s));
    run(&mut s, "cam.pocket", json!({"tool": small, "name": "Klein", "replace": 1, "shape": shape, "depth": 5}));
    assert!(on(&s), "das Häkchen bleibt an");
    let e = s.execute("cam.contour", &json!({"tool": small, "shape": shape, "depth": 4, "only_rest": true})).expect_err("Kontur räumt nicht");
    assert!(format!("{e}").contains("Nur Restmaterial"), "{e}");
}

/// 29: neben der Oberfläche gerechnet: erst „noch nicht fertig“ ohne jede Änderung, danach geht
/// derselbe Befehl durch. Nach „Abbrechen“ fängt nichts von selbst wieder an.
#[test]
fn a_long_path_does_not_hold_up_the_window() {
    use crate::cmd::manufacture_wait as wait;
    let mut s = Session::default();
    run(&mut s, "solid.box", json!({"length": 97, "width": 58, "height": 25}));
    run(&mut s, "cam.setup", json!({"body": "Body1", "stock": {"mode": "relative_box", "offset_mode": "sides_top_bottom", "side": 9, "top": 3}, "origin": {"mode": "stock_box_point", "point": [0, 0, 2]}}));
    let t = tool(&mut s, "Schaftfräser", Some(10.0));
    let p = json!({"tool": t, "name": "Lang", "stepdown": 10, "stepover": 1.0});
    let ops = |s: &Session| s.cam.as_ref().map_or(0, |c| c.program.operations.len());
    let (r, pending) = wait::beside(|| s.execute("cam.adaptive3d", &p).map_err(|e| e.to_string()));
    assert!(pending && r.expect_err("rechnet noch").contains(wait::PENDING));
    assert_eq!(ops(&s), 0, "nichts geändert");
    wait::cancel();
    let (r, pending) = wait::beside(|| s.execute("cam.adaptive3d", &p).map_err(|e| e.to_string()));
    assert!(!pending && r.is_err() && wait::busy().is_none(), "abgebrochen bleibt abgebrochen");
    wait::resume();
    let since = std::time::Instant::now();
    let done = loop {
        let (r, pending) = wait::beside(|| s.execute("cam.adaptive3d", &p).map_err(|e| e.to_string()));
        if !pending {
            break r;
        }
        assert!(since.elapsed().as_secs() < 600);
        while wait::busy().is_some() {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    done.expect("angelegt");
    assert_eq!(ops(&s), 1);
}

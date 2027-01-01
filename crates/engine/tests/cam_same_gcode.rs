//! 28 (JAK): Ein Update darf am CAM nichts ändern. Diese Teile werden mit jeder Version neu
//! gezeichnet, bearbeitet und ausgegeben; der G-Code muss Zeichen für Zeichen der gespeicherte
//! aus `tests/gcode` sein (geschrieben mit Solid JAK 29, mit 30 unverändert; bis 28 galt die Fassung von 27).
//!
//! Soll sich das CAM absichtlich ändern, schreibt
//! `SOLIDJAK_GCODE_SCHREIBEN=<Ordner> cargo test -p solidcraft-engine --test cam_same_gcode`
//! die neuen Dateien. Was sich darin unterscheidet, gehört vor der Auslieferung zu JAK.
use std::path::PathBuf;

use serde_json::{Value, json};
use solidcraft_engine::Session;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    solidcraft_engine_app::install();
    match s.execute(id, &p) {
        Ok(v) => v,
        Err(e) => panic!("{id} {p}: {e}"),
    }
}

/// Ein Teil: sein Name und wie es entsteht.
type Part = (&'static str, fn(&mut Session));

fn tool(s: &mut Session, kind: &str, d: f64) -> u64 {
    let lib = run(s, "cam.tool_library", json!({}));
    let tools = lib["tools"].as_array().cloned().unwrap_or_default();
    tools.iter().find(|t| t["kind"] == kind && t["diameter"].as_f64() == Some(d)).and_then(|t| t["number"].as_u64()).unwrap_or_else(|| panic!("{kind} Ø{d} fehlt"))
}

fn check(name: &str, s: &mut Session, setups: &str) {
    let posted = run(s, "cam.post", json!({"setups": setups}));
    let files = posted["files"].as_array().cloned().unwrap_or_default();
    assert!(!files.is_empty(), "{name}: nichts ausgegeben");
    let code: String = files.iter().filter_map(|f| f["content"].as_str()).collect();
    assert!(code.lines().count() > 20, "{name}: {code}");
    if let Some(dir) = std::env::var_os("SOLIDJAK_GCODE_SCHREIBEN") {
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).expect("Ordner");
        std::fs::write(dir.join(format!("{name}.nc")), code).expect("schreiben");
        return;
    }
    let kept = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/gcode").join(format!("{name}.nc"));
    let kept = std::fs::read_to_string(&kept).unwrap_or_else(|e| panic!("{}: {e}", kept.display()));
    if kept == code {
        return;
    }
    let (a, b): (Vec<&str>, Vec<&str>) = (kept.lines().collect(), code.lines().collect());
    let at = a.iter().zip(&b).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
    let changed = a.iter().zip(&b).filter(|(x, y)| x != y).count();
    panic!("{name}: {} statt {} Zeilen, {changed} anders, zuerst Zeile {}:\n  vorher: {:?}\n  jetzt:  {:?}", b.len(), a.len(), at + 1, a.get(at), b.get(at));
}

/// Die Demo-Platte: 2D-Bearbeitungen aus Zahlen.
fn plate(s: &mut Session) {
    run(s, "cam.setup", json!({"size": [130, 64, 12], "number": 1003, "program_name": "Platte"}));
    let (m12, m10, m8, m6) = (tool(s, "Schaftfräser", 12.0), tool(s, "Schaftfräser", 10.0), tool(s, "Schaftfräser", 8.0), tool(s, "Schaftfräser", 6.0));
    let drill = tool(s, "Bohrer", 5.0);
    let lib = run(s, "cam.tool_library", json!({}));
    let first = |kind: &str| lib["tools"].as_array().and_then(|a| a.iter().find(|t| t["kind"] == kind)).and_then(|t| t["number"].as_u64()).unwrap_or_else(|| panic!("{kind} fehlt"));
    let (chamfer, engraver) = (first("Fasenfräser"), first("Gravierstichel"));
    let pocket = json!({"type": "rect", "min": [35, 17], "max": [95, 47], "corner_radius": 6});
    run(s, "cam.face", json!({"tool": m12, "depth": 0.5}));
    run(s, "cam.pocket", json!({"tool": m10, "shape": pocket, "top": -0.5, "depth": 2}));
    run(s, "cam.adaptive2d", json!({"tool": m8, "shapes": [pocket], "top": -2.5, "depth": 2, "stepover": 1.5}));
    let outline = json!({"type": "rect", "min": [0, 0], "max": [130, 64], "corner_radius": 5});
    run(s, "cam.contour", json!({"tool": m10, "shape": outline, "side": "outside", "top": -0.5, "depth": 3, "tabs": {"width": 5, "height": 1, "spacing": 60}}));
    run(s, "cam.bore", json!({"tool": m8, "holes": [[15, 32], [115, 32]], "diameter": 12, "top": -0.5, "depth": 4, "pitch": 0.8}));
    run(s, "cam.circular", json!({"tool": m6, "holes": [[15, 32]], "diameter": 20, "top": -0.5, "depth": 1.5}));
    run(s, "cam.slot", json!({"tool": m6, "a": [20, 56], "b": [60, 56], "top": -0.5, "depth": 2}));
    run(s, "cam.chamfer", json!({"tool": chamfer, "shape": pocket, "side": "inside", "top": -0.5, "width": 0.5}));
    run(s, "cam.engrave", json!({"tool": engraver, "shape": {"type": "circle", "center": [115, 10], "diameter": 8}, "top": -0.5, "depth": 0.2}));
    run(s, "cam.drill", json!({"tool": drill, "holes": [[50, 8], [80, 8]], "top": -0.5, "depth": 6}));
}

/// Eine Dose mit Tasche, Loch, Kuppe und Rundungen: alles, was die 3D-Bahnen vom Modell brauchen.
fn body(s: &mut Session) {
    run(s, "solid.box", json!({"length": 60, "width": 40, "height": 20, "body_name": "Teil"}));
    run(s, "solid.box", json!({"length": 26, "width": 24, "height": 8, "corner": [5, 8, 12], "operation": "cut"}));
    run(s, "solid.sphere", json!({"radius": 9, "center": [46, 20, 14], "operation": "join"}));
    run(s, "solid.cylinder", json!({"radius": 3, "height": 30, "base": [18, 20, -5], "operation": "cut"}));
    run(s, "solid.fillet", json!({"edges": [[30, 0, 20], [0, 20, 20]], "radius": 3}));
}

fn setup(s: &mut Session) {
    body(s);
    run(
        s,
        "cam.setup",
        json!({"body": "Teil", "stock": {"mode": "relative_box", "offset_mode": "sides_top_bottom", "side": 2, "top": 1, "bottom": 0}, "origin": {"mode": "stock_box_point", "point": [0, 0, 2]}, "number": 2001, "program_name": "Teil"}),
    );
}

fn rough(s: &mut Session) {
    setup(s);
    let m6 = tool(s, "Schaftfräser", 6.0);
    run(s, "cam.adaptive3d", json!({"tool": m6, "stepover": 1.5, "stepdown": 3, "stock_radial": 0.3, "stock_axial": 0.2}));
    run(s, "cam.pocket3d", json!({"tool": m6, "stepover": 2.5, "stepdown": 3, "stock_radial": 0.3, "stock_axial": 0.2}));
    run(s, "cam.flat", json!({"tool": m6}));
}

fn finish(s: &mut Session, commands: &[(&str, Value)]) {
    setup(s);
    let ball = tool(s, "Kugelfräser", 6.0);
    for (id, more) in commands {
        let mut p = json!({"tool": ball, "stepover": 1.5});
        for (k, v) in more.as_object().into_iter().flatten() {
            p[k] = v.clone();
        }
        run(s, id, p);
    }
}

fn lines(s: &mut Session) {
    finish(s, &[("cam.parallel", json!({"angle": 30, "limits": {"mode": "silhouette", "containment": "outside", "offset": 0}})), ("cam.contour3d", json!({"min_slope": 20}))]);
}

fn round(s: &mut Session) {
    finish(s, &[("cam.spiral", json!({})), ("cam.radial", json!({"stepover": 3})), ("cam.scallop", json!({}))]);
}

fn rest(s: &mut Session) {
    finish(s, &[("cam.steep_shallow", json!({})), ("cam.pencil", json!({"stepover": 0.6})), ("cam.horizontal", json!({}))]);
    let lib = run(s, "cam.tool_library", json!({}));
    let chamfer = lib["tools"].as_array().and_then(|a| a.iter().find(|t| t["kind"] == "Fasenfräser")).and_then(|t| t["number"].as_u64()).expect("Fasenfräser");
    run(s, "cam.deburr", json!({"tool": chamfer, "all": true, "width": 0.3}));
}

/// Umgedreht im Schraubstock: zweites Setup, beide in einer Datei.
fn turned(s: &mut Session) {
    setup(s);
    let (m12, m6) = (tool(s, "Schaftfräser", 12.0), tool(s, "Schaftfräser", 6.0));
    let vise = run(s, "cam.fixture_library", json!({}))["fixtures"][0]["key"].clone();
    run(s, "cam.setup", json!({"fixture": {"vise": vise, "blocks": 20}}));
    run(s, "cam.face", json!({"tool": m12, "heights": {"bottom": {"from": "model_top", "offset": 0}}}));
    run(s, "cam.setup_new", json!({"name": "Unten", "orientation": "flip_x"}));
    run(s, "cam.setup", json!({"body": "Teil", "fixture": {"vise": vise, "blocks": 28}}));
    run(s, "cam.contour", json!({"tool": m6, "shape": {"type": "rect", "min": [2, 2], "max": [62, 42], "corner_radius": 0}, "side": "outside", "depth": 4}));
}

fn all(name: &str, setups: &str, parts: &[Part]) {
    let make = parts.iter().find(|p| p.0 == name).unwrap_or_else(|| panic!("{name}?")).1;
    let mut s = Session::default();
    make(&mut s);
    check(name, &mut s, setups);
    if let Some(dir) = std::env::var_os("SOLIDJAK_TEILE_SPEICHERN") {
        std::fs::create_dir_all(&dir).expect("Ordner");
        run(&mut s, "file.save", json!({"path": PathBuf::from(dir).join(format!("{name}.sc"))}));
    }
}

/// Dieselben Teile, gespeichert mit einer älteren Version (`.sc` und `.jakcam`), öffnen sich und
/// geben denselben G-Code. Geschrieben mit `SOLIDJAK_TEILE_SPEICHERN=<Ordner>`.
#[test]
fn parts_saved_by_older_versions_open_with_the_same_gcode() {
    for (from, (name, _)) in ["gespeichert_mit_27", "gespeichert_mit_29", "gespeichert_mit_30"].iter().flat_map(|v| PARTS.iter().map(move |p| (v, p))) {
        let from = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/gcode").join(from);
        solidcraft_engine_app::install();
        let path = from.join(format!("{name}.sc"));
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let mut s = Session::new(solidcraft_io::read_design(&bytes).unwrap_or_else(|e| panic!("{name}: {e}")));
        s.path = Some(path.to_string_lossy().into_owned());
        assert!(matches!(solidcraft_engine::cmd::manufacture::load_beside(&mut s), Some(Ok(_))), "{name}: ohne CAM");
        check(name, &mut s, if *name == "gewendet" { "all" } else { "active" });
    }
}

const PARTS: &[Part] = &[("platte", plate), ("schruppen", rough), ("linien", lines), ("rund", round), ("rest", rest), ("gewendet", turned)];

#[test]
fn a_plate_from_numbers() {
    all("platte", "active", PARTS);
}

#[test]
fn roughing_round_a_body() {
    all("schruppen", "active", PARTS);
}

#[test]
fn parallel_and_level_lines_over_a_body() {
    all("linien", "active", PARTS);
}

#[test]
fn spiral_spokes_and_offsets_over_a_body() {
    all("rund", "active", PARTS);
}

#[test]
fn steep_corners_floors_and_sharp_edges() {
    all("rest", "active", PARTS);
}

#[test]
fn both_sides_in_one_file() {
    all("gewendet", "all", PARTS);
}

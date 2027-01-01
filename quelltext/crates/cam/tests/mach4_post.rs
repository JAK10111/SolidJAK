//! The Mach4 post against the program JAK's mill has run, and tool changes.

use solidjak_cam::machine::ToolChangeMode;
use solidjak_cam::post::mach4::{Mach4Options, post};

/// Ohne Zeilennummern (19: Vorgabe an) – so vergleichen die alten Prüfungen den Text wie bisher.
fn plain() -> Mach4Options {
    Mach4Options { line_numbers: false, ..Default::default() }
}
use solidjak_cam::program::{DrillParams, FacingParams};
use solidjak_cam::toolpath::DrillCycle;
use solidjak_cam::*;

fn lib() -> ToolLibrary {
    let mut lib = ToolLibrary::standard(4150.0);
    // T1 as in JAK's file: Ø5 drill, S1600, F128, pecks of 1.25.
    let mut d5 = lib.tools.iter().find(|t| t.kind == ToolKind::Drill && t.diameter == 5.0).unwrap().clone();
    d5.number = 1;
    d5.length_offset = 1;
    d5.description = "Bohrer".into();
    d5.cutting.spindle_rpm = 1600.0;
    d5.cutting.feed = 128.0;
    d5.cutting.plunge_feed = 128.0;
    d5.cutting.stepdown = 1.25;
    let mut lib = ToolLibrary { name: "Test".into(), tools: lib.tools.drain(..).filter(|t| t.number != 1).collect(), holders: Vec::new() };
    lib.put(d5);
    lib
}

fn konsole(mode: ToolChangeMode) -> NcProgram {
    let mut machine = Machine::jak_mill();
    machine.tool_change = mode;
    NcProgram {
        number: 1001,
        name: "Bildschirm Konsole Schaltschrank".into(),
        comment: String::new(),
        machine,
        setup: Setup::new("Setup1", [130.0, 64.0, 12.0]),
        operations: vec![Operation::new(
            "Bohren3",
            1,
            OperationKind::Drilling(DrillParams {
                holes: vec![[35.171, 32.0], [91.729, 32.0]],
                top: None,
                depth: 11.0,
                tip_through: true,
                cycle: DrillCycle::ChipBreak,
                peck: None,
                chip_back: 0.1,
                optimize_order: false,
                breakthrough: 0.0,
            }),
        )],
    }
}

#[test]
fn matches_the_program_jak_ran() {
    let p = konsole(ToolChangeMode::ManualStop);
    let c = p.compute(&lib()).unwrap();
    let files = post(&p, &c, &plain());
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name, "1001_BILDSCHIRM_KONSOLE_SCHALTSCHRANK.tap");
    let g = &files[0].content;
    let lines: Vec<&str> = g.lines().collect();
    // The header and the start of the operation, line for line as Fusion wrote them.
    assert_eq!(
        &lines[..17],
        &[
            "(1001)",
            "(T1 D=5. CR=0. TAPER=118DEG - ZMIN=-12.502 - BOHRER)",
            "G90 G94 G91.1 G40 G49 G17",
            "G21",
            "G28 G91 Z0.",
            "G90",
            "",
            "(BOHREN3)",
            "T1 M6",
            "S1600 M3",
            "G17 G90 G94",
            "G54",
            "M8",
            "G0 X35.171 Y32.",
            "G43 Z15. H1",
            "G0 Z5.",
            "G1 Z-1.25 F128.",
        ]
    );
    assert_eq!(lines[17], "G0 Z-1.15");
    assert!(g.contains("G1 Z-12.502"));
    assert!(g.contains("X91.729"));
    assert!(!g.contains("M0"), "one tool: no stop");
    // The end, as Fusion wrote it.
    assert_eq!(&lines[lines.len() - 7..], &["M9", "M5", "G28 G91 Z0.", "G90", "G28 G91 X0. Y0.", "G90", "M30"]);
    // Never deeper than the hole.
    assert!((c.sections[0].min_z + 12.502).abs() < 1e-3);
}

#[test]
fn canned_cycles() {
    let p = konsole(ToolChangeMode::Automatic);
    let c = p.compute(&lib()).unwrap();
    let g = &post(&p, &c, &Mach4Options { canned_cycles: true, ..plain() })[0].content;
    assert!(g.contains("G98 G73 X35.171 Y32. Z-12.502 R5. Q1.25 F128."), "{g}");
    assert!(g.contains("\nX91.729 Y32.\nG80\n"), "{g}");
}

fn two_tools(mode: ToolChangeMode) -> NcProgram {
    let mut p = konsole(mode);
    p.operations.insert(
        0,
        Operation::new(
            "Planen1",
            5, // Ø12 end mill
            OperationKind::Facing(FacingParams { top: None, depth: 1.0, stepdown: None, stepover: None, overrun: 2.0 }),
        ),
    );
    p
}

#[test]
fn manual_tool_change_stops_before_the_second_tool() {
    let p = two_tools(ToolChangeMode::ManualStop);
    let c = p.compute(&lib()).unwrap();
    let g = &post(&p, &c, &plain())[0].content;
    // One halt per change: Mach4 waits at M6 (as on JAK's machine), no extra M0.
    assert!(!g.contains("M0\n"), "{g}");
    // Spindle off and Z home, then the hint with the Z to enter (faced 1 mm), then M6.
    assert!(
        g.contains(
            "M9\nM5\nG28 G91 Z0.\nG90\n\n(BOHREN3)\n(WERKZEUGWECHSEL: T1 BOHRER EINSETZEN)\n\
             (Z AUF PLANFLAECHE ANTASTEN UND Z-1. EINGEBEN)\n(Z ETWAS HOCH, DANN ZYKLUSSTART)\nT1 M6\nG28 G91 Z0.\nG90\nS1600 M3\n"
        ),
        "{g}"
    );
    // The first tool needs no stop.
    assert!(g.contains("(PLANEN1)\nT5 M6\nS"), "{g}");
    assert!(g.contains("G43 Z15. H1") && g.contains("G43 Z15. H5"));
    // With M0 (Mach4 set to ignore tool changes): the halt comes after M6.
    let g = &post(&p, &c, &Mach4Options { stop_with_m0: true, ..plain() })[0].content;
    assert!(g.contains("T1 M6\nM0\nG28 G91 Z0.\nG90\n"), "{g}");
    // Without facing the hint names the stock top.
    let mut q = two_tools(ToolChangeMode::ManualStop);
    q.operations.swap(0, 1);
    let c = q.compute(&lib()).unwrap();
    let g = &post(&q, &c, &plain())[0].content;
    assert!(g.contains("(Z AUF ROHTEIL-OBERKANTE ANTASTEN UND Z0. EINGEBEN)"), "{g}");
}

#[test]
fn automatic_tool_change_has_no_stop() {
    let p = two_tools(ToolChangeMode::Automatic);
    let c = p.compute(&lib()).unwrap();
    let g = &post(&p, &c, &plain())[0].content;
    assert!(!g.contains("M0"));
    assert!(g.contains("T5 M6") && g.contains("T1 M6"));
}

#[test]
fn separate_files_per_tool() {
    let p = two_tools(ToolChangeMode::SeparateFiles);
    let c = p.compute(&lib()).unwrap();
    let files = post(&p, &c, &plain());
    assert_eq!(files.len(), 2);
    assert!(files[0].name.contains("1von2_T5"));
    assert!(files[1].name.contains("2von2_T1"));
    assert!(files[0].content.starts_with("(1001)\n") && files[1].content.starts_with("(1002)\n"));
    assert!(!files[0].content.contains("T1 M6") && !files[1].content.contains("T5 M6"));
    for f in &files {
        assert!(f.content.ends_with("M30\n"));
    }
}

#[test]
fn rpm_is_capped_with_a_warning() {
    let mut p = konsole(ToolChangeMode::ManualStop);
    p.operations[0].spindle_rpm = Some(6000.0);
    let c = p.compute(&lib()).unwrap();
    assert_eq!(c.sections[0].spindle_rpm, 4150.0);
    assert!(c.warnings.iter().any(|w| w.contains("4150")));
    let g = &post(&p, &c, &plain())[0].content;
    assert!(g.contains("S4150 M3"));
}

#[test]
fn errors_in_german() {
    let mut p = konsole(ToolChangeMode::ManualStop);
    p.operations[0].tool = 99;
    assert_eq!(p.compute(&lib()).unwrap_err(), "Bohren3: Werkzeug T99 fehlt in der Werkzeugbibliothek");
    let mut p = konsole(ToolChangeMode::ManualStop);
    p.operations[0].kind = OperationKind::Facing(FacingParams { top: None, depth: 1.0, stepdown: None, stepover: None, overrun: 2.0 });
    assert!(p.compute(&lib()).unwrap_err().contains("Planen geht nicht mit Bohrer"));
}

#[test]
fn facing_stays_at_its_depth_and_covers_the_stock() {
    let mut p = two_tools(ToolChangeMode::Automatic);
    // Nur der Weg; das Teilen für den Vorschub in der Luft prüft update29.rs.
    p.operations.iter_mut().for_each(|o| o.adapt_feed = false);
    let c = p.compute(&lib()).unwrap();
    let face = &c.sections[0];
    assert_eq!(face.min_z, -1.0);
    // Every cutting move is at -1 (one level, stepdown 1 mm) except the plunge.
    let mut cut_y = Vec::new();
    for m in &face.toolpath.moves {
        if let Move::Linear { to, .. } = m {
            assert!(to[2] == -1.0);
            cut_y.push(to[1]);
        }
    }
    let r = 6.0;
    let mut y = 0.0;
    while y <= 64.0 {
        assert!(cut_y.iter().any(|c| (y - c).abs() <= r), "y={y}");
        y += 0.1;
    }
}

#[test]
fn setup_sheet_and_time() {
    let p = two_tools(ToolChangeMode::ManualStop);
    let c = p.compute(&lib()).unwrap();
    let html = setup_sheet::html(&[setup_sheet::Sheet { program: &p, computed: &c, model: None, locked: None }]);
    assert!(html.contains("<h1>Einrichteblatt: 1001"));
    assert!(html.contains("Schaftfräser Ø12"));
    assert!(html.contains("Manuell (Halt bei M6)"));
    let t = time::program(&p.machine, &c.sections, p.setup.clearance);
    assert!(t.seconds > 60.0, "includes a tool change");
}

#[cfg(feature = "serde")]
#[test]
fn program_json_round_trip() {
    let p = two_tools(ToolChangeMode::ManualStop);
    assert_eq!(NcProgram::from_json(&p.to_json().unwrap()).unwrap(), p);
    let m = Machine::jak_mill();
    assert_eq!(Machine::from_json(&m.to_json().unwrap()).unwrap(), m);
}

/// 17 Teil 3: zwei Setups in einer Datei – dazwischen Spindel aus, nach oben, Hinweis zum
/// Umspannen und M0; danach Nullpunkt des zweiten Setups. Ein Programmende.
#[test]
fn two_setups_in_one_file_stop_for_reclamping() {
    let lib = lib();
    let first = two_tools(ToolChangeMode::ManualStop);
    let mut second = konsole(ToolChangeMode::ManualStop);
    second.setup.name = "Setup2".into();
    second.setup.wcs = 55;
    let (c1, c2) = (first.compute(&lib).unwrap(), second.compute(&lib).unwrap());
    let files = solidjak_cam::post::mach4::post_setups(&[(&first, &c1), (&second, &c2)], &plain());
    assert_eq!(files.len(), 1);
    let g = &files[0].content;
    assert!(files[0].name.ends_with("_2Setups.tap"), "{}", files[0].name);
    assert_eq!(g.matches("M30").count(), 1);
    let at = g.find("(AUFSPANNUNG 2: SETUP2)").expect("Hinweis zum Umspannen");
    let rest = &g[at..];
    // 26: G55 gilt schon in der Pause (die Null-Tasten von Mach4 ändern den aktiven Nullpunkt).
    // Das Werkzeug T1 bleibt: sein Z-Hinweis steht darum hier.
    let pause = &rest[..rest.find("\nM0\n").unwrap()];
    assert!(pause.contains("\nG55\n(") && !pause.contains("G54"), "{pause}");
    assert_eq!(pause.lines().count(), 4, "Titel, G55, Z-Hinweis, Umspannen: {pause}");
    assert!(rest.contains("(TEIL UMSPANNEN, NULLPUNKT G55 SETZEN, DANN ZYKLUSSTART)\nM0\n"), "{rest}");
    // Same tool T1 as before the stop: no tool change, but spindle on and G55 again.
    let after = &rest[rest.find("M0").unwrap()..];
    assert!(!after.contains("T1 M6"));
    assert!(after.contains("S1600 M3") && after.contains("G17 G90 G94\nG55"), "{after}");
    // Z went home and may have been touched off: XY first, then G43 Z H1 again (as Fusion after
    // a retract) – no diagonal move from an unknown position.
    let first_moves: Vec<&str> = after.lines().filter(|l| l.starts_with('G') && (l.contains('X') || l.contains('Z'))).take(2).collect();
    assert!(first_moves[0].starts_with("G0 X") && !first_moves[0].contains('Z'), "{after}");
    assert!(first_moves[1].starts_with("G43 Z") && first_moves[1].ends_with("H1"), "{after}");
    // Before the stop the spindle is off and Z, X/Y at home.
    let before = &g[..at];
    assert!(before.trim_end().ends_with("M5\nG28 G91 Z0.\nG90\nG28 G91 X0. Y0.\nG90"), "{}", &before[before.len() - 80..]);
    // One setup alone: exactly what `post` writes.
    let one = solidjak_cam::post::mach4::post_setups(&[(&first, &c1)], &plain());
    assert_eq!(one, post(&first, &c1, &plain()));
}

fn manual(kind: ManualKind, text: &str, seconds: f64) -> Operation {
    Operation::new(kind.label(), 0, OperationKind::ManualNc(ManualNcParams { kind, text: text.into(), seconds }))
}

/// 17 Teil 4: Manuelle NC wie Fusion. Ein Halt zwischen zwei Bearbeitungen mit demselben
/// Werkzeug: Spindel aus, Z nach Hause, Hinweis, M0 – danach Spindel wieder an und wie nach
/// einem Werkzeugwechsel hinein (X/Y, dann G43). Kommentar, Verweilzeit (G4 P mit Punkt =
/// Sekunden), Durchreichen an ihrer Stelle; am Ende vor M30; kein doppeltes Anhalten, wenn danach
/// ohnehin das Werkzeug wechselt.
#[test]
fn manual_nc_stop_comment_dwell_and_pass_through() {
    let lib = lib();
    let mut p = two_tools(ToolChangeMode::ManualStop);
    // Planen1 (T5), Bohren3 (T1) and a second drilling with T1.
    let mut again = p.operations[1].clone();
    again.name = "Bohren4".into();
    p.operations.push(again);
    let ops: Vec<String> = p.operations.iter().map(|o| o.name.clone()).collect();
    assert_eq!(ops, ["Planen1", "Bohren3", "Bohren4"]);
    // Halt between the two drilling operations with the same tool T1.
    p.operations.insert(2, manual(ManualKind::Stop, "Späne raus", 0.0));
    // Kommentar + Verweilzeit before the first operation, Durchreichen and an optional stop at the end.
    p.operations.insert(0, manual(ManualKind::Comment, "Rohteil 3 mm über Backen", 0.0));
    p.operations.insert(1, manual(ManualKind::Dwell, "", 2.5));
    p.operations.push(manual(ManualKind::PassThrough, "M8\n  \nG4 P1.", 0.0));
    p.operations.push(manual(ManualKind::OptionalStop, "", 0.0));
    let c = p.compute(&lib).unwrap();
    assert_eq!(c.sections.len(), ops.len(), "Manuelle NC gibt keine eigene Bahn");
    assert_eq!(c.after.len(), 2);
    let g = &post(&p, &c, &plain())[0].content;
    // Before the first operation: comment and dwell (seconds with a point), then the title.
    assert!(g.contains("(ROHTEIL 3 MM UEBER BACKEN)\nG4 P2.5\n\n(PLANEN1)"), "{g}");
    // The stop between the two T1 operations.
    let at = g.find("(SPAENE RAUS)\nM0\n").expect("Halt mit Hinweis");
    let before = &g[..at];
    assert!(before.trim_end().ends_with("M5\nG28 G91 Z0.\nG90"), "{}", &before[before.len().saturating_sub(120)..]);
    let after = &g[at..];
    let next = &after[after.find("\n\n(").unwrap()..];
    assert!(!next[..next.find("G1").unwrap_or(next.len())].contains("T1 M6"), "gleiches Werkzeug: kein Wechsel");
    assert!(next.contains("S1600 M3"), "{next}");
    let moves: Vec<&str> = next.lines().filter(|l| l.starts_with('G') && (l.contains('X') || l.contains('Z'))).take(2).collect();
    assert!(moves[0].starts_with("G0 X") && !moves[0].contains('Z'), "{next}");
    assert!(moves[1].starts_with("G43 Z") && moves[1].ends_with("H1"), "{next}");
    // Only one stop of the spindle before the halt (no second M5 for the halt itself).
    assert_eq!(before[before.rfind("(BOHREN").unwrap_or(0)..].matches("M5").count(), 1, "{before}");
    // The end: pass-through lines as written (empty line dropped), then the optional stop with the
    // spindle off, then the program end without a second M5.
    let end = &g[g.rfind("\nM8\nG4 P1.\n").expect("Durchreichen am Ende")..];
    assert!(end.contains("M5\nG28 G91 Z0.\nG90\nM1\n"), "{end}");
    assert_eq!(end.matches("M5").count(), 1, "{end}");
    assert!(end.trim_end().ends_with("M30"), "{end}");
    // The simulation reads it (M0, M1, G4 move nothing).
    let (run, _) = solidjak_cam::ncread::of_program(&p, &c, &plain()).unwrap();
    assert!(!run.moves.is_empty());
}

/// 17 Teil 4: falsche Manuelle NC werden abgelehnt; nur Manuelle NC ist kein Programm.
#[test]
fn manual_nc_is_checked() {
    let lib = lib();
    let mut p = konsole(ToolChangeMode::ManualStop);
    p.operations.push(manual(ManualKind::Dwell, "", 0.0));
    assert!(p.compute(&lib).unwrap_err().contains("Verweilzeit"));
    p.operations.pop();
    p.operations.push(manual(ManualKind::PassThrough, "M30\n%", 0.0));
    assert!(p.compute(&lib).unwrap_err().contains("%"));
    p.operations.pop();
    p.operations.push(manual(ManualKind::Comment, "  ", 0.0));
    assert!(p.compute(&lib).unwrap_err().contains("leer"));
    p.operations = vec![manual(ManualKind::Stop, "", 0.0)];
    assert!(p.compute(&lib).unwrap_err().contains("Noch keine Bearbeitung"));
}


/// 19 (JAK 07.12.): Zeilennummern – vor jeder Zeile N + ihre Zeilennummer in der Datei, leere
/// Zeilen bleiben leer. Sonst Zeichen für Zeichen derselbe G-Code; die Simulation liest ihn gleich.
#[test]
fn line_numbers_are_the_file_lines() {
    let p = konsole(ToolChangeMode::ManualStop);
    let c = p.compute(&lib()).unwrap();
    assert!(Mach4Options::default().line_numbers, "Vorgabe an");
    let with = &post(&p, &c, &Mach4Options::default())[0].content;
    let without = &post(&p, &c, &plain())[0].content;
    let (a, b): (Vec<&str>, Vec<&str>) = (with.lines().collect(), without.lines().collect());
    assert_eq!(a.len(), b.len());
    for (i, (l, o)) in a.iter().zip(&b).enumerate() {
        if o.trim().is_empty() {
            assert_eq!(l, o);
        } else {
            assert_eq!(*l, format!("N{} {o}", i + 1));
        }
    }
    assert!(a[0].starts_with("N1 (1001)"), "{}", a[0]);
    let (r1, _) = solidjak_cam::ncread::of_program(&p, &c, &Mach4Options::default()).unwrap();
    let (r2, _) = solidjak_cam::ncread::of_program(&p, &c, &plain()).unwrap();
    assert_eq!(r1, r2, "Simulation liest dasselbe");
}

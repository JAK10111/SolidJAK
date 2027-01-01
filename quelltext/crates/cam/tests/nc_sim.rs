//! Solid JAK Stufe A2: die Simulation fährt den G-Code, nicht die Bahnen. Geprüft: gleicher
//! Abtrag wie vorher, aber zwischen den Bearbeitungen ganz nach oben (G28 Z), Werkzeugwechsel,
//! X/Y oben, G43 runter, am Ende nach Hause – genau wie die Fräse.

use solidjak_cam::geom2d::Shape;
use solidjak_cam::ncread;
use solidjak_cam::post::mach4::{Mach4Options, sim_text};
use solidjak_cam::program::{FacingParams, PocketParams};
use solidjak_cam::stocksim::{SimCutter, Timeline, ZMap};
use solidjak_cam::*;

fn program(lib: &ToolLibrary) -> NcProgram {
    let mill = |d: f64| lib.tools.iter().filter(|t| t.kind == ToolKind::FlatEndMill).min_by(|a, b| (a.diameter - d).abs().total_cmp(&(b.diameter - d).abs())).unwrap().number;
    let face = lib.tools.iter().find(|t| t.kind == ToolKind::FaceMill).map(|t| t.number).unwrap_or(mill(12.0));
    let pocket = PocketParams { open_sides: false, shape: Shape::Rect { min: [20.0, 15.0], max: [60.0, 35.0], corner_radius: 5.0 }, top: None, depth: 4.0, stepdown: Some(2.0), stepover: None, stock_to_leave: 0.0, ramp_angle: 2.0 };
    let mut setup = Setup::new("Setup1", [80.0, 50.0, 20.0]);
    setup.clearance = 15.0;
    let facing = FacingParams { top: None, depth: 1.0, stepdown: None, stepover: None, overrun: 2.0 };
    NcProgram {
        number: 1001,
        name: "A2".into(),
        comment: String::new(),
        machine: Machine::jak_mill(),
        setup,
        operations: vec![Operation::new("Planen1", face, OperationKind::Facing(facing)), Operation::new("Tasche1", mill(8.0), OperationKind::Pocket2D(pocket))],
    }
}

#[test]
fn simulation_runs_the_g_code_with_the_moves_between_operations() {
    let lib = ToolLibrary::standard(4150.0);
    let p = program(&lib);
    let c = p.compute(&lib).unwrap();
    assert_eq!(c.sections.len(), 2);
    assert_ne!(c.sections[0].tool.number, c.sections[1].tool.number, "zwei Werkzeuge");
    let (text, marks) = sim_text(&p, &c, &Mach4Options::default());
    // Maschinen-Home in Werkstückkoordinaten: Z 150 mit T-Planen, 140 mit dem Fräser (länger).
    let t_face = c.sections[0].tool.number;
    let home = move |t: u32| [-200.0, 300.0, if t == t_face || t == 0 { 150.0 } else { 140.0 }];
    let run = ncread::read(&text, home(0), &home).unwrap();
    let tl = Timeline::from_nc(&p.machine, &c.sections, &run, &marks, 0.5, 2_000_000).unwrap();
    let old = Timeline::build(&p.machine, &c.sections, p.setup.clearance, 0.5, 2_000_000).unwrap();

    // 1. Zwischen den Bearbeitungen: ganz nach oben (Home-Z), dann erst X/Y.
    let s1 = &tl.sections[1];
    let between = &tl.steps[tl.sections[0].end - 1..s1.first + 40];
    assert!(between.iter().any(|st| (st.p[2] - 150.0).abs() < 1e-6 || (st.p[2] - 140.0).abs() < 1e-6), "Z ganz oben vor dem Werkzeugwechsel");
    // Nach dem Wechsel fährt X/Y oben (Z 140), erst dann G43 runter auf 15.
    let first_xy_move = run.moves.iter().position(|m| m.tool != t_face && m.tool != 0 && (m.to[0] - m.from[0]).abs() + (m.to[1] - m.from[1]).abs() > 1e-6).unwrap();
    assert!((run.moves[first_xy_move].to[2] - 140.0).abs() < 1e-6, "X/Y nach dem Wechsel oben: {:?}", run.moves[first_xy_move]);

    // 2. Am Ende zu Hause in X/Y.
    let last = tl.steps.last().unwrap().p;
    assert!((last[0] + 200.0).abs() < 1e-6 && (last[1] - 300.0).abs() < 1e-6, "Ende {last:?}");

    // 3. Die Wege nach oben und nach Hause kosten Zeit: länger als vorher.
    // (Werkzeugwechsel zählten beide schon; dazu kommen die Wege nach oben und nach Hause.)
    assert!(tl.total > old.total + 10.0, "neu {:.0} s, alt {:.0} s", tl.total, old.total);

    // 4. Abtrag gleich.
    let mut vol = Vec::new();
    for t in [&tl, &old] {
        let mut z = ZMap::new(&p.setup.stock, 0.25, 200_000, None);
        let cutters: Vec<SimCutter> = t.sections.iter().map(|s| SimCutter::of(&s.tool)).collect();
        let mut probs = Vec::new();
        z.run(t, &cutters, 0, t.steps.len() - 1, &mut probs);
        assert!(probs.is_empty(), "{probs:?}");
        vol.push(z.removed_cm3());
    }
    assert!((vol[0] - vol[1]).abs() < 0.02 * vol[1].max(0.1), "Abtrag neu {} alt {} cm³", vol[0], vol[1]);

    // 5. Jede G-Code-Bewegungszeile kommt in der Simulation vor.
    let motion_lines = text.lines().enumerate().filter(|(_, l)| {
        let first = l.split_whitespace().next().unwrap_or("");
        ["G0", "G1", "G2", "G3", "G43"].contains(&first) || first.starts_with('X') || first.starts_with('Y') || first.starts_with('Z')
    });
    for (i, l) in motion_lines {
        assert!(run.moves.iter().any(|m| m.line == i), "Zeile {} „{l}“ fehlt", i + 1);
    }
}

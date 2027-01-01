//! Solid JAK 17, Teil 2: Verbindung (Rückzugsart, Werkzeug unten halten, Ein-/Ausfahren,
//! Rampentyp) und 3D-Bearbeitungsgrenze – gerechnet und in der Simulation geprüft: keine
//! Kollision im Eilgang, nichts vom Teil weggefräst, nie senkrecht ins Volle.

use solidjak_cam::limits::{BoundaryMode, Containment, Limits};
use solidjak_cam::linking::{Linking, RampKind, Retract};
use solidjak_cam::program::{ContourParams, Parallel3DParams, PocketParams, Rough3DParams};
use solidjak_cam::stocksim::{SimCutter, Timeline, ZMap};
use solidjak_cam::surface::TriMesh;
use solidjak_cam::*;

type P3 = [f64; 3];

fn block(lo: P3, hi: P3) -> Vec<[P3; 3]> {
    let p = |i: usize| [if i & 1 == 0 { lo[0] } else { hi[0] }, if i & 2 == 0 { lo[1] } else { hi[1] }, if i & 4 == 0 { lo[2] } else { hi[2] }];
    let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]];
    quads.iter().flat_map(|q| [[p(q[0]), p(q[1]), p(q[2])], [p(q[0]), p(q[2]), p(q[3])]]).collect()
}

fn mill6(lib: &ToolLibrary) -> u32 {
    lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && (t.diameter - 6.0).abs() < 1e-9).expect("Ø6 im Standard").number
}

/// Solid JAK's standard linking with lead arcs of 2,5 mm (the contour's own corners have 3 mm).
fn std_link() -> Linking {
    let mut l = Linking::standard(6.0);
    l.lead_in.radius = 2.5;
    l.lead_out.radius = 2.5;
    l
}

fn program(su: Setup, ops: Vec<Operation>) -> NcProgram {
    NcProgram { number: 1, name: "t".into(), comment: String::new(), machine: Machine::jak_mill(), setup: su, operations: ops }
}

/// Simulates the program and returns the problems (Kollision im Eilgang, Teil verletzt …).
fn problems(p: &NcProgram, c: &program::Computed, mesh: &TriMesh) -> Vec<String> {
    let (run, marks) = solidjak_cam::ncread::of_program(p, c, &Default::default()).unwrap();
    let tl = Timeline::from_nc(&p.machine, &c.sections, &run, &marks, 0.5, 3_000_000).unwrap();
    let cut: Vec<SimCutter> = tl.sections.iter().map(|s| SimCutter::of(&s.tool)).collect();
    let mut z = ZMap::new(&p.setup.stock, 0.1, 4_000_000, Some(std::sync::Arc::new(mesh.clone())));
    let mut probs = Vec::new();
    z.run(&tl, &cut, 0, tl.steps.len(), &mut probs);
    probs.iter().map(|pr| format!("{} bei {:?}", pr.what, pr.p)).collect()
}

fn contour(lib: &ToolLibrary, linking: Option<Linking>) -> Operation {
    let mut op = Operation::new(
        "Kontur",
        mill6(lib),
        OperationKind::Contour2D(ContourParams {
            shape: Shape::Rect { min: [5.0, 5.0], max: [65.0, 45.0], corner_radius: 0.0 },
            side: Side::Outside,
            top: None,
            depth: 4.0,
            stepdown: Some(1.0),
            stock_to_leave: 0.0,
            ramp_angle: 2.0,
            climb: true,
            tabs: None,
            skip_narrow: false,
        }),
    );
    op.linking = linking;
    op
}

fn arcs_of_radius(tp: &Toolpath, r: f64) -> usize {
    let mut at = [0.0; 3];
    let mut n = 0;
    for m in &tp.moves {
        if let Move::Arc { to, center, .. } = m
            && ((at[0] - center[0]).hypot(at[1] - center[1]) - r).abs() < 1e-6
            && (to[2] - at[2]).abs() < 1e-9
        {
            n += 1;
        }
        at = match *m {
            Move::Rapid(p) | Move::Linear { to: p, .. } | Move::Arc { to: p, .. } => p,
            Move::Drill { x, y, retract, .. } => [x, y, retract],
        };
    }
    n
}

/// Kontur außen ums Teil, das Rohteil 5 mm größer: am Bogenanfang wäre noch Rohteil – kein
/// Einfahrbogen, die Rampe entlang der Bahn wie bisher. Ausfahren nach der letzten Ebene geht
/// (die Ebene hat das Rohteil ringsum schon weggenommen). Nichts kollidiert.
#[test]
fn contour_in_full_stock_ramps_in_and_leads_out_only_where_it_is_free() {
    let lib = ToolLibrary::standard(4150.0);
    let su = Setup::new("S", [70.0, 50.0, 12.0]);
    let mesh = TriMesh::new(block([5.0, 5.0, -12.0], [65.0, 45.0, 0.0]));
    let p = program(su, vec![contour(&lib, Some(std_link()))]);
    let c = p.compute_with(&lib, Some(&mesh)).unwrap();
    let tp = &c.sections[0].toolpath;
    // In full stock only the last lead-out.
    assert_eq!(arcs_of_radius(tp, 2.5), 1, "{:?}", tp.moves);
    let probs = problems(&p, &c, &mesh);
    assert!(probs.is_empty(), "{probs:?}");
}

/// Dasselbe Teil, das Rohteil genau so groß wie das Teil (Kontur schneidet nur Luft außen):
/// jede Ebene kommt neben der Wand im Freien herunter und fährt auf dem Bogen ein und aus.
#[test]
fn contour_beside_the_stock_uses_lead_arcs_on_every_level() {
    let lib = ToolLibrary::standard(4150.0);
    let mut su = Setup::new("S", [60.0, 40.0, 12.0]);
    su.stock = Stock { min: [5.0, 5.0, -12.0], max: [65.0, 45.0, 0.0] };
    let mesh = TriMesh::new(block([5.0, 5.0, -12.0], [65.0, 45.0, 0.0]));
    let mut p = program(su, vec![contour(&lib, Some(std_link()))]);
    // Nur der Weg; das Teilen für den Vorschub in der Luft prüft update29.rs.
    p.operations[0].adapt_feed = false;
    let c = p.compute_with(&lib, Some(&mesh)).unwrap();
    let tp = &c.sections[0].toolpath;
    // 4 levels × (in + out).
    assert_eq!(arcs_of_radius(tp, 2.5), 8, "{:?}", tp.moves);
    assert!(problems(&p, &c, &mesh).is_empty());
}

/// Rampentyp „Eintauchen“: wie Fusion senkrecht am Bogenanfang – mit Warnung, weil dort noch
/// Rohteil steht.
#[test]
fn plunge_ramp_warns_when_it_goes_into_material() {
    let lib = ToolLibrary::standard(4150.0);
    let su = Setup::new("S", [70.0, 50.0, 12.0]);
    let mesh = TriMesh::new(block([5.0, 5.0, -12.0], [65.0, 45.0, 0.0]));
    let l = Linking { ramp: Some(RampKind::Plunge), ..std_link() };
    let p = program(su, vec![contour(&lib, Some(l))]);
    let c = p.compute_with(&lib, Some(&mesh)).unwrap();
    assert!(c.warnings.iter().any(|w| w.contains("Eintauchen")), "{:?}", c.warnings);
    assert_eq!(arcs_of_radius(&c.sections[0].toolpath, 2.5), 8);
}

/// Ohne Verbindung (alte Dateien) bleibt die Bahn genau wie vor 17.
#[test]
fn without_linking_nothing_changes() {
    let lib = ToolLibrary::standard(4150.0);
    let su = Setup::new("S", [70.0, 50.0, 12.0]);
    let mut p = program(su.clone(), vec![contour(&lib, None)]);
    p.operations[0].adapt_feed = false;
    let c = p.compute(&lib).unwrap();
    let tp = &c.sections[0].toolpath;
    assert_eq!(arcs_of_radius(tp, 2.5), 0);
    // Rapid to the clearance and the retract, down to the top with the plunge feed, ramp.
    assert!(matches!(tp.moves[0], Move::Rapid(p) if (p[2] - 15.0).abs() < 1e-9));
    assert!(matches!(tp.moves[1], Move::Rapid(p) if (p[2] - 5.0).abs() < 1e-9));
    assert!(matches!(tp.moves[2], Move::Linear { to, .. } if to[2].abs() < 1e-9));
    assert!(matches!(tp.moves[3], Move::Linear { to, .. } if to[2] < 0.0 && to[2] > -1.0));
}

/// 2D-Tasche (Polygon, Zeilen) mit Verbindung: die Wand kommt auf einem Bogen aus der schon
/// geräumten Tasche, zwischen den Zeilen bleibt das Werkzeug unten oder geht nur knapp hoch –
/// weniger Eilgang als mit vollem Rückzug, und nichts kollidiert.
#[test]
fn pocket_wall_on_arcs_and_low_links() {
    let lib = ToolLibrary::standard(4150.0);
    let su = Setup::new("S", [80.0, 60.0, 15.0]);
    // An L-shaped pocket 6 mm deep in a block.
    let l_shape = Shape::Polygon { points: vec![[10.0, 10.0], [70.0, 10.0], [70.0, 30.0], [35.0, 30.0], [35.0, 50.0], [10.0, 50.0]] };
    let mut t = block([0.0, 0.0, -15.0], [80.0, 60.0, -6.0]);
    t.extend(block([0.0, 0.0, -6.0], [10.0, 60.0, 0.0]));
    t.extend(block([70.0, 0.0, -6.0], [80.0, 60.0, 0.0]));
    t.extend(block([10.0, 0.0, -6.0], [70.0, 10.0, 0.0]));
    t.extend(block([10.0, 50.0, -6.0], [70.0, 60.0, 0.0]));
    t.extend(block([35.0, 30.0, -6.0], [70.0, 50.0, 0.0]));
    let mesh = TriMesh::new(t);
    let pocket = |linking: Option<Linking>| {
        let mut op = Operation::new(
            "Tasche",
            mill6(&lib),
            OperationKind::Pocket2D(PocketParams { open_sides: false, shape: l_shape.clone(), top: None, depth: 6.0, stepdown: Some(2.0), stepover: Some(0.4), stock_to_leave: 0.0, ramp_angle: 2.0 }),
        );
        op.linking = linking;
        op
    };
    let rapid_len = |tp: &Toolpath| tp.lengths([0.0, 0.0, 15.0]).0;
    let old = program(su.clone(), vec![pocket(None)]).compute_with(&lib, Some(&mesh)).unwrap();
    // Lead arcs of 3,5 mm: their start lies more than the tool radius inside the wall, so coming
    // down there cuts nothing of it (2,5 mm would be too little: no arcs then, see below).
    let mut wide = std_link();
    wide.lead_in.radius = 3.5;
    let p = program(su.clone(), vec![pocket(Some(wide))]);
    let c = p.compute_with(&lib, Some(&mesh)).unwrap();
    let tp = &c.sections[0].toolpath;
    assert_eq!(arcs_of_radius(tp, 3.5), 6, "3 levels × lead in + out");
    let narrow = program(su.clone(), vec![pocket(Some(std_link()))]).compute_with(&lib, Some(&mesh)).unwrap();
    assert_eq!(arcs_of_radius(&narrow.sections[0].toolpath, 2.5), 0);
    // Minimaler Rückzug: between the cuts never higher than 2 mm over the stock (not up to the
    // Rückzugshöhe 5 as before); only the first approach and the last retract go higher.
    let inner: Vec<f64> = tp.moves[2..tp.moves.len() - 2].iter().filter_map(|m| if let Move::Rapid(p) = m { Some(p[2]) } else { None }).collect();
    assert!(!inner.is_empty() && inner.iter().all(|z| *z <= 2.0 + 1e-9), "{inner:?}");
    assert!(old.sections[0].toolpath.moves.iter().filter(|m| matches!(m, Move::Rapid(p) if (p[2] - 5.0).abs() < 1e-9)).count() > 10);
    let _ = rapid_len;
    let probs = problems(&p, &c, &mesh);
    assert!(probs.is_empty(), "{probs:?}");
    // Kürzester Weg: also safe.
    let short = Linking { retract: Retract::Shortest, keep_down: false, ..std_link() };
    let p = program(su, vec![pocket(Some(short))]);
    let c = p.compute_with(&lib, Some(&mesh)).unwrap();
    let probs = problems(&p, &c, &mesh);
    assert!(probs.is_empty(), "{probs:?}");
}

/// Die Kontur nach einer Tasche ums Teil: das Rohteil ist schon geräumt (Restmaterial),
/// also Bögen auf jeder Ebene, obwohl das Rohteil größer ist.
#[test]
fn contour_after_roughing_sees_the_cleared_stock() {
    let lib = ToolLibrary::standard(4150.0);
    let su = Setup::new("S", [70.0, 50.0, 12.0]);
    let mesh = TriMesh::new(block([5.0, 5.0, -12.0], [65.0, 45.0, 0.0]));
    // Rough the ring round the part with a contour 0,3 mm off it, then finish.
    let mut rough = contour(&lib, Some(std_link()));
    rough.name = "Schruppen".into();
    if let OperationKind::Contour2D(p) = &mut rough.kind {
        p.stock_to_leave = 0.3;
    }
    let mut rough2 = rough.clone();
    if let OperationKind::Contour2D(p) = &mut rough2.kind {
        p.stock_to_leave = 4.0;
    }
    let finish = contour(&lib, Some(std_link()));
    let p = program(su, vec![rough2, rough, finish]);
    let c = p.compute_with(&lib, Some(&mesh)).unwrap();
    assert_eq!(arcs_of_radius(&c.sections[2].toolpath, 2.5), 8, "{:?}", c.sections[2].toolpath.moves);
    let probs = problems(&p, &c, &mesh);
    assert!(probs.is_empty(), "{probs:?}");
}

/// 3D Parallel mit Bearbeitungsgrenze „Auswahl“ und „Werkzeug innen“: keine Bahn außerhalb.
#[test]
fn parallel_stays_inside_a_selected_boundary() {
    let lib = ToolLibrary::standard(4150.0);
    let su = Setup::new("S", [60.0, 40.0, 12.0]);
    let mesh = TriMesh::new(block([0.0, 0.0, -12.0], [60.0, 40.0, -2.0]));
    let mut op = Operation::new(
        "Parallel",
        mill6(&lib),
        OperationKind::Parallel3D(Parallel3DParams { top: None, bottom: None, stepover: Some(2.0), angle: 0.0, tolerance: 0.02, both_ways: true, silhouette: false, stock_to_leave: 0.0, skip_flat: false }),
    );
    op.limits = Some(Limits {
        mode: BoundaryMode::Selection,
        containment: Containment::Inside,
        shapes: vec![Shape::Rect { min: [10.0, 10.0], max: [40.0, 30.0], corner_radius: 0.0 }],
        ..Limits::default()
    });
    let p = program(su, vec![op]);
    let c = p.compute_with(&lib, Some(&mesh)).unwrap();
    let mut n = 0;
    for m in &c.sections[0].toolpath.moves {
        if let Move::Linear { to, .. } = m
            && to[2] < 0.0
        {
            n += 1;
            assert!(to[0] >= 13.0 - 0.05 && to[0] <= 37.0 + 0.05 && to[1] >= 13.0 - 0.05 && to[1] <= 27.0 + 0.05, "{to:?}");
        }
    }
    assert!(n > 10);
}


/// Adaptives 3D-Schruppen und Parallel-Schlichten mit Verbindung (Minimaler Rückzug, Werkzeug
/// unten halten): in der Simulation keine Kollision im Eilgang, das Teil heil.
#[test]
fn adaptive_and_parallel_with_linking_stay_safe() {
    let w = |x: f64, y: f64, z: f64| [x + 1.0, y + 1.0, z - 21.0];
    let mut t = block(w(0.0, 0.0, 0.0), w(100.0, 60.0, 15.0));
    t.extend(block(w(0.0, 0.0, 15.0), w(10.0, 60.0, 20.0)));
    t.extend(block(w(50.0, 0.0, 15.0), w(100.0, 60.0, 20.0)));
    t.extend(block(w(10.0, 0.0, 15.0), w(50.0, 20.0, 20.0)));
    t.extend(block(w(10.0, 40.0, 15.0), w(50.0, 60.0, 20.0)));
    let mesh = TriMesh::new(t);
    let lib = ToolLibrary::standard(4150.0);
    let mut su = Setup::new("S", [102.0, 62.0, 22.0]);
    su.model_z = Some([-21.0, -1.0]);
    let mut rough = Operation::new(
        "A",
        mill6(&lib),
        OperationKind::Rough3D(Rough3DParams { adaptive: true, top: None, bottom: None, stepdown: None, stepover: Some(2.0), stock_radial: 0.3, stock_axial: 0.2, tolerance: 0.02, ramp_angle: 2.0, climb: true, fine_stepdown: None }),
    );
    rough.linking = Some(Linking::standard(6.0));
    let mut fin = Operation::new(
        "P",
        mill6(&lib),
        OperationKind::Parallel3D(Parallel3DParams { top: None, bottom: None, stepover: Some(1.5), angle: 0.0, tolerance: 0.02, both_ways: true, silhouette: false, stock_to_leave: 0.0, skip_flat: false }),
    );
    fin.linking = Some(Linking { retract: Retract::Shortest, ..Linking::standard(6.0) });
    let p = program(su, vec![rough, fin]);
    let c = p.compute_with(&lib, Some(&mesh)).unwrap();
    let probs = problems(&p, &c, &mesh);
    assert!(probs.is_empty(), "{} Meldungen, z. B. {:?}", probs.len(), probs.first());
}

/// Parallel nur bis 45° Neigung: auch die Verbindungen zwischen zwei Bahnstücken fahren nicht
/// über die steile Wand, die ausgelassen wurde.
#[test]
fn slope_limit_holds_for_links_too() {
    let w = |x: f64, y: f64, z: f64| [x + 1.0, y + 1.0, z - 21.0];
    let mut t = block(w(0.0, 0.0, 0.0), w(100.0, 60.0, 15.0));
    t.extend(block(w(0.0, 0.0, 15.0), w(10.0, 60.0, 20.0)));
    t.extend(block(w(50.0, 0.0, 15.0), w(100.0, 60.0, 20.0)));
    t.extend(block(w(10.0, 0.0, 15.0), w(50.0, 20.0, 20.0)));
    t.extend(block(w(10.0, 40.0, 15.0), w(50.0, 60.0, 20.0)));
    let mesh = TriMesh::new(t);
    let lib = ToolLibrary::standard(4150.0);
    let ball = lib.tools.iter().find(|t| t.kind == ToolKind::BallEndMill && (t.diameter - 6.0).abs() < 1e-9).unwrap().number;
    let su = Setup::new("S", [102.0, 62.0, 22.0]);
    let mut op = Operation::new(
        "P",
        ball,
        OperationKind::Parallel3D(Parallel3DParams { top: None, bottom: None, stepover: Some(0.8), angle: 90.0, tolerance: 0.02, both_ways: true, silhouette: false, stock_to_leave: 0.0, skip_flat: false }),
    );
    op.limits = Some(Limits { slope: Some([0.0, 45.0]), ..Limits::default() });
    let p = program(su, vec![op]);
    let c = p.compute_with(&lib, Some(&mesh)).unwrap();
    let cut = solidjak_cam::surface::Cutter::new(3.0, 3.0);
    let slope = |x: f64, y: f64| {
        let h = 0.5;
        let z = |dx: f64, dy: f64| mesh.drop(cut, x + dx, y + dy).unwrap_or(-21.0);
        ((z(h, 0.0) - z(-h, 0.0)) / (2.0 * h)).hypot((z(0.0, h) - z(0.0, -h)) / (2.0 * h)).atan().to_degrees()
    };
    let mut at = [0.0, 0.0, 15.0];
    let mut n = 0;
    for m in &c.sections[0].toolpath.moves {
        if let Move::Linear { to, .. } = *m {
            // Only moves along the surface (not straight down onto it).
            if (to[0] - at[0]).hypot(to[1] - at[1]) > 1e-6 {
                n += 1;
                let mid = [(to[0] + at[0]) / 2.0, (to[1] + at[1]) / 2.0];
                assert!(slope(mid[0], mid[1]) < 60.0, "steile Stelle bei {mid:?}");
            }
        }
        at = match *m {
            Move::Rapid(p) | Move::Linear { to: p, .. } | Move::Arc { to: p, .. } => p,
            Move::Drill { x, y, retract, .. } => [x, y, retract],
        };
    }
    assert!(n > 100);
}

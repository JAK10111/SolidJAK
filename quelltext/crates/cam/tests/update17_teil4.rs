//! Solid JAK 17, Teil 4: Muster (Kopien von Bearbeitungen) – linear, kreisförmig, gespiegelt,
//! in der gewählten Reihenfolge; Post und Simulation lesen die Kopien.

use solidjak_cam::pattern::{PatternKind, PatternOrder, PatternParams};
use solidjak_cam::program::{ContourParams, DrillParams};
use solidjak_cam::stocksim::{SimCutter, Timeline, ZMap};
use solidjak_cam::toolpath::DrillCycle;
use solidjak_cam::*;

fn mill6(lib: &ToolLibrary) -> u32 {
    lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && (t.diameter - 6.0).abs() < 1e-9).expect("Ø6").number
}

fn drill5(lib: &ToolLibrary) -> u32 {
    lib.tools.iter().find(|t| t.kind == ToolKind::Drill && (t.diameter - 5.0).abs() < 1e-9).expect("Bohrer Ø5").number
}

/// Eine kleine Tasche (Kontur innen) und ein Loch – das erste Teil links im Rohteil.
fn part_ops(lib: &ToolLibrary) -> Vec<Operation> {
    let kontur = Operation::new(
        "Kontur1",
        mill6(lib),
        OperationKind::Contour2D(ContourParams {
            shape: Shape::Circle { center: [20.0, 20.0], diameter: 16.0 },
            side: Side::Inside,
            top: None,
            depth: 3.0,
            stepdown: Some(1.5),
            stock_to_leave: 0.0,
            ramp_angle: 2.0,
            climb: true,
            tabs: None,
            skip_narrow: false,
        }),
    );
    let bohren = Operation::new(
        "Bohren1",
        drill5(lib),
        OperationKind::Drilling(DrillParams {
            holes: vec![[20.0, 35.0]],
            top: None,
            depth: 8.0,
            tip_through: false,
            cycle: DrillCycle::Deep,
            peck: Some(2.0),
            chip_back: 0.5,
            optimize_order: true,
            breakthrough: 0.0,
        }),
    );
    vec![kontur, bohren]
}

fn program(ops: Vec<Operation>) -> NcProgram {
    NcProgram { number: 1, name: "t".into(), comment: String::new(), machine: Machine::jak_mill(), setup: Setup::new("S", [160.0, 50.0, 10.0]), operations: ops }
}

fn pattern(kind: PatternKind, order: PatternOrder) -> Operation {
    Operation::new("Muster1", 0, OperationKind::Pattern(PatternParams { ops: vec!["Kontur1".into(), "Bohren1".into()], kind, order }))
}

fn first_xy(tp: &Toolpath) -> [f64; 2] {
    match tp.moves.iter().find(|m| !matches!(m, Move::Rapid(_))).expect("Schnitt") {
        Move::Linear { to, .. } | Move::Arc { to, .. } => [to[0], to[1]],
        Move::Drill { x, y, .. } => [*x, *y],
        Move::Rapid(_) => unreachable!(),
    }
}

/// Drei Teile nebeneinander (Abstand 50): nach Kopie – Kontur und Bohren an Teil 2, dann an
/// Teil 3; nach Bearbeitung – erst alle Konturen, dann alle Bohrungen; nach Werkzeug – mit dem
/// Bohrer weiter, der noch drin ist. Die Kopien liegen genau 50 bzw. 100 mm weiter.
#[test]
fn a_linear_pattern_copies_in_the_chosen_order() {
    let lib = ToolLibrary::standard(4150.0);
    let lin = PatternKind::Linear { dx: 50.0, dy: 0.0, count_x: 3, count_y: 1 };
    let names = |c: &program::Computed| c.sections.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
    let mut ops = part_ops(&lib);
    ops.push(pattern(lin.clone(), PatternOrder::ByInstance));
    let p = program(ops);
    let c = p.compute(&lib).unwrap();
    assert_eq!(names(&c), ["Kontur1", "Bohren1", "Kontur1 [2]", "Bohren1 [2]", "Kontur1 [3]", "Bohren1 [3]"]);
    let (a, b) = (first_xy(&c.sections[0].toolpath), first_xy(&c.sections[4].toolpath));
    assert!((b[0] - a[0] - 100.0).abs() < 1e-9 && (b[1] - a[1]).abs() < 1e-9, "{a:?} {b:?}");
    assert_eq!(c.sections[4].toolpath.min_z(), c.sections[0].toolpath.min_z(), "Z bleibt");
    assert!(c.warnings.iter().all(|w| !w.contains("außerhalb")), "{:?}", c.warnings);

    let mut ops = part_ops(&lib);
    ops.push(pattern(lin.clone(), PatternOrder::ByOperation));
    let c = program(ops).compute(&lib).unwrap();
    assert_eq!(names(&c), ["Kontur1", "Bohren1", "Kontur1 [2]", "Kontur1 [3]", "Bohren1 [2]", "Bohren1 [3]"]);

    let mut ops = part_ops(&lib);
    ops.push(pattern(lin, PatternOrder::ByTool));
    let c = program(ops).compute(&lib).unwrap();
    assert_eq!(names(&c), ["Kontur1", "Bohren1", "Bohren1 [2]", "Bohren1 [3]", "Kontur1 [2]", "Kontur1 [3]"]);

    // Post: jede Kopie mit ihrem Titel, Simulation ohne Kollision im Eilgang.
    let p = program({
        let mut o = part_ops(&lib);
        o.push(pattern(PatternKind::Linear { dx: 50.0, dy: 0.0, count_x: 3, count_y: 1 }, PatternOrder::ByInstance));
        o
    });
    let c = p.compute(&lib).unwrap();
    let g = &solidjak_cam::post::mach4::post(&p, &c, &Default::default())[0].content;
    assert!(g.contains("(KONTUR1 <3>)") && g.contains("(BOHREN1 <2>)"), "{}", &g[..400]);
    let (run, marks) = solidjak_cam::ncread::of_program(&p, &c, &Default::default()).unwrap();
    let tl = Timeline::from_nc(&p.machine, &c.sections, &run, &marks, 0.5, 3_000_000).unwrap();
    let cut: Vec<SimCutter> = tl.sections.iter().map(|s| SimCutter::of(&s.tool)).collect();
    let mut z = ZMap::new(&p.setup.stock, 0.25, 2_000_000, None);
    let mut probs = Vec::new();
    z.run(&tl, &cut, 0, tl.steps.len(), &mut probs);
    assert!(probs.is_empty(), "{:?}", probs.iter().map(|p| p.what).collect::<Vec<_>>());
}

/// Gespiegelt an X = 80: die Kontur läuft andersherum (Hinweis Gleichlauf → Gegenlauf), das
/// Loch liegt bei X 140. Kreisförmig um die Mitte: 4 Stück rundum. Kopie neben dem Rohteil:
/// Hinweis. Fehlt die Bearbeitung vor dem Muster: Fehler mit Erklärung.
#[test]
fn mirror_circular_and_mistakes() {
    let lib = ToolLibrary::standard(4150.0);
    let mut ops = part_ops(&lib);
    ops.push(pattern(PatternKind::Mirror { across_x: true, at: 80.0 }, PatternOrder::ByInstance));
    let c = program(ops).compute(&lib).unwrap();
    assert_eq!(c.sections.len(), 4);
    assert!(c.warnings.iter().any(|w| w.contains("Gegenlauf")), "{:?}", c.warnings);
    let holes: Vec<[f64; 2]> = c.sections[3].toolpath.moves.iter().filter_map(|m| if let Move::Drill { x, y, .. } = m { Some([*x, *y]) } else { None }).collect();
    assert_eq!(holes, vec![[140.0, 35.0]]);
    let cw = |tp: &Toolpath| tp.moves.iter().find_map(|m| if let Move::Arc { clockwise, .. } = m { Some(*clockwise) } else { None });
    assert_eq!(cw(&c.sections[2].toolpath), cw(&c.sections[0].toolpath).map(|x| !x));

    let mut ops = part_ops(&lib);
    ops.push(pattern(PatternKind::Circular { center: [80.0, 25.0], count: 4, angle: 360.0 }, PatternOrder::ByInstance));
    let c = program(ops).compute(&lib).unwrap();
    assert_eq!(c.sections.len(), 8);
    // 180° um (80, 25): das Loch (20, 35) liegt bei (140, 15).
    let h: Vec<[f64; 2]> = c.sections[5].toolpath.moves.iter().filter_map(|m| if let Move::Drill { x, y, .. } = m { Some([*x, *y]) } else { None }).collect();
    assert!((h[0][0] - 140.0).abs() < 1e-9 && (h[0][1] - 15.0).abs() < 1e-9, "{h:?}");
    // 90° und 270° liegen in Y außerhalb des 50 mm tiefen Rohteils.
    assert!(c.warnings.iter().any(|w| w.contains("Kopie 2 liegt außerhalb")), "{:?}", c.warnings);

    let mut ops = vec![pattern(PatternKind::Linear { dx: 50.0, dy: 0.0, count_x: 2, count_y: 1 }, PatternOrder::ByInstance)];
    ops.extend(part_ops(&lib));
    let e = program(ops).compute(&lib).unwrap_err();
    assert!(e.contains("hinter den Bearbeitungen"), "{e}");
}

fn block(lo: [f64; 3], hi: [f64; 3]) -> Vec<[[f64; 3]; 3]> {
    let p = |i: usize| [if i & 1 == 0 { lo[0] } else { hi[0] }, if i & 2 == 0 { lo[1] } else { hi[1] }, if i & 4 == 0 { lo[2] } else { hi[2] }];
    let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]];
    quads.iter().flat_map(|q| [[p(q[0]), p(q[1]), p(q[2])], [p(q[0]), p(q[2]), p(q[3])]]).collect()
}

/// Steil & Flach: an den senkrechten Wänden des Klotzes Z-Ebenen (mehrere Höhen zwischen
/// Platte und Klotz-Oberkante), auf der Platte und oben auf dem Klotz HSC-Ringe – eine Bahn,
/// in der Simulation nichts vom Teil weggefräst.
#[test]
fn steep_and_shallow_does_walls_by_levels_and_floors_by_rings() {
    use solidjak_cam::program::{Surface3DParams, SurfacePattern};
    use solidjak_cam::surface::TriMesh;
    let lib = ToolLibrary::standard(4150.0);
    let ball = lib.tools.iter().find(|t| t.kind == ToolKind::BallEndMill && (t.diameter - 6.0).abs() < 1e-9).expect("Kugel Ø6").number;
    let mut tris = block([0.0, 0.0, -20.0], [60.0, 40.0, -10.0]);
    tris.extend(block([20.0, 12.0, -10.0], [40.0, 28.0, 0.0]));
    let mesh = TriMesh::new(tris);
    let mut su = Setup::new("S", [60.0, 40.0, 20.0]);
    su.stock = Stock { min: [0.0, 0.0, -20.0], max: [60.0, 40.0, 1.0] };
    let op = Operation::new(
        "SteilFlach1",
        ball,
        OperationKind::Surface3D(Surface3DParams {
            pattern: SurfacePattern::SteepShallow,
            top: Some(1.0),
            bottom: Some(-10.0),
            stepover: Some(2.0),
            min_slope: 45.0,
            center: None,
            radius: None,
            tolerance: 0.01,
            stock_to_leave: 0.0,
            climb: true,
            crease: 20.0,
            steep_stepdown: None,
            shallow_parallel: false,
            avoid_flat: false,
            ref_tool: None,
            rest_min: 0.0,
            pencil_passes: 1,
        }),
    );
    let p = NcProgram { number: 1, name: "t".into(), comment: String::new(), machine: Machine::jak_mill(), setup: su, operations: vec![op] };
    let c = p.compute_with(&lib, Some(&mesh)).unwrap();
    assert_eq!(c.sections[0].name, "SteilFlach1");
    let cuts: Vec<[f64; 3]> = c.sections[0].toolpath.moves.iter().filter_map(|m| if let Move::Linear { to, .. } = m { Some(*to) } else { None }).collect();
    // Z-Ebenen an der Wand: mehrere verschiedene Höhen zwischen −10 und 0.
    let mut levels: Vec<i64> = cuts.iter().filter(|q| q[2] > -9.5 && q[2] < -0.5).map(|q| (q[2] * 100.0).round() as i64).collect();
    levels.sort_unstable();
    levels.dedup();
    assert!(levels.len() >= 3, "Ebenen {levels:?}");
    // Ringe auf der Platte (Werkzeugspitze auf −10) und oben auf dem Klotz (0).
    assert!(cuts.iter().filter(|q| (q[2] + 10.0).abs() < 0.05).count() > 20, "Platte");
    // Oben auf dem Klotz (Spitze auf 0): lange gerade Bahnen – die Mitte eines Stücks liegt dort.
    let mids = cuts.windows(2).filter(|w| w[0][2].abs() < 0.05 && w[1][2].abs() < 0.05).map(|w| [(w[0][0] + w[1][0]) / 2.0, (w[0][1] + w[1][1]) / 2.0]).filter(|m| m[0] > 22.0 && m[0] < 38.0 && m[1] > 14.0 && m[1] < 26.0).count();
    assert!(mids >= 3, "Klotz oben: {mids} Stücke");
    let (run, marks) = solidjak_cam::ncread::of_program(&p, &c, &Default::default()).unwrap();
    let tl = Timeline::from_nc(&p.machine, &c.sections, &run, &marks, 0.5, 3_000_000).unwrap();
    let cut: Vec<SimCutter> = tl.sections.iter().map(|s| SimCutter::of(&s.tool)).collect();
    let mut z = ZMap::new(&p.setup.stock, 0.25, 2_000_000, Some(std::sync::Arc::new(mesh.clone())));
    let mut probs = Vec::new();
    z.run(&tl, &cut, 0, tl.steps.len(), &mut probs);
    assert!(probs.iter().all(|p| !p.what.contains("Teil")), "{:?}", probs.iter().map(|p| p.what).collect::<Vec<_>>());
}

/// Rohteil „Aus Körper“: die Säulen der Simulation kommen aus dem Körper (Stufe oben, Loch
/// durch); Zylinder und Rohr haben außerhalb (und in der Bohrung) kein Material mehr.
#[test]
fn stock_from_solid_and_round_stock_start_with_their_shape() {
    use solidjak_cam::surface::TriMesh;
    // Rohteil-Rahmen 0..40 × 0..20 × −10..0; der Körper: Platte −10..−4 überall, Stufe bis 0
    // nur für x < 20; ein Loch 4 × 4 durch die Platte bei x 30, y 10.
    let stock = Stock { min: [0.0, 0.0, -10.0], max: [40.0, 20.0, 0.0] };
    let mut tris = Vec::new();
    // Platte in Stücken um das Loch 28..32 × 8..12 herum.
    for (lo, hi) in [
        ([0.0, 0.0, -10.0], [28.0, 20.0, -4.0]),
        ([32.0, 0.0, -10.0], [40.0, 20.0, -4.0]),
        ([28.0, 0.0, -10.0], [32.0, 8.0, -4.0]),
        ([28.0, 12.0, -10.0], [32.0, 20.0, -4.0]),
    ] {
        tris.extend(block(lo, hi));
    }
    tris.extend(block([0.0, 0.0, -4.0], [20.0, 20.0, 0.0]));
    let solid = TriMesh::new(tris);
    let z = ZMap::of_solid(&stock, &solid, 0.5, 100_000, None);
    let ij = |x: f64, y: f64| (((x - z.x0) / z.g).round() as usize, ((y - z.y0) / z.g).round() as usize);
    let (i, j) = ij(10.0, 10.0);
    assert!((z.at(i, j) - 0.0).abs() < 1e-3 && (z.base_floor(i, j) + 10.0).abs() < 1e-3, "Stufe: {} / {}", z.at(i, j), z.base_floor(i, j));
    let (i, j) = ij(25.0, 5.0);
    assert!((z.at(i, j) + 4.0).abs() < 1e-3, "Platte: {}", z.at(i, j));
    let (i, j) = ij(30.0, 10.0);
    assert!(z.at(i, j) <= z.base_floor(i, j) + 1e-3, "Loch leer: {} / {}", z.at(i, j), z.base_floor(i, j));

    // Zylinder Ø20 um (20, 10) im Rahmen 10..30 × 0..20: Ecke leer, Mitte voll.
    let stock = Stock { min: [10.0, 0.0, -10.0], max: [30.0, 20.0, 0.0] };
    let cyl = StockShape::Cylinder { center: [20.0, 10.0], radius: 10.0, z0: -10.0, z1: 0.0 };
    let z = ZMap::of_shape(&stock, Some(&cyl), 0.5, 100_000, None);
    let ij = |x: f64, y: f64| (((x - z.x0) / z.g).round() as usize, ((y - z.y0) / z.g).round() as usize);
    let (i, j) = ij(10.5, 0.5);
    assert!(z.at(i, j) <= -10.0 + 1e-3, "Ecke außerhalb des Zylinders: {}", z.at(i, j));
    let (i, j) = ij(20.0, 10.0);
    assert!(z.at(i, j).abs() < 1e-3, "Mitte: {}", z.at(i, j));
    let tube = StockShape::Tube { center: [20.0, 10.0], radius: 10.0, inner_radius: 4.0, z0: -10.0, z1: 0.0 };
    let z = ZMap::of_shape(&stock, Some(&tube), 0.5, 100_000, None);
    let (i, j) = ij(20.0, 10.0);
    assert!(z.at(i, j) <= -10.0 + 1e-3, "Rohr innen leer: {}", z.at(i, j));
    let (i, j) = ij(27.0, 10.0);
    assert!(z.at(i, j).abs() < 1e-3, "Rohrwand voll: {}", z.at(i, j));
}

/// Setup mit Rohteil „Aus Körper“: der Rahmen ist der Kasten des Körpers, ohne Versatz; ohne
/// Körper eine klare Meldung.
#[test]
fn setup_places_stock_from_solid_box() {
    let model = ModelExtent::from_points([[0.0, 0.0, 0.0], [50.0, 30.0, 10.0]]).unwrap();
    let blank = ModelExtent::from_points([[-2.0, -3.0, -1.0], [53.0, 34.0, 12.0]]).unwrap();
    let mut su = Setup::new("Setup1", [10.0, 10.0, 10.0]);
    su.stock_spec = StockSpec { mode: StockMode::FromSolid, solid: Some("Rohling".into()), ..StockSpec::default() };
    let err = su.clone().place_with(&model, None, None).unwrap_err();
    assert!(err.contains("Aus Körper"), "{err}");
    su.place_with(&model, None, Some(&blank)).unwrap();
    let size = su.stock.size();
    assert!((size[0] - 55.0).abs() < 1e-9 && (size[1] - 37.0).abs() < 1e-9 && (size[2] - 13.0).abs() < 1e-9, "{size:?}");
    assert!((su.stock.top() - 0.0).abs() < 1e-9, "Nullpunkt oben auf dem Rohteil: {}", su.stock.top());
}

/// Entgraten: Platte mit Klotz, Fasenfräser 90°. Alle scharfen Kanten: oben um die Platte
/// (Spitze auf −1) und oben um den Klotz (4); die Innenkanten unten am Klotz, die senkrechten
/// und die Unterkanten nicht. Die Achse läuft 0,5 neben der Kante; in der Simulation (ohne
/// Modellprüfung) entsteht eine 45°-Fase 0,5 breit. Nur die Klotzkante gewählt: nur sie.
#[test]
fn deburr_chamfers_the_sharp_outside_edges_it_can_reach() {
    use solidjak_cam::ops::deburr::DeburrParams;
    use solidjak_cam::surface::TriMesh;
    let lib = ToolLibrary::standard(4150.0);
    let fase = lib.tools.iter().find(|t| t.kind == ToolKind::ChamferMill).expect("Fasenfräser").number;
    let mut tris = block([0.0, 0.0, -10.0], [60.0, 40.0, 0.0]);
    tris.extend(block([20.0, 10.0, 0.0], [40.0, 30.0, 5.0]));
    let mesh = TriMesh::new(tris);
    let mut su = Setup::new("S", [60.0, 40.0, 15.0]);
    su.stock = Stock { min: [0.0, 0.0, -10.0], max: [60.0, 40.0, 5.0] };
    (su.retract, su.clearance) = (10.0, 20.0);
    let params = DeburrParams { all: true, width: 0.5, tip_offset: 0.5, ..DeburrParams::default() };
    let op = Operation::new("Entgraten1", fase, OperationKind::Deburr(params.clone()));
    let p = NcProgram { number: 1, name: "t".into(), comment: String::new(), machine: Machine::jak_mill(), setup: su.clone(), operations: vec![op] };
    let c = p.compute_with(&lib, Some(&mesh)).unwrap();
    let cuts: Vec<[f64; 3]> = c.sections[0].toolpath.moves.iter().filter_map(|m| if let Move::Linear { to, .. } = m { Some(*to) } else { None }).collect();
    let rect_dist = |q: [f64; 3], lo: [f64; 2], hi: [f64; 2]| {
        let dx = (lo[0] - q[0]).max(q[0] - hi[0]).max(0.0);
        let dy = (lo[1] - q[1]).max(q[1] - hi[1]).max(0.0);
        dx.hypot(dy)
    };
    let plate: Vec<_> = cuts.iter().filter(|q| (q[2] + 1.0).abs() < 1e-6).collect();
    let boss: Vec<_> = cuts.iter().filter(|q| (q[2] - 4.0).abs() < 1e-6).collect();
    assert_eq!(plate.len() + boss.len(), cuts.len(), "nur zwei Höhen: {:?}", cuts.iter().map(|q| q[2]).collect::<Vec<_>>());
    assert!(plate.len() >= 4 && boss.len() >= 4, "Platte {} Klotz {}", plate.len(), boss.len());
    for q in &plate {
        assert!((rect_dist(**q, [0.0, 0.0], [60.0, 40.0]) - 0.5).abs() < 0.02, "Platte {q:?}");
    }
    for q in &boss {
        assert!((rect_dist(**q, [20.0, 10.0], [40.0, 30.0]) - 0.5).abs() < 0.02, "Klotz {q:?}");
    }
    // Ganz herum: alle vier Seiten der Platte kommen vor.
    for side in [|q: &&[f64; 3]| q[0] < 0.0, |q: &&[f64; 3]| q[0] > 60.0, |q: &&[f64; 3]| q[1] < 0.0, |q: &&[f64; 3]| q[1] > 40.0] {
        assert!(plate.iter().any(side), "eine Seite fehlt");
    }
    assert!(c.warnings.iter().any(|w| w.contains("Innenecke")), "Innenkanten unten am Klotz: {:?}", c.warnings);
    // Simulation ohne Modell: die Fase.
    let (run, marks) = solidjak_cam::ncread::of_program(&p, &c, &Default::default()).unwrap();
    let tl = Timeline::from_nc(&p.machine, &c.sections, &run, &marks, 0.5, 3_000_000).unwrap();
    let cut: Vec<SimCutter> = tl.sections.iter().map(|s| SimCutter::of(&s.tool)).collect();
    let mut z = ZMap::of_solid(&p.setup.stock, &mesh, 0.05, 4_000_000, None);
    let mut probs = Vec::new();
    z.run(&tl, &cut, 0, tl.steps.len(), &mut probs);
    let ij = |x: f64, y: f64| (((x - z.x0) / z.g).round() as usize, ((y - z.y0) / z.g).round() as usize);
    let (i, j) = ij(10.0, 0.25);
    assert!((z.at(i, j) + 0.25).abs() < 0.06, "Fase 0,25 innen: {}", z.at(i, j));
    let (i, j) = ij(10.0, 1.0);
    assert!(z.at(i, j).abs() < 1e-3, "neben der Fase unberührt: {}", z.at(i, j));
    let (i, j) = ij(30.0, 10.2);
    assert!((z.at(i, j) - 4.7).abs() < 0.06, "Klotz-Fase: {}", z.at(i, j));
    // Mit dem Modell: die Fase ist gewollt – kein „Teil verletzt“ (Fusion meldet sie auch nicht).
    let cut2: Vec<SimCutter> = tl.sections.iter().map(SimCutter::of_part).collect();
    assert!(tl.sections[0].allow_cut > 0.49, "Fasenhöhe erlaubt: {}", tl.sections[0].allow_cut);
    let mut zm = ZMap::of_solid(&p.setup.stock, &mesh, 0.1, 2_000_000, Some(std::sync::Arc::new(mesh.clone())));
    let mut probs = Vec::new();
    zm.run(&tl, &cut2, 0, tl.steps.len(), &mut probs);
    assert!(probs.iter().all(|q| !q.what.contains("Teil")), "{:?}", probs.iter().map(|q| q.what).collect::<Vec<_>>());

    // Nur die obere Kante des Klotzes gewählt.
    let only = DeburrParams { all: false, edges: vec![vec![[20.0, 10.0, 5.0], [40.0, 10.0, 5.0], [40.0, 30.0, 5.0], [20.0, 30.0, 5.0], [20.0, 10.0, 5.0]]], ..params };
    let op = Operation::new("Entgraten2", fase, OperationKind::Deburr(only));
    let p2 = NcProgram { operations: vec![op], ..p };
    let c2 = p2.compute_with(&lib, Some(&mesh)).unwrap();
    let cuts2: Vec<[f64; 3]> = c2.sections[0].toolpath.moves.iter().filter_map(|m| if let Move::Linear { to, .. } = m { Some(*to) } else { None }).collect();
    assert!(!cuts2.is_empty() && cuts2.iter().all(|q| (q[2] - 4.0).abs() < 1e-6), "nur der Klotz: {cuts2:?}");
}

/// 2D-Fase mit „Verbindung“: am Rand des Rohteils ist der Bogen frei – Einfahren auf einem
/// Bogen auf Fasenhöhe statt der Rampe entlang der Kante; ohne Verbindung wie vorher.
#[test]
fn a_chamfer_with_linking_comes_in_on_an_arc() {
    use solidjak_cam::program::ChamferParams;
    let lib = ToolLibrary::standard(4150.0);
    let fase = lib.tools.iter().find(|t| t.kind == ToolKind::ChamferMill).expect("Fasenfräser");
    let su = Setup::new("S", [60.0, 40.0, 10.0]);
    let (lo, hi) = (su.stock.min, su.stock.max);
    let kind = OperationKind::Chamfer2D(ChamferParams {
        shape: Shape::Rect { min: [lo[0], lo[1]], max: [hi[0], hi[1]], corner_radius: 0.0 },
        side: Side::Outside,
        top: None,
        width: 0.5,
        tip_offset: 0.5,
        ramp_angle: 2.0,
        climb: true,
    });
    let mut op = Operation::new("Fase1", fase.number, kind);
    let plain = NcProgram { number: 1, name: "t".into(), comment: String::new(), machine: Machine::jak_mill(), setup: su.clone(), operations: vec![op.clone()] };
    let c0 = plain.compute(&lib).unwrap();
    // Abstand eines Punkts vom Rohteilrand (außen).
    let off = |q: [f64; 3]| {
        let dx = (lo[0] - q[0]).max(q[0] - hi[0]).max(0.0);
        let dy = (lo[1] - q[1]).max(q[1] - hi[1]).max(0.0);
        dx.hypot(dy)
    };
    let at_tip = |c: &solidjak_cam::program::Computed| -> Vec<[f64; 3]> {
        c.sections[0].toolpath.moves.iter().filter_map(|m| match m {
            Move::Linear { to, .. } | Move::Arc { to, .. } if (to[2] + 1.0).abs() < 1e-6 => Some(*to),
            _ => None,
        }).collect()
    };
    assert!(at_tip(&c0).iter().all(|q| (off(*q) - 0.5).abs() < 0.02), "ohne Verbindung nur auf der Fasenbahn");
    op.linking = Some(solidjak_cam::linking::Linking::standard(fase.diameter));
    let linked = NcProgram { operations: vec![op], ..plain };
    let c1 = linked.compute(&lib).unwrap();
    assert!(at_tip(&c1).iter().any(|q| off(*q) > 1.5), "mit Verbindung: Bogen von außen auf Fasenhöhe");
    assert!(c1.sections[0].toolpath.moves.windows(2).any(|w| matches!(w[1], Move::Arc { to, .. } if (to[2] + 1.0).abs() < 1e-6 && off(to) < 0.52) && matches!(w[0], Move::Linear { to, .. } | Move::Arc { to, .. } if off(to) > 0.6)), "Bogen endet auf der Bahn");
    // Die Spitze läuft auf top − w/tan45 − e = −1,0 (Rohteil oben 0).
    let tip = c1.sections[0].toolpath.moves.iter().filter_map(|m| if let Move::Linear { to, .. } = m { Some(to[2]) } else { None }).fold(f64::INFINITY, f64::min);
    assert!((tip + 1.0).abs() < 1e-6, "Fasenhöhe {tip}");
}

/// Vorbohrpositionen: Adaptives 2D taucht senkrecht ins vorgebohrte Loch (je Ebene) statt mit
/// der Helix; ohne Position wie bisher die Helix.
#[test]
fn adaptive_enters_at_a_predrill_position() {
    use solidjak_cam::program::Adaptive2DParams;
    let lib = ToolLibrary::standard(4150.0);
    let tool = lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && t.diameter == 10.0).unwrap();
    let params = Adaptive2DParams { open_sides: false,
        shape: Shape::Rect { min: [20.0, 10.0], max: [100.0, 70.0], corner_radius: 6.0 },
        top: None,
        depth: 6.0,
        stepdown: Some(3.0),
        stepover: Some(2.0),
        stock_to_leave: 0.5,
        ramp_angle: 2.0,
        climb: true,
        stock_contours: false,
        tolerance: 0.02,
        order_by_depth: false,
    };
    let run = |pre: Vec<[f64; 2]>| {
        let mut op = Operation::new("Adaptiv1", tool.number, OperationKind::Adaptive2D(params.clone()));
        let mut l = solidjak_cam::linking::Linking::standard(tool.diameter);
        l.predrill = pre;
        op.linking = Some(l);
        op.adapt_feed = false;
        let p = NcProgram { number: 1, name: "t".into(), comment: String::new(), machine: Machine::jak_mill(), setup: Setup::new("Setup1", [120.0, 80.0, 20.0]), operations: vec![op] };
        p.compute_with(&lib, None).unwrap()
    };
    let plunges = |c: &solidjak_cam::program::Computed, at: [f64; 2]| {
        let mv = &c.sections[0].toolpath.moves;
        mv.windows(2)
            .filter(|w| {
                let (Move::Linear { to: a, .. } | Move::Rapid(a) | Move::Arc { to: a, .. }) = w[0] else { return false };
                matches!(w[1], Move::Linear { to, .. } if (to[0] - at[0]).abs() < 0.2 && (to[1] - at[1]).abs() < 0.2 && (a[0] - to[0]).abs() < 1e-6 && (a[1] - to[1]).abs() < 1e-6 && to[2] < a[2] - 1.0 && [-3.0, -6.0].iter().any(|z: &f64| (to[2] - z).abs() < 1e-6))
            })
            .count()
    };
    let with = run(vec![[30.0, 20.0]]);
    assert_eq!(plunges(&with, [30.0, 20.0]), 2, "je Ebene (−3, −6) senkrecht am Vorbohrpunkt");
    let without = run(Vec::new());
    assert_eq!(plunges(&without, [30.0, 20.0]), 0, "ohne Vorbohrpunkt nicht dort");
    assert!(without.sections[0].toolpath.moves.iter().any(|m| matches!(m, Move::Arc { .. })), "ohne: Helix");
}

/// Ecken: Kugel Ø6 hinter einer Kugel Ø10 (Referenz). Rest bleibt nur in der Kehle unten am
/// Klotz (Rundung R5 der Referenz): Bahnen nur dort, nicht auf dem Klotz oben, nicht weit auf der
/// Platte, nicht höher als die Kehle; viel kürzer als Steil & Flach über alles. In der
/// Simulation ohne „Teil verletzt“.
#[test]
fn corner_finishes_only_where_the_reference_tool_left_rest() {
    use solidjak_cam::program::{Surface3DParams, SurfacePattern};
    use solidjak_cam::surface::TriMesh;
    let lib = ToolLibrary::standard(4150.0);
    let ball = |d: f64| lib.tools.iter().find(|t| t.kind == ToolKind::BallEndMill && t.diameter == d).unwrap().number;
    let (t6, t10) = (ball(6.0), ball(10.0));
    let mut tris = block([0.0, 0.0, -10.0], [60.0, 40.0, 0.0]);
    tris.extend(block([20.0, 10.0, 0.0], [40.0, 30.0, 8.0]));
    let mesh = TriMesh::new(tris);
    let mut su = Setup::new("S", [60.0, 40.0, 18.0]);
    su.stock = Stock { min: [0.0, 0.0, -10.0], max: [60.0, 40.0, 8.0] };
    (su.retract, su.clearance) = (13.0, 23.0);
    let params = |pattern: SurfacePattern, ref_tool: Option<u32>| Surface3DParams {
        pattern,
        top: None,
        bottom: None,
        stepover: Some(0.5),
        min_slope: 45.0,
        center: None,
        radius: None,
        tolerance: 0.01,
        stock_to_leave: 0.0,
        climb: true,
        crease: 20.0,
        steep_stepdown: None,
        shallow_parallel: false,
        avoid_flat: false,
        ref_tool,
        rest_min: 0.0,
        pencil_passes: 1,
    };
    let run = |pattern: SurfacePattern, ref_tool: Option<u32>| {
        let op = Operation::new("E1", t6, OperationKind::Surface3D(params(pattern, ref_tool)));
        let p = NcProgram { number: 1, name: "t".into(), comment: String::new(), machine: Machine::jak_mill(), setup: su.clone(), operations: vec![op] };
        p.compute_with(&lib, Some(&mesh)).map(|c| (p, c))
    };
    let cuts = |c: &solidjak_cam::program::Computed| -> Vec<[f64; 3]> { c.sections[0].toolpath.moves.iter().filter_map(|m| if let Move::Linear { to, .. } | Move::Arc { to, .. } = m { Some(*to) } else { None }).collect() };
    let length = |pts: &[[f64; 3]]| pts.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum::<f64>();
    let (p, corner) = run(SurfacePattern::Corner, Some(t10)).unwrap();
    let pts = cuts(&corner);
    assert!(pts.len() > 20, "Ecken fährt etwas: {}", pts.len());
    let off = |q: [f64; 3]| {
        let dx = (20.0 - q[0]).max(q[0] - 40.0).max(0.0);
        let dy = (10.0 - q[1]).max(q[1] - 30.0).max(0.0);
        dx.hypot(dy)
    };
    // Schnitt-Punkte (unter Rückzugshöhe): nahe am Klotz, nicht auf ihm, nicht über der Kehle.
    for q in pts.iter().filter(|q| q[2] < 8.5) {
        assert!(off(*q) > 2.9 && off(*q) < 9.0, "nur an der Kehle: {q:?} ({:.2})", off(*q));
        assert!(q[2] < 5.6, "nicht höher als der Rest: {q:?}");
    }
    let (_, all) = run(SurfacePattern::SteepShallow, None).unwrap();
    let (lc, la) = (length(&pts), length(&cuts(&all)));
    assert!(lc < 0.4 * la, "Ecken {lc:.0} mm, Steil & Flach {la:.0} mm");
    // Ohne Referenzwerkzeug: klare Meldung.
    let e = run(SurfacePattern::Corner, None).unwrap_err();
    assert!(e.contains("Referenzwerkzeug"), "{e}");
    // Simulation ohne Modellverletzung.
    let (nc, marks) = solidjak_cam::ncread::of_program(&p, &corner, &Default::default()).unwrap();
    let tl = Timeline::from_nc(&p.machine, &corner.sections, &nc, &marks, 0.5, 3_000_000).unwrap();
    let cut: Vec<SimCutter> = tl.sections.iter().map(SimCutter::of_part).collect();
    let mut z = ZMap::new(&p.setup.stock, 0.1, 2_000_000, Some(std::sync::Arc::new(mesh.clone())));
    let mut probs = Vec::new();
    z.run(&tl, &cut, 0, tl.steps.len(), &mut probs);
    assert!(probs.iter().all(|q| !q.what.contains("Teil")), "{:?}", probs.iter().map(|q| q.what).collect::<Vec<_>>());
}

/// Runder Zapfen (Wände schräg zum Raster): Ecken bleibt in der Kehle am Fuß – kein Rest „bis
/// oben“ an der Wand, nichts oben auf dem Zapfen.
#[test]
fn corner_on_a_round_boss_stays_in_the_fillet() {
    use solidjak_cam::program::{Surface3DParams, SurfacePattern};
    use solidjak_cam::surface::TriMesh;
    let lib = ToolLibrary::standard(4150.0);
    let ball = |d: f64| lib.tools.iter().find(|t| t.kind == ToolKind::BallEndMill && t.diameter == d).unwrap().number;
    let mut tris = block([0.0, 0.0, -10.0], [60.0, 40.0, 0.0]);
    let (c, rad, n) = ([30.0, 20.0], 10.0, 72);
    let at = |k: usize, z: f64| {
        let a = k as f64 / n as f64 * std::f64::consts::TAU;
        [c[0] + rad * a.cos(), c[1] + rad * a.sin(), z]
    };
    for k in 0..n {
        let (a0, a1, b0, b1) = (at(k, 0.0), at(k + 1, 0.0), at(k, 8.0), at(k + 1, 8.0));
        tris.push([a0, a1, b1]);
        tris.push([a0, b1, b0]);
        tris.push([[c[0], c[1], 8.0], b0, b1]);
    }
    let mesh = TriMesh::new(tris);
    let mut su = Setup::new("S", [60.0, 40.0, 18.0]);
    su.stock = Stock { min: [0.0, 0.0, -10.0], max: [60.0, 40.0, 8.0] };
    (su.retract, su.clearance) = (13.0, 23.0);
    let params = Surface3DParams {
        pattern: SurfacePattern::Corner,
        top: None,
        bottom: None,
        stepover: Some(0.5),
        min_slope: 45.0,
        center: None,
        radius: None,
        tolerance: 0.01,
        stock_to_leave: 0.0,
        climb: true,
        crease: 20.0,
        steep_stepdown: None,
        shallow_parallel: false,
        avoid_flat: false,
        ref_tool: Some(ball(10.0)),
        rest_min: 0.0,
        pencil_passes: 1,
    };
    let op = Operation::new("E1", ball(6.0), OperationKind::Surface3D(params));
    let p = NcProgram { number: 1, name: "t".into(), comment: String::new(), machine: Machine::jak_mill(), setup: su, operations: vec![op] };
    let t0 = std::time::Instant::now();
    let comp = p.compute_with(&lib, Some(&mesh)).unwrap();
    eprintln!("Ecken rund: {:.1} s", t0.elapsed().as_secs_f64());
    // 22: ohne senkrechtes Eintauchen (seit HSC-Kontur nur so hoch wie nötig verbindet, taucht
    // die Verbindungsprüfung über dem vollen Rohteil mit Vorschub ein – kein Schnitt an der Wand).
    let mvs = &comp.sections[0].toolpath.moves;
    let pts: Vec<[f64; 3]> = mvs
        .windows(2)
        .filter_map(|w| {
            let a = match w[0] {
                Move::Rapid(p) | Move::Linear { to: p, .. } | Move::Arc { to: p, .. } => p,
                _ => return None,
            };
            match w[1] {
                Move::Linear { to, .. } if (to[0] - a[0]).hypot(to[1] - a[1]) < 1e-9 => None,
                Move::Linear { to, .. } | Move::Arc { to, .. } => Some(to),
                _ => None,
            }
        })
        .filter(|q| q[2] < 8.5)
        .collect();
    assert!(pts.len() > 20, "Ecken fährt etwas: {}", pts.len());
    let rmin = pts.iter().map(|q| (q[0] - c[0]).hypot(q[1] - c[1])).fold(f64::INFINITY, f64::min);
    let rmax = pts.iter().map(|q| (q[0] - c[0]).hypot(q[1] - c[1])).fold(0.0, f64::max);
    let zmax = pts.iter().map(|q| q[2]).fold(f64::NEG_INFINITY, f64::max);
    // Stücke: wie oft der Fräser nach einem Schnitt im Eilgang wegfährt.
    let mv = &comp.sections[0].toolpath.moves;
    let pieces = mv.windows(2).filter(|w| !matches!(w[0], Move::Rapid(_)) && matches!(w[1], Move::Rapid(_))).count();
    eprintln!("r {rmin:.2} … {rmax:.2}, z bis {zmax:.2}, {pieces} Stücke");
    // Ohne Überbrücken waren es 110 Stücke; Lücken nur im Rest bis 2 Durchmesser werden
    // durchfahren. Die Z-Ebenen teilt Steil & Flach selbst (wo es flach wird).
    assert!(pieces <= 30, "{pieces} Stücke");
    // Werkzeugmitte (Ø6): an der Wand r 13, die Kehle des Ø10 reicht ~4,3 weit hinaus.
    assert!(rmin > 12.9, "nicht oben auf dem Zapfen: r {rmin:.2}");
    assert!(rmax < 13.0 + 4.3 + 3.0 + 1.0, "nicht weit hinaus: r {rmax:.2}");
    // Spitze: die Kehle des Ø10 endet an der Wand auf Z 5 – der Ø6 muss mit der Spitze nicht
    // höher als ~Z 2 (+ Rasterausgleich).
    assert!(zmax < 4.5, "nicht an der Wand hoch: Z {zmax:.2}");
}

/// Bahn bearbeiten an einer echten Kontur (2 Ebenen mit Helix): Ebene 1 löschen (Hinweis
/// senkrecht eintauchen), Einstieg verschieben, umkehren, kürzen. Post und Simulation lesen die
/// geänderte Bahn; die Änderungen ziehen mit, wenn der Nullpunkt wandert.
#[test]
fn path_edits_on_a_real_contour() {
    use solidjak_cam::edit::{PathEdit, pass_lines};
    let lib = ToolLibrary::standard(4150.0);
    let base = |edits: Vec<PathEdit>| {
        let mut ops = part_ops(&lib);
        ops.truncate(1);
        ops[0].edits = edits;
        ops[0].adapt_feed = false;
        program(ops)
    };
    let cuts = |c: &program::Computed| -> Vec<[f64; 3]> {
        c.sections[0].toolpath.moves.iter().filter_map(|m| match m {
            Move::Linear { to, .. } | Move::Arc { to, .. } => Some(*to),
            _ => None,
        }).collect()
    };
    let sim_ok = |p: &NcProgram, c: &program::Computed| {
        let (run, marks) = solidjak_cam::ncread::of_program(p, c, &Default::default()).unwrap();
        let tl = Timeline::from_nc(&p.machine, &c.sections, &run, &marks, 0.5, 3_000_000).unwrap();
        let cut: Vec<SimCutter> = tl.sections.iter().map(|s| SimCutter::of(&s.tool)).collect();
        let mut z = ZMap::new(&p.setup.stock, 0.25, 2_000_000, None);
        let mut probs = Vec::new();
        z.run(&tl, &cut, 0, tl.steps.len(), &mut probs);
        assert!(probs.is_empty(), "{:?}", probs.iter().map(|p| p.what).collect::<Vec<_>>());
    };
    let edit_notes = |c: &program::Computed| c.warnings.iter().filter(|w| w.contains("Bahn bearbeiten")).cloned().collect::<Vec<_>>();
    let c0 = base(vec![]).compute(&lib).unwrap();
    assert_eq!(pass_lines(&c0.sections[0].toolpath, true).len(), 2, "zwei Ebenen");

    // Ebene −1,5 löschen: nur noch unter −1,5, Hinweis aufs senkrechte Eintauchen, Bögen bleiben.
    let p = base(vec![PathEdit::DeletePass { at: [20.0, 25.0, -1.5] }]);
    let c = p.compute(&lib).unwrap();
    assert!(cuts(&c).iter().all(|q| q[2] < -1.5 + 1e-9), "{:?}", &cuts(&c)[..3]);
    assert!(edit_notes(&c).iter().any(|w| w.contains("senkrecht")), "{:?}", c.warnings);
    let g = &solidjak_cam::post::mach4::post(&p, &c, &Default::default())[0].content;
    assert!(g.contains("G3"), "unveränderte Ebene behält ihre Bögen");
    sim_ok(&p, &c);

    // Einstieg der Ebene −3 nach unten (X 20 Y 15): kein Hinweis, die Ebene −3 beginnt dort.
    let p = base(vec![PathEdit::MoveEntry { at: [20.0, 15.0, -3.0] }]);
    let c = p.compute(&lib).unwrap();
    assert!(edit_notes(&c).is_empty(), "{:?}", c.warnings);
    let first3 = cuts(&c).into_iter().find(|q| (q[2] + 3.0).abs() < 1e-6).unwrap();
    // 19: the level starts at the ramp's end now, the ring is cut there – the point on the
    // chord-sampled ring is a few µm off.
    assert!((first3[0] - 20.0).abs() < 5e-3 && (first3[1] - 15.0).abs() < 5e-3, "{first3:?}");
    sim_ok(&p, &c);

    // Umkehren: die Ebene −3 läuft im Uhrzeiger (Gegenlauf).
    let p = base(vec![PathEdit::Reverse { at: [20.0, 25.0, -3.0] }]);
    let c = p.compute(&lib).unwrap();
    assert!(edit_notes(&c).is_empty(), "{:?}", c.warnings);
    let lvl: Vec<[f64; 3]> = cuts(&c).into_iter().filter(|q| (q[2] + 3.0).abs() < 1e-6).collect();
    let area: f64 = lvl.windows(2).map(|w| w[0][0] * w[1][1] - w[1][0] * w[0][1]).sum::<f64>() / 2.0;
    assert!(area < -50.0, "im Uhrzeiger: {area}");
    sim_ok(&p, &c);

    // Kürzen: nur unterhalb Y 20 bleibt (Hinweis senkrecht).
    let half = Shape::Rect { min: [10.0, 10.0], max: [30.0, 20.0], corner_radius: 0.0 };
    let p = base(vec![PathEdit::Trim { shape: half.clone(), keep_inside: true }]);
    let c = p.compute(&lib).unwrap();
    assert!(cuts(&c).iter().all(|q| q[1] < 20.0 + 1e-3), "{:?}", cuts(&c).iter().find(|q| q[1] > 20.001));
    assert!(edit_notes(&c).iter().any(|w| w.contains("senkrecht")), "{:?}", c.warnings);
    sim_ok(&p, &c);

    // Nullpunkt wandert um X 5: die Änderung zieht mit, Ergebnis 5 mm weiter.
    let mut q = base(vec![PathEdit::Trim { shape: half, keep_inside: true }]);
    q.shift_work([5.0, 0.0, 0.0]);
    let cq = q.compute(&lib).unwrap();
    let (a, b) = (cuts(&c), cuts(&cq));
    assert_eq!(a.len(), b.len());
    assert!(a.iter().zip(&b).all(|(u, v)| (v[0] - u[0] - 5.0).abs() < 1e-6 && (v[1] - u[1]).abs() < 1e-6));
}

/// Bögen bei Adaptiv: mit Verbindung (Einfahren an) kommt jede Welle, wo im Geräumten Platz ist,
/// auf einem Bogen tangential herein und geht auf einem Bogen heraus; ohne Einfahren wie bisher.
/// Die Bögen liegen auf Ebenenhöhe, ihr Ende geht ohne Knick in die Welle über; Simulation ohne
/// Kollision im Eilgang.
#[test]
fn adaptive_waves_come_in_and_go_out_on_arcs() {
    use solidjak_cam::program::Adaptive2DParams;
    let lib = ToolLibrary::standard(4150.0);
    let tool = lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && t.diameter == 10.0).unwrap();
    let params = Adaptive2DParams { open_sides: false,
        shape: Shape::Rect { min: [20.0, 10.0], max: [100.0, 70.0], corner_radius: 6.0 },
        top: None,
        depth: 3.0,
        stepdown: None,
        stepover: Some(2.0),
        stock_to_leave: 0.0,
        ramp_angle: 2.0,
        climb: true,
        stock_contours: false,
        tolerance: 0.02,
        order_by_depth: false,
    };
    let run = |arcs: bool| {
        let mut op = Operation::new("Adaptiv1", tool.number, OperationKind::Adaptive2D(params.clone()));
        let mut l = solidjak_cam::linking::Linking::standard(tool.diameter);
        l.lead_in.on = arcs;
        l.lead_out.on = arcs;
        op.linking = Some(l);
        op.adapt_feed = false;
        let p = NcProgram { number: 1, name: "t".into(), comment: String::new(), machine: Machine::jak_mill(), setup: Setup::new("Setup1", [120.0, 80.0, 20.0]), operations: vec![op] };
        let c = p.compute_with(&lib, None).unwrap();
        (p, c)
    };
    // Bögen auf Ebenenhöhe (−3) außer der Helix (Mitte = Helixmitte, dort sinkt Z).
    type P3 = [f64; 3];
    let flat_arcs = |c: &solidjak_cam::program::Computed| -> Vec<(P3, P3, [f64; 2], bool, usize)> {
        let mv = &c.sections[0].toolpath.moves;
        let mut out = Vec::new();
        let mut at: P3 = [0.0; 3];
        for (i, m) in mv.iter().enumerate() {
            match *m {
                Move::Arc { to, center, clockwise, .. } => {
                    if (to[2] + 3.0).abs() < 1e-6 && (at[2] + 3.0).abs() < 1e-6 {
                        out.push((at, to, center, clockwise, i));
                    }
                    at = to;
                }
                Move::Rapid(p) | Move::Linear { to: p, .. } => at = p,
                Move::Drill { .. } => {}
            }
        }
        out
    };
    // 29: der neue Rechenkern verbindet die Wellen immer auf Bögen; die Zahl ohne Einfahren ist
    // darum nur noch zum Vergleich da.
    let (_, plain) = run(false);
    let (p, with) = run(true);
    let helix_like = flat_arcs(&plain).len();
    let arcs = flat_arcs(&with);
    assert!(arcs.len() >= 10, "Bögen an den Wellen: {} (ohne: {helix_like})", arcs.len());
    // Ein- und Ausfahrbögen (vor ihnen eine Gerade, nicht die Helix): Einfahren endet
    // tangential in der Welle, Ausfahren beginnt tangential am Ende der Welle.
    let mv = &with.sections[0].toolpath.moves;
    let tan = |c: [f64; 2], p: P3, cw: bool| {
        let r = [p[0] - c[0], p[1] - c[1]];
        if cw { [r[1], -r[0]] } else { [-r[1], r[0]] }
    };
    let cos = |a: [f64; 2], b: [f64; 2]| (a[0] * b[0] + a[1] * b[1]) / (a[0].hypot(a[1]) * b[0].hypot(b[1])).max(1e-12);
    let (mut ins, mut outs) = (0, 0);
    // 29: der Nachbar darf auch selbst ein Bogen sein.
    let end = |i: usize| match mv[i] {
        Move::Linear { to, .. } | Move::Arc { to, .. } | Move::Rapid(to) => to,
        Move::Drill { .. } => [0.0; 3],
    };
    for (a, b, c, cw, i) in &arcs {
        let din = match mv[i - 1] {
            Move::Arc { center, clockwise, .. } => tan(center, *a, clockwise),
            Move::Linear { .. } => [a[0] - end(i - 2)[0], a[1] - end(i - 2)[1]],
            _ => continue,
        };
        let out = match mv.get(i + 1) {
            Some(Move::Arc { center, clockwise, .. }) => tan(*center, *b, *clockwise),
            Some(Move::Linear { to, .. }) => [to[0] - b[0], to[1] - b[1]],
            _ => [0.0; 2],
        };
        let exit = din[0].hypot(din[1]) > 0.02 && cos(tan(*c, *a, *cw), din) > 0.95;
        let entry = out[0].hypot(out[1]) > 0.02 && cos(tan(*c, *b, *cw), out) > 0.95;
        assert!(exit || entry, "Bogen {i} weder tangential hinein noch heraus");
        ins += entry as usize;
        outs += exit as usize;
    }
    eprintln!("Bögen {} (ohne {helix_like}), hinein {ins}, heraus {outs}", arcs.len());
    assert!(ins >= 5 && outs >= 5, "Einfahrbögen {ins}, Ausfahrbögen {outs}");
    // Simulation: keine Kollision im Eilgang.
    let (run_nc, marks) = solidjak_cam::ncread::of_program(&p, &with, &Default::default()).unwrap();
    let tl = Timeline::from_nc(&p.machine, &with.sections, &run_nc, &marks, 0.5, 3_000_000).unwrap();
    let cut: Vec<SimCutter> = tl.sections.iter().map(|s| SimCutter::of(&s.tool)).collect();
    let mut z = ZMap::new(&p.setup.stock, 0.25, 2_000_000, None);
    let mut probs = Vec::new();
    z.run(&tl, &cut, 0, tl.steps.len(), &mut probs);
    assert!(probs.is_empty(), "{:?}", probs.iter().map(|p| p.what).collect::<Vec<_>>());
}


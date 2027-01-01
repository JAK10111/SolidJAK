//! Solid JAK 21: die Fehler aus der Analyse vom 13.12.2026 (JAKs Platte mit Zapfen und
//! Bohrungen, Tasche mit Insel …), nachgestellt und geprüft.

use solidjak_cam::linking::Linking;
use solidjak_cam::program::{Rough3DParams, Surface3DParams, SurfacePattern};
use solidjak_cam::stocksim::{SimCutter, Timeline, ZMap};
use solidjak_cam::surface::TriMesh;
use solidjak_cam::*;

type P3 = [f64; 3];

/// Ein Teil als Höhenfeld: über jedem Rasterquadrat (Kante `s`) eine waagrechte Fläche auf
/// `h(x, y)` (None: kein Teil), dazu die senkrechten Wände zwischen verschieden hohen
/// Nachbarn. Für Drop-Cutter und Simulation reicht das (Wände in Stufen von `s`).
pub fn height_mesh(h: &dyn Fn(f64, f64) -> Option<f64>, lo: [f64; 2], hi: [f64; 2], s: f64, bottom: f64) -> TriMesh {
    let nx = ((hi[0] - lo[0]) / s).round() as usize;
    let ny = ((hi[1] - lo[1]) / s).round() as usize;
    let cell = |i: isize, j: isize| -> f64 {
        if i < 0 || j < 0 || i >= nx as isize || j >= ny as isize {
            return bottom;
        }
        h(lo[0] + (i as f64 + 0.5) * s, lo[1] + (j as f64 + 0.5) * s).unwrap_or(bottom)
    };
    let mut t: Vec<[P3; 3]> = Vec::new();
    let quad = |t: &mut Vec<[P3; 3]>, a: P3, b: P3, c: P3, d: P3| {
        t.push([a, b, c]);
        t.push([a, c, d]);
    };
    for j in 0..ny as isize {
        for i in 0..nx as isize {
            let z = cell(i, j);
            let (x0, y0) = (lo[0] + i as f64 * s, lo[1] + j as f64 * s);
            let (x1, y1) = (x0 + s, y0 + s);
            if z > bottom {
                quad(&mut t, [x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]);
            }
            // Wände nach +X und +Y (und an den Rändern nach −X/−Y).
            let zx = cell(i + 1, j);
            if (zx - z).abs() > 1e-9 {
                let (a, b) = (z.min(zx), z.max(zx));
                quad(&mut t, [x1, y0, a], [x1, y1, a], [x1, y1, b], [x1, y0, b]);
            }
            let zy = cell(i, j + 1);
            if (zy - z).abs() > 1e-9 {
                let (a, b) = (z.min(zy), z.max(zy));
                quad(&mut t, [x0, y1, a], [x1, y1, a], [x1, y1, b], [x0, y1, b]);
            }
            if i == 0 && z > bottom {
                quad(&mut t, [x0, y0, bottom], [x0, y1, bottom], [x0, y1, z], [x0, y0, z]);
            }
            if j == 0 && z > bottom {
                quad(&mut t, [x0, y0, bottom], [x1, y0, bottom], [x1, y0, z], [x0, y0, z]);
            }
        }
    }
    TriMesh::new(t)
}

/// JAKs Platte (Analyse 13.12.): 80 × 50 × 10, Zapfen Ø24 × 10 mit Bohrung Ø8 durch, zwei
/// Durchgangslöcher Ø6,6; Rohteil +2 seitlich, +1 oben → Rohteil 84 × 54 × 21, Z 0 oben.
pub fn jak_plate() -> (TriMesh, Setup) {
    let h = |x: f64, y: f64| -> Option<f64> {
        let (px, py) = (x - 2.0, y - 2.0);
        if !(0.0..=80.0).contains(&px) || !(0.0..=50.0).contains(&py) {
            return None;
        }
        let r = |cx: f64, cy: f64| (px - cx).hypot(py - cy);
        if r(40.0, 25.0) < 4.0 || r(12.0, 25.0) < 3.3 || r(68.0, 25.0) < 3.3 {
            return None;
        }
        Some(if r(40.0, 25.0) <= 12.0 { -1.0 } else { -11.0 })
    };
    let mesh = height_mesh(&h, [0.0, 0.0], [84.0, 54.0], 0.25, -21.0);
    let su = Setup::new("Setup1", [84.0, 54.0, 21.0]);
    (mesh, su)
}

pub fn program(su: Setup, ops: Vec<Operation>) -> NcProgram {
    NcProgram { number: 1, name: "t".into(), comment: String::new(), machine: Machine::jak_mill(), setup: su, operations: ops }
}

/// Simuliert und gibt die Meldungen (Kollision im Eilgang, Teil verletzt …).
pub fn problems(p: &NcProgram, c: &program::Computed, mesh: &TriMesh) -> Vec<String> {
    let (run, marks) = solidjak_cam::ncread::of_program(p, c, &Default::default()).unwrap();
    let tl = Timeline::from_nc(&p.machine, &c.sections, &run, &marks, 0.5, 3_000_000).unwrap();
    let cut: Vec<SimCutter> = tl.sections.iter().map(|s| SimCutter::of(&s.tool)).collect();
    let mut z = ZMap::new(&p.setup.stock, 0.1, 4_000_000, Some(std::sync::Arc::new(mesh.clone())));
    let mut probs = Vec::new();
    z.run(&tl, &cut, 0, tl.steps.len(), &mut probs);
    probs.iter().map(|pr| format!("{} bei {:?}", pr.what, pr.p)).collect()
}

fn flat(lib: &ToolLibrary, d: f64) -> u32 {
    lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && (t.diameter - d).abs() < 1e-9).unwrap().number
}
fn ball(lib: &ToolLibrary, d: f64) -> u32 {
    lib.tools.iter().find(|t| t.kind == ToolKind::BallEndMill && (t.diameter - d).abs() < 1e-9).unwrap().number
}

fn adaptive(lib: &ToolLibrary, d: f64) -> Operation {
    let mut op = Operation::new(
        "Adaptiv",
        flat(lib, d),
        OperationKind::Rough3D(Rough3DParams { adaptive: true, top: None, bottom: None, stepdown: None, stepover: Some(d * 0.25), stock_radial: 0.3, stock_axial: 0.2, tolerance: 0.02, ramp_angle: 2.0, climb: true, fine_stepdown: None }),
    );
    op.linking = Some(Linking::standard(d));
    op
}

fn rapid_hits(p: &[String]) -> Vec<&String> {
    p.iter().filter(|s| s.contains("Eilgang")).collect()
}

/// A1: Adaptiv 3D mit Ø5 auf JAKs Platte – kein Eilgang ins Material (vorher 6×).
#[test]
fn adaptive_with_a_small_tool_never_rapids_into_stock() {
    let lib = ToolLibrary::standard(4150.0);
    let (mesh, su) = jak_plate();
    let p = program(su, vec![adaptive(&lib, 5.0)]);
    let c = p.compute_with(&lib, Some(&mesh)).unwrap();
    let probs = problems(&p, &c, &mesh);
    let hits = rapid_hits(&probs);
    assert!(hits.is_empty(), "{} Eilgang-Treffer, z. B. {:?}", hits.len(), hits.first());
    assert!(probs.is_empty(), "{:?}", probs.first());
}

/// R6: Steil & Flach mit Kugel Ø6 nach Adaptiv Ø10 – die Zapfenbohrung Ø8 hat Ø10 nie
/// geräumt; kein Eilgang hinein (vorher 159×).
#[test]
fn finishing_after_a_big_rougher_does_not_rapid_into_the_bore() {
    let lib = ToolLibrary::standard(4150.0);
    let (mesh, su) = jak_plate();
    let mut fin = Operation::new(
        "Steil & Flach",
        ball(&lib, 6.0),
        OperationKind::Surface3D(Surface3DParams {
            pattern: SurfacePattern::SteepShallow,
            top: None,
            bottom: None,
            stepover: None,
            min_slope: 0.0,
            center: None,
            radius: None,
            tolerance: 0.02,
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
    fin.linking = Some(Linking::standard(6.0));
    let p = program(su, vec![adaptive(&lib, 10.0), fin]);
    let c = p.compute_with(&lib, Some(&mesh)).unwrap();
    let probs = problems(&p, &c, &mesh);
    let hits = rapid_hits(&probs);
    assert!(hits.is_empty(), "{} Eilgang-Treffer, z. B. {:?}", hits.len(), hits.first());
}

/// A2/R1: Kontur und Fase nehmen die Seite vom Modell – Zapfen und Außenkante außen,
/// Löcher innen, auch an der Oberkante.
#[test]
fn the_side_of_a_chain_comes_from_the_model() {
    use solidjak_cam::open_sides::material_inside;
    let (mesh, _) = jak_plate();
    let circle = |x: f64, y: f64, d: f64| Shape::Circle { center: [x, y], diameter: d };
    // Zapfen: Unterkante (auf der Platte) und Oberkante.
    assert_eq!(material_inside(&circle(42.0, 27.0, 24.0), -11.0, &mesh), Some(true), "Zapfen unten");
    assert_eq!(material_inside(&circle(42.0, 27.0, 24.0), -1.0, &mesh), Some(true), "Zapfen oben");
    // Bohrung im Zapfen und Loch in der Platte: innen.
    assert_eq!(material_inside(&circle(42.0, 27.0, 8.0), -1.0, &mesh), Some(false), "Zapfenbohrung");
    assert_eq!(material_inside(&circle(14.0, 27.0, 6.6), -11.0, &mesh), Some(false), "Loch oben");
    assert_eq!(material_inside(&circle(14.0, 27.0, 6.6), -21.0, &mesh), Some(false), "Loch unten");
    // Außenkante der Platte unten und oben.
    let rect = Shape::Rect { min: [2.0, 2.0], max: [82.0, 52.0], corner_radius: 0.0 };
    assert_eq!(material_inside(&rect, -21.0, &mesh), Some(true), "Platte unten");
    assert_eq!(material_inside(&rect, -11.0, &mesh), Some(true), "Platte oben");
}

/// Tasche 60 × 34 × 6 in einem Block 84 × 54 × 20, darin eine runde Insel Ø14 (bis oben) und
/// eine eckige 10 × 14 (2 mm unter oben).
fn island_block() -> (TriMesh, Setup) {
    let h = |x: f64, y: f64| -> Option<f64> {
        let in_pocket = (12.0..=72.0).contains(&x) && (10.0..=44.0).contains(&y);
        if !in_pocket {
            return Some(0.0);
        }
        if (x - 30.0).hypot(y - 27.0) <= 7.0 {
            return Some(0.0);
        }
        if (50.0..=60.0).contains(&x) && (20.0..=34.0).contains(&y) {
            return Some(-2.0);
        }
        Some(-6.0)
    };
    let mesh = height_mesh(&h, [0.0, 0.0], [84.0, 54.0], 0.25, -20.0);
    let mut su = Setup::new("Setup1", [84.0, 54.0, 20.0]);
    su.stock.max[2] = 0.0;
    su.stock.min[2] = -20.0;
    (mesh, su)
}

/// A3: Die 2D-Tasche lässt Inseln stehen (vorher fräste sie sie weg) und räumt den Rest bis
/// auf den Boden.
#[test]
fn a_pocket_leaves_its_islands_standing() {
    use solidjak_cam::program::PocketParams;
    let lib = ToolLibrary::standard(4150.0);
    let (mesh, su) = island_block();
    let mut op = Operation::new(
        "Tasche",
        flat(&lib, 6.0),
        OperationKind::Pocket2D(PocketParams {
            shape: Shape::Rect { min: [12.0, 10.0], max: [72.0, 44.0], corner_radius: 0.0 },
            top: None,
            depth: 6.0,
            stepdown: Some(2.0),
            stepover: None,
            stock_to_leave: 0.0,
            ramp_angle: 2.0,
            open_sides: false,
        }),
    );
    op.more_shapes = vec![Shape::Circle { center: [30.0, 27.0], diameter: 14.0 }, Shape::Rect { min: [50.0, 20.0], max: [60.0, 34.0], corner_radius: 0.0 }];
    // Ohne Aufmaß: die Bahn hält genau Abstand zu den Inseln (Werkzeugmitte ≥ Radius).
    let p0 = program(su.clone(), vec![op.clone()]);
    let c0 = p0.compute_with(&lib, Some(&mesh)).unwrap();
    assert!(!c0.warnings.iter().any(|w| w.contains("Rest stehen")), "{:?}", c0.warnings);
    if let Ok(f) = std::env::var("DUMP") {
        let e = c0.sections[0].toolpath.expanded();
        let t: Vec<String> = e.moves.iter().map(|m| match m {
            solidjak_cam::toolpath::Move::Rapid(q) => format!("R {} {} {}", q[0], q[1], q[2]),
            solidjak_cam::toolpath::Move::Linear { to: q, .. } => format!("L {} {} {}", q[0], q[1], q[2]),
            solidjak_cam::toolpath::Move::Arc { to: q, center, clockwise, .. } => format!("A {} {} {} {} {} {}", q[0], q[1], q[2], center[0], center[1], *clockwise as u8),
            _ => String::new(),
        }).collect();
        std::fs::write(f, t.join("\n")).unwrap();
    }
    for mv in &c0.sections[0].toolpath.expanded().moves {
        let q = match mv {
            solidjak_cam::toolpath::Move::Rapid(q) => *q,
            solidjak_cam::toolpath::Move::Linear { to, .. } | solidjak_cam::toolpath::Move::Arc { to, .. } => *to,
            _ => continue,
        };
        if q[2] > -0.01 {
            continue;
        }
        assert!((q[0] - 30.0).hypot(q[1] - 27.0) >= 10.0 - 0.02, "zu nah an der runden Insel: {q:?}");
        let dx = (50.0 - q[0]).max(q[0] - 60.0).max(0.0);
        let dy = (20.0 - q[1]).max(q[1] - 34.0).max(0.0);
        // 22: über der Insel (Oberkante Z −2) wird geräumt, ab dort bleibt sie stehen.
        assert!(q[2] > -2.01 || dx.hypot(dy) >= 3.0 - 0.02, "zu nah an der eckigen Insel: {q:?}");
        assert!(q[0] >= 15.0 - 0.02 && q[0] <= 69.02 && q[1] >= 12.98 && q[1] <= 41.02, "an der Wand vorbei: {q:?}");
    }
    // Simulation (Modell in 0,25-mm-Stufen, daher 0,25 Aufmaß an den Wänden).
    let OperationKind::Pocket2D(pp) = &mut op.kind else { unreachable!() };
    pp.stock_to_leave = 0.25;
    let p = program(su.clone(), vec![op]);
    let c = p.compute_with(&lib, Some(&mesh)).unwrap();
    let probs = problems(&p, &c, &mesh);
    assert!(probs.is_empty(), "{:?}", probs.first());
    // Freigeräumt: Ecken (bis auf den Radius), zwischen den Inseln, am Rand.
    let (run, marks) = solidjak_cam::ncread::of_program(&p, &c, &Default::default()).unwrap();
    let tl = Timeline::from_nc(&p.machine, &c.sections, &run, &marks, 0.5, 3_000_000).unwrap();
    let cut: Vec<SimCutter> = tl.sections.iter().map(|s| SimCutter::of(&s.tool)).collect();
    let mut z = ZMap::new(&p.setup.stock, 0.1, 4_000_000, None);
    z.run(&tl, &cut, 0, tl.steps.len(), &mut Vec::new());
    for q in [[15.0, 13.0], [69.0, 41.0], [42.0, 27.0], [45.0, 12.0], [64.0, 27.0], [30.0, 40.0], [22.0, 27.0]] {
        let h = z.z_near(q[0], q[1]);
        assert!((h + 6.0).abs() < 0.05, "bei {q:?} steht noch {h} (soll −6)");
    }
    // Inseln stehen.
    assert!(z.z_near(30.0, 27.0).abs() < 0.05, "runde Insel weg");
    // 22: die eckige Insel reicht nur bis Z −2 – darüber wird geräumt (vorher blieb das stehen).
    assert!((z.z_near(55.0, 27.0) + 2.0).abs() < 0.05, "eckige Insel bis zu ihrer Oberkante Z −2: {}", z.z_near(55.0, 27.0));
}

/// A4: Fläche, die rundum offen ist (Plattenoberseite bis an den Rand) – alle Seiten werden
/// erweitert, damit am Rand keine dünne Wand stehen bleibt.
#[test]
fn open_on_all_sides_widens_all_sides() {
    use solidjak_cam::open_sides::{OpenSides, detect};
    let (mesh, _) = jak_plate();
    let rect = Shape::Rect { min: [2.0, 2.0], max: [82.0, 52.0], corner_radius: 0.0 };
    match detect(&rect, -11.0, &mesh, 5.0).unwrap() {
        OpenSides::Widened(w, n) => {
            assert_eq!(n, 4);
            let (lo, hi) = w.bounds().unwrap();
            assert!(lo[0] <= -2.99 && lo[1] <= -2.99 && hi[0] >= 86.99 && hi[1] >= 56.99, "{lo:?} {hi:?}");
        }
        o => panic!("{o:?}"),
    }
}

/// Höhe des Restmaterials nach der Simulation an Punkten.
pub fn heights_after(p: &NcProgram, c: &program::Computed, pts: &[[f64; 2]]) -> Vec<f32> {
    let (run, marks) = solidjak_cam::ncread::of_program(p, c, &Default::default()).unwrap();
    let tl = Timeline::from_nc(&p.machine, &c.sections, &run, &marks, 0.5, 3_000_000).unwrap();
    let cut: Vec<SimCutter> = tl.sections.iter().map(|s| SimCutter::of(&s.tool)).collect();
    let mut z = ZMap::new(&p.setup.stock, 0.1, 4_000_000, None);
    z.run(&tl, &cut, 0, tl.steps.len(), &mut Vec::new());
    pts.iter().map(|q| z.z_near(q[0], q[1])).collect()
}

#[test]
#[ignore]
fn probe_a6() {
    let lib = ToolLibrary::standard(4150.0);
    let (mesh, su) = jak_plate();
    for d in [5.0, 6.0, 10.0] {
        let p = program(su.clone(), vec![adaptive(&lib, d)]);
        let c = p.compute_with(&lib, Some(&mesh)).unwrap();
        let h = heights_after(&p, &c, &[[42.0, 27.0], [41.0, 27.0], [14.0, 27.0], [70.0, 27.0]]);
        let hh = heights_after(&p, &c, &[[37.6, 20.5], [46.7, 34.2], [38.0, 21.0], [47.0, 34.0]]);
        eprintln!("Ø{d}: Stellen am Zapfen {hh:?}");
        eprintln!("Ø{d}: Bohrung Mitte {} / 1 mm daneben {}, Löcher {} {}; warn {:?}", h[0], h[1], h[2], h[3], c.warnings);
    }
}

/// A6/B6: was Adaptiv nicht erreicht (Löcher Ø6,6 mit Ø5, die Bohrung Ø8 mit Ø10), wird
/// gemeldet – mit Lage – statt stillschweigend stehen zu bleiben.
#[test]
fn holes_left_standing_are_reported() {
    let lib = ToolLibrary::standard(4150.0);
    let (mesh, su) = jak_plate();
    let p = program(su.clone(), vec![adaptive(&lib, 10.0)]);
    let c = p.compute_with(&lib, Some(&mesh)).unwrap();
    let note = c.warnings.iter().find(|w| w.starts_with("Hinweis: ")).unwrap_or_else(|| panic!("{:?}", c.warnings));
    assert!(note.starts_with("Hinweis: 3 Loch"), "{note}");
    for at in ["X14.", "X42.", "X70."] {
        assert!(note.contains(at), "{at} fehlt: {note}");
    }
    let p = program(su, vec![adaptive(&lib, 5.0)]);
    let c = p.compute_with(&lib, Some(&mesh)).unwrap();
    let note = c.warnings.iter().find(|w| w.starts_with("Hinweis: ")).unwrap_or_else(|| panic!("{:?}", c.warnings));
    assert!(note.starts_with("Hinweis: 2 Loch") && !note.contains("X42."), "{note}");
    assert!(c.warnings.iter().any(|w| w.contains("zu eng für eine Rampe mit Ø5")), "{:?}", c.warnings);
}

/// R7: Schruppen auf einem Rohteil, das schon bearbeitet ist (wie Setup 2 „Aus vorherigem
/// Setup“) – fährt nur noch, wo Material ist, statt alles nochmal in der Luft.
#[test]
fn roughing_a_carried_stock_skips_what_is_gone() {
    let lib = ToolLibrary::standard(4150.0);
    let (mesh, su) = jak_plate();
    let p = program(su.clone(), vec![adaptive(&lib, 10.0)]);
    let c = p.compute_with(&lib, Some(&mesh)).unwrap();
    let (run, marks) = solidjak_cam::ncread::of_program(&p, &c, &Default::default()).unwrap();
    let tl = Timeline::from_nc(&p.machine, &c.sections, &run, &marks, 0.5, 3_000_000).unwrap();
    let cut: Vec<SimCutter> = tl.sections.iter().map(|s| SimCutter::of(&s.tool)).collect();
    let mut z = ZMap::new(&p.setup.stock, 0.4, 1_500_000, None);
    z.run(&tl, &cut, 0, tl.steps.len(), &mut Vec::new());
    let again = p.compute_from(&lib, Some(&mesh), Some(&z)).unwrap();
    let len = |c: &program::Computed| c.sections[0].toolpath.lengths([0.0, 0.0, 0.0]).1;
    let (full, rest) = (len(&c), len(&again));
    assert!(rest < 0.25 * full, "schon geräumt, trotzdem {rest:.0} von {full:.0} mm Schnitt");
    // Frisches Rohteil: wie vorher.
    let fresh = p.compute_from(&lib, Some(&mesh), None).unwrap();
    assert!((len(&fresh) - full).abs() < 1e-6);
}

/// R8: Rohteil unter der Backenoberkante → deutliche Warnung beim Rechnen.
#[test]
fn stock_below_the_jaws_is_warned() {
    use solidjak_cam::fixture::FixtureSetup;
    let lib = ToolLibrary::standard(4150.0);
    let (mesh, mut su) = jak_plate();
    // Backen 40 mm hoch, Rohteil 21 mm auf 0-mm-Blöcken → 19 mm unter der Oberkante.
    su.fixture = Some(FixtureSetup { blocks: Some(0.0), ..FixtureSetup::new("wabeco_40592") });
    let p = program(su.clone(), vec![adaptive(&lib, 10.0)]);
    let c = p.compute_with(&lib, Some(&mesh)).unwrap();
    assert!(c.warnings.iter().any(|w| w.contains("unter der Backenoberkante")), "{:?}", c.warnings);
    // Bündig (Blöcke 19 mm): keine solche Warnung.
    su.fixture = Some(FixtureSetup { blocks: Some(19.0), ..FixtureSetup::new("wabeco_40592") });
    let c = program(su, vec![adaptive(&lib, 10.0)]).compute_with(&lib, Some(&mesh)).unwrap();
    assert!(!c.warnings.iter().any(|w| w.contains("Backenoberkante")), "{:?}", c.warnings);
}

/// C2: Helix und Rampe hinein mit dem Rampenvorschub (Vorgabe: Eintauchvorschub), nicht mit
/// dem Schnittvorschub.
#[test]
fn ramps_run_at_the_ramp_feed() {
    let lib = ToolLibrary::standard(4150.0);
    // 29: eine geschlossene Tasche; an JAKs Platte kommt das neue Schruppen überall von der
    // Seite und braucht keine Rampe mehr.
    let su = Setup::new("S", [80.0, 60.0, 20.0]);
    let shape = Shape::Rect { min: [15.0, 15.0], max: [65.0, 45.0], corner_radius: 6.0 };
    let kind = solidjak_cam::program::Adaptive2DParams { open_sides: false, shape, top: None, depth: 6.0, stepdown: Some(6.0), stepover: Some(2.5), stock_to_leave: 0.0, ramp_angle: 2.0, climb: true, stock_contours: false, tolerance: 0.02, order_by_depth: false };
    let mut op = Operation::new("Adaptiv", flat(&lib, 10.0), OperationKind::Adaptive2D(kind));
    let p = program(su.clone(), vec![op.clone()]);
    let c = p.compute(&lib).unwrap();
    let t = lib.get(op.tool).unwrap().cutting_for(None).unwrap().clone();
    // 29: in der Luft geht es schneller; gemessen wird, wo wirklich geschnitten wird.
    let stock = su.stock;
    let downs = |c: &program::Computed| -> Vec<f64> {
        let mut rest = solidjak_cam::linking::Rest::new(&stock);
        solidjak_cam::load::measure(&c.sections[0].toolpath, &mut rest, &SimCutter::of(&c.sections[0].tool))
            .iter()
            .filter(|b| !b.rapid && b.to[2] < b.from[2] - 1e-6 && (b.to[0] - b.from[0]).hypot(b.to[1] - b.from[1]) > 1e-6 && b.volume > 0.02 * b.len())
            .map(|b| b.feed)
            .collect()
    };
    let d = downs(&c);
    assert!(!d.is_empty() && d.iter().all(|f| (f - t.plunge_feed).abs() < 1e-6), "Rampen mit {:?}, Eintauchvorschub {}", &d[..d.len().min(5)], t.plunge_feed);
    op.ramp_feed = Some(150.0);
    let c = program(su, vec![op]).compute(&lib).unwrap();
    let d2 = downs(&c);
    assert!(!d2.is_empty() && d2.iter().all(|f| (f - 150.0f64.min(t.feed)).abs() < 1e-6), "{:?}", d2.iter().filter(|f| (*f - 150.0).abs() > 1e-6).collect::<Vec<_>>());
}

/// JAK 14.12. („Sample Plate“): Platte mit runden Ecken, Oberseite aus dem Rohteilblock
/// räumen – an den runden Ecken blieb Rohteil stehen, weil die Sehnen des Radius als Wand
/// galten. Jetzt sind sie offen, und die Ecke wird eckig wie das Rohteil weitergeräumt.
#[test]
fn rounded_corners_of_an_open_face_are_open_too() {
    use solidjak_cam::open_sides::{OpenSides, detect};
    // Platte 80 × 50 (bei 2/2), Ecken R8, Oberseite Z −11; daneben nichts.
    let rr = 8.0;
    let inside = |x: f64, y: f64| {
        let (cx, cy) = (x.clamp(2.0 + rr, 82.0 - rr), y.clamp(2.0 + rr, 52.0 - rr));
        (2.0..=82.0).contains(&x) && (2.0..=52.0).contains(&y) && (x - cx).hypot(y - cy) <= rr
    };
    let h = |x: f64, y: f64| if inside(x, y) { Some(-11.0) } else { None };
    let mesh = height_mesh(&h, [0.0, 0.0], [84.0, 54.0], 0.25, -21.0);
    let face = Shape::Rect { min: [2.0, 2.0], max: [82.0, 52.0], corner_radius: rr };
    match detect(&face, -11.0, &mesh, 6.0).unwrap() {
        OpenSides::Widened(w, n) => {
            assert_eq!(n, 4, "4 Seiten, nicht die Sehnen der Radien");
            let o = w.outline().unwrap().polyline_step(0.2);
            for c in [[0.0, 0.0], [84.0, 0.0], [84.0, 54.0], [0.0, 54.0]] {
                assert!(o.contains(c), "Rohteilecke {c:?} nicht in der erweiterten Fläche");
            }
        }
        r => panic!("{r:?}"),
    }
}

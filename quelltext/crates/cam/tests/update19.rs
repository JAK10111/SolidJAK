//! Solid JAK 19 (JAK 06./07.12.2026): echte Bögen in freien Konturen, offene Taschenseiten,
//! kurze Rampe bei Haltestegen, Horizontal mit Helix/Rampe, Zeilennummern.

use solidjak_cam::geom2d::Seg;
use solidjak_cam::pick::contour_from_edge;
use solidjak_cam::program::ContourParams;
use solidjak_cam::*;

type P3 = [f64; 3];

fn mill6(lib: &ToolLibrary) -> u32 {
    lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && (t.diameter - 6.0).abs() < 1e-9).expect("Ø6").number
}

/// A coarse display edge on a circle (every `step_deg` degrees, as the display mesh gives it).
fn arc_edge(c: [f64; 2], r: f64, from_deg: f64, to_deg: f64, step_deg: f64, z: f64) -> Vec<P3> {
    let n = ((to_deg - from_deg).abs() / step_deg).ceil() as usize;
    (0..=n)
        .map(|i| {
            let a = (from_deg + (to_deg - from_deg) * i as f64 / n as f64).to_radians();
            [c[0] + r * a.cos(), c[1] + r * a.sin(), z]
        })
        .collect()
}

/// JAKs Halteplatte im Kleinen: 80 × 50, zwei Ecken R15, zwei Ecken R8, eine schräge Kante –
/// als grobe Anzeigekanten (Bögen alle 12°), Kanten unten bei Z −6.
fn plate_edges() -> Vec<Vec<P3>> {
    let z = -6.0;
    vec![
        vec![[15.0, 0.0, z], [72.0, 0.0, z]],
        arc_edge([72.0, 8.0], 8.0, -90.0, 0.0, 12.0, z),
        vec![[80.0, 8.0, z], [80.0, 42.0, z]],
        arc_edge([72.0, 42.0], 8.0, 0.0, 90.0, 12.0, z),
        vec![[72.0, 50.0, z], [15.0, 50.0, z]],
        arc_edge([15.0, 35.0], 15.0, 90.0, 180.0, 12.0, z),
        vec![[0.0, 35.0, z], [4.0, 15.0, z]],
        // Bogen von (4, 15) nach (15, 0) – Mitte so gewählt, dass beide Enden darauf liegen.
        {
            let (a, b): ([f64; 2], [f64; 2]) = ([4.0, 15.0], [15.0, 0.0]);
            // Mitte auf der Mittelsenkrechten mit Radius 15 (innen).
            let m = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
            let d = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
            let h = (15.0f64 * 15.0 - d * d / 4.0).sqrt();
            let u = [(b[0] - a[0]) / d, (b[1] - a[1]) / d];
            let c = [m[0] - u[1] * h, m[1] + u[0] * h];
            let fa = (a[1] - c[1]).atan2(a[0] - c[0]).to_degrees();
            let mut fb = (b[1] - c[1]).atan2(b[0] - c[0]).to_degrees();
            if fb < fa {
                fb += 360.0;
            }
            arc_edge(c, 15.0, fa, fb, 12.0, z)
        },
    ]
}

/// Die Radien kommen als echte Bögen heraus: der Versatz um den Fräserradius hat Bögen mit
/// R 8 + 3 und R 15 + 3 (auf 0,01 mm), und die Bahn besteht aus wenigen Stücken statt aus
/// vielen kurzen Geraden. Im G-Code stehen G2/G3 mit diesen Radien.
#[test]
fn picked_radii_become_true_arcs() {
    let picked = contour_from_edge(&plate_edges(), 0, [0.0, 0.0, 0.0]).expect("Kontur");
    assert!(matches!(picked.shape, Shape::Polygon { .. }), "{:?}", picked.shape.label());
    let path = picked.shape.offset(3.0).unwrap().expect("Versatz");
    let mut at = path.start;
    let mut radii = Vec::new();
    for s in &path.segs {
        if let Seg::Arc { center, .. } = *s {
            radii.push(((at[0] - center[0]).powi(2) + (at[1] - center[1]).powi(2)).sqrt());
        }
        at = s.to();
    }
    assert!(path.segs.len() <= 16, "{} Stücke: {:?}", path.segs.len(), path.segs);
    for want in [11.0, 18.0] {
        assert!(radii.iter().any(|r| (r - want).abs() < 0.01), "R{want} fehlt: {radii:?}");
    }

    // Ganze Bearbeitung bis zum G-Code.
    let lib = ToolLibrary::standard(4150.0);
    let op = Operation::new(
        "Kontur1",
        mill6(&lib),
        OperationKind::Contour2D(ContourParams {
            shape: picked.shape.clone(),
            side: Side::Outside,
            top: None,
            depth: 6.5,
            stepdown: Some(3.25),
            stock_to_leave: 0.0,
            ramp_angle: 2.0,
            climb: true,
            tabs: None,
            skip_narrow: false,
        }),
    );
    let p = NcProgram { number: 1, name: "t".into(), comment: String::new(), machine: Machine::jak_mill(), setup: Setup::new("S", [90.0, 60.0, 6.0]), operations: vec![op] };
    let c = p.compute(&lib).unwrap();
    let g = &post::mach4::post(&p, &c, &post::mach4::Mach4Options { line_numbers: false, ..Default::default() })[0].content;
    let mut arc_r = Vec::new();
    for l in g.lines().filter(|l| l.contains("G2") || l.contains("G3")) {
        let v = |k: char| l.split(' ').find(|w| w.starts_with(k)).and_then(|w| w[1..].parse::<f64>().ok()).unwrap_or(0.0);
        arc_r.push((v('I').powi(2) + v('J').powi(2)).sqrt());
    }
    for want in [11.0, 18.0] {
        assert!(arc_r.iter().any(|r| (r - want).abs() < 0.01), "G2/G3 mit R{want} fehlt: {arc_r:?}");
    }
    let lines = g.lines().filter(|l| l.starts_with("G1") || l.starts_with("X") || l.starts_with("Y")).count();
    assert!(lines < 80, "zu viele Geraden ({lines}):\n{g}");
}

/// XY-Weg der Schnittbewegungen (Bögen als Bogenlänge).
fn cut_length(tp: &Toolpath) -> f64 {
    let mut at: Option<P3> = None;
    let mut len = 0.0;
    for m in &tp.moves {
        let to = match *m {
            Move::Rapid(p) => p,
            Move::Linear { to, .. } => {
                if let Some(a) = at {
                    len += (to[0] - a[0]).hypot(to[1] - a[1]);
                }
                to
            }
            Move::Arc { to, center, clockwise, .. } => {
                if let Some(a) = at {
                    let r = (a[0] - center[0]).hypot(a[1] - center[1]);
                    let a0 = (a[1] - center[1]).atan2(a[0] - center[0]);
                    let mut a1 = (to[1] - center[1]).atan2(to[0] - center[0]);
                    if clockwise {
                        while a1 >= a0 - 1e-12 {
                            a1 -= std::f64::consts::TAU;
                        }
                    } else {
                        while a1 <= a0 + 1e-12 {
                            a1 += std::f64::consts::TAU;
                        }
                    }
                    len += r * (a1 - a0).abs();
                }
                to
            }
            _ => continue,
        };
        at = Some(to);
    }
    len
}

/// Punkt 3 (JAK 05.12.: Kontur mit Haltestegen, 1 h Simulation): jede Ebene fährt die Rampe
/// nur so lang, wie der Rampenwinkel verlangt, und dann eine Runde – nicht mehr eine ganze
/// Rampenrunde und eine Runde. Platte 100 × 50, 6 mm tief, Zustellung 1 mm, 2°, 4 Stege:
/// Weg ≈ 6 × (Runde + 28,6 mm Rampe) statt ≈ 12 Runden. Die Simulation fräst ohne Kollision,
/// die Stege bleiben stehen, sonst ist die Kontur ganz durch; die Ebenen ohne Stege genauso
/// (ohne Haltestege und mit Ein-/Ausfahren).
#[test]
fn contour_levels_ramp_only_as_long_as_needed() {
    use solidjak_cam::program::Tabs;
    use solidjak_cam::stocksim::{SimCutter, Timeline, ZMap};
    let lib = ToolLibrary::standard(4150.0);
    let part = Shape::Rect { min: [10.0, 10.0], max: [110.0, 60.0], corner_radius: 0.0 };
    let lap = part.offset(3.0).unwrap().unwrap().length();
    let ramp = 1.0 / 2f64.to_radians().tan();
    for (tabs, linking) in [(true, false), (false, false), (false, true)] {
        let mut op = Operation::new(
            "Kontur1",
            mill6(&lib),
            OperationKind::Contour2D(ContourParams {
                shape: part.clone(),
                side: Side::Outside,
                top: None,
                depth: 6.0,
                stepdown: Some(1.0),
                stock_to_leave: 0.0,
                ramp_angle: 2.0,
                climb: true,
                tabs: tabs.then(|| Tabs { width: 5.0, height: 2.0, spacing: 100.0, triangular: false, points: Vec::new() }),
                skip_narrow: false,
            }),
        );
        if linking {
            // Vorgabe mit Ein-/Ausfahrbogen: im vollen Rohteil sind die Bögen nicht frei, die
            // Ebenen kommen über die Rampe, am Ende auf der Bahn hinaus.
            op.linking = Some(solidjak_cam::linking::Linking::standard(6.0));
        } else {
            op.linking = None;
        }
        let p = NcProgram { number: 1, name: "t".into(), comment: String::new(), machine: Machine::jak_mill(), setup: Setup::new("S", [120.0, 70.0, 6.0]), operations: vec![op] };
        let c = p.compute(&lib).unwrap_or_else(|e| panic!("{e}"));
        let tp = &c.sections[0].toolpath;
        let len = cut_length(tp);
        let what = format!("Stege {tabs}, Verbindung {linking}");
        // Mit Verbindung geht es am Ende noch bis zum Bahnanfang weiter (dort ist das Ausfahren).
        let back = if linking { lap } else { 0.0 };
        assert!(len < 6.0 * (lap + ramp + 12.0) + back + 20.0, "{what}: {len:.0} mm Weg, Runde {lap:.0}");
        assert!(len > 6.0 * lap, "{what}: {len:.0}");

        let (run, marks) = solidjak_cam::ncread::of_program(&p, &c, &Default::default()).unwrap();
        let tl = Timeline::from_nc(&p.machine, &c.sections, &run, &marks, 0.5, 3_000_000).unwrap();
        let cut: Vec<SimCutter> = tl.sections.iter().map(|s| SimCutter::of(&s.tool)).collect();
        let mut z = ZMap::new(&p.setup.stock, 0.25, 2_000_000, None);
        let mut probs = Vec::new();
        z.run(&tl, &cut, 0, tl.steps.len(), &mut probs);
        assert!(probs.is_empty(), "{what}: {:?}", probs.iter().map(|p| p.what).collect::<Vec<_>>());
        // Auf der Bahn: ganz durch, außer auf den Stegen (Oberkante −4); das Teil unberührt.
        let ring = part.offset(3.0).unwrap().unwrap().polyline_step(0.5);
        let zs: Vec<f32> = ring.pts.iter().map(|q| z.z_near(q[0], q[1])).collect();
        let high = zs.iter().filter(|&&h| h > -5.9).count();
        if tabs {
            assert!(zs.iter().all(|&h| h < -3.9), "{what}: Steg zu hoch");
            assert!(high > 0 && high < zs.len() / 10, "{what}: {high} von {} hoch", zs.len());
        } else {
            assert_eq!(high, 0, "{what}: nicht überall durch");
        }
        assert!(z.z_near(60.0, 35.0) > -0.01, "{what}: Teil angefressen");
    }
}

/// Die 12 Dreiecke eines Quaders (außen gegen den Uhrzeiger).
fn cuboid(lo: P3, hi: P3) -> Vec<[P3; 3]> {
    let c = |i: usize| [if i & 1 == 0 { lo[0] } else { hi[0] }, if i & 2 == 0 { lo[1] } else { hi[1] }, if i & 4 == 0 { lo[2] } else { hi[2] }];
    let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
    quads.iter().flat_map(|q| [[c(q[0]), c(q[1]), c(q[2])], [c(q[0]), c(q[2]), c(q[3])]]).collect()
}

/// Punkt 1 (JAK 07.12.: Flacheisen mit Absatz): Flacheisen 100 × 30 × 10, am Ende ein Absatz
/// 30 mm lang, 5 mm tief. Angeklickt wird nur der Absatzboden (Rechteck 70…100 × 0…30 auf
/// Z −5). Mit „Offene Seiten erkennen“ findet Solid JAK die 3 offenen Seiten, räumt den ganzen
/// Absatz bis in die Ecken (2D-Tasche und Adaptiv 2D) und lässt das hohe Teil in Ruhe. Ohne
/// bleibt wie vorher an den offenen Kanten ein Rand stehen.
#[test]
fn open_sides_clear_the_whole_step() {
    use solidjak_cam::program::{Adaptive2DParams, PocketParams};
    use solidjak_cam::stocksim::{SimCutter, Timeline, ZMap};
    use solidjak_cam::surface::TriMesh;
    let lib = ToolLibrary::standard(4150.0);
    let mut tris = cuboid([0.0, 0.0, -10.0], [70.0, 30.0, 0.0]);
    tris.extend(cuboid([70.0, 0.0, -10.0], [100.0, 30.0, -5.0]));
    let mesh = TriMesh::new(tris);
    let floor_face = Shape::Polygon { points: vec![[70.0, 0.0], [100.0, 0.0], [100.0, 30.0], [70.0, 30.0]] };
    for adaptive in [false, true] {
        for open in [true, false] {
            let kind = if adaptive {
                OperationKind::Adaptive2D(Adaptive2DParams {
                    shape: floor_face.clone(),
                    top: None,
                    depth: 5.0,
                    stepdown: Some(2.5),
                    stepover: None,
                    stock_to_leave: 0.0,
                    ramp_angle: 2.0,
                    climb: true,
                    stock_contours: false,
                    tolerance: 0.1,
                    order_by_depth: false,
                    open_sides: open,
                })
            } else {
                OperationKind::Pocket2D(PocketParams { shape: floor_face.clone(), top: None, depth: 5.0, stepdown: Some(2.5), stepover: None, stock_to_leave: 0.0, ramp_angle: 2.0, open_sides: open })
            };
            let p = NcProgram { number: 1, name: "t".into(), comment: String::new(), machine: Machine::jak_mill(), setup: Setup::new("S", [100.0, 30.0, 10.0]), operations: vec![Operation::new("Absatz", mill6(&lib), kind)] };
            let what = format!("adaptiv {adaptive}, offen {open}");
            let c = p.compute_with(&lib, Some(&mesh)).unwrap_or_else(|e| panic!("{what}: {e}"));
            if open {
                assert!(c.warnings.iter().any(|w| w.contains("Offene Seiten erkannt: 3 Seite")), "{what}: {:?}", c.warnings);
            }
            let (run, marks) = solidjak_cam::ncread::of_program(&p, &c, &Default::default()).unwrap();
            let tl = Timeline::from_nc(&p.machine, &c.sections, &run, &marks, 0.5, 3_000_000).unwrap();
            let cut: Vec<SimCutter> = tl.sections.iter().map(|s| SimCutter::of(&s.tool)).collect();
            let mut z = ZMap::new(&p.setup.stock, 0.25, 2_000_000, None);
            let mut probs = Vec::new();
            z.run(&tl, &cut, 0, tl.steps.len(), &mut probs);
            assert!(probs.is_empty(), "{what}: {:?}", probs.iter().map(|p| p.what).collect::<Vec<_>>());
            // Hohes Teil unberührt (bis an die Wand), nirgends unter den Absatzboden.
            for y in [0.2, 15.0, 29.8] {
                for x in [1.0, 35.0, 69.8] {
                    assert!(z.z_near(x, y) > -0.01, "{what}: Teil angefressen bei X {x} Y {y}: {}", z.z_near(x, y));
                }
            }
            let mut left = Vec::new();
            for j in 0..=60 {
                for i in 0..=60 {
                    let (x, y) = (70.2 + 29.6 * i as f64 / 60.0, 0.2 + 29.6 * j as f64 / 60.0);
                    let h = z.z_near(x, y);
                    assert!(h > -5.01, "{what}: zu tief bei X {x:.1} Y {y:.1}: {h}");
                    if h > -4.99 {
                        left.push((x, y));
                    }
                }
            }
            if open {
                assert!(left.is_empty(), "{what}: Material bleibt stehen, z. B. {:?} ({} Stellen)", left.first(), left.len());
            } else {
                assert!(!left.is_empty(), "{what}: ohne Erkennung bleibt an den Kanten etwas stehen");
            }
        }
    }
}

/// Punkt 4 (JAK 06.12.: Horizontal, 1 Durchgang, taucht bis nach unten ein): Horizontal fährt
/// nicht mehr senkrecht ein, sondern mit der Rampe entlang des Rings – von 0,5 mm über dem
/// Material. Steht über der Fläche noch Material (nichts geschruppt), kommt ein „Achtung“ mit
/// der Höhe. Nach einer Tasche, die den Absatz schon geräumt hat: kein Hinweis, die Rampe
/// beginnt knapp über der Fläche.
#[test]
fn horizontal_ramps_in_and_warns_about_material_above() {
    use solidjak_cam::program::{Flat3DParams, PocketParams};
    use solidjak_cam::surface::TriMesh;
    let lib = ToolLibrary::standard(4150.0);
    let mut tris = cuboid([0.0, 0.0, -10.0], [70.0, 30.0, 0.0]);
    tris.extend(cuboid([70.0, 0.0, -10.0], [100.0, 30.0, -5.0]));
    let mesh = TriMesh::new(tris);
    let horizontal = Operation::new(
        "Horizontal1",
        mill6(&lib),
        OperationKind::Flat3D(Flat3DParams { top: None, bottom: Some(-5.0), stepover: None, tolerance: 0.02, stock_radial: 0.0, stock_axial: 0.0, horizontal: true, passes: 1, pass_step: 0.5 }),
    );
    let pocket = Operation::new(
        "Absatz",
        mill6(&lib),
        OperationKind::Pocket2D(PocketParams { shape: Shape::Polygon { points: vec![[70.0, 0.0], [100.0, 0.0], [100.0, 30.0], [70.0, 30.0]] }, top: None, depth: 5.0, stepdown: Some(2.5), stepover: None, stock_to_leave: 0.0, ramp_angle: 2.0, open_sides: true }),
    );
    for roughed in [false, true] {
        let ops = if roughed { vec![pocket.clone(), horizontal.clone()] } else { vec![horizontal.clone()] };
        let p = NcProgram { number: 1, name: "t".into(), comment: String::new(), machine: Machine::jak_mill(), setup: Setup::new("S", [100.0, 30.0, 10.0]), operations: ops };
        let c = p.compute_with(&lib, Some(&mesh)).unwrap_or_else(|e| panic!("{e}"));
        let warn: Vec<&String> = c.warnings.iter().filter(|w| w.starts_with("Horizontal1: Achtung")).collect();
        let tp = &c.sections.last().unwrap().toolpath;
        // Nirgends senkrecht mit Vorschub nach unten.
        let mut at: Option<P3> = None;
        let mut feed_top = f64::NEG_INFINITY;
        for m in &tp.moves {
            let to = match *m {
                Move::Rapid(q) => q,
                Move::Linear { to, .. } | Move::Arc { to, .. } => {
                    if let Some(a) = at {
                        let xy = (to[0] - a[0]).hypot(to[1] - a[1]);
                        assert!(!(xy < 1e-6 && to[2] < a[2] - 0.01), "senkrecht ein: {a:?} → {to:?}");
                        // Über dem Absatz (X > 76, weg von der Oberseite): wie hoch mit Vorschub.
                        if to[0] > 76.0 {
                            feed_top = feed_top.max(to[2]);
                        }
                    }
                    to
                }
                _ => continue,
            };
            at = Some(to);
        }
        if roughed {
            assert!(warn.is_empty(), "{warn:?}");
            assert!(feed_top <= -5.0 + 0.5 + 1e-6, "Rampe beginnt knapp über der Fläche: {feed_top}");
        } else {
            assert_eq!(warn.len(), 1, "{:?}", c.warnings);
            assert!(warn[0].contains("bis zu 5,0 mm"), "{}", warn[0]);
            assert!(feed_top > -0.01, "Rampe beginnt über dem Material: {feed_top}");
        }
    }
}
/// Punkt 1, im App-Test gefunden: ein Rechteck (Taschenauswahl) beginnt mitten auf einer Seite –
/// das sind zwei Stücke, aber eine Seite: 3 offene Seiten, nicht 4. Die Wand bleibt bei X 70.
#[test]
fn open_sides_counts_sides_not_pieces() {
    use solidjak_cam::open_sides::{OpenSides, detect};
    use solidjak_cam::surface::TriMesh;
    let mut tris = cuboid([0.0, 0.0, -10.0], [70.0, 30.0, 0.0]);
    tris.extend(cuboid([70.0, 0.0, -10.0], [100.0, 30.0, -5.0]));
    let mesh = TriMesh::new(tris);
    let r = Shape::Rect { min: [70.0, 0.0], max: [100.0, 30.0], corner_radius: 0.0 };
    match detect(&r, -5.0, &mesh, 4.0).unwrap() {
        OpenSides::Widened(Shape::Polygon { points }, 3) => {
            assert_eq!(points.len(), 4, "{points:?}");
            assert!(points.iter().all(|q| q[0] >= 70.0 - 1e-9), "Wand bleibt: {points:?}");
            assert!(points.iter().any(|q| (q[0] - 104.0).abs() < 1e-9 && (q[1] + 4.0).abs() < 1e-9), "{points:?}");
        }
        o => panic!("{o:?}"),
    }
}

//! Solid JAK 7: 3D strategies on a test part – base 60 × 40 × 10 with a boss 20 × 20 × 5 on top,
//! in a stock 70 × 50 × 17 (2 mm over the boss). Nothing may cut into the model.

use solidjak_cam::kinematics::sample;
use solidjak_cam::program::{Flat3DParams, Parallel3DParams, Rough3DParams};
use solidjak_cam::surface::{Cutter, TriMesh};
use solidjak_cam::*;

type P3 = [f64; 3];

fn block(lo: P3, hi: P3) -> Vec<[P3; 3]> {
    let p = |i: usize| [if i & 1 == 0 { lo[0] } else { hi[0] }, if i & 2 == 0 { lo[1] } else { hi[1] }, if i & 4 == 0 { lo[2] } else { hi[2] }];
    let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]];
    quads.iter().flat_map(|q| [[p(q[0]), p(q[1]), p(q[2])], [p(q[0]), p(q[2]), p(q[3])]]).collect()
}

fn part() -> TriMesh {
    let mut t = block([5.0, 5.0, -17.0], [65.0, 45.0, -7.0]);
    t.extend(block([25.0, 15.0, -7.0], [45.0, 35.0, -2.0]));
    TriMesh::new(t)
}

fn program(op: Operation) -> NcProgram {
    NcProgram { number: 3001, name: "Test 3D".into(), comment: String::new(), machine: Machine::jak_mill(), setup: Setup::new("Setup1", [70.0, 50.0, 17.0]), operations: vec![op] }
}

fn tool(lib: &ToolLibrary, kind: ToolKind, d: f64) -> &Tool {
    lib.tools.iter().find(|t| t.kind == kind && t.diameter == d).unwrap()
}

/// Every point along the toolpath stays on or above the model plus `leave` (within `tol`; at
/// vertical walls the check allows 0,01 mm sideways, where Z is not defined well).
fn no_gouge(tp: &Toolpath, mesh: &TriMesh, c: Cutter, leave: f64, tol: f64) -> usize {
    let pts = sample(tp, [0.0, 0.0, 20.0], 0.25, 5_000_000).unwrap();
    let c = Cutter::new(c.radius - 0.01, (c.corner - 0.01).max(0.0));
    let tol = tol + 0.01;
    let mut n = 0;
    for (p, _) in &pts {
        if let Some(z) = mesh.drop(c.grown(leave), p[0], p[1]) {
            let need = z + leave;
            assert!(p[2] >= need - tol, "Werkzeug im Modell bei {p:?}: braucht ≥ {need}");
            n += 1;
        }
    }
    n
}

#[test]
fn rough_3d_clears_in_levels_without_gouging() {
    let lib = ToolLibrary::standard(4150.0);
    let t = tool(&lib, ToolKind::FlatEndMill, 6.0);
    let mesh = part();
    for adaptive in [true, false] {
        let p = program(Operation::new(
            "Schruppen",
            t.number,
            OperationKind::Rough3D(Rough3DParams {
                adaptive,
                top: None,
                bottom: None,
                stepdown: Some(2.0),
                stepover: Some(if adaptive { 1.5 } else { 2.4 }),
                stock_radial: 0.3,
                stock_axial: 0.2,
                tolerance: 0.02,
                ramp_angle: 2.0,
                climb: true,
                fine_stepdown: None,
            }),
        ));
        let c = p.compute_with(&lib, Some(&mesh)).unwrap_or_else(|e| panic!("{e}"));
        let tp = &c.sections[0].toolpath;
        let touched = no_gouge(tp, &mesh, Cutter::new(3.0, 0.0), 0.2, 1e-6);
        assert!(touched > 100);
        // Down to the model's bottom around the part, and on the flats with the axial stock.
        let zs: Vec<f64> = tp.moves.iter().filter_map(|m| if let Move::Linear { to, .. } = m { Some(to[2]) } else { None }).collect();
        assert!(zs.iter().any(|z| (z + 17.0).abs() < 1e-9), "bis zur Modellunterkante");
        assert!(zs.iter().any(|z| (z + 6.8).abs() < 1e-9), "auf der Fläche Z −7 + 0,2");
        assert!(zs.iter().any(|z| (z + 1.8).abs() < 1e-9), "auf dem Absatz Z −2 + 0,2");
        // Never straight down into material: every descent at feed is a helix or a ramp. 29: am
        // mitgefrästen Rohteil nachgemessen (senkrecht hinunter nur, wo nichts ist).
        let mut rest = linking::Rest::new(&p.setup.stock);
        for b in load::measure(tp, &mut rest, &stocksim::SimCutter::of(&c.sections[0].tool)) {
            let horiz = (b.to[0] - b.from[0]).hypot(b.to[1] - b.from[1]);
            assert!(b.rapid || horiz > 1e-9 || b.to[2] >= b.from[2] || b.volume < 0.05 * 28.3 * b.len(), "senkrecht eingetaucht bei {:?}", b.to);
        }
    }
    // Without the model: clear error.
    let e = program(Operation::new(
        "S",
        t.number,
        OperationKind::Rough3D(Rough3DParams { adaptive: true, top: None, bottom: None, stepdown: None, stepover: None, stock_radial: 0.0, stock_axial: 0.0, tolerance: 0.02, ramp_angle: 2.0, climb: true, fine_stepdown: None }),
    ))
    .compute(&lib)
    .unwrap_err();
    assert!(e.contains("Modell"), "{e}");
}

#[test]
fn parallel_rides_on_the_model() {
    let lib = ToolLibrary::standard(4150.0);
    let t = tool(&lib, ToolKind::BallEndMill, 6.0);
    let mesh = part();
    let p = program(Operation::new(
        "Parallel",
        t.number,
        OperationKind::Parallel3D(Parallel3DParams { top: None, bottom: None, stepover: Some(1.0), angle: 0.0, tolerance: 0.01, both_ways: true, silhouette: false, stock_to_leave: 0.0, skip_flat: false }),
    ));
    let c = p.compute_with(&lib, Some(&mesh)).unwrap_or_else(|e| panic!("{e}"));
    let tp = &c.sections[0].toolpath;
    let n = no_gouge(tp, &mesh, Cutter::new(3.0, 3.0), 0.0, 0.01);
    assert!(n > 1000);
    // The top of the boss is reached (tip at −2).
    assert!(tp.moves.iter().any(|m| matches!(m, Move::Linear { to, .. } if (to[2] + 2.0).abs() < 1e-6)));
}

#[test]
fn flat_finds_the_floors() {
    let lib = ToolLibrary::standard(4150.0);
    let t = tool(&lib, ToolKind::FlatEndMill, 6.0);
    let mesh = part();
    let mut p = program(Operation::new(
        "Flach",
        t.number,
        OperationKind::Flat3D(Flat3DParams { top: None, bottom: None, stepover: Some(2.0), tolerance: 0.01, stock_radial: 0.0, stock_axial: 0.0, horizontal: false, passes: 1, pass_step: 0.5 }),
    ));
    // Nur der Weg; das Teilen für den Vorschub in der Luft prüft update29.rs.
    p.operations[0].adapt_feed = false;
    let c = p.compute_with(&lib, Some(&mesh)).unwrap_or_else(|e| panic!("{e}"));
    let tp = &c.sections[0].toolpath;
    no_gouge(tp, &mesh, Cutter::new(3.0, 0.0), 0.0, 1e-6);
    let mut zs: Vec<f64> = tp.moves.iter().filter_map(|m| if let Move::Linear { to, .. } = m { Some((to[2] * 1000.0).round() / 1000.0) } else { None }).collect();
    zs.sort_by(|a, b| a.total_cmp(b));
    zs.dedup();
    // Only the two floors (plus the descents' end points, which are the same).
    assert!(zs.iter().all(|z| [-7.0, -2.0].contains(z)), "{zs:?}");
}

/// 7: Schruppen, dann Simulation mit Abtrag: das Rohteil steht danach mit dem Aufmaß um das
/// Teil, nichts ist verletzt, keine Kollision im Eilgang.
#[test]
fn rough_then_simulate_leaves_the_stock_to_leave() {
    use solidjak_cam::stocksim::{SimCutter, Timeline, ZMap};
    let lib = ToolLibrary::standard(4150.0);
    let t = tool(&lib, ToolKind::FlatEndMill, 6.0);
    let mesh = part();
    let p = program(Operation::new(
        "Schruppen",
        t.number,
        OperationKind::Rough3D(Rough3DParams {
            adaptive: true,
            top: None,
            bottom: None,
            stepdown: Some(2.0),
            stepover: Some(1.5),
            stock_radial: 0.3,
            stock_axial: 0.2,
            tolerance: 0.02,
            ramp_angle: 2.0,
            climb: true, fine_stepdown: None
        }),
    ));
    let c = p.compute_with(&lib, Some(&mesh)).unwrap();
    let tl = Timeline::build(&p.machine, &c.sections, p.setup.clearance, 0.5, 2_000_000).unwrap();
    let mut z = ZMap::new(&p.setup.stock, 0.25, 200_000, Some(std::sync::Arc::new(mesh.clone())));
    let mut probs = Vec::new();
    z.run(&tl, &[SimCutter::of(t)], 0, tl.steps.len() - 1, &mut probs);
    assert!(probs.is_empty(), "{probs:?}");
    let at = |x: f64, y: f64| z.z_near(x, y) as f64;
    // On the base, away from walls: axial stock 0,2 (plus at most the grid's half cell of cusp).
    let base = at(15.0, 25.0);
    assert!(base >= -6.8 - 1e-3 && base < -6.8 + 0.35, "Grundfläche {base}");
    // Boss top: −2 + 0,2.
    let boss = at(35.0, 25.0);
    assert!(boss >= -1.8 - 1e-3 && boss < -1.8 + 0.35, "Absatz {boss}");
    // Beside the part down to the bottom of the stock.
    assert!(at(1.0, 25.0) <= -16.99, "neben dem Teil {}", at(1.0, 25.0));
    assert!(z.removed_cm3() > 20.0);
}

/// 7: Parallel mit Kugelfräser in einer Kugelmulde, dann Simulation mit Abtrag: das Teil wird
/// nirgends verletzt (auch nicht an den steilen Wänden der Mulde).
#[test]
fn parallel_in_a_bowl_does_not_hurt_the_part() {
    use solidjak_cam::stocksim::{SimCutter, Timeline, ZMap};
    // Oberfläche als Höhenfeld 60 × 40, Mulde Radius 25 um (30, 20), Kugelmitte 10 über Z 0.
    let f = |x: f64, y: f64| -> f64 {
        let d2 = (x - 30.0).powi(2) + (y - 20.0).powi(2);
        let rr: f64 = 25.0 * 25.0 - 100.0;
        if d2 < rr { 10.0 - (625.0 - d2).sqrt() } else { 0.0 }
    };
    let (nx, ny, step) = (121, 81, 0.5);
    let p = |i: usize, j: usize| [i as f64 * step, j as f64 * step, f(i as f64 * step, j as f64 * step) - 1.0];
    let mut tris = Vec::new();
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            tris.push([p(i, j), p(i + 1, j), p(i + 1, j + 1)]);
            tris.push([p(i, j), p(i + 1, j + 1), p(i, j + 1)]);
        }
    }
    let mesh = TriMesh::new(tris);
    let lib = ToolLibrary::standard(4150.0);
    let t = tool(&lib, ToolKind::BallEndMill, 6.0);
    let mut prog = program(Operation::new(
        "Parallel",
        t.number,
        OperationKind::Parallel3D(Parallel3DParams { top: None, bottom: None, stepover: Some(1.0), angle: 0.0, tolerance: 0.01, both_ways: true, silhouette: false, stock_to_leave: 0.0, skip_flat: false }),
    ));
    prog.setup = Setup::new("Setup1", [60.0, 40.0, 17.0]);
    let c = prog.compute_with(&lib, Some(&mesh)).unwrap_or_else(|e| panic!("{e}"));
    let tl = Timeline::build(&prog.machine, &c.sections, prog.setup.clearance, 0.5, 2_000_000).unwrap();
    let mut z = ZMap::new(&prog.setup.stock, 0.25, 200_000, Some(std::sync::Arc::new(mesh.clone())));
    let mut probs = Vec::new();
    z.run(&tl, &[SimCutter::of(t)], 0, tl.steps.len() - 1, &mut probs);
    assert!(probs.iter().all(|q| q.what != "Teil verletzt"), "{:?}", &probs[..probs.len().min(5)]);
    // Grund der Mulde erreicht (Z −16 = 10 − 25 − 1).
    let mid = z.z_near(30.0, 20.0) as f64;
    assert!((mid + 16.0).abs() < 0.1, "Muldengrund {mid}");
}

/// 7: Schruppen + Flach + Parallel am Testteil mit senkrechten Wänden: die Simulation meldet
/// keine Verletzung an den Kanten (Zellen genau auf der Wand).
#[test]
fn whole_job_on_walls_reports_no_damage() {
    use solidjak_cam::stocksim::{SimCutter, Timeline, ZMap};
    let lib = ToolLibrary::standard(4150.0);
    let mesh = part();
    let flat = tool(&lib, ToolKind::FlatEndMill, 6.0);
    let ball = tool(&lib, ToolKind::BallEndMill, 6.0);
    let mut p = program(Operation::new(
        "Schruppen",
        flat.number,
        OperationKind::Rough3D(Rough3DParams { adaptive: true, top: None, bottom: None, stepdown: Some(2.0), stepover: Some(1.5), stock_radial: 0.3, stock_axial: 0.2, tolerance: 0.02, ramp_angle: 2.0, climb: true, fine_stepdown: None }),
    ));
    p.operations.push(Operation::new("Flach", flat.number, OperationKind::Flat3D(Flat3DParams { top: None, bottom: None, stepover: Some(2.0), tolerance: 0.01, stock_radial: 0.0, stock_axial: 0.0, horizontal: false, passes: 1, pass_step: 0.5 })));
    p.operations.push(Operation::new(
        "Parallel",
        ball.number,
        OperationKind::Parallel3D(Parallel3DParams { top: None, bottom: None, stepover: Some(1.0), angle: 0.0, tolerance: 0.01, both_ways: true, silhouette: true, stock_to_leave: 0.0, skip_flat: false }),
    ));
    let c = p.compute_with(&lib, Some(&mesh)).unwrap_or_else(|e| panic!("{e}"));
    let tl = Timeline::build(&p.machine, &c.sections, p.setup.clearance, 0.5, 2_000_000).unwrap();
    let cutters: Vec<SimCutter> = tl.sections.iter().map(|s| SimCutter::of(&s.tool)).collect();
    for cell in [0.25, 0.05] {
        // Solid JAK 8: auch mit feinem Raster (0,05 mm) kein Fehlalarm.
        let mut z = ZMap::new(&p.setup.stock, cell, 6_000_000, Some(std::sync::Arc::new(mesh.clone())));
        let mut probs = Vec::new();
        z.run(&tl, &cutters, 0, tl.steps.len() - 1, &mut probs);
        assert!(probs.is_empty(), "Raster {cell}: {:?}", &probs[..probs.len().min(5)]);
    }
}

/// Solid JAK 8: Adaptiv mit gleichmäßiger Last. Eine L-förmige Tasche (3 mm tief) in einer
/// Ebene, Schaftfräser Ø6, Zustellung 1 mm. Gemessen wird unabhängig vom Kern auf einem feinen
/// Raster: wie breit (neue Fläche je mm Weg) das Werkzeug auf Tiefe schneidet. Adaptiv bleibt
/// nahe der Zustellung, das Versatz-Schruppen schneidet in Ecken und Engstellen viel breiter.
#[test]
fn adaptive_keeps_the_load_even() {
    let inside = |x: f64, y: f64| x > 5.0 && x < 55.0 && y > 5.0 && y < 35.0 && !(x > 30.0 && y > 20.0);
    let step = 0.25;
    let (nx, ny) = (241, 161);
    let p = |i: usize, j: usize| {
        let (x, y) = (i as f64 * step, j as f64 * step);
        [x, y, if inside(x, y) { -3.0 } else { 0.0 }]
    };
    let mut tris = Vec::new();
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            tris.push([p(i, j), p(i + 1, j), p(i + 1, j + 1)]);
            tris.push([p(i, j), p(i + 1, j + 1), p(i, j + 1)]);
        }
    }
    let mesh = TriMesh::new(tris);
    let lib = ToolLibrary::standard(4150.0);
    let t = tool(&lib, ToolKind::FlatEndMill, 6.0);
    let so = 1.0;
    let mut widest = Vec::new();
    let mut wide: Vec<f64> = Vec::new();
    let mut share = Vec::new();
    for adaptive in [true, false] {
        let mut prog = program(Operation::new(
            "Schruppen",
            t.number,
            OperationKind::Rough3D(Rough3DParams { adaptive, top: None, bottom: None, stepdown: Some(5.0), stepover: Some(so), stock_radial: 0.0, stock_axial: 0.0, tolerance: 0.02, ramp_angle: 2.0, climb: true, fine_stepdown: None }),
        ));
        prog.setup = Setup::new("Setup1", [60.0, 40.0, 6.0]);
        let c = prog.compute_with(&lib, Some(&mesh)).unwrap_or_else(|e| panic!("{e}"));
        let level = -3.0;
        // Feines Raster: Material überall im Rohteil.
        let g = 0.05;
        let (mx, my) = ((60.0 / g) as usize + 1, (40.0 / g) as usize + 1);
        let mut mat = vec![true; mx * my];
        let r = t.radius();
        let take = |c: [f64; 2], mat: &mut Vec<bool>| -> usize {
            let mut n = 0;
            let (i0, i1) = ((((c[0] - r) / g).floor().max(0.0)) as usize, (((c[0] + r) / g).ceil() as usize).min(mx - 1));
            let (j0, j1) = ((((c[1] - r) / g).floor().max(0.0)) as usize, (((c[1] + r) / g).ceil() as usize).min(my - 1));
            for j in j0..=j1 {
                for i in i0..=i1 {
                    let (x, y) = (i as f64 * g, j as f64 * g);
                    if (x - c[0]).hypot(y - c[1]) <= r && mat[j * mx + i] {
                        mat[j * mx + i] = false;
                        n += 1;
                    }
                }
            }
            n
        };
        let pts = solidjak_cam::kinematics::sample(&c.sections[0].toolpath, [0.0, 0.0, 20.0], 0.1, 5_000_000).unwrap();
        let mut worst: f64 = 0.0;
        let mut prev: Option<[f64; 3]> = None;
        // Nach dem Eintauchen (Helix, Rampe) zählt die erste Runde noch zum Eintauchen.
        let mut entry = 0.0f64;
        let (mut total_len, mut wide_len) = (0.0f64, 0.0f64);
        for (q, _) in &pts {
            if let Some(a) = prev {
                let l = ((q[0] - a[0]).powi(2) + (q[1] - a[1]).powi(2)).sqrt();
                let at_depth = (q[2] - level).abs() < 1e-6 && (a[2] - level).abs() < 1e-6;
                if q[2] < a[2] - 1e-9 && a[2] > level + 0.45 {
                    entry = 12.0;
                } else if at_depth {
                    entry -= l;
                }
                if q[2] < level + 0.6 {
                    let n = take([q[0], q[1]], &mut mat);
                    if at_depth && l > 0.05 && entry <= 0.0 {
                        let w = n as f64 * g * g / l;
                        total_len += l;
                        if w > 1.6 * so {
                            wide_len += l;
                        }
                        worst = worst.max(w);
                    }
                }
            }
            prev = Some(*q);
        }
        // Die ganze Tasche ist geräumt (bis auf den Fräserradius in den Innenecken).
        let left = (0..my).flat_map(|j| (0..mx).map(move |i| (i, j))).filter(|&(i, j)| {
            let (x, y) = (i as f64 * g, j as f64 * g);
            inside(x, y) && mat[j * mx + i] && {
                // weit genug weg von jeder Wand (sonst Ecke mit Fräserradius)
                let wall = [x - 5.0, 55.0 - x, y - 5.0, 35.0 - y].into_iter().fold(f64::INFINITY, f64::min);
                let corner = if x < 30.0 && y > 20.0 { (30.0 - x).hypot(y - 20.0) } else { f64::INFINITY };
                wall > 1.5 && corner > 1.5 && !(x > 28.5 && y > 18.5)
            }
        });
        let left = left.count();
        println!("adaptiv={adaptive}: {:.1} von {:.0} mm Weg breiter als 1,6 Zustellungen", wide_len, total_len);
        println!("adaptiv={adaptive}: breitester Schnitt {worst:.2} mm bei Zustellung {so} mm, Rest {left} Zellen, {} Warnungen {:?}", c.warnings.len(), c.warnings);
        assert!(left < 50, "adaptiv={adaptive}: {left} Zellen stehen noch");
        widest.push(worst);
        share.push(wide_len / total_len.max(1.0));
        wide.push(wide_len);
    }
    // Adaptiv: höchstens 5 % des Weges breiter als 1,6 Zustellungen und deutlich weniger als
    // beim Versatz-Schruppen (der misst sonst nichts).
    // 8: seit die Wellen die geräumten Wände nicht mehr abfahren, ist der Gesamtweg rund
    // 3-mal kürzer; gemessen wird deshalb auch die Länge der zu breiten Stücke selbst.
    assert!(share[0] < 0.06, "Adaptiv: {:.1} % des Weges zu breit", share[0] * 100.0);
    assert!(wide[1] > 3.0 * wide[0], "Versatz {:.0} mm, Adaptiv {:.0} mm zu breit", wide[1], wide[0]);
    let _ = widest;
}

/// Solid JAK 8: 3D-Kontur, Spirale und Radial am Testteil (Block mit Absatz): Bahnen da, das
/// Werkzeug dringt nirgends ins Modell, 3D-Kontur fährt in Z-Ebenen nur an Wänden.
#[test]
fn contour_spiral_radial_stay_on_the_model() {
    use solidjak_cam::program::{Surface3DParams, SurfacePattern};
    let lib = ToolLibrary::standard(4150.0);
    let mesh = part();
    let ball = tool(&lib, ToolKind::BallEndMill, 6.0);
    let flat = tool(&lib, ToolKind::FlatEndMill, 6.0);
    for (pattern, t) in [(SurfacePattern::Contour, flat), (SurfacePattern::Spiral, ball), (SurfacePattern::Radial, ball)] {
        let prog = program(Operation::new(
            pattern.label(),
            t.number,
            OperationKind::Surface3D(Surface3DParams {
                pattern,
                top: None,
                bottom: None,
                stepover: Some(1.0),
                min_slope: 0.0,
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
        ));
        let c = prog.compute_with(&lib, Some(&mesh)).unwrap_or_else(|e| panic!("{}: {e}", pattern.label()));
        let tp = &c.sections[0].toolpath;
        let n = no_gouge(tp, &mesh, solidjak_cam::ops::mill3d::cutter(t).unwrap(), 0.0, 0.02);
        let zs: std::collections::BTreeSet<i64> = tp.moves.iter().filter_map(|m| match m {
            Move::Linear { to, .. } => Some((to[2] * 100.0).round() as i64),
            _ => None,
        }).collect();
        println!("{}: {} Bewegungen, {n} Punkte geprüft, {} Z-Höhen", pattern.label(), tp.moves.len(), zs.len());
        assert!(n > 100, "{}: zu wenig Bahn", pattern.label());
        if pattern == SurfacePattern::Contour {
            // Ebenen jeden Millimeter von Z −1 bis −17 (Modellunterkante).
            assert!(zs.len() >= 15, "3D-Kontur: {} Ebenen", zs.len());
        }
    }
}

/// Solid JAK 8: Adaptiv um eine Platte herum (Rohteil 5 mm größer an jeder Seite, 2 mm oben).
/// Der Ring um das Teil ist schmal und lang; die Wellen dürfen dort nicht bei jedem Schritt die
/// schon geräumten Wände wieder abfahren. Vorher: Adaptiv 18-mal so viel Fräsweg wie
/// 3D-Versatz (32 h statt 2 h). Jetzt höchstens das 1,6-Fache, und nichts ins Modell.
#[test]
fn adaptive_round_a_plate_does_not_retrace_the_walls() {
    let lib = ToolLibrary::standard(4150.0);
    let t = tool(&lib, ToolKind::FlatEndMill, 10.0);
    let mesh = TriMesh::new(block([5.0, 5.0, -12.0], [155.0, 85.0, -2.0]));
    let mut lens = Vec::new();
    for adaptive in [false, true] {
        let mut p = program(Operation::new(
            "Schruppen",
            t.number,
            OperationKind::Rough3D(Rough3DParams { adaptive, top: None, bottom: None, stepdown: None, stepover: None, stock_radial: 0.0, stock_axial: 0.0, tolerance: 0.02, ramp_angle: 2.0, climb: true, fine_stepdown: None }),
        ));
        p.setup = Setup::new("Setup1", [160.0, 90.0, 12.0]);
        let c = p.compute_with(&lib, Some(&mesh)).unwrap();
        let tp = &c.sections[0].toolpath;
        no_gouge(tp, &mesh, Cutter::new(5.0, 0.0), 0.0, 0.02);
        let (rapid, cut, _) = tp.lengths([0.0, 0.0, 20.0]);
        let e = time::program(&p.machine, &c.sections, p.setup.clearance);
        println!("adaptiv={adaptive}: Schnitt {cut:.0} mm, Eilgang {rapid:.0} mm, {}", time::format(e.seconds));
        lens.push(cut);
    }
    assert!(lens[1] < 1.6 * lens[0], "Adaptiv {:.0} mm gegen 3D-Versatz {:.0} mm", lens[1], lens[0]);
}

/// 9.2: Adaptives 2D-Schruppen – Tasche mit Insel und Rohteilkonturen um einen Zapfen.
#[test]
fn adaptive_2d_keeps_off_walls_and_islands() {
    use solidjak_cam::geom2d::Shape;
    use solidjak_cam::program::Adaptive2DParams;
    let lib = ToolLibrary::standard(4150.0);
    let tool = lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && t.diameter == 10.0).unwrap();
    let pocket = Shape::Rect { min: [20.0, 10.0], max: [100.0, 70.0], corner_radius: 6.0 };
    let island = Shape::Circle { center: [60.0, 40.0], diameter: 16.0 };
    let params = |sc: bool, shape: Shape| Adaptive2DParams { open_sides: false,
        shape, top: None, depth: 6.0, stepdown: Some(3.0), stepover: Some(2.0), stock_to_leave: 0.5,
        ramp_angle: 2.0, climb: true, stock_contours: sc, tolerance: 0.02, order_by_depth: false,
    };
    let run = |sc: bool, shape: Shape, more: Vec<Shape>| {
        let mut op = Operation::new("Adaptiv2D1", tool.number, OperationKind::Adaptive2D(params(sc, shape)));
        op.more_shapes = more;
        let p = NcProgram {
            number: 1, name: "t".into(), comment: String::new(), machine: Machine::jak_mill(),
            setup: Setup::new("Setup1", [120.0, 80.0, 20.0]), operations: vec![op],
        };
        p.compute_with(&lib, None).unwrap()
    };
    let feed_points = |c: &solidjak_cam::program::Computed| -> Vec<[f64; 3]> {
        let mut out = Vec::new();
        for m in &c.sections[0].toolpath.expanded().moves {
            if let Move::Linear { to, .. } | Move::Arc { to, .. } = m {
                out.push(*to);
            }
        }
        out
    };
    // In der Tasche, um die Insel herum: Mitte ≥ 5 + 0,5 von Wand und Insel.
    let c = run(false, pocket.clone(), vec![island.clone()]);
    let pts = feed_points(&c);
    assert!(pts.len() > 50, "Bahn zu kurz");
    let zmin = pts.iter().map(|p| p[2]).fold(f64::MAX, f64::min);
    assert!((zmin - (-6.0)).abs() < 1e-6, "Tiefe {zmin}");
    for q in &pts {
        assert!(q[0] >= 20.0 + 5.5 - 0.3 && q[0] <= 100.0 - 5.5 + 0.3 && q[1] >= 10.0 + 5.5 - 0.3 && q[1] <= 70.0 - 5.5 + 0.3, "an der Wand: {q:?}");
        let di = ((q[0] - 60.0).powi(2) + (q[1] - 40.0).powi(2)).sqrt();
        assert!(di >= 8.0 + 5.5 - 0.3, "an der Insel: {q:?} ({di})");
    }
    // Rohteilkonturen: um einen Zapfen Ø30 im Rohteil 120 × 80, Zapfen bleibt stehen.
    let boss = Shape::Circle { center: [60.0, 40.0], diameter: 30.0 };
    let c = run(true, boss, vec![]);
    let pts = feed_points(&c);
    assert!(pts.len() > 50);
    for q in &pts {
        let di = ((q[0] - 60.0).powi(2) + (q[1] - 40.0).powi(2)).sqrt();
        assert!(di >= 15.0 + 5.5 - 0.3, "im Zapfen: {q:?} ({di})");
    }
    assert!(pts.iter().any(|q| q[0] < 10.0), "Rohteilrand wird mitgeräumt");
}

/// Solid JAK 12: Eine Nut 1,5 × so breit wie der Fräser (Ø10 in 15 mm) räumt Adaptiv mit
/// Trochoiden – kleine Schlaufen, die je Runde um die Zustellung weiterwandern – statt mit
/// einer Welle, die im Vollschnitt fährt. Die Nut wird leer, das Werkzeug bleibt in der Nut,
/// und nach dem Eintauchen ist kein Stück Weg breiter im Material als ein Bruchteil des Fräsers.
#[test]
fn adaptive_clears_a_slot_with_trochoids() {
    use solidjak_cam::geom2d::Shape;
    use solidjak_cam::program::Adaptive2DParams;
    let lib = ToolLibrary::standard(4150.0);
    let tool = lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && t.diameter == 10.0).unwrap();
    let r = tool.radius();
    let (x0, x1, y0, y1) = (20.0, 100.0, 30.0, 45.0);
    let so = 1.0;
    let op = Operation::new(
        "Nut",
        tool.number,
        OperationKind::Adaptive2D(Adaptive2DParams { open_sides: false,
            shape: Shape::Rect { min: [x0, y0], max: [x1, y1], corner_radius: 0.0 },
            top: None, depth: 3.0, stepdown: Some(3.0), stepover: Some(so), stock_to_leave: 0.0,
            ramp_angle: 2.0, climb: true, stock_contours: false, tolerance: 0.02, order_by_depth: false,
        }),
    );
    let p = NcProgram { number: 1, name: "t".into(), comment: String::new(), machine: Machine::jak_mill(), setup: Setup::new("Setup1", [120.0, 80.0, 20.0]), operations: vec![op] };
    let c = p.compute_with(&lib, None).unwrap_or_else(|e| panic!("{e}"));
    let level = -3.0;
    let g = 0.05;
    let (mx, my) = ((120.0 / g) as usize + 1, (80.0 / g) as usize + 1);
    let mut mat = vec![true; mx * my];
    let take = |c: [f64; 2], mat: &mut Vec<bool>| -> usize {
        let mut n = 0;
        let (i0, i1) = ((((c[0] - r) / g).floor().max(0.0)) as usize, (((c[0] + r) / g).ceil() as usize).min(mx - 1));
        let (j0, j1) = ((((c[1] - r) / g).floor().max(0.0)) as usize, (((c[1] + r) / g).ceil() as usize).min(my - 1));
        for j in j0..=j1 {
            for i in i0..=i1 {
                let (x, y) = (i as f64 * g, j as f64 * g);
                if (x - c[0]).hypot(y - c[1]) <= r && mat[j * mx + i] {
                    mat[j * mx + i] = false;
                    n += 1;
                }
            }
        }
        n
    };
    let pts = sample(&c.sections[0].toolpath, [0.0, 0.0, 20.0], 0.1, 5_000_000).unwrap();
    let mut prev: Option<[f64; 3]> = None;
    let mut entry = 0.0f64;
    let (mut total, mut wide) = (0.0f64, 0.0f64);
    let mut worst: f64 = 0.0;
    for (q, _) in &pts {
        if q[2] < level + 0.6 {
            assert!(q[0] >= x0 + r - 0.05 && q[0] <= x1 - r + 0.05 && q[1] >= y0 + r - 0.05 && q[1] <= y1 - r + 0.05, "Werkzeug in der Wand: {q:?}");
        }
        if let Some(a) = prev {
            let l = (q[0] - a[0]).hypot(q[1] - a[1]);
            let at_depth = (q[2] - level).abs() < 1e-6 && (a[2] - level).abs() < 1e-6;
            if q[2] < a[2] - 1e-9 && a[2] > level + 0.45 {
                entry = 12.0;
            } else if at_depth {
                entry -= l;
            }
            if q[2] < level + 0.6 {
                let n = take([q[0], q[1]], &mut mat);
                if at_depth && l > 0.05 && entry <= 0.0 {
                    let w = n as f64 * g * g / l;
                    total += l;
                    if w > 0.5 * 2.0 * r {
                        wide += l;
                    }
                    worst = worst.max(w);
                }
            }
        }
        prev = Some(*q);
    }
    let left = (0..my)
        .flat_map(|j| (0..mx).map(move |i| (i, j)))
        .filter(|&(i, j)| {
            let (x, y) = (i as f64 * g, j as f64 * g);
            x > x0 + 0.3 && x < x1 - 0.3 && y > y0 + 0.3 && y < y1 - 0.3 && mat[j * mx + i]
                // eckige Ecken: dort bleibt der Fräserradius stehen
                && !((x < x0 + r || x > x1 - r) && (y < y0 + r || y > y1 - r))
        })
        .count();
    println!("Nut: {total:.0} mm Weg, davon {wide:.1} mm breiter als der halbe Fräser, breitester Schnitt {worst:.2} mm, Rest {left} Zellen");
    assert!(left < 40, "{left} Zellen in der Nut stehen noch");
    assert!(wide < 0.02 * total, "{wide:.1} von {total:.0} mm Weg mit über halber Fräserbreite im Material");
    // Vorher (Wellen): an einer Stelle 7,99 mm breit, also fast Vollschnitt.
    // Gemessen über alle Schnittbewegungen: vorher 72 mm Weg mit über 5 mm Eingriff, jetzt 12 mm
    // (Helix und Wandrunde).
    assert!(worst < 0.4 * 2.0 * r, "breitester Schnitt {worst:.2} mm");
}

/// Solid JAK 12: Ringnut (Tasche Ø80 um eine Insel Ø50, also 15 mm breit, Fräser Ø10): auch
/// rund herum Trochoiden, das Werkzeug bleibt zwischen Wand und Insel, die Nut wird leer.
#[test]
fn adaptive_clears_a_ring_groove_with_trochoids() {
    use solidjak_cam::geom2d::Shape;
    use solidjak_cam::program::Adaptive2DParams;
    let lib = ToolLibrary::standard(4150.0);
    let tool = lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && t.diameter == 10.0).unwrap();
    let r = tool.radius();
    let (cx, cy) = (60.0, 40.0);
    let mut op = Operation::new(
        "Ringnut",
        tool.number,
        OperationKind::Adaptive2D(Adaptive2DParams { open_sides: false,
            shape: Shape::Circle { center: [cx, cy], diameter: 80.0 },
            top: None, depth: 3.0, stepdown: Some(3.0), stepover: Some(1.0), stock_to_leave: 0.0,
            ramp_angle: 2.0, climb: true, stock_contours: false, tolerance: 0.02, order_by_depth: false,
        }),
    );
    op.more_shapes = vec![Shape::Circle { center: [cx, cy], diameter: 50.0 }];
    let p = NcProgram { number: 1, name: "t".into(), comment: String::new(), machine: Machine::jak_mill(), setup: Setup::new("Setup1", [120.0, 80.0, 20.0]), operations: vec![op] };
    let c = p.compute_with(&lib, None).unwrap_or_else(|e| panic!("{e}"));
    let pts = sample(&c.sections[0].toolpath, [0.0, 0.0, 20.0], 0.1, 5_000_000).unwrap();
    let g = 0.1;
    let (mx, my) = ((120.0 / g) as usize + 1, (80.0 / g) as usize + 1);
    let mut mat = vec![true; mx * my];
    let mut loops = 0.0f64;
    let mut prev: Option<[f64; 3]> = None;
    for (q, _) in &pts {
        if q[2] < -2.4 {
            let rho = (q[0] - cx).hypot(q[1] - cy);
            assert!(rho <= 40.0 - r + 0.05 && rho >= 25.0 + r - 0.05, "Werkzeug in Wand oder Insel: {q:?} ({rho:.2})");
            let (i0, i1) = ((((q[0] - r) / g).floor().max(0.0)) as usize, (((q[0] + r) / g).ceil() as usize).min(mx - 1));
            let (j0, j1) = ((((q[1] - r) / g).floor().max(0.0)) as usize, (((q[1] + r) / g).ceil() as usize).min(my - 1));
            for j in j0..=j1 {
                for i in i0..=i1 {
                    if (i as f64 * g - q[0]).hypot(j as f64 * g - q[1]) <= r {
                        mat[j * mx + i] = false;
                    }
                }
            }
            if let Some(a) = prev {
                // Trochoiden: die Bahn läuft auch rückwärts (gegen die Umlaufrichtung).
                let (ra, rq) = ((a[1] - cy).atan2(a[0] - cx), (q[1] - cy).atan2(q[0] - cx));
                let mut dth = rq - ra;
                if dth > std::f64::consts::PI { dth -= std::f64::consts::TAU }
                if dth < -std::f64::consts::PI { dth += std::f64::consts::TAU }
                if a[2] < -2.99 && dth.abs() < 0.1 {
                    loops += dth.abs();
                }
            }
        }
        prev = Some(*q);
    }
    let left = (0..my)
        .flat_map(|j| (0..mx).map(move |i| (i, j)))
        .filter(|&(i, j)| {
            let rho = (i as f64 * g - cx).hypot(j as f64 * g - cy);
            rho > 25.4 && rho < 39.6 && mat[j * mx + i]
        })
        .count();
    println!("Ringnut: Rest {left} Zellen, Weg um die Mitte {:.1} Umläufe", loops / std::f64::consts::TAU);
    assert!(left < 20, "{left} Zellen in der Nut stehen noch");
    // 29: Früher mussten hier Schlaufen (Trochoiden) sein, damit die Last klein bleibt. Jetzt wird
    // die Last selbst nachgemessen, egal auf welchem Weg der Rechenkern sie klein hält.
    let mut rest = linking::Rest::new(&p.setup.stock);
    let sum = load::summary(&load::measure(&c.sections[0].toolpath, &mut rest, &stocksim::SimCutter::of(tool)), r);
    assert!(sum.peak <= 1.35 * 3.0 * 1.0, "Last {:.2} mm² bei {:?} statt 3", sum.peak, sum.peak_at);
}

fn surface_op(pattern: solidjak_cam::program::SurfacePattern, so: f64) -> OperationKind {
    OperationKind::Surface3D(solidjak_cam::program::Surface3DParams {
        pattern,
        top: None,
        bottom: None,
        stepover: Some(so),
        min_slope: 0.0,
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
    })
}

/// A plate 60 × 40 × 3 with a half sphere R 12 on it (centre 35/25, on Z −14).
fn dome_part() -> TriMesh {
    let mut t = block([5.0, 5.0, -17.0], [65.0, 45.0, -14.0]);
    let (c, r, n, m) = ([35.0, 25.0, -14.0], 12.0, 64, 24);
    let pt = |i: usize, j: usize| {
        let (a, b) = (std::f64::consts::TAU * i as f64 / n as f64, std::f64::consts::FRAC_PI_2 * j as f64 / m as f64);
        [c[0] + r * b.cos() * a.cos(), c[1] + r * b.cos() * a.sin(), c[2] + r * b.sin()]
    };
    for i in 0..n {
        for j in 0..m {
            let (p00, p10, p01, p11) = (pt(i, j), pt(i + 1, j), pt(i, j + 1), pt(i + 1, j + 1));
            t.push([p00, p10, p11]);
            t.push([p00, p11, p01]);
        }
    }
    TriMesh::new(t)
}

/// Solid JAK 15: HSC-Kontur über einer Kuppel. Die Ringe liegen über die Fläche gemessen mit
/// gleichem Abstand – am steilen Rand der Kuppel in XY enger als oben. Nichts ins Modell.
#[test]
fn scallop_keeps_the_3d_stepover_on_a_dome() {
    use solidjak_cam::program::SurfacePattern;
    let lib = ToolLibrary::standard(4150.0);
    let mesh = dome_part();
    let ball = tool(&lib, ToolKind::BallEndMill, 6.0);
    let prog = program(Operation::new("HSC-Kontur", ball.number, surface_op(SurfacePattern::Scallop, 1.5)));
    let c = prog.compute_with(&lib, Some(&mesh)).unwrap_or_else(|e| panic!("HSC-Kontur: {e}"));
    let tp = &c.sections[0].toolpath;
    let n = no_gouge(tp, &mesh, Cutter::new(3.0, 3.0), 0.0, 0.02);
    assert!(n > 1000, "zu wenig Bahn: {n}");
    // Where the path crosses a line over the dome.
    let pts = sample(tp, [0.0, 0.0, 20.0], 0.05, 5_000_000).unwrap();
    // Line X = 35 from the top of the dome towards the long edge (rings run along X there).
    let mut cross: Vec<[f64; 3]> = pts.iter().map(|(p, _)| [p[1], p[0], p[2]]).filter(|p| (p[1] - 35.0).abs() < 0.03 && p[0] > 26.0 && p[0] < 40.0 && p[2] > -13.9).collect();
    cross.sort_by(|a, b| a[0].total_cmp(&b[0]));
    cross.dedup_by(|a, b| (a[0] - b[0]).abs() < 0.3);
    assert!(cross.len() >= 6, "Ringe über der Kuppel: {cross:?}");
    // Distance between neighbouring rings measured in YZ (on the tool-centre surface).
    let gaps: Vec<f64> = cross.windows(2).map(|w| ((w[1][0] - w[0][0]).powi(2) + (w[1][2] - w[0][2]).powi(2)).sqrt()).collect();
    println!("Ringe: {cross:?}\nAbstände 3D: {gaps:?}");
    for g in &gaps {
        assert!(*g > 1.0 && *g < 2.1, "3D-Abstand {g} statt ~1,5");
    }
    let xy: Vec<f64> = cross.windows(2).map(|w| w[1][0] - w[0][0]).collect();
    assert!(xy.last().unwrap() < &(xy[0] * 0.8), "außen am steilen Rand enger: {xy:?}");
}

/// Solid JAK 15: Hohlkehle findet die Kehle am Fuß des Zapfens (Kugelfräser R3: 3 mm vor den
/// Wänden auf Z −7) und fährt sonst nirgends.
#[test]
fn pencil_runs_along_the_foot_of_the_boss() {
    use solidjak_cam::program::SurfacePattern;
    let lib = ToolLibrary::standard(4150.0);
    let mesh = part();
    let ball = tool(&lib, ToolKind::BallEndMill, 6.0);
    let prog = program(Operation::new("Hohlkehle", ball.number, surface_op(SurfacePattern::Pencil, 1.0)));
    let c = prog.compute_with(&lib, Some(&mesh)).unwrap_or_else(|e| panic!("Hohlkehle: {e}"));
    let tp = &c.sections[0].toolpath;
    no_gouge(tp, &mesh, Cutter::new(3.0, 3.0), 0.0, 0.02);
    let mut len = 0.0;
    let mut at = [0.0, 0.0, 0.0];
    for m in &tp.moves {
        match m {
            Move::Linear { to, .. } => {
                if to[2] < -6.0 {
                    // On the floor, 3 mm from the boss 25…45 × 15…35 (round its corners too).
                    let (ex, ey) = ((25.0 - to[0]).max(to[0] - 45.0).max(0.0), (15.0 - to[1]).max(to[1] - 35.0).max(0.0));
                    let d = (ex * ex + ey * ey).sqrt();
                    assert!((d - 3.0).abs() < 0.3, "Bahn nicht in der Kehle: {to:?} ({d:.2} mm vom Zapfen)");
                    assert!((to[2] + 7.0).abs() < 0.05, "Z {to:?}");
                    len += ((to[0] - at[0]).powi(2) + (to[1] - at[1]).powi(2)).sqrt();
                }
                at = *to;
            }
            Move::Rapid(p) => at = *p,
            _ => {}
        }
    }
    println!("Kehle: {len:.1} mm");
    // Ring 26 × 26 round the boss (ball corners round the boss corners a bit shorter).
    assert!(len > 90.0 && len < 110.0, "Länge {len}");
}


/// Solid JAK 15: Horizontal räumt die zwei Flächen (Platte Z −7, Zapfen Z −2) in Ringen wie eine
/// Tasche, mit zwei Durchgängen je Fläche (0,5 mm darüber zuerst); nichts ins Modell, und der
/// letzte Ring auf dem Zapfen geht über dessen Rand hinaus.
#[test]
fn horizontal_clears_the_flats_in_rings() {
    let lib = ToolLibrary::standard(4150.0);
    let mesh = part();
    let flat = tool(&lib, ToolKind::FlatEndMill, 6.0);
    let prog = program(Operation::new(
        "Horizontal",
        flat.number,
        OperationKind::Flat3D(Flat3DParams { top: None, bottom: None, stepover: Some(2.0), tolerance: 0.01, stock_radial: 0.0, stock_axial: 0.0, horizontal: true, passes: 2, pass_step: 0.5 }),
    ));
    let c = prog.compute_with(&lib, Some(&mesh)).unwrap_or_else(|e| panic!("Horizontal: {e}"));
    assert_eq!(c.sections[0].name, "Horizontal");
    let tp = &c.sections[0].toolpath;
    let n = no_gouge(tp, &mesh, Cutter::new(3.0, 0.0), 0.0, 0.02);
    assert!(n > 500);
    let zs: std::collections::BTreeSet<i64> = tp.moves.iter().filter_map(|m| match m {
        Move::Linear { to, .. } => Some((to[2] * 100.0).round() as i64),
        _ => None,
    }).collect();
    println!("Z: {zs:?}");
    for z in [-700, -650, -200, -150] {
        assert!(zs.contains(&z), "Ebene {z} fehlt: {zs:?}");
    }
    // On the boss (Z −2) the tool centre reaches past its edge (25…45): up to ~3 mm beyond.
    let xs: Vec<f64> = tp.moves.iter().filter_map(|m| match m {
        Move::Linear { to, .. } if (to[2] + 2.0).abs() < 1e-6 => Some(to[0]),
        _ => None,
    }).collect();
    let (lo, hi) = xs.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |a, x| (a.0.min(*x), a.1.max(*x)));
    println!("Zapfen X {lo:.2} … {hi:.2}");
    assert!(lo < 23.0 && hi > 47.0, "Rand des Zapfens nicht überfahren: {lo} … {hi}");
}

/// Solid JAK 15: Projizieren legt ein Rechteck 40 × 10 quer über den Zapfen auf das Modell:
/// über dem Zapfen (Z −2) und auf der Platte (Z −7), jeweils 0,3 mm tiefer (Axialer Versatz).
#[test]
fn project_lays_a_circle_onto_the_model() {
    use solidjak_cam::program::ProjectParams;
    let lib = ToolLibrary::standard(4150.0);
    let mesh = part();
    let ball = tool(&lib, ToolKind::BallEndMill, 6.0);
    let prog = program(Operation::new(
        "Projizieren",
        ball.number,
        OperationKind::Project(ProjectParams { shape: Shape::Rect { min: [15.0, 20.0], max: [55.0, 30.0], corner_radius: 0.0 }, top: None, bottom: None, axial_offset: -0.3, tolerance: 0.01, climb: true }),
    ));
    let c = prog.compute_with(&lib, Some(&mesh)).unwrap_or_else(|e| panic!("Projizieren: {e}"));
    let tp = &c.sections[0].toolpath;
    let mut zs = std::collections::BTreeSet::new();
    for m in &tp.moves {
        if let Move::Linear { to, .. } = m {
            let on = ((to[0] - 15.0).abs() < 1e-6 || (to[0] - 55.0).abs() < 1e-6) && to[1] > 19.99 && to[1] < 30.01 || ((to[1] - 20.0).abs() < 1e-6 || (to[1] - 30.0).abs() < 1e-6) && to[0] > 14.99 && to[0] < 55.01;
            assert!(on, "nicht auf dem Rechteck: {to:?}");
            zs.insert((to[2] * 100.0).round() as i64);
        }
    }
    assert!(zs.contains(&-230) && zs.contains(&-730), "Z {zs:?}");
    // Never deeper than 0,3 mm under the model.
    no_gouge(tp, &mesh, Cutter::new(3.0, 3.0), -0.3, 0.02);
}

/// Like [`part`], with a square through hole 6,6 × 6,6 at X 15, Y 25 (four blocks round it).
fn part_with_hole() -> TriMesh {
    let (h0, h1) = ([11.7, 21.7], [18.3, 28.3]);
    let mut t = block([5.0, 5.0, -17.0], [h0[0], 45.0, -7.0]);
    t.extend(block([h1[0], 5.0, -17.0], [65.0, 45.0, -7.0]));
    t.extend(block([h0[0], 5.0, -17.0], [h1[0], h0[1], -7.0]));
    t.extend(block([h0[0], h1[1], -17.0], [h1[0], 45.0, -7.0]));
    t.extend(block([25.0, 15.0, -7.0], [45.0, 35.0, -2.0]));
    TriMesh::new(t)
}

/// Solid JAK 15 (beim Prüfen in der App gefunden): in einem Durchgangsloch, kaum größer als der
/// Kugelfräser, fand Hohlkehle die Ecken des Lochs und fuhr bis auf die Endhöhe hinunter;
/// HSC-Kontur fuhr ins leere Loch. Beides nicht mehr: Hohlkehle nur am Zapfen, HSC-Kontur
/// bleibt auf dem Modell.
#[test]
fn pencil_and_scallop_stay_out_of_a_through_hole() {
    use solidjak_cam::program::SurfacePattern;
    let lib = ToolLibrary::standard(4150.0);
    let mesh = part_with_hole();
    let ball = tool(&lib, ToolKind::BallEndMill, 6.0);
    for (pattern, so) in [(SurfacePattern::Scallop, 1.5), (SurfacePattern::Pencil, 1.0)] {
        let prog = program(Operation::new(pattern.label(), ball.number, surface_op(pattern, so)));
        let c = prog.compute_with(&lib, Some(&mesh)).unwrap_or_else(|e| panic!("{}: {e}", pattern.label()));
        let tp = &c.sections[0].toolpath;
        no_gouge(tp, &mesh, Cutter::new(3.0, 3.0), 0.0, 0.02);
        for m in &tp.moves {
            if let Move::Linear { to, .. } = m {
                // Round the hole (the tool may roll over the outer edge of the plate).
                if (to[0] - 15.0).abs() < 6.0 && (to[1] - 25.0).abs() < 6.0 {
                    assert!(to[2] > -10.05, "{}: ins Loch gefahren {to:?}", pattern.label());
                }
                if pattern == SurfacePattern::Pencil {
                    let (ex, ey) = ((25.0 - to[0]).max(to[0] - 45.0).max(0.0), (15.0 - to[1]).max(to[1] - 35.0).max(0.0));
                    assert!(((ex * ex + ey * ey).sqrt() - 3.0).abs() < 0.3, "Hohlkehle nicht am Zapfen: {to:?}");
                }
            }
        }
    }
}


/// Solid JAK 16: drei Löcher Ø24 in einer Bearbeitung Adaptives 2D-Schruppen, 9 mm tief, je
/// 3 mm Zustellung. „Nach Tiefe sortieren“ aus (Vorgabe): jedes Loch ganz fertig, dann das
/// nächste – der Fräser kommt nie in ein fertiges Loch zurück. An: Ebene für Ebene abwechselnd.
#[test]
fn adaptive_2d_clears_hole_by_hole_unless_ordered_by_depth() {
    use solidjak_cam::geom2d::Shape;
    use solidjak_cam::program::Adaptive2DParams;
    let lib = ToolLibrary::standard(4150.0);
    let tool = lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && t.diameter == 10.0).unwrap();
    let centres = [[20.0, 40.0], [60.0, 40.0], [100.0, 40.0]];
    let run = |by_depth: bool| -> (Vec<usize>, f64) {
        let mut op = Operation::new(
            "Löcher",
            tool.number,
            OperationKind::Adaptive2D(Adaptive2DParams { open_sides: false,
                shape: Shape::Circle { center: centres[1], diameter: 24.0 },
                top: None, depth: 9.0, stepdown: Some(3.0), stepover: Some(1.5), stock_to_leave: 0.0,
                ramp_angle: 2.0, climb: true, stock_contours: false, tolerance: 0.02, order_by_depth: by_depth,
            }),
        );
        op.more_shapes = vec![Shape::Circle { center: centres[2], diameter: 24.0 }, Shape::Circle { center: centres[0], diameter: 24.0 }];
        let p = NcProgram { number: 1, name: "t".into(), comment: String::new(), machine: Machine::jak_mill(), setup: Setup::new("Setup1", [120.0, 80.0, 20.0]), operations: vec![op] };
        let c = p.compute_with(&lib, None).unwrap_or_else(|e| panic!("{e}"));
        let mut seq: Vec<usize> = Vec::new();
        let mut deepest = 0.0f64;
        for m in &c.sections[0].toolpath.moves {
            if let Move::Linear { to, .. } | Move::Arc { to, .. } = m
                && to[2] < -0.01
            {
                let k = (0..3).min_by(|a, b| (to[0] - centres[*a][0]).hypot(to[1] - centres[*a][1]).total_cmp(&(to[0] - centres[*b][0]).hypot(to[1] - centres[*b][1]))).unwrap();
                assert!((to[0] - centres[k][0]).hypot(to[1] - centres[k][1]) <= 7.01, "außerhalb der Löcher: {to:?}");
                if seq.last() != Some(&k) {
                    seq.push(k);
                }
                deepest = deepest.min(to[2]);
            }
        }
        (seq, deepest)
    };
    let (seq, deepest) = run(false);
    println!("Loch für Loch: {seq:?}");
    assert_eq!(seq.len(), 3, "jedes Loch genau einmal: {seq:?}");
    assert_eq!(seq[0], 0, "das Loch beim Start (X klein) zuerst");
    assert!((deepest + 9.0).abs() < 1e-6, "bis 9 mm tief: {deepest}");
    let (seq, _) = run(true);
    println!("Nach Tiefe: {seq:?}");
    assert!(seq.len() >= 7, "Ebene für Ebene springt zwischen den Löchern: {seq:?}");
}

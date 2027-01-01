//! Solid JAK 23 (JAK 24.12.2026): Streifen am Rand bei Parallel; Projektion, Materialeinfahrt,
//! Morph, Morph-Spirale, Leitkurven, Blend, Geodätische Linie.

mod common;
use common::*;
use solidjak_cam::limits::{BoundaryMode, Containment, Limits};
use solidjak_cam::program::{GuidedParams, GuidedPattern, Parallel3DParams};
use solidjak_cam::surface::{Cutter, TriMesh};
use solidjak_cam::*;

/// Glattes Teil: Oberseite `f` über dem Rechteck (Fläche 1), Wände 2–5, Boden 6.
fn smooth(f: &dyn Fn(f64, f64) -> f64, lo: [f64; 2], hi: [f64; 2], n: usize, floor: f64) -> TriMesh {
    let (mut t, mut id) = (Vec::new(), Vec::new());
    let at = |i: usize, j: usize| -> P3 {
        let (x, y) = (lo[0] + (hi[0] - lo[0]) * i as f64 / n as f64, lo[1] + (hi[1] - lo[1]) * j as f64 / n as f64);
        [x, y, f(x, y)]
    };
    let mut quad = |a: P3, b: P3, c: P3, d: P3, k: u32| {
        t.push([a, b, c]);
        t.push([a, c, d]);
        id.extend([k, k]);
    };
    let down = |p: P3| [p[0], p[1], floor];
    for j in 0..n {
        for i in 0..n {
            quad(at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1), 1);
        }
        for (k, a, b) in [(2, at(j, 0), at(j + 1, 0)), (3, at(n, j), at(n, j + 1)), (4, at(j + 1, n), at(j, n)), (5, at(0, j + 1), at(0, j))] {
            quad(down(a), down(b), b, a, k);
        }
    }
    let c = [lo[0], lo[1], floor];
    quad(c, [lo[0], hi[1], floor], [hi[0], hi[1], floor], [hi[0], lo[1], floor], 6);
    TriMesh::with_faces(t, id)
}

/// JAKs Bogen: 60 × 40, quer gewölbt, Scheitel Z −1, Ränder ≈ Z −7,3; Rohteil genau so groß.
fn arch(x: f64, _y: f64) -> f64 {
    let r = 75.0f64;
    -1.0 - r + (r * r - (x - 30.0).powi(2)).sqrt()
}
fn arch_part() -> (TriMesh, Setup) {
    (smooth(&arch, [0.0, 0.0], [60.0, 40.0], 80, -20.0), Setup::new("S", [60.0, 40.0, 20.0]))
}

fn all_points(tp: &solidjak_cam::toolpath::Toolpath) -> Vec<(P3, bool)> {
    use solidjak_cam::toolpath::Move;
    let tp = tp.expanded();
    let mut at = tp.moves.iter().find_map(|m| if let Move::Rapid(q) = m { Some(*q) } else { None }).unwrap();
    let mut out = Vec::new();
    for m in &tp.moves {
        let (q, rapid) = match m {
            Move::Rapid(q) => (*q, true),
            Move::Linear { to, .. } | Move::Arc { to, .. } => (*to, false),
            _ => continue,
        };
        // 29: Bögen auf dem Bogen, nicht auf der Sehne.
        let round = if let Move::Arc { center, clockwise, .. } = m {
            let (u, v) = ([at[0] - center[0], at[1] - center[1]], [q[0] - center[0], q[1] - center[1]]);
            let mut turn = v[1].atan2(v[0]) - u[1].atan2(u[0]);
            if *clockwise && turn > -1e-9 {
                turn -= std::f64::consts::TAU;
            } else if !*clockwise && turn < 1e-9 {
                turn += std::f64::consts::TAU;
            }
            Some((*center, u[1].atan2(u[0]), turn, u[0].hypot(u[1])))
        } else {
            None
        };
        let flat = round.map_or((q[0] - at[0]).hypot(q[1] - at[1]), |(_, _, turn, r)| turn.abs() * r);
        let n = ((flat.hypot(q[2] - at[2]) / 0.1).ceil() as usize).max(1);
        for k in 1..=n {
            let t = k as f64 / n as f64;
            let z = at[2] + t * (q[2] - at[2]);
            out.push((round.map_or([at[0] + t * (q[0] - at[0]), at[1] + t * (q[1] - at[1]), z], |(c, w, turn, r)| [c[0] + r * (w + t * turn).cos(), c[1] + r * (w + t * turn).sin(), z]), rapid));
        }
        at = q;
    }
    out
}

/// Wie tief die Bahn irgendwo ins Modell geht (mm; ≤ 0: gar nicht).
fn gouge(tp: &solidjak_cam::toolpath::Toolpath, mesh: &TriMesh, cut: Cutter) -> f64 {
    let mut buf = Vec::new();
    // 0,02 mm schmaler: genau an einer senkrechten Wand zählt sonst jede Rundung als Wandhöhe.
    let cut = Cutter::new(cut.radius - 0.02, (cut.corner - 0.02).max(0.0));
    all_points(tp).iter().filter_map(|(q, _)| mesh.drop_with(cut, q[0], q[1], &mut buf).map(|t| t - q[2])).fold(f64::NEG_INFINITY, f64::max)
}

fn guided_op(lib: &ToolLibrary, ball_d: Option<f64>, p: GuidedParams) -> Operation {
    let t = ball_d.map_or_else(|| flat(lib, 8.0), |d| ball(lib, d));
    let mut op = Operation::new(p.pattern.label(), t, OperationKind::Guided(p));
    op.linking = Some(solidjak_cam::linking::Linking::standard(6.0));
    op
}

/// Rechnet, prüft auf Verletzung und Kollision; gibt (Computed, größter Rest über der Fläche).
fn run(name: &str, mesh: &TriMesh, su: &Setup, op: Operation, cut: Cutter, f: &dyn Fn(f64, f64) -> f64, pts: &[[f64; 2]]) -> f64 {
    let lib = ToolLibrary::standard(4150.0);
    let p = program(su.clone(), vec![op]);
    let c = p.compute_with(&lib, Some(mesh)).unwrap_or_else(|e| panic!("{name}: {e}"));
    let g = gouge(&c.sections[0].toolpath, mesh, cut);
    // Einmal simulieren: Meldungen und stehen gebliebenes Material.
    let (nc, marks) = solidjak_cam::ncread::of_program(&p, &c, &Default::default()).unwrap();
    let tl = stocksim::Timeline::from_nc(&p.machine, &c.sections, &nc, &marks, 0.5, 3_000_000).unwrap();
    let cuts: Vec<stocksim::SimCutter> = tl.sections.iter().map(|s| stocksim::SimCutter::of(&s.tool)).collect();
    let mut zm = stocksim::ZMap::new(&su.stock, 0.15, 4_000_000, Some(std::sync::Arc::new(mesh.clone())));
    let mut probs = Vec::new();
    zm.run(&tl, &cuts, 0, tl.steps.len(), &mut probs);
    let probs: Vec<String> = probs.iter().map(|q| format!("{} bei {:?}", q.what, q.p)).collect();
    let left = pts.iter().map(|q| f64::from(zm.z_near(q[0], q[1])) - f(q[0], q[1]));
    let (low, rest) = left.fold((f64::INFINITY, f64::NEG_INFINITY), |a, v| (a.0.min(v), a.1.max(v)));
    eprintln!("{name}: tiefster Eingriff ins Modell {g:.4}, Rest {low:.3} … {rest:.3}, Bewegungen {}, Warnungen {:?}", c.sections[0].toolpath.moves.len(), c.warnings);
    assert!(g <= 0.03, "{name}: Modell verletzt {g}");
    assert!(probs.is_empty(), "{name}: {:?}", &probs[..probs.len().min(5)]);
    rest
}

fn grid(lo: [f64; 2], hi: [f64; 2], n: usize) -> Vec<[f64; 2]> {
    (0..=n).flat_map(|i| (0..=n).map(move |j| [lo[0] + (hi[0] - lo[0]) * i as f64 / n as f64, lo[1] + (hi[1] - lo[1]) * j as f64 / n as f64])).collect()
}

fn edge_line(f: &dyn Fn(f64, f64) -> f64, a: [f64; 2], b: [f64; 2]) -> Vec<P3> {
    (0..=60).map(|k| k as f64 / 60.0).map(|t| [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]).map(|q| [q[0], q[1], f(q[0], q[1])]).collect()
}

/// JAK 24.12.: mit Schaftfräser Ø8 blieben am Rand Streifen stehen, auch mit „Werkzeug außen“.
#[test]
fn parallel_leaves_no_strips_at_the_edge() {
    let (mesh, su) = arch_part();
    let lib = ToolLibrary::standard(4150.0);
    let side: Vec<[f64; 2]> = (0..=20).flat_map(|k| [[0.3, 1.0 + 1.9 * k as f64], [59.7, 1.0 + 1.9 * k as f64]]).collect();
    let mut rests = Vec::new();
    for angle in [0.0, 90.0] {
        for containment in [Containment::Center, Containment::Outside] {
            let mut op = Operation::new("Parallel", flat(&lib, 8.0), OperationKind::Parallel3D(Parallel3DParams { top: None, bottom: None, stepover: Some(1.0), angle, tolerance: 0.01, both_ways: true, silhouette: false, stock_to_leave: 0.0, skip_flat: true }));
            op.linking = Some(solidjak_cam::linking::Linking::standard(8.0));
            op.limits = Some(Limits { mode: BoundaryMode::Silhouette, containment, ..Default::default() });
            rests.push(run(&format!("Parallel {angle}° {containment:?}"), &mesh, &su, op, Cutter::new(4.0, 0.0), &arch, &side));
        }
    }
    assert!(rests[1] < 0.1 && rests[3] < 0.3, "Streifen am Rand: {rests:?}");
}

#[test]
fn morph_blend_flow_cover_the_arch() {
    let (mesh, su) = arch_part();
    let lib = ToolLibrary::standard(4150.0);
    let inner = grid([1.0, 1.0], [59.0, 39.0], 24);
    let a = edge_line(&arch, [0.0, 0.0], [60.0, 0.0]);
    let mut b = edge_line(&arch, [0.0, 40.0], [60.0, 40.0]);
    b.reverse();
    for pattern in [GuidedPattern::Morph, GuidedPattern::Blend, GuidedPattern::Flow] {
        for across in [false, true] {
            if across && pattern != GuidedPattern::Flow {
                continue;
            }
            for both_ways in [true, false] {
                let mut p = GuidedParams::new(pattern);
                p.stepover = Some(0.5);
                p.both_ways = both_ways;
                p.across = across;
                p.overlap = 2.0;
                if pattern == GuidedPattern::Flow { p.face = Some(1) } else { p.curves = vec![a.clone(), b.clone()] }
                let rest = run(&format!("{} quer={across} hin+zurück={both_ways}", pattern.label()), &mesh, &su, guided_op(&lib, Some(6.0), p), Cutter::new(3.0, 3.0), &arch, &inner);
                assert!(rest < 0.05, "{pattern:?}: Rest {rest}");
            }
        }
    }
}

/// Spirale, Radial, HSC-Kontur: „Werkzeug außen“ geht auch über den Rohteilrand.
#[test]
fn the_older_patterns_reach_the_edge_too() {
    use solidjak_cam::program::{Surface3DParams, SurfacePattern};
    let (mesh, su) = arch_part();
    let lib = ToolLibrary::standard(4150.0);
    let side: Vec<[f64; 2]> = (0..=20).flat_map(|k| [[0.3, 1.0 + 1.9 * k as f64], [59.7, 1.0 + 1.9 * k as f64]]).collect();
    for pattern in [SurfacePattern::Spiral, SurfacePattern::Radial, SurfacePattern::Scallop] {
        for (d, t, corner) in [(8.0, flat(&lib, 8.0), 0.0), (6.0, ball(&lib, 6.0), 3.0)] {
            let mut op = Operation::new(
                pattern.label(),
                t,
                OperationKind::Surface3D(Surface3DParams { pattern, top: None, bottom: None, stepover: Some(0.6), min_slope: 0.0, center: None, radius: None, tolerance: 0.01, stock_to_leave: 0.0, climb: true, crease: 20.0, steep_stepdown: None, shallow_parallel: false, avoid_flat: false, ref_tool: None, rest_min: 0.0, pencil_passes: 1 }),
            );
            op.linking = Some(solidjak_cam::linking::Linking::standard(d));
            op.limits = Some(Limits { mode: BoundaryMode::Silhouette, containment: Containment::Outside, ..Default::default() });
            let rest = run(&format!("{} Ø{d}", pattern.label()), &mesh, &su, op, Cutter::new(d / 2.0, corner), &arch, &side);
            assert!(rest < 0.35, "{pattern:?} Ø{d}: Rest {rest}");
        }
    }
}

/// Kurven, die nicht gerade gegenüberliegen: Bogen und Gerade.
#[test]
fn morph_follows_two_different_curves() {
    let f = |x: f64, y: f64| -3.0 + 1.5 * (x / 9.0).sin() * (y / 8.0).cos();
    let mesh = smooth(&f, [0.0, 0.0], [60.0, 50.0], 90, -20.0);
    let su = Setup::new("S", [60.0, 50.0, 20.0]);
    let lib = ToolLibrary::standard(4150.0);
    let line = edge_line(&f, [10.0, 10.0], [50.0, 10.0]);
    let bow: Vec<P3> = (0..=60).map(|k| std::f64::consts::PI * (0.15 + 0.7 * f64::from(k) / 60.0)).map(|w| [30.0 + 22.0 * w.cos(), 22.0 + 20.0 * w.sin()]).map(|q| [q[0], q[1], f(q[0], q[1])]).collect();
    let pts: Vec<[f64; 2]> = grid([22.0, 11.0], [38.0, 40.0], 14);
    for pattern in [GuidedPattern::Morph, GuidedPattern::Blend] {
        let mut p = GuidedParams::new(pattern);
        p.stepover = Some(0.5);
        p.curves = vec![line.clone(), bow.clone()];
        let rest = run(pattern.label(), &mesh, &su, guided_op(&lib, Some(6.0), p), Cutter::new(3.0, 3.0), &f, &pts);
        assert!(rest < 0.06, "{pattern:?}: Rest {rest}");
    }
}

#[test]
fn morphed_spiral_and_geodesic_cover_the_face() {
    let f = |x: f64, y: f64| -3.0 + 1.5 * (x / 9.0).sin() * (y / 8.0).cos();
    let mesh = smooth(&f, [0.0, 0.0], [60.0, 50.0], 90, -20.0);
    let su = Setup::new("S", [60.0, 50.0, 20.0]);
    let lib = ToolLibrary::standard(4150.0);
    let c = [[0.0, 0.0], [60.0, 0.0], [60.0, 50.0], [0.0, 50.0]];
    let edges: Vec<Vec<P3>> = (0..4).map(|i| edge_line(&f, c[i], c[(i + 1) % 4])).collect();
    let pts = grid([1.0, 1.0], [59.0, 49.0], 24);
    for climb in [true, false] {
        let mut p = GuidedParams::new(GuidedPattern::MorphedSpiral);
        p.stepover = Some(0.6);
        p.climb = climb;
        p.curves = edges.clone();
        let rest = run("Morph-Spirale", &mesh, &su, guided_op(&lib, Some(6.0), p), Cutter::new(3.0, 3.0), &f, &pts);
        assert!(rest < 0.06, "Spirale: Rest {rest}");
    }
    for curves in [edges.clone(), vec![edges[0].clone()]] {
        let mut p = GuidedParams::new(GuidedPattern::Geodesic);
        p.stepover = Some(0.6);
        p.curves = curves;
        let rest = run("Geodätisch", &mesh, &su, guided_op(&lib, Some(6.0), p), Cutter::new(3.0, 3.0), &f, &pts);
        assert!(rest < 0.08, "Geodätisch: Rest {rest}");
    }
}

/// Kegelstumpf mit steilen Wänden: stetig sinkend, ohne Eintauchen je Ebene.
#[test]
fn ramp_goes_down_the_wall_without_steps() {
    let f = |x: f64, y: f64| (-1.0 - 2.5 * ((x - 30.0).hypot(y - 30.0) - 12.0).max(0.0)).max(-15.0);
    let mesh = smooth(&f, [0.0, 0.0], [60.0, 60.0], 120, -20.0);
    let su = Setup::new("S", [60.0, 60.0, 20.0]);
    let lib = ToolLibrary::standard(4150.0);
    let wall: Vec<[f64; 2]> = (0..36).flat_map(|k| [12.6, 13.5, 14.5].map(|r| [30.0 + r * (f64::from(k) * 10.0).to_radians().cos(), 30.0 + r * (f64::from(k) * 10.0).to_radians().sin()])).collect();
    for climb in [true, false] {
        let mut p = GuidedParams::new(GuidedPattern::Ramp);
        p.stepover = Some(0.4);
        p.climb = climb;
        p.min_slope = 45.0;
        p.bottom = Some(-15.0);
        let op = guided_op(&lib, Some(6.0), p);
        let t0 = std::time::Instant::now();
        let c = program(su.clone(), vec![op.clone()]).compute_with(&lib, Some(&mesh)).unwrap();
        eprintln!("gerechnet in {:?}, {} Bewegungen", t0.elapsed(), c.sections[0].toolpath.moves.len());
        let pts = all_points(&c.sections[0].toolpath);
        for w in pts.windows(2).filter(|w| w[1].1 && !w[0].1).take(12) {
            let q = w[0].0;
            eprintln!("  hebt ab bei r {:.3} z {:.3} Winkel {:.0}", (q[0] - 30.0).hypot(q[1] - 30.0), q[2], (q[1] - 30.0).atan2(q[0] - 30.0).to_degrees());
        }
        let lifts = pts.windows(2).filter(|w| w[1].1 && !w[0].1).count();
        assert!(lifts <= 8, "hebt {lifts}-mal ab");
        let rest = run("Materialeinfahrt", &mesh, &su, op, Cutter::new(3.0, 3.0), &f, &wall);
        assert!(rest < 0.15, "Rest {rest}");
    }
}

/// 3D-Kontur (gab es schon): Kegel genau in der Mitte des Rasters – Ringe rissen auf und wurden mit
/// einer Geraden quer durchs Teil geschlossen.
#[test]
fn contour_rings_never_cut_across_the_part() {
    let f = |x: f64, y: f64| (-1.0 - 2.5 * ((x - 30.0).hypot(y - 30.0) - 12.0).max(0.0)).max(-15.0);
    let mesh = smooth(&f, [0.0, 0.0], [60.0, 60.0], 120, -20.0);
    let su = Setup::new("S", [60.0, 60.0, 20.0]);
    let lib = ToolLibrary::standard(4150.0);
    let p = program::Surface3DParams {
        pattern: program::SurfacePattern::Contour, top: None, bottom: Some(-15.0), stepover: Some(0.8), min_slope: 0.0, center: None, radius: None, tolerance: 0.02, stock_to_leave: 0.0, climb: true,
        crease: 20.0, steep_stepdown: None, shallow_parallel: false, avoid_flat: false, ref_tool: None, rest_min: 0.0, pencil_passes: 1,
    };
    let mut op = Operation::new("Kontur", ball(&lib, 6.0), OperationKind::Surface3D(p));
    op.linking = Some(solidjak_cam::linking::Linking::standard(6.0));
    let t0 = std::time::Instant::now();
    let c = program(su, vec![op]).compute_with(&lib, Some(&mesh)).unwrap();
    let g = gouge(&c.sections[0].toolpath, &mesh, Cutter::new(3.0, 3.0));
    eprintln!("3D-Kontur: tiefster Eingriff ins Modell {g:.4}, {:?}", t0.elapsed());
    assert!(g < 0.03, "Modell verletzt {g}");
}

/// Wie viele Absenkungen pro Sekunde (nur Anzeige).
#[test]
fn drop_speed() {
    let f = |x: f64, y: f64| (-1.0 - 2.5 * ((x - 30.0).hypot(y - 30.0) - 12.0).max(0.0)).max(-15.0);
    let mesh = smooth(&f, [0.0, 0.0], [60.0, 60.0], 120, -20.0);
    let mut buf = Vec::new();
    let t0 = std::time::Instant::now();
    let s: f64 = (0..50_000).filter_map(|k| mesh.drop_with(Cutter::new(3.0, 3.0), 15.0 + f64::from(k % 300) * 0.1, 15.0 + f64::from(k / 300) * 0.18, &mut buf)).sum();
    eprintln!("50 000 Absenkungen in {:?} ({} Dreiecke in der Nähe) {s:.1}", t0.elapsed(), buf.len());
}

/// Eckiger Zapfen, senkrechte Wände, Schaftfräser.
#[test]
fn ramp_round_a_square_boss() {
    let h = |x: f64, y: f64| -> Option<f64> { Some(if (20.0..=40.0).contains(&x) && (20.0..=40.0).contains(&y) { -1.0 } else { -9.0 }) };
    let mesh = height_mesh(&h, [0.0, 0.0], [60.0, 60.0], 0.25, -12.0);
    let su = Setup::new("S", [60.0, 60.0, 12.0]);
    let lib = ToolLibrary::standard(4150.0);
    let mut p = GuidedParams::new(GuidedPattern::Ramp);
    p.stepover = Some(1.0);
    p.bottom = Some(-9.0);
    let f = |x: f64, y: f64| h(x, y).unwrap();
    let near: Vec<[f64; 2]> = (0..=10).flat_map(|k| [[19.6, 20.0 + 2.0 * f64::from(k)], [40.4, 20.0 + 2.0 * f64::from(k)]]).collect();
    let rest = run("Zapfen", &mesh, &su, guided_op(&lib, None, p), Cutter::new(4.0, 0.0), &f, &near);
    assert!(rest < 0.05, "Rest {rest}");
}

/// Projektion: genau auf der Kante, 0,4 mm tief in zwei Durchgängen; ohne Modell geht es auch.
#[test]
fn trace_follows_the_edges() {
    let (mesh, su) = arch_part();
    let lib = ToolLibrary::standard(4150.0);
    let mut p = GuidedParams::new(GuidedPattern::Trace);
    // Zwei Kanten, die zusammenstoßen, die zweite verkehrt herum.
    p.curves = vec![edge_line(&arch, [10.0, 20.0], [30.0, 20.0]), edge_line(&arch, [50.0, 20.0], [30.0, 20.0])];
    p.axial_offset = -0.4;
    p.stepdown = Some(0.2);
    let mut op = Operation::new("Projektion", ball(&lib, 6.0), OperationKind::Guided(p));
    op.linking = None;
    let prog = program(su, vec![op]);
    let c = prog.compute_with(&lib, Some(&mesh)).unwrap();
    let cut: Vec<P3> = all_points(&c.sections[0].toolpath).into_iter().filter(|(q, r)| !r && (q[1] - 20.0).abs() < 1e-6).map(|(q, _)| q).collect();
    let low = cut.iter().map(|q| q[2] - arch(q[0], 20.0)).fold(f64::INFINITY, f64::min);
    let ends = cut.iter().fold((f64::MAX, f64::MIN), |a, q| (a.0.min(q[0]), a.1.max(q[0])));
    eprintln!("Projektion: tiefste Stelle {low:.3}, von X {:.2} bis {:.2}, {:?}", ends.0, ends.1, c.warnings);
    assert!((low + 0.4).abs() < 0.02 && (ends.0 - 10.0).abs() < 1e-6 && (ends.1 - 50.0).abs() < 1e-6);
    let (nc, marks) = solidjak_cam::ncread::of_program(&prog, &c, &Default::default()).unwrap();
    let tl = stocksim::Timeline::from_nc(&prog.machine, &c.sections, &nc, &marks, 0.5, 3_000_000).unwrap();
    let cuts: Vec<stocksim::SimCutter> = tl.sections.iter().map(stocksim::SimCutter::of_part).collect();
    let mut zm = stocksim::ZMap::new(&prog.setup.stock, 0.15, 4_000_000, Some(std::sync::Arc::new(mesh)));
    let mut probs = Vec::new();
    zm.run(&tl, &cuts, 0, tl.steps.len(), &mut probs);
    assert!(probs.is_empty(), "{:?}", probs.first().map(|p| &p.what));
}

#[test]
fn clear_messages_instead_of_wrong_paths() {
    let (mesh, su) = arch_part();
    let lib = ToolLibrary::standard(4150.0);
    let line = edge_line(&arch, [0.0, 0.0], [60.0, 0.0]);
    for (pattern, curves, face, want) in [
        (GuidedPattern::Morph, vec![line.clone()], None, "genau zwei"),
        (GuidedPattern::MorphedSpiral, vec![line.clone()], None, "nicht geschlossen"),
        (GuidedPattern::Flow, vec![], Some(2), "senkrecht"),
        (GuidedPattern::Flow, vec![], Some(99), "neu anklicken"),
        (GuidedPattern::Geodesic, vec![], None, "anklicken"),
        (GuidedPattern::Trace, vec![], None, "anklicken"),
    ] {
        let mut p = GuidedParams::new(pattern);
        (p.curves, p.face) = (curves, face);
        let e = program(su.clone(), vec![guided_op(&lib, Some(6.0), p)]).compute_with(&lib, Some(&mesh)).err().unwrap_or_default();
        assert!(e.contains(want), "{pattern:?}: „{e}“");
    }
}

/// Der schnellere Drop-Cutter gibt dieselben Höhen wie das Prüfen jedes einzelnen Dreiecks.
#[test]
fn fast_drop_equals_checking_every_triangle() {
    let f = |x: f64, y: f64| -3.0 + 1.5 * (x / 4.0).sin() * (y / 3.0).cos();
    let mesh = smooth(&f, [0.0, 0.0], [24.0, 20.0], 24, -12.0);
    let single: Vec<TriMesh> = mesh.tris.iter().map(|t| TriMesh::new(vec![*t])).collect();
    let mut buf = Vec::new();
    for cut in [Cutter::new(3.0, 3.0), Cutter::new(4.0, 0.0), Cutter::new(4.0, 1.0)] {
        for k in 0..250 {
            let (x, y) = (-5.0 + f64::from(k * 7919 % 3400) / 100.0, -5.0 + f64::from(k * 104_729 % 3000) / 100.0);
            let all = single.iter().filter_map(|m| m.drop_with(cut, x, y, &mut Vec::new())).max_by(f64::total_cmp);
            let fast = mesh.drop_with(cut, x, y, &mut buf);
            assert!(all.is_some() == fast.is_some() && all.zip(fast).is_none_or(|(a, b)| (a - b).abs() < 1e-9), "{cut:?} {x} {y}: {all:?} {fast:?}");
        }
    }
}

/// Kugelfräser an einer schrägen Kante: die Formel gegen feines Abtasten.
#[test]
fn ball_on_an_edge_is_exact() {
    let mut buf = Vec::new();
    for k in 0..400u32 {
        let v = |n: u32| f64::from(k.wrapping_mul(n) % 1000) / 1000.0;
        // Sehr schmales Dreieck: praktisch nur seine Kante.
        let (a, b) = ([v(7919) * 8.0 - 4.0, v(104_729) * 8.0 - 4.0, v(1299) * 6.0], [v(3571) * 8.0 - 4.0, v(6007) * 8.0 - 4.0, v(911) * 6.0]);
        let m = TriMesh::new(vec![[a, b, [a[0] + 1e-7, a[1] - 1e-7, a[2]]]]);
        let r = 3.0;
        let want = (0..=40_000)
            .filter_map(|i| {
                let t = f64::from(i) / 40_000.0;
                let q = [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1]), a[2] + t * (b[2] - a[2])];
                let d2 = q[0] * q[0] + q[1] * q[1];
                (d2 <= r * r).then(|| q[2] - r + (r * r - d2).sqrt())
            })
            .fold(f64::NEG_INFINITY, f64::max);
        if want.is_finite() && !m.is_empty() {
            let got = m.drop_with(Cutter::new(r, r), 0.0, 0.0, &mut buf).unwrap();
            assert!((got - want).abs() < 2e-3 && got >= want - 1e-5, "{k}: {got} statt {want}");
        }
    }
}

/// Die Rundung R18 an der Kante eines Blocks 100 × 60 × 25 (Fläche 1, unten senkrecht auslaufend,
/// oben eben auf Fläche 2): so ein Teil war im Bild, in dem unten ein Streifen stehen blieb.
fn rounded() -> (TriMesh, Setup, Vec<(P3, P3)>) {
    rounded_of(60)
}

fn rounded_of(facets: usize) -> (TriMesh, Setup, Vec<(P3, P3)>) {
    let (mut t, mut id) = (Vec::new(), Vec::new());
    let mut quad = |a: P3, b: P3, c: P3, d: P3, k: u32| {
        t.push([a, b, c]);
        t.push([a, c, d]);
        id.extend([k, k]);
    };
    let on = |w: f64, r: f64| (18.0 - r * w.cos(), -18.0 + r * w.sin());
    let half = std::f64::consts::FRAC_PI_2;
    let ring: Vec<(f64, f64)> = (0..=facets).map(|k| on(half * k as f64 / facets as f64, 18.0)).collect();
    for w in ring.windows(2) {
        let ((y0, z0), (y1, z1)) = (w[0], w[1]);
        quad([0.0, y0, z0], [100.0, y0, z0], [100.0, y1, z1], [0.0, y1, z1], 1);
        for (x, k) in [(0.0, 3), (100.0, 4)] {
            quad([x, y0, z0], [x, y1, z1], [x, y1, -25.0], [x, y0, -25.0], k);
        }
    }
    quad([0.0, 18.0, 0.0], [100.0, 18.0, 0.0], [100.0, 60.0, 0.0], [0.0, 60.0, 0.0], 2);
    for (x, k) in [(0.0, 3), (100.0, 4)] {
        quad([x, 18.0, 0.0], [x, 60.0, 0.0], [x, 60.0, -25.0], [x, 18.0, -25.0], k);
    }
    quad([0.0, 0.0, -25.0], [100.0, 0.0, -25.0], [100.0, 0.0, -18.0], [0.0, 0.0, -18.0], 5);
    quad([0.0, 60.0, -25.0], [100.0, 60.0, -25.0], [100.0, 60.0, 0.0], [0.0, 60.0, 0.0], 6);
    quad([0.0, 0.0, -25.0], [0.0, 60.0, -25.0], [100.0, 60.0, -25.0], [100.0, 0.0, -25.0], 7);
    // Punkte der Rundung mit ihrer Richtung nach außen, bis dicht an alle vier Ränder.
    let pts = (0..=40)
        .flat_map(|i| (0..=60).map(move |k| (0.2 + 99.6 * f64::from(i) / 40.0, half * (0.02 + 0.98 * f64::from(k) / 60.0))))
        .map(|(x, w)| {
            let (y, z) = on(w, 18.0);
            ([x, y, z], [0.0, -w.cos(), w.sin()])
        })
        .collect();
    (TriMesh::with_faces(t, id), Setup::new("S", [100.0, 60.0, 25.0]), pts)
}

/// Größter Abstand, den das Werkzeug zu einem der Punkte lässt (auf der Fläche gemessen).
fn left_over(tp: &solidjak_cam::toolpath::Toolpath, cut: Cutter, pts: &[(P3, P3)]) -> (f64, P3) {
    let path: Vec<P3> = all_points(tp).into_iter().filter(|(_, rapid)| !rapid).map(|(q, _)| q).collect();
    let mut worst = (f64::NEG_INFINITY, [0.0; 3]);
    for (p, n) in pts {
        let mut best = f64::INFINITY;
        for q in &path {
            // Kugel oder Torus: Abstand des Punktes zur Ecke des Fräsers, minus Eckenradius.
            let (dx, dy) = (p[0] - q[0], p[1] - q[1]);
            let side = (dx.hypot(dy) - (cut.radius - cut.corner)).max(0.0);
            let d = side.hypot(p[2] - q[2] - cut.corner) - cut.corner;
            best = best.min(d);
        }
        let _ = n;
        if best > worst.0 {
            worst = (best, *p);
        }
    }
    worst
}

#[test]
fn a_rounded_edge_is_clean_down_to_its_border() {
    let (mesh, su, pts) = rounded();
    let lib = ToolLibrary::standard(4150.0);
    let line = |y: f64, z: f64| vec![[0.0, y, z], [100.0, y, z]];
    let (low, high) = (line(0.0, -18.0), line(18.0, 0.0));
    let arc = |x: f64| (0..=60).map(|k| std::f64::consts::FRAC_PI_2 * f64::from(k) / 60.0).map(|w| [x, 18.0 - 18.0 * w.cos(), -18.0 + 18.0 * w.sin()]).collect::<Vec<P3>>();
    let mut bad = Vec::new();
    for pattern in [GuidedPattern::Morph, GuidedPattern::Blend, GuidedPattern::Flow, GuidedPattern::MorphedSpiral, GuidedPattern::Geodesic] {
        for (d, ball) in [(6.0, true), (10.0, true), (8.0, false)] {
            let mut p = GuidedParams::new(pattern);
            p.stepover = Some(0.5);
            match pattern {
                GuidedPattern::Flow => p.face = Some(1),
                GuidedPattern::MorphedSpiral => p.curves = vec![low.clone(), arc(100.0), high.clone(), arc(0.0)],
                GuidedPattern::Geodesic => {
                    p.curves = vec![high.clone()];
                    p.distance = Some(40.0);
                }
                _ => p.curves = vec![low.clone(), high.clone()],
            }
            let t = std::time::Instant::now();
            let c = program(su.clone(), vec![guided_op(&lib, ball.then_some(d), p)]).compute_with(&lib, Some(&mesh)).unwrap_or_else(|e| panic!("{pattern:?}: {e}"));
            let took = t.elapsed().as_secs_f64();
            let tp = &c.sections[0].toolpath;
            let cut = Cutter::new(d / 2.0, if ball { d / 2.0 } else { 0.0 });
            let (g, (rest, at)) = (gouge(tp, &mesh, cut), left_over(tp, cut, &pts));
            let long: f64 = all_points(tp).windows(2).filter(|w| !w[1].1).map(|w| (0..3).map(|k| (w[0].0[k] - w[1].0[k]).powi(2)).sum::<f64>().sqrt()).sum();
            let ys = all_points(tp).iter().filter(|q| !q.1).fold((f64::INFINITY, f64::NEG_INFINITY), |a, q| (a.0.min(q.0[1]), a.1.max(q.0[1])));
            eprintln!("{pattern:?} Ø{d} Kugel={ball}: Rest {rest:.3} bei {at:.1?}, Eingriff {g:.4}, Weg {long:.0} mm, Y {:.2}…{:.2}, {took:.1} s", ys.0, ys.1);
            // Ein Schaftfräser lässt am Hang Stufen, so hoch wie die Zustellung sie macht.
            if rest > if ball { 0.05 } else { 0.4 } || g > 0.03 {
                bad.push(format!("{pattern:?} Ø{d} Kugel={ball}: Rest {rest:.3}, Eingriff {g:.4}"));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

/// Mit Aufmaß 0,1 und Rohteil genau so hoch wie das Teil: die obere Kante der Rundung zählt trotzdem
/// (Geodätisch), und überall bleiben 0,1 mm stehen, auch unten am Rand.
#[test]
fn stock_to_leave_is_even_down_to_the_border() {
    let (mesh, su, mut pts) = rounded();
    // Ganz oben reicht das Aufmaß bis an die Oberseite des Rohteils: dort ist nichts zu fräsen.
    pts.retain(|(q, _)| q[2] < -0.3);
    let lib = ToolLibrary::standard(4150.0);
    let (low, high) = (vec![[0.0, 0.0, -18.0], [100.0, 0.0, -18.0]], vec![[0.0, 18.0, 0.0], [100.0, 18.0, 0.0]]);
    for pattern in [GuidedPattern::Morph, GuidedPattern::Blend, GuidedPattern::Flow, GuidedPattern::Geodesic] {
        let mut p = GuidedParams::new(pattern);
        p.stepover = Some(0.5);
        p.stock_to_leave = 0.1;
        match pattern {
            GuidedPattern::Flow => p.face = Some(1),
            GuidedPattern::Geodesic => p.curves = vec![high.clone()],
            _ => p.curves = vec![low.clone(), high.clone()],
        }
        let c = program(su.clone(), vec![guided_op(&lib, Some(6.0), p)]).compute_with(&lib, Some(&mesh)).unwrap_or_else(|e| panic!("{pattern:?}: {e}"));
        let cut = Cutter::new(3.0, 3.0);
        let (g, (rest, at)) = (gouge(&c.sections[0].toolpath, &mesh, cut), left_over(&c.sections[0].toolpath, cut, &pts));
        eprintln!("{pattern:?} Aufmaß 0,1: Rest {rest:.3} bei {at:.1?}, Eingriff {g:.4}");
        assert!(g < -0.05 && rest < 0.16, "{pattern:?}: Rest {rest}, Eingriff {g}");
    }
}

/// An den kurzen Seiten (quer zur Rundung) braucht es keinen Überstand – auch dicht an der Ecke
/// nicht, wo die lange Seite ihn braucht, und auch nicht bei grob geteilten Modellen.
#[test]
fn no_overhang_where_none_is_needed() {
    let lib = ToolLibrary::standard(4150.0);
    for n in [60, 10] {
        let (mesh, su, _) = rounded_of(n);
        let arc = |x: f64| (0..=n).map(|k| std::f64::consts::FRAC_PI_2 * k as f64 / n as f64).map(|w| [x, 18.0 - 18.0 * w.cos(), -18.0 + 18.0 * w.sin()]).collect::<Vec<P3>>();
        for pattern in [GuidedPattern::MorphedSpiral, GuidedPattern::Geodesic, GuidedPattern::Morph, GuidedPattern::Blend] {
            let mut p = GuidedParams::new(pattern);
            p.stepover = Some(0.5);
            let (low, high) = (vec![[0.0, 0.0, -18.0], [100.0, 0.0, -18.0]], vec![[0.0, 18.0, 0.0], [100.0, 18.0, 0.0]]);
            p.curves = match pattern {
                GuidedPattern::MorphedSpiral => vec![low, arc(100.0), high, arc(0.0)],
                GuidedPattern::Geodesic => vec![high],
                _ => vec![low, high],
            };
            let c = program(su.clone(), vec![guided_op(&lib, Some(6.0), p)]).compute_with(&lib, Some(&mesh)).unwrap();
            let most = all_points(&c.sections[0].toolpath).iter().filter(|q| !q.1).map(|(q, _)| (-q[0]).max(q[0] - 100.0)).fold(f64::NEG_INFINITY, f64::max);
            assert!(most < 0.5, "{pattern:?}, {n} Stücke: {most:.2} mm über die kurze Seite");
        }
    }
}

/// Kein Abtauchen neben dem Teil: am Rand einen Radius daneben, egal wie viel größer das Rohteil ist.
#[test]
fn never_dives_beside_the_part() {
    use solidjak_cam::program::{Surface3DParams, SurfacePattern};
    let lib = ToolLibrary::standard(4150.0);
    let (low, high) = (vec![[0.0, 0.0, -18.0], [100.0, 0.0, -18.0]], vec![[0.0, 18.0, 0.0], [100.0, 18.0, 0.0]]);
    let mut bad = Vec::new();
    for margin in [0.0, 2.0, 6.0] {
        let (mesh, mut su, _) = rounded();
        su.stock = Stock { min: [-margin, -margin, -25.0], max: [100.0 + margin, 60.0 + margin, 1.0] };
        for (t, r, corner) in [(flat(&lib, 8.0), 4.0, 0.0), (ball(&lib, 6.0), 3.0, 3.0)] {
            let mut ops: Vec<(String, OperationKind, bool)> = Vec::new();
            for angle in [0.0, 90.0, 30.0] {
                ops.push((format!("Parallel {angle}°"), OperationKind::Parallel3D(Parallel3DParams { top: None, bottom: None, stepover: Some(1.0), angle, tolerance: 0.01, both_ways: true, silhouette: false, stock_to_leave: 0.0, skip_flat: true }), true));
            }
            for pattern in [SurfacePattern::Spiral, SurfacePattern::Radial, SurfacePattern::Scallop] {
                ops.push((pattern.label().into(), OperationKind::Surface3D(Surface3DParams { pattern, top: None, bottom: None, stepover: Some(1.0), min_slope: 0.0, center: None, radius: None, tolerance: 0.01, stock_to_leave: 0.0, climb: true, crease: 20.0, steep_stepdown: None, shallow_parallel: false, avoid_flat: false, ref_tool: None, rest_min: 0.0, pencil_passes: 1 }), true));
            }
            for pattern in [GuidedPattern::Morph, GuidedPattern::Blend, GuidedPattern::Flow, GuidedPattern::Geodesic] {
                for overlap in [0.0, r, r + 1.5] {
                    let mut p = GuidedParams::new(pattern);
                    p.stepover = Some(1.0);
                    p.overlap = overlap;
                    match pattern {
                        GuidedPattern::Flow => p.face = Some(1),
                        GuidedPattern::Geodesic => p.curves = vec![high.clone()],
                        _ => p.curves = vec![low.clone(), high.clone()],
                    }
                    ops.push((format!("{} Überlauf {overlap}", pattern.label()), OperationKind::Guided(p), false));
                }
            }
            for (name, kind, outside) in ops {
                let mut op = Operation::new(&name, t, kind);
                op.linking = Some(solidjak_cam::linking::Linking::standard(2.0 * r));
                if outside {
                    op.limits = Some(Limits { mode: BoundaryMode::Silhouette, containment: Containment::Outside, ..Default::default() });
                }
                let c = program(su.clone(), vec![op]).compute_with(&lib, Some(&mesh)).unwrap_or_else(|e| panic!("{name}: {e}"));
                let g = gouge(&c.sections[0].toolpath, &mesh, Cutter::new(r, corner));
                // Tiefer als die Unterkante der Rundung (Kugel: ihre Spitze einen Radius tiefer) geht es nie.
                let deep = all_points(&c.sections[0].toolpath).iter().map(|q| q.0).min_by(|a, b| a[2].total_cmp(&b[2])).unwrap();
                if deep[2] < -18.0 - corner - 0.05 || g > 0.03 {
                    bad.push(format!("Rohteil +{margin}, r {r}: {name} bis {deep:.2?}, Eingriff {g:.3}"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// 23 (JAK 25.12.): das Aufmaß bleibt an den Wänden stehen – auch wenn neben dem Teil nur ein
/// schmaler Streifen Rohteil ist (dort lief die Wandrunde schräg und schnitt bis 0,1 mm ins Teil).
/// 29: je Fräser und Hälfte der Ränder ein Test, damit sie nebeneinander laufen.
#[test]
fn roughing_keeps_the_stock_beside_narrow_strips_6a() {
    narrow_strips(6.0, &[0.5, 1.0, 1.5, 2.0]);
}
#[test]
fn roughing_keeps_the_stock_beside_narrow_strips_6b() {
    narrow_strips(6.0, &[2.5, 3.0, 5.0, 10.0]);
}
#[test]
fn roughing_keeps_the_stock_beside_narrow_strips_8a() {
    narrow_strips(8.0, &[0.5, 1.0, 1.5, 2.0]);
}
#[test]
fn roughing_keeps_the_stock_beside_narrow_strips_8b() {
    narrow_strips(8.0, &[2.5, 3.0, 5.0, 10.0]);
}
#[test]
fn roughing_keeps_the_stock_beside_narrow_strips_12a() {
    narrow_strips(12.0, &[0.5, 1.0, 1.5, 2.0]);
}
#[test]
fn roughing_keeps_the_stock_beside_narrow_strips_12b() {
    narrow_strips(12.0, &[2.5, 3.0, 5.0, 10.0]);
}


fn narrow_strips(d: f64, margins: &[f64]) {
    use solidjak_cam::program::Rough3DParams;
    let lib = ToolLibrary::standard(4150.0);
    let mut bad = Vec::new();
    for &margin in margins {
        {
            let (t, r) = (flat(&lib, d), d / 2.0);
            for (adaptive, radial) in [(true, 0.0), (true, 0.3), (true, 1.0), (false, 0.0), (false, 0.3)] {
                let (mesh, mut su, _) = rounded();
                su.stock = Stock { min: [-margin, -margin, -25.0], max: [100.0 + margin, 60.0 + margin, 1.0] };
                let p = Rough3DParams { adaptive, top: None, bottom: None, stepdown: Some(4.0), stepover: Some(2.0), stock_radial: radial, stock_axial: 0.2, tolerance: 0.02, ramp_angle: 2.0, climb: true, fine_stepdown: None };
                let name = format!("Rohteil +{margin}, r {r}, adaptiv {adaptive}, Aufmaß {radial}");
                let c = match program(su, vec![Operation::new(&name, t, OperationKind::Rough3D(p))]).compute_with(&lib, Some(&mesh)) {
                    Ok(c) => c,
                    Err(e) => {
                        bad.push(format!("{name}: {e}"));
                        continue;
                    }
                };
                // Mit dem Aufmaß (bis auf 0,03 mm) darf das Werkzeug nirgends ins Teil.
                let mut buf = Vec::new();
                let mut side = |by: f64| {
                    // Das Aufmaß gilt senkrecht zur Fläche (rundum gewachsenes Werkzeug).
                    let cut = Cutter::new(r - by, 0.0).grown(radial);
                    all_points(&c.sections[0].toolpath).iter().filter_map(|(q, rapid)| mesh.drop_with(cut, q[0], q[1], &mut buf).map(|t| (t - q[2], *q, *rapid))).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap()
                };
                let g = side(0.03);
                if g.0 > 0.05 {
                    bad.push(format!("{name}: {g:.3?}; bei 0,05 seitlich {:.3}, bei 0,1 {:.3}", side(0.05).0, side(0.1).0));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} Fälle: {bad:#?}", bad.len());
}

/// Dasselbe an JAKs Platte (Taschen, Löcher, Absätze), auch mit wenig Rohteil daneben.
#[test]
fn roughing_keeps_the_stock_on_the_plate() {
    use solidjak_cam::program::Rough3DParams;
    let lib = ToolLibrary::standard(4150.0);
    let mut bad = Vec::new();
    for margin in [1.0, 2.0] {
        {
            let (t, r) = (flat(&lib, 6.0), 3.0);
            for (adaptive, radial) in [(true, 0.3), (true, 0.0), (false, 0.3)] {
                let (mesh, mut su) = jak_plate();
                su.stock = Stock { min: [mesh.min[0] - margin, mesh.min[1] - margin, mesh.min[2]], max: [mesh.max[0] + margin, mesh.max[1] + margin, mesh.max[2] + 1.0] };
                let p = Rough3DParams { adaptive, top: None, bottom: None, stepdown: Some(4.0), stepover: Some(2.0), stock_radial: radial, stock_axial: 0.2, tolerance: 0.02, ramp_angle: 2.0, climb: true, fine_stepdown: None };
                let name = format!("Rohteil +{margin}, r {r}, adaptiv {adaptive}, Aufmaß {radial}");
                let c = program(su, vec![Operation::new(&name, t, OperationKind::Rough3D(p))]).compute_with(&lib, Some(&mesh)).unwrap();
                let cut = Cutter::new(r - 0.03, 0.0).grown(radial);
                let mut buf = Vec::new();
                let g = all_points(&c.sections[0].toolpath).iter().step_by(25).filter_map(|(q, rapid)| mesh.drop_with(cut, q[0], q[1], &mut buf).map(|t| (t - q[2], *q, *rapid))).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
                if g.0 > 0.05 {
                    bad.push(format!("{name}: {g:.3?}"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} Fälle: {bad:#?}", bad.len());
}

/// JAKs Bogen mit seinen Werten: Schruppen Ø8 (Zustellung 2, Aufmaß 0,3/0,2), dann Parallel mit
/// demselben Schaftfräser – die Simulation meldet nichts.
#[test]
fn jak_arch_simulates_without_messages() {
    use solidjak_cam::program::Rough3DParams;
    let lib = ToolLibrary::standard(4150.0);
    let mut bad = Vec::new();
    for (margin, stepdown) in [(2.0, 2.0), (2.0, 0.5), (0.5, 2.0), (5.0, 2.0)] {
        let (mesh, mut su, _) = rounded();
        su.stock = Stock { min: [-margin, -margin, -25.0], max: [100.0 + margin, 60.0 + margin, 1.0] };
        let t = flat(&lib, 8.0);
        let mut rough = Operation::new("Adaptiv", t, OperationKind::Rough3D(Rough3DParams { adaptive: true, top: None, bottom: None, stepdown: Some(stepdown), stepover: Some(2.0), stock_radial: 0.3, stock_axial: 0.2, tolerance: 0.02, ramp_angle: 2.0, climb: true, fine_stepdown: None }));
        rough.linking = Some(solidjak_cam::linking::Linking::standard(8.0));
        let mut fine = Operation::new("Parallel", t, OperationKind::Parallel3D(Parallel3DParams { top: None, bottom: None, stepover: Some(1.0), angle: 0.0, tolerance: 0.01, both_ways: true, silhouette: false, stock_to_leave: 0.0, skip_flat: true }));
        fine.linking = Some(solidjak_cam::linking::Linking::standard(8.0));
        fine.limits = Some(Limits { mode: BoundaryMode::Silhouette, containment: Containment::Outside, ..Default::default() });
        let p = program(su, vec![rough, fine]);
        let c = p.compute_with(&lib, Some(&mesh)).unwrap();
        for m in problems(&p, &c, &mesh) {
            bad.push(format!("Rohteil +{margin}, Tiefe {stepdown}: {m}"));
        }
    }
    assert!(bad.is_empty(), "{} Meldungen: {:#?}", bad.len(), &bad[..bad.len().min(20)]);
}

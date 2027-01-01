//! Solid JAK 22 (JAK 24.12.2026): Bohrer-Bibliothek, glatte Schruppwände, Ecken, niedrige
//! Inseln, Parallel ohne ebene Flächen, enge Nuten, HSC-Kontur, zweite Aufspannung.

mod common;
#[allow(unused_imports)]
use common::*;
use solidjak_cam::*;
use solidjak_cam::program::{Surface3DParams, SurfacePattern};
use solidjak_cam::stocksim::{SimCutter, Timeline, ZMap};

/// Durchgangsbohrer kommen dazu, die alten Nummern bleiben.
#[test]
fn the_library_has_clearance_drills_and_keeps_its_numbers() {
    let lib = ToolLibrary::standard(4150.0);
    assert!(lib.duplicate_numbers().is_empty());
    // Bis T21 wie vorher (JAKs Dateien zeigen auf diese Nummern).
    let kern: Vec<(u32, f64)> = lib.tools.iter().filter(|t| t.kind == ToolKind::Drill && t.description.contains("Kernloch")).map(|t| (t.number, t.diameter)).collect();
    assert_eq!(kern, vec![(11, 3.3), (12, 4.2), (13, 5.0), (14, 6.8), (15, 8.5), (16, 10.2)]);
    assert_eq!(lib.tools.iter().filter(|t| t.number <= 21).count(), 21);
    for d in [3.4, 4.5, 5.5, 6.6, 9.0, 11.0, 13.5] {
        let t = lib.tools.iter().find(|t| t.kind == ToolKind::Drill && (t.diameter - d).abs() < 1e-9).unwrap_or_else(|| panic!("kein Bohrer Ø{d}"));
        assert!(t.number > 21 && t.description.contains("Durchgang"), "{}", t.description);
    }
}

/// Platte 60 × 60 mit Zapfen 20 × 20 (Z −8 bis 0), Rohteil 60 × 60 × 10.
fn boss_part() -> (solidjak_cam::surface::TriMesh, Setup) {
    let h = |x: f64, y: f64| -> Option<f64> { Some(if (20.0..=40.0).contains(&x) && (20.0..=40.0).contains(&y) { 0.0 } else { -8.0 }) };
    (height_mesh(&h, [0.0, 0.0], [60.0, 60.0], 0.25, -10.0), Setup::new("S", [60.0, 60.0, 10.0]))
}

/// Abstand der Werkzeugmitte vom Zapfen (außen positiv) auf allen Schnittbewegungen unter Z −1:
/// (kleinster Abstand überall, größte X-Stelle links am Zapfen in der Mitte).
fn wall_gap(tp: &solidjak_cam::toolpath::Toolpath) -> (f64, f64) {
    let dist = |q: [f64; 2]| {
        let dx = (20.0 - q[0]).max(q[0] - 40.0).max(0.0);
        let dy = (20.0 - q[1]).max(q[1] - 40.0).max(0.0);
        dx.hypot(dy)
    };
    let (mut min, mut left) = (f64::MAX, f64::MIN);
    let mut at = [0.0f64; 3];
    for mv in &tp.expanded().moves {
        let (q, cut) = match mv {
            solidjak_cam::toolpath::Move::Rapid(q) => (*q, false),
            solidjak_cam::toolpath::Move::Linear { to, .. } | solidjak_cam::toolpath::Move::Arc { to, .. } => (*to, true),
            _ => continue,
        };
        if cut && q[2] < -1.0 && at[2] < -1.0 {
            for k in 0..=20 {
                let f = k as f64 / 20.0;
                let p = [at[0] + f * (q[0] - at[0]), at[1] + f * (q[1] - at[1])];
                min = min.min(dist(p));
                if (26.0..=34.0).contains(&p[1]) && p[0] < 20.0 {
                    left = left.max(p[0]);
                }
            }
        }
        at = q;
    }
    (min, 20.0 - left)
}

/// D2 (JAK 13.12.): die Schruppwand liegt genau auf Aufmaß – vorher im Raster bis ≈ 2 mm daneben.
#[test]
fn roughing_walls_sit_exactly_at_the_stock_to_leave() {
    let lib = ToolLibrary::standard(4150.0);
    let (mesh, su) = boss_part();
    for adaptive_on in [true, false] {
        let mut op = adaptive(&lib, 10.0);
        if let OperationKind::Rough3D(p) = &mut op.kind {
            p.adaptive = adaptive_on;
        }
        let c = program(su.clone(), vec![op]).compute_with(&lib, Some(&mesh)).unwrap();
        let (min, left) = wall_gap(&c.sections[0].toolpath);
        eprintln!("adaptiv {adaptive_on}: kleinster Abstand {min:.3}, links {left:.3} (soll 5,3)");
        assert!(min >= 5.3 - 0.01, "Zapfen angeschnitten: {min}");
        assert!((left - 5.3).abs() <= 0.03, "Wand nicht auf Aufmaß: {left}");
    }
}

/// Platte 60 × 40 mit scharfkantiger Tasche 40 × 20 × 6 (X 10–50, Y 10–30), Rohteil 60 × 40 × 10.
fn sharp_pocket() -> (solidjak_cam::surface::TriMesh, Setup) {
    let h = |x: f64, y: f64| -> Option<f64> { Some(if (10.0..=50.0).contains(&x) && (10.0..=30.0).contains(&y) { -6.0 } else { 0.0 }) };
    (height_mesh(&h, [0.0, 0.0], [60.0, 40.0], 0.25, -10.0), Setup::new("S", [60.0, 40.0, 10.0]))
}

fn surface(pattern: SurfacePattern, ref_tool: Option<u32>) -> Surface3DParams {
    Surface3DParams {
        pattern,
        top: None,
        bottom: None,
        stepover: Some(1.0),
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
    }
}

/// Ecken (JAK 24.12.: „Ecken-Restbearbeitung genau“): die Bahn in den Ecken liegt genau an den
/// Wänden (vorher im Raster bis eine Rasterweite davor) und schneidet nicht hinein.
#[test]
fn corner_rest_paths_sit_exactly_at_the_walls() {
    let lib = ToolLibrary::standard(4150.0);
    let (mesh, su) = sharp_pocket();
    let op = Operation::new("Ecken", flat(&lib, 5.0), OperationKind::Surface3D(surface(SurfacePattern::Corner, Some(flat(&lib, 12.0)))));
    let c = program(su, vec![op]).compute_with(&lib, Some(&mesh)).unwrap();
    // Abstand der Werkzeugmitte zu den Taschenwänden (innen positiv) und zur Eckstellung (12,5 | 12,5).
    let wall = |q: [f64; 3]| (q[0] - 10.0).min(50.0 - q[0]).min(q[1] - 10.0).min(30.0 - q[1]);
    let mut min_wall = f64::MAX;
    let mut best_corner = f64::MAX;
    let mut n = 0;
    for mv in &c.sections[0].toolpath.expanded().moves {
        if let solidjak_cam::toolpath::Move::Linear { to: q, .. } = mv
            && q[2] < -0.5
            && q[2] > -5.9
        {
            n += 1;
            min_wall = min_wall.min(wall(*q));
            best_corner = best_corner.min((q[0] - 12.5).hypot(q[1] - 12.5));
        }
    }
    eprintln!("{n} Punkte, kleinster Wandabstand {min_wall:.3} (soll 2,5), Ecke {best_corner:.3}");
    assert!(n > 10);
    assert!(min_wall >= 2.5 - 0.012, "schneidet in die Wand: {min_wall}");
    assert!(best_corner <= 0.03, "kommt nicht in die Ecke: {best_corner}");
}

/// 2D-Tasche mit einer niedrigeren Insel (JAK 24.12.): Tasche 60 × 34 × 6, Insel 15 × 15 nur
/// bis Z −3. Über der Insel wird geräumt, ab Z −3 bleibt sie stehen.
#[test]
fn a_pocket_clears_above_a_lower_island() {
    use solidjak_cam::program::PocketParams;
    let lib = ToolLibrary::standard(4150.0);
    let h = |x: f64, y: f64| -> Option<f64> {
        if (30.0..=45.0).contains(&x) && (20.0..=35.0).contains(&y) {
            return Some(-3.0);
        }
        Some(if (12.0..=72.0).contains(&x) && (10.0..=44.0).contains(&y) { -6.0 } else { 0.0 })
    };
    let mesh = height_mesh(&h, [0.0, 0.0], [84.0, 54.0], 0.25, -20.0);
    let su = Setup::new("S", [84.0, 54.0, 20.0]);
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
    op.more_shapes = vec![Shape::Rect { min: [30.0, 20.0], max: [45.0, 35.0], corner_radius: 0.0 }];
    let p = program(su, vec![op]);
    let c = p.compute_with(&lib, Some(&mesh)).unwrap();
    let hs = heights_after(&p, &c, &[[37.5, 27.5], [32.0, 22.0], [20.0, 27.0], [60.0, 40.0]]);
    eprintln!("Höhen nachher {hs:?}");
    assert!((hs[0] + 3.0).abs() < 0.05 && (hs[1] + 3.0).abs() < 0.05, "Insel oben geräumt bis Z −3: {hs:?}");
    assert!((hs[2] + 6.0).abs() < 0.05 && (hs[3] + 6.0).abs() < 0.05, "Tasche bis zum Boden: {hs:?}");
    let probs = problems(&p, &c, &mesh);
    assert!(probs.is_empty(), "{probs:?}");
}

/// Glatte Fläche `z = h(x, y)` (Dreiecke über einem Raster), ohne Wände – für Schlichttests
/// (die Stufen von [`height_mesh`] lassen das Nachlegen der Bahn an jeder Stufe teilen).
fn smooth_mesh(h: &dyn Fn(f64, f64) -> Option<f64>, lo: [f64; 2], hi: [f64; 2], s: f64) -> solidjak_cam::surface::TriMesh {
    let nx = ((hi[0] - lo[0]) / s).round() as usize;
    let ny = ((hi[1] - lo[1]) / s).round() as usize;
    let p = |i: usize, j: usize| {
        let (x, y) = (lo[0] + i as f64 * s, lo[1] + j as f64 * s);
        [x, y, h(x, y).unwrap_or(0.0)]
    };
    let mut t = Vec::new();
    for j in 0..ny {
        for i in 0..nx {
            t.push([p(i, j), p(i + 1, j), p(i + 1, j + 1)]);
            t.push([p(i, j), p(i + 1, j + 1), p(i, j + 1)]);
        }
    }
    solidjak_cam::surface::TriMesh::new(t)
}

/// Parallel lässt ganz ebene Flächen weg (JAK 24.12.): Kuppel R15 auf ebener Platte. Mit
/// „Ebene Flächen weglassen“ keine Bahn weit weg von der Kuppel, viel kürzer; ohne wie bisher.
#[test]
fn parallel_leaves_out_level_faces() {
    use solidjak_cam::program::Parallel3DParams;
    let lib = ToolLibrary::standard(4150.0);
    let h = |x: f64, y: f64| -> Option<f64> {
        let r = (x - 40.0).hypot(y - 30.0);
        Some(if r < 15.0 { -18.0 + (225.0 - r * r).sqrt() } else { -18.0 })
    };
    let mesh = smooth_mesh(&h, [0.0, 0.0], [80.0, 60.0], 0.5);
    let su = Setup::new("S", [80.0, 60.0, 20.0]);
    let run = |skip: bool| {
        let op = Operation::new(
            "Parallel",
            ball(&lib, 6.0),
            OperationKind::Parallel3D(Parallel3DParams { top: None, bottom: None, stepover: Some(1.0), angle: 0.0, tolerance: 0.05, both_ways: true, silhouette: false, stock_to_leave: 0.0, skip_flat: skip }),
        );
        let c = program(su.clone(), vec![op]).compute_with(&lib, Some(&mesh)).unwrap();
        let mut far = 0usize;
        let mut len = 0.0;
        let mut at = [0.0f64; 3];
        for mv in &c.sections[0].toolpath.expanded().moves {
            match mv {
                solidjak_cam::toolpath::Move::Linear { to, .. } => {
                    len += (to[0] - at[0]).hypot(to[1] - at[1]);
                    if (to[0] - 40.0).hypot(to[1] - 30.0) > 15.0 + 3.0 + 6.0 {
                        far += 1;
                    }
                    at = *to;
                }
                solidjak_cam::toolpath::Move::Rapid(q) | solidjak_cam::toolpath::Move::Arc { to: q, .. } => at = *q,
                _ => {}
            }
        }
        (far, len, c.warnings)
    };
    let (far_on, len_on, w_on) = run(true);
    let (far_off, len_off, _) = run(false);
    eprintln!("weglassen: {far_on} Punkte auf der Platte, {len_on:.0} mm; ohne: {far_off}, {len_off:.0} mm; {w_on:?}");
    assert_eq!(far_on, 0, "keine Bahn auf der ebenen Platte");
    assert!(far_off > 50, "ohne Häkchen wie bisher");
    assert!(len_on < 0.5 * len_off, "kürzer: {len_on:.0} / {len_off:.0}");
    assert!(w_on.iter().any(|w| w.contains("Flach")), "{w_on:?}");
}

/// Nut nur knapp breiter als der Fräser (JAK 24.12.): Ø10 in einer 11 mm breiten Nut fährt
/// fast als Vollnut, und es wird gemeldet; eine breite Tasche nicht. 29: statt mit halbem Vorschub
/// in voller Tiefe jetzt in so kleinen Tiefen, dass die Last die eingestellte bleibt. 30: flache
/// Schritte (bis ein Zehntel des Durchmessers) gehen in einem Zug, dafür langsamer: je Minute fällt
/// nie mehr Span als bei der eingestellten Last mit höchstens anderthalbfachem Vorschub.
#[test]
fn a_slot_barely_wider_than_the_tool_is_cut_gently_and_reported() {
    use solidjak_cam::program::Adaptive2DParams;
    let lib = ToolLibrary::standard(4150.0);
    let t = flat(&lib, 10.0);
    let feed = lib.get(t).unwrap().cutting.feed;
    let run = |w: f64, stepdown: f64| {
        let op = Operation::new(
            "Adaptiv2D",
            t,
            OperationKind::Adaptive2D(Adaptive2DParams {
                shape: Shape::Rect { min: [10.0, 20.0], max: [70.0, 20.0 + w], corner_radius: 0.0 },
                top: None,
                depth: 3.0,
                stepdown: Some(stepdown),
                stepover: None,
                stock_to_leave: 0.0,
                ramp_angle: 2.0,
                climb: true,
                stock_contours: false,
                tolerance: 0.01,
                order_by_depth: true,
                open_sides: false,
            }),
        );
        let c = program(Setup::new("S", [80.0, 60.0, 10.0]), vec![op]).compute(&lib).unwrap();
        let feeds: Vec<f64> = c.sections[0].toolpath.moves.iter().filter_map(|m| if let solidjak_cam::toolpath::Move::Linear { to, feed } = m { (to[2] < -0.1).then_some(*feed) } else { None }).collect();
        let cutter = SimCutter::of(&c.sections[0].tool);
        let mut rest = solidjak_cam::linking::Rest::new(&Setup::new("S", [80.0, 60.0, 10.0]).stock);
        let bites = solidjak_cam::load::measure(&c.sections[0].toolpath, &mut rest, &cutter);
        let chips = bites.iter().filter(|b| !b.rapid && b.len() > 0.1).map(|b| b.volume / b.len() * b.feed).fold(0.0, f64::max);
        (feeds, c.warnings, solidjak_cam::load::summary(&bites, 5.0).peak, chips)
    };
    let wide = lib.get(t).unwrap().cutting.stepover * 10.0;
    let (_, w_slot, load, chips) = run(11.0, 1.0);
    assert!(load <= 1.05 * 10.0 && chips <= 1.1 * 1.5 * wide * feed, "flach: Last {load:.2} mm², {chips:.0} mm³/min");
    // Tiefer eingestellt: nicht in voller Breite, die Last bleibt die eingestellte.
    let (_, _, load, _) = run(11.0, 3.0);
    assert!(load <= 1.3 * wide * 3.0, "tief: Last {load:.2} mm² statt {:.2}", wide * 3.0);
    assert!(w_slot.iter().any(|w| w.contains("knapp breiter als Ø10")), "{w_slot:?}");
    let (f_wide, w_wide, ..) = run(30.0, 1.0);
    assert!(!w_wide.iter().any(|w| w.contains("knapp breiter")), "{w_wide:?}");
    assert!(f_wide.iter().any(|f| (*f - feed).abs() < 1e-6));
}

/// HSC-Kontur mit weniger Rückzügen (JAK 24.12.): Platte mit Zapfen R10 (senkrechte Wand,
/// HSC-Kontur lässt sie aus – die Ringe enden dort). Zum nächsten Stück geht es nur so hoch wie
/// nötig statt jedes Mal auf die Rückzugshöhe; nach dem Schruppen ohne Kollision.
#[test]
fn scallop_links_low_instead_of_full_retracts() {
    let lib = ToolLibrary::standard(4150.0);
    let h = |x: f64, y: f64| -> Option<f64> { Some(if (x - 30.0).hypot(y - 30.0) <= 10.0 { -2.0 } else { -10.0 }) };
    let mesh = height_mesh(&h, [0.0, 0.0], [60.0, 60.0], 0.25, -20.0);
    let su = Setup::new("S", [60.0, 60.0, 20.0]);
    let mut hsc = Operation::new("HSC", ball(&lib, 6.0), OperationKind::Surface3D(Surface3DParams { stepover: Some(1.5), ..surface(SurfacePattern::Scallop, None) }));
    hsc.linking = Some(solidjak_cam::linking::Linking::standard(6.0));
    let p = program(su.clone(), vec![adaptive(&lib, 10.0), hsc]);
    let c = p.compute_with(&lib, Some(&mesh)).unwrap();
    let tp = &c.sections[1].toolpath;
    let full = tp.moves.iter().filter(|m| matches!(m, solidjak_cam::toolpath::Move::Rapid(q) if q[2] >= su.retract - 1e-6)).count();
    let links = tp.moves.windows(2).filter(|w| matches!((&w[0], &w[1]), (solidjak_cam::toolpath::Move::Linear { .. }, solidjak_cam::toolpath::Move::Rapid(_)))).count();
    eprintln!("{links} Verbindungen, {full} Eilgänge auf Rückzugshöhe");
    assert!(links >= 4, "{links}");
    assert!(full * 2 <= links, "zu viele volle Rückzüge: {full} von {links}");
    let probs = problems(&p, &c, &mesh);
    assert!(probs.is_empty(), "{probs:?}");
}

/// Hohlkehle mit mehreren Durchgängen (JAK 24.12.): Klotz 20 × 20 × 8 auf der Platte, Kugel Ø6.
/// Mit 3 Durchgängen: die Bahn in der Kehle (3 mm von der Wand) und daneben auf der Platte im
/// Abstand der Zustellung (4 und 5 mm); die Wand hinauf und oben aufs Teil fährt keiner.
#[test]
fn pencil_with_more_passes_runs_beside_the_crease() {
    let lib = ToolLibrary::standard(4150.0);
    let h = |x: f64, y: f64| -> Option<f64> { Some(if (20.0..=40.0).contains(&x) && (20.0..=40.0).contains(&y) { -2.0 } else { -10.0 }) };
    let mesh = height_mesh(&h, [0.0, 0.0], [60.0, 60.0], 0.25, -20.0);
    let su = Setup::new("S", [60.0, 60.0, 20.0]);
    let run = |passes: u32| {
        let op = Operation::new("Kehle", ball(&lib, 6.0), OperationKind::Surface3D(Surface3DParams { stepover: Some(1.0), pencil_passes: passes, ..surface(SurfacePattern::Pencil, None) }));
        let c = program(su.clone(), vec![op]).compute_with(&lib, Some(&mesh)).unwrap();
        // Abstände der Schnittpunkte zur Wand (links am Klotz, mittlere Höhe in Y).
        let mut d: Vec<f64> = Vec::new();
        let mut at = [0.0f64; 3];
        for m in &c.sections[0].toolpath.expanded().moves {
            match m {
                solidjak_cam::toolpath::Move::Linear { to, .. } => {
                    if to[2] < -5.0 && at[2] < -5.0 {
                        for k in 0..=50 {
                            let f = k as f64 / 50.0;
                            let q = [at[0] + f * (to[0] - at[0]), at[1] + f * (to[1] - at[1])];
                            if q[0] < 20.0 && (28.0..=32.0).contains(&q[1]) {
                                d.push(((20.0 - q[0]) * 10.0).round() / 10.0);
                            }
                        }
                    }
                    at = *to;
                }
                solidjak_cam::toolpath::Move::Rapid(q) | solidjak_cam::toolpath::Move::Arc { to: q, .. } => at = *q,
                _ => {}
            }
        }
        d.sort_by(f64::total_cmp);
        d.dedup();
        let on_top = c.sections[0].toolpath.moves.iter().any(|m| matches!(m, solidjak_cam::toolpath::Move::Linear { to, .. } if to[2] > -5.0 && (21.0..=39.0).contains(&to[0]) && (21.0..=39.0).contains(&to[1])));
        (d, on_top)
    };
    let (one, top1) = run(1);
    let (three, top3) = run(3);
    eprintln!("1 Durchgang: {one:?}; 3 Durchgänge: {three:?}");
    assert!(!top1 && !top3, "nicht oben aufs Teil");
    assert!(one.iter().all(|v| (v - 3.0).abs() < 0.15), "{one:?}");
    for want in [3.0, 4.0, 5.0] {
        assert!(three.iter().any(|v| (v - want).abs() < 0.15), "Abstand {want} fehlt: {three:?}");
    }
}

/// Zweite Aufspannung (JAK 24.12.): auch 2D-Bearbeitungen und Schlichten kennen das Material
/// aus dem Setup davor. Eine Kontur, die dort schon gefahren ist, fräst nur noch Luft → fällt
/// weg; der G-Code bekommt für sie nur einen Kommentar (kein Werkzeugwechsel, keine Spindel).
#[test]
fn a_second_setup_drops_passes_in_air_and_posts_nothing_for_them() {
    use solidjak_cam::program::{ContourParams, Side};
    let lib = ToolLibrary::standard(4150.0);
    let (mesh, su) = jak_plate();
    let contour = Operation::new(
        "Kontur",
        flat(&lib, 10.0),
        OperationKind::Contour2D(ContourParams {
            shape: Shape::Rect { min: [2.0, 2.0], max: [82.0, 52.0], corner_radius: 0.0 },
            side: Side::Outside,
            top: None,
            depth: 21.0,
            stepdown: Some(3.0),
            stock_to_leave: 0.0,
            ramp_angle: 2.0,
            climb: true,
            tabs: None,
            skip_narrow: false,
        }),
    );
    let first = program(su.clone(), vec![contour.clone()]);
    let c1 = first.compute_with(&lib, Some(&mesh)).unwrap();
    let (run, marks) = solidjak_cam::ncread::of_program(&first, &c1, &Default::default()).unwrap();
    let tl = Timeline::from_nc(&first.machine, &c1.sections, &run, &marks, 0.5, 3_000_000).unwrap();
    let cut: Vec<SimCutter> = tl.sections.iter().map(|s| SimCutter::of(&s.tool)).collect();
    let mut z = ZMap::new(&first.setup.stock, 0.4, 1_500_000, None);
    z.run(&tl, &cut, 0, tl.steps.len(), &mut Vec::new());
    // Setup 2: dieselbe Kontur auf dem Rohteil aus Setup 1.
    let again = first.compute_from(&lib, Some(&mesh), Some(&z)).unwrap();
    assert!(!again.sections[0].cuts(), "Kontur fährt nur noch Luft: {} Bewegungen", again.sections[0].toolpath.moves.len());
    assert!(again.warnings.iter().any(|w| w.contains("nichts mehr zu fräsen")), "{:?}", again.warnings);
    let nc = solidjak_cam::post::mach4::post(&first, &again, &Default::default());
    let text = &nc[0].content;
    assert!(text.contains("KONTUR - NICHTS ZU FRAESEN"), "{text}");
    assert!(!text.lines().any(|l| l.contains(" M6") || l.ends_with(" M3")), "kein Werkzeugwechsel, keine Spindel: {text}");
    // Frisches Rohteil: die Kontur wie vorher.
    let fresh = first.compute_from(&lib, Some(&mesh), None).unwrap();
    assert!(fresh.sections[0].cuts());
}

/// Haltestege und Ein-/Ausfahrbögen zusammen (JAK 24.12.): Kontur außen um 60 × 40 × 10 mit
/// Stegen 4 × 2 mm und Einfahrbogen – jede Ebene kommt auf dem Bogen herein, unten geht es über
/// die Stege; vorher fiel der Bogen mit Stegen weg.
#[test]
fn tabs_and_lead_arcs_together() {
    use solidjak_cam::program::{ContourParams, Side, Tabs};
    let lib = ToolLibrary::standard(4150.0);
    let mut op = Operation::new(
        "Kontur",
        flat(&lib, 6.0),
        OperationKind::Contour2D(ContourParams {
            shape: Shape::Rect { min: [0.0, 0.0], max: [60.0, 40.0], corner_radius: 0.0 },
            side: Side::Outside,
            top: None,
            depth: 10.0,
            stepdown: Some(2.5),
            stock_to_leave: 0.0,
            ramp_angle: 2.0,
            climb: true,
            tabs: Some(Tabs { width: 4.0, height: 2.0, spacing: 60.0, triangular: false, points: Vec::new() }),
            skip_narrow: false,
        }),
    );
    op.linking = Some(solidjak_cam::linking::Linking::standard(6.0));
    let c = program(Setup::new("S", [60.0, 40.0, 10.0]), vec![op]).compute(&lib).unwrap();
    let tp = &c.sections[0].toolpath;
    let arcs: Vec<f64> = tp.moves.iter().filter_map(|m| if let solidjak_cam::toolpath::Move::Arc { to, .. } = m { Some(to[2]) } else { None }).collect();
    let mut levels: Vec<i64> = arcs.iter().map(|z| (z * 100.0).round() as i64).collect();
    levels.sort();
    levels.dedup();
    assert!(levels.len() >= 4, "Bögen auf jeder Ebene: {levels:?}");
    // Unten über die Stege: Bewegungen auf Z −8 (Endhöhe −10 + 2).
    assert!(tp.moves.iter().any(|m| matches!(m, solidjak_cam::toolpath::Move::Linear { to, .. } if (to[2] + 8.0).abs() < 1e-6)), "über die Stege");
    assert!(!c.warnings.iter().any(|w| w.contains("ohne Ein-/Ausfahrbogen")), "{:?}", c.warnings);
    assert!(c.warnings.iter().any(|w| w.contains("Haltestege")), "{:?}", c.warnings);
}

#[test]
#[ignore]
fn probe_slots_on_jak_plate() {
    let lib = ToolLibrary::standard(4150.0);
    let (mesh, su) = jak_plate();
    let c = program(su, vec![adaptive(&lib, 10.0)]).compute_with(&lib, Some(&mesh)).unwrap();
    eprintln!("{:#?}", c.warnings);
}

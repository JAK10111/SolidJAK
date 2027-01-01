//! Solid JAK 9.3 (JAK, Punkt 11): Erklär-Bilder beim Drüberfahren über eine Strategie.
//! Jedes Bild ist eine echte, mit Solid JAK gerechnete Bahn an einem kleinen Beispielteil –
//! keine Autodesk-Bilder. Die Oberfläche zeichnet [`Demo`] schräg von oben.

use crate::kinematics::sample;
use crate::program::{
    Adaptive2DParams, BoreParams, ChamferParams, CircularParams, ContourParams, DrillParams, EngraveParams, FacingParams, Flat3DParams, GuidedParams, GuidedPattern, Parallel3DParams,
    PocketParams, ProjectParams, Rough3DParams, SlotParams, Surface3DParams, SurfacePattern, ThreadParams,
};
use crate::surface::TriMesh;
use crate::toolpath::DrillCycle;
use crate::{Machine, NcProgram, Operation, OperationKind, Setup, Shape, Side, ToolKind, ToolLibrary};

type P3 = [f64; 3];

/// Ein Erklär-Bild: Bahn (Eilgang/Schnitt), Rohteil, Teil als Kanten.
#[derive(Clone, Debug, Default)]
pub struct Demo {
    /// Zusammenhängende Linienzüge, `true` = Eilgang.
    pub runs: Vec<(bool, Vec<P3>)>,
    /// Rohteil (min, max).
    pub stock: (P3, P3),
    /// Kanten des Beispielteils.
    pub edges: Vec<(P3, P3)>,
    /// Werkzeug, mit dem gerechnet wurde („T3 Schaftfräser Ø6“).
    pub tool: String,
}

/// Die Befehle mit Erklär-Bild.
pub const COMMANDS: &[&str] = &[
    "cam.face",
    "cam.pocket",
    "cam.adaptive2d",
    "cam.contour",
    "cam.slot",
    "cam.bore",
    "cam.chamfer",
    "cam.drill",
    "cam.circular",
    "cam.thread",
    "cam.engrave",
    "cam.adaptive3d",
    "cam.pocket3d",
    "cam.flat",
    "cam.parallel",
    "cam.contour3d",
    "cam.spiral",
    "cam.radial",
    "cam.scallop",
    "cam.pencil",
    "cam.horizontal",
    "cam.project",
    "cam.steep_shallow",
    "cam.corner",
    "cam.trace",
    "cam.ramp",
    "cam.morphed_spiral",
    "cam.morph",
    "cam.flow",
    "cam.blend",
    "cam.geodesic",
];

fn box_edges(lo: P3, hi: P3) -> Vec<(P3, P3)> {
    let p = |i: usize| [if i & 1 == 0 { lo[0] } else { hi[0] }, if i & 2 == 0 { lo[1] } else { hi[1] }, if i & 4 == 0 { lo[2] } else { hi[2] }];
    [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)].iter().map(|&(a, b)| (p(a), p(b))).collect()
}

fn block(lo: P3, hi: P3) -> Vec<[P3; 3]> {
    let p = |i: usize| [if i & 1 == 0 { lo[0] } else { hi[0] }, if i & 2 == 0 { lo[1] } else { hi[1] }, if i & 4 == 0 { lo[2] } else { hi[2] }];
    let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]];
    quads.iter().flat_map(|q| [[p(q[0]), p(q[1]), p(q[2])], [p(q[0]), p(q[2]), p(q[3])]]).collect()
}

/// Kuppel (Kugelabschnitt) auf der Grundplatte, für die Schlicht-Strategien.
fn dome(c: [f64; 2], r: f64, z0: f64, h: f64) -> Vec<[P3; 3]> {
    // Kugel mit Radius R, Abschnitt der Höhe h über z0 mit Grundradius r.
    let big = (r * r + h * h) / (2.0 * h);
    let zc = z0 + h - big;
    let (nr, na) = (10, 32);
    let mut t = Vec::new();
    let pt = |i: usize, j: usize| {
        let rr = r * i as f64 / nr as f64;
        let a = std::f64::consts::TAU * j as f64 / na as f64;
        let z = zc + (big * big - rr * rr).max(0.0).sqrt();
        [c[0] + rr * a.cos(), c[1] + rr * a.sin(), z]
    };
    for i in 0..nr {
        for j in 0..na {
            let (a, b, cc, d) = (pt(i, j), pt(i + 1, j), pt(i + 1, j + 1), pt(i, j + 1));
            t.push([a, b, cc]);
            t.push([a, cc, d]);
        }
    }
    t
}

fn tool(lib: &ToolLibrary, kind: ToolKind, d: f64) -> Option<&crate::Tool> {
    lib.tools.iter().filter(|t| t.kind == kind).min_by(|a, b| (a.diameter - d).abs().total_cmp(&(b.diameter - d).abs()))
}

fn rect(lo: [f64; 2], hi: [f64; 2], r: f64) -> Shape {
    Shape::Rect { min: lo, max: hi, corner_radius: r }
}

/// Rechnet das Erklär-Bild zu `command` (z. B. `cam.pocket`). Dauert je nach Strategie bis zu
/// ein paar Sekunden – die Oberfläche ruft es im Hintergrund auf.
pub fn demo(command: &str) -> Result<Demo, String> {
    let lib = ToolLibrary::standard(4150.0);
    let mill = |d| tool(&lib, ToolKind::FlatEndMill, d).ok_or("kein Schaftfräser");
    let ball = |d| tool(&lib, ToolKind::BallEndMill, d).ok_or("kein Kugelfräser");
    // 2D: Platte 80 × 50 × 10 im Rohteil gleicher Größe (oben Z 0).
    let plate: (P3, P3) = ([0.0, 0.0, -10.0], [80.0, 50.0, 0.0]);
    let pocket = rect([20.0, 12.0], [60.0, 38.0], 4.0);
    let (t, kind, mut edges, stock, mesh): (&crate::Tool, OperationKind, Vec<(P3, P3)>, (P3, P3), Option<TriMesh>) = match command {
        "cam.face" => (mill(12.0)?, OperationKind::Facing(FacingParams { top: None, depth: 1.0, stepdown: None, stepover: None, overrun: 2.0 }), box_edges([0.0, 0.0, -10.0], [80.0, 50.0, -1.0]), plate, None),
        "cam.pocket" => (
            mill(6.0)?,
            OperationKind::Pocket2D(PocketParams { open_sides: false, shape: pocket.clone(), top: None, depth: 5.0, stepdown: Some(2.5), stepover: None, stock_to_leave: 0.0, ramp_angle: 2.0 }),
            Vec::new(),
            plate,
            None,
        ),
        "cam.adaptive2d" => (
            mill(6.0)?,
            OperationKind::Adaptive2D(Adaptive2DParams { open_sides: false,
                shape: pocket.clone(),
                top: None,
                depth: 5.0,
                stepdown: Some(5.0),
                stepover: Some(1.5),
                stock_to_leave: 0.0,
                ramp_angle: 2.0,
                climb: true,
                stock_contours: false,
                tolerance: 0.05,
                order_by_depth: false,
            }),
            Vec::new(),
            plate,
            None,
        ),
        "cam.contour" => (
            mill(8.0)?,
            OperationKind::Contour2D(ContourParams {
                shape: rect([10.0, 8.0], [70.0, 42.0], 6.0),
                side: Side::Outside,
                top: None,
                depth: 10.0,
                stepdown: Some(5.0),
                stock_to_leave: 0.0,
                ramp_angle: 2.0,
                climb: true,
                tabs: None,
                skip_narrow: false,
            }),
            Vec::new(),
            ([0.0, 0.0, -10.0], [80.0, 50.0, 0.0]),
            None,
        ),
        "cam.slot" => (mill(8.0)?, OperationKind::Slot(SlotParams { a: [20.0, 25.0], b: [60.0, 25.0], top: None, depth: 4.0, stepdown: Some(2.0), ramp_angle: 2.0 }), Vec::new(), plate, None),
        "cam.bore" => (
            mill(6.0)?,
            OperationKind::Bore(BoreParams { holes: vec![[25.0, 25.0], [55.0, 25.0]], diameter: 14.0, top: None, depth: 8.0, pitch: Some(1.0), stock_to_leave: 0.0 }),
            Vec::new(),
            plate,
            None,
        ),
        "cam.chamfer" => (
            tool(&lib, ToolKind::ChamferMill, 10.0).or_else(|| tool(&lib, ToolKind::Countersink, 10.0)).ok_or("kein Fasenfräser")?,
            OperationKind::Chamfer2D(ChamferParams { shape: pocket.clone(), side: Side::Inside, top: Some(0.0), width: 1.0, tip_offset: 0.5, ramp_angle: 2.0, climb: true }),
            Vec::new(),
            plate,
            None,
        ),
        "cam.drill" => (
            tool(&lib, ToolKind::Drill, 6.8).ok_or("kein Bohrer")?,
            OperationKind::Drilling(DrillParams {
                holes: vec![[10.0, 10.0], [70.0, 10.0], [70.0, 40.0], [10.0, 40.0]],
                top: None,
                depth: 10.0,
                tip_through: false,
                cycle: DrillCycle::Simple,
                peck: None,
                chip_back: 0.5,
                optimize_order: true,
                breakthrough: 0.0,
            }),
            Vec::new(),
            plate,
            None,
        ),
        "cam.circular" => (
            mill(6.0)?,
            OperationKind::Circular(CircularParams {
                holes: vec![[40.0, 25.0]],
                diameter: 30.0,
                boss: false,
                outer: None,
                top: None,
                depth: 6.0,
                stepdown: Some(3.0),
                stepover: Some(3.0),
                stock_to_leave: 0.0,
                ramp_angle: 3.0,
                climb: true,
            }),
            Vec::new(),
            plate,
            None,
        ),
        "cam.thread" => (
            tool(&lib, ToolKind::ThreadMill, 7.9).ok_or("kein Gewindefräser")?,
            OperationKind::Thread(ThreadParams { holes: vec![[40.0, 25.0]], diameter: 16.0, pitch: 2.0, internal: true, right_hand: true, top: None, depth: 10.0, passes: 1 }),
            Vec::new(),
            plate,
            None,
        ),
        "cam.engrave" => (
            tool(&lib, ToolKind::ChamferMill, 10.0).ok_or("kein Fasenfräser")?,
            OperationKind::Engrave(EngraveParams { shape: rect([15.0, 12.0], [65.0, 38.0], 6.0), top: None, depth: 0.5, stepdown: None, ramp_angle: 2.0, climb: true }),
            Vec::new(),
            plate,
            None,
        ),
        // 23: ein Bogen mit zwei verschiedenen Rändern.
        "cam.morph" | "cam.flow" | "cam.blend" | "cam.geodesic" => {
            let arch = |x: f64| -8.0 + 7.0 * (std::f64::consts::PI * (x - 10.0) / 60.0).sin();
            let at = |x: f64, y: f64| [x, y, arch(x)];
            let front = |x: f64| 10.0 + 9.0 * (std::f64::consts::PI * (x - 10.0) / 60.0).sin();
            let x = |i: usize| 10.0 + 60.0 * i as f64 / 24.0;
            let mut tris = block([10.0, 10.0, -17.0], [70.0, 50.0, -8.0]);
            let mut faces = vec![1u32; tris.len()];
            for i in 0..24 {
                let (a, b, c, d) = (at(x(i), 10.0), at(x(i + 1), 10.0), at(x(i + 1), 50.0), at(x(i), 50.0));
                tris.extend([[a, b, c], [a, c, d]]);
                faces.extend([2, 2]);
            }
            let line = |f: &dyn Fn(f64) -> f64| (0..=24).map(|i| at(x(i), f(x(i)))).collect::<Vec<P3>>();
            let (l0, l1, bow) = (line(&|_| 10.0), line(&|_| 50.0), line(&front));
            let mut e = box_edges([10.0, 10.0, -17.0], [70.0, 50.0, -8.0]);
            for l in [&l0, &l1] {
                e.extend(l.windows(2).map(|w| (w[0], w[1])));
            }
            let mut p = match command {
                "cam.morph" => GuidedParams { curves: vec![bow, l1], ..GuidedParams::new(GuidedPattern::Morph) },
                "cam.blend" => GuidedParams { curves: vec![l0, l1], ..GuidedParams::new(GuidedPattern::Blend) },
                "cam.geodesic" => GuidedParams { curves: vec![bow], distance: Some(26.0), ..GuidedParams::new(GuidedPattern::Geodesic) },
                _ => GuidedParams { face: Some(2), ..GuidedParams::new(GuidedPattern::Flow) },
            };
            if matches!(command, "cam.morph" | "cam.geodesic") {
                if let Some(c) = p.curves.first() {
                    e.extend(c.windows(2).map(|w| (w[0], w[1])));
                }
            }
            (p.stepover, p.tolerance) = (Some(2.0), 0.05);
            (ball(6.0)?, OperationKind::Guided(p), e, ([0.0, 0.0, -17.0], [80.0, 60.0, 0.0]), Some(TriMesh::with_faces(tris, faces)))
        }
        _ => {
            // 3D: Grundplatte 70 × 50 × 10, Absatz 20 × 20 × 5 links, Kuppel rechts; Rohteil 80 × 60 × 17.
            let mut tris = block([5.0, 5.0, -17.0], [75.0, 55.0, -7.0]);
            tris.extend(block([12.0, 20.0, -7.0], [32.0, 40.0, -2.0]));
            tris.extend(dome([55.0, 30.0], 14.0, -7.0, 6.0));
            let mut e = box_edges([5.0, 5.0, -17.0], [75.0, 55.0, -7.0]);
            e.extend(box_edges([12.0, 20.0, -7.0], [32.0, 40.0, -2.0]));
            let stock = ([0.0, 0.0, -17.0], [80.0, 60.0, 0.0]);
            let surface = |pattern| Surface3DParams {
                pattern,
                top: None,
                bottom: None,
                stepover: Some(1.5),
                min_slope: 0.0,
                center: Some([55.0, 30.0]),
                radius: Some(18.0),
                tolerance: 0.05,
                stock_to_leave: 0.0,
                climb: true,
                crease: 20.0,
                steep_stepdown: None,
                shallow_parallel: false,
                avoid_flat: false,
                ref_tool: None,
                rest_min: 0.0,
                pencil_passes: 1,
            };
            let rough = |adaptive| Rough3DParams {
                adaptive,
                top: None,
                bottom: None,
                stepdown: Some(if adaptive { 5.0 } else { 2.5 }),
                stepover: Some(if adaptive { 1.8 } else { 3.0 }),
                stock_radial: 0.3,
                stock_axial: 0.2,
                tolerance: 0.05,
                ramp_angle: 2.0,
                climb: true,
                fine_stepdown: None,
            };
            let (t, k) = match command {
                "cam.adaptive3d" => (mill(6.0)?, OperationKind::Rough3D(rough(true))),
                "cam.pocket3d" => (mill(6.0)?, OperationKind::Rough3D(rough(false))),
                "cam.flat" => (mill(6.0)?, OperationKind::Flat3D(Flat3DParams { top: None, bottom: None, stepover: Some(3.0), tolerance: 0.05, stock_radial: 0.0, stock_axial: 0.0, horizontal: false, passes: 1, pass_step: 0.5 })),
                "cam.horizontal" => (mill(6.0)?, OperationKind::Flat3D(Flat3DParams { top: None, bottom: None, stepover: Some(3.0), tolerance: 0.05, stock_radial: 0.0, stock_axial: 0.0, horizontal: true, passes: 1, pass_step: 0.5 })),
                "cam.parallel" => (
                    ball(6.0)?,
                    OperationKind::Parallel3D(Parallel3DParams { top: None, bottom: None, stepover: Some(1.5), angle: 0.0, tolerance: 0.05, both_ways: true, silhouette: true, stock_to_leave: 0.0, skip_flat: false }),
                ),
                "cam.contour3d" => (ball(6.0)?, OperationKind::Surface3D(Surface3DParams { stepover: Some(1.0), ..surface(SurfacePattern::Contour) })),
                "cam.spiral" => (ball(6.0)?, OperationKind::Surface3D(surface(SurfacePattern::Spiral))),
                "cam.radial" => (ball(6.0)?, OperationKind::Surface3D(Surface3DParams { stepover: Some(4.0), ..surface(SurfacePattern::Radial) })),
                "cam.scallop" => (ball(6.0)?, OperationKind::Surface3D(Surface3DParams { stepover: Some(2.0), ..surface(SurfacePattern::Scallop) })),
                "cam.pencil" => (ball(6.0)?, OperationKind::Surface3D(surface(SurfacePattern::Pencil))),
                "cam.steep_shallow" => (ball(6.0)?, OperationKind::Surface3D(Surface3DParams { stepover: Some(2.0), min_slope: 45.0, ..surface(SurfacePattern::SteepShallow) })),
                "cam.corner" => (ball(6.0)?, OperationKind::Surface3D(Surface3DParams { stepover: Some(0.6), min_slope: 45.0, ref_tool: Some(ball(10.0)?.number), ..surface(SurfacePattern::Corner) })),
                "cam.project" => (
                    ball(6.0)?,
                    OperationKind::Project(ProjectParams { shape: Shape::Circle { center: [55.0, 30.0], diameter: 20.0 }, top: None, bottom: None, axial_offset: -0.3, tolerance: 0.05, climb: true }),
                ),
                "cam.ramp" => (ball(6.0)?, OperationKind::Guided(GuidedParams { stepover: Some(1.0), tolerance: 0.05, ..GuidedParams::new(GuidedPattern::Ramp) })),
                "cam.trace" => (
                    ball(6.0)?,
                    OperationKind::Guided(GuidedParams {
                        curves: vec![vec![[12.0, 20.0, -2.0], [32.0, 20.0, -2.0], [32.0, 40.0, -2.0], [12.0, 40.0, -2.0], [12.0, 20.0, -2.0]]],
                        axial_offset: -0.3,
                        tolerance: 0.05,
                        ..GuidedParams::new(GuidedPattern::Trace)
                    }),
                ),
                "cam.morphed_spiral" => (
                    ball(6.0)?,
                    OperationKind::Guided(GuidedParams {
                        curves: vec![vec![[36.0, 12.0, -7.0], [72.0, 12.0, -7.0], [72.0, 48.0, -7.0], [36.0, 48.0, -7.0], [36.0, 12.0, -7.0]]],
                        stepover: Some(1.5),
                        tolerance: 0.05,
                        ..GuidedParams::new(GuidedPattern::MorphedSpiral)
                    }),
                ),
                other => return Err(format!("kein Erklär-Bild für {other}")),
            };
            (t, k, std::mem::take(&mut e), stock, Some(TriMesh::new(tris)))
        }
    };
    // Teil-Kanten der 2D-Beispiele: die Platte und die Kontur(en) oben.
    if edges.is_empty() && mesh.is_none() {
        edges = box_edges(plate.0, plate.1);
    }
    let size = [stock.1[0] - stock.0[0], stock.1[1] - stock.0[1], stock.1[2] - stock.0[2]];
    let program = NcProgram {
        number: 1,
        name: "Erklärbild".into(),
        comment: String::new(),
        machine: Machine::jak_mill(),
        setup: Setup::new("Setup1", size),
        operations: vec![Operation::new("Beispiel", t.number, kind.clone())],
    };
    let computed = program.compute_with(&lib, mesh.as_ref())?;
    let section = computed.sections.first().ok_or("keine Bahn")?;
    let mut outlines: Vec<Shape> = Vec::new();
    match &kind {
        OperationKind::Pocket2D(p) => outlines.push(p.shape.clone()),
        OperationKind::Adaptive2D(p) => outlines.push(p.shape.clone()),
        OperationKind::Chamfer2D(p) => outlines.push(p.shape.clone()),
        OperationKind::Contour2D(p) => outlines.push(p.shape.clone()),
        OperationKind::Slot(p) => outlines.push(Shape::Slot { a: p.a, b: p.b, width: t.diameter }),
        OperationKind::Bore(p) => outlines.extend(p.holes.iter().map(|&c| Shape::Circle { center: c, diameter: p.diameter })),
        OperationKind::Circular(p) => outlines.extend(p.holes.iter().map(|&c| Shape::Circle { center: c, diameter: p.diameter })),
        OperationKind::Thread(p) => outlines.extend(p.holes.iter().map(|&c| Shape::Circle { center: c, diameter: p.diameter })),
        OperationKind::Engrave(p) => outlines.push(p.shape.clone()),
        OperationKind::Project(p) => outlines.push(p.shape.clone()),
        OperationKind::Drilling(p) => outlines.extend(p.holes.iter().map(|&c| Shape::Circle { center: c, diameter: t.diameter })),
        _ => {}
    }
    for s in &outlines {
        if let Ok(path) = s.outline() {
            let pts = path.points(1.0);
            for w in pts.windows(2) {
                edges.push(([w[0][0], w[0][1], 0.0], [w[1][0], w[1][1], 0.0]));
            }
        }
    }
    // Bahn abtasten und gerade Stücke zusammenfassen, höchstens ~20 000 Punkte fürs Bild.
    let start = [stock.0[0] + size[0] / 2.0, stock.0[1] + size[1] / 2.0, 10.0];
    let mut step = 0.4;
    let mut runs: Vec<(bool, Vec<P3>)>;
    loop {
        let pts = sample(&section.toolpath, start, step, 2_000_000)?;
        runs = Vec::new();
        for (p, rapid) in &pts {
            match runs.last_mut() {
                Some((r, v)) if *r == *rapid => v.push(*p),
                Some((_, v)) => {
                    let from = *v.last().unwrap_or(p);
                    runs.push((*rapid, vec![from, *p]));
                }
                None => runs.push((*rapid, vec![*p])),
            }
        }
        for (_, v) in runs.iter_mut() {
            *v = simplify(v, 0.05);
        }
        let n: usize = runs.iter().map(|(_, v)| v.len()).sum();
        if n <= 20_000 || step > 4.0 {
            break;
        }
        step *= 2.0;
    }
    // Der Anfahr-Eilgang aus der Mitte über dem Teil stört im kleinen Bild: weg damit.
    if runs.first().is_some_and(|(r, _)| *r) {
        runs.remove(0);
    }
    Ok(Demo { runs, stock, edges, tool: format!("T{} {}", t.number, t.description) })
}

/// Ramer-Douglas-Peucker: Punkte weg, die weniger als `tol` von der Geraden abweichen.
fn simplify(v: &[P3], tol: f64) -> Vec<P3> {
    if v.len() < 3 {
        return v.to_vec();
    }
    let mut keep = vec![false; v.len()];
    keep[0] = true;
    keep[v.len() - 1] = true;
    let mut stack = vec![(0usize, v.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        if b <= a + 1 {
            continue;
        }
        let (pa, pb) = (v[a], v[b]);
        let d = [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]];
        let l2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
        let (mut far, mut at) = (0.0, a);
        for (i, p) in v.iter().enumerate().take(b).skip(a + 1) {
            let w = [p[0] - pa[0], p[1] - pa[1], p[2] - pa[2]];
            let t = if l2 > 0.0 { ((w[0] * d[0] + w[1] * d[1] + w[2] * d[2]) / l2).clamp(0.0, 1.0) } else { 0.0 };
            let e = [w[0] - t * d[0], w[1] - t * d[1], w[2] - t * d[2]];
            let dist = (e[0] * e[0] + e[1] * e[1] + e[2] * e[2]).sqrt();
            if dist > far {
                (far, at) = (dist, i);
            }
        }
        if far > tol {
            keep[at] = true;
            stack.push((a, at));
            stack.push((at, b));
        }
    }
    v.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_strategy_has_a_computed_picture() {
        for c in COMMANDS {
            let d = demo(c).unwrap_or_else(|e| panic!("{c}: {e}"));
            let len = |v: &Vec<P3>| v.windows(2).map(|w| ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2) + (w[1][2] - w[0][2]).powi(2)).sqrt()).sum::<f64>();
            let cut: f64 = d.runs.iter().filter(|(r, _)| !*r).map(|(_, v)| len(v)).sum();
            assert!(cut > 20.0, "{c}: zu wenig Schnitt ({cut} mm)");
            assert!(!d.edges.is_empty(), "{c}: keine Kanten");
            let n: usize = d.runs.iter().map(|(_, v)| v.len()).sum();
            assert!(n <= 25_000, "{c}: {n} Punkte");
            eprintln!("{c}: {n} Punkte, {}", d.tool);
        }
    }
}

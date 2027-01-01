//! 2D operations checked by cutting a simulated block: a grid of columns over the part, each
//! lowered to the deepest point a flat end mill reached over it. Checks: everything that has to
//! go is gone to depth, nothing outside is touched, no straight plunge into uncut material,
//! ramps keep their angle, climb milling direction, and the G-code arcs.

use solidjak_cam::geom2d::{P2, Path2};
use solidjak_cam::kinematics::sample;
use solidjak_cam::post::mach4::{Mach4Options, post};
use solidjak_cam::program::{BoreParams, ChamferParams, ContourParams, PocketParams, SlotParams};
use solidjak_cam::*;

const CELL: f64 = 0.25;

struct Block {
    lo: P2,
    nx: usize,
    ny: usize,
    top: f64,
    floor: Vec<f64>,
}

impl Block {
    fn new(lo: P2, hi: P2, top: f64) -> Self {
        let nx = ((hi[0] - lo[0]) / CELL).ceil() as usize + 1;
        let ny = ((hi[1] - lo[1]) / CELL).ceil() as usize + 1;
        Block { lo, nx, ny, top, floor: vec![top; nx * ny] }
    }
    fn centre(&self, i: usize, j: usize) -> P2 {
        [self.lo[0] + i as f64 * CELL, self.lo[1] + j as f64 * CELL]
    }
    fn cells_under(&self, p: P2, r: f64) -> Vec<usize> {
        let i0 = (((p[0] - r - self.lo[0]) / CELL).floor().max(0.0)) as usize;
        let j0 = (((p[1] - r - self.lo[1]) / CELL).floor().max(0.0)) as usize;
        let i1 = (((p[0] + r - self.lo[0]) / CELL).ceil() as usize).min(self.nx - 1);
        let j1 = (((p[1] + r - self.lo[1]) / CELL).ceil() as usize).min(self.ny - 1);
        let mut out = Vec::new();
        for j in j0..=j1 {
            for i in i0..=i1 {
                let c = self.centre(i, j);
                if (c[0] - p[0]).hypot(c[1] - p[1]) <= r {
                    out.push(j * self.nx + i);
                }
            }
        }
        out
    }

    /// Cuts along the toolpath with a flat end mill of radius `r`. Panics on a straight plunge
    /// below the material that is there (more than 0.01 mm).
    fn cut(&mut self, tp: &Toolpath, r: f64, start: [f64; 3]) {
        let pts = sample(tp, start, 0.2, 10_000_000).unwrap();
        let mut prev = start;
        for (p, _rapid) in pts {
            let vertical = (p[0] - prev[0]).hypot(p[1] - prev[1]) < 1e-9 && p[2] < prev[2] - 1e-9;
            let cells = self.cells_under([p[0], p[1]], r);
            if vertical {
                for &c in &cells {
                    assert!(
                        self.floor[c] <= p[2] + 0.01 || p[2] >= self.top - 1e-9,
                        "Eintauchen ins volle Material bei {p:?} (Boden dort {})",
                        self.floor[c]
                    );
                }
            }
            for c in cells {
                if p[2] < self.floor[c] {
                    self.floor[c] = p[2];
                }
            }
            prev = p;
        }
    }
}

fn tool(lib: &ToolLibrary, kind: ToolKind, d: f64) -> u32 {
    lib.tools.iter().find(|t| t.kind == kind && t.diameter == d).unwrap().number
}

fn program(stock: [f64; 3], op: Operation) -> NcProgram {
    NcProgram {
        number: 2001,
        name: "Test 2D".into(),
        comment: String::new(),
        machine: Machine::jak_mill(),
        setup: Setup::new("Setup1", stock),
        operations: vec![op],
    }
}

fn first_rapid(tp: &Toolpath) -> [f64; 3] {
    match tp.moves.first() {
        Some(Move::Rapid(p)) => *p,
        _ => panic!("starts with a rapid"),
    }
}

/// Every descending cutting move keeps the ramp angle (straight plunges excepted: those are
/// checked against the material).
fn ramps_within(tp: &Toolpath, angle_deg: f64) {
    let mut at = first_rapid(tp);
    let slope = angle_deg.to_radians().tan() * 1.0001 + 1e-9;
    for m in &tp.moves {
        match *m {
            Move::Linear { to, .. } => {
                let xy = (to[0] - at[0]).hypot(to[1] - at[1]);
                if xy > 1e-9 && to[2] < at[2] {
                    assert!((at[2] - to[2]) / xy <= slope, "Rampe zu steil {at:?} → {to:?}");
                }
                at = to;
            }
            Move::Arc { to, center, clockwise, .. } => {
                let l = solidjak_cam::toolpath::arc_length([at[0], at[1], 0.0], [to[0], to[1], 0.0], center, clockwise);
                if to[2] < at[2] {
                    assert!((at[2] - to[2]) / l <= slope, "Helix zu steil");
                }
                at = to;
            }
            Move::Rapid(p) => at = p,
            Move::Drill { .. } => {}
        }
    }
}

/// Signed area of the cutting moves at depth `z` (positive: counter-clockwise).
fn area_at(tp: &Toolpath, z: f64) -> f64 {
    let pts: Vec<(P2, bool)> = sample(tp, first_rapid(tp), 0.5, 1_000_000)
        .unwrap()
        .into_iter()
        .filter(|(p, r)| !r && (p[2] - z).abs() < 1e-9)
        .map(|(p, r)| ([p[0], p[1]], r))
        .collect();
    let mut a = 0.0;
    for w in pts.windows(2) {
        a += w[0].0[0] * w[1].0[1] - w[1].0[0] * w[0].0[1];
    }
    a / 2.0
}

/// All cells the tool can reach (tool-centre region `centre` widened by r) are at `bottom`;
/// nothing outside `part_ok` (allowed region, widened by a cell) is cut.
fn check_cleared(b: &Block, bottom: f64, reachable: impl Fn(P2) -> bool, allowed: impl Fn(P2) -> bool) {
    let mut missed = 0;
    let mut gouged = 0;
    for j in 0..b.ny {
        for i in 0..b.nx {
            let c = b.centre(i, j);
            let f = b.floor[j * b.nx + i];
            assert!(f >= bottom - 1e-6, "tiefer als Endtiefe bei {c:?}: {f}");
            if f > bottom + 1e-6 && reachable(c) {
                missed += 1;
                if missed < 5 {
                    eprintln!("nicht abgetragen: {c:?} Boden {f}");
                }
            }
            if f < b.top - 1e-9 && !allowed(c) {
                gouged += 1;
                if gouged < 5 {
                    eprintln!("verletzt: {c:?} Boden {f}");
                }
            }
        }
    }
    assert_eq!(missed, 0, "Material stehen geblieben");
    assert_eq!(gouged, 0, "Kontur verletzt");
}

fn pocket_case(shape: Shape, d: f64, depth: f64) {
    let lib = ToolLibrary::standard(4150.0);
    let t = tool(&lib, ToolKind::FlatEndMill, d);
    let r = d / 2.0;
    let p = program(
        [120.0, 80.0, 20.0],
        Operation::new(
            "Tasche",
            t,
            OperationKind::Pocket2D(PocketParams { open_sides: false,
                shape: shape.clone(),
                top: None,
                depth,
                stepdown: None,
                stepover: None,
                stock_to_leave: 0.0,
                ramp_angle: 2.0,
            }),
        ),
    );
    let c = p.compute(&lib).unwrap_or_else(|e| panic!("{e}"));
    let tp = &c.sections[0].toolpath;
    ramps_within(tp, 2.0);
    let (lo, hi) = shape.bounds().unwrap();
    let mut b = Block::new([lo[0] - 3.0, lo[1] - 3.0], [hi[0] + 3.0, hi[1] + 3.0], 0.0);
    b.cut(tp, r, first_rapid(tp));
    let centre = shape.offset(-r).unwrap().unwrap().polyline_step(0.25);
    let outline = shape.outline().unwrap().polyline_step(0.25);
    check_cleared(&b, -depth, |c| centre.contains(c) || centre.distance(c) <= r - 0.3, |c| outline.contains(c) || outline.distance(c) <= 0.3);
    // Rings and lines climb mill: counter-clockwise at the final depth.
    assert!(area_at(tp, -depth) > 0.0);
}

#[test]
fn pocket_rectangle_circle_slot_polygon() {
    pocket_case(Shape::Rect { min: [10.0, 10.0], max: [90.0, 55.0], corner_radius: 6.0 }, 10.0, 2.0);
    pocket_case(Shape::Circle { center: [40.0, 40.0], diameter: 33.0 }, 8.0, 1.5);
    pocket_case(Shape::Slot { a: [20.0, 30.0], b: [70.0, 50.0], width: 19.0 }, 6.0, 1.0);
    // An L shape with a rounded and a sharp outer corner: the sharp ones keep the tool radius,
    // which the reachable-region check accounts for.
    pocket_case(Shape::Polygon { points: vec![[10.0, 10.0], [80.0, 10.0], [80.0, 35.0], [40.0, 35.0], [40.0, 70.0], [10.0, 70.0]] }, 10.0, 2.0);
}

#[test]
fn pocket_too_small_or_bad_stepover() {
    let lib = ToolLibrary::standard(4150.0);
    let t = tool(&lib, ToolKind::FlatEndMill, 12.0);
    let mk = |shape: Shape, stepover: Option<f64>| {
        program(
            [100.0, 100.0, 10.0],
            Operation::new(
                "T",
                t,
                OperationKind::Pocket2D(PocketParams { open_sides: false,
                    shape,
                    top: None,
                    depth: 1.0,
                    stepdown: None,
                    stepover,
                    stock_to_leave: 0.0,
                    ramp_angle: 2.0,
                }),
            ),
        )
    };
    let e = mk(Shape::Circle { center: [50.0, 50.0], diameter: 11.0 }, None).compute(&lib).unwrap_err();
    assert!(e.contains("passt nicht in die Tasche"), "{e}");
    let e = mk(Shape::Rect { min: [0.0, 0.0], max: [50.0, 50.0], corner_radius: 0.0 }, Some(0.8)).compute(&lib).unwrap_err();
    assert!(e.contains("seitliche Zustellung"), "{e}");
    // Sharp corners: a warning, no error.
    let c = mk(Shape::Rect { min: [0.0, 0.0], max: [50.0, 50.0], corner_radius: 0.0 }, None).compute(&lib).unwrap();
    assert!(c.warnings.iter().any(|w| w.contains("Ecken der Tasche")), "{:?}", c.warnings);
}

#[test]
fn contour_outside_and_inside() {
    let lib = ToolLibrary::standard(4150.0);
    let t = tool(&lib, ToolKind::FlatEndMill, 10.0);
    let r = 5.0;
    let part = Shape::Polygon { points: vec![[20.0, 20.0], [90.0, 20.0], [90.0, 50.0], [60.0, 50.0], [60.0, 70.0], [20.0, 70.0]] };
    for (side, climb) in [(Side::Outside, true), (Side::Inside, true), (Side::Outside, false)] {
        let p = program(
            [120.0, 100.0, 10.0],
            Operation::new(
                "Kontur",
                t,
                OperationKind::Contour2D(ContourParams {
                    shape: part.clone(),
                    side,
                    top: None,
                    depth: 3.0,
                    stepdown: None,
                    stock_to_leave: 0.2,
                    ramp_angle: 2.0,
                    climb,
                    tabs: None,
                    skip_narrow: false,
                }),
            ),
        );
        let c = p.compute(&lib).unwrap_or_else(|e| panic!("{e}"));
        let tp = &c.sections[0].toolpath;
        ramps_within(tp, 2.0);
        assert_eq!(c.sections[0].min_z, -3.0);
        let mut b = Block::new([0.0, 0.0], [110.0, 90.0], 0.0);
        b.cut(tp, r, first_rapid(tp));
        let outline = part.outline().unwrap().polyline_step(0.25);
        // The stock to leave stays: nothing on the part side closer than 0.2 − a cell.
        let part_side = |c: P2| if side == Side::Outside { outline.contains(c) } else { !outline.contains(c) };
        for j in 0..b.ny {
            for i in 0..b.nx {
                let c = b.centre(i, j);
                if b.floor[j * b.nx + i] < 0.0 && part_side(c) {
                    // Cut on the part side: only within the stock to leave (0.2 mm).
                    assert!(outline.distance(c) < 0.2 + 1e-6, "Kontur verletzt bei {c:?}");
                }
            }
        }
        // Beside the wall, 0.2 + 1 mm away, it is cut to depth (inside contour: except near the
        // concave corner the tool cannot reach – checked far from corners only).
        let probe: P2 = if side == Side::Outside { [55.0, 20.0 - 1.2] } else { [55.0, 20.0 + 1.2] };
        let k = (((probe[1] - b.lo[1]) / CELL).round() as usize) * b.nx + ((probe[0] - b.lo[0]) / CELL).round() as usize;
        assert!((b.floor[k] + 3.0).abs() < 1e-6, "{side:?}: {}", b.floor[k]);
        let a = area_at(tp, -3.0);
        let ccw_expected = match side {
            Side::Outside => !climb,
            _ => climb,
        };
        assert_eq!(a > 0.0, ccw_expected, "{side:?} climb={climb}");
    }
}

#[test]
fn slot_and_bore() {
    let lib = ToolLibrary::standard(4150.0);
    let t8 = tool(&lib, ToolKind::FlatEndMill, 8.0);
    // Slot 4 mm deep, full width: stepdown half the tool's (0.5) → 8 levels.
    let p = program(
        [100.0, 60.0, 10.0],
        Operation::new(
            "Nut",
            t8,
            OperationKind::Slot(SlotParams { a: [20.0, 30.0], b: [80.0, 30.0], top: None, depth: 4.0, stepdown: None, ramp_angle: 3.0 }),
        ),
    );
    let c = p.compute(&lib).unwrap();
    let tp = &c.sections[0].toolpath;
    ramps_within(tp, 3.0);
    let mut b = Block::new([0.0, 0.0], [100.0, 60.0], 0.0);
    b.cut(tp, 4.0, first_rapid(tp));
    let line = Path2 { start: [20.0, 30.0], segs: vec![solidjak_cam::geom2d::Seg::Line { to: [80.0, 30.0] }] }.polyline_step(0.25);
    check_cleared(&b, -4.0, |c| line.distance(c) <= 4.0 - 0.3, |c| line.distance(c) <= 4.0 + 0.3);

    // Bore Ø20 with a Ø10 end mill: no core, everything inside goes.
    let t10 = tool(&lib, ToolKind::FlatEndMill, 10.0);
    let p = program(
        [100.0, 60.0, 10.0],
        Operation::new(
            "Bohrfräsen",
            t10,
            OperationKind::Bore(BoreParams {
                holes: vec![[30.0, 30.0], [70.0, 30.0]],
                diameter: 20.0,
                top: None,
                depth: 5.0,
                pitch: Some(1.0),
                stock_to_leave: 0.0,
            }),
        ),
    );
    let c = p.compute(&lib).unwrap();
    assert!(c.warnings.is_empty(), "{:?}", c.warnings);
    let tp = &c.sections[0].toolpath;
    let mut b = Block::new([0.0, 0.0], [100.0, 60.0], 0.0);
    b.cut(tp, 5.0, first_rapid(tp));
    let in_hole = |c: P2, r: f64| [[30.0, 30.0], [70.0, 30.0]].iter().any(|h: &P2| (c[0] - h[0]).hypot(c[1] - h[1]) <= r);
    check_cleared(&b, -5.0, |c| in_hole(c, 10.0 - 0.3), |c| in_hole(c, 10.0 + 0.3));
    // Ø30 with Ø10: a core of Ø0… 30/2 − 5 = 10 > 5: core Ø10 stays, with a warning.
    let p = program(
        [100.0, 60.0, 10.0],
        Operation::new(
            "B",
            t10,
            OperationKind::Bore(BoreParams { holes: vec![[50.0, 30.0]], diameter: 30.0, top: None, depth: 5.0, pitch: None, stock_to_leave: 0.0 }),
        ),
    );
    let c = p.compute(&lib).unwrap();
    assert!(c.warnings.iter().any(|w| w.contains("Kern Ø10.00")), "{:?}", c.warnings);
    // Tool too big.
    let p = program(
        [100.0, 60.0, 10.0],
        Operation::new(
            "B",
            t10,
            OperationKind::Bore(BoreParams { holes: vec![[50.0, 30.0]], diameter: 10.0, top: None, depth: 5.0, pitch: None, stock_to_leave: 0.0 }),
        ),
    );
    assert!(p.compute(&lib).unwrap_err().contains("zu groß"));
}

#[test]
fn chamfer_geometry() {
    let lib = ToolLibrary::standard(4150.0);
    let t = lib.tools.iter().find(|t| t.kind == ToolKind::ChamferMill).unwrap().number;
    let rect = Shape::Rect { min: [10.0, 10.0], max: [60.0, 40.0], corner_radius: 0.0 };
    let p = program(
        [70.0, 50.0, 10.0],
        Operation::new(
            "Fase",
            t,
            OperationKind::Chamfer2D(ChamferParams {
                shape: rect.clone(),
                side: Side::Outside,
                top: None,
                width: 1.0,
                tip_offset: 0.5,
                ramp_angle: 2.0,
                climb: true,
            }),
        ),
    );
    let c = p.compute(&lib).unwrap();
    let tp = &c.sections[0].toolpath;
    // 90° tool: tip 1 + 0.5 below the top, tool axis 0.5 outside the edge.
    assert!((c.sections[0].min_z + 1.5).abs() < 1e-9);
    let outline = rect.outline().unwrap().polyline_step(0.25);
    for (pt, rapid) in sample(tp, first_rapid(tp), 0.5, 100_000).unwrap() {
        if !rapid && (pt[2] + 1.5).abs() < 1e-9 {
            assert!((outline.distance([pt[0], pt[1]]) - 0.5).abs() < 1e-3, "{pt:?}");
            assert!(!outline.contains([pt[0], pt[1]]));
        }
    }
    assert!(area_at(tp, -1.5) < 0.0, "außen im Gleichlauf: im Uhrzeigersinn");
    // Too wide for the Ø10 cone: 4.8 + 0.5 > 5.
    let mut p2 = p.clone();
    if let OperationKind::Chamfer2D(cp) = &mut p2.operations[0].kind {
        cp.width = 4.8;
    }
    assert!(p2.compute(&lib).unwrap_err().contains("Kegel"));
    // An end mill cannot chamfer.
    let mut p3 = p.clone();
    p3.operations[0].tool = tool(&lib, ToolKind::FlatEndMill, 10.0);
    assert!(p3.compute(&lib).unwrap_err().contains("Fasenfräser"));
}

#[test]
fn arcs_in_gcode() {
    let lib = ToolLibrary::standard(4150.0);
    let t10 = tool(&lib, ToolKind::FlatEndMill, 10.0);
    let p = program(
        [100.0, 60.0, 10.0],
        Operation::new(
            "Bohrfraesen",
            t10,
            OperationKind::Bore(BoreParams {
                holes: vec![[30.0, 30.0]],
                diameter: 20.0,
                top: None,
                depth: 2.0,
                pitch: Some(1.0),
                stock_to_leave: 0.0,
            }),
        ),
    );
    let c = p.compute(&lib).unwrap();
    let g = &post(&p, &c, &Mach4Options { line_numbers: false, ..Default::default() })[0].content;
    // Helix: half turns, centre incremental from the start point (G91.1).
    assert!(g.contains("G3 X25. Y30. Z-0.5 I-5. J0. F"), "{g}");
    assert!(g.contains("X35. Y30. Z-1. I5. J0."), "{g}");
    // No full circle in one block.
    let mut last = None;
    for l in g.lines() {
        if l.starts_with("G1 ") || l.starts_with("G0 ") {
            last = None;
        }
        if l.contains(" I") {
            let xy: String = l.split(" I").next().unwrap().replace("G3 ", "").replace("G2 ", "");
            let xy: Vec<String> = xy.split_whitespace().take(2).map(str::to_string).collect();
            assert_ne!(Some(xy.clone()), last, "Vollkreis in einem Satz: {l}");
            last = Some(xy);
        }
    }
    assert!(g.ends_with("M30\n"));
}

#[test]
fn hostile_input_is_an_error_not_a_crash() {
    let lib = ToolLibrary::standard(4150.0);
    let t = tool(&lib, ToolKind::FlatEndMill, 10.0);
    let bad = [
        OperationKind::Pocket2D(PocketParams { open_sides: false,
            shape: Shape::Circle { center: [f64::NAN, 0.0], diameter: 20.0 },
            top: None,
            depth: 1.0,
            stepdown: None,
            stepover: None,
            stock_to_leave: 0.0,
            ramp_angle: 2.0,
        }),
        OperationKind::Pocket2D(PocketParams { open_sides: false,
            shape: Shape::Circle { center: [0.0, 0.0], diameter: 50.0 },
            top: None,
            depth: f64::INFINITY,
            stepdown: None,
            stepover: None,
            stock_to_leave: 0.0,
            ramp_angle: 2.0,
        }),
        OperationKind::Contour2D(ContourParams {
            shape: Shape::Polygon { points: vec![] },
            side: Side::Outside,
            top: None,
            depth: 1.0,
            stepdown: None,
            stock_to_leave: 0.0,
            ramp_angle: 2.0,
            climb: true,
            tabs: None,
            skip_narrow: false,
        }),
        OperationKind::Contour2D(ContourParams {
            shape: Shape::Circle { center: [0.0, 0.0], diameter: 20.0 },
            side: Side::Outside,
            top: None,
            depth: 1.0,
            stepdown: Some(0.0),
            stock_to_leave: 0.0,
            ramp_angle: 2.0,
            climb: true,
            tabs: None,
            skip_narrow: false,
        }),
        OperationKind::Contour2D(ContourParams {
            shape: Shape::Circle { center: [0.0, 0.0], diameter: 20.0 },
            side: Side::Outside,
            top: None,
            depth: 1.0,
            stepdown: None,
            stock_to_leave: -1.0,
            ramp_angle: 2.0,
            climb: true,
            tabs: None,
            skip_narrow: false,
        }),
        OperationKind::Contour2D(ContourParams {
            shape: Shape::Circle { center: [0.0, 0.0], diameter: 20.0 },
            side: Side::Outside,
            top: None,
            depth: 1.0,
            stepdown: None,
            stock_to_leave: 0.0,
            ramp_angle: 90.0,
            climb: true,
            tabs: None,
            skip_narrow: false,
        }),
        OperationKind::Slot(SlotParams { a: [0.0, 0.0], b: [f64::NAN, 0.0], top: None, depth: 1.0, stepdown: None, ramp_angle: 2.0 }),
        OperationKind::Bore(BoreParams { holes: vec![], diameter: 20.0, top: None, depth: 1.0, pitch: None, stock_to_leave: 0.0 }),
        OperationKind::Pocket2D(PocketParams { open_sides: false,
            shape: Shape::Rect { min: [0.0, 0.0], max: [10.0, 10.0], corner_radius: 9.0 },
            top: None,
            depth: 1.0,
            stepdown: None,
            stepover: None,
            stock_to_leave: 0.0,
            ramp_angle: 2.0,
        }),
    ];
    for k in bad {
        let p = program([100.0, 100.0, 10.0], Operation::new("X", t, k.clone()));
        assert!(p.compute(&lib).is_err(), "{k:?}");
    }
}

/// 6c: Fusion's tab „Höhen“ and two chains in one 2D-Tasche: the heights follow the stock and
/// the chains, both pockets are cut to the Endhöhe, and nothing goes above the Sicherheitshöhe.
#[test]
fn heights_from_references_and_two_chains() {
    let lib = ToolLibrary::standard(4150.0);
    let t = tool(&lib, ToolKind::FlatEndMill, 6.0);
    let a = Shape::Rect { min: [10.0, 10.0], max: [40.0, 30.0], corner_radius: 4.0 };
    let b = Shape::Circle { center: [70.0, 40.0], diameter: 20.0 };
    let mut op = Operation::new(
        "Tasche",
        t,
        OperationKind::Pocket2D(PocketParams { open_sides: false, shape: a.clone(), top: None, depth: 99.0, stepdown: None, stepover: None, stock_to_leave: 0.0, ramp_angle: 2.0 }),
    );
    op.more_shapes = vec![b.clone()];
    op.heights = Some(Heights {
        clearance: HeightSpec::new(HeightFrom::Retract, 10.0),
        retract: HeightSpec::new(HeightFrom::StockTop, 3.0),
        feed: HeightSpec::old_feed(),
        top: HeightSpec::new(HeightFrom::StockTop, 0.0),
        bottom: HeightSpec::new(HeightFrom::Contour, 0.0),
        contour_z: Some(-2.5),
    });
    let p = program([100.0, 60.0, 10.0], op.clone());
    let c = p.compute(&lib).unwrap_or_else(|e| panic!("{e}"));
    let tp = &c.sections[0].toolpath;
    let zs: Vec<f64> = tp.moves.iter().filter_map(|m| match m {
        Move::Rapid(p) => Some(p[2]),
        Move::Linear { to, .. } | Move::Arc { to, .. } => Some(to[2]),
        Move::Drill { .. } => None,
    }).collect();
    let max = zs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let min = zs.iter().copied().fold(f64::INFINITY, f64::min);
    assert!((max - 13.0).abs() < 1e-9, "Sicherheitshöhe = Rohteiloberkante + 3 + 10: {max}");
    assert!((min + 2.5).abs() < 1e-9, "Endhöhe = Kontur: {min}");
    // Both pockets are cut: the block is lowered in both.
    let mut blk = Block::new([0.0, 0.0], [100.0, 60.0], 0.0);
    blk.cut(tp, 3.0, first_rapid(tp));
    let at = |x: f64, y: f64| blk.floor[((y / CELL).round() as usize) * blk.nx + (x / CELL).round() as usize];
    assert!((at(25.0, 20.0) + 2.5).abs() < 1e-6 && (at(70.0, 40.0) + 2.5).abs() < 1e-6);
    assert!(at(55.0, 20.0).abs() < 1e-9, "between the pockets nothing is cut");
    // „Ausgewählte Kontur(en)“ without a chain says what to do.
    let mut no_chain = op;
    no_chain.heights.as_mut().unwrap().contour_z = None;
    let e = program([100.0, 60.0, 10.0], no_chain).compute(&lib).unwrap_err();
    assert!(e.contains("Geometrie"), "{e}");
}

/// 6c2: Planen und Bohren mit Fusions Höhen. Planen nimmt von der Rohteiloberkante bis zur
/// Modelloberkante ab; Bohren geht bis zum Lochboden, mit „Bohrspitze durchbohren“ um die
/// Spitzenlänge plus die Durchbruchtiefe tiefer.
#[test]
fn facing_and_drilling_follow_the_heights() {
    use solidjak_cam::program::{DrillParams, FacingParams};
    let lib = ToolLibrary::standard(4150.0);
    let mill = tool(&lib, ToolKind::FlatEndMill, 6.0);
    let mut face = Operation::new("Planen1", mill, OperationKind::Facing(FacingParams { top: None, depth: 99.0, stepdown: None, stepover: None, overrun: 2.0 }));
    face.heights = Some(Heights { bottom: HeightSpec::new(HeightFrom::ModelTop, 0.0), ..Heights::default() });
    let mut p = program([100.0, 60.0, 12.0], face);
    p.setup.model_z = Some([-12.0, -2.0]);
    let c = p.compute(&lib).unwrap_or_else(|e| panic!("{e}"));
    let min = c.sections[0].toolpath.min_z().expect("moves");
    assert!((min + 2.0).abs() < 1e-9, "Planen bis Modelloberkante: {min}");

    let drill = lib.tools.iter().find(|t| t.kind == ToolKind::Drill).expect("a drill");
    let tip = drill.point_length();
    let mut op = Operation::new(
        "Bohren1",
        drill.number,
        OperationKind::Drilling(DrillParams {
            holes: vec![[15.0, 40.0], [85.0, 40.0]],
            top: None,
            depth: 99.0,
            tip_through: true,
            cycle: solidjak_cam::toolpath::DrillCycle::ChipBreak,
            peck: None,
            chip_back: 0.1,
            optimize_order: true,
            breakthrough: 0.5,
        }),
    );
    op.heights = Some(Heights { contour_z: Some(-12.0), ..Heights::default() });
    let p = program([100.0, 60.0, 12.0], op);
    let c = p.compute(&lib).unwrap_or_else(|e| panic!("{e}"));
    let min = c.sections[0].toolpath.min_z().expect("moves");
    assert!((min - (-12.0 - tip - 0.5)).abs() < 1e-9, "Lochboden − Spitze − Durchbruch: {min}");
}

/// 6c+: Haltestege an einer Außenkontur ganz durch: „Nach Abstand“ 100 mm → 4 Stege auf
/// ≈ 319 mm Bahn; dort bleibt das Material bis 2 mm über dem Boden stehen, sonst ganz durch.
/// Dreieckig: nirgends senkrecht ins Volle (der Block prüft das).
#[test]
fn contour_with_tabs_leaves_webs() {
    use solidjak_cam::program::Tabs;
    let lib = ToolLibrary::standard(4150.0);
    let t = tool(&lib, ToolKind::FlatEndMill, 6.0);
    let r = 3.0;
    let part = Shape::Rect { min: [10.0, 10.0], max: [110.0, 60.0], corner_radius: 0.0 };
    for triangular in [true, false] {
        let p = program(
            [120.0, 70.0, 10.0],
            Operation::new(
                "Kontur",
                t,
                OperationKind::Contour2D(ContourParams {
                    shape: part.clone(),
                    side: Side::Outside,
                    top: None,
                    depth: 10.0,
                    stepdown: Some(2.0),
                    stock_to_leave: 0.0,
                    ramp_angle: 2.0,
                    climb: true,
                    tabs: Some(Tabs { width: 5.0, height: 2.0, spacing: 100.0, triangular, points: Vec::new() }),
                    skip_narrow: false,
                }),
            ),
        );
        let c = p.compute(&lib).unwrap_or_else(|e| panic!("{e}"));
        assert!(c.warnings.iter().any(|w| w.contains("4 Haltestege")), "{:?}", c.warnings);
        let tp = &c.sections[0].toolpath;
        assert!((c.sections[0].min_z + 10.0).abs() < 1e-9);
        if !triangular {
            // Rechteckig: oben auf dem Steg genau auf Endhöhe + Steghöhe.
            assert!(tp.moves.iter().any(|m| matches!(m, Move::Linear { to, .. } if (to[2] + 8.0).abs() < 1e-9)));
            continue;
        }
        let mut b = Block::new([0.0, 0.0], [120.0, 70.0], 0.0);
        b.cut(tp, r, first_rapid(tp));
        let ring = part.offset(r).unwrap().unwrap().polyline_step(0.25);
        let floor_at = |q: P2| b.floor[(((q[1] - b.lo[1]) / CELL).round() as usize) * b.nx + ((q[0] - b.lo[0]) / CELL).round() as usize];
        let tab: Vec<bool> = ring.pts.iter().map(|q| floor_at(*q) > -9.5).collect();
        let runs = (0..tab.len()).filter(|&i| tab[i] && !tab[(i + tab.len() - 1) % tab.len()]).count();
        assert_eq!(runs, 4, "vier Stege");
        assert!(tab.iter().filter(|x| !**x).count() > tab.len() * 9 / 10, "sonst ganz durch");
        assert!(ring.pts.iter().all(|q| floor_at(*q) >= -10.0 - 1e-9));
    }
    // Zu viele/zu breite Stege und zu hohe Stege werden mit Hinweis abgelehnt.
    for tabs in [Tabs { width: 60.0, height: 2.0, spacing: 50.0, triangular: false, points: Vec::new() }, Tabs { width: 5.0, height: 12.0, spacing: 100.0, triangular: false, points: Vec::new() }] {
        let k = OperationKind::Contour2D(ContourParams {
            shape: part.clone(),
            side: Side::Outside,
            top: None,
            depth: 10.0,
            stepdown: Some(2.0),
            stock_to_leave: 0.0,
            ramp_angle: 2.0,
            climb: true,
            tabs: Some(tabs),
            skip_narrow: false,
        });
        let e = program([120.0, 70.0, 10.0], Operation::new("K", t, k)).compute(&lib).unwrap_err();
        assert!(e.contains("Haltesteg"), "{e}");
    }
}

/// Stufe B (JAK 28.11.): Haltestege „An Punkten“ wie Fusion – je angeklicktem Punkt ein Steg
/// an der nächsten Stelle der Bahn; der Einfahrpunkt rückt in die größte Lücke. Rechteckig:
/// über dem Steg fährt das Werkzeug auf Endhöhe + Steghöhe, sonst bis ganz unten.
#[test]
fn contour_with_tabs_at_points() {
    use solidjak_cam::program::Tabs;
    let lib = ToolLibrary::standard(4150.0);
    let t = tool(&lib, ToolKind::FlatEndMill, 6.0);
    let part = Shape::Rect { min: [10.0, 10.0], max: [110.0, 60.0], corner_radius: 0.0 };
    let kind = |points: Vec<[f64; 2]>| {
        OperationKind::Contour2D(ContourParams {
            shape: part.clone(),
            side: Side::Outside,
            top: None,
            depth: 10.0,
            stepdown: Some(2.0),
            stock_to_leave: 0.0,
            ramp_angle: 2.0,
            climb: true,
            tabs: Some(Tabs { width: 5.0, height: 2.0, spacing: 100.0, triangular: false, points }),
            skip_narrow: false,
        })
    };
    // Mitte unten, Mitte rechts, Mitte links (auf der Teilekante angeklickt).
    let pts = vec![[60.0, 10.0], [110.0, 35.0], [10.0, 35.0]];
    let c = program([120.0, 70.0, 10.0], Operation::new("K", t, kind(pts.clone()))).compute(&lib).unwrap_or_else(|e| panic!("{e}"));
    assert!(c.warnings.iter().any(|w| w.contains("3 Haltestege")), "{:?}", c.warnings);
    let tp = &c.sections[0].toolpath.expanded();
    // Bahnpunkte ganz unten (Z −10) und auf dem Steg (Z −8), jeweils als XY.
    let at = |z: f64| -> Vec<[f64; 2]> {
        tp.moves.iter().filter_map(|m| match m { Move::Linear { to, .. } if (to[2] - z).abs() < 1e-9 => Some([to[0], to[1]]), _ => None }).collect()
    };
    let top = at(-8.0);
    // Jeder Punkt hat einen Steg: auf der Bahn (3 mm außen) liegt dort ein Stück auf Z −8.
    for (q, on_path) in pts.iter().zip([[60.0, 7.0], [113.0, 35.0], [7.0, 35.0]]) {
        let near = top.iter().any(|p| (p[0] - on_path[0]).hypot(p[1] - on_path[1]) <= 2.5 + 3.0 + 1e-6);
        assert!(near, "Steg bei {q:?} fehlt; Steg-Punkte {top:?}");
    }
    // Oben auf der Kante (Y 7, X 30) und unten rechts (X 113, Y 15) ist kein Steg: ganz durch.
    let bottom = at(-10.0);
    assert!(!top.iter().any(|p| (p[1] - 7.0).abs() < 1e-6 && (p[0] - 30.0).abs() < 8.0), "kein Steg bei X 30");
    assert!(bottom.iter().any(|p| (p[1] - 63.0).abs() < 1e-6), "oben ganz durch");
    // Zwei Punkte zu nah beieinander → klare Meldung.
    let e = program([120.0, 70.0, 10.0], Operation::new("K", t, kind(vec![[60.0, 10.0], [64.0, 10.0]]))).compute(&lib).unwrap_err();
    assert!(e.contains("zu nah"), "{e}");
}

/// Solid JAK 13: Vorschubhöhe. Eine Tasche tiefer im Teil (Obere Höhe an der Kontur Z −6):
/// mit „Von Obere Höhe + 5“ kommt das Werkzeug im Eilgang bis Z −1 herunter und taucht erst von
/// dort mit Vorschub ein; vorher (Vorschub ab der Rückzugshöhe Z 5) waren es 6 mm mehr im
/// Eintauchvorschub. Die Bahn im Material bleibt gleich; Bohren startet ebenfalls dort.
#[test]
fn feed_height_rapids_down_to_above_the_top() {
    use solidjak_cam::program::DrillParams;
    let lib = ToolLibrary::standard(4150.0);
    let t = tool(&lib, ToolKind::FlatEndMill, 6.0);
    let shape = Shape::Rect { min: [20.0, 15.0], max: [60.0, 40.0], corner_radius: 4.0 };
    let mut op = Operation::new(
        "Tasche",
        t,
        OperationKind::Pocket2D(PocketParams { open_sides: false, shape, top: None, depth: 99.0, stepdown: None, stepover: None, stock_to_leave: 0.0, ramp_angle: 2.0 }),
    );
    let deep = Heights {
        top: HeightSpec::new(HeightFrom::Contour, 0.0),
        bottom: HeightSpec::new(HeightFrom::Top, -3.0),
        contour_z: Some(-6.0),
        ..Heights::default()
    };
    // Wo beginnt der Vorschub (Start jeder Vorschubbewegung nach einem Eilgang)?
    let feed_starts = |tp: &Toolpath| -> Vec<f64> {
        let e = tp.expanded();
        let mut at = [0.0, 0.0, 100.0];
        let mut rapid = true;
        let mut out = Vec::new();
        for m in &e.moves {
            match *m {
                Move::Rapid(p) => {
                    at = p;
                    rapid = true;
                }
                Move::Linear { to, .. } | Move::Arc { to, .. } => {
                    if rapid {
                        out.push(at[2]);
                    }
                    at = to;
                    rapid = false;
                }
                Move::Drill { .. } => {}
            }
        }
        out
    };
    // 21: das Material über Z −6 ist schon weg (sonst legt Solid JAK die Eilgänge jetzt selbst
    // höher) – das Rohteil fängt hier also bei Z −6 an.
    let lower = |op: &Operation| {
        let p = program([100.0, 60.0, 10.0], op.clone());
        let gone = solidjak_cam::stocksim::ZMap::with_columns(&p.setup.stock, 0.4, 1_500_000, None, |_, _| Some((-10.0, -6.0)));
        p.compute_from(&lib, None, Some(&gone))
    };
    op.heights = Some(deep);
    let new = lower(&op).unwrap_or_else(|e| panic!("{e}"));
    op.heights = Some(Heights { feed: HeightSpec::old_feed(), ..deep });
    let old = lower(&op).unwrap_or_else(|e| panic!("{e}"));
    let (n, o) = (&new.sections[0].toolpath, &old.sections[0].toolpath);
    let (fn_, fo) = (feed_starts(n), feed_starts(o));
    assert!(!fn_.is_empty() && fn_.iter().all(|z| (z + 1.0).abs() < 1e-9), "Vorschub ab Z −1: {fn_:?}");
    assert!(fo.iter().all(|z| (z - 5.0).abs() < 1e-9), "vorher ab der Rückzugshöhe Z 5: {fo:?}");
    // Im Material dasselbe: der Block wird gleich ausgefräst, die Rückzüge gehen weiter auf Z 5.
    // (Das Material darüber ist schon weg – sonst wäre „Obere Höhe Z −6“ falsch gewählt, und
    // der Eilgang auf Z −1 ginge ins Material; das meldet dann die Simulation.)
    let mut a = Block::new([0.0, 0.0], [100.0, 60.0], -6.0);
    let mut b = Block::new([0.0, 0.0], [100.0, 60.0], -6.0);
    a.cut(n, 3.0, first_rapid(n));
    b.cut(o, 3.0, first_rapid(o));
    assert!(a.floor.iter().zip(&b.floor).all(|(x, y)| (x - y).abs() < 1e-9));
    let max_rapid = |tp: &Toolpath| tp.moves.iter().filter_map(|m| if let Move::Rapid(p) = m { Some(p[2]) } else { None }).fold(f64::MIN, f64::max);
    assert_eq!(max_rapid(n), max_rapid(o));
    let (_, cut_n, _) = n.lengths([0.0, 0.0, 15.0]);
    let (_, cut_o, _) = o.lengths([0.0, 0.0, 15.0]);
    let k = fn_.len() as f64;
    assert!((cut_o - cut_n - 6.0 * k).abs() < 1e-6, "je Eintauchen 6 mm weniger im Vorschub: {cut_o} − {cut_n} ({k} ×)");

    // Bohren: Vorschub beginnt an der Vorschubhöhe, zwischen den Löchern auf der Rückzugshöhe.
    let drill = lib.tools.iter().find(|t| t.kind == ToolKind::Drill).expect("a drill");
    let mut d = Operation::new(
        "Bohren1",
        drill.number,
        OperationKind::Drilling(DrillParams {
            holes: vec![[30.0, 25.0], [50.0, 25.0]],
            top: None,
            depth: 99.0,
            tip_through: false,
            cycle: solidjak_cam::toolpath::DrillCycle::Simple,
            peck: None,
            chip_back: 0.1,
            optimize_order: true,
            breakthrough: 0.0,
        }),
    );
    d.heights = Some(Heights { top: HeightSpec::new(HeightFrom::Contour, 0.0), bottom: HeightSpec::new(HeightFrom::Top, -4.0), contour_z: Some(-6.0), ..Heights::default() });
    let c = program([100.0, 60.0, 10.0], d).compute(&lib).unwrap_or_else(|e| panic!("{e}"));
    let tp = &c.sections[0].toolpath;
    assert_eq!(feed_starts(tp), vec![-1.0, -1.0]);
    let e = tp.expanded();
    let mut at = [0.0, 0.0, 100.0];
    for m in &e.moves {
        if let Move::Rapid(p) = *m {
            if (p[0] - at[0]).hypot(p[1] - at[1]) > 1e-9 {
                assert!(at[2] >= 5.0 - 1e-9 && p[2] >= 5.0 - 1e-9, "quer nur oben: {at:?} → {p:?}");
            }
            at = p;
        } else if let Move::Linear { to, .. } = *m {
            at = to;
        }
    }
}

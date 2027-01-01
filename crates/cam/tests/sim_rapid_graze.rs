//! Solid JAK 14: Fehlalarm „Kollision im Eilgang“ beim Einfahren neben einer Wand.

use solidjak_cam::program::Rough3DParams;
use solidjak_cam::stocksim::{SimCutter, Timeline, ZMap};
use solidjak_cam::surface::TriMesh;
use solidjak_cam::*;
type P3 = [f64; 3];
fn block(lo: P3, hi: P3) -> Vec<[P3; 3]> {
    let p = |i: usize| [if i & 1 == 0 { lo[0] } else { hi[0] }, if i & 2 == 0 { lo[1] } else { hi[1] }, if i & 4 == 0 { lo[2] } else { hi[2] }];
    let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]];
    quads.iter().flat_map(|q| [[p(q[0]), p(q[1]), p(q[2])], [p(q[0]), p(q[2]), p(q[3])]]).collect()
}
/// Solid JAK 14: Adaptiv 3D fährt nach der Helix im Eilgang auf eine geräumte Bahn hinunter
/// (0,1 mm über dem Boden). Der Fräser steht dort genau an der Wand der Helix-Bohrung; über den
/// G-Code (0,001 mm, Bögen als Sehnen) meldete die Simulation das als „Kollision im Eilgang“.
/// Ein Eilgang, der nur streift, ist keine Kollision.
#[test]
fn adaptive_links_that_only_graze_a_wall_are_no_rapid_collision() {
    // Teil 100×60×20 mit Tasche 40×20×5 oben (bei X10 Y20), Rohteil +1 rundum, Nullpunkt oben links vorne.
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
    let op = Operation::new("A", 4, OperationKind::Rough3D(Rough3DParams { adaptive: true, top: None, bottom: None, stepdown: None, stepover: Some(2.0), stock_radial: 0.0, stock_axial: 0.0, tolerance: 0.02, ramp_angle: 2.0, climb: true, fine_stepdown: None }));
    let p = NcProgram { number: 1, name: "t".into(), comment: String::new(), machine: Machine::jak_mill(), setup: su.clone(), operations: vec![op] };
    let c = p.compute_with(&lib, Some(&mesh)).unwrap();
    let (run, marks) = solidjak_cam::ncread::of_program(&p, &c, &Default::default()).unwrap();
    let tl = Timeline::from_nc(&p.machine, &c.sections, &run, &marks, 0.5, 3_000_000).unwrap();
    let cut: Vec<SimCutter> = tl.sections.iter().map(|s| SimCutter::of(&s.tool)).collect();
    let mut z = ZMap::new(&su.stock, 0.05, 4_000_000, Some(std::sync::Arc::new(mesh)));
    let mut probs = Vec::new();
    z.run(&tl, &cut, 0, tl.steps.len(), &mut probs);
    for pr in probs.iter().take(10) {
        println!("{} at {:?} t={:.0}", pr.what, pr.p, pr.t);
    }
    assert!(probs.is_empty(), "{} Meldungen, z. B. {:?}", probs.len(), probs.first());
}

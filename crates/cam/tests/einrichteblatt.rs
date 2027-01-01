//! 28: das Einrichteblatt mit Bildern. `SOLIDJAK_BLATT=<Ordner>` schreibt es zum Ansehen dorthin.

use solidjak_cam::fixture::FixtureSetup;
use solidjak_cam::program::{Computed, DrillParams, FacingParams, PocketParams};
use solidjak_cam::setup_sheet::{Sheet, html};
use solidjak_cam::surface::TriMesh;
use solidjak_cam::toolpath::DrillCycle;
use solidjak_cam::*;

const SIZE: [f64; 3] = [100.0, 60.0, 20.0];

/// Eine Platte 100 × 60 × 20 mm, vorne links oben genullt: Tasche in der Mitte, zwei Löcher.
fn part(lib: &ToolLibrary) -> (NcProgram, Computed, TriMesh) {
    let find = |kind: ToolKind, d: f64| lib.tools.iter().find(|t| t.kind == kind && t.diameter == d).unwrap().number;
    let mut setup = Setup::new("Setup1", SIZE);
    setup.material = Some(Material::Steel);
    setup.fixture = Some(FixtureSetup { blocks: Some(30.0), ..FixtureSetup::new("wabeco_40592") });
    let program = NcProgram {
        number: 1001,
        name: "Halteplatte <1>".into(),
        comment: String::new(),
        machine: Machine::jak_mill(),
        setup,
        operations: vec![
            Operation::new("Planen1", find(ToolKind::FlatEndMill, 12.0), OperationKind::Facing(FacingParams { top: None, depth: 0.5, stepdown: None, stepover: None, overrun: 2.0 })),
            Operation::new(
                "2D-Tasche1",
                find(ToolKind::FlatEndMill, 8.0),
                OperationKind::Pocket2D(PocketParams {
                    open_sides: false,
                    shape: Shape::Rect { min: [30.0, 15.0], max: [70.0, 45.0], corner_radius: 6.0 },
                    top: Some(-0.5),
                    depth: 5.5,
                    stepdown: None,
                    stepover: None,
                    stock_to_leave: 0.0,
                    ramp_angle: 2.0,
                }),
            ),
            Operation::new(
                "Bohren1",
                find(ToolKind::Drill, 5.0),
                OperationKind::Drilling(DrillParams {
                    holes: vec![[12.0, 30.0], [88.0, 30.0]],
                    top: Some(-0.5),
                    depth: 4.0,
                    tip_through: false,
                    cycle: DrillCycle::ChipBreak,
                    peck: None,
                    chip_back: 0.1,
                    optimize_order: true,
                    breakthrough: 0.0,
                }),
            ),
        ],
    };
    let computed = program.compute(lib).unwrap();
    // Quader aus vier Kästen um die Tasche und ihrem Boden, das genügt fürs Bild.
    let mut tris = Vec::new();
    let mut faces = Vec::new();
    let top = -0.5;
    for (a, b) in [([0.0, 0.0], [100.0, 15.0]), ([0.0, 45.0], [100.0, 60.0]), ([0.0, 15.0], [30.0, 45.0]), ([70.0, 15.0], [100.0, 45.0])] {
        solid([a[0], a[1], -SIZE[2]], [b[0], b[1], top], &mut tris, &mut faces);
    }
    solid([30.0, 15.0, -SIZE[2]], [70.0, 45.0, -6.0], &mut tris, &mut faces);
    (program, computed, TriMesh::with_faces(tris, faces))
}

fn solid(a: [f64; 3], b: [f64; 3], tris: &mut Vec<[[f64; 3]; 3]>, faces: &mut Vec<u32>) {
    for axis in 0..3 {
        for (n, c) in [a[axis], b[axis]].into_iter().enumerate() {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let at = |s: f64, t: f64| {
                let mut p = [0.0; 3];
                (p[axis], p[u], p[v]) = (c, s, t);
                p
            };
            let q = [at(a[u], a[v]), at(b[u], a[v]), at(b[u], b[v]), at(a[u], b[v])];
            tris.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
            // Gleiche Ebene, gleiche Fläche: so gibt es zwischen den Kästen keine Linie.
            let id = (axis * 2 + n) as u32 * 1000 + (c * 10.0).abs() as u32;
            faces.extend([id, id]);
        }
    }
}

fn show(name: &str, page: &str) {
    if let Some(dir) = std::env::var_os("SOLIDJAK_BLATT") {
        std::fs::write(std::path::Path::new(&dir).join(name), page).unwrap();
    }
}

#[test]
fn two_setups_with_pictures_words_and_boxes_to_tick() {
    let lib = ToolLibrary::standard(4150.0);
    let (first, c1, mesh) = part(&lib);
    let mut second = first.clone();
    second.setup.name = "Setup2 (Teil gewendet)".into();
    second.setup.wcs = 55;
    second.setup.fixture = None;
    second.operations.truncate(1);
    let c2 = second.compute(&lib).unwrap();
    let page = html(&[
        Sheet { program: &first, computed: &c1, model: Some(&mesh), locked: None },
        Sheet { program: &second, computed: &c2, model: None, locked: Some("Rohteil fehlt".into()) },
    ]);
    show("zwei_setups.html", &page);
    for text in [
        "<h1>Einrichteblatt: 1001 Halteplatte &lt;1&gt;</h1>",
        "Setup 1 von 2: Setup1",
        "Setup 2 von 2: Setup2 (Teil gewendet)",
        "Distanzblöcke 30 mm",
        "Rohteil 100 × 60 × 20",
        "Nullpunkt G54",
        "Nullpunkt G55",
        "tiefster Punkt Z −6",
        "X0: linke Kante<br>Y0: vordere Kante<br>Z0: Oberkante Rohteil",
        "Schaftfräser Ø 8 mm",
        "<td>2D-Tasche1</td>",
        ">Gespannt</label>",
        ">Nullpunkt gesetzt</label>",
        ">Werkzeuge drin</label>",
        "Für dieses Setup gibt es noch keinen G-Code: Rohteil fehlt",
        "Kein Spannmittel im Setup",
    ] {
        assert!(page.contains(text), "{text} fehlt");
    }
    // Seite, oben und schräg für das erste Setup; das zweite hat kein Modell.
    assert_eq!(page.matches("data:image/png;base64,").count(), 3);
    // Ohne die Bilder: in deren Buchstabensalat kann alles stehen.
    let words: String = page.split("data:image/png;base64,").enumerate().map(|(i, t)| if i == 0 { t } else { t.split_once('"').map_or("", |(_, t)| t) }).collect();
    assert!(!words.contains("NaN") && !words.contains("inf"));
    // Nichts aus dem Netz: das Blatt geht auch in der Werkstatt ohne WLAN.
    assert!(!words.contains("http"));
}

/// Mehrere gleiche Teile, jedes im eigenen Schraubstock, mit dem Nullpunkt in der Mitte.
#[test]
fn many_parts_are_all_drawn() {
    let lib = ToolLibrary::standard(4150.0);
    let (mut p, _, mesh) = part(&lib);
    let mut parts = multi::Parts::new(2, 1, 140.0, 100.0);
    parts.own_vise = true;
    p.setup.parts = Some(parts);
    let c = p.compute(&lib).unwrap();
    let one = || Ok(stocksim::ZMap::new(&p.setup.stock, 0.4, 1_500_000, None));
    let (all, c) = multi::lay_out(&p, &c, one, false).unwrap();
    let page = html(&[Sheet { program: &all, computed: &c, model: Some(&mesh), locked: None }]);
    show("zwei_teile.html", &page);
    assert!(page.contains(">Teil 1</text>") && page.contains(">Teil 2</text>") && !page.contains(">Teil 3</text>"));
    assert!(page.contains("<td>2D-Tasche1</td>"));
}

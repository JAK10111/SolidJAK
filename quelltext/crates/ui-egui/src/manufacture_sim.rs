//! Solid JAK 7: AKTIONEN → Simulieren wie in Fusion.
//!
//! Rechts das Fenster „SIMULIEREN“ (Anzeige, Infos, gefundene Probleme), unten die Abspielleiste
//! (⏮ ◀ ▶/⏸ ▶ ⏭, Zeitleiste mit den Bearbeitungen, Geschwindigkeit). Im 3D-Fenster steht statt
//! des Modells das Rohteil, das Werkzeug fährt die Bahn ab und nimmt Material weg
//! (Kern: `cam::stocksim`). Eilgänge durchs Material sind Kollisionen, Schnitte ins Teil werden rot.

mod chain;

use std::sync::Arc;

use egui::{Color32, Pos2, Stroke, vec2};
use solidcraft_engine::cam;
use solidcraft_engine::cam::stocksim::{Problem, SimCutter, TILE, Timeline, ZMap};

use crate::SolveApp;
use crate::gpu::GpuScene;
use crate::ui_kit;

/// Farben der Bearbeitungen im Rohteil (wie Fusion „nach Bearbeitung“).
const OP_COLORS: [[u8; 3]; 8] = [[86, 160, 230], [240, 160, 60], [120, 190, 110], [200, 120, 200], [230, 210, 80], [90, 200, 200], [220, 110, 110], [160, 160, 230]];
const STOCK: [u8; 3] = [214, 206, 188];
const DAMAGE: [u8; 3] = [225, 40, 40];
/// 17 Teil 3: Farben für „Vergleich“ (Rohteil gegen Modell) wie Fusion: im Maß grün, Rest
/// in drei Blautönen, durch (neben dem Teil, nichts mehr da) grau.
const CMP_OK: [u8; 3] = [70, 190, 95];
const CMP_NEAR: [u8; 3] = [130, 190, 245];
const CMP_MID: [u8; 3] = [60, 125, 225];
const CMP_FAR: [u8; 3] = [35, 65, 165];
const CMP_GONE: [u8; 3] = [150, 150, 150];
/// 30: ins Teil gefräst: höchstens 0,1 mm und höchstens 0,5 mm (tiefer: `DAMAGE`).
const CMP_HURT_NEAR: [u8; 3] = [245, 205, 50];
const CMP_HURT_MID: [u8; 3] = [240, 130, 35];

const PATH_MODES: [&str; 3] = ["Bisher", "Alles", "Aus"];

/// 8: Abstand der Rohteil-Punkte (mm) und höchstens so viele Punkte im ganzen Rohteil. Angelegt
/// werden nur die Kacheln, in denen gefräst wird.
const SIM_CELL: f64 = 0.05;
const SIM_MAX_CELLS: usize = 4_000_000;
/// 8: Kacheln je Anzeige-Block (Seitenlänge): ein Block wird nur neu hochgeladen, wenn sich in
/// ihm (oder am Rand daneben) etwas geändert hat.
const BLOCK_TILES: usize = 4;
/// 8: höchstens so viele Dreiecke im 3D-Fenster, sonst jeder 2./4. Punkt.
const TRI_BUDGET: usize = 1_600_000;
/// 8: so lange (ms) darf das Rechnen pro Bild dauern, damit das Fenster flüssig bleibt.
const FRAME_BUDGET_MS: f64 = 30.0;

/// 8: JAKs Maschine (STEP im Programm), je Baugruppe fertige Dreiecke für die Grafikkarte.
type MachineTris = Vec<(cam::kinematics::Role, Arc<crate::gpu::SharedTris>)>;

/// 9: der Schraubstock als Dreiecke: fester Teil und lose Backe (mit Schraube und Bolzen).
type ViseTris = (Arc<crate::gpu::SharedTris>, Arc<crate::gpu::SharedTris>);

/// 9: Laden des Schraubstocks im Hintergrund.
#[derive(Default)]
struct ViseLoad {
    job: Option<std::thread::JoinHandle<Result<ViseTris, String>>>,
    tris: Option<ViseTris>,
    error: Option<String>,
}

impl Clone for ViseLoad {
    fn clone(&self) -> Self {
        ViseLoad { job: None, tris: self.tris.clone(), error: self.error.clone() }
    }
}

impl std::fmt::Debug for ViseLoad {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ViseLoad(geladen: {})", self.tris.is_some())
    }
}

impl ViseLoad {
    fn start(&mut self, vise: &cam::fixture::Vise) {
        if self.job.is_some() || self.tris.is_some() || self.error.is_some() {
            return;
        }
        let vise = vise.clone();
        self.job = Some(std::thread::spawn(move || {
            let m = solidcraft_engine::cmd::manufacture::vise_meshes(&vise)?;
            Ok((Arc::new(crate::gpu::SharedTris::new(&m.fixed)), Arc::new(crate::gpu::SharedTris::new(&m.loose))))
        }));
    }

    fn poll(&mut self) -> bool {
        if self.job.as_ref().is_some_and(|j| j.is_finished())
            && let Some(j) = self.job.take()
        {
            match j.join() {
                Ok(Ok(t)) => self.tris = Some(t),
                Ok(Err(e)) => self.error = Some(e),
                Err(_) => self.error = Some("Schraubstock: Einlesen abgebrochen".into()),
            }
        }
        self.job.is_some()
    }
}

/// 9: Spannmittel des Setups, auf den Tisch gestellt.
#[derive(Clone, Debug)]
pub struct Holding {
    pub vise: cam::fixture::Vise,
    pub setup: cam::fixture::FixtureSetup,
    pub place: cam::fixture::Placement,
    /// Tisch-Bezug → Werkstück-Koordinaten: + dies.
    pub to_work: [f64; 3],
    /// Tisch: Breite X, Tiefe Y.
    pub table: [f64; 2],
    /// 27: mehrere gleiche Teile, wie sie liegen.
    parts: Option<cam::Parts>,
}

/// 9.1: die zwei Distanzblöcke (Tisch-Rahmen, min/max) unter dem Rohteil, keine ohne Höhe.
/// 27: bei mehreren Teilen je Reihe zwei durchgehende, im eigenen Schraubstock je Teil.
pub(crate) fn distance_blocks(p: &cam::fixture::Placement, parts: Option<&cam::Parts>) -> Vec<([f64; 3], [f64; 3])> {
    if p.parallels < 0.05 {
        return Vec::new();
    }
    let (min, max) = (p.stock_min, p.stock_max);
    let (z0, z1) = (min[2] - p.parallels, min[2]);
    let (nx, ny, dx, dy) = parts.map_or((1, 1, 0.0, 0.0), |q| (if q.own_vise { q.nx.max(1) } else { 1 }, q.ny.max(1), q.dx, q.dy));
    let (w, d) = (max[0] - min[0] - f64::from(nx - 1) * dx, max[1] - min[1] - f64::from(ny - 1) * dy);
    let t = (d / 4.0).clamp(1.0, 8.0);
    (0..ny)
        .flat_map(|j| (0..nx).map(move |i| (i, j)))
        .flat_map(|(i, j)| {
            let (x, y) = (min[0] + f64::from(i) * dx, min[1] + f64::from(j) * dy);
            [([x, y + d - t, z0], [x + w, y + d, z1]), ([x, y, z0], [x + w, y + t, z1])]
        })
        .collect()
}

/// 9.1: ein Quader von `min` bis `max` (flache Dreiecke) – in echter Größe, weil die Anzeige
/// unsichtbare Teile über den Rahmen des Netzes aussortiert (ein skalierter Einheitswürfel
/// verschwand, sobald seine Ecke aus dem Bild war).
pub(crate) fn box_tris(min: [f64; 3], max: [f64; 3]) -> Arc<crate::gpu::SharedTris> {
    {
        use cad_values::Vec3;
        let mut m = solidcore_tess::Mesh::default();
        // (Normale, vier Ecken gegen den Uhrzeigersinn von außen).
        let faces: [([f64; 3], [[f64; 3]; 4]); 6] = [
            ([0.0, 0.0, -1.0], [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0], [1.0, 0.0, 0.0]]),
            ([0.0, 0.0, 1.0], [[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 1.0, 1.0], [0.0, 1.0, 1.0]]),
            ([0.0, -1.0, 0.0], [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 1.0], [0.0, 0.0, 1.0]]),
            ([0.0, 1.0, 0.0], [[0.0, 1.0, 0.0], [0.0, 1.0, 1.0], [1.0, 1.0, 1.0], [1.0, 1.0, 0.0]]),
            ([-1.0, 0.0, 0.0], [[0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 1.0], [0.0, 1.0, 0.0]]),
            ([1.0, 0.0, 0.0], [[1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [1.0, 1.0, 1.0], [1.0, 0.0, 1.0]]),
        ];
        for (n, q) in faces {
            let base = m.positions.len() as u32;
            for c in q {
                let c = [min[0] + c[0] * (max[0] - min[0]), min[1] + c[1] * (max[1] - min[1]), min[2] + c[2] * (max[2] - min[2])];
                m.positions.push(Vec3::new(c[0], c[1], c[2]));
                m.normals.push(Vec3::new(n[0], n[1], n[2]));
            }
            m.triangles.push([base, base + 1, base + 2]);
            m.triangles.push([base, base + 2, base + 3]);
            m.tri_face.push(0);
            m.tri_face.push(0);
        }
        Arc::new(crate::gpu::SharedTris::new(&m))
    }
}

impl Holding {
    fn work(&self, p: [f64; 3]) -> [f64; 3] {
        [p[0] + self.to_work[0], p[1] + self.to_work[1], p[2] + self.to_work[2]]
    }
}

/// 9: Rechtsklick → „Ausrichten“: Schraubstock (Maß X ab linker, Y ab vorderer Tischkante) oder
/// Rohteil (verschieben längs der Backen, Distanzblöcke darunter).
#[derive(Clone, Debug, PartialEq)]
pub enum Align {
    Vise { x: String, y: String },
    Stock { shift_x: String, blocks: String },
}

/// 8: Laden der Maschine im Hintergrund (das Einlesen dauert einige Sekunden).
#[derive(Default)]
struct MachineLoad {
    job: Option<std::thread::JoinHandle<Result<MachineTris, String>>>,
    tris: Option<Arc<MachineTris>>,
    error: Option<String>,
}

impl Clone for MachineLoad {
    fn clone(&self) -> Self {
        MachineLoad { job: None, tris: self.tris.clone(), error: self.error.clone() }
    }
}

impl std::fmt::Debug for MachineLoad {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "MachineLoad(geladen: {}, Fehler: {:?})", self.tris.is_some(), self.error)
    }
}

impl MachineLoad {
    fn start(&mut self) {
        if self.job.is_some() || self.tris.is_some() || self.error.is_some() {
            return;
        }
        self.job = Some(std::thread::spawn(|| {
            let groups = solidcraft_engine::cmd::manufacture::machine_meshes()?;
            Ok(groups.iter().map(|g| (g.role, Arc::new(crate::gpu::SharedTris::new(&g.mesh)))).collect())
        }));
    }

    /// `true` while it loads.
    fn poll(&mut self) -> bool {
        if self.job.as_ref().is_some_and(|j| j.is_finished())
            && let Some(j) = self.job.take()
        {
            match j.join() {
                Ok(Ok(t)) => self.tris = Some(Arc::new(t)),
                Ok(Err(e)) => self.error = Some(e),
                Err(_) => self.error = Some("Maschine: Einlesen abgebrochen".into()),
            }
        }
        self.job.is_some()
    }
}

/// 8: die fertigen Anzeige-Blöcke des Rohteils.
#[derive(Clone, Default)]
struct StockBlocks(Vec<Option<(u64, Arc<crate::gpu::BlockBytes>)>>);

impl std::fmt::Debug for StockBlocks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "StockBlocks({})", self.0.iter().flatten().count())
    }
}

#[derive(Clone, Debug)]
pub struct SimView {
    /// 17: die Abspielleiste stand in dieser Simulation schon einmal (beim ersten Bild unten
    /// hinsetzen, auch wenn eine alte Lage gemerkt war; danach frei verschiebbar).
    bar_placed: bool,
    tl: Timeline,
    cutters: Vec<SimCutter>,
    zmap: ZMap,
    /// Zeit (s) der Abspielposition.
    pub t: f64,
    pub playing: bool,
    /// Geschwindigkeit als Zehnerpotenz (0 = Echtzeit, 3 = 1000-fach).
    speed: f32,
    applied: usize,
    /// 8: bis zu diesem Schritt soll das Rohteil gerechnet sein (wird in Häppchen nachgezogen).
    target: usize,
    /// 8: Anzeige-Blöcke des Rohteils (Kennung der Kacheln, fertige Dreiecke).
    blocks: StockBlocks,
    stride: usize,
    /// 9.4 (Punkt 4): Schrittweite je Block nach Zoom – nah dran jeder Punkt (fein), weit weg
    /// oder außerhalb des Bildes gröber. `lod_key` merkt sich die Auswahl.
    lod: Vec<usize>,
    lod_key: u64,
    scene_lod: u64,
    problems: Vec<Problem>,
    /// 19: „Achtung“-Hinweise der Bearbeitungen (z. B. Material über der Fläche bei Horizontal).
    notes: Vec<String>,
    show_tool: bool,
    path_mode: usize,
    /// 22 (JAK 24.12.): Eilgänge bzw. Eintauchen/Rampen in der Bahn einzeln zeigen.
    show_rapids: bool,
    show_leads: bool,
    /// 22: Schnittvorschub je Bearbeitung (der häufigste); anderer Vorschub = Eintauchen/Rampe.
    main_feed: Vec<f64>,
    /// 22: der G-Code der Simulation (für die Anzeige der Zeile).
    nc: Vec<String>,
    /// 22: Zwischenstände des Abtrags (Schritt, Stand) – Zurückspulen rechnet ab dem letzten davor.
    snaps: Vec<(usize, cam::stocksim::ZMapSnap)>,
    show_stock: bool,
    show_model: bool,
    /// 17 Teil 3: Rohteil-Farben „Vergleich mit dem Modell“ und die Toleranz dafür (mm).
    pub compare: bool,
    pub cmp_tol: String,
    /// 30: der Vergleich als Zahlen (Stand des Rohteils, Toleranz) und die gezeigte Stelle.
    report: Option<((u64, u32), cam::stocksim::compare::Report)>,
    mark: Option<cam::stocksim::compare::Spot>,
    scene_colors: u64,
    /// 8: JAKs Maschine anzeigen (Tisch, Spindel und Gestell fahren mit).
    show_machine: bool,
    /// 31: gezeichnet ist nur die JAK Fräse.
    drawn: bool,
    machine: MachineLoad,
    /// Mitte unten des Rohteils (Werkstück-Koordinaten), steht auf der Tischmitte.
    stock_base: [f64; 3],
    /// Wo die Maschine zuletzt gezeichnet wurde (Zeit), damit sie beim Abspielen mitfährt.
    machine_at: f64,
    /// 8.1: um so viel ist die Kamera mit dem Kreuztisch mitgewandert (Szene-Koordinaten), damit
    /// das Gestell still steht und Tisch und Teil fahren – wie an der echten Maschine.
    cam_shift: [f64; 3],
    scene_rev: u64,
    scene_at: f64,
    scene_flags: (bool, bool, bool),
    origin: [f64; 3],
    /// 14: gewendetes Setup: das Modell in Werkstück-Lage (das echte liegt im Modell anders
    /// herum), für „Modell anzeigen“.
    turned_model: Option<Arc<cam::surface::TriMesh>>,
    /// 14: Hinweis, ob das Rohteil aus dem Setup davor kommt.
    pub carried_note: Option<String>,
    model_body: Option<String>,
    last: Option<f64>,
    /// Nur diese Bearbeitung (Rechtsklick → Simulieren) oder alle.
    pub only: Option<String>,
    /// 9: Spannmittel (Schraubstock) mit Lage auf dem Tisch, Ausrichten (9.1: gemeinsam mit der
    /// normalen CAM-Ansicht).
    pub fix: Fixturing,
    /// 9.1: Fenster „SIMULIEREN“ eingeklappt.
    pub collapsed: bool,
    /// 27: „Ab hier weitermachen …“ gedrückt, in dieser Zeile (ab 1).
    pub resume: Option<usize>,
    /// 26: „Alle Setups“ nacheinander (leer: nur eins).
    chain: Option<chain::Chain>,
    /// 26: es gibt noch andere Setups mit Bearbeitungen.
    more_setups: bool,
    /// 26: das Teil wird gerade umgespannt.
    flip: Option<chain::Flip>,
    /// 26: gewünschter Wechsel (anderes Setup, alle oder nur eins).
    pub(crate) go: Option<chain::Go>,
}

/// 9 / 9.1: Spannmittel des Setups – Lage, geladenes Modell, Fenster „Ausrichten“. Wird in der
/// Simulation und (9.1) in der normalen CAM-Ansicht benutzt.
#[derive(Clone, Debug, Default)]
pub struct Fixturing {
    pub holding: Option<Holding>,
    vise: ViseLoad,
    pub show: bool,
    /// Offenes Fenster „Ausrichten“.
    pub align: Option<Align>,
    /// An den Kern zu schicken (`cam.setup` mit `fixture`).
    pub apply: Option<serde_json::Value>,
    align_error: Option<String>,
    /// 26: ein anderes als das aktive Setup wird gezeigt: hier nichts verstellen (`cam.setup`
    /// ändert immer das aktive).
    locked: bool,
    /// Werkstück → Welt (Modell), wie [`crate::manufacture_panel::work_frame`] (14: in der
    /// Simulation aufrecht).
    frame: crate::manufacture_panel::WorkFrame,
}

impl Fixturing {
    /// Das Spannmittel des Setups `su` (keins: `holding` leer). `origin`: Werkstück → Welt.
    /// 27: mit mehreren Teilen alle, wie sie auf dem Tisch stehen.
    /// 31: `table`: Größe des Tisches in X und Y.
    pub fn of(su: &cam::Setup, table: [f64; 2], frame: crate::manufacture_panel::WorkFrame) -> Fixturing {
        let all = cam::multi::layout(su).ok();
        let su = all.as_ref().unwrap_or(su);
        let stock_base = [(su.stock.min[0] + su.stock.max[0]) / 2.0, (su.stock.min[1] + su.stock.max[1]) / 2.0, su.stock.min[2]];
        let holding = su.fixture.as_ref().and_then(|f| {
            let vise = f.vise()?;
            let place = cam::fixture::place(&vise, f, su.stock.size(), table);
            let sb = place.stock_base();
            let to_work = [stock_base[0] - sb[0], stock_base[1] - sb[1], stock_base[2] - sb[2]];
            Some(Holding { vise, setup: f.clone(), place, to_work, table, parts: su.laid_out().copied() })
        });
        Fixturing { holding, show: true, frame, ..Default::default() }
    }

    /// Nach neuem Setup: Anzeige und geladenes Modell übernehmen.
    pub fn carry_from(&mut self, old: &Fixturing) {
        self.show = old.show;
        if self.holding.as_ref().map(|h| &h.vise) == old.holding.as_ref().map(|h| &h.vise) {
            self.vise = old.vise.clone();
        }
    }

    /// 9.1: Lage und Nullpunkt aus dem Setup übernehmen; Laden und „Ausrichten“ bleiben.
    pub fn update_from(&mut self, fresh: Fixturing) {
        if self.holding.as_ref().map(|h| &h.vise) != fresh.holding.as_ref().map(|h| &h.vise) {
            self.vise = ViseLoad::default();
        }
        self.holding = fresh.holding;
        self.frame = fresh.frame;
    }

    /// 9.1: die Szene der normalen CAM-Ansicht: Tisch, Schraubstock, Distanzblöcke und (`stock`)
    /// das Rohteil halbdurchsichtig. Gibt den Rahmen in Welt-Koordinaten zurück.
    pub fn table_scene(&self, sc: &mut GpuScene, stock: bool) -> Option<solidcraft_engine::geom::Aabb3> {
        let h = self.holding.as_ref()?;
        let fr = self.frame;
        self.scene(sc);
        let mut lo = [f64::MAX; 3];
        let mut hi = [f64::MIN; 3];
        let mut add_box = |sc: &mut GpuScene, key: u64, min: [f64; 3], max: [f64; 3], rgba: [u8; 4], look: crate::gpu::InstanceLook| {
            let (a, b) = fr.world_box(h.work(min), h.work(max));
            for k in 0..3 {
                lo[k] = lo[k].min(a[k]);
                hi[k] = hi[k].max(b[k]);
            }
            let color = sc.color(rgba);
            let tris = box_tris(a, b);
            let mut inst = crate::gpu::InstancedMesh { key, tris, instances: Vec::new(), look, levels: Vec::new(), closed: true, edges: None };
            inst.place([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]], color);
            sc.instanced.push(inst);
        };
        // T-Nutentisch als Platte (Oberkante = Tisch-Z 0).
        add_box(sc, 0x5441_424c_0000, [0.0, 0.0, -20.0], [h.table[0], h.table[1], 0.0], [70, 78, 92, 255], crate::gpu::InstanceLook::Opaque);
        if stock {
            add_box(sc, 0x5354_4f43_0000, h.place.stock_min, h.place.stock_max, [120, 200, 90, 90], crate::gpu::InstanceLook::Faded);
        }
        let (sa, sb) = fr.world_box(h.work(h.place.stock_min), h.work(h.place.stock_max));
        lo[2] = lo[2].min(sa[2]);
        hi[2] = hi[2].max(sb[2]);
        Some(solidcraft_engine::geom::Aabb3 {
            min: cad_values::Vec3::new(lo[0], lo[1], lo[2]),
            max: cad_values::Vec3::new(hi[0], hi[1], hi[2]),
        })
    }

    /// Schraubstock-Modell laden; `true`, solange es noch lädt.
    pub fn load(&mut self) -> bool {
        let Some(h) = &self.holding else { return false };
        self.vise.start(&h.vise);
        self.vise.poll()
    }

    pub fn loaded(&self) -> bool {
        self.vise.tris.is_some()
    }

    pub fn load_error(&self) -> Option<&str> {
        self.vise.error.as_deref()
    }

    /// 9: den Schraubstock zeichnen (Werkstück-Bezug wie das Rohteil): fester Teil und die lose
    /// Backe, zugefahren bis aufs Rohteil.
    pub fn scene(&self, sc: &mut GpuScene) -> bool {
        let (Some(h), Some((fixed, loose))) = (&self.holding, &self.vise.tris) else { return false };
        let fr = self.frame;
        // 17: jeder Schraubstock der Linie (gleiches Netz, eigener Platz).
        let origins = if h.place.vises.is_empty() { vec![h.place.vise_origin] } else { h.place.vises.clone() };
        // Schraubstock-X → −Werkstück-Y, Schraubstock-Y → Werkstück-X; dann Werkstück → Welt
        // mit dem Rahmen (16: Welt = m · (Werkstück + o)).
        let rows = |v0: [f64; 3], dx: f64| {
            let a = [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
            let t = fr.world([v0[0], v0[1] - dx, v0[2]]);
            [0, 1, 2].map(|i| {
                let r = [0, 1, 2].map(|j| (0..3).map(|k| fr.m[i][k] * a[k][j]).sum::<f64>() as f32);
                [r[0], r[1], r[2], t[i] as f32]
            })
        };
        for (i, (tris, dx, c)) in [(fixed, 0.0, [64u8, 72, 86]), (loose, h.place.loose_jaw_shift(&h.vise), [84, 94, 110])].into_iter().enumerate() {
            let color = sc.color([c[0], c[1], c[2], 255]);
            let mut inst = crate::gpu::InstancedMesh {
                key: 0x5649_5345_0000 + i as u64,
                tris: tris.clone(),
                instances: Vec::new(),
                look: crate::gpu::InstanceLook::Opaque,
                levels: Vec::new(),
                closed: false,
                edges: None,
            };
            for o in &origins {
                inst.place(rows(h.work(*o), dx), color);
            }
            sc.instanced.push(inst);
        }
        // 9.1: Distanzblöcke unter dem Rohteil – zwei Leisten längs der Backen, an der festen und
        // an der losen Backe, so hoch wie eingetragen.
        for (i, (min, max)) in distance_blocks(&h.place, h.parts.as_ref()).into_iter().enumerate() {
            let (a, b) = fr.world_box(h.work(min), h.work(max));
            let color = sc.color([200, 150, 60, 255]);
            let mut inst = crate::gpu::InstancedMesh {
                key: 0x5649_5345_0100 + i as u64,
                tris: box_tris(a, b),
                instances: Vec::new(),
                look: crate::gpu::InstanceLook::Opaque,
                levels: Vec::new(),
                closed: true,
                edges: None,
            };
            inst.place([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]], color);
            sc.instanced.push(inst);
        }
        true
    }

    /// 9: Rechtsklick im 3D-Fenster: auf Rohteil oder Schraubstock → „Ausrichten“.
    pub fn right_click(&mut self, at: Pos2, to_screen: &impl Fn([f64; 3]) -> Option<Pos2>) -> bool {
        let Some(h) = self.holding.clone().filter(|_| !self.locked) else { return false };
        let fr = self.frame;
        let inside = |min: [f64; 3], max: [f64; 3]| {
            let mut pts = Vec::new();
            for k in 0..8 {
                let p = [if k & 1 == 0 { min[0] } else { max[0] }, if k & 2 == 0 { min[1] } else { max[1] }, if k & 4 == 0 { min[2] } else { max[2] }];
                if let Some(q) = to_screen(fr.world(p)) {
                    pts.push(q);
                }
            }
            pts.len() == 8 && point_in_hull(&convex_hull(pts), at)
        };
        let (smin, smax) = (h.work(h.place.stock_min), h.work(h.place.stock_max));
        if inside(smin, smax) {
            self.align = Some(Align::Stock { shift_x: num_de(h.setup.shift_x), blocks: num_de(h.place.parallels) });
            return true;
        }
        if h.place.boxes(&h.vise).iter().any(|b| inside(h.work(b.min), h.work(b.max))) {
            self.align = Some(Align::Vise { x: num_de(h.place.x), y: num_de(h.place.y) });
            return true;
        }
        false
    }

    /// 9: beim Ausrichten die Maße im 3D-Fenster: Tischumriss, X von der linken Tischkante bis
    /// zum Schraubstock, Y von der vorderen Tischkante bis zum Schraubstock (Maßlinien mit
    /// Pfeilen, Zahl in der Mitte).
    pub fn paint_measures(&self, painter: &egui::Painter, w: &impl Fn([f64; 3]) -> Option<Pos2>) {
        let (Some(h), Some(a)) = (&self.holding, &self.align) else { return };
        let ink = Color32::from_rgb(255, 170, 40);
        let thin = Stroke::new(1.0, ink.gamma_multiply(0.7));
        let line = Stroke::new(1.6, ink);
        let t = |p: [f64; 3]| w(h.work(p));
        let seg = |a: [f64; 3], b: [f64; 3], st: Stroke| {
            if let (Some(p), Some(q)) = (t(a), t(b)) {
                painter.line_segment([p, q], st);
            }
        };
        let arrow_dim = |a: [f64; 3], b: [f64; 3], text: String| {
            let (Some(p), Some(q)) = (t(a), t(b)) else { return };
            painter.line_segment([p, q], line);
            let d = (q - p).normalized();
            let n = vec2(-d.y, d.x);
            for (tip, dir) in [(p, d), (q, -d)] {
                painter.add(egui::Shape::convex_polygon(vec![tip, tip + dir * 10.0 + n * 4.0, tip + dir * 10.0 - n * 4.0], ink, Stroke::NONE));
            }
            let m = p + (q - p) * 0.5 + n * 14.0;
            let font = egui::FontId::proportional(14.0);
            let galley = painter.layout_no_wrap(text, font, Color32::BLACK);
            let r = egui::Rect::from_center_size(m, galley.size() + vec2(8.0, 4.0));
            painter.rect_filled(r, 3.0, ink);
            painter.galley(r.min + vec2(4.0, 2.0), galley, Color32::BLACK);
        };
        let (tw, td) = (h.table[0], h.table[1]);
        // Tischumriss (oben).
        let c = [[0.0, 0.0, 0.0], [tw, 0.0, 0.0], [tw, td, 0.0], [0.0, td, 0.0]];
        for i in 0..4 {
            seg(c[i], c[(i + 1) % 4], thin);
        }
        let all = h.place.boxes(&h.vise);
        let vmin = [all.iter().map(|b| b.min[0]).fold(f64::MAX, f64::min), all.iter().map(|b| b.min[1]).fold(f64::MAX, f64::min), 0.0];
        match a {
            Align::Vise { .. } => {
                // Maßlinien vor bzw. links neben dem Tisch, damit die Zahlen frei stehen.
                let yd = -30.0;
                let xd = -30.0;
                // Hilfslinien vom Schraubstock zu den Maßlinien.
                seg([vmin[0], vmin[1], 0.0], [vmin[0], yd, 0.0], thin);
                seg([vmin[0], vmin[1], 0.0], [xd, vmin[1], 0.0], thin);
                arrow_dim([0.0, yd, 0.0], [vmin[0], yd, 0.0], format!("X {} mm", num_de(h.place.x)));
                arrow_dim([xd, 0.0, 0.0], [xd, vmin[1], 0.0], format!("Y {} mm", num_de(h.place.y)));
            }
            Align::Stock { .. } => {
                // Mitte der Backen → Mitte Rohteil (X), Backenoberkante → Rohteil oben (Z).
                let (smin, smax) = (h.place.stock_min, h.place.stock_max);
                let y0 = smin[1] - 20.0;
                let vx = h.place.vise_origin[0];
                let cx = (smin[0] + smax[0]) / 2.0;
                let jaw_top = h.place.vise_origin[2] + h.vise.jaw_height;
                seg([vx, smin[1], jaw_top], [vx, y0, jaw_top], thin);
                seg([cx, smin[1], smax[2]], [cx, y0, smax[2]], thin);
                if (cx - vx).abs() > 0.05 {
                    arrow_dim([vx, y0, jaw_top], [cx, y0, jaw_top], format!("X {} mm", num_de(h.setup.shift_x)));
                }
                let x1 = smax[0] + 15.0;
                seg([smax[0], smin[1], smax[2]], [x1, smin[1], smax[2]], thin);
                seg([smax[0], smin[1], jaw_top], [x1, smin[1], jaw_top], thin);
                if (smax[2] - jaw_top).abs() > 0.05 {
                    arrow_dim([x1, smin[1], jaw_top], [x1, smin[1], smax[2]], format!("Überstand {} mm", num_de(smax[2] - jaw_top)));
                }
                // 9.1: Maß A – Spannboden bis Unterkante Rohteil (Distanzblöcke).
                let floor = h.place.vise_origin[2];
                if h.place.parallels > 0.05 {
                    let x2 = x1 + 25.0;
                    seg([smax[0], smin[1], smin[2]], [x2, smin[1], smin[2]], thin);
                    seg([smax[0], smin[1], floor], [x2, smin[1], floor], thin);
                    arrow_dim([x2, smin[1], floor], [x2, smin[1], smin[2]], format!("A {} mm", num_de(h.place.parallels)));
                }
            }
        }
    }

}

/// Werkstück → Maschinenmodell (Tisch, wie gezeichnet): `tip_table = [-y + t0, x + t1, z + t2]`
/// mit dem hier gelieferten `t`. Das Rohteil steht mit der Mitte seiner Unterseite auf der
/// Tischmitte, mit Schraubstock dort, wo er es hält (Tisch vorne links = Modell X max / Y min).
fn table_shift(model: &cam::kinematics::MachineModel, fix: &Fixturing, stock_base: [f64; 3]) -> [f64; 3] {
    let tc = match &fix.holding {
        Some(h) => {
            let sb = h.place.stock_base();
            [model.table_max[0] - sb[1], model.table_min[1] + sb[0], model.table_top_z + sb[2]]
        }
        None => [(model.table_min[0] + model.table_max[0]) / 2.0, (model.table_min[1] + model.table_max[1]) / 2.0, model.table_top_z],
    };
    let b = stock_base;
    [tc[0] + b[1], tc[1] - b[0], tc[2] - b[2]]
}

/// 17 Teil 4: das eigene Rohteil eines Setups für die Simulation: „Aus Körper“ mit der Form des
/// Körpers, Zylinder und Rohr rund (vorher immer der Quader darum), sonst der Quader.
fn own_stock(session: &solidcraft_engine::Session, su: &cam::Setup, model: Option<std::sync::Arc<cam::surface::TriMesh>>) -> ZMap {
    if su.stock_spec.mode == cam::StockMode::FromSolid {
        match solidcraft_engine::cmd::manufacture::stock_solid_mesh(session, su) {
            Some(solid) => return ZMap::of_solid(&su.stock, &solid, SIM_CELL, SIM_MAX_CELLS, model),
            None => log::warn!("Rohteil-Körper nicht lesbar – Simulation mit dem Rohteilrahmen"),
        }
    }
    ZMap::of_shape(&su.stock, su.stock_shape.as_ref(), SIM_CELL, SIM_MAX_CELLS, model)
}

/// 14: das Rohteil des aktiven Setups, wenn es „Aus vorherigem Setup“ kommt: die Setups davor
/// (bis zum ersten mit eigenem Rohteil) werden ganz durchgerechnet und ihr Ergebnis gewendet
/// übernommen. `None`: eigenes Rohteil.
fn carried_stock(session: &solidcraft_engine::Session, st: &solidcraft_engine::cmd::manufacture::CamState) -> Result<Option<ZMap>, String> {
    let all = st.all();
    let active = st.active.min(all.len().saturating_sub(1));
    if active == 0 || all[active].setup.stock_spec.mode != cam::StockMode::FromPrevious {
        return Ok(None);
    }
    let mut first = active;
    while first > 0 && all[first].setup.stock_spec.mode == cam::StockMode::FromPrevious {
        first -= 1;
    }
    let mut map: Option<ZMap> = None;
    for k in first..active {
        let prog = &all[k];
        let su = &prog.setup;
        let mesh = solidcraft_engine::cmd::manufacture::setup_mesh(session, su);
        let mut z = match &map {
            None => own_stock(session, su, None),
            Some(prev) => {
                let ps = &all[k - 1].setup;
                ZMap::carried(prev, |p| ps.to_work(su.to_world(p)), &su.stock, SIM_CELL, SIM_MAX_CELLS, None)
            }
        };
        let computed = solidcraft_engine::cmd::manufacture::paths_of(prog, &st.tools, mesh.as_ref(), None, false).map_err(|e| format!("{}: {e}", su.name))?;
        if !computed.sections.is_empty() {
            let tl = match cam::ncread::of_program(prog, &computed, &st.post).and_then(|(run, marks)| Timeline::from_nc(&prog.machine, &computed.sections, &run, &marks, 0.5, 1_500_000)) {
                Ok(tl) => tl,
                Err(_) => Timeline::build(&prog.machine, &computed.sections, su.clearance, 0.5, 1_500_000)?,
            };
            let cutters: Vec<SimCutter> = tl.sections.iter().map(SimCutter::of_part).collect();
            let mut problems = Vec::new();
            z.run(&tl, &cutters, 0, tl.steps.len(), &mut problems);
        }
        map = Some(z);
    }
    let (Some(prev), su) = (map, &all[active].setup) else { return Ok(None) };
    let ps = &all[active - 1].setup;
    Ok(Some(ZMap::carried(&prev, |p| ps.to_work(su.to_world(p)), &su.stock, SIM_CELL, SIM_MAX_CELLS, None)))
}

impl SimView {
    /// Rechnet das Programm, baut Zeitleiste und Rohteil. `only`: Name einer Bearbeitung.
    pub fn open(app: &mut SolveApp, only: Option<String>) -> Result<SimView, String> {
        Self::open_from(app, only, None)
    }

    /// [`SimView::open`]; 26: `before` ist das fertig gefräste Rohteil des Setups davor, wenn es
    /// schon da ist (sonst wird es für „Aus vorherigem Setup“ durchgerechnet).
    fn open_from(app: &mut SolveApp, only: Option<String>, before: Option<&ZMap>) -> Result<SimView, String> {
        solidcraft_engine::cmd::manufacture::refresh_model(&mut app.session);
        let st = app.session.cam.as_ref().ok_or("Erst ein Setup anlegen (SETUP → Setup).")?;
        let computed = st.compute()?;
        // 27: mehrere gleiche Teile: das ganze Programm mit allen. Eine einzelne Bearbeitung
        // zeigt nur Teil 1.
        let one = {
            let mut su = st.program.setup.clone();
            if only.is_some() {
                su.parts = None;
            }
            su
        };
        let (program, computed) = if one.many().is_some() { solidcraft_engine::cmd::manufacture::lay_out(&app.session, &computed)? } else { (st.program.clone(), computed) };
        // 17 Teil 4: Manuelle NC am Ende nur, wenn das ganze Programm läuft.
        let after = if only.is_none() { computed.after.clone() } else { Vec::new() };
        let notes: Vec<String> = computed.warnings.iter().filter(|w| w.contains("Achtung") && only.as_ref().is_none_or(|n| w.starts_with(&format!("{n}: ")))).cloned().collect();
        let sections: Vec<cam::Section> = computed.sections.into_iter().filter(|s| only.as_ref().is_none_or(|n| *n == s.name)).collect();
        if sections.is_empty() {
            return Err("Nichts zu simulieren".into());
        }
        let su = &one;
        let whole = cam::multi::layout(su)?.stock;
        let mut stock_base = [(whole.min[0] + whole.max[0]) / 2.0, (whole.min[1] + whole.max[1]) / 2.0, whole.min[2]];
        // 9: Schraubstock auf den Tisch, Rohteil hinein; der Kern prüft Werkzeug und Halter dagegen.
        // 14: gewendetes Setup – die Simulation steht aufrecht wie an der Maschine, das Rohteil
        // aber an seinem Platz im Modell (sonst läge es irgendwo neben der Ansicht).
        // 16: wie im Modellfenster – das Teil um seine Mitte gedreht, Tisch und Schraubstock stehen.
        let origin = if !su.orientation.is_normal() && su.model_body.is_some() {
            crate::manufacture_panel::turned_shift(su, st.model.as_deref())
        } else {
            crate::manufacture_panel::work_origin(app)
        };
        let mut fix = Fixturing::of(su, program.machine.table(), crate::manufacture_panel::WorkFrame::upright(origin));
        // A2: die Simulation fährt den G-Code (wie die Fräse), nicht die Bahnen: mit G28 nach
        // oben, Werkzeugwechsel, X/Y oben, G43 und dem Weg nach Hause. Wo „ganz oben“ und „zu
        // Hause“ im Werkstück liegt, kommt aus JAKs Maschine und der Lage des Rohteils.
        let (tl, nc) = {
            let computed = cam::program::Computed { sections: sections.clone(), after, ..Default::default() };
            match cam::ncread::of_program_text(&program, &computed, &st.post).and_then(|(run, marks, text)| Timeline::from_nc(&st.program.machine, &sections, &run, &marks, 0.5, 1_500_000).map(|tl| (tl, text))) {
                Ok((tl, text)) => (tl, text.lines().map(str::to_string).collect::<Vec<_>>()),
                Err(e) => {
                    // Notlösung (z. B. Bohrzyklen im G-Code): wie bisher die Bahnen.
                    log::warn!("Simulation aus G-Code nicht möglich, fahre die Bahnen: {e}");
                    (Timeline::build(&st.program.machine, &sections, su.clearance, 0.5, 1_500_000)?, Vec::new())
                }
            }
        };
        // 22: Schnittvorschub je Bearbeitung = der Vorschub mit dem längsten Weg.
        let main_feed: Vec<f64> = (0..tl.sections.len())
            .map(|k| {
                let mut by: Vec<(f64, f64)> = Vec::new();
                for w in tl.steps.windows(2) {
                    if w[1].section as usize != k || w[1].rapid {
                        continue;
                    }
                    let l = cam::toolpath::dist(w[0].p, w[1].p);
                    match by.iter_mut().find(|(f, _)| (*f - w[1].feed).abs() < 1e-6) {
                        Some(e) => e.1 += l,
                        None => by.push((w[1].feed, l)),
                    }
                }
                by.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).map_or(0.0, |(f, _)| f)
            })
            .collect();
        let cutters = tl.sections.iter().map(SimCutter::of_part).collect();
        // 14: „Rohteil aus vorherigem Setup“: was die Setups davor gefräst haben, gewendet
        // übernehmen (die Setups davor werden dafür einmal ganz durchgerechnet).
        let mut carried_note = None;
        let carried = match (before, st.previous_setup()) {
            (Some(z), Some(ps)) if su.stock_spec.mode == cam::StockMode::FromPrevious => {
                Ok(Some(ZMap::carried(z, |p| ps.to_work(su.to_world(p)), &su.stock, SIM_CELL, SIM_MAX_CELLS, None)))
            }
            _ => carried_stock(&app.session, st),
        };
        let own = match carried {
            Ok(Some(z)) => {
                carried_note = Some(format!("Rohteil aus {} übernommen (gewendet).", st.all().get(st.active.saturating_sub(1)).map_or("dem Setup davor".to_string(), |p| p.setup.name.clone())));
                z
            }
            Ok(None) => own_stock(&app.session, su, None),
            Err(e) => {
                carried_note = Some(format!("Rohteil aus dem Setup davor nicht übernommen ({e}) – Simulation mit vollem Rohteil."));
                own_stock(&app.session, su, None)
            }
        };
        // 27: für jedes Teil eins, mit dem Modell zum Vergleichen.
        let mut zmap = cam::multi::stock_map(own, su, SIM_CELL, SIM_MAX_CELLS, st.model.clone())?;
        if let Some(n) = &carried_note {
            log::info!("{n}");
        }
        // 20: Seitenstäbchen, damit gefräste Wände glatt aussehen (nur fürs Bild).
        zmap.enable_sides();
        // 26: unten schon abgefräst: das Teil liegt tiefer, Schraubstock und Tisch rücken nach.
        let sunk = zmap.sunk();
        stock_base[2] += sunk;
        if let Some(h) = &mut fix.holding {
            h.to_work[2] += sunk;
            h.place.overhang -= sunk;
            zmap.fixture = h.place.boxes(&h.vise).into_iter().map(|b| b.moved(h.to_work)).collect();
        }
        // 11.6: feste Z-Platte (Schienen, BF12, Fangeisen) neben der Spindel – steht im Raum,
        // der Tisch fährt darunter durch. Z in Werkstück-Koordinaten über die Tischhöhe.
        {
            let model = program.machine.model();
            let t = table_shift(&model, &fix, stock_base);
            let table_z = model.table_top_z - t[2];
            zmap.fixed = model.fixed_near_spindle().into_iter().map(|b| [b[0], b[1], b[2], b[3], table_z + b[4], table_z + b[5]]).collect();
        }
        // Stufe B: Spindel, schwarzer Ring und Z-Schlitten aus JAKs Maschinen-STEP (einmal
        // gelesen, dann gemerkt) – die Prüfung meldet „Spindel berührt Rohteil/Spannmittel“.
        let t0 = std::time::Instant::now();
        // 31: bei einer eigenen Maschine nur die eingetragene Breite des Spindelkopfs.
        match solidcraft_engine::cmd::manufacture::spindle_of(&program.machine) {
            Ok(None) => log::info!("Spindelkopf dieser Maschine nicht eingetragen: wird nicht geprüft"),
            Ok(Some(sp)) => {
                log::info!("Spindelform: {} Kästen, unterster Punkt {:.1} mm über der Plananlage ({} ms): {:?}", sp.boxes.len(), sp.bottom(), t0.elapsed().as_millis(), sp.boxes);
                if std::env::var_os("SOLIDJAK_DEBUG_SPINDLE").is_some() {
                    eprintln!("Spindelform ({} ms): {:?}", t0.elapsed().as_millis(), sp.boxes);
                }
                zmap.spindle = Some(sp);
            }
            Err(e) => log::warn!("Spindelform nicht lesbar, Spindel wird nicht geprüft: {e}"),
        }
        Ok(SimView {
            notes,
            tl,
            cutters,
            zmap,
            t: 0.0,
            playing: false,
            speed: 1.0,
            applied: 0,
            target: 0,
            blocks: StockBlocks::default(),
            stride: 1,
            lod: Vec::new(),
            lod_key: 0,
            scene_lod: u64::MAX,
            problems: Vec::new(),
            show_tool: true,
            path_mode: 0,
            show_rapids: true,
            show_leads: true,
            main_feed,
            nc,
            snaps: Vec::new(),
            show_stock: true,
            show_model: false,
            compare: false,
            cmp_tol: "0,05".into(),
            report: None,
            mark: None,
            scene_colors: 0,
            show_machine: false,
            drawn: program.machine.frame.is_none(),
            machine: MachineLoad::default(),
            stock_base,
            machine_at: f64::NAN,
            cam_shift: [0.0; 3],
            scene_rev: u64::MAX,
            scene_at: 0.0,
            scene_flags: (true, false, false),
            origin,
            model_body: su.model_body.clone(),
            last: None,
            only,
            fix,
            collapsed: false,
            resume: None,
            bar_placed: false,
            turned_model: match su.many() {
                // 27: das Modell an jedem Platz.
                Some(p) => st.model.as_ref().map(|m| {
                    let tris = p.places().iter().flat_map(|at| m.tris.iter().map(move |t| t.map(|q| [q[0] + at[0], q[1] + at[1], q[2]]))).collect();
                    Arc::new(cam::surface::TriMesh::new(tris))
                }),
                None => (!su.orientation.is_normal()).then(|| st.model.clone()).flatten(),
            },
            carried_note,
            more_setups: st.all().iter().filter(|p| p.operations.iter().any(|o| o.enabled)).count() > 1,
            chain: None,
            flip: None,
            go: None,
        })
    }

    /// 9: nach dem Ausrichten: Anzeige, Abspielstelle, Kamera und geladene Modelle übernehmen.
    pub fn carry_from(&mut self, old: &SimView) {
        self.look_from(old);
        self.seek(old.t.min(self.tl.total));
    }

    /// 26: nur die Anzeige übernehmen.
    fn look_from(&mut self, old: &SimView) {
        self.show_tool = old.show_tool;
        self.path_mode = old.path_mode;
        self.show_rapids = old.show_rapids;
        self.show_leads = old.show_leads;
        self.show_stock = old.show_stock;
        self.show_model = old.show_model;
        self.show_machine = old.show_machine && self.drawn;
        self.fix.carry_from(&old.fix);
        self.collapsed = old.collapsed;
        self.speed = old.speed;
        self.machine = old.machine.clone();
        self.cam_shift = old.cam_shift;
        self.compare = old.compare;
        self.cmp_tol.clone_from(&old.cmp_tol);
        self.bar_placed = old.bar_placed;
    }

    /// Die Abspielposition auf `t` setzen; das Rohteil wird in [`SimView::compute`] nachgezogen.
    pub fn seek(&mut self, t: f64) {
        self.t = t.clamp(0.0, self.tl.total);
        let idx = self.tl.index_at(self.t);
        if idx < self.applied {
            // 22: vom letzten Zwischenstand davor weiterrechnen statt von vorn.
            match self.snaps.iter().rposition(|(k, _)| *k <= idx) {
                Some(n) => {
                    let (k, snap) = &self.snaps[n];
                    self.zmap.restore(snap);
                    self.applied = *k;
                    let t_k = self.tl.steps.get(*k).map_or(0.0, |s| s.t);
                    self.problems.retain(|p| p.t <= t_k);
                }
                None => {
                    self.zmap.reset();
                    self.problems.clear();
                    self.applied = 0;
                }
            }
        }
        self.target = idx;
    }

    /// 8: Rohteil bis zur Abspielposition nachziehen, höchstens `budget_ms` lang. `true`, wenn
    /// es fertig ist.
    pub fn compute(&mut self, budget_ms: f64) -> bool {
        let start = crate::now_ms();
        // 22: Zwischenstände bei ¼, ½ und ¾ des Programms (je höchstens einmal).
        let n = self.tl.steps.len();
        let marks = [n / 4, n / 2, 3 * n / 4];
        while self.applied < self.target {
            let mut to = (self.applied + 400).min(self.target);
            if let Some(m) = marks.iter().copied().find(|m| *m > self.applied && *m <= to) {
                to = m;
            }
            self.zmap.run(&self.tl, &self.cutters, self.applied, to, &mut self.problems);
            self.applied = to;
            if marks.contains(&to) && to > 0 && !self.snaps.iter().any(|(k, _)| *k == to) {
                self.snaps.push((to, self.zmap.snapshot()));
                self.snaps.sort_by_key(|(k, _)| *k);
            }
            if crate::now_ms() - start > budget_ms {
                break;
            }
        }
        self.applied >= self.target
    }

    /// 8: wie weit das Nachziehen ist (0 … 1), solange es noch rechnet.
    pub fn computing(&self) -> Option<f64> {
        (self.applied < self.target).then(|| self.applied as f64 / self.target.max(1) as f64)
    }

    pub fn total(&self) -> f64 {
        self.tl.total
    }

    fn section_at(&self, idx: usize) -> Option<usize> {
        self.tl.steps.get(idx).map(|s| s.section as usize)
    }

    /// Jedes Bild: abspielen und das Rohteil im 3D-Fenster erneuern.
    pub fn tick(&mut self, app: &mut SolveApp, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let dt = self.last.map_or(0.0, |l| (now - l).clamp(0.0, 0.25));
        self.last = Some(now);
        if self.flip.is_some() {
            self.tick_flip(app, ctx, dt);
            return;
        }
        if self.playing {
            let speed = 10f64.powf(self.speed as f64);
            let t = self.t + dt * speed;
            if t >= self.tl.total {
                self.playing = false;
            }
            self.seek(t);
            ctx.request_repaint();
        }
        // 22 (JAK 24.12.: Simulation schneller): beim Springen (angehalten) mehr rechnen je Bild.
        let catching_up = !self.playing && self.applied < self.target;
        if !self.compute(if catching_up { 4.0 * FRAME_BUDGET_MS } else { FRAME_BUDGET_MS }) {
            ctx.request_repaint();
        }
        // 9: Schraubstock laden und mitzeichnen.
        let want_vise = self.fix.show && self.fix.holding.is_some();
        if want_vise && self.fix.load() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        let flags = (self.show_stock, self.show_model, want_vise && self.fix.vise.tris.is_some());
        // 8.1: mit Maschine öfter, sonst ruckelt der Tisch (die Kamera fährt mit).
        let every = if self.show_machine { 0.04 } else { 0.12 };
        // 22: beim Nachrechnen (Springen) das Rohteil nur alle 0,3 s neu zeichnen, fertig sofort.
        let due = if self.applied < self.target { now - self.scene_at > 0.3 } else { !self.playing || now - self.scene_at > every };
        if self.show_machine {
            self.machine.start();
            if self.machine.poll() {
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
            }
        }
        // 8: mit Maschine auch neu zeichnen, wenn sich nur das Werkzeug bewegt hat.
        let moved = self.show_machine && self.machine.tris.is_some() && self.machine_at.to_bits() != self.t.to_bits();
        let machine_flag_changed = (self.show_machine && self.machine.tris.is_some()) != self.machine_at.is_finite();
        // 9.4: Feinheit je Block nach Zoom; ändert sich die Auswahl, neu aufbauen.
        self.update_lod(app);
        let lod_changed = self.lod_key != self.scene_lod;
        let colors = self.colors_key();
        if (self.zmap.revision != self.scene_rev || flags != self.scene_flags || moved || machine_flag_changed || lod_changed || colors != self.scene_colors) && due {
            self.scene_colors = colors;
            self.scene_lod = self.lod_key;
            self.machine_at = if self.show_machine && self.machine.tris.is_some() { self.t } else { f64::NAN };
            self.scene_rev = self.zmap.revision;
            self.scene_at = now;
            self.scene_flags = flags;
            // 14: gewendetes Setup – das echte Modell liegt andersherum; gezeigt wird das Modell
            // in Werkstück-Lage (wie an der Maschine).
            let turned = self.turned_model.clone();
            let replaced = if self.show_model && turned.is_none() { Vec::new() } else { self.model_body.clone().into_iter().collect() };
            let mut scene = if self.show_stock { self.scene() } else { GpuScene::default() };
            if self.show_model
                && let Some(m) = &turned
            {
                let c = scene.color([170, 175, 185, 255]);
                let o = self.origin;
                for t in &m.tris {
                    let (a, b, d) = (t[0], t[1], t[2]);
                    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                    let v = [d[0] - a[0], d[1] - a[1], d[2] - a[2]];
                    let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
                    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-12);
                    let n = [(n[0] / l) as f32, (n[1] / l) as f32, (n[2] / l) as f32];
                    for p in t {
                        scene.tri([(p[0] + o[0]) as f32, (p[1] + o[1]) as f32, (p[2] + o[2]) as f32], n, c);
                    }
                }
            }
            if flags.2 {
                self.fix.scene(&mut scene);
            }
            let mut shift = [0.0; 3];
            if self.show_machine {
                shift = self.machine_scene(&mut scene).unwrap_or(self.cam_shift);
            }
            self.follow_table(app, shift);
            let o = self.origin;
            let lo = cad_values::Vec3::new(self.zmap.x0 + o[0], self.zmap.y0 + o[1], self.zmap.bottom + o[2]);
            let hi = cad_values::Vec3::new(
                self.zmap.x0 + (self.zmap.nx as f64) * self.zmap.g + o[0],
                self.zmap.y0 + (self.zmap.ny as f64) * self.zmap.g + o[1],
                self.zmap.top + o[2],
            );
            app.preview.show_external(scene, replaced, solidcraft_engine::geom::Aabb3 { min: lo, max: hi });
        }
    }

    /// 9.4 (JAK, Punkt 4: „feiner beim Zoomen“): je Block die Schrittweite über die Rasterpunkte
    /// so wählen, dass ein Dreieck auf dem Bildschirm etwa 1,5 Pixel breit ist. Nah dran wird jeder
    /// Punkt gezeichnet (0,05 mm), weit weg oder außerhalb des Bildes nur jeder 2./4./8. Reicht
    /// das Dreiecksbudget nicht, werden zuerst die Blöcke gröber, die am kleinsten erscheinen.
    fn update_lod(&mut self, app: &SolveApp) {
        let z = &self.zmap;
        let (bx, by) = (z.tx.div_ceil(BLOCK_TILES), z.ty.div_ceil(BLOCK_TILES));
        let proj = crate::viewport::display_proj(app);
        let o = self.origin;
        let block_mm = (BLOCK_TILES * TILE) as f64 * z.g;
        let view = proj.rect.expand(40.0);
        let mut want: Vec<(usize, f32, usize)> = Vec::with_capacity(bx * by); // (Stride, Pixel je Zelle, gemachte Kacheln)
        for bj in 0..by {
            for bi in 0..bx {
                let mut made = 0;
                for tj in bj * BLOCK_TILES..((bj + 1) * BLOCK_TILES).min(z.ty) {
                    for ti in bi * BLOCK_TILES..((bi + 1) * BLOCK_TILES).min(z.tx) {
                        if z.tile_rev(ti, tj) != 0 {
                            made += 1;
                        }
                    }
                }
                let cx = z.x0 + (bi as f64 + 0.5) * block_mm + o[0];
                let cy = z.y0 + (bj as f64 + 0.5) * block_mm + o[1];
                let cz = z.top + o[2];
                let c = cad_values::Vec3::new(cx, cy, cz);
                let (Some(a), Some(b), Some(d)) = (
                    proj.to_screen(c),
                    proj.to_screen(cad_values::Vec3::new(cx + z.g, cy, cz)),
                    proj.to_screen(cad_values::Vec3::new(cx, cy + z.g, cz)),
                ) else {
                    want.push((8, 0.0, made));
                    continue;
                };
                let half = (block_mm * 0.75) as f32 * ((b - a).length() / z.g as f32);
                let px = (b - a).length().max((d - a).length());
                if !view.expand(half).contains(a) {
                    want.push((8, px, made));
                    continue;
                }
                let mut stride = 1;
                while stride < 8 && px * (stride * 2) as f32 <= 1.5 {
                    stride *= 2;
                }
                want.push((stride, px, made));
            }
        }
        // Budget: sonst zuerst die am kleinsten erscheinenden Blöcke gröber machen.
        // 20: mit Seitenstäbchen mindestens deren Abstand, Wände kommen dazu (×2).
        let per_tile = 4 * TILE * TILE;
        let ds = z.side_dexels().map_or(1, |d| d.s);
        let tris = |w: &[(usize, f32, usize)]| w.iter().map(|(s, _, m)| m * per_tile / (s.max(&ds) * s.max(&ds))).sum::<usize>();
        let mut order: Vec<usize> = (0..want.len()).collect();
        order.sort_by(|a, b| want[*a].1.total_cmp(&want[*b].1));
        let mut guard = 0;
        while tris(&want) > TRI_BUDGET && guard < 4 {
            for &i in &order {
                if want[i].0 < 8 {
                    want[i].0 *= 2;
                }
                if tris(&want) <= TRI_BUDGET {
                    break;
                }
            }
            guard += 1;
        }
        self.lod = want.iter().map(|w| w.0).collect();
        let mut key: u64 = 0xcbf2_9ce4_8422_2325;
        for s in &self.lod {
            key = (key ^ *s as u64).wrapping_mul(0x0100_0000_01b3);
        }
        self.lod_key = key;
    }

    /// 17 Teil 3: Toleranz für „Vergleich“ (mm), aus dem Feld (sonst 0,05).
    fn tolerance(&self) -> f32 {
        ui_kit::parse_number(self.cmp_tol.trim()).filter(|t| t.is_finite() && (0.0..=5.0).contains(t)).unwrap_or(0.05) as f32
    }

    /// Kennung der Rohteil-Farben (Modus und Toleranz): ändert sie sich, wird neu gezeichnet.
    fn colors_key(&self) -> u64 {
        if self.compare { 1 ^ ((self.tolerance().to_bits() as u64) << 1) } else { 0 }
    }

    /// Das Rohteil als Dreiecke (Welt). 8: in Blöcken zu je `BLOCK_TILES` × `BLOCK_TILES`
    /// Kacheln; ein unveränderter Block behält seine Dreiecke (und seinen Speicher auf der
    /// Grafikkarte). Glatte Schattierung über die Nachbarpunkte.
    fn scene(&mut self) -> GpuScene {
        let mut sc = GpuScene::default();
        // Immer in derselben Reihenfolge: die Farbnummern der gespeicherten Blöcke bleiben gültig.
        let stock = sc.color([STOCK[0], STOCK[1], STOCK[2], 255]);
        let damage = sc.color([DAMAGE[0], DAMAGE[1], DAMAGE[2], 255]);
        let ops: Vec<_> = OP_COLORS.iter().map(|c| sc.color([c[0], c[1], c[2], 255])).collect();
        let cmp: Vec<_> = [CMP_OK, CMP_NEAR, CMP_MID, CMP_FAR, CMP_GONE, CMP_HURT_NEAR, CMP_HURT_MID].iter().map(|c| sc.color([c[0], c[1], c[2], 255])).collect();
        let compare = self.compare;
        let tol = self.tolerance();
        let color = |key: u16| match key {
            // Vergleich: nie bearbeitet = Rest.
            u16::MAX if compare => cmp[3],
            u16::MAX => stock,
            k if k == u16::MAX - 1 => damage,
            k if compare => cmp[(k as usize).min(6)],
            k => ops[k as usize % ops.len()],
        };
        let z = &self.zmap;
        // Wenige Punkte überspringen, wenn sonst zu viele Dreiecke würden.
        let per_tile = 4 * TILE * TILE;
        let ds = z.side_dexels().map_or(1, |d| d.s);
        while self.stride < 8 && z.tiles_made() * per_tile / (self.stride.max(ds) * self.stride.max(ds)) > TRI_BUDGET {
            self.stride *= 2;
        }
        let o = [self.origin[0] as f32, self.origin[1] as f32, self.origin[2] as f32];
        let (bx, by) = (z.tx.div_ceil(BLOCK_TILES), z.ty.div_ceil(BLOCK_TILES));
        self.blocks.0.resize(bx * by, None);
        for bj in 0..by {
            for bi in 0..bx {
                // Kennung: Stand aller Kacheln im Block und eine Kachel drum herum (Ränder und
                // Schattierung lesen die Nachbarn).
                // 9.4: Schrittweite dieses Blocks nach Zoom (sonst die alte für alles).
                let stride = self.lod.get(bj * bx + bi).copied().unwrap_or(self.stride);
                // 20: Nachbarblock mit anderer Gitterweite: die Kacheln am Rand eine Weite
                // weiter zeichnen (sonst ein feiner Spalt dazwischen).
                let q = |s: usize| s.max(ds).next_power_of_two();
                let other = |nb: Option<usize>| nb.is_some_and(|k| q(self.lod.get(k).copied().unwrap_or(self.stride)) != q(stride));
                let grow_block = [
                    other((bi > 0).then(|| bj * bx + bi - 1)),
                    other((bi + 1 < bx).then(|| bj * bx + bi + 1)),
                    other((bj > 0).then(|| (bj - 1) * bx + bi)),
                    other((bj + 1 < by).then(|| (bj + 1) * bx + bi)),
                ];
                let mut sig: u64 = (0xcbf2_9ce4_8422_2325 ^ stride as u64).wrapping_add(self.colors_key().wrapping_mul(0x9e37_79b9_7f4a_7c15));
                for (k, g) in grow_block.iter().enumerate() {
                    sig = (sig ^ ((*g as u64) << (40 + k))).wrapping_mul(0x0100_0000_01b3);
                }
                let (ti0, tj0) = (bi * BLOCK_TILES, bj * BLOCK_TILES);
                for tj in tj0.saturating_sub(1)..(tj0 + BLOCK_TILES + 1).min(z.ty) {
                    for ti in ti0.saturating_sub(1)..(ti0 + BLOCK_TILES + 1).min(z.tx) {
                        sig = (sig ^ z.tile_rev(ti, tj)).wrapping_mul(0x0100_0000_01b3);
                    }
                }
                let slot = &mut self.blocks.0[bj * bx + bi];
                if slot.as_ref().is_none_or(|(s, _)| *s != sig) {
                    let mut b = crate::gpu::BlockBuilder::default();
                    for tj in tj0..(tj0 + BLOCK_TILES).min(z.ty) {
                        for ti in ti0..(ti0 + BLOCK_TILES).min(z.tx) {
                            let mut put = |p: [[f32; 3]; 3], n, key| {
                                let p = p.map(|q| [q[0] + o[0], q[1] + o[1], q[2] + o[2]]);
                                b.triangle(p, n, color(key), crate::gpu::TriClass::Opaque);
                            };
                            // 20: glatte Oberfläche aus Höhenkarte und Seitenstäbchen.
                            let grow = [grow_block[0] && ti == ti0, grow_block[1] && ti + 1 == (ti0 + BLOCK_TILES).min(z.tx), grow_block[2] && tj == tj0, grow_block[3] && tj + 1 == (tj0 + BLOCK_TILES).min(z.ty)];
                            if compare {
                                z.tile_mesh_grown(ti, tj, stride, grow, &|i, j| z.compare_key(i, j, tol), true, &mut put);
                            } else {
                                z.tile_mesh_grown(ti, tj, stride, grow, &|i, j| z.key(i, j), false, &mut put);
                            }
                        }
                    }
                    *slot = Some((sig, b.freeze()));
                }
                if let Some((_, bytes)) = slot {
                    sc.blocks.push(crate::gpu::SceneBlock { key: 0x5a4d_0000_0000 + (bj * bx + bi) as u64, bytes: bytes.clone() });
                }
            }
        }
        // 17 Teil 3: beim Vergleich die Außenseiten in Bändern (Seitenfläche des Teils, Rest).
        let mut side = |pts: [[f32; 3]; 3], n, key| {
            for p in pts {
                sc.tri([p[0] + o[0], p[1] + o[1], p[2] + o[2]], n, if compare { color(key) } else { stock });
            }
        };
        if compare {
            z.sides_compare(tol, &mut side);
        } else {
            z.sides(&mut |pts, n| side(pts, n, u16::MAX));
        }
        sc
    }

    /// 8: JAKs Maschine dazu. Das Rohteil steht mit der Mitte seiner Unterseite auf der
    /// Tischmitte, Werkstück-X längs Maschinen-X. Gezeichnet wird im Rohteil-Bezug wie die
    /// Bahn: Tisch und Teil stehen still, Spindel, Gestell und Gegengewicht bewegen sich dazu.
    /// 8.1: Kamera mit dem Kreuztisch mitführen. Die Szene ist am Werkstück fest (Rohteil, Bahn,
    /// Werkzeug); verschiebt sich die Kamera genauso wie das Gestell in der Szene, steht das Gestell
    /// auf dem Bildschirm still und Tisch, Schraubstock und Teil fahren X/Y, die Spindel nur Z.
    fn follow_table(&mut self, app: &mut SolveApp, shift: [f64; 3]) {
        let d = [shift[0] - self.cam_shift[0], shift[1] - self.cam_shift[1], shift[2] - self.cam_shift[2]];
        if d.iter().any(|v| v.abs() > 1e-9) {
            let t = app.cam.target;
            app.cam.target = cad_values::Vec3::new(t.x + d[0], t.y + d[1], t.z + d[2]);
            self.cam_shift = shift;
        }
    }

    /// Kamera zurück, wenn die Simulation zugeht.
    pub fn restore_camera(&mut self, app: &mut SolveApp) {
        self.follow_table(app, [0.0; 3]);
    }

    /// Zeichnet die Maschine; gibt zurück, wohin das feste Gestell in der Szene verschoben ist.
    fn machine_scene(&self, sc: &mut GpuScene) -> Option<[f64; 3]> {
        use cam::kinematics::{MachineModel, Role};
        let groups = self.machine.tris.clone()?;
        let (pos, idx) = self.tl.position_at(self.t)?;
        let model = MachineModel::jak_v22();
        let stickout = self.section_at(idx).and_then(|s| self.tl.sections.get(s)).map_or(30.0, |p| p.tool.stickout);
        let gauge = model.gauge_length(stickout);
        // Werkstück → Maschinenmodell: X → +Y, Y → −X (90° um Z), Rohteil auf die Tischmitte.
        // 9: mit Schraubstock steht das Rohteil dort, wo er es hält (Tisch vorne links = Modell
        // X max / Y min; Werkstück-Y nach hinten = Modell −X).
        let t = table_shift(&model, &self.fix, self.stock_base);
        let tip = [-pos[1] + t[0], pos[0] + t[1], pos[2] + t[2]];
        let m = model.machine_for_table_point(tip, gauge);
        let table = model.offset(Role::TableY, m)?;
        let o = self.origin;
        for (role, tris) in groups.iter() {
            let Some(off) = model.offset(*role, m) else { continue };
            let d = [off[0] - table[0], off[1] - table[1], off[2] - table[2]];
            let rows = [
                [0.0, 1.0, 0.0, (d[1] - t[1] + o[0]) as f32],
                [-1.0, 0.0, 0.0, (-(d[0] - t[0]) + o[1]) as f32],
                [0.0, 0.0, 1.0, (d[2] - t[2] + o[2]) as f32],
            ];
            let c = match role {
                Role::Fixed => [150, 158, 170],
                Role::TableX => [128, 136, 150],
                Role::TableY => [112, 120, 134],
                Role::Spindle => [78, 86, 100],
                Role::Counterweight => [96, 96, 100],
                Role::HiddenWhenMoving => [70, 70, 70],
            };
            let color = sc.color([c[0], c[1], c[2], 255]);
            let mut inst = crate::gpu::InstancedMesh {
                key: 0x4d41_5343_0000 + *role as u64,
                tris: tris.clone(),
                instances: Vec::new(),
                look: crate::gpu::InstanceLook::Opaque,
                levels: Vec::new(),
                closed: false,
                edges: None,
            };
            inst.place(rows, color);
            sc.instanced.push(inst);
        }
        // Das feste Gestell (Versatz 0) liegt in der Szene bei −Tisch, gedreht wie oben.
        Some([-table[1], table[0], -table[2]])
    }

    /// Werkzeug und Bahn im 3D-Fenster (über allem, wie Fusion).
    pub fn paint(&self, painter: &egui::Painter, to_screen: &impl Fn([f64; 3]) -> Option<Pos2>) {
        if self.flip.is_some() {
            return;
        }
        let o = self.origin;
        let w = |p: [f64; 3]| to_screen([p[0] + o[0], p[1] + o[1], p[2] + o[2]]);
        self.fix.paint_measures(painter, &w);
        let Some((pos, idx)) = self.tl.position_at(self.t) else { return };
        // Bahn.
        if self.path_mode != 2 {
            let cur = self.section_at(idx).unwrap_or(0);
            let (from, to) = match self.path_mode {
                0 => (self.tl.sections.get(cur).map_or(0, |s| s.first), idx + 1),
                _ => (0, self.tl.steps.len()),
            };
            let n = to.saturating_sub(from);
            let skip = (n / 30_000).max(1);
            let cut = Stroke::new(1.2, Color32::from_rgb(40, 130, 255));
            let rapid = Stroke::new(1.0, Color32::from_rgb(235, 200, 40));
            let ahead = Stroke::new(1.0, Color32::from_rgba_unmultiplied(40, 130, 255, 60));
            let mut run: Vec<Pos2> = Vec::new();
            let mut kind: Option<(bool, bool)> = None;
            let flush = |run: &mut Vec<Pos2>, k: Option<(bool, bool)>| {
                if run.len() > 1
                    && let Some((r, done)) = k
                {
                    let s = if !done { ahead } else if r { rapid } else { cut };
                    if r && done {
                        painter.extend(egui::Shape::dashed_line(run, s, 4.0, 3.0));
                    } else {
                        painter.add(egui::Shape::line(std::mem::take(run), s));
                    }
                }
                run.clear();
            };
            // 22: Eilgänge / Eintauchen und Rampen (anderer Vorschub als der Schnitt) ausblendbar.
            let hidden = |s: &cam::stocksim::Step| {
                if s.rapid {
                    !self.show_rapids
                } else {
                    !self.show_leads && self.main_feed.get(s.section as usize).is_some_and(|f| (s.feed - f).abs() > 1e-6)
                }
            };
            let mut i = from;
            while i < to.min(self.tl.steps.len()) {
                let s = self.tl.steps[i];
                if hidden(&s) {
                    flush(&mut run, kind);
                    kind = None;
                    i += 1;
                    continue;
                }
                let k = (s.rapid, i <= idx);
                if kind != Some(k) {
                    let last = run.last().copied();
                    flush(&mut run, kind);
                    if let Some(l) = last {
                        run.push(l);
                    }
                    kind = Some(k);
                }
                if let Some(p) = w(s.p) {
                    run.push(p);
                }
                i += if s.rapid { 1 } else { skip };
            }
            if let Some(p) = w(pos) {
                run.push(p);
            }
            flush(&mut run, kind);
        }
        if !self.show_tool {
            return;
        }
        // Werkzeug: Schneide (blau), Schaft (grau), Halter (durchsichtig).
        let Some(part) = self.section_at(idx).and_then(|s| self.tl.sections.get(s)) else { return };
        let tool = &part.tool;
        let r = tool.radius();
        let engraver = tool.cone().filter(|_| tool.kind == cam::ToolKind::Engraver);
        let tip_len = match engraver {
            Some(c) => c.height(r),
            None if tool.kind.drills() => tool.point_length().max(if tool.kind.chamfers() { r } else { 0.0 }),
            None => 0.0,
        };
        let flute = tool.flute_length.max(r);
        let stick = tool.stickout.max(flute + 5.0);
        let shank = (tool.shank_diameter / 2.0).max(r * 0.6);
        let holder = (r * 2.5).clamp(12.0, 25.0);
        let ring = |z: f64, rad: f64| -> Vec<Pos2> {
            (0..28)
                .filter_map(|k| {
                    let a = std::f64::consts::TAU * k as f64 / 28.0;
                    w([pos[0] + rad * a.cos(), pos[1] + rad * a.sin(), pos[2] + z])
                })
                .collect()
        };
        let solid = |pts: Vec<Pos2>, fill: Color32, line: Color32| {
            let hull = convex_hull(pts);
            if hull.len() >= 3 {
                painter.add(egui::Shape::convex_polygon(hull, fill, Stroke::new(1.0, line)));
            }
        };
        let mut cutter_pts = ring(tip_len, r);
        if let Some(c) = engraver {
            // 27: Kegel mit flacher oder runder Spitze.
            for h in [0.0, c.ball * 0.3] {
                cutter_pts.extend(ring(h, c.radius_at(h)));
            }
        } else if tip_len > 0.0 {
            cutter_pts.extend(w(pos));
        } else if tool.kind == cam::ToolKind::BallEndMill {
            cutter_pts = ring(r, r);
            cutter_pts.extend(ring(r * 0.3, r * 0.71));
            cutter_pts.extend(w(pos));
        } else {
            cutter_pts.extend(ring(0.0, r));
        }
        cutter_pts.extend(ring(flute, r));
        let mut shank_pts = ring(flute, shank);
        shank_pts.extend(ring(stick, shank));
        // Stufe B: der Halter mit seinen Abschnitten (aus der Halterbibliothek), sonst geschätzt.
        let (hold_fill, hold_line) = (Color32::from_rgba_unmultiplied(120, 130, 145, 70), Color32::from_rgba_unmultiplied(60, 70, 85, 140));
        match tool.holder_shape.as_ref().filter(|h| !h.segments.is_empty()) {
            Some(h) => {
                // Die Anzeigekontur (genaue Form, z. B. V-Nut und Sechskantmutter); die Prüfung
                // rechnet mit den Abschnitten plus Aufmaß.
                let z0 = tool.stickout.max(flute);
                for w in h.profile().windows(2) {
                    if w[1][0] > w[0][0] + 1e-9 {
                        let mut pts = ring(z0 + w[0][0], w[0][1]);
                        pts.extend(ring(z0 + w[1][0], w[1][1]));
                        solid(pts, hold_fill, hold_line);
                    }
                }
            }
            None => {
                let mut holder_pts = ring(stick, holder);
                holder_pts.extend(ring(stick + 45.0, holder));
                solid(holder_pts, hold_fill, hold_line);
            }
        }
        solid(shank_pts, Color32::from_rgb(170, 178, 188), Color32::from_rgb(70, 80, 95));
        solid(cutter_pts, Color32::from_rgb(70, 140, 225), Color32::from_rgb(25, 60, 120));
    }
}

/// Konvexe Hülle (Monotone Chain) für die Umrisse des Werkzeugs.
fn convex_hull(mut p: Vec<Pos2>) -> Vec<Pos2> {
    p.retain(|q| q.x.is_finite() && q.y.is_finite());
    p.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    p.dedup_by(|a, b| (a.x - b.x).abs() < 0.01 && (a.y - b.y).abs() < 0.01);
    if p.len() < 3 {
        return p;
    }
    let cross = |o: Pos2, a: Pos2, b: Pos2| (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x);
    let mut lower: Vec<Pos2> = Vec::new();
    for q in &p {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], *q) <= 0.0 {
            lower.pop();
        }
        lower.push(*q);
    }
    let mut upper: Vec<Pos2> = Vec::new();
    for q in p.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], *q) <= 0.0 {
            upper.pop();
        }
        upper.push(*q);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// 9: liegt `p` im konvexen Umriss `h` (gegen den Uhrzeigersinn oder mit)?
fn point_in_hull(h: &[Pos2], p: Pos2) -> bool {
    if h.len() < 3 {
        return false;
    }
    let mut sign = 0.0f32;
    for i in 0..h.len() {
        let (a, b) = (h[i], h[(i + 1) % h.len()]);
        let c = (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
        if c.abs() < 1e-6 {
            continue;
        }
        if sign == 0.0 {
            sign = c.signum();
        } else if c.signum() != sign {
            return false;
        }
    }
    true
}

/// 9: Zahl für ein Eingabefeld (Komma, ohne unnötige Nullen).
fn num_de(x: f64) -> String {
    let r = (x * 1000.0).round() / 1000.0;
    let s = format!("{r:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.replace('.', ",")
}

/// 9.2: ein eingeklapptes Fenster als schmaler Streifen am Bildschirmrand (`left`: links, sonst
/// rechts), mit Pfeil und senkrechtem Titel. `true`, wenn er angeklickt wurde.
pub(crate) fn edge_tab(ctx: &egui::Context, id: &str, left: bool, top: f32, title: &str, tip: &str) -> bool {
    let content = ctx.content_rect();
    let w = 26.0;
    let x = if left { content.left() } else { content.right() - w };
    let mut clicked = false;
    egui::Area::new(egui::Id::unique(id)).order(egui::Order::Middle).fixed_pos(Pos2::new(x, top)).show(ctx, |ui| {
        egui::Frame::popup(ui.style()).inner_margin(egui::Margin::symmetric(4, 8)).show(ui, |ui| {
            ui.set_width(w - 8.0);
            let resp = ui
                .vertical_centered(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), egui::Sense::hover());
                    let c = ui.visuals().strong_text_color();
                    let m = r.center();
                    // Pfeil zeigt, wohin es aufklappt.
                    let d = if left { 1.0 } else { -1.0 };
                    ui.painter().line_segment([Pos2::new(m.x - 3.0 * d, m.y - 5.0), Pos2::new(m.x + 3.0 * d, m.y)], egui::Stroke::new(1.6, c));
                    ui.painter().line_segment([Pos2::new(m.x + 3.0 * d, m.y), Pos2::new(m.x - 3.0 * d, m.y + 5.0)], egui::Stroke::new(1.6, c));
                    ui.add_space(4.0);
                    for ch in title.chars() {
                        ui.label(egui::RichText::new(ch.to_string()).size(11.0).strong());
                    }
                })
                .response;
            let r = ui.interact(resp.rect, ui.scope_id().with("edge_tab"), egui::Sense::click()).on_hover_text(tip);
            if r.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            clicked = r.clicked();
        });
    });
    clicked
}

/// 9.1 (JAK): Zeit lesbar wie „1 h 29 min 41 s“, „12 min 05 s“, „41 s“.
pub(crate) fn clock(s: f64) -> String {
    let all = s.max(0.0).floor() as u64;
    let (h, m, sec) = (all / 3600, (all / 60) % 60, all % 60);
    if h > 0 {
        format!("{h} h {m:02} min {sec:02} s")
    } else if m > 0 {
        format!("{m} min {sec:02} s")
    } else {
        format!("{sec} s")
    }
}

fn num(x: f64) -> String {
    format!("{x:.3}").replace('.', ",")
}

/// 30: der Vergleich in Zahlen: Anteil im Maß, größter Rest, tiefste Stelle im Teil; „Zeigen“ dreht
/// das Bild dorthin.
fn compare_numbers(ui: &mut egui::Ui, app: &mut SolveApp, s: &mut SimView) {
    if s.t < s.tl.total - 1e-6 {
        ui_kit::row(ui, "", |ui| {
            if ui.button("Fertiges Teil zeigen").on_hover_text("Ans Ende springen: so sieht das Teil nach allen Bearbeitungen aus").clicked() {
                s.playing = false;
                s.seek(s.tl.total);
            }
        });
    }
    if s.computing().is_some() || s.playing {
        ui_kit::text(ui, "Die Zahlen stehen hier, sobald die Simulation steht.", ui_kit::Text::Hint("cam_sim_cmp_wait"));
        return;
    }
    let tol = s.tolerance();
    let key = (s.zmap.revision, tol.to_bits());
    if s.report.as_ref().is_none_or(|(k, _)| *k != key) {
        s.report = Some((key, s.zmap.compare(tol)));
        s.mark = None;
    }
    let Some((_, r)) = s.report.clone() else { return };
    ui_kit::row(ui, "Im Maß", |ui| {
        ui.label(format!("{:.0} % der Teilfläche (von oben gesehen)", (100.0 * r.share()).floor()));
    });
    for (name, spot, none) in [("Größter Rest", r.most_rest, "keiner"), ("Ins Teil gefräst", r.most_hurt, "nirgends")] {
        ui_kit::row(ui, name, |ui| match spot {
            None => {
                ui.label(none);
            }
            Some(p) => {
                ui.label(format!("{} mm", format!("{:.2}", p.off.abs()).replace('.', ",")));
                if ui.button("Zeigen").on_hover_text(format!("X {}  Y {}  Z {}", num(p.at[0]), num(p.at[1]), num(p.at[2]))).clicked() {
                    s.mark = Some(p);
                    app.cam.target = cad_values::Vec3::new(p.at[0] + s.origin[0], p.at[1] + s.origin[1], p.at[2] + s.origin[2]);
                }
            }
        });
    }
    ui_kit::text(ui, "Mauszeiger aufs Teil halten: dort steht, wie viel fehlt oder zu viel ist.", ui_kit::Text::Hint("cam_sim_cmp_hover"));
}

/// 30: im 3D-Bild: die gezeigte Stelle als Ring, und unter dem Mauszeiger die Abweichung.
pub(crate) fn paint_compare(s: &SimView, painter: &egui::Painter, proj: &crate::viewport::Proj) {
    if !s.compare || !s.show_stock || s.flip.is_some() {
        return;
    }
    if let Some(p) = &s.mark
        && let Some(q) = proj.to_screen(cad_values::Vec3::new(p.at[0] + s.origin[0], p.at[1] + s.origin[1], p.at[2] + s.origin[2]))
    {
        painter.circle_stroke(q, 15.0, egui::Stroke::new(4.0, Color32::WHITE));
        painter.circle_stroke(q, 15.0, egui::Stroke::new(2.0, Color32::BLACK));
    }
    if s.playing || s.computing().is_some() {
        return;
    }
    // Nur wenn über dem 3D-Bild kein Fenster liegt.
    let ctx = painter.ctx();
    let Some(at) = ctx.pointer_hover_pos().filter(|p| painter.clip_rect().contains(*p)) else { return };
    if ctx.layer_id_at(at).is_some_and(|l| l.order != egui::Order::Background) {
        return;
    }
    let (o, d) = crate::manufacture_vise::ray(proj, at);
    let o = [o[0] - s.origin[0], o[1] - s.origin[1], o[2] - s.origin[2]];
    let Some((i, j, _)) = s.zmap.hit(o, d) else { return };
    let text = s.zmap.say(i, j, s.tolerance());
    let g = painter.layout_no_wrap(text, egui::FontId::proportional(13.0), Color32::WHITE);
    let r = egui::Rect::from_min_size(at + vec2(16.0, 14.0), g.size() + vec2(12.0, 8.0));
    painter.rect_filled(r, 4.0, Color32::from_rgb(35, 40, 48));
    painter.galley(r.min + vec2(6.0, 4.0), g, Color32::WHITE);
}

/// Fenster „SIMULIEREN“ rechts und die Abspielleiste unten. Gibt `true` zurück, wenn
/// geschlossen.
pub fn show(ctx: &egui::Context, app: &mut SolveApp, s: &mut SimView) -> bool {
    s.tick(app, ctx);
    let screen = crate::manufacture_panel::screen(app, ctx);
    let idx = s.tl.index_at(s.t);
    let step = s.tl.steps.get(idx).copied();
    let pos = s.tl.position_at(s.t).map(|(p, _)| p);
    let title = match &s.only {
        Some(n) => format!("SIMULIEREN : {}", n.to_uppercase()),
        None => "SIMULIEREN".to_string(),
    };
    let mut jump = None;
    // 9.1 (JAK): Fenster verschiebbar (an der Titelleiste ziehen) und einklappbar.
    if s.collapsed {
        // 9.2 (JAK): eingeklappt als schmaler Streifen am rechten Rand; Klick klappt auf.
        if edge_tab(ctx, "solidjak_sim_edge", false, screen.top().max(150.0) + 130.0, "SIMULIEREN", &format!("Simulieren aufklappen ({})", clock(s.t))) {
            s.collapsed = false;
        }
        align_window(ctx, screen, &mut s.fix);
        play_bar(ctx, screen, s);
        chain::halt_card(ctx, screen, s);
        return false;
    }
    let (closed, action) = ui_kit::Window::new(egui::Id::unique("solidjak_simulate_17"), "cam_simulate", &title)
        .cards(1.6)
        .placed(egui::Align2::LEFT_TOP, Pos2::new(ctx.content_rect().right() - 12.0 - 420.0, screen.top().max(150.0) + 10.0))
        // 17: nie über die Titelleiste hinaus – der Inhalt rollt.
        .max_body_height(ctx.content_rect().bottom() - screen.top().max(150.0) - 160.0)
        .fields()
        .actions("Schließen", "", None)
        .show(ctx, true, |ui| {
            ui.horizontal(|ui| {
                if ui.button("Einklappen").on_hover_text("Fenster an den rechten Rand klappen, damit das 3D-Bild frei ist").clicked() {
                    s.collapsed = true;
                }
                ui.weak("Verschieben: an der Titelleiste ziehen");
            });
            chain::choice(ui, s);
            ui_kit::section(ui, "cam_sim_show", "Anzeige", true, |ui| {
                ui_kit::checkbox(ui, "Werkzeug", &mut s.show_tool);
                ui_kit::choice_row(ui, "Werkzeugweg", "cam_sim_path", &mut s.path_mode, &PATH_MODES);
                if s.path_mode != 2 {
                    ui_kit::checkbox(ui, "Eilgänge (gelb)", &mut s.show_rapids);
                    ui_kit::checkbox(ui, "Eintauchen & Rampen", &mut s.show_leads);
                    ui_kit::text(ui, "Eintauchen & Rampen = alles mit anderem Vorschub als dem Schnittvorschub der Bearbeitung (Eintauchen, Rampen, Helix). Ein-/Ausfahrbögen laufen mit Schnittvorschub und bleiben sichtbar.", ui_kit::Text::Hint("cam_sim_leads_hint"));
                }
                ui_kit::checkbox(ui, "Rohteil", &mut s.show_stock);
                ui_kit::checkbox(ui, "Modell anzeigen", &mut s.show_model);
                if s.drawn {
                    ui_kit::checkbox(ui, "Maschine", &mut s.show_machine);
                } else {
                    ui_kit::text(ui, "Von deiner Maschine gibt es kein Bild. Verfahrwege, Tisch und Schraubstock werden trotzdem geprüft.", ui_kit::Text::Hint("cam_sim_own_machine"));
                }
                if s.show_machine {
                    if let Some(e) = &s.machine.error {
                        ui_kit::text(ui, e, ui_kit::Text::Error("cam_sim_machine"));
                    } else if s.machine.tris.is_none() {
                        ui_kit::row(ui, "", |ui| {
                            ui.spinner();
                            ui.label("Maschine wird geladen …");
                        });
                    } else {
                        let where_ = if s.fix.holding.is_some() { "Rohteil im Schraubstock, Werkstück-X = Maschinen-X." } else { "Rohteil auf der Tischmitte, Werkstück-X = Maschinen-X." };
                        ui_kit::text(ui, where_, ui_kit::Text::Hint("cam_sim_machine_hint"));
                    }
                }
                if s.fix.holding.is_some() {
                    ui_kit::checkbox(ui, "Spannmittel", &mut s.fix.show);
                    if s.fix.show
                        && let Some(e) = s.fix.load_error()
                    {
                        ui_kit::text(ui, e, ui_kit::Text::Error("cam_sim_vise_error"));
                    }
                }
                // 17 Teil 3: wie Fusion – nach Bearbeitung oder Vergleich mit dem Modell.
                let mut mode = usize::from(s.compare);
                ui_kit::choice_row(ui, "Rohteil-Farben", "cam_sim_colors", &mut mode, &["nach Bearbeitung", "Vergleich mit dem Modell"]);
                s.compare = mode == 1;
                if s.compare {
                    compare_numbers(ui, app, s);
                    ui_kit::row(ui, "Toleranz", |ui| {
                        ui.add(egui::TextEdit::singleline(&mut s.cmp_tol).desired_width(60.0));
                        ui.weak("mm");
                    });
                    for (c, t) in [
                        (CMP_OK, "im Maß (innerhalb der Toleranz)"),
                        (CMP_NEAR, "Rest bis 0,5 mm"),
                        (CMP_MID, "Rest bis 2 mm"),
                        (CMP_FAR, "Rest über 2 mm oder nie bearbeitet"),
                        (CMP_HURT_NEAR, "bis 0,1 mm ins Teil gefräst"),
                        (CMP_HURT_MID, "bis 0,5 mm ins Teil gefräst"),
                        (DAMAGE, "tiefer ins Teil gefräst"),
                        (CMP_GONE, "neben dem Teil ganz durch"),
                    ] {
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                            ui.painter().rect_filled(r, 3.0, Color32::from_rgb(c[0], c[1], c[2]));
                            ui.label(t);
                        });
                    }
                }
            });
            // 22 (JAK 24.12.): die G-Code-Zeile an der Abspielstelle (mit zwei davor/danach).
            if !s.nc.is_empty() {
                ui_kit::section(ui, "cam_sim_gcode", "G-Code", true, |ui| {
                    let line = s.tl.position_at(s.t).and_then(|(_, i)| s.tl.steps.get(i)).map_or(0, |st| st.line as usize);
                    let from = line.saturating_sub(2);
                    let to = (line + 3).min(s.nc.len());
                    for (k, text) in s.nc.iter().enumerate().take(to).skip(from) {
                        let t = egui::RichText::new(text.as_str()).monospace();
                        if k == line {
                            ui.label(t.strong().color(Color32::from_rgb(40, 130, 255)));
                        } else {
                            ui.label(t.weak());
                        }
                    }
                    ui_kit::text(ui, &format!("Zeile {} von {}", line + 1, s.nc.len()), ui_kit::Text::Hint("cam_sim_gcode_hint"));
                    // 27: nach einem Fräserbruch an dieser Stelle weitermachen.
                    let b = ui.add_enabled(!s.fix.locked, egui::Button::new("Ab hier weitermachen …"));
                    let b = b.on_hover_text("Fräser gebrochen? Spiele die Simulation an die Stelle kurz vor dem Bruch. Hier entsteht dann ein neues Programm für den Rest.");
                    if b.on_disabled_hover_text("Dafür dieses Setup erst im Browser aktivieren.").clicked() {
                        s.playing = false;
                        s.resume = Some(line + 1);
                    }
                });
            }
            // 9: Spannmittel: Lage auf dem Tisch, Rohteil darin, Ausrichten.
            // 9.1: Spannmittel auch hier wählbar (wie im Setup).
            let lib = crate::manufacture_setup::vise_choices(app.session.cam.as_ref().map(|c| &c.program.setup));
            let mut labels = vec!["Keins".to_string()];
            labels.extend(lib.iter().map(|v| v.name.clone()));
            let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
            let now = s.fix.holding.as_ref().and_then(|h| lib.iter().position(|v| v.key == h.vise.key)).map_or(0, |i| i + 1);
            let mut pick = now;
            if s.fix.holding.is_none() && !s.fix.locked {
                ui_kit::section(ui, "cam_sim_fixture", "Spannmittel", true, |ui| {
                    ui_kit::choice_row(ui, "Spannmittel", "cam_sim_fixture_choice", &mut pick, &labels);
                });
            }
            if let Some(h) = s.fix.holding.clone() {
                ui_kit::section(ui, "cam_sim_fixture", "Spannmittel", true, |ui| {
                    if s.fix.locked {
                        ui_kit::row(ui, "Spannmittel", |ui| {
                            ui.label(&h.vise.name);
                        });
                    } else {
                        ui_kit::choice_row(ui, "Spannmittel", "cam_sim_fixture_choice", &mut pick, &labels);
                    }
                    let mid = if h.setup.x.is_none() && h.setup.y.is_none() { " (Tischmitte)" } else { "" };
                    ui_kit::row(ui, "X ab linker Tischkante", |ui| {
                        ui.label(format!("{} mm{mid}", num_de(h.place.x)));
                    });
                    ui_kit::row(ui, "Y ab vorderer Tischkante", |ui| {
                        ui.label(format!("{} mm{mid}", num_de(h.place.y)));
                    });
                    ui_kit::row(ui, "Backen offen", |ui| {
                        ui.label(format!("{} mm (max. {})", num_de(h.place.open), num_de(h.vise.max_open)));
                    });
                    ui_kit::row(ui, "Distanzblöcke", |ui| {
                        if h.place.parallels > 0.05 {
                            ui.label(format!("{} mm hoch", num_de(h.place.parallels)));
                        } else {
                            ui.label("keine (liegt auf dem Spannboden)");
                        }
                    });
                    ui_kit::row(ui, "Gespannt (in den Backen)", |ui| {
                        ui.label(format!("{} mm", num_de(h.place.clamped)));
                    });
                    ui_kit::row(ui, "Überstand über Backen", |ui| {
                        ui.label(format!("{} mm", num_de(h.place.overhang)));
                    });
                    for w in &h.place.warnings {
                        ui_kit::text(ui, &format!("⚠ {w}"), ui_kit::Text::Error("cam_sim_fixture_warning"));
                    }
                    if s.fix.locked {
                        ui_kit::text(ui, "Zum Ausrichten dieses Setup im Browser aktivieren.", ui_kit::Text::Hint("cam_sim_fixture_locked"));
                        return;
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Schraubstock ausrichten …").clicked() {
                            s.fix.align = Some(Align::Vise { x: num_de(h.place.x), y: num_de(h.place.y) });
                        }
                        if ui.button("Rohteil ausrichten …").clicked() {
                            s.fix.align = Some(Align::Stock { shift_x: num_de(h.setup.shift_x), blocks: num_de(h.place.parallels) });
                        }
                    });
                    ui_kit::text(ui, "Oder Rechtsklick im 3D-Fenster auf Schraubstock bzw. Rohteil.", ui_kit::Text::Hint("cam_sim_fixture_hint"));
                });
            }
            if pick != now {
                s.fix.apply = Some(match pick.checked_sub(1).and_then(|i| lib.get(i)) {
                    Some(v) => serde_json::json!({"fixture": {"vise": v.key}}),
                    None => serde_json::json!({"fixture": null}),
                });
            }
            ui_kit::section(ui, "cam_sim_info", "Info", true, |ui| {
                if let Some(st) = step {
                    let part = &s.tl.sections[st.section as usize];
                    ui_kit::row(ui, "Bearbeitung", |ui| {
                        let c = OP_COLORS[st.section as usize % OP_COLORS.len()];
                        let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), egui::Sense::hover());
                        ui.painter().rect_filled(r, 2.0, Color32::from_rgb(c[0], c[1], c[2]));
                        ui.label(&part.name);
                    });
                    ui_kit::row(ui, "Werkzeug", |ui| {
                        ui.label(format!("T{} {}", part.tool.number, part.tool.description));
                    });
                    if let Some(p) = pos {
                        ui_kit::row(ui, "Position", |ui| {
                            ui.monospace(format!("X {}  Y {}  Z {}", num(p[0]), num(p[1]), num(p[2])));
                        });
                    }
                    ui_kit::row(ui, "Bewegung", |ui| {
                        if st.rapid {
                            ui.label("Eilgang");
                        } else {
                            ui.label(format!("Vorschub F{:.0} mm/min", st.feed));
                        }
                    });
                }
                ui_kit::row(ui, "Zeit", |ui| {
                    ui.monospace(format!("{} / {}", clock(s.t), clock(s.tl.total)));
                });
                if let Some(k) = s.computing() {
                    ui_kit::row(ui, "Rohteil", |ui| {
                        ui.spinner();
                        ui.label(format!("wird gerechnet … {:.0} %", k * 100.0));
                    });
                }
                ui_kit::row(ui, "Raster", |ui| {
                    ui.label(format!("{} mm", num(s.zmap.g).trim_end_matches('0').trim_end_matches(',')));
                });
                ui_kit::row(ui, "Abgetragen", |ui| {
                    ui.label(format!("{:.1} cm³", s.zmap.removed_cm3().max(0.0) + 0.0).replace('.', ","));
                });
                ui_kit::text(ui, "Zeiten mit Beschleunigung (Maschinenbibliothek) und mit den Wegen nach oben – geschätzt, Mach4 plant selbst etwas anders.", ui_kit::Text::Hint("cam_sim_time_hint"));
            });
            ui_kit::section(ui, "cam_sim_problems", "Prüfung", true, |ui| {
                // Stufe B: was geprüft wird.
                let what = match &s.zmap.spindle {
                    Some(sp) => format!(
                        "Geprüft: Werkzeug, Schaft, Halter (+Aufmaß) und Spindel mit Z-Schlitten ({} Kästen aus dem Maschinenmodell, ab {:.0} mm unter der Plananlage).",
                        sp.boxes.len(),
                        (-sp.bottom()).max(0.0)
                    ),
                    None => "Geprüft: Werkzeug, Schaft und Halter (+Aufmaß). Spindel nicht – Maschinenmodell nicht lesbar.".into(),
                };
                let what = if s.zmap.fixed.is_empty() { what } else { format!("{what} Dazu die feste Z-Platte mit Schienen, BF12 und Fangeisen (ab 428 mm über dem Tisch) gegen Rohteil und Spannmittel.") };
                let what = match &s.carried_note {
                    Some(n) => format!("{what} {n}"),
                    None => what,
                };
                ui_kit::text(ui, &what, ui_kit::Text::Hint("cam_sim_checked"));
                chain::results(ui, s);
                for (i, n) in s.notes.iter().enumerate() {
                    ui.push_id(("cam_sim_note", i), |ui| ui_kit::text(ui, &format!("⚠ {n}"), ui_kit::Text::Error("cam_sim_note")));
                }
                if s.problems.is_empty() {
                    ui_kit::text(
                        ui,
                        if s.applied + 1 >= s.tl.steps.len() { "Keine Kollision im Eilgang, Teil nicht verletzt." } else { "Bisher keine Kollision, Teil nicht verletzt." },
                        ui_kit::Text::Note("cam_sim_ok"),
                    );
                }
                // 17 Teil 3: die ganze Liste (rollt), jede Meldung springt an ihre Stelle.
                if !s.problems.is_empty() {
                    let n = s.problems.len();
                    ui.weak(format!("{n} {} – klicken springt dorthin (rote Striche in der Zeitleiste)", if n == 1 { "Meldung" } else { "Meldungen" }));
                }
                egui::ScrollArea::vertical().id_salt("cam_sim_problems").max_height(180.0).auto_shrink([false, true]).show(ui, |ui| {
                    for (i, p) in s.problems.iter().enumerate() {
                        let name = s.tl.sections.get(p.section as usize).map_or("", |x| x.name.as_str());
                        if ui
                            .add(egui::Button::new(egui::RichText::new(format!("⚠ {} – {name} bei {}", p.what, clock(p.t))).color(Color32::from_rgb(220, 60, 60))).frame(false))
                            .on_hover_text(format!("X {}  Y {}  Z {} – klicken springt dorthin", num(p.p[0]), num(p.p[1]), num(p.p[2])))
                            .clicked()
                        {
                            jump = Some(i);
                        }
                    }
                });
            });
        });
    align_window(ctx, screen, &mut s.fix);
    if let Some(i) = jump
        && let Some(p) = s.problems.get(i).cloned()
    {
        s.playing = false;
        s.seek(p.t);
    }
    play_bar(ctx, screen, s);
    chain::halt_card(ctx, screen, s);
    closed || action == ui_kit::Action::Ok
}

/// 9: Fenster „Ausrichten“ für Schraubstock oder Rohteil. OK schickt die Maße an den Kern
/// (`SimView::apply`), danach wird neu simuliert.
pub(crate) fn align_window(ctx: &egui::Context, screen: egui::Rect, s: &mut Fixturing) {
    let Some(mut a) = s.align.clone() else { return };
    let mut error = None;
    let title = match a {
        Align::Vise { .. } => "SCHRAUBSTOCK AUSRICHTEN",
        Align::Stock { .. } => "ROHTEIL AUSRICHTEN",
    };
    let field = |ui: &mut egui::Ui, label: &str, v: &mut String| {
        ui_kit::row(ui, label, |ui| {
            ui.add(egui::TextEdit::singleline(v).desired_width(90.0));
            ui.label("mm");
        });
    };
    let err = s.align_error.clone();
    let (closed, action) = ui_kit::Window::new(egui::Id::unique("solidjak_align"), "cam_setup", title)
        .cards(1.4)
        .anchor(egui::Align2::LEFT_TOP, vec2(screen.left() + 290.0, screen.top().max(150.0) + 10.0))
        .fields()
        .actions("OK", "Abbrechen", None)
        .show(ctx, true, |ui| {
            if let Some(e) = &err {
                ui_kit::text(ui, e, ui_kit::Text::Error("cam_align_error"));
            }
            match &mut a {
            Align::Vise { x, y } => {
                field(ui, "X ab linker Tischkante", x);
                field(ui, "Y ab vorderer Tischkante", y);
                if ui.button("Tischmitte").clicked()
                    && let Some(h) = &s.holding
                {
                    let mid = cam::fixture::place(&h.vise, &cam::fixture::FixtureSetup { x: None, y: None, ..h.setup.clone() }, [1.0, 1.0, 1.0], h.table);
                    *x = num_de(mid.x);
                    *y = num_de(mid.y);
                }
                ui_kit::text(ui, "Gemessen von der linken bzw. vorderen Tischkante bis zur Außenkante vom Schraubstock (Maße im 3D-Fenster). So an der Maschine ausrichten.", ui_kit::Text::Hint("cam_align_vise_hint"));
            }
            Align::Stock { shift_x, blocks } => {
                field(ui, "Verschieben in X", shift_x);
                field(ui, "Distanzblöcke (Höhe)", blocks);
                ui_kit::text(
                    ui,
                    "Distanzblöcke: ab Spannboden (Boden zwischen den Backen) bis Unterkante Rohteil, 0 = ohne. In Y liegt das Rohteil an der festen Backe (hinten), die lose Backe fährt zu. X 0 = mittig in den Backen.",
                    ui_kit::Text::Hint("cam_align_stock_hint"),
                );
            }
            }
        });
    let n = |t: &str, label: &str| ui_kit::parse_number(t.trim().trim_end_matches("mm").trim()).ok_or_else(|| format!("{label}: „{}“ ist keine Zahl", t.trim()));
    if action == ui_kit::Action::Ok {
        let params = match &a {
            Align::Vise { x, y } => n(x, "X").and_then(|x| n(y, "Y").map(|y| serde_json::json!({"fixture": {"x": x, "y": y}}))),
            Align::Stock { shift_x, blocks } => n(shift_x, "Verschieben").and_then(|sx| {
                n(blocks, "Distanzblöcke")
                    .and_then(|b| if b < 0.0 { Err("Distanzblöcke: 0 oder mehr mm".to_string()) } else { Ok(b) })
                    .map(|b| serde_json::json!({"fixture": {"shift_x": sx, "blocks": b}}))
            }),
        };
        match params {
            Ok(p) => {
                s.apply = Some(p);
                s.align = None;
                s.align_error = None;
                return;
            }
            Err(e) => error = Some(e),
        }
    }
    if closed || action == ui_kit::Action::Cancel {
        s.align = None;
        s.align_error = None;
        return;
    }
    s.align_error = error;
    s.align = Some(a);
}

/// Die Abspielleiste unten wie in Fusion.
fn play_bar(ctx: &egui::Context, screen: egui::Rect, s: &mut SimView) {
    // Rechts vom CAM-Browser, unten im 3D-Fenster.
    let left = screen.left() + 300.0;
    // Bis vor das Fenster „SIMULIEREN“ rechts.
    let width = (ctx.content_rect().right() - 12.0 - 420.0 - 16.0 - left).clamp(420.0, 1150.0);
    // 9.1 (JAK): die Leiste lässt sich am Griff links (oder am Rand) packen und verschieben.
    // 30: gleiche Ebene wie die Fenster, sonst läge sie über „Über Solid JAK“.
    // 17 (JAK): unten wie Fusion, über der Ansichtsleiste – nicht mitten über dem Teil.
    let id = egui::Id::unique("solidjak_sim_bar_17");
    let mut area = egui::Area::new(id).order(egui::Order::Middle).movable(true).constrain_to(ctx.content_rect());
    let home = Pos2::new(left, ctx.content_rect().bottom() - 178.0);
    area = if s.bar_placed { area.default_pos(home) } else { area.current_pos(home) };
    // 28: Solange egui die Größe nicht kennt, schiebt es die Leiste nach oben, mitten übers Teil.
    s.bar_placed = egui::AreaState::load(ctx, id).is_some_and(|a| a.size.is_some());
    area
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).inner_margin(8.0).show(ui, |ui| {
                ui.set_width(width);
                chain::tabs(ui, s);
                ui.horizontal(|ui| {
                    let (grip, _) = ui.allocate_exact_size(vec2(12.0, 26.0), egui::Sense::hover());
                    let dot = ui.visuals().weak_text_color();
                    for r in 0..4 {
                        for c in 0..2 {
                            ui.painter().circle_filled(Pos2::new(grip.left() + 3.0 + c as f32 * 6.0, grip.top() + 4.0 + r as f32 * 6.0), 1.6, dot);
                        }
                    }
                    ui.interact(grip, ui.scope_id().with("grip"), egui::Sense::hover()).on_hover_text("Leiste verschieben: hier oder am Rand packen und ziehen");
                    let total = s.tl.total;
                    let idx = s.tl.index_at(s.t);
                    let cur = s.section_at(idx).unwrap_or(0);
                    let b = |ui: &mut egui::Ui, icon: Icon, tip: &str| icon_button(ui, icon, tip);
                    if b(ui, Icon::First, "Zum Anfang") {
                        s.playing = false;
                        s.seek(0.0);
                    }
                    if b(ui, Icon::Prev, "Vorige Bearbeitung") {
                        s.playing = false;
                        let t0 = s.tl.sections.get(cur).map_or(0.0, |p| p.t0);
                        let target = if s.t - t0 > 0.5 { t0 } else { s.tl.sections.get(cur.saturating_sub(1)).map_or(0.0, |p| p.t0) };
                        s.seek(target);
                    }
                    let play = if s.playing { Icon::Pause } else { Icon::Play };
                    if b(ui, play, if s.playing { "Anhalten" } else { "Abspielen" }) {
                        if s.halted() {
                            // 26: am Ende eines Setups geht es mit dem Umspannen weiter.
                            s.go = Some(chain::Go::Next);
                        } else {
                            if !s.playing && s.t >= total {
                                s.seek(0.0);
                            }
                            s.playing = !s.playing;
                        }
                    }
                    if b(ui, Icon::Next, "Nächste Bearbeitung") {
                        s.playing = false;
                        let t = s.tl.sections.get(cur + 1).map_or(total, |p| p.t0);
                        s.seek(t);
                    }
                    if b(ui, Icon::Last, "Zum Ende (Ergebnis)") {
                        s.playing = false;
                        s.seek(total);
                    }
                    ui.add_space(6.0);
                    // Zeitleiste mit den Bearbeitungen.
                    // 9.2: Platz für „3 h 02 min 27 s / 3 h 02 min 27 s“ in einer Zeile.
                    let time_text = format!("{} / {}", clock(s.t), clock(total));
                    let mono = egui::TextStyle::Monospace.resolve(ui.style());
                    let time_w = ui.ctx().fonts_mut(|f| f.layout_no_wrap(time_text.clone(), mono, egui::Color32::WHITE).size().x).max(160.0);
                    let bar_w = (ui.available_width() - time_w - 30.0).max(120.0);
                    let (rect, resp) = ui.allocate_exact_size(vec2(bar_w, 26.0), egui::Sense::click_and_drag());
                    let p = ui.painter();
                    p.rect_filled(rect, 3.0, ui.visuals().extreme_bg_color);
                    let x_of = |t: f64| rect.left() + (t / total.max(1e-9)) as f32 * rect.width();
                    for (i, part) in s.tl.sections.iter().enumerate() {
                        let c = OP_COLORS[i % OP_COLORS.len()];
                        let r = egui::Rect::from_min_max(Pos2::new(x_of(part.t0), rect.top() + 6.0), Pos2::new(x_of(part.t1).max(x_of(part.t0) + 1.0), rect.bottom() - 6.0));
                        p.rect_filled(r, 2.0, Color32::from_rgb(c[0], c[1], c[2]).gamma_multiply(if i == cur { 1.0 } else { 0.55 }));
                    }
                    for pr in &s.problems {
                        let x = x_of(pr.t);
                        p.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], Stroke::new(2.0, Color32::from_rgb(225, 40, 40)));
                    }
                    let x = x_of(s.t);
                    p.line_segment([Pos2::new(x, rect.top() - 2.0), Pos2::new(x, rect.bottom() + 2.0)], Stroke::new(2.5, ui.visuals().strong_text_color()));
                    p.circle_filled(Pos2::new(x, rect.top() - 2.0), 4.0, ui.visuals().strong_text_color());
                    if let Some(m) = resp.interact_pointer_pos()
                        && (resp.dragged() || resp.clicked())
                    {
                        s.playing = false;
                        s.seek(((m.x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64 * total);
                    }
                    if let Some(h) = resp.hover_pos() {
                        let t = ((h.x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64 * total;
                        let name = s.tl.sections.iter().find(|q| t >= q.t0 && t <= q.t1).map_or("", |q| q.name.as_str());
                        resp.on_hover_text(format!("{name} – {}", clock(t)));
                    }
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.add(egui::Label::new(egui::RichText::new(time_text.clone()).monospace()).wrap_mode(egui::TextWrapMode::Extend));
                        ui.horizontal(|ui| {
                            ui.label("Tempo");
                            ui.add(egui::Slider::new(&mut s.speed, 0.0..=3.5).show_value(false));
                            ui.weak(format!("{:.0}×", 10f64.powf(s.speed as f64)));
                        });
                    });
                });
            });
        });
}

#[derive(Clone, Copy)]
enum Icon {
    First,
    Prev,
    Play,
    Pause,
    Next,
    Last,
}

/// Ein Knopf der Abspielleiste mit selbst gezeichnetem Symbol (die Schrift hat ⏮ ⏪ … nicht).
fn icon_button(ui: &mut egui::Ui, icon: Icon, tip: &str) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(32.0, 28.0), egui::Sense::click());
    let r = r.on_hover_text(tip);
    let v = ui.style().interact(&r);
    let p = ui.painter();
    p.rect_filled(rect, 4.0, v.weak_bg_fill);
    let c = rect.center();
    let ink = v.fg_stroke.color;
    let tri = |dx: f32, right: bool| {
        let s = if right { 1.0 } else { -1.0 };
        vec![c + vec2(dx - 5.0 * s, -6.0), c + vec2(dx + 5.0 * s, 0.0), c + vec2(dx - 5.0 * s, 6.0)]
    };
    let bar = |dx: f32| egui::Rect::from_center_size(c + vec2(dx, 0.0), vec2(2.5, 12.0));
    match icon {
        Icon::Play => {
            p.add(egui::Shape::convex_polygon(tri(1.0, true), ink, Stroke::NONE));
        }
        Icon::Pause => {
            p.rect_filled(bar(-3.5), 0.0, ink);
            p.rect_filled(bar(3.5), 0.0, ink);
        }
        Icon::First => {
            p.rect_filled(bar(-6.0), 0.0, ink);
            p.add(egui::Shape::convex_polygon(tri(1.5, false), ink, Stroke::NONE));
        }
        Icon::Last => {
            p.rect_filled(bar(6.0), 0.0, ink);
            p.add(egui::Shape::convex_polygon(tri(-1.5, true), ink, Stroke::NONE));
        }
        Icon::Prev => {
            p.add(egui::Shape::convex_polygon(tri(-4.0, false), ink, Stroke::NONE));
            p.add(egui::Shape::convex_polygon(tri(4.0, false), ink, Stroke::NONE));
        }
        Icon::Next => {
            p.add(egui::Shape::convex_polygon(tri(-4.0, true), ink, Stroke::NONE));
            p.add(egui::Shape::convex_polygon(tri(4.0, true), ink, Stroke::NONE));
        }
    }
    r.clicked()
}

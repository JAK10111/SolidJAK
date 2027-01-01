//! Solid JAK 6c/6c2: the operation dialog, built like Fusion's „2D-TASCHE : 2D-TASCHE1“.
//!
//! Docked on the right, the tabs as icons (Werkzeug · Geometrie · Höhen · Durchgänge ·
//! Verbindung; Bohren has Werkzeug · Geometrie · Höhen · Zyklus like Fusion), OK and Abbrechen
//! at the bottom. The selection field in Geometrie waits for a click from the start:
//! - 2D-Tasche, 2D-Kontur, 2D-Fase, Nut: an edge of the model → „Geschlossene Kette 1“ (×).
//! - Bohren, Bohrfräsen: the wall or rim of a hole → „Loch 1 · Ø6,6“; with „Gleichen
//!   Durchmesser wählen“ all holes of that diameter at once.
//! - Planen: nothing to pick, the whole stock is faced (Fusion without Rohteilkonturen).
//!
//! Heights are „Von [Bezug] + Versatz“. Nothing changes in the program until OK; OK runs the
//! `cam.*` command with everything at once (a script does the same), the toolpath shows right
//! away and the operation stands in the browser.
//!
//! Fields Fusion has that the CAM core does not compute yet are shown greyed out with
//! „kommt später“, so they stand where JAK expects them.

use egui::{Color32, Pos2, Stroke, vec2};
use serde_json::{Map, Value, json};
use solidcraft_engine::cam;
use solidcraft_engine::cam::heights::Which;
use solidcraft_engine::cam::own_values::{OwnValues, ToolShape, Values};
use solidcraft_engine::cam::pick::Hole;

use crate::SolveApp;
use crate::manufacture_panel::{OpKind, num_text};
use crate::ui_kit;

/// The tabs, like Fusion's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    Tool,
    #[default]
    Geometry,
    Heights,
    Passes,
    Linking,
}

impl Tab {
    const ALL: [Tab; 5] = [Tab::Tool, Tab::Geometry, Tab::Heights, Tab::Passes, Tab::Linking];
    const DRILL: [Tab; 4] = [Tab::Tool, Tab::Geometry, Tab::Heights, Tab::Passes];

    /// The tabs of one strategy: Bohren has no „Verbindung“ and calls „Durchgänge“ „Zyklus“.
    pub fn of(kind: OpKind) -> &'static [Tab] {
        if kind == OpKind::Drill { &Tab::DRILL } else { &Tab::ALL }
    }

    pub fn label(self, kind: OpKind) -> &'static str {
        match self {
            Tab::Tool => "Werkzeug",
            Tab::Geometry => "Geometrie",
            Tab::Heights => "Höhen",
            Tab::Passes if kind == OpKind::Drill => "Zyklus",
            Tab::Passes => "Durchgänge",
            Tab::Linking => "Verbindung",
        }
    }
}

/// One picked chain („Geschlossene Kette 1“): its shape and Z in work coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct Chain {
    pub shape: cam::Shape,
    pub z: f64,
    /// 9.2: wie sie gewählt wurde (für den Namen in der Liste: „Taschen 1“, „Geschlossene Kette 2“).
    pub from: PickMode,
}

/// 9.2: die Auswahlart unter „Taschenauswahl“, wie Fusions drei Knöpfe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PickMode {
    /// Taschenboden anklicken → die ganze Tasche (Rand und Inseln).
    Pocket,
    /// Kante anklicken → geschlossene Kette.
    #[default]
    Chain,
    /// Waagerechte Fläche anklicken → ihr Umriss.
    Face,
}

impl PickMode {
    pub fn label(self) -> &'static str {
        match self {
            PickMode::Pocket => "Taschen",
            PickMode::Chain => "Geschlossene Kette",
            PickMode::Face => "Flächenkontur",
        }
    }
}

/// One row of the tab Höhen as typed.
#[derive(Clone, Debug)]
struct HeightRow {
    from: cam::HeightFrom,
    offset: String,
}

const COOLANTS: [&str; 3] = ["Aus", "Flut (M8)", "Nebel (M7)"];
const SIDES: [&str; 3] = ["Außen", "Innen", "Auf der Linie"];
const SIDE_KEYS: [&str; 3] = ["outside", "inside", "on"];
/// Fusion's „Zyklusart“ for what the core and the Mach4 post can do (names: prüfen mit Foto).
const CYCLES: [&str; 3] = ["Bohren – Eilgang zurück (G81)", "Spanbrechen – teilweiser Rückzug (G73)", "Tiefbohren – voller Rückzug (G83)"];
const CYCLE_KEYS: [&str; 3] = ["simple", "chip_break", "deep"];
/// 10: metrisches Regelgewinde (ISO 261): Name, Nenn-Ø, Steigung, Kernlochbohrer.
const THREADS: [(&str, f64, f64, f64); 9] = [
    ("M3", 3.0, 0.5, 2.5),
    ("M4", 4.0, 0.7, 3.3),
    ("M5", 5.0, 0.8, 4.2),
    ("M6", 6.0, 1.0, 5.0),
    ("M8", 8.0, 1.25, 6.8),
    ("M10", 10.0, 1.5, 8.5),
    ("M12", 12.0, 1.75, 10.2),
    ("M16", 16.0, 2.0, 14.0),
    ("M20", 20.0, 2.5, 17.5),
];
const THREAD_NAMES: [&str; 10] = ["Benutzerdefiniert", "M3", "M4", "M5", "M6", "M8", "M10", "M12", "M16", "M20"];

/// The dialog's state. Numbers stay text until OK (German decimal comma).
#[derive(Clone, Debug)]
pub struct OpDialog {
    pub kind: OpKind,
    pub tab: Tab,
    /// The selection field („Taschenauswahl“, „Lochflächen“ …) waits for a click.
    pub picking: bool,
    /// The operation being changed (its index), or a new one.
    pub replace: Option<usize>,
    pub name: String,
    pub tool: Option<u32>,
    /// Schnittdaten-Vorlage: 0 = the tool's own, then its presets, then (27, only with a
    /// material) the values suggested for the material, then (28) `own`.
    preset: usize,
    /// 28: eigene Schnittwerte für dieses Material und Werkzeug, die für diese Bearbeitung zuerst.
    own: Vec<OwnValues>,
    /// 28: die Schnittwerte, wie sie vorgegeben waren: daran sieht man, ob etwas geändert ist.
    given: Option<Cut>,
    /// 28: „Für nächstes Mal merken“ (`None`: nicht angefasst, dann bei geänderten Werten).
    remember: Option<bool>,
    /// 27: Material des Teils (0 = nicht gewählt, sonst [`cam::Material::ALL`]).
    material: usize,
    coolant: usize,
    rpm: String,
    feed: String,
    plunge: String,
    /// 21 (C2): Rampenvorschub (Helix/Rampe hinein).
    ramp: String,
    pub chains: Vec<Chain>,
    /// 9.2: Auswahlart (Taschen, Geschlossene Kette, Flächenkontur).
    pub pick_mode: PickMode,
    /// 9.2: Adaptives 2D: „Rohteilkonturen“ – das Rohteil außerhalb der Ketten räumen.
    pub stock_contours: bool,
    /// 16: Adaptives 2D „Nach Tiefe sortieren“ (aus: Bereich für Bereich, z. B. Loch für Loch).
    pub order_by_depth: bool,
    /// 19: 2D-Tasche, Adaptives 2D: „Offene Seiten erkennen“ (neu: an).
    pub open_sides: bool,
    /// Bohren, Bohrfräsen: the picked holes.
    pub holes: Vec<Hole>,
    /// „Gleichen Durchmesser wählen“.
    pub same_diameter: bool,
    /// Bohren: „Reihenfolge optimieren“.
    optimize_order: bool,
    heights: [HeightRow; 5],
    side: usize,
    climb: bool,
    /// 29: „Vorschub anpassen“; Adaptiv 3D: feine Tiefenzustellung (leer: ein Viertel).
    adapt_feed: bool,
    /// 30: „Nur Restmaterial“.
    only_rest: bool,
    fine_stepdown: String,
    /// Stufe B: 2D-Kontur „Zu enge Stellen auslassen“.
    skip_narrow: bool,
    multiple_depths: bool,
    stepdown: String,
    stepover: String,
    leave: bool,
    stock_to_leave: String,
    ramp_angle: String,
    /// Planen: „Durchgangsverlängerung“ über den Rohteilrand.
    overrun: String,
    /// Bohren: Zyklus, Zustelltiefe, Rückzug beim Spanbrechen, Bohrspitze durchbohren.
    cycle: usize,
    peck: String,
    chip_back: String,
    pub tip_through: bool,
    /// 21: Obere Höhe wurde aus der Lochoberkante gesetzt (darf beim nächsten Loch nachziehen).
    pub auto_top: bool,
    breakthrough: String,
    /// 2D-Fase.
    chamfer_width: String,
    tip_offset: String,
    /// 17 Teil 4: Entgraten – angeklickte Kanten (Werkstück-Koordinaten), alle scharfen Kanten,
    /// kleinster Knick.
    edges3d: Vec<Vec<[f64; 3]>>,
    all_edges: bool,
    /// 23: Leitkurven – die Fläche, quer statt längs; Überlauf über die Kurven; Entfernung.
    face3d: Option<u32>,
    across: bool,
    overlap: String,
    distance: String,
    deburr_angle: String,
    /// 17 Teil 4: Ecken – Referenzwerkzeug (wie `tool`, Standard mit STANDARD_PICK), Rest ab.
    ref_tool: Option<u32>,
    rest_min: String,
    /// 17 Teil 4: Bohrungen der Bohren-Bearbeitungen im Setup (für Vorbohrpositionen).
    known_holes: Vec<[f64; 2]>,
    /// Bohrfräsen: Steigung pro Umdrehung. 10: Gewinde: Steigung.
    pitch: String,
    /// 10: Kreisförmig: Zapfen (außen) statt Loch (innen); Rohteil-Ø um den Zapfen.
    boss: bool,
    outer: String,
    /// 10: Gewinde: Größe (0 = benutzerdefiniert, sonst THREADS[i-1]), Nenn-Ø, innen/außen,
    /// Rechts-/Linksgewinde, radiale Durchgänge.
    thread_size: usize,
    thread_dia: String,
    internal: bool,
    right_hand: bool,
    passes: String,
    /// 7: 3D – Toleranz, Rohteil-Aufmaß radial/axial, Bahnwinkel, beide Richtungen, Begrenzung.
    tolerance: String,
    stock_radial: String,
    stock_axial: String,
    angle: String,
    both_ways: bool,
    /// 22: Parallel lässt ebene Flächen weg.
    skip_flat: bool,
    silhouette: bool,
    /// 8: 3D-Kontur: Kontaktwinkel ab (°).
    min_slope: String,
    /// 17 Teil 4: Steil & Flach – Zustellung steil (leer = wie flach), flach parallel, ebene meiden.
    steep_stepdown: String,
    shallow_parallel: bool,
    avoid_flat: bool,
    /// 8: Spirale/Radial: Radius außen (leer: bis zur entferntesten Modellecke).
    radius: String,
    /// 15: Hohlkehle: kleinster Knickwinkel (°).
    crease: String,
    /// 22: Hohlkehle – Durchgänge je Seite.
    pencil_passes: String,
    /// 15: Horizontal „Mehrere Tiefen“: Abstand der Durchgänge in Z (Anzahl in `passes`).
    pass_step: String,
    /// 15: Projizieren: Axialer Versatz (mm, negativ = in die Fläche).
    axial: String,
    /// 6c+: 2D-Kontur „Haltestege“ (Form 0 = Rechteckig, 1 = Dreieckig).
    pub tabs: bool,
    tab_shape: usize,
    tab_width: String,
    tab_height: String,
    tab_spacing: String,
    /// Stufe B: Haltestegpositionierung 0 „Nach Abstand“, 1 „An Punkten“.
    tab_mode: usize,
    /// Stufe B: die gesetzten Haltesteg-Punkte (XY, Werkstückkoordinaten).
    tab_points: Vec<[f64; 2]>,
    /// Stufe B: ein Klick ins Modell setzt einen Haltesteg-Punkt.
    tab_picking: bool,
    /// 17 Teil 2: Reiter „Verbindung“.
    pub link: crate::manufacture_link::LinkForm,
    /// 17 Teil 2: 3D – Bearbeitungsgrenze, Neigung, Flächen meiden.
    pub lim: crate::manufacture_link::LimForm,
    /// The last message (error or hint) shown under the tabs.
    pub error: Option<String>,
    pub note: Option<String>,
}

fn t(x: f64) -> String {
    num_text((x * 1000.0).round() / 1000.0)
}

fn tool_of(app: &SolveApp, n: Option<u32>) -> Option<cam::Tool> {
    let n = n?;
    let st = app.session.cam.as_ref()?;
    // 17: aus dem Standard gewählt (noch nicht im Teil) – wird beim OK ins Teil kopiert.
    if n >= crate::manufacture_panel::STANDARD_PICK {
        return cam::ToolLibrary::standard(st.program.machine.max_rpm).get(n - crate::manufacture_panel::STANDARD_PICK).cloned();
    }
    st.tools.get(n).cloned()
}

/// Shape as the engine reads it (`{type: circle|rect|slot|polygon, …}`).
pub fn shape_json(s: &cam::Shape) -> Value {
    match s {
        cam::Shape::Circle { center, diameter } => json!({"type": "circle", "center": center, "diameter": diameter}),
        cam::Shape::Rect { min, max, corner_radius } => json!({"type": "rect", "min": min, "max": max, "corner_radius": corner_radius}),
        cam::Shape::Slot { a, b, width } => json!({"type": "slot", "a": a, "b": b, "width": width}),
        cam::Shape::Polygon { points } => json!({"type": "polygon", "points": points}),
    }
}

/// What the strategy picks in Geometrie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Picks {
    Nothing,
    Chains,
    Holes,
    /// 17 Teil 4: Entgraten – Kanten des Modells im Raum.
    Edges,
    /// 23: Leitkurven – eine Fläche.
    Surface,
}

pub(crate) fn picks(kind: OpKind) -> Picks {
    match kind {
        OpKind::Face | OpKind::Adaptive3D | OpKind::Pocket3D | OpKind::Flat3D | OpKind::Parallel3D | OpKind::Contour3D | OpKind::Spiral | OpKind::Radial | OpKind::Scallop | OpKind::Pencil | OpKind::SteepShallow | OpKind::Corner | OpKind::Horizontal | OpKind::Ramp => Picks::Nothing,
        OpKind::Drill | OpKind::Bore | OpKind::Circular | OpKind::Thread => Picks::Holes,
        OpKind::Pocket | OpKind::Adaptive2D | OpKind::Contour | OpKind::Chamfer | OpKind::Slot | OpKind::Engrave | OpKind::Project => Picks::Chains,
        OpKind::Deburr | OpKind::Trace | OpKind::MorphedSpiral | OpKind::Morph | OpKind::Blend | OpKind::Geodesic => Picks::Edges,
        OpKind::Flow => Picks::Surface,
    }
}

/// The name of „Ausgewählte Kontur(en)“ for this strategy: for holes it is the hole bottom.
fn from_label(kind: OpKind, f: cam::HeightFrom) -> &'static str {
    match (picks(kind), f) {
        (Picks::Holes, cam::HeightFrom::Contour) => "Lochboden",
        _ => f.label(),
    }
}

/// All holes of the setup's model body in work coordinates.
fn model_holes(app: &SolveApp) -> Result<Vec<Hole>, String> {
    let su = app.session.cam.as_ref().map(|c| c.program.setup.clone()).ok_or("Erst ein Setup anlegen (SETUP → Setup).")?;
    let body = su.model_body.clone().ok_or("Im Setup ist noch kein Modell gewählt.")?;
    let w = app.session.world_state().map_err(|e| e.to_string())?;
    let mesh = w.body(&body).ok_or("Körper nicht gefunden")?.mesh();
    let edges = oriented_edges(&su, mesh.edges.iter().map(|e| e.iter().map(|p| [p.x, p.y, p.z]).collect()).collect());
    Ok(cam::pick::holes(&edges, su.origin_world))
}

/// 14: die Kanten des Modells in den Richtungen des Setups (gewendet bei der zweiten
/// Aufspannung); `origin_world` liegt in denselben Richtungen.
pub(crate) fn oriented_edges(su: &cam::Setup, raw: Vec<Vec<[f64; 3]>>) -> Vec<Vec<[f64; 3]>> {
    raw.into_iter().map(|e| e.into_iter().map(|p| su.orientation.apply(p)).collect()).collect()
}

/// 10: ist der Kreis ein Zapfen (Material innen, außen frei) statt eines Lochs? Prüft das
/// CAM-Modell knapp innerhalb und außerhalb des Kreises auf halber Höhe.
/// 17: der Bohrer mit dem Durchmesser, der dem Loch am nächsten kommt (höchstens 0,5 mm daneben).
/// 22 (JAK 24.12.): der passende Bohrer – erst aus dem Teil, sonst aus dem Standard (dort sind
/// jetzt auch Durchgangsbohrer Ø3,4 … Ø13,5). Gibt die Auswahl-Nummer (Standard mit
/// `STANDARD_PICK`, wird beim OK ins Teil kopiert) und das Werkzeug.
fn nearest_drill_pick(app: &SolveApp, dia: f64) -> Option<(u32, cam::Tool)> {
    let st = app.session.cam.as_ref()?;
    // 21 (Analyse B5): nie größer als das Loch (Ø6,8 für Ø6,6 machte das Loch zu groß),
    // höchstens 0,5 mm kleiner – der nächstkleinere.
    let fits = |tl: &&cam::Tool| tl.kind == cam::ToolKind::Drill && tl.diameter <= dia + 0.02 && tl.diameter >= dia - 0.5;
    let best = |v: &[cam::Tool]| v.iter().filter(fits).max_by(|a, b| a.diameter.total_cmp(&b.diameter)).cloned();
    let own = best(&st.tools.tools);
    let std = best(&cam::ToolLibrary::standard(st.program.machine.max_rpm).tools);
    match (own, std) {
        // Der Standard nur, wenn er genauer passt als der eigene.
        (Some(o), Some(s)) if s.diameter > o.diameter + 0.01 => Some((crate::manufacture_panel::STANDARD_PICK + s.number, s)),
        (Some(o), _) => Some((o.number, o)),
        (None, Some(s)) => Some((crate::manufacture_panel::STANDARD_PICK + s.number, s)),
        (None, None) => None,
    }
}

/// 22: Fräser für Kreisförmig in einem Loch ohne passenden Bohrer: der größte Schaftfräser, der
/// mit Platz für die Helix hineinpasst (höchstens 80 % des Lochs).
fn circular_mill_pick(app: &SolveApp, dia: f64) -> Option<(u32, cam::Tool)> {
    let st = app.session.cam.as_ref()?;
    let fits = |tl: &&cam::Tool| tl.kind == cam::ToolKind::FlatEndMill && tl.diameter <= 0.8 * dia + 1e-9;
    let best = |v: &[cam::Tool]| v.iter().filter(fits).max_by(|a, b| a.diameter.total_cmp(&b.diameter)).cloned();
    match (best(&st.tools.tools), best(&cam::ToolLibrary::standard(st.program.machine.max_rpm).tools)) {
        (Some(o), _) => Some((o.number, o)),
        (None, Some(s)) => Some((crate::manufacture_panel::STANDARD_PICK + s.number, s)),
        (None, None) => None,
    }
}

/// 17: Bohren mit einem Bohrer, der nicht zum Loch passt: der Hinweis dazu (sonst `None`) und ob
/// es mehr als 0,5 mm daneben ist (dann rot, sonst nur ein Hinweis).
fn drill_mismatch(app: &SolveApp, d: &OpDialog) -> Option<(String, bool)> {
    if d.kind != OpKind::Drill {
        return None;
    }
    let tl = tool_of(app, d.tool)?;
    let hole = d.holes.iter().find(|h| (h.diameter - tl.diameter).abs() > 0.05)?;
    let better = match nearest_drill_pick(app, hole.diameter) {
        Some((p, b)) if p >= crate::manufacture_panel::STANDARD_PICK => format!(" Passender wäre der Standard-Bohrer T{} Ø{} (Werkzeugliste: „Standard · …“).", b.number, t(b.diameter)),
        Some((_, b)) if b.number != tl.number => format!(" Passender wäre T{} Ø{}.", b.number, t(b.diameter)),
        Some(_) => String::new(),
        None => " Kein passender Bohrer da – besser Kreisförmig.".to_string(),
    };
    let big = (hole.diameter - tl.diameter).abs() > 0.5;
    Some((format!("Bohrer T{} hat Ø{}, das Loch Ø{}.{better}", tl.number, t(tl.diameter), t(hole.diameter)), big))
}

/// 21 (C2): Strategien, die mit Helix oder Rampe hineinfahren (Rampenvorschub).
fn ramps(k: OpKind) -> bool {
    matches!(k, OpKind::Pocket | OpKind::Adaptive2D | OpKind::Contour | OpKind::Slot | OpKind::Adaptive3D | OpKind::Pocket3D | OpKind::Face | OpKind::Chamfer | OpKind::Engrave)
}

/// 29: Strategien mit „Vorschub anpassen“ (wie [`cam::OperationKind::adapts_feed`]).
fn adapts(k: OpKind) -> bool {
    !matches!(k, OpKind::Drill | OpKind::Thread | OpKind::Chamfer | OpKind::Engrave | OpKind::Deburr | OpKind::Project)
}

/// 30: Strategien mit „Nur Restmaterial“ (wie [`cam::OperationKind::clears`]).
fn clears(k: OpKind) -> bool {
    matches!(k, OpKind::Pocket | OpKind::Adaptive2D | OpKind::Adaptive3D | OpKind::Pocket3D)
}

/// 30: der größte Fräser der Bearbeitungen vor dieser (Name der Bearbeitung und Durchmesser).
fn biggest_before(app: &SolveApp, d: &OpDialog) -> Option<(String, f64)> {
    let cam = app.session.cam.as_ref()?;
    let ops = &cam.program.operations;
    ops.iter()
        .take(d.replace.unwrap_or(ops.len()))
        .filter(|o| o.enabled && !matches!(o.kind, cam::OperationKind::Drilling(_)) && !o.kind.without_tool())
        .filter_map(|o| Some((o.name.clone(), tool_of(app, Some(o.tool))?.diameter)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

/// 21: Hinweis zu Löchern im Boden einer angeklickten Tasche (keine Inseln).
fn holes_note(n: usize) -> String {
    if n == 0 {
        String::new()
    } else {
        format!(" {n} Loch/Löcher im Boden: keine Inseln, die bohrst du extra (Bohren oder Kreisförmig).")
    }
}

fn is_boss(app: &SolveApp, h: &Hole) -> bool {
    let Some(mesh) = app.session.cam.as_ref().and_then(|c| c.model.clone()) else { return false };
    let probe = cam::surface::Cutter::new(0.01, 0.0);
    let mid = (h.top + h.bottom) / 2.0;
    let r = h.diameter / 2.0;
    let solid = |x: f64, y: f64| cam::surface::TriMesh::drop(&mesh, probe, x, y).is_some_and(|z| z >= mid);
    let dirs = [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)];
    let inside = dirs.iter().filter(|(dx, dy)| solid(h.center[0] + dx * (r - 0.3).max(0.0), h.center[1] + dy * (r - 0.3).max(0.0))).count();
    let outside = dirs.iter().filter(|(dx, dy)| solid(h.center[0] + dx * (r + 0.3), h.center[1] + dy * (r + 0.3))).count();
    inside >= 3 && outside <= 1
}

/// 17 Teil 4: Bohrungserkennung (Fusion Manufacturing Extension „Bohrungserkennung“, hier für
/// senkrechte Bohrungen): alle Löcher des Modells, nach Durchmesser und Tiefe gruppiert, je
/// Gruppe eine Bohren-Bearbeitung mit dem passenden Bohrer (±0,5 mm) und den Vorgaben des
/// Bohren-Dialogs; Durchgangslöcher mit durchbohrter Spitze. Zapfen und Senkungen (über einem
/// kleineren Loch) werden nicht gebohrt, Löcher ohne passenden Bohrer auch nicht – das steht in
/// den Hinweisen. Gibt die Befehle (`cam.drill` mit Werten) und die Hinweise zurück.
pub fn recognize_holes(app: &SolveApp) -> Result<(Vec<(String, Value)>, Vec<String>), String> {
    let su = app.session.cam.as_ref().map(|c| c.program.setup.clone()).ok_or("Erst ein Setup anlegen (SETUP → Setup).")?;
    let all = model_holes(app)?;
    let model_bottom = su.model_z.map_or(f64::NEG_INFINITY, |z| z[0]);
    let mut notes = Vec::new();
    let mut holes: Vec<Hole> = Vec::new();
    for h in &all {
        if is_boss(app, h) {
            continue;
        }
        // Senkung: darunter geht ein kleineres Loch mit derselben Mitte weiter.
        let counterbore = all.iter().any(|o| {
            o.diameter < h.diameter - 0.01 && ((o.center[0] - h.center[0]).powi(2) + (o.center[1] - h.center[1]).powi(2)).sqrt() < 0.01 && (o.top - h.bottom).abs() < 0.05
        });
        if counterbore {
            notes.push(format!("Senkung Ø{} (bei X {} Y {}) nicht gebohrt – mit Kreisförmig oder 2D-Tasche fräsen", t(h.diameter), t(h.center[0]), t(h.center[1])));
            continue;
        }
        holes.push(h.clone());
    }
    if holes.is_empty() {
        return Err(if notes.is_empty() { "Keine senkrechten Bohrungen im Modell gefunden.".into() } else { format!("Keine Bohrung zum Bohren gefunden.\n• {}", notes.join("\n• ")) });
    }
    // Gruppen: gleicher Durchmesser, gleiche Oberkante und gleicher Boden.
    let mut groups: Vec<Vec<Hole>> = Vec::new();
    for h in holes {
        match groups.iter_mut().find(|g| g[0].same_diameter(&h) && (g[0].top - h.top).abs() < 0.01 && (g[0].bottom - h.bottom).abs() < 0.01) {
            Some(g) => g.push(h),
            None => groups.push(vec![h]),
        }
    }
    groups.sort_by(|a, b| a[0].diameter.total_cmp(&b[0].diameter));
    let mut out = Vec::new();
    for g in groups {
        let h = &g[0];
        let through = h.bottom <= model_bottom + 0.01;
        let what = if through { "durch" } else { "Sackloch" };
        let Some((pick, drill)) = nearest_drill_pick(app, h.diameter) else {
            // 22 (JAK 24.12.): kein Bohrer passt – gleich Kreisförmig mit einem Schaftfräser.
            let Some((mpick, mill)) = circular_mill_pick(app, h.diameter) else {
                notes.push(format!("Ø{} ({} Loch/Löcher): kein Bohrer und kein passender Schaftfräser – Werkzeug anlegen", t(h.diameter), g.len()));
                continue;
            };
            let mut d = OpDialog::new(app, OpKind::Circular);
            d.tool = Some(mpick);
            d.retool(app);
            d.holes = g.clone();
            d.boss = false;
            hole_heights(&mut d, through);
            let (id, params) = d.params(app).map_err(|(_, e)| format!("Ø{}: {e}", t(h.diameter)))?;
            out.push((id.to_string(), params));
            notes.insert(out.len() - 1, format!("Ø{} {} × {what}: kein passender Bohrer – Kreisförmig mit T{} Schaftfräser Ø{}", t(h.diameter), g.len(), mill.number, t(mill.diameter)));
            continue;
        };
        let mut d = OpDialog::new(app, OpKind::Drill);
        d.tool = Some(pick);
        d.retool(app);
        d.holes = g.clone();
        d.tip_through = through;
        hole_heights(&mut d, through);
        let (id, params) = d.params(app).map_err(|(_, e)| format!("Ø{}: {e}", t(h.diameter)))?;
        let mut note = format!("Ø{} {} × {what} mit T{} Bohrer Ø{}", t(h.diameter), g.len(), drill.number, t(drill.diameter));
        if (drill.diameter - h.diameter).abs() > 0.05 {
            note.push_str(" (nicht genau gleich – prüfen)");
        }
        out.push((id.to_string(), params));
        notes.insert(out.len() - 1, note);
    }
    Ok((out, notes))
}

impl OpDialog {
    /// A new operation of `kind` with Fusion's defaults and the first fitting tool.
    pub fn new(app: &SolveApp, kind: OpKind) -> Self {
        let count = app.session.cam.as_ref().map_or(0, |c| c.program.operations.iter().filter(|o| o.kind.label() == kind.label()).count()) + 1;
        let mut h = cam::Heights::default();
        match kind {
            // Fusion „Planen“: von der Rohteiloberkante bis zur Modelloberkante.
            OpKind::Face => h.bottom = cam::HeightSpec::new(cam::HeightFrom::ModelTop, 0.0),
            // 2D-Fase: die Fase sitzt an der angeklickten Kante.
            OpKind::Chamfer => h.top = cam::HeightSpec::new(cam::HeightFrom::Contour, 0.0),
            // 10: Gravieren: an der angeklickten Kante, 0,3 mm tief.
            OpKind::Engrave => {
                h.top = cam::HeightSpec::new(cam::HeightFrom::Contour, 0.0);
                h.bottom = cam::HeightSpec::new(cam::HeightFrom::Contour, -0.3);
            }
            // 7: 3D wie Fusion: von der Rohteiloberkante bis zur Modellunterkante.
            k if k.is_3d() => h.bottom = cam::HeightSpec::new(cam::HeightFrom::ModelBottom, 0.0),
            // 21 (Analyse R2): Entgraten hat keine Kette – „Ausgewählte Kontur(en)“ ging bei
            // „Alle scharfen Kanten“ nicht (Fehler beim OK). Wie 3D: bis Modellunterkante.
            OpKind::Deburr => h.bottom = cam::HeightSpec::new(cam::HeightFrom::ModelBottom, 0.0),
            _ => {}
        }
        let row = |s: cam::HeightSpec| HeightRow { from: s.from, offset: t(s.offset) };
        let picking = picks(kind) != Picks::Nothing;
        let mut d = OpDialog {
            kind,
            tab: if picking { Tab::Geometry } else { Tab::Tool },
            picking,
            replace: None,
            name: format!("{}{count}", kind.label()),
            tool: crate::manufacture_panel::default_tool(app, kind),
            preset: 0,
            own: Vec::new(),
            given: None,
            remember: None,
            material: crate::manufacture_setup::material_index(app.session.cam.as_ref().and_then(|c| c.program.setup.material)),
            coolant: 0,
            rpm: String::new(),
            feed: String::new(),
            plunge: String::new(),
            ramp: String::new(),
            chains: Vec::new(),
            // 21 (Analyse B1): Tasche und Adaptiv 2D wie Fusion: Boden der Tasche anklicken.
            pick_mode: if matches!(kind, OpKind::Pocket | OpKind::Adaptive2D) { PickMode::Pocket } else { PickMode::Chain },
            stock_contours: false,
            order_by_depth: false,
            open_sides: true,
            holes: Vec::new(),
            same_diameter: false,
            optimize_order: true,
            heights: [row(h.clearance), row(h.retract), row(h.feed), row(h.top), row(h.bottom)],
            side: if matches!(kind, OpKind::Contour | OpKind::Chamfer) { 0 } else { 1 },
            climb: true,
            multiple_depths: true,
            stepdown: String::new(),
            stepover: String::new(),
            leave: false,
            skip_narrow: false,
            stock_to_leave: "0".into(),
            ramp_angle: "2".into(),
            adapt_feed: true,
            only_rest: false,
            fine_stepdown: String::new(),
            overrun: "2".into(),
            cycle: 1,
            peck: String::new(),
            chip_back: "0,1".into(),
            tip_through: false,
            auto_top: false,
            breakthrough: "0,5".into(),
            chamfer_width: if kind == OpKind::Deburr { "0,3".into() } else { "0,5".into() },
            edges3d: Vec::new(),
            all_edges: false,
            face3d: None,
            across: false,
            overlap: "0".into(),
            distance: String::new(),
            deburr_angle: "30".into(),
            known_holes: app
                .session
                .cam
                .as_ref()
                .map(|c| {
                    c.program
                        .operations
                        .iter()
                        .filter_map(|o| if let cam::OperationKind::Drilling(p) = &o.kind { Some(p.holes.clone()) } else { None })
                        .flatten()
                        .collect()
                })
                .unwrap_or_default(),
            tip_offset: "0,5".into(),
            pitch: String::new(),
            boss: false,
            outer: String::new(),
            thread_size: 6,
            thread_dia: "10".into(),
            internal: true,
            right_hand: true,
            passes: "1".into(),
            tolerance: if kind == OpKind::Adaptive3D || kind == OpKind::Pocket3D { "0,1".into() } else if kind == OpKind::Adaptive2D { "0,02".into() } else { "0,01".into() },
            stock_radial: if kind == OpKind::Adaptive3D || kind == OpKind::Pocket3D { "0,3".into() } else { "0".into() },
            stock_axial: if kind == OpKind::Adaptive3D || kind == OpKind::Pocket3D { "0,2".into() } else { "0".into() },
            angle: "0".into(),
            both_ways: true,
            skip_flat: true,
            silhouette: false,
            min_slope: if matches!(kind, OpKind::SteepShallow | OpKind::Corner) { "45".into() } else if kind == OpKind::Ramp { "30".into() } else { "0".into() },
            ref_tool: None,
            rest_min: "0,05".into(),
            steep_stepdown: String::new(),
            shallow_parallel: false,
            avoid_flat: false,
            radius: String::new(),
            crease: "20".into(),
            pencil_passes: "1".into(),
            pass_step: "0,5".into(),
            axial: if matches!(kind, OpKind::Project | OpKind::Trace) { "-0,2".into() } else { "0".into() },
            tabs: false,
            tab_shape: 0,
            tab_width: "5".into(),
            tab_height: "1".into(),
            tab_spacing: "100".into(),
            tab_mode: 0,
            tab_points: Vec::new(),
            tab_picking: false,
            link: crate::manufacture_link::LinkForm::standard(6.0),
            lim: crate::manufacture_link::LimForm::new(),
            error: None,
            note: None,
        };
        if let Some(tl) = tool_of(app, d.tool) {
            d.link = crate::manufacture_link::LinkForm::standard(tl.diameter);
            // 17 Teil 4: Ecken – als Referenz das nächstgrößere Werkzeug vorschlagen.
            if kind == OpKind::Corner {
                d.ref_tool = crate::manufacture_panel::tools_for(app, kind)
                    .iter()
                    .filter_map(|(n, _)| tool_of(app, Some(*n)).filter(|x| x.diameter > tl.diameter).map(|x| (*n, x.diameter, u8::from(x.kind != tl.kind))))
                    .min_by(|a, b| a.1.total_cmp(&b.1).then(a.2.cmp(&b.2)))
                    .map(|(n, _, _)| n);
            }
        }
        d.retool(app);
        // 21 (Analyse C3): Parallel nur übers Teil (Begrenzung „Silhouette“) – vorher über die
        // ganze Rohteilfläche, auch über den flachen Rand. 23 (JAK 25.12.): Werkzeug außen –
        // mit der Mitte auf der Grenze blieb an schrägen Rändern ein Streifen stehen.
        if matches!(kind, OpKind::Parallel3D | OpKind::Spiral | OpKind::Radial | OpKind::Scallop) {
            d.lim.mode = cam::limits::BoundaryMode::ALL.iter().position(|m| *m == cam::limits::BoundaryMode::Silhouette).unwrap_or(0);
            d.lim.containment = cam::limits::Containment::ALL.iter().position(|c| *c == cam::limits::Containment::Outside).unwrap_or(2);
        }
        d.leave = d.kind == OpKind::Adaptive3D || d.kind == OpKind::Pocket3D;
        if kind == OpKind::Thread {
            d.pitch = "1,5".into();
        }
        d.given = d.cut();
        d
    }

    /// The dialog for operation `index` (double click in the browser).
    pub fn edit(app: &SolveApp, index: usize) -> Option<Self> {
        let st = app.session.cam.as_ref()?;
        let op = st.program.operations.get(index)?.clone();
        let su = &st.program.setup;
        let kind = match &op.kind {
            cam::OperationKind::Facing(_) => OpKind::Face,
            cam::OperationKind::Pocket2D(_) => OpKind::Pocket,
            cam::OperationKind::Adaptive2D(_) => OpKind::Adaptive2D,
            cam::OperationKind::Contour2D(_) => OpKind::Contour,
            cam::OperationKind::Chamfer2D(_) => OpKind::Chamfer,
            cam::OperationKind::Deburr(_) => OpKind::Deburr,
            cam::OperationKind::Guided(p) => OpKind::of_guided(p.pattern),
            cam::OperationKind::Slot(_) => OpKind::Slot,
            cam::OperationKind::Bore(_) => OpKind::Bore,
            cam::OperationKind::Drilling(_) => OpKind::Drill,
            cam::OperationKind::Rough3D(p) if p.adaptive => OpKind::Adaptive3D,
            cam::OperationKind::Rough3D(_) => OpKind::Pocket3D,
            cam::OperationKind::Flat3D(p) if p.horizontal => OpKind::Horizontal,
            cam::OperationKind::Flat3D(_) => OpKind::Flat3D,
            cam::OperationKind::Parallel3D(_) => OpKind::Parallel3D,
            cam::OperationKind::Surface3D(p) => match p.pattern {
                cam::program::SurfacePattern::Contour => OpKind::Contour3D,
                cam::program::SurfacePattern::Spiral => OpKind::Spiral,
                cam::program::SurfacePattern::Radial => OpKind::Radial,
                cam::program::SurfacePattern::Scallop => OpKind::Scallop,
                cam::program::SurfacePattern::SteepShallow => OpKind::SteepShallow,
                cam::program::SurfacePattern::Corner => OpKind::Corner,
                cam::program::SurfacePattern::Pencil => OpKind::Pencil,
            },
            cam::OperationKind::Circular(_) => OpKind::Circular,
            cam::OperationKind::Thread(_) => OpKind::Thread,
            cam::OperationKind::Engrave(_) => OpKind::Engrave,
            cam::OperationKind::Project(_) => OpKind::Project,
            // 17 Teil 4: eigener Dialog (manufacture_manual).
            cam::OperationKind::ManualNc(_) | cam::OperationKind::Pattern(_) => return None,
        };
        let mut d = OpDialog::new(app, kind);
        d.replace = Some(index);
        d.name = op.name.clone();
        d.tool = Some(op.tool);
        // 17 Teil 2: Verbindung (ohne: wie vor 17) und 3D-Einschränkungen.
        let td = tool_of(app, d.tool).map_or(6.0, |tl| tl.diameter);
        d.link = match &op.linking {
            Some(l) => crate::manufacture_link::LinkForm::of(l, td),
            None => crate::manufacture_link::LinkForm::legacy(td),
        };
        d.lim = crate::manufacture_link::LimForm::of(op.limits.as_ref(), matches!(&op.kind, cam::OperationKind::Parallel3D(p) if p.silhouette));
        // Wie Fusion: auch beim Ändern wartet die Auswahl gleich auf weitere Ketten/Löcher.
        d.picking = picks(kind) != Picks::Nothing;
        let tool = tool_of(app, d.tool);
        d.preset = op.preset.as_deref().and_then(|p| tool.as_ref()?.presets.iter().position(|x| x.name.eq_ignore_ascii_case(p))).map_or(0, |i| i + 1);
        d.material = crate::manufacture_setup::material_index(su.material);
        d.fill_from_tool(app);
        let opt = |v: Option<f64>, s: &mut String| {
            if let Some(v) = v {
                *s = t(v);
            }
        };
        opt(op.spindle_rpm, &mut d.rpm);
        opt(op.feed, &mut d.feed);
        opt(op.plunge_feed, &mut d.plunge);
        d.adapt_feed = op.adapt_feed;
        d.only_rest = op.only_rest;
        d.ramp = op.ramp_feed.map(t).unwrap_or_else(|| d.plunge.clone());
        d.own = d.own_values(app);
        // 27: mit dem Vorschlag fürs Material angelegt: dann steht er auch in der Zeile „Vorlage“.
        if op.preset.is_none()
            && let Some(s) = d.suggestion(app)
            && let Some(tl) = &tool
            && [(&d.rpm, s.cutting.spindle_rpm), (&d.feed, s.cutting.feed), (&d.plunge, s.cutting.plunge_feed)].iter().all(|(have, v)| **have == t(*v))
        {
            d.preset = tl.presets.len() + 1;
        }
        if let Some(c) = op.coolant {
            d.coolant = match c {
                cam::Coolant::Off => 0,
                cam::Coolant::Flood => 1,
                cam::Coolant::Mist => 2,
            };
        }
        let stepover_mm = |s: Option<f64>, d: &mut OpDialog| {
            if let (Some(s), Some(tl)) = (s, tool.as_ref()) {
                d.stepover = t(s * tl.diameter);
            }
        };
        // (Obere Höhe, Tiefe, Zustellung, Aufmaß, Rampe) as the operation had them before 6c.
        let (top, depth, stepdown, leave, ramp) = match &op.kind {
            cam::OperationKind::Facing(p) => {
                stepover_mm(p.stepover, &mut d);
                d.overrun = t(p.overrun);
                (p.top, p.depth, p.stepdown, 0.0, 2.0)
            }
            cam::OperationKind::Pocket2D(p) => {
                stepover_mm(p.stepover, &mut d);
                d.open_sides = p.open_sides;
                (p.top, p.depth, p.stepdown, p.stock_to_leave, p.ramp_angle)
            }
            cam::OperationKind::Adaptive2D(p) => {
                opt(p.stepover, &mut d.stepover);
                d.tolerance = t(p.tolerance);
                d.climb = p.climb;
                d.stock_contours = p.stock_contours;
                d.order_by_depth = p.order_by_depth;
                d.open_sides = p.open_sides;
                (p.top, p.depth, p.stepdown, p.stock_to_leave, p.ramp_angle)
            }
            cam::OperationKind::Contour2D(p) => {
                d.side = side_index(p.side);
                d.climb = p.climb;
                d.skip_narrow = p.skip_narrow;
                if let Some(tb) = &p.tabs {
                    d.tabs = true;
                    d.tab_shape = usize::from(tb.triangular);
                    d.tab_width = t(tb.width);
                    d.tab_height = t(tb.height);
                    d.tab_spacing = t(tb.spacing);
                    d.tab_points = tb.points.clone();
                    d.tab_mode = usize::from(!tb.points.is_empty());
                }
                (p.top, p.depth, p.stepdown, p.stock_to_leave, p.ramp_angle)
            }
            cam::OperationKind::Chamfer2D(p) => {
                d.side = side_index(p.side);
                d.climb = p.climb;
                d.chamfer_width = t(p.width);
                d.tip_offset = t(p.tip_offset);
                (p.top, p.width + p.tip_offset, None, 0.0, p.ramp_angle)
            }
            cam::OperationKind::Deburr(p) => {
                d.edges3d = p.edges.clone();
                d.all_edges = p.all;
                d.climb = p.climb;
                d.chamfer_width = t(p.width);
                d.tip_offset = t(p.tip_offset);
                d.deburr_angle = t(p.min_angle);
                d.tolerance = t(p.tolerance);
                (None, p.width + p.tip_offset, None, 0.0, 2.0)
            }
            cam::OperationKind::Slot(p) => (p.top, p.depth, p.stepdown, 0.0, p.ramp_angle),
            cam::OperationKind::Bore(p) => {
                opt(p.pitch, &mut d.pitch);
                (p.top, p.depth, None, p.stock_to_leave, 2.0)
            }
            cam::OperationKind::Rough3D(p) => {
                opt(p.stepover, &mut d.stepover);
                opt(p.fine_stepdown, &mut d.fine_stepdown);
                d.tolerance = t(p.tolerance);
                d.stock_radial = t(p.stock_radial);
                d.stock_axial = t(p.stock_axial);
                d.leave = p.stock_radial != 0.0 || p.stock_axial != 0.0;
                d.climb = p.climb;
                let top = p.top.unwrap_or(su.stock.top());
                (p.top, top - p.bottom.unwrap_or(su.levels().model_bottom), p.stepdown, 0.0, p.ramp_angle)
            }
            cam::OperationKind::Flat3D(p) => {
                opt(p.stepover, &mut d.stepover);
                d.tolerance = t(p.tolerance);
                d.stock_radial = t(p.stock_radial);
                d.stock_axial = t(p.stock_axial);
                d.leave = p.stock_radial != 0.0 || p.stock_axial != 0.0;
                d.passes = p.passes.to_string();
                d.pass_step = t(p.pass_step);
                let top = p.top.unwrap_or(su.stock.top());
                (p.top, top - p.bottom.unwrap_or(su.levels().model_bottom), None, 0.0, 2.0)
            }
            cam::OperationKind::ManualNc(_) | cam::OperationKind::Pattern(_) => return None,
            cam::OperationKind::Project(p) => {
                d.tolerance = t(p.tolerance);
                d.axial = t(p.axial_offset);
                d.climb = p.climb;
                let top = p.top.unwrap_or(su.stock.top());
                (p.top, top - p.bottom.unwrap_or(su.levels().model_bottom), None, 0.0, 2.0)
            }
            cam::OperationKind::Guided(p) => {
                opt(p.stepover, &mut d.stepover);
                d.edges3d = p.curves.clone();
                d.face3d = p.face;
                d.tolerance = t(p.tolerance);
                d.stock_radial = t(p.stock_to_leave);
                d.leave = p.stock_to_leave != 0.0;
                d.climb = p.climb;
                d.both_ways = p.both_ways;
                d.across = p.across;
                d.overlap = t(p.overlap);
                d.distance = p.distance.map(t).unwrap_or_default();
                d.axial = t(p.axial_offset);
                d.min_slope = t(p.min_slope);
                let top = p.top.unwrap_or(su.stock.top());
                (p.top, top - p.bottom.unwrap_or(su.levels().model_bottom), p.stepdown, 0.0, 2.0)
            }
            cam::OperationKind::Surface3D(p) => {
                opt(p.stepover, &mut d.stepover);
                d.tolerance = t(p.tolerance);
                d.stock_radial = t(p.stock_to_leave);
                d.leave = p.stock_to_leave != 0.0;
                d.min_slope = t(p.min_slope);
                d.steep_stepdown = p.steep_stepdown.map(t).unwrap_or_default();
                d.shallow_parallel = p.shallow_parallel;
                d.avoid_flat = p.avoid_flat;
                d.ref_tool = p.ref_tool;
                if p.rest_min > 0.0 {
                    d.rest_min = t(p.rest_min);
                }
                d.radius = p.radius.map(t).unwrap_or_default();
                d.climb = p.climb;
                d.crease = t(p.crease);
                d.pencil_passes = p.pencil_passes.max(1).to_string();
                let top = p.top.unwrap_or(su.stock.top());
                (p.top, top - p.bottom.unwrap_or(su.levels().model_bottom), None, 0.0, 2.0)
            }
            cam::OperationKind::Parallel3D(p) => {
                opt(p.stepover, &mut d.stepover);
                d.tolerance = t(p.tolerance);
                d.stock_radial = t(p.stock_to_leave);
                d.leave = p.stock_to_leave != 0.0;
                d.angle = t(p.angle);
                d.both_ways = p.both_ways;
                d.skip_flat = p.skip_flat;
                d.silhouette = p.silhouette;
                let top = p.top.unwrap_or(su.stock.top());
                (p.top, top - p.bottom.unwrap_or(su.levels().model_bottom), None, 0.0, 2.0)
            }
            cam::OperationKind::Circular(p) => {
                d.boss = p.boss;
                d.outer = p.outer.map(t).unwrap_or_default();
                opt(p.stepover, &mut d.stepover);
                d.climb = p.climb;
                (p.top, p.depth, p.stepdown, p.stock_to_leave, p.ramp_angle)
            }
            cam::OperationKind::Thread(p) => {
                d.pitch = t(p.pitch);
                d.thread_dia = t(p.diameter);
                d.thread_size = THREADS.iter().position(|x| (x.1 - p.diameter).abs() < 1e-6 && (x.2 - p.pitch).abs() < 1e-6).map_or(0, |i| i + 1);
                d.internal = p.internal;
                d.right_hand = p.right_hand;
                d.passes = p.passes.to_string();
                (p.top, p.depth, None, 0.0, 2.0)
            }
            cam::OperationKind::Engrave(p) => {
                d.climb = p.climb;
                (p.top, p.depth, p.stepdown, 0.0, p.ramp_angle)
            }
            cam::OperationKind::Drilling(p) => {
                d.cycle = CYCLE_KEYS.iter().position(|k| *k == cycle_key(p.cycle)).unwrap_or(1);
                opt(p.peck, &mut d.peck);
                d.chip_back = t(p.chip_back);
                d.tip_through = p.tip_through;
                d.breakthrough = t(p.breakthrough);
                d.optimize_order = p.optimize_order;
                (p.top, p.depth, None, 0.0, 2.0)
            }
        };
        // Old operations (before 6c) had a top and a depth: they become heights from the origin.
        let h = op.heights.unwrap_or_else(|| {
            let top = top.unwrap_or(su.stock.top());
            cam::Heights {
                clearance: cam::HeightSpec::new(cam::HeightFrom::Origin, su.clearance),
                retract: cam::HeightSpec::new(cam::HeightFrom::Origin, su.retract),
                feed: cam::HeightSpec::old_feed(),
                top: cam::HeightSpec::new(cam::HeightFrom::StockTop, top - su.stock.top()),
                bottom: cam::HeightSpec::new(cam::HeightFrom::Top, -depth),
                contour_z: Some(top - depth),
            }
        });
        for (i, w) in Which::ALL.into_iter().enumerate() {
            let s = h.get(w);
            d.heights[i] = HeightRow { from: s.from, offset: t(s.offset) };
        }
        let z = h.contour_z.unwrap_or(top.unwrap_or(su.stock.top()) - depth);
        match &op.kind {
            cam::OperationKind::Slot(p) => {
                let width = tool.as_ref().map_or(6.0, |tl| tl.diameter);
                d.chains = vec![Chain { shape: cam::Shape::Slot { a: p.a, b: p.b, width }, z, from: PickMode::Chain }];
            }
            cam::OperationKind::Drilling(cam::program::DrillParams { holes, .. })
            | cam::OperationKind::Bore(cam::program::BoreParams { holes, .. })
            | cam::OperationKind::Circular(cam::program::CircularParams { holes, .. })
            | cam::OperationKind::Thread(cam::program::ThreadParams { holes, .. }) => {
                // Die Löcher im Modell wiederfinden (Durchmesser, oben, Boden), sonst nur die Mitte.
                let known = model_holes(app).unwrap_or_default();
                let dia = match &op.kind {
                    cam::OperationKind::Bore(p) => p.diameter,
                    cam::OperationKind::Circular(p) => p.diameter,
                    cam::OperationKind::Thread(p) => p.diameter,
                    _ => tool.as_ref().map_or(0.0, |tl| tl.diameter),
                };
                let top_z = top.unwrap_or(su.stock.top());
                d.holes = holes
                    .iter()
                    .map(|c| {
                        known.iter().find(|h| (h.center[0] - c[0]).abs() < 0.01 && (h.center[1] - c[1]).abs() < 0.01).copied().unwrap_or(Hole {
                            center: *c,
                            diameter: dia,
                            top: top_z,
                            bottom: z,
                        })
                    })
                    .collect();
            }
            _ => d.chains = op.shapes().into_iter().map(|s| Chain { shape: s.clone(), z, from: PickMode::Chain }).collect(),
        }
        match stepdown {
            Some(s) if s >= 999.0 => d.multiple_depths = false,
            Some(s) => d.stepdown = t(s),
            None => {}
        }
        if !kind.is_3d() {
            d.leave = leave != 0.0;
        }
        d.stock_to_leave = t(leave);
        d.ramp_angle = t(ramp);
        d.given = d.cut();
        // 28: sind es genau die gemerkten, stehen die in der Zeile „Vorlage“.
        if op.preset.is_none()
            && let Some(tl) = &tool
            && let Some(o) = d.own.first().filter(|o| o.operation == kind.command())
            && d.given.as_ref().is_some_and(|c| *c == Cut::of(&o.values))
        {
            d.preset = tl.presets.len() + 2;
        }
        Some(d)
    }

    /// 27: das gewählte Material des Teils.
    fn material(&self) -> Option<cam::Material> {
        self.material.checked_sub(1).and_then(|i| cam::Material::ALL.get(i)).copied()
    }

    /// 27: die vorgeschlagenen Schnittdaten für Material und Werkzeug.
    fn suggestion(&self, app: &SolveApp) -> Option<cam::material::Suggestion> {
        let machine = &app.session.cam.as_ref()?.program.machine;
        Some(cam::material::suggest(self.material()?, &tool_of(app, self.tool)?, machine))
    }

    /// 27: ist in der Zeile „Vorlage“ der Vorschlag fürs Material gewählt?
    fn takes_suggestion(&self, app: &SolveApp) -> bool {
        self.material().is_some() && tool_of(app, self.tool).is_some_and(|tl| self.preset == tl.presets.len() + 1)
    }

    /// 28: was für dieses Material und Werkzeug gemerkt ist.
    fn own_values(&self, app: &SolveApp) -> Vec<OwnValues> {
        let (Some(m), Some(tl)) = (self.material(), tool_of(app, self.tool)) else { return Vec::new() };
        own_store::library().matching(m, self.kind.command(), &tl)
    }

    /// 28: die in der Zeile „Vorlage“ gewählten eigenen Werte.
    fn takes_own(&self, app: &SolveApp) -> Option<&OwnValues> {
        let first = tool_of(app, self.tool)?.presets.len() + 2;
        self.own.get(self.preset.checked_sub(first)?)
    }

    /// 28: für genau diese Art von Bearbeitung gemerkt, nicht für eine andere?
    fn same_kind(&self, own: &OwnValues) -> bool {
        own.operation == self.kind.command()
    }

    /// 28: die Schnittwerte, wie sie in den Feldern stehen; `None`, wenn eines keine Zahl ist.
    fn cut(&self) -> Option<Cut> {
        let n = |text: &str| ui_kit::parse_number(text.trim());
        let step = match self.kind {
            OpKind::Drill => &self.peck,
            OpKind::Bore => &self.pitch,
            _ => "",
        };
        Some(Cut {
            rpm: n(&self.rpm)?,
            feed: n(&self.feed)?,
            plunge: n(&self.plunge)?,
            ramp: n(&self.ramp)?,
            stepdown: n(&self.stepdown)?,
            stepover: n(&self.stepover)?,
            step: if step.trim().is_empty() { None } else { Some(n(step)?) },
            coolant: self.coolant,
        })
    }

    /// 28: hat jemand die vorgegebenen Schnittwerte geändert?
    fn cut_changed(&self) -> bool {
        self.cut().is_some_and(|c| self.given.as_ref() != Some(&c))
    }

    /// 28: was nach dem OK gemerkt wird, wenn der Haken sitzt.
    pub fn to_remember(&self, app: &SolveApp) -> Option<OwnValues> {
        let (material, tool, cut) = (self.material()?, tool_of(app, self.tool)?, self.cut()?);
        self.remember.unwrap_or_else(|| self.cut_changed()).then(|| OwnValues {
            material,
            operation: self.kind.command().into(),
            stickout: tool.stickout,
            tool: ToolShape::of(&tool),
            values: cut.values(),
            day: solidcraft_engine::cmd::own_values::today(),
        })
    }

    /// 27: nach einem neuen Werkzeug oder Material: der Vorschlag fürs Material, sonst die Werte
    /// des Werkzeugs. 28: eigene Werte für dieselbe Bearbeitung gehen vor.
    fn retool(&mut self, app: &SolveApp) {
        self.own = self.own_values(app);
        self.remember = None;
        let own = self.own.first().is_some_and(|o| self.same_kind(o));
        self.preset = match tool_of(app, self.tool) {
            Some(tl) if self.material().is_some() => tl.presets.len() + 1 + usize::from(own),
            _ => 0,
        };
        self.fill_from_tool(app);
    }

    /// Feeds and speeds from the tool (Fusion fills them in when the tool is chosen).
    fn fill_from_tool(&mut self, app: &SolveApp) {
        let Some(tool) = tool_of(app, self.tool) else { return };
        let own = self.takes_own(app).cloned();
        let suggested = self.suggestion(app).filter(|_| own.is_some() || self.takes_suggestion(app));
        let preset = self.preset.checked_sub(1).and_then(|i| tool.presets.get(i)).map(|p| p.name.clone());
        let Some(c) = suggested.as_ref().map(|s| s.cutting.clone()).or_else(|| tool.cutting_for(preset.as_deref()).cloned()) else { return };
        self.link.retool(tool.diameter);
        self.rpm = t(c.spindle_rpm);
        self.feed = t(c.feed);
        self.plunge = t(c.plunge_feed);
        self.ramp = t(suggested.as_ref().map_or(c.plunge_feed, |s| s.ramp_feed));
        self.stepdown = t(c.stepdown);
        self.stepover = t(match self.kind {
            // 7: Fusion „Optimale Zustellung“ klein, Parallel-Schlichten fein. 9.2: Adaptiv 2D genauso.
            OpKind::Adaptive3D | OpKind::Adaptive2D => 0.25 * tool.diameter,
            OpKind::Parallel3D | OpKind::Spiral | OpKind::Radial | OpKind::Scallop | OpKind::SteepShallow | OpKind::Corner => 0.1 * tool.diameter,
            // 23: Materialeinfahrt – Tiefe je Umlauf; die anderen – Abstand der Bahnen.
            OpKind::Ramp => 0.5,
            k if k.guided().is_some() => 0.1 * tool.diameter,
            // 22: Hohlkehle – Abstand der Durchgänge neben der Kehle.
            OpKind::Pencil => 0.1 * tool.diameter,
            // 8: 3D-Kontur: Abstand der Z-Ebenen.
            OpKind::Contour3D => 0.5,
            // 10: Kreisförmig: Kreis zu Kreis etwa 40 % Ø.
            OpKind::Circular => 0.4 * tool.diameter,
            _ => c.stepover * tool.diameter,
        });
        self.coolant = match suggested.map_or(tool.coolant, |s| s.coolant) {
            cam::Coolant::Off => 0,
            cam::Coolant::Flood => 1,
            cam::Coolant::Mist => 2,
        };
        if let Some(own) = own {
            self.fill_from_own(app, &own);
        }
        self.given = self.cut();
    }

    /// 28: die gemerkten Werte. Von einer anderen Art Bearbeitung nur, was nicht von ihr abhängt:
    /// eine Zustellung vom Schruppen passt nicht in eine Nut.
    fn fill_from_own(&mut self, app: &SolveApp, own: &OwnValues) {
        let c = Cut::of(&own.values);
        // Schneller als die Spindel geht nicht: dann im selben Verhältnis langsamer fahren.
        let most = app.session.cam.as_ref().map_or(f64::INFINITY, |s| s.program.machine.max_rpm);
        let slower = if c.rpm > most && most > 0.0 { most / c.rpm } else { 1.0 };
        let feed = |v: f64| t(if slower < 1.0 { (v * slower).round().max(1.0) } else { v });
        self.rpm = t(c.rpm.min(most));
        (self.feed, self.plunge, self.ramp) = (feed(c.feed), feed(c.plunge), feed(c.ramp));
        self.coolant = c.coolant;
        if !self.same_kind(own) {
            return;
        }
        (self.stepdown, self.stepover) = (t(c.stepdown), t(c.stepover));
        match self.kind {
            OpKind::Drill => self.peck = c.step.map(t).unwrap_or_default(),
            OpKind::Bore => self.pitch = c.step.map(t).unwrap_or_default(),
            _ => {}
        }
    }

    fn title(&self) -> String {
        format!("{} : {}", self.kind.label().to_uppercase(), self.name.to_uppercase())
    }

    /// Stufe B: wo die Bahn der 2D-Kontur zu eng für den gewählten Fräser ist (Werkstück-XY und
    /// Z der Kette) – für den Hinweis und die rote Markierung im Modell.
    fn narrow_spots(&self, app: &SolveApp) -> Vec<cam::geom2d::NarrowSpot> {
        if self.kind != OpKind::Contour {
            return Vec::new();
        }
        let Some(tool) = tool_of(app, self.tool) else { return Vec::new() };
        let a = ui_kit::parse_number(self.stock_to_leave.trim()).unwrap_or(0.0).max(0.0);
        let r = tool.radius() + a;
        let d = match self.side {
            0 => r,
            1 => -r,
            _ => return Vec::new(),
        };
        self.chains.iter().filter_map(|c| c.shape.offset_checked(d).ok().flatten()).flat_map(|(_, s)| s).collect()
    }

    fn selection_label(&self) -> &'static str {
        match self.kind {
            OpKind::Pocket | OpKind::Adaptive2D => "Taschenauswahl",
            OpKind::Slot => "Nutauswahl",
            OpKind::Drill | OpKind::Bore => "Lochflächen",
            // 10: Fusion-Namen prüfen (Foto).
            OpKind::Circular | OpKind::Thread => "Kreisflächen",
            _ => "Konturauswahl",
        }
    }

    /// 2D-Fase: how far below the edge the tip goes (Fasenbreite ÷ tan(½ Spitzenwinkel) +
    /// Spitzenversatz). The Endhöhe of a chamfer is this, not typed.
    fn chamfer_depth(&self, app: &SolveApp) -> f64 {
        let w = ui_kit::parse_number(self.chamfer_width.trim()).unwrap_or(0.5).max(0.0);
        let tip = ui_kit::parse_number(self.tip_offset.trim()).unwrap_or(0.5).max(0.0);
        let half = tool_of(app, self.tool).map_or(45.0, |tl| tl.tip_angle / 2.0).clamp(5.0, 85.0);
        (w / half.to_radians().tan() + tip).max(0.01)
    }

    /// The heights as typed. Errors name the height.
    fn heights(&self, app: &SolveApp) -> Result<cam::Heights, String> {
        let mut h = cam::Heights::default();
        for (i, w) in Which::ALL.into_iter().enumerate() {
            let row = &self.heights[i];
            let offset = ui_kit::parse_number(row.offset.trim().trim_end_matches("mm").trim())
                .ok_or_else(|| format!("{} – Versatz: „{}“ ist keine Zahl", w.label(), row.offset.trim()))?;
            *h.get_mut(w) = cam::HeightSpec::new(row.from, offset);
        }
        if self.kind == OpKind::Chamfer {
            h.bottom = cam::HeightSpec::new(cam::HeightFrom::Top, -self.chamfer_depth(app));
        }
        // 21 (R2): Entgraten hat keine Kette – alte Einstellungen „Ausgewählte Kontur(en)“ gelten
        // als Modellunterkante.
        if matches!(picks(self.kind), Picks::Edges | Picks::Surface) {
            for w in Which::ALL {
                if h.get_mut(w).from == cam::HeightFrom::Contour {
                    h.get_mut(w).from = cam::HeightFrom::ModelBottom;
                }
            }
        }
        h.contour_z = match picks(self.kind) {
            Picks::Holes => self.holes.iter().map(|x| x.bottom).reduce(f64::min),
            _ => self.chains.iter().map(|c| c.z).reduce(f64::min),
        };
        Ok(h)
    }

    /// The heights as numbers with the program's stock and model.
    fn resolved(&self, app: &SolveApp) -> Result<cam::heights::Resolved, String> {
        let su = app.session.cam.as_ref().map(|c| c.program.setup.clone()).ok_or("Erst ein Setup anlegen (SETUP → Setup).")?;
        self.heights(app)?.resolve(&su.levels())
    }

    /// The command and its parameters for OK, or what is wrong (with the tab to look at).
    pub fn params(&self, app: &SolveApp) -> Result<(&'static str, Value), (Tab, String)> {
        let mut p = Map::new();
        let tool = tool_of(app, self.tool).ok_or((Tab::Tool, "Werkzeug: erst ein passendes Werkzeug wählen.".to_string()))?;
        p.insert("tool".into(), json!(tool.number));
        // 17: ein Standardwerkzeug, das noch nicht im Teil ist: beim OK hineinkopieren.
        if self.tool.is_some_and(|n| n >= crate::manufacture_panel::STANDARD_PICK) {
            p.insert("standard_tool".into(), json!(true));
        }
        if !self.name.trim().is_empty() {
            p.insert("name".into(), json!(self.name.trim()));
        }
        if let Some(i) = self.replace {
            p.insert("replace".into(), json!(i));
        }
        if let Some(pr) = self.preset.checked_sub(1).and_then(|i| tool.presets.get(i)) {
            p.insert("preset".into(), json!(pr.name));
        }
        p.insert("material".into(), json!(self.material().map(cam::Material::key)));
        p.insert("coolant".into(), json!(["off", "flood", "mist"][self.coolant.min(2)]));
        let num = |text: &str, label: &str, tab: Tab| -> Result<Option<f64>, (Tab, String)> {
            let text = text.trim().trim_end_matches("mm/min").trim_end_matches("U/min").trim_end_matches("mm").trim_end_matches('°').trim();
            if text.is_empty() {
                return Ok(None);
            }
            ui_kit::parse_number(text).map(Some).ok_or_else(|| (tab, format!("{label}: „{text}“ ist keine Zahl")))
        };
        for (key, text, label) in [
            ("spindle_rpm", &self.rpm, "Spindeldrehzahl"),
            ("feed", &self.feed, "Schnittvorschub"),
            ("plunge_feed", &self.plunge, "Eintauchvorschub"),
            ("ramp_feed", &self.ramp, "Rampenvorschub"),
        ] {
            if let Some(v) = num(text, label, Tab::Tool)? {
                p.insert(key.into(), json!(v));
            }
        }
        p.insert("adapt_feed".into(), json!(self.adapt_feed));
        if clears(self.kind) {
            p.insert("only_rest".into(), json!(self.only_rest));
        }
        let positive = |v: Option<f64>, label: &str, tab: Tab| -> Result<Option<f64>, (Tab, String)> {
            match v {
                Some(x) if x <= 0.0 => Err((tab, format!("{label}: muss größer als 0 sein"))),
                other => Ok(other),
            }
        };
        // Geometrie.
        match picks(self.kind) {
            Picks::Nothing => {}
            Picks::Edges => {
                if self.all_edges {
                    p.insert("all".into(), json!(true));
                } else if self.edges3d.is_empty() {
                    return Err((
                        Tab::Geometry,
                        if self.kind == OpKind::Deburr { "Kanten: erst Kanten am Modell anklicken oder „Alle scharfen Kanten“ wählen.".into() } else { format!("{}: erst Kanten am Modell anklicken.", self.kind.label()) },
                    ));
                } else {
                    p.insert("edges".into(), json!(self.edges3d));
                }
            }
            Picks::Surface => {
                let face = self.face3d.ok_or((Tab::Geometry, "Leitkurven: erst eine Fläche am Modell anklicken.".to_string()))?;
                p.insert("face".into(), json!(face));
            }
            Picks::Chains => {
                if self.chains.is_empty() {
                    return Err((Tab::Geometry, format!("{}: erst eine Kante am Modell anklicken (Rand der Tasche bzw. Kontur).", self.selection_label())));
                }
                if self.kind == OpKind::Slot {
                    let Some(cam::Shape::Slot { a, b, .. }) = self.chains.first().map(|c| &c.shape) else {
                        return Err((Tab::Geometry, "Nutauswahl: die Kette ist kein Langloch. Dafür 2D-Tasche nehmen.".into()));
                    };
                    p.insert("a".into(), json!(a));
                    p.insert("b".into(), json!(b));
                } else {
                    p.insert("shapes".into(), Value::Array(self.chains.iter().map(|c| shape_json(&c.shape)).collect()));
                }
            }
            Picks::Holes => {
                if self.holes.is_empty() {
                    return Err((Tab::Geometry, "Lochflächen: erst eine Bohrung am Modell anklicken (Innenwand oder Rand des Lochs).".into()));
                }
                p.insert("holes".into(), Value::Array(self.holes.iter().map(|h| json!(h.center)).collect()));
                if matches!(self.kind, OpKind::Circular | OpKind::Thread) && self.holes.iter().any(|h| !h.same_diameter(&self.holes[0])) {
                    return Err((Tab::Geometry, format!("{}: alle Kreise brauchen den gleichen Durchmesser. Für andere Durchmesser eine zweite Bearbeitung anlegen.", self.kind.label())));
                }
                if self.kind == OpKind::Circular {
                    let d0 = self.holes[0].diameter;
                    if !self.boss && d0 <= tool.diameter {
                        return Err((Tab::Tool, format!("Kreisförmig: Werkzeug Ø{} ist nicht kleiner als das Loch Ø{}. Kleineren Fräser wählen.", t(tool.diameter), t(d0))));
                    }
                    p.insert("diameter".into(), json!(d0));
                    p.insert("boss".into(), json!(self.boss));
                    if self.boss
                        && let Some(o) = num(&self.outer, "Rohteil-Ø", Tab::Geometry)?
                    {
                        if o <= d0 {
                            return Err((Tab::Geometry, format!("Rohteil-Ø: muss größer sein als der Zapfen Ø{}", t(d0))));
                        }
                        p.insert("outer".into(), json!(o));
                    }
                } else if self.kind == OpKind::Thread {
                    let dia = positive(num(&self.thread_dia, "Nenndurchmesser", Tab::Passes)?, "Nenndurchmesser", Tab::Passes)?.ok_or((Tab::Passes, "Nenndurchmesser fehlt".to_string()))?;
                    let pitch = positive(num(&self.pitch, "Steigung", Tab::Passes)?, "Steigung", Tab::Passes)?.ok_or((Tab::Passes, "Steigung fehlt".to_string()))?;
                    let passes: u32 = self.passes.trim().parse().map_err(|_| (Tab::Passes, format!("Radiale Durchgänge: „{}“ ist keine ganze Zahl", self.passes.trim())))?;
                    if !(1..=10).contains(&passes) {
                        return Err((Tab::Passes, "Radiale Durchgänge: 1 bis 10".into()));
                    }
                    if tool.kind != cam::ToolKind::ThreadMill {
                        return Err((Tab::Tool, "Gewinde: braucht einen Gewindefräser (Werkzeugbibliothek → Neues Werkzeug → Gewindefräser).".into()));
                    }
                    p.insert("diameter".into(), json!(dia));
                    p.insert("pitch".into(), json!(pitch));
                    p.insert("internal".into(), json!(self.internal));
                    p.insert("right_hand".into(), json!(self.right_hand));
                    p.insert("passes".into(), json!(passes));
                } else if self.kind == OpKind::Bore {
                    let d0 = self.holes[0].diameter;
                    if self.holes.iter().any(|h| !h.same_diameter(&self.holes[0])) {
                        return Err((Tab::Geometry, "Bohrfräsen: alle Löcher brauchen den gleichen Durchmesser. Für andere Durchmesser eine zweite Bearbeitung anlegen.".into()));
                    }
                    if d0 <= tool.diameter {
                        return Err((Tab::Tool, format!("Bohrfräsen: Werkzeug Ø{} ist nicht kleiner als das Loch Ø{}. Kleineren Fräser wählen.", t(tool.diameter), t(d0))));
                    }
                    p.insert("diameter".into(), json!(d0));
                } else {
                    p.insert("optimize_order".into(), json!(self.optimize_order));
                }
            }
        }
        // Höhen.
        let h = self.heights(app).map_err(|e| (Tab::Heights, e))?;
        let su = app.session.cam.as_ref().map(|c| c.program.setup.clone()).ok_or((Tab::Geometry, "Erst ein Setup anlegen (SETUP → Setup).".to_string()))?;
        h.resolve(&su.levels()).map_err(|e| (Tab::Heights, e))?;
        let mut hv = Map::new();
        for w in Which::ALL {
            let s = h.get(w);
            hv.insert(w.key().into(), json!({"from": s.from.key(), "offset": s.offset}));
        }
        hv.insert("contour_z".into(), json!(h.contour_z));
        p.insert("heights".into(), Value::Object(hv));
        // Durchgänge / Zyklus.
        if matches!(self.kind, OpKind::Face | OpKind::Pocket | OpKind::Adaptive2D | OpKind::Contour | OpKind::Slot | OpKind::Adaptive3D | OpKind::Pocket3D | OpKind::Circular | OpKind::Engrave) {
            if self.multiple_depths || self.kind.is_3d() {
                // Ein Wert unter 0,05 (z. B. 0 beim Senker) heißt: die Zustellung des Werkzeugs bzw. eine Ebene.
                if let Some(v) = num(&self.stepdown, "Maximale Schrupp-Tiefenzustellung", Tab::Passes)?.filter(|v| *v >= 0.05) {
                    p.insert("stepdown".into(), json!(v));
                }
            } else {
                // Ohne Tiefenschnitte: eine Ebene bis zur Endhöhe (Rampe bleibt).
                p.insert("stepdown".into(), json!(999.0));
            }
        }
        if self.leave && matches!(self.kind, OpKind::Pocket | OpKind::Adaptive2D | OpKind::Contour | OpKind::Bore | OpKind::Circular) {
            p.insert("stock_to_leave".into(), json!(num(&self.stock_to_leave, "Radiales Aufmaß", Tab::Passes)?.unwrap_or(0.0)));
        }
        if matches!(self.kind, OpKind::Pocket | OpKind::Face)
            && let Some(v) = num(&self.stepover, "Maximale Zustellung", Tab::Passes)?
        {
            if !(v > 0.0 && v <= tool.diameter) {
                return Err((Tab::Passes, format!("Maximale Zustellung: zwischen 0 und dem Werkzeugdurchmesser {} mm", t(tool.diameter))));
            }
            p.insert("stepover".into(), json!((v / tool.diameter).clamp(0.01, 1.0)));
        }
        // 9.2: Adaptives 2D: Optimale Last (mm), Toleranz, Richtung, Rohteilkonturen.
        if self.kind == OpKind::Adaptive2D {
            if let Some(v) = num(&self.stepover, "Optimale Last", Tab::Passes)? {
                if !(v > 0.0 && v <= tool.diameter) {
                    return Err((Tab::Passes, format!("Optimale Last: zwischen 0 und dem Werkzeugdurchmesser {} mm", t(tool.diameter))));
                }
                p.insert("stepover".into(), json!(v));
            }
            let tol = num(&self.tolerance, "Toleranz", Tab::Passes)?.unwrap_or(0.02);
            if !(tol > 0.0) {
                return Err((Tab::Passes, "Toleranz: muss größer als 0 sein".into()));
            }
            p.insert("tolerance".into(), json!(tol));
            p.insert("climb".into(), json!(self.climb));
            p.insert("stock_contours".into(), json!(self.stock_contours));
            p.insert("order_by_depth".into(), json!(self.order_by_depth));
        }
        if matches!(self.kind, OpKind::Pocket | OpKind::Adaptive2D) {
            p.insert("open_sides".into(), json!(self.open_sides && !(self.kind == OpKind::Adaptive2D && self.stock_contours)));
        }
        if matches!(self.kind, OpKind::Contour | OpKind::Chamfer) {
            p.insert("side".into(), json!(SIDE_KEYS[self.side.min(2)]));
            p.insert("climb".into(), json!(self.climb));
        }
        // 10: Kreisförmig: Zustellung (mm), Richtung. Gravieren: Richtung.
        if self.kind == OpKind::Circular {
            if let Some(v) = positive(num(&self.stepover, "Maximale Zustellung", Tab::Passes)?, "Maximale Zustellung", Tab::Passes)? {
                if v > tool.diameter {
                    return Err((Tab::Passes, format!("Maximale Zustellung: höchstens der Werkzeugdurchmesser {} mm", t(tool.diameter))));
                }
                p.insert("stepover".into(), json!(v));
            }
            p.insert("climb".into(), json!(self.climb));
        }
        if self.kind == OpKind::Engrave {
            p.insert("climb".into(), json!(self.climb));
        }
        if self.kind == OpKind::Contour {
            p.insert("skip_narrow".into(), json!(self.skip_narrow));
        }
        if self.kind == OpKind::Contour && self.tabs {
            let g = Tab::Geometry;
            let width = positive(num(&self.tab_width, "Haltestegbreite", g)?, "Haltestegbreite", g)?.ok_or((g, "Haltestegbreite fehlt".to_string()))?;
            let height = positive(num(&self.tab_height, "Haltesteghöhe", g)?, "Haltesteghöhe", g)?.ok_or((g, "Haltesteghöhe fehlt".to_string()))?;
            let shape = if self.tab_shape == 1 { "triangular" } else { "rectangular" };
            if self.tab_mode == 1 {
                // Stufe B: „An Punkten“.
                if self.tab_points.is_empty() {
                    return Err((g, "Haltestege „An Punkten“: mindestens einen Punkt auf der Kontur setzen".into()));
                }
                p.insert("tabs".into(), json!({"width": width, "height": height, "spacing": 100.0, "shape": shape, "points": self.tab_points}));
            } else {
                let spacing = positive(num(&self.tab_spacing, "Haltestegabstand", g)?, "Haltestegabstand", g)?.ok_or((g, "Haltestegabstand fehlt".to_string()))?;
                p.insert("tabs".into(), json!({"width": width, "height": height, "spacing": spacing, "shape": shape}));
            }
        }
        match self.kind {
            OpKind::Face => {
                let v = num(&self.overrun, "Durchgangsverlängerung", Tab::Passes)?.unwrap_or(2.0);
                if !(0.0..=100.0).contains(&v) {
                    return Err((Tab::Passes, "Durchgangsverlängerung: 0 bis 100 mm".into()));
                }
                p.insert("overrun".into(), json!(v));
            }
            OpKind::Chamfer => {
                let w = positive(num(&self.chamfer_width, "Fasenbreite", Tab::Passes)?, "Fasenbreite", Tab::Passes)?.ok_or((Tab::Passes, "Fasenbreite fehlt".to_string()))?;
                p.insert("width".into(), json!(w));
                p.insert("tip_offset".into(), json!(num(&self.tip_offset, "Spitzenversatz", Tab::Passes)?.unwrap_or(0.5)));
            }
            OpKind::Deburr => {
                let w = positive(num(&self.chamfer_width, "Fasenbreite", Tab::Passes)?, "Fasenbreite", Tab::Passes)?.ok_or((Tab::Passes, "Fasenbreite fehlt".to_string()))?;
                p.insert("width".into(), json!(w));
                p.insert("tip_offset".into(), json!(num(&self.tip_offset, "Spitzenabstand", Tab::Passes)?.unwrap_or(0.5)));
                let a = num(&self.deburr_angle, "Kleinster Knick", Tab::Passes)?.unwrap_or(30.0);
                if !(5.0..=175.0).contains(&a) {
                    return Err((Tab::Passes, "Kleinster Knick: 5 bis 175°".into()));
                }
                p.insert("min_angle".into(), json!(a));
                p.insert("climb".into(), json!(self.climb));
                let tol = num(&self.tolerance, "Toleranz", Tab::Passes)?.unwrap_or(0.01);
                if !(0.001..=0.1).contains(&tol) {
                    return Err((Tab::Passes, "Toleranz: 0,001 bis 0,1 mm".into()));
                }
                p.insert("tolerance".into(), json!(tol));
            }
            OpKind::Bore => {
                if let Some(v) = positive(num(&self.pitch, "Steigung", Tab::Passes)?, "Steigung", Tab::Passes)? {
                    p.insert("pitch".into(), json!(v));
                }
            }
            OpKind::Drill => {
                p.insert("cycle".into(), json!(CYCLE_KEYS[self.cycle.min(2)]));
                if self.cycle != 0
                    && let Some(v) = positive(num(&self.peck, "Zustelltiefe", Tab::Passes)?, "Zustelltiefe", Tab::Passes)?
                {
                    p.insert("peck".into(), json!(v));
                }
                if self.cycle == 1 {
                    p.insert("chip_back".into(), json!(num(&self.chip_back, "Rückzug beim Spanbrechen", Tab::Passes)?.unwrap_or(0.1)));
                }
                p.insert("tip_through".into(), json!(self.tip_through));
                if self.tip_through {
                    p.insert("breakthrough".into(), json!(num(&self.breakthrough, "Durchbruchtiefe", Tab::Heights)?.unwrap_or(0.0)));
                }
            }
            _ => {}
        }
        // 7: 3D-Werte.
        if self.kind.is_3d() {
            let so = positive(num(&self.stepover, "Zustellung", Tab::Passes)?, "Zustellung", Tab::Passes)?;
            if let Some(v) = so.filter(|_| !matches!(self.kind, OpKind::Pencil | OpKind::Project | OpKind::Trace)) {
                if v > tool.diameter && !matches!(self.kind, OpKind::Contour3D | OpKind::Ramp) {
                    return Err((Tab::Passes, format!("Zustellung: höchstens der Werkzeugdurchmesser {} mm", t(tool.diameter))));
                }
                p.insert("stepover".into(), json!(v));
            }
            let tol = positive(num(&self.tolerance, "Toleranz", Tab::Passes)?, "Toleranz", Tab::Passes)?.unwrap_or(0.01);
            p.insert("tolerance".into(), json!(tol));
            let (r, a) = if self.leave {
                (num(&self.stock_radial, "Radiales Rohteil-Aufmaß", Tab::Passes)?.unwrap_or(0.0), num(&self.stock_axial, "Axiales Rohteil-Aufmaß", Tab::Passes)?.unwrap_or(0.0))
            } else {
                (0.0, 0.0)
            };
            if r < 0.0 || a < 0.0 {
                return Err((Tab::Passes, "Aufmaß darf nicht negativ sein".into()));
            }
            match self.kind {
                OpKind::Contour3D | OpKind::Spiral | OpKind::Radial => {
                    p.insert("stock_to_leave".into(), json!(r));
                    if self.kind == OpKind::Contour3D {
                        let a = num(&self.min_slope, "Kontaktwinkel", Tab::Passes)?.unwrap_or(0.0);
                        if !(0.0..=89.0).contains(&a) {
                            return Err((Tab::Passes, "Kontaktwinkel: 0 bis 89°".into()));
                        }
                        p.insert("min_slope".into(), json!(a));
                        p.insert("climb".into(), json!(self.climb));
                    } else if let Some(rad) = positive(num(&self.radius, "Radius", Tab::Geometry)?, "Radius", Tab::Geometry)? {
                        p.insert("radius".into(), json!(rad));
                    }
                }
                OpKind::Scallop | OpKind::Pencil | OpKind::SteepShallow | OpKind::Corner => {
                    p.insert("stock_to_leave".into(), json!(r));
                    if self.kind == OpKind::Corner {
                        // 17 Teil 4: Ecken – Referenzwerkzeug (aus dem Standard: beim OK ins Teil).
                        let n = self.ref_tool.ok_or((Tab::Passes, "Referenzwerkzeug: das größere Werkzeug wählen, das vorher geschlichtet hat.".to_string()))?;
                        if n >= crate::manufacture_panel::STANDARD_PICK {
                            p.insert("ref_tool".into(), json!(n - crate::manufacture_panel::STANDARD_PICK));
                            p.insert("ref_standard_tool".into(), json!(true));
                        } else {
                            p.insert("ref_tool".into(), json!(n));
                        }
                        let rm = num(&self.rest_min, "Rest ab", Tab::Passes)?.unwrap_or(0.05);
                        if !(0.0..=5.0).contains(&rm) {
                            return Err((Tab::Passes, "Rest ab: 0 bis 5 mm".into()));
                        }
                        p.insert("rest_min".into(), json!(rm));
                    }
                    if matches!(self.kind, OpKind::SteepShallow | OpKind::Corner) {
                        // 17 Teil 4: Grenzwinkel zwischen steil und flach.
                        let a = num(&self.min_slope, "Grenzwinkel", Tab::Passes)?.unwrap_or(45.0);
                        if !(5.0..=85.0).contains(&a) {
                            return Err((Tab::Passes, "Grenzwinkel: 5 bis 85°".into()));
                        }
                        p.insert("min_slope".into(), json!(a));
                        p.insert("climb".into(), json!(self.climb));
                        if let Some(sd) = num(&self.steep_stepdown, "Zustellung steil", Tab::Passes)? {
                            if !(sd > 0.0 && sd <= 100.0) {
                                return Err((Tab::Passes, "Zustellung steil: größer als 0 bis 100 mm".into()));
                            }
                            p.insert("steep_stepdown".into(), json!(sd));
                        }
                        p.insert("shallow".into(), json!(if self.shallow_parallel { "parallel" } else { "scallop" }));
                        p.insert("avoid_flat".into(), json!(self.avoid_flat));
                    } else if self.kind == OpKind::Scallop {
                        p.insert("climb".into(), json!(self.climb));
                    } else {
                        let a = num(&self.crease, "Knickwinkel", Tab::Passes)?.unwrap_or(20.0);
                        if !(1.0..=120.0).contains(&a) {
                            return Err((Tab::Passes, "Knickwinkel: 1 bis 120°".into()));
                        }
                        p.insert("crease".into(), json!(a));
                        let n = self.pencil_passes.trim().parse::<u32>().ok().filter(|n| (1..=20).contains(n)).ok_or((Tab::Passes, "Durchgänge je Seite: ganze Zahl 1 bis 20".to_string()))?;
                        p.insert("pencil_passes".into(), json!(n));
                        if n > 1 {
                            let v = positive(num(&self.stepover, "Seitliche Zustellung", Tab::Passes)?, "Seitliche Zustellung", Tab::Passes)?.unwrap_or(0.1 * tool.diameter);
                            if v > tool.diameter {
                                return Err((Tab::Passes, format!("Seitliche Zustellung: höchstens der Werkzeugdurchmesser {} mm", t(tool.diameter))));
                            }
                            p.insert("stepover".into(), json!(v));
                        }
                    }
                }
                OpKind::Project => {
                    let a = num(&self.axial, "Axialer Versatz", Tab::Passes)?.unwrap_or(0.0);
                    if !(-20.0..=20.0).contains(&a) {
                        return Err((Tab::Passes, "Axialer Versatz: −20 bis 20 mm".into()));
                    }
                    p.insert("axial_offset".into(), json!(a));
                    p.insert("climb".into(), json!(self.climb));
                }
                // 23: Projektion, Materialeinfahrt, Morph-Spirale, Morph, Leitkurven, Blend, Geodätisch.
                k if k.guided().is_some() => {
                    p.insert("climb".into(), json!(self.climb));
                    p.insert("both_ways".into(), json!(self.both_ways));
                    if k == OpKind::Trace {
                        let a = num(&self.axial, "Axialer Versatz", Tab::Passes)?.unwrap_or(0.0);
                        if !(-50.0..=50.0).contains(&a) {
                            return Err((Tab::Passes, "Axialer Versatz: −50 bis 50 mm".into()));
                        }
                        p.insert("axial_offset".into(), json!(a));
                        if let Some(v) = positive(num(&self.stepdown, "Tiefe je Durchgang", Tab::Passes)?, "Tiefe je Durchgang", Tab::Passes)? {
                            p.insert("stepdown".into(), json!(v));
                        }
                    } else {
                        p.insert("stock_to_leave".into(), json!(r));
                    }
                    if k == OpKind::Ramp {
                        let a = num(&self.min_slope, "Kontaktwinkel", Tab::Passes)?.unwrap_or(30.0);
                        if !(0.0..=89.0).contains(&a) {
                            return Err((Tab::Passes, "Kontaktwinkel: 0 bis 89°".into()));
                        }
                        p.insert("min_slope".into(), json!(a));
                    } else if k != OpKind::Trace {
                        let v = num(&self.overlap, "Überlauf", Tab::Passes)?.unwrap_or(0.0);
                        if !(0.0..=100.0).contains(&v) {
                            return Err((Tab::Passes, "Überlauf: 0 bis 100 mm".into()));
                        }
                        p.insert("overlap".into(), json!(v));
                    }
                    if k == OpKind::Flow {
                        p.insert("across".into(), json!(self.across));
                    }
                    if k == OpKind::Geodesic
                        && let Some(v) = positive(num(&self.distance, "Entfernung", Tab::Passes)?, "Entfernung", Tab::Passes)?
                    {
                        p.insert("distance".into(), json!(v));
                    }
                }
                OpKind::Horizontal => {
                    p.insert("stock_radial".into(), json!(r));
                    p.insert("stock_axial".into(), json!(a));
                    let n = self.passes.trim().parse::<u32>().ok().filter(|n| (1..=50).contains(n)).ok_or((Tab::Passes, "Anzahl Durchgänge: ganze Zahl 1 bis 50".to_string()))?;
                    p.insert("passes".into(), json!(n));
                    if n > 1 {
                        let st = positive(num(&self.pass_step, "Tiefenzustellung", Tab::Passes)?, "Tiefenzustellung", Tab::Passes)?.unwrap_or(0.5);
                        p.insert("pass_step".into(), json!(st));
                    }
                }
                OpKind::Parallel3D => {
                    p.insert("stock_to_leave".into(), json!(r));
                    p.insert("angle".into(), json!(num(&self.angle, "Bahnwinkel", Tab::Passes)?.unwrap_or(0.0)));
                    p.insert("both_ways".into(), json!(self.both_ways));
                    p.insert("skip_flat".into(), json!(self.skip_flat));
                    // 17 Teil 2: die Begrenzung steht jetzt in `limits`.
                    p.insert("silhouette".into(), json!(false));
                }
                _ => {
                    p.insert("stock_radial".into(), json!(r));
                    p.insert("stock_axial".into(), json!(a));
                }
            }
            if matches!(self.kind, OpKind::Adaptive3D | OpKind::Pocket3D) {
                p.insert("climb".into(), json!(self.climb));
            }
            if self.kind == OpKind::Adaptive3D
                && let Some(v) = positive(num(&self.fine_stepdown, "Feine Tiefenzustellung", Tab::Passes)?, "Feine Tiefenzustellung", Tab::Passes)?
            {
                p.insert("fine_stepdown".into(), json!(v));
            }
        }
        if matches!(self.kind, OpKind::Pocket | OpKind::Adaptive2D | OpKind::Contour | OpKind::Chamfer | OpKind::Slot | OpKind::Adaptive3D | OpKind::Pocket3D | OpKind::Circular | OpKind::Engrave)
            && let Some(v) = num(&self.ramp_angle, "Rampenwinkel", Tab::Linking)?
        {
            p.insert("ramp_angle".into(), json!(v));
        }
        // 17 Teil 2: Reiter „Verbindung“ (alle außer Bohren) und 3D-Einschränkungen.
        if self.kind != OpKind::Drill {
            p.insert("linking".into(), self.link.value(self.kind)?);
        }
        if crate::manufacture_link::supports_boundary(self.kind)
            && let Some(v) = self.lim.value(self.kind)?
        {
            p.insert("limits".into(), v);
        }
        Ok((self.kind.command(), Value::Object(p)))
    }
}

fn side_index(s: cam::Side) -> usize {
    match s {
        cam::Side::Outside => 0,
        cam::Side::Inside => 1,
        cam::Side::On => 2,
    }
}

fn cycle_key(c: cam::toolpath::DrillCycle) -> &'static str {
    match c {
        cam::toolpath::DrillCycle::Simple => "simple",
        cam::toolpath::DrillCycle::ChipBreak => "chip_break",
        cam::toolpath::DrillCycle::Deep => "deep",
    }
}

/// Without a setup for a model yet, the clicked body becomes the model as in Fusion (stock =
/// body, origin top left front), so picks have work coordinates.
pub(crate) fn ensure_setup(app: &mut SolveApp, body: &str) -> Result<cam::Setup, String> {
    let placed = app.session.cam.as_ref().is_some_and(|c| c.program.setup.model_body.is_some());
    if !placed {
        app.run("cam.setup", json!({"body": body, "stock": {"mode": "relative_box", "offset_mode": "none"}, "origin": {"mode": "stock_box_point", "point": [0, 0, 2]}}))?;
    }
    app.session.cam.as_ref().map(|c| c.program.setup.clone()).ok_or_else(|| "Kein Setup".to_string())
}

/// Take a click on the model while the selection field waits (called with `&mut` before
/// drawing): an edge for chains, the wall or rim of a hole for holes.
pub fn take_selection(app: &mut SolveApp, d: &mut OpDialog) {
    // 17 Teil 2: 3D – Bearbeitungsgrenze (Ketten) und Flächen meiden.
    if d.lim.picking || d.lim.avoid_picking {
        match crate::manufacture_link::take_pick(app, &mut d.lim) {
            Some(Ok(n)) => {
                d.note = Some(n);
                d.error = None;
            }
            Some(Err(e)) => d.error = Some(e),
            None => {}
        }
        return;
    }
    // Stufe B: Haltesteg-Punkte – jeder Klick auf eine Kante oder Fläche setzt einen Punkt (XY).
    if d.tab_picking && d.kind == OpKind::Contour {
        let picked = app.session.selection.iter().any(|s| matches!(s, solidcraft_engine::Sel::Edge { .. } | solidcraft_engine::Sel::Face { .. }));
        // Die Auswahl einer Kante merkt sich nur ihre Mitte – die echte Klickstelle steht im
        // Hover-Treffer des 3D-Fensters.
        let hit = if !picked {
            None
        } else {
            match &app.viewport.hover {
                Some(crate::viewport::Hit::Edge { point, .. } | crate::viewport::Hit::Face { point, .. }) => Some(*point),
                _ => app.session.selection.iter().find_map(|s| match s {
                    solidcraft_engine::Sel::Edge { point, .. } | solidcraft_engine::Sel::Face { point, .. } => Some(*point),
                    _ => None,
                }),
            }
        };
        if let Some(p) = hit {
            app.session.selection.clear();
            if let Some(st) = app.session.cam.as_ref() {
                let q = st.program.setup.to_work([p.x, p.y, p.z]);
                d.tab_points.push([q[0], q[1]]);
                d.error = None;
            }
        }
        return;
    }
    if !d.picking {
        return;
    }
    match picks(d.kind) {
        Picks::Nothing => {}
        Picks::Chains => take_chain(app, d),
        Picks::Holes => take_hole(app, d),
        Picks::Edges => take_edge3d(app, d),
        Picks::Surface => take_face3d(app, d),
    }
}

/// 17 Teil 4: Entgraten – eine angeklickte Kante (ihre Punkte im Raum, Werkstück-Koordinaten);
/// ein zweiter Klick auf dieselbe nimmt sie wieder heraus.
fn take_edge3d(app: &mut SolveApp, d: &mut OpDialog) {
    let Some((body, index)) = app.session.selection.iter().find_map(|s| match s {
        solidcraft_engine::Sel::Edge { body, index, .. } => Some((body.clone(), *index)),
        _ => None,
    }) else {
        if app.session.selection.iter().any(|s| matches!(s, solidcraft_engine::Sel::Face { .. })) {
            app.session.selection.clear();
            d.note = Some(format!("{}: bitte Kanten anklicken (keine Flächen).", d.kind.label()));
        }
        return;
    };
    app.session.selection.clear();
    let su = match ensure_setup(app, &body) {
        Ok(s) => s,
        Err(e) => {
            d.error = Some(e);
            return;
        }
    };
    let pts: Option<Vec<[f64; 3]>> = app.session.world_state().ok().and_then(|w| {
        let mesh = w.body(&body)?.mesh();
        let e = mesh.edges.get(index)?;
        Some(e.iter().map(|p| su.to_work([p.x, p.y, p.z])).collect())
    });
    let Some(pts) = pts.filter(|p| p.len() >= 2) else {
        d.error = Some("Diese Kante wurde nicht gefunden.".into());
        return;
    };
    let same = |a: &Vec<[f64; 3]>| a.len() == pts.len() && a.iter().zip(&pts).all(|(x, y)| (0..3).all(|k| (x[k] - y[k]).abs() < 1e-6));
    if let Some(i) = d.edges3d.iter().position(same) {
        d.edges3d.remove(i);
        d.note = Some(format!("Kante herausgenommen ({} gewählt).", d.edges3d.len()));
        return;
    }
    d.all_edges = false;
    d.edges3d.push(pts);
    d.error = None;
    d.note = Some(format!("Kante übernommen ({} gewählt). Weitere Kanten anklicken; nochmal anklicken nimmt sie heraus.", d.edges3d.len()));
}

/// 23: Leitkurven – die angeklickte Fläche (Nummer wie bei „Flächen meiden“).
fn take_face3d(app: &mut SolveApp, d: &mut OpDialog) {
    let Some((body, index)) = app.session.selection.iter().find_map(|s| match s {
        solidcraft_engine::Sel::Face { body, index, .. } => Some((body.clone(), *index as u32)),
        _ => None,
    }) else {
        if app.session.selection.iter().any(|s| matches!(s, solidcraft_engine::Sel::Edge { .. })) {
            app.session.selection.clear();
            d.note = Some("Leitkurven: bitte eine Fläche anklicken (keine Kante).".into());
        }
        return;
    };
    app.session.selection.clear();
    match ensure_setup(app, &body) {
        Ok(su) if su.model_body.as_deref().is_some_and(|m| m != body) => d.error = Some("Diese Fläche gehört nicht zum Modell des Setups.".into()),
        Ok(_) => {
            d.face3d = Some(index);
            d.error = None;
            d.note = Some("Fläche übernommen. Eine andere anklicken ersetzt sie.".into());
        }
        Err(e) => d.error = Some(e),
    }
}

fn take_chain(app: &mut SolveApp, d: &mut OpDialog) {
    // 9.2: Taschen / Flächenkontur: eine Fläche anklicken.
    // 21 (B1): eine Kante in diesem Modus wird einfach als Kette genommen (wie Fusion, ohne
    // erst umzuschalten).
    let edge_only = !app.session.selection.iter().any(|s| matches!(s, solidcraft_engine::Sel::Face { .. }))
        && app.session.selection.iter().any(|s| matches!(s, solidcraft_engine::Sel::Edge { .. }));
    if d.pick_mode != PickMode::Chain && d.kind != OpKind::Slot && !edge_only {
        take_face(app, d);
        return;
    }
    let Some((body, index)) = app.session.selection.iter().find_map(|s| match s {
        solidcraft_engine::Sel::Edge { body, index, .. } => Some((body.clone(), *index)),
        _ => None,
    }) else {
        return;
    };
    app.session.selection.clear();
    let su = match ensure_setup(app, &body) {
        Ok(s) => s,
        Err(e) => {
            d.error = Some(e);
            return;
        }
    };
    let origin = su.origin_world;
    let picked = app.session.world_state().map_err(|e| e.to_string()).and_then(|w| {
        let mesh = w.body(&body).ok_or("Körper nicht gefunden")?.mesh();
        let edges = oriented_edges(&su, mesh.edges.iter().map(|e| e.iter().map(|p| [p.x, p.y, p.z]).collect()).collect());
        cam::pick::contour_from_edge(&edges, index, origin)
    });
    let c = match picked {
        Ok(c) => c,
        Err(e) => {
            d.error = Some(e);
            return;
        }
    };
    if d.chains.iter().any(|x| x.shape == c.shape && (x.z - c.z).abs() < 1e-6) {
        d.note = Some("Diese Kette ist schon ausgewählt (mit × entfernen).".into());
        return;
    }
    if d.kind == OpKind::Slot {
        let cam::Shape::Slot { width, .. } = c.shape else {
            d.error = Some(format!("Das ist ein(e) {}, keine Nut (Langloch). Dafür 2D-Tasche nehmen.", c.shape.label()));
            return;
        };
        // Eine Nut ist eine Kette: die neue ersetzt die alte.
        d.chains.clear();
        d.error = None;
        let tool_d = tool_of(app, d.tool).map(|tl| tl.diameter);
        d.note = Some(match tool_d {
            Some(td) if (td - width).abs() > 0.01 => {
                format!("Nut {} mm breit, Werkzeug Ø{}: die Nut wird so breit wie das Werkzeug. Passenden Fräser wählen oder 2D-Tasche nehmen.", t(width), t(td))
            }
            _ => format!("Nut {} mm breit bei Z {} übernommen.", t(width), t(c.z)),
        });
        d.chains.push(Chain { shape: c.shape, z: c.z, from: PickMode::Chain });
        return;
    }
    // 2D-Kontur und 2D-Fase: wie Fusions Pfeil an der Kette. 21 (Analyse A2/R1): am Modell
    // nachsehen, auf welcher Seite das Teil steht – ein Zapfen ist außen wie die Außenkante.
    let by_model = app.session.cam.as_ref().and_then(|cs| cs.model.clone()).and_then(|m| cam::open_sides::material_inside(&c.shape, c.z, &m));
    if matches!(d.kind, OpKind::Contour | OpKind::Chamfer)
        && d.chains.is_empty()
        && let Some(inside) = by_model
    {
        d.side = if inside { 0 } else { 1 };
    } else if matches!(d.kind, OpKind::Contour | OpKind::Chamfer)
        && d.chains.is_empty()
        && let (Some(e), Some((lo, hi))) = (crate::manufacture_setup::extent(app, &body), c.shape.bounds())
    {
        let e = e.oriented(su.orientation);
        let (mlo, mhi) = ([e.min[0] - origin[0], e.min[1] - origin[1]], [e.max[0] - origin[0], e.max[1] - origin[1]]);
        let outer = (lo[0] - mlo[0]).abs() < 0.05 && (lo[1] - mlo[1]).abs() < 0.05 && (hi[0] - mhi[0]).abs() < 0.05 && (hi[1] - mhi[1]).abs() < 0.05;
        d.side = if outer { 0 } else { 1 };
    }
    let top = su.levels().model_top;
    d.note = Some(if d.kind == OpKind::Chamfer {
        format!("{} ({} Kanten) bei Z {} übernommen – dort sitzt die Fase.", c.shape.label(), c.edges, t(c.z))
    } else if (c.z - top).abs() < 0.01 {
        format!(
            "{} ({} Kanten) liegt oben am Modell. Für ganz durch: Reiter Höhen → Endhöhe „Von Modellunterkante“, Versatz −0,5.",
            c.shape.label(),
            c.edges
        )
    } else {
        format!("{} ({} Kanten) bei Z {} übernommen.", c.shape.label(), c.edges, t(c.z))
    });
    d.error = None;
    d.chains.push(Chain { shape: c.shape, z: c.z, from: PickMode::Chain });
}

/// 9.2: Fusion „Taschen“ (Taschenboden → Rand und Inseln) und „Flächenkontur“ (Fläche → Umriss).
fn take_face(app: &mut SolveApp, d: &mut OpDialog) {
    let Some((body, index)) = app.session.selection.iter().find_map(|s| match s {
        solidcraft_engine::Sel::Face { body, index, .. } => Some((body.clone(), *index)),
        _ => None,
    }) else {
        // Eine Kante in diesem Modus: Hinweis statt nichts.
        if app.session.selection.iter().any(|s| matches!(s, solidcraft_engine::Sel::Edge { .. })) {
            app.session.selection.clear();
            d.note = Some(format!("Auswahl „{}“: bitte eine Fläche anklicken (für Kanten den Knopf „Geschlossene Kette“ wählen).", d.pick_mode.label()));
        }
        return;
    };
    app.session.selection.clear();
    let su = match ensure_setup(app, &body) {
        Ok(s) => s,
        Err(e) => {
            d.error = Some(e);
            return;
        }
    };
    let origin = su.origin_world;
    let picked = app.session.world_state().map_err(|e| e.to_string()).and_then(|w| {
        let mesh = w.body(&body).ok_or("Körper nicht gefunden")?.mesh();
        let edges = oriented_edges(&su, mesh.edges.iter().map(|e| e.iter().map(|p| [p.x, p.y, p.z]).collect()).collect());
        cam::pick::face_contours(&edges, &mesh.edge_faces, index as u32, origin)
    });
    let mut loops = match picked {
        Ok(l) if !l.is_empty() => l,
        Ok(_) => {
            d.error = Some("Zu dieser Fläche wurde keine Kontur gefunden.".into());
            return;
        }
        Err(e) => {
            d.error = Some(e);
            return;
        }
    };
    let mode = d.pick_mode;
    // 21 (Analyse A5): ein innerer Rand der Fläche ist nur dann eine Insel, wenn das Teil darin
    // höher steht (Zapfen). Löcher und tiefere Taschen im Boden sind keine Inseln – darüber
    // standen sonst Säulen. Wo es das Modell nicht sagt, bleibt es eine Insel (sicher).
    let mut holes = 0;
    if let Some(m) = app.session.cam.as_ref().and_then(|cs| cs.model.clone()) {
        let first = loops.remove(0);
        let before = loops.len();
        loops.retain(|l| cam::open_sides::material_inside(&l.shape, l.z, &m) != Some(false));
        holes = before - loops.len();
        loops.insert(0, first);
    }
    let islands = loops.len() - 1;
    // Flächenkontur: nur der äußere Umriss. Taschen: Rand und Inseln (21: auch die 2D-Tasche
    // lässt Inseln stehen, Analyse A3).
    if mode == PickMode::Face || !matches!(d.kind, OpKind::Adaptive2D | OpKind::Pocket) {
        loops.truncate(1);
    }
    let z = loops[0].z;
    let mut added = 0;
    for c in loops {
        if d.chains.iter().any(|x| x.shape == c.shape && (x.z - c.z).abs() < 1e-6) {
            continue;
        }
        d.chains.push(Chain { shape: c.shape, z: c.z, from: mode });
        added += 1;
    }
    d.error = None;
    d.note = Some(match (mode, added) {
        (_, 0) => "Diese Fläche ist schon ausgewählt (mit × entfernen).".into(),
        (PickMode::Pocket, _) if islands > 0 && !matches!(d.kind, OpKind::Adaptive2D | OpKind::Pocket) => format!(
            "Tasche bei Z {} übernommen. Sie hat {islands} Insel(n) – die bleiben hier nicht stehen, dafür 2D-Tasche oder Adaptives 2D-Schruppen nehmen.",
            t(z)
        ),
        (PickMode::Pocket, _) if islands > 0 => format!("Tasche bei Z {} mit {islands} Insel(n) übernommen – die Inseln bleiben stehen.{}", t(z), holes_note(holes)),
        (PickMode::Pocket, _) if holes > 0 => format!("Tasche bei Z {} übernommen.{}", t(z), holes_note(holes)),
        (PickMode::Pocket, _) => format!("Tasche bei Z {} übernommen (Boden = Endhöhe „Ausgewählte Kontur(en)“).", t(z)),
        // A3: Flächenkontur nimmt nur den Außenrand – was innen steht (Zapfen) oder fehlt
        // (Löcher), wird nicht berücksichtigt. JAK hat so am 26.11. einen Zapfen weggefräst.
        (PickMode::Face, _) if islands > 0 => format!(
            "Achtung: Umriss der Fläche bei Z {} übernommen – nur der Außenrand. Die Fläche hat {islands} innere(n) Rand/Ränder \
             (Zapfen oder Löcher). Was innen steht, wird mitgefräst! Zapfen stehen lassen: „Geschlossene Kette“ wählen und \
             Außenkante + Zapfenkante anklicken.",
            t(z)
        ),
        _ => format!("Umriss der Fläche bei Z {} übernommen.", t(z)),
    });
}

fn take_hole(app: &mut SolveApp, d: &mut OpDialog) {
    // Wie Fusion „Lochflächen“: die Innenwand anklicken; der Rand (Kante) geht auch.
    let Some((body, face_point, edge)) = app.session.selection.iter().find_map(|s| match s {
        solidcraft_engine::Sel::Face { body, point, .. } => Some((body.clone(), Some([point.x, point.y, point.z]), None)),
        solidcraft_engine::Sel::Edge { body, index, .. } => Some((body.clone(), None, Some(*index))),
        _ => None,
    }) else {
        return;
    };
    app.session.selection.clear();
    let su = match ensure_setup(app, &body) {
        Ok(s) => s,
        Err(e) => {
            d.error = Some(e);
            return;
        }
    };
    let o = su.origin_world;
    let world = face_point.or_else(|| {
        let w = app.session.world_state().ok()?;
        let mesh = w.body(&body)?.mesh();
        let e = mesh.edges.get(edge?)?;
        let p = e.get(e.len() / 2)?;
        Some([p.x, p.y, p.z])
    });
    let Some(world) = world else { return };
    let _ = o;
    let at = su.to_work(world);
    let all = match model_holes(app) {
        Ok(h) => h,
        Err(e) => {
            d.error = Some(e);
            return;
        }
    };
    let Some(hit) = all.iter().find(|h| h.touches(at)).copied() else {
        d.error = Some("Hier ist kein Loch. Bitte die Innenwand oder den runden Rand einer Bohrung anklicken.".into());
        return;
    };
    let same = |a: &Hole, b: &Hole| (a.center[0] - b.center[0]).abs() < 0.01 && (a.center[1] - b.center[1]).abs() < 0.01;
    if matches!(d.kind, OpKind::Bore | OpKind::Circular | OpKind::Thread) && d.holes.first().is_some_and(|f| !f.same_diameter(&hit)) {
        d.error = Some(format!(
            "{}: dieser Kreis hat Ø{}, die anderen Ø{}. Für andere Durchmesser eine zweite Bearbeitung anlegen.",
            d.kind.label(),
            t(hit.diameter),
            t(d.holes[0].diameter)
        ));
        return;
    }
    let mut new: Vec<Hole> = if d.same_diameter { all.iter().filter(|h| h.same_diameter(&hit)).copied().collect() } else { vec![hit] };
    new.retain(|h| !d.holes.iter().any(|x| same(x, h)));
    d.error = None;
    if new.is_empty() {
        d.note = Some("Dieses Loch ist schon ausgewählt (mit × entfernen).".into());
        return;
    }
    let through = (hit.bottom - su.levels().model_bottom).abs() < 0.01;
    // 10: Kreisförmig/Gewinde: Loch oder Zapfen? Beim ersten Kreis am Modell nachsehen.
    if d.holes.is_empty() && matches!(d.kind, OpKind::Circular | OpKind::Thread) {
        // Das CAM-Modell (feines Netz in Werkstück-Koordinaten) auf den Stand bringen.
        solidcraft_engine::cmd::manufacture::refresh_model(&mut app.session);
        let boss = is_boss(app, &hit);
        if d.kind == OpKind::Circular {
            d.boss = boss;
            if boss && d.outer.trim().is_empty() {
                // Rohteil-Ø: bis zur nächsten Rohteilkante, höchstens Zapfen + 2 × 20 mm.
                let s = &su.stock;
                let edge = [hit.center[0] - s.min[0], s.max[0] - hit.center[0], hit.center[1] - s.min[1], s.max[1] - hit.center[1]].into_iter().fold(f64::INFINITY, f64::min);
                d.outer = t((2.0 * edge).max(hit.diameter + 2.0).min(hit.diameter + 40.0));
            }
        } else {
            d.internal = !boss;
            // Gewindegröße raten: innen aus dem Kernloch, außen aus dem Bolzen-Ø.
            let guess = THREADS.iter().position(|x| if boss { (x.1 - hit.diameter).abs() <= 0.3 } else { (x.3 - hit.diameter).abs() <= 0.3 });
            if let Some(i) = guess {
                d.thread_size = i + 1;
                d.thread_dia = t(THREADS[i].1);
                d.pitch = t(THREADS[i].2);
            }
            // Den größten Gewindefräser, der noch passt (innen: unter dem Kernloch).
            let dia = if boss { f64::INFINITY } else { ui_kit::parse_number(d.thread_dia.trim()).unwrap_or(hit.diameter) - 2.0 * cam::ops::mill2d::thread_height(ui_kit::parse_number(d.pitch.trim()).unwrap_or(1.0), true) - 0.3 };
            let best = app.session.cam.as_ref().and_then(|c| {
                c.tools.tools.iter().filter(|tl| tl.kind == cam::ToolKind::ThreadMill && tl.diameter < dia).max_by(|a, b| a.diameter.total_cmp(&b.diameter)).map(|tl| tl.number)
            });
            if let Some(n) = best
                && d.tool != Some(n)
            {
                d.tool = Some(n);
                d.retool(app);
            }
        }
    }
    // Beim ersten Loch: einen Bohrer mit genau diesem Durchmesser vorschlagen, wenn es einen gibt.
    let mut picked_tool = String::new();
    if d.kind == OpKind::Drill && d.holes.is_empty() && tool_of(app, d.tool).is_none_or(|tl| (tl.diameter - hit.diameter).abs() > 0.01) {
        let fit = app.session.cam.as_ref().and_then(|c| c.tools.tools.iter().find(|tl| tl.kind == cam::ToolKind::Drill && (tl.diameter - hit.diameter).abs() <= 0.01).map(|tl| tl.number));
        if let Some(n) = fit {
            d.tool = Some(n);
            d.retool(app);
            picked_tool = format!(" Passender Bohrer T{n} gewählt (Reiter Werkzeug).");
        } else if let Some((pick, tl)) = nearest_drill_pick(app, hit.diameter) {
            // 17/21: keiner genau gleich im Teil – den nächstkleineren (bis 0,5 mm) vorschlagen;
            // 22: auch aus dem Standard (Durchgangsbohrer), dann kommt er beim OK ins Teil.
            d.tool = Some(pick);
            d.retool(app);
            if (tl.diameter - hit.diameter).abs() <= 0.01 {
                picked_tool = format!(" Passender Bohrer T{} Ø{} aus dem Standard gewählt – kommt beim OK in die Werkzeugliste des Teils.", tl.number, t(tl.diameter));
            } else {
            picked_tool = format!(
                " Kein Bohrer Ø{} in der Bibliothek – nächstkleinerer T{} Ø{} gewählt. Für genau Ø{}: danach Kreisförmig oder Bohrfräsen.",
                t(hit.diameter),
                tl.number,
                t(tl.diameter),
                t(hit.diameter)
            );
            }
        } else {
            // 21 (B5): keiner passt – nicht größer bohren, sagen, was geht.
            picked_tool = format!(
                " Kein passender Bohrer (Ø{} bis 0,5 mm kleiner) in der Bibliothek – dieses Loch besser mit Kreisförmig (Schaftfräser) machen oder einen Bohrer Ø{} anlegen.",
                t(hit.diameter),
                t(hit.diameter)
            );
        }
    }
    let what = match d.kind {
        OpKind::Circular if d.boss => format!(" – Zapfen (außen), Rohteil-Ø {} mm (Reiter Geometrie)", d.outer.trim()),
        OpKind::Circular => " – Loch (innen)".to_string(),
        OpKind::Thread => format!(" – {}gewinde {}", if d.internal { "Innen" } else { "Außen" }, THREAD_NAMES.get(d.thread_size).filter(|_| d.thread_size > 0).copied().unwrap_or("(Größe im Reiter Durchgänge)")),
        _ => String::new(),
    };
    let picked_tool = format!("{picked_tool}{what}");
    d.note = Some(format!(
        "{} {} Ø{} übernommen, Lochboden Z {}{}.{picked_tool}",
        new.len(),
        if new.len() == 1 { "Loch" } else { "Löcher" },
        t(hit.diameter),
        t(hit.bottom),
        match (through, d.kind) {
            (true, OpKind::Drill) => " (durchgehend – „Bohrspitze durchbohren“ ist an)",
            (true, OpKind::Bore | OpKind::Circular) => " (durchgehend – Endhöhe 0,5 mm unter dem Loch, damit es sauber durch ist)",
            _ => "",
        }
    ));
    d.holes.extend(new);
    hole_heights(d, through);
}

/// 21 (Analyse B3/B4/R3): Höhen wie Fusion an den Löchern: Obere Höhe = Lochoberkante (vorher
/// Rohteiloberkante – ein Gewinde lief 11 mm in der Luft), durchgehende Löcher ganz durch
/// (Bohren: Spitze durch; Bohrfräsen/Kreisförmig: 0,5 mm tiefer). Nur wenn die Zeilen noch auf
/// der Vorgabe stehen – was JAK eingestellt hat, bleibt.
fn hole_heights(d: &mut OpDialog, through: bool) {
    let (Some(top), Some(bottom)) = (d.holes.iter().map(|h| h.top).reduce(f64::max), d.holes.iter().map(|h| h.bottom).reduce(f64::min)) else {
        return;
    };
    let zero = |s: &str| ui_kit::parse_number(s.trim().trim_end_matches("mm").trim()).is_some_and(|v| v.abs() < 1e-9);
    let ti = Which::ALL.iter().position(|w| *w == Which::Top).unwrap_or(3);
    let bi = Which::ALL.iter().position(|w| *w == Which::Bottom).unwrap_or(4);
    let top_row = &d.heights[ti];
    let auto_top = (top_row.from == cam::HeightFrom::StockTop && zero(&top_row.offset)) || (top_row.from == cam::HeightFrom::Contour && d.auto_top);
    if auto_top && !d.boss {
        d.heights[ti] = HeightRow { from: cam::HeightFrom::Contour, offset: t(top - bottom) };
        d.auto_top = true;
    }
    if through {
        match d.kind {
            OpKind::Drill => d.tip_through = true,
            OpKind::Bore | OpKind::Circular if !d.boss && d.heights[bi].from == cam::HeightFrom::Contour && zero(&d.heights[bi].offset) => {
                d.heights[bi].offset = t(-0.5);
            }
            _ => {}
        }
    }
}

// ---------- drawing ----------

/// A tab head: own small icon (not Fusion's), the open one underlined. Name as hover text.
fn tab_head(ui: &mut egui::Ui, open: bool, tab: Tab, kind: OpKind) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(34.0, 28.0), egui::Sense::click());
    let r = r.on_hover_text(tab.label(kind));
    let p = ui.painter();
    if open || r.hovered() {
        p.rect_filled(rect, 3.0, ui.visuals().widgets.hovered.weak_bg_fill.gamma_multiply(if open { 1.0 } else { 0.5 }));
    }
    if open {
        p.line_segment([rect.left_bottom() + vec2(2.0, -1.0), rect.right_bottom() + vec2(-2.0, -1.0)], Stroke::new(2.0, Color32::from_rgb(40, 130, 255)));
    }
    let c = rect.center() + vec2(0.0, -1.0);
    let blue = Color32::from_rgb(40, 130, 255);
    let dark = Color32::from_rgb(52, 70, 91);
    match tab {
        Tab::Tool => {
            // Schaftfräser: Schaft, Schneiden schräg.
            p.rect_filled(egui::Rect::from_min_max(c + vec2(-3.0, -9.0), c + vec2(3.0, -2.0)), 1.0, Color32::from_rgb(142, 159, 175));
            p.rect_filled(egui::Rect::from_min_max(c + vec2(-3.0, -2.0), c + vec2(3.0, 9.0)), 1.0, blue);
            for k in 0..3 {
                let y = -0.5 + 3.2 * k as f32;
                p.line_segment([c + vec2(-3.0, y + 2.0), c + vec2(3.0, y)], Stroke::new(1.0, Color32::WHITE));
            }
        }
        Tab::Geometry if matches!(kind, OpKind::Drill | OpKind::Bore | OpKind::Circular | OpKind::Thread) => {
            // Lochfläche: Kreis mit Mittelkreuz.
            p.circle_stroke(c, 7.0, Stroke::new(1.8, blue));
            p.line_segment([c + vec2(-3.0, 0.0), c + vec2(3.0, 0.0)], Stroke::new(1.0, dark));
            p.line_segment([c + vec2(0.0, -3.0), c + vec2(0.0, 3.0)], Stroke::new(1.0, dark));
            p.circle_filled(c + vec2(7.0, 0.0), 2.2, Color32::from_rgb(235, 150, 40));
        }
        Tab::Geometry => {
            // Geschlossene Kette: Kontur mit Pfeil.
            let pts = vec![c + vec2(-8.0, -5.0), c + vec2(5.0, -7.0), c + vec2(8.0, 2.0), c + vec2(1.0, 8.0), c + vec2(-7.0, 5.0), c + vec2(-8.0, -5.0)];
            p.add(egui::Shape::line(pts, Stroke::new(1.8, blue)));
            p.circle_filled(c + vec2(-8.0, -5.0), 2.2, Color32::from_rgb(235, 150, 40));
        }
        Tab::Heights => {
            // Höhen: farbige Ebenen übereinander.
            for (k, col) in HEIGHT_COLORS.iter().enumerate() {
                let y = -7.5 + 5.0 * k as f32;
                p.line_segment([c + vec2(-9.0, y), c + vec2(9.0, y)], Stroke::new(2.0, *col));
            }
        }
        Tab::Passes if kind == OpKind::Drill => {
            // Zyklus: Bohrer fährt stufenweise ein (Treppe nach unten mit kleinem Rückzug).
            let pts = vec![
                c + vec2(-6.0, -9.0),
                c + vec2(-6.0, -3.0),
                c + vec2(-2.0, -5.0),
                c + vec2(-2.0, 2.0),
                c + vec2(2.0, 0.0),
                c + vec2(2.0, 8.0),
            ];
            p.add(egui::Shape::line(pts, Stroke::new(1.6, blue)));
            p.line_segment([c + vec2(6.0, 8.0), c + vec2(6.0, -9.0)], Stroke::new(1.2, dark));
        }
        Tab::Passes => {
            // Durchgänge: Zickzack-Bahn.
            let pts: Vec<Pos2> = (0..6).map(|k| c + vec2(-8.0 + 3.2 * k as f32, if k % 2 == 0 { -6.0 } else { 6.0 })).collect();
            p.add(egui::Shape::line(pts, Stroke::new(1.6, blue)));
        }
        Tab::Linking => {
            // Verbindung: Rampe nach unten, Bogen zur Bahn.
            p.line_segment([c + vec2(-9.0, -7.0), c + vec2(0.0, 4.0)], Stroke::new(1.6, Color32::from_rgb(235, 200, 40)));
            let arc: Vec<Pos2> = (0..=8)
                .map(|k| {
                    let a = std::f32::consts::PI * (1.0 - k as f32 / 8.0) / 2.0;
                    c + vec2(8.0 * (1.0 - a.cos()), 4.0 + 4.0 * (1.0 - a.sin()) - 4.0)
                })
                .collect();
            p.add(egui::Shape::line(arc, Stroke::new(1.6, dark)));
        }
    }
    r.clicked()
}

/// Colours of the heights, top down: Sicherheitshöhe, Rückzugshöhe, Vorschubhöhe, Obere Höhe,
/// Endhöhe.
pub(crate) const HEIGHT_COLORS: [Color32; 5] = [
    Color32::from_rgb(60, 170, 90),
    Color32::from_rgb(60, 150, 230),
    Color32::from_rgb(170, 110, 220),
    Color32::from_rgb(235, 175, 40),
    Color32::from_rgb(215, 70, 60),
];

fn num_row(ui: &mut egui::Ui, label: &str, value: &mut String, unit: &str) -> bool {
    let shown = ui.scope(|ui| {
        ui_kit::row(ui, label, |ui| {
            ui.horizontal(|ui| {
                // Platz für die Einheit („mm/min“ wurde abgeschnitten).
                let w = (ui.available_width() - 14.0 - 8.0 * unit.chars().count() as f32).max(40.0);
                let r = ui.add(egui::TextEdit::singleline(value).desired_width(w));
                ui.weak(unit);
                r.changed()
            })
            .inner
        })
    });
    // 9.4 (Punkt 16): Erklär-Bild beim Drüberfahren über Zustellungen und Aufmaße.
    if let Some((pic, text)) = crate::manufacture_hint::field_hint(label) {
        hint_on(ui, shown.response.rect, label, text, pic);
    }
    shown.inner
}

/// 9.4: Erklär-Fenster mit Text und Skizze, solange die Maus über `rect` (eine Feldzeile im
/// Dialog) steht – nach kurzer Pause, links neben dem Dialog über dem 3D-Fenster. Eigenes Fenster
/// statt egui-Tooltip: die Zeile hat schon den Tooltip ihrer Beschriftung, der würde gewinnen.
fn hint_on(ui: &mut egui::Ui, rect: egui::Rect, label: &str, text: &str, pic: crate::manufacture_hint::FieldPic) {
    let id = egui::Id::unique(("cam_field_hint", label, rect.min.y as i32));
    let ctx = ui.ctx().clone();
    let now = ctx.input(|i| i.time);
    if !ui.rect_contains_pointer(rect) {
        ctx.data_mut(|d| d.remove::<f64>(id));
        return;
    }
    let since = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(id, || now));
    if now - since < 0.45 {
        ctx.request_repaint_after(std::time::Duration::from_millis(120));
        return;
    }
    let mut tip = egui::Tooltip::always_open(ctx.clone(), ui.layer_id(), id, rect);
    tip.popup = tip.popup.align(egui::RectAlign::LEFT_START);
    crate::ui_kit::Container::show_tooltip(id, tip, |ui| {
        ui.set_max_width(270.0);
        ui.label(egui::RichText::new(label).strong());
        ui.label(egui::RichText::new(text).weak());
        ui.add_space(4.0);
        crate::manufacture_hint::field_picture(ui, pic);
    });
}

fn later_row(ui: &mut egui::Ui, label: &str, value: &str) {
    ui_kit::row(ui, label, |ui| {
        ui.add_enabled(false, egui::Label::new(value)).on_disabled_hover_text("Kommt in einem späteren Solid-JAK-Update.");
    });
}

fn later_check(ui: &mut egui::Ui, label: &str, on: bool) {
    let mut v = on;
    ui_kit::row(ui, label, |ui| {
        ui.add_enabled(false, egui::Checkbox::without_text(&mut v)).on_disabled_hover_text("Kommt in einem späteren Solid-JAK-Update.");
    });
}

fn check_row(ui: &mut egui::Ui, label: &str, value: &mut bool) {
    ui_kit::row(ui, label, |ui| {
        ui.add(egui::Checkbox::without_text(value));
    });
}

/// The dialog. Returns `Some((command, params))` on OK, `Some(("", Null))` on Abbrechen/close,
/// `None` while open.
pub fn show(ctx: &egui::Context, app: &SolveApp, d: &mut OpDialog) -> Option<(&'static str, Value)> {
    let screen = crate::manufacture_panel::screen(app, ctx);
    let title = d.title();
    // Dasselbe Symbol wie im Menü (nicht jede Bearbeitung hat ein eigenes).
    let icon = solidcraft_engine::find_command(d.kind.command()).map_or("cam_setup", |c| c.icon);
    if !Tab::of(d.kind).contains(&d.tab) {
        d.tab = Tab::Tool;
    }
    let mut result = None;
    let (closed, action) = ui_kit::Window::new(egui::Id::unique("solidjak_op_dialog"), icon, &title)
        .cards(1.75)
        // 9.3 (Punkt 14): rechts angedockt wie Fusion – bündig am rechten Rand des 3D-Fensters.
        .anchor(egui::Align2::RIGHT_TOP, vec2(-(ctx.content_rect().right() - screen.right()).max(0.0) - 2.0, screen.top().max(150.0) + 2.0))
        .fields()
        .actions("OK", "Abbrechen", None)
        .show(ctx, true, |ui| {
            ui.horizontal(|ui| {
                for tab in Tab::of(d.kind) {
                    if tab_head(ui, d.tab == *tab, *tab, d.kind) {
                        d.tab = *tab;
                    }
                }
            });
            ui.label(egui::RichText::new(d.tab.label(d.kind)).strong());
            ui.separator();
            // 21 (Analyse B9/R5): immer gleich hoch – OK und Abbrechen bleiben an ihrem Platz,
            // nichts springt beim Anhaken, und lange Reiter (Höhen) laufen nicht über die
            // Leiste, sondern scrollen. Die Fehlermeldung steht mit im scrollenden Teil.
            let top = screen.top().max(150.0) + 2.0;
            let h = (crate::manufacture_panel::room_below(ctx, top) - 50.0).clamp(220.0, 820.0);
            crate::manufacture_panel::from_top(ui, ("cam_op", d.tab as u8)).min_scrolled_height(h).max_height(h).auto_shrink([false, false]).show(ui, |ui| {
                if let Some(e) = &d.error {
                    ui_kit::text(ui, e, ui_kit::Text::Error("cam_op_error"));
                }
                match d.tab {
                    Tab::Tool => tab_tool(ui, app, d),
                    Tab::Geometry => tab_geometry(ui, app, d),
                    Tab::Heights => tab_heights(ui, app, d),
                    Tab::Passes if d.kind == OpKind::Drill => tab_cycle(ui, d),
                    Tab::Passes => tab_passes(ui, app, d),
                    Tab::Linking => tab_linking(ui, d),
                }
            });
        });
    match action {
        ui_kit::Action::Ok => match d.params(app) {
            Ok(v) => result = Some(v),
            Err((tab, e)) => {
                d.tab = tab;
                d.error = Some(e);
            }
        },
        ui_kit::Action::Cancel => result = Some(("", Value::Null)),
        _ if closed => result = Some(("", Value::Null)),
        _ => {}
    }
    result
}

/// 30: das Häkchen „Nur Restmaterial“ und was es hier bewirkt.
fn rest_row(ui: &mut egui::Ui, app: &SolveApp, d: &mut OpDialog) {
    let before = biggest_before(app, d);
    if before.is_none() && !d.only_rest {
        return;
    }
    check_row(ui, "Nur Restmaterial", &mut d.only_rest);
    let small = tool_of(app, d.tool).map_or(f64::INFINITY, |t| t.diameter);
    let text = match before {
        None => "Davor ist keine Bearbeitung: hier wird alles gefräst.".to_owned(),
        Some((name, big)) if small < big - 1e-9 => format!("Fräst nur, was die Bearbeitungen davor stehen ließen (größter Fräser: Ø {} mm, „{name}“). Reste unter etwa 0,25 mm zählen nicht.", t(big)),
        Some((name, big)) => format!("Davor lief schon Ø {} mm („{name}“). Reste gibt es meist nur für einen kleineren Fräser.", t(big)),
    };
    ui_kit::text(ui, &text, ui_kit::Text::Hint("cam_op_rest_hint"));
}

fn tab_tool(ui: &mut egui::Ui, app: &SolveApp, d: &mut OpDialog) {
    ui_kit::section(ui, "cam_op_tool", "Werkzeug", true, |ui| {
        let tools = crate::manufacture_panel::tools_for(app, d.kind);
        if tools.is_empty() {
            ui_kit::text(ui, "Kein passendes Werkzeug in der Werkzeugbibliothek (VERWALTEN ▾ → Werkzeugbibliothek).", ui_kit::Text::Error("cam_op_no_tool"));
            return;
        }
        let mut at = d.tool.and_then(|n| tools.iter().position(|(t, _)| *t == n)).unwrap_or(0);
        let before = at;
        let names: Vec<&str> = tools.iter().map(|(_, l)| l.as_str()).collect();
        ui_kit::choice_row(ui, "Werkzeug", "cam_op_tool_pick", &mut at, &names);
        if at != before || d.tool.is_none() {
            d.tool = tools.get(at).map(|(n, _)| *n);
            d.retool(app);
        }
        if d.tool.is_some_and(|n| n >= crate::manufacture_panel::STANDARD_PICK) {
            ui_kit::text(
                ui,
                "⚠ Standardwerkzeug – nicht in „Meine Werkzeuge“. Hast du es wirklich? Beim OK kommt es in die Werkzeugliste dieses Teils.",
                ui_kit::Text::Error("cam_op_standard_tool"),
            );
        }
        if let Some(tl) = tool_of(app, d.tool) {
            let tip = if tl.tip_angle > 0.0 && tl.tip_angle < 180.0 { format!(" · Spitze {}°", t(tl.tip_angle)) } else { String::new() };
            ui_kit::text(
                ui,
                &format!("Ø {} mm · Schneidenlänge {} mm · {} Schneiden{tip}", t(tl.diameter), t(tl.flute_length), tl.flutes),
                ui_kit::Text::Hint("cam_op_tool_info"),
            );
        }
        if let Some((w, big)) = drill_mismatch(app, d) {
            ui_kit::text(ui, &format!("⚠ {w}"), if big { ui_kit::Text::Error("cam_op_drill_mismatch_tool") } else { ui_kit::Text::Note("cam_op_drill_mismatch_tool") });
        }
        if clears(d.kind) {
            rest_row(ui, app, d);
        }
        let mut c = d.coolant;
        ui_kit::choice_row(ui, "Kühlmittel", "cam_op_coolant", &mut c, &COOLANTS);
        d.coolant = c;
    });
    ui_kit::section(ui, "cam_op_feeds", "Vorschub und Drehzahl", true, |ui| {
        // 27: Material des Teils: der Vorschlag steht sofort in den Feldern.
        let was = d.material;
        ui_kit::choice_row(ui, "Material des Teils", "cam_op_material", &mut d.material, &crate::manufacture_setup::material_labels());
        if d.material != was {
            d.retool(app);
        }
        if let Some(tl) = tool_of(app, d.tool) {
            let mut names = vec!["Werkzeug (Standard)".to_string()];
            names.extend(tl.presets.iter().map(|p| p.name.clone()));
            if let Some(m) = d.material() {
                names.push(format!("Vorschlag für {}", m.label()));
                names.extend(d.own.iter().map(|o| own_label(d, o, m)));
            }
            let refs: Vec<&str> = names.iter().map(String::as_str).collect();
            let before = d.preset;
            ui_kit::choice_row(ui, "Vorlage", "cam_op_preset", &mut d.preset, &refs);
            if d.preset != before {
                d.remember = None;
                d.fill_from_tool(app);
            }
        }
        num_row(ui, "Spindeldrehzahl", &mut d.rpm, "U/min");
        if d.kind == OpKind::Drill {
            // Fusion „Bohren“: nur Eintauchvorschub (der Bohrer schneidet nur nach unten).
            num_row(ui, "Eintauchvorschub", &mut d.plunge, "mm/min");
        } else {
            num_row(ui, "Schnittvorschub", &mut d.feed, "mm/min");
            // 21 (C2): wie Fusion – Helix und Rampe hinein.
            if ramps(d.kind) {
                num_row(ui, "Rampenvorschub", &mut d.ramp, "mm/min");
            }
            num_row(ui, "Eintauchvorschub", &mut d.plunge, "mm/min");
            // 29.
            if adapts(d.kind) {
                check_row(ui, "Vorschub anpassen", &mut d.adapt_feed);
                let text = if matches!(d.kind, OpKind::Adaptive2D | OpKind::Adaptive3D) {
                    "In der Luft schneller, beim Schneiden nach der Last: wenig Material schneller, viel langsamer. Der Weg bleibt gleich."
                } else {
                    "Schneller nur dort, wo die Simulation kein Material sieht. Der Weg bleibt gleich."
                };
                ui_kit::text(ui, text, ui_kit::Text::Hint("cam_op_adapt_hint"));
            }
        }
        if let (Some(tl), Some(n), Some(f)) = (tool_of(app, d.tool), ui_kit::parse_number(d.rpm.trim()), ui_kit::parse_number(d.feed.trim())) {
            // 27: ein Gravierstichel schneidet nur mit der Spitze, nicht mit dem Schaft-Ø.
            let tip = d.suggestion(app).filter(|s| tl.kind == cam::ToolKind::Engraver && s.cutting.spindle_rpm > 0.0).map(|s| s.vc / s.cutting.spindle_rpm);
            let vc = tip.unwrap_or(std::f64::consts::PI * tl.diameter / 1000.0) * n;
            let fz = if n > 0.0 && tl.flutes > 0 { f / n / f64::from(tl.flutes) } else { 0.0 };
            later_row(ui, "Schnittgeschwindigkeit", &format!("{} m/min", t((vc * 10.0).round() / 10.0)));
            if d.kind != OpKind::Drill {
                later_row(ui, "Vorschub pro Zahn", &format!("{} mm", t(fz)));
            }
        }
        if let Some(s) = d.suggestion(app) {
            suggestion_text(ui, app, d, &s);
        }
        own_text(ui, app, d);
        if d.kind != OpKind::Drill {
            later_row(ui, "Einfahr-/Ausfahrvorschub", "= Schnittvorschub");
            if !ramps(d.kind) {
                later_row(ui, "Rampenvorschub", "= Eintauchvorschub");
            }
        }
    });
}

/// 27: was der Vorschlag fürs Material sagt, und eine Warnung, wenn die Felder weit darüber liegen.
fn suggestion_text(ui: &mut egui::Ui, app: &SolveApp, d: &OpDialog, s: &cam::material::Suggestion) {
    let Some(m) = d.material() else { return };
    let c = &s.cutting;
    let feed = if d.kind == OpKind::Drill { &d.plunge } else { &d.feed };
    let over = |text: &str, v: f64| v > 0.0 && ui_kit::parse_number(text.trim()).is_some_and(|x| x > 1.5 * v);
    if over(&d.rpm, c.spindle_rpm) || over(feed, c.feed) || (d.multiple_depths && d.kind != OpKind::Drill && over(&d.stepdown, c.stepdown)) {
        // 28: bei den eigenen Werten ist das so gewollt, dann reicht ein Hinweis.
        let wanted = d.takes_own(app).is_some() && !d.cut_changed();
        ui_kit::text(
            ui,
            &format!(
                "{}eutlich mehr als der Vorschlag für {}: {} U/min, {} mm/min, Zustellung {} mm.",
                if wanted { "D" } else { "⚠ D" },
                m.label(),
                t(c.spindle_rpm),
                t(c.feed),
                t(c.stepdown)
            ),
            if wanted { ui_kit::Text::Note("cam_op_over_suggestion") } else { ui_kit::Text::Error("cam_op_over_suggestion") },
        );
    }
    if !d.takes_suggestion(app) {
        return;
    }
    let depth = if c.stepdown > 0.0 && d.kind != OpKind::Drill { format!(" Zustellung {} mm steht im Reiter Durchgänge.", t(c.stepdown)) } else { String::new() };
    ui_kit::text(ui, &format!("Vorsichtige Startwerte. Vergleiche sie mit dem Datenblatt deines Werkzeugs.{depth}"), ui_kit::Text::Note("cam_op_suggestion"));
    for (i, n) in s.notes.iter().enumerate() {
        ui_kit::text(ui, n, ui_kit::Text::Hint(["cam_op_suggestion_a", "cam_op_suggestion_b", "cam_op_suggestion_c"][i.min(2)]));
    }
}

/// 28: wie eigene Werte in der Zeile „Vorlage“ heißen.
fn own_label(d: &OpDialog, own: &OwnValues, m: cam::Material) -> String {
    let day = if own.day.is_empty() { String::new() } else { format!(" ({})", own.day) };
    if d.same_kind(own) {
        format!("Deine Werte für {}{day}", m.label())
    } else {
        format!("Deine Werte aus {}{day}", kind_label(&own.operation))
    }
}

/// „2D-Kontur“ zu „cam.contour“.
fn kind_label(command: &str) -> &str {
    OpKind::ALL.iter().find(|k| k.command() == command).map_or(command, |k| k.label())
}

/// 28 (JAK): eigene Schnittwerte: woher die Zahlen kommen, merken und vergessen.
fn own_text(ui: &mut egui::Ui, app: &SolveApp, d: &mut OpDialog) {
    let Some(m) = d.material() else {
        if d.cut_changed() {
            ui_kit::text(ui, "Wähl oben das Material, dann kann Solid JAK deine Werte fürs nächste Mal merken.", ui_kit::Text::Hint("cam_op_own_material"));
        }
        return;
    };
    let mut forget = false;
    if let (Some(own), Some(tl)) = (d.takes_own(app).cloned(), tool_of(app, d.tool)) {
        if !d.same_kind(&own) {
            let text = format!("Aus {} übernommen: Drehzahl, Vorschübe und Kühlmittel. Die Zustellungen sind der Vorschlag für {}.", kind_label(&own.operation), m.label());
            ui_kit::text(ui, &text, ui_kit::Text::Note("cam_op_own_other"));
        }
        if own.longer_now(&tl) {
            let text = format!(
                "⚠ Das Werkzeug steht jetzt {} mm aus dem Halter, beim Merken waren es {} mm. Weiter heraus schwingt es leichter: Vorschub und Zustellung prüfen.",
                t(tl.stickout),
                t(own.stickout)
            );
            ui_kit::text(ui, &text, ui_kit::Text::Error("cam_op_own_longer"));
        }
        forget = ui_kit::button(ui, "Diese Werte vergessen", ui_kit::Button::Normal).clicked();
        if forget {
            match own_store::forget(own.material, &own.operation, &own.tool) {
                Ok(_) => {
                    // Die Zahlen in den Feldern bleiben stehen.
                    d.own = d.own_values(app);
                    d.preset = tl.presets.len() + 1;
                    d.remember = Some(false);
                }
                Err(e) => d.error = Some(e),
            }
        }
    }
    if forget {
        return;
    }
    let mut remember = d.remember.unwrap_or_else(|| d.cut_changed());
    let before = remember;
    ui_kit::checkbox(ui, "Für nächstes Mal merken", &mut remember);
    if remember != before {
        d.remember = Some(remember);
    }
    if remember {
        let text = format!("Nach dem OK gemerkt für {}, {} und dieses Werkzeug: Drehzahl, Vorschübe, Zustellungen und Kühlmittel.", m.label(), d.kind.label());
        ui_kit::text(ui, &text, ui_kit::Text::Hint("cam_op_own_remember"));
    }
}

/// 28: Schnittwerte als Zahlen: so ist „1.5“ dasselbe wie „1,50“.
#[derive(Clone, Debug, PartialEq)]
struct Cut {
    rpm: f64,
    feed: f64,
    plunge: f64,
    ramp: f64,
    stepdown: f64,
    stepover: f64,
    step: Option<f64>,
    coolant: usize,
}

impl Cut {
    fn of(v: &Values) -> Cut {
        // Auf so viele Stellen, wie die Felder zeigen.
        let n = |v: f64| ui_kit::parse_number(&t(v)).unwrap_or(v);
        Cut {
            rpm: n(v.spindle_rpm),
            feed: n(v.feed),
            plunge: n(v.plunge_feed),
            ramp: n(v.ramp_feed),
            stepdown: n(v.stepdown),
            stepover: n(v.stepover),
            step: v.step.map(n),
            coolant: match v.coolant {
                cam::Coolant::Off => 0,
                cam::Coolant::Flood => 1,
                cam::Coolant::Mist => 2,
            },
        }
    }

    fn values(&self) -> Values {
        Values {
            spindle_rpm: self.rpm,
            feed: self.feed,
            plunge_feed: self.plunge,
            ramp_feed: self.ramp,
            stepdown: self.stepdown,
            stepover: self.stepover,
            step: self.step,
            coolant: [cam::Coolant::Off, cam::Coolant::Flood, cam::Coolant::Mist][self.coolant.min(2)],
        }
    }
}

/// 28: wo die eigenen Werte liegen: auf der Platte; in den Tests nur im Speicher dieses Tests.
pub(crate) mod own_store {
    #[cfg(not(test))]
    pub use solidcraft_engine::cmd::own_values::{forget, library, put};

    #[cfg(test)]
    mod memory {
        use solidcraft_engine::cam::own_values::{OwnLibrary, OwnValues, ToolShape};
        use std::cell::RefCell;

        thread_local!(static KEPT: RefCell<OwnLibrary> = RefCell::default());

        pub fn library() -> OwnLibrary {
            KEPT.with(|k| k.borrow().clone())
        }

        pub fn put(new: OwnValues) -> Result<bool, String> {
            KEPT.with(|k| Ok(k.borrow_mut().put(new)))
        }

        pub fn forget(material: solidcraft_engine::cam::Material, operation: &str, tool: &ToolShape) -> Result<bool, String> {
            KEPT.with(|k| Ok(k.borrow_mut().remove(material, operation, tool)))
        }
    }
    #[cfg(test)]
    pub use memory::{forget, library, put};
}

/// The pick button of the selection field: blue while it waits.
fn pick_button(ui: &mut egui::Ui, d: &mut OpDialog, count: usize) {
    let label = d.selection_label();
    ui_kit::row(ui, label, |ui| {
        let fill = if d.picking { Color32::from_rgb(40, 130, 255) } else { ui.visuals().widgets.inactive.weak_bg_fill };
        let ink = if d.picking { Color32::WHITE } else { ui.visuals().text_color() };
        let text = if count == 0 { "↖ Auswählen".to_string() } else { format!("↖ {count} ausgewählt") };
        if ui.add(egui::Button::new(egui::RichText::new(text).color(ink)).fill(fill)).clicked() {
            d.picking = !d.picking;
            if d.picking {
                d.tab_picking = false;
            }
        }
    });
}

fn tab_geometry(ui: &mut egui::Ui, app: &SolveApp, d: &mut OpDialog) {
    match picks(d.kind) {
        Picks::Nothing if d.kind.is_3d() => {
            ui_kit::section(ui, "cam_op_geometry", "Geometrie", true, |ui| {
                let model = app.session.cam.as_ref().and_then(|c| c.program.setup.model_body.clone());
                ui_kit::row(ui, "Modell", |ui| match &model {
                    Some(b) => {
                        ui.label(format!("{b} (aus dem Setup)"));
                    }
                    None => {
                        ui.colored_label(Color32::from_rgb(220, 60, 60), "keins – erst im Setup das Modell wählen");
                    }
                });
                if matches!(d.kind, OpKind::Spiral | OpKind::Radial) {
                    later_row(ui, "Mittelpunkt", "Mitte des Modells");
                    num_row(ui, "Radius außen", &mut d.radius, "mm");
                    ui_kit::text(ui, "Leer = bis zur entferntesten Ecke des Modells.", ui_kit::Text::Hint("cam_op_radius_hint"));
                }
                if matches!(d.kind, OpKind::Adaptive3D | OpKind::Pocket3D) {
                    later_check(ui, "Restmaterialbearbeitung", false);
                }
                ui_kit::text(
                    ui,
                    match d.kind {
                        OpKind::Adaptive3D => "Schruppt das ganze Rohteil in Z-Ebenen um das Modell ab und lässt das Aufmaß stehen. Gleichmäßige Last, kein Vollschnitt; erst tief, dann an Schrägen in kleinen Stufen hoch.",
                        OpKind::Pocket3D => "Schruppt das ganze Rohteil in Z-Ebenen um das Modell ab und lässt das Aufmaß stehen.",
                        OpKind::Flat3D => "Findet die ebenen Flächen des Modells selbst und schlichtet jede auf ihrer Höhe.",
                        OpKind::Contour3D => "Fährt in Z-Ebenen um die steilen Wände des Modells, das Werkzeug berührt jede Wand auf ihrer Höhe.",
                        OpKind::Spiral => "Eine Spirale von der Mitte nach außen, das Werkzeug folgt der Fläche. Für runde, gewölbte Formen.",
                        OpKind::Radial => "Bahnen von der Mitte nach außen wie Speichen, das Werkzeug folgt der Fläche.",
                        OpKind::Scallop => "Ringe vom Rand des Rohteils nach innen, mit gleichem Abstand über die Fläche gemessen – an Schrägen in XY enger, damit die Rillen überall etwa gleich hoch bleiben. Steile Wände (über 80°) lässt sie aus: dafür 3D-Kontur.",
                        OpKind::Corner => "Nur dort, wo das größere Referenzwerkzeug Material stehen lässt (Innenecken, Kehlen, enge Stellen) – steil in Z-Ebenen, flach als Ringe oder parallel. Erst das Referenzwerkzeug schlichten lassen, dann Ecken mit dem kleineren.",
                        OpKind::SteepShallow => "Steile Bereiche (ab dem Grenzwinkel) in Z-Ebenen wie 3D-Kontur, flache mit HSC-Kontur-Ringen oder parallel – in einer Bearbeitung. Beide Bereiche überlappen um 3°.",
                        OpKind::Pencil => "Eine Bahn in jeder Innenecke und Kehle, die das Werkzeug an zwei Flächen zugleich berührt (Ecken kleiner als der Werkzeugradius). Zum Restputzen nach dem Schlichten.",
                        OpKind::Horizontal => "Findet die ebenen Flächen und räumt jede in Ringen wie eine Tasche, von innen nach außen; der letzte Ring läuft am Rand. Steht eine Fläche höher als ihre Umgebung, fährt das Werkzeug über ihren Rand hinaus.",
                        OpKind::Ramp => "Fährt an steilen Wänden in einem Zug schräg nach unten, statt Ebene für Ebene – ohne Ansatzstellen und fast ohne Abheben. Flache Stellen lässt es aus: dafür Parallel oder Morph.",
                        _ => "Fährt in parallelen Bahnen über das Modell, das Werkzeug folgt der Fläche. Mit Kugelfräser für gewölbte Flächen.",
                    },
                    ui_kit::Text::Hint("cam_op_3d_hint"),
                );
            });
            // 17 Teil 2: Bearbeitungsgrenze, Neigung, Flächen meiden.
            crate::manufacture_link::limits_ui(ui, &mut d.lim, d.kind);
        }
        Picks::Edges if d.kind != OpKind::Deburr => {
            ui_kit::section(ui, "cam_op_geometry", "Geometrie", true, |ui| {
                let n = d.edges3d.len();
                ui_kit::row(ui, "Kanten", |ui| {
                    let text = if n == 0 { "anklicken".to_string() } else { format!("{n} gewählt") };
                    if ui.selectable_label(d.picking, text).on_hover_text("Kanten am Modell anklicken").clicked() {
                        d.picking = !d.picking;
                        d.lim.picking = false;
                        d.lim.avoid_picking = false;
                    }
                    if n > 0 && ui.small_button("×").on_hover_text("Alle Kanten entfernen").clicked() {
                        d.edges3d.clear();
                        d.picking = true;
                    }
                });
                ui_kit::text(
                    ui,
                    match d.kind {
                        OpKind::Trace => "Kanten anklicken – die Werkzeugspitze fährt genau auf ihnen, auch schräg im Raum. Für Nuten und Gravuren entlang einer Kante (Kugelfräser oder Fasenfräser).",
                        OpKind::MorphedSpiral => "Den Umriss der Fläche anklicken: alle Kanten rundherum, bis der Rand geschlossen ist. Eine Spirale wächst von der Mitte aus und nimmt nach außen die Form des Umrisses an.",
                        OpKind::Morph => "Zwei Kanten anklicken, zum Beispiel die beiden Ränder eines Bogens. Die Bahnen laufen längs und gehen von der einen Form in die andere über. Jeder Rand darf aus mehreren Kanten bestehen, die aneinanderstoßen.",
                        OpKind::Blend => "Zwei Kanten anklicken. Die Bahnen laufen quer von der einen zur anderen – wie Morph, nur um 90° gedreht.",
                        _ => "Eine oder mehrere Kanten anklicken. Die Bahnen folgen ihnen mit gleichem Abstand, über die Fläche gemessen – auch an Schrägen bleibt der Abstand gleich.",
                    },
                    ui_kit::Text::Hint("cam_op_guided_hint"),
                );
                if let Some(n) = &d.note {
                    ui_kit::text(ui, n, ui_kit::Text::Note("cam_op_note"));
                }
            });
            crate::manufacture_link::limits_ui(ui, &mut d.lim, d.kind);
        }
        Picks::Surface => {
            ui_kit::section(ui, "cam_op_geometry", "Geometrie", true, |ui| {
                ui_kit::row(ui, "Fläche", |ui| {
                    let text = d.face3d.map_or_else(|| "anklicken".to_string(), |f| format!("Fläche {f}"));
                    if ui.selectable_label(d.picking, text).on_hover_text("Eine Fläche am Modell anklicken").clicked() {
                        d.picking = !d.picking;
                        d.lim.picking = false;
                        d.lim.avoid_picking = false;
                    }
                });
                let mut dir = usize::from(d.across);
                ui_kit::choice_row(ui, "Bahnen", "cam_op_flow_dir", &mut dir, &["Längs", "Quer"]);
                d.across = dir == 1;
                ui_kit::text(ui, "Eine Fläche mit vier Rändern anklicken, zum Beispiel einen Bogen. Die Bahnen folgen ihrer Form, längs oder quer.", ui_kit::Text::Hint("cam_op_guided_hint"));
                if let Some(n) = &d.note {
                    ui_kit::text(ui, n, ui_kit::Text::Note("cam_op_note"));
                }
            });
            crate::manufacture_link::limits_ui(ui, &mut d.lim, d.kind);
        }
        Picks::Edges => {
            ui_kit::section(ui, "cam_op_geometry", "Geometrie", true, |ui| {
                let mut all = d.all_edges;
                check_row(ui, "Alle scharfen Kanten", &mut all);
                if all != d.all_edges {
                    d.all_edges = all;
                    d.picking = !all;
                }
                if !d.all_edges {
                    let n = d.edges3d.len();
                    ui_kit::row(ui, "Kanten", |ui| {
                        let text = if n == 0 { "anklicken".to_string() } else { format!("{n} gewählt") };
                        if ui.selectable_label(d.picking, text).on_hover_text("Kanten am Modell anklicken").clicked() {
                            d.picking = !d.picking;
                        }
                        if n > 0 && ui.small_button("×").on_hover_text("Alle Kanten entfernen").clicked() {
                            d.edges3d.clear();
                            d.picking = true;
                        }
                    });
                }
                ui_kit::text(
                    ui,
                    if d.all_edges {
                        "Alle scharfen Kanten, an die der Fasenfräser von oben kommt (Knick ab „Kleinster Knick“). Innenecken, verdeckte und senkrechte Kanten lässt Entgraten von selbst aus."
                    } else {
                        "Kanten am Modell anklicken – auch schräge Kanten und Lochkanten. Nochmal anklicken nimmt eine Kante heraus. Kanten, die ineinander übergehen, fährt Entgraten in einem Zug."
                    },
                    ui_kit::Text::Hint("cam_op_deburr_hint"),
                );
            });
        }
        Picks::Nothing => {
            ui_kit::section(ui, "cam_op_geometry", "Geometrie", true, |ui| {
                later_check(ui, "Rohteilkonturen", false);
                if let Some(st) = app.session.cam.as_ref() {
                    let s = st.program.setup.stock.size();
                    ui_kit::text(
                        ui,
                        &format!("Ohne Rohteilkonturen plant Solid JAK wie Fusion das ganze Rohteil ({} × {} mm).", t(s[0]), t(s[1])),
                        ui_kit::Text::Hint("cam_op_face_hint"),
                    );
                } else {
                    ui_kit::text(ui, "Erst ein Setup anlegen (SETUP → Setup), dann ist das Rohteil bekannt.", ui_kit::Text::Error("cam_op_face_nosetup"));
                }
                later_row(ui, "Rohteilversatz", "0 mm");
            });
        }
        Picks::Chains => {
            ui_kit::section(ui, "cam_op_geometry", "Geometrie", true, |ui| {
                let n = d.chains.len();
                pick_button(ui, d, n);
                // 9.2: wie Fusion: unter der Liste die Auswahlart (Taschen, Kette, Flächenkontur).
                if d.kind != OpKind::Slot {
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        for (m, tip) in [
                            (PickMode::Pocket, "Taschen: Boden einer Tasche anklicken – Rand und Inseln werden erkannt"),
                            (PickMode::Chain, "Geschlossene Kette: eine Kante anklicken – die Kette wird verfolgt"),
                            (PickMode::Face, "Flächenkontur: eine waagerechte Fläche anklicken – ihr Umriss wird genommen"),
                        ] {
                            // 21 (B1): Kontur, Fase, Gravieren: „Taschen“ ergibt hier keinen Sinn.
                            if m == PickMode::Pocket && !matches!(d.kind, OpKind::Pocket | OpKind::Adaptive2D) {
                                continue;
                            }
                            if ui.selectable_label(d.pick_mode == m, m.label()).on_hover_text(tip).clicked() {
                                d.pick_mode = m;
                                d.picking = true;
                            }
                        }
                    });
                }
                let mut remove = None;
                // 9.2: eine Kette, die in einer anderen liegt, ist eine Insel (bleibt stehen).
                let inside = |c: &Chain| {
                    d.chains.iter().any(|o| {
                        !std::ptr::eq(o, c)
                            && match (o.shape.bounds(), c.shape.bounds()) {
                                (Some((olo, ohi)), Some((clo, chi))) => olo[0] <= clo[0] && olo[1] <= clo[1] && ohi[0] >= chi[0] && ohi[1] >= chi[1] && (ohi[0] - olo[0]) > (chi[0] - clo[0]),
                                _ => false,
                            }
                    })
                };
                for (i, c) in d.chains.iter().enumerate() {
                    let name = if matches!(d.kind, OpKind::Adaptive2D | OpKind::Pocket) && inside(c) { "Insel" } else { c.from.label() };
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.label(format!("{name} {}", i + 1)).on_hover_text(format!("{} · Z {}", c.shape.label(), t(c.z)));
                        if ui.small_button("×").on_hover_text("Kette entfernen").clicked() {
                            remove = Some(i);
                        }
                    });
                }
                if let Some(i) = remove {
                    d.chains.remove(i);
                    d.picking = true;
                }
                if d.picking {
                    let hint = match (d.kind, d.pick_mode) {
                        (OpKind::Slot, _) => "Kante der Nut am Modell anklicken (unten am Boden = Tiefe). Eine Nut pro Bearbeitung.",
                        (_, PickMode::Pocket) => "Boden einer Tasche am Modell anklicken. Rand und Inseln werden erkannt, der Boden ist die Tiefe.",
                        (_, PickMode::Face) => "Waagerechte Fläche am Modell anklicken – ihr Umriss wird die Kontur.",
                        (OpKind::Chamfer, _) => "Kante am Modell anklicken, an der die Fase sitzen soll (meist oben). Weitere Kanten = weitere Ketten.",
                        (OpKind::Adaptive2D | OpKind::Pocket, _) => "Kante am Modell anklicken (unten am Boden = Tiefe). Eine Kette in einer anderen ist eine Insel und bleibt stehen.",
                        _ => "Kante am Modell anklicken (unten am Boden = Tiefe). Weitere Kanten anklicken = weitere Ketten.",
                    };
                    ui_kit::text(ui, hint, ui_kit::Text::Hint("cam_op_pick_hint"));
                }
                if let Some(n) = &d.note {
                    // A3: Warnungen („Achtung …“) rot wie Fehler, damit man sie nicht übersieht.
                    let style = if n.starts_with("Achtung") { ui_kit::Text::Error("cam_op_note") } else { ui_kit::Text::Note("cam_op_note") };
                    ui_kit::text(ui, n, style);
                }
                if d.kind != OpKind::Slot {
                    later_check(ui, "Restmaterialbearbeitung", false);
                }
                if d.kind == OpKind::Pocket {
                    later_check(ui, "Rohteilkonturen", false);
                }
                // 19 (JAK 07.12.): nur den Boden anklicken, offene Seiten findet Solid JAK.
                if d.kind == OpKind::Pocket || (d.kind == OpKind::Adaptive2D && !d.stock_contours) {
                    check_row(ui, "Offene Seiten erkennen", &mut d.open_sides);
                    let t = if d.open_sides {
                        "Seiten ohne Wand daneben (z. B. ein Absatz am Rand) erkennt Solid JAK am Modell selbst: dort räumt der Fräser 1 mm über die Kante hinaus, an den Ecken bleibt nichts stehen. Wände bleiben Wände."
                    } else {
                        "Aus: geräumt wird nur innerhalb der angeklickten Fläche – an offenen Kanten bleibt ein Rand stehen."
                    };
                    ui_kit::text(ui, t, ui_kit::Text::Hint("cam_op_open_sides_hint"));
                }
                if d.kind == OpKind::Adaptive2D {
                    check_row(ui, "Rohteilkonturen", &mut d.stock_contours);
                    if d.stock_contours {
                        ui_kit::text(
                            ui,
                            "Geräumt wird das Rohteil außerhalb der Ketten – z. B. um einen Zapfen oder die Außenkontur herum. Die Ketten bleiben als Material stehen.",
                            ui_kit::Text::Hint("cam_op_stock_contours_hint"),
                        );
                    }
                }
            });
            if d.kind == OpKind::Contour {
                // Stufe B (JAK 28.11.): selbst entscheiden, ob zu enge Stellen ausgelassen werden.
                let spots = d.narrow_spots(app);
                if !spots.is_empty() {
                    ui_kit::text(
                        ui,
                        &format!(
                            "Achtung: {} Stelle(n) zu eng für den Fräser (rot im Modell markiert), z. B. bei X {} Y {} – etwa {} mm erreicht der Fräser dort nicht.",
                            spots.len(),
                            t((spots[0].at[0] * 10.0).round() / 10.0),
                            t((spots[0].at[1] * 10.0).round() / 10.0),
                            t((spots[0].size * 10.0).round() / 10.0)
                        ),
                        ui_kit::Text::Error("cam_op_narrow"),
                    );
                }
                check_row(ui, "Zu enge Stellen auslassen", &mut d.skip_narrow);
                ui_kit::text(
                    ui,
                    "An: wo der Fräser nicht hinpasst, bleibt Material stehen, der Rest wird gefräst (wie Fusion). Aus: solche Stellen sind ein Fehler – dann kleineren Fräser nehmen.",
                    ui_kit::Text::Hint("cam_op_narrow_hint"),
                );
                ui_kit::section(ui, "cam_op_tabs", "Haltestege", true, |ui| {
                    check_row(ui, "Haltestege", &mut d.tabs);
                    if d.tabs {
                        ui_kit::choice_row(ui, "Haltestegform", "cam_op_tab_shape", &mut d.tab_shape, &["Rechteckig", "Dreieckig"]);
                        num_row(ui, "Haltestegbreite", &mut d.tab_width, "mm");
                        num_row(ui, "Haltesteghöhe", &mut d.tab_height, "mm");
                        ui_kit::choice_row(ui, "Haltestegpositionierung", "cam_op_tab_mode", &mut d.tab_mode, &["Nach Abstand", "An Punkten"]);
                        if d.tab_mode == 0 {
                            d.tab_picking = false;
                            num_row(ui, "Haltestegabstand", &mut d.tab_spacing, "mm");
                            ui_kit::text(
                                ui,
                                "Die Stege bleiben unten stehen, damit das Teil im Rohteil hält. Höhe über der Endhöhe, Abstand = größter Abstand zwischen zwei Stegen entlang der Kontur. Dreieckig: der Fräser fährt schräg hoch und runter (schonender in Stahl).",
                                ui_kit::Text::Hint("cam_op_tabs_hint"),
                            );
                        } else {
                            // Stufe B (JAK 28.11.): wie Fusion „An Punkten“.
                            ui_kit::row(ui, "Haltestegpunkte", |ui| {
                                let on = d.tab_picking;
                                let fill = if on { Color32::from_rgb(40, 130, 255) } else { ui.visuals().widgets.inactive.weak_bg_fill };
                                let ink = if on { Color32::WHITE } else { ui.visuals().text_color() };
                                let n = d.tab_points.len();
                                let text = if n == 0 { "↖ Punkte setzen".to_string() } else { format!("↖ {n} gesetzt") };
                                if ui.add(egui::Button::new(egui::RichText::new(text).color(ink)).fill(fill)).clicked() {
                                    d.tab_picking = !on;
                                    if d.tab_picking {
                                        d.picking = false;
                                    }
                                }
                            });
                            let mut remove = None;
                            for (i, q) in d.tab_points.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.label(format!("Haltesteg {} · X {} Y {}", i + 1, t(q[0]), t(q[1])));
                                    if ui.small_button("×").on_hover_text("Diesen Haltesteg entfernen").clicked() {
                                        remove = Some(i);
                                    }
                                });
                            }
                            if let Some(i) = remove {
                                d.tab_points.remove(i);
                            }
                            if !d.tab_points.is_empty() && ui.small_button("Alle entfernen").clicked() {
                                d.tab_points.clear();
                            }
                            ui_kit::text(
                                ui,
                                "„Punkte setzen“ drücken, dann auf die Kontur am Modell klicken – jeder Klick ein Steg. Der Steg kommt an die nächste Stelle der Fräsbahn. Der Einfahrpunkt rückt von selbst in die größte Lücke. Fertig: Knopf noch mal drücken.",
                                ui_kit::Text::Hint("cam_op_tabs_points_hint"),
                            );
                        }
                    }
                });
            }
        }
        Picks::Holes => {
            ui_kit::section(ui, "cam_op_geometry", "Geometrie", true, |ui| {
                later_row(ui, "Lochmodus", "Ausgewählte Flächen");
                let n = d.holes.len();
                pick_button(ui, d, n);
                // 21 (Analyse B9): der Haken steht über der Liste – vorher rutschte er beim
                // ersten Loch nach unten, während man ihn anklicken wollte.
                let was = d.same_diameter;
                check_row(ui, "Gleichen Durchmesser wählen", &mut d.same_diameter);
                // 17: wie Fusion sofort – alle Löcher mit dem Ø der schon gewählten dazu.
                if d.same_diameter && !was && !d.holes.is_empty() {
                    if let Ok(all) = model_holes(app) {
                        let same = |a: &Hole, b: &Hole| (a.center[0] - b.center[0]).abs() < 0.01 && (a.center[1] - b.center[1]).abs() < 0.01;
                        let chosen = d.holes.clone();
                        let more: Vec<Hole> = all.iter().filter(|h| chosen.iter().any(|c| c.same_diameter(h)) && !chosen.iter().any(|c| same(c, h))).copied().collect();
                        if !more.is_empty() {
                            d.note = Some(format!("{} weitere {} mit gleichem Ø übernommen.", more.len(), if more.len() == 1 { "Bohrung" } else { "Bohrungen" }));
                            d.holes.extend(more);
                        }
                    }
                }
                let mut remove = None;
                for (i, h) in d.holes.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        let name = if (d.kind == OpKind::Circular && d.boss) || (d.kind == OpKind::Thread && !d.internal) { "Zapfen" } else { "Loch" };
                        ui.label(format!("{name} {} · Ø{}", i + 1, t(h.diameter)))
                            .on_hover_text(format!("X {} · Y {} · oben Z {} · Boden Z {}", t(h.center[0]), t(h.center[1]), t(h.top), t(h.bottom)));
                        if ui.small_button("×").on_hover_text("Loch entfernen").clicked() {
                            remove = Some(i);
                        }
                    });
                }
                if let Some(i) = remove {
                    d.holes.remove(i);
                    d.picking = true;
                }
                if !d.holes.is_empty() && ui.small_button("Alle entfernen").clicked() {
                    d.holes.clear();
                    d.picking = true;
                }
                if let Some((w, big)) = drill_mismatch(app, d) {
                    ui_kit::text(ui, &format!("⚠ {w}"), if big { ui_kit::Text::Error("cam_op_drill_mismatch") } else { ui_kit::Text::Note("cam_op_drill_mismatch") });
                }
                // 10: Kreisförmig: Loch oder Zapfen (beim ersten Kreis erkannt, umstellbar).
                if d.kind == OpKind::Circular {
                    let mut m = usize::from(d.boss);
                    ui_kit::choice_row(ui, "Art", "cam_op_circ_mode", &mut m, &["Loch (innen)", "Zapfen (außen)"]);
                    d.boss = m == 1;
                    if d.boss {
                        num_row(ui, "Rohteil-Ø", &mut d.outer, "mm");
                        ui_kit::text(ui, "Bis zu diesem Ø wird um den Zapfen geräumt (Helix auf dem äußersten Ring, nie senkrecht ins Volle). Was außerhalb steht, bleibt – dafür Planen oder Adaptiv.", ui_kit::Text::Hint("cam_op_outer_hint"));
                    }
                }
                if d.picking {
                    let hint = match d.kind {
                        OpKind::Circular | OpKind::Thread => "Runde Wand oder runden Rand eines Lochs oder Zapfens am Modell anklicken.",
                        _ => "Innenwand oder runden Rand einer Bohrung am Modell anklicken.",
                    };
                    ui_kit::text(ui, hint, ui_kit::Text::Hint("cam_op_pick_hint"));
                }
                if let Some(n) = &d.note {
                    ui_kit::text(ui, n, ui_kit::Text::Note("cam_op_note"));
                }
            });
            if d.kind == OpKind::Drill {
                ui_kit::section(ui, "cam_op_sort", "Sortierung", true, |ui| {
                    check_row(ui, "Reihenfolge optimieren", &mut d.optimize_order);
                    ui_kit::text(ui, "An: immer das nächste Loch zuerst (kurze Wege). Aus: in der Reihenfolge der Liste.", ui_kit::Text::Hint("cam_op_sort_hint"));
                });
            }
        }
    }
}

fn tab_heights(ui: &mut egui::Ui, app: &SolveApp, d: &mut OpDialog) {
    let resolved = d.resolved(app);
    let kind = d.kind;
    if kind == OpKind::Deburr {
        ui_kit::text(
            ui,
            "Entgraten folgt den Kanten im Raum: hier zählen nur Sicherheits- und Rückzugshöhe (dazwischen fährt der Fräser im Eilgang). Obere Höhe und Endhöhe nutzt Entgraten nicht.",
            ui_kit::Text::Hint("cam_op_deburr_heights"),
        );
    }
    if kind == OpKind::Trace {
        ui_kit::text(ui, "Projektion folgt den Kanten im Raum: hier zählen nur Sicherheits- und Rückzugshöhe.", ui_kit::Text::Hint("cam_op_deburr_heights"));
    }
    for (i, w) in Which::ALL.into_iter().enumerate() {
        // 13: die Vorschubhöhe hatte vorher einen zugeklappten Platzhalter unter „cam_op_h_feed“ –
        // eigene Kennung, damit sie aufgeklappt startet.
        let id = if w == Which::Feed { "cam_op_h_feed_height".to_string() } else { format!("cam_op_h_{}", w.key()) };
        ui_kit::section(ui, id.as_str(), w.label(), true, |ui| {
            if kind == OpKind::Chamfer && w == Which::Bottom {
                // Die Tiefe der Fase kommt aus Fasenbreite, Spitzenwinkel und Spitzenversatz.
                later_row(ui, "Von", "Obere Höhe");
                later_row(ui, "Versatz", &format!("−{} mm (aus Fasenbreite)", t(d.chamfer_depth(app))));
            } else {
                let choices = cam::HeightFrom::choices(w);
                let labels: Vec<&str> = choices.iter().map(|f| from_label(kind, *f)).collect();
                let mut at = choices.iter().position(|f| *f == d.heights[i].from).unwrap_or(0);
                ui_kit::choice_row(ui, "Von", &format!("cam_op_h_from_{}", w.key()), &mut at, &labels);
                d.heights[i].from = choices.get(at).copied().unwrap_or_default();
                num_row(ui, "Versatz", &mut d.heights[i].offset, "mm");
            }
            if let Ok(r) = &resolved {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(14.0, 8.0), egui::Sense::hover());
                    ui.painter().line_segment([rect.left_center(), rect.right_center()], Stroke::new(3.0, HEIGHT_COLORS[i]));
                    ui.weak(format!("= Z {} mm (Werkstück)", t(r.get(w))));
                });
            }
            // 9.4 (Punkt 16): Erklär-Bild zur Höhe, beim Drüberfahren über die Zeile „= Z …“ oder „Von“.
            ui.horizontal(|ui| {
                let r = ui.weak("ⓘ Was ist das?");
                let rect = r.rect;
                hint_on(ui, rect, w.label(), crate::manufacture_hint::height_hint(i as u8), crate::manufacture_hint::FieldPic::Height(i as u8));
            });
            if kind == OpKind::Drill && w == Which::Bottom {
                // Fusion: unter der Endhöhe „Bohrspitze durchbohren“ und „Durchbruchtiefe“ (prüfen).
                check_row(ui, "Bohrspitze durchbohren", &mut d.tip_through);
                if d.tip_through {
                    num_row(ui, "Durchbruchtiefe", &mut d.breakthrough, "mm");
                    if let Some(tl) = tool_of(app, d.tool) {
                        ui_kit::text(
                            ui,
                            &format!("Der Bohrer geht um die Spitzenlänge {} mm plus die Durchbruchtiefe tiefer, damit das Loch unten den vollen Durchmesser hat.", t(tl.point_length())),
                            ui_kit::Text::Hint("cam_op_tip_hint"),
                        );
                    }
                }
            }
        });
    }
    if let Err(e) = resolved {
        ui_kit::text(ui, &e, ui_kit::Text::Error("cam_op_heights_error"));
    }
}

fn tab_passes(ui: &mut egui::Ui, app: &SolveApp, d: &mut OpDialog) {
    if d.kind.is_3d() {
        tab_passes_3d(ui, app, d);
        return;
    }
    // 17 Teil 4: Entgraten.
    if d.kind == OpKind::Deburr {
        ui_kit::section(ui, "cam_op_passes", "Durchgänge", true, |ui| {
            num_row(ui, "Toleranz", &mut d.tolerance, "mm");
            num_row(ui, "Fasenbreite", &mut d.chamfer_width, "mm");
            num_row(ui, "Spitzenabstand", &mut d.tip_offset, "mm");
            ui_kit::text(ui, "Fasenbreite flach gemessen; Spitzenabstand: so weit geht die Spitze des Fasenfräsers unter die Fase, damit sie sauber wird.", ui_kit::Text::Hint("cam_op_deburr_width_hint"));
            num_row(ui, "Kleinster Knick", &mut d.deburr_angle, "°");
            ui_kit::text(ui, "Nur Kanten, an denen die beiden Flächen mindestens so stark abknicken (90° = rechtwinklige Kante). Kleiner Wert: auch flache Übergänge.", ui_kit::Text::Hint("cam_op_deburr_angle_hint"));
            let mut dir = if d.climb { 0 } else { 1 };
            ui_kit::choice_row(ui, "Richtung", "cam_op_dir", &mut dir, &["Gleichlauf", "Gegenlauf"]);
            d.climb = dir == 0;
        });
        return;
    }
    ui_kit::section(ui, "cam_op_passes", "Durchgänge", true, |ui| {
        later_row(ui, "Toleranz", "0,01 mm");
        match d.kind {
            OpKind::Adaptive2D => {
                num_row(ui, "Optimale Last", &mut d.stepover, "mm");
                if let (Some(tl), Some(v)) = (tool_of(app, d.tool), ui_kit::parse_number(d.stepover.trim())) {
                    ui_kit::text(
                        ui,
                        &format!("= {} % vom Werkzeugdurchmesser. So breit greift der Fräser seitlich höchstens ein – überall gleich, auch in Ecken.", t(100.0 * v / tl.diameter)),
                        ui_kit::Text::Hint("cam_op_stepover_pct"),
                    );
                }
                num_row(ui, "Toleranz", &mut d.tolerance, "mm");
            }
            OpKind::Pocket | OpKind::Face => {
                num_row(ui, "Maximale Zustellung", &mut d.stepover, "mm");
                if let (Some(tl), Some(v)) = (tool_of(app, d.tool), ui_kit::parse_number(d.stepover.trim())) {
                    ui_kit::text(ui, &format!("= {} % vom Werkzeugdurchmesser", t(100.0 * v / tl.diameter)), ui_kit::Text::Hint("cam_op_stepover_pct"));
                }
                if d.kind == OpKind::Face {
                    num_row(ui, "Durchgangsverlängerung", &mut d.overrun, "mm");
                    ui_kit::text(ui, "So weit fährt der Fräser über den Rohteilrand hinaus (zusätzlich zu seinem Radius).", ui_kit::Text::Hint("cam_op_overrun_hint"));
                    later_row(ui, "Durchgangsrichtung", "entlang X");
                } else {
                    later_check(ui, "Glätten", false);
                }
            }
            OpKind::Contour | OpKind::Chamfer => {
                if d.kind == OpKind::Chamfer {
                    num_row(ui, "Fasenbreite", &mut d.chamfer_width, "mm");
                    num_row(ui, "Spitzenversatz", &mut d.tip_offset, "mm");
                    ui_kit::text(ui, "Spitzenversatz: so weit geht die Spitze des Fasenfräsers unter die Fase, damit sie sauber wird.", ui_kit::Text::Hint("cam_op_tip_offset_hint"));
                    later_row(ui, "Fasenabstand", "–");
                }
                ui_kit::choice_row(ui, "Seite", "cam_op_side", &mut d.side, &SIDES);
                ui_kit::text(ui, "Fusion: Pfeil an der Kette bzw. Seitenkorrektur. Außen = Außenkante des Teils oder Zapfen, Innen = Tasche/Loch. Beim Anklicken stellt Solid JAK das nach dem Modell ein.", ui_kit::Text::Hint("cam_op_side_hint"));
                later_row(ui, "Kompensationsart", "In Computer");
                if d.kind == OpKind::Contour {
                    later_check(ui, "Schlichtdurchgänge", false);
                }
            }
            OpKind::Slot => {
                if let Some(tl) = tool_of(app, d.tool) {
                    ui_kit::text(ui, &format!("Die Nut wird mit dem vollen Werkzeug gefräst: {} mm breit.", t(tl.diameter)), ui_kit::Text::Hint("cam_op_slot_hint"));
                }
            }
            OpKind::Bore => {
                num_row(ui, "Steigung", &mut d.pitch, "mm/Umdr.");
                ui_kit::text(ui, "So tief geht der Fräser pro Umdrehung der Helix. Leer = Zustellung des Werkzeugs.", ui_kit::Text::Hint("cam_op_pitch_hint"));
            }
            // 10: Kreisförmig.
            OpKind::Circular => {
                num_row(ui, "Maximale Zustellung", &mut d.stepover, "mm");
                ui_kit::text(
                    ui,
                    if d.boss { "Abstand von Kreis zu Kreis, von außen nach innen bis zum Zapfen." } else { "Abstand von Kreis zu Kreis, von innen nach außen bis zum Fertigmaß." },
                    ui_kit::Text::Hint("cam_op_circ_hint"),
                );
            }
            // 10: Gewinde.
            OpKind::Thread => {
                let before = d.thread_size;
                ui_kit::choice_row(ui, "Gewindegröße", "cam_op_thread_size", &mut d.thread_size, &THREAD_NAMES);
                if d.thread_size != before && d.thread_size > 0 {
                    let (_, dia, pitch, _) = THREADS[d.thread_size - 1];
                    d.thread_dia = t(dia);
                    d.pitch = t(pitch);
                }
                if num_row(ui, "Nenndurchmesser", &mut d.thread_dia, "mm") | num_row(ui, "Steigung", &mut d.pitch, "mm") {
                    d.thread_size = 0;
                }
                let mut io = usize::from(!d.internal);
                ui_kit::choice_row(ui, "Gewindeart", "cam_op_thread_io", &mut io, &["Innengewinde", "Außengewinde"]);
                d.internal = io == 0;
                let mut hand = usize::from(!d.right_hand);
                ui_kit::choice_row(ui, "Gewinderichtung", "cam_op_thread_hand", &mut hand, &["Rechtsgewinde", "Linksgewinde"]);
                d.right_hand = hand == 0;
                num_row(ui, "Radiale Durchgänge", &mut d.passes, "");
                if let (Some(dia), Some(pitch)) = (ui_kit::parse_number(d.thread_dia.trim()), ui_kit::parse_number(d.pitch.trim())) {
                    let h = solidcraft_engine::cam::ops::mill2d::thread_height(pitch, d.internal);
                    let text = if d.internal {
                        format!("Kernloch Ø{} vorher bohren. Gewindetiefe {} mm. Die Gewindelänge kommt aus den Höhen (Obere Höhe bis Endhöhe).", t(dia - 2.0 * h), t(h))
                    } else {
                        format!("Bolzen Ø{} vorher drehen/fräsen. Gewindetiefe {} mm. Die Gewindelänge kommt aus den Höhen.", t(dia), t(h))
                    };
                    ui_kit::text(ui, &text, ui_kit::Text::Hint("cam_op_thread_hint"));
                }
            }
            OpKind::Engrave => {
                if let Some(tl) = tool_of(app, d.tool) {
                    let text = if tl.kind.pointed() {
                        "Die Spitze fährt genau auf der Kante. Je tiefer, desto breiter die Gravur (Spitzenwinkel). Tiefe im Reiter Höhen (Endhöhe)."
                    } else if tl.kind == cam::ToolKind::BallEndMill {
                        "Die Kugelspitze fährt genau auf der Kante. Tiefe im Reiter Höhen (Endhöhe)."
                    } else {
                        "Mit Schaftfräser wird die Gravur so breit wie das Werkzeug. Tiefe im Reiter Höhen (Endhöhe)."
                    };
                    ui_kit::text(ui, text, ui_kit::Text::Hint("cam_op_engrave_hint"));
                    if let (Some(cone), Ok(h)) = (tl.cone(), d.resolved(app))
                        && h.top > h.bottom
                    {
                        let mm = |v: f64| t((v * 100.0).round() / 100.0);
                        let depth = h.top - h.bottom;
                        ui_kit::text(ui, &format!("Jetzt {} mm tief, oben {} mm breit.", mm(depth), mm(2.0 * cone.radius_at(depth))), ui_kit::Text::Note("cam_op_engrave_width"));
                    }
                }
            }
            _ => {}
        }
        let mut dir = if d.climb { 0 } else { 1 };
        if matches!(d.kind, OpKind::Contour | OpKind::Chamfer | OpKind::Adaptive2D | OpKind::Circular | OpKind::Engrave) {
            ui_kit::choice_row(ui, "Richtung", "cam_op_dir", &mut dir, &["Gleichlauf", "Gegenlauf"]);
            d.climb = dir == 0;
        } else if d.kind == OpKind::Thread {
            ui_kit::text(ui, "Richtung: immer Gleichlauf (innen gegen den Uhrzeigersinn, außen im Uhrzeigersinn).", ui_kit::Text::Hint("cam_op_thread_dir"));
        } else if d.kind != OpKind::Face {
            later_row(ui, "Richtung", "Gleichlauf");
        }
    });
    if matches!(d.kind, OpKind::Face | OpKind::Pocket | OpKind::Adaptive2D | OpKind::Contour | OpKind::Slot | OpKind::Circular | OpKind::Engrave) {
        ui_kit::section(ui, "cam_op_depths", "Tiefenschnitte", true, |ui| {
            check_row(ui, "Tiefenschnitte", &mut d.multiple_depths);
            if d.multiple_depths {
                num_row(ui, "Maximale Schrupp-Tiefenzustellung", &mut d.stepdown, "mm");
                later_check(ui, "Gleichmäßige Tiefenzustellungen", true);
                if d.kind == OpKind::Adaptive2D {
                    check_row(ui, "Nach Tiefe sortieren", &mut d.order_by_depth);
                    let t = if d.order_by_depth {
                        "An: alle ausgewählten Bereiche Ebene für Ebene abwechselnd."
                    } else {
                        "Aus: ein Bereich (z. B. ein Loch) nach dem anderen ganz bis unten, dann raus und zum nächsten."
                    };
                    ui_kit::text(ui, t, ui_kit::Text::Hint("cam_op_order_depth_hint"));
                }
            } else {
                ui_kit::text(ui, "Ohne Tiefenschnitte geht das Werkzeug in einer Ebene bis zur Endhöhe (mit Rampe). In Stahl lieber an lassen.", ui_kit::Text::Hint("cam_op_depth_hint"));
            }
        });
    }
    ui_kit::section(ui, "cam_op_leave", "Aufmaß", true, |ui| {
        if matches!(d.kind, OpKind::Pocket | OpKind::Adaptive2D | OpKind::Contour | OpKind::Bore | OpKind::Circular) {
            check_row(ui, "Aufmaß", &mut d.leave);
            if d.leave {
                num_row(ui, "Radiales Aufmaß", &mut d.stock_to_leave, "mm");
                later_row(ui, "Axiales Aufmaß", "0 mm");
            }
        } else {
            later_check(ui, "Aufmaß", false);
        }
    });
}

fn both_ways_row(ui: &mut egui::Ui, d: &mut OpDialog) {
    let mut dir = usize::from(!d.both_ways);
    ui_kit::choice_row(ui, "Richtung", "cam_op_dir3d", &mut dir, &["Beide Richtungen", "Eine Richtung"]);
    d.both_ways = dir == 0;
}

/// 7: Durchgänge der 3D-Strategien (Namen wie Fusion, prüfen mit Fotos).
fn tab_passes_3d(ui: &mut egui::Ui, app: &SolveApp, d: &mut OpDialog) {
    if d.kind == OpKind::Project {
        ui_kit::section(ui, "cam_op_passes", "Durchgänge", true, |ui| {
            num_row(ui, "Toleranz", &mut d.tolerance, "mm");
            num_row(ui, "Axialer Versatz", &mut d.axial, "mm");
            ui_kit::text(ui, "Negativ = so tief in die Fläche (z. B. −0,2 für eine Gravur auf einer gewölbten Fläche), 0 = genau auf der Fläche.", ui_kit::Text::Hint("cam_op_axial_hint"));
            let mut dir = if d.climb { 0 } else { 1 };
            ui_kit::choice_row(ui, "Richtung", "cam_op_dir", &mut dir, &["Wie die Kette", "Umgekehrt"]);
            d.climb = dir == 0;
            later_check(ui, "Mehrere Tiefen", false);
        });
        return;
    }
    if d.kind == OpKind::Trace {
        ui_kit::section(ui, "cam_op_passes", "Durchgänge", true, |ui| {
            num_row(ui, "Toleranz", &mut d.tolerance, "mm");
            num_row(ui, "Axialer Versatz", &mut d.axial, "mm");
            ui_kit::text(ui, "Negativ = so tief unter die Kante (z. B. −0,2 für eine feine Nut), 0 = genau auf der Kante.", ui_kit::Text::Hint("cam_op_axial_hint"));
            num_row(ui, "Tiefe je Durchgang", &mut d.stepdown, "mm");
            both_ways_row(ui, d);
        });
        return;
    }
    ui_kit::section(ui, "cam_op_passes", "Durchgänge", true, |ui| {
        num_row(ui, "Toleranz", &mut d.tolerance, "mm");
        if d.kind == OpKind::Pencil {
            num_row(ui, "Knickwinkel ab", &mut d.crease, "°");
            ui_kit::text(ui, "So stark müssen die zwei Flächen gegeneinander abknicken, damit eine Kehle erkannt wird (20° = Fusion-Bitangenzwinkel 160°). Kleiner = mehr Kehlen.", ui_kit::Text::Hint("cam_op_crease_hint"));
            num_row(ui, "Durchgänge je Seite", &mut d.pencil_passes, "");
            if d.pencil_passes.trim().parse::<u32>().is_ok_and(|n| n > 1) {
                num_row(ui, "Seitliche Zustellung", &mut d.stepover, "mm");
            }
            ui_kit::text(ui, "1 = nur die Bahn in der Kehle. Mehr: zusätzlich Bahnen links und rechts daneben im Abstand der seitlichen Zustellung (in XY gemessen) – nicht eine steile Wand hinauf.", ui_kit::Text::Hint("cam_op_pencil_passes_hint"));
            return;
        }
        let label = match d.kind {
            OpKind::Adaptive3D => "Optimale Zustellung",
            OpKind::Contour3D => "Maximale Zustellung (Z)",
            OpKind::Ramp => "Tiefe je Umlauf (Z)",
            OpKind::SteepShallow | OpKind::Corner => "Zustellung flach",
            OpKind::Radial => "Maximale Zustellung (außen)",
            _ => "Maximale Zustellung",
        };
        num_row(ui, label, &mut d.stepover, "mm");
        if let (Some(tl), Some(v)) = (tool_of(app, d.tool), ui_kit::parse_number(d.stepover.trim()))
            && !matches!(d.kind, OpKind::Contour3D | OpKind::Ramp)
        {
            ui_kit::text(ui, &format!("= {} % vom Werkzeugdurchmesser", t(100.0 * v / tl.diameter)), ui_kit::Text::Hint("cam_op_stepover_pct"));
        }
        match d.kind {
            OpKind::Contour3D | OpKind::Ramp => {
                num_row(ui, "Kontaktwinkel ab", &mut d.min_slope, "°");
                ui_kit::text(ui, "Nur Wände, die mindestens so steil sind (0 = alle).", ui_kit::Text::Hint("cam_op_slope_hint"));
                let mut dir = if d.climb { 0 } else { 1 };
                ui_kit::choice_row(ui, "Richtung", "cam_op_dir", &mut dir, &["Gleichlauf", "Gegenlauf"]);
                d.climb = dir == 0;
            }
            OpKind::Adaptive3D | OpKind::Pocket3D => {
                let mut dir = if d.climb { 0 } else { 1 };
                ui_kit::choice_row(ui, "Richtung", "cam_op_dir", &mut dir, &["Gleichlauf", "Gegenlauf"]);
                d.climb = dir == 0;
            }
            OpKind::SteepShallow | OpKind::Corner => {
                if d.kind == OpKind::Corner {
                    // 17 Teil 4: Ecken – Referenzwerkzeug und Rest ab.
                    let tools = crate::manufacture_panel::tools_for(app, d.kind);
                    let mut labels = vec!["– wählen –".to_string()];
                    labels.extend(tools.iter().map(|(_, l)| l.clone()));
                    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
                    let mut k = d.ref_tool.and_then(|n| tools.iter().position(|(m, _)| *m == n)).map_or(0, |i| i + 1);
                    ui_kit::choice_row(ui, "Referenzwerkzeug", "cam_op_ref_tool", &mut k, &labels);
                    d.ref_tool = k.checked_sub(1).and_then(|i| tools.get(i)).map(|(n, _)| *n);
                    let (own, rt) = (tool_of(app, d.tool), tool_of(app, d.ref_tool));
                    if let (Some(a), Some(b)) = (&own, &rt)
                        && b.diameter <= a.diameter
                        && b.corner_radius <= a.corner_radius
                    {
                        ui_kit::text(ui, "⚠ Das Referenzwerkzeug ist nicht größer – dann bleibt kaum Rest.", ui_kit::Text::Error("cam_op_ref_small"));
                    }
                    num_row(ui, "Rest ab", &mut d.rest_min, "mm");
                    ui_kit::text(
                        ui,
                        "Referenzwerkzeug: das größere Werkzeug, das vorher geschlichtet hat. Ecken fährt nur, wo es mehr als „Rest ab“ stehen lässt.",
                        ui_kit::Text::Hint("cam_op_ref_hint"),
                    );
                }
                num_row(ui, "Grenzwinkel", &mut d.min_slope, "°");
                num_row(ui, "Zustellung steil (Z)", &mut d.steep_stepdown, "mm");
                let mut sh = usize::from(d.shallow_parallel);
                ui_kit::choice_row(ui, "Flache Bereiche", "cam_op_shallow", &mut sh, &["HSC-Kontur (Ringe)", "Parallel"]);
                d.shallow_parallel = sh == 1;
                check_row(ui, "Flache Bereiche meiden", &mut d.avoid_flat);
                ui_kit::text(
                    ui,
                    "Ab dem Grenzwinkel steil (Z-Ebenen), darunter flach. 0° = waagerecht, 90° = senkrecht. Zustellung oben = Abstand der flachen Bahnen; Zustellung steil = Abstand in Z (leer: gleich). „Flache Bereiche meiden“ lässt ganz ebene Flächen aus (z. B. mit Kugelfräser, die plant man mit Flach).",
                    ui_kit::Text::Hint("cam_op_steep_hint"),
                );
                let mut dir = if d.climb { 0 } else { 1 };
                ui_kit::choice_row(ui, "Richtung", "cam_op_dir", &mut dir, &["Gleichlauf", "Gegenlauf"]);
                d.climb = dir == 0;
            }
            OpKind::Scallop => {
                let mut dir = if d.climb { 0 } else { 1 };
                ui_kit::choice_row(ui, "Richtung", "cam_op_dir", &mut dir, &["Gleichlauf", "Gegenlauf"]);
                d.climb = dir == 0;
                ui_kit::text(ui, "Die Zustellung gilt über die Fläche gemessen (nicht in XY).", ui_kit::Text::Hint("cam_op_scallop_hint"));
            }
            OpKind::MorphedSpiral | OpKind::Morph | OpKind::Flow | OpKind::Blend | OpKind::Geodesic => {
                if d.kind == OpKind::Geodesic {
                    num_row(ui, "Entfernung", &mut d.distance, "mm");
                    ui_kit::text(ui, "So weit gehen die Bahnen von den Kanten weg. Leer = über das ganze Teil.", ui_kit::Text::Hint("cam_op_distance_hint"));
                }
                num_row(ui, "Überlauf", &mut d.overlap, "mm");
                ui_kit::text(ui, "0 = von selbst so weit über den Rand, dass dort nichts stehen bleibt (höchstens der halbe Fräser-Ø). Dort muss Platz sein: Schraubstockbacken tief genug setzen. Ein größerer Wert fährt noch weiter hinaus.", ui_kit::Text::Hint("cam_op_overlap_hint"));
                if d.kind == OpKind::MorphedSpiral {
                    let mut dir = if d.climb { 0 } else { 1 };
                    ui_kit::choice_row(ui, "Richtung", "cam_op_dir", &mut dir, &["Gleichlauf", "Gegenlauf"]);
                    d.climb = dir == 0;
                } else {
                    both_ways_row(ui, d);
                }
            }
            OpKind::Parallel3D => {
                num_row(ui, "Bahnwinkel", &mut d.angle, "°");
                let mut dir = usize::from(!d.both_ways);
                ui_kit::choice_row(ui, "Richtung", "cam_op_dir3d", &mut dir, &["Beide Richtungen", "Eine Richtung"]);
                d.both_ways = dir == 0;
                check_row(ui, "Ebene Flächen weglassen", &mut d.skip_flat);
                ui_kit::text(ui, "Ganz ebene Flächen fährt Parallel dann nicht ab – die schlichtet 3D ▾ → Flach schneller.", ui_kit::Text::Hint("cam_op_skipflat_hint"));
            }
            _ => {}
        }
    });
    if d.kind == OpKind::Horizontal {
        ui_kit::section(ui, "cam_op_depths", "Mehrere Tiefen", true, |ui| {
            num_row(ui, "Anzahl Durchgänge", &mut d.passes, "");
            num_row(ui, "Tiefenzustellung", &mut d.pass_step, "mm");
            ui_kit::text(ui, "1 = nur auf der Fläche (die Tiefenzustellung zählt erst ab 2). Mehr: die gleichen Ringe zuerst so viel höher, dann auf der Fläche – für Material, das noch auf der Fläche steht. Eingefahren wird mit Rampe entlang des Rings; steht über der Fläche noch mehr Material, warnt Solid JAK (auch in der Simulation) – dann vorher schruppen.", ui_kit::Text::Hint("cam_op_hpasses_hint"));
        });
    }
    if matches!(d.kind, OpKind::Adaptive3D | OpKind::Pocket3D) {
        ui_kit::section(ui, "cam_op_depths", "Tiefenschnitte", true, |ui| {
            num_row(ui, "Maximale Schrupp-Tiefenzustellung", &mut d.stepdown, "mm");
            // 29: wie Fusions „Feine Zustellung“.
            if d.kind == OpKind::Adaptive3D {
                num_row(ui, "Feine Tiefenzustellung", &mut d.fine_stepdown, "mm");
                ui_kit::text(ui, "Erst wird tief geräumt, dann geht es an Schrägen in diesen kleinen Stufen wieder hoch. Leer = ein Viertel der Maximalen.", ui_kit::Text::Hint("cam_op_fine_hint"));
            }
            later_check(ui, "Flache Flächen erkennen", true);
            ui_kit::text(ui, "Jede ebene Fläche des Modells bekommt eine eigene Ebene (mit dem axialen Aufmaß).", ui_kit::Text::Hint("cam_op_flats_hint"));
        });
    }
    ui_kit::section(ui, "cam_op_leave", "Aufmaß", true, |ui| {
        check_row(ui, "Rohteil-Aufmaß", &mut d.leave);
        if d.leave {
            num_row(ui, "Radiales Rohteil-Aufmaß", &mut d.stock_radial, "mm");
            if matches!(d.kind, OpKind::Parallel3D | OpKind::Contour3D | OpKind::Spiral | OpKind::Radial | OpKind::Scallop | OpKind::Pencil | OpKind::SteepShallow | OpKind::Corner | OpKind::Ramp | OpKind::MorphedSpiral | OpKind::Morph | OpKind::Flow | OpKind::Blend | OpKind::Geodesic) {
                later_row(ui, "Axiales Rohteil-Aufmaß", "= radial");
            } else {
                num_row(ui, "Axiales Rohteil-Aufmaß", &mut d.stock_axial, "mm");
            }
        }
    });
    if d.kind == OpKind::Adaptive3D {
        ui_kit::text(
            ui,
            "Gleichmäßige Last: kein Vollschnitt, auch nicht an der Wand. Erst wird jede tiefe Ebene geräumt, dann die Treppe an Schrägen in kleinen Stufen von unten nach oben. Nuten kaum breiter als der Fräser gehen in kleinen Tiefen.",
            ui_kit::Text::Note("cam_op_adaptive_note"),
        );
    }
}

/// Bohren: Fusion's tab „Zyklus“.
fn tab_cycle(ui: &mut egui::Ui, d: &mut OpDialog) {
    ui_kit::section(ui, "cam_op_cycle", "Zyklus", true, |ui| {
        ui_kit::choice_row(ui, "Zyklusart", "cam_op_cycle_kind", &mut d.cycle, &CYCLES);
        let hint = match d.cycle {
            0 => "In einem Zug bis zur Tiefe, dann im Eilgang zurück. Für flache Löcher und Alu.",
            1 => "Stufenweise, nach jeder Stufe kurz zurück, damit der Span bricht. Gut für Stahl.",
            _ => "Stufenweise, nach jeder Stufe ganz heraus (Späne raus). Für tiefe Löcher.",
        };
        ui_kit::text(ui, hint, ui_kit::Text::Hint("cam_op_cycle_hint"));
        if d.cycle != 0 {
            num_row(ui, "Zustelltiefe", &mut d.peck, "mm");
            ui_kit::text(ui, "Leer = Zustellung aus dem Werkzeug.", ui_kit::Text::Hint("cam_op_peck_hint"));
        }
        if d.cycle == 1 {
            num_row(ui, "Rückzug beim Spanbrechen", &mut d.chip_back, "mm");
        }
        later_row(ui, "Verweilzeit", "0 s");
    });
}

fn tab_linking(ui: &mut egui::Ui, d: &mut OpDialog) {
    // 17 Teil 2: Rückzugsart, Werkzeug unten halten – bei allen Strategien mit diesem Reiter.
    crate::manufacture_link::retract_section(ui, &mut d.link);
    if matches!(d.kind, OpKind::Flat3D | OpKind::Parallel3D | OpKind::Contour3D | OpKind::Spiral | OpKind::Radial | OpKind::Scallop | OpKind::Pencil | OpKind::SteepShallow | OpKind::Corner | OpKind::Horizontal | OpKind::Project) || d.kind.guided().is_some() {
        ui_kit::section(ui, "cam_op_link_ramp", "Materialeinfahrt / Rampe", true, |ui| {
            later_row(ui, "Rampentyp", "Eintauchen mit Eintauchvorschub");
            ui_kit::text(ui, "Schlichten nach dem Schruppen: das Werkzeug taucht nur ins Aufmaß ein.", ui_kit::Text::Hint("cam_op_ramp_hint"));
        });
        return;
    }
    if matches!(d.kind, OpKind::Adaptive3D | OpKind::Pocket3D | OpKind::Adaptive2D) {
        // 17 Teil 4: Bögen an den Wellen (nicht beim 3D-Versatz-Schruppen).
        if d.kind != OpKind::Pocket3D {
            crate::manufacture_link::lead_section(ui, &mut d.link, d.kind);
        }
        ui_kit::section(ui, "cam_op_link_ramp", "Materialeinfahrt / Rampe", true, |ui| {
            let pre = !d.link.predrill.trim().is_empty() && d.kind != OpKind::Pocket3D;
            later_row(ui, "Rampentyp", if pre { "Vorgebohrt (wo eine Position liegt), sonst Helix" } else { "Helix" });
            num_row(ui, "Rampenwinkel", &mut d.ramp_angle, "°");
            ui_kit::text(ui, "Jede geschlossene Fläche wird per Helix angefahren, sonst entlang der Bahn – nie senkrecht ins Volle.", ui_kit::Text::Hint("cam_op_ramp_hint"));
            // 17 Teil 4: Vorbohrpositionen (Fusion „Vorbohrpositionen“) – nur Adaptiv.
            if d.kind != OpKind::Pocket3D {
                ui_kit::row(ui, "Vorbohrpositionen", |ui| {
                    ui.add(egui::TextEdit::multiline(&mut d.link.predrill).desired_rows(2).desired_width(f32::INFINITY).hint_text("X Y je Zeile"));
                });
                if !d.known_holes.is_empty() {
                    ui_kit::row(ui, "", |ui| {
                        if ui.button(format!("Bohrungen aus Bohren übernehmen ({})", d.known_holes.len())).clicked() {
                            d.link.predrill = d.known_holes.iter().map(|q| format!("{} {}", t(q[0]), t(q[1]))).collect::<Vec<_>>().join("\n");
                        }
                    });
                }
                ui_kit::text(
                    ui,
                    "Vorbohrpositionen: dort taucht der Fräser senkrecht in ein vorgebohrtes Loch und fängt von da an zu räumen, statt mit der Helix. Das Loch vorher bohren (größer als der Fräser oder ein über Mitte schneidender Fräser), Bohren-Bearbeitung davor setzen. Bereiche ohne Position: Helix wie bisher.",
                    ui_kit::Text::Hint("cam_op_predrill_hint"),
                );
            }
        });
        return;
    }
    // 10: Gewinde fährt radial ein, Kreisförmig per Helix (Loch) bzw. von außen (Zapfen).
    if d.kind == OpKind::Thread {
        ui_kit::section(ui, "cam_op_link_ramp", "Materialeinfahrt / Rampe", true, |ui| {
            later_row(ui, "Rampentyp", "Radial auf der Starthöhe");
            ui_kit::text(ui, "Innen: aus der Lochmitte auf die Gewindebahn, dann Schraubenlinie. Außen: von außen an den Bolzen.", ui_kit::Text::Hint("cam_op_ramp_hint"));
        });
        return;
    }
    if d.kind == OpKind::Circular {
        ui_kit::section(ui, "cam_op_link_ramp", "Materialeinfahrt / Rampe", true, |ui| {
            later_row(ui, "Rampentyp", if d.boss { "Von außen (Luft)" } else { "Helix" });
            num_row(ui, "Rampenwinkel", &mut d.ramp_angle, "°");
        });
        return;
    }
    if matches!(d.kind, OpKind::Face | OpKind::Bore) {
        ui_kit::section(ui, "cam_op_link_ramp", "Materialeinfahrt / Rampe", true, |ui| {
            if d.kind == OpKind::Bore {
                later_row(ui, "Rampentyp", "Helix (Bohrfräsen)");
                ui_kit::text(ui, "Bohrfräsen fährt immer auf einer Helix ein – nie senkrecht ins Volle.", ui_kit::Text::Hint("cam_op_ramp_hint"));
            } else {
                later_row(ui, "Rampentyp", "Einfahren von außen");
                ui_kit::text(ui, "Planen fährt außerhalb des Rohteils auf Tiefe und dann seitlich ins Material.", ui_kit::Text::Hint("cam_op_ramp_hint"));
            }
        });
        return;
    }
    // 17 Teil 2: 2D-Kontur und 2D-Tasche – Ein-/Ausfahrbögen und Rampentyp wie Fusion.
    if crate::manufacture_link::has_leads(d.kind) {
        crate::manufacture_link::lead_section(ui, &mut d.link, d.kind);
        ui_kit::section(ui, "cam_op_link_ramp", "Materialeinfahrt / Rampe", true, |ui| {
            crate::manufacture_link::ramp_rows(ui, &mut d.link, d.kind);
            if d.link.ramp == 0 {
                num_row(ui, "Rampenwinkel", &mut d.ramp_angle, "°");
            }
            ui_kit::text(ui, "Das Werkzeug taucht nie senkrecht ins Volle, es fährt mit diesem Winkel schräg ein.", ui_kit::Text::Hint("cam_op_ramp_hint"));
        });
        return;
    }
    ui_kit::section(ui, "cam_op_link_ramp", "Materialeinfahrt / Rampe", true, |ui| {
        later_row(ui, "Rampentyp", "Profil (entlang der Bahn)");
        num_row(ui, "Rampenwinkel", &mut d.ramp_angle, "°");
        ui_kit::text(ui, "Das Werkzeug taucht nie senkrecht ins Volle, es fährt mit diesem Winkel schräg ein.", ui_kit::Text::Hint("cam_op_ramp_hint"));
    });
}

// ---------- 3D: chains, holes and heights ----------

/// The picked chains and holes (orange, thick) and, on the tab Höhen, the heights as coloured
/// frames over the stock – like Fusion shows them in the 3D view.
pub(crate) fn paint(app: &SolveApp, d: &OpDialog, frame: crate::manufacture_panel::WorkFrame, painter: &egui::Painter, to_screen: &impl Fn([f64; 3]) -> Option<Pos2>) {
    let w = |p: [f64; 2], z: f64| frame.world([p[0], p[1], z]);
    let chain = Stroke::new(3.0, Color32::from_rgb(235, 140, 30));
    for c in &d.chains {
        let Ok(path) = c.shape.outline() else { continue };
        let pts: Vec<Pos2> = path.points(0.5).into_iter().filter_map(|p| to_screen(w(p, c.z))).collect();
        if pts.len() > 1 {
            painter.add(egui::Shape::line(pts, chain));
        }
    }
    // 17 Teil 4: Entgraten – die angeklickten Kanten.
    for e in &d.edges3d {
        let pts: Vec<Pos2> = e.iter().filter_map(|q| to_screen(frame.world(*q))).collect();
        if pts.len() > 1 {
            painter.add(egui::Shape::line(pts, chain));
        }
    }
    for h in &d.holes {
        let r = h.diameter / 2.0;
        for (z, s) in [(h.top, chain), (h.bottom, Stroke::new(1.5, Color32::from_rgb(235, 140, 30)))] {
            let pts: Vec<Pos2> = (0..=36)
                .filter_map(|k| {
                    let a = std::f64::consts::TAU * f64::from(k) / 36.0;
                    to_screen(w([h.center[0] + r * a.cos(), h.center[1] + r * a.sin()], z))
                })
                .collect();
            if pts.len() > 1 {
                painter.add(egui::Shape::line(pts, s));
            }
        }
        if let (Some(a), Some(b)) = (to_screen(w(h.center, h.top + 2.0)), to_screen(w(h.center, h.bottom))) {
            painter.line_segment([a, b], Stroke::new(1.0, Color32::from_rgb(235, 140, 30)));
        }
    }
    // 17 Teil 2: 3D – Bearbeitungsgrenze (blau, auf Höhe der Modelloberkante) und gemiedene
    // Flächen (rot getönt).
    if d.kind.is_3d() {
        let st = app.session.cam.as_ref();
        let top = st.map_or(0.0, |c| c.program.setup.levels().model_top);
        let blue = Stroke::new(2.5, Color32::from_rgb(40, 130, 255));
        if d.lim.mode == 3 {
            for sh in &d.lim.chains {
                let Ok(path) = sh.outline() else { continue };
                let pts: Vec<Pos2> = path.points(0.5).into_iter().filter_map(|p| to_screen(w(p, top))).collect();
                if pts.len() > 1 {
                    painter.add(egui::Shape::line(pts, blue));
                }
            }
        }
        if let Some(m) = st.and_then(|c| c.model.clone()).filter(|m| (!d.lim.avoid.is_empty() || d.face3d.is_some()) && m.faces.len() == m.tris.len()) {
            for (t, f) in m.tris.iter().zip(&m.faces) {
                let fill = if d.lim.avoid.contains(f) {
                    Color32::from_rgba_unmultiplied(230, 50, 50, 90)
                } else if d.face3d == Some(*f) {
                    Color32::from_rgba_unmultiplied(235, 140, 30, 90)
                } else {
                    continue;
                };
                let pts: Vec<Pos2> = t.iter().filter_map(|q| to_screen(frame.world(*q))).collect();
                if pts.len() == 3 {
                    painter.add(egui::Shape::convex_polygon(pts, fill, Stroke::NONE));
                }
            }
        }
    }
    // Stufe B: zu enge Stellen rot markiert.
    if d.kind == OpKind::Contour {
        let z = d.chains.first().map_or(0.0, |c| c.z);
        for sp in d.narrow_spots(app) {
            if let Some(at) = to_screen(w(sp.at, z)) {
                painter.circle_stroke(at, 14.0, Stroke::new(3.0, Color32::from_rgb(230, 40, 40)));
                painter.text(at + egui::vec2(17.0, -10.0), egui::Align2::LEFT_BOTTOM, "zu eng", egui::FontId::proportional(13.0), Color32::from_rgb(230, 40, 40));
            }
        }
    }
    // Stufe B: Haltesteg-Punkte als orange Punkte mit Nummer auf Höhe der Kette.
    if d.tabs && d.tab_mode == 1 {
        let z = d.chains.first().map_or(0.0, |c| c.z);
        for (i, q) in d.tab_points.iter().enumerate() {
            if let Some(at) = to_screen(w(*q, z)) {
                painter.circle(at, 6.0, Color32::from_rgb(235, 140, 30), Stroke::new(1.5, Color32::WHITE));
                painter.text(at + egui::vec2(9.0, -9.0), egui::Align2::LEFT_BOTTOM, format!("{}", i + 1), egui::FontId::proportional(13.0), Color32::from_rgb(235, 140, 30));
            }
        }
    }
    // 21 (Analyse B10): Haltestege „Nach Abstand“ schon vor dem OK zeigen – wo sie auf der
    // Bahn sitzen (wie in Fusions Vorschau), damit man sieht, ob sie günstig liegen.
    if d.kind == OpKind::Contour
        && d.tabs
        && d.tab_mode == 0
        && let (Some(c), Some(tl)) = (d.chains.first(), tool_of(app, d.tool))
    {
        let num = |s: &str| ui_kit::parse_number(s.trim().trim_end_matches("mm").trim());
        let (spacing, width) = (num(&d.tab_spacing).unwrap_or(100.0), num(&d.tab_width).unwrap_or(5.0));
        let off = match d.side.min(2) {
            0 => tl.radius(),
            1 => -tl.radius(),
            _ => 0.0,
        };
        let path = if off == 0.0 { c.shape.outline().ok() } else { c.shape.offset(off).ok().flatten() };
        if let Some(path) = path.filter(|_| spacing > 0.0) {
            let l = path.length();
            let n = (l / spacing - 1e-9).ceil().max(1.0) as usize;
            let gap = l / n as f64;
            let orange = Color32::from_rgb(235, 140, 30);
            if width / 2.0 + tl.radius() < gap * 0.4 {
                for i in 0..n {
                    let at = (i as f64 + 0.5) * gap;
                    let Some(q) = path.split(&[at]).first().map(|p| p.end()) else { continue };
                    if let Some(sp) = to_screen(w(q, c.z)) {
                        painter.circle(sp, 6.0, orange, Stroke::new(1.5, Color32::WHITE));
                        painter.text(sp + egui::vec2(9.0, -9.0), egui::Align2::LEFT_BOTTOM, "Steg", egui::FontId::proportional(12.0), orange);
                    }
                }
            }
        }
    }
    if d.tab != Tab::Heights {
        return;
    }
    let (Some(st), Ok(r)) = (app.session.cam.as_ref(), d.resolved(app)) else { return };
    let s = st.program.setup.stock;
    let (lo, hi) = ([s.min[0], s.min[1]], [s.max[0], s.max[1]]);
    // 9.3 (Punkt 15): an jeder Ebene ein Maßfähnchen mit Namen, Z-Wert und Bezug wie bei Fusion.
    let mut flags: Vec<(usize, Pos2, String, String)> = Vec::new();
    for (i, which) in Which::ALL.into_iter().enumerate() {
        let z = r.get(which);
        let corners = [[lo[0], lo[1]], [hi[0], lo[1]], [hi[0], hi[1]], [lo[0], hi[1]], [lo[0], lo[1]]];
        let pts: Vec<Pos2> = corners.iter().filter_map(|c| to_screen(w(*c, z))).collect();
        if pts.len() == 5 {
            let fill: Vec<Pos2> = pts[..4].to_vec();
            painter.add(egui::Shape::convex_polygon(fill, HEIGHT_COLORS[i].gamma_multiply(0.05), Stroke::NONE));
            painter.add(egui::Shape::line(pts.clone(), Stroke::new(1.5, HEIGHT_COLORS[i])));
            // Fähnchen an der vordersten Ecke (im Bild am weitesten unten): dort ist meist frei –
            // rechts steht der Dialog, links oben der Browser.
            let at = pts[..4].iter().copied().max_by(|a, b| a.y.total_cmp(&b.y)).unwrap_or(pts[0]);
            let from = if d.kind == OpKind::Chamfer && which == Which::Bottom {
                format!("aus Fasenbreite −{} mm", t(d.chamfer_depth(app)))
            } else {
                let off = ui_kit::parse_number(d.heights[i].offset.trim()).unwrap_or(0.0);
                let sign = if off < 0.0 { "−" } else { "+" };
                format!("{} {sign} {} mm", from_label(d.kind, d.heights[i].from), t(off.abs()))
            };
            flags.push((i, at, format!("{}  Z {} mm", which.label(), t(z)), from));
        }
    }
    paint_flags(painter, &mut flags);
}

/// Maßfähnchen: Stiel von der Ebene nach links, daran ein Schild in der Farbe der Ebene.
/// Liegen Ebenen im Bild dicht beieinander, rücken die Schilder auseinander (nichts verdeckt).
fn paint_flags(painter: &egui::Painter, flags: &mut [(usize, Pos2, String, String)]) {
    const GAP: f32 = 36.0;
    flags.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
    let x = flags.iter().map(|f| f.1.x).fold(f32::MAX, f32::min) - 28.0;
    let left = painter.clip_rect().left() + 6.0;
    let mut y_prev = f32::MIN;
    let big = egui::FontId::proportional(12.0);
    let small = egui::FontId::proportional(10.5);
    for (i, at, head, from) in flags.iter() {
        let y = at.y.max(y_prev + GAP);
        y_prev = y;
        let col = HEIGHT_COLORS[*i];
        let tip = Pos2::new(x, y);
        painter.line_segment([*at, tip], Stroke::new(1.0, col));
        painter.circle_filled(*at, 2.5, col);
        // Helle Farbe (Gelb) → dunkle Schrift, sonst weiß.
        let light = 0.299 * f32::from(col.r()) + 0.587 * f32::from(col.g()) + 0.114 * f32::from(col.b()) > 150.0;
        let (c1, c2) = if light { (Color32::from_gray(15), Color32::from_gray(45)) } else { (Color32::WHITE, Color32::from_gray(230)) };
        let g1 = painter.layout_no_wrap(head.clone(), big.clone(), c1);
        let g2 = painter.layout_no_wrap(from.clone(), small.clone(), c2);
        let wdt = g1.size().x.max(g2.size().x) + 12.0;
        let hgt = g1.size().y + g2.size().y + 6.0;
        let rect = egui::Rect::from_min_size(Pos2::new((tip.x - wdt).max(left), tip.y - hgt / 2.0), vec2(wdt, hgt));
        painter.rect_filled(rect, 3.0, col.gamma_multiply(0.85));
        let h1 = g1.size().y;
        painter.galley(rect.min + vec2(6.0, 2.0), g1, c1);
        painter.galley(rect.min + vec2(6.0, 3.0 + h1), g2, c2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app_with_plate() -> SolveApp {
        let mut s = solidcraft_engine::Session::default();
        s.execute("solid.box", &json!({"length": 100, "width": 50, "height": 10})).expect("box");
        SolveApp::new(s, Default::default())
    }

    #[test]
    fn a_pocket_from_the_dialog_is_made_with_heights_and_two_chains() {
        let mut app = app_with_plate();
        app.run("cam.setup", json!({"body": "Body1", "stock": {"mode": "relative_box", "offset_mode": "none"}, "origin": {"mode": "stock_box_point", "point": [0, 0, 2]}})).expect("setup");
        let mut d = OpDialog::new(&app, OpKind::Pocket);
        assert_eq!(d.tab, Tab::Geometry);
        assert!(d.picking, "the selection waits from the start, like Fusion");
        assert!(d.title().starts_with("2D-TASCHE : 2D-TASCHE"));
        // No chain yet: OK says so on the tab Geometrie.
        assert_eq!(d.params(&app).unwrap_err().0, Tab::Geometry);
        d.chains.push(Chain { shape: cam::Shape::Rect { min: [10.0, 10.0], max: [40.0, 30.0], corner_radius: 4.0 }, z: -3.0, from: PickMode::Chain });
        d.chains.push(Chain { shape: cam::Shape::Circle { center: [70.0, 25.0], diameter: 16.0 }, z: -3.0, from: PickMode::Chain });
        let (cmd, params) = d.params(&app).expect("valid");
        assert_eq!(cmd, "cam.pocket");
        assert_eq!(params["shapes"].as_array().map(Vec::len), Some(2));
        assert_eq!(params["heights"]["bottom"]["from"], "contour");
        let r = app.run(cmd, params);
        assert!(r.is_ok(), "{r:?}");
        // Edited again it comes back with both chains and the heights.
        let back = OpDialog::edit(&app, 0).expect("pocket");
        assert_eq!(back.chains.len(), 2);
        assert_eq!(back.replace, Some(0));
        assert_eq!(back.heights[4].from, cam::HeightFrom::Contour);
        // A wrong offset sends the user to the tab Höhen.
        let mut bad = back;
        bad.heights[4].from = cam::HeightFrom::StockTop;
        bad.heights[4].offset = "1".into();
        assert_eq!(bad.params(&app).unwrap_err().0, Tab::Heights);
    }

    /// 28 (JAK): geänderte Schnittwerte stehen beim nächsten Mal wieder da, für dasselbe
    /// Material, dieselbe Bearbeitung und dasselbe Werkzeug.
    #[test]
    fn own_cutting_values_come_back_and_can_be_forgotten() {
        let mut app = app_with_plate();
        app.run(
            "cam.setup",
            json!({"body": "Body1", "material": "steel", "stock": {"mode": "relative_box", "offset_mode": "none"}, "origin": {"mode": "stock_box_point", "point": [0, 0, 2]}}),
        )
        .expect("setup");
        app.manufacture = Some(crate::manufacture_panel::Panel::new(&mut app));
        let pocket = |app: &SolveApp| {
            let mut d = OpDialog::new(app, OpKind::Pocket);
            d.chains.push(Chain { shape: cam::Shape::Rect { min: [10.0, 10.0], max: [50.0, 40.0], corner_radius: 8.0 }, z: -3.0, from: PickMode::Chain });
            d
        };
        let ok = |app: &mut SolveApp, d: OpDialog| {
            let (id, params) = d.params(app).expect("valid");
            app.manufacture.as_mut().unwrap().op_dialog = Some(d);
            crate::manufacture_panel::act(app, crate::manufacture_panel::Action::OpOk(id, params));
            assert!(app.manufacture.as_ref().unwrap().op_dialog.is_none(), "OK");
        };
        // Nichts geändert: nichts gemerkt.
        let d = pocket(&app);
        assert!(d.takes_suggestion(&app) && !d.cut_changed());
        ok(&mut app, d);
        assert!(own_store::library().entries.is_empty());
        // Geändert: beim nächsten Mal steht es wieder da.
        let mut d = pocket(&app);
        let suggested = (d.rpm.clone(), d.stepover.clone());
        (d.rpm, d.feed, d.stepdown) = ("1800".into(), "233".into(), "0,75".into());
        assert!(d.cut_changed());
        ok(&mut app, d);
        let d = pocket(&app);
        assert_eq!((d.rpm.as_str(), d.feed.as_str(), d.stepdown.as_str()), ("1800", "233", "0,75"));
        assert!(d.takes_own(&app).is_some() && !d.cut_changed());
        assert!(own_label(&d, &d.own[0], cam::Material::Steel).starts_with("Deine Werte für Stahl ("));
        // Die fertige Bearbeitung zeigt beim Ändern, dass es die eigenen Werte sind.
        let back = OpDialog::edit(&app, 1).expect("pocket");
        assert!(back.takes_own(&app).is_some() && !back.cut_changed());
        // Eine andere Bearbeitung mit demselben Fräser bietet sie nur an, ohne die Zustellung.
        let mut c = OpDialog::new(&app, OpKind::Contour);
        c.tool = d.tool;
        c.retool(&app);
        assert!(c.takes_suggestion(&app) && c.own.len() == 1);
        let depth = c.stepdown.clone();
        c.preset += 1;
        c.fill_from_tool(&app);
        assert_eq!((c.rpm.as_str(), c.feed.as_str(), &c.stepdown), ("1800", "233", &depth));
        // Haken weg: nicht gemerkt.
        let mut d = pocket(&app);
        d.feed = "300".into();
        d.remember = Some(false);
        ok(&mut app, d);
        assert_eq!(pocket(&app).feed, "233");
        // Anderes Material: wieder der Vorschlag. Zurück und vergessen: auch.
        let mut d = pocket(&app);
        d.material = crate::manufacture_setup::material_index(Some(cam::Material::Aluminium));
        d.retool(&app);
        assert!(d.own.is_empty() && d.takes_suggestion(&app));
        let own = own_store::library().entries[0].clone();
        assert_eq!(own_store::forget(own.material, &own.operation, &own.tool), Ok(true));
        let d = pocket(&app);
        assert_eq!((&d.rpm, &d.stepover), (&suggested.0, &suggested.1));
    }

    /// Eine langsamere Spindel als beim Merken: Vorschub im selben Verhältnis herunter.
    #[test]
    fn own_values_stay_below_the_fastest_spindle_speed() {
        let mut app = app_with_plate();
        app.run("cam.setup", json!({"body": "Body1", "material": "aluminium"})).expect("setup");
        let mut d = OpDialog::new(&app, OpKind::Contour);
        let own = OwnValues {
            values: Values { spindle_rpm: 8300.0, feed: 1000.0, plunge_feed: 200.0, ramp_feed: 400.0, stepdown: 1.0, stepover: 2.0, step: None, coolant: cam::Coolant::Off },
            ..{
                d.remember = Some(true);
                d.to_remember(&app).expect("own")
            }
        };
        assert_eq!(app.session.cam.as_ref().unwrap().program.machine.max_rpm, 4150.0);
        d.fill_from_own(&app, &own);
        assert_eq!((d.rpm.as_str(), d.feed.as_str(), d.plunge.as_str(), d.ramp.as_str(), d.coolant), ("4150", "500", "100", "200", 0));
    }

    /// 23: die sieben geführten Strategien von der Auswahl am Modell bis zur Bahn und zurück.
    #[test]
    fn guided_strategies_from_the_click_to_the_path_and_back() {
        let mut app = app_with_plate();
        // Oben vorn eine Rundung R8: eine Fläche mit vier Rändern.
        app.run("solid.fillet", json!({"edges": [[50, 0, 10]], "radius": 8})).expect("fillet");
        app.run("cam.setup", json!({"body": "Body1", "stock": {"mode": "relative_box", "offset_mode": "none"}, "origin": {"mode": "stock_box_point", "point": [0, 0, 2]}})).expect("setup");
        let edges: Vec<Vec<[f64; 3]>> = {
            let w = app.session.world_state().unwrap();
            let v = w.body("Body1").unwrap().mesh().edges.iter().map(|e| e.iter().map(|p| [p.x, p.y, p.z]).collect()).collect();
            v
        };
        let find = |f: &dyn Fn(&[f64; 3]) -> bool| edges.iter().position(|e| e.iter().all(f)).expect("edge");
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
        let low = find(&|p| near(p[1], 0.0) && near(p[2], 2.0));
        let high = find(&|p| near(p[1], 8.0) && near(p[2], 10.0));
        let round = |x: f64| edges.iter().position(|e| e.len() > 2 && e.iter().all(|p| near(p[0], x) && p[1] < 8.1)).expect("arc");
        let (left, right) = (round(0.0), round(100.0));
        let click = |app: &mut SolveApp, d: &mut OpDialog, index: usize| {
            app.session.selection = vec![solidcraft_engine::Sel::Edge { body: "Body1".into(), index, point: Default::default() }];
            take_selection(app, d);
            assert!(app.session.selection.is_empty() && d.error.is_none(), "{:?}", d.error);
        };
        for (kind, picked) in [
            (OpKind::Trace, vec![high]),
            (OpKind::Ramp, vec![]),
            (OpKind::MorphedSpiral, vec![low, high, left, right]),
            (OpKind::Morph, vec![low, high]),
            (OpKind::Flow, vec![]),
            (OpKind::Blend, vec![low, high]),
            (OpKind::Geodesic, vec![high]),
        ] {
            let mut d = OpDialog::new(&app, kind);
            assert_eq!(tool_of(&app, d.tool).map(|t| t.kind), Some(cam::ToolKind::BallEndMill), "{kind:?}");
            if picks(kind) != Picks::Nothing {
                assert!(d.picking && d.tab == Tab::Geometry, "{kind:?}");
                assert_eq!(d.params(&app).unwrap_err().0, Tab::Geometry, "{kind:?}");
            }
            for e in &picked {
                click(&mut app, &mut d, *e);
            }
            if kind == OpKind::Flow {
                // Die Rundung ist die Fläche, deren Dreiecke alle zwischen den beiden Kanten liegen.
                let m = app.session.cam.as_ref().and_then(|c| c.model.clone()).expect("model");
                let bent = *m.faces.iter().find(|f| {
                    let mut z: Vec<f64> = m.tris.iter().zip(&m.faces).filter(|(_, g)| g == f).flat_map(|(t, _)| t.iter().map(|p| p[2])).collect();
                    z.sort_by(f64::total_cmp);
                    z.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
                    // … und von der linken bis zur rechten Seite reichen (die Seiten haben auch einen Bogen).
                    let x = |v: f64| m.tris.iter().zip(&m.faces).any(|(t, g)| g == *f && t.iter().any(|p| near(p[0], v)));
                    z.len() > 2 && x(0.0) && x(100.0)
                }).expect("round face");
                app.session.selection = vec![solidcraft_engine::Sel::Face { body: "Body1".into(), index: bent as usize, point: Default::default() }];
                take_selection(&mut app, &mut d);
                assert_eq!(d.face3d, Some(bent), "{:?}", d.error);
            }
            if kind == OpKind::Geodesic {
                d.distance = "12,5".into();
            }
            if !matches!(kind, OpKind::Trace | OpKind::Ramp) {
                d.overlap = "0,5".into();
                d.leave = true;
                d.stock_radial = "0,1".into();
            }
            d.climb = false;
            let (cmd, params) = d.params(&app).unwrap_or_else(|e| panic!("{kind:?}: {e:?}"));
            assert_eq!(cmd, kind.command());
            let r = app.run(cmd, params.clone()).unwrap_or_else(|e| panic!("{kind:?}: {e}"));
            // Hier wird ohne Schruppen geschlichtet: der Hinweis, dass Verbindungen deshalb höher
            // gelegt wurden, darf kommen – sonst nichts.
            let odd: Vec<&str> = r["warnings"].as_array().into_iter().flatten().filter_map(|w| w.as_str()).filter(|w| !w.contains("automatisch höher gelegt")).collect();
            assert!(odd.is_empty(), "{kind:?}: {odd:?}");
            // Doppelklick im Browser: alles kommt zurück und OK ergibt dieselben Werte.
            let at = app.session.cam.as_ref().unwrap().program.operations.len() - 1;
            let mut back = OpDialog::edit(&app, at).expect("edit");
            assert_eq!((back.kind, back.replace), (kind, Some(at)));
            back.replace = None;
            let (_, again) = back.params(&app).unwrap_or_else(|e| panic!("{kind:?}: {e:?}"));
            for k in ["edges", "face", "stepover", "tolerance", "climb", "both_ways", "across", "overlap", "distance", "axial_offset", "min_slope", "stock_to_leave", "stepdown", "heights"] {
                assert_eq!(params.get(k), again.get(k), "{kind:?}: {k}");
            }
        }
        // Alles zusammen als G-Code.
        let v = app.run("cam.post", json!({})).expect("post");
        let code = v["files"][0]["content"].as_str().unwrap_or_default().to_string();
        assert!(code.lines().count() > 500 && !code.contains("NICHTS ZU FRAESEN"), "{} Zeilen", code.lines().count());
    }

    #[test]
    fn a_contour_picks_its_side_from_the_chain() {
        let mut app = app_with_plate();
        let mut d = OpDialog::new(&app, OpKind::Contour);
        // An edge of the bottom face: the outline of the plate, so outside.
        let mesh_edges = app.session.world_state().ok().map(|w| w.body("Body1").map(|b| b.mesh().edges.len()).unwrap_or(0)).unwrap_or(0);
        assert!(mesh_edges > 0);
        let index = app
            .session
            .world_state()
            .ok()
            .and_then(|w| {
                let mesh = w.body("Body1")?.mesh();
                mesh.edges.iter().position(|e| e.iter().all(|p| p.z.abs() < 1e-6))
            })
            .expect("a bottom edge");
        app.session.selection = vec![solidcraft_engine::Sel::Edge { body: "Body1".into(), index, point: Default::default() }];
        take_selection(&mut app, &mut d);
        assert_eq!(d.chains.len(), 1, "{:?}", d.error);
        assert_eq!(d.side, 0, "outer edge → Außen");
        assert!(app.session.selection.is_empty(), "the click is taken");
    }

    #[test]
    fn drill_face_and_chamfer_come_from_the_same_dialog() {
        let mut app = app_with_plate();
        app.run("cam.setup", json!({"body": "Body1", "stock": {"mode": "relative_box", "offset_mode": "sides_top_bottom", "side": 5, "top": 2, "bottom": 0}, "origin": {"mode": "stock_box_point", "point": [0, 0, 2]}})).expect("setup");
        // Bohren: 4 Reiter, der vierte heißt Zyklus; ohne Loch meldet OK den Reiter Geometrie.
        let mut d = OpDialog::new(&app, OpKind::Drill);
        assert_eq!(Tab::of(OpKind::Drill).len(), 4);
        assert_eq!(Tab::Passes.label(OpKind::Drill), "Zyklus");
        assert_eq!(d.params(&app).unwrap_err().0, Tab::Geometry);
        d.holes = vec![
            Hole { center: [20.0, 25.0], diameter: 6.6, top: -2.0, bottom: -12.0 },
            Hole { center: [80.0, 25.0], diameter: 6.6, top: -2.0, bottom: -12.0 },
        ];
        d.tip_through = true;
        let (cmd, params) = d.params(&app).expect("valid");
        assert_eq!(cmd, "cam.drill");
        assert_eq!(params["holes"].as_array().map(Vec::len), Some(2));
        assert_eq!(params["heights"]["contour_z"].as_f64(), Some(-12.0));
        assert_eq!(params["breakthrough"].as_f64(), Some(0.5));
        assert!(app.run(cmd, params).is_ok());
        let back = OpDialog::edit(&app, 0).expect("drill");
        assert_eq!((back.kind, back.holes.len(), back.tip_through), (OpKind::Drill, 2, true));
        // Planen: nichts zu wählen, Endhöhe = Modelloberkante (Rohteil 2 mm höher).
        let d = OpDialog::new(&app, OpKind::Face);
        assert!(!d.picking && d.tab == Tab::Tool);
        let (cmd, params) = d.params(&app).expect("valid");
        assert_eq!(params["heights"]["bottom"]["from"], "model_top");
        assert!(app.run(cmd, params).is_ok());
        // 2D-Fase: Obere Höhe an der Kette, Endhöhe aus der Fasenbreite.
        let mut d = OpDialog::new(&app, OpKind::Chamfer);
        d.chains.push(Chain { shape: cam::Shape::Rect { min: [5.0, 5.0], max: [105.0, 55.0], corner_radius: 0.0 }, z: -2.0, from: PickMode::Chain });
        if d.tool.is_some() {
            let (cmd, params) = d.params(&app).expect("valid");
            assert_eq!(params["heights"]["top"]["from"], "contour");
            assert!(params["heights"]["bottom"]["offset"].as_f64().is_some_and(|o| o < 0.0));
            assert!(app.run(cmd, params).is_ok());
        }
    }

    #[test]
    fn a_contour_with_tabs_sends_them_and_comes_back() {
        let mut app = app_with_plate();
        app.run("cam.setup", json!({"body": "Body1", "stock": {"mode": "relative_box", "offset_mode": "sides_top_bottom", "side": 5, "top": 0, "bottom": 0}, "origin": {"mode": "stock_box_point", "point": [0, 0, 2]}})).expect("setup");
        let mut d = OpDialog::new(&app, OpKind::Contour);
        d.chains.push(Chain { shape: cam::Shape::Rect { min: [5.0, 5.0], max: [105.0, 55.0], corner_radius: 0.0 }, z: -10.0, from: PickMode::Chain });
        d.heights[4].offset = "-0,5".into();
        d.tabs = true;
        d.tab_shape = 1;
        let (cmd, params) = d.params(&app).expect("valid");
        assert_eq!(params["tabs"]["shape"], "triangular");
        assert!(app.run(cmd, params).is_ok());
        let back = OpDialog::edit(&app, 0).expect("contour");
        assert!(back.tabs && back.tab_shape == 1);
        d.tab_height = "x".into();
        assert_eq!(d.params(&app).unwrap_err().0, Tab::Geometry);
    }
}

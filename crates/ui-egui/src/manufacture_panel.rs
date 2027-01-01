//! Solid JAK: the Fertigen panel (Manufacture workspace). One window over the engine's `cam.*`
//! commands, in German, with pages like Fusion's Manufacture › Milling:
//!
//! - Setup: stock, zero point, safe heights, program number;
//! - Bearbeitung: a new operation (or the one being edited) with its tool and values;
//! - Liste: the operations in order (edit, move, switch off, delete);
//! - Simulation: the toolpaths from above over the stock, the run time and the warnings;
//! - Werkzeuge and Maschine: the libraries.
//!
//! Every ribbon button of the MANUFACTURE tab opens it at its page; Post Process, Setup Sheet,
//! Save and Open ask for the file at once. The panel builds the parameters and runs the commands
//! (`app.run`), so what it does is what a script or an agent can do too.

use std::collections::BTreeMap;

use egui::{Color32, Pos2, Rect, Sense, Stroke, pos2, vec2};
use serde_json::{Map, Value, json};
use solidcraft_engine::cam;

use crate::SolveApp;
use crate::ui_kit;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Setup,
    Operation,
    List,
    Simulation,
    Tools,
    Machine,
}

/// 6c2: die Seite „Bearbeitung“ ist weg – jede Strategie hat ihren Dialog wie Fusion.
const PAGES: [(Page, &str); 5] = [
    (Page::Setup, "Setup"),
    (Page::List, "Liste"),
    (Page::Simulation, "Simulation"),
    (Page::Tools, "Werkzeuge"),
    (Page::Machine, "Maschine"),
];

/// The operations the panel makes, and their commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpKind {
    Face,
    Pocket,
    /// 9.2: Adaptives 2D-Schruppen.
    Adaptive2D,
    Contour,
    Slot,
    Bore,
    Chamfer,
    Drill,
    /// 7: 3D wie Fusion.
    Adaptive3D,
    Pocket3D,
    Flat3D,
    Parallel3D,
    /// 8: 3D-Kontur, Spirale, Radial.
    Contour3D,
    Spiral,
    Radial,
    /// 10: Kreisförmig, Gewinde, Gravieren.
    Circular,
    Thread,
    Engrave,
    /// 15: HSC-Kontur, Hohlkehle, Horizontal, Projizieren.
    Scallop,
    Pencil,
    Horizontal,
    Project,
    /// 17 Teil 4: Steil & Flach.
    SteepShallow,
    /// 17 Teil 4: Entgraten.
    Deburr,
    /// 17 Teil 4: Ecken.
    Corner,
    /// 23: Projektion, Materialeinfahrt, Morph-Spirale, Morph, Leitkurven, Blend, Geodätische Linie.
    Trace,
    Ramp,
    MorphedSpiral,
    Morph,
    Flow,
    Blend,
    Geodesic,
}

impl OpKind {
    pub(crate) const ALL: [OpKind; 32] = [
        OpKind::Face,
        OpKind::Pocket,
        OpKind::Adaptive2D,
        OpKind::Contour,
        OpKind::Slot,
        OpKind::Bore,
        OpKind::Chamfer,
        OpKind::Drill,
        OpKind::Adaptive3D,
        OpKind::Pocket3D,
        OpKind::Flat3D,
        OpKind::Parallel3D,
        OpKind::Contour3D,
        OpKind::Spiral,
        OpKind::Radial,
        OpKind::Circular,
        OpKind::Thread,
        OpKind::Engrave,
        OpKind::Scallop,
        OpKind::Pencil,
        OpKind::Horizontal,
        OpKind::Project,
        OpKind::SteepShallow,
        OpKind::Deburr,
        OpKind::Corner,
        OpKind::Trace,
        OpKind::Ramp,
        OpKind::MorphedSpiral,
        OpKind::Morph,
        OpKind::Flow,
        OpKind::Blend,
        OpKind::Geodesic,
    ];

    /// 7: eine 3D-Strategie (rechnet am Modell des Setups).
    pub fn is_3d(self) -> bool {
        matches!(self, OpKind::Adaptive3D | OpKind::Pocket3D | OpKind::Flat3D | OpKind::Parallel3D | OpKind::Contour3D | OpKind::Spiral | OpKind::Radial | OpKind::Scallop | OpKind::Pencil | OpKind::SteepShallow | OpKind::Corner | OpKind::Horizontal | OpKind::Project) || self.guided().is_some()
    }

    /// 23: die sieben geführten Strategien (Kern: `ops::guided`).
    pub fn guided(self) -> Option<cam::program::GuidedPattern> {
        use cam::program::GuidedPattern as P;
        Some(match self {
            OpKind::Trace => P::Trace,
            OpKind::Ramp => P::Ramp,
            OpKind::MorphedSpiral => P::MorphedSpiral,
            OpKind::Morph => P::Morph,
            OpKind::Flow => P::Flow,
            OpKind::Blend => P::Blend,
            OpKind::Geodesic => P::Geodesic,
            _ => return None,
        })
    }

    pub fn of_guided(p: cam::program::GuidedPattern) -> OpKind {
        use cam::program::GuidedPattern as P;
        match p {
            P::Trace => OpKind::Trace,
            P::Ramp => OpKind::Ramp,
            P::MorphedSpiral => OpKind::MorphedSpiral,
            P::Morph => OpKind::Morph,
            P::Flow => OpKind::Flow,
            P::Blend => OpKind::Blend,
            P::Geodesic => OpKind::Geodesic,
        }
    }

    pub fn command(self) -> &'static str {
        match self {
            OpKind::Face => "cam.face",
            OpKind::Pocket => "cam.pocket",
            OpKind::Adaptive2D => "cam.adaptive2d",
            OpKind::Contour => "cam.contour",
            OpKind::Slot => "cam.slot",
            OpKind::Bore => "cam.bore",
            OpKind::Chamfer => "cam.chamfer",
            OpKind::Drill => "cam.drill",
            OpKind::Adaptive3D => "cam.adaptive3d",
            OpKind::Pocket3D => "cam.pocket3d",
            OpKind::Flat3D => "cam.flat",
            OpKind::Parallel3D => "cam.parallel",
            OpKind::Contour3D => "cam.contour3d",
            OpKind::Spiral => "cam.spiral",
            OpKind::Radial => "cam.radial",
            OpKind::Circular => "cam.circular",
            OpKind::Thread => "cam.thread",
            OpKind::Engrave => "cam.engrave",
            OpKind::Scallop => "cam.scallop",
            OpKind::SteepShallow => "cam.steep_shallow",
            OpKind::Corner => "cam.corner",
            OpKind::Deburr => "cam.deburr",
            OpKind::Pencil => "cam.pencil",
            OpKind::Horizontal => "cam.horizontal",
            OpKind::Project => "cam.project",
            OpKind::Trace => "cam.trace",
            OpKind::Ramp => "cam.ramp",
            OpKind::MorphedSpiral => "cam.morphed_spiral",
            OpKind::Morph => "cam.morph",
            OpKind::Flow => "cam.flow",
            OpKind::Blend => "cam.blend",
            OpKind::Geodesic => "cam.geodesic",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            OpKind::Face => "Planen",
            OpKind::Pocket => "2D-Tasche",
            OpKind::Adaptive2D => "Adaptives 2D-Schruppen",
            OpKind::Contour => "2D-Kontur",
            OpKind::Slot => "Nut",
            OpKind::Bore => "Bohrfräsen",
            OpKind::Chamfer => "2D-Fase",
            OpKind::Drill => "Bohren",
            OpKind::Adaptive3D => "Adaptives 3D-Schruppen",
            OpKind::Pocket3D => "3D-Versatz-Schruppen",
            OpKind::Flat3D => "Flach",
            OpKind::Parallel3D => "Parallel",
            OpKind::Contour3D => "3D-Kontur",
            OpKind::Spiral => "Spirale",
            OpKind::Radial => "Radial",
            OpKind::Circular => "Kreisförmig",
            OpKind::Thread => "Gewinde",
            OpKind::Engrave => "Gravieren",
            OpKind::Scallop => "HSC-Kontur",
            OpKind::SteepShallow => "Steil & Flach",
            OpKind::Corner => "Ecken",
            OpKind::Deburr => "Entgraten",
            OpKind::Pencil => "Hohlkehle",
            OpKind::Horizontal => "Horizontal",
            OpKind::Project => "Projizieren",
            OpKind::Trace => "Projektion",
            OpKind::Ramp => "Materialeinfahrt",
            OpKind::MorphedSpiral => "Morph-Spirale",
            OpKind::Morph => "Morph",
            OpKind::Flow => "Leitkurven",
            OpKind::Blend => "Blend",
            OpKind::Geodesic => "Geodätische Linie",
        }
    }

    fn from_command(id: &str) -> Option<Self> {
        OpKind::ALL.into_iter().find(|k| k.command() == id)
    }

    /// Whether a tool can do this operation (the core refuses the others).
    fn takes(self, kind: cam::ToolKind) -> bool {
        match self {
            OpKind::Drill => kind.drills(),
            OpKind::Chamfer | OpKind::Deburr => kind.chamfers(),
            OpKind::Thread => kind == cam::ToolKind::ThreadMill,
            OpKind::Engrave | OpKind::Trace => kind.engraves(),
            _ => kind.mills(),
        }
    }

    fn has_shape(self) -> bool {
        matches!(self, OpKind::Pocket | OpKind::Adaptive2D | OpKind::Contour | OpKind::Chamfer)
    }
}

const SHAPES: [&str; 4] = ["Kreis", "Rechteck", "Langloch", "Polygon"];
const SIDES: [&str; 3] = ["Außen", "Innen", "Auf der Linie"];
const SIDE_KEYS: [&str; 3] = ["outside", "inside", "on"];
const CYCLES: [&str; 3] = ["Spanbrechen (G73)", "Tieflochbohren (G83)", "Bohren (G81)"];
const CYCLE_KEYS: [&str; 3] = ["chip_break", "deep", "simple"];
const CHANGES: [&str; 3] = ["Manuell (Halt bei M6)", "Automatisch (Werkzeugwechsler)", "Eine Datei pro Werkzeug"];
const CHANGE_KEYS: [&str; 3] = ["manual", "automatic", "separate_files"];

/// The setup page's fields as typed.
#[derive(Clone, Debug, Default)]
struct SetupForm {
    size: [String; 3],
    clearance: String,
    retract: String,
}

/// One computed operation, ready to draw from above.
#[derive(Clone, Debug, Default)]
struct SimPath {
    /// Cutting moves as polylines (arcs made into short lines), work XY.
    cuts: Vec<Vec<[f64; 2]>>,
    rapids: Vec<[[f64; 2]; 2]>,
}

#[derive(Clone, Debug, Default)]
struct Sim {
    paths: Vec<(String, SimPath)>,
    stock: ([f64; 2], [f64; 2]),
    rows: Vec<String>,
    time: String,
    warnings: Vec<String>,
}

/// The panel's state: what is being typed. The program itself lives in the session.
#[derive(Clone, Debug)]
pub struct Panel {
    /// 29: Aktionen, die auf ihre Bahn warten.
    pub(crate) waiting: Option<crate::manufacture_busy::Waiting>,
    /// 29: die Bahnen im 3D-Fenster sind noch die alten.
    pub(crate) stale: bool,
    /// 29: Laufzeit (s) und Luftanteil (0…1) je Bearbeitung.
    pub(crate) op_times: BTreeMap<String, (f64, Option<f64>)>,
    /// 27: „Eigenen Schraubstock einrichten“ ist offen (steht vor allen anderen Fenstern).
    pub vise_wizard: Option<Box<crate::manufacture_vise::Wizard>>,
    pub page: Page,
    pub kind: OpKind,
    tool: Option<u32>,
    name: String,
    /// The operation being edited (its index), or a new one.
    replace: Option<usize>,
    shape: usize,
    side: usize,
    climb: bool,
    cycle: usize,
    tip_through: bool,
    fields: BTreeMap<&'static str, String>,
    setup: SetupForm,
    max_rpm: String,
    max_feed: String,
    rapid: String,
    /// 9.4: Eilgang je Achse und max. Eintauchvorschub (leer = wie Eilgang / keine Grenze).
    rapid_axes: [String; 3],
    /// A4: Beschleunigung X/Y/Z, mm/s².
    accel: [String; 3],
    max_plunge: String,
    /// 31: welche Fräse ([`MACHINES`]) und die Zahlen einer eigenen.
    own: OwnMachine,
    tool_change: usize,
    /// The last result: text and whether it is an error.
    message: Option<(String, bool)>,
    /// 17: die Warnungen der letzten Berechnung je Bearbeitung (Name → Texte), bleiben im
    /// Browser am Eintrag stehen (gelbes ⚠, Text beim Drüberfahren).
    pub(crate) op_warnings: BTreeMap<String, Vec<String>>,
    /// 17 (JAK, wie Fusions Auge): Bahnen dieser Bearbeitungen ausgeblendet.
    pub(crate) hidden_ops: std::collections::BTreeSet<String>,
    /// 17: kopierte Bearbeitung (zum Einfügen, auch in ein anderes Setup oder Teil).
    pub(crate) clipboard: Option<Value>,
    /// 17: Bearbeitung `i` wird umbenannt (Text im Feld).
    pub(crate) renaming: Option<(usize, String)>,
    /// 17 Teil 4: zugeklappte Ordner und der Ordner, der gerade umbenannt wird (alt, neu).
    pub(crate) closed_folders: std::collections::BTreeSet<String>,
    pub(crate) renaming_folder: Option<(String, String)>,
    /// 17 Teil 4: Vorlagenliste (aus `cam.template_library`) und die, die gerade gelöscht werden soll.
    pub(crate) templates: Option<Value>,
    /// 17 Teil 4: Mehrfachauswahl im Browser (Cmd/Strg + Klick).
    pub(crate) multi: std::collections::BTreeSet<String>,
    pub(crate) deleting_template: Option<String>,
    sim: Option<Sim>,
    /// Which simulated operation is highlighted (all with `None`).
    highlight: Option<usize>,
    /// Solid JAK: Rohteil-Nullpunkt im Modell (Welt): linke vordere obere Ecke des Körpers.
    origin: Option<[f64; 3]>,
    /// Dicke des Rohteils aus dem Modell (für Durchgangslöcher).
    thickness: Option<f64>,
    /// Solid JAK 5d: Werkzeugwege fürs 3D-Fenster (Welt, mm): Punktzug und ob Eilgang.
    view3d: Vec<(Vec<[f64; 3]>, u8, String)>,
    /// 9.1: Werkzeug je Bearbeitung (an ihrem Startpunkt gezeigt, wenn sie angeklickt ist).
    view_tools: Vec<ViewTool>,
    /// 5e: im Fertigen-Browser angeklickte Bearbeitung (Name) – ihre Bahn wird hervorgehoben.
    picked_op: Option<String>,
    /// 6a: der Setup-Dialog wie in Fusion („SETUP : SETUP1“), solange er offen ist.
    pub(crate) setup_dialog: Option<crate::manufacture_setup::SetupDialog>,
    /// 6c: der Bearbeitungsdialog wie in Fusion („2D-TASCHE : 2D-TASCHE1“), solange er offen ist.
    pub(crate) op_dialog: Option<crate::manufacture_op::OpDialog>,
    /// 9.3 (Punkt 14): der angedockte Dialog hat die Ansicht schon einmal neben sich gerückt.
    dock_fitted: bool,
    /// 7: die Simulation mit Abspielleiste und Abtrag (AKTIONEN → Simulieren).
    pub(crate) sim3d: Option<Box<crate::manufacture_sim::SimView>>,
    /// Das alte Fenster „Fertigen“ (6 Seiten) ist offen. Im Arbeitsbereich CAM JAK steht sonst
    /// nur der Browser links, wie in Fusion.
    pub(crate) window: bool,
    /// 8 (6d): offenes Bibliotheksfenster (Werkzeuge, Maschine).
    pub(crate) library: Option<Library>,
    /// 17 Teil 3: der Postprozess-Dialog.
    pub(crate) post_dialog: Option<crate::manufacture_post::PostDialog>,
    /// 28: das Einrichteblatt, das gerade entsteht.
    pub(crate) sheet: Option<crate::manufacture_sheet::SheetJob>,
    /// 17 Teil 4: Manuelle NC.
    pub(crate) manual_dialog: Option<crate::manufacture_manual::ManualDialog>,
    /// 23: WKS antasten.
    pub(crate) probe_dialog: Option<crate::manufacture_probe::ProbeDialog>,
    /// 17 Teil 4: Muster.
    pub(crate) pattern_dialog: Option<crate::manufacture_pattern::PatternDialog>,
    /// 17 Teil 4: Bahn bearbeiten.
    pub(crate) path_edit: Option<crate::manufacture_edit::EditDialog>,
    /// 8: Werkzeugbibliothek wie Fusion.
    pub(crate) tools_view: crate::manufacture_tools::ToolLibraryView,
    /// 9.1: zu welchem Entwurf (Tab-Nummer) der Browser gehört. Wechselt der Entwurf (Neuer
    /// Entwurf, Schließen ohne Speichern, anderer Tab), wird alles neu aufgebaut – vorher blieben
    /// die Werkzeugbahnen des alten Teils stehen.
    doc_tab: u64,
    /// 9.1: Schraubstock, Distanzblöcke und Tisch in der normalen CAM-Ansicht (ohne Simulation),
    /// mit „Ausrichten“ per Rechtsklick.
    pub(crate) fixturing: Option<crate::manufacture_sim::Fixturing>,
    /// Was zuletzt als Szene gezeigt wurde (neu bauen, wenn es sich ändert).
    fix_key: String,
    /// 16: das gedrehte Teil steht gerade im Modellfenster (statt des Modells).
    turned_shown: bool,
    /// 9.1: Setup im Browser angeklickt – Rohteil halbdurchsichtig zeigen (wie Fusion).
    pub(crate) picked_setup: bool,
    /// 9.2: Augen-Symbol „Spannmittel“ im Browser.
    pub(crate) show_fixture: bool,
    /// 9.1: Stand des Programms, zu dem die Bahnen im 3D-Fenster gerechnet sind (ändert es sich
    /// anders als über den Browser – Rückgängig, Steuerung von außen –, werden sie neu gerechnet).
    paths_stamp: u64,
}

fn default_fields() -> BTreeMap<&'static str, String> {
    let mut f = BTreeMap::new();
    for (k, v) in [
        ("depth", "1"),
        ("top", ""),
        ("stepdown", ""),
        ("stepover", ""),
        ("overrun", "2"),
        ("stock_to_leave", "0"),
        ("ramp_angle", "2"),
        ("cx", "50"),
        ("cy", "50"),
        ("d", "20"),
        ("x0", "10"),
        ("y0", "10"),
        ("x1", "60"),
        ("y1", "40"),
        ("r", "0"),
        ("ax", "10"),
        ("ay", "20"),
        ("bx", "60"),
        ("by", "20"),
        ("w", "10"),
        ("sax", "20"),
        ("say", "20"),
        ("sbx", "60"),
        ("sby", "20"),
        ("points", "0 0\n50 0\n50 30\n0 30"),
        ("holes", "20 20\n80 20"),
        ("diameter", "12"),
        ("pitch", ""),
        ("peck", ""),
        ("width", "0,5"),
        ("tip_offset", "0,5"),
        ("spindle_rpm", ""),
        ("feed", ""),
        ("plunge_feed", ""),
    ] {
        f.insert(k, v.to_string());
    }
    f
}

/// A number as the fields show it: German decimal comma, no needless zeros.
pub(crate) fn num_text(x: f64) -> String {
    let s = format!("{x:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.replace('.', ",")
}

impl Panel {
    pub(crate) fn new(app: &mut SolveApp) -> Self {
        let mut p = Panel {
            waiting: None,
            stale: false,
            op_times: BTreeMap::new(),
            vise_wizard: None,
            page: Page::Setup,
            kind: OpKind::Face,
            tool: None,
            name: String::new(),
            replace: None,
            shape: 1,
            side: 0,
            climb: true,
            cycle: 0,
            tip_through: false,
            fields: default_fields(),
            setup: SetupForm::default(),
            max_rpm: String::new(),
            max_feed: String::new(),
            rapid: String::new(),
            rapid_axes: Default::default(),
            accel: Default::default(),
            max_plunge: String::new(),
            own: OwnMachine::default(),
            tool_change: 0,
            message: None,
            op_warnings: BTreeMap::new(),
            hidden_ops: Default::default(),
            closed_folders: Default::default(),
            renaming_folder: None,
            templates: None,
            multi: Default::default(),
            deleting_template: None,
            clipboard: None,
            renaming: None,
            sim: None,
            highlight: None,
            origin: None,
            thickness: None,
            view3d: Vec::new(),
            view_tools: Vec::new(),
            picked_op: None,
            setup_dialog: None,
            op_dialog: None,
            dock_fitted: false,
            sim3d: None,
            window: false,
            library: None,
            post_dialog: None,
            sheet: None,
            manual_dialog: None,
            probe_dialog: None,
            pattern_dialog: None,
            path_edit: None,
            tools_view: Default::default(),
            doc_tab: app.docs.active_tab(),
            fixturing: None,
            fix_key: String::new(),
            turned_shown: false,
            picked_setup: false,
            show_fixture: true,
            paths_stamp: 0,
        };
        p.load_setup(app);
        p
    }

    /// 29: Laufzeit (s) und Luftanteil einer Bearbeitung; ein Muster zählt alle Kopien.
    pub(crate) fn time_of(&self, name: &str) -> Option<(f64, Option<f64>)> {
        let copy = format!("{name} [");
        let mut all = self.op_times.iter().filter(|(n, _)| *n == name || n.starts_with(&copy)).map(|(_, t)| *t);
        let first = all.next()?;
        Some(all.fold(first, |(s, a), (t, b)| (s + t, a.zip(b).map(|(a, b)| (a * s + b * t) / (s + t).max(1e-9)))))
    }

    /// The setup and machine fields from the program.
    fn load_setup(&mut self, app: &mut SolveApp) {
        let st = app.session.cam.get_or_insert_with(solidcraft_engine::cmd::manufacture::fresh_cam);
        let s = &st.program.setup;
        let size = s.stock.size();
        self.setup = SetupForm {
            size: [num_text(size[0]), num_text(size[1]), num_text(size[2])],
            clearance: num_text(s.clearance),
            retract: num_text(s.retract),
        };
        let m = st.program.machine.clone();
        self.load_machine(&m, solidcraft_engine::cmd::own_machine::get().is_some());
    }

    /// 31: die Felder zur Maschine `m`; `known`: auf diesem Rechner ist eine Fräse eingetragen.
    fn load_machine(&mut self, m: &cam::Machine, known: bool) {
        self.max_rpm = num_text(m.max_rpm);
        self.max_feed = num_text(m.max_feed);
        self.rapid = num_text(m.rapid);
        self.rapid_axes = match m.rapid_axes {
            Some(v) => v.map(num_text),
            None => Default::default(),
        };
        self.accel = match m.accel {
            Some(v) => v.map(num_text),
            None => Default::default(),
        };
        self.max_plunge = m.max_plunge.map(num_text).unwrap_or_default();
        self.own = OwnMachine::of(m, known);
        self.tool_change = match m.tool_change {
            cam::ToolChangeMode::ManualStop => 0,
            cam::ToolChangeMode::Automatic => 1,
            cam::ToolChangeMode::SeparateFiles => 2,
        };
    }

    /// Start a new operation of `kind`, with the first tool that can do it.
    fn new_operation(&mut self, app: &SolveApp, kind: OpKind) {
        self.kind = kind;
        self.replace = None;
        self.name.clear();
        self.tool = default_tool(app, kind);
        if kind == OpKind::Chamfer {
            self.shape = 1;
        }
    }

    /// Fill the form from operation `index` to change it.
    fn edit(&mut self, app: &SolveApp, index: usize) {
        let Some(op) = app.session.cam.as_ref().and_then(|c| c.program.operations.get(index)).cloned() else { return };
        let set = |f: &mut BTreeMap<&'static str, String>, k: &'static str, v: Option<f64>| {
            f.insert(k, v.map(num_text).unwrap_or_default());
        };
        let f = &mut self.fields;
        set(f, "top", None);
        set(f, "stepdown", None);
        set(f, "stepover", None);
        set(f, "spindle_rpm", op.spindle_rpm);
        set(f, "feed", op.feed);
        set(f, "plunge_feed", op.plunge_feed);
        let points = |pts: &[[f64; 2]]| pts.iter().map(|p| format!("{} {}", num_text(p[0]), num_text(p[1]))).collect::<Vec<_>>().join("\n");
        let mut shape = None;
        let kind = match &op.kind {
            cam::OperationKind::Facing(p) => {
                set(f, "top", p.top);
                set(f, "depth", Some(p.depth));
                set(f, "stepdown", p.stepdown);
                set(f, "stepover", p.stepover.map(|s| s * 100.0));
                set(f, "overrun", Some(p.overrun));
                OpKind::Face
            }
            cam::OperationKind::Drilling(p) => {
                f.insert("holes", points(&p.holes));
                set(f, "top", p.top);
                set(f, "depth", Some(p.depth));
                set(f, "peck", p.peck);
                self.tip_through = p.tip_through;
                self.cycle = match p.cycle {
                    cam::toolpath::DrillCycle::ChipBreak => 0,
                    cam::toolpath::DrillCycle::Deep => 1,
                    cam::toolpath::DrillCycle::Simple => 2,
                };
                OpKind::Drill
            }
            cam::OperationKind::Contour2D(p) => {
                shape = Some(p.shape.clone());
                set(f, "top", p.top);
                set(f, "depth", Some(p.depth));
                set(f, "stepdown", p.stepdown);
                set(f, "stock_to_leave", Some(p.stock_to_leave));
                set(f, "ramp_angle", Some(p.ramp_angle));
                self.side = side_index(p.side);
                self.climb = p.climb;
                OpKind::Contour
            }
            cam::OperationKind::Pocket2D(p) => {
                shape = Some(p.shape.clone());
                set(f, "top", p.top);
                set(f, "depth", Some(p.depth));
                set(f, "stepdown", p.stepdown);
                set(f, "stepover", p.stepover.map(|s| s * 100.0));
                set(f, "stock_to_leave", Some(p.stock_to_leave));
                set(f, "ramp_angle", Some(p.ramp_angle));
                OpKind::Pocket
            }
            cam::OperationKind::Adaptive2D(p) => {
                shape = Some(p.shape.clone());
                set(f, "top", p.top);
                set(f, "depth", Some(p.depth));
                set(f, "stepdown", p.stepdown);
                set(f, "stepover", p.stepover);
                set(f, "stock_to_leave", Some(p.stock_to_leave));
                set(f, "ramp_angle", Some(p.ramp_angle));
                OpKind::Adaptive2D
            }
            cam::OperationKind::Slot(p) => {
                for (k, v) in [("ax", p.a[0]), ("ay", p.a[1]), ("bx", p.b[0]), ("by", p.b[1])] {
                    set(f, k, Some(v));
                }
                set(f, "top", p.top);
                set(f, "depth", Some(p.depth));
                set(f, "stepdown", p.stepdown);
                set(f, "ramp_angle", Some(p.ramp_angle));
                OpKind::Slot
            }
            cam::OperationKind::Bore(p) => {
                f.insert("holes", points(&p.holes));
                set(f, "diameter", Some(p.diameter));
                set(f, "top", p.top);
                set(f, "depth", Some(p.depth));
                set(f, "pitch", p.pitch);
                set(f, "stock_to_leave", Some(p.stock_to_leave));
                OpKind::Bore
            }
            cam::OperationKind::Chamfer2D(p) => {
                shape = Some(p.shape.clone());
                set(f, "top", p.top);
                set(f, "width", Some(p.width));
                set(f, "tip_offset", Some(p.tip_offset));
                set(f, "ramp_angle", Some(p.ramp_angle));
                self.side = side_index(p.side);
                self.climb = p.climb;
                OpKind::Chamfer
            }
            // 7: 3D nur im Dialog.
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
            // 10: nur im Dialog.
            cam::OperationKind::Circular(_) => OpKind::Circular,
            cam::OperationKind::Thread(_) => OpKind::Thread,
            cam::OperationKind::Engrave(_) => OpKind::Engrave,
            cam::OperationKind::Project(_) => OpKind::Project,
            cam::OperationKind::Deburr(_) => OpKind::Deburr,
            cam::OperationKind::Guided(p) => OpKind::of_guided(p.pattern),
            // 17 Teil 4: Manuelle NC hat ihren eigenen Dialog.
            cam::OperationKind::ManualNc(_) | cam::OperationKind::Pattern(_) => return,
        };
        match shape {
            Some(cam::Shape::Circle { center, diameter }) => {
                self.shape = 0;
                set(f, "cx", Some(center[0]));
                set(f, "cy", Some(center[1]));
                set(f, "d", Some(diameter));
            }
            Some(cam::Shape::Rect { min, max, corner_radius }) => {
                self.shape = 1;
                for (k, v) in [("x0", min[0]), ("y0", min[1]), ("x1", max[0]), ("y1", max[1]), ("r", corner_radius)] {
                    set(f, k, Some(v));
                }
            }
            Some(cam::Shape::Slot { a, b, width }) => {
                self.shape = 2;
                for (k, v) in [("sax", a[0]), ("say", a[1]), ("sbx", b[0]), ("sby", b[1]), ("w", width)] {
                    set(f, k, Some(v));
                }
            }
            Some(cam::Shape::Polygon { points: pts }) => {
                self.shape = 3;
                f.insert("points", points(&pts));
            }
            None => {}
        }
        self.kind = kind;
        self.tool = Some(op.tool);
        self.name = op.name.clone();
        self.replace = Some(index);
        self.page = Page::Operation;
    }

    /// The command and its parameters for the operation in the form, or what is wrong.
    fn params(&self) -> Result<Value, String> {
        let mut p = Map::new();
        let tool = self.tool.ok_or("Kein passendes Werkzeug gewählt")?;
        p.insert("tool".into(), json!(tool));
        if !self.name.trim().is_empty() {
            p.insert("name".into(), json!(self.name.trim()));
        }
        if let Some(i) = self.replace {
            p.insert("replace".into(), json!(i));
        }
        let num = |key: &'static str, label: &str, required: bool, factor: f64, p: &mut Map<String, Value>| -> Result<(), String> {
            let text = self.fields.get(key).map(String::as_str).unwrap_or("").trim();
            if text.is_empty() {
                return if required { Err(format!("{label} fehlt")) } else { Ok(()) };
            }
            let v = ui_kit::parse_number(text).ok_or_else(|| format!("{label}: „{text}“ ist keine Zahl"))?;
            p.insert(key.into(), json!(v * factor));
            Ok(())
        };
        for (k, l) in [("spindle_rpm", "Drehzahl"), ("feed", "Vorschub"), ("plunge_feed", "Eintauchvorschub"), ("top", "Oberkante")] {
            num(k, l, false, 1.0, &mut p)?;
        }
        match self.kind {
            OpKind::Face => {
                num("depth", "Abtrag", true, 1.0, &mut p)?;
                num("stepdown", "Zustellung", false, 1.0, &mut p)?;
                num("stepover", "Seitliche Zustellung", false, 0.01, &mut p)?;
                num("overrun", "Überlauf", false, 1.0, &mut p)?;
            }
            OpKind::Adaptive2D => {
                num("depth", "Tiefe", true, 1.0, &mut p)?;
                num("stepdown", "Zustellung", false, 1.0, &mut p)?;
                num("stepover", "Optimale Last", false, 1.0, &mut p)?;
                num("stock_to_leave", "Aufmaß", false, 1.0, &mut p)?;
                num("ramp_angle", "Rampenwinkel", false, 1.0, &mut p)?;
            }
            OpKind::Pocket => {
                num("depth", "Tiefe", true, 1.0, &mut p)?;
                num("stepdown", "Zustellung", false, 1.0, &mut p)?;
                num("stepover", "Seitliche Zustellung", false, 0.01, &mut p)?;
                num("stock_to_leave", "Aufmaß", false, 1.0, &mut p)?;
                num("ramp_angle", "Rampenwinkel", false, 1.0, &mut p)?;
            }
            OpKind::Contour => {
                num("depth", "Tiefe", true, 1.0, &mut p)?;
                num("stepdown", "Zustellung", false, 1.0, &mut p)?;
                num("stock_to_leave", "Aufmaß", false, 1.0, &mut p)?;
                num("ramp_angle", "Rampenwinkel", false, 1.0, &mut p)?;
                p.insert("side".into(), json!(SIDE_KEYS.get(self.side).copied().unwrap_or("outside")));
                p.insert("climb".into(), json!(self.climb));
            }
            OpKind::Slot => {
                let a = [self.number("ax", "A X")?, self.number("ay", "A Y")?];
                let b = [self.number("bx", "B X")?, self.number("by", "B Y")?];
                p.insert("a".into(), json!(a));
                p.insert("b".into(), json!(b));
                num("depth", "Tiefe", true, 1.0, &mut p)?;
                num("stepdown", "Zustellung", false, 1.0, &mut p)?;
                num("ramp_angle", "Rampenwinkel", false, 1.0, &mut p)?;
            }
            OpKind::Bore => {
                p.insert("holes".into(), json!(self.point_list("holes", "Bohrungen")?));
                num("diameter", "Durchmesser", true, 1.0, &mut p)?;
                num("depth", "Tiefe", true, 1.0, &mut p)?;
                num("pitch", "Steigung", false, 1.0, &mut p)?;
                num("stock_to_leave", "Aufmaß", false, 1.0, &mut p)?;
            }
            OpKind::Chamfer => {
                num("width", "Fasenbreite", true, 1.0, &mut p)?;
                num("tip_offset", "Spitzenabstand", false, 1.0, &mut p)?;
                num("ramp_angle", "Rampenwinkel", false, 1.0, &mut p)?;
                p.insert("side".into(), json!(if self.side == 1 { "inside" } else { "outside" }));
                p.insert("climb".into(), json!(self.climb));
            }
            OpKind::Drill => {
                p.insert("holes".into(), json!(self.point_list("holes", "Bohrungen")?));
                num("depth", "Tiefe", true, 1.0, &mut p)?;
                num("peck", "Zustellung pro Hub", false, 1.0, &mut p)?;
                p.insert("cycle".into(), json!(CYCLE_KEYS.get(self.cycle).copied().unwrap_or("chip_break")));
                p.insert("tip_through".into(), json!(self.tip_through));
            }
            OpKind::Adaptive3D | OpKind::Pocket3D | OpKind::Flat3D | OpKind::Parallel3D | OpKind::Contour3D | OpKind::Spiral | OpKind::Radial | OpKind::Circular | OpKind::Thread | OpKind::Engrave | OpKind::Scallop | OpKind::Pencil | OpKind::SteepShallow | OpKind::Corner | OpKind::Horizontal | OpKind::Project | OpKind::Deburr | OpKind::Trace | OpKind::Ramp | OpKind::MorphedSpiral | OpKind::Morph | OpKind::Flow | OpKind::Blend | OpKind::Geodesic => {
                return Err("3D-Bearbeitungen bitte über ihren Dialog (FRÄSEN → 3D)".into());
            }
        }
        if self.kind.has_shape() {
            p.insert("shape".into(), self.shape_params()?);
        }
        Ok(Value::Object(p))
    }

    fn number(&self, key: &str, label: &str) -> Result<f64, String> {
        let text = self.fields.get(key).map(String::as_str).unwrap_or("").trim();
        ui_kit::parse_number(text).ok_or_else(|| if text.is_empty() { format!("{label} fehlt") } else { format!("{label}: „{text}“ ist keine Zahl") })
    }

    /// Points typed one per line, X and Y separated by a space or `;` (`15 32`, `12,5; 20`).
    fn point_list(&self, key: &str, label: &str) -> Result<Vec<[f64; 2]>, String> {
        let text = self.fields.get(key).map(String::as_str).unwrap_or("");
        let mut out = Vec::new();
        for (n, line) in text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
            let parts: Vec<&str> = line.split(|c: char| c == ';' || c.is_whitespace()).filter(|s| !s.is_empty()).collect();
            match parts.as_slice() {
                [x, y] => match (ui_kit::parse_number(x), ui_kit::parse_number(y)) {
                    (Some(x), Some(y)) => out.push([x, y]),
                    _ => return Err(format!("{label}, Zeile {}: „{line}“ sind keine zwei Zahlen", n + 1)),
                },
                _ => return Err(format!("{label}, Zeile {}: X und Y mit Leerzeichen trennen", n + 1)),
            }
        }
        if out.is_empty() {
            return Err(format!("{label}: mindestens einen Punkt eingeben"));
        }
        Ok(out)
    }

    fn shape_params(&self) -> Result<Value, String> {
        Ok(match self.shape {
            0 => json!({"type": "circle", "center": [self.number("cx", "Mitte X")?, self.number("cy", "Mitte Y")?], "diameter": self.number("d", "Durchmesser")?}),
            1 => json!({"type": "rect", "min": [self.number("x0", "X von")?, self.number("y0", "Y von")?],
                        "max": [self.number("x1", "X bis")?, self.number("y1", "Y bis")?], "corner_radius": self.number("r", "Eckradius")?}),
            2 => json!({"type": "slot", "a": [self.number("sax", "A X")?, self.number("say", "A Y")?],
                        "b": [self.number("sbx", "B X")?, self.number("sby", "B Y")?], "width": self.number("w", "Breite")?}),
            _ => json!({"type": "polygon", "points": self.point_list("points", "Eckpunkte")?}),
        })
    }

    fn setup_params(&self) -> Result<Value, String> {
        let n = |text: &str, label: &str| ui_kit::parse_number(text.trim()).ok_or_else(|| format!("{label}: „{}“ ist keine Zahl", text.trim()));
        let s = &self.setup;
        Ok(json!({
            "clearance": n(&s.clearance, "Sicherheitshöhe")?,
            "retract": n(&s.retract, "Rückzugshöhe")?,
        }))
    }

    fn machine_params(&self) -> Result<Value, String> {
        let n = |text: &str, label: &str| ui_kit::parse_number(text.trim()).ok_or_else(|| format!("{label}: „{}“ ist keine Zahl", text.trim()));
        // 9.4: Eilgang X/Y/Z nur alle drei oder keiner; Eintauchen leer = keine Grenze.
        let filled = self.rapid_axes.iter().filter(|t| !t.trim().is_empty()).count();
        let axes = match filled {
            0 => Value::Null,
            3 => json!([n(&self.rapid_axes[0], "Eilgang X")?, n(&self.rapid_axes[1], "Eilgang Y")?, n(&self.rapid_axes[2], "Eilgang Z")?]),
            _ => return Err("Eilgang X/Y/Z: alle drei ausfüllen oder alle leer lassen.".into()),
        };
        let plunge = if self.max_plunge.trim().is_empty() { Value::Null } else { json!(n(&self.max_plunge, "Max. Eintauchvorschub")?) };
        let accel = match self.accel.iter().filter(|t| !t.trim().is_empty()).count() {
            0 => Value::Null,
            3 => json!([n(&self.accel[0], "Beschleunigung X")?, n(&self.accel[1], "Beschleunigung Y")?, n(&self.accel[2], "Beschleunigung Z")?]),
            _ => return Err("Beschleunigung X/Y/Z: alle drei ausfüllen oder alle leer lassen.".into()),
        };
        let mut v = json!({
            "keep": true,
            "max_rpm": n(&self.max_rpm, "Max. Drehzahl")?,
            "max_feed": n(&self.max_feed, "Max. Vorschub")?,
            "rapid": n(&self.rapid, "Eilgang")?,
            "rapid_axes": axes,
            "accel": accel,
            "max_plunge": plunge,
            "tool_change": CHANGE_KEYS.get(self.tool_change).copied().unwrap_or("manual"),
        });
        if let (Some(v), Value::Object(own)) = (v.as_object_mut(), self.own.params()?) {
            v.extend(own);
        }
        Ok(v)
    }
}

/// 31: die Fräsen zur Auswahl.
const MACHINES: [&str; 3] = ["Bitte wählen …", "Eigene Fräse", "JAK Fräse (mit 3D-Modell)"];

/// 31: die Felder der eigenen Fräse.
#[derive(Clone, Debug, Default)]
struct OwnMachine {
    /// Platz in [`MACHINES`].
    pick: usize,
    name: String,
    /// Verfahrwege X/Y/Z, von und bis.
    travel: [[String; 2]; 3],
    table: [String; 2],
    /// Bei Maschinen-Null: Abstand zur linken und vorderen Tischkante, Nase über dem Tisch.
    spindle: [String; 3],
    head: String,
}

impl OwnMachine {
    /// Die Felder zu `m`. `known`: auf diesem Rechner ist eine Fräse eingetragen.
    fn of(m: &cam::Machine, known: bool) -> OwnMachine {
        match &m.frame {
            None => OwnMachine { pick: if known { 2 } else { 0 }, ..OwnMachine::default() },
            Some(f) => OwnMachine {
                pick: 1,
                name: m.name.clone(),
                travel: [m.x, m.y, m.z].map(|t| [num_text(t.min), num_text(t.max)]),
                table: f.table.map(num_text),
                spindle: f.spindle.map(num_text),
                head: if f.head > 0.0 { num_text(f.head) } else { String::new() },
            },
        }
    }

    fn params(&self) -> Result<Value, String> {
        let n = |text: &str, label: String| match text.trim() {
            "" => Err(format!("{label}: bitte eintragen")),
            t => ui_kit::parse_number(t).ok_or_else(|| format!("{label}: „{t}“ ist keine Zahl")),
        };
        match self.pick {
            0 => Err("Welche Fräse hast du? Oben auswählen.".into()),
            2 => Ok(json!({"kind": "jak"})),
            _ => {
                if self.name.trim().is_empty() {
                    return Err("Name der Fräse: bitte eintragen".into());
                }
                let mut travel = [[0.0; 2]; 3];
                for (i, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
                    travel[i] = [n(&self.travel[i][0], format!("Verfahrweg {axis} von"))?, n(&self.travel[i][1], format!("Verfahrweg {axis} bis"))?];
                    if travel[i][1] <= travel[i][0] {
                        return Err(format!("Verfahrweg {axis}: „bis“ muss größer sein als „von“"));
                    }
                }
                let table = [n(&self.table[0], "Tisch X".into())?, n(&self.table[1], "Tisch Y".into())?];
                let mut spindle = [0.0, 0.0, n(&self.spindle[2], "Spindelnase über dem Tisch".into())?];
                for (i, edge) in ["linken", "vorderen"].into_iter().enumerate() {
                    // Leer: der Verfahrweg liegt mittig über dem Tisch.
                    spindle[i] = match self.spindle[i].trim() {
                        "" => (table[i] - travel[i][0] - travel[i][1]) / 2.0,
                        t => n(t, format!("Abstand zur {edge} Tischkante"))?,
                    };
                }
                let head = if self.head.trim().is_empty() { 0.0 } else { n(&self.head, "Breite des Spindelkopfs".into())? };
                Ok(json!({"kind": "own", "name": self.name.trim(), "x": travel[0], "y": travel[1], "z": travel[2], "table": table, "spindle": spindle, "head": head}))
            }
        }
    }
}

fn side_index(side: cam::Side) -> usize {
    match side {
        cam::Side::Outside => 0,
        cam::Side::Inside => 1,
        cam::Side::On => 2,
    }
}

/// (T number, "T3 Schaftfräser Ø10 …") of the tools that can do `kind`.
/// 17: Werkzeugwahl aus dem Standard (noch nicht im Teil): Nummer + dieser Wert.
pub const STANDARD_PICK: u32 = 1_000_000;

pub(crate) fn tools_for(app: &SolveApp, kind: OpKind) -> Vec<(u32, String)> {
    let Some(st) = app.session.cam.as_ref() else { return Vec::new() };
    let label = |t: &cam::Tool| if t.description.trim().is_empty() { format!("{} Ø{}", t.kind.label(), num_text(t.diameter)) } else { t.description.clone() };
    let mut out: Vec<(u32, String)> = st.tools.tools.iter().filter(|t| kind.takes(t.kind)).map(|t| (t.number, format!("T{} · {}", t.number, label(t)))).collect();
    // 17: darunter die Standardwerkzeuge, die das Teil noch nicht hat (gekennzeichnet).
    let standard = cam::ToolLibrary::standard(st.program.machine.max_rpm);
    for t in standard.tools.iter().filter(|t| kind.takes(t.kind)) {
        let have = st.tools.tools.iter().any(|o| o.kind == t.kind && (o.diameter - t.diameter).abs() < 1e-6 && o.description == t.description);
        if !have {
            out.push((STANDARD_PICK + t.number, format!("Standard · {} (nicht in Meine Werkzeuge)", label(t))));
        }
    }
    out
}

/// Vorgeschlagenes Werkzeug: beim Planen der größte passende Fräser, sonst das erste passende.
pub(crate) fn default_tool(app: &SolveApp, kind: OpKind) -> Option<u32> {
    let st = app.session.cam.as_ref()?;
    let mut fit = st.tools.tools.iter().filter(|t| kind.takes(t.kind));
    // 21 (Analyse B2): wie Fusion das zuletzt benutzte Werkzeug, wenn es für diese Strategie
    // taugt (vorher immer T1).
    let last = st.program.operations.iter().rev().filter_map(|o| st.tools.tools.iter().find(|t| t.number == o.tool)).find(|t| kind.takes(t.kind));
    let ball_kind = matches!(kind, OpKind::Parallel3D | OpKind::Spiral | OpKind::Radial | OpKind::Scallop | OpKind::Pencil | OpKind::SteepShallow | OpKind::Corner | OpKind::Project | OpKind::Trace | OpKind::Ramp | OpKind::MorphedSpiral | OpKind::Morph | OpKind::Flow | OpKind::Blend | OpKind::Geodesic);
    if let Some(l) = last
        && !matches!(kind, OpKind::Face | OpKind::Drill | OpKind::Thread | OpKind::Deburr)
        && (!ball_kind || l.kind == cam::ToolKind::BallEndMill)
        && (kind != OpKind::Engrave || l.kind == cam::ToolKind::Engraver)
    {
        return Some(l.number);
    }
    // 7: Parallel-Schlichten am liebsten mit Kugelfräser.
    if matches!(kind, OpKind::Parallel3D | OpKind::Spiral | OpKind::Radial | OpKind::Scallop | OpKind::Pencil | OpKind::SteepShallow | OpKind::Corner | OpKind::Project | OpKind::Trace | OpKind::Ramp | OpKind::MorphedSpiral | OpKind::Morph | OpKind::Flow | OpKind::Blend | OpKind::Geodesic)
        && let Some(b) = st.tools.tools.iter().find(|t| t.kind == cam::ToolKind::BallEndMill)
    {
        return Some(b.number);
    }
    // 10: Gravieren am liebsten mit einer Spitze (27: Gravierstichel zuerst).
    let first = |k: cam::ToolKind| st.tools.tools.iter().find(|t| t.kind == k);
    if kind == OpKind::Engrave
        && let Some(c) = first(cam::ToolKind::Engraver).or_else(|| first(cam::ToolKind::ChamferMill)).or_else(|| first(cam::ToolKind::Countersink))
    {
        return Some(c.number);
    }
    if kind == OpKind::Face {
        fit.max_by(|a, b| a.diameter.total_cmp(&b.diameter)).map(|t| t.number)
    } else {
        fit.next().map(|t| t.number)
    }
}

/// Rohteil aus einem Körper (`body`, sonst der erste sichtbare): Größe X/Y/Z und die linke
/// vordere obere Ecke (Welt) als Nullpunkt.
fn stock_from_model(app: &SolveApp, body: Option<&str>) -> Result<([f64; 3], [f64; 3]), String> {
    let st = app.session.world_state().map_err(|e| e.to_string())?;
    let b = match body {
        Some(n) => st.body(n),
        None => st.bodies.first(),
    }
    .ok_or("Kein Körper im Modell. Erst das Teil zeichnen.")?;
    let mesh = b.mesh();
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in &mesh.positions {
        for (i, v) in [p.x, p.y, p.z].into_iter().enumerate() {
            lo[i] = lo[i].min(v);
            hi[i] = hi[i].max(v);
        }
    }
    if !lo.iter().chain(&hi).all(|v| v.is_finite()) {
        return Err("Der Körper hat keine Größe.".into());
    }
    let r = |v: f64| (v * 1000.0).round() / 1000.0;
    Ok(([r(hi[0] - lo[0]), r(hi[1] - lo[1]), r(hi[2] - lo[2])], [lo[0], lo[1], hi[2]]))
}

impl Panel {
    /// Kontur aus der angeklickten Kante (Fusion „Taschenauswahl“): Form, Lage und Tiefe ins Formular.
    fn pick_contour(&mut self, app: &SolveApp) -> Result<(), String> {
        let (body, index) = app
            .session
            .selection
            .iter()
            .find_map(|s| match s {
                solidcraft_engine::Sel::Edge { body, index, .. } => Some((body.clone(), *index)),
                _ => None,
            })
            .ok_or("Erst eine Kante am Modell anklicken (Rand vom Loch oder der Tasche).")?;
        // 6a: Nullpunkt, Rohteil-Oberkante und Modell-Ober-/Unterkante aus dem Setup (Werkstück-Koordinaten).
        let su = app.session.cam.as_ref().map(|c| c.program.setup.clone()).filter(|su| su.model_body.is_some());
        let (origin, stock_top, model_top, model_bottom) = match &su {
            Some(su) => {
                let o = su.origin_world;
                let e = crate::manufacture_setup::extent(app, &body).ok_or("Körper nicht gefunden")?;
                (o, su.stock.top(), e.max[2] - o[2], e.min[2] - o[2])
            }
            None => {
                if self.origin.is_none() {
                    let (size, origin) = stock_from_model(app, Some(&body))?;
                    self.origin = Some(origin);
                    self.thickness = Some(size[2]);
                    self.setup.size = size.map(num_text);
                }
                let o = self.origin.ok_or("Kein Nullpunkt")?;
                (o, 0.0, 0.0, -self.thickness.unwrap_or(0.0))
            }
        };
        let st = app.session.world_state().map_err(|e| e.to_string())?;
        let mesh = st.body(&body).ok_or("Körper nicht gefunden")?.mesh();
        let edges: Vec<Vec<[f64; 3]>> = mesh.edges.iter().map(|e| e.iter().map(|p| [p.x, p.y, p.z]).collect()).collect();
        let c = solidcraft_engine::cam::pick::contour_from_edge(&edges, index, origin)?;
        use solidcraft_engine::cam::geom2d::Shape;
        let t = num_text;
        let f = &mut self.fields;
        let mut put = |k: &'static str, v: String| {
            f.insert(k, v);
        };
        // Tiefe ab Rohteil-Oberkante: Kante unten → bis dahin; Kante oben am Modell → ganz durch (+0,5 mm).
        let through = c.z > model_top - 0.01;
        let depth = if through { stock_top - model_bottom + 0.5 } else { stock_top - c.z };
        put("depth", t((depth * 1000.0).round() / 1000.0));
        match (&c.shape, self.kind) {
            (Shape::Circle { center, diameter }, OpKind::Bore | OpKind::Drill) => {
                put("holes", format!("{} {}", t(center[0]), t(center[1])));
                put("diameter", t(*diameter));
            }
            (_, OpKind::Bore | OpKind::Drill) => return Err(format!("Das ist ein(e) {} – Bohrfräsen/Bohren braucht einen Kreis. 2D-Tasche nehmen.", c.shape.label())),
            (Shape::Circle { center, diameter }, _) => {
                self.shape = 0;
                put("cx", t(center[0]));
                put("cy", t(center[1]));
                put("d", t(*diameter));
            }
            (Shape::Rect { min, max, corner_radius }, _) => {
                self.shape = 1;
                put("x0", t(min[0]));
                put("y0", t(min[1]));
                put("x1", t(max[0]));
                put("y1", t(max[1]));
                put("r", t(*corner_radius));
            }
            (Shape::Slot { a, b, width }, _) => {
                self.shape = 2;
                put("sax", t(a[0]));
                put("say", t(a[1]));
                put("sbx", t(b[0]));
                put("sby", t(b[1]));
                put("w", t(*width));
            }
            (Shape::Polygon { points }, _) => {
                self.shape = 3;
                put("points", points.iter().map(|p| format!("{} {}", t(p[0]), t(p[1]))).collect::<Vec<_>>().join("\n"));
            }
        }
        let tiefe = if through { "durchgehend (Dicke + 0,5 mm) – bitte prüfen".to_string() } else { format!("{} mm", t(depth)) };
        self.message = Some((format!("Kontur übernommen: {} ({} Kanten), Tiefe {tiefe}. Werkzeug prüfen, dann „Hinzufügen“.", c.shape.label(), c.edges), false));
        Ok(())
    }
}

/// 5e: Fertigen-Browser links wie Fusion: CAM-Stamm → Setups → Setup1 → [T1] Tasche1 …
/// Klick = Bahn hervorheben, Doppelklick = Bearbeiten, Rechtsklick = Menü.
/// 8 (6d): im Arbeitsbereich CAM JAK steht der CAM-Baum im Browser links oben (statt der
/// Design-Liste), wie in Fusion – es gibt nur noch diese eine Liste.
pub(crate) fn browser_contents(app: &mut SolveApp, ui: &mut egui::Ui) {
    let Some(mut p) = app.manufacture.take() else {
        ui.weak("CAM JAK wird geöffnet …");
        return;
    };
    let top0 = ui.cursor().top();
    // 9.2 (JAK): wie das Simulieren-Fenster an den Rand einklappen (nach links).
    if ui.small_button("Einklappen").on_hover_text("Browser an den linken Rand klappen – Klick auf den Streifen holt ihn zurück").clicked() {
        app.ui.show_browser = false;
    }
    // 29: nach „Abbrechen“ rechnet nichts von selbst weiter.
    if p.stale && crate::manufacture_busy::cancelled() && ui.button("Bahnen berechnen").on_hover_text("Die Rechnung wurde abgebrochen, die Bahnen im Bild sind nicht aktuell").clicked() {
        crate::manufacture_busy::resume();
    }
    let mut actions = Vec::new();
    // Höhe melden wie die Design-Liste, sonst behält der Browser deren Höhe und schneidet die
    // Bearbeitungen unten ab.
    let top = top0;
    let extra = ui.cursor().top() - top0;
    let out = egui::ScrollArea::vertical().id_salt("cam_tree_scroll").min_scrolled_height(0.0).auto_shrink([false, true]).show(ui, |ui| cam_tree(ui, app, &mut p, &mut actions));
    crate::panel_runtime::report_content_extent(ui, top, out.content_size.y + extra, true);
    app.manufacture = Some(p);
    crate::manufacture_busy::perform(app, actions);
}

/// Der CAM-Baum: CAM-Stamm → Benannte Ansichten, Ursprung, Modelle, Setups → Setup1 →
/// Bearbeitungen. Doppelklick öffnet Setup bzw. Bearbeitung, Rechtsklick das Menü.
fn cam_tree(ui: &mut egui::Ui, app: &SolveApp, p: &mut Panel, actions: &mut Vec<Action>) {
        {
            // 6b: wie Fusion erst angelegt, wenn ein Setup gemacht ist (Körper gewählt) oder
            // schon Bearbeitungen da sind (z. B. aus einer .jakcam-Datei).
            let st = app.session.cam.as_ref().filter(|c| c.program.setup.model_body.is_some() || !c.program.operations.is_empty());
            egui::CollapsingHeader::new("CAM-Stamm").default_open(true).show(ui, |ui| {
                ui.label(format!("{}: mm", app.tr_label("Units")));
                // Benannte Ansichten wie im Design-Browser: Doppelklick dreht die Ansicht.
                egui::CollapsingHeader::new(app.tr_label("Named Views")).id_salt("cam_named_views").default_open(false).show(ui, |ui| {
                    for (label, view) in crate::browser::STANDARD_VIEWS {
                        let r = ui.selectable_label(false, app.tr_label(label)).on_hover_text("Doppelklick: Ansicht wiederherstellen");
                        if r.double_clicked() {
                            actions.push(Action::View(view));
                        }
                    }
                });
                // Ursprung mit Auge (ein/aus), darunter Punkt, Achsen, Ebenen.
                let shown = app.origin_shown();
                let origin = egui::CollapsingHeader::new(app.tr_label("Origin")).id_salt("cam_origin").default_open(false).show(ui, |ui| {
                    for k in ["O", "X", "Y", "Z", "XY", "XZ", "YZ"] {
                        if shown {
                            ui.label(k);
                        } else {
                            ui.weak(k);
                        }
                    }
                });
                origin.header_response.context_menu(|ui| {
                    if ui.button(if shown { "Ausblenden" } else { "Einblenden" }).clicked() {
                        actions.push(Action::ShowOrigin(!shown));
                        ui.close();
                    }
                });
                // Modelle: die Körper des Teils (Fusion: „Modelle“).
                egui::CollapsingHeader::new("Modelle").id_salt("cam_models").default_open(false).show(ui, |ui| {
                    let bodies: Vec<String> =
                        app.session.world_state().map(|w| w.bodies.iter().map(|b| b.name.clone()).collect()).unwrap_or_default();
                    if bodies.is_empty() {
                        ui.weak("Noch kein Körper – erst in Design einen Körper zeichnen.");
                    }
                    for b in bodies {
                        // Wie im Design-Browser: „Body1“ heißt dort „Körper 1“.
                        ui.label(crate::i18n::tr_name(&b));
                    }
                });
                egui::CollapsingHeader::new("Setups").id_salt("cam_setups").default_open(true).show(ui, |ui| {
                    let Some(st) = st else {
                        ui.weak("Noch kein Setup – oben SETUP → Setup klicken.");
                        return;
                    };
                    // 14: alle Setups der Reihe nach; nur das aktive zeigt Spannmittel und
                    // Bearbeitungen zum Anklicken, ein Klick auf ein anderes macht es aktiv.
                    let all = st.all();
                    let active = st.active.min(all.len().saturating_sub(1));
                    let many = all.len() > 1;
                    for (si, prog) in all.iter().enumerate().take(active) {
                        other_setup(ui, si, prog, many, actions);
                    }
                    let setup = format!("{}  ·  Programm {}{}", st.program.setup.name, st.program.number, orientation_note(&st.program.setup));
                    // 9.1 wie Fusion: Klick auf den Namen wählt das Setup (Rohteil, Schraubstock,
                    // Tisch sichtbar), nur der Pfeil klappt auf und zu, Doppelklick bearbeitet.
                    let state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), ui.make_persistent_id(("cam_setup", active)), true);
                    let head = state.show_header(ui, |ui| ui.selectable_label(p.picked_setup, setup)).body(|ui| {
                        // 9.2: Spannmittel mit Augen-Symbol (ein-/ausblenden), wie Körper bei Fusion.
                        if let Some(f) = st.program.setup.fixture.as_ref() {
                            let name = f.vise().map_or(f.vise.clone(), |v| v.name);
                            // 17: mehrere in einer Linie.
                            let name = if f.vises() > 1 { format!("{} × {name}", f.vises()) } else { name };
                            ui.horizontal(|ui| {
                                if eye(ui, p.show_fixture).on_hover_text(if p.show_fixture { "Spannmittel ausblenden" } else { "Spannmittel einblenden" }).clicked() {
                                    p.show_fixture = !p.show_fixture;
                                }
                                let text = egui::RichText::new(format!("Spannmittel · {name}"));
                                ui.label(if p.show_fixture { text } else { text.weak() })
                                    .on_hover_text("Tisch, Schraubstock und Distanzblöcke – zu sehen, solange das Setup angeklickt ist");
                            });
                        }
                        if st.program.operations.is_empty() {
                            ui.weak("Noch keine Bearbeitung");
                        }
                        let n = st.program.operations.len();
                        // 17: Cmd/Strg+C kopiert die angeklickte Bearbeitung, Cmd/Strg+V fügt sie
                        // dahinter ein (am Ende, wenn keine angeklickt ist) – nicht beim Tippen.
                        if !ui.ctx().egui_wants_keyboard_input() {
                            let (copy, paste) = ui.input_mut(|i| {
                                let c = i.events.iter().any(|e| matches!(e, egui::Event::Copy)) || i.consume_key(egui::Modifiers::COMMAND, egui::Key::C);
                                let v = i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))) || i.consume_key(egui::Modifiers::COMMAND, egui::Key::V);
                                (c, v)
                            });
                            let at = p.picked_op.as_deref().and_then(|name| st.program.operations.iter().position(|o| o.name == name));
                            if copy && let Some(i) = at {
                                p.clipboard = serde_json::to_value(&st.program.operations[i]).ok();
                                p.message = Some((format!("„{}“ kopiert – Cmd+V fügt sie dahinter ein.", st.program.operations[i].name), false));
                            }
                            if paste && let Some(c) = p.clipboard.clone() {
                                let index = at.unwrap_or(n.saturating_sub(1));
                                actions.push(Action::Run("cam.operation", if n == 0 { json!({"action": "paste", "operation": c}) } else { json!({"index": index, "action": "paste", "operation": c}) }));
                            }
                        }
                        let folders: Vec<String> = {
                            let mut f: Vec<String> = st.program.operations.iter().filter_map(|o| o.folder.clone()).collect();
                            f.dedup();
                            f
                        };
                        for (i, o) in st.program.operations.iter().enumerate() {
                            // 17 Teil 4: Ordner wie Fusion – Kopfzeile, auf-/zuklappen, Menü.
                            if let Some(f) = &o.folder
                                && (i == 0 || st.program.operations[i - 1].folder.as_ref() != Some(f))
                            {
                                let open = !p.closed_folders.contains(f);
                                let members: Vec<&cam::Operation> = st.program.operations.iter().filter(|x| x.folder.as_ref() == Some(f)).collect();
                                let all_off = members.iter().all(|x| !x.enabled);
                                let head = ui
                                    .horizontal(|ui| {
                                        if ui.small_button(if open { "▾" } else { "▸" }).on_hover_text(if open { "Zuklappen" } else { "Aufklappen" }).clicked() {
                                            if open {
                                                p.closed_folders.insert(f.clone());
                                            } else {
                                                p.closed_folders.remove(f);
                                            }
                                        }
                                        if p.renaming_folder.as_ref().is_some_and(|(old, _)| old == f) {
                                            let mut name = p.renaming_folder.as_ref().map(|r| r.1.clone()).unwrap_or_default();
                                            let edit = ui.add(egui::TextEdit::singleline(&mut name).desired_width(150.0));
                                            edit.request_focus();
                                            let (enter, esc) = ui.input(|k| (k.key_pressed(egui::Key::Enter), k.key_pressed(egui::Key::Escape)));
                                            if enter {
                                                actions.push(Action::Run("cam.folder", json!({"action": "rename", "folder": f, "name": name})));
                                                p.renaming_folder = None;
                                            } else if esc {
                                                p.renaming_folder = None;
                                            } else {
                                                p.renaming_folder = Some((f.clone(), name));
                                            }
                                            return edit;
                                        }
                                        let mut t = egui::RichText::new(format!("[O] {f} ({})", members.len())).strong();
                                        if all_off {
                                            t = t.strikethrough().weak();
                                        }
                                        ui.add(egui::Label::new(t).sense(egui::Sense::click()))
                                    })
                                    .inner
                                    .on_hover_text("Ordner – Rechtsklick: umbenennen, alle unterdrücken/aktivieren, auflösen");
                                if head.double_clicked() {
                                    p.renaming_folder = Some((f.clone(), f.clone()));
                                }
                                head.context_menu(|ui| {
                                    if ui.button("Umbenennen").clicked() {
                                        p.renaming_folder = Some((f.clone(), f.clone()));
                                        ui.close();
                                    }
                                    let (label, act) = if all_off { ("Alle aktivieren", "enable") } else { ("Alle unterdrücken", "disable") };
                                    if ui.button(label).clicked() {
                                        actions.push(Action::Run("cam.folder", json!({"action": act, "folder": f})));
                                        ui.close();
                                    }
                                    if ui.button("Als Vorlage speichern").on_hover_text("Alle Bearbeitungen des Ordners, für alle Teile").clicked() {
                                        let idx: Vec<usize> = st.program.operations.iter().enumerate().filter(|(_, x)| x.folder.as_ref() == Some(f)).map(|(k, _)| k).collect();
                                        actions.push(Action::TemplateRun("cam.template_library", json!({"action": "save", "name": f, "ops": idx, "unique": true})));
                                        ui.close();
                                    }
                                    if ui.button("Ordner auflösen").on_hover_text("Die Bearbeitungen bleiben, nur der Ordner geht.").clicked() {
                                        actions.push(Action::Run("cam.folder", json!({"action": "dissolve", "folder": f})));
                                        ui.close();
                                    }
                                });
                            }
                            if o.folder.as_ref().is_some_and(|f| p.closed_folders.contains(f)) {
                                continue;
                            }
                            // 17 Teil 4: Manuelle NC ohne Werkzeug.
                            let label = match &o.kind {
                                cam::OperationKind::ManualNc(_) => format!("[NC] {}", o.name),
                                cam::OperationKind::Pattern(_) => format!("[M] {}", o.name),
                                _ => format!("[T{}] {}", o.tool, o.name),
                            };
                            let mut text = egui::RichText::new(label);
                            if !o.enabled {
                                text = text.strikethrough().weak();
                            }
                            let picked = p.picked_op.as_deref() == Some(o.name.as_str()) || p.multi.contains(&o.name);
                            // 17: Warnungen bleiben am Eintrag (wie Fusions gelbes Dreieck).
                            let outdated = solidcraft_engine::cmd::manufacture::outdated(st, o);
                            let warns = p.op_warnings.get(&o.name).cloned().unwrap_or_default();
                            let mut hover = match &o.kind {
                                cam::OperationKind::ManualNc(m) if m.kind == cam::ManualKind::Dwell => format!("Manuelle NC: {} {} s", m.kind.label(), de_decimals(&m.seconds.to_string())),
                                cam::OperationKind::ManualNc(m) if !m.text.trim().is_empty() => format!("Manuelle NC: {} – {}", m.kind.label(), m.text.trim()),
                                cam::OperationKind::ManualNc(m) => format!("Manuelle NC: {}", m.kind.label()),
                                cam::OperationKind::Pattern(m) => format!(
                                    "Muster ({}) von: {}",
                                    match m.kind {
                                        cam::pattern::PatternKind::Linear { count_x, count_y, .. } => format!("linear {count_x} × {count_y}"),
                                        cam::pattern::PatternKind::Circular { count, .. } => format!("kreisförmig, {count} Stück"),
                                        cam::pattern::PatternKind::Mirror { .. } => "gespiegelt".into(),
                                    },
                                    m.ops.join(", ")
                                ),
                                k => k.label().to_string(),
                            };
                            // 29 (JAK): Laufzeit und Luftanteil an jeder Bearbeitung.
                            let time = p.time_of(&o.name).filter(|_| o.enabled);
                            if let Some((s, air)) = time {
                                hover.push_str(&format!("\nLaufzeit etwa {}{}", crate::manufacture_sim::clock(s), air.map_or(String::new(), |a| format!(", davon {:.0} % ohne Schnitt (Luft)", a * 100.0))));
                            }
                            for w in &warns {
                                hover.push_str(&format!("\n⚠ {w}"));
                            }
                            let r = ui
                                .horizontal(|ui| {
                                    if o.folder.is_some() {
                                        ui.add_space(16.0);
                                    }
                                    // 17: Auge je Bearbeitung – Bahn im 3D-Fenster ein/aus.
                                    let seen = !p.hidden_ops.contains(&o.name);
                                    if eye(ui, seen).on_hover_text(if seen { "Bahn ausblenden" } else { "Bahn einblenden" }).clicked() {
                                        if seen {
                                            p.hidden_ops.insert(o.name.clone());
                                        } else {
                                            p.hidden_ops.remove(&o.name);
                                        }
                                    }
                                    let text = if seen { text } else { text.weak() };
                                    // 17: Umbenennen direkt im Browser (Enter übernimmt, Esc bricht ab).
                                    if p.renaming.as_ref().is_some_and(|(ri, _)| *ri == i) {
                                        let mut name = p.renaming.as_ref().map(|r| r.1.clone()).unwrap_or_default();
                                        let edit = ui.add(egui::TextEdit::singleline(&mut name).desired_width(150.0));
                                        edit.request_focus();
                                        let (enter, esc) = ui.input(|k| (k.key_pressed(egui::Key::Enter), k.key_pressed(egui::Key::Escape)));
                                        if enter {
                                            actions.push(Action::Run("cam.operation", json!({"index": i, "action": "rename", "name": name})));
                                            p.renaming = None;
                                        } else if esc {
                                            p.renaming = None;
                                        } else {
                                            p.renaming = Some((i, name));
                                        }
                                        return edit;
                                    }
                                    // 17 Teil 4: ziehen zum Umsortieren (auch in/aus Ordnern).
                                    let r = ui.selectable_label(picked, text).interact(egui::Sense::drag());
                                    r.dnd_set_drag_payload(i);
                                    if o.enabled && (outdated || !warns.is_empty()) {
                                        let color = if outdated { Color32::from_rgb(235, 120, 40) } else { Color32::from_rgb(235, 190, 40) };
                                        ui.label(egui::RichText::new("⚠").color(color)).on_hover_text(hover.clone());
                                    }
                                    r
                                })
                                .inner
                                .on_hover_text(hover);
                            // Eigene Zeile: neben dem Namen wäre sie im schmalen Browser abgeschnitten.
                            if let Some((s, air)) = time {
                                ui.horizontal(|ui| {
                                    ui.add_space(if o.folder.is_some() { 44.0 } else { 28.0 });
                                    ui.label(egui::RichText::new(time_text(s, air)).small().weak());
                                });
                            }
                            // Ablegen: die gezogene Bearbeitung kommt auf diesen Platz.
                            if r.dnd_hover_payload::<usize>().is_some_and(|from| *from != i) {
                                let y = if r.dnd_hover_payload::<usize>().is_some_and(|from| *from < i) { r.rect.bottom() } else { r.rect.top() };
                                ui.painter().hline(r.rect.x_range(), y, egui::Stroke::new(2.0, Color32::from_rgb(40, 130, 255)));
                            }
                            if let Some(from) = r.dnd_release_payload::<usize>()
                                && *from != i
                            {
                                actions.push(Action::Run("cam.operation", json!({"index": *from, "action": "move", "to": i})));
                            }
                            let double = row_double_clicked(ui, &r);
                            if r.clicked() && !double {
                                if ui.input(|k| k.modifiers.command || k.modifiers.ctrl) {
                                    // 17 Teil 4: Cmd/Strg + Klick: mehrere auswählen.
                                    if p.multi.is_empty()
                                        && let Some(first) = p.picked_op.clone()
                                    {
                                        p.multi.insert(first);
                                    }
                                    if !p.multi.remove(&o.name) {
                                        p.multi.insert(o.name.clone());
                                    }
                                    p.picked_op = p.multi.iter().next().cloned();
                                } else {
                                    p.multi.clear();
                                    // 9.1 wie Fusion: nur diese Bahn mit Werkzeug; nochmal klicken = alle.
                                    p.picked_op = if picked { None } else { Some(o.name.clone()) };
                                }
                                p.picked_setup = false;
                            }
                            if double {
                                actions.push(Action::Edit(i));
                            }
                            // 17 Teil 4: Rechtsklick in eine Mehrfachauswahl – für alle zusammen.
                            if p.multi.len() > 1 && p.multi.contains(&o.name) {
                                let idx: Vec<usize> = st.program.operations.iter().enumerate().filter(|(_, x)| p.multi.contains(&x.name)).map(|(k, _)| k).collect();
                                let count = idx.len();
                                r.context_menu(|ui| {
                                    ui.weak(format!("{count} Bearbeitungen ausgewählt"));
                                    if ui.button("Alle unterdrücken").clicked() {
                                        actions.push(Action::Run("cam.operation", json!({"indices": idx, "action": "disable"})));
                                        ui.close();
                                    }
                                    if ui.button("Alle aktivieren").clicked() {
                                        actions.push(Action::Run("cam.operation", json!({"indices": idx, "action": "enable"})));
                                        ui.close();
                                    }
                                    ui.menu_button("In Ordner", |ui| {
                                        for f in &folders {
                                            if ui.button(f).clicked() {
                                                actions.push(Action::Run("cam.operation", json!({"indices": idx, "action": "folder", "folder": f})));
                                                ui.close();
                                            }
                                        }
                                        if ui.button("Neuer Ordner").clicked() {
                                            let name = (1..1000).map(|k| format!("Ordner{k}")).find(|n| !folders.contains(n)).unwrap_or_else(|| "Ordner".into());
                                            actions.push(Action::Run("cam.operation", json!({"indices": idx, "action": "folder", "folder": name})));
                                            ui.close();
                                        }
                                    });
                                    if ui.button("Aus Ordner nehmen").clicked() {
                                        actions.push(Action::Run("cam.operation", json!({"indices": idx, "action": "folder", "folder": null})));
                                        ui.close();
                                    }
                                    if ui.button("Muster …").clicked() {
                                        actions.push(Action::OpenPatternWith(p.multi.iter().cloned().collect()));
                                        ui.close();
                                    }
                                    if ui.button("Als Vorlage speichern").clicked() {
                                        actions.push(Action::TemplateRun("cam.template_library", json!({"action": "save", "name": o.name, "ops": idx, "unique": true})));
                                        ui.close();
                                    }
                                    ui.separator();
                                    if ui.button(format!("{count} löschen")).clicked() {
                                        actions.push(Action::Run("cam.operation", json!({"indices": idx, "action": "remove"})));
                                        p.multi.clear();
                                        p.picked_op = None;
                                        ui.close();
                                    }
                                });
                                continue;
                            }
                            r.context_menu(|ui| {
                                if ui.button("Bearbeiten").clicked() {
                                    actions.push(Action::Edit(i));
                                    ui.close();
                                }
                                // 17: wie Fusion – Duplizieren, Kopieren/Einfügen, Umbenennen, in anderes Setup.
                                if ui.button("Duplizieren").clicked() {
                                    actions.push(Action::Run("cam.operation", json!({"index": i, "action": "duplicate"})));
                                    ui.close();
                                }
                                if ui.button("Kopieren").clicked() {
                                    p.clipboard = serde_json::to_value(o).ok();
                                    ui.close();
                                }
                                if ui.add_enabled(p.clipboard.is_some(), egui::Button::new("Einfügen (dahinter)")).clicked()
                                    && let Some(c) = p.clipboard.clone()
                                {
                                    actions.push(Action::Run("cam.operation", json!({"index": i, "action": "paste", "operation": c})));
                                    ui.close();
                                }
                                if ui.button("Umbenennen").clicked() {
                                    p.renaming = Some((i, o.name.clone()));
                                    ui.close();
                                }
                                if ui.button("Als Vorlage speichern").on_hover_text("Für alle Teile: VERWALTEN → Vorlagenbibliothek").clicked() {
                                    actions.push(Action::TemplateRun("cam.template_library", json!({"action": "save", "name": o.name, "ops": [i], "unique": true})));
                                    ui.close();
                                }
                                // 17 Teil 4: Ordner.
                                ui.menu_button("In Ordner", |ui| {
                                    for f in folders.iter().filter(|f| o.folder.as_ref() != Some(*f)) {
                                        if ui.button(f).clicked() {
                                            actions.push(Action::Run("cam.operation", json!({"index": i, "action": "folder", "folder": f})));
                                            ui.close();
                                        }
                                    }
                                    if ui.button("Neuer Ordner").clicked() {
                                        actions.push(Action::Run("cam.folder", json!({"index": i})));
                                        ui.close();
                                    }
                                });
                                if o.folder.is_some() && ui.button("Aus Ordner nehmen").clicked() {
                                    actions.push(Action::Run("cam.operation", json!({"index": i, "action": "folder", "folder": null})));
                                    ui.close();
                                }
                                let all = st.all();
                                if all.len() > 1 {
                                    ui.menu_button("In Setup verschieben", |ui| {
                                        for (si, prog) in all.iter().enumerate() {
                                            if si != st.active && ui.button(&prog.setup.name).clicked() {
                                                actions.push(Action::Run("cam.operation", json!({"index": i, "action": "to_setup", "setup": si})));
                                                ui.close();
                                            }
                                        }
                                    });
                                }
                                if ui.button("Simulieren").clicked() {
                                    p.picked_op = Some(o.name.clone());
                                    actions.push(Action::SimulateOne(o.name.clone()));
                                    ui.close();
                                }
                                // 17 Teil 4: Fusions „Werkzeugweg bearbeiten“.
                                let edits = if o.edits.is_empty() { String::new() } else { format!(" ({})", o.edits.len()) };
                                if ui.button(format!("Bahn bearbeiten …{edits}")).on_hover_text("Durchgang löschen, Stück löschen, Einstieg verschieben, Richtung umkehren, kürzen").clicked() {
                                    p.picked_op = Some(o.name.clone());
                                    actions.push(Action::OpenPathEdit(Some(o.name.clone())));
                                    ui.close();
                                }
                                // 22 (JAK 24.12.): Werkzeug ersetzen – nur die Nummer; alle Werte und
                                // Bahn-Änderungen bleiben (im Dialog setzt ein neues Werkzeug Vorschub
                                // und Zustellungen neu).
                                if !o.kind.without_tool() {
                                    let cur = st.tools.get(o.tool).map(|t| t.kind);
                                    let fits: Vec<&cam::Tool> = st
                                        .tools
                                        .tools
                                        .iter()
                                        .filter(|t| t.number != o.tool && cur.is_none_or(|k| t.kind == k || (t.kind.mills() && k.mills())))
                                        .collect();
                                    ui.menu_button("Werkzeug ersetzen", |ui| {
                                        if fits.is_empty() {
                                            ui.weak("kein anderes passendes Werkzeug im Teil");
                                        }
                                        for t in fits {
                                            if ui.button(format!("T{} {}", t.number, t.description)).on_hover_text("Nur das Werkzeug wechseln – Werte und Bahn-Änderungen bleiben").clicked() {
                                                actions.push(Action::Run("cam.operation", json!({"index": i, "action": "tool", "tool": t.number})));
                                                ui.close();
                                            }
                                        }
                                    });
                                }
                                if outdated && ui.button("Auswahl ist richtig").on_hover_text("Das Teil wurde geändert. Wenn Kanten/Löcher noch stimmen: so übernehmen.").clicked() {
                                    actions.push(Action::Run("cam.operation", json!({"index": i, "action": "checked"})));
                                    ui.close();
                                }
                                let toggle = if o.enabled { "Unterdrücken" } else { "Aktivieren" };
                                if ui.button(toggle).clicked() {
                                    actions.push(Action::Run("cam.operation", json!({"index": i, "action": if o.enabled { "disable" } else { "enable" }})));
                                    ui.close();
                                }
                                ui.separator();
                                if ui.add_enabled(i > 0, egui::Button::new("Nach oben")).clicked() {
                                    actions.push(Action::Run("cam.operation", json!({"index": i, "action": "up"})));
                                    ui.close();
                                }
                                if ui.add_enabled(i + 1 < n, egui::Button::new("Nach unten")).clicked() {
                                    actions.push(Action::Run("cam.operation", json!({"index": i, "action": "down"})));
                                    ui.close();
                                }
                                ui.separator();
                                if ui.button("Löschen").clicked() {
                                    if p.picked_op.as_deref() == Some(o.name.as_str()) {
                                        p.picked_op = None;
                                    }
                                    actions.push(Action::Run("cam.operation", json!({"index": i, "action": "remove"})));
                                    ui.close();
                                }
                            });
                        }
                    });
                    let (_, name, _) = head;
                    let name = name.inner;
                    // 9.2: nochmal klicken hebt die Auswahl auf (nicht beim Doppelklick).
                    if name.clicked() && !name.double_clicked() {
                        p.picked_setup = !p.picked_setup || p.picked_op.is_some();
                        p.picked_op = None;
                    }
                    if name.double_clicked() {
                        actions.push(Action::OpenSetup);
                    }
                    name.context_menu(|ui| {
                        if ui.button("Setup bearbeiten").clicked() {
                            actions.push(Action::OpenSetup);
                            ui.close();
                        }
                        if ui.button("Simulieren").clicked() {
                            p.picked_op = None;
                            actions.push(Action::SimulateSetup);
                            ui.close();
                        }
                        if ui.button("Postprozess …").clicked() {
                            actions.push(Action::Post);
                            ui.close();
                        }
                        ui.separator();
                        // 17: wie Fusion „Alle zeigen / Alle ausblenden“.
                        if ui.button("Alle Bahnen zeigen").clicked() {
                            p.hidden_ops.clear();
                            ui.close();
                        }
                        if ui.button("Alle Bahnen ausblenden").clicked() {
                            p.hidden_ops = st.program.operations.iter().map(|o| o.name.clone()).collect();
                            ui.close();
                        }
                        if ui.button("Einrichteblatt …").clicked() {
                            actions.push(Action::SetupSheet);
                            ui.close();
                        }
                        ui.separator();
                        if ui.add_enabled(p.clipboard.is_some(), egui::Button::new("Bearbeitung einfügen")).clicked()
                            && let Some(c) = p.clipboard.clone()
                        {
                            actions.push(Action::Run("cam.operation", json!({"action": "paste", "operation": c})));
                            ui.close();
                        }
                        if ui.button("Neues Setup (Teil gewendet) …").on_hover_text("Zweite Aufspannung: gleiches Modell, gewendet, Rohteil aus diesem Setup").clicked() {
                            actions.push(Action::NewSetup);
                            ui.close();
                        }
                        if many && ui.button("Setup löschen").clicked() {
                            actions.push(Action::Run("cam.setup_delete", json!({"index": active})));
                            ui.close();
                        }
                    });
                    for (si, prog) in all.iter().enumerate().skip(active + 1) {
                        other_setup(ui, si, prog, many, actions);
                    }
                });
            });
        }
}

/// 14: „ · gewendet um X“ hinter dem Setup-Namen.
fn orientation_note(su: &cam::Setup) -> String {
    match su.orientation.note() {
        n if n.is_empty() => n,
        n => format!("  ·  {n}"),
    }
}

/// 14: ein nicht aktives Setup im Browser: Name, darunter seine Bearbeitungen (grau). Klick
/// macht es aktiv, Doppelklick öffnet es.
fn other_setup(ui: &mut egui::Ui, si: usize, prog: &cam::NcProgram, many: bool, actions: &mut Vec<Action>) {
    let label = format!("{}  ·  Programm {}{}", prog.setup.name, prog.number, orientation_note(&prog.setup));
    let state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), ui.make_persistent_id(("cam_setup", si)), false);
    let head = state.show_header(ui, |ui| ui.selectable_label(false, label).on_hover_text("Klick: an diesem Setup weiterarbeiten")).body(|ui| {
        if prog.operations.is_empty() {
            ui.weak("Noch keine Bearbeitung");
        }
        for o in &prog.operations {
            ui.weak(format!("[T{}] {}", o.tool, o.name));
        }
    });
    let (_, name, _) = head;
    let name = name.inner;
    if name.double_clicked() {
        actions.push(Action::Run("cam.setup_activate", json!({"index": si})));
        actions.push(Action::OpenSetup);
    } else if name.clicked() {
        actions.push(Action::Run("cam.setup_activate", json!({"index": si})));
    }
    name.context_menu(|ui| {
        if ui.button("Aktivieren").clicked() {
            actions.push(Action::Run("cam.setup_activate", json!({"index": si})));
            ui.close();
        }
        if many && ui.button("Setup löschen").clicked() {
            actions.push(Action::Run("cam.setup_delete", json!({"index": si})));
            ui.close();
        }
    });
}

/// 29: die Zeile unter der Bearbeitung: „42 min 05 s · 24 % Luft“, ab einer Stunde ohne Sekunden.
pub(crate) fn time_text(seconds: f64, air: Option<f64>) -> String {
    let clock = crate::manufacture_sim::clock(seconds);
    let clock = if seconds >= 3600.0 { clock.rsplit_once(" min").map_or(clock.clone(), |c| format!("{} min", c.0)) } else { clock };
    format!("{clock}{}", air.map_or(String::new(), |a| format!(" · {:.0} % Luft", a * 100.0)))
}

/// What a click in the panel asks for, done after drawing.
#[derive(Clone, Debug)]
pub(crate) enum Action {
    /// 27: „Eigenen Schraubstock einrichten …“.
    NewVise,
    Run(&'static str, Value),
    Simulate,
    /// 26: nur das aktive Setup.
    SimulateSetup,
    /// 7: nur diese Bearbeitung simulieren (Rechtsklick im Browser).
    SimulateOne(String),
    Edit(usize),
    Post,
    /// 17 Teil 3: aus dem Postprozess-Dialog speichern (Angaben für `cam.post`, vorgeschlagener
    /// Dateiname).
    PostSave(Value, String),
    /// 27: nach einem Fräserbruch weitermachen, ab dieser Zeile der Simulation.
    ResumeAt(usize),
    /// 17 Teil 4: Manuelle NC – neu hinter der ausgewählten Bearbeitung.
    OpenManual,
    /// 23: WKS antasten – der Dialog, danach das Makro speichern.
    OpenProbe,
    ProbeSave(Value),
    /// 17 Teil 4: OK im Dialog Manuelle NC.
    ManualOk(Value),
    /// 17 Teil 4: Muster – neu (die ausgewählte Bearbeitung angehakt).
    OpenPattern,
    /// 17 Teil 4: Muster mit diesen Bearbeitungen angehakt (Mehrfachauswahl).
    OpenPatternWith(Vec<String>),
    /// 17 Teil 4: Neuer Ordner mit der ausgewählten Bearbeitung.
    NewFolder,
    /// 17 Teil 4: Bohrungserkennung.
    RecognizeHoles,
    /// 17 Teil 4: Vorlagen – Befehl ausführen, dann die Liste neu lesen.
    TemplateRun(&'static str, Value),
    /// 17 Teil 4: OK im Dialog Muster.
    PatternOk(Value),
    /// 17 Teil 4: Bahn bearbeiten öffnen – für diese Bearbeitung, sonst die ausgewählte.
    OpenPathEdit(Option<String>),
    /// 17 Teil 4: OK in Bahn bearbeiten.
    PathEditOk(Value),
    SetupSheet,
    Save,
    Open,
    ImportTools,
    NewOperation(OpKind),
    /// Kontur aus der angeklickten Kante übernehmen.
    PickContour,
    /// 6a: Setup-Dialog öffnen (Leiste SETUP, Doppelklick/Rechtsklick im Browser).
    OpenSetup,
    /// 14: neues Setup (zweite Aufspannung) anlegen und seinen Dialog öffnen.
    NewSetup,
    /// 6b: SETUP → NC-Programm.
    NcProgram,
    /// 6b: Benannte Ansicht im CAM-Browser (top, front, right, home).
    View(&'static str),
    /// 6b: Ursprung im CAM-Browser ein-/ausblenden.
    ShowOrigin(bool),
    /// 6a: OK im Setup-Dialog.
    SetupOk(Value),
    /// 6c: Bearbeitungsdialog öffnen (6c2: alle Strategien).
    OpenOp(OpKind),
    /// 6c: OK im Bearbeitungsdialog: Befehl und Parameter.
    OpOk(&'static str, Value),
}

/// 6c/6c2: alle Bearbeitungen haben den Dialog wie Fusion (das alte Formular „Bearbeitung“
/// ist nur noch für alte Wege da, z. B. Tests).
fn has_dialog(_kind: OpKind) -> bool {
    true
}

/// Open the panel for a ribbon command (`cam.*`). Post Process, Setup Sheet, Save and Open ask
/// for the file right away.
pub fn open(app: &mut SolveApp, id: &str) {
    if app.manufacture.is_none() {
        let panel = Panel::new(app);
        app.manufacture = Some(panel);
    }
    let dialog = OpKind::from_command(id).is_some_and(has_dialog);
    if !matches!(id, "cam.setup" | "cam.nc_program" | "cam.template_library" | "cam.fixture_library" | "cam.manual_nc" | "cam.pattern" | "cam.folder" | "cam.hole_recognition" | "cam.path_edit" | "cam.probe_wcs")
        && !dialog
        && !cam_active(app)
        && let Some(p) = app.manufacture.as_mut()
    {
        p.window = true;
    }
    let action = match id {
        // 14 wie Fusion: gibt es schon ein Setup mit Modell, legt „Setup“ ein neues an (zweite
        // Aufspannung); bearbeitet wird per Doppelklick im Browser.
        "cam.setup" if app.session.cam.as_ref().is_some_and(|c| c.program.setup.model_body.is_some()) => Some(Action::NewSetup),
        "cam.setup" => Some(Action::OpenSetup),
        "cam.simulate" => Some(Action::Simulate),
        "cam.post" => Some(Action::Post),
        "cam.setup_sheet" => Some(Action::SetupSheet),
        "cam.save" => Some(Action::Save),
        "cam.open" => Some(Action::Open),
        "cam.tool_library" => {
            set_page(app, Page::Tools);
            open_library(app, Library::Tools);
            None
        }
        "cam.nc_program" => Some(Action::NcProgram),
        "cam.manual_nc" => Some(Action::OpenManual),
        "cam.probe_wcs" => Some(Action::OpenProbe),
        "cam.pattern" => Some(Action::OpenPattern),
        "cam.path_edit" => Some(Action::OpenPathEdit(None)),
        "cam.folder" => Some(Action::NewFolder),
        "cam.hole_recognition" => Some(Action::RecognizeHoles),
        "cam.post_library" => {
            set_page(app, Page::Machine);
            open_library(app, Library::Machine);
            message(app, "Postbibliothek: Solid JAK schreibt heute mit dem Post „Mach4“ (.tap). Einstellungen dazu unter Maschine.".into(), false);
            None
        }
        "cam.fixture_library" => {
            open_library(app, Library::Fixtures);
            None
        }
        "cam.template_library" => {
            open_library(app, Library::Templates);
            load_templates(app);
            None
        }
        "cam.machine_library" => {
            if let Some(mut p) = app.manufacture.take() {
                p.load_setup(app);
                p.page = Page::Machine;
                app.manufacture = Some(p);
            }
            open_library(app, Library::Machine);
            None
        }
        other => OpKind::from_command(other).map(|k| if has_dialog(k) { Action::OpenOp(k) } else { Action::NewOperation(k) }),
    };
    if let Some(a) = action {
        crate::manufacture_busy::perform(app, vec![a]);
    }
}

/// 8 (6d): die Bibliotheken als eigene Fenster wie in Fusion (VERWALTEN ▾).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Library {
    Tools,
    Machine,
    /// 9: Spannmittel (Schraubstock …).
    Fixtures,
    /// 17 Teil 4: Vorlagen.
    Templates,
}

fn open_library(app: &mut SolveApp, which: Library) {
    if !cam_active(app) {
        return;
    }
    if let Some(mut p) = app.manufacture.take() {
        if which == Library::Machine {
            p.load_setup(app);
        }
        p.message = None;
        p.op_dialog = None;
        p.setup_dialog = None;
        p.library = Some(which);
        app.manufacture = Some(p);
    }
}

/// 8 (6d): Fenster WERKZEUGBIBLIOTHEK bzw. MASCHINENBIBLIOTHEK rechts. `true`: geschlossen.
fn library_window(ctx: &egui::Context, app: &SolveApp, p: &mut Panel, which: Library, actions: &mut Vec<Action>) -> bool {
    if which == Library::Tools {
        let mut out = Vec::new();
        let closed = crate::manufacture_tools::show(ctx, app, &mut p.tools_view, p.message.as_ref(), &mut out);
        for a in out {
            actions.push(match a {
                crate::manufacture_tools::ToolAction::Run(v) => Action::Run("cam.tool_library", v),
                crate::manufacture_tools::ToolAction::ImportFusion => Action::ImportTools,
                crate::manufacture_tools::ToolAction::Mine(v) => Action::Run("cam.my_tools", v),
            });
        }
        return closed;
    }
    let screen = screen(app, ctx);
    let (icon, title) = match which {
        Library::Tools => ("cam_tool_library", "WERKZEUGBIBLIOTHEK"),
        Library::Machine => ("cam_machine_library", "MASCHINENBIBLIOTHEK"),
        Library::Fixtures => ("cam_fixture_library", "SPANNMITTELBIBLIOTHEK"),
        Library::Templates => ("cam_template_library", "VORLAGENBIBLIOTHEK"),
    };
    let top = screen.top().max(150.0) + 10.0;
    let room = room_below(ctx, top);
    let (closed, action) = ui_kit::Window::new(egui::Id::unique("solidjak_library"), icon, title)
        .cards(1.9)
        .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-12.0, top))
        .max_body_height(room)
        .fields()
        .actions("", "Schließen", None)
        .show(ctx, true, |ui| {
            if let Some((text, error)) = p.message.clone() {
                let style = if error { ui_kit::Text::Error("cam_message") } else { ui_kit::Text::Note("cam_message") };
                ui_kit::text(ui, &text, style);
            }
            from_top(ui, ("cam_library", title)).max_height(620.0f32.min(room - 40.0)).auto_shrink([false, true]).show(ui, |ui| match which {
                Library::Tools => page_tools(ui, app, actions),
                Library::Machine => page_machine(ui, app, p, actions),
                Library::Fixtures => page_fixtures(ui, app, actions),
                Library::Templates => page_templates(ui, p, actions),
            });
        });
    closed || matches!(action, ui_kit::Action::Cancel)
}

/// 17 Teil 4: die Vorlagen neu einlesen (Liste im Fenster VORLAGENBIBLIOTHEK).
fn load_templates(app: &mut SolveApp) {
    let list = app.run("cam.template_library", json!({}));
    if let Some(p) = app.manufacture.as_mut() {
        match list {
            Ok(v) => p.templates = Some(v),
            Err(e) => p.message = Some((e, true)),
        }
    }
}

/// 17 Teil 4: VORLAGENBIBLIOTHEK – gespeicherte Bearbeitungen für alle Teile (Fusion „Vorlagen“):
/// Einfügen ans Ende des aktiven Setups, Löschen (mit Rückfrage).
fn page_templates(ui: &mut egui::Ui, p: &mut Panel, actions: &mut Vec<Action>) {
    let Some(v) = p.templates.clone() else {
        ui.weak("Lese Vorlagen …");
        return;
    };
    let list = v.get("templates").and_then(Value::as_array).cloned().unwrap_or_default();
    if list.is_empty() {
        ui_kit::text(
            ui,
            "Noch keine Vorlage. Im Browser Rechtsklick auf eine Bearbeitung oder einen Ordner → „Als Vorlage speichern“.",
            ui_kit::Text::Hint("cam_templates_empty"),
        );
    }
    for t in &list {
        let name = t.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        ui_kit::section(ui, &format!("cam_template_{name}"), &name, true, |ui| {
            if let Some(e) = t.get("error").and_then(Value::as_str) {
                ui_kit::text(ui, e, ui_kit::Text::Error("cam_template_error"));
                return;
            }
            for o in t.get("operations").and_then(Value::as_array).into_iter().flatten() {
                let n = o.get("name").and_then(Value::as_str).unwrap_or("");
                let k = o.get("kind").and_then(Value::as_str).unwrap_or("");
                ui.label(format!("• {n} ({k})"));
            }
            ui.horizontal(|ui| {
                if ui.button("Einfügen").on_hover_text("Ans Ende des aktiven Setups, mit den Werkzeugen der Vorlage").clicked() {
                    actions.push(Action::TemplateRun("cam.template_insert", json!({"name": name})));
                }
                let asking = p.deleting_template.as_deref() == Some(name.as_str());
                if asking {
                    if ui.button(egui::RichText::new("Wirklich löschen").color(Color32::from_rgb(220, 60, 60))).clicked() {
                        actions.push(Action::TemplateRun("cam.template_library", json!({"action": "delete", "name": name})));
                        p.deleting_template = None;
                    }
                    if ui.button("Nein").clicked() {
                        p.deleting_template = None;
                    }
                } else if ui.button("Löschen").clicked() {
                    p.deleting_template = Some(name.clone());
                }
            });
        });
    }
    if let Some(dir) = v.get("folder").and_then(Value::as_str) {
        ui.weak(format!("Ordner: {dir}"));
    }
}

/// 9: SPANNMITTELBIBLIOTHEK: die bekannten Spannmittel mit ihren Maßen. Auswählen im Setup
/// (Reiter Setup → Spannmittel), ausrichten in der Simulation. 27: dazu die eigenen.
fn page_fixtures(ui: &mut egui::Ui, app: &SolveApp, actions: &mut Vec<Action>) {
    if ui.add_sized([ui.available_width(), 28.0], egui::Button::new("Eigenen Schraubstock einrichten …")).on_hover_text("Schritt für Schritt: Maße eintragen oder am 3D-Modell die Backen anklicken").clicked() {
        actions.push(Action::NewVise);
    }
    let used = app.session.cam.as_ref().and_then(|c| c.program.setup.fixture.as_ref()).map(|f| f.vise.clone());
    let brought = cam::fixture::library().len();
    let sure = egui::Id::unique("solidjak_vise_delete");
    for (i, v) in solidcraft_engine::cmd::vises::library().into_iter().enumerate() {
        let title = if used.as_deref() == Some(v.key.as_str()) { format!("{} · im Setup", v.name) } else { v.name.clone() };
        ui_kit::section(ui, &format!("cam_fixture_{}", v.key), &title, true, |ui| {
            let mm = |x: f64| format!("{} mm", cam::fixture::de_mm((x * 10.0).round() / 10.0));
            let one = |x: f64| cam::fixture::de_mm((x * 10.0).round() / 10.0);
            let own = i >= brought;
            let mut rows = vec![
                ("Art", if own { "selbst eingerichtet".to_string() } else { "Niederzug-Schraubstock".to_string() }),
                ("Länge × Breite × Höhe", format!("{} × {} × {} mm", one(v.max[0] - v.min[0]), one(v.max[1] - v.min[1]), one(v.max[2] - v.min[2]))),
                ("Backenbreite", mm(v.jaw_width)),
                ("Backenhöhe über Spannboden", mm(v.jaw_height)),
                ("Spannweite max.", mm(v.max_open)),
                ("Spannboden über Tisch", mm(-v.min[2])),
                ("Feste Backe", "hinten (lose Backe vorne, spannt in Y)".to_string()),
            ];
            if !own {
                rows.push(("3D-Modell", "WABECO_40592_Niederzug_88.step".to_string()));
            }
            for (k, val) in rows {
                ui_kit::row(ui, k, |ui| {
                    ui.label(val);
                });
            }
            if !own {
                return;
            }
            let asked = ui.data(|d| d.get_temp::<String>(sure)).as_deref() == Some(v.key.as_str());
            ui.horizontal(|ui| {
                if asked {
                    if ui.button(egui::RichText::new("Wirklich löschen").color(Color32::from_rgb(220, 60, 60))).clicked() {
                        actions.push(Action::Run("cam.vise", json!({"remove": v.key})));
                        ui.data_mut(|d| d.remove::<String>(sure));
                    }
                    if ui.button("Behalten").clicked() {
                        ui.data_mut(|d| d.remove::<String>(sure));
                    }
                } else if ui.button("Löschen …").on_hover_text("Aus der Bibliothek dieses Rechners nehmen. Setups, die ihn schon benutzen, behalten ihn.").clicked() {
                    ui.data_mut(|d| d.insert_temp(sure, v.key.clone()));
                }
            });
        });
    }
    ui_kit::text(
        ui,
        "Auswählen: SETUP → Setup → Spannmittel. Ausrichten: in der Simulation Rechtsklick auf Schraubstock oder Rohteil.",
        ui_kit::Text::Hint("cam_fixture_library_hint"),
    );
}

fn set_page(app: &mut SolveApp, page: Page) {
    if let Some(p) = app.manufacture.as_mut() {
        p.page = page;
    }
}

/// 17: Zahlen in Meldungen des CAM-Kerns mit Komma („22.0 mm“ → „22,0 mm“): ein Punkt zwischen
/// zwei Ziffern.
pub(crate) fn de_decimals(text: &str) -> String {
    let c: Vec<char> = text.chars().collect();
    c.iter()
        .enumerate()
        .map(|(i, &ch)| if ch == '.' && i > 0 && i + 1 < c.len() && c[i - 1].is_ascii_digit() && c[i + 1].is_ascii_digit() { ',' } else { ch })
        .collect()
}

fn message(app: &mut SolveApp, text: String, error: bool) {
    // 29: „noch nicht fertig“ ist kein Fehler, die Anzeige sagt es schon.
    if crate::manufacture_busy::is_pending(&text) {
        return;
    }
    let text = if text.contains("G-Code gespeichert") || text.contains("gespeichert: ") { text } else { de_decimals(&text) };
    // 8 (6d): im Arbeitsbereich CAM JAK gibt es kein Fenster „Fertigen“ mehr: Meldungen in die
    // Statuszeile (und ins Bibliotheksfenster, wenn es offen ist).
    if cam_active(app) {
        app.set_status(text.replace('\n', " "), error);
    }
    if let Some(p) = app.manufacture.as_mut() {
        p.message = Some((text, error));
    }
}

fn file_stem(app: &SolveApp) -> String {
    app.session.cam.as_ref().map_or_else(|| "1001".into(), |c| {
        let stem = cam::post::file_stem(&c.program.name);
        if stem.is_empty() { c.program.number.to_string() } else { format!("{}_{stem}", c.program.number) }
    })
}

/// 27: schließt die Simulation: solange sie offen ist, steht nur sie rechts, und ein Dialog dahinter
/// wäre nicht zu sehen.
fn close_sim(app: &mut SolveApp) {
    if let Some(mut sim) = app.manufacture.as_mut().and_then(|p| p.sim3d.take()) {
        sim.restore_camera(app);
        app.preview.release_external();
    }
}

pub(crate) fn act(app: &mut SolveApp, action: Action) {
    if !matches!(
        action,
        Action::Run(..)
            | Action::OpenSetup
            | Action::NewSetup
            | Action::NcProgram
            | Action::View(_)
            | Action::ShowOrigin(_)
            | Action::SetupOk(_)
            | Action::PickContour
            | Action::OpenOp(_)
            | Action::OpOk(..)
            | Action::Edit(_)
    )
        && !cam_active(app)
        && let Some(p) = app.manufacture.as_mut()
    {
        p.window = true;
    }
    match action {
        Action::Run(id, params) => {
            let result = app.run(id, params);
            let text = match &result {
                Ok(v) => {
                    let warnings: Vec<&str> = v.get("warnings").and_then(Value::as_array).map(|w| w.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
                    match (id, warnings.is_empty()) {
                        (_, false) => format!("Erledigt, mit Hinweisen:\n• {}", warnings.join("\n• ")),
                        ("cam.setup", _) => "Setup übernommen".into(),
                        ("cam.setup_activate", _) => format!("Jetzt aktiv: {} (Programm {})", v["name"].as_str().unwrap_or("Setup"), v["number"]),
                        ("cam.setup_delete", _) => "Setup gelöscht".into(),
                        ("cam.vise", _) => format!("„{}“ ist aus der Bibliothek gelöscht", v["removed"].as_str().unwrap_or("Schraubstock")),
                        ("cam.machine_library", _) => {
                            let notes: Vec<&str> = v["notes"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                            let name = v["machine"]["name"].as_str().unwrap_or("Maschine");
                            if notes.is_empty() { format!("„{name}“ übernommen und für neue Teile gemerkt") } else { format!("„{name}“ übernommen. Bitte noch einmal ansehen:\n• {}", notes.join("\n• ")) }
                        }
                        ("cam.my_tools", _) => v["note"].as_str().filter(|n| !n.is_empty()).unwrap_or("Erledigt").to_string(),
                        _ => "Erledigt".into(),
                    }
                }
                Err(e) => e.clone(),
            };
            let ok = result.is_ok();
            message(app, text, !ok);
            if ok {
                refresh_3d(app);
            }
            if ok && let Some(p) = app.manufacture.as_mut() {
                p.sim = None;
                if matches!(id, "cam.setup_activate" | "cam.setup_delete") {
                    p.picked_op = None;
                    p.picked_setup = true;
                    p.op_dialog = None;
                    p.setup_dialog = None;
                }
                if OpKind::ALL.iter().any(|k| k.command() == id) {
                    p.replace = None;
                    p.name.clear();
                    p.page = Page::List;
                }
            }
        }
        // 7: Simulation wie Fusion: Rohteil, Werkzeug und Abspielleiste im 3D-Fenster.
        Action::SimulateOne(name) => open_sim(app, Some(name)),
        // 26 (JAK): mit mehreren Setups laufen alle nacheinander, mit Halt zum Umspannen.
        Action::Simulate if cam_active(app) => open_sim_with(app, crate::manufacture_sim::SimView::open_all),
        Action::SimulateSetup => open_sim(app, None),
        Action::Simulate => {
            set_page(app, Page::Simulation);
            let sim = app.session.cam.get_or_insert_with(solidcraft_engine::cmd::manufacture::fresh_cam).compute().map(|c| simulate(app, &c));
            match sim {
                Ok(sim) => {
                    if let Some(p) = app.manufacture.as_mut() {
                        p.message = None;
                        p.sim = Some(sim);
                        p.highlight = None;
                    }
                    refresh_3d(app);
                }
                Err(e) => message(app, e, true),
            }
        }
        Action::Edit(i) => {
            // 17 Teil 4: Muster und Manuelle NC haben ihren eigenen kleinen Dialog.
            if let Some(d) = crate::manufacture_pattern::PatternDialog::edit(app, i) {
                if let Some(p) = app.manufacture.as_mut() {
                    p.op_dialog = None;
                    p.setup_dialog = None;
                    p.manual_dialog = None;
                    p.pattern_dialog = Some(d);
                }
                return;
            }
            if let Some(d) = crate::manufacture_manual::ManualDialog::edit(app, i) {
                if let Some(p) = app.manufacture.as_mut() {
                    p.op_dialog = None;
                    p.setup_dialog = None;
                    p.manual_dialog = Some(d);
                }
                return;
            }
            if let Some(mut p) = app.manufacture.take() {
                // 6c/6c2: jede Bearbeitung öffnet ihren Dialog wie in Fusion.
                match crate::manufacture_op::OpDialog::edit(app, i) {
                    Some(d) => {
                        p.setup_dialog = None;
                        p.op_dialog = Some(d);
                    }
                    None => {
                        p.window = true;
                        p.edit(app, i);
                    }
                }
                app.manufacture = Some(p);
            }
        }
        Action::OpenOp(kind) => {
            if let Some(mut p) = app.manufacture.take() {
                p.setup_dialog = None;
                p.op_dialog = Some(crate::manufacture_op::OpDialog::new(app, kind));
                app.manufacture = Some(p);
            }
        }
        Action::OpOk(id, params) => match app.run(id, params) {
            Ok(v) => {
                let name = v.get("name").and_then(Value::as_str).map(str::to_string);
                let warnings: Vec<String> = v.get("warnings").and_then(Value::as_array).map(|w| w.iter().filter_map(Value::as_str).map(de_decimals).collect()).unwrap_or_default();
                // 28: eigene Schnittwerte erst merken, wenn die Bearbeitung wirklich steht.
                let own = app.manufacture.as_ref().and_then(|p| p.op_dialog.as_ref()).and_then(|d| d.to_remember(app));
                let kept = own.map(|o| {
                    let what = format!("{} mit „{}“", o.material.label(), o.tool.description);
                    match crate::manufacture_op::own_store::put(o) {
                        Ok(true) => (format!("Schnittwerte gemerkt für {what}"), false),
                        Ok(false) => ("Schnittwerte nicht gemerkt: eine Zahl ist null oder viel zu groß".into(), true),
                        Err(e) => (e, true),
                    }
                });
                if let Some((text, error)) = kept {
                    app.set_status(text, error);
                }
                if let Some(p) = app.manufacture.as_mut() {
                    p.op_dialog = None;
                    p.sim = None;
                    p.picked_op = name.clone();
                    p.message = Some((if warnings.is_empty() { "Bearbeitung angelegt".into() } else { format!("Erledigt, mit Hinweisen:\n• {}", warnings.join("\n• ")) }, false));
                }
                // Hinweise nur zu dieser Bearbeitung (sie beginnen schon mit ihrem Namen).
                let own: Vec<&String> = warnings.iter().filter(|w| name.as_deref().is_some_and(|n| w.starts_with(&format!("{n}:")))).collect();
                if !own.is_empty() {
                    app.set_status(own.iter().map(|w| w.as_str()).collect::<Vec<_>>().join(" · "), false);
                }
                refresh_3d(app);
            }
            Err(e) => {
                if let Some(d) = app.manufacture.as_mut().and_then(|p| p.op_dialog.as_mut()) {
                    d.error = Some(e);
                }
            }
        },
        Action::NewSetup => match app.run("cam.setup_new", json!({})) {
            Ok(v) => {
                if let Some(p) = app.manufacture.as_mut() {
                    p.picked_op = None;
                    p.picked_setup = true;
                }
                refresh_3d(app);
                message(app, format!("{} angelegt: Teil gewendet um X, Rohteil aus dem Setup davor. Im Setup-Fenster Ausrichtung und Nullpunkt prüfen.", v["name"].as_str().unwrap_or("Setup")), false);
                act(app, Action::OpenSetup);
            }
            Err(e) => message(app, e, true),
        },
        Action::NewVise => {
            let w = crate::manufacture_vise::Wizard::new(app);
            if let Some(p) = app.manufacture.as_mut() {
                p.library = None;
                p.vise_wizard = Some(Box::new(w));
            }
        }
        Action::OpenSetup => {
            if let Some(mut p) = app.manufacture.take() {
                p.op_dialog = None;
                p.setup_dialog = Some(crate::manufacture_setup::SetupDialog::new(app));
                app.manufacture = Some(p);
            }
        }
        // 6b: NC-Programm. Programmnummer, -name und -kommentar stehen bis zum eigenen
        // NC-Programm-Fenster im Setup-Reiter „Postprozess“; der öffnet sich gleich dort.
        Action::NcProgram => {
            if let Some(mut p) = app.manufacture.take() {
                let mut d = crate::manufacture_setup::SetupDialog::new(app);
                d.tab = crate::manufacture_setup::Tab::Post;
                p.setup_dialog = Some(d);
                app.manufacture = Some(p);
            }
        }
        Action::View(name) => {
            app.viewport.orbit_free = None;
            app.animate_view(name);
        }
        Action::ShowOrigin(on) => app.set_origin_shown(on),
        Action::SetupOk(params) => match app.run("cam.setup", params) {
            Ok(_) => {
                if let Some(mut p) = app.manufacture.take() {
                    p.setup_dialog = None;
                    p.load_setup(app);
                    p.sim = None;
                    p.message = Some(("Setup übernommen".into(), false));
                    app.manufacture = Some(p);
                }
                refresh_3d(app);
            }
            Err(e) => {
                if let Some(d) = app.manufacture.as_mut().and_then(|p| p.setup_dialog.as_mut()) {
                    d.error = Some(e);
                }
            }
        },
        Action::PickContour => {
            // 6a: noch kein Setup mit Modell → wie Fusion den Körper der Kante als Modell nehmen
            // (Rohteil = Körper, Nullpunkt links vorne oben).
            let placed = app.session.cam.as_ref().is_some_and(|c| c.program.setup.model_body.is_some());
            let edge_body = app.session.selection.iter().find_map(|s| match s {
                solidcraft_engine::Sel::Edge { body, .. } => Some(body.clone()),
                _ => None,
            });
            if !placed && let Some(body) = edge_body {
                let r = app.run("cam.setup", json!({"body": body, "stock": {"mode": "relative_box", "offset_mode": "none"}, "origin": {"mode": "stock_box_point", "point": [0, 0, 2]}}));
                if let Err(e) = r {
                    message(app, e, true);
                    return;
                }
            }
            if let Some(mut p) = app.manufacture.take() {
                if let Err(e) = p.pick_contour(app) {
                    p.message = Some((e, true));
                }
                app.manufacture = Some(p);
            }
        }
        Action::NewOperation(kind) => {
            if let Some(mut p) = app.manufacture.take() {
                p.new_operation(app, kind);
                p.page = Page::Operation;
                app.manufacture = Some(p);
            }
        }
        Action::OpenProbe => {
            let d = crate::manufacture_probe::ProbeDialog::new(app);
            if let Some(p) = app.manufacture.as_mut() {
                p.op_dialog = None;
                p.setup_dialog = None;
                p.manual_dialog = None;
                p.library = None;
                p.probe_dialog = Some(d);
            }
        }
        Action::ProbeSave(params) => {
            app.pick_save(&format!("m{}.mcs", cam::probe::MACRO), &["mcs"], move |app, path| {
                let Some(path) = path else { return };
                let mut params = params.clone();
                params["path"] = json!(path);
                match app.run("cam.probe_wcs", params) {
                    Ok(v) => {
                        let wcs = v["wcs"].as_u64().unwrap_or(54);
                        let name = std::path::Path::new(&path).file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
                        let other = if name == format!("m{}.mcs", cam::probe::MACRO) { String::new() } else { format!("\n⚠ Am Mach4-Rechner muss die Datei m{}.mcs heißen.", cam::probe::MACRO) };
                        message(app, format!("Gesperrte Antastvorlage für G{wcs} gespeichert: {path}{other}\nVor Einsatz Maschinenprofil fachlich prüfen lassen. Siehe ANTASTEN.md."), false);
                    }
                    Err(e) => message(app, e, true),
                }
            });
        }
        Action::OpenManual => {
            // Wie Fusion: hinter der im Browser ausgewählten Bearbeitung.
            let after = app.manufacture.as_ref().and_then(|p| p.picked_op.clone()).and_then(|n| app.session.cam.as_ref()?.program.operations.iter().position(|o| o.name == n));
            let d = crate::manufacture_manual::ManualDialog::new(app, after);
            if let Some(p) = app.manufacture.as_mut() {
                p.op_dialog = None;
                p.setup_dialog = None;
                p.manual_dialog = Some(d);
            }
        }
        Action::TemplateRun(id, params) => {
            let r = app.run(id, params);
            match r {
                Ok(v) => {
                    let text = if let Some(n) = v.get("name").and_then(Value::as_str) {
                        format!("Vorlage „{n}“ gespeichert – VERWALTEN → Vorlagenbibliothek.")
                    } else if let Some(ops) = v.get("operations").and_then(Value::as_array) {
                        let w: Vec<String> = v.get("warnings").and_then(Value::as_array).map(|w| w.iter().filter_map(Value::as_str).map(de_decimals).collect()).unwrap_or_default();
                        let mut t = format!("Eingefügt: {}.", ops.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "));
                        t.push_str(" Ketten/Löcher stammen vom Teil der Vorlage – mit ⚠ markierte Bearbeitungen prüfen.");
                        if !w.is_empty() {
                            t.push_str(&format!("\n• {}", w.join("\n• ")));
                        }
                        t
                    } else {
                        "Vorlage gelöscht.".into()
                    };
                    if let Some(p) = app.manufacture.as_mut() {
                        p.sim = None;
                    }
                    message(app, text, false);
                    refresh_3d(app);
                }
                Err(e) => message(app, e, true),
            }
            load_templates(app);
        }
        Action::RecognizeHoles => match crate::manufacture_op::recognize_holes(app) {
            Err(e) => message(app, e, true),
            Ok((cmds, notes)) => {
                let mut made = 0;
                let mut errors = Vec::new();
                for (id, params) in cmds {
                    match app.run(&id, params) {
                        Ok(_) => made += 1,
                        Err(e) => errors.push(e),
                    }
                }
                let mut text = format!("Bohrungserkennung: {made} Bohren-Bearbeitung(en) angelegt.");
                for n in notes.iter().chain(errors.iter()) {
                    text.push_str(&format!("\n• {n}"));
                }
                if let Some(p) = app.manufacture.as_mut() {
                    p.sim = None;
                }
                message(app, text, !errors.is_empty());
                refresh_3d(app);
            }
        },
        Action::NewFolder => {
            let index = app.manufacture.as_ref().and_then(|p| p.picked_op.clone()).and_then(|n| app.session.cam.as_ref()?.program.operations.iter().position(|o| o.name == n));
            match index {
                None => message(app, "Neuer Ordner: erst eine Bearbeitung im Browser anklicken – der Ordner nimmt sie auf. Weitere per Rechtsklick → In Ordner.".into(), true),
                Some(i) => match app.run("cam.folder", json!({"index": i})) {
                    Ok(v) => {
                        let f = v.get("folder").and_then(Value::as_str).unwrap_or("").to_string();
                        if let Some(p) = app.manufacture.as_mut() {
                            p.renaming_folder = Some((f.clone(), f));
                        }
                    }
                    Err(e) => message(app, e, true),
                },
            }
        }
        Action::OpenPatternWith(names) => {
            if let Some(mut d) = crate::manufacture_pattern::PatternDialog::new(app, None) {
                for (n, on) in &mut d.ops {
                    *on = names.contains(n);
                }
                if let Some(p) = app.manufacture.as_mut() {
                    p.op_dialog = None;
                    p.setup_dialog = None;
                    p.manual_dialog = None;
                    p.pattern_dialog = Some(d);
                }
            }
        }
        Action::OpenPattern => {
            let picked = app.manufacture.as_ref().and_then(|p| p.picked_op.clone());
            match crate::manufacture_pattern::PatternDialog::new(app, picked.as_deref()) {
                Some(d) => {
                    if let Some(p) = app.manufacture.as_mut() {
                        p.op_dialog = None;
                        p.setup_dialog = None;
                        p.manual_dialog = None;
                        p.pattern_dialog = Some(d);
                    }
                }
                None => message(app, "Muster: erst ein Setup mit Bearbeitungen anlegen.".into(), true),
            }
        }
        Action::OpenPathEdit(name) => {
            let name = name.or_else(|| app.manufacture.as_ref().and_then(|p| p.picked_op.clone()));
            let Some(name) = name else {
                message(app, "Bahn bearbeiten: erst eine Bearbeitung im Browser anklicken.".into(), true);
                return;
            };
            if app.manufacture.as_ref().is_some_and(|p| p.sim3d.is_some()) {
                message(app, "Bahn bearbeiten: erst die Simulation schließen.".into(), true);
                return;
            }
            match crate::manufacture_edit::EditDialog::open(app, &name) {
                Ok(d) => {
                    if let Some(p) = app.manufacture.as_mut() {
                        p.op_dialog = None;
                        p.setup_dialog = None;
                        p.manual_dialog = None;
                        p.pattern_dialog = None;
                        p.picked_op = Some(name);
                        p.path_edit = Some(d);
                    }
                }
                Err(e) => message(app, e, true),
            }
        }
        Action::PathEditOk(params) => match app.run("cam.path_edit", params) {
            Ok(v) => {
                let n = v.get("edits").and_then(Value::as_u64).unwrap_or(0);
                let name = v.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                let warnings: Vec<String> = v.get("warnings").and_then(Value::as_array).map(|w| w.iter().filter_map(Value::as_str).map(|t| de_decimals(t.split_once(": ").map_or(t, |x| x.1))).collect()).unwrap_or_default();
                if let Some(p) = app.manufacture.as_mut() {
                    p.path_edit = None;
                    p.sim = None;
                }
                let head = if n == 0 { format!("{name}: Bahn wieder wie gerechnet (keine Änderungen).") } else { format!("{name}: {n} Änderung(en) an der Bahn.") };
                let text = if warnings.is_empty() { head } else { format!("{head}\n• {}", warnings.join("\n• ")) };
                message(app, text, false);
                refresh_3d(app);
            }
            Err(e) => {
                if let Some(d) = app.manufacture.as_mut().and_then(|p| p.path_edit.as_mut()) {
                    d.error = Some(e);
                } else {
                    message(app, e, true);
                }
            }
        },
        Action::PatternOk(params) => match app.run("cam.pattern", params) {
            Ok(v) => {
                let name = v.get("name").and_then(Value::as_str).map(str::to_string);
                let copies = v.get("copies").and_then(Value::as_u64).unwrap_or(0);
                let warnings: Vec<String> = v.get("warnings").and_then(Value::as_array).map(|w| w.iter().filter_map(Value::as_str).map(de_decimals).collect()).unwrap_or_default();
                if let Some(p) = app.manufacture.as_mut() {
                    p.pattern_dialog = None;
                    p.sim = None;
                    p.picked_op = name;
                }
                let text = if warnings.is_empty() { format!("Muster: {copies} Kopien.") } else { format!("Muster: {copies} Kopien, mit Hinweisen:\n• {}", warnings.join("\n• ")) };
                message(app, text, false);
                refresh_3d(app);
            }
            Err(e) => {
                if let Some(d) = app.manufacture.as_mut().and_then(|p| p.pattern_dialog.as_mut()) {
                    d.error = Some(e);
                } else {
                    message(app, e, true);
                }
            }
        },
        Action::ManualOk(params) => match app.run("cam.manual_nc", params) {
            Ok(v) => {
                let name = v.get("name").and_then(Value::as_str).map(str::to_string);
                let warnings: Vec<String> = v.get("warnings").and_then(Value::as_array).map(|w| w.iter().filter_map(Value::as_str).map(de_decimals).collect()).unwrap_or_default();
                if let Some(p) = app.manufacture.as_mut() {
                    p.manual_dialog = None;
                    p.sim = None;
                    p.picked_op = name;
                }
                if !warnings.is_empty() {
                    message(app, format!("Erledigt, mit Hinweisen:\n• {}", warnings.join("\n• ")), false);
                }
                refresh_3d(app);
            }
            Err(e) => {
                if let Some(d) = app.manufacture.as_mut().and_then(|p| p.manual_dialog.as_mut()) {
                    d.error = Some(e);
                } else {
                    message(app, e, true);
                }
            }
        },
        // 17 Teil 3: erst der Dialog (Programm, Setups, G-Code-Vorschau), dann Speichern.
        Action::Post => {
            close_sim(app);
            let d = crate::manufacture_post::PostDialog::open(app);
            if let Some(p) = app.manufacture.as_mut() {
                p.library = None;
                p.post_dialog = Some(d);
            }
        }
        // 27: derselbe Dialog, nach einem Fräserbruch ab der Zeile aus der Simulation.
        Action::ResumeAt(line) => {
            close_sim(app);
            let d = crate::manufacture_post::PostDialog::open_at(app, line);
            if let Some(p) = app.manufacture.as_mut() {
                p.library = None;
                p.post_dialog = Some(d);
            }
        }
        Action::PostSave(params, suggested) => {
            let ext = app.session.cam.as_ref().map_or_else(|| "tap".to_string(), |c| c.post.extension.clone());
            let name = if suggested.is_empty() { format!("{}.{ext}", file_stem(app)) } else { suggested };
            app.pick_save(&name, &[ext.as_str(), "nc"], move |app, path| {
                if let Some(path) = path {
                    let mut params = params;
                    params["path"] = json!(path);
                    let r = app.run("cam.post", params);
                    match r {
                        Ok(v) => {
                            let files: Vec<&str> = v["written"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
                            message(app, format!("G-Code gespeichert: {}\nModellprüfung abgeschlossen. Maschinenwerte und Aufspannung separat prüfen.", files.join(", ")), false);
                        }
                        Err(e) => message(app, e, true),
                    }
                }
            });
        }
        Action::SetupSheet => {
            let name = format!("{}_Einrichteblatt.html", file_stem(app));
            app.pick_save(&name, &["html"], |app, path| {
                let Some(path) = path else { return };
                match crate::manufacture_sheet::start(app, path) {
                    Ok(job) => {
                        message(app, "Einrichteblatt wird gerechnet …".into(), false);
                        if let Some(p) = app.manufacture.as_mut() {
                            p.sheet = Some(job);
                        }
                    }
                    Err(e) => message(app, format!("Kein Einrichteblatt: {e}"), true),
                }
            });
        }
        Action::Save => {
            let name = format!("{}.jakcam", file_stem(app));
            app.pick_save(&name, &["jakcam"], |app, path| {
                if let Some(path) = path {
                    match app.run("cam.save", json!({"path": path})) {
                        Ok(_) => message(app, format!("CAM gespeichert: {path}"), false),
                        Err(e) => message(app, e, true),
                    }
                }
            });
        }
        Action::Open => {
            app.pick_open_for(&["jakcam"], |app, path| {
                if let Some(path) = path {
                    match app.run("cam.open", json!({"path": path})) {
                        Ok(_) => {
                            if let Some(mut p) = app.manufacture.take() {
                                p.load_setup(app);
                                p.sim = None;
                                p.page = Page::List;
                                p.message = Some((format!("Geöffnet: {path}"), false));
                                app.manufacture = Some(p);
                            }
                        }
                        Err(e) => message(app, e, true),
                    }
                }
            });
        }
        Action::ImportTools => {
            app.pick_open_for(&["json", "tools"], |app, path| {
                if let Some(path) = path {
                    match app.run("cam.tool_library", json!({"import_fusion": path})) {
                        Ok(v) => {
                            let notes: Vec<&str> = v["notes"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
                            let n = v["tools"].as_array().map_or(0, Vec::len);
                            let extra = if notes.is_empty() { String::new() } else { format!("\n• {}", notes.join("\n• ")) };
                            message(app, format!("Werkzeuge eingelesen, jetzt {n} in der Bibliothek{extra}"), false);
                        }
                        Err(e) => message(app, e, true),
                    }
                }
            });
        }
    }
}

/// 9.1: Art eines Bahnstücks im 3D-Fenster – Farben wie Fusion.
pub(crate) const PATH_CUT: u8 = 0;
pub(crate) const PATH_RAPID: u8 = 1;
/// An-/Abfahren, Eintauchen, Rampen (langsamer als der Schnittvorschub oder senkrecht nach unten).
pub(crate) const PATH_LEAD: u8 = 2;

/// Werkzeug einer Bearbeitung fürs 3D-Fenster: Name, Ø, Ausspannlänge, Startpunkt (Welt), Spitze.
pub(crate) type ViewTool = (String, f64, f64, [f64; 3], Option<cam::tool::Cone>);

fn paths3d(computed: &cam::program::Computed, frame: WorkFrame) -> (Vec<(Vec<[f64; 3]>, u8, String)>, Vec<ViewTool>) {
    const MAX_POINTS: usize = 400_000;
    let w = |p: [f64; 3]| frame.world(p);
    let mut out: Vec<(Vec<[f64; 3]>, u8, String)> = Vec::new();
    let mut tools: Vec<ViewTool> = Vec::new();
    let mut total = 0usize;
    for sec in &computed.sections {
        let path = sec.toolpath.expanded();
        // Schnittvorschub = der schnellste Vorschub der Bearbeitung; langsamere Stücke sind
        // Eintauchen, Rampen, An- und Abfahren.
        let main = path
            .moves
            .iter()
            .filter_map(|m| match m {
                cam::Move::Linear { feed, .. } | cam::Move::Arc { feed, .. } => Some(*feed),
                _ => None,
            })
            .fold(0.0, f64::max);
        // Nur senkrecht (Bohren): das Eintauchen ist der Schnitt.
        let mut prev: Option<[f64; 3]> = None;
        let lateral = path.moves.iter().any(|m| {
            let to = match m {
                cam::Move::Rapid(p) => {
                    prev = Some(*p);
                    return false;
                }
                cam::Move::Linear { to, .. } => *to,
                cam::Move::Arc { .. } => return true,
                cam::Move::Drill { .. } => return false,
            };
            let side = prev.is_some_and(|a| (to[0] - a[0]).hypot(to[1] - a[1]) > 1e-6);
            prev = Some(to);
            side
        });
        let mut at: Option<[f64; 3]> = None;
        let mut first: Option<[f64; 3]> = None;
        let mut run: Vec<[f64; 3]> = Vec::new();
        let mut kind = PATH_CUT;
        let emit = |run: &mut Vec<[f64; 3]>, kind: u8, out: &mut Vec<(Vec<[f64; 3]>, u8, String)>, total: &mut usize| {
            if run.len() > 1 {
                *total += run.len();
                // 17 Teil 4: Kopien eines Musters gehören zum Muster (Auge, Anklicken).
                out.push((std::mem::take(run), kind, sec.pattern.clone().unwrap_or_else(|| sec.name.clone())));
            }
            run.clear();
        };
        // Ein Stück der Art `k` von `from` über `pts` anhängen.
        let add = |k: u8, from: [f64; 3], pts: &[[f64; 3]], run: &mut Vec<[f64; 3]>, kind: &mut u8, out: &mut Vec<(Vec<[f64; 3]>, u8, String)>, total: &mut usize| {
            if *kind != k || run.is_empty() {
                let keep = run.last().copied();
                emit(run, *kind, out, total);
                *kind = k;
                let _ = keep;
                run.push(w(from));
            }
            for q in pts {
                run.push(w(*q));
            }
        };
        for m in &path.moves {
            if total > MAX_POINTS {
                break;
            }
            match *m {
                cam::Move::Rapid(p) => {
                    if let Some(a) = at {
                        add(PATH_RAPID, a, &[p], &mut run, &mut kind, &mut out, &mut total);
                    }
                    at = Some(p);
                }
                cam::Move::Linear { to, feed } => {
                    let from = at.unwrap_or(to);
                    let plunge = (to[0] - from[0]).hypot(to[1] - from[1]) < 1e-6 && to[2] < from[2] - 1e-6;
                    let k = if (plunge && lateral) || feed < main * 0.99 { PATH_LEAD } else { PATH_CUT };
                    if first.is_none() {
                        first = Some(from);
                    }
                    add(k, from, &[to], &mut run, &mut kind, &mut out, &mut total);
                    at = Some(to);
                }
                cam::Move::Arc { to, center, clockwise, feed } => {
                    let from = at.unwrap_or(to);
                    let r = (from[0] - center[0]).hypot(from[1] - center[1]);
                    let a0 = (from[1] - center[1]).atan2(from[0] - center[0]);
                    let a1 = (to[1] - center[1]).atan2(to[0] - center[0]);
                    let tau = std::f64::consts::TAU;
                    let mut sweep = a1 - a0;
                    if clockwise {
                        while sweep >= -1e-9 {
                            sweep -= tau;
                        }
                    } else {
                        while sweep <= 1e-9 {
                            sweep += tau;
                        }
                    }
                    let n = ((sweep.abs() * r / 0.5).ceil() as usize).clamp(4, 720);
                    let pts: Vec<[f64; 3]> = (1..=n)
                        .map(|i| {
                            let t = i as f64 / n as f64;
                            let a = a0 + sweep * t;
                            [center[0] + r * a.cos(), center[1] + r * a.sin(), from[2] + (to[2] - from[2]) * t]
                        })
                        .collect();
                    let k = if feed < main * 0.99 { PATH_LEAD } else { PATH_CUT };
                    if first.is_none() {
                        first = Some(from);
                    }
                    add(k, from, &pts, &mut run, &mut kind, &mut out, &mut total);
                    at = Some(to);
                }
                cam::Move::Drill { x, y, retract, bottom, .. } => {
                    // Bohren: Eilgang über das Loch, Bohren (Schnitt), zurück auf die Rückzugshöhe.
                    let from = at.unwrap_or([x, y, retract]);
                    let over = [x, y, retract];
                    if from != over {
                        add(PATH_RAPID, from, &[over], &mut run, &mut kind, &mut out, &mut total);
                    }
                    if first.is_none() {
                        first = Some(over);
                    }
                    add(PATH_CUT, over, &[[x, y, bottom]], &mut run, &mut kind, &mut out, &mut total);
                    add(PATH_RAPID, [x, y, bottom], &[over], &mut run, &mut kind, &mut out, &mut total);
                    at = Some(over);
                }
            }
        }
        emit(&mut run, kind, &mut out, &mut total);
        if let Some(f) = first {
            tools.push((sec.pattern.clone().unwrap_or_else(|| sec.name.clone()), sec.tool.diameter, sec.tool.stickout, w(f), sec.tool.cone()));
        }
    }
    (out, tools)
}

/// 14/16: Werkstück → Bildschirm-Welt: Welt = m · (Werkstück + o).
///
/// 16 (JAK): Bei einem gedrehten Setup bleiben Tisch und Schraubstock stehen, nur das Teil
/// liegt gedreht drin ([`WorkFrame::upright`], `m` = 1). Solange eine Bearbeitung offen ist,
/// steht das echte Modell da (nur das lässt sich anklicken) und alles andere liegt darauf (`m`).
/// 26 (JAK): die Kamera dreht dabei mit ([`TurnedView`]), im Bild bleibt das Teil also genau
/// so liegen wie im Setup.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkFrame {
    pub o: [f64; 3],
    pub m: [[f64; 3]; 3],
}

const ID3: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

impl Default for WorkFrame {
    fn default() -> Self {
        WorkFrame { o: [0.0; 3], m: ID3 }
    }
}

impl WorkFrame {
    /// Eine Box (Werkstück) als Box in der Welt: beide Ecken umgerechnet, wieder sortiert.
    pub fn world_box(&self, a: [f64; 3], b: [f64; 3]) -> ([f64; 3], [f64; 3]) {
        let (p, q) = (self.world(a), self.world(b));
        ([p[0].min(q[0]), p[1].min(q[1]), p[2].min(q[2])], [p[0].max(q[0]), p[1].max(q[1]), p[2].max(q[2])])
    }

    pub fn world(&self, p: [f64; 3]) -> [f64; 3] {
        let q = [p[0] + self.o[0], p[1] + self.o[1], p[2] + self.o[2]];
        [0, 1, 2].map(|i| self.m[i][0] * q[0] + self.m[i][1] * q[1] + self.m[i][2] * q[2])
    }

    /// Welt → Werkstück, die Umkehrung von [`WorkFrame::world`].
    pub fn work(&self, p: [f64; 3]) -> [f64; 3] {
        [0, 1, 2].map(|i| (0..3).map(|k| self.m[k][i] * p[k]).sum::<f64>() - self.o[i])
    }

    /// Eine Richtung des Werkstücks in der Welt.
    fn turned(&self, v: [f64; 3]) -> [f64; 3] {
        [0, 1, 2].map(|i| (0..3).map(|k| self.m[i][k] * v[k]).sum())
    }

    pub fn upright(o: [f64; 3]) -> Self {
        WorkFrame { o, m: ID3 }
    }

    /// Back onto the model as drawn: work → model coordinates of `su`.
    pub fn on_model(su: &cam::Setup) -> Self {
        let r = su.orientation.matrix();
        // Rückdrehung = transponiert.
        WorkFrame { o: su.origin_world, m: [0, 1, 2].map(|i| [r[0][i], r[1][i], r[2][i]]) }
    }

    pub fn is_upright(&self) -> bool {
        self.m == ID3
    }
}

/// 26: das echte Modell steht im Bild wie im gedrehten Setup, weil die Kamera um das Modell
/// herumgedreht ist: Blickrichtung, Orbit, Würfel und Ansichten folgen dem Rahmen `view`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct TurnedView {
    /// Der Entwurf, zu dem die Kamera gehört.
    tab: u64,
    /// Rahmen des aufrechten Bildes (gedrehtes Teil) und des echten Modells.
    upright: WorkFrame,
    model: WorkFrame,
    /// Ansichtsrahmen der Kamera vorher und solange das Modell so gezeigt wird.
    before: Option<solidcraft_viewport::ViewFrame>,
    view: solidcraft_viewport::ViewFrame,
}

impl TurnedView {
    fn of(app: &SolveApp) -> Option<TurnedView> {
        use cad_values::Vec3;
        let st = app.session.cam.as_ref()?;
        let su = &st.program.setup;
        if su.model_body.is_none() || su.orientation.is_normal() {
            return None;
        }
        let model = WorkFrame::on_model(su);
        let turn = |v: Vec3| {
            let q = model.turned([v.x, v.y, v.z]);
            Vec3::new(q[0], q[1], q[2])
        };
        let before = app.session.doc.view_frame;
        let cam = solidcraft_viewport::Camera { frame: before, ..app.cam };
        let view = solidcraft_viewport::ViewFrame::new(turn(cam.from_frame(Vec3::new(0.0, -1.0, 0.0))), turn(cam.up_dir()))?;
        Some(TurnedView { tab: app.docs.current_tab(), upright: WorkFrame::upright(turned_shift(su, st.model.as_deref())), model, before, view })
    }

    /// Dieselbe Ansicht, von `from` nach `to` umgerechnet (Winkel und Abstand bleiben).
    fn carry(app: &mut SolveApp, from: &WorkFrame, to: &WorkFrame, frame: Option<solidcraft_viewport::ViewFrame>) {
        let t = app.cam.target;
        let q = to.world(from.work([t.x, t.y, t.z]));
        app.cam_anim = None;
        app.cam.target = cad_values::Vec3::new(q[0], q[1], q[2]);
        app.cam.frame = frame;
    }
}

thread_local! {
    /// 26: eine Bearbeitung im gedrehten Setup ist offen (siehe [`TurnedView`]).
    static TURNED: std::cell::Cell<Option<TurnedView>> = const { std::cell::Cell::new(None) };
}

fn on_model() -> bool {
    TURNED.with(std::cell::Cell::get).is_some()
}

/// 26: der Ansichtsrahmen, den die Kamera haben soll: der des Entwurfs, außer eine Bearbeitung
/// im gedrehten Setup ist offen.
pub(crate) fn view_frame(app: &SolveApp) -> Option<solidcraft_viewport::ViewFrame> {
    match TURNED.with(std::cell::Cell::get) {
        Some(v) if v.tab == app.docs.current_tab() => Some(v.view),
        _ => app.session.doc.view_frame,
    }
}

/// 26: das Licht kommt weiter von dort, wo im Bild oben ist, auch wenn die Kamera um das echte
/// Modell herumgedreht ist (`sky`: Richtung nach oben und Schalter, siehe `sky_uniform`).
pub(crate) fn turned_sky(sky: [f32; 4]) -> [f32; 4] {
    let Some(v) = TURNED.with(std::cell::Cell::get) else { return sky };
    let up = v.model.turned([sky[0], sky[1], sky[2]].map(f64::from));
    [up[0] as f32, up[1] as f32, up[2] as f32, sky[3]]
}

/// 26: Modell und Kamera in die Lage bringen, die `want` verlangt. Im Bild ändert sich nichts.
fn turn_view(app: &mut SolveApp, want: bool) {
    let old = TURNED.with(std::cell::Cell::get);
    let tab = app.docs.active_tab();
    let new = if want { TurnedView::of(app) } else { None };
    if old == new {
        return;
    }
    if let Some(v) = old.filter(|v| v.tab == tab) {
        TurnedView::carry(app, &v.model, &v.upright, app.session.doc.view_frame);
    }
    if let Some(v) = new {
        TurnedView::carry(app, &v.upright, &v.model, Some(v.view));
    }
    TURNED.with(|c| c.set(new));
}

/// 16: wo die Mitte des Modells liegt – in der Welt und im Werkstück. Ein gedrehtes Teil wird um
/// seine Mitte gedreht gezeigt (es bleibt, wo es ist; Tisch und Schraubstock darunter).
pub(crate) fn turned_shift(su: &cam::Setup, model: Option<&cam::surface::TriMesh>) -> [f64; 3] {
    let c_work = match model {
        Some(m) if m.min[0].is_finite() && m.max[0].is_finite() => [0, 1, 2].map(|k| (m.min[k] + m.max[k]) / 2.0),
        _ => [0, 1, 2].map(|k| (su.stock.min[k] + su.stock.max[k]) / 2.0),
    };
    let c_world = su.to_world(c_work);
    [0, 1, 2].map(|k| c_world[k] - c_work[k])
}

/// 14/16: der Rahmen des aktiven Setups fürs Modellfenster.
pub(crate) fn work_frame(app: &SolveApp) -> WorkFrame {
    let Some(st) = app.session.cam.as_ref() else { return WorkFrame::upright(work_origin(app)) };
    let su = &st.program.setup;
    if su.model_body.is_none() || su.orientation.is_normal() {
        return WorkFrame::upright(work_origin(app));
    }
    if on_model() {
        return WorkFrame::on_model(su);
    }
    WorkFrame::upright(turned_shift(su, st.model.as_deref()))
}

/// 6a: wo Werkstück-X0 Y0 Z0 im Modell liegt: aus dem Setup (Modell gewählt), sonst wie vor 6a.
pub(crate) fn work_origin(app: &SolveApp) -> [f64; 3] {
    match app.session.cam.as_ref().map(|c| &c.program.setup) {
        Some(su) if su.model_body.is_some() => su.origin_world,
        _ => app.manufacture.as_ref().and_then(|p| p.origin).unwrap_or([0.0; 3]),
    }
}

/// Werkzeugwege fürs 3D-Fenster neu berechnen (nach jeder Änderung am Programm).
fn refresh_3d(app: &mut SolveApp) {
    let Some(st) = app.session.cam.as_ref() else {
        // 9.1: ohne CAM-Daten (neuer Entwurf) keine alten Bahnen stehen lassen.
        if let Some(p) = app.manufacture.as_mut() {
            p.view3d.clear();
            p.view_tools.clear();
            p.picked_op = None;
        }
        return;
    };
    let frame = work_frame(app);
    // 29: rechnet es noch, bleiben die alten Bahnen stehen (siehe `show`).
    let (computed, pending) = if solidcraft_engine::cmd::manufacture_wait::is_beside() { crate::manufacture_busy::beside(|| st.compute()) } else { (st.compute(), false) };
    if pending || computed.as_ref().is_err_and(|e| crate::manufacture_busy::is_pending(e)) {
        if let Some(p) = app.manufacture.as_mut() {
            p.stale = true;
        }
        return;
    }
    let computed = computed.ok();
    let times = computed.as_ref().map(|c| st.times(c)).unwrap_or_default();
    let names: Vec<String> = st.program.operations.iter().map(|o| o.name.clone()).collect();
    let (lines, tools) = computed.as_ref().map(|c| paths3d(c, frame)).unwrap_or_default();
    let warnings = computed.as_ref().map(|c| warnings_by_op(&c.warnings, &names)).unwrap_or_default();
    if let Some(p) = app.manufacture.as_mut() {
        p.view3d = lines;
        p.view_tools = tools;
        p.op_warnings = warnings;
        p.op_times = times.into_iter().map(|t| (t.name, (t.seconds, t.air))).collect();
        p.stale = false;
    }
}

/// 17: die Warnungen einer Berechnung den Bearbeitungen zuordnen („2D-Kontur1: …“). Der längste
/// passende Name gewinnt (sonst bekäme „Bohren1“ auch die von „Bohren11“).
fn warnings_by_op(warnings: &[String], names: &[String]) -> BTreeMap<String, Vec<String>> {
    let mut by: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for w in warnings {
        let owner = names.iter().filter(|n| w.starts_with(&format!("{n}:")) || w.starts_with(&format!("{n} "))).max_by_key(|n| n.len());
        if let Some(n) = owner {
            let text = de_decimals(w[n.len()..].trim_start_matches(':').trim());
            by.entry(n.clone()).or_default().push(text);
        }
    }
    by
}

/// Solid JAK 5d: die Werkzeugwege über dem Modell zeichnen (Schnitt blau, Eilgang gelb), wie Fusion.
pub(crate) fn paint_paths(app: &SolveApp, painter: &egui::Painter, to_screen: impl Fn([f64; 3]) -> Option<egui::Pos2>) {
    let Some(p) = app.manufacture.as_ref() else { return };
    // 27: beim Einrichten nur der Schraubstock.
    if let Some(w) = &p.vise_wizard {
        crate::manufacture_vise::paint(w, painter, &to_screen);
        return;
    }
    // 7: in der Simulation nur Werkzeug und Bahn der Simulation.
    if let Some(s) = &p.sim3d {
        s.paint(painter, &to_screen);
        return;
    }
    // 6a: Rohteil halbdurchsichtig, Box-Punkte und Achsenkreuz, solange das Setup offen ist.
    if let Some(d) = &p.setup_dialog {
        crate::manufacture_setup::paint(d, painter, &to_screen);
    }
    // 17 Teil 4: Bahn bearbeiten – nur die Vorschau der bearbeiteten Bahn.
    if let Some(d) = &p.path_edit {
        crate::manufacture_edit::paint(d, work_frame(app), painter, &to_screen);
        return;
    }
    // 6c: ausgewählte Ketten und (Reiter Höhen) die Höhen als farbige Rahmen.
    if let Some(d) = &p.op_dialog {
        crate::manufacture_op::paint(app, d, work_frame(app), painter, &to_screen);
    }
    // 9.1: Setup angeklickt: Rohteil halbdurchsichtig grün, wie Fusion.
    if p.picked_setup
        && p.setup_dialog.is_none()
        && let Some(st) = app.session.cam.as_ref()
    {
        // 26: bei offener Bearbeitung nur die Kanten, damit die Flächen gut zu sehen sind.
        let filled = p.op_dialog.is_none();
        let fr = work_frame(app);
        let (a, b) = (st.program.setup.stock.min, st.program.setup.stock.max);
        let c = |i: usize| fr.world([if i & 1 == 0 { a[0] } else { b[0] }, if i & 2 == 0 { a[1] } else { b[1] }, if i & 4 == 0 { a[2] } else { b[2] }]);
        let fill = egui::Color32::from_rgba_unmultiplied(120, 200, 90, 45);
        let edge = egui::Stroke::new(1.0, egui::Color32::from_rgb(120, 200, 90));
        for f in [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]] {
            let q: Vec<egui::Pos2> = f.iter().filter_map(|i| to_screen(c(*i))).collect();
            if filled && q.len() == 4 {
                painter.add(egui::Shape::convex_polygon(convex_hull_2d(q), fill, egui::Stroke::NONE));
            }
        }
        for (i, j) in [(0, 1), (1, 3), (3, 2), (2, 0), (4, 5), (5, 7), (7, 6), (6, 4), (0, 4), (1, 5), (2, 6), (3, 7)] {
            if let (Some(u), Some(v)) = (to_screen(c(i)), to_screen(c(j))) {
                painter.line_segment([u, v], edge);
            }
        }
        // 27: die Rohteile der anderen Teile.
        if let Some(q) = st.program.setup.many() {
            crate::manufacture_setup::paint_copies(painter, q, (a, b), &|q| to_screen(fr.world(q)));
        }
    }
    // 9.1: Maße beim Ausrichten auch ohne Simulation.
    if let Some(f) = &p.fixturing {
        let fr = work_frame(app);
        f.paint_measures(painter, &|q: [f64; 3]| to_screen(fr.world(q)));
    }
    // 9.1: wie Fusion: Schnitt blau, Eilgang gelb (gestrichelt), An-/Abfahren grün, kleine
    // Pfeile in Fahrtrichtung. Eine angeklickte Bearbeitung steht allein, mit ihrem Werkzeug.
    // 17 (JAK): beim Bearbeiten nur die eigene Bahn (eine neue Bearbeitung hat noch keine),
    // sonst die angeklickte allein, sonst alle mit offenem Auge.
    let editing = p.op_dialog.as_ref().map(|d| if d.replace.is_some() { d.name.as_str() } else { "" });
    let picked = editing.or(p.picked_op.as_deref());
    // 17 Teil 4: bei Mehrfachauswahl alle ausgewählten.
    let multi = editing.is_none() && p.multi.len() > 1;
    let wide = if picked.is_some() { 1.8 } else { 1.3 };
    let cut = egui::Stroke::new(wide, egui::Color32::from_rgb(40, 130, 255));
    let lead = egui::Stroke::new(wide, egui::Color32::from_rgb(40, 200, 80));
    let rapid = egui::Stroke::new(1.0, egui::Color32::from_rgb(235, 200, 40));
    let mut arrows = 0usize;
    for (line, kind, name) in &p.view3d {
        if (multi && !p.multi.contains(name)) || (!multi && picked.is_some_and(|n| n != name)) || (picked.is_none() && p.hidden_ops.contains(name)) {
            continue;
        }
        let pts: Vec<egui::Pos2> = line.iter().filter_map(|q| to_screen(*q)).collect();
        if pts.len() < 2 {
            continue;
        }
        let st = match *kind {
            PATH_RAPID => rapid,
            PATH_LEAD => lead,
            _ => cut,
        };
        if *kind == PATH_RAPID {
            painter.extend(egui::Shape::dashed_line(&pts, rapid, 4.0, 3.0));
        } else {
            // Pfeile: auf jedem Stück, das auf dem Bildschirm lang genug ist (höchstens 300).
            let mut run = 0.0f32;
            for w2 in pts.windows(2) {
                let d = w2[1] - w2[0];
                let len = d.length();
                run += len;
                if run > 70.0 && len > 6.0 && arrows < 300 {
                    run = 0.0;
                    arrows += 1;
                    let m = w2[0] + d * 0.5;
                    let u = d / len;
                    let n = egui::vec2(-u.y, u.x);
                    painter.add(egui::Shape::convex_polygon(vec![m + u * 5.0, m - u * 4.0 + n * 4.0, m - u * 4.0 - n * 4.0], st.color, egui::Stroke::NONE));
                }
            }
            painter.add(egui::Shape::line(pts, st));
        }
    }
    // Werkzeug der angeklickten Bearbeitung an ihrem Startpunkt (Schneide orange, Schaft grau).
    if let Some(n) = picked
        && let Some((_, d, stick, at, cone)) = p.view_tools.iter().find(|t| t.0 == n)
    {
        let r = d / 2.0;
        let ring = |r: f64, z: f64| -> Vec<egui::Pos2> {
            (0..=24)
                .filter_map(|i| {
                    let a = i as f64 / 24.0 * std::f64::consts::TAU;
                    to_screen([at[0] + r * a.cos(), at[1] + r * a.sin(), at[2] + z])
                })
                .collect()
        };
        // 27: Gravierstichel, Bohrer und Senker mit ihrer Spitze.
        let (tip, flute) = cone.map_or((r, (2.0 * d).min(*stick).max(r)), |c| (c.radius_at(0.0), c.height(r)));
        for (r0, z0, z1, color) in [(tip, 0.0, flute, egui::Color32::from_rgb(240, 140, 40)), (r, flute, stick.max(flute + 1.0), egui::Color32::from_rgb(170, 175, 185))] {
            let (a, b) = (ring(r0, z0), ring(r, z1));
            if a.len() < 25 || b.len() < 25 {
                continue;
            }
            let mut hull: Vec<egui::Pos2> = a.iter().chain(b.iter()).copied().collect();
            hull = convex_hull_2d(hull);
            painter.add(egui::Shape::convex_polygon(hull, color.gamma_multiply(0.85), egui::Stroke::new(1.0, color)));
        }
    }
}

/// 9.1: konvexe Hülle (für den Umriss des Werkzeugs).
fn convex_hull_2d(mut pts: Vec<egui::Pos2>) -> Vec<egui::Pos2> {
    pts.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    pts.dedup();
    if pts.len() < 3 {
        return pts;
    }
    let cross = |o: egui::Pos2, a: egui::Pos2, b: egui::Pos2| (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x);
    let mut lower: Vec<egui::Pos2> = Vec::new();
    for &p in &pts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<egui::Pos2> = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// 6a: ein Klick im 3D-Fenster auf einen Box-Punkt setzt den Nullpunkt (Setup-Dialog offen).
/// Gibt zurück, ob der Klick verbraucht wurde.
/// 9: Rechtsklick im 3D-Fenster während der Simulation: auf Schraubstock oder Rohteil öffnet
/// „Ausrichten“.
pub(crate) fn viewport_right_click(app: &mut SolveApp, to_screen: impl Fn([f64; 3]) -> Option<egui::Pos2>, at: egui::Pos2) -> bool {
    let Some(p) = app.manufacture.as_mut() else { return false };
    if let Some(s) = p.sim3d.as_mut() {
        return s.fix.right_click(at, &to_screen);
    }
    // 9.1: auch in der normalen CAM-Ansicht.
    p.fixturing.as_mut().is_some_and(|f| f.right_click(at, &to_screen))
}

pub(crate) fn viewport_click(app: &mut SolveApp, to_screen: impl Fn([f64; 3]) -> Option<egui::Pos2>, at: egui::Pos2) -> bool {
    // 17 Teil 4: Bahn bearbeiten – Klick auf die Bahn.
    if app.manufacture.as_ref().is_some_and(|p| p.path_edit.is_some()) {
        let frame = work_frame(app);
        return app.manufacture.as_mut().and_then(|p| p.path_edit.as_mut()).is_some_and(|d| d.click(frame, &to_screen, at));
    }
    let Some(d) = app.manufacture.as_mut().and_then(|p| p.setup_dialog.as_mut()) else { return false };
    match crate::manufacture_setup::point_at(d, at, &to_screen) {
        Some(pt) => {
            d.point = pt;
            true
        }
        None => false,
    }
}

/// The computed program as lines to draw.
fn simulate(app: &SolveApp, computed: &cam::program::Computed) -> Sim {
    let Some(st) = app.session.cam.as_ref() else { return Sim::default() };
    let clearance = st.program.setup.clearance;
    let mut sim = Sim { warnings: computed.warnings.iter().map(|w| de_decimals(w)).collect(), ..Default::default() };
    let stock = st.program.setup.stock;
    sim.stock = ([stock.min[0], stock.min[1]], [stock.max[0], stock.max[1]]);
    // A4: Zeiten aus dem G-Code mit Beschleunigung.
    let (total, times) = cam::time::estimate(&st.program, computed, &st.post);
    for (si, sec) in computed.sections.iter().enumerate() {
        let path = sec.toolpath.expanded();
        let mut out = SimPath::default();
        let mut at: Option<[f64; 3]> = None;
        let mut line: Vec<[f64; 2]> = Vec::new();
        for m in &path.moves {
            match *m {
                cam::Move::Rapid(p) => {
                    if line.len() > 1 {
                        out.cuts.push(std::mem::take(&mut line));
                    }
                    line.clear();
                    if let Some(a) = at
                        && (a[0] - p[0]).hypot(a[1] - p[1]) > 1e-6
                    {
                        out.rapids.push([[a[0], a[1]], [p[0], p[1]]]);
                    }
                    at = Some(p);
                }
                cam::Move::Linear { to, .. } => {
                    if line.is_empty()
                        && let Some(a) = at
                    {
                        line.push([a[0], a[1]]);
                    }
                    line.push([to[0], to[1]]);
                    at = Some(to);
                }
                cam::Move::Arc { to, center, clockwise, .. } => {
                    let from = at.unwrap_or(to);
                    if line.is_empty() {
                        line.push([from[0], from[1]]);
                    }
                    let r = (from[0] - center[0]).hypot(from[1] - center[1]);
                    let a0 = (from[1] - center[1]).atan2(from[0] - center[0]);
                    let a1 = (to[1] - center[1]).atan2(to[0] - center[0]);
                    let tau = std::f64::consts::TAU;
                    let mut sweep = a1 - a0;
                    if clockwise {
                        while sweep >= -1e-9 {
                            sweep -= tau;
                        }
                    } else {
                        while sweep <= 1e-9 {
                            sweep += tau;
                        }
                    }
                    // A full circle comes back to its start: `to` equal to `from` is one turn.
                    let steps = ((sweep.abs() * r / 0.5).ceil() as usize).clamp(4, 256);
                    for i in 1..=steps {
                        let a = a0 + sweep * i as f64 / steps as f64;
                        line.push([center[0] + r * a.cos(), center[1] + r * a.sin()]);
                    }
                    at = Some(to);
                }
                cam::Move::Drill { x, y, .. } => {
                    at = Some([x, y, clearance]);
                }
            }
        }
        if line.len() > 1 {
            out.cuts.push(line);
        }
        let t = times.get(si).copied().unwrap_or_default();
        sim.rows.push(format!(
            "{}  ·  {}  ·  T{} Ø{}  ·  S{:.0}  ·  tiefste Z {}  ·  {}",
            sec.name,
            sec.kind,
            sec.tool.number,
            num_text(sec.tool.diameter),
            sec.spindle_rpm,
            num_text(sec.min_z),
            cam::time::format(t.seconds)
        ));
        sim.paths.push((sec.name.clone(), out));
    }
    sim.time = cam::time::format(total.seconds);
    sim
}

const COLORS: [Color32; 8] = [
    Color32::from_rgb(0x3d, 0x8b, 0xff),
    Color32::from_rgb(0x2e, 0xb8, 0x72),
    Color32::from_rgb(0xff, 0x9f, 0x1c),
    Color32::from_rgb(0xb0, 0x6c, 0xff),
    Color32::from_rgb(0x00, 0xb5, 0xc8),
    Color32::from_rgb(0xe8, 0x5d, 0x9b),
    Color32::from_rgb(0x9b, 0xc5, 0x3d),
    Color32::from_rgb(0xf2, 0xc9, 0x4c),
];

/// The toolpaths from above, over the stock (X to the right, Y up).
fn draw_sim(ui: &mut egui::Ui, sim: &Sim, highlight: Option<usize>) {
    let t = solidcraft_theme::Tokens::get();
    ui.label(egui::RichText::new("Draufsicht · rot gestrichelt = Eilgang · Punkte = Bohrungen · + = Nullpunkt").small());
    let width = ui.available_width().max(200.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, (width * 0.42).clamp(180.0, 300.0)), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, t.panel);
    let (mut lo, mut hi) = (sim.stock.0, sim.stock.1);
    for (_, p) in &sim.paths {
        for pt in p.cuts.iter().flatten().chain(p.rapids.iter().flatten()) {
            lo = [lo[0].min(pt[0]), lo[1].min(pt[1])];
            hi = [hi[0].max(pt[0]), hi[1].max(pt[1])];
        }
    }
    let span = [(hi[0] - lo[0]).max(1.0), (hi[1] - lo[1]).max(1.0)];
    let inner = rect.shrink(12.0);
    let scale = (inner.width() as f64 / span[0]).min(inner.height() as f64 / span[1]);
    let off = vec2(
        (inner.width() - (span[0] * scale) as f32) / 2.0,
        (inner.height() - (span[1] * scale) as f32) / 2.0,
    );
    let to = |p: [f64; 2]| -> Pos2 { pos2(inner.left() + off.x + ((p[0] - lo[0]) * scale) as f32, inner.bottom() - off.y - ((p[1] - lo[1]) * scale) as f32) };
    let stock = Rect::from_two_pos(to(sim.stock.0), to(sim.stock.1));
    painter.rect_filled(stock, 0.0, t.border.gamma_multiply(0.35));
    painter.rect_stroke(stock, 0.0, Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
    // The zero point of the setup (work X0 Y0).
    let zero = to([0.0, 0.0]);
    painter.line_segment([zero - vec2(8.0, 0.0), zero + vec2(8.0, 0.0)], Stroke::new(1.5, t.text));
    painter.line_segment([zero - vec2(0.0, 8.0), zero + vec2(0.0, 8.0)], Stroke::new(1.5, t.text));
    for (i, (_, p)) in sim.paths.iter().enumerate() {
        let on = highlight.is_none_or(|h| h == i);
        let color = COLORS[i % COLORS.len()].gamma_multiply(if on { 1.0 } else { 0.15 });
        let rapid = Color32::from_rgb(0xe0, 0x40, 0x40).gamma_multiply(if on { 0.6 } else { 0.08 });
        for r in &p.rapids {
            painter.extend(egui::Shape::dashed_line(&[to(r[0]), to(r[1])], Stroke::new(1.0, rapid), 4.0, 3.0));
        }
        for line in &p.cuts {
            let pts: Vec<Pos2> = line.iter().map(|p| to(*p)).collect();
            let first = pts.first().copied().unwrap_or_default();
            if pts.iter().all(|q| q.distance(first) < 0.5) {
                // Straight down only (drilling): a dot.
                painter.circle_stroke(first, 3.5, Stroke::new(1.6, color));
            } else {
                painter.add(egui::Shape::line(pts, Stroke::new(if on { 1.6 } else { 1.0 }, color)));
            }
        }
    }
}

fn text_row(ui: &mut egui::Ui, label: &str, value: &mut String) {
    ui_kit::row(ui, label, |ui| ui.add(egui::TextEdit::singleline(value).desired_width(f32::INFINITY)));
}

fn field_row(ui: &mut egui::Ui, p: &mut Panel, key: &'static str, label: &str) {
    // Lange Beschriftungen wurden abgeschnitten und als doppelter Tooltip gezeigt:
    // "(leer = …)" steht jetzt grau im leeren Feld statt in der Beschriftung.
    let (label, empty) = match label.split_once(" (leer = ") {
        Some((l, rest)) => (l, format!("leer = {}", rest.trim_end_matches(')'))),
        None => (label, String::new()),
    };
    let value = p.fields.entry(key).or_default();
    ui_kit::row(ui, label, |ui| ui.add(egui::TextEdit::singleline(value).hint_text(empty).desired_width(f32::INFINITY)));
}

fn points_row(ui: &mut egui::Ui, p: &mut Panel, key: &'static str, label: &str) {
    ui.label(egui::RichText::new(label).small());
    let value = p.fields.entry(key).or_default();
    ui.add(egui::TextEdit::multiline(value).desired_rows(3).desired_width(f32::INFINITY).font(egui::TextStyle::Monospace));
}

fn hint(ui: &mut egui::Ui, text: &str) {
    ui_kit::text(ui, text, ui_kit::Text::Hint("cam_hint"));
}

fn page_setup(ui: &mut egui::Ui, p: &mut Panel, actions: &mut Vec<Action>) {
    hint(ui, "Rohteil, Nullpunkt und Programmnummer stehen jetzt wie in Fusion im Setup-Fenster (Doppelklick auf das Setup im Browser; Leiste SETUP → Setup legt wie in Fusion ein weiteres Setup an, z. B. für die zweite Aufspannung).");
    if ui_kit::button(ui, "Setup bearbeiten …", ui_kit::Button::Primary).clicked() {
        actions.push(Action::OpenSetup);
    }
    let size = &p.setup.size;
    hint(ui, &format!("Rohteil: {} × {} × {} mm", size[0], size[1], size[2]));
    hint(ui, "Höhen (bis die Bearbeitungen ihren Reiter „Höhen“ bekommen), Z im Werkstück-Koordinatensystem:");
    text_row(ui, "Sicherheitshöhe Z", &mut p.setup.clearance);
    text_row(ui, "Rückzugshöhe Z", &mut p.setup.retract);
    ui.horizontal(|ui| {
        if ui_kit::button(ui, "Höhen übernehmen", ui_kit::Button::Primary).clicked() {
            match p.setup_params() {
                Ok(v) => actions.push(Action::Run("cam.setup", v)),
                Err(e) => p.message = Some((e, true)),
            }
        }
        if ui_kit::button(ui, "CAM öffnen …", ui_kit::Button::Normal).clicked() {
            actions.push(Action::Open);
        }
        if ui_kit::button(ui, "CAM speichern …", ui_kit::Button::Normal).clicked() {
            actions.push(Action::Save);
        }
    });
}

fn page_operation(ui: &mut egui::Ui, app: &SolveApp, p: &mut Panel, actions: &mut Vec<Action>) {
    let mut kind = OpKind::ALL.iter().position(|k| *k == p.kind).unwrap_or(0);
    let labels: Vec<&str> = OpKind::ALL.iter().map(|k| k.label()).collect();
    if p.replace.is_none() {
        // Der Kit-Dropdown meldet kein `.changed()` – deshalb Wert vorher/nachher vergleichen
        // (sonst sprang die Strategie immer auf „Planen“ zurück).
        let before = kind;
        ui_kit::choice_row(ui, "Strategie", "cam_kind", &mut kind, &labels);
        if kind != before {
            actions.push(Action::NewOperation(OpKind::ALL[kind.min(OpKind::ALL.len() - 1)]));
        }
    }
    if let Some(i) = p.replace {
        hint(ui, &format!("Bearbeitung {} ({}) wird geändert.", i + 1, p.kind.label()));
    }
    let tools = tools_for(app, p.kind);
    let mut at = p.tool.and_then(|t| tools.iter().position(|(n, _)| *n == t)).unwrap_or(0);
    let names: Vec<&str> = tools.iter().map(|(_, l)| l.as_str()).collect();
    if names.is_empty() {
        ui_kit::text(ui, "Kein passendes Werkzeug in der Bibliothek", ui_kit::Text::Error("cam_no_tool"));
    } else {
        ui_kit::choice_row(ui, "Werkzeug", "cam_tool", &mut at, &names);
        p.tool = tools.get(at).map(|(n, _)| *n);
    }
    text_row(ui, "Name (leer = automatisch)", &mut p.name);
    if p.kind.has_shape() || matches!(p.kind, OpKind::Bore | OpKind::Drill) {
        hint(ui, "Wie in Fusion: Kante am Modell anklicken (Rand vom Loch, Langloch oder Tasche – unten = Tiefe), dann:");
        if ui_kit::button(ui, "Kontur aus angeklickter Kante", ui_kit::Button::Primary).clicked() {
            actions.push(Action::PickContour);
        }
    }
    if p.kind.has_shape() {
        ui_kit::choice_row(ui, "Form", "cam_shape", &mut p.shape, &SHAPES);
        match p.shape {
            0 => {
                field_row(ui, p, "cx", "Mitte X");
                field_row(ui, p, "cy", "Mitte Y");
                field_row(ui, p, "d", "Durchmesser");
            }
            1 => {
                field_row(ui, p, "x0", "X von");
                field_row(ui, p, "y0", "Y von");
                field_row(ui, p, "x1", "X bis");
                field_row(ui, p, "y1", "Y bis");
                field_row(ui, p, "r", "Eckradius");
            }
            2 => {
                field_row(ui, p, "sax", "Mitte A X");
                field_row(ui, p, "say", "Mitte A Y");
                field_row(ui, p, "sbx", "Mitte B X");
                field_row(ui, p, "sby", "Mitte B Y");
                field_row(ui, p, "w", "Breite");
            }
            _ => points_row(ui, p, "points", "Eckpunkte, je Zeile „X Y“ (ohne Bögen)"),
        }
    }
    match p.kind {
        OpKind::Face => {
            field_row(ui, p, "depth", "Abtrag (mm)");
            field_row(ui, p, "stepdown", "Zustellung (leer = Werkzeug)");
            field_row(ui, p, "stepover", "Seitl. Zust. % Ø (leer = 70)");
            field_row(ui, p, "overrun", "Überlauf über Rand (mm)");
        }
        OpKind::Adaptive2D => {
            field_row(ui, p, "depth", "Tiefe (mm)");
            field_row(ui, p, "stepdown", "Zustellung (leer = Werkzeug)");
            field_row(ui, p, "stepover", "Optimale Last (mm)");
            field_row(ui, p, "stock_to_leave", "Aufmaß (mm)");
            field_row(ui, p, "ramp_angle", "Rampenwinkel (°)");
        }
        OpKind::Pocket => {
            field_row(ui, p, "depth", "Tiefe (mm)");
            field_row(ui, p, "stepdown", "Zustellung (leer = Werkzeug)");
            field_row(ui, p, "stepover", "Seitl. Zust. % Ø");
            field_row(ui, p, "stock_to_leave", "Aufmaß (mm)");
            field_row(ui, p, "ramp_angle", "Rampenwinkel (°)");
        }
        OpKind::Contour => {
            ui_kit::choice_row(ui, "Seite", "cam_side", &mut p.side, &SIDES);
            field_row(ui, p, "depth", "Tiefe (mm)");
            field_row(ui, p, "stepdown", "Zustellung (leer = Werkzeug)");
            field_row(ui, p, "stock_to_leave", "Aufmaß (mm)");
            field_row(ui, p, "ramp_angle", "Rampenwinkel (°)");
            ui_kit::checkbox(ui, "Gleichlauf", &mut p.climb);
        }
        OpKind::Slot => {
            field_row(ui, p, "ax", "Start A X");
            field_row(ui, p, "ay", "Start A Y");
            field_row(ui, p, "bx", "Ende B X");
            field_row(ui, p, "by", "Ende B Y");
            field_row(ui, p, "depth", "Tiefe (mm)");
            field_row(ui, p, "stepdown", "Zustellung (leer = halbe)");
            field_row(ui, p, "ramp_angle", "Rampenwinkel (°)");
        }
        OpKind::Bore => {
            points_row(ui, p, "holes", "Bohrungsmitten, je Zeile „X Y“");
            field_row(ui, p, "diameter", "Bohrungsdurchmesser (mm)");
            field_row(ui, p, "depth", "Tiefe (mm)");
            field_row(ui, p, "pitch", "Steigung pro Umlauf (leer = Werkzeug)");
            field_row(ui, p, "stock_to_leave", "Aufmaß (mm)");
        }
        OpKind::Chamfer => {
            let mut side = p.side.min(1);
            ui_kit::choice_row(ui, "Kante", "cam_side_chamfer", &mut side, &["Außenkante", "Innenkante (Tasche, Bohrung)"]);
            p.side = side;
            field_row(ui, p, "width", "Fasenbreite (mm)");
            field_row(ui, p, "tip_offset", "Spitzenabstand (mm)");
            field_row(ui, p, "ramp_angle", "Rampenwinkel (°)");
            ui_kit::checkbox(ui, "Gleichlauf", &mut p.climb);
        }
        OpKind::Drill => {
            points_row(ui, p, "holes", "Bohrungsmitten, je Zeile „X Y“");
            field_row(ui, p, "depth", "Tiefe (mm)");
            ui_kit::choice_row(ui, "Zyklus", "cam_cycle", &mut p.cycle, &CYCLES);
            field_row(ui, p, "peck", "Zustellung pro Hub (leer = Werkzeug)");
            ui_kit::checkbox(ui, "Bohrspitze durchbohren", &mut p.tip_through);
        }
        OpKind::Adaptive3D | OpKind::Pocket3D | OpKind::Flat3D | OpKind::Parallel3D | OpKind::Contour3D | OpKind::Spiral | OpKind::Radial | OpKind::Circular | OpKind::Thread | OpKind::Engrave | OpKind::Scallop | OpKind::Pencil | OpKind::SteepShallow | OpKind::Corner | OpKind::Horizontal | OpKind::Project | OpKind::Deburr | OpKind::Trace | OpKind::Ramp | OpKind::MorphedSpiral | OpKind::Morph | OpKind::Flow | OpKind::Blend | OpKind::Geodesic => {
            ui_kit::text(ui, "3D-Bearbeitungen haben ihren eigenen Dialog (FRÄSEN → 3D).", ui_kit::Text::Hint("cam_3d_hint"));
        }
    }
    field_row(ui, p, "top", "Oberkante Z (leer = Rohteil)");
    ui_kit::section(ui, "cam_feeds", "Schnittdaten (leer = aus dem Werkzeug)", false, |ui| {
        field_row(ui, p, "spindle_rpm", "Drehzahl (U/min)");
        field_row(ui, p, "feed", "Vorschub (mm/min)");
        field_row(ui, p, "plunge_feed", "Eintauchvorschub (mm/min)");
    });
    ui.horizontal(|ui| {
        let label = if p.replace.is_some() { "Ändern" } else { "Hinzufügen" };
        if ui_kit::button(ui, label, ui_kit::Button::Primary).clicked() {
            match p.params() {
                Ok(v) => actions.push(Action::Run(p.kind.command(), v)),
                Err(e) => p.message = Some((e, true)),
            }
        }
        if p.replace.is_some() && ui_kit::button(ui, "Abbrechen", ui_kit::Button::Normal).clicked() {
            actions.push(Action::NewOperation(p.kind));
        }
    });
}

fn page_list(ui: &mut egui::Ui, app: &SolveApp, actions: &mut Vec<Action>) {
    let Some(st) = app.session.cam.as_ref() else { return };
    if st.program.operations.is_empty() {
        hint(ui, "Noch keine Bearbeitung. Im Reiter FERTIGEN eine Strategie wählen (z. B. Planen).");
        return;
    }
    let n = st.program.operations.len();
    for (i, o) in st.program.operations.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Löschen").clicked() {
                    actions.push(Action::Run("cam.operation", json!({"index": i, "action": "remove"})));
                }
                let toggle = if o.enabled { "Aus" } else { "An" };
                if ui.small_button(toggle).clicked() {
                    actions.push(Action::Run("cam.operation", json!({"index": i, "action": if o.enabled { "disable" } else { "enable" }})));
                }
                if ui.add_enabled(i + 1 < n, egui::Button::new("▼").small()).clicked() {
                    actions.push(Action::Run("cam.operation", json!({"index": i, "action": "down"})));
                }
                if ui.add_enabled(i > 0, egui::Button::new("▲").small()).clicked() {
                    actions.push(Action::Run("cam.operation", json!({"index": i, "action": "up"})));
                }
                if ui.small_button("Bearbeiten").clicked() {
                    actions.push(Action::Edit(i));
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let label = format!("{}.  {}  ·  {}  ·  T{}", i + 1, o.name, o.kind.label(), o.tool);
                    let text = if o.enabled { egui::RichText::new(label) } else { egui::RichText::new(label).strikethrough().weak() };
                    ui.add(egui::Label::new(text).truncate());
                });
            });
        });
        ui.separator();
    }
    ui.horizontal(|ui| {
        if ui_kit::button(ui, "Simulieren", ui_kit::Button::Primary).clicked() {
            actions.push(Action::Simulate);
        }
        if ui_kit::button(ui, "Postprozess …", ui_kit::Button::Normal).clicked() {
            actions.push(Action::Post);
        }
        if ui_kit::button(ui, "Einrichteblatt …", ui_kit::Button::Normal).clicked() {
            actions.push(Action::SetupSheet);
        }
    });
}

fn page_simulation(ui: &mut egui::Ui, p: &mut Panel, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        if ui_kit::button(ui, "Neu berechnen", ui_kit::Button::Primary).clicked() {
            actions.push(Action::Simulate);
        }
        if ui_kit::button(ui, "Postprozess …", ui_kit::Button::Normal).clicked() {
            actions.push(Action::Post);
        }
    });
    let Some(sim) = p.sim.as_ref() else {
        hint(ui, "Noch nicht berechnet.");
        return;
    };
    draw_sim(ui, sim, p.highlight);
    ui_kit::text(ui, &format!("Bearbeitungszeit (geschätzt, ohne Beschleunigung): {}", sim.time), ui_kit::Text::Note("cam_time"));
    let mut highlight = p.highlight;
    for (i, row) in sim.rows.iter().enumerate() {
        let color = COLORS[i % COLORS.len()];
        let selected = highlight == Some(i);
        let r = ui.selectable_label(selected, egui::RichText::new(format!("■ {row}")).color(color));
        if r.clicked() {
            highlight = if selected { None } else { Some(i) };
        }
    }
    p.highlight = highlight;
    if !sim.warnings.is_empty() {
        ui_kit::text(ui, "Hinweise:", ui_kit::Text::Heading("cam_warn_head"));
        for w in &sim.warnings {
            ui_kit::text(ui, &format!("• {w}"), ui_kit::Text::Note("cam_warning"));
        }
    }
}

fn page_tools(ui: &mut egui::Ui, app: &SolveApp, actions: &mut Vec<Action>) {
    let Some(st) = app.session.cam.as_ref() else { return };
    hint(ui, "Im Programm zählt die T-Nummer. In der Mach4-Werkzeugtabelle müssen die Längen beim manuellen Wechsel 0 sein.");
    egui::Grid::new("cam_tools").striped(true).num_columns(6).show(ui, |ui| {
        for h in ["T", "Typ", "Ø", "Schneiden", "Schneidenlänge", "Beschreibung"] {
            ui.strong(h);
        }
        ui.end_row();
        for t in &st.tools.tools {
            ui.label(t.number.to_string());
            ui.label(t.kind.label());
            ui.label(num_text(t.diameter));
            ui.label(t.flutes.to_string());
            ui.label(num_text(t.flute_length));
            ui.label(&t.description);
            ui.end_row();
        }
    });
    ui.horizontal(|ui| {
        if ui_kit::button(ui, "Fusion-Bibliothek einlesen …", ui_kit::Button::Normal).clicked() {
            actions.push(Action::ImportTools);
        }
        if ui_kit::button(ui, "Standard wiederherstellen", ui_kit::Button::Normal).clicked() {
            actions.push(Action::Run("cam.tool_library", json!({"standard": true})));
        }
    });
}

/// 31: andere Fräse gewählt: ihre Werte, oder leere Felder, damit niemand fremde übernimmt.
fn take_machine(p: &mut Panel, now: Option<&cam::Machine>) {
    let fits = |m: &cam::Machine| if p.own.pick == 1 { m.frame.is_some() } else { m.frame.is_none() };
    let kept = now.filter(|m| fits(m)).cloned().or_else(|| solidcraft_engine::cmd::own_machine::get().filter(fits));
    match kept.or_else(|| (p.own.pick == 2).then(cam::Machine::jak_mill)) {
        Some(m) => p.load_machine(&m, true),
        None => {
            p.own = OwnMachine { pick: p.own.pick, ..OwnMachine::default() };
            for t in [&mut p.max_rpm, &mut p.max_feed, &mut p.rapid, &mut p.max_plunge].into_iter().chain(&mut p.rapid_axes).chain(&mut p.accel) {
                t.clear();
            }
            p.tool_change = 0;
        }
    }
}

/// 31: Maße der eigenen Fräse. Alles steht in Mach4 oder lässt sich mit dem Meterstab messen.
fn own_machine_rows(ui: &mut egui::Ui, o: &mut OwnMachine) {
    text_row(ui, "Name", &mut o.name);
    ui_kit::section(ui, "cam_machine_travel", "Verfahrwege (Maschinenkoordinaten, mm)", true, |ui| {
        for (axis, t) in ["X", "Y", "Z"].into_iter().zip(&mut o.travel) {
            ui_kit::row(ui, &format!("{axis} von / bis"), |ui| {
                let w = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
                for v in t {
                    ui.add(egui::TextEdit::singleline(v).desired_width(w));
                }
            });
        }
        ui_kit::text(ui, "Wie die Softlimits in der Steuerung. Z oben ist meist 0, nach unten negativ.", ui_kit::Text::Hint("cam_machine_travel_hint"));
    });
    ui_kit::section(ui, "cam_machine_table", "Tisch und Spindel (mm)", true, |ui| {
        text_row(ui, "Tisch X (Breite)", &mut o.table[0]);
        text_row(ui, "Tisch Y (Tiefe)", &mut o.table[1]);
        let hint = |ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str| {
            ui_kit::row(ui, label, |ui| ui.add(egui::TextEdit::singleline(value).hint_text(hint).desired_width(f32::INFINITY)));
        };
        text_row(ui, "Spindelnase über Tisch", &mut o.spindle[2]);
        hint(ui, "Spindel ab linker Kante", &mut o.spindle[0], "leer = mittig");
        hint(ui, "Spindel ab Vorderkante", &mut o.spindle[1], "leer = mittig");
        hint(ui, "Breite Spindelkopf", &mut o.head, "leer = nicht prüfen");
        ui_kit::text(
            ui,
            "Gemessen, wenn X, Y und Z auf Maschinen-Null stehen: von der Tischoberfläche bis zur Spindelnase (ohne Halter) und von der Tischkante bis zur Spindelmitte. Steht die Spindel dort links oder vor dem Tisch, ein Minus davor. Leer: der Verfahrweg liegt mittig über dem Tisch.",
            ui_kit::Text::Hint("cam_machine_table_hint"),
        );
    });
}

fn page_machine(ui: &mut egui::Ui, app: &SolveApp, p: &mut Panel, actions: &mut Vec<Action>) {
    let machine = app.session.cam.as_ref().map(|st| &st.program.machine);
    // 31: das Teil kommt von einer anderen Fräse.
    if let (Some(m), Some(own)) = (machine, solidcraft_engine::cmd::own_machine::get())
        && m.differs_from(&own)
    {
        ui_kit::text(ui, &format!("Dieses Teil ist für „{}“ eingerichtet, deine Fräse ist „{}“.", m.name, own.name), ui_kit::Text::Error("cam_machine_other"));
        if ui_kit::button(ui, "Meine Fräse nehmen", ui_kit::Button::Primary).clicked() {
            actions.push(Action::Run("cam.machine_library", json!({"take_own": true})));
        }
    }
    let before = p.own.pick;
    ui_kit::choice_row(ui, "Fräse", "cam_machine_pick", &mut p.own.pick, &MACHINES);
    if p.own.pick != before {
        take_machine(p, machine);
    }
    match p.own.pick {
        0 => {
            ui_kit::text(ui, "Solid JAK prüft den G-Code mit den Maßen deiner Fräse. Trag sie einmal ein, dann gelten sie für jedes neue Teil.", ui_kit::Text::Hint("cam_machine_none"));
            return;
        }
        1 => own_machine_rows(ui, &mut p.own),
        _ => {
            let m = machine.filter(|m| m.frame.is_none()).cloned().unwrap_or_else(cam::Machine::jak_mill);
            ui_kit::text(
                ui,
                &format!(
                    "{} · Verfahrwege (Mach4-Softlimits) X {}…{}, Y {}…{}, Z {}…{}",
                    m.name,
                    num_text(m.x.min),
                    num_text(m.x.max),
                    num_text(m.y.min),
                    num_text(m.y.max),
                    num_text(m.z.min),
                    num_text(m.z.max)
                ),
                ui_kit::Text::Note("cam_machine"),
            );
        }
    }
    text_row(ui, "Max. Drehzahl (U/min)", &mut p.max_rpm);
    text_row(ui, "Max. Vorschub (mm/min)", &mut p.max_feed);
    text_row(ui, "Eilgang (mm/min)", &mut p.rapid);
    // 9.4 (JAK, Punkt 6): Geschwindigkeiten je Achse wie in Mach4 „Motor Tuning“.
    ui_kit::section(ui, "cam_machine_speeds", "Geschwindigkeiten je Achse", true, |ui| {
        text_row(ui, "Eilgang X (mm/min)", &mut p.rapid_axes[0]);
        text_row(ui, "Eilgang Y (mm/min)", &mut p.rapid_axes[1]);
        text_row(ui, "Eilgang Z (mm/min)", &mut p.rapid_axes[2]);
        text_row(ui, "Max. Eintauchen (mm/min)", &mut p.max_plunge);
        // A4: Beschleunigung wie in Mach4 „Motor Tuning“ → Acceleration.
        text_row(ui, "Beschleunigung X (mm/s²)", &mut p.accel[0]);
        text_row(ui, "Beschleunigung Y (mm/s²)", &mut p.accel[1]);
        text_row(ui, "Beschleunigung Z (mm/s²)", &mut p.accel[2]);
        ui_kit::text(
            ui,
            "Werte aus Mach4: Konfiguration → Motor Tuning → Velocity und Acceleration der Motoren X, Y, Z. Leer = alle Achsen mit dem Eilgang oben, Eintauchen ohne Grenze, Zeit ohne Beschleunigung. Die Bearbeitungszeit bremst an Ecken und in engen Bögen ab wie eine Steuerung – geschätzt.",
            ui_kit::Text::Hint("cam_machine_speeds_hint"),
        );
    });
    ui_kit::choice_row(ui, "Werkzeugwechsel", "cam_change", &mut p.tool_change, &CHANGES);
    if ui_kit::button(ui, "Übernehmen", ui_kit::Button::Primary).clicked() {
        match p.machine_params() {
            Ok(v) => actions.push(Action::Run("cam.machine_library", v)),
            Err(e) => p.message = Some((e, true)),
        }
    }
}

/// Das Menüband-Register des Arbeitsbereichs CAM JAK (wie Fusions FERTIGEN › FRÄSEN).
pub const CAM_TAB: &str = "MANUFACTURE";

/// 6b: die Unterreiter des Arbeitsbereichs wie bei Fusion: FRÄSEN · DREHEN · ADDITIV ·
/// ÜBERPRÜFUNG · FERTIGUNG · DIENSTPROGRAMME. Nur FRÄSEN hat schon Befehle.
pub const CAM_TABS: &[&str] = &[CAM_TAB, "CAM TURNING", "CAM ADDITIVE", "CAM INSPECTION", "CAM FABRICATION", "CAM UTILITIES"];

fn german() -> bool {
    solidcraft_ui_text::language().starts_with("de")
}

/// Name eines CAM-JAK-Unterreiters (Fusion schreibt sie groß), sonst `None`.
pub fn cam_tab_name(tab: &str) -> Option<&'static str> {
    let de = german();
    Some(match tab {
        CAM_TAB => if de { "FRÄSEN" } else { "MILLING" },
        "CAM TURNING" => if de { "DREHEN" } else { "TURNING" },
        "CAM ADDITIVE" => if de { "ADDITIV" } else { "ADDITIVE" },
        "CAM INSPECTION" => if de { "ÜBERPRÜFUNG" } else { "INSPECTION" },
        "CAM FABRICATION" => if de { "FERTIGUNG" } else { "FABRICATION" },
        "CAM UTILITIES" => if de { "DIENSTPROGRAMME" } else { "UTILITIES" },
        _ => return None,
    })
}

/// Gruppenname im Register FRÄSEN wie bei Fusion (SETUP ▾, 2D ▾ …), sonst `None`.
pub fn cam_panel_name(panel: &str) -> Option<&'static str> {
    let de = german();
    Some(match panel {
        "SETUP" => "SETUP",
        "2D" => "2D",
        "3D" => "3D",
        "DRILLING" => if de { "BOHREN" } else { "DRILLING" },
        "ACTIONS" => if de { "AKTIONEN" } else { "ACTIONS" },
        "MANAGE" => if de { "VERWALTEN" } else { "MANAGE" },
        "INSPECT" => if de { "PRÜFEN" } else { "INSPECT" },
        "SELECT" => if de { "AUSWÄHLEN" } else { "SELECT" },
        _ => return None,
    })
}

/// 9.3 (Punkt 14): Setup- und Bearbeitungsdialog sind rechts angedockt wie bei Fusion. Ihr
/// Rechteck zählt als belegt (Zoom auf Alles und Klicks gehen nur in den freien Teil).
/// 21 (Analyse B8): Die Ansicht bleibt beim Öffnen stehen, wie bei Fusion – vorher rückte sie
/// das Modell neben den Dialog, und wer schon zielte, klickte daneben. Verdeckt der Dialog das
/// Teil: Zoom auf Alles (Pos1) nimmt nur den freien Teil.
fn dock(ctx: &egui::Context, app: &mut SolveApp, p: &mut Panel, id: &str, open: bool) {
    let rect = open.then(|| ctx.memory(|m| m.area_rect(egui::Id::unique(id)))).flatten();
    crate::shell::register_panel(app, "cam:dialog", rect);
    p.dock_fitted = rect.is_some();
}

/// Solid JAK 17: im Arbeitsbereich CAM JAK werden Rückgängig/Wiederholen zu `cam.undo` /
/// `cam.redo` – Cmd+Z ändert dort nie die Konstruktion.
pub fn cam_history(app: &SolveApp, id: &str) -> Option<&'static str> {
    if !cam_active(app) {
        return None;
    }
    match id {
        "edit.undo" => Some("cam.undo"),
        "edit.redo" => Some("cam.redo"),
        _ => None,
    }
}

/// CAM-Rückgängig/Wiederholen ausführen, Bahnen neu zeichnen und in der Statuszeile sagen, was
/// zurückgenommen wurde.
pub fn run_cam_history(app: &mut SolveApp, id: &str) -> Result<Value, String> {
    if app.manufacture.as_ref().is_some_and(|p| p.op_dialog.is_some() || p.setup_dialog.is_some() || p.sim3d.is_some()) {
        let e = "Erst den offenen Dialog bzw. die Simulation schließen, dann Rückgängig/Wiederholen.".to_string();
        app.set_status(e.clone(), true);
        return Err(e);
    }
    match app.session.execute(id, &json!({})) {
        Ok(v) => {
            let (what, verb) = if id == "cam.undo" { ("undone", "Rückgängig") } else { ("redone", "Wiederholt") };
            let name = v[what].as_str().unwrap_or("").to_string();
            if let Some(p) = app.manufacture.as_mut() {
                p.picked_op = None;
            }
            crate::manufacture_busy::beside(|| refresh_3d(app));
            app.set_status(format!("{verb}: {name}"), false);
            Ok(v)
        }
        Err(e) => {
            let e = e.to_string();
            app.set_status(e.clone(), true);
            Err(e)
        }
    }
}

/// Das 3D-Fenster unterhalb des Menübands. 28: Das Menüband schwebt jetzt über dem 3D-Fenster, die
/// Fenster vom Fräsen sollen es nicht verdecken.
pub(crate) fn screen(app: &SolveApp, ctx: &egui::Context) -> egui::Rect {
    let mut r = app.viewport.rect.unwrap_or_else(|| ctx.content_rect());
    if let Some(frame) = app.universal_panel_frame() {
        r.min.y = r.top().max(crate::panel_runtime::egui_rect(frame.layout.capacity).top());
    }
    r
}

/// Ein rollender Bereich mit sichtbarem Balken, der bei jedem Öffnen oben beginnt.
pub(crate) fn from_top(ui: &mut egui::Ui, name: impl std::hash::Hash + std::fmt::Debug) -> egui::ScrollArea {
    ui_kit::always_show_bar(ui);
    let id = egui::Id::unique(name);
    let area = egui::ScrollArea::vertical().id_salt(id);
    if ui_kit::opened_now(ui.ctx(), id) { area.vertical_scroll_offset(0.0) } else { area }
}

/// So hoch darf der Inhalt eines Fensters sein, das bei `top` beginnt: Kopf und Knöpfe passen dann
/// noch über den Verlauf. Was höher ist, schöbe egui über das Menüband.
pub(crate) fn room_below(ctx: &egui::Context, top: f32) -> f32 {
    ctx.content_rect().bottom() - top - 165.0
}

/// Der Arbeitsbereich CAM JAK ist offen (Design-Liste oben links → CAM JAK).
pub fn cam_active(app: &SolveApp) -> bool {
    CAM_TABS.contains(&app.ui.tab.as_str())
}

/// In den Arbeitsbereich CAM JAK wechseln: Menüband FRÄSEN, Browser links. Wie Fusion geht das
/// nicht, solange eine Skizze oder ein Merkmal bearbeitet wird.
pub fn enter_cam(app: &mut SolveApp) -> Result<(), String> {
    if cam_active(app) {
        return Ok(());
    }
    if !crate::render_workspace::entry_open(app) {
        return Err("Erst die Skizze bzw. das offene Merkmal fertigstellen, dann zu CAM JAK wechseln.".into());
    }
    if crate::render_workspace::active(app) {
        crate::render_workspace::enter(app, false)?;
    }
    if crate::drawing_workspace::active(app) {
        crate::drawing_workspace::enter(app, false)?;
    }
    if app.tool.is_some() {
        crate::tools::finish(app);
    }
    app.ui.tab = CAM_TAB.into();
    // 0.55: the group menus draw the strategy pictures under their rows' tips through this hook.
    solidcraft_ui_kit::set_row_tip_extra(crate::manufacture_hint::row_picture);
    if app.manufacture.is_none() {
        let panel = Panel::new(app);
        app.manufacture = Some(panel);
    }
    crate::manufacture_busy::beside(|| refresh_3d(app));
    Ok(())
}

/// CAM JAK verlassen (zurück zu Design): Fenster und Bahnen weg, das CAM-Programm bleibt.
/// 7: die Simulation öffnen (alle Bearbeitungen oder nur `only`).
fn open_sim(app: &mut SolveApp, only: Option<String>) {
    open_sim_with(app, |app| crate::manufacture_sim::SimView::open(app, only));
}

fn open_sim_with(app: &mut SolveApp, open: impl FnOnce(&mut SolveApp) -> Result<crate::manufacture_sim::SimView, String>) {
    if let Some(p) = app.manufacture.as_mut() {
        p.op_dialog = None;
        p.setup_dialog = None;
        p.window = false;
    }
    match open(app) {
        Ok(v) => {
            if let Some(p) = app.manufacture.as_mut() {
                p.sim3d = Some(Box::new(v));
            }
        }
        Err(e) if crate::manufacture_busy::is_pending(&e) => {}
        Err(e) => app.set_status(format!("Simulation: {e}"), true),
    }
}

pub fn leave_cam(app: &mut SolveApp) {
    app.preview.release_external();
    crate::shell::register_panel(app, "cam:dialog", None);
    if cam_active(app) {
        app.manufacture = None;
        app.ui.tab = "MODEL".into();
    }
}

/// 18 (SolidCraft 0.55): eine Zeile, die man ziehen kann, meldet in egui keinen Doppelklick mehr –
/// zwei Klicks auf dieselbe Zeile innerhalb von 0,4 s zählen deshalb selbst als Doppelklick.
fn row_double_clicked(ui: &egui::Ui, r: &egui::Response) -> bool {
    if r.double_clicked() {
        return true;
    }
    if !r.clicked() {
        return false;
    }
    let key = egui::Id::unique("cam_row_last_click");
    let now = ui.input(|i| i.time);
    let last = ui.data(|d| d.get_temp::<(egui::Id, f64)>(key));
    let double = last.is_some_and(|(id, t)| id == r.id && now - t < 0.4);
    ui.data_mut(|d| d.insert_temp(key, if double { (egui::Id::NULL, f64::NEG_INFINITY) } else { (r.id, now) }));
    double
}

/// 9.2: ein Auge (offen = sichtbar, durchgestrichen = ausgeblendet), wie im Browser von Fusion.
fn eye(ui: &mut egui::Ui, open: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(18.0, 14.0), egui::Sense::click());
    let c = if resp.hovered() { ui.visuals().strong_text_color() } else { ui.visuals().text_color() };
    let st = egui::Stroke::new(1.3, c);
    let m = rect.center();
    let lid: Vec<egui::Pos2> = (0..=16)
        .map(|i| {
            let a = std::f32::consts::PI * i as f32 / 16.0;
            egui::pos2(m.x - 7.0 * a.cos(), m.y - 4.0 * a.sin())
        })
        .chain((0..=16).map(|i| {
            let a = std::f32::consts::PI * i as f32 / 16.0;
            egui::pos2(m.x + 7.0 * a.cos(), m.y + 4.0 * a.sin())
        }))
        .collect();
    ui.painter().add(egui::Shape::closed_line(lid, st));
    if open {
        ui.painter().circle_filled(m, 2.2, c);
    } else {
        ui.painter().line_segment([egui::pos2(m.x - 7.0, m.y + 5.0), egui::pos2(m.x + 7.0, m.y - 5.0)], st);
    }
    resp
}

/// 9.2: Klick ins leere 3D-Fenster: Setup-Auswahl aufheben (wie Fusion).
pub(crate) fn viewport_empty_click(app: &mut SolveApp) {
    if let Some(p) = app.manufacture.as_mut()
        && p.sim3d.is_none()
        && p.fixturing.as_ref().is_none_or(|f| f.align.is_none())
    {
        p.picked_setup = false;
    }
}

/// 9.1: Prüfsumme des NC-Programms (Setup, Bearbeitungen) und des Nullpunkts.
pub(crate) fn program_stamp(app: &SolveApp) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    if let Some(c) = app.session.cam.as_ref() {
        serde_json::to_vec(&c.program).unwrap_or_default().hash(&mut h);
        serde_json::to_vec(&c.tools).unwrap_or_default().hash(&mut h);
        c.model_print.hash(&mut h);
    }
    let fr = work_frame(app);
    fr.o.map(f64::to_bits).hash(&mut h);
    fr.m.map(|r| r.map(f64::to_bits)).hash(&mut h);
    h.finish()
}

/// 9.1: Schraubstock (mit Distanzblöcken) und Tisch in der normalen CAM-Ansicht, Rohteil
/// halbdurchsichtig solange das Setup angeklickt ist; Rechtsklick → Ausrichten wie in der
/// Simulation.
///
/// 16 (JAK): ein gedrehtes Setup zeigt das Teil gedreht – das echte Modell wird ausgeblendet
/// und an seiner Stelle das gedrehte Teil gezeichnet (um seine Mitte gedreht). Ist der Setup-
/// Dialog offen, dreht es live mit der Auswahl dort.
fn fixture_view(ctx: &egui::Context, app: &mut SolveApp, p: &mut Panel) {
    // 16: das Netz des Modells passend zur jetzigen Lage (nach einer Änderung im Setup-Dialog
    // war es sonst noch in der alten Lage; ohne Änderung kostet das nichts).
    if app.session.cam.as_ref().is_some_and(|c| !c.program.setup.orientation.is_normal()) {
        solidcraft_engine::cmd::manufacture::refresh_model(&mut app.session);
    }
    let mut su = app.session.cam.as_ref().map(|c| c.program.setup.clone()).filter(|s| s.model_body.is_some());
    // 27: bei offenem Setup-Dialog der Schraubstock, der dort gerade gewählt ist.
    if let (Some(su), Some(d)) = (su.as_mut(), &p.setup_dialog) {
        d.show_in(su);
    }
    // 9.2 (JAK): nur solange das Setup angeklickt ist (oder Setup-Dialog / Ausrichten offen),
    // und nicht bei geschlossenem Auge.
    let aligning = p.fixturing.as_ref().is_some_and(|f| f.align.is_some());
    let wanted = p.show_fixture && (p.picked_setup || p.setup_dialog.is_some() || aligning);
    let active = cam_active(app);
    // 26: der Schraubstock bleibt auch bei offener Bearbeitung stehen.
    let fix_su = su.clone().filter(|s| s.fixture.is_some() && active && wanted);
    // 16: gedrehtes Teil (26: bei offener Bearbeitung das echte Modell, damit es anklickbar ist).
    let dialog = p.setup_dialog.as_ref().map(|d| (d.orientation(), d.model_center()));
    let turned = su.as_ref().filter(|_| active && !on_model()).and_then(|su| {
        let o = dialog.map_or(su.orientation, |d| d.0);
        (!o.is_normal()).then_some((su.clone(), o, dialog.and_then(|d| d.1)))
    });
    let model = app.session.cam.as_ref().and_then(|c| c.model.clone());
    if fix_su.is_none() && (turned.is_none() || model.is_none()) {
        if p.fixturing.take().is_some() || p.turned_shown {
            app.preview.release_external();
        }
        p.turned_shown = false;
        p.fix_key.clear();
        return;
    }
    let table = app.session.cam.as_ref().map_or([0.0; 2], |c| c.program.machine.table());
    let mut f = fix_su.map(|su| {
        let fresh = crate::manufacture_sim::Fixturing::of(&su, table, work_frame(app));
        // Den alten behalten (Laden im Hintergrund, offenes „Ausrichten“), nur die Lage neu.
        match p.fixturing.take() {
            Some(mut old) => {
                old.update_from(fresh);
                old
            }
            None => fresh,
        }
    });
    if let Some(f) = f.as_mut() {
        if f.load() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        let screen = screen(app, ctx);
        crate::manufacture_sim::align_window(ctx, screen, f);
        if let Some(mut params) = f.apply.take() {
            // 27: der gezeigte Schraubstock, auch wenn er noch nicht mit OK übernommen ist.
            if let (Some(h), Some(fixture)) = (&f.holding, params["fixture"].as_object_mut()) {
                fixture.insert("vise".into(), h.vise.key.clone().into());
            }
            let fixture = params["fixture"].clone();
            match (app.run("cam.setup", params), p.setup_dialog.as_mut()) {
                (Ok(_), Some(d)) => d.aligned(&fixture),
                (Ok(_), None) => {}
                (Err(e), _) => app.set_status(format!("Ausrichten: {e}"), true),
            }
            p.fix_key.clear();
        }
    }
    // Das Rohteil zeichnet `paint_paths` halbdurchsichtig darüber.
    let show_stock = false;
    let turned_key = turned.as_ref().map(|(su, o, c)| format!("{}|{:?}|{:?}|{:?}", o.key(), su.origin_world, c, model.as_ref().map(|m| (std::sync::Arc::as_ptr(m), m.tris.len()))));
    let key = format!(
        "{:?}|{}|{show_stock}|{:?}|{turned_key:?}",
        f.as_ref().and_then(|f| f.holding.as_ref().map(|h| (h.vise.key.clone(), h.place.clone()))),
        f.as_ref().is_some_and(|f| f.loaded()),
        work_frame(app)
    );
    // Ein Befehl (Vorschau beendet) blendet die Szene aus → wieder zeigen.
    if key != p.fix_key || !app.preview.showing_external() {
        let mut sc = crate::gpu::GpuScene::default();
        let mut bounds = f.as_ref().and_then(|f| f.table_scene(&mut sc, show_stock));
        let mut replaced = Vec::new();
        if let (Some((su, o, centre)), Some(m)) = (&turned, &model) {
            if let Some(b) = turned_model_scene(&mut sc, su, *o, *centre, m) {
                bounds = Some(match bounds {
                    Some(a) => solidcraft_engine::geom::Aabb3 {
                        min: cad_values::Vec3::new(a.min.x.min(b.min.x), a.min.y.min(b.min.y), a.min.z.min(b.min.z)),
                        max: cad_values::Vec3::new(a.max.x.max(b.max.x), a.max.y.max(b.max.y), a.max.z.max(b.max.z)),
                    },
                    None => b,
                });
                replaced.extend(su.model_body.clone());
            }
        }
        if let Some(bounds) = bounds {
            app.preview.show_external(sc, replaced, bounds);
        }
        p.turned_shown = turned.is_some();
        p.fix_key = key;
    }
    p.fixturing = f;
}

/// 16: das Modell gedreht wie im Setup (`o`), um seine Mitte (`centre` in der Welt; leer: Mitte
/// des Netzes) – Tisch und Schraubstock bleiben stehen. `m`: das Netz in Werkstück-Koordinaten
/// des aktiven Setups `su`.
fn turned_model_scene(sc: &mut crate::gpu::GpuScene, su: &cam::Setup, o: cam::Orientation, centre: Option<[f64; 3]>, m: &cam::surface::TriMesh) -> Option<solidcraft_engine::geom::Aabb3> {
    if m.tris.is_empty() {
        return None;
    }
    let c = centre.unwrap_or_else(|| su.to_world([0, 1, 2].map(|k| (m.min[k] + m.max[k]) / 2.0)));
    let oc = o.apply(c);
    let place = |p: [f64; 3]| {
        let q = o.apply(su.to_world(p));
        [q[0] - oc[0] + c[0], q[1] - oc[1] + c[1], q[2] - oc[2] + c[2]]
    };
    let color = sc.color([170, 175, 185, 255]);
    let mut lo = [f64::MAX; 3];
    let mut hi = [f64::MIN; 3];
    for t in &m.tris {
        let (a, b, d) = (place(t[0]), place(t[1]), place(t[2]));
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [d[0] - a[0], d[1] - a[1], d[2] - a[2]];
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-12);
        let n = [(n[0] / l) as f32, (n[1] / l) as f32, (n[2] / l) as f32];
        for q in [a, b, d] {
            for k in 0..3 {
                lo[k] = lo[k].min(q[k]);
                hi[k] = hi[k].max(q[k]);
            }
            sc.tri([q[0] as f32, q[1] as f32, q[2] as f32], n, color);
        }
    }
    Some(solidcraft_engine::geom::Aabb3 { min: cad_values::Vec3::new(lo[0], lo[1], lo[2]), max: cad_values::Vec3::new(hi[0], hi[1], hi[2]) })
}

/// Draw the panel when it is open. Called once per frame.
pub fn show(app: &mut SolveApp, ctx: &egui::Context) {
    // 17: das CAM liegt neben der Teil-Datei („Teil.jakcam“) und kommt mit dem Teil.
    match solidcraft_engine::cmd::manufacture::load_beside(&mut app.session) {
        Some(Ok(file)) => {
            let name = std::path::Path::new(&file).file_name().map_or(file.clone(), |n| n.to_string_lossy().into_owned());
            app.set_status(format!("CAM mit dem Teil geladen: {name}"), false);
        }
        // 25: eine beschädigte Datei nicht verschweigen.
        Some(Err(e)) => app.set_status(e.replace('\n', " "), true),
        None => {}
    }
    // 28: das Einrichteblatt ist fertig.
    if let Some(job) = app.manufacture.as_mut().and_then(|p| p.sheet.take()) {
        match crate::manufacture_sheet::poll(ctx, &job) {
            Some((text, error)) => message(app, text, error),
            None => app.manufacture.as_mut().into_iter().for_each(|p| p.sheet = Some(job.clone())),
        }
    }
    // 9.1: anderer Entwurf → Browser, Bahnen, Simulation und Dialoge des alten verwerfen.
    let tab = app.docs.active_tab();
    if let Some(p) = app.manufacture.as_ref() {
        let stale_doc = p.doc_tab != tab;
        let stale_paths = app.session.cam.is_none() && (!p.view3d.is_empty() || p.sim3d.is_some());
        if stale_doc || stale_paths {
            app.preview.release_external();
            app.manufacture = None;
        }
    }
    // CAM JAK: im Arbeitsbereich steht immer der Browser links.
    if cam_active(app) && app.manufacture.is_none() {
        let panel = Panel::new(app);
        app.manufacture = Some(panel);
        crate::manufacture_busy::beside(|| refresh_3d(app));
    }
    // 17: Teil geändert → CAM-Modell neu (3D-Bahnen folgen, 2D-Auswahl wird als veraltet gezeigt).
    if cam_active(app) && app.session.cam.is_some() {
        crate::manufacture_busy::beside(|| solidcraft_engine::cmd::manufacture::refresh_model(&mut app.session));
    }
    // 26: Bearbeitung oder „Bahn bearbeiten“ offen → das echte Modell zum Anklicken, die Kamera
    // dreht mit. Vor dem Stempel der Bahnen: er enthält den Rahmen.
    let picking = cam_active(app) && app.manufacture.as_ref().is_some_and(|p| (p.op_dialog.is_some() || p.path_edit.is_some()) && p.setup_dialog.is_none() && p.sim3d.is_none());
    turn_view(app, picking);
    // 9.1: Programm geändert, ohne dass der Browser es mitbekam → Bahnen neu.
    let stamp = program_stamp(app);
    if app.manufacture.as_ref().is_some_and(|p| p.paths_stamp != stamp) {
        crate::manufacture_busy::resume();
    }
    // 29: Was wartet, geht weiter, wenn seine Bahn da ist; danach erst neu zeichnen.
    crate::manufacture_busy::show(app, ctx);
    let ready = app.manufacture.as_ref().is_some_and(|p| p.stale) && crate::manufacture_busy::busy().is_none() && !crate::manufacture_busy::cancelled();
    if ready || app.manufacture.as_ref().is_some_and(|p| p.paths_stamp != stamp) {
        crate::manufacture_busy::beside(|| refresh_3d(app));
        if let Some(p) = app.manufacture.as_mut() {
            p.paths_stamp = stamp;
        }
    }
    let Some(mut p) = app.manufacture.take() else { return };
    let mut actions = Vec::new();
    // 9.2 (JAK): Browser eingeklappt → schmaler Streifen am linken Rand, Klick holt ihn zurück.
    if cam_active(app) && !app.ui.show_browser {
        let top = screen(app, ctx).top().max(160.0) + 10.0;
        if crate::manufacture_sim::edge_tab(ctx, "solidjak_browser_edge", true, top, "BROWSER", "Browser aufklappen") {
            app.ui.show_browser = true;
        }
    }
    // 9.2: Esc hebt die Setup-Auswahl auf (ohne offenen Dialog).
    if p.picked_setup
        && p.sim3d.is_none()
        && p.op_dialog.is_none()
        && p.setup_dialog.is_none()
        && p.fixturing.as_ref().is_none_or(|f| f.align.is_none())
        && ctx.input(|i| i.key_pressed(egui::Key::Escape))
    {
        p.picked_setup = false;
    }
    // 27: eigenen Schraubstock einrichten: steht vor allem anderen, danach geht es dort weiter.
    if p.setup_dialog.as_mut().is_some_and(|d| std::mem::take(&mut d.new_vise)) {
        p.vise_wizard = Some(Box::new(crate::manufacture_vise::Wizard::new(app)));
    }
    if let Some(mut w) = p.vise_wizard.take().filter(|_| cam_active(app)) {
        // Die Ansicht der CAM-Seite danach neu aufbauen.
        p.fixturing = None;
        p.fix_key.clear();
        app.manufacture = Some(p);
        let done = crate::manufacture_vise::show(ctx, app, &mut w);
        if done != crate::manufacture_vise::Done::Nothing {
            w.leave(app);
        }
        let Some(p) = app.manufacture.as_mut() else { return };
        match done {
            crate::manufacture_vise::Done::Nothing => p.vise_wizard = Some(w),
            crate::manufacture_vise::Done::Close => {}
            crate::manufacture_vise::Done::Saved(key) => {
                if let Some(d) = p.setup_dialog.as_mut() {
                    d.take_vise(&key);
                }
                let name = solidcraft_engine::cmd::vises::find(&key).map_or(key, |v| v.name);
                app.set_status(format!("Schraubstock „{name}“ gespeichert. Er steht jetzt bei „Spannmittel“ in der Auswahl."), false);
            }
        }
        return;
    }
    // 9.1: Schraubstock, Distanzblöcke und Tisch auch ohne Simulation.
    if p.sim3d.is_none() {
        fixture_view(ctx, app, &mut p);
    } else {
        p.fix_key.clear();
    }
    // 8 (6d): ein Dialog oder die Simulation schließt das Bibliotheksfenster.
    if p.op_dialog.is_some() || p.setup_dialog.is_some() || p.sim3d.is_some() {
        p.library = None;
    }
    // 9.3: kein Dialog mehr offen → sein Platz rechts ist wieder frei.
    if p.setup_dialog.is_none() && p.op_dialog.is_none() {
        crate::shell::register_panel(app, "cam:dialog", None);
        p.dock_fitted = false;
    }
    // 6a: Setup-Dialog wie Fusion: solange er offen ist, steht nur er rechts.
    if let Some(mut d) = p.setup_dialog.take() {
        match crate::manufacture_setup::show(ctx, app, &mut d) {
            None => p.setup_dialog = Some(d),
            Some(Value::Null) => {}
            Some(params) => {
                p.setup_dialog = Some(d);
                actions.push(Action::SetupOk(params));
            }
        }
        let open = p.setup_dialog.is_some();
        dock(ctx, app, &mut p, "solidjak_setup_dialog", open);
        app.manufacture = Some(p);
        crate::manufacture_busy::perform(app, actions);
        return;
    }
    // 7: ein anderer Dialog (Setup, Bearbeitung) schließt die Simulation.
    if p.sim3d.is_some() && (p.op_dialog.is_some() || p.setup_dialog.is_some() || p.window) {
        if let Some(mut sim) = p.sim3d.take() {
            sim.restore_camera(app);
        }
        app.preview.release_external();
    }
    // 7: Simulation: Fenster rechts, Abspielleiste unten.
    if let Some(mut sim) = p.sim3d.take() {
        app.manufacture = Some(p);
        let closed = crate::manufacture_sim::show(ctx, app, &mut sim);
        // 9: Ausrichten übernommen: an den Kern, dann neu simulieren (Ansicht bleibt).
        // 29: rechnet es noch, bleibt der Wunsch stehen und kommt im nächsten freien Bild dran.
        let free = crate::manufacture_busy::busy().is_none();
        if let Some(params) = sim.fix.apply.take_if(|_| free) {
            let (done, pending) = crate::manufacture_busy::beside(|| {
                app.run("cam.setup", params.clone()).map_err(|e| format!("Ausrichten: {e}"))?;
                sim.reopen(app).map_err(|e| format!("Simulation: {e}"))
            });
            match done {
                _ if pending => sim.fix.apply = Some(params),
                Err(e) if crate::manufacture_busy::is_pending(&e) => crate::manufacture_busy::resume(),
                Ok(mut v) => {
                    v.carry_from(&sim);
                    *sim = v;
                }
                Err(e) => app.set_status(e, true),
            }
        }
        // 26: anderes Setup, alle Setups oder nur eins.
        if let Some(go) = sim.go.take_if(|_| free) {
            let (done, pending) = crate::manufacture_busy::beside(|| sim.follow(app, go));
            match done {
                _ if pending => sim.go = Some(go),
                Err(e) if crate::manufacture_busy::is_pending(&e) => crate::manufacture_busy::resume(),
                Ok(()) => {}
                Err(e) => app.set_status(format!("Simulation: {e}"), true),
            }
        }
        // 27: nach einem Fräserbruch ab hier weitermachen.
        if let Some(line) = sim.resume.take() {
            actions.push(Action::ResumeAt(line));
        }
        let Some(mut p) = app.manufacture.take() else { return };
        if closed {
            sim.restore_camera(app);
            app.preview.release_external();
        } else {
            p.sim3d = Some(sim);
        }
        app.manufacture = Some(p);
        crate::manufacture_busy::perform(app, actions);
        return;
    }
    // 6c: Bearbeitungsdialog wie Fusion: solange er offen ist, steht nur er rechts.
    if let Some(mut d) = p.op_dialog.take() {
        app.manufacture = Some(p);
        crate::manufacture_op::take_selection(app, &mut d);
        let Some(mut p) = app.manufacture.take() else { return };
        match crate::manufacture_op::show(ctx, app, &mut d) {
            None => p.op_dialog = Some(d),
            Some(("", _)) => {}
            Some((id, params)) => {
                p.op_dialog = Some(d);
                actions.push(Action::OpOk(id, params));
            }
        }
        let open = p.op_dialog.is_some();
        dock(ctx, app, &mut p, "solidjak_op_dialog", open);
        app.manufacture = Some(p);
        crate::manufacture_busy::perform(app, actions);
        return;
    }
    // 17 Teil 4: Bahn bearbeiten.
    if let Some(mut d) = p.path_edit.take().filter(|_| cam_active(app)) {
        if d.dirty {
            d.refresh(app);
        }
        let screen = screen(app, ctx);
        let edge = crate::manufacture_edit::edge_picked(app);
        match crate::manufacture_edit::show(ctx, &mut d, edge, screen.top()) {
            crate::manufacture_edit::Edit::Nothing => p.path_edit = Some(d),
            crate::manufacture_edit::Edit::Close => {}
            crate::manufacture_edit::Edit::Ok(params) => {
                p.path_edit = Some(d);
                actions.push(Action::PathEditOk(params));
            }
            crate::manufacture_edit::Edit::TrimAtEdge(keep_inside) => {
                match crate::manufacture_edit::chain_from_selection(app) {
                    Ok(shape) => {
                        d.edits.push(cam::edit::PathEdit::Trim { shape, keep_inside });
                        d.dirty = true;
                        d.error = None;
                    }
                    Err(e) => d.error = Some(e),
                }
                p.path_edit = Some(d);
            }
        }
        app.manufacture = Some(p);
        crate::manufacture_busy::perform(app, actions);
        return;
    }
    // 17 Teil 4: Muster.
    if let Some(mut d) = p.pattern_dialog.take().filter(|_| cam_active(app)) {
        let screen = screen(app, ctx);
        match crate::manufacture_pattern::show(ctx, &mut d, screen.top()) {
            crate::manufacture_pattern::Pattern::Nothing => p.pattern_dialog = Some(d),
            crate::manufacture_pattern::Pattern::Close => {}
            crate::manufacture_pattern::Pattern::Ok(params) => {
                p.pattern_dialog = Some(d);
                actions.push(Action::PatternOk(params));
            }
        }
        app.manufacture = Some(p);
        crate::manufacture_busy::perform(app, actions);
        return;
    }
    // 17 Teil 4: Manuelle NC.
    if let Some(mut d) = p.manual_dialog.take().filter(|_| cam_active(app)) {
        let screen = screen(app, ctx);
        match crate::manufacture_manual::show(ctx, &mut d, screen.top()) {
            crate::manufacture_manual::Manual::Nothing => p.manual_dialog = Some(d),
            crate::manufacture_manual::Manual::Close => {}
            crate::manufacture_manual::Manual::Ok(params) => {
                p.manual_dialog = Some(d);
                actions.push(Action::ManualOk(params));
            }
        }
        app.manufacture = Some(p);
        crate::manufacture_busy::perform(app, actions);
        return;
    }
    // 23: WKS antasten.
    if let Some(mut d) = p.probe_dialog.take().filter(|_| cam_active(app)) {
        let screen = screen(app, ctx);
        match crate::manufacture_probe::show(ctx, app, &mut d, screen.top()) {
            crate::manufacture_probe::Probe::Nothing => p.probe_dialog = Some(d),
            crate::manufacture_probe::Probe::Close => {}
            crate::manufacture_probe::Probe::Save(params) => actions.push(Action::ProbeSave(params)),
        }
        app.manufacture = Some(p);
        crate::manufacture_busy::perform(app, actions);
        return;
    }
    // 17 Teil 3: Postprozess-Dialog.
    if let Some(mut d) = p.post_dialog.take().filter(|_| cam_active(app)) {
        let screen = screen(app, ctx);
        match crate::manufacture_post::show(ctx, app, &mut d, screen.top()) {
            crate::manufacture_post::Post::Nothing => p.post_dialog = Some(d),
            crate::manufacture_post::Post::Close => {}
            crate::manufacture_post::Post::Save(params, name) => actions.push(Action::PostSave(params, name)),
        }
        app.manufacture = Some(p);
        crate::manufacture_busy::perform(app, actions);
        return;
    }
    if let Some(which) = p.library.filter(|_| cam_active(app)) {
        if library_window(ctx, app, &mut p, which, &mut actions) {
            p.library = None;
        }
        app.manufacture = Some(p);
        crate::manufacture_busy::perform(app, actions);
        return;
    }
    if !p.window || cam_active(app) {
        p.window = false;
        app.manufacture = Some(p);
        crate::manufacture_busy::perform(app, actions);
        return;
    }
    let title = "Fertigen";
    // Wie in Fusion: rechts am Rand angedockt, damit das Modell zum Anklicken frei bleibt.
    let screen = screen(app, ctx);
    let (closed, action) = ui_kit::Window::new(egui::Id::unique("solidjak_fertigen"), "cut", title)
        .cards(1.9)
        .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-12.0, screen.top().max(150.0) + 10.0))
        .fields()
        .keep_open_on_escape()
        .actions("", "Schließen", None)
        .show(ctx, true, |ui| {
            ui.horizontal_wrapped(|ui| {
                crate::jak_brand::image(ui, 28.0);
                for (page, label) in PAGES {
                    if ui.selectable_label(p.page == page, label).clicked() {
                        if page == Page::Simulation && p.sim.is_none() {
                            actions.push(Action::Simulate);
                        }
                        p.page = page;
                    }
                }
            });
            ui.separator();
            if let Some((text, error)) = p.message.clone() {
                let style = if error { ui_kit::Text::Error("cam_message") } else { ui_kit::Text::Note("cam_message") };
                ui_kit::text(ui, &text, style);
            }
            egui::ScrollArea::vertical().max_height(620.0).auto_shrink([false, true]).show(ui, |ui| match p.page {
                Page::Setup => page_setup(ui, &mut p, &mut actions),
                Page::Operation => page_operation(ui, app, &mut p, &mut actions),
                Page::List => page_list(ui, app, &mut actions),
                Page::Simulation => page_simulation(ui, &mut p, &mut actions),
                Page::Tools => page_tools(ui, app, &mut actions),
                Page::Machine => page_machine(ui, app, &mut p, &mut actions),
            });
        });
    if closed || matches!(action, ui_kit::Action::Cancel) {
        if !cam_active(app) {
            return;
        }
        // Im Arbeitsbereich CAM JAK schließt nur das Fenster, der Browser bleibt.
        p.window = false;
    }
    app.manufacture = Some(p);
    crate::manufacture_busy::perform(app, actions);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_form_builds_the_commands_parameters() {
        let mut app = SolveApp::new(solidcraft_engine::Session::default(), Default::default());
        // 6c: 2D-Tasche aus der Leiste öffnet den Dialog wie Fusion …
        open(&mut app, "cam.pocket");
        assert!(app.manufacture.as_ref().is_some_and(|p| p.op_dialog.is_some() && !p.window));
        // … das alte Formular gibt es für die übrigen Strategien noch.
        act(&mut app, Action::NewOperation(OpKind::Pocket));
        let p = app.manufacture.clone().expect("open");
        assert_eq!(p.page, Page::Operation);
        assert_eq!(p.kind, OpKind::Pocket);
        let params = p.params().expect("defaults are valid");
        assert_eq!(params["shape"]["type"], "rect");
        assert_eq!(params["depth"].as_f64(), Some(1.0));
        let r = app.run("cam.pocket", params);
        assert!(r.is_ok(), "{r:?}");
        // German decimal commas and points typed in lines.
        let mut p = app.manufacture.clone().expect("open");
        p.kind = OpKind::Drill;
        p.tool = tools_for(&app, OpKind::Drill).first().map(|t| t.0);
        p.fields.insert("holes", "12,5 20\n30;40\n".into());
        let params = p.params().expect("valid");
        assert_eq!(params["holes"], json!([[12.5, 20.0], [30.0, 40.0]]));
        p.fields.insert("holes", "12 x".into());
        assert!(p.params().is_err());
    }

    #[test]
    fn an_operation_edited_comes_back_with_its_values() {
        let mut app = SolveApp::new(solidcraft_engine::Session::default(), Default::default());
        open(&mut app, "cam.contour");
        // Die Leiste öffnet den Dialog wie Fusion; das alte Formular wählt sein Werkzeug selbst.
        act(&mut app, Action::NewOperation(OpKind::Contour));
        let mut p = app.manufacture.clone().expect("open");
        p.shape = 0;
        p.side = 1;
        p.fields.insert("d", "33,5".into());
        let params = p.params().expect("valid");
        assert!(app.run("cam.contour", params).is_ok());
        act(&mut app, Action::Edit(0));
        // 6c: Doppelklick auf eine 2D-Kontur öffnet ihren Dialog mit Kette und Seite.
        let p = app.manufacture.clone().expect("open");
        let d = p.op_dialog.expect("dialog");
        assert_eq!((d.kind, d.replace, d.chains.len()), (OpKind::Contour, Some(0), 1));
        assert!(matches!(d.chains[0].shape, cam::Shape::Circle { diameter, .. } if (diameter - 33.5).abs() < 1e-9));
        // OK ohne Änderung legt sie gleich wieder an (jetzt mit Höhen).
        let (id, params) = d.params(&app).expect("valid");
        act(&mut app, Action::OpOk(id, params));
        let p = app.manufacture.clone().expect("open");
        assert!(p.op_dialog.is_none(), "{:?}", p.op_dialog.and_then(|d| d.error));
        assert_eq!(app.session.cam.as_ref().map(|c| c.program.operations.len()), Some(1));
        act(&mut app, Action::Simulate);
        let p = app.manufacture.clone().expect("open");
        let sim = p.sim.expect("computed");
        assert_eq!(sim.paths.len(), 1);
        assert!(sim.paths[0].1.cuts.iter().map(Vec::len).sum::<usize>() > 10);
    }

    /// Eine Platte 100 × 50 × 10, zweite Aufspannung mit der Unterseite oben im Schraubstock.
    fn turned_over(orientation: &str) -> crate::scenario::Harness {
        let mut h = crate::scenario::Harness::new();
        h.app.run("solid.box", json!({"length": 100, "width": 50, "height": 10})).expect("box");
        h.app
            .run(
                "cam.setup",
                json!({"body": "Body1", "orientation": orientation, "fixture": {"vise": &cam::fixture::library()[0].key}, "stock": {"mode": "relative_box", "offset_mode": "none"}, "origin": {"mode": "stock_box_point", "point": [0, 0, 2]}}),
            )
            .expect("setup");
        enter_cam(&mut h.app).expect("CAM");
        h.frames(5);
        h.app.manufacture.as_mut().expect("panel").picked_setup = true;
        h.app.fit_view();
        h.frames(40);
        // Kleiner im Bild, damit das Dialogfenster rechts keine Kante verdeckt.
        h.app.cam.distance *= 3.0;
        h.frames(2);
        h
    }

    fn near(a: cad_values::Vec3, b: cad_values::Vec3) -> bool {
        (a.x - b.x).abs().max((a.y - b.y).abs()).max((a.z - b.z).abs()) < 1e-6
    }

    /// Wo die Ecken und die Mitte des Rohteils auf dem Bildschirm liegen.
    fn seen(app: &SolveApp) -> Vec<egui::Pos2> {
        let (fr, proj) = (work_frame(app), crate::viewport::display_proj(app));
        let s = app.session.cam.as_ref().expect("cam").program.setup.stock;
        (0..8)
            .map(|k| [0, 1, 2].map(|i| if k >> i & 1 == 0 { s.min[i] } else { s.max[i] }))
            .chain([[s.min[0] * 0.7 + s.max[0] * 0.3, s.max[1], s.max[2]]])
            .map(|p| {
                let q = fr.world(p);
                proj.to_screen(cad_values::Vec3::new(q[0], q[1], q[2])).expect("im Bild")
            })
            .collect()
    }

    /// 26 (JAK): eine Bearbeitung öffnen kippt das gedrehte Teil nicht zurück. Im Bild bleibt
    /// alles an seinem Platz, der Schraubstock steht, und die Kante dort lässt sich anklicken.
    /// 31: Felder der eigenen Fräse: nichts vorbelegt, jede Lücke wird benannt, und was gespeichert
    /// wurde, steht beim nächsten Öffnen wieder da.
    #[test]
    fn an_own_machine_is_typed_in_and_comes_back() {
        let mut app = SolveApp::new(solidcraft_engine::Session::default(), Default::default());
        open(&mut app, "cam.pocket");
        let mut p = app.manufacture.clone().expect("open");
        let jak = cam::Machine::jak_mill();
        // Noch keine Fräse auf diesem Rechner: erst wählen, vorher geht nichts.
        p.load_machine(&jak, false);
        assert_eq!(p.own.pick, 0);
        assert!(p.machine_params().is_err_and(|e| e.contains("Welche Fräse")));
        // Eigene Fräse: keine Zahl der JAK Fräse bleibt stehen.
        p.own = OwnMachine { pick: 1, ..OwnMachine::default() };
        for t in [&mut p.max_rpm, &mut p.max_feed, &mut p.rapid] {
            t.clear();
        }
        assert!(p.machine_params().is_err());
        (p.max_rpm, p.max_feed, p.rapid) = ("24000".into(), "3000".into(), "5000".into());
        p.rapid_axes = Default::default();
        p.accel = Default::default();
        p.max_plunge.clear();
        assert!(p.machine_params().is_err_and(|e| e.contains("Name")));
        p.own.name = "Portal".into();
        assert!(p.machine_params().is_err_and(|e| e == "Verfahrweg X von: bitte eintragen"));
        p.own.travel = [["0", "600"], ["0", "400"], ["-120", "-130"]].map(|t| t.map(String::from));
        assert!(p.machine_params().is_err_and(|e| e.contains("Verfahrweg Z") && e.contains("größer")));
        p.own.travel[2][1] = "0".into();
        assert!(p.machine_params().is_err_and(|e| e.contains("Tisch X")));
        p.own.table = ["700,5".into(), "500".into()];
        assert!(p.machine_params().is_err_and(|e| e.contains("Spindelnase")));
        p.own.spindle[2] = "abc".into();
        assert!(p.machine_params().is_err_and(|e| e.contains("keine Zahl")));
        p.own.spindle[2] = "130".into();
        let v = p.machine_params().expect("alles da");
        assert_eq!((&v["kind"], &v["keep"], &v["head"]), (&json!("own"), &json!(true), &json!(0.0)));
        // Leer = mittig: 600 mm Weg über 700,5 mm Tisch lassen links und rechts gleich viel.
        assert_eq!(v["spindle"], json!([50.25, 50.0, 130.0]));
        // Der Kern nimmt es (ohne es auf diesem Rechner zu speichern), und die Felder kommen wieder.
        let mut once = v.clone();
        once["keep"] = json!(false);
        app.run("cam.machine_library", once).expect("angenommen");
        let m = app.session.cam.as_ref().expect("cam").program.machine.clone();
        p.load_machine(&m, true);
        assert_eq!((p.own.pick, p.own.name.as_str(), p.own.head.as_str()), (1, "Portal", ""));
        assert_eq!(p.machine_params().expect("wieder gültig"), v);
        // Zur JAK Fräse gewechselt: deren Werte, nicht die der eigenen.
        p.own.pick = 2;
        take_machine(&mut p, Some(&m));
        assert_eq!(p.max_rpm, num_text(jak.max_rpm));
        assert_eq!(p.machine_params().expect("JAK")["kind"], "jak");
    }

    #[test]
    fn a_turned_part_stays_put_while_an_operation_picks() {
        for orientation in ["bottom_0", "bottom_90", "front_0", "left_180"] {
            let mut h = turned_over(orientation);
            let (before, camera) = (seen(&h.app), h.app.cam);
            assert!(h.app.manufacture.as_ref().is_some_and(|p| p.turned_shown && p.fixturing.is_some()));
            for round in 0..2 {
                act(&mut h.app, Action::OpenOp(OpKind::Contour));
                h.frames(6);
                assert!(on_model(), "{orientation}: das echte Modell muss anklickbar sein");
                let p = h.app.manufacture.as_ref().expect("panel");
                assert!(!p.turned_shown && p.fixturing.is_some(), "{orientation}: Schraubstock weg");
                let now = seen(&h.app);
                for (a, b) in before.iter().zip(&now) {
                    assert!((*a - *b).length() < 0.6, "{orientation}, {round}: {a:?} wurde {b:?}");
                }
                // Oben im Bild ist oben im Setup: von dort kommt auch das Licht.
                let sky = turned_sky([0.0, 0.0, 1.0, 3.0]);
                let up = h.app.cam.up_dir();
                assert!((f64::from(sky[0]) - up.x).abs() + (f64::from(sky[1]) - up.y).abs() + (f64::from(sky[2]) - up.z).abs() < 1e-5, "{sky:?} {up:?}");
                assert_eq!(h.app.session.doc.view_frame, None, "der Entwurf bleibt, wie er ist");
                if round == 0 {
                    // Die hintere Kante oben, wie sie im Bild liegt.
                    let at = now[8];
                    h.step(&json!({"click": [at.x, at.y]})).expect("click");
                    h.frames(4);
                    let d = h.app.manufacture.as_ref().and_then(|p| p.op_dialog.as_ref()).expect("Dialog");
                    assert_eq!(d.chains.len(), 1, "{orientation}: {:?}", d.error);
                    let top = h.app.session.cam.as_ref().expect("cam").program.setup.stock.max[2];
                    assert!((d.chains[0].z - top).abs() < 1e-6, "{orientation}: Kette auf Z {} statt {top}", d.chains[0].z);
                }
                h.app.manufacture.as_mut().expect("panel").op_dialog = None;
                h.frames(6);
                assert!(!on_model());
                let c = h.app.cam;
                assert_eq!((c.frame, c.yaw, c.pitch, c.distance), (camera.frame, camera.yaw, camera.pitch, camera.distance));
                assert!(near(c.target, camera.target), "{orientation}: Ansicht verschoben");
            }
            // CAM verlassen, während die Bearbeitung offen ist: die Ansicht kommt zurück.
            act(&mut h.app, Action::OpenOp(OpKind::Contour));
            h.frames(4);
            leave_cam(&mut h.app);
            h.frames(4);
            assert!(!on_model() && h.app.cam.frame.is_none());
            assert!(near(h.app.cam.target, camera.target));
        }
    }

    /// 26: die Simulation öffnen, während eine Bearbeitung offen ist: wieder die normale Ansicht.
    #[test]
    fn the_simulation_after_a_dialog_in_a_turned_setup_uses_the_normal_view() {
        let mut h = turned_over("bottom_0");
        let camera = h.app.cam;
        let lib = h.app.run("cam.tool_library", json!({})).expect("tools");
        let tool = lib["tools"].as_array().and_then(|t| t.iter().find(|t| t["kind"] == "Schaftfräser" && t["diameter"] == 8.0)).expect("Ø8")["number"].clone();
        h.app.run("cam.face", json!({"tool": tool, "depth": 0.5})).expect("face");
        act(&mut h.app, Action::OpenOp(OpKind::Pocket));
        h.frames(4);
        assert!(on_model());
        act(&mut h.app, Action::SimulateSetup);
        h.frames(4);
        assert!(!on_model() && h.app.manufacture.as_ref().is_some_and(|p| p.sim3d.is_some()));
        assert!(h.app.cam.frame.is_none() && near(h.app.cam.target, camera.target));
    }
}

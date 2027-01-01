//! Solid JAK 8: VERWALTEN → Werkzeugbibliothek, aufgebaut wie in Fusion: links die Bibliothek,
//! in der Mitte die Werkzeugliste mit Filter, rechts das gewählte Werkzeug als Bild mit seinen
//! Werten; oben Neues Werkzeug, Bearbeiten, Kopieren, Löschen. „Werkzeug bearbeiten“ hat die
//! Reiter Allgemein · Schneide · Halter · Schnittdaten.
//!
//! Geändert wird über die Engine (`cam.tool_library` mit `put`/`remove`), so landet alles im
//! CAM-Programm und in der .jakcam-Datei.

use egui::{Color32, Pos2, Rect, Stroke, vec2};
use serde_json::{Value, json};
use solidcraft_engine::cam;

use crate::SolveApp;
use crate::ui_kit;

const KINDS: [(cam::ToolKind, &str); 9] = [
    (cam::ToolKind::FlatEndMill, "Schaftfräser"),
    (cam::ToolKind::BallEndMill, "Kugelfräser"),
    (cam::ToolKind::BullNoseEndMill, "Eckradiusfräser"),
    (cam::ToolKind::FaceMill, "Planfräser"),
    (cam::ToolKind::Drill, "Bohrer"),
    (cam::ToolKind::Countersink, "Senker"),
    (cam::ToolKind::ChamferMill, "Fasenfräser"),
    (cam::ToolKind::ThreadMill, "Gewindefräser"),
    (cam::ToolKind::Engraver, "Gravierstichel"),
];

/// 27: Gravierstichel: so geben die Hersteller den Winkel an (gespeichert wird der Gesamtwinkel).
const ANGLES: [&str; 2] = ["Gesamtwinkel (beide Seiten)", "Je Seite (halber Winkel)"];
/// 27: Form der Spitze eines Gravierstichels.
const TIPS: [&str; 2] = ["Flach (Breite)", "Rund (Radius)"];

const FILTERS: [&str; 5] = ["Alle", "Fräser", "Bohrer", "Fase/Senker", "Gravieren"];
const MATERIALS: [&str; 2] = ["VHM (Hartmetall)", "HSS"];
const COOLANTS: [&str; 3] = ["Aus", "Flutkühlung", "Nebel"];
/// Stufe B: Wahl im Reiter Halter, wenn kein Halter aus der Bibliothek genommen wird.
const HOLDER_NAME_ONLY: &str = "Ohne Form (nur Bezeichnung)";

/// Links im Fenster: Werkzeuge oder Halter (wie die Kategorien in Fusions Bibliothek).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Page {
    #[default]
    Tools,
    Holders,
    /// 17: „Meine Werkzeuge“ (auf diesem Rechner, für jedes Teil).
    Mine,
    /// 17: die eingebauten Standardwerkzeuge (unverändert, zum Nachschlagen und Übernehmen).
    Standard,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum EditTab {
    #[default]
    General,
    Cutter,
    Holder,
    Cutting,
}

/// Welches Maß das Werkzeugbild mit einer Maßlinie zeigt (wie Fusion beim Anklicken eines Felds).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Dim {
    #[default]
    Diameter,
    Corner,
    /// 27: Breite oder Radius der Spitze eines Gravierstichels.
    Tip,
    Angle,
    Shank,
    Overall,
    Stickout,
    Shoulder,
    Flute,
    Gauge,
}

/// Das Werkzeug im Dialog „Werkzeug bearbeiten“ (Felder als Text wie in den anderen Dialogen).
#[derive(Clone, Debug)]
struct ToolEdit {
    /// Nummer vor dem Bearbeiten (`None`: neues Werkzeug).
    old: Option<u32>,
    tool: cam::Tool,
    tab: EditTab,
    number: String,
    description: String,
    vendor: String,
    kind: usize,
    material: usize,
    diameter: String,
    corner: String,
    tip_angle: String,
    /// 27: Gravierstichel: 0 = Winkel über beide Seiten, 1 = je Seite.
    half_angle: usize,
    /// 27: Gravierstichel: 0 = flache Spitze, 1 = Kugel; die Breite bzw. der Radius als Text.
    ball_tip: usize,
    tip: String,
    flutes: String,
    flute_length: String,
    stickout: String,
    shank: String,
    /// Gesamtlänge und Schulterlänge (leer = unbekannt).
    overall: String,
    shoulder: String,
    /// Das Maß, das das Bild gerade zeigt (zuletzt angeklicktes Feld).
    dim: Dim,
    /// Bezeichnung des Halters (bei einem Halter aus der Bibliothek dessen Name); die Form steht
    /// in `tool.holder_shape`.
    holder_other: String,
    length_offset: String,
    diameter_offset: String,
    coolant: usize,
    /// 0: Werte des Werkzeugs, dann die Vorlagen (Stahl, Aluminium …).
    preset: usize,
    rpm: String,
    feed: String,
    plunge: String,
    stepdown: String,
    stepover: String,
    error: Option<String>,
}

fn t(x: f64) -> String {
    crate::manufacture_panel::num_text(x)
}

fn num(s: &str, what: &str) -> Result<f64, String> {
    ui_kit::parse_number(s.trim()).filter(|v| v.is_finite()).ok_or_else(|| format!("{what}: bitte eine Zahl eingeben"))
}

impl ToolEdit {
    fn new(tool: cam::Tool, old: Option<u32>) -> ToolEdit {
        let mut e = ToolEdit {
            old,
            tab: EditTab::General,
            number: tool.number.to_string(),
            description: tool.description.clone(),
            vendor: tool.vendor.clone(),
            kind: KINDS.iter().position(|(k, _)| *k == tool.kind).unwrap_or(0),
            material: usize::from(tool.material == cam::ToolMaterial::Hss),
            diameter: t(tool.diameter),
            corner: t(tool.corner_radius),
            tip_angle: t(tool.tip_angle),
            half_angle: 0,
            ball_tip: usize::from(tool.kind == cam::ToolKind::Engraver && tool.corner_radius > 0.0),
            tip: t(if tool.kind == cam::ToolKind::Engraver && tool.corner_radius > 0.0 { tool.corner_radius } else { tool.tip_width }),
            flutes: tool.flutes.to_string(),
            flute_length: t(tool.flute_length),
            stickout: t(tool.stickout),
            overall: if tool.overall_length > 0.0 { t(tool.overall_length) } else { String::new() },
            shoulder: if tool.shoulder_length > 0.0 { t(tool.shoulder_length) } else { String::new() },
            dim: Dim::Diameter,
            shank: t(tool.shank_diameter),
            holder_other: tool.holder.clone(),
            length_offset: tool.length_offset.to_string(),
            diameter_offset: tool.diameter_offset.to_string(),
            coolant: match tool.coolant {
                cam::Coolant::Off => 0,
                cam::Coolant::Flood => 1,
                cam::Coolant::Mist => 2,
            },
            preset: 0,
            rpm: String::new(),
            feed: String::new(),
            plunge: String::new(),
            stepdown: String::new(),
            stepover: String::new(),
            error: None,
            tool,
        };
        e.load_cutting();
        e
    }

    /// 27: Der Typ wurde umgestellt: Felder, die für den neuen Typ keinen Sinn ergeben, mit
    /// üblichen Werten füllen.
    fn kind_changed(&mut self, from: usize) {
        let kind = |i: usize| KINDS[i.min(KINDS.len() - 1)].0;
        let (was, is) = (kind(from), kind(self.kind));
        if is == cam::ToolKind::Engraver && was != is {
            (self.tip_angle, self.half_angle, self.ball_tip, self.tip) = ("60".into(), 0, 0, "0,2".into());
            (self.flutes, self.flute_length, self.shoulder) = ("1".into(), String::new(), String::new());
            self.dim = Dim::Angle;
            // Vorschub und Zustellung eines Schaftfräsers würden die feine Spitze abbrechen: die
            // Werte der mitgelieferten Stichel, ohne die Vorlagen des alten Typs.
            self.tool.presets.clear();
            self.tool.cutting = cam::CuttingData { feed: 60.0, plunge_feed: 30.0, stepdown: 0.1, stepover: 0.1, ..self.tool.cutting.clone() };
            self.preset = 0;
            self.load_cutting();
        } else if is.pointed() && num(&self.tip_angle, "").is_ok_and(|a| a <= 0.0) {
            self.tip_angle = if is == cam::ToolKind::Drill { "118".into() } else { "90".into() };
        }
        if was == cam::ToolKind::Engraver && was != is && self.flute_length.trim().is_empty() {
            self.flute_length = t(self.tool.flute_length);
        }
    }

    /// 27: Gesamtwinkel, Breite der flachen Spitze und Radius der runden Spitze eines
    /// Gravierstichels vom Durchmesser `d`.
    fn engraver_tip(&self, d: f64) -> Result<(f64, f64, f64), String> {
        let angle = num(&self.tip_angle, "Winkel")? * if self.half_angle == 1 { 2.0 } else { 1.0 };
        if !(2.0..=170.0).contains(&angle) {
            return Err(format!("Winkel: der Gesamtwinkel muss zwischen 2 und 170° liegen (jetzt {}°)", t(angle)));
        }
        if self.ball_tip == 1 {
            let r = num(&self.tip, "Radius der Spitze")?;
            if !(r > 0.0 && r <= d / 2.0) {
                return Err(format!("Radius der Spitze: größer als 0 bis {} mm", t(d / 2.0)));
            }
            Ok((angle, 0.0, r))
        } else {
            let w = num(&self.tip, "Breite der Spitze")?;
            if !(0.0..=d).contains(&w) {
                return Err(format!("Breite der Spitze: 0 (ganz spitz) bis {} mm", t(d)));
            }
            Ok((angle, w, 0.0))
        }
    }

    fn cutting(&self) -> &cam::CuttingData {
        match self.preset.checked_sub(1).and_then(|i| self.tool.presets.get(i)) {
            Some(p) => &p.cutting,
            None => &self.tool.cutting,
        }
    }

    fn load_cutting(&mut self) {
        let c = self.cutting().clone();
        self.rpm = t(c.spindle_rpm);
        self.feed = t(c.feed);
        self.plunge = t(c.plunge_feed);
        self.stepdown = t(c.stepdown);
        self.stepover = t(c.stepover * 100.0);
    }

    /// Die Schnittdaten-Felder in die gewählte Vorlage zurückschreiben.
    fn store_cutting(&mut self) -> Result<(), String> {
        let c = cam::CuttingData {
            spindle_rpm: num(&self.rpm, "Drehzahl")?,
            feed: num(&self.feed, "Schnittvorschub")?,
            plunge_feed: num(&self.plunge, "Eintauchvorschub")?,
            stepdown: num(&self.stepdown, "Zustellung")?,
            stepover: num(&self.stepover, "Seitliche Zustellung")? / 100.0,
        };
        if c.spindle_rpm <= 0.0 || c.feed <= 0.0 || c.plunge_feed <= 0.0 {
            return Err("Drehzahl und Vorschübe müssen größer als 0 sein".into());
        }
        if c.stepdown < 0.0 || !(0.0..=1.0).contains(&c.stepover) {
            return Err("Zustellung ≥ 0, seitliche Zustellung 0 bis 100 %".into());
        }
        match self.preset.checked_sub(1).and_then(|i| self.tool.presets.get_mut(i)) {
            Some(p) => p.cutting = c,
            None => self.tool.cutting = c,
        }
        Ok(())
    }

    /// Für das Live-Bild: das Werkzeug aus den Feldern, auch wenn ein Feld gerade ungültig ist
    /// (dann gilt dort der alte Wert).
    fn preview_tool(&self) -> cam::Tool {
        if let Ok(t) = self.clone().build() {
            return t;
        }
        let mut tl = self.tool.clone();
        let pos = |s: &str| num(s, "").ok().filter(|v| *v > 0.0 && *v <= 500.0);
        tl.kind = KINDS[self.kind.min(KINDS.len() - 1)].0;
        if let Some(v) = pos(&self.diameter) {
            tl.diameter = v;
        }
        if let Some(v) = pos(&self.shank) {
            tl.shank_diameter = v;
        }
        if let Some(v) = pos(&self.flute_length) {
            tl.flute_length = v;
        }
        if let Some(v) = pos(&self.stickout) {
            tl.stickout = v.max(tl.flute_length);
        }
        tl.overall_length = pos(&self.overall).unwrap_or(0.0);
        tl.shoulder_length = pos(&self.shoulder).unwrap_or(0.0).min(tl.stickout);
        if let Some(v) = num(&self.tip_angle, "").ok().filter(|a| (1.0..179.0).contains(a)) {
            tl.tip_angle = v;
        }
        if let Some(v) = num(&self.corner, "").ok().filter(|v| *v >= 0.0) {
            tl.corner_radius = v.min(tl.diameter / 2.0);
        }
        if tl.kind == cam::ToolKind::BallEndMill {
            tl.corner_radius = tl.diameter / 2.0;
        }
        if tl.kind == cam::ToolKind::Engraver {
            if let Ok((a, w, r)) = self.engraver_tip(tl.diameter) {
                (tl.tip_angle, tl.tip_width, tl.corner_radius) = (a, w, r);
            } else {
                (tl.tip_width, tl.corner_radius) = (0.0, 0.0);
            }
        }
        if let Ok(n) = self.flutes.trim().parse::<u32>() {
            tl.flutes = n.clamp(1, 20);
        }
        tl
    }

    /// Das fertige Werkzeug aus den Feldern.
    fn build(&mut self) -> Result<cam::Tool, String> {
        self.store_cutting()?;
        let mut tl = self.tool.clone();
        tl.number = self.number.trim().parse().ok().filter(|n| (1..=99_999).contains(n)).ok_or("Nummer: 1 bis 99999")?;
        tl.description = self.description.trim().to_string();
        tl.vendor = self.vendor.trim().to_string();
        tl.kind = KINDS[self.kind.min(KINDS.len() - 1)].0;
        tl.material = if self.material == 1 { cam::ToolMaterial::Hss } else { cam::ToolMaterial::Carbide };
        tl.diameter = num(&self.diameter, "Durchmesser")?;
        if !(tl.diameter > 0.0 && tl.diameter <= 500.0) {
            return Err("Durchmesser: größer als 0 bis 500 mm".into());
        }
        tl.corner_radius = match tl.kind {
            cam::ToolKind::BallEndMill => tl.diameter / 2.0,
            cam::ToolKind::BullNoseEndMill => num(&self.corner, "Eckradius")?.clamp(0.0, tl.diameter / 2.0),
            _ => 0.0,
        };
        tl.tip_width = 0.0;
        tl.tip_angle = if tl.kind.drills() { num(&self.tip_angle, "Spitzenwinkel")? } else { 0.0 };
        if tl.kind.drills() && !(1.0..179.0).contains(&tl.tip_angle) {
            return Err("Spitzenwinkel: 1 bis 179°".into());
        }
        tl.flutes = self.flutes.trim().parse().ok().filter(|n| (1..=20).contains(n)).ok_or("Schneiden: 1 bis 20")?;
        if tl.kind == cam::ToolKind::Engraver {
            (tl.tip_angle, tl.tip_width, tl.corner_radius) = self.engraver_tip(tl.diameter)?;
        }
        // 27: beim Gravierstichel ist die Schneide der Kegel, das kann das Programm ausrechnen.
        tl.flute_length = match tl.cone().filter(|_| tl.kind == cam::ToolKind::Engraver && self.flute_length.trim().is_empty()) {
            Some(c) => ((c.height(tl.diameter / 2.0) * 100.0).floor() / 100.0).max(0.01),
            None => num(&self.flute_length, "Schneidenlänge")?,
        };
        tl.stickout = num(&self.stickout, "Länge unter Halter")?;
        tl.shank_diameter = num(&self.shank, "Schaftdurchmesser")?;
        if tl.flute_length <= 0.0 || tl.stickout < tl.flute_length || tl.shank_diameter <= 0.0 {
            return Err("Schneidenlänge > 0, Länge unter Halter mindestens die Schneidenlänge, Schaft > 0".into());
        }
        let opt = |s: &str, what: &str| if s.trim().is_empty() { Ok(0.0) } else { num(s, what) };
        tl.overall_length = opt(&self.overall, "Gesamtlänge")?;
        if tl.overall_length > 0.0 && tl.overall_length < tl.stickout {
            return Err("Gesamtlänge: mindestens die Länge unter Halter (oder leer lassen)".into());
        }
        tl.shoulder_length = opt(&self.shoulder, "Schulterlänge")?;
        if tl.shoulder_length > 0.0 && !(tl.shoulder_length >= tl.flute_length && tl.shoulder_length <= tl.stickout) {
            return Err("Schulterlänge: zwischen Schneidenlänge und Länge unter Halter (oder leer lassen)".into());
        }
        tl.holder = match &tl.holder_shape {
            Some(h) => h.name.clone(),
            None => self.holder_other.trim().to_string(),
        };
        if let Some(h) = &tl.holder_shape
            && h.max_clamp > 0.0
            && tl.shank_diameter > h.max_clamp + 1e-9
        {
            return Err(format!("Schaft Ø{} passt nicht in „{}“ (spannt bis Ø{})", t(tl.shank_diameter), h.name, t(h.max_clamp)));
        }
        tl.length_offset = self.length_offset.trim().parse().map_err(|_| "Längenkorrektur H: ganze Zahl")?;
        tl.diameter_offset = self.diameter_offset.trim().parse().map_err(|_| "Radiuskorrektur D: ganze Zahl")?;
        tl.coolant = match self.coolant {
            0 => cam::Coolant::Off,
            2 => cam::Coolant::Mist,
            _ => cam::Coolant::Flood,
        };
        if tl.description.is_empty() {
            tl.description = format!("{} Ø{}", KINDS[self.kind].1, t(tl.diameter));
        }
        Ok(tl)
    }
}

/// Stufe B: ein Halter im Dialog „Halter bearbeiten“ (Felder als Text).
#[derive(Clone, Debug)]
struct HolderEdit {
    /// Name vor dem Bearbeiten (`None`: neuer Halter).
    old: Option<String>,
    name: String,
    description: String,
    vendor: String,
    interface: String,
    collet: String,
    max_clamp: String,
    taper: String,
    stud: String,
    wrench: String,
    /// Abschnitte von der Werkzeugseite nach oben: Höhe, Ø unten, Ø oben.
    segments: Vec<[String; 3]>,
    clearance: String,
    /// Anzeigekontur des Halters beim Öffnen; bleibt, solange die Abschnitte gleich bleiben.
    orig: cam::Holder,
    error: Option<String>,
}

impl HolderEdit {
    fn new(h: &cam::Holder, old: Option<String>) -> Self {
        let z = |v: f64| if v > 0.0 { t(v) } else { String::new() };
        HolderEdit {
            old,
            name: h.name.clone(),
            description: h.description.clone(),
            vendor: h.vendor.clone(),
            interface: h.interface.clone(),
            collet: h.collet.clone(),
            max_clamp: z(h.max_clamp),
            taper: z(h.taper_length),
            stud: z(h.pull_stud_length),
            wrench: z(h.nut_wrench),
            segments: h.segments.iter().map(|s| [t(s.height), t(s.lower_diameter), t(s.upper_diameter)]).collect(),
            clearance: t(h.clearance),
            orig: h.clone(),
            error: None,
        }
    }

    /// Der Halter aus den Feldern (leere Zusatzfelder = 0 = unbekannt).
    fn build(&self) -> Result<cam::Holder, String> {
        let opt = |s: &str, what: &str| if s.trim().is_empty() { Ok(0.0) } else { num(s, what) };
        let mut segments = Vec::new();
        for (i, [h, lo, hi]) in self.segments.iter().enumerate() {
            let what = format!("Abschnitt {}", i + 1);
            let lo = num(lo, &format!("{what}, Ø unten"))?;
            let hi = if hi.trim().is_empty() { lo } else { num(hi, &format!("{what}, Ø oben"))? };
            segments.push(cam::HolderSegment { height: num(h, &format!("{what}, Höhe"))?, lower_diameter: lo, upper_diameter: hi });
        }
        let h = cam::Holder {
            name: self.name.trim().to_string(),
            description: self.description.trim().to_string(),
            vendor: self.vendor.trim().to_string(),
            interface: self.interface.trim().to_string(),
            collet: self.collet.trim().to_string(),
            max_clamp: opt(&self.max_clamp, "Spann-Ø max.")?,
            taper_length: opt(&self.taper, "Kegellänge")?,
            pull_stud_length: opt(&self.stud, "Anzugsbolzen")?,
            nut_wrench: opt(&self.wrench, "Schlüsselweite")?,
            clearance: opt(&self.clearance, "Aufmaß Kollision")?,
            // Die genaue Kontur passt nur zu den Abschnitten, mit denen sie angelegt wurde.
            outline: if segments == self.orig.segments { self.orig.outline.clone() } else { Vec::new() },
            hex_length: if segments == self.orig.segments { self.orig.hex_length } else { 0.0 },
            outline_estimated: segments == self.orig.segments && self.orig.outline_estimated,
            segments,
        };
        h.check()?;
        Ok(h)
    }
}

/// Zustand des Fensters.
#[derive(Clone, Debug, Default)]
pub(crate) struct ToolLibraryView {
    selected: Option<u32>,
    filter: usize,
    search: String,
    edit: Option<ToolEdit>,
    confirm_delete: Option<u32>,
    page: Page,
    holder_selected: Option<String>,
    holder_edit: Option<HolderEdit>,
    confirm_delete_holder: Option<String>,
    /// 17: „Meine Werkzeuge“, frisch von der Platte gelesen (alle halbe Sekunde) und die Auswahl dort
    /// bzw. im Standard.
    mine: Option<cam::ToolLibrary>,
    mine_read: Option<std::time::Instant>,
    other_selected: Option<u32>,
}

/// Was das Fenster tun lässt (nach dem Zeichnen ausgeführt).
pub(crate) enum ToolAction {
    Run(Value),
    ImportFusion,
    /// 17: `cam.my_tools`.
    Mine(Value),
}

fn shown(kind: cam::ToolKind, filter: usize) -> bool {
    match filter {
        1 => kind.mills() || kind == cam::ToolKind::ThreadMill,
        2 => kind == cam::ToolKind::Drill,
        3 => kind.chamfers(),
        4 => kind == cam::ToolKind::Engraver,
        _ => true,
    }
}

fn free_number(lib: &cam::ToolLibrary) -> u32 {
    (1..100_000).find(|n| lib.get(*n).is_none()).unwrap_or(99_999)
}

/// Das Fenster. `true`: geschlossen.
pub(crate) fn show(ctx: &egui::Context, app: &SolveApp, v: &mut ToolLibraryView, message: Option<&(String, bool)>, actions: &mut Vec<ToolAction>) -> bool {
    if v.edit.is_some() {
        edit_window(ctx, app, crate::manufacture_panel::screen(app, ctx).top().max(150.0) + 34.0, v, actions);
    }
    if v.holder_edit.is_some() {
        holder_edit_window(ctx, crate::manufacture_panel::screen(app, ctx).top().max(150.0) + 34.0, v, actions);
    }
    // 27: Das Bearbeiten-Fenster bleibt vorn. Ein Klick daneben auf die Bibliothek legte es sonst
    // dahinter, und Eingaben gingen scheinbar verloren.
    for (open, id) in [(v.edit.is_some(), "solidjak_tool_edit"), (v.holder_edit.is_some(), "solidjak_holder_edit")] {
        if open {
            ui_kit::Container::bring_to_front(ctx, egui::LayerId::new(egui::Order::Middle, egui::Id::unique(id)));
        }
    }
    let Some(st) = app.session.cam.as_ref() else { return true };
    let lib = &st.tools;
    if v.selected.is_none_or(|n| lib.get(n).is_none()) {
        v.selected = lib.tools.first().map(|t| t.number);
    }
    // 17: „Meine Werkzeuge“ frisch halten (nach Übernehmen/Speichern gleich sichtbar).
    if v.mine_read.is_none_or(|t| t.elapsed().as_secs_f32() > 0.5) {
        v.mine = solidcraft_engine::cmd::manufacture::my_tools();
        v.mine_read = Some(std::time::Instant::now());
    }
    let mine = v.mine.clone().unwrap_or_default();
    let standard = cam::ToolLibrary::standard(st.program.machine.max_rpm);
    let differ = solidcraft_engine::cmd::manufacture::changed_in_mine(st, &mine);
    let top = crate::manufacture_panel::screen(app, ctx).top().max(150.0) + 10.0;
    let (closed, action) = ui_kit::Window::new(egui::Id::unique("solidjak_tool_library"), "cam_tool_library", "WERKZEUGBIBLIOTHEK")
        // So breit wie die Tabelle samt Bild, sonst steht das Kreuz zum Schließen mitten im Fenster.
        .cards(3.95)
        .anchor(egui::Align2::RIGHT_TOP, vec2(-12.0, top))
        // 17: nie über die Titelleiste hinaus – der Inhalt rollt.
        .max_body_height(crate::manufacture_panel::room_below(ctx, top))
        .fields()
        .actions("", "Schließen", None)
        .show(ctx, true, |ui| {
            if let Some((text, error)) = message {
                ui_kit::text(ui, text, if *error { ui_kit::Text::Error("cam_tools_msg") } else { ui_kit::Text::Note("cam_tools_msg") });
            }
            if v.page == Page::Holders {
                holder_bar(ui, lib, v, actions);
            } else if v.page == Page::Mine || v.page == Page::Standard {
                // 17: Werkzeuge ins Teil holen oder in „Meine Werkzeuge“ aufnehmen.
                let from_mine = v.page == Page::Mine;
                let list = if from_mine { &mine } else { &standard };
                let sel = v.other_selected.filter(|n| list.get(*n).is_some());
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled(sel.is_some(), egui::Button::new("⇩ Ins Teil übernehmen")).on_hover_text("Das Werkzeug in die Werkzeugliste dieses Teils kopieren (die Nummer bleibt, wenn sie frei ist).").clicked()
                        && let Some(n) = sel
                    {
                        let key = if from_mine { "to_document" } else { "standard_to_document" };
                        let mut q = serde_json::Map::new();
                        q.insert(key.into(), json!(n));
                        actions.push(ToolAction::Mine(Value::Object(q)));
                    }
                    if from_mine {
                        if ui.add_enabled(sel.is_some(), egui::Button::new("Aus „Meine Werkzeuge“ entfernen")).clicked()
                            && let Some(n) = sel
                        {
                            actions.push(ToolAction::Mine(json!({"remove": n})));
                            v.other_selected = None;
                            v.mine_read = None;
                        }
                    } else if ui.add_enabled(sel.is_some(), egui::Button::new("☆ Zu „Meine Werkzeuge“ kopieren")).on_hover_text("Wenn du dieses Werkzeug wirklich hast: in deine eigene Bibliothek aufnehmen, dann dort/ im Teil die Maße anpassen.").clicked()
                        && let Some(n) = sel
                    {
                        actions.push(ToolAction::Mine(json!({"standard_to_mine": n})));
                        v.mine_read = None;
                    }
                });
            } else {
            // Leiste oben wie Fusion.
            ui.horizontal_wrapped(|ui| {
                if ui.button("+ Neues Werkzeug").clicked() {
                    // 27: im Reiter „Gravieren“ gleich ein Gravierstichel, bei den Bohrern ein Bohrer.
                    let kind = match v.filter {
                        2 => cam::ToolKind::Drill,
                        3 => cam::ToolKind::ChamferMill,
                        4 => cam::ToolKind::Engraver,
                        _ => cam::ToolKind::FlatEndMill,
                    };
                    let standard = cam::ToolLibrary::standard(4150.0);
                    let mut tl = lib.tools.iter().chain(&standard.tools).find(|t| t.kind == kind).cloned().unwrap_or_else(|| standard.tools[0].clone());
                    tl.number = free_number(lib);
                    tl.length_offset = tl.number;
                    tl.diameter_offset = tl.number;
                    tl.description = String::new();
                    tl.vendor = String::new();
                    let mut edit = ToolEdit::new(tl, None);
                    if kind == cam::ToolKind::Engraver {
                        // Die Schneidenlänge folgt Winkel und Ø, die gleich eingetippt werden.
                        edit.flute_length = String::new();
                        edit.dim = Dim::Angle;
                    }
                    v.edit = Some(edit);
                }
                let sel = v.selected.and_then(|n| lib.get(n)).cloned();
                if ui.add_enabled(sel.is_some(), egui::Button::new("✏ Bearbeiten")).clicked()
                    && let Some(tl) = sel.clone()
                {
                    v.edit = Some(ToolEdit::new(tl.clone(), Some(tl.number)));
                }
                if ui.add_enabled(sel.is_some(), egui::Button::new("Kopieren")).clicked()
                    && let Some(mut tl) = sel.clone()
                {
                    tl.number = free_number(lib);
                    tl.length_offset = tl.number;
                    tl.diameter_offset = tl.number;
                    tl.description = format!("{} (Kopie)", tl.description);
                    v.edit = Some(ToolEdit::new(tl, None));
                }
                if ui.add_enabled(sel.is_some(), egui::Button::new("Löschen")).clicked() {
                    v.confirm_delete = v.selected;
                }
                ui.separator();
                if ui.button("Fusion-Bibliothek einlesen …").clicked() {
                    actions.push(ToolAction::ImportFusion);
                }
                if ui.button("Standard wiederherstellen").clicked() {
                    actions.push(ToolAction::Run(json!({"standard": true})));
                }
                ui.separator();
                // 17: „Meine Werkzeuge“ – was du wirklich hast, für jedes Teil.
                if ui.add_enabled(sel.is_some(), egui::Button::new("☆ In „Meine Werkzeuge“ speichern")).on_hover_text("Dieses Werkzeug (mit Maßen und Halter) in deine eigene Bibliothek – jedes neue Teil hat es dann.").clicked()
                    && let Some(tl) = sel.clone()
                {
                    actions.push(ToolAction::Mine(json!({"from_document": tl.number})));
                    v.mine_read = None;
                }
                if ui.button("☆ Alle in „Meine Werkzeuge“").on_hover_text("Alle Werkzeuge dieses Teils in deine eigene Bibliothek übernehmen (gleiche Nummer wird ersetzt).").clicked() {
                    actions.push(ToolAction::Mine(json!({"from_document": "all"})));
                    v.mine_read = None;
                }
            });
            // 17: in „Meine Werkzeuge“ inzwischen anders (neu vermessen …)?
            if !differ.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    let names = differ.iter().map(|n| format!("T{n}")).collect::<Vec<_>>().join(", ");
                    ui.colored_label(Color32::from_rgb(235, 170, 40), format!("⚠ {names} ist in „Meine Werkzeuge“ inzwischen anders."));
                    if ui.button("Übernehmen").on_hover_text("Die Maße aus „Meine Werkzeuge“ in dieses Teil übernehmen.").clicked() {
                        actions.push(ToolAction::Mine(json!({"to_document": differ.clone()})));
                    }
                });
            }
            if let Some(n) = v.confirm_delete {
                ui.horizontal(|ui| {
                    ui.colored_label(Color32::from_rgb(220, 60, 60), format!("T{n} wirklich löschen? Bearbeitungen mit T{n} rechnen dann nicht mehr."));
                    if ui.button("Ja, löschen").clicked() {
                        actions.push(ToolAction::Run(json!({"remove": n})));
                        v.confirm_delete = None;
                        v.selected = None;
                    }
                    if ui.button("Nein").clicked() {
                        v.confirm_delete = None;
                    }
                });
            }
            }
            ui.separator();
            ui.horizontal_top(|ui| {
                // Links: Bibliotheken.
                ui.vertical(|ui| {
                    ui.set_width(165.0);
                    ui.strong("Bibliotheken");
                    ui.weak("Dieses Teil");
                    if ui.selectable_label(v.page == Page::Tools, format!("Werkzeuge ({})", lib.tools.len())).clicked() {
                        v.page = Page::Tools;
                    }
                    if ui.selectable_label(v.page == Page::Holders, format!("Halter ({})", lib.holders.len())).clicked() {
                        v.page = Page::Holders;
                    }
                    ui.add_space(6.0);
                    ui.weak("Auf diesem Rechner");
                    if ui
                        .selectable_label(v.page == Page::Mine, format!("Meine Werkzeuge ({})", mine.tools.len()))
                        .on_hover_text("Deine eigenen Werkzeuge – jedes neue Teil startet damit.")
                        .clicked()
                    {
                        v.page = Page::Mine;
                        v.other_selected = mine.tools.first().map(|t| t.number);
                    }
                    if ui.selectable_label(v.page == Page::Standard, format!("Standard ({})", standard.tools.len())).on_hover_text("Eingebaute Beispielwerkzeuge, werden nie verändert.").clicked() {
                        v.page = Page::Standard;
                        v.other_selected = standard.tools.first().map(|t| t.number);
                    }
                    ui.add_space(6.0);
                    ui.weak("Fusion-Werkzeuge: oben „Fusion-Bibliothek einlesen …“");
                });
                ui.separator();
                if v.page == Page::Holders {
                    holder_page(ui, lib, v, actions);
                    return;
                }
                // Mitte: Filter und Liste.
                ui.vertical(|ui| {
                    ui.set_width(440.0);
                    ui.horizontal(|ui| {
                        for (i, f) in FILTERS.iter().enumerate() {
                            if ui.selectable_label(v.filter == i, *f).clicked() {
                                v.filter = i;
                            }
                        }
                        ui.add(egui::TextEdit::singleline(&mut v.search).hint_text("Suchen (Ø, Name)").desired_width(120.0));
                    });
                    let q = v.search.trim().to_lowercase();
                    // Außerhalb der Tabelle, sonst macht der lange Satz das ganze Fenster breiter als den Bildschirm.
                    if v.page == Page::Mine && mine.tools.is_empty() {
                        ui.add_space(6.0);
                        ui.add(egui::Label::new(egui::RichText::new("Noch leer. Unter „Werkzeuge“ (dieses Teil) ein Werkzeug wählen → „☆ In Meine Werkzeuge speichern“, oder im Standard → „☆ Zu Meine Werkzeuge kopieren“.").weak()).wrap());
                        ui.add_space(6.0);
                    }
                    egui::ScrollArea::vertical().max_height(600.0).auto_shrink([false, true]).show(ui, |ui| {
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                        egui::Grid::new("cam_tool_grid").striped(true).num_columns(6).spacing(vec2(10.0, 4.0)).show(ui, |ui| {
                            for h in ["Nr.", "Typ", "Ø", "Schneiden", "Länge", "Beschreibung"] {
                                ui.strong(h);
                            }
                            ui.end_row();
                            let other = v.page == Page::Mine || v.page == Page::Standard;
                            let rows = match v.page {
                                Page::Mine => &mine,
                                Page::Standard => &standard,
                                _ => lib,
                            };
                            for tl in rows.tools.iter().filter(|tl| shown(tl.kind, v.filter)) {
                                let text = format!("{} {} {} {}", tl.description, t(tl.diameter), tl.kind.label(), tl.vendor).to_lowercase();
                                if !q.is_empty() && !text.contains(&q) {
                                    continue;
                                }
                                let picked = if other { v.other_selected == Some(tl.number) } else { v.selected == Some(tl.number) };
                                let mark = if !other && differ.contains(&tl.number) { " ⚠" } else { "" };
                                let r = ui.selectable_label(picked, format!("T{}{mark}", tl.number));
                                if r.clicked() {
                                    if other {
                                        v.other_selected = Some(tl.number);
                                    } else {
                                        v.selected = Some(tl.number);
                                    }
                                }
                                if r.double_clicked() && !other {
                                    v.edit = Some(ToolEdit::new(tl.clone(), Some(tl.number)));
                                }
                                ui.label(tl.kind.label());
                                ui.label(t(tl.diameter));
                                ui.label(tl.flutes.to_string());
                                ui.label(t(tl.flute_length));
                                ui.label(&tl.description);
                                ui.end_row();
                            }
                        });
                    });
                });
                ui.separator();
                // Rechts: das gewählte Werkzeug.
                ui.vertical(|ui| {
                    ui.set_width(250.0);
                    let shown_tool = match v.page {
                        Page::Mine => v.other_selected.and_then(|n| mine.get(n)),
                        Page::Standard => v.other_selected.and_then(|n| standard.get(n)),
                        _ => v.selected.and_then(|n| lib.get(n)),
                    };
                    if let Some(tl) = shown_tool {
                        ui.strong(format!("T{} {}", tl.number, tl.description));
                        let (rect, _) = ui.allocate_exact_size(vec2(190.0, 230.0), egui::Sense::hover());
                        draw_tool(ui.painter(), rect, tl);
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                        egui::Grid::new("cam_tool_info").num_columns(2).min_col_width(100.0).show(ui, |ui| {
                            let mut row = |a: &str, b: String| {
                                ui.weak(a);
                                ui.label(b);
                                ui.end_row();
                            };
                            row("Typ", tl.kind.label().into());
                            row("Ø", format!("{} mm", t(tl.diameter)));
                            if tl.kind == cam::ToolKind::BullNoseEndMill {
                                row("Eckradius", format!("{} mm", t(tl.corner_radius)));
                            }
                            if tl.kind.drills() {
                                row("Spitzenwinkel", format!("{}°", t(tl.tip_angle)));
                            }
                            if tl.kind == cam::ToolKind::Engraver {
                                row("Gesamtwinkel", format!("{}°", t(tl.tip_angle)));
                                row("Spitze", if tl.corner_radius > 0.0 { format!("rund, R {} mm", t(tl.corner_radius)) } else { format!("flach, {} mm breit", t(tl.tip_width)) });
                            }
                            row("Schneidenlänge", format!("{} mm", t(tl.flute_length)));
                            row("Länge unter Halter", format!("{} mm", t(tl.stickout)));
                            match &tl.holder_shape {
                                Some(h) => {
                                    row("Halter", h.name.clone());
                                    row("Messlänge", format!("{} mm", t(h.gauge_length() + tl.stickout)));
                                }
                                None => row("Halter", if tl.holder.is_empty() { "–".into() } else { format!("{} (ohne Form)", tl.holder) }),
                            }
                            row("Material", tl.material.label().into());
                            row("H / D", format!("{} / {}", tl.length_offset, tl.diameter_offset));
                            let c = &tl.cutting;
                            row("Drehzahl", format!("{} U/min", t(c.spindle_rpm)));
                            row("Vorschub", format!("{} mm/min", t(c.feed)));
                            for p in &tl.presets {
                                row(&format!("Vorlage {}", p.name), format!("S{} F{}", t(p.cutting.spindle_rpm), t(p.cutting.feed)));
                            }
                        });
                    } else {
                        ui.weak("Kein Werkzeug gewählt");
                    }
                });
            });
            ui_kit::text(
                ui,
                "Im NC-Programm zählt die T-Nummer. Beim manuellen Wechsel müssen die Längen in der Mach4-Werkzeugtabelle 0 sein (Z wird je Werkzeug angetastet).",
                ui_kit::Text::Hint("cam_tools_hint"),
            );
        });
    closed || matches!(action, ui_kit::Action::Cancel)
}

/// Das Werkzeug von der Seite: Halter (grau), Schaft, Schneide (blau) mit der Spitze seines Typs.
// ---------------------------------------------------------------------------------------------
// Werkzeug- und Halterbilder (Stufe B: wie Fusion, schattiert, mit Maßlinien, live)
// ---------------------------------------------------------------------------------------------

const STEEL: Color32 = Color32::from_rgb(178, 184, 194);
const CARBIDE: Color32 = Color32::from_rgb(128, 134, 146);
const SHANK: Color32 = Color32::from_rgb(196, 201, 209);
const EDGE: Color32 = Color32::from_rgb(70, 78, 92);
const DIM: Color32 = Color32::from_rgb(35, 110, 205);

/// Helligkeit eines Zylinders an der Stelle `u` (−1 links … 1 rechts), Licht von links vorne.
fn shade(base: Color32, u: f32) -> Color32 {
    let f = (0.62 + 0.42 * (1.0 - u * u).max(0.0).sqrt() - 0.18 * u).clamp(0.35, 1.15);
    let c = |v: u8| ((v as f32 * f).round().clamp(0.0, 255.0)) as u8;
    Color32::from_rgba_unmultiplied(c(base.r()), c(base.g()), c(base.b()), base.a())
}

/// Ein schattierter Kegelstumpf zwischen den Bildschirmhöhen `y0` (unten, Radius `r0`) und `y1`
/// (oben, Radius `r1`), Radien in Pixeln.
fn frustum(p: &egui::Painter, cx: f32, y0: f32, r0: f32, y1: f32, r1: f32, base: Color32) {
    if (y0 - y1).abs() < 0.01 || (r0 <= 0.0 && r1 <= 0.0) {
        return;
    }
    let n = 18;
    let mut m = egui::Mesh::default();
    for i in 0..=n {
        let u = -1.0 + 2.0 * i as f32 / n as f32;
        let c = shade(base, u);
        m.colored_vertex(Pos2::new(cx + r0 * u, y0), c);
        m.colored_vertex(Pos2::new(cx + r1 * u, y1), c);
        if i > 0 {
            let k = (2 * i) as u32;
            m.add_triangle(k - 2, k - 1, k);
            m.add_triangle(k - 1, k + 1, k);
        }
    }
    p.add(egui::Shape::mesh(m));
    let st = Stroke::new(1.0, EDGE);
    p.line_segment([Pos2::new(cx - r0, y0), Pos2::new(cx - r1, y1)], st);
    p.line_segment([Pos2::new(cx + r0, y0), Pos2::new(cx + r1, y1)], st);
}

/// Halterkontur (`profile`: Höhe über der Unterkante, Radius) ab der Höhe `z0` (über der
/// Werkzeugspitze) zeichnen; `y` rechnet mm über der Spitze in Bildschirmhöhe, `k` mm → Pixel.
fn draw_profile(p: &egui::Painter, cx: f32, y: &dyn Fn(f64) -> f32, k: f32, h: &cam::Holder, z0: f64, alpha: u8) {
    let base = Color32::from_rgba_unmultiplied(STEEL.r(), STEEL.g(), STEEL.b(), alpha);
    let prof = h.profile();
    for w in prof.windows(2) {
        let (a, b) = (w[0], w[1]);
        if b[0] > a[0] {
            frustum(p, cx, y(z0 + a[0]), a[1] as f32 * k, y(z0 + b[0]), b[1] as f32 * k, base);
        } else {
            // Stufe: waagrechte Kante über die größere Breite.
            let r = a[1].max(b[1]) as f32 * k;
            p.line_segment([Pos2::new(cx - r, y(z0 + a[0])), Pos2::new(cx + r, y(z0 + a[0]))], Stroke::new(1.0, EDGE));
        }
    }
    if let (Some(f), Some(l)) = (prof.first(), prof.last()) {
        let st = Stroke::new(1.0, EDGE);
        p.line_segment([Pos2::new(cx - f[1] as f32 * k, y(z0)), Pos2::new(cx + f[1] as f32 * k, y(z0))], st);
        p.line_segment([Pos2::new(cx - l[1] as f32 * k, y(z0 + l[0])), Pos2::new(cx + l[1] as f32 * k, y(z0 + l[0]))], st);
    }
    // Sechskant der Spannmutter: zwei Flächenkanten (Blick auf eine Fläche).
    if h.nut_wrench > 0.0 && h.hex_length > 0.0 {
        let x = (h.nut_wrench / (2.0 * 3f64.sqrt())) as f32 * k;
        let st = Stroke::new(1.0, Color32::from_rgba_unmultiplied(EDGE.r(), EDGE.g(), EDGE.b(), 160));
        for sx in [-x, x] {
            p.line_segment([Pos2::new(cx + sx, y(z0 + 0.8)), Pos2::new(cx + sx, y(z0 + h.hex_length))], st);
        }
    }
}

/// Höhe der Spitzenform (Bohrerspitze, Kugel, Eckradius) über der Spitze.
fn tip_height(tl: &cam::Tool) -> f64 {
    let r = tl.diameter / 2.0;
    match tl.kind {
        cam::ToolKind::BallEndMill | cam::ToolKind::BullNoseEndMill => tl.corner_radius.clamp(0.0, r),
        cam::ToolKind::Engraver => tl.cone().map_or(0.0, |c| c.height(r)).min(tl.flute_length),
        _ if tl.kind.drills() && tl.tip_angle > 1.0 && tl.tip_angle < 179.0 => (r / (tl.tip_angle.to_radians() / 2.0).tan()).min(tl.flute_length),
        _ => 0.0,
    }
}

/// Das Werkzeug (ohne Halter): Schneide mit Wendel, Hals, Schaft bis zur Gesamtlänge.
fn draw_cutter(p: &egui::Painter, cx: f32, y: &dyn Fn(f64) -> f32, k: f32, tl: &cam::Tool, top: f64) {
    let r = tl.diameter / 2.0;
    let w = |v: f64| v as f32 * k;
    let fl = tl.flute_length;
    let sh = tl.shoulder().min(top);
    let shank_r = tl.shank_diameter / 2.0;
    // Schaft und Hals.
    frustum(p, cx, y(sh), w(shank_r), y(top), w(shank_r), SHANK);
    if sh > fl + 1e-6 {
        let neck = (r.min(shank_r) * 0.9).max(0.1);
        frustum(p, cx, y(fl), w(neck), y(sh), w(neck), SHANK);
        if shank_r > neck {
            frustum(p, cx, y(sh), w(neck), y(sh + (shank_r - neck).min(2.0)), w(shank_r), SHANK);
        }
    } else if (shank_r - r).abs() > 1e-6 {
        p.line_segment([Pos2::new(cx - w(shank_r.max(r)), y(fl)), Pos2::new(cx + w(shank_r.max(r)), y(fl))], Stroke::new(1.0, EDGE));
    }
    // Schneide: Körper schattiert, Spitzenform, Wendel.
    let th = tip_height(tl);
    frustum(p, cx, y(th), w(r), y(fl), w(r), CARBIDE);
    let mut pts = vec![Pos2::new(cx - w(r), y(th)), Pos2::new(cx + w(r), y(th))];
    match tl.kind {
        cam::ToolKind::BallEndMill | cam::ToolKind::BullNoseEndMill => {
            let cr = tl.corner_radius.clamp(0.0, r);
            for i in 0..=10 {
                let a = std::f64::consts::FRAC_PI_2 * i as f64 / 10.0;
                pts.push(Pos2::new(cx + w(r - cr + cr * a.cos()), y(cr - cr * a.sin())));
            }
            for i in 0..=10 {
                let a = std::f64::consts::FRAC_PI_2 * (10 - i) as f64 / 10.0;
                pts.push(Pos2::new(cx - w(r - cr + cr * a.cos()), y(cr - cr * a.sin())));
            }
        }
        cam::ToolKind::Engraver => {
            // Kegel bis zur flachen oder runden Spitze (von rechts oben nach links oben).
            if let Some(c) = tl.cone() {
                let n = 12;
                let h = |i: i32| c.ball * f64::from(i.abs()) / f64::from(n);
                for i in (0..=n).chain(-n..=-1) {
                    let z = if i >= 0 { h(n - i) } else { h(-n - i) };
                    pts.push(Pos2::new(cx + w(c.radius_at(z)) * if i >= 0 { 1.0 } else { -1.0 }, y(z)));
                }
            }
        }
        _ if th > 0.0 => pts.push(Pos2::new(cx, y(0.0))),
        _ => {}
    }
    if pts.len() > 2 {
        p.add(egui::Shape::convex_polygon(pts, shade(CARBIDE, -0.2), Stroke::new(1.0, EDGE)));
    } else {
        p.line_segment([pts[0], pts[1]], Stroke::new(1.0, EDGE));
    }
    // Schneidenwendel (30°): sichtbare Kanten x = r·sin(a), a = φ + 2π z / Steigung.
    if !matches!(tl.kind, cam::ToolKind::Countersink | cam::ToolKind::ChamferMill | cam::ToolKind::FaceMill | cam::ToolKind::Engraver) && fl > th {
        let lead = std::f64::consts::PI * tl.diameter / 30f64.to_radians().tan();
        let n = tl.flutes.clamp(1, 8);
        let st = Stroke::new(1.2, Color32::from_rgb(55, 60, 72));
        for f in 0..n {
            let phi = std::f64::consts::TAU * f as f64 / n as f64;
            let mut last: Option<Pos2> = None;
            let steps = 60;
            for i in 0..=steps {
                let z = th + (fl - th) * i as f64 / steps as f64;
                let a = phi + std::f64::consts::TAU * z / lead;
                if a.cos() > 0.05 {
                    let q = Pos2::new(cx + w(r * a.sin() * 0.97), y(z));
                    if let Some(l) = last {
                        p.line_segment([l, q], st);
                    }
                    last = Some(q);
                } else {
                    last = None;
                }
            }
        }
    }
}

fn arrow(p: &egui::Painter, tip: Pos2, dir: egui::Vec2) {
    let d = dir.normalized() * 6.0;
    let n = egui::vec2(-d.y, d.x) * 0.45;
    p.add(egui::Shape::convex_polygon(vec![tip, tip - d + n, tip - d - n], DIM, Stroke::NONE));
}

/// Waagrechte Maßlinie zwischen `x0` und `x1` auf Höhe `yy`, mit Hilfslinien bis `ref_y`.
fn hdim(p: &egui::Painter, x0: f32, x1: f32, yy: f32, ref_y: f32, text: &str) {
    let st = Stroke::new(1.0, DIM);
    for x in [x0, x1] {
        p.line_segment([Pos2::new(x, ref_y), Pos2::new(x, yy)], Stroke::new(0.6, DIM));
    }
    p.line_segment([Pos2::new(x0, yy), Pos2::new(x1, yy)], st);
    arrow(p, Pos2::new(x0, yy), egui::vec2(-1.0, 0.0));
    arrow(p, Pos2::new(x1, yy), egui::vec2(1.0, 0.0));
    p.text(Pos2::new((x0 + x1) / 2.0, yy + 3.0), egui::Align2::CENTER_TOP, text, egui::FontId::proportional(11.0), DIM);
}

/// Senkrechte Maßlinie bei `xx` zwischen `y0` und `y1`, Hilfslinien ab `ref_x`.
fn vdim(p: &egui::Painter, xx: f32, y0: f32, y1: f32, ref_x: f32, text: &str) {
    for yy in [y0, y1] {
        p.line_segment([Pos2::new(ref_x, yy), Pos2::new(xx + 3.0, yy)], Stroke::new(0.6, DIM));
    }
    p.line_segment([Pos2::new(xx, y0), Pos2::new(xx, y1)], Stroke::new(1.0, DIM));
    arrow(p, Pos2::new(xx, y0), egui::vec2(0.0, 1.0));
    arrow(p, Pos2::new(xx, y1), egui::vec2(0.0, -1.0));
    p.text(Pos2::new(xx + 4.0, (y0 + y1) / 2.0), egui::Align2::LEFT_CENTER, text, egui::FontId::proportional(11.0), DIM);
}

/// Mitte im Dialog: das ganze Werkzeug, der Halter blass dahinter, und die Maßlinie des
/// angeklickten Felds (wie Fusion).
fn draw_tool_dims(p: &egui::Painter, rect: Rect, tl: &cam::Tool, dim: Dim) {
    p.rect_filled(rect, 4.0, Color32::from_gray(246));
    let shape = tl.holder_shape.as_ref().filter(|h| !h.segments.is_empty());
    let hold = shape.map_or(0.0, |h| h.gauge_length());
    let top = tl.overall().max(tl.stickout + hold.min(12.0));
    // Groß wie bei Fusion: das Werkzeug füllt das Bild, der Halter dahinter darf angeschnitten sein.
    let wide = tl.diameter.max(tl.shank_diameter).max(4.0) * 1.6;
    let k = ((rect.height() - 40.0) as f64 / top).min((rect.width() - 64.0) as f64 / wide) as f32;
    let cx = rect.left() + (rect.width() - 54.0) / 2.0;
    let tip_y = rect.bottom() - 26.0;
    let y = |z: f64| tip_y - z as f32 * k;
    let w = |v: f64| v as f32 * k;
    let clip = p.with_clip_rect(rect.shrink(1.0));
    draw_cutter(&clip, cx, &y, k, tl, tl.overall());
    if let Some(h) = shape {
        // Halter blass über dem Schaft (der Schaft steckt darin).
        draw_profile(&clip, cx, &y, k, h, tl.stickout, 110);
    }
    let right = cx + w(tl.diameter.max(tl.shank_diameter) / 2.0) + 10.0;
    let r = tl.diameter / 2.0;
    match dim {
        Dim::Diameter => hdim(p, cx - w(r), cx + w(r), tip_y + 8.0, tip_y, &format!("Ø{}", t(tl.diameter))),
        Dim::Corner => {
            let cr = tl.corner_radius.clamp(0.0, r);
            hdim(p, cx + w(r - cr), cx + w(r), tip_y + 8.0, y(cr), &format!("R{}", t(cr)));
        }
        Dim::Tip => {
            let (half, text) = if tl.corner_radius > 0.0 { (tl.corner_radius, format!("R{}", t(tl.corner_radius))) } else { (tl.tip_width / 2.0, t(tl.tip_width)) };
            // Zu schmal für Pfeile: Pfeile von außen.
            hdim(p, cx - w(half).max(1.0), cx + w(half).max(1.0), tip_y + 8.0, tip_y, &text);
        }
        Dim::Angle => {
            let th = tip_height(tl);
            let engraver = tl.cone().filter(|_| tl.kind == cam::ToolKind::Engraver);
            let low = engraver.map_or(0.0, |c| c.radius_at(0.0));
            p.line_segment([Pos2::new(cx - w(low), tip_y), Pos2::new(cx - w(r), y(th))], Stroke::new(1.5, DIM));
            p.line_segment([Pos2::new(cx + w(low), tip_y), Pos2::new(cx + w(r), y(th))], Stroke::new(1.5, DIM));
            // 27: beim Gravierstichel ausdrücklich beide Seiten: Händler nennen mal den ganzen, mal
            // den halben Winkel.
            let text = if engraver.is_some() { format!("{}° gesamt\n= 2 × {}°", t(tl.tip_angle), t(tl.tip_angle / 2.0)) } else { format!("{}°", t(tl.tip_angle)) };
            if engraver.is_some() {
                hdim(p, cx - w(r), cx + w(r), y(th), y(th), "");
                // Neben der Schneide, nicht auf dem Schaft: dort war die Schrift kaum zu lesen.
                p.text(Pos2::new(cx + w(r) + 8.0, y(th)), egui::Align2::LEFT_CENTER, text, egui::FontId::proportional(11.0), DIM);
            } else {
                p.text(Pos2::new(cx, y(th) + 2.0), egui::Align2::CENTER_TOP, text, egui::FontId::proportional(11.0), DIM);
            }
        }
        Dim::Shank => {
            let zz = (tl.shoulder() + tl.stickout.min(tl.overall())) / 2.0;
            hdim(p, cx - w(tl.shank_diameter / 2.0), cx + w(tl.shank_diameter / 2.0), y(zz), y(zz), &format!("Ø{}", t(tl.shank_diameter)));
        }
        Dim::Overall => vdim(p, right, tip_y, y(tl.overall()), cx, &format!("{}{}", if tl.overall_estimated() { "≈" } else { "" }, t(tl.overall()))),
        Dim::Stickout => vdim(p, right, tip_y, y(tl.stickout), cx, &t(tl.stickout)),
        Dim::Shoulder => vdim(p, right, tip_y, y(tl.shoulder()), cx, &t(tl.shoulder())),
        Dim::Flute => vdim(p, right, tip_y, y(tl.flute_length), cx, &t(tl.flute_length)),
        Dim::Gauge => {
            if let Some(h) = shape {
                let g = tl.stickout + h.gauge_length();
                vdim(p, right, tip_y, y(g.min(top + 2.0)), cx, &t(g));
            }
        }
    }
}

/// Rechts im Dialog: das Werkzeug im Halter, maßstäblich mit Raster, Plananlage oben (wie
/// Fusion). Ändert sich live mit den Feldern.
fn draw_assembly(p: &egui::Painter, rect: Rect, tl: &cam::Tool) {
    p.rect_filled(rect, 4.0, Color32::from_gray(250));
    let shape = tl.holder_shape.as_ref().filter(|h| !h.segments.is_empty());
    let hold = shape.map_or(30.0, |h| h.gauge_length());
    let total = tl.stickout + hold;
    let wide = shape.map_or((2.0 * cam::stocksim::holder_radius(&tl.holder)).max(tl.diameter), |h| h.max_diameter());
    let k = ((rect.height() - 34.0) as f64 / total).min((rect.width() - 24.0) as f64 / wide) as f32;
    let cx = rect.center().x;
    let gauge_y = rect.top() + 14.0;
    let tip_y = gauge_y + total as f32 * k;
    let y = |z: f64| tip_y - z as f32 * k;
    // Raster 5 mm (bei kleinem Maßstab 10 mm), am Werkzeug ausgerichtet.
    let step = if k * 5.0 >= 7.0 { 5.0 } else { 10.0 };
    let grid = Stroke::new(0.5, Color32::from_gray(222));
    let mut gx = 0.0;
    while cx + gx as f32 * k <= rect.right() {
        for sx in [-1.0f32, 1.0] {
            let x = cx + sx * gx as f32 * k;
            if x >= rect.left() {
                p.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], grid);
            }
        }
        gx += step;
    }
    let mut gz = 0.0;
    while y(gz) >= rect.top() {
        if y(gz) <= rect.bottom() {
            p.line_segment([Pos2::new(rect.left(), y(gz)), Pos2::new(rect.right(), y(gz))], grid);
        }
        gz += step;
    }
    let clip = p.with_clip_rect(rect);
    draw_cutter(&clip, cx, &y, k, tl, tl.overall().min(total));
    match shape {
        Some(h) => draw_profile(&clip, cx, &y, k, h, tl.stickout, 255),
        None => {
            let nut = cam::stocksim::holder_radius(&tl.holder) as f32 * k;
            frustum(&clip, cx, y(tl.stickout), nut, y(total), nut, STEEL);
        }
    }
    // Plananlage (Bezugsfläche der Spindel) und Spitze.
    p.line_segment([Pos2::new(rect.left() + 2.0, gauge_y), Pos2::new(rect.right() - 2.0, gauge_y)], Stroke::new(2.0, Color32::from_gray(30)));
    p.circle_filled(Pos2::new(cx, tip_y), 2.5, Color32::from_gray(20));
    let font = egui::FontId::proportional(10.0);
    p.text(Pos2::new(rect.right() - 4.0, rect.bottom() - 3.0), egui::Align2::RIGHT_BOTTOM, format!("Raster {} mm", step), font.clone(), Color32::from_gray(90));
    if let Some(h) = shape {
        p.text(Pos2::new(rect.left() + 4.0, rect.bottom() - 3.0), egui::Align2::LEFT_BOTTOM, format!("Messlänge {}", t(h.gauge_length() + tl.stickout)), font, Color32::from_gray(70));
    }
}

/// Kleines Bild in der Bibliothek (rechts): wie das Bild im Dialog.
fn draw_tool(p: &egui::Painter, rect: Rect, tl: &cam::Tool) {
    draw_assembly(p, rect, tl);
}

fn edit_window(ctx: &egui::Context, app: &SolveApp, top: f32, v: &mut ToolLibraryView, actions: &mut Vec<ToolAction>) {
    let Some(e) = v.edit.as_mut() else { return };
    let title = if e.old.is_some() { "WERKZEUG BEARBEITEN" } else { "NEUES WERKZEUG" };
    let mut done = None;
    let (closed, action) = ui_kit::Window::new(egui::Id::unique("solidjak_tool_edit"), "cam_tool_library", title)
        // 30: so breit wie der Inhalt (Felder und zwei Bilder), sonst sitzt das × nicht am Rand.
        .cards(if e.tab == EditTab::Cutter { 2.85 } else { 2.0 })
        .anchor(egui::Align2::CENTER_TOP, vec2(0.0, top))
        .max_body_height(crate::manufacture_panel::room_below(ctx, top))
        .fields()
        .actions("OK", "Abbrechen", None)
        .show(ctx, true, |ui| {
            ui.horizontal(|ui| {
                for (tab, label) in [(EditTab::General, "Allgemein"), (EditTab::Cutter, "Werkzeug"), (EditTab::Holder, "Halter"), (EditTab::Cutting, "Schnittdaten")] {
                    if ui.selectable_label(e.tab == tab, label).clicked() {
                        e.tab = tab;
                    }
                }
            });
            ui.separator();
            if let Some(err) = &e.error {
                ui_kit::text(ui, err, ui_kit::Text::Error("cam_tool_err"));
            }
            let field = |ui: &mut egui::Ui, label: &str, value: &mut String, unit: &str| {
                ui_kit::row(ui, label, |ui| {
                    // Text ohne Einheit (Beschreibung, Hersteller) bekommt die ganze Breite.
                    let w = if unit.is_empty() && matches!(label, "Beschreibung" | "Hersteller") { ui.available_width() } else { 90.0 };
                    ui.add(egui::TextEdit::singleline(value).desired_width(w));
                    if !unit.is_empty() {
                        ui.weak(unit);
                    }
                });
            };
            match e.tab {
                EditTab::General => {
                    field(ui, "Nummer (T)", &mut e.number, "");
                    field(ui, "Beschreibung", &mut e.description, "");
                    field(ui, "Hersteller", &mut e.vendor, "");
                    field(ui, "Längenkorrektur (H)", &mut e.length_offset, "");
                    field(ui, "Radiuskorrektur (D)", &mut e.diameter_offset, "");
                    ui_kit::choice_row(ui, "Kühlmittel", "cam_tool_coolant", &mut e.coolant, &COOLANTS);
                }
                EditTab::Cutter => {
                    // Wie Fusion: links die Felder, daneben das Werkzeug mit der Maßlinie des
                    // angeklickten Felds und das Werkzeug im Halter (maßstäblich, live).
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(330.0);
                            let labels: Vec<&str> = KINDS.iter().map(|(_, l)| *l).collect();
                            let was = e.kind;
                            ui_kit::choice_row(ui, "Typ", "cam_tool_kind", &mut e.kind, &labels);
                            if e.kind != was {
                                e.kind_changed(was);
                            }
                            ui_kit::choice_row(ui, "Material", "cam_tool_material", &mut e.material, &MATERIALS);
                            let kind = KINDS[e.kind.min(KINDS.len() - 1)].0;
                            let est = e.preview_tool();
                            let hints = [(Dim::Overall, format!("≈{}", t(est.overall()))), (Dim::Shoulder, format!("= {}", t(est.flute_length))), (Dim::Flute, format!("= {}", t(est.flute_length)))];
                            let dim_field = |ui: &mut egui::Ui, label: &str, value: &mut String, unit: &str, d: Dim, dim: &mut Dim| {
                                let hint = hints.iter().find(|h| h.0 == d).map(|h| h.1.clone()).unwrap_or_default();
                                let r = ui_kit::row(ui, label, |ui| {
                                    let r = ui.add(egui::TextEdit::singleline(value).desired_width(90.0).hint_text(hint));
                                    ui.weak(unit);
                                    r
                                });
                                if r.has_focus() || r.gained_focus() || r.clicked() {
                                    *dim = d;
                                }
                            };
                            field(ui, "Anzahl Schneiden", &mut e.flutes, "");
                            ui.add_space(4.0);
                            ui.strong("Geometrie");
                            dim_field(ui, "Durchmesser", &mut e.diameter, "mm", Dim::Diameter, &mut e.dim);
                            if kind == cam::ToolKind::BullNoseEndMill {
                                dim_field(ui, "Eckradius", &mut e.corner, "mm", Dim::Corner, &mut e.dim);
                            }
                            if kind.drills() {
                                dim_field(ui, "Spitzenwinkel", &mut e.tip_angle, "°", Dim::Angle, &mut e.dim);
                            }
                            if kind == cam::ToolKind::Engraver {
                                ui_kit::choice_row(ui, "Winkelangabe", "cam_tool_angle_kind", &mut e.half_angle, &ANGLES);
                                dim_field(ui, "Winkel", &mut e.tip_angle, "°", Dim::Angle, &mut e.dim);
                                ui_kit::choice_row(ui, "Form der Spitze", "cam_tool_tip_kind", &mut e.ball_tip, &TIPS);
                                dim_field(ui, if e.ball_tip == 1 { "Radius der Spitze" } else { "Breite der Spitze" }, &mut e.tip, "mm", Dim::Tip, &mut e.dim);
                            }
                            dim_field(ui, "Schaftdurchmesser", &mut e.shank, "mm", Dim::Shank, &mut e.dim);
                            dim_field(ui, "Gesamtlänge", &mut e.overall, "mm", Dim::Overall, &mut e.dim);
                            dim_field(ui, "Länge unter Halter", &mut e.stickout, "mm", Dim::Stickout, &mut e.dim);
                            dim_field(ui, "Schulterlänge", &mut e.shoulder, "mm", Dim::Shoulder, &mut e.dim);
                            dim_field(ui, "Schneidenlänge", &mut e.flute_length, "mm", Dim::Flute, &mut e.dim);
                            ui.add_space(4.0);
                            ui.strong("Werkzeugbaugruppe");
                            let preview = e.preview_tool();
                            let gauge = preview.holder_shape.as_ref().filter(|h| !h.segments.is_empty()).map(|h| h.gauge_length());
                            let r = ui_kit::row(ui, "Messlänge", |ui| match gauge {
                                Some(g) => ui.label(format!("{} mm", t(g + preview.stickout))),
                                None => ui.weak("– (Halter ohne Form)"),
                            });
                            if r.hovered() {
                                e.dim = Dim::Gauge;
                            }
                            let hint = match e.dim {
                                Dim::Diameter if kind == cam::ToolKind::Engraver => "Größter Durchmesser des Kegels, meistens gleich dem Schaft.",
                                Dim::Diameter => "Durchmesser der Schneide.",
                                Dim::Corner => "Radius an der Ecke der Schneide.",
                                Dim::Tip => "Ganz unten an der Spitze gemessen. Steht meist auf der Packung (z. B. 0,1 oder 0,2 mm).",
                                Dim::Angle if kind == cam::ToolKind::Engraver => "Händler nennen mal den ganzen Winkel, mal nur eine Seite. Vergleiche mit dem Bild: 60° gesamt sind 30° je Seite.",
                                Dim::Angle => "Spitzenwinkel des Bohrers oder Senkers.",
                                Dim::Shank => "Durchmesser des Schafts – damit wird das Werkzeug gespannt.",
                                Dim::Overall => "Ganze Länge des Werkzeugs, auch der Teil im Halter. Leer: geschätzt.",
                                Dim::Stickout => "Von der Spitze bis zur Unterkante des Halters (Spannmutter).",
                                Dim::Shoulder => "Von der Spitze bis dahin, wo der volle Schaft beginnt. Leer: wie Schneidenlänge.",
                                Dim::Flute => "Von der Spitze bis zum Ende der Schneiden.",
                                Dim::Gauge => "Von der Plananlage am Flansch bis zur Spitze: Halter-Auskragung + Länge unter Halter.",
                            };
                            ui_kit::text(ui, hint, ui_kit::Text::Hint("cam_tool_dim_hint"));
                            // 27: was dabei herauskommt.
                            if let Some(c) = preview.cone().filter(|_| preview.kind == cam::ToolKind::Engraver) {
                                let widths = [0.1, 0.2, 0.5].map(|d| format!("{} mm tief = {:.2} mm", t(d), 2.0 * c.radius_at(d)).replace('.', ","));
                                ui_kit::text(ui, &format!("Breite der Linie: {}", widths.join(" · ")), ui_kit::Text::Note("cam_tool_line_width"));
                            }
                        });
                        let tl = e.preview_tool();
                        let (rect, _) = ui.allocate_exact_size(vec2(170.0, 330.0), egui::Sense::hover());
                        draw_tool_dims(ui.painter(), rect, &tl, e.dim);
                        let (rect, _) = ui.allocate_exact_size(vec2(200.0, 330.0), egui::Sense::hover());
                        draw_assembly(ui.painter(), rect, &tl);
                    });
                }
                EditTab::Holder => {
                    // Stufe B: Halter aus der Bibliothek (Form wird ins Werkzeug kopiert) oder
                    // nur eine Bezeichnung.
                    let lib_holders: Vec<cam::Holder> = app.session.cam.as_ref().map(|st| st.tools.holders.clone()).unwrap_or_default();
                    let mut names: Vec<String> = lib_holders.iter().map(|h| h.name.clone()).collect();
                    let own = e.tool.holder_shape.clone().filter(|h| !lib_holders.iter().any(|l| l.name.eq_ignore_ascii_case(&h.name)));
                    if let Some(h) = &own {
                        names.push(format!("{} (nur am Werkzeug)", h.name));
                    }
                    names.push(HOLDER_NAME_ONLY.to_string());
                    let mut pick = match &e.tool.holder_shape {
                        Some(h) => lib_holders.iter().position(|l| l.name.eq_ignore_ascii_case(&h.name)).unwrap_or(lib_holders.len()),
                        None => names.len() - 1,
                    };
                    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
                    let before = pick;
                    ui_kit::choice_row(ui, "Halter", "cam_tool_holder", &mut pick, &refs);
                    if pick != before {
                        if let Some(h) = lib_holders.get(pick) {
                            e.tool.holder_shape = Some(h.clone());
                            e.holder_other = h.name.clone();
                        } else if pick + 1 == names.len() {
                            e.tool.holder_shape = None;
                        } else {
                            e.tool.holder_shape = own.clone();
                        }
                    }
                    match e.tool.holder_shape.clone() {
                        Some(h) => {
                            let (rect, _) = ui.allocate_exact_size(vec2(220.0, 190.0), egui::Sense::hover());
                            draw_holder(ui.painter(), rect, &h);
                            ui_kit::text(
                                ui,
                                &format!("Auskragung {} mm, größter Ø {} mm. Die Simulation prüft alle Abschnitte mit {} mm Aufmaß gegen Rohteil und Spannmittel.", t(h.gauge_length()), t(h.max_diameter()), t(h.clearance)),
                                ui_kit::Text::Hint("cam_tool_holder_hint"),
                            );
                            if h.max_clamp > 0.0
                                && let Ok(shank) = num(&e.shank, "")
                                && shank > h.max_clamp + 1e-9
                            {
                                ui_kit::text(ui, &format!("Schaft Ø{} passt nicht in diesen Halter (spannt bis Ø{}).", t(shank), t(h.max_clamp)), ui_kit::Text::Error("cam_tool_holder_clamp"));
                            }
                        }
                        None => {
                            field(ui, "Bezeichnung", &mut e.holder_other, "");
                            ui_kit::text(
                                ui,
                                &format!("Ohne Form schätzt die Simulation nur die Spannmutter: Ø{} mm, 60 mm lang (nach der ER-Größe im Namen). Genauer: Halter aus der Bibliothek wählen.", t(2.0 * cam::stocksim::holder_radius(&e.holder_other))),
                                ui_kit::Text::Note("cam_tool_holder_hint"),
                            );
                        }
                    }
                }
                EditTab::Cutting => {
                    let mut names = vec!["Werkzeug".to_string()];
                    names.extend(e.tool.presets.iter().map(|p| p.name.clone()));
                    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
                    let before = e.preset;
                    ui_kit::choice_row(ui, "Vorlage", "cam_tool_preset", &mut e.preset, &refs);
                    if e.preset != before {
                        let now = e.preset;
                        e.preset = before;
                        match e.store_cutting() {
                            Ok(()) => {
                                e.preset = now;
                                e.load_cutting();
                                e.error = None;
                            }
                            Err(err) => e.error = Some(err),
                        }
                    }
                    field(ui, "Spindeldrehzahl", &mut e.rpm, "U/min");
                    field(ui, "Schnittvorschub", &mut e.feed, "mm/min");
                    field(ui, "Eintauchvorschub", &mut e.plunge, "mm/min");
                    field(ui, "Maximale Zustellung (Z)", &mut e.stepdown, "mm");
                    field(ui, "Seitliche Zustellung", &mut e.stepover, "% vom Ø");
                    // Schnittgeschwindigkeit und Vorschub pro Zahn zur Kontrolle.
                    if let (Ok(n), Ok(f), Ok(d), Ok(z)) = (num(&e.rpm, ""), num(&e.feed, ""), num(&e.diameter, ""), e.flutes.trim().parse::<f64>().map_err(|_| ())) {
                        let vc = std::f64::consts::PI * d * n / 1000.0;
                        let fz = if n > 0.0 && z > 0.0 { f / (n * z) } else { 0.0 };
                        ui_kit::text(ui, &format!("= Schnittgeschwindigkeit {} m/min, Vorschub pro Zahn {} mm", t(vc.round()), t((fz * 1000.0).round() / 1000.0)), ui_kit::Text::Hint("cam_tool_vc"));
                    }
                    if let Some(st) = app.session.cam.as_ref()
                        && num(&e.rpm, "").is_ok_and(|n| n > st.program.machine.max_rpm)
                    {
                        ui_kit::text(ui, &format!("Höher als die Maschine kann ({} U/min) – wird beim Rechnen begrenzt.", t(st.program.machine.max_rpm)), ui_kit::Text::Note("cam_tool_rpm_max"));
                    }
                }
            }
        });
    if action == ui_kit::Action::Ok {
        match e.build() {
            Ok(tool) => match serde_json::to_value(&tool) {
                Ok(json) => {
                    let mut p = json!({"put": json});
                    if let Some(old) = e.old.filter(|o| *o != tool.number) {
                        p["remove"] = json!(old);
                    }
                    actions.push(ToolAction::Run(p));
                    done = Some(tool.number);
                }
                Err(err) => e.error = Some(format!("Werkzeug nicht speicherbar: {err}")),
            },
            Err(err) => e.error = Some(err),
        }
    }
    if let Some(n) = done {
        v.edit = None;
        v.selected = Some(n);
    } else if closed || action == ui_kit::Action::Cancel {
        v.edit = None;
    }
}

// ---------------------------------------------------------------------------------------------
// Stufe B: Halterbibliothek
// ---------------------------------------------------------------------------------------------

/// Leiste oben auf der Seite „Halter“: Neuer Halter, Bearbeiten, Kopieren, Löschen.
fn holder_bar(ui: &mut egui::Ui, lib: &cam::ToolLibrary, v: &mut ToolLibraryView, actions: &mut Vec<ToolAction>) {
    let sel = v.holder_selected.as_deref().and_then(|n| lib.holder(n)).cloned();
    ui.horizontal_wrapped(|ui| {
        if ui.button("+ Neuer Halter").clicked() {
            let mut h = sel.clone().or_else(|| lib.holders.first().cloned()).unwrap_or_else(cam::Holder::jak_bt30_er20_70);
            h.name = free_holder_name(lib, "Neuer Halter");
            h.description = String::new();
            v.holder_edit = Some(HolderEdit::new(&h, None));
        }
        if ui.add_enabled(sel.is_some(), egui::Button::new("✏ Bearbeiten")).clicked()
            && let Some(h) = &sel
        {
            v.holder_edit = Some(HolderEdit::new(h, Some(h.name.clone())));
        }
        if ui.add_enabled(sel.is_some(), egui::Button::new("Kopieren")).clicked()
            && let Some(h) = &sel
        {
            let mut c = h.clone();
            c.name = free_holder_name(lib, &format!("{} (Kopie)", h.name));
            v.holder_edit = Some(HolderEdit::new(&c, None));
        }
        if ui.add_enabled(sel.is_some(), egui::Button::new("Löschen")).clicked() {
            v.confirm_delete_holder = v.holder_selected.clone();
        }
    });
    if let Some(n) = v.confirm_delete_holder.clone() {
        ui.horizontal(|ui| {
            ui.colored_label(Color32::from_rgb(220, 60, 60), format!("Halter „{n}“ aus der Bibliothek löschen? Werkzeuge behalten ihre Kopie."));
            if ui.button("Ja, löschen").clicked() {
                actions.push(ToolAction::Run(json!({"remove_holder": n})));
                v.confirm_delete_holder = None;
                v.holder_selected = None;
            }
            if ui.button("Nein").clicked() {
                v.confirm_delete_holder = None;
            }
        });
    }
}

fn free_holder_name(lib: &cam::ToolLibrary, base: &str) -> String {
    if lib.holder(base).is_none() {
        return base.to_string();
    }
    (2..1000).map(|i| format!("{base} {i}")).find(|n| lib.holder(n).is_none()).unwrap_or_else(|| format!("{base} 1000"))
}

/// Mitte und rechts auf der Seite „Halter“: Liste und der gewählte Halter mit Bild.
fn holder_page(ui: &mut egui::Ui, lib: &cam::ToolLibrary, v: &mut ToolLibraryView, actions: &mut Vec<ToolAction>) {
    if v.holder_selected.as_deref().is_none_or(|n| lib.holder(n).is_none()) {
        v.holder_selected = lib.holders.first().map(|h| h.name.clone());
    }
    ui.vertical(|ui| {
        ui.set_width(470.0);
        egui::ScrollArea::vertical().max_height(600.0).auto_shrink([false, true]).show(ui, |ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            egui::Grid::new("cam_holder_grid").striped(true).num_columns(5).spacing(vec2(10.0, 4.0)).show(ui, |ui| {
                for h in ["Name", "Auskragung", "Max. Ø", "Spann-Ø", "Werkzeuge"] {
                    ui.strong(h);
                }
                ui.end_row();
                for h in &lib.holders {
                    let picked = v.holder_selected.as_deref() == Some(h.name.as_str());
                    let r = ui.selectable_label(picked, &h.name);
                    if r.clicked() {
                        v.holder_selected = Some(h.name.clone());
                    }
                    if r.double_clicked() {
                        v.holder_edit = Some(HolderEdit::new(h, Some(h.name.clone())));
                    }
                    ui.label(format!("{} mm", t(h.gauge_length())));
                    ui.label(t(h.max_diameter()));
                    ui.label(if h.max_clamp > 0.0 { format!("bis {}", t(h.max_clamp)) } else { "–".into() });
                    ui.label(lib.tools.iter().filter(|tl| tl.holder.trim().eq_ignore_ascii_case(h.name.trim())).count().to_string());
                    ui.end_row();
                }
            });
            if lib.holders.is_empty() {
                ui.weak("Noch kein Halter – oben „+ Neuer Halter“.");
            }
        });
    });
    ui.separator();
    ui.vertical(|ui| {
        ui.set_width(250.0);
        let Some(h) = v.holder_selected.as_deref().and_then(|n| lib.holder(n)) else {
            ui.weak("Kein Halter gewählt");
            return;
        };
        ui.strong(&h.name);
        let (rect, _) = ui.allocate_exact_size(vec2(190.0, 230.0), egui::Sense::hover());
        draw_holder(ui.painter(), rect, h);
        if !h.description.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(&h.description).weak()).wrap());
        }
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        egui::Grid::new("cam_holder_info").num_columns(2).min_col_width(100.0).show(ui, |ui| {
            let mut row = |a: &str, b: String| {
                ui.weak(a);
                ui.label(b);
                ui.end_row();
            };
            if !h.interface.is_empty() || !h.collet.is_empty() {
                row("Aufnahme", format!("{} {}", h.interface, h.collet).trim().to_string());
            }
            row("Auskraglänge", format!("{} mm", t(h.gauge_length())));
            row("Größter Ø", format!("{} mm", t(h.max_diameter())));
            if h.max_clamp > 0.0 {
                row("Spann-Ø", format!("bis {} mm", t(h.max_clamp)));
            }
            if h.nut_wrench > 0.0 {
                row("Schlüsselweite", format!("{} mm", t(h.nut_wrench)));
            }
            if h.taper_length > 0.0 {
                row("Kegel", format!("{} mm", t(h.taper_length)));
            }
            if h.pull_stud_length > 0.0 {
                row("Anzugsbolzen", format!("{} mm", t(h.pull_stud_length)));
            }
            row("Aufmaß Kollision", format!("{} mm auf Ø", t(h.clearance)));
            if h.outline_estimated && h.outline.len() >= 2 {
                row("Feinform", "aus Foto geschätzt".into());
            }
        });
        if ui.button("Allen passenden Werkzeugen geben").on_hover_text("Jedes Werkzeug, dessen Schaft dieser Halter spannen kann, bekommt ihn.").clicked() {
            actions.push(ToolAction::Run(json!({"assign_holder": h.name})));
        }
    });
}

/// Der Halter von der Seite: Abschnitte von der Spannmutter (unten) bis zur Plananlage (oben,
/// gestrichelt), mit Ø je Abschnitt und der Auskraglänge.
fn draw_holder(p: &egui::Painter, rect: Rect, h: &cam::Holder) {
    p.rect_filled(rect, 4.0, Color32::from_gray(245));
    let total = h.gauge_length().max(1.0);
    let wide = h.max_diameter().max(1.0);
    let k = ((rect.height() - 30.0) as f64 / total).min((rect.width() - 80.0) as f64 / wide) as f32;
    let cx = rect.left() + 10.0 + (wide as f32 * k) / 2.0;
    let bottom = rect.bottom() - 16.0;
    let y = |z: f64| bottom - z as f32 * k;
    let font = egui::FontId::proportional(11.0);
    draw_profile(p, cx, &y, k, h, 0.0, 255);
    if h.outline_estimated && h.outline.len() >= 2 {
        p.text(Pos2::new(rect.left() + 4.0, rect.top() + 3.0), egui::Align2::LEFT_TOP, "Form geschätzt", font.clone(), Color32::from_gray(110));
    }
    let mut z = 0.0;
    for s in &h.segments {
        let d = if (s.lower_diameter - s.upper_diameter).abs() < 1e-9 { format!("Ø{}", t(s.lower_diameter)) } else { format!("Ø{}→{}", t(s.lower_diameter), t(s.upper_diameter)) };
        p.text(Pos2::new(cx + (wide as f32 * k) / 2.0 + 6.0, y(z + s.height / 2.0)), egui::Align2::LEFT_CENTER, d, font.clone(), Color32::from_gray(60));
        z += s.height;
    }
    // Plananlage (Bezug der Spindel).
    let top = y(total);
    let dash = Stroke::new(1.0, Color32::from_rgb(200, 90, 40));
    p.add(egui::Shape::dashed_line(&[Pos2::new(rect.left() + 4.0, top), Pos2::new(rect.right() - 4.0, top)], dash, 4.0, 3.0));
    p.text(Pos2::new(rect.right() - 4.0, top - 2.0), egui::Align2::RIGHT_BOTTOM, "Plananlage", font.clone(), Color32::from_rgb(200, 90, 40));
    p.text(Pos2::new(rect.right() - 4.0, rect.bottom() - 2.0), egui::Align2::RIGHT_BOTTOM, format!("Auskragung {}", t(total)), font, Color32::from_gray(60));
}

fn holder_edit_window(ctx: &egui::Context, top: f32, v: &mut ToolLibraryView, actions: &mut Vec<ToolAction>) {
    let Some(e) = v.holder_edit.as_mut() else { return };
    let title = if e.old.is_some() { "HALTER BEARBEITEN" } else { "NEUER HALTER" };
    let mut done = None;
    let (closed, action) = ui_kit::Window::new(egui::Id::unique("solidjak_holder_edit"), "cam_tool_library", title)
        .cards(2.0)
        .anchor(egui::Align2::CENTER_TOP, vec2(0.0, top))
        .max_body_height(crate::manufacture_panel::room_below(ctx, top))
        .fields()
        .actions("OK", "Abbrechen", None)
        .show(ctx, true, |ui| {
            if let Some(err) = &e.error {
                ui_kit::text(ui, err, ui_kit::Text::Error("cam_holder_err"));
            }
            let field = |ui: &mut egui::Ui, label: &str, value: &mut String, unit: &str| {
                ui_kit::row(ui, label, |ui| {
                    let w = if unit.is_empty() && matches!(label, "Name" | "Beschreibung" | "Hersteller") { ui.available_width() } else { 90.0 };
                    ui.add(egui::TextEdit::singleline(value).desired_width(w));
                    if !unit.is_empty() {
                        ui.weak(unit);
                    }
                });
            };
            field(ui, "Name", &mut e.name, "");
            field(ui, "Beschreibung", &mut e.description, "");
            field(ui, "Hersteller", &mut e.vendor, "");
            field(ui, "Aufnahme Spindel", &mut e.interface, "");
            field(ui, "Spannsystem", &mut e.collet, "");
            field(ui, "Spann-Ø max.", &mut e.max_clamp, "mm");
            field(ui, "Schlüsselweite Mutter", &mut e.wrench, "mm");
            field(ui, "Kegellänge", &mut e.taper, "mm");
            field(ui, "Anzugsbolzen", &mut e.stud, "mm");
            field(ui, "Aufmaß Kollision (auf Ø)", &mut e.clearance, "mm");
            ui.separator();
            ui.strong("Abschnitte (von der Spannmutter nach oben bis zur Plananlage)");
            let mut remove = None;
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            egui::Grid::new("cam_holder_segments").num_columns(5).spacing(vec2(8.0, 4.0)).min_col_width(20.0).show(ui, |ui| {
                for h in ["", "Höhe", "Ø unten", "Ø oben", ""] {
                    ui.weak(h);
                }
                ui.end_row();
                for (i, seg) in e.segments.iter_mut().enumerate() {
                    ui.label(format!("{}", i + 1));
                    for f in seg.iter_mut() {
                        ui.add_sized([78.0, 22.0], egui::TextEdit::singleline(f));
                    }
                    if ui.small_button("×").clicked() {
                        remove = Some(i);
                    }
                    ui.end_row();
                }
            });
            if let Some(i) = remove {
                e.segments.remove(i);
            }
            if e.segments.len() < cam::holder::MAX_SEGMENTS && ui.button("+ Abschnitt").clicked() {
                let last = e.segments.last().cloned().unwrap_or_else(|| ["20".into(), "40".into(), "40".into()]);
                e.segments.push([last[0].clone(), last[2].clone(), last[2].clone()]);
            }
            match e.build() {
                Ok(h) => {
                    let (rect, _) = ui.allocate_exact_size(vec2(220.0, 200.0), egui::Sense::hover());
                    draw_holder(ui.painter(), rect, &h);
                }
                Err(err) => {
                    ui.weak(format!("Vorschau: {err}"));
                }
            }
            ui_kit::text(
                ui,
                "Die Simulation prüft jeden Abschnitt mit seinem größten Ø gegen Rohteil und Spannmittel. Kegel und Anzugsbolzen stecken in der Spindel – sie sind nur Angaben für den späteren Werkzeugwechsler.",
                ui_kit::Text::Hint("cam_holder_hint"),
            );
        });
    if action == ui_kit::Action::Ok {
        match e.build() {
            Ok(h) => match serde_json::to_value(&h) {
                Ok(json) => {
                    let mut p = json!({"put_holder": json});
                    if let Some(old) = &e.old {
                        p["rename_holder"] = json!(old);
                    }
                    actions.push(ToolAction::Run(p));
                    done = Some(h.name);
                }
                Err(err) => e.error = Some(format!("Halter nicht speicherbar: {err}")),
            },
            Err(err) => e.error = Some(err),
        }
    }
    if let Some(n) = done {
        v.holder_edit = None;
        v.holder_selected = Some(n);
    } else if closed || action == ui_kit::Action::Cancel {
        v.holder_edit = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index(kind: cam::ToolKind) -> usize {
        KINDS.iter().position(|(k, _)| *k == kind).expect("Typ")
    }

    /// 30: Ohne eigene Werkzeuge steht unter „Meine Werkzeuge“ ein langer Hinweis. Er bricht um; vorher
    /// machte er das Fenster so breit, dass die linke Seite aus dem Bild ragte.
    #[test]
    fn an_empty_own_library_does_not_push_the_window_off_the_screen() {
        let mut h = crate::scenario::Harness::new();
        h.app.run("solid.box", json!({"length": 60, "width": 41, "height": 21, "body_name": "Teil"})).expect("Quader");
        h.app.run("cam.setup", json!({"body": "Teil"})).expect("Setup");
        crate::manufacture_panel::enter_cam(&mut h.app).expect("CAM");
        h.app.manufacture.as_mut().expect("CAM").library = Some(crate::manufacture_panel::Library::Tools);
        let mut left = |page: Page| {
            let v = &mut h.app.manufacture.as_mut().expect("CAM").tools_view;
            (v.page, v.mine) = (page, None);
            v.mine_read = Some(std::time::Instant::now() + std::time::Duration::from_secs(3600));
            h.frames(4);
            h.widget("Bibliotheken").expect("linke Spalte")[0]
        };
        let (standard, mine) = (left(Page::Standard), left(Page::Mine));
        assert!(mine > 0.0 && (mine - standard).abs() < 40.0, "Standard {standard}, leer {mine}");
    }

    /// 27: aus einem Schaftfräser wird ein Gravierstichel: mit vorsichtigen Schnittdaten, nicht
    /// denen des Schaftfräsers, und mit dem Winkel, wie ihn der Händler nennt.
    #[test]
    fn an_end_mill_turned_into_an_engraver_gets_careful_cutting_data() {
        let mill = cam::ToolLibrary::standard(4150.0).tools.into_iter().find(|t| t.kind == cam::ToolKind::FlatEndMill && !t.presets.is_empty()).expect("Schaftfräser");
        let mut e = ToolEdit::new(mill.clone(), None);
        let was = e.kind;
        e.kind = index(cam::ToolKind::Engraver);
        e.kind_changed(was);
        let tl = e.build().expect("gültig");
        assert_eq!((tl.kind, tl.flutes, tl.tip_angle, tl.tip_width, tl.presets.len()), (cam::ToolKind::Engraver, 1, 60.0, 0.2, 0));
        assert_eq!((tl.cutting.feed, tl.cutting.stepdown, tl.cutting.spindle_rpm), (60.0, 0.1, mill.cutting.spindle_rpm));
        // 30° je Seite sind 60° gesamt, 45° je Seite 90°.
        (e.half_angle, e.tip_angle) = (1, "45".into());
        assert_eq!(e.build().expect("gültig").tip_angle, 90.0);
        // Mehr als eine gerade Fläche ergibt keinen Stichel.
        e.tip_angle = "90".into();
        assert!(e.build().is_err_and(|e| e.contains("Gesamtwinkel")));
    }
}

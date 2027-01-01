//! Solid JAK 17, Teil 2: der Reiter „Verbindung“ einer Bearbeitung (Rückzugsart, Eilgangrückzug,
//! Sicherheitsabstand, Werkzeug unten halten, Ein-/Ausfahren, Rampentyp, Rampen-Sicherheitshöhe)
//! und die 3D-Einschränkungen im Reiter „Geometrie“ (Bearbeitungsgrenze, Werkzeugeingrenzung,
//! Zusätzlicher Versatz, Neigung, Flächen meiden) – wie in Fusion, alles mit echten Werten.

use egui::Color32;
use serde_json::{Value, json};
use solidcraft_engine::cam;
use solidcraft_engine::cam::limits::{BoundaryMode, Containment, Limits};
use solidcraft_engine::cam::linking::{Lead, Linking, RampKind, Retract};

use crate::SolveApp;
use crate::manufacture_op::Tab;
use crate::manufacture_panel::{OpKind, num_text};
use crate::ui_kit;

fn t(x: f64) -> String {
    num_text((x * 1000.0).round() / 1000.0)
}

fn num(text: &str, label: &str, tab: Tab) -> Result<Option<f64>, (Tab, String)> {
    let text = text.trim().trim_end_matches("mm").trim_end_matches('°').trim();
    if text.is_empty() {
        return Ok(None);
    }
    ui_kit::parse_number(text).map(Some).ok_or_else(|| (tab, format!("{label}: „{text}“ ist keine Zahl")))
}

/// Einfahren oder Ausfahren, wie getippt.
#[derive(Clone, Debug)]
pub struct LeadForm {
    pub on: bool,
    pub radius: String,
    pub sweep: String,
    pub linear: String,
    pub perpendicular: bool,
    pub vertical: String,
}

impl LeadForm {
    fn of(l: &Lead) -> Self {
        LeadForm { on: l.on, radius: t(l.radius), sweep: t(l.sweep), linear: t(l.linear), perpendicular: l.perpendicular, vertical: t(l.vertical) }
    }

    fn value(&self, what: &str) -> Result<Value, (Tab, String)> {
        let n = |s: &str, l: &str| num(s, &format!("{what}: {l}"), Tab::Linking).map(|v| v.unwrap_or(0.0));
        Ok(json!({
            "on": self.on,
            "radius": n(&self.radius, "Horizontaler Radius")?,
            "sweep": n(&self.sweep, "Bogenwinkel")?,
            "linear": n(&self.linear, "Linearer Abstand")?,
            "perpendicular": self.perpendicular,
            "vertical": n(&self.vertical, "Vertikaler Radius")?,
        }))
    }
}

/// Der Reiter „Verbindung“, wie getippt.
#[derive(Clone, Debug)]
pub struct LinkForm {
    /// Index in [`Retract::ALL`].
    pub retract: usize,
    pub rapid_retract: bool,
    pub safe: String,
    pub keep_down: bool,
    pub stay_down: String,
    pub lead_in: LeadForm,
    pub same_out: bool,
    pub lead_out: LeadForm,
    /// 0: die Rampe der Strategie, 1: Eintauchen.
    pub ramp: usize,
    pub ramp_clearance: String,
    /// 17 Teil 4: Vorbohrpositionen, je Zeile „X Y“ (leer: Helix).
    pub predrill: String,
    /// Werkzeugdurchmesser, für den die Vorgaben gerechnet sind (beim Werkzeugwechsel nachziehen).
    pub for_diameter: f64,
}

impl LinkForm {
    pub fn of(l: &Linking, d: f64) -> Self {
        LinkForm {
            retract: Retract::ALL.iter().position(|r| *r == l.retract).unwrap_or(0),
            rapid_retract: l.rapid_retract,
            safe: t(l.safe_distance),
            keep_down: l.keep_down,
            stay_down: t(l.stay_down),
            lead_in: LeadForm::of(&l.lead_in),
            same_out: l.same_out || Lead { on: l.lead_in.on, ..l.lead_out.clone() } == l.lead_in,
            lead_out: LeadForm { on: l.out().on, ..LeadForm::of(l.out()) },
            ramp: usize::from(l.ramp == Some(RampKind::Plunge)),
            ramp_clearance: t(l.ramp_clearance),
            predrill: l.predrill.iter().map(|q| format!("{} {}", t(q[0]), t(q[1]))).collect::<Vec<_>>().join("\n"),
            for_diameter: d,
        }
    }

    /// Solid JAKs Vorgabe für neue Bearbeitungen.
    pub fn standard(d: f64) -> Self {
        Self::of(&Linking::standard(d), d)
    }

    /// Was eine Bearbeitung ohne Verbindung (vor 17) tat: voller Rückzug, keine Bögen.
    pub fn legacy(d: f64) -> Self {
        let mut l = Linking::standard(d);
        l.retract = Retract::Full;
        l.keep_down = false;
        l.lead_in.on = false;
        l.lead_out.on = false;
        Self::of(&l, d)
    }

    /// Anderes Werkzeug: Werte, die noch die Vorgabe des alten sind, ziehen mit.
    pub fn retool(&mut self, d: f64) {
        if !(d > 0.0) || (d - self.for_diameter).abs() < 1e-9 {
            return;
        }
        let old = Linking::standard(self.for_diameter);
        let new = Linking::standard(d);
        let same = |s: &str, v: f64| ui_kit::parse_number(s.trim()).is_some_and(|x| (x - v).abs() < 1e-6);
        if same(&self.stay_down, old.stay_down) {
            self.stay_down = t(new.stay_down);
        }
        for lf in [&mut self.lead_in, &mut self.lead_out] {
            if same(&lf.radius, old.lead_in.radius) {
                lf.radius = t(new.lead_in.radius);
            }
        }
        self.for_diameter = d;
    }

    /// The `linking` parameter of the engine command.
    pub fn value(&self, kind: OpKind) -> Result<Value, (Tab, String)> {
        let n = |s: &str, l: &str| num(s, l, Tab::Linking);
        let mut v = json!({
            "retract": Retract::ALL[self.retract.min(2)].key(),
            "rapid_retract": self.rapid_retract,
            "safe_distance": n(&self.safe, "Sicherheitsabstand")?.unwrap_or(2.0),
            "keep_down": self.keep_down,
            "stay_down": n(&self.stay_down, "Maximaler Abstand")?.unwrap_or(0.0),
        });
        if has_leads(kind) {
            v["lead_in"] = self.lead_in.value("Einfahren")?;
            // „Wie Einfahren“: die Werte des Einfahrens, nur Ein/Aus bleibt eigen (wie Fusion).
            let out = if self.same_out { LeadForm { on: self.lead_out.on, ..self.lead_in.clone() } } else { self.lead_out.clone() };
            v["lead_out"] = out.value("Ausfahren")?;
            v["same_out"] = json!(false);
            v["ramp"] = json!(if self.ramp == 1 { "plunge" } else { "auto" });
            v["ramp_clearance"] = json!(n(&self.ramp_clearance, "Rampen-Sicherheitshöhe")?.unwrap_or(0.0));
        } else {
            v["lead_in"] = json!({"on": false});
            v["lead_out"] = json!({"on": false});
            v["same_out"] = json!(false);
        }
        // 17 Teil 4: Vorbohrpositionen.
        let mut pre = Vec::new();
        for line in self.predrill.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let parts: Vec<&str> = line.split(|c: char| c.is_whitespace() || c == ';').filter(|s| !s.is_empty()).collect();
            let xy: Option<Vec<f64>> = parts.iter().map(|p| ui_kit::parse_number(p)).collect();
            match xy {
                Some(xy) if xy.len() == 2 => pre.push([xy[0], xy[1]]),
                _ => return Err((Tab::Linking, format!("Vorbohrpositionen: „{line}“ – je Zeile „X Y“ in mm, z. B. „20 15,5“"))),
            }
        }
        v["predrill"] = json!(pre);
        Ok(v)
    }
}

/// Strategien mit Ein-/Ausfahrbögen und wählbarer Rampe.
pub fn has_leads(kind: OpKind) -> bool {
    // 17 Teil 4: auch die 2D-Fase (ein Bogen auf Fasenhöhe, wo frei) und Adaptiv (Bögen an den Wellen).
    matches!(kind, OpKind::Contour | OpKind::Pocket | OpKind::Chamfer | OpKind::Adaptive2D | OpKind::Adaptive3D)
}

fn num_row(ui: &mut egui::Ui, label: &str, value: &mut String, unit: &str) {
    ui_kit::row(ui, label, |ui| {
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 14.0 - 8.0 * unit.chars().count() as f32).max(40.0);
            ui.add(egui::TextEdit::singleline(value).desired_width(w));
            ui.weak(unit);
        });
    });
}

fn check_row(ui: &mut egui::Ui, label: &str, value: &mut bool) {
    ui_kit::row(ui, label, |ui| {
        ui.add(egui::Checkbox::without_text(value));
    });
}

/// „Anfahr-/Wegfahrbewegungen“: Rückzugsart, Eilgangrückzug, Sicherheitsabstand, Werkzeug unten
/// halten.
pub fn retract_section(ui: &mut egui::Ui, f: &mut LinkForm) {
    ui_kit::section(ui, "cam_op_link_retract", "Anfahr-/Wegfahrbewegungen", true, |ui| {
        let labels: Vec<&str> = Retract::ALL.iter().map(|r| r.label()).collect();
        ui_kit::choice_row(ui, "Rückzugsart", "cam_op_retract", &mut f.retract, &labels);
        check_row(ui, "Eilgangrückzug zulassen", &mut f.rapid_retract);
        if f.retract != 0 {
            num_row(ui, "Sicherheitsabstand", &mut f.safe, "mm");
        }
        check_row(ui, "Werkzeug unten halten", &mut f.keep_down);
        if f.keep_down {
            num_row(ui, "Maximaler Abstand", &mut f.stay_down, "mm");
        }
        let hint = match f.retract {
            0 => "Voller Rückzug: zwischen den Bahnen ganz hoch auf die Rückzugshöhe.",
            1 => "Minimaler Rückzug: nur so hoch, wie das Material unter dem Weg steht (Solid JAK rechnet mit dem, was die Bearbeitungen davor schon weggenommen haben), plus Sicherheitsabstand.",
            _ => "Kürzester Weg: nur so hoch wie nötig, dann schräg gerade hinüber – nur wo der schräge Weg den Sicherheitsabstand hält, sonst wie minimal.",
        };
        ui_kit::text(ui, hint, ui_kit::Text::Hint("cam_op_retract_hint"));
        if f.keep_down {
            ui_kit::text(
                ui,
                "Werkzeug unten halten: bleibt nur unten, wenn der gerade Weg durch schon geräumten Bereich führt – sonst kurz hoch.",
                ui_kit::Text::Hint("cam_op_staydown_hint"),
            );
        }
    });
}

fn lead_rows(ui: &mut egui::Ui, l: &mut LeadForm, inward: &str, arcs_only: bool) {
    num_row(ui, &format!("Horizontaler {inward}radius"), &mut l.radius, "mm");
    num_row(ui, &format!("{inward}winkel"), &mut l.sweep, "°");
    // 17 Teil 4: Adaptiv kennt nur den Bogen (keine Gerade, kein vertikaler Bogen).
    if arcs_only {
        return;
    }
    num_row(ui, &format!("Linearer {inward}abstand"), &mut l.linear, "mm");
    check_row(ui, "Senkrecht", &mut l.perpendicular);
    num_row(ui, &format!("Vertikaler {inward}radius"), &mut l.vertical, "mm");
}

/// „Ein-/Ausfahrten und Übergänge“ (2D-Kontur, 2D-Tasche).
pub fn lead_section(ui: &mut egui::Ui, f: &mut LinkForm, kind: OpKind) {
    ui_kit::section(ui, "cam_op_link_lead", "Ein-/Ausfahrten und Übergänge", true, |ui| {
        let arcs_only = matches!(kind, OpKind::Adaptive2D | OpKind::Adaptive3D);
        check_row(ui, "Einfahren", &mut f.lead_in.on);
        if f.lead_in.on {
            lead_rows(ui, &mut f.lead_in, "Einfahr", arcs_only);
        }
        check_row(ui, "Ausfahren", &mut f.lead_out.on);
        if f.lead_out.on {
            check_row(ui, "Wie Einfahren", &mut f.same_out);
            if !f.same_out {
                lead_rows(ui, &mut f.lead_out, "Ausfahr", arcs_only);
            }
        }
        let hint = if arcs_only {
            "Adaptiv: jede Welle kommt auf einem Bogen aus dem schon Geräumten tangential herein und geht auf einem Bogen wieder hinaus – kein Knick, der Eingriff wächst langsam. Der Bogen beginnt mindestens eine seitliche Zustellung neben der Welle (Radius mindestens so groß); wo er keinen Platz hat (enge Stellen, an Wänden), wie bisher ohne Bogen. Ausfahren braucht Einfahren."
        } else if kind == OpKind::Pocket {
            "Die Wand der Tasche: Ein- und Ausfahrbogen aus der schon geräumten Tasche heraus. Passt der Bogen nicht in die Tasche (Anfang mindestens einen Werkzeugradius von der Wand), fährt die Wand wie bisher mit Rampe ein."
        } else {
            "Solid JAK nimmt den Einfahrbogen nur, wo das Werkzeug am Bogenanfang im Freien herunterkommt (neben dem Rohteil oder wo eine Bearbeitung davor schon geräumt hat). Sonst Rampe entlang der Bahn – nie senkrecht ins Volle. Ausfahren, wo der Bogen nicht frei ist: ein Stück weiter auf der Bahn und schräg hoch."
        };
        ui_kit::text(ui, hint, ui_kit::Text::Hint("cam_op_lead_hint"));
    });
}

/// „Rampentyp“ und „Rampen-Sicherheitshöhe“ (2D-Kontur, 2D-Tasche).
pub fn ramp_rows(ui: &mut egui::Ui, f: &mut LinkForm, kind: OpKind) {
    let first = if kind == OpKind::Pocket { "Helix / Zickzack (automatisch)" } else { "Profil (entlang der Bahn)" };
    ui_kit::choice_row(ui, "Rampentyp", "cam_op_ramp_kind", &mut f.ramp, &[first, "Eintauchen"]);
    if f.ramp == 1 {
        ui.colored_label(Color32::from_rgb(230, 150, 30), "Eintauchen: senkrecht ins Material – nur mit über Mitte schneidendem Fräser, in Stahl nicht empfohlen.");
    }
    num_row(ui, "Rampen-Sicherheitshöhe", &mut f.ramp_clearance, "mm");
}

// ---------- 3D: Bearbeitungsgrenze, Neigung, Flächen meiden ----------

/// Die 3D-Einschränkungen, wie getippt bzw. angeklickt.
#[derive(Clone, Debug, Default)]
pub struct LimForm {
    /// Index in [`BoundaryMode::ALL`].
    pub mode: usize,
    /// Index in [`Containment::ALL`].
    pub containment: usize,
    pub offset: String,
    /// „Auswahl“: die angeklickten Ketten.
    pub chains: Vec<cam::Shape>,
    /// Das Feld „Bearbeitungsgrenze“ wartet auf einen Klick auf eine Kante.
    pub picking: bool,
    pub slope_on: bool,
    pub slope_from: String,
    pub slope_to: String,
    /// „Flächen meiden“: die angeklickten Flächen.
    pub avoid: Vec<u32>,
    pub avoid_picking: bool,
    pub avoid_gap: String,
}

impl LimForm {
    pub fn new() -> Self {
        LimForm { containment: 1, offset: "0".into(), slope_from: "0".into(), slope_to: "90".into(), avoid_gap: "0".into(), ..LimForm::default() }
    }

    /// Aus einer Bearbeitung; `silhouette`: Parallel vor 17 („Silhouette“ ein).
    pub fn of(l: Option<&Limits>, silhouette: bool) -> Self {
        let mut f = Self::new();
        match l {
            Some(l) => {
                f.mode = BoundaryMode::ALL.iter().position(|m| *m == l.mode).unwrap_or(0);
                f.containment = Containment::ALL.iter().position(|c| *c == l.containment).unwrap_or(1);
                f.offset = t(l.offset);
                f.chains = l.shapes.clone();
                if let Some([a, b]) = l.slope {
                    f.slope_on = true;
                    f.slope_from = t(a);
                    f.slope_to = t(b);
                }
                f.avoid = l.avoid.clone();
                f.avoid_gap = t(l.avoid_gap);
            }
            None if silhouette => f.mode = 2,
            None => {}
        }
        f
    }

    /// The `limits` parameter (`None`: nothing limited).
    pub fn value(&self, kind: OpKind) -> Result<Option<Value>, (Tab, String)> {
        let g = Tab::Geometry;
        let mode = BoundaryMode::ALL[self.mode.min(3)];
        if mode == BoundaryMode::Selection && self.chains.is_empty() {
            return Err((g, "Bearbeitungsgrenze „Auswahl“: erst eine geschlossene Kette am Modell anklicken (oder anderen Begrenzungsmodus wählen).".into()));
        }
        let slope = if self.slope_on && supports_slope(kind) {
            let a = num(&self.slope_from, "Neigung von", g)?.unwrap_or(0.0);
            let b = num(&self.slope_to, "Neigung bis", g)?.unwrap_or(90.0);
            if !(0.0..=90.0).contains(&a) || !(0.0..=90.0).contains(&b) || a > b {
                return Err((g, "Neigung: Von und Bis zwischen 0° und 90°, Von nicht größer als Bis".into()));
            }
            Some([a, b])
        } else {
            None
        };
        let avoid: Vec<u32> = if supports_avoid(kind) { self.avoid.clone() } else { Vec::new() };
        if mode == BoundaryMode::None && slope.is_none() && avoid.is_empty() {
            return Ok(None);
        }
        let shapes: Vec<Value> = self.chains.iter().map(crate::manufacture_op::shape_json).collect();
        Ok(Some(json!({
            "mode": mode.key(),
            "containment": Containment::ALL[self.containment.min(2)].key(),
            "offset": num(&self.offset, "Zusätzlicher Versatz", g)?.unwrap_or(0.0),
            "shapes": shapes,
            "slope": slope,
            "avoid": avoid,
            "avoid_gap": num(&self.avoid_gap, "Abstand zu den gemiedenen Flächen", g)?.unwrap_or(0.0),
        })))
    }
}

/// 3D-Strategien mit Bearbeitungsgrenze.
pub fn supports_boundary(kind: OpKind) -> bool {
    matches!(kind, OpKind::Adaptive3D | OpKind::Pocket3D | OpKind::Flat3D | OpKind::Horizontal | OpKind::Parallel3D | OpKind::Contour3D | OpKind::Spiral | OpKind::Radial | OpKind::Scallop | OpKind::Pencil | OpKind::SteepShallow | OpKind::Corner | OpKind::Ramp | OpKind::MorphedSpiral | OpKind::Morph | OpKind::Flow | OpKind::Blend | OpKind::Geodesic)
}

/// … mit Neigung (Von/Bis).
pub fn supports_slope(kind: OpKind) -> bool {
    matches!(kind, OpKind::Parallel3D | OpKind::Contour3D | OpKind::Spiral | OpKind::Radial | OpKind::Scallop | OpKind::SteepShallow | OpKind::Corner | OpKind::Ramp | OpKind::MorphedSpiral | OpKind::Morph | OpKind::Flow | OpKind::Blend | OpKind::Geodesic)
}

/// … mit Flächen meiden.
pub fn supports_avoid(kind: OpKind) -> bool {
    matches!(kind, OpKind::Parallel3D | OpKind::Contour3D | OpKind::Spiral | OpKind::Radial | OpKind::Scallop | OpKind::Pencil | OpKind::SteepShallow | OpKind::Corner | OpKind::Ramp | OpKind::MorphedSpiral | OpKind::Morph | OpKind::Flow | OpKind::Blend | OpKind::Geodesic)
}

/// What the user did with a selection field.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pick {
    Nothing,
    Started,
    Cleared,
}

fn pick_row(ui: &mut egui::Ui, label: &str, count: usize, picking: &mut bool) -> Pick {
    let mut out = Pick::Nothing;
    ui_kit::row(ui, label, |ui| {
        let fill = if *picking { Color32::from_rgb(40, 130, 255) } else { ui.visuals().widgets.inactive.weak_bg_fill };
        let ink = if *picking { Color32::WHITE } else { ui.visuals().text_color() };
        let text = if count == 0 { "↖ Auswählen".to_string() } else { format!("↖ {count} ausgewählt") };
        if ui.add(egui::Button::new(egui::RichText::new(text).color(ink)).fill(fill)).clicked() {
            *picking = !*picking;
            if *picking {
                out = Pick::Started;
            }
        }
        if count > 0 && ui.small_button("×").on_hover_text("Alle entfernen").clicked() {
            *picking = false;
            out = Pick::Cleared;
        }
    });
    out
}

/// Die Abschnitte im Reiter „Geometrie“ einer 3D-Strategie.
pub fn limits_ui(ui: &mut egui::Ui, f: &mut LimForm, kind: OpKind) {
    if !supports_boundary(kind) {
        return;
    }
    ui_kit::section(ui, "cam_op_boundary_sec", "Bearbeitungsgrenze", true, |ui| {
        let labels: Vec<&str> = BoundaryMode::ALL.iter().map(|m| m.label()).collect();
        ui_kit::choice_row(ui, "Begrenzungsmodus", "cam_op_boundary_mode", &mut f.mode, &labels);
        if BoundaryMode::ALL[f.mode.min(3)] == BoundaryMode::Selection {
            match pick_row(ui, "Bearbeitungsgrenze", f.chains.len(), &mut f.picking) {
                Pick::Started => f.avoid_picking = false,
                Pick::Cleared => f.chains.clear(),
                Pick::Nothing => {}
            }
        } else {
            f.picking = false;
        }
        if f.mode != 0 {
            let labels: Vec<&str> = Containment::ALL.iter().map(|c| c.label()).collect();
            ui_kit::choice_row(ui, "Werkzeugeingrenzung", "cam_op_containment", &mut f.containment, &labels);
            num_row(ui, "Zusätzlicher Versatz", &mut f.offset, "mm");
        }
        let hint = match BoundaryMode::ALL[f.mode.min(3)] {
            BoundaryMode::None => "Keine: das ganze Rohteil.",
            BoundaryMode::BoundingBox => "Begrenzungsrahmen: das Rechteck um das Modell, von oben gesehen.",
            BoundaryMode::Silhouette => "Silhouette: der Schatten des Modells von oben.",
            BoundaryMode::Selection => "Auswahl: geschlossene Ketten am Modell anklicken. Eine Kette in einer anderen wird ausgespart.",
        };
        ui_kit::text(ui, hint, ui_kit::Text::Hint("cam_op_boundary_hint"));
    });
    if supports_slope(kind) {
        ui_kit::section(ui, "cam_op_slope_sec", "Neigung", f.slope_on, |ui| {
            check_row(ui, "Neigung", &mut f.slope_on);
            if f.slope_on {
                num_row(ui, "Von Neigungswinkel", &mut f.slope_from, "°");
                num_row(ui, "Bis Neigungswinkel", &mut f.slope_to, "°");
                ui_kit::text(ui, "0° waagerecht, 90° senkrecht. Z. B. Parallel bis 45° und 3D-Kontur ab 45° – wie „Steil und flach“.", ui_kit::Text::Hint("cam_op_slope_hint"));
            }
        });
    }
    if supports_avoid(kind) {
        ui_kit::section(ui, "cam_op_avoid_sec", "Flächen meiden", !f.avoid.is_empty(), |ui| {
            match pick_row(ui, "Flächen meiden", f.avoid.len(), &mut f.avoid_picking) {
                Pick::Started => f.picking = false,
                Pick::Cleared => f.avoid.clear(),
                Pick::Nothing => {}
            }
            num_row(ui, "Abstand", &mut f.avoid_gap, "mm");
            ui_kit::text(ui, "Flächen am Modell anklicken (nochmal klicken nimmt sie wieder raus). Das Werkzeug bleibt um den Abstand von ihnen weg.", ui_kit::Text::Hint("cam_op_avoid_hint"));
        });
    }
}

/// A click on the model while a field of [`limits_ui`] waits. Returns a note for the dialog.
pub fn take_pick(app: &mut SolveApp, f: &mut LimForm) -> Option<Result<String, String>> {
    if f.avoid_picking {
        let face = app.session.selection.iter().find_map(|s| match s {
            solidcraft_engine::Sel::Face { index, .. } => Some(*index as u32),
            _ => None,
        })?;
        app.session.selection.clear();
        return Some(Ok(match f.avoid.iter().position(|x| *x == face) {
            Some(i) => {
                f.avoid.remove(i);
                format!("Fläche {face} wird nicht mehr gemieden.")
            }
            None => {
                f.avoid.push(face);
                format!("Fläche {face} wird gemieden ({} gewählt).", f.avoid.len())
            }
        }));
    }
    if !f.picking {
        return None;
    }
    let (body, index) = app.session.selection.iter().find_map(|s| match s {
        solidcraft_engine::Sel::Edge { body, index, .. } => Some((body.clone(), *index)),
        _ => None,
    })?;
    app.session.selection.clear();
    let su = match crate::manufacture_op::ensure_setup(app, &body) {
        Ok(s) => s,
        Err(e) => return Some(Err(e)),
    };
    let picked = app.session.world_state().map_err(|e| e.to_string()).and_then(|w| {
        let mesh = w.body(&body).ok_or("Körper nicht gefunden")?.mesh();
        let edges = crate::manufacture_op::oriented_edges(&su, mesh.edges.iter().map(|e| e.iter().map(|p| [p.x, p.y, p.z]).collect()).collect());
        cam::pick::contour_from_edge(&edges, index, su.origin_world)
    });
    Some(match picked {
        Ok(c) if f.chains.contains(&c.shape) => Ok("Diese Kette ist schon in der Bearbeitungsgrenze.".into()),
        Ok(c) => {
            f.chains.push(c.shape.clone());
            Ok(format!("{} als Bearbeitungsgrenze übernommen ({} Kette(n)).", c.shape.label(), f.chains.len()))
        }
        Err(e) => Err(e),
    })
}

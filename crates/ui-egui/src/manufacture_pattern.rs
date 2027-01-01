//! Solid JAK 17, Teil 4: „Muster“ wie Fusion – Bearbeitungen linear (Raster X/Y), kreisförmig
//! oder gespiegelt wiederholen, z. B. mehrere Teile nebeneinander im Schraubstock. Die
//! Originale bleiben; die Kopien kommen hinter die letzte gewählte Bearbeitung.

use serde_json::{Value, json};
use solidcraft_engine::cam;

use crate::SolveApp;
use crate::ui_kit;

/// Der offene Dialog.
#[derive(Clone, Debug, Default)]
pub struct PatternDialog {
    /// Alle Bearbeitungen, die man wiederholen kann, und ob gewählt.
    pub ops: Vec<(String, bool)>,
    /// 0 linear, 1 kreisförmig, 2 gespiegelt.
    pub kind: usize,
    pub dx: String,
    pub count_x: String,
    pub dy: String,
    pub count_y: String,
    pub cx: String,
    pub cy: String,
    pub count: String,
    pub angle: String,
    /// 0: an Linie X = …, 1: an Linie Y = …
    pub across: usize,
    pub at: String,
    pub order: usize,
    pub replace: Option<usize>,
    pub error: Option<String>,
}

fn de(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.replace('.', ",")
}

impl PatternDialog {
    /// Neu – die im Browser ausgewählte Bearbeitung ist schon angehakt.
    pub fn new(app: &SolveApp, picked: Option<&str>) -> Option<PatternDialog> {
        let st = app.session.cam.as_ref()?;
        let stock = &st.program.setup.stock;
        let (w, mid) = (stock.max[0] - stock.min[0], [(stock.min[0] + stock.max[0]) / 2.0, (stock.min[1] + stock.max[1]) / 2.0]);
        let ops = st.program.operations.iter().filter(|o| !o.kind.without_tool()).map(|o| (o.name.clone(), Some(o.name.as_str()) == picked)).collect();
        Some(PatternDialog {
            ops,
            dx: de(w),
            count_x: "2".into(),
            dy: "0".into(),
            count_y: "1".into(),
            cx: de(mid[0]),
            cy: de(mid[1]),
            count: "4".into(),
            angle: "360".into(),
            at: de(mid[0]),
            ..Default::default()
        })
    }

    /// Bearbeiten des Musters `index`.
    pub fn edit(app: &SolveApp, index: usize) -> Option<PatternDialog> {
        let st = app.session.cam.as_ref()?;
        let op = st.program.operations.get(index)?;
        let cam::OperationKind::Pattern(p) = &op.kind else { return None };
        let mut d = PatternDialog::new(app, None)?;
        for (n, on) in &mut d.ops {
            *on = p.ops.contains(n);
        }
        // Verschwundene Bearbeitungen bleiben sichtbar (abgehakt lassen = behalten).
        for n in &p.ops {
            if !d.ops.iter().any(|(o, _)| o == n) {
                d.ops.push((n.clone(), true));
            }
        }
        match p.kind {
            cam::pattern::PatternKind::Linear { dx, dy, count_x, count_y } => {
                d.kind = 0;
                (d.dx, d.dy, d.count_x, d.count_y) = (de(dx), de(dy), count_x.to_string(), count_y.to_string());
            }
            cam::pattern::PatternKind::Circular { center, count, angle } => {
                d.kind = 1;
                (d.cx, d.cy, d.count, d.angle) = (de(center[0]), de(center[1]), count.to_string(), de(angle));
            }
            cam::pattern::PatternKind::Mirror { across_x, at } => {
                d.kind = 2;
                d.across = usize::from(!across_x);
                d.at = de(at);
            }
        }
        d.order = cam::pattern::PatternOrder::ALL.iter().position(|o| *o == p.order).unwrap_or(0);
        d.replace = Some(index);
        Some(d)
    }

    fn params(&self) -> Result<Value, String> {
        let num = |s: &str, what: &str| ui_kit::parse_number(s.trim()).ok_or_else(|| format!("{what}: „{}“ ist keine Zahl", s.trim()));
        let int = |s: &str, what: &str| s.trim().parse::<u32>().ok().filter(|n| *n >= 1).ok_or_else(|| format!("{what}: ganze Zahl ab 1"));
        let ops: Vec<&str> = self.ops.iter().filter(|(_, on)| *on).map(|(n, _)| n.as_str()).collect();
        if ops.is_empty() {
            return Err("Mindestens eine Bearbeitung anhaken.".into());
        }
        let mut p = match self.kind {
            0 => json!({"kind": "linear", "dx": num(&self.dx, "Abstand X")?, "count_x": int(&self.count_x, "Anzahl X")?, "dy": num(&self.dy, "Abstand Y")?, "count_y": int(&self.count_y, "Anzahl Y")?}),
            1 => json!({"kind": "circular", "center": [num(&self.cx, "Mitte X")?, num(&self.cy, "Mitte Y")?], "count": int(&self.count, "Anzahl")?, "angle": num(&self.angle, "Winkel")?}),
            _ => json!({"kind": "mirror", "across": if self.across == 0 { "x" } else { "y" }, "at": num(&self.at, "Spiegellinie")?}),
        };
        p["ops"] = json!(ops);
        p["order"] = json!(cam::pattern::PatternOrder::ALL[self.order.min(2)].key());
        if let Some(i) = self.replace {
            p["replace"] = json!(i);
        }
        Ok(p)
    }

    /// „= 3 Stück (2 Kopien)“, wenn die Zahlen passen.
    fn summary(&self) -> Option<String> {
        let n = |s: &str| s.trim().parse::<u32>().ok();
        let total = match self.kind {
            0 => n(&self.count_x)?.checked_mul(n(&self.count_y)?)?,
            1 => n(&self.count)?,
            _ => 2,
        };
        Some(format!("= {total} Stück mit dem Original ({} Kopie{})", total.saturating_sub(1), if total == 2 { "" } else { "n" }))
    }
}

/// Was der Dialog will.
pub enum Pattern {
    Nothing,
    Close,
    Ok(Value),
}

pub fn show(ctx: &egui::Context, d: &mut PatternDialog, screen_top: f32) -> Pattern {
    let top = screen_top.max(150.0) + 10.0;
    let title = if d.replace.is_some() { "MUSTER BEARBEITEN" } else { "MUSTER" };
    let (closed, action) = ui_kit::Window::new(egui::Id::unique("solidjak_pattern_17"), "cam_setup", title)
        .cards(1.75)
        .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-12.0, top))
        .max_body_height(crate::manufacture_panel::room_below(ctx, top))
        .fields()
        .actions("OK", "Abbrechen", None)
        .show(ctx, true, |ui| {
            if let Some(e) = &d.error {
                ui_kit::text(ui, e, ui_kit::Text::Error("cam_pattern_error"));
            }
            ui_kit::section(ui, "cam_pattern_ops", "Bearbeitungen", true, |ui| {
                if d.ops.is_empty() {
                    ui.weak("Noch keine Bearbeitung mit Werkzeug in diesem Setup.");
                }
                for (name, on) in &mut d.ops {
                    ui.checkbox(on, name.as_str());
                }
            });
            ui_kit::section(ui, "cam_pattern_kind", "Muster", true, |ui| {
                ui_kit::choice_row(ui, "Art", "cam_pattern_kind_choice", &mut d.kind, &["Linear (Raster)", "Kreisförmig", "Gespiegelt"]);
                let field = |ui: &mut egui::Ui, label: &str, v: &mut String, unit: &str| {
                    ui_kit::row(ui, label, |ui| {
                        ui.add(egui::TextEdit::singleline(v).desired_width(70.0));
                        if !unit.is_empty() {
                            ui.weak(unit);
                        }
                    });
                };
                match d.kind {
                    0 => {
                        field(ui, "Abstand X", &mut d.dx, "mm");
                        field(ui, "Anzahl X", &mut d.count_x, "Stück");
                        field(ui, "Abstand Y", &mut d.dy, "mm");
                        field(ui, "Anzahl Y", &mut d.count_y, "Stück");
                        ui_kit::text(ui, "Anzahl mit dem Original. Negativer Abstand = in die andere Richtung.", ui_kit::Text::Hint("cam_pattern_lin_hint"));
                    }
                    1 => {
                        field(ui, "Mitte X", &mut d.cx, "mm");
                        field(ui, "Mitte Y", &mut d.cy, "mm");
                        field(ui, "Anzahl", &mut d.count, "Stück");
                        field(ui, "Winkel", &mut d.angle, "°");
                        ui_kit::text(ui, "360°: gleichmäßig rundum. Sonst verteilt bis zum Winkel (gegen den Uhrzeiger, von oben gesehen).", ui_kit::Text::Hint("cam_pattern_cir_hint"));
                    }
                    _ => {
                        ui_kit::choice_row(ui, "Spiegeln an", "cam_pattern_across", &mut d.across, &["Linie X = … (links ↔ rechts)", "Linie Y = … (vorne ↔ hinten)"]);
                        field(ui, "Lage der Linie", &mut d.at, "mm");
                        ui_kit::text(ui, "Gespiegelt wird aus Gleichlauf Gegenlauf (wie in Fusion) – fürs Schlichten prüfen.", ui_kit::Text::Hint("cam_pattern_mir_hint"));
                    }
                }
                if let Some(s) = d.summary() {
                    ui.weak(s);
                }
                let labels: Vec<&str> = cam::pattern::PatternOrder::ALL.iter().map(|o| o.label()).collect();
                ui_kit::choice_row(ui, "Reihenfolge", "cam_pattern_order", &mut d.order, &labels);
                ui_kit::text(
                    ui,
                    "Die Originale bleiben, wo sie sind; die Kopien kommen hinter die letzte angehakte Bearbeitung. Maße im Werkstück (vom Nullpunkt aus). Das Rohteil muss alle Kopien umfassen.",
                    ui_kit::Text::Hint("cam_pattern_hint"),
                );
            });
        });
    if closed || matches!(action, ui_kit::Action::Cancel) {
        return Pattern::Close;
    }
    if matches!(action, ui_kit::Action::Ok) {
        match d.params() {
            Ok(p) => return Pattern::Ok(p),
            Err(e) => d.error = Some(e),
        }
    }
    Pattern::Nothing
}

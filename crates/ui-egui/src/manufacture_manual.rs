//! Solid JAK 17, Teil 4: „Manuelle NC“ wie Fusion – Halt (M0), Optionaler Halt (M1),
//! Kommentar, Verweilzeit, Durchreichen. Ein kleiner Dialog; die Manuelle NC steht danach im
//! Browser zwischen den Bearbeitungen und kommt an genau dieser Stelle in den G-Code.

use serde_json::{Value, json};
use solidcraft_engine::cam;

use crate::SolveApp;
use crate::ui_kit;

/// Der offene Dialog.
#[derive(Clone, Debug, Default)]
pub struct ManualDialog {
    /// Index in [`cam::ManualKind::ALL`].
    pub kind: usize,
    pub text: String,
    pub seconds: String,
    /// Diese Manuelle NC ersetzen (Doppelklick im Browser).
    pub replace: Option<usize>,
    /// Hinter dieser Bearbeitung einfügen (die im Browser ausgewählte), sonst am Ende.
    pub after: Option<usize>,
    /// Wo sie im Programm steht (für den Hinweis).
    pub place: String,
    pub error: Option<String>,
}

impl ManualDialog {
    /// Neu – hinter der ausgewählten Bearbeitung `after` (wie Fusion), sonst am Ende.
    pub fn new(app: &SolveApp, after: Option<usize>) -> ManualDialog {
        let mut d = ManualDialog { seconds: "2".into(), after, ..Default::default() };
        d.place = place(app, after.map(|i| i + 1));
        d
    }

    /// Bearbeiten der Manuellen NC `index`.
    pub fn edit(app: &SolveApp, index: usize) -> Option<ManualDialog> {
        let op = app.session.cam.as_ref()?.program.operations.get(index)?;
        let cam::OperationKind::ManualNc(p) = &op.kind else { return None };
        Some(ManualDialog {
            kind: cam::ManualKind::ALL.iter().position(|k| *k == p.kind).unwrap_or(0),
            text: p.text.clone(),
            seconds: if p.seconds > 0.0 { de(p.seconds) } else { "2".into() },
            replace: Some(index),
            after: None,
            place: place(app, Some(index)),
            error: None,
        })
    }

    fn kind(&self) -> cam::ManualKind {
        cam::ManualKind::ALL[self.kind.min(cam::ManualKind::ALL.len() - 1)]
    }

    /// Die Werte für `cam.manual_nc` (oder ein Fehler zum Anzeigen).
    fn params(&self) -> Result<Value, String> {
        let k = self.kind();
        let mut p = json!({"kind": k.key(), "text": self.text});
        if k == cam::ManualKind::Dwell {
            let s = ui_kit::parse_number(self.seconds.trim().trim_end_matches('s').trim()).ok_or_else(|| format!("Verweilzeit: „{}“ ist keine Zahl", self.seconds.trim()))?;
            p["seconds"] = json!(s);
        }
        match (self.replace, self.after) {
            (Some(i), _) => p["replace"] = json!(i),
            (None, Some(i)) => p["after"] = json!(i),
            _ => {}
        }
        Ok(p)
    }
}

/// „vor „Bohren1““ / „am Ende des Programms“ – wo eine Manuelle NC an Stelle `at` wirkt.
fn place(app: &SolveApp, at: Option<usize>) -> String {
    let Some(st) = app.session.cam.as_ref() else { return String::new() };
    let ops = &st.program.operations;
    let from = at.unwrap_or(ops.len());
    match ops.iter().skip(from).find(|o| !o.kind.is_manual() && o.enabled) {
        Some(o) => format!("Kommt in den G-Code vor „{}“.", o.name),
        None => "Kommt ans Ende des Programms (vor M30).".into(),
    }
}

fn de(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.replace('.', ",")
}

/// Was der Dialog will.
pub enum Manual {
    Nothing,
    Close,
    /// OK: `cam.manual_nc` mit diesen Werten.
    Ok(Value),
}

/// Zeigt den Dialog. `screen_top`: Oberkante des Ansichtsbereichs.
pub fn show(ctx: &egui::Context, d: &mut ManualDialog, screen_top: f32) -> Manual {
    let top = screen_top.max(150.0) + 10.0;
    let title = if d.replace.is_some() { "MANUELLE NC BEARBEITEN" } else { "MANUELLE NC" };
    let (closed, action) = ui_kit::Window::new(egui::Id::unique("solidjak_manual_nc_17"), "cam_nc_program", title)
        .cards(1.75)
        .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-12.0, top))
        .max_body_height(crate::manufacture_panel::room_below(ctx, top))
        .fields()
        .actions("OK", "Abbrechen", None)
        .show(ctx, true, |ui| {
            if let Some(e) = &d.error {
                ui_kit::text(ui, e, ui_kit::Text::Error("cam_manual_error"));
            }
            ui_kit::section(ui, "cam_manual_kind", "Manuelle NC", true, |ui| {
                let labels: Vec<&str> = cam::ManualKind::ALL.iter().map(|k| k.label()).collect();
                ui_kit::choice_row(ui, "Art", "cam_manual_kind_choice", &mut d.kind, &labels);
                let k = d.kind();
                let (label, hint) = match k {
                    cam::ManualKind::Stop => (
                        Some("Hinweis (Kommentar)"),
                        "Spindel aus, Z fährt nach Hause, Mach4 wartet auf Zyklusstart. Danach Spindel wieder an und weiter wie nach einem Werkzeugwechsel (erst X/Y, dann Z mit Werkzeuglänge).",
                    ),
                    cam::ManualKind::OptionalStop => (
                        Some("Hinweis (Kommentar)"),
                        "Wie Halt, hält aber nur, wenn in Mach4 „Optional Stop“ (M1) eingeschaltet ist – sonst läuft das Programm weiter (Spindel startet dann neu).",
                    ),
                    cam::ManualKind::Comment => (Some("Kommentar"), "Steht als (KOMMENTAR) im G-Code – in Mach4 beim Abarbeiten im G-Code-Fenster zu sehen."),
                    cam::ManualKind::Dwell => (None, "G4 P… – die Maschine wartet so viele Sekunden, die Spindel läuft weiter (z. B. bis sie auf Drehzahl ist)."),
                    cam::ManualKind::PassThrough => (
                        Some("G-Code (eine Zeile je Befehl)"),
                        "Wird ungeprüft genau so in den G-Code geschrieben – nur, wenn du weißt, was die Zeilen tun. Die Simulation liest sie mit.",
                    ),
                };
                if let Some(label) = label {
                    ui_kit::row(ui, label, |ui| {
                        let multi = k == cam::ManualKind::PassThrough;
                        let edit = if multi { egui::TextEdit::multiline(&mut d.text).desired_rows(4).code_editor() } else { egui::TextEdit::singleline(&mut d.text) };
                        ui.add(edit.desired_width(240.0));
                    });
                }
                if k == cam::ManualKind::Dwell {
                    ui_kit::row(ui, "Verweilzeit", |ui| {
                        ui.add(egui::TextEdit::singleline(&mut d.seconds).desired_width(60.0));
                        ui.weak("s");
                    });
                }
                ui_kit::text(ui, hint, ui_kit::Text::Hint("cam_manual_hint"));
                if !d.place.is_empty() {
                    ui_kit::text(ui, &d.place, ui_kit::Text::Hint("cam_manual_place"));
                }
            });
        });
    if closed || matches!(action, ui_kit::Action::Cancel) {
        return Manual::Close;
    }
    if matches!(action, ui_kit::Action::Ok) {
        match d.params() {
            Ok(p) => return Manual::Ok(p),
            Err(e) => d.error = Some(e),
        }
    }
    Manual::Nothing
}

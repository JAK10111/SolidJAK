//! 23: „WKS antasten“ – der Dialog: was gemessen wird, wo es am Teil liegt, dazu das Makro für
//! Mach4 (Kern: `cam::probe`). Ändert nichts am Programm.

use serde_json::{Value, json};
use solidcraft_engine::cam;
use solidcraft_engine::cam::probe::{ProbeParams, ProbeWhat};

use crate::SolveApp;
use crate::ui_kit;

const CORNERS: [(&str, &str); 4] = [("front_left", "Vorne links"), ("front_right", "Vorne rechts"), ("back_left", "Hinten links"), ("back_right", "Hinten rechts")];

#[derive(Clone, Debug, Default)]
pub struct ProbeDialog {
    /// Index in [`ProbeWhat::ALL`].
    pub what: usize,
    pub corner: usize,
    pub at: [String; 3],
    pub ball: String,
    pub plate: String,
    pub search: String,
    pub feed: String,
    pub slow: String,
    pub error: Option<String>,
    /// Zu welchen Werten Makro und Schritte gehören.
    made: Option<Value>,
    code: String,
    before: Vec<String>,
    wcs: u64,
}

fn de(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').replace('.', ",")
}

impl ProbeDialog {
    pub fn new(app: &SolveApp) -> ProbeDialog {
        let mut d = ProbeDialog { what: 1, ..Default::default() };
        let su = app.session.cam.as_ref().map(|c| c.program.setup.clone()).unwrap_or_else(|| cam::Setup::new("Setup1", [100.0, 100.0, 20.0]));
        let p = ProbeParams::new(ProbeWhat::Corner, &su);
        (d.ball, d.plate, d.search, d.feed, d.slow) = (de(p.ball), de(p.plate), de(p.search), de(p.feed), de(p.slow));
        d.place(app);
        d
    }

    fn what(&self) -> ProbeWhat {
        ProbeWhat::ALL[self.what.min(ProbeWhat::ALL.len() - 1)]
    }

    /// Lage der Messstelle aus dem Rohteil des Setups (Ecke, Mitte, Oberseite).
    fn place(&mut self, app: &SolveApp) {
        let Some(st) = app.session.cam.as_ref() else { return };
        let s = &st.program.setup.stock;
        let (right, back) = (self.corner % 2 == 1, self.corner >= 2);
        let xy = if self.what() == ProbeWhat::Hole {
            [(s.min[0] + s.max[0]) / 2.0, (s.min[1] + s.max[1]) / 2.0]
        } else {
            [if right { s.max[0] } else { s.min[0] }, if back { s.max[1] } else { s.min[1] }]
        };
        self.at = [de(xy[0]), de(xy[1]), de(s.top())];
    }

    /// Die Werte für `cam.probe_wcs`.
    pub fn params(&self) -> Result<Value, String> {
        let n = |text: &str, label: &str| ui_kit::parse_number(text.trim()).ok_or_else(|| format!("{label}: „{}“ ist keine Zahl", text.trim()));
        let mut p = json!({
            "what": self.what().key(),
            "search": n(&self.search, "Suchweg")?,
            "feed": n(&self.feed, "Vorschub Suchen")?,
            "slow": n(&self.slow, "Vorschub Messen")?,
        });
        match self.what() {
            ProbeWhat::Plate => {
                p["z"] = json!(n(&self.at[2], "Oberseite Z")?);
                p["plate"] = json!(n(&self.plate, "Plattendicke")?);
            }
            w => {
                if w == ProbeWhat::Corner {
                    p["corner"] = json!(CORNERS[self.corner.min(3)].0);
                    p["ball"] = json!(n(&self.ball, "Kugel-Ø")?);
                }
                p["x"] = json!(n(&self.at[0], "Liegt bei X")?);
                p["y"] = json!(n(&self.at[1], "Liegt bei Y")?);
            }
        }
        Ok(p)
    }

    /// Makro und Schritte zu den jetzigen Werten (nur neu, wenn sich etwas geändert hat).
    fn refresh(&mut self, app: &mut SolveApp) {
        let p = match self.params() {
            Ok(p) => p,
            Err(e) => {
                self.code.clear();
                self.before.clear();
                (self.error, self.made) = (Some(e), None);
                return;
            }
        };
        if self.made.as_ref() == Some(&p) {
            return;
        }
        match app.run("cam.probe_wcs", p.clone()) {
            Ok(v) => {
                self.code = v["content"].as_str().unwrap_or_default().to_string();
                self.before = v["before"].as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_string)).collect()).unwrap_or_default();
                self.wcs = v["wcs"].as_u64().unwrap_or(54);
                self.error = None;
            }
            Err(e) => {
                self.code.clear();
                self.before.clear();
                self.error = Some(e);
            }
        }
        self.made = Some(p);
    }
}

pub enum Probe {
    Nothing,
    Close,
    /// Makro speichern (`cam.probe_wcs` mit diesen Werten und dem gewählten Pfad).
    Save(Value),
}

pub fn show(ctx: &egui::Context, app: &mut SolveApp, d: &mut ProbeDialog, screen_top: f32) -> Probe {
    d.refresh(app);
    let top = screen_top.max(150.0) + 10.0;
    let (closed, action) = ui_kit::Window::new(egui::Id::unique("solidjak_probe_23"), "cam_probe", "WKS ANTASTEN")
        .cards(1.75)
        .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-12.0, top))
        .max_body_height(crate::manufacture_panel::room_below(ctx, top))
        .fields()
        .actions("Vorlage speichern …", "Schließen", None)
        .show(ctx, d.error.is_none(), |ui| {
            if let Some(e) = &d.error {
                ui_kit::text(ui, e, ui_kit::Text::Error("cam_probe_error"));
            }
            ui_kit::text(
                ui,
                "Gesperrte Vorlage für Mach4. Ohne geprüfte Stillstandsrückmeldung, Tasterprüfung und Bearbeitungssperre startet keine Messfahrt. Siehe ANTASTEN.md.",
                ui_kit::Text::Note("cam_probe_warn"),
            );
            let mut moved = false;
            ui_kit::section(ui, "cam_probe_what", "Messen", true, |ui| {
                let labels: Vec<&str> = ProbeWhat::ALL.iter().map(|w| w.label()).collect();
                let before = (d.what, d.corner);
                ui_kit::choice_row(ui, "Was", "cam_probe_what_choice", &mut d.what, &labels);
                if d.what() == ProbeWhat::Corner {
                    ui_kit::choice_row(ui, "Ecke", "cam_probe_corner", &mut d.corner, &CORNERS.map(|c| c.1));
                }
                moved = before != (d.what, d.corner);
                ui_kit::row(ui, "Nullpunkt", |ui| {
                    ui.label(format!("G{} (aus dem Setup)", d.wcs));
                });
            });
            ui_kit::section(ui, "cam_probe_at", "Wo liegt die Stelle im Setup?", true, |ui| {
                let mut row = |ui: &mut egui::Ui, label: &str, i: usize| {
                    ui_kit::row(ui, label, |ui| {
                        ui.add(egui::TextEdit::singleline(&mut d.at[i]).desired_width(70.0));
                        ui.weak("mm");
                    });
                };
                if ProbeWhat::ALL[d.what.min(2)] == ProbeWhat::Plate {
                    row(ui, "Oberseite Z", 2);
                } else {
                    row(ui, "X", 0);
                    row(ui, "Y", 1);
                }
                ui_kit::text(ui, "Vorgeschlagen aus dem Rohteil. Nullpunkt genau an dieser Stelle = 0.", ui_kit::Text::Hint("cam_probe_at_hint"));
            });
            ui_kit::section(ui, "cam_probe_values", "Taster", true, |ui| {
                let what = d.what();
                let row = |ui: &mut egui::Ui, label: &str, v: &mut String, unit: &str| {
                    ui_kit::row(ui, label, |ui| {
                        ui.add(egui::TextEdit::singleline(v).desired_width(70.0));
                        ui.weak(unit);
                    });
                };
                match what {
                    ProbeWhat::Plate => row(ui, "Plattendicke", &mut d.plate, "mm"),
                    ProbeWhat::Corner => row(ui, "Kugel-Ø", &mut d.ball, "mm"),
                    ProbeWhat::Hole => {}
                }
                row(ui, "Suchweg", &mut d.search, "mm");
                row(ui, "Vorschub Suchen", &mut d.feed, "mm/min");
                row(ui, "Vorschub Messen", &mut d.slow, "mm/min");
            });
            ui_kit::section(ui, "cam_probe_steps", "Voraussetzungen der Vorlage", true, |ui| {
                for (i, s) in d.before.iter().enumerate() {
                    ui.add(egui::Label::new(format!("{}. {s}", i + 1)).wrap());
                }
            });
            ui_kit::section(ui, "cam_probe_code", "Makro ansehen", false, |ui| {
                egui::ScrollArea::both().id_salt("cam_probe_code_scroll").max_height(260.0).show(ui, |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(&d.code).monospace()).extend());
                });
            });
            if moved {
                d.place(app);
            }
        });
    match action {
        ui_kit::Action::Ok => match d.params() {
            Ok(p) if d.error.is_none() => Probe::Save(p),
            Ok(_) => Probe::Nothing,
            Err(e) => {
                d.error = Some(e);
                Probe::Nothing
            }
        },
        ui_kit::Action::Cancel => Probe::Close,
        _ if closed => Probe::Close,
        _ => Probe::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dialog_makes_the_macro_and_leaves_the_program_alone() {
        let mut s = solidcraft_engine::Session::default();
        s.execute("solid.box", &json!({"length": 100, "width": 50, "height": 10})).expect("box");
        let mut app = SolveApp::new(s, Default::default());
        app.run("cam.setup", json!({"body": "Body1", "stock": {"mode": "relative_box", "offset_mode": "none"}, "origin": {"mode": "stock_box_point", "point": [0, 0, 2]}})).expect("setup");
        let before = app.session.cam.as_ref().map(|c| c.program.clone());
        let mut d = ProbeDialog::new(&app);
        d.refresh(&mut app);
        assert!(d.error.is_none() && d.code.contains("function m1031()") && d.before.len() >= 3, "{:?}", d.error);
        assert_eq!((d.at[0].as_str(), d.at[1].as_str()), ("0", "0"));
        // Hinten rechts: X 100, Y 50.
        d.corner = 3;
        d.place(&app);
        d.refresh(&mut app);
        assert_eq!((d.at[0].as_str(), d.at[1].as_str()), ("100", "50"));
        assert!(d.code.contains("(102)") && d.code.contains("(52)"), "{}", d.code);
        d.what = 2;
        d.place(&app);
        assert_eq!((d.at[0].as_str(), d.at[1].as_str()), ("50", "25"));
        d.search = "abc".into();
        d.refresh(&mut app);
        assert!(d.error.as_deref().is_some_and(|e| e.contains("keine Zahl")));
        d.search = "10".into();
        d.refresh(&mut app);
        assert!(d.error.is_none());
        assert_eq!(app.session.cam.as_ref().map(|c| c.program.clone()), before);
    }
}

//! Solid JAK 17, Teil 3: der Postprozess-Dialog wie Fusion – Post, Programmnummer, -name und
//! Kommentar, mehrere Setups in einer Datei, die Dateien – und (besser als Fusion, wo man dafür
//! einen Editor öffnen muss) der G-Code gleich im Dialog zum Durchsehen, mit Zeilennummern.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use egui::Color32;
use serde_json::{Value, json};

use crate::SolveApp;
use crate::ui_kit;

/// Der offene Dialog.
#[derive(Clone, Debug, Default)]
pub struct PostDialog {
    pub number: String,
    pub name: String,
    pub comment: String,
    /// Alle Setups (mit Bearbeitungen) in einer Datei.
    pub all_setups: bool,
    /// Wie viele Setups es gibt, und wie das aktive heißt.
    pub setups: usize,
    pub active_name: String,
    /// Die Dateien der Vorschau: Name, Inhalt, Zeilen.
    pub files: Vec<(String, String, usize)>,
    pub warnings: Vec<String>,
    /// Welche Datei die Vorschau zeigt.
    pub shown: usize,
    pub error: Option<String>,
    /// Programmangaben geändert: beim nächsten Bild speichern und neu ausgeben.
    pub stale: bool,
    /// 19: „Zeilennummern“ (N1, N2 … = Zeile in der Datei), Einstellung des Posts.
    pub line_numbers: bool,
    /// 25: die Angaben, wie sie im NC-Programm stehen (nur echte Änderungen speichern).
    stored: [String; 3],
    /// 25: Rechnen und Prüfen läuft im Hintergrund; wahr, wenn es fertig ist.
    working: Option<Arc<AtomicBool>>,
    /// 25: „Speichern unter …“ gedrückt, während noch gerechnet wird.
    save_when_done: bool,
    /// 26: was an der Fräse stimmen muss, passend zu `files`.
    points: Vec<Point>,
    /// 26: die Checkliste vor dem Speichern ist offen.
    asking: bool,
    /// 26: das Programm, zu dem `files` und `points` gehören.
    stamp: u64,
    /// 27: nach einem Fräserbruch nur den Rest ausgeben.
    resume: Option<Resume>,
    /// 27: die Dateien des ganzen Programms (mit einer Datei je Werkzeug gilt die Zeile in einer).
    originals: Vec<String>,
}

/// 27: ab wo es nach einem Fräserbruch weitergeht.
#[derive(Clone, Debug)]
struct Resume {
    /// Zeile (N …), wie sie Mach4 gezeigt hat, oder aus der Simulation.
    line: String,
    file: usize,
    simulated: bool,
    /// So viel vorher anfangen, mm.
    back: String,
    /// Was gerade ausgegeben ist (nur bei echten Änderungen neu rechnen).
    shown: Option<Value>,
    /// Was dabei herauskam: Bearbeitung, Werkzeug, Zeile, Stelle.
    found: Option<String>,
}

impl Resume {
    fn new(line: String, simulated: bool) -> Resume {
        Resume { line, file: 0, simulated, back: "5".into(), shown: None, found: None }
    }

    /// `None`: noch keine Zeile eingegeben.
    fn params(&self) -> Result<Option<Value>, String> {
        let text = self.line.trim().trim_start_matches(['N', 'n']).trim();
        if text.is_empty() {
            return Ok(None);
        }
        let line: usize = text.parse().ok().filter(|n| *n > 0).ok_or_else(|| format!("Zeile: „{}“ ist keine Zeilennummer", self.line.trim()))?;
        let back = ui_kit::parse_number(self.back.trim()).filter(|b| (0.0..=1000.0).contains(b)).ok_or("Vorher anfangen: 0 bis 1000 mm")?;
        Ok(Some(json!({"line": line, "file": self.file, "simulated": self.simulated, "back": back})))
    }
}

/// 26: ein Punkt der Checkliste vor dem Speichern.
#[derive(Clone, Debug)]
struct Point {
    setup: String,
    title: String,
    lines: Vec<String>,
    attention: bool,
    ticked: bool,
}

/// Die Checkliste aus der Antwort von `cam.post`.
fn points(v: &Value) -> Vec<Point> {
    let texts = |v: &Value| v.as_array().map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    list(&v["checklist"])
        .iter()
        .flat_map(|s| {
            let setup = s["setup"].as_str().unwrap_or_default().to_string();
            list(&s["points"]).into_iter().map(move |p| Point {
                setup: setup.clone(),
                title: p["title"].as_str().unwrap_or_default().to_string(),
                lines: texts(&p["lines"]),
                attention: p["attention"].as_bool().unwrap_or_default(),
                ticked: false,
            })
        })
        .collect()
}

/// 27: wo es weitergeht, in einem Satz.
fn found(v: &Value) -> Option<String> {
    let at = v["at"].as_array()?;
    let c = |i: usize| crate::manufacture_panel::num_text(at.get(i).and_then(Value::as_f64).unwrap_or_default());
    Some(format!(
        "Weiter bei „{}“ mit T{} {}, ab der alten Zeile N{}. Das Werkzeug geht bei X {} Y {} hinunter auf Z {}.",
        v["name"].as_str()?.trim_end_matches(" (weiter)"),
        v["tool"],
        v["tool_description"].as_str().unwrap_or_default(),
        v["line"],
        c(0),
        c(1),
        c(2)
    ))
}

/// So lange wartet der Dialog auf ein schnelles Ergebnis, bevor er „wird gerechnet“ zeigt.
const QUICK: Duration = Duration::from_millis(if cfg!(test) { 120_000 } else { 200 });

/// Setzt die Marke auch dann, wenn die Rechnung abbricht.
struct Done(Arc<AtomicBool>);

impl Drop for Done {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

impl PostDialog {
    pub fn open(app: &mut SolveApp) -> PostDialog {
        let mut d = PostDialog::default();
        if let Ok(v) = app.run("cam.nc_program", json!({})) {
            d.number = v["number"].as_u64().map(|n| n.to_string()).unwrap_or_default();
            d.name = v["program_name"].as_str().unwrap_or_default().to_string();
            d.comment = v["comment"].as_str().unwrap_or_default().to_string();
        }
        d.stored = d.texts();
        d.line_numbers = app.run("cam.machine_library", json!({})).ok().and_then(|v| v["post"]["line_numbers"].as_bool()).unwrap_or(true);
        if let Ok(v) = app.run("cam.setups", json!({})) {
            let list = v["setups"].as_array().cloned().unwrap_or_default();
            d.setups = list.len();
            d.active_name = list.iter().find(|s| s["active"].as_bool() == Some(true)).and_then(|s| s["name"].as_str()).unwrap_or("Setup1").to_string();
        }
        d.refresh(app);
        d
    }

    /// 27: der Dialog mit „Weitermachen ab“ an der Stelle der Simulation.
    pub fn open_at(app: &mut SolveApp, line: usize) -> PostDialog {
        let mut d = PostDialog::open(app);
        d.resume = Some(Resume::new(line.to_string(), true));
        d.refresh(app);
        d
    }

    /// 27: die Angaben für `cam.post` (ohne Pfad), oder was noch fehlt.
    fn params(&self) -> Result<Value, String> {
        let mut p = json!({"setups": self.setups_param()});
        if let Some(r) = &self.resume {
            p["resume"] = r.params()?.ok_or("Trag die Zeile ein, bei der der Fräser gebrochen ist.")?;
        }
        Ok(p)
    }

    fn setups_param(&self) -> &'static str {
        if self.all_setups && self.setups > 1 { "all" } else { "active" }
    }

    fn texts(&self) -> [String; 3] {
        [self.number.clone(), self.name.clone(), self.comment.clone()]
    }

    /// Gibt neu aus (ohne zu speichern) für die Vorschau. 25: Rechnen und Prüfen dauern bei
    /// 3D-Bahnen bis zu einer Minute und laufen darum im Hintergrund.
    pub fn refresh(&mut self, app: &mut SolveApp) {
        self.files.clear();
        self.warnings.clear();
        self.points.clear();
        self.error = None;
        self.working = None;
        if let Some(r) = &mut self.resume {
            (r.shown, r.found) = (r.params().ok().flatten(), None);
        }
        let job = self.params().and_then(|p| {
            let resume = serde_json::from_value(p["resume"].clone()).unwrap_or_default();
            solidcraft_engine::cmd::manufacture::post_job(&mut app.session, self.setups_param() == "all", resume)
        });
        let job = match job {
            Ok(job) => job,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        let flag = Arc::new(AtomicBool::new(false));
        let done = Done(flag.clone());
        // Das Ergebnis merkt sich der Kern; `cam.post` in `collect` holt es dort ab.
        let work = move || {
            let _done = done;
            let _ = job.run();
        };
        #[cfg(target_arch = "wasm32")]
        work();
        #[cfg(not(target_arch = "wasm32"))]
        if let Err(e) = std::thread::Builder::new().name("nc post".into()).stack_size(16 << 20).spawn(work) {
            self.error = Some(e.to_string());
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let since = std::time::Instant::now();
            while !flag.load(Ordering::Acquire) && since.elapsed() < QUICK {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        self.working = Some(flag);
        self.poll(app);
    }

    /// Holt das Ergebnis ab, sobald es da ist.
    fn poll(&mut self, app: &mut SolveApp) {
        if self.working.as_ref().is_some_and(|f| f.load(Ordering::Acquire)) {
            self.working = None;
            self.collect(app);
        }
    }

    fn collect(&mut self, app: &mut SolveApp) {
        match self.params().and_then(|p| app.run("cam.post", p)) {
            Ok(v) => {
                self.files = v["files"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .map(|f| (f["name"].as_str().unwrap_or("").to_string(), f["content"].as_str().unwrap_or("").to_string(), f["lines"].as_u64().unwrap_or(0) as usize))
                            .collect()
                    })
                    .unwrap_or_default();
                self.warnings = v["warnings"].as_array().map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
                self.points = points(&v);
                match &mut self.resume {
                    None => self.originals = self.files.iter().map(|f| f.0.clone()).collect(),
                    Some(r) => r.found = found(&v["resume"]),
                }
                self.stamp = crate::manufacture_panel::program_stamp(app);
                self.shown = self.shown.min(self.files.len().saturating_sub(1));
                self.error = None;
            }
            Err(e) => {
                self.files.clear();
                self.warnings.clear();
                self.error = Some(e);
            }
        }
    }

    fn save(&self) -> Post {
        match (self.files.first(), self.params()) {
            (Some(f), Ok(p)) => Post::Save(p, f.0.clone()),
            _ => Post::Nothing,
        }
    }

    /// Programmnummer, -name und Kommentar ins NC-Programm.
    fn store(&mut self, app: &mut SolveApp) {
        let mut p = json!({"program_name": self.name, "comment": self.comment});
        match self.number.trim().parse::<u64>() {
            Ok(n) if (1..=99_999).contains(&n) => p["number"] = json!(n),
            _ => {
                self.error = Some("Programmnummer: 1 bis 99999".into());
                return;
            }
        }
        if let Err(e) = app.run("cam.nc_program", p) {
            self.error = Some(e);
            return;
        }
        self.stored = self.texts();
        self.refresh(app);
    }
}

/// Was der Dialog will.
pub enum Post {
    Nothing,
    Close,
    /// Speichern unter … (Angaben für `cam.post`, vorgeschlagener Dateiname).
    Save(Value, String),
}

/// Zeigt den Dialog. `screen_top`: Oberkante des Ansichtsbereichs.
pub fn show(ctx: &egui::Context, app: &mut SolveApp, d: &mut PostDialog, screen_top: f32) -> Post {
    if d.stale {
        d.stale = false;
        d.store(app);
    }
    d.poll(app);
    if d.working.is_some() {
        ctx.request_repaint_after(Duration::from_millis(100));
    }
    // 26: Programm inzwischen geändert (Rückgängig, Steuerung von außen): neu rechnen, bevor
    // etwas abgehakt oder gespeichert wird, das nicht mehr stimmt.
    if d.working.is_none() && !d.files.is_empty() && d.stamp != crate::manufacture_panel::program_stamp(app) {
        d.asking = false;
        d.refresh(app);
    }
    if d.asking {
        return checklist(ctx, app, d, screen_top);
    }
    let mut out = Post::Nothing;
    let mut left_field = false;
    let mut left_resume = false;
    let mut refresh = false;
    let top = screen_top.max(150.0) + 10.0;
    let (closed, action) = ui_kit::Window::new(egui::Id::unique("solidjak_post_dialog_17"), "cam_post", "POSTPROZESS")
        .cards(1.75)
        .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-12.0, top))
        .max_body_height(crate::manufacture_panel::room_below(ctx, top))
        .fields()
        .actions("Speichern unter …", "Abbrechen", None)
        .show(ctx, (!d.files.is_empty() || d.working.is_some()) && d.error.is_none(), |ui| {
            if d.working.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(if d.save_when_done { "Wird geprüft. Danach öffnet sich das Speichern-Fenster." } else { "Bahnen werden gerechnet und geprüft. Bei 3D kann das eine Minute dauern." });
                });
            }
            if let Some(e) = &d.error {
                ui_kit::text(ui, e, ui_kit::Text::Error("cam_post_error"));
            }
            ui_kit::section(ui, "cam_post_post", "Post", true, |ui| {
                ui_kit::row(ui, "Post", |ui| {
                    ui.label("Mach4");
                });
                ui_kit::row(ui, "Dateiendung", |ui| {
                    ui.label(d.files.first().and_then(|f| f.0.rsplit('.').next()).map_or(".tap".to_string(), |e| format!(".{e}")));
                });
                // 19 (JAK 07.12.): N1, N2 … = Zeile in der Datei – bewegt nichts.
                let mut on = d.line_numbers;
                ui_kit::row(ui, "Zeilennummern", |ui| {
                    ui.add(egui::Checkbox::without_text(&mut on));
                });
                if on != d.line_numbers {
                    match app.run("cam.machine_library", json!({"post": {"line_numbers": on}})) {
                        Ok(_) => {
                            d.line_numbers = on;
                            refresh = true;
                        }
                        Err(e) => d.error = Some(e),
                    }
                }
                ui_kit::text(
                    ui,
                    "N1, N2, … vor jeder Zeile = die Zeile in der Datei. So findest du eine Zeile, die Mach4 anzeigt, hier wieder. Die Nummern bewegen nichts.",
                    ui_kit::Text::Hint("cam_post_line_numbers_hint"),
                );
            });
            ui_kit::section(ui, "cam_post_program", "Programm", true, |ui| {
                for (label, value, w) in [("Programmnummer", &mut d.number, 80.0), ("Programmname", &mut d.name, 240.0), ("Kommentar", &mut d.comment, 240.0)] {
                    ui_kit::row(ui, label, |ui| {
                        if ui.add(egui::TextEdit::singleline(value).desired_width(w)).lost_focus() {
                            left_field = true;
                        }
                    });
                }
                ui_kit::text(ui, "Die Nummer (und der Kommentar) stehen am Anfang des G-Codes, Nummer und Name im Dateinamen.", ui_kit::Text::Hint("cam_post_program_hint"));
            });
            if d.setups > 1 {
                ui_kit::section(ui, "cam_post_setups", "Setups", true, |ui| {
                    let one = format!("Nur das aktive Setup ({})", d.active_name);
                    let all = format!("Alle {} Setups in einer Datei", d.setups);
                    if ui.radio(!d.all_setups, one).clicked() && d.all_setups {
                        d.all_setups = false;
                        d.resume = None;
                        refresh = true;
                    }
                    if ui.radio(d.all_setups, all).clicked() && !d.all_setups {
                        d.all_setups = true;
                        d.resume = None;
                        refresh = true;
                    }
                    ui_kit::text(
                        ui,
                        "Zwischen zwei Setups: Spindel aus, Z und X/Y nach Hause, Hinweis wie das Teil liegen muss, Halt (M0). Umspannen, Nullpunkt setzen, Zyklusstart.",
                        ui_kit::Text::Hint("cam_post_setups_hint"),
                    );
                });
            }
            ui_kit::section(ui, "cam_post_resume", "Nach einem Fräserbruch", d.resume.is_some(), |ui| {
                let (changed, left) = resume_fields(ui, d);
                refresh |= changed;
                left_resume |= left;
            });
            ui_kit::section(ui, "cam_post_files", "Dateien", true, |ui| {
                for (i, (name, _, lines)) in d.files.iter().enumerate() {
                    if ui.selectable_label(d.shown == i, format!("{name}  ·  {lines} Zeilen")).clicked() {
                        d.shown = i;
                    }
                }
                if d.files.len() > 1 {
                    ui_kit::text(ui, "Eigene Datei je Werkzeug (Maschinenbibliothek → Werkzeugwechsel): Alle Dateien kommen gemeinsam in einen neuen Unterordner mit der Endung .NC.", ui_kit::Text::Hint("cam_post_files_hint"));
                }
            });
            if !d.warnings.is_empty() {
                ui_kit::section(ui, "cam_post_warn", "Hinweise", true, |ui| {
                    for w in &d.warnings {
                        ui.add(egui::Label::new(egui::RichText::new(format!("⚠ {w}")).color(Color32::from_rgb(230, 170, 40))).wrap());
                    }
                });
            }
            ui_kit::section(ui, "cam_post_code", "G-Code-Vorschau", true, |ui| {
                let Some((name, code, _)) = d.files.get(d.shown) else { return };
                ui.horizontal(|ui| {
                    ui.weak(name.as_str());
                    if ui.small_button("Kopieren").on_hover_text("Den ganzen G-Code in die Zwischenablage").clicked() {
                        ui.ctx().copy_text(code.clone());
                    }
                });
                let lines: Vec<&str> = code.lines().collect();
                let width = lines.len().to_string().len();
                let font = egui::TextStyle::Monospace.resolve(ui.style());
                let row = ui.fonts_mut(|f| f.row_height(&font));
                let (normal, weak) = (ui.visuals().text_color(), ui.visuals().weak_text_color());
                // Eine Zeile = ein Text (Nummer + Code), ohne Feld-Abstände: so passt die
                // Zeilenhöhe zum Rollen, auch bei 100 000 Zeilen flüssig.
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    egui::Frame::NONE.fill(ui.visuals().extreme_bg_color).corner_radius(4.0).inner_margin(6.0).show(ui, |ui| {
                        egui::ScrollArea::both().id_salt("cam_post_code_scroll").max_height(340.0).auto_shrink([false, true]).show_rows(ui, row, lines.len(), |ui, range| {
                            for i in range {
                                let l = lines[i];
                                // 19: die Farbe nach dem Satz ohne Zeilennummer.
                                let c = l.strip_prefix('N').and_then(|r| r.split_once(' ')).filter(|(n, _)| n.chars().all(|ch| ch.is_ascii_digit())).map_or(l, |(_, rest)| rest);
                                let color = if c.starts_with('(') {
                                    Color32::from_rgb(110, 170, 110)
                                } else if c.starts_with("M0") || c.split_whitespace().any(|w| w == "M6") {
                                    Color32::from_rgb(240, 170, 60)
                                } else {
                                    normal
                                };
                                let mut job = egui::text::LayoutJob::default();
                                job.append(&format!("{:>width$}  ", i + 1), 0.0, egui::TextFormat::simple(font.clone(), weak));
                                job.append(l, 0.0, egui::TextFormat::simple(font.clone(), color));
                                ui.add(egui::Label::new(job).extend());
                            }
                        });
                    });
                });
                ui_kit::text(ui, "Die Prüfung beruht auf dem Maschinenmodell. Reale Nullpunkte, Werkzeuglängen und Aufspannung sind nicht gemessen.", ui_kit::Text::Hint("cam_post_code_hint"));
            });
        });
    // Nur neu ausgeben, wenn wirklich etwas anderes dasteht: sonst ginge der Klick auf
    // „Speichern unter …“ verloren, der das Feld verlässt.
    let ok = matches!(action, ui_kit::Action::Ok);
    if (left_resume || ok) && d.resume.as_ref().is_some_and(|r| r.params().ok().flatten() != r.shown) {
        refresh = true;
    }
    if (left_field || ok) && d.stored != d.texts() {
        d.store(app);
    } else if refresh {
        d.refresh(app);
    }
    if closed || matches!(action, ui_kit::Action::Cancel) {
        return Post::Close;
    }
    d.save_when_done = (d.save_when_done || ok) && d.error.is_none();
    if d.save_when_done && d.working.is_none() && !d.files.is_empty() {
        d.save_when_done = false;
        // 26: erst fragen; Warnungen auch dann zeigen, wenn die Fragen abgeschaltet sind.
        if app.preferences.cam_checklist || !d.warnings.is_empty() {
            d.asking = true;
            d.points.iter_mut().for_each(|p| p.ticked = false);
            ctx.request_repaint();
        } else {
            out = d.save();
        }
    }
    out
}

/// 27: die Felder zum Weitermachen nach einem Fräserbruch. Zurück: neu ausgeben? Feld verlassen?
fn resume_fields(ui: &mut egui::Ui, d: &mut PostDialog) -> (bool, bool) {
    let mut on = d.resume.is_some();
    ui.checkbox(&mut on, "Nur den Rest ab einer Stelle ausgeben");
    if on != d.resume.is_some() {
        d.resume = on.then(|| Resume::new(String::new(), false));
        return (true, false);
    }
    let files = d.originals.clone();
    let Some(r) = &mut d.resume else {
        ui_kit::text(ui, "Der Fräser ist mitten im Programm gebrochen? Hier bekommst du ein neues Programm, das kurz vor der Bruchstelle weitermacht. Starte in Mach4 nicht selbst mitten im alten Programm.", ui_kit::Text::Hint("cam_post_resume_off"));
        return (false, false);
    };
    let (mut changed, mut left) = (false, false);
    if files.len() > 1 && !r.simulated {
        let names: Vec<&str> = files.iter().map(String::as_str).collect();
        let was = r.file;
        ui_kit::choice_row(ui, "Welche Datei lief?", "cam_post_resume_file", &mut r.file, &names);
        changed = r.file != was;
    }
    ui_kit::row(ui, if r.simulated { "Zeile aus der Simulation" } else { "Zeile aus Mach4 (N …)" }, |ui| {
        left |= ui.add(egui::TextEdit::singleline(&mut r.line).desired_width(80.0).hint_text("z. B. 1234")).lost_focus();
    });
    ui_kit::row(ui, "Vorher anfangen", |ui| {
        left |= ui.add(egui::TextEdit::singleline(&mut r.back).desired_width(60.0)).lost_focus();
        ui.weak("mm");
    });
    if let Some(f) = &r.found {
        ui_kit::text(ui, f, ui_kit::Text::Note("cam_post_resume_found"));
    }
    ui_kit::text(
        ui,
        "Nimm die Zeile, bei der der Fräser gebrochen ist, im Zweifel eine frühere: Fertige Stellen noch einmal abzufahren schadet nicht. Eine zu späte Stelle fährt ins volle Material. Oder in der Simulation an die Stelle spielen und dort „Ab hier weitermachen“ drücken.",
        ui_kit::Text::Hint("cam_post_resume_hint"),
    );
    (changed, left)
}

/// 26 (JAK): vor „Speichern unter …“ – stimmt das alles mit der Fräse überein?
fn checklist(ctx: &egui::Context, app: &mut SolveApp, d: &mut PostDialog, screen_top: f32) -> Post {
    let ask = app.preferences.cam_checklist;
    let top = screen_top.max(150.0) + 10.0;
    let mut on = ask;
    let orange = Color32::from_rgb(230, 170, 40);
    let ready = !ask || d.points.iter().all(|p| p.ticked);
    let title = if ask { "STIMMT DAS MIT DEINER FRÄSE ÜBEREIN?" } else { "WARNUNGEN VOR DEM SPEICHERN" };
    let (closed, action) = ui_kit::Window::new(egui::Id::unique("solidjak_post_checklist"), "cam_post", title)
        .cards(1.75)
        .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-12.0, top))
        .max_body_height(crate::manufacture_panel::room_below(ctx, top))
        .actions("Speichern unter …", "Zurück", None)
        .show(ctx, ready, |ui| {
            if !d.warnings.is_empty() {
                ui_kit::section(ui, "cam_check_warnings", "Warnungen", true, |ui| {
                    for w in &d.warnings {
                        ui.add(egui::Label::new(egui::RichText::new(format!("⚠ {w}")).color(orange)).wrap());
                    }
                });
            }
            if ask {
                ui_kit::text(ui, "Schau an der Maschine nach und hake ab, was stimmt. Danach kannst du speichern.", ui_kit::Text::Note("cam_check_intro"));
                let mut from = 0;
                while from < d.points.len() {
                    let setup = d.points[from].setup.clone();
                    let to = d.points[from..].iter().position(|p| p.setup != setup).map_or(d.points.len(), |n| from + n);
                    let group = &mut d.points[from..to];
                    ui_kit::section(ui, ("cam_check_setup", from), &setup, true, |ui| {
                        for p in group {
                            let r = ui.checkbox(&mut p.ticked, egui::RichText::new(p.title.as_str()).strong());
                            crate::scenario::publish_target(&format!("cam:check:{setup}:{}", p.title), r.rect);
                            ui.indent(("cam_check", p.title.as_str()), |ui| {
                                for l in &p.lines {
                                    let t = egui::RichText::new(l.as_str());
                                    ui.add(egui::Label::new(if p.attention { t.color(orange) } else { t }).wrap());
                                }
                            });
                            ui.add_space(6.0);
                        }
                    });
                    from = to;
                }
            }
            ui.checkbox(&mut on, "Vor jedem Speichern fragen (Warnungen kommen immer)");
        });
    app.preferences.cam_checklist = on;
    match action {
        ui_kit::Action::Ok if ready => {
            d.asking = false;
            return d.save();
        }
        ui_kit::Action::Cancel => d.asking = false,
        _ if closed => d.asking = false,
        _ => {}
    }
    Post::Nothing
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::Harness;

    /// Ein Quader mit Planfräsen, der Postprozess-Dialog ist offen.
    fn with_dialog() -> Harness {
        let mut h = Harness::new();
        h.app.run("cam.setup", json!({"size": [60, 30, 10]})).expect("setup");
        let lib = h.app.run("cam.tool_library", json!({})).expect("tools");
        let tool = lib["tools"].as_array().and_then(|t| t.iter().find(|t| t["kind"] == "Schaftfräser" && t["diameter"] == 8.0)).expect("Ø8")["number"].clone();
        h.app.run("cam.face", json!({"tool": tool, "depth": 0.5})).expect("face");
        crate::manufacture_panel::enter_cam(&mut h.app).expect("CAM");
        h.frames(5);
        let d = PostDialog::open(&mut h.app);
        assert!(d.error.is_none() && d.files.len() == 1, "{:?}", d.error);
        h.app.manufacture.as_mut().expect("panel").post_dialog = Some(d);
        h.frames(8);
        h
    }

    fn dialog(h: &mut Harness) -> &mut PostDialog {
        h.app.manufacture.as_mut().and_then(|p| p.post_dialog.as_mut()).expect("Dialog offen")
    }

    fn click_save(h: &mut Harness) {
        let at = h.widget("Speichern unter …").expect("Knopf");
        h.step(&json!({"click": at})).expect("click");
        h.frames(6);
    }

    /// 26: jeder Punkt der Checkliste, dann „Speichern unter …“.
    fn tick_all(h: &mut Harness) {
        assert!(dialog(h).asking, "erst die Checkliste");
        let keys: Vec<String> = dialog(h).points.iter().map(|p| format!("cam:check:{}:{}", p.setup, p.title)).collect();
        assert_eq!(keys.len(), 4, "{keys:?}");
        for k in keys {
            click_save(h);
            assert!(is_open(h) && dialog(h).asking, "Speichern erst, wenn alles abgehakt ist");
            h.step(&json!({"click": {"handle": k}})).expect("Haken");
            h.frames(3);
        }
        assert!(dialog(h).points.iter().all(|p| p.ticked));
        click_save(h);
    }

    /// 26: Checkliste abgeschaltet: ohne Warnung wird gleich gespeichert, mit Warnung kommt sie.
    #[test]
    fn warnings_are_shown_even_with_the_checklist_off() {
        let mut h = with_dialog();
        h.app.preferences.cam_checklist = false;
        dialog(&mut h).warnings.clear();
        click_save(&mut h);
        assert!(!is_open(&h));
        let mut h = with_dialog();
        h.app.preferences.cam_checklist = false;
        dialog(&mut h).warnings = vec!["Planen1: Probe".into()];
        click_save(&mut h);
        assert!(is_open(&h) && dialog(&mut h).asking, "die Warnung muss zu sehen sein");
        click_save(&mut h);
        assert!(!is_open(&h));
    }

    /// 26: ändert sich das Programm bei offener Checkliste, gilt sie nicht mehr.
    #[test]
    fn a_changed_programme_closes_the_checklist() {
        let mut h = with_dialog();
        click_save(&mut h);
        assert!(dialog(&mut h).asking);
        h.app.run("cam.setup", json!({"wcs": 55})).expect("G55");
        h.frames(4);
        let d = dialog(&mut h);
        assert!(!d.asking && d.files[0].1.contains("G55"), "{}", d.files[0].1);
        assert!(d.points[0].lines[0].starts_with("G55"));
    }

    fn is_open(h: &Harness) -> bool {
        h.app.manufacture.as_ref().is_some_and(|p| p.post_dialog.is_some())
    }

    /// 25: der erste Klick auf „Speichern unter …“ zählt, auch gleich nach einem Textfeld.
    #[test]
    fn the_first_click_on_save_counts_after_a_text_field() {
        for change in [false, true] {
            let mut h = with_dialog();
            let field = h.widget("Programmname").expect("Zeile");
            h.step(&json!({"click": [field[0] + 220.0, field[1]]})).expect("click");
            h.frames(3);
            assert!(h.ctx.memory(|m| m.focused().is_some()), "Feld ohne Tastatur");
            if change {
                dialog(&mut h).name = "Neuer Name".into();
                h.frames(1);
            }
            click_save(&mut h);
            tick_all(&mut h);
            assert!(!is_open(&h), "Text geändert {change}: der Klick ging verloren");
            if change {
                assert_eq!(h.app.session.cam.as_ref().map(|c| c.program.name.as_str()), Some("Neuer Name"));
            }
        }
    }

    /// 25: während im Hintergrund gerechnet wird, bleibt der Dialog bedienbar; „Speichern“ wartet.
    #[test]
    fn save_waits_for_the_check_in_the_background() {
        let mut h = with_dialog();
        let flag = Arc::new(AtomicBool::new(false));
        let d = dialog(&mut h);
        d.files.clear();
        d.working = Some(flag.clone());
        h.frames(3);
        click_save(&mut h);
        assert!(is_open(&h) && dialog(&mut h).save_when_done);
        flag.store(true, Ordering::Release);
        h.frames(6);
        assert!(!dialog(&mut h).save_when_done, "nach der Prüfung geht es weiter");
        tick_all(&mut h);
        assert!(!is_open(&h), "nach der Prüfung öffnet sich das Speichern-Fenster");
    }
}

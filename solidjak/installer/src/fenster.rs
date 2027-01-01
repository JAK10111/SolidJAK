//! Das Fenster unter Windows und Linux: dieselben Schritte und Worte wie auf dem Mac
//! (`ui/index.html`), aber selbst gezeichnet. Es braucht so weder Edge noch WebKit auf dem Rechner.
//! Alles darin zeigt nur, was [`setup`] meldet; es rechnet und wartet nichts dazu.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, Color32, FontFamily, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2, vec2};

use crate::os::{self, Res};
use crate::setup::{self, Check, Installed, Places, Step};

const SIZE: Vec2 = vec2(820.0, 540.0);
const BLUE: Color32 = Color32::from_rgb(0x16, 0x68, 0xff);
const SKY: Color32 = Color32::from_rgb(0x35, 0xb4, 0xff);
const GREEN: Color32 = Color32::from_rgb(0x1f, 0xa8, 0x55);
const YELLOW: Color32 = Color32::from_rgb(0xff, 0xd2, 0x1f);
const TEXT: Color32 = Color32::from_rgb(0xf2, 0xf5, 0xfb);
const SOFT: Color32 = Color32::from_rgb(0xb6, 0xc0, 0xd3);
const DARK: Color32 = Color32::from_rgb(0x1d, 0x22, 0x31);
const GREY: Color32 = Color32::from_rgb(0x47, 0x50, 0x69);

const PAGES: [&str; 5] = ["Willkommen", "Was ist neu", "Prüfung vorab", "Installieren", "Fertig"];
const INSTALLING: &[&str] = &["Alte Version sichern", "Neue Version kopieren", "Neue Version prüfen", "Austauschen"];
const REMOVING: &[&str] = &["Programm entfernen", "Einstellungen", "Alte Versionen"];
const QUESTIONS: [&str; 4] = ["Passt dein Rechner?", "Genug Platz frei?", "Paket vollständig?", "Solid JAK geschlossen?"];
pub const NEWS: [(&str, &str); 4] = [
    ("Eigene Fräse", "Verfahrwege, Tisch und Spindel einmal eintragen. Damit wird jeder G-Code geprüft."),
    ("Frei für alle", "Kostenlos und mit Quelltext. Jeder darf Solid JAK verändern und weitergeben."),
    ("Updates ohne Zugangscode", "Solid JAK findet und lädt neue Versionen."),
    ("Anleitung", "Neu eingesprochen. Neu darin: wie du deine Fräse ausmisst und einträgst."),
];

/// Was die Arbeit neben dem Fenster meldet.
enum Told {
    Step(Step, Duration),
    Checked,
    Installed(Installed),
    Removed,
    Failed(String),
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Primary,
    Plain,
    Fix,
}

#[derive(Default)]
struct Window {
    removing: bool,
    page: usize,
    items: Vec<Check>,
    checked: bool,
    busy: bool,
    failed: Option<String>,
    phase: usize,
    bytes: Option<(u64, u64, Duration)>,
    log: Vec<(Duration, String)>,
    installed: Option<Installed>,
    done: bool,
    keep_settings: bool,
    keep_backups: bool,
    /// Vom Update-Knopf gestartet: klickt sich selbst weiter und öffnet Solid JAK am Ende.
    update: Option<u32>,
    job: Option<Receiver<Told>>,
    color: Option<egui::TextureHandle>,
    grey: Option<egui::TextureHandle>,
}

/// Aus dem Ordner von Solid JAK gestartet, stünde sich das Entfernen selbst im Weg: Windows löscht
/// kein laufendes Programm. Dann läuft eine Kopie weiter; wahr, wenn sie übernimmt.
pub fn from_elsewhere() -> Result<bool, Box<dyn std::error::Error>> {
    let exe = std::env::current_exe()?;
    let home = os::home().ok_or("Der Benutzerordner ist nicht bekannt")?;
    let (all, own) = os::programs(&home);
    if !cfg!(windows) || ![all, own].iter().any(|d| exe.starts_with(d.join(os::APP))) {
        return Ok(false);
    }
    let copy = std::env::temp_dir().join("Solid JAK entfernen.exe");
    std::fs::copy(&exe, &copy)?;
    std::process::Command::new(copy).arg("--entfernen").spawn()?;
    Ok(true)
}

pub fn run(remove: bool) -> Result<(), Box<dyn std::error::Error>> {
    let icon = image::load_from_memory(include_bytes!("../../../assets/solidjak/mark_256.png"))?.to_rgba8();
    let icon = egui::IconData { width: icon.width(), height: icon.height(), rgba: icon.into_raw() };
    let title = if remove { "Solid JAK entfernen" } else { "Solid JAK installieren" };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title(title).with_app_id("de.jak.solidjak.installer").with_inner_size(SIZE).with_resizable(false).with_maximize_button(false).with_icon(icon),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(title, options, Box::new(move |cc| {
        style(&cc.egui_ctx);
        let mut w = Window { removing: remove, keep_settings: true, keep_backups: true, update: crate::update_of(), ..Default::default() };
        let picture = |name: &str, bytes: &[u8]| -> Result<egui::TextureHandle, image::ImageError> {
            let i = image::load_from_memory(bytes)?.to_rgba8();
            let size = [i.width() as usize, i.height() as usize];
            Ok(cc.egui_ctx.load_texture(name, egui::ColorImage::from_rgba_unmultiplied(size, i.as_raw()), egui::TextureOptions::LINEAR))
        };
        w.color = Some(picture("logo", include_bytes!("../ui/logo.png"))?);
        w.grey = Some(picture("grau", include_bytes!("../ui/grey.png"))?);
        if w.update.is_some() && !remove {
            w.go(2, &cc.egui_ctx);
        }
        Ok(Box::new(w))
    }))?;
    Ok(())
}

fn style(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    for (name, bytes) in [("inter", &include_bytes!("../ui/inter-400.ttf")[..]), ("bold", &include_bytes!("../ui/inter-600.ttf")[..]), ("saira", &include_bytes!("../ui/saira-700.ttf")[..])] {
        fonts.font_data.insert(name.into(), egui::FontData::from_static(bytes).into());
    }
    let spare = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let with = |first: &str| std::iter::once(first.to_string()).chain(spare.iter().cloned()).collect::<Vec<_>>();
    fonts.families.insert(FontFamily::Proportional, with("inter"));
    fonts.families.insert(FontFamily::Name("bold".into()), with("bold"));
    fonts.families.insert(FontFamily::Name("saira".into()), with("saira"));
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.visuals.panel_fill = Color32::BLACK;
        s.visuals.override_text_color = Some(TEXT);
        s.interaction.selectable_labels = false;
        s.spacing.item_spacing = vec2(8.0, 6.0);
    });
}

fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

fn saira(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("saira".into()))
}

fn number(v: f64, digits: usize) -> String {
    format!("{v:.digits$}").replace('.', ",")
}

impl Window {
    /// Startet eine Arbeit neben dem Fenster.
    fn work(&mut self, ctx: &egui::Context, job: impl FnOnce(&Places, setup::Report, &dyn Fn(Told)) + Send + 'static) {
        let (tell, hear): (Sender<Told>, _) = channel();
        self.job = Some(hear);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let begun = Instant::now();
            let say = |t: Told| {
                let _ = tell.send(t);
                ctx.request_repaint();
            };
            match Places::of_this_app() {
                Ok(p) => job(&p, &|s| say(Told::Step(s, begun.elapsed())), &say),
                Err(e) => say(Told::Failed(e)),
            }
        });
    }

    fn check(&mut self, ctx: &egui::Context, quit: bool) {
        (self.items, self.checked, self.bytes) = (Vec::new(), false, None);
        let update = self.update.filter(|_| !quit);
        self.work(ctx, move |p, report, say| {
            if quit {
                p.quit();
            }
            if let Some(pid) = update {
                setup::wait_for_exit(pid, Duration::from_secs(60));
            }
            p.check(report);
            say(Told::Checked);
        });
    }

    /// Geht auf eine Seite und beginnt, was dort geschieht.
    fn go(&mut self, page: usize, ctx: &egui::Context) {
        self.page = page;
        let begin = |w: &mut Self| (w.phase, w.bytes, w.done, w.log) = (0, None, false, Vec::new());
        match (self.removing, page) {
            (false, 2) => self.check(ctx, false),
            (false, 3) => {
                begin(self);
                self.busy = true;
                self.work(ctx, |p, report, say| say(p.install(&crate::stamp(), report).map_or_else(Told::Failed, Told::Installed)));
            }
            (true, 1) => {
                begin(self);
                self.busy = true;
                let (settings, backups) = (self.keep_settings, self.keep_backups);
                self.work(ctx, move |p, report, say| {
                    let done: Res<()> = if p.quit() { p.uninstall(settings, backups, report) } else { Err("Solid JAK ist noch offen. Bitte dort speichern und beenden, dann noch einmal versuchen.".into()) };
                    say(done.map_or_else(Told::Failed, |()| Told::Removed));
                });
            }
            _ => {}
        }
    }

    fn hear(&mut self, ctx: &egui::Context) {
        while let Some(told) = self.job.as_ref().and_then(|j| j.try_recv().ok()) {
            match told {
                Told::Step(Step::Phase(k), _) => self.phase = k,
                Told::Step(Step::Bytes { done, total }, t) => self.bytes = Some((done, total, t)),
                Told::Step(Step::Line(l), t) => self.log.push((t, l)),
                Told::Step(Step::Item(_, c), _) => self.items.push(c),
                Told::Checked => {
                    (self.checked, self.busy) = (true, false);
                    if self.update.is_some() && self.items.iter().all(|i| i.ok) {
                        self.go(3, ctx);
                    }
                }
                Told::Installed(i) => {
                    (self.done, self.busy) = (true, false);
                    if self.update.is_some() {
                        os::start(&i.app);
                        self.page = 4;
                    }
                    self.installed = Some(i);
                }
                Told::Removed => (self.done, self.busy) = (true, false),
                Told::Failed(e) => (self.failed, self.busy) = (Some(e), false),
            }
        }
    }

    /// Der Anteil der geschafften Bytes, 0 bis 1.
    fn share(&self) -> f32 {
        self.bytes.map_or(0.0, |(d, t, _)| if t == 0 { 1.0 } else { (d as f64 / t as f64) as f32 })
    }

    /// Das Logo, das sich mit dem Fortschritt füllt, und der Ring darum.
    fn logo(&self, ui: &Ui, center: Pos2) {
        let p = ui.painter();
        let (full, ring, turning) = match (self.removing, self.page) {
            _ if self.failed.is_some() => (1.0, 0.0, false),
            (false, 2) if !self.checked => (1.0, self.share(), true),
            (false, 3) => (self.share(), self.share(), !self.done),
            (false, 4) => (1.0, 1.0, false),
            (true, 1) => (1.0 - self.share(), self.share(), !self.done),
            (true, 2) => (0.0, 1.0, false),
            _ => (1.0, 0.0, false),
        };
        let time = ui.input(|i| i.time) as f32;
        let pulse = if turning { 1.0 + 0.0175 * (1.0 - (time * std::f32::consts::TAU / 2.8).cos()) } else { 1.0 };
        let rect = Rect::from_center_size(center, vec2(230.0, 241.5) * pulse);
        let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        if let Some(g) = &self.grey {
            p.image(g.id(), rect, whole, Color32::WHITE);
        }
        if let Some(c) = &self.color {
            let cut = 1.0 - full;
            let part = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + cut * rect.height()), rect.max);
            p.image(c.id(), part, Rect::from_min_max(Pos2::new(0.0, cut), whole.max), Color32::WHITE);
        }
        let arc = |radius: f32, from: f32, to: f32, stroke: Stroke| {
            let n = ((to - from) * 160.0).ceil().max(1.0) as usize;
            let at = |k: usize| {
                let a = (from + (to - from) * k as f32 / n as f32 - 0.25) * std::f32::consts::TAU;
                center + radius * vec2(a.cos(), a.sin())
            };
            p.add(egui::Shape::line((0..=n).map(at).collect(), stroke));
        };
        let spin = if turning { (time / 5.0).fract() } else { 0.0 };
        let faint = if turning { 1.0 } else { 0.55 };
        for (from, long) in [(0.0, 0.18), (0.217, 0.067), (0.317, 0.018), (0.367, 0.18), (0.583, 0.067), (0.683, 0.018)] {
            arc(130.0, spin + from, spin + from + long, Stroke::new(4.5, BLUE.gamma_multiply(faint)));
        }
        arc(145.0, 0.0, 1.0, Stroke::new(8.0, DARK));
        if ring > 0.0 {
            arc(145.0, 0.0, ring, Stroke::new(8.0, SKY));
        }
        if turning {
            ui.ctx().request_repaint();
        }
    }
}

fn mark(ui: &mut Ui, kind: char) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
    let (p, c) = (ui.painter(), r.center());
    let at = |x: f32, y: f32| r.min + vec2(x, y);
    match kind {
        'o' => {
            p.circle_filled(c, 11.0, GREEN);
            p.add(egui::Shape::line(vec![at(6.0, 11.5), at(9.4, 14.9), at(16.0, 8.0)], Stroke::new(2.4, Color32::WHITE)));
        }
        '!' => {
            p.add(egui::Shape::convex_polygon(vec![at(11.0, 1.0), at(22.0, 21.0), at(0.0, 21.0)], YELLOW, Stroke::NONE));
            p.text(c + vec2(0.0, 3.0), Align2::CENTER_CENTER, "!", bold(14.0), Color32::from_rgb(0x16, 0x12, 0));
        }
        '.' => _ = p.circle_stroke(c, 9.5, Stroke::new(2.0, GREY)),
        _ => {
            p.add(egui::Shape::convex_polygon(vec![at(11.0, 2.0), at(19.0, 6.5), at(19.0, 15.5), at(11.0, 20.0), at(3.0, 15.5), at(3.0, 6.5)], BLUE, Stroke::NONE));
            let s = Stroke::new(1.6, Color32::WHITE);
            p.add(egui::Shape::line(vec![at(3.0, 6.5), at(11.0, 11.0), at(19.0, 6.5)], s));
            p.line_segment([at(11.0, 11.0), at(11.0, 20.0)], s);
        }
    }
}

fn row(ui: &mut Ui, kind: char, title: &str, text: &str) {
    ui.horizontal_top(|ui| {
        mark(ui, kind);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.add(egui::Label::new(RichText::new(title).font(bold(15.0))).wrap());
            if !text.is_empty() {
                ui.add(egui::Label::new(RichText::new(text).size(14.5).color(SOFT)).wrap());
            }
        });
    });
    ui.add_space(4.0);
}

fn button(ui: &mut Ui, text: &str, look: Look, enabled: bool) -> bool {
    let (fill, ink) = match look {
        Look::Primary if enabled => (BLUE, Color32::WHITE),
        Look::Primary => (Color32::from_rgb(0x25, 0x2b, 0x3a), Color32::from_rgb(0x8e, 0x99, 0xae)),
        Look::Plain => (Color32::from_rgb(0x1b, 0x20, 0x2c), TEXT),
        Look::Fix => (YELLOW, Color32::from_rgb(0x16, 0x12, 0)),
    };
    let b = egui::Button::new(RichText::new(text).font(bold(15.5)).color(ink)).fill(fill).stroke(Stroke::NONE).corner_radius(7).min_size(vec2(0.0, if look == Look::Fix { 38.0 } else { 44.0 }));
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = vec2(20.0, 8.0);
        ui.add_enabled(enabled, b).clicked()
    })
    .inner
}

fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(saira(30.0)));
}

fn para(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(16.0).color(Color32::from_rgb(0xc5, 0xcd, 0xdd))).wrap());
    ui.add_space(4.0);
}

/// Was ein Klick auslöst.
#[derive(Clone, Copy, PartialEq)]
enum Do {
    Page(usize),
    Again,
    Quit,
    Remove(bool),
    Start,
    Show,
    Close,
}

impl Window {
    fn pane(&self, ui: &mut Ui, keep: &mut (bool, bool)) -> Option<Do> {
        let mut act = None;
        if let Some(e) = &self.failed {
            mark(ui, '!');
            heading(ui, "Das hat nicht geklappt");
            egui::ScrollArea::vertical().max_height(230.0).show(ui, |ui| para(ui, e));
            act = foot(ui, &[("Schließen", Look::Plain, true, Do::Close), ("Zurück", Look::Primary, true, Do::Page(if self.removing { 0 } else { 2 }))]).or(act);
            return act;
        }
        if self.removing {
            ui.label(RichText::new("Deinstallieren").size(14.0).color(SOFT));
        } else {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
            let w = (r.width() - 4.0 * 5.0) / 5.0;
            for i in 0..5 {
                let bar = Rect::from_min_size(r.min + vec2(i as f32 * (w + 5.0), 6.0), vec2(w, 5.0));
                ui.painter().rect_filled(bar, 2.0, if i <= self.page { SKY } else { Color32::from_rgb(0x2a, 0x30, 0x42) });
            }
            ui.label(RichText::new(format!("Schritt {} von 5: {}", self.page + 1, PAGES.get(self.page).copied().unwrap_or_default())).size(14.0).color(SOFT));
        }
        ui.add_space(6.0);
        match (self.removing, self.page) {
            (false, 0) => {
                ui.label(RichText::new("Solid JAK").font(saira(44.0)));
                ui.label(RichText::new(format!("Version {}", setup::VERSION)).font(bold(16.0)).color(Color32::from_rgb(0x8f, 0xd0, 0xff)));
                para(ui, "Konstruieren, Fräsen planen und simulieren in einem Programm.");
                para(ui, "Dieser Assistent installiert Solid JAK oder bringt deine Version auf den neuesten Stand. Deine Werkzeuge und Einstellungen bleiben erhalten.");
                ui.label(RichText::new("Inoffizielles Projekt auf Basis von SolidCraft, © 2026 JAK, MIT-Lizenz. Benutzung auf eigene Gefahr: Jeden G-Code vor dem Fräsen selbst prüfen.").size(13.0).color(SOFT));
                act = foot(ui, &[("Deinstallieren", Look::Plain, true, Do::Remove(true)), ("Los geht’s", Look::Primary, true, Do::Page(1))]);
            }
            (false, 1) => {
                heading(ui, "Das ist neu");
                for (title, text) in NEWS {
                    row(ui, 'n', title, text);
                }
                act = foot(ui, &[("Zurück", Look::Plain, true, Do::Page(0)), ("Weiter", Look::Primary, true, Do::Page(2))]);
            }
            (false, 2) => act = self.precheck(ui),
            (false, 3) | (true, 1) => {
                let title = match (self.removing, self.done) {
                    (false, false) => "Solid JAK wird installiert",
                    (false, true) => "Alles übertragen",
                    (true, false) => "Solid JAK wird entfernt",
                    (true, true) => "Alles entfernt",
                };
                self.progress(ui, title);
                act = foot(ui, &[("Weiter", Look::Primary, self.done, Do::Page(self.page + 1))]);
            }
            (false, _) => {
                mark(ui, 'o');
                heading(ui, "Solid JAK ist installiert");
                if let Some(i) = &self.installed {
                    let line = |ui: &mut Ui, name: &str, text: String| {
                        ui.horizontal_top(|ui| {
                            ui.allocate_ui(vec2(100.0, 18.0), |ui| ui.label(RichText::new(name).size(14.0).color(Color32::from_rgb(0x8f, 0xd0, 0xff))));
                            ui.add(egui::Label::new(RichText::new(text).size(14.0).color(SOFT)).wrap().selectable(true));
                        });
                    };
                    line(ui, "Programm", i.app.display().to_string());
                    if let Some(b) = i.backup.as_deref().and_then(std::path::Path::parent) {
                        line(ui, "Alte Version", b.display().to_string());
                    }
                    line(ui, "Übertragen", format!("{} Dateien, {} MB, alle geprüft", i.files, number(i.bytes as f64 / 1e6, 1)));
                }
                para(ui, "Du findest Solid JAK im Startmenü.");
                act = foot(ui, &[("Ordner zeigen", Look::Plain, true, Do::Show), ("Schließen", Look::Plain, true, Do::Close), ("Solid JAK öffnen", Look::Primary, true, Do::Start)]);
            }
            (true, 0) => {
                heading(ui, "Solid JAK entfernen?");
                para(ui, "Deine Konstruktionen und G-Code-Dateien werden nie gelöscht.");
                ui.add_space(6.0);
                for (on, title, text) in [(&mut keep.0, "Werkzeuge und Einstellungen behalten", "Sie sind sofort wieder da, wenn du neu installierst."), (&mut keep.1, "Gesicherte alte Versionen behalten", "Sie liegen im Ordner „SolidJAK-Sicherungen“.")] {
                    ui.checkbox(on, RichText::new(title).font(bold(15.0)));
                    ui.indent(title, |ui| ui.label(RichText::new(text).size(14.5).color(SOFT)));
                    ui.add_space(6.0);
                }
                act = foot(ui, &[("Zurück", Look::Plain, true, Do::Remove(false)), ("Entfernen", Look::Primary, true, Do::Page(1))]);
            }
            (true, _) => {
                heading(ui, "Solid JAK ist entfernt");
                let kept = |k: bool| if k { "Wurden behalten." } else { "Wurden wie gewünscht entfernt." };
                row(ui, 'o', "Konstruktionen und G-Code", "Liegen unverändert an ihrem Platz.");
                row(ui, 'o', "Werkzeuge und Einstellungen", kept(self.keep_settings));
                row(ui, 'o', "Gesicherte alte Versionen", kept(self.keep_backups));
                act = foot(ui, &[("Schließen", Look::Primary, true, Do::Close)]);
            }
        }
        act
    }

    fn precheck(&self, ui: &mut Ui) -> Option<Do> {
        let bad = self.items.iter().filter(|i| !i.ok).count();
        heading(ui, match (self.checked, bad) {
            (false, _) => "Dein Rechner wird geprüft",
            (true, 0) => "Alles bereit",
            (true, 1) => "Eine Sache fehlt noch",
            _ => "Hier fehlt noch etwas",
        });
        let mut act = None;
        for (i, question) in QUESTIONS.iter().enumerate() {
            match self.items.get(i) {
                Some(c) => row(ui, if c.ok { 'o' } else { '!' }, &c.title, &c.text),
                None if i == self.items.len() => row(ui, 'n', question, "Wird geprüft …"),
                None => row(ui, '.', question, ""),
            }
        }
        let open = self.checked && self.items.get(3).is_some_and(|i| !i.ok);
        if open && button(ui, if self.busy { "Wird beendet …" } else { "Solid JAK beenden" }, Look::Fix, !self.busy) {
            act = Some(Do::Quit);
        }
        let ready = self.checked && bad == 0;
        let mut buttons = vec![("Zurück", Look::Plain, true, Do::Page(1))];
        if self.checked && bad > 0 {
            buttons.push(("Noch einmal prüfen", Look::Plain, true, Do::Again));
        }
        buttons.push(("Installieren", Look::Primary, ready, Do::Page(3)));
        foot(ui, &buttons).or(act)
    }

    fn progress(&self, ui: &mut Ui, title: &str) {
        heading(ui, title);
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{} %", (self.share() * 100.0) as u32)).font(saira(44.0)));
            if let Some((done, total, t)) = self.bytes.filter(|b| b.1 > 0) {
                let mb = |b: u64| number(b as f64 / 1e6, 1);
                ui.label(RichText::new(format!("{} von {} MB, {} s", mb(done), mb(total), number(t.as_secs_f64(), 1))).size(14.0).color(SOFT));
            }
        });
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
        ui.painter().rect_filled(r, 3.0, DARK);
        ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(r.width() * self.share(), r.height())), 3.0, SKY);
        ui.add_space(4.0);
        egui::Grid::new("abschnitte").num_columns(2).spacing([14.0, 6.0]).show(ui, |ui| {
            for (i, name) in (if self.removing { REMOVING } else { INSTALLING }).iter().enumerate() {
                ui.horizontal(|ui| {
                    mark(ui, if self.done || i < self.phase { 'o' } else if i == self.phase { 'n' } else { '.' });
                    ui.label(RichText::new(*name).size(14.0));
                });
                if i % 2 == 1 {
                    ui.end_row();
                }
            }
        });
        ui.add_space(4.0);
        let room = (ui.available_height() - 66.0).max(60.0);
        egui::Frame::new().fill(Color32::from_rgb(5, 7, 12)).stroke(Stroke::new(1.0, Color32::from_rgb(0x22, 0x28, 0x37))).corner_radius(6).inner_margin(8).show(ui, |ui| {
            egui::ScrollArea::vertical().max_height(room - 18.0).min_scrolled_height(room - 18.0).auto_shrink([false, false]).stick_to_bottom(true).show_rows(ui, 14.0, self.log.len(), |ui, rows| {
                for (t, l) in self.log.get(rows).unwrap_or_default() {
                    ui.add(egui::Label::new(RichText::new(format!("{:>6} s  {l}", number(t.as_secs_f64(), 2))).monospace().size(11.0).color(SOFT)).truncate());
                }
            });
        });
    }
}

/// Die Knöpfe unten rechts, der wichtigste ganz außen.
fn foot(ui: &mut Ui, buttons: &[(&str, Look, bool, Do)]) -> Option<Do> {
    let mut act = None;
    let all = ui.max_rect();
    let row = Rect::from_min_max(Pos2::new(all.left(), all.bottom() - 46.0), all.max);
    ui.scope_builder(egui::UiBuilder::new().max_rect(row).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
        for (text, look, enabled, what) in buttons.iter().rev() {
            if button(ui, text, *look, *enabled) {
                act = Some(*what);
            }
        }
    });
    act
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.hear(&ctx);
        // Gerade wird etwas verändert: Schließen wartet.
        if self.busy && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        let all = ui.max_rect();
        ui.painter().rect_filled(all, 0.0, Color32::BLACK);
        self.logo(ui, Pos2::new(all.left() + 178.0, all.center().y));
        let right = Rect::from_min_max(Pos2::new(all.left() + 358.0, all.top() + 24.0), all.max - vec2(28.0, 22.0));
        let mut keep = (self.keep_settings, self.keep_backups);
        let act = ui.scope_builder(egui::UiBuilder::new().max_rect(right), |ui| self.pane(ui, &mut keep)).inner;
        (self.keep_settings, self.keep_backups) = keep;
        match act {
            None => {}
            Some(Do::Page(p)) => {
                self.failed = None;
                self.go(p, &ctx);
            }
            Some(Do::Again) => self.check(&ctx, false),
            Some(Do::Quit) => {
                self.busy = true;
                self.check(&ctx, true);
            }
            Some(Do::Remove(yes)) => (self.removing, self.page) = (yes, 0),
            Some(Do::Start) => {
                if let Some(i) = &self.installed {
                    os::start(&i.app);
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Some(Do::Show) => {
                if let Some(i) = &self.installed {
                    os::show(&i.app);
                }
            }
            Some(Do::Close) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        }
        // Nach einem Update ist Solid JAK wieder offen, der Installer wird nicht mehr gebraucht.
        if self.update.is_some() && self.page == 4 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

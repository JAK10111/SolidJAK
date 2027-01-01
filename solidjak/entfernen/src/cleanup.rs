//! Entfernt alles, was Solid JAK auf einem Mac abgelegt hat. Ohne Fenster, damit jeder Schritt
//! geprüft werden kann.
//!
//! Grundregeln: Gelöscht wird nur, was in [`Mac::find`] mit Namen gefunden und vorher angezeigt
//! wurde. Verknüpfungen werden nie verfolgt. Zeichnungen und G-Code bleiben; liegt so eine Datei in
//! einem Ordner, der wegkommt, wird sie vorher herauskopiert. Kleines, das man vermissen könnte
//! (Werkzeugliste, heruntergeladene Pakete), kommt in den Papierkorb statt weg.

use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use crate::agent_setup;

const BUNDLE_ID: &str = "de.jak.solidjak";
const OWN_ID: &str = "de.jak.solidjak.entfernen";
const RESCUE: &str = "Gerettete Zeichnungen aus Solid JAK";
/// Wohin `cli_link.rs` die Verknüpfung auf `solidcraft-cli` legt.
const CLI_LINKS: [&str; 2] = ["/opt/homebrew/bin/solidcraft-cli", "/usr/local/bin/solidcraft-cli"];
/// Wo `agent_setup.rs` die Einstellungen der KI-Programme auf einem Mac findet.
const AI_PROGRAMS: [(&str, &str); 10] = [
    ("Claude", "Library/Application Support/Claude/claude_desktop_config.json"),
    ("Claude Code", ".claude.json"),
    ("Codex", ".codex/config.toml"),
    ("Cursor", ".cursor/mcp.json"),
    ("Gemini", ".gemini/settings.json"),
    ("Copilot", ".copilot/mcp-config.json"),
    ("Windsurf", ".codeium/windsurf/mcp_config.json"),
    ("VS Code", "Library/Application Support/Code/User/mcp.json"),
    ("Zed", ".config/zed/settings.json"),
    ("OpenCode", ".config/opencode/opencode.json"),
];
const DRAWINGS: [&str; 17] =
    ["sc", "solidcraft", "step", "stp", "stl", "dxf", "dwg", "igs", "iges", "3mf", "f3d", "obj", "tap", "nc", "cnc", "gcode", "ngc"];

pub type Res<T> = Result<T, String>;

/// Der Mac, auf dem aufgeräumt wird.
#[derive(Clone, Debug)]
pub struct Mac {
    pub home: PathBuf,
    /// „Programme“ für alle Benutzer.
    pub programs: PathBuf,
    /// Ordner für Zwischendateien.
    pub temp: PathBuf,
    /// Dieses Programm selbst (`… .app`), wenn es aus einem Paket läuft.
    pub me: Option<PathBuf>,
    /// Falsch beim Prüfen in einem Ordner: dann bleibt alles unberührt, was zum echten Mac gehört
    /// (laufende Programme, Schlüsselbund, Papierkorb, Rust).
    pub real: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Delete,
    Trash,
    /// Ein Ordner, dessen Inhalt einzeln in der Liste steht: nur weg, wenn er dann leer ist.
    Empty,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Program,
    Builds,
    Settings,
    Traces,
    Links,
    Packages,
    Rust,
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Kind::Program => "program",
            Kind::Builds => "builds",
            Kind::Settings => "settings",
            Kind::Traces => "traces",
            Kind::Links => "links",
            Kind::Packages => "packages",
            Kind::Rust => "rust",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Kind::Program => "Programm Solid JAK",
            Kind::Builds => "Bauordner und Sicherungen",
            Kind::Settings => "Werkzeuge und Einstellungen",
            Kind::Traces => "Zwischenspeicher und Protokolle",
            Kind::Links => "Verbindung zu KI-Programmen",
            Kind::Packages => "Heruntergeladene Pakete",
            Kind::Rust => "Rust, das Bauwerkzeug",
        }
    }
}

fn mentions_us(settings: &Path) -> bool {
    fs::read_to_string(settings).is_ok_and(|t| t.contains("solidcraft-cli"))
}

/// Eine Zeile der Liste.
#[derive(Clone, Debug)]
pub struct Item {
    pub kind: Kind,
    pub text: String,
    pub paths: Vec<(PathBuf, How)>,
    pub bytes: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Found {
    pub items: Vec<Item>,
    /// Ordner, in die macOS keinen Blick erlaubt hat.
    pub closed: Vec<String>,
    /// Zeichnungen und G-Code in Ordnern, die wegkommen.
    pub drawings: Vec<PathBuf>,
}

/// Was gerade wirklich geschieht.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Beim Suchen: so viel ist gefunden.
    Seen(u64),
    /// Diese Zeile der Liste ist an der Reihe.
    Begin(Kind),
    Bytes { done: u64, total: u64 },
    Line(String),
}

pub type Report<'a> = &'a dyn Fn(Step);

#[derive(Clone, Debug, Default)]
pub struct Done {
    pub rescued: Option<(PathBuf, usize)>,
    pub failed: Vec<String>,
    pub trashed: bool,
}

struct Count<'a> {
    report: Report<'a>,
    done: u64,
    total: u64,
    seen: HashSet<(u64, u64)>,
    failed: Vec<String>,
}

impl Count<'_> {
    fn add(&mut self, n: u64) {
        self.done = (self.done + n).min(self.total);
        (self.report)(Step::Bytes { done: self.done, total: self.total });
    }

    fn line(&self, text: String) {
        (self.report)(Step::Line(text));
    }

    fn fail(&mut self, p: &Path, e: &dyn std::fmt::Display) {
        let text = format!("{}: {e}", p.display());
        if self.failed.contains(&text) {
            return;
        }
        self.line(format!("NICHT entfernt  {text}"));
        self.failed.push(text);
    }
}

fn exists(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

fn name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn list(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    v.sort();
    v
}

/// Der belegte Platz einer Datei; eine Datei mit mehreren Namen (Cargo macht das oft) zählt einmal.
fn weight(m: &fs::Metadata, seen: &mut HashSet<(u64, u64)>) -> u64 {
    if m.is_dir() || (m.nlink() > 1 && !seen.insert((m.dev(), m.ino()))) { 0 } else { m.blocks() * 512 }
}

fn output(program: &str, args: &[&str]) -> Option<String> {
    let o = Command::new(program).args(args).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// „Solid JAK_Update-27“ → „solidjakupdate27“.
fn plain(name: &str) -> String {
    name.to_lowercase().chars().filter(|c| !matches!(c, ' ' | '_' | '-')).collect()
}

fn is_drawing(p: &Path) -> bool {
    let n = name(p);
    // Schraubstock und Fräse liegen jedem Quellpaket bei.
    let shipped = n.starts_with("WABECO_40592") || n.starts_with("fraesmaschine");
    !shipped && p.extension().is_some_and(|e| DRAWINGS.contains(&e.to_string_lossy().to_lowercase().as_str()))
}

/// Ein Quellordner von SolidCraft: der bringt Tausende eigene Probezeichnungen mit.
fn is_source(dir: &Path) -> bool {
    dir.join("Cargo.toml").is_file() && dir.join("crates").is_dir() && dir.join("apps").is_dir()
}

/// Zeichnungen unter `p`, die dem Benutzer gehören können. In `SolidCraft/imports` liegen nur
/// umgerechnete Zweitfassungen geöffneter Dateien, benannt nach einer Prüfsumme.
fn drawings(p: &Path, out: &mut Vec<PathBuf>) {
    let Ok(m) = fs::symlink_metadata(p) else { return };
    if m.is_file() && is_drawing(p) {
        out.push(p.to_path_buf());
    }
    let n = name(p);
    if !m.is_dir() || n.ends_with(".app") || n == ".git" || n == "Update27-Pruefung" || n == "plugin-compile" || p.ends_with("SolidCraft/imports") {
        return;
    }
    let source = is_source(p);
    for e in list(p) {
        if !source || e.is_file() {
            drawings(&e, out);
        }
    }
}

/// Ein Paket von Solid JAK, dem Namen nach. „Solid JAK Zeichnungen.zip“ ist keins.
fn is_package(p: &Path) -> bool {
    let n = plain(&name(p));
    let Some(rest) = n.strip_prefix("solidjak") else { return false };
    let known = ["update", "allephasen", "installier", "entfern", "quellen", "aktualis"].iter().any(|w| rest.starts_with(w)) || rest.starts_with(|c: char| c.is_ascii_digit());
    if fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()) && !n.ends_with(".app") {
        // Ein Ordner muss auch danach aussehen.
        let marks = |d: &Path| list(d).iter().any(|e| matches!(name(e).as_str(), "solidjak.patch" | "Solid JAK installieren.app" | "Solid JAK entfernen.app") || name(e).ends_with(".command"));
        return known && (marks(p) || list(p).iter().any(|d| d.is_dir() && marks(d)));
    }
    known && [".zip", ".dmg", ".app", ".command", ".tgz"].iter().any(|e| n.ends_with(e)) || rest == ".app" && of_ours(p)
}

/// Ein Programmpaket mit einer Kennung von Solid JAK.
fn of_ours(app: &Path) -> bool {
    name(app).ends_with(".app") && fs::read_to_string(app.join("Contents/Info.plist")).is_ok_and(|t| t.contains(&format!("<string>{BUNDLE_ID}")))
}

impl Mac {
    pub fn this() -> Res<Mac> {
        let home = std::env::var_os("HOME").filter(|v| !v.is_empty()).map(PathBuf::from).ok_or("Der Benutzerordner ist nicht bekannt")?;
        let me = std::env::current_exe().ok().and_then(|e| e.ancestors().nth(3).map(Path::to_path_buf)).filter(|p| of_ours(p));
        // Zum Prüfen: alles nur in diesem einen Ordner.
        let real = std::env::var_os("SOLIDJAK_PROBE").is_none();
        let (programs, temp) = if real { (PathBuf::from("/Applications"), std::env::temp_dir()) } else { (home.join("Programme für alle"), home.join("tmp")) };
        Ok(Mac { home, programs, temp, me, real })
    }

    /// Die letzte Sperre vor jedem Löschen: nur Orte, an denen Solid JAK etwas ablegt.
    fn allowed(&self, p: &Path) -> bool {
        if !p.is_absolute() || p.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
            return false;
        }
        if CLI_LINKS.iter().any(|l| Path::new(l) == p) {
            return fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink());
        }
        let ours = |n: &str| {
            let n = plain(n);
            n.starts_with("solidjak") || n.starts_with("solidcraft") || n.starts_with(BUNDLE_ID) || n == "ai.storyteller.solidcraft"
        };
        if p.parent().is_some_and(|d| d == self.programs || d == self.temp || Some(d) == self.temp_cache().as_deref()) {
            return ours(&name(p));
        }
        let Ok(rel) = p.strip_prefix(&self.home) else { return false };
        let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        match parts.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
            [top] => matches!(*top, "SolidJAK" | "SolidJAK-Sicherungen"),
            ["SolidJAK" | "SolidJAK-Sicherungen", _] => true,
            ["Applications" | "Downloads" | "Desktop" | "MEGA-Downloads", n] | ["Library", _, n] => ours(n),
            ["Library", "Logs", "DiagnosticReports", n] => ours(n),
            _ => false,
        }
    }

    /// Der Zwischenspeicher, den macOS neben dem Ordner für Zwischendateien führt.
    fn temp_cache(&self) -> Option<PathBuf> {
        self.temp.parent().map(|d| d.join("C"))
    }

    fn support(&self) -> PathBuf {
        self.home.join("Library/Application Support")
    }

    /// Sucht alles zusammen. Ändert nichts.
    pub fn find(&self, report: Report) -> Found {
        let mut found = Found::default();
        let mut total = 0;
        let mut seen = HashSet::new();
        let mut add = |kind: Kind, text: String, paths: Vec<(PathBuf, How)>, extra: bool, found: &mut Found| {
            let paths: Vec<_> = paths.into_iter().filter(|(p, _)| self.me.as_ref() != Some(p) && self.allowed(p) && exists(p)).collect();
            if paths.is_empty() && !extra {
                return;
            }
            let before = total;
            for (p, _) in paths.iter().filter(|(_, how)| *how != How::Empty) {
                self.measure(p, &mut seen, &mut total, report);
                // Zwischenspeicher und Zwischendateien legt nur das Programm selbst an.
                if kind != Kind::Traces {
                    drawings(p, &mut found.drawings);
                }
            }
            found.items.push(Item { kind, text, paths, bytes: total - before });
        };

        let mut apps: Vec<(PathBuf, How)> = [self.home.join("Applications"), self.programs.clone()].iter().flat_map(|d| list(d)).filter(|p| of_ours(p)).map(|p| (p, How::Delete)).collect();
        let names = join(apps.iter().map(|(p, _)| format!("„{}“", name(p).trim_end_matches(".app"))));
        for l in CLI_LINKS.iter().filter(|_| self.real).map(PathBuf::from) {
            if fs::read_link(&l).is_ok_and(|t| t.ends_with("Contents/MacOS/solidcraft-cli")) {
                apps.push((l, How::Delete));
            }
        }
        add(Kind::Program, if names.is_empty() { "Verknüpfungen".into() } else { names }, apps, false, &mut found);

        // Was wir im Ordner SolidJAK nicht kennen, kommt in den Papierkorb.
        let known = |p: &Path| {
            let n = plain(&name(p));
            ["update", "solidcraft", "solidjak", ".ds_store", ".dsstore"].iter().any(|w| n.starts_with(w))
        };
        let mut builds: Vec<(PathBuf, How)> = list(&self.home.join("SolidJAK")).into_iter().map(|p| if known(&p) { (p, How::Delete) } else { (p, How::Trash) }).collect();
        // Weg kommen nur alte Fassungen des Programms; Notizen und Quellcode in den Papierkorb.
        let old_app = |p: &PathBuf| name(p).ends_with(".app") || name(p) == ".DS_Store";
        builds.extend(list(&self.home.join("SolidJAK-Sicherungen")).into_iter().map(|p| if old_app(&p) || list(&p).iter().all(old_app) { (p, How::Delete) } else { (p, How::Trash) }));
        builds.push((self.home.join("SolidJAK-Sicherungen"), How::Empty));
        add(Kind::Builds, "Ordner „SolidJAK“ und „SolidJAK-Sicherungen“ in deinem Benutzerordner. Notizen und Unbekanntes kommen in den Papierkorb.".into(), builds, false, &mut found);

        let settings = list(&self.support()).into_iter().filter(|p| matches!(plain(&name(p)).as_str(), "solidcraft" | "solidjak" | "ai.storyteller.solidcraft")).map(|p| (p, How::Trash)).collect();
        let own = if self.support().join("SolidCraft/solidjak").is_dir() { "Auch deine eigenen Werkzeuge, Vorlagen und Schraubstöcke." } else { "Einstellungen und zuletzt geöffnete Dateien. Eigene Werkzeuge sind keine dabei." };
        add(Kind::Settings, format!("{own} Kommt in den Papierkorb."), settings, false, &mut found);

        let mut traces = Vec::new();
        for dir in ["Caches", "WebKit", "HTTPStorages", "Saved Application State", "Preferences", "Logs", "Application Support", "Logs/DiagnosticReports"] {
            for p in list(&self.home.join("Library").join(dir)) {
                let n = plain(&name(&p));
                // Die Spuren dieses Programms selbst räumt `last` weg, wenn das Fenster zu ist.
                let ours = n.starts_with(BUNDLE_ID) && !n.starts_with(OWN_ID) || dir != "Application Support" && (n.starts_with("solidjak") || n.starts_with("solidcraft"));
                if ours {
                    traces.push((p, How::Delete));
                }
            }
        }
        for dir in [Some(self.temp.clone()), self.temp_cache()].into_iter().flatten() {
            let ours = |n: &str| n.starts_with("solidcraft") || n.starts_with(BUNDLE_ID) && !n.starts_with(OWN_ID);
            traces.extend(list(&dir).into_iter().filter(|p| ours(&plain(&name(p)))).map(|p| (p, How::Delete)));
        }
        add(Kind::Traces, "Vorschaubilder, Absturzberichte und Fensterpositionen.".into(), traces, false, &mut found);

        let linked = self.linked();
        if !linked.is_empty() {
            add(Kind::Links, format!("Eintrag „solidcraft“ bei {}. Alles andere dort bleibt.", join(linked.iter().map(|(n, _)| (*n).to_string()))), vec![], true, &mut found);
        }

        let mut packages = Vec::new();
        for (dir, say) in [("Downloads", "Downloads"), ("Desktop", "Schreibtisch"), ("MEGA-Downloads", "MEGA-Downloads")] {
            let dir = self.home.join(dir);
            match fs::read_dir(&dir) {
                Err(e) if e.kind() == ErrorKind::PermissionDenied => found.closed.push(say.into()),
                _ => packages.extend(list(&dir).into_iter().filter(|p| is_package(p)).map(|p| (p, How::Trash))),
            }
        }
        let n = packages.iter().filter(|(p, _)| self.me.as_ref() != Some(p)).count();
        let names = join(packages.iter().filter(|(p, _)| self.me.as_ref() != Some(p)).take(3).map(|(p, _)| format!("„{}“", name(p))));
        let more = if n > 3 { format!(" und {} weitere", n - 3) } else { String::new() };
        add(Kind::Packages, format!("{names}{more}. Kommt in den Papierkorb."), packages, false, &mut found);

        if self.real && self.rustup().is_file() {
            for d in [".cargo", ".rustup"] {
                self.measure(&self.home.join(d), &mut seen, &mut total, report);
            }
            let bytes = total - found.items.iter().map(|i| i.bytes).sum::<u64>();
            found.items.push(Item { kind: Kind::Rust, text: "Damit hat dein Mac Update 23 bis 26 selbst gebaut. Nur behalten, wenn du damit eigene Programme baust.".into(), paths: vec![], bytes });
        }
        found
    }

    fn rustup(&self) -> PathBuf {
        self.home.join(".cargo/bin/rustup")
    }

    fn measure(&self, p: &Path, seen: &mut HashSet<(u64, u64)>, total: &mut u64, report: Report) {
        let Ok(m) = fs::symlink_metadata(p) else { return };
        if m.is_dir() {
            for e in list(p) {
                self.measure(&e, seen, total, report);
            }
            report(Step::Seen(*total));
        } else {
            *total += weight(&m, seen);
        }
    }

    fn env(&self) -> agent_setup::Env {
        // Unter Linux (nur beim Prüfen) sucht das Modul Claude woanders; `appdata` zeigt ihm den Ort.
        agent_setup::Env { home: Some(self.home.clone()), appdata: cfg!(not(target_os = "macos")).then(|| self.support()), local_appdata: None, xdg_config: None, codex_home: None }
    }

    /// Die KI-Programme, in deren Einstellungen SolidCraft steht, und die Datei dazu.
    fn linked(&self) -> Vec<(&'static str, PathBuf)> {
        AI_PROGRAMS.iter().map(|(n, f)| (*n, self.home.join(f))).filter(|(_, f)| mentions_us(f)).collect()
    }

    /// Laufende Programme aus einem Paket von Solid JAK: Nummer und Pfad.
    fn running(&self) -> Vec<(String, String)> {
        if !self.real {
            return vec![];
        }
        let own = std::process::id().to_string();
        parse_ps(&output("ps", &["-axo", "pid=,comm="]).unwrap_or_default()).into_iter().filter(|(pid, _)| *pid != own).collect()
    }

    /// Schließt Solid JAK. Das Hauptprogramm wird gebeten und fragt selbst nach Ungespeichertem;
    /// die Hilfsprogramme ohne Fenster werden beendet. Falsch, wenn es nach zwei Minuten noch offen ist.
    pub fn close(&self) -> bool {
        for turn in 0..240 {
            let open = self.running();
            for (pid, path) in &open {
                if path.ends_with("/solidcraft-cli") {
                    let _ = Command::new("kill").arg(pid).status();
                }
            }
            let mains: Vec<&str> = open.iter().filter_map(|(_, p)| p.strip_suffix("/Contents/MacOS/SolidJAK")).collect();
            if mains.is_empty() {
                return true;
            }
            if turn == 0 {
                for app in mains.iter().filter(|a| !a.contains(['"', '\\'])) {
                    // Mit dem ganzen Pfad: es kann mehrere Fassungen geben, gemeint ist die offene.
                    // Nicht warten: solange Solid JAK nach dem Speichern fragt, antwortet das Skript nicht.
                    let _ = Command::new("osascript").args(["-e", &format!("tell application \"{app}\" to quit")]).spawn();
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        false
    }

    /// Entfernt die Zeilen `kinds` der Liste.
    pub fn remove(&self, found: &Found, kinds: &[Kind], report: Report) -> Res<Done> {
        let items: Vec<&Item> = found.items.iter().filter(|i| kinds.contains(&i.kind)).collect();
        let total = items.iter().map(|i| i.bytes).sum();
        let mut count = Count { report, done: 0, total, seen: HashSet::new(), failed: vec![] };
        count.add(0);
        let inside = |d: &Path| items.iter().flat_map(|i| &i.paths).any(|(p, _)| d.starts_with(p));
        // Zuerst in Sicherheit bringen. Klappt das nicht, wird gar nichts gelöscht.
        let rescued = self.rescue(found.drawings.iter().filter(|d| inside(d)), &count)?;
        let mut done = Done { rescued, ..Done::default() };

        for i in &items {
            report(Step::Begin(i.kind));
            match i.kind {
                Kind::Links => self.unlink(&mut count),
                Kind::Rust => self.remove_rust(i.bytes, &mut count),
                Kind::Program | Kind::Traces if self.real => self.forget(i, &count),
                _ => {}
            }
            for (p, how) in &i.paths {
                if !self.allowed(p) {
                    count.fail(p, &"gehört nicht zu Solid JAK, bleibt");
                } else if *how == How::Empty {
                    self.drop_folder(p, &mut count);
                } else if *how == How::Trash {
                    let bytes = {
                        let mut n = 0;
                        self.measure(p, &mut count.seen, &mut n, &|_| {});
                        n
                    };
                    match self.trash(p) {
                        Ok(()) => {
                            done.trashed = true;
                            count.line(format!("Papierkorb  {}", self.say(p)));
                            count.add(bytes);
                        }
                        Err(e) => count.fail(p, &e),
                    }
                } else {
                    self.wipe(p, 0, &mut count);
                }
            }
            if i.kind == Kind::Builds {
                self.drop_folder(&self.home.join("SolidJAK"), &mut count);
            }
        }
        if count.failed.is_empty() {
            count.add(total);
        }
        done.failed = count.failed;
        Ok(done)
    }

    fn say(&self, p: &Path) -> String {
        p.strip_prefix(&self.home).map_or_else(|_| p.display().to_string(), |r| format!("~/{}", r.display()))
    }

    fn rescue<'a>(&self, files: impl Iterator<Item = &'a PathBuf>, count: &Count) -> Res<Option<(PathBuf, usize)>> {
        let folder = self.home.join(RESCUE);
        let mut n = 0;
        for f in files.filter(|f| f.is_file()) {
            fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
            let mut to = folder.join(name(f));
            let mut k = 2;
            while exists(&to) {
                let (stem, ext) = (f.file_stem().unwrap_or_default().to_string_lossy(), f.extension().unwrap_or_default().to_string_lossy());
                to = folder.join(format!("{stem} {k}.{ext}"));
                k += 1;
            }
            let wanted = fs::metadata(f).map_err(|e| format!("{}: {e}", f.display()))?.len();
            let got = fs::copy(f, &to).map_err(|e| format!("{} ließ sich nicht sichern, es wurde nichts gelöscht: {e}", f.display()))?;
            if got != wanted {
                return Err(format!("{} ließ sich nicht ganz sichern, es wurde nichts gelöscht", f.display()));
            }
            count.line(format!("gerettet  {}", self.say(f)));
            n += 1;
        }
        Ok((n > 0).then_some((folder, n)))
    }

    /// Löscht `p` Datei für Datei; was nicht geht, wird gemeldet und bleibt.
    fn wipe(&self, p: &Path, depth: usize, count: &mut Count) {
        let Ok(m) = fs::symlink_metadata(p) else { return };
        // Der Ordner mit diesem Programm kommt ganz zum Schluss, siehe `last`.
        if self.me.as_ref() == Some(&p.to_path_buf()) {
            return;
        }
        if !m.is_dir() {
            match fs::remove_file(p) {
                Err(e) if e.kind() != ErrorKind::NotFound => count.fail(p, &e),
                _ => {
                    let n = weight(&m, &mut count.seen);
                    count.add(n);
                }
            }
        } else {
            if fs::read_dir(p).is_err() || m.permissions().mode() & 0o300 != 0o300 {
                let _ = fs::set_permissions(p, fs::Permissions::from_mode(0o700));
            }
            // Der Finder legt in offenen Ordnern gern noch eine .DS_Store nach.
            for turn in 0..4 {
                for e in list(p) {
                    self.wipe(&e, depth + 1, count);
                }
                match fs::remove_dir(p) {
                    Err(e) if e.kind() == ErrorKind::DirectoryNotEmpty && turn < 3 && !self.holds_me(p) => {}
                    Err(e) if e.kind() != ErrorKind::NotFound && !self.holds_me(p) => {
                        // Den Grund nennt schon die Datei darin.
                        if e.kind() != ErrorKind::DirectoryNotEmpty {
                            count.fail(p, &e);
                        }
                        break;
                    }
                    _ => break,
                }
            }
        }
        if depth < 3 && !exists(p) && (m.is_dir() || depth == 0) {
            count.line(format!("entfernt  {}", self.say(p)));
        }
    }

    fn holds_me(&self, dir: &Path) -> bool {
        self.me.as_ref().is_some_and(|m| m.starts_with(dir))
    }

    /// Der Ordner `dir`, wenn er leer ist.
    fn drop_folder(&self, dir: &Path, count: &mut Count) {
        if exists(dir) && !self.holds_me(dir) {
            self.wipe(&dir.join(".DS_Store"), 9, count);
            if fs::remove_dir(dir).is_ok() {
                count.line(format!("entfernt  {}", self.say(dir)));
            }
        }
    }

    #[cfg(target_os = "macos")]
    fn trash(&self, p: &Path) -> Res<()> {
        use objc2_foundation::{NSFileManager, NSString, NSURL};
        // `SOLIDJAK_PROBE=papierkorb` prüft den echten Weg, gedacht für ein Disk-Image mit eigenem Papierkorb.
        if !self.real && std::env::var("SOLIDJAK_PROBE").as_deref() != Ok("papierkorb") {
            return self.trash_here(p);
        }
        let url = NSURL::fileURLWithPath(&NSString::from_str(&p.to_string_lossy()));
        NSFileManager::defaultManager().trashItemAtURL_resultingItemURL_error(&url, None).map_err(|e| e.localizedDescription().to_string())
    }

    #[cfg(not(target_os = "macos"))]
    fn trash(&self, p: &Path) -> Res<()> {
        self.trash_here(p)
    }

    /// Beim Prüfen: ein Papierkorb im Prüfordner.
    fn trash_here(&self, p: &Path) -> Res<()> {
        let bin = self.home.join(".Trash");
        fs::create_dir_all(&bin).and_then(|()| fs::rename(p, bin.join(name(p)))).map_err(|e| e.to_string())
    }

    /// Nimmt den Eintrag „solidcraft“ aus den Einstellungen der KI-Programme, mit derselben Regel
    /// wie Solid JAK selbst: sonst bleibt dort jedes Zeichen, wie es war.
    fn unlink(&self, count: &mut Count) {
        let before = self.linked();
        for client in agent_setup::quiet(&self.env(), "solidcraft-cli", true).removed {
            count.line(format!("Eintrag entfernt  {client}"));
        }
        for (_, file) in before.iter().filter(|(_, f)| !mentions_us(f)) {
            // Die Sicherheitskopie von eben und vom Eintragen nennt Solid JAK auch.
            let old = crate::safe_write::beside(file, ".bak");
            if mentions_us(&old) {
                let _ = fs::remove_file(old);
            }
        }
        for (left, _) in self.linked() {
            count.fail(Path::new(left), &"der Eintrag „solidcraft“ wurde von Hand geändert und bleibt");
        }
    }

    /// Was macOS sich zu Solid JAK gemerkt hat.
    fn forget(&self, item: &Item, count: &Count) {
        let register = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";
        for id in [BUNDLE_ID, "de.jak.solidjak.installer"] {
            let _ = output("tccutil", &["reset", "All", id]);
        }
        if item.kind == Kind::Program {
            for (p, _) in &item.paths {
                let _ = output(register, &["-u", &p.to_string_lossy()]);
            }
            count.line("macOS-Freigaben von Solid JAK zurückgesetzt".into());
            return;
        }
        // Nur die Datei zu löschen reicht nicht: macOS hält Einstellungen im Speicher.
        for id in item.paths.iter().filter(|(p, _)| p.parent().is_some_and(|d| d.ends_with("Preferences"))).filter_map(|(p, _)| name(p).strip_suffix(".plist").map(str::to_string)) {
            let _ = output("defaults", &["delete", &id]);
        }
        for service in ["SolidCraft agent chat", "SolidCraft tickets"] {
            // Je Aufruf ein Eintrag; mehr als eine Handvoll gibt es nicht.
            for _ in 0..20 {
                if output("security", &["delete-generic-password", "-s", service]).is_none() {
                    break;
                }
            }
        }
        count.line("macOS-Einstellungen und Anmeldedaten von Solid JAK zurückgesetzt".into());
    }

    fn remove_rust(&self, bytes: u64, count: &mut Count) {
        // Das offizielle Entfernen: nimmt auch die Zeile aus den Einstellungen des Terminals.
        match Command::new(self.rustup()).args(["self", "uninstall", "-y"]).output() {
            Ok(o) if o.status.success() => {
                count.line("Rust entfernt".into());
                count.add(bytes);
            }
            Ok(o) => count.fail(Path::new("Rust"), &String::from_utf8_lossy(&o.stderr).trim()),
            Err(e) => count.fail(Path::new("Rust"), &e),
        }
    }

    pub fn free(&self) -> Option<u64> {
        parse_df(&output("df", &["-k", "-P", &self.home.to_string_lossy()])?)
    }

    /// Steht Solid JAK fest im Dock? Das Symbol dort nimmt nur der Benutzer selbst heraus.
    pub fn in_dock(&self) -> bool {
        self.real && output("defaults", &["read", "com.apple.dock", "persistent-apps"]).is_some_and(|t| t.contains(&format!("\"{BUNDLE_ID}\"")))
    }

    /// Zum Schluss dieses Programm selbst, sein ZIP und seine Spuren. Läuft weiter, wenn das Fenster
    /// schon zu ist, weil das Fenster selbst noch bis zuletzt Dateien anlegt.
    pub fn last(&self) {
        let Some(me) = self.me.clone().filter(|m| of_ours(m) && name(m).starts_with("Solid JAK entfernen")) else { return };
        let mut paths = vec![me.clone()];
        if let Some(dir) = me.parent() {
            paths.extend(list(dir).into_iter().filter(|p| plain(&name(p)).starts_with("solidjakentfernen") && name(p).ends_with(".zip")));
        }
        for d in ["Caches", "WebKit", "HTTPStorages", "Saved Application State", "Preferences"] {
            for e in ["", ".plist", ".savedState", ".binarycookies"] {
                paths.push(self.home.join("Library").join(d).join(format!("{OWN_ID}{e}")));
            }
        }
        let folder = self.home.join("SolidJAK");
        // Den Ordner nur, wenn er danach leer ist: `rmdir` löscht nichts mit Inhalt.
        let script = "sleep 2; f=\"$1\"; shift; rm -rf -- \"$@\"; rm -f -- \"$f/.DS_Store\"; rmdir -- \"$f\" 2>/dev/null; exit 0";
        let _ = Command::new("/bin/sh").args(["-c", script, "sh"]).arg(folder).args(paths).current_dir("/").spawn();
    }
}

fn join(v: impl Iterator<Item = String>) -> String {
    v.collect::<Vec<_>>().join(", ")
}

/// Zeilen „ 123 /Pfad/…“: nur Programme aus einem Paket von Solid JAK.
fn parse_ps(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| l.trim().split_once(' '))
        .map(|(pid, path)| (pid.to_string(), path.trim().to_string()))
        .filter(|(_, p)| (p.ends_with("/Contents/MacOS/SolidJAK") || p.ends_with("/Contents/MacOS/solidcraft-cli")) && p.contains("/Solid JAK"))
        .collect()
}

fn parse_df(text: &str) -> Option<u64> {
    text.lines().nth(1)?.split_whitespace().nth(3)?.parse::<u64>().ok().map(|k| k * 1024)
}

#[cfg(test)]
#[path = "cleanup_tests.rs"]
mod tests;

//! Was der Installer tut: prüfen, sichern, kopieren, tauschen, entfernen. Ohne Fenster, damit
//! jeder Schritt geprüft werden kann. Grundregel: Die alte App bleibt an ihrem Platz, bis die neue
//! vollständig kopiert und geprüft daneben liegt.

use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::process::Command;

use sha2::{Digest as _, Sha256};

use crate::os::{self, APP, ASIDE, EXE, STAGE};

/// Die Nummer dieses Updates.
pub const VERSION: &str = env!("CARGO_PKG_VERSION_MAJOR");
/// So viel Platz bleibt neben App und Sicherung mindestens frei.
const SPARE: u64 = 300 * 1024 * 1024;

type Res<T> = Result<T, String>;

/// Wo alles liegt.
#[derive(Clone, Debug)]
pub struct Places {
    /// Der Benutzerordner.
    pub home: PathBuf,
    /// „Programme“ für alle Benutzer (nur auf dem Mac verschieden vom eigenen).
    pub programs: PathBuf,
    /// Ordner mit [`APP`] und `SHA256SUMS` im Installer.
    pub payload: PathBuf,
    /// Die Signatur prüfen (die Probe-Apps der Tests haben keine).
    pub signed: bool,
}

/// Ein Punkt der Prüfung vorab.
#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub ok: bool,
    pub title: String,
    pub text: String,
}

/// Was gerade wirklich geschieht. Jede Meldung entsteht an der Stelle, an der die Arbeit getan ist,
/// nie nach der Uhr.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Ein Abschnitt beginnt (0 …).
    Phase(usize),
    /// Bearbeitete Bytes von allen.
    Bytes { done: u64, total: u64 },
    /// Eine Zeile fürs Protokoll.
    Line(String),
    /// Ein Punkt der Prüfung vorab ist fertig.
    Item(usize, Check),
}

pub type Report<'a> = &'a dyn Fn(Step);

/// Zählt die Bytes über alle Abschnitte.
struct Count<'a> {
    report: Report<'a>,
    done: u64,
    total: u64,
}

impl Count<'_> {
    fn add(&mut self, n: u64) {
        self.done = (self.done + n).min(self.total);
        (self.report)(Step::Bytes { done: self.done, total: self.total });
    }

    fn line(&self, text: String) {
        (self.report)(Step::Line(text));
    }
}

/// Was der Installer geschafft hat, für die letzte Seite.
#[derive(Clone, Debug)]
pub struct Installed {
    pub app: PathBuf,
    pub backup: Option<PathBuf>,
    /// Kopierte und geprüfte Dateien des Programms und ihre Größe.
    pub files: usize,
    pub bytes: u64,
}

fn at(p: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |e| format!("{}: {e}", p.display())
}

fn exists(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

fn remove(p: &Path) -> Res<()> {
    match fs::symlink_metadata(p) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(at(p)(e)),
        Ok(m) if m.is_dir() => fs::remove_dir_all(p).map_err(at(p)),
        Ok(_) => fs::remove_file(p).map_err(at(p)),
    }
}

/// Alle Dateien und Verknüpfungen unter `root`, sortiert, mit ihrer Größe.
fn files(root: &Path) -> Res<Vec<(PathBuf, u64)>> {
    let mut out = Vec::new();
    let mut open = vec![root.to_path_buf()];
    while let Some(dir) = open.pop() {
        for e in fs::read_dir(&dir).map_err(at(&dir))? {
            let e = e.map_err(at(&dir))?;
            let m = fs::symlink_metadata(e.path()).map_err(at(&e.path()))?;
            if m.is_dir() {
                open.push(e.path());
            } else {
                out.push((e.path(), m.len()));
            }
        }
    }
    out.sort();
    Ok(out)
}

fn size(root: &Path) -> u64 {
    files(root).map_or(0, |f| f.iter().map(|x| x.1).sum())
}

/// Kopiert den Ordner `from` nach `to` (gibt es noch nicht).
fn copy(from: &Path, to: &Path, what: &str, count: &mut Count) -> Res<()> {
    fs::create_dir_all(to).map_err(at(to))?;
    for (p, bytes) in files(from)? {
        let rel = p.strip_prefix(from).map_err(|e| e.to_string())?;
        let target = to.join(rel);
        if let Some(d) = target.parent() {
            fs::create_dir_all(d).map_err(at(d))?;
        }
        let meta = fs::symlink_metadata(&p).map_err(at(&p))?;
        if meta.file_type().is_symlink() {
            #[cfg(unix)]
            std::os::unix::fs::symlink(fs::read_link(&p).map_err(at(&p))?, &target).map_err(at(&target))?;
            continue;
        }
        let (mut r, mut w) = (fs::File::open(&p).map_err(at(&p))?, fs::File::create(&target).map_err(at(&target))?);
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let n = r.read(&mut buf).map_err(at(&p))?;
            let Some(part) = buf.get(..n).filter(|b| !b.is_empty()) else { break };
            w.write_all(part).map_err(at(&target))?;
            count.add(n as u64);
        }
        w.sync_all().map_err(at(&target))?;
        fs::set_permissions(&target, meta.permissions()).map_err(at(&target))?;
        count.line(format!("{what}  {}  {}", short(&rel.to_string_lossy()), mb(bytes)));
    }
    Ok(())
}

/// Löscht `p` Datei für Datei.
fn remove_counted(p: &Path, count: &mut Count) -> Res<()> {
    if fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()) {
        for (f, n) in files(p)? {
            fs::remove_file(&f).map_err(at(&f))?;
            count.add(n);
        }
    }
    if exists(p) {
        remove(p)?;
        count.line(format!("entfernt  {}", p.display()));
    }
    Ok(())
}

fn hash(p: &Path, step: &mut dyn FnMut(u64)) -> Res<String> {
    let mut h = Sha256::new();
    let mut f = fs::File::open(p).map_err(at(p))?;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).map_err(at(p))?;
        let Some(part) = buf.get(..n).filter(|b| !b.is_empty()) else { break };
        h.update(part);
        step(n as u64);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Wartet, bis das Programm mit dieser Nummer zu ist, höchstens `most`. Wahr, wenn es zu ist.
pub fn wait_for_exit(pid: u32, most: std::time::Duration) -> bool {
    let begun = std::time::Instant::now();
    while os::alive(pid) {
        if begun.elapsed() >= most {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    true
}

impl Places {
    /// Aus dem laufenden Programm: auf dem Mac `…/Contents/MacOS/x` → `…/Contents/Resources/payload`,
    /// sonst steckt das Paket im Installer selbst ([`unpack_own`]).
    pub fn of_this_app() -> Res<Places> {
        let home = os::home().ok_or("Der Benutzerordner ist nicht bekannt")?;
        #[cfg(target_os = "macos")]
        let payload = {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            exe.parent().and_then(Path::parent).ok_or("Der Installer liegt nicht in einem Programmpaket")?.join("Resources/payload")
        };
        #[cfg(not(target_os = "macos"))]
        let payload = own_payload();
        Ok(Places { programs: os::programs(&home).0, home, payload, signed: cfg!(target_os = "macos") })
    }

    fn own_programs(&self) -> PathBuf {
        os::programs(&self.home).1
    }

    pub fn backups(&self) -> PathBuf {
        self.home.join("SolidJAK-Sicherungen")
    }

    /// Alle Stellen, an denen Solid JAK schon liegt.
    pub fn installed(&self) -> Vec<PathBuf> {
        let mut all: Vec<PathBuf> = [self.own_programs(), self.programs.clone()].into_iter().map(|d| d.join(APP)).filter(|p| exists(p)).collect();
        all.dedup();
        all
    }

    /// Wohin installiert wird: dorthin, wo es schon liegt, sonst nach „Programme“, und wenn das
    /// ohne Administrator nicht geht, in das eigene „Programme“.
    pub fn target(&self) -> PathBuf {
        if let Some(p) = self.installed().into_iter().next() {
            return p;
        }
        if self.programs == self.own_programs() {
            return self.programs.join(APP);
        }
        let probe = self.programs.join(format!(".solidjak-probe-{}", std::process::id()));
        let writable = fs::File::create_new(&probe).is_ok();
        if writable {
            let _ = fs::remove_file(&probe);
        }
        (if writable { self.programs.clone() } else { self.own_programs() }).join(APP)
    }

    /// Wurde ein früherer Lauf mitten im Tauschen abgebrochen (Strom weg), liegt die alte App noch
    /// unter dem Zwischennamen: zurückholen.
    fn repair(&self) -> Res<()> {
        for dir in [self.own_programs(), self.programs.clone()] {
            let (aside, app) = (dir.join(ASIDE), dir.join(APP));
            if exists(&aside) && !exists(&app) {
                fs::rename(&aside, &app).map_err(at(&app))?;
            }
        }
        Ok(())
    }

    /// Läuft Solid JAK (irgendeine installierte Fassung)?
    pub fn running(&self) -> bool {
        self.installed().iter().any(|p| os::running(&p.join(EXE)))
    }

    /// Bittet Solid JAK, sich zu beenden (es fragt selbst nach Ungespeichertem). Wahr, wenn es
    /// zu ist.
    pub fn quit(&self) -> bool {
        if !self.running() {
            return true;
        }
        for p in self.installed() {
            os::ask_to_quit(&p.join(EXE));
        }
        for _ in 0..240 {
            std::thread::sleep(std::time::Duration::from_millis(500));
            if !self.running() {
                return true;
            }
        }
        false
    }

    /// Prüft das mitgelieferte Programm gegen `SHA256SUMS`; `app` ist der Ordner im
    /// Paket oder die kopierte App selbst.
    fn verify(&self, app: &Path, count: &mut Count) -> Res<usize> {
        let list = self.payload.join("SHA256SUMS");
        let text = fs::read_to_string(&list).map_err(at(&list))?;
        let mut wanted = std::collections::BTreeMap::new();
        for l in text.lines().filter(|l| !l.trim().is_empty()) {
            let (sum, name) = l.split_once("  ").ok_or("Die Prüfliste ist beschädigt")?;
            wanted.insert(name.to_string(), sum.to_string());
        }
        if wanted.is_empty() {
            return Err("Die Prüfliste ist leer".into());
        }
        let mut seen = 0;
        for (p, n) in files(app)? {
            let name = p.strip_prefix(app).map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/");
            let sum = wanted.remove(&name).ok_or_else(|| format!("{name} gehört nicht zum Paket"))?;
            if hash(&p, &mut |n| count.add(n))? != sum {
                return Err(format!("{name} ist beschädigt"));
            }
            seen += 1;
            count.line(format!("geprüft  {}  {}  Prüfsumme {}…", short(&name), mb(n), sum.get(..8).unwrap_or(&sum)));
        }
        match wanted.keys().next() {
            Some(missing) => Err(format!("{missing} fehlt")),
            None => Ok(seen),
        }
    }

    /// Die vier Punkte der Prüfung vorab. Jeder wird gemeldet, sobald er wirklich fertig ist.
    pub fn check(&self, report: Report) -> Vec<Check> {
        let item = |ok: bool, good: &str, bad: &str, text: String| Check { ok, title: if ok { good.into() } else { bad.into() }, text };
        let mut v: Vec<Check> = Vec::new();
        let mut ready = |c: Check| {
            report(Step::Item(v.len(), c.clone()));
            v.push(c);
        };
        let (fits, text) = os::fits();
        ready(item(fits, &format!("Dein {} passt", os::COMPUTER), &format!("Dieser {} passt nicht", os::COMPUTER), text));
        let app = self.payload.join(APP);
        // Aus dem Installer selbst ausgepackt braucht es den Platz zweimal.
        let need = if cfg!(target_os = "macos") { size(&app) } else { 2 * own_size() } + self.installed().first().map_or(0, |p| size(p)) + SPARE;
        ready(match os::free_bytes(&self.home) {
            Some(f) => item(f > need, "Genug Platz", "Zu wenig Platz", format!("{} frei, gebraucht werden {}.", gb(f), gb(need))),
            None => item(true, "Genug Platz", "", "Der freie Platz ließ sich nicht ablesen.".into()),
        });
        let unpacked = unpack_own(&self.payload);
        let packed = size(&app);
        ready(match unpacked.and_then(|()| self.verify(&app, &mut Count { report, done: 0, total: packed })) {
            Ok(n) => item(true, "Paket vollständig", "", format!("{n} Dateien ({}) sind unbeschädigt.", mb(packed))),
            Err(e) => item(false, "", "Paket beschädigt", format!("{e}. Bitte den Installer neu laden.")),
        });
        let open = self.running();
        ready(item(
            !open,
            "Solid JAK ist geschlossen",
            "Solid JAK ist noch offen",
            if open { "Beim Beenden fragt es, ob du speichern willst." } else { "Es kann losgehen." }.into(),
        ));
        v
    }

    /// Sichert die alte Version, kopiert die neue daneben, prüft sie und tauscht dann.
    /// `stamp`: Datum für den Ordner der Sicherung.
    pub fn install(&self, stamp: &str, report: Report) -> Res<Installed> {
        if self.running() {
            return Err("Solid JAK ist noch offen. Bitte beenden und noch einmal versuchen.".into());
        }
        unpack_own(&self.payload)?;
        self.repair()?;
        let target = self.target();
        let dir = target.parent().ok_or("Kein Zielordner")?.to_path_buf();
        fs::create_dir_all(&dir).map_err(at(&dir))?;
        let (stage, aside) = (dir.join(STAGE), dir.join(ASIDE));
        remove(&aside)?;
        remove(&stage)?;
        let source = self.payload.join(APP);
        let had = exists(&target);
        let bytes = size(&source);
        // Gemessen wird in Bytes: die alte Version sichern, die neue kopieren, zurücklesen und
        // vergleichen, dann liest macOS sie für die Signatur noch einmal.
        let mut count = Count { report, done: 0, total: if had { size(&target) } else { 0 } + bytes * if self.signed { 3 } else { 2 } };

        report(Step::Phase(0));
        let mut backup = None;
        if had {
            let folder = self.backups().join(format!("{stamp}-vor-Update-{VERSION}"));
            let copy_to = folder.join(APP);
            count.line(format!("Sicherung nach {}", folder.display()));
            if let Err(e) = copy(&target, &copy_to, "gesichert", &mut count) {
                let _ = fs::remove_dir_all(&folder);
                return Err(format!("Die alte Version ließ sich nicht sichern, es wurde nichts verändert. {e}"));
            }
            backup = Some(copy_to);
        } else {
            count.line("Keine alte Version da, nichts zu sichern".into());
        }
        report(Step::Phase(1));
        count.line(format!("Kopieren nach {}", dir.display()));
        let ready = copy(&source, &stage, "kopiert", &mut count).and_then(|()| {
            report(Step::Phase(2));
            let n = self.verify(&stage, &mut count)?;
            #[cfg(target_os = "macos")]
            if self.signed {
                count.line("macOS prüft die Signatur …".into());
                signature(&stage)?;
                count.add(bytes);
                count.line("Signatur in Ordnung".into());
            }
            Ok(n)
        });
        let files = match ready {
            Ok(n) => n,
            Err(e) => {
                let _ = remove(&stage);
                return Err(format!("Die neue Version ließ sich nicht kopieren, die alte ist unverändert. {e}"));
            }
        };
        report(Step::Phase(3));
        if self.running() {
            let _ = remove(&stage);
            return Err("Solid JAK wurde inzwischen geöffnet. Bitte beenden und noch einmal versuchen.".into());
        }
        if had {
            fs::rename(&target, &aside).map_err(at(&target))?;
        }
        if let Err(e) = fs::rename(&stage, &target) {
            if had {
                let _ = fs::rename(&aside, &target);
            }
            let _ = remove(&stage);
            return Err(format!("Installieren nicht möglich, die alte Version ist wieder an ihrem Platz. {}", at(&target)(e)));
        }
        // Die alte liegt schon in den Sicherungen.
        let _ = remove(&aside);
        // Ohne Eintrag im Startmenü ist Solid JAK trotzdem installiert: sagen, nicht scheitern.
        if let Err(e) = os::integrate(&target, &self.home, VERSION) {
            count.line(format!("Nicht ins Startmenü eingetragen: {e}"));
        }
        count.line(format!("Installiert: {}", target.display()));
        Ok(Installed { app: target, backup, files, bytes })
    }

    /// Entfernt das Programm. Konstruktionen, G-Code und Wiederherstellungsdateien bleiben immer.
    pub fn uninstall(&self, keep_settings: bool, keep_backups: bool, report: Report) -> Res<()> {
        if self.running() {
            return Err("Solid JAK ist noch offen. Bitte beenden und noch einmal versuchen.".into());
        }
        self.repair()?;
        let settings = if keep_settings { vec![] } else { os::settings(&self.home) };
        let folders: Vec<PathBuf> = match fs::read_dir(self.backups()) {
            Ok(list) if !keep_backups => list.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect(),
            _ => vec![],
        };
        let apps = self.installed();
        let total = apps.iter().chain(&settings).map(|p| size(p)).sum::<u64>() + folders.iter().map(|f| size(&f.join(APP))).sum::<u64>();
        let mut count = Count { report, done: 0, total };
        report(Step::Phase(0));
        for p in &apps {
            remove_counted(p, &mut count)?;
        }
        os::forget(&self.home);
        report(Step::Phase(1));
        for p in &settings {
            remove_counted(p, &mut count)?;
        }
        if keep_settings {
            count.line("Werkzeuge und Einstellungen bleiben".into());
        }
        report(Step::Phase(2));
        for f in &folders {
            remove_counted(&f.join(APP), &mut count)?;
            // Nur leere Ordner: was sonst darin liegt, bleibt.
            let _ = fs::remove_dir(f);
        }
        if keep_backups {
            count.line("Gesicherte alte Versionen bleiben".into());
        } else {
            let _ = fs::remove_dir(self.backups());
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
fn signature(app: &Path) -> Res<()> {
    let o = Command::new("codesign").args(["--verify", "--strict", "--deep"]).arg(app).output().map_err(|e| e.to_string())?;
    if o.status.success() { Ok(()) } else { Err(format!("Signatur ungültig: {}", String::from_utf8_lossy(&o.stderr).trim())) }
}

/// Der Ordner, in den der Installer sein eigenes Paket auspackt; verschwindet mit [`clean_own`].
#[cfg(not(target_os = "macos"))]
fn own_payload() -> PathBuf {
    std::env::temp_dir().join(format!("solidjak-installer-{}", std::process::id()))
}

/// Das ZIP mit Programm und Prüfliste, hinten am Installer angehängt: so ist er eine einzige Datei
/// und läuft auch, wenn man ihn direkt im geöffneten ZIP anklickt.
#[cfg(not(target_os = "macos"))]
fn own_zip() -> Res<zip::ZipArchive<std::io::BufReader<fs::File>>> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let file = fs::File::open(&exe).map_err(at(&exe))?;
    zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(|_| "Im Installer steckt kein Programm".to_string())
}

fn own_size() -> u64 {
    #[cfg(target_os = "macos")]
    return 0;
    #[cfg(not(target_os = "macos"))]
    own_zip().ok().and_then(|z| z.decompressed_size()).and_then(|n| u64::try_from(n).ok()).unwrap_or(0)
}

/// Packt das eigene Paket einmal aus. In den Tests liegt schon eines da.
#[cfg(not(target_os = "macos"))]
fn unpack_own(to: &Path) -> Res<()> {
    if to.join("SHA256SUMS").is_file() {
        return Ok(());
    }
    let mut z = own_zip()?;
    remove(to)?;
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|e| e.to_string())?;
        let name = f.enclosed_name().ok_or("Das Paket enthält einen falschen Pfad")?;
        let target = to.join(name);
        if f.is_dir() {
            continue;
        }
        if let Some(d) = target.parent() {
            fs::create_dir_all(d).map_err(at(d))?;
        }
        let mut out = fs::File::create(&target).map_err(at(&target))?;
        std::io::copy(&mut f, &mut out).map_err(at(&target))?;
        #[cfg(unix)]
        if let Some(mode) = f.unix_mode() {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(&target, fs::Permissions::from_mode(mode & 0o777)).map_err(at(&target))?;
        }
    }
    Ok(())
}

/// Auf dem Mac liegt es schon im Programmpaket.
#[cfg(target_os = "macos")]
fn unpack_own(_to: &Path) -> Res<()> {
    Ok(())
}

/// Räumt das ausgepackte Paket weg.
#[cfg(not(target_os = "macos"))]
pub fn clean_own() {
    let _ = fs::remove_dir_all(own_payload());
}

fn gb(b: u64) -> String {
    let g = b as f64 / 1e9;
    if g >= 10.0 { format!("{g:.0} GB") } else { format!("{g:.1} GB").replace('.', ",") }
}

fn mb(b: u64) -> String {
    match b {
        100_000.. => format!("{:.1} MB", b as f64 / 1e6).replace('.', ","),
        1_000.. => format!("{:.1} kB", b as f64 / 1e3).replace('.', ","),
        _ => format!("{b} Byte"),
    }
}

/// Der Name im Protokoll: jede Datei des Programms liegt unter „Contents“, das sagt nichts.
fn short(name: &str) -> &str {
    name.strip_prefix("Contents/").unwrap_or(name)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt as _;
    use std::process::Command;

    struct Sandbox(PathBuf);

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const ICON: &str = "Contents/Resources/SolidJAK.icns";

    fn app(dir: &Path, text: &str) {
        for (p, t) in [(EXE, text), ("Contents/Info.plist", "plist"), (ICON, "icon")] {
            let p = dir.join(APP).join(p);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, t).unwrap();
        }
        #[cfg(unix)]
        fs::set_permissions(dir.join(APP).join(EXE), fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn sandbox(name: &str) -> (Sandbox, Places) {
        let root = std::env::temp_dir().join(format!("sj-installer-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let p = Places { home: root.join("home"), programs: if cfg!(target_os = "macos") { root.join("Programme") } else { os::programs(&root.join("home")).0 }, payload: root.join("payload"), signed: false };
        for d in [&p.home, &p.programs, &p.payload] {
            fs::create_dir_all(d).unwrap();
        }
        app(&p.payload, "neu");
        let base = p.payload.join(APP);
        let sums: String = files(&base).unwrap().iter().map(|(f, _)| format!("{}  {}\n", hash(f, &mut |_| {}).unwrap(), f.strip_prefix(&base).unwrap().to_string_lossy().replace('\\', "/"))).collect();
        fs::write(p.payload.join("SHA256SUMS"), sums).unwrap();
        (Sandbox(root), p)
    }

    fn version(app: &Path) -> String {
        fs::read_to_string(app.join(EXE)).unwrap()
    }

    fn quiet(_: Step) {}

    #[test]
    fn a_first_install_goes_to_programs_and_keeps_the_program_startable() {
        let (_s, p) = sandbox("first");
        let seen = RefCell::new(Vec::new());
        let done = p.install("d", &|s| seen.borrow_mut().push(s)).unwrap();
        assert_eq!((done.app.clone(), done.backup, done.files), (p.programs.join(APP), None, 3));
        assert_eq!(version(&done.app), "neu");
        #[cfg(unix)]
        assert_eq!(fs::metadata(done.app.join(EXE)).unwrap().permissions().mode() & 0o111, 0o111);
        let seen = seen.into_inner();
        let phases: Vec<usize> = seen.iter().filter_map(|s| if let Step::Phase(k) = s { Some(*k) } else { None }).collect();
        assert_eq!(phases, [0, 1, 2, 3]);
        assert_eq!(seen.iter().filter(|s| matches!(s, Step::Line(l) if l.starts_with("kopiert"))).count(), 3, "eine Zeile je Datei");
        real_bytes(&seen, done.bytes * 2);
        assert_eq!(fs::read_dir(&p.programs).unwrap().count(), 1, "nichts Halbes bleibt liegen");
    }

    /// Der Balken zählt genau die gelesenen Bytes: nie zurück, nie vor der Arbeit fertig, am Ende voll.
    fn real_bytes(seen: &[Step], total: u64) {
        let bytes: Vec<(u64, u64)> = seen.iter().filter_map(|s| if let Step::Bytes { done, total } = s { Some((*done, *total)) } else { None }).collect();
        assert!(bytes.windows(2).all(|w| w[0].0 < w[1].0), "{bytes:?}");
        assert!(bytes.iter().all(|b| b.1 == total), "{total}: {bytes:?}");
        assert_eq!(bytes.last(), Some(&(total, total)));
    }

    #[test]
    fn an_update_stays_where_the_old_version_is_and_backs_it_up() {
        let (_s, p) = sandbox("update");
        app(&p.own_programs(), "alt");
        let seen = RefCell::new(Vec::new());
        let old = size(&p.own_programs().join(APP));
        let done = p.install("2026-12-27", &|s| seen.borrow_mut().push(s)).unwrap();
        real_bytes(&seen.into_inner(), old + done.bytes * 2);
        let (at, backup) = (done.app, done.backup);
        assert_eq!(at, p.own_programs().join(APP));
        assert_eq!(version(&at), "neu");
        assert_eq!(version(&backup.unwrap()), "alt");
        assert_eq!(fs::read_dir(p.own_programs()).unwrap().count(), 1);
    }

    #[test]
    fn a_damaged_package_changes_nothing() {
        for damage in ["ändern", "löschen", "dazu"] {
            let (_s, p) = sandbox(&format!("damaged-{damage}"));
            app(&p.own_programs(), "alt");
            let icon = p.payload.join(APP).join(ICON);
            match damage {
                "ändern" => fs::write(&icon, "kaputt").unwrap(),
                "löschen" => fs::remove_file(&icon).unwrap(),
                _ => fs::write(icon.with_extension("txt"), "fremd").unwrap(),
            }
            let seen = RefCell::new(Vec::new());
            let items = p.check(&|s| seen.borrow_mut().push(s));
            assert!(!items[2].ok);
            let told: Vec<Check> = seen.into_inner().into_iter().filter_map(|s| if let Step::Item(_, c) = s { Some(c) } else { None }).collect();
            assert_eq!(told, items, "jeder Punkt wird einzeln gemeldet");
            let e = p.install("d", &quiet).unwrap_err();
            assert!(e.contains("die alte ist unverändert"), "{e}");
            assert_eq!(version(&p.own_programs().join(APP)), "alt");
            assert_eq!(fs::read_dir(p.own_programs()).unwrap().count(), 1);
        }
    }

    #[test]
    fn a_run_stopped_while_swapping_is_repaired() {
        let (_s, p) = sandbox("stopped");
        app(&p.own_programs(), "alt");
        fs::rename(p.own_programs().join(APP), p.own_programs().join(ASIDE)).unwrap();
        fs::create_dir_all(p.own_programs().join(STAGE).join("Contents")).unwrap();
        // Ohne die Reparatur läge die alte Version nur noch unter dem Zwischennamen.
        let (at, backup) = p.repaired_install();
        assert_eq!(version(&at), "neu");
        assert_eq!(version(&backup.unwrap()), "alt");
        assert_eq!(fs::read_dir(p.own_programs()).unwrap().count(), 1);
    }

    impl Places {
        fn repaired_install(&self) -> (PathBuf, Option<PathBuf>) {
            let done = self.install("d", &quiet).unwrap();
            (done.app, done.backup)
        }
    }

    #[test]
    fn uninstall_never_touches_designs_and_follows_the_choice() {
        for (settings, backups) in [(true, true), (false, false)] {
            let (_s, p) = sandbox(&format!("un-{settings}"));
            app(&p.own_programs(), "alt");
            p.install("d", &quiet).unwrap();
            let [window, own] = os::settings(&p.home).try_into().unwrap();
            let tools = own.join("meine_werkzeuge.json");
            let kept = [p.home.join("Teil.sc"), p.home.join("Teil.tap"), own.with_file_name("recovery").join("Teil.sc"), p.backups().join(format!("d-vor-Update-{VERSION}/Notiz.txt"))];
            for f in kept.iter().chain([&tools, &window.join("app.ron")]) {
                fs::create_dir_all(f.parent().unwrap()).unwrap();
                fs::write(f, "x").unwrap();
            }
            let seen = RefCell::new(Vec::new());
            p.uninstall(settings, backups, &|s| seen.borrow_mut().push(s)).unwrap();
            let seen = seen.into_inner();
            assert!(matches!(seen.iter().rev().find(|s| matches!(s, Step::Bytes { .. })), Some(Step::Bytes { done, total }) if done == total), "{seen:?}");
            assert!(p.installed().is_empty());
            assert!(kept.iter().all(|f| f.exists()));
            assert_eq!((tools.exists(), window.exists()), (settings, settings));
            assert_eq!(p.backups().join(format!("d-vor-Update-{VERSION}")).join(APP).exists(), backups);
        }
    }

    #[test]
    fn an_update_waits_until_the_program_is_closed() {
        let mut program = if cfg!(windows) { Command::new("ping").args(["-n", "2", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn() } else { Command::new("sleep").arg("0.4").spawn() }.unwrap();
        let ms = std::time::Duration::from_millis;
        assert!(!wait_for_exit(program.id(), ms(50)), "läuft noch");
        assert!(wait_for_exit(program.id(), ms(5000)));
        program.wait().unwrap();
        assert!(wait_for_exit(program.id(), ms(0)), "gibt es nicht mehr");
    }

    #[test]
    fn texts_and_system_answers() {
        assert_eq!((gb(48_300_000_000), gb(1_250_000_000)), ("48 GB".into(), "1,2 GB".into()));
        assert_eq!((mb(184_260_000), mb(1_490)), ("184,3 MB".into(), "1,5 kB".into()));
        assert_eq!((mb(8), short("Contents/MacOS/SolidJAK"), short("x")), ("8 Byte".into(), "MacOS/SolidJAK", "x"));
    }
}

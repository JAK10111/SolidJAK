//! 28 (JAK, „auf jeden Fall“): der Update-Knopf. Er sucht in der öffentlichen Ablage bei GitHub
//! (seit 31, ohne Zugangscode) oder im Ordner „Downloads“ nach einem neueren Paket von Solid JAK, zeigt, was sich beim Zeichnen und was sich beim Fräsen ändert, und
//! gibt es nach dem Beenden an den Installer weiter, der die alte Version sichert und tauscht.
//!
//! Angenommen wird nur ein Paket mit unserer Unterschrift (`update.json.minisig`). Sie deckt
//! `update.json`, und darin steht die Prüfsumme jeder Datei. Ein Update von SolidCraft selbst kommt
//! nie über Solid JAK: dessen Suche ist aus ([`crate::update::tick`]).

use std::collections::BTreeMap;
use std::io::{Read, Write as _};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use solidcraft_engine::plugin::jak_http::{self, Refusal};

use crate::SolveApp;
use crate::ui_kit;

/// Die Nummer dieser Version von Solid JAK.
pub const VERSION: u32 = 31;
/// Unter diesem Namen findet Linux Symbol und Startmenü-Eintrag zum Fenster
/// (`de.jak.solidjak.desktop`, legt der Installer an).
pub const WINDOW_ID: &str = "de.jak.solidjak";
/// Der öffentliche Teil des Schlüssels, mit dem Updates unterschrieben sind.
const PUBLIC_KEY: &str = "RWSpBpAFRAw4vIpa0xF32e8lwVwgvORirZQQ8ytwq/AWQ7GIG2xtrFkg";
const LISTING: &str = "update.json";
const SIGNATURE: &str = "update.json.minisig";
/// Nach so vielen Sekunden wird im offenen Programm wieder nachgesehen, nach einem Fehler früher.
const AGAIN: f64 = 24.0 * 3600.0;
const AFTER_FAILURE: f64 = 3600.0;
/// Mehr wird von Angaben und Unterschrift nicht gelesen.
const MAX_TEXT: u64 = 4 * 1024 * 1024;
/// Größer ist kein Paket (Bytes, ausgepackt).
const MAX_PACKAGE: u64 = 4 * 1024 * 1024 * 1024;

type Answer<T> = Result<T, String>;

/// Ein Betriebssystem mit eigenem Paket.
#[derive(Debug, PartialEq)]
struct System {
    /// So heißt es in `update.json` und so heißt sein Ordner in der Ablage.
    name: &'static str,
    /// Das Programm im Paket, das installiert.
    program: &'static str,
    /// So endet der Name seines Pakets: „Solid JAK 31 Mac.zip“, bei GitHub „Solid.JAK.31.Mac.zip“.
    zip: &'static str,
}

const MAC: System = System { name: "mac", program: "Solid JAK installieren.app/Contents/MacOS/SolidJAK-Installer", zip: "mac.zip" };
const WINDOWS: System = System { name: "windows", program: "Solid JAK installieren.exe", zip: "windows.zip" };
const LINUX: System = System { name: "linux", program: "Solid JAK installieren", zip: "linux.zip" };
/// Dieser Rechner (die Tests spielen überall Mac).
const HERE: System = if cfg!(any(test, target_os = "macos")) {
    MAC
} else if cfg!(windows) {
    WINDOWS
} else {
    LINUX
};

fn mac() -> String {
    MAC.name.into()
}

/// Was in einem Paket steckt, `update.json`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
struct Listing {
    version: u32,
    /// Für welches Betriebssystem ([`System::name`]; bis 29 gab es nur den Mac).
    #[serde(default = "mac")]
    system: String,
    /// Die Version von SolidCraft darin.
    solidcraft: String,
    /// Neues beim Zeichnen.
    cad: Vec<String>,
    /// Was sich beim Fräsen ändert (leer: nichts).
    cam: Vec<String>,
    /// So viele Testteile geben genau denselben G-Code wie mit der Version davor.
    same_gcode: u32,
    files: BTreeMap<String, Entry>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
struct Entry {
    sha256: String,
    size: u64,
    /// Ein Programm (ausführbar).
    run: bool,
}

/// Wo ein Paket liegt: als ZIP, schon ausgepackt (Safari macht das von allein), oder noch in der
/// Ablage bei GitHub.
#[derive(Clone, Debug, PartialEq)]
enum Place {
    /// Die Datei und der Ordner darin („Solid JAK 29/“).
    Zip(PathBuf, String),
    Folder(PathBuf),
    /// Das ZIP dort, noch nicht geladen.
    Online(Asset),
}

type Zip = zip::ZipArchive<std::io::BufReader<std::fs::File>>;

fn open_zip(path: &Path) -> Answer<Zip> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(|e| e.to_string())
}

/// Ein geprüftes Paket.
#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    place: Place,
    listing: Listing,
}

/// Ein Pfad im Paket, der nur nach unten führt.
fn inside(name: &str) -> bool {
    !name.is_empty() && !name.contains(['\\', ':', '\0']) && Path::new(name).components().all(|c| matches!(c, Component::Normal(_)))
}

fn read_text(from: impl Read, name: &str) -> Answer<Vec<u8>> {
    let mut v = Vec::new();
    from.take(MAX_TEXT + 1).read_to_end(&mut v).map_err(|e| format!("{name}: {e}"))?;
    if v.len() as u64 > MAX_TEXT { Err(format!("{name} ist zu groß")) } else { Ok(v) }
}

/// Das Paket in `path`. `None`: es ist keines, eines von vor dem Update-Knopf, oder für ein anderes
/// Betriebssystem.
fn open_package(path: &Path, key: &str, system: &System) -> Answer<Option<Package>> {
    let (place, listing, signature) = if path.is_dir() {
        let read = |name: &str| match std::fs::File::open(path.join(name)) {
            Ok(f) => read_text(f, name).map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{name}: {e}")),
        };
        (Place::Folder(path.to_path_buf()), read(LISTING)?, read(SIGNATURE)?)
    } else {
        let mut z = open_zip(path)?;
        let Some(name) =
            z.file_names().flatten().find(|n| n.split_once('/').is_some_and(|(_, rest)| rest == LISTING)).map(std::borrow::Cow::into_owned)
        else {
            return Ok(None);
        };
        let root = name.trim_end_matches(LISTING).to_string();
        let mut read = |name: &str| match z.by_name(&format!("{root}{name}")) {
            Ok(f) => read_text(f, name).map(Some),
            Err(zip::result::ZipError::FileNotFound) => Ok(None),
            Err(e) => Err(format!("{name}: {e}")),
        };
        let (listing, signature) = (read(LISTING)?, read(SIGNATURE)?);
        (Place::Zip(path.to_path_buf(), root), listing, signature)
    };
    let Some(listing) = listing else { return Ok(None) };
    let signature = signature.ok_or("Die Unterschrift fehlt")?;
    Ok(accept(&listing, &signature, key, system)?.map(|listing| Package { place, listing }))
}

/// Liest eine Liste, wenn die Unterschrift stimmt. `None`: sie ist für ein anderes Betriebssystem.
fn accept(listing: &[u8], signature: &[u8], key: &str, system: &System) -> Answer<Option<Listing>> {
    signed(listing, signature, key)?;
    let listing: Listing = serde_json::from_slice(listing).map_err(|e| format!("{LISTING}: {e}"))?;
    if listing.system != system.name {
        return Ok(None);
    }
    if !listing.files.contains_key(system.program) {
        return Err("Der Installer fehlt".into());
    }
    if !listing.files.keys().all(|n| inside(n)) || listing.files.values().try_fold(0u64, |n, f| n.checked_add(f.size)).is_none_or(|n| n > MAX_PACKAGE)
    {
        return Err("Die Liste der Dateien stimmt nicht".into());
    }
    Ok(Some(listing))
}

fn signed(data: &[u8], signature: &[u8], key: &str) -> Answer<()> {
    let wrong = |_| "Die Unterschrift stimmt nicht".to_string();
    let key = minisign_verify::PublicKey::from_base64(key).map_err(wrong)?;
    let text = std::str::from_utf8(signature).map_err(|_| "Die Unterschrift ist beschädigt".to_string())?;
    let signature = minisign_verify::Signature::decode(text).map_err(wrong)?;
    key.verify(data, &signature, false).map_err(wrong)
}

/// Was die Suche gefunden hat.
#[derive(Clone, Debug, Default, PartialEq)]
struct Found {
    /// Das neueste Paket, wenn es neuer ist als `VERSION`.
    newer: Option<Package>,
    /// Pakete, die nicht angenommen wurden, und warum.
    refused: Vec<String>,
}

/// Sucht in `dir` nach Paketen: „Solid JAK 30.zip“, „Solid JAK 29 (1).zip“, „Solid JAK 29“.
fn look(dir: &Path, key: &str, version: u32, system: &System) -> Answer<Found> {
    let mut found = Found::default();
    for e in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
        let path = e.map_err(|e| e.to_string())?.path();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if !name.starts_with("Solid JAK ") || !(path.is_dir() || name.to_lowercase().ends_with(".zip")) {
            continue;
        }
        match open_package(&path, key, system) {
            Ok(Some(p)) if p.listing.version > found.newer.as_ref().map_or(version, |n| n.listing.version) => found.newer = Some(p),
            Ok(_) => {}
            Err(e) => found.refused.push(format!("„{name}“: {e}")),
        }
    }
    found.refused.sort();
    Ok(found)
}

/// Der Weg zur Ablage bei GitHub. Liste und Unterschrift liegen dort im Quelltext unter
/// `updates/<System>/`, das Paket hängt an der Veröffentlichung `v<Nummer>`.
#[derive(Clone)]
struct Net(jak_http::Fetch);

/// Eine Veröffentlichung bei GitHub.
#[derive(Deserialize)]
struct Release {
    assets: Vec<Asset>,
}

/// Eine Datei daran.
#[derive(Clone, Debug, PartialEq, Deserialize)]
struct Asset {
    id: u64,
    name: String,
    size: u64,
}

impl Asset {
    fn path(&self) -> String {
        format!("{}{}", jak_http::ASSETS, self.id)
    }

    /// Das Paket für `system` (GitHub macht aus Leerzeichen Punkte).
    fn fits(&self, system: &System) -> bool {
        self.name.to_lowercase().strip_suffix(system.zip).is_some_and(|front| front.ends_with(['.', ' ', '-', '_']))
    }
}

fn listed(system: &System, name: &str) -> String {
    format!("{}updates/{}/{name}", jak_http::CONTENTS, system.name)
}

impl Net {
    fn text(&self, path: &str) -> Result<Vec<u8>, Refusal> {
        let mut out = Vec::new();
        (self.0)(path, MAX_TEXT, &mut out, &|_, _| true)?;
        Ok(out)
    }

    /// Das Paket für dieses Betriebssystem, wenn es neuer ist. Geladen werden nur Liste und Unterschrift.
    fn look(&self, key: &str, version: u32, system: &System) -> Result<Found, Refusal> {
        let mut found = Found::default();
        match accept(&self.text(&listed(system, LISTING))?, &self.text(&listed(system, SIGNATURE))?, key, system) {
            Ok(Some(l)) if l.version <= version => {}
            Ok(Some(l)) => {
                let soon = || Refusal::Other(format!("Solid JAK {} ist angekündigt, das Paket liegt aber noch nicht bereit. Bitte später noch einmal suchen.", l.version));
                let release = match self.text(&format!("releases/tags/v{}", l.version)) {
                    Err(Refusal::Missing) => return Err(soon()),
                    answer => answer?,
                };
                let release: Release = serde_json::from_slice(&release).map_err(|e| Refusal::Other(format!("GitHub antwortet unverständlich: {e}")))?;
                let zip = release.assets.into_iter().find(|a| a.fits(system)).ok_or_else(soon)?;
                found.newer = Some(Package { place: Place::Online(zip), listing: l });
            }
            Ok(None) => found.refused.push("Das Paket in der Ablage ist für ein anderes Betriebssystem".into()),
            Err(e) => found.refused.push(format!("Das Paket in der Ablage: {e}")),
        }
        Ok(found)
    }
}

/// Wie weit das Laden und Auspacken ist.
#[derive(Default)]
struct Progress {
    done: AtomicU64,
    stop: AtomicBool,
}

impl Package {
    fn size(&self) -> u64 {
        self.listing.files.values().map(|f| f.size).sum()
    }

    /// So viele Bytes müssen erst noch geladen werden.
    fn to_load(&self) -> u64 {
        if let Place::Online(zip) = &self.place { zip.size } else { 0 }
    }

    /// Lädt die ZIP-Datei nach `to` und prüft, dass genau dieses Paket darin ist.
    fn load(&self, net: &Net, to: &Path, key: &str, system: &System, progress: &Progress) -> Answer<Package> {
        let Place::Online(zip) = &self.place else { return Ok(self.clone()) };
        let size = self.to_load();
        if size > MAX_PACKAGE {
            return Err("Das Paket ist zu groß".into());
        }
        let at = |e: std::io::Error| format!("{}: {e}", to.display());
        if let Some(dir) = to.parent() {
            std::fs::create_dir_all(dir).map_err(at)?;
        }
        let mut out = std::io::BufWriter::new(std::fs::File::create(to).map_err(at)?);
        let tell = |done: u64, _: Option<u64>| {
            progress.done.store(done, Ordering::Relaxed);
            !progress.stop.load(Ordering::Relaxed)
        };
        (net.0)(&zip.path(), size, &mut out, &tell).map_err(|e| e.to_string())?;
        out.flush().map_err(at)?;
        drop(out);
        progress.done.store(size, Ordering::Relaxed);
        match open_package(to, key, system)? {
            Some(p) if p.listing == self.listing => Ok(p),
            _ => Err("Das geladene Paket ist ein anderes als angekündigt".into()),
        }
    }

    /// Packt nach `to` aus und prüft dabei jede Datei gegen die Liste.
    fn unpack(&self, to: &Path, progress: &Progress) -> Answer<()> {
        let at = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
        clear(to)?;
        std::fs::create_dir_all(to).map_err(|e| at(to, e))?;
        let mut zip = match &self.place {
            Place::Zip(path, _) => Some(open_zip(path)?),
            Place::Folder(_) => None,
            Place::Online(..) => return Err("Das Paket ist noch nicht geladen".into()),
        };
        for (name, entry) in &self.listing.files {
            let target = to.join(name);
            if let Some(dir) = target.parent() {
                std::fs::create_dir_all(dir).map_err(|e| at(dir, e))?;
            }
            // Byte für Byte abschreiben: so kommt nur mit, was die Unterschrift deckt.
            let mut out = std::fs::File::create_new(&target).map_err(|e| at(&target, e))?;
            match (&self.place, &mut zip) {
                (Place::Zip(_, root), Some(z)) => {
                    copy_checked(z.by_name(&format!("{root}{name}")).map_err(|e| format!("{name}: {e}"))?, &mut out, name, entry, progress)?
                }
                (Place::Online(..), _) => return Err("Das Paket ist noch nicht geladen".into()),
                (Place::Zip(path, _) | Place::Folder(path), _) => {
                    let from = path.join(name);
                    copy_checked(std::fs::File::open(&from).map_err(|e| at(&from, e))?, &mut out, name, entry, progress)?;
                }
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let mode = std::fs::Permissions::from_mode(if entry.run { 0o755 } else { 0o644 });
                out.set_permissions(mode).map_err(|e| at(&target, e))?;
            }
        }
        Ok(())
    }
}

fn copy_checked(mut from: impl Read, out: &mut std::fs::File, name: &str, entry: &Entry, progress: &Progress) -> Answer<()> {
    let (mut hash, mut size, mut buffer) = (Sha256::new(), 0u64, vec![0u8; 1 << 20]);
    loop {
        if progress.stop.load(Ordering::Relaxed) {
            return Err("Abgebrochen".into());
        }
        let n = from.read(&mut buffer).map_err(|e| format!("{name}: {e}"))?;
        if n == 0 {
            break;
        }
        size += n as u64;
        if size > entry.size {
            return Err(format!("{name} ist beschädigt"));
        }
        hash.update(&buffer[..n]);
        out.write_all(&buffer[..n]).map_err(|e| format!("{name}: {e}"))?;
        progress.done.fetch_add(n as u64, Ordering::Relaxed);
    }
    let sum: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if size == entry.size && sum == entry.sha256 { Ok(()) } else { Err(format!("{name} ist beschädigt")) }
}

/// Entfernt den eigenen Arbeitsordner.
fn clear(dir: &Path) -> Answer<()> {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {e}", dir.display())),
        _ => Ok(()),
    }
}

/// Was sich Solid JAK über Updates merkt (`solidjak/update.json`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// Die Version, die zuletzt lief.
    ran: u32,
    /// Die Version, mit der zuletzt gesucht wurde. macOS fragt nach jedem Update neu, ob Solid JAK
    /// in „Downloads“ sehen darf: erst nach einem Klick, nie von allein beim Start.
    looked: u32,
    /// Schon einmal bei GitHub gesucht: ab dann täglich von allein nachsehen (in 30 hieß es `code`).
    #[serde(alias = "code")]
    online: bool,
}

#[derive(Default)]
enum Step {
    /// Vor der ersten Suche in „Downloads“: was gleich passiert.
    #[default]
    Ask,
    Looking,
    /// Kein neueres Paket (mit denen, die nicht angenommen wurden).
    None(Vec<String>),
    Offer(Package),
    Unpacking(Package, Arc<Progress>),
    /// Solid JAK beendet sich gleich und gibt an den Installer in diesem Ordner weiter.
    Leaving(PathBuf),
    Failed(String),
}

enum Done {
    Looked(Answer<Found>),
    /// In der Ablage bei GitHub nachgesehen.
    Asked(Result<Found, Refusal>),
    Unpacked(Answer<PathBuf>),
}

/// Der Stand des Update-Knopfs.
#[derive(Default)]
pub struct JakUpdate {
    pub open: bool,
    step: Step,
    job: Option<Receiver<Done>>,
    started: bool,
    /// Zuletzt in „Downloads“ gesucht, nicht in der Ablage.
    downloads: bool,
    /// Wann wieder von allein nachgesehen wird (Uhr des Fensters).
    next: Option<f64>,
    /// Der Haken bei „am CAM ändert sich etwas“, und ob er gefehlt hat.
    read_cam: bool,
    asked_cam: bool,
}

/// Der Ordner, in dem Pakete ankommen (`SOLIDJAK_UPDATE_DIR` zum Prüfen).
fn downloads() -> Option<PathBuf> {
    let var = |n: &str| std::env::var_os(n).filter(|v| !v.is_empty()).map(PathBuf::from);
    var("SOLIDJAK_UPDATE_DIR").or_else(|| Some(var("HOME").or_else(|| var("USERPROFILE"))?.join("Downloads")))
}

fn own_dir() -> Option<PathBuf> {
    solidcraft_engine::recovery::data_dir().map(|d| d.join("solidjak"))
}

fn kept() -> Kept {
    own_dir().and_then(|d| std::fs::read(d.join(LISTING)).ok()).and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default()
}

fn keep(k: &Kept) {
    let saved = own_dir().ok_or_else(|| "kein Ordner".to_string()).and_then(|d| {
        std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
        let text = serde_json::to_vec_pretty(k).map_err(|e| e.to_string())?;
        solidcraft_engine::io::safe_write::write_atomic_no_follow(&d.join(LISTING), &text).map_err(|e| e.to_string())
    });
    if let Err(e) = saved {
        log::warn!("Update-Knopf: {e}");
    }
}

/// Rechnet `work` neben dem Fenster und weckt es danach.
fn run(app: &mut SolveApp, ctx: &egui::Context, work: impl FnOnce() -> Done + Send + 'static) {
    let (tell, job) = std::sync::mpsc::channel();
    let ctx = ctx.clone();
    let started = std::thread::Builder::new().name("solidjak-update".into()).spawn(move || {
        let _ = tell.send(work());
        ctx.request_repaint();
    });
    match started {
        Ok(_) => app.updater.jak.job = Some(job),
        Err(e) => app.updater.jak.step = Step::Failed(e.to_string()),
    }
}

/// Jedes Bild: beim ersten aufräumen und, wenn mit dieser Version schon einmal gesucht wurde, still
/// noch einmal suchen; danach Ergebnisse abholen.
pub fn tick(app: &mut SolveApp, ctx: &egui::Context) {
    if !app.updater.jak.started {
        app.updater.jak.started = true;
        if !cfg!(any(test, target_arch = "wasm32")) {
            first_frame(app, ctx);
        }
    }
    let now = ctx.input(|i| i.time);
    if app.updater.jak.job.is_none()
        && app.updater.jak.next.is_some_and(|t| now >= t)
        && matches!(app.updater.jak.step, Step::Ask | Step::None(_) | Step::Failed(_))
    {
        app.updater.jak.next = None;
        ask(app, ctx);
    }
    let done = match app.updater.jak.job.as_ref().map(Receiver::try_recv) {
        None | Some(Err(TryRecvError::Empty)) => return,
        Some(Err(TryRecvError::Disconnected)) => Done::Unpacked(Err("Die Arbeit ist abgebrochen".into())),
        Some(Ok(done)) => done,
    };
    app.updater.jak.job = None;
    app.updater.jak.step = match done {
        Done::Looked(Ok(Found { newer: Some(p), .. })) | Done::Asked(Ok(Found { newer: Some(p), .. })) => Step::Offer(p),
        Done::Looked(Ok(f)) => Step::None(f.refused),
        Done::Asked(answer) => {
            app.updater.jak.next = Some(now + if answer.is_ok() { AGAIN } else { AFTER_FAILURE });
            match answer {
                Ok(f) => Step::None(f.refused),
                Err(e) => Step::Failed(format!("{e}")),
            }
        }
        Done::Looked(Err(e)) => {
            let allow = if HERE == MAC {
                " In den Systemeinstellungen unter Datenschutz & Sicherheit, Dateien & Ordner kannst du es Solid JAK erlauben."
            } else {
                ""
            };
            Step::Failed(format!("In deinen Ordner „Downloads“ kann ich nicht sehen: {e}.{allow}"))
        }
        Done::Unpacked(Ok(dir)) => {
            leave(app, &dir);
            Step::Leaving(dir)
        }
        Done::Unpacked(Err(e)) => Step::Failed(format!("Das Update wurde nicht gemacht, es bleibt alles, wie es ist. {e}")),
    };
}

fn first_frame(app: &mut SolveApp, ctx: &egui::Context) {
    let mut k = kept();
    if k.ran != VERSION {
        if k.ran > 0 && k.ran < VERSION {
            app.set_status(format!("Jetzt läuft Solid JAK {VERSION}. Die alte Version {} liegt im Ordner „SolidJAK-Sicherungen“.", k.ran), false);
        }
        // 31: bis 30 gab es nur die JAK Fräse. Wer sie hat, muss nichts neu eintragen.
        if (1..31).contains(&k.ran) && solidcraft_engine::cmd::own_machine::path().is_some_and(|p| !p.exists())
            && let Err(e) = solidcraft_engine::cmd::own_machine::put(&solidcraft_engine::cam::Machine::jak_mill())
        {
            log::warn!("{e}");
        }
        k.ran = VERSION;
        keep(&k);
    }
    // Das ausgepackte Paket vom letzten Mal braucht niemand mehr.
    if let Some(dir) = own_dir().map(|d| d.join("update")).filter(|d| d.is_dir()) {
        let _ = std::thread::Builder::new().name("solidjak-update-aufraeumen".into()).spawn(move || clear(&dir));
    }
    if k.online && app.services.jak_fetch.is_some() {
        ask(app, ctx);
    } else if k.looked == VERSION {
        search(app, ctx);
    }
}

/// Sieht in der Ablage bei GitHub nach.
fn ask(app: &mut SolveApp, ctx: &egui::Context) {
    ask_with(app, ctx, PUBLIC_KEY);
}

fn ask_with(app: &mut SolveApp, ctx: &egui::Context, key: &'static str) {
    let Some(fetch) = app.services.jak_fetch.clone() else {
        search(app, ctx);
        return;
    };
    let u = &mut app.updater.jak;
    (u.step, u.read_cam, u.asked_cam, u.downloads) = (Step::Looking, false, false, false);
    run(app, ctx, move || Done::Asked(Net(fetch).look(key, VERSION, &HERE)));
}

/// Sucht im Ordner „Downloads“.
fn search(app: &mut SolveApp, ctx: &egui::Context) {
    let Some(dir) = downloads() else {
        app.updater.jak.step = Step::Failed("Der Ordner „Downloads“ ist nicht bekannt".into());
        return;
    };
    search_in(app, ctx, dir, PUBLIC_KEY);
}

fn search_in(app: &mut SolveApp, ctx: &egui::Context, dir: PathBuf, key: &'static str) {
    let u = &mut app.updater.jak;
    (u.step, u.read_cam, u.asked_cam, u.downloads) = (Step::Looking, false, false, true);
    run(app, ctx, move || Done::Looked(look(&dir, key, VERSION, &HERE)));
}

/// Hilfe ▸ Nach Updates suchen, und der Knopf oben.
pub fn open(app: &mut SolveApp, ctx: &egui::Context) {
    app.updater.jak.open = true;
    // Was gefunden ist oder gerade läuft, bleibt stehen; sonst neu suchen, wenn das schon erlaubt ist.
    if app.updater.jak.job.is_some() {
        return;
    }
    let online = app.services.jak_fetch.is_some();
    match app.updater.jak.step {
        Step::Ask | Step::None(_) | Step::Failed(_) if online => {
            if !cfg!(test) {
                keep(&Kept { online: true, ..kept() });
            }
            ask(app, ctx);
        }
        Step::None(_) | Step::Failed(_) => search(app, ctx),
        _ => {}
    }
}

fn unpack(app: &mut SolveApp, ctx: &egui::Context, p: Package) {
    // Jeder Versuch hat seinen eigenen Ordner: ein abgebrochener räumt seinen noch auf.
    static TRIES: AtomicU64 = AtomicU64::new(0);
    let n = TRIES.fetch_add(1, Ordering::Relaxed);
    let Some(to) = own_dir().map(|d| d.join(format!("update/{}-{n}", std::process::id()))) else {
        app.updater.jak.step = Step::Failed("Kein Ordner zum Auspacken gefunden".into());
        return;
    };
    unpack_to(app, ctx, p, to, PUBLIC_KEY);
}

fn unpack_to(app: &mut SolveApp, ctx: &egui::Context, p: Package, to: PathBuf, key: &'static str) {
    let progress = Arc::new(Progress::default());
    app.updater.jak.step = Step::Unpacking(p.clone(), progress.clone());
    let online = app.services.jak_fetch.clone();
    run(app, ctx, move || {
        let zip = to.with_extension("zip");
        let done = (|| {
            let p = match (&p.place, online) {
                (Place::Online(..), Some(fetch)) => p.load(&Net(fetch), &zip, key, &HERE, &progress)?,
                _ => p,
            };
            p.unpack(&to, &progress)
        })();
        let _ = std::fs::remove_file(&zip);
        if done.is_err() {
            let _ = clear(&to);
        }
        Done::Unpacked(done.map(|()| to))
    });
}

/// Beenden (mit der Frage nach Ungespeichertem) und danach den Installer starten.
fn leave(app: &mut SolveApp, dir: &Path) {
    let after = ["--update".to_string(), std::process::id().to_string()];
    let launch = if cfg!(target_os = "macos") {
        let bundle = dir.join(MAC.program.split('/').next().unwrap_or_default());
        let mut args = vec!["-n".to_string(), bundle.to_string_lossy().into_owned(), "--args".into()];
        args.extend(after);
        (PathBuf::from("/usr/bin/open"), args)
    } else {
        (dir.join(HERE.program), after.to_vec())
    };
    crate::update::launch_after_quit(app, launch);
}

/// Was auf dem Knopf oben im Fenster steht; `None`, solange kein neues Paket da ist.
pub(crate) fn pill_text(app: &SolveApp) -> Option<String> {
    let (Step::Offer(p) | Step::Unpacking(p, _)) = &app.updater.jak.step else { return None };
    Some(format!("Update auf Solid JAK {}", p.listing.version))
}

/// Der Knopf oben öffnet und schließt das Fenster.
pub(crate) fn toggle(app: &mut SolveApp) {
    app.updater.jak.open = !app.updater.jak.open;
}

fn bullets(ui: &mut egui::Ui, lines: &[String]) {
    for l in lines {
        ui.horizontal_top(|ui| {
            ui.label("•");
            ui.add(egui::Label::new(l).wrap());
        });
    }
}

/// Das Fenster.
pub fn show(app: &mut SolveApp, ctx: &egui::Context) {
    if !app.updater.jak.open {
        return;
    }
    let online = app.services.jak_fetch.is_some();
    let u = &mut app.updater.jak;
    let place = if u.downloads { "im Ordner „Downloads“" } else { "bei GitHub" };
    let other = (online && !u.downloads && matches!(u.step, Step::None(_) | Step::Failed(_))).then_some("In „Downloads“ suchen");
    let (ok, cancel) = match &u.step {
        Step::Ask => ("In Downloads suchen", "Abbrechen"),
        Step::Looking => ("", "Schließen"),
        Step::None(_) | Step::Failed(_) => ("Noch einmal suchen", "Schließen"),
        Step::Offer(_) => ("Jetzt aktualisieren", "Später"),
        Step::Unpacking(..) => ("", "Abbrechen"),
        Step::Leaving(_) => ("Beenden und aktualisieren", "Schließen"),
    };
    let id = egui::Id::unique("solidjak_update");
    let (closed, action) = ui_kit::Window::new(id, "update", "Solid JAK aktualisieren").cards(1.75).actions(ok, cancel, other).wrap_actions().show(
        ctx,
        true,
        |ui| match &u.step {
            Step::Ask => {
                ui_kit::text(ui, &format!("Du hast Solid JAK {VERSION}."), ui_kit::Text::Report("jak_update_have", false));
                let asks = if HERE == MAC { " macOS fragt dabei einmal, ob es dort nachsehen darf." } else { "" };
                ui.add(
                    egui::Label::new(format!(
                        "Solid JAK sucht jetzt in deinem Ordner „Downloads“ nach einem neueren Paket.{asks} Es wird nichts ins Internet geschickt."
                    ))
                    .wrap(),
                );
            }
            Step::Looking => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(format!("Suche {place} …"));
                });
            }
            Step::None(refused) => {
                if u.downloads {
                    ui_kit::text(
                        ui,
                        &format!("Im Ordner „Downloads“ liegt nichts Neueres als dein Solid JAK {VERSION}."),
                        ui_kit::Text::Report("jak_update_none", false),
                    );
                    ui.add(egui::Label::new("Lade das neue Paket, bis es in „Downloads“ liegt, und such dann hier noch einmal.").wrap());
                } else {
                    ui_kit::text(ui, &format!("Solid JAK {VERSION} ist die neueste Version."), ui_kit::Text::Report("jak_update_none", false));
                    ui.add(egui::Label::new("Solid JAK sieht jeden Tag von selbst nach und meldet sich, wenn es etwas Neues gibt.").wrap());
                }
                if !refused.is_empty() {
                    ui_kit::text(ui, "Nicht angenommen, weil es beschädigt ist oder nicht von uns kommt:", ui_kit::Text::Error("jak_update_refused"));
                    bullets(ui, refused);
                }
            }
            Step::Failed(e) => {
                ui_kit::text(ui, e, ui_kit::Text::Report("jak_update_failed", true));
            }
            Step::Offer(p) => offer(ui, p, &mut u.read_cam, u.asked_cam),
            Step::Unpacking(p, progress) => {
                let (done, load) = (progress.done.load(Ordering::Relaxed), p.to_load());
                let all = (load + p.size()).max(1);
                let mb = |b: u64| b / 1_000_000;
                let (what, part, whole) = if done < load { ("geladen", done, load) } else { ("ausgepackt und geprüft", done - load, p.size()) };
                ui_kit::text(
                    ui,
                    &format!("Solid JAK {} wird {what}: {} von {} MB", p.listing.version, mb(part), mb(whole)),
                    ui_kit::Text::Report("jak_update_unpacking", false),
                );
                ui_kit::progress(ui, "jak_update", (done as f64 / all as f64) as f32);
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
            }
            Step::Leaving(_) => {
                ui_kit::text(
                    ui,
                    "Das Paket ist geprüft. Sobald Solid JAK beendet ist, tauscht der Installer die Version und öffnet Solid JAK wieder.",
                    ui_kit::Text::Report("jak_update_leaving", false),
                );
            }
        },
    );
    if let Some(area) = ctx.memory(|m| m.area_rect(id)) {
        crate::scenario::publish_rect("update:window", area);
    }
    let step = std::mem::take(&mut app.updater.jak.step);
    match (action, step) {
        // Erst erklären, dann suchen: macOS fragt gleich, ob es in „Downloads“ sehen darf.
        (ui_kit::Action::Apply, Step::None(_) | Step::Failed(_)) => {
            (app.updater.jak.step, app.updater.jak.downloads) = (Step::Ask, true);
            return;
        }
        (ui_kit::Action::Ok, Step::None(_) | Step::Failed(_)) if online && !app.updater.jak.downloads => {
            ask(app, ctx);
            return;
        }
        (ui_kit::Action::Ok, Step::Ask | Step::None(_) | Step::Failed(_)) => {
            if !cfg!(test) {
                keep(&Kept { ran: VERSION, looked: VERSION, ..kept() });
            }
            search(app, ctx);
            return;
        }
        (ui_kit::Action::Ok, Step::Offer(p)) => {
            if p.listing.cam.is_empty() || app.updater.jak.read_cam {
                unpack(app, ctx, p);
            } else {
                app.updater.jak.asked_cam = true;
                app.updater.jak.step = Step::Offer(p);
            }
            return;
        }
        (ui_kit::Action::Ok, Step::Leaving(dir)) => {
            leave(app, &dir);
            app.updater.jak.step = Step::Leaving(dir);
            return;
        }
        (ui_kit::Action::Cancel, Step::Unpacking(p, progress)) => {
            progress.stop.store(true, Ordering::Relaxed);
            app.updater.jak.job = None;
            app.updater.jak.step = Step::Offer(p);
        }
        (_, step) => app.updater.jak.step = step,
    }
    if closed || action == ui_kit::Action::Cancel {
        app.updater.jak.open = false;
        // Beim nächsten Öffnen wieder zuerst in der Ablage.
        if online && matches!(app.updater.jak.step, Step::Ask | Step::None(_) | Step::Failed(_)) {
            (app.updater.jak.step, app.updater.jak.downloads) = (Step::Ask, false);
        }
    }
}

/// Was das neue Paket bringt.
fn offer(ui: &mut egui::Ui, p: &Package, read_cam: &mut bool, asked: bool) {
    let l = &p.listing;
    ui_kit::text(ui, &format!("Solid JAK {} ist da. Du hast Solid JAK {VERSION}.", l.version), ui_kit::Text::Report("jak_update_offer", false));
    let now = crate::update::current_version();
    let base = if l.solidcraft == now {
        format!("SolidCraft darin: unverändert {now}.")
    } else {
        format!("SolidCraft darin: {}, bisher {now}.", l.solidcraft)
    };
    ui_kit::text(ui, &base, ui_kit::Text::Note("jak_update_base"));
    ui_kit::text(ui, "Zeichnen (CAD)", ui_kit::Text::Heading("jak_update_cad"));
    if l.cad.is_empty() {
        ui.label("Nichts Neues.");
    }
    bullets(ui, &l.cad);
    ui_kit::text(ui, "Fräsen (CAM)", ui_kit::Text::Heading("jak_update_cam"));
    if l.cam.is_empty() {
        let text = format!("Am CAM ändert sich nichts. Geprüft: {} Testteile geben Zeichen für Zeichen denselben G-Code.", l.same_gcode);
        ui_kit::text(ui, &text, ui_kit::Text::SuccessReport("jak_update_same"));
    } else {
        ui_kit::text(ui, "⚠ Am CAM ändert sich etwas:", ui_kit::Text::Error("jak_update_changes"));
        bullets(ui, &l.cam);
        ui_kit::checkbox(ui, "Gelesen, ich will das Update", read_cam);
        if asked && !*read_cam {
            ui_kit::text(ui, "Setz erst den Haken.", ui_kit::Text::Error("jak_update_tick"));
        }
    }
    let after = "Solid JAK fragt nach Ungespeichertem, schließt sich, sichert die jetzige Version im Ordner „SolidJAK-Sicherungen“ und öffnet sich neu. Zeichnungen, Werkzeuge, Schraubstöcke und deine Schnittwerte bleiben.";
    ui_kit::text(ui, after, ui_kit::Text::Note("jak_update_after"));
}

#[cfg(test)]
mod tests;

use super::*;
use crate::scenario::Harness;

/// Ein Schlüssel nur für diese Tests; damit sind die Listen in `probe` unterschrieben
/// (`solidjak/paket_signieren.py`).
const KEY: &str = "RWS1DxtoGfhZCN/C94ZEr0t1ZBOA0Z1HoQxt3A/Q1XkVzhBvbyG5M3Dy";
const README: &str = "1. Lies mich zuerst.html";
const PLAIN: (&str, &str) = (include_str!("probe/9001.json"), include_str!("probe/9001.minisig"));
const CAM: (&str, &str) = (include_str!("probe/9002.json"), include_str!("probe/9002.minisig"));

/// Ein leerer Ordner, der am Ende verschwindet.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("solidjak-update-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn parts((listing, signature): (&str, &str), readme: &str) -> Vec<(String, Vec<u8>)> {
    [(LISTING.to_string(), listing), (SIGNATURE.into(), signature), (README.into(), readme), (MAC.program.into(), "#!/bin/sh\n")]
        .into_iter()
        .map(|(n, t)| (n, t.as_bytes().to_vec()))
        .collect()
}

fn zip_of(path: &Path, root: &str, parts: &[(String, Vec<u8>)]) {
    let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, bytes) in parts {
        z.start_file(format!("{root}/{name}"), zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap();
}

fn folder_of(path: &Path, parts: &[(String, Vec<u8>)]) {
    for (name, bytes) in parts {
        let to = path.join(name);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::write(to, bytes).unwrap();
    }
}

#[test]
fn the_newest_signed_package_is_found_and_unpacked() {
    let dir = Dir::new("finden");
    zip_of(&dir.0.join("Solid JAK 9001 (1).zip"), "Solid JAK 9001", &parts(PLAIN, "hallo 9001"));
    // Safari hat das zweite schon ausgepackt.
    folder_of(&dir.0.join("Solid JAK 9002"), &parts(CAM, "hallo 9002"));
    // Ein altes Paket ohne Liste und etwas ganz anderes stören nicht.
    zip_of(&dir.0.join("Solid JAK 27.zip"), "Solid JAK 27", &parts(PLAIN, "x")[2..]);
    std::fs::write(dir.0.join("Solid JAK Notiz.txt"), "hallo").unwrap();
    zip_of(&dir.0.join("Anderes.zip"), "Anderes", &parts(CAM, "hallo 9002"));
    let found = look(&dir.0, KEY, VERSION, &MAC).unwrap();
    assert_eq!(found.refused, Vec::<String>::new());
    let newest = found.newer.unwrap();
    assert_eq!((newest.listing.version, newest.listing.cam.len(), newest.listing.same_gcode), (9002, 1, 5));
    assert_eq!(look(&dir.0, KEY, 9002, &MAC).unwrap(), Found::default(), "nichts Neueres");
    let plain = open_package(&dir.0.join("Solid JAK 9001 (1).zip"), KEY, &MAC).unwrap().unwrap();
    for p in [plain, newest] {
        let to = dir.0.join("raus");
        let progress = Progress::default();
        // Ein Rest vom letzten Mal ist kein Hindernis.
        folder_of(&to, &[("alt.txt".into(), b"alt".to_vec())]);
        p.unpack(&to, &progress).unwrap();
        assert_eq!(progress.done.load(Ordering::Relaxed), p.size());
        assert_eq!(std::fs::read(to.join(MAC.program)).unwrap(), b"#!/bin/sh\n");
        assert_eq!(std::fs::read_to_string(to.join(README)).unwrap(), format!("hallo {}", p.listing.version));
        assert!(!to.join("alt.txt").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = |p: PathBuf| std::fs::metadata(p).unwrap().permissions().mode() & 0o111;
            assert!(mode(to.join(MAC.program)) != 0 && mode(to.join(README)) == 0);
        }
    }
}

#[test]
fn a_changed_or_foreign_package_is_refused() {
    let dir = Dir::new("falsch");
    let pack = |name: &str, parts: &[(String, Vec<u8>)]| zip_of(&dir.0.join(name), "Solid JAK 9001", parts);
    // Liste geändert, Unterschrift einer anderen Liste, keine Unterschrift.
    let other = PLAIN.0.replace("9001", "9100");
    pack("Solid JAK a.zip", &parts((&other, PLAIN.1), "hallo 9001"));
    pack("Solid JAK b.zip", &parts((PLAIN.0, CAM.1), "hallo 9001"));
    let mut bare = parts(PLAIN, "hallo 9001");
    bare.remove(1);
    pack("Solid JAK c.zip", &bare);
    std::fs::write(dir.0.join("Solid JAK d.zip"), "kein ZIP").unwrap();
    let found = look(&dir.0, KEY, VERSION, &MAC).unwrap();
    assert_eq!(found.newer, None);
    assert_eq!(found.refused.len(), 4, "{:?}", found.refused);
    // Richtig unterschrieben, aber mit einem fremden Schlüssel.
    pack("Solid JAK e.zip", &parts(PLAIN, "hallo 9001"));
    assert_eq!(look(&dir.0, PUBLIC_KEY, VERSION, &MAC).unwrap().newer, None);
    // Die Liste stimmt, aber eine Datei ist anders oder länger.
    for readme in ["hallo 9002", "hallo 9001 und mehr", "hallo"] {
        pack("Solid JAK e.zip", &parts(PLAIN, readme));
        let p = look(&dir.0, KEY, VERSION, &MAC).unwrap().newer.unwrap();
        let e = p.unpack(&dir.0.join("raus"), &Progress::default()).unwrap_err();
        assert!(e.contains(README) && e.contains("beschädigt"), "{e}");
    }
}

/// Das echte Paket vor dem Weitergeben: `SOLIDJAK_PAKET` ist der Ordner mit der ZIP-Datei,
/// `SOLIDJAK_SYSTEM` das Betriebssystem darin (mac, windows, linux).
/// Der Knopf der Version davor muss es finden, annehmen und Datei für Datei auspacken.
#[test]
#[ignore = "braucht das fertige Paket (SOLIDJAK_PAKET)"]
fn the_finished_package_is_accepted() {
    let from = PathBuf::from(std::env::var("SOLIDJAK_PAKET").unwrap());
    let wanted = std::env::var("SOLIDJAK_SYSTEM").unwrap_or_else(|_| "mac".into());
    let system = [MAC, WINDOWS, LINUX].into_iter().find(|s| s.name == wanted).unwrap();
    let found = look(&from, PUBLIC_KEY, VERSION - 1, &system).unwrap();
    assert_eq!(found.refused, Vec::<String>::new());
    let package = found.newer.expect("kein neueres Paket gefunden");
    assert_eq!(package.listing.version, VERSION);
    println!("{} Dateien, {} Bytes, CAM: {:?}", package.listing.files.len(), package.size(), package.listing.cam);
    let to = Dir::new("paket");
    package.unpack(&to.0, &Progress::default()).unwrap();
    assert!(to.0.join(system.program).is_file());
    assert!(look(&from, PUBLIC_KEY, VERSION, &system).unwrap().newer.is_none(), "dieselbe Version ist kein Update");
}

#[test]
fn names_never_lead_out_of_the_folder() {
    for good in ["a", "a/b.txt", "Solid JAK installieren.app/Contents/Info.plist"] {
        assert!(inside(good), "{good}");
    }
    for bad in ["", "/etc/passwd", "../a", "a/../../b", "a\\b", "C:\\a", "C:a", "./a"] {
        assert!(!inside(bad), "{bad}");
    }
}

/// Bis die Arbeit neben dem Fenster fertig ist.
fn finish(h: &mut Harness) {
    for _ in 0..500 {
        h.frame();
        if h.app.updater.jak.job.is_none() {
            h.frames(2);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("dauert zu lange");
}

/// Ändert sich am CAM etwas, geht es erst mit dem Haken weiter; danach beendet sich Solid JAK und
/// startet den Installer.
#[test]
fn a_change_of_the_cam_needs_a_tick() {
    let dir = Dir::new("fenster");
    zip_of(&dir.0.join("Solid JAK 9002.zip"), "Solid JAK 9002", &parts(CAM, "hallo 9002"));
    let mut h = Harness::new();
    let ctx = h.ctx.clone();
    open(&mut h.app, &ctx);
    h.frames(3);
    assert!(h.widget("In Downloads suchen").is_some(), "erst erklären, dann suchen");
    assert!(crate::scenario::rect_of("titlebar:update").is_none());
    search_in(&mut h.app, &ctx, dir.0.clone(), KEY);
    finish(&mut h);
    assert!(h.widget("2D-Tasche fährt schräger hinein").is_some());
    assert!(crate::scenario::rect_of("titlebar:update").is_some(), "der Knopf oben");
    h.step(&serde_json::json!({"widget": "Jetzt aktualisieren"})).unwrap();
    h.frames(2);
    assert!(h.widget("Setz erst den Haken.").is_some());
    let Step::Offer(p) = std::mem::take(&mut h.app.updater.jak.step) else { panic!("ohne Haken weiter") };
    unpack_to(&mut h.app, &ctx, p, dir.0.join("raus"), KEY);
    // Das Beenden gleich nach dem Auspacken abfangen, bevor es ausgeführt ist.
    while h.app.updater.jak.job.is_some() {
        std::thread::sleep(std::time::Duration::from_millis(5));
        tick(&mut h.app, &ctx);
    }
    let Step::Leaving(to) = &h.app.updater.jak.step else { panic!("nicht ausgepackt") };
    assert_eq!(*to, dir.0.join("raus"));
    let (program, args) = crate::update::take_launch(&mut h.app).expect("Installer");
    assert!(program.ends_with(MAC.program) || program.ends_with("open"));
    assert_eq!(args[args.len() - 2..], ["--update".to_string(), std::process::id().to_string()]);
}

/// Eine Ablage bei GitHub zum Prüfen: was unter welchem Weg liegt.
#[derive(Clone)]
struct Store {
    files: Arc<BTreeMap<String, Vec<u8>>>,
    asked: Arc<std::sync::Mutex<Vec<String>>>,
}

impl Store {
    /// Liste und Unterschrift im Quelltext, die Pakete an der Veröffentlichung `tag`.
    fn new(system: &System, probe: (&str, &str), tag: &str, assets: &[(&str, Vec<u8>)]) -> Store {
        let mut files = BTreeMap::from([
            (listed(system, LISTING), probe.0.as_bytes().to_vec()),
            (listed(system, SIGNATURE), probe.1.as_bytes().to_vec()),
        ]);
        let mut list = Vec::new();
        for (id, (name, bytes)) in assets.iter().enumerate() {
            list.push(serde_json::json!({"id": id, "name": name, "size": bytes.len(), "state": "uploaded"}));
            files.insert(format!("releases/assets/{id}"), bytes.clone());
        }
        files.insert(format!("releases/tags/{tag}"), serde_json::to_vec(&serde_json::json!({"tag_name": tag, "assets": list})).unwrap());
        Store { files: Arc::new(files), asked: Default::default() }
    }

    fn fetch(&self) -> jak_http::Fetch {
        let me = self.clone();
        Arc::new(move |path, most, out, progress| {
            me.asked.lock().unwrap().push(path.to_string());
            let bytes = me.files.get(path).ok_or(Refusal::Missing)?;
            assert!(bytes.len() as u64 <= most);
            for (k, part) in bytes.chunks(100).enumerate() {
                if !progress(k as u64 * 100, Some(bytes.len() as u64)) {
                    return Err(Refusal::Stopped);
                }
                out.write_all(part).map_err(|e| Refusal::Other(e.to_string()))?;
            }
            Ok(())
        })
    }

    fn net(&self) -> Net {
        Net(self.fetch())
    }
}

/// Das ZIP zu einer Liste.
fn zipped(dir: &Dir, probe: (&'static str, &'static str), readme: &str) -> Vec<u8> {
    let zip = dir.0.join(format!("ablage-{}.zip", readme.len()));
    zip_of(&zip, "Solid JAK", &parts(probe, readme));
    std::fs::read(zip).unwrap()
}

/// Das Paket für dieses Betriebssystem wird gefunden, ohne es zu laden, und erst danach geholt.
#[test]
fn the_package_on_the_shelf_is_found_and_loaded() {
    let dir = Dir::new("ablage");
    let zip = zipped(&dir, CAM, "hallo 9002");
    let size = zip.len() as u64;
    let assets = [
        ("Solid.JAK.9002.komplett.zip", vec![0u8; 9]),
        ("Solid.JAK.9002.Windows.zip", vec![0u8; 9]),
        ("Solid.JAK.9002.Mac.zip", zip),
        ("Solid.JAK.9002.Linux.zip", vec![0u8; 9]),
    ];
    let store = Store::new(&MAC, CAM, "v9002", &assets);
    let found = store.net().look(KEY, VERSION, &MAC).unwrap();
    assert!(found.refused.is_empty(), "{:?}", found.refused);
    let p = found.newer.unwrap();
    assert_eq!((p.listing.version, p.to_load()), (9002, size));
    assert!(!store.asked.lock().unwrap().iter().any(|a| a.starts_with(jak_http::ASSETS)), "das Paket kommt erst mit dem Knopf");
    let progress = Progress::default();
    let loaded = p.load(&store.net(), &dir.0.join("neu/1.zip"), KEY, &MAC, &progress).unwrap();
    loaded.unpack(&dir.0.join("raus"), &progress).unwrap();
    assert_eq!(progress.done.load(Ordering::Relaxed), p.to_load() + p.size());
    assert_eq!(std::fs::read_to_string(dir.0.join("raus").join(README)).unwrap(), "hallo 9002");
    // Nichts Neueres; für dieses System liegt nichts da.
    assert_eq!(store.net().look(KEY, 9100, &MAC).unwrap(), Found::default());
    assert_eq!(store.net().look(KEY, VERSION, &LINUX), Err(Refusal::Missing));
    // Abbrechen mitten im Laden.
    let stop = Progress { stop: AtomicBool::new(true), ..Default::default() };
    assert!(p.load(&store.net(), &dir.0.join("neu/2.zip"), KEY, &MAC, &stop).unwrap_err().contains("Abgebrochen"));
}

/// Jedes System bekommt nur sein Paket, mit Leerzeichen oder mit GitHubs Punkten im Namen.
#[test]
fn every_system_takes_its_own_file() {
    let fits = |name: &str, system: &System| Asset { id: 1, name: name.into(), size: 1 }.fits(system);
    for (name, system) in [("Solid.JAK.32.Mac.zip", &MAC), ("Solid JAK 32 Windows.zip", &WINDOWS), ("Solid.JAK.32.Linux.zip", &LINUX)] {
        assert!(fits(name, system), "{name}");
        assert_eq!([MAC, WINDOWS, LINUX].iter().filter(|s| fits(name, s)).count(), 1, "{name}");
    }
    for name in ["Solid.JAK.32.komplett.zip", "Solid.JAK.32.Quelltext.zip", "Emac.zip", "mac.zip", "Solid.JAK.32.Mac.zip.minisig"] {
        assert!(![MAC, WINDOWS, LINUX].iter().any(|s| fits(name, s)), "{name}");
    }
}

/// Falsche Unterschrift, falsches Betriebssystem: kein Angebot, sondern der Grund. Fehlt das Paket
/// noch, wird das gesagt und nicht „du hast die neueste Version“.
#[test]
fn a_wrong_package_on_the_shelf_is_refused() {
    let dir = Dir::new("falsch-ablage");
    let zip = zipped(&dir, CAM, "hallo 9002");
    let why = |system: &System, probe| {
        let f = Store::new(system, probe, "v9002", &[("Solid.JAK.9002.Mac.zip", zip.clone())]).net().look(KEY, VERSION, system).unwrap();
        assert_eq!(f.newer, None);
        f.refused.join(" ")
    };
    assert!(why(&MAC, (CAM.0, PLAIN.1)).contains("Das Paket in der Ablage: "));
    assert!(why(&WINDOWS, CAM).contains("anderes Betriebssystem"));
    for store in [Store::new(&MAC, CAM, "v9001", &[]), Store::new(&MAC, CAM, "v9002", &[("Solid.JAK.9002.Linux.zip", vec![1])])] {
        let said = store.net().look(KEY, VERSION, &MAC).unwrap_err().to_string();
        assert!(said.contains("9002") && said.contains("noch nicht bereit"), "{said}");
    }
}

/// Hängt dort etwas anderes als angekündigt, wird nichts ausgepackt.
#[test]
fn a_swapped_download_is_refused() {
    let dir = Dir::new("getauscht");
    let store = Store::new(&MAC, CAM, "v9002", &[("Solid.JAK.9002.Mac.zip", zipped(&dir, PLAIN, "hallo 9001 "))]);
    let p = store.net().look(KEY, VERSION, &MAC).unwrap().newer.unwrap();
    let e = p.load(&store.net(), &dir.0.join("1.zip"), KEY, &MAC, &Progress::default()).unwrap_err();
    assert!(e.contains("anderes als angekündigt"), "{e}");
}

/// Der ganze Weg im Fenster, ohne Zugangscode: suchen, Angebot, laden, Installer.
#[test]
fn the_update_comes_from_the_store_without_a_code() {
    let dir = Dir::new("netz");
    let store = Store::new(&MAC, PLAIN, "v9001", &[("Solid.JAK.9001.Mac.zip", zipped(&dir, PLAIN, "hallo 9001"))]);
    let mut h = Harness::new();
    h.app.services.jak_fetch = Some(store.fetch());
    let ctx = h.ctx.clone();
    // Der echte Schlüssel gilt nur für echte Pakete: gefragt wird sofort, angenommen wird das hier nicht.
    open(&mut h.app, &ctx);
    finish(&mut h);
    assert!(matches!(&h.app.updater.jak.step, Step::None(r) if r.len() == 1));
    assert!(h.widget("Noch einmal suchen").is_some());
    ask_with(&mut h.app, &ctx, KEY);
    finish(&mut h);
    assert!(h.widget("Neue Rundung an Kanten").is_some());
    let Step::Offer(p) = std::mem::take(&mut h.app.updater.jak.step) else { panic!("kein Angebot") };
    unpack_to(&mut h.app, &ctx, p, dir.0.join("raus"), KEY);
    while h.app.updater.jak.job.is_some() {
        std::thread::sleep(std::time::Duration::from_millis(5));
        tick(&mut h.app, &ctx);
    }
    assert!(matches!(&h.app.updater.jak.step, Step::Leaving(to) if *to == dir.0.join("raus")));
    assert!(!dir.0.join("raus.zip").exists(), "die ZIP-Datei bleibt nicht liegen");
    assert!(crate::update::take_launch(&mut h.app).is_some());
}

/// Der alte Weg bleibt: aus dem Fenster nach „Downloads“, auch wenn es die Ablage nicht gibt.
#[test]
fn downloads_can_still_be_searched() {
    let store = Store::new(&LINUX, PLAIN, "v9001", &[]);
    let mut h = Harness::new();
    h.app.services.jak_fetch = Some(store.fetch());
    let ctx = h.ctx.clone();
    open(&mut h.app, &ctx);
    finish(&mut h);
    assert!(matches!(&h.app.updater.jak.step, Step::Failed(e) if e.contains("kein Paket")));
    h.step(&serde_json::json!({"widget": "In „Downloads“ suchen"})).unwrap();
    h.frames(2);
    assert!(h.widget("In Downloads suchen").is_some());
    let dir = Dir::new("leer");
    search_in(&mut h.app, &ctx, dir.0.clone(), KEY);
    finish(&mut h);
    assert!(matches!(&h.app.updater.jak.step, Step::None(r) if r.is_empty()) && h.app.updater.jak.downloads);
}

/// Wer in 30 einen Zugangscode hatte, bekommt weiter täglich Bescheid.
#[test]
fn what_30_kept_still_counts() {
    let k: Kept = serde_json::from_str(r#"{"ran":30,"looked":0,"code":true}"#).unwrap();
    assert!(k.online && k.ran == 30);
}

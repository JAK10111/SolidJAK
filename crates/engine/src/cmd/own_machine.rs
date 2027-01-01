//! 31: die Fräse dieses Rechners, einmal eingetragen für jedes neue Teil. Solange keine eingetragen
//! ist, gibt es keinen G-Code: die Prüfung würde sonst mit Verfahrwegen und Tisch einer fremden
//! Fräse rechnen.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use solidjak_cam::Machine;

/// Most bytes read from the file.
const MAX_BYTES: u64 = 1024 * 1024;

type Answer<T> = std::result::Result<T, String>;

/// Another file than the user's, see [`use_file`].
static OTHER_FILE: Mutex<Option<PathBuf>> = Mutex::new(None);
/// Whether G-code needs a machine entered on this computer, see [`require`].
static REQUIRED: AtomicBool = AtomicBool::new(false);

/// Keep the machine in `file` from now on: tests don't touch the user's.
pub fn use_file(file: PathBuf) {
    *OTHER_FILE.lock().unwrap_or_else(PoisonError::into_inner) = Some(file);
}

/// From now on G-code needs a machine entered on this computer. The programs people run turn it
/// on when they start.
pub fn require(on: bool) {
    REQUIRED.store(on, Ordering::Relaxed);
}

/// Where the machine is kept (`SOLIDJAK_MACHINE` overrides it, for tests).
pub fn path() -> Option<PathBuf> {
    if let Some(p) = OTHER_FILE.lock().unwrap_or_else(PoisonError::into_inner).clone() {
        return Some(p);
    }
    if let Some(p) = std::env::var_os("SOLIDJAK_MACHINE").filter(|p| !p.is_empty()) {
        return Some(p.into());
    }
    crate::recovery::data_dir().map(|d| d.join("solidjak").join("maschine.json"))
}

/// The machine entered on this computer. `None`: none yet, or the file can't be read (logged).
pub fn get() -> Option<Machine> {
    let path = path()?;
    if std::fs::metadata(&path).ok()?.len() > MAX_BYTES {
        log::warn!("{}: zu groß", path.display());
        return None;
    }
    let machine = std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| Machine::from_json(&t).map_err(|e| e.to_string()));
    match machine.and_then(|m| m.frame.as_ref().map_or(Ok(()), |f| f.check()).map(|()| m)) {
        Ok(m) => Some(m),
        Err(e) => {
            log::warn!("{}: {e}", path.display());
            None
        }
    }
}

/// Keeps `m` as the machine of this computer.
pub fn put(m: &Machine) -> Answer<()> {
    let path = path().ok_or("Kein Ordner für deine Maschine gefunden")?;
    let named = |e: String| format!("Maschine merken: {}: {e}", path.display());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| named(e.to_string()))?;
    }
    solidcraft_io::safe_write::write_atomic_no_follow(&path, m.to_json()?.as_bytes()).map_err(|e| named(e.to_string()))
}

/// Why there is no G-code for `m` on this computer; `None`: there is.
pub fn missing(m: &Machine) -> Option<String> {
    if !REQUIRED.load(Ordering::Relaxed) {
        return None;
    }
    match get() {
        None => Some("Solid JAK kennt deine Fräse noch nicht. Erst eintragen: VERWALTEN ▸ Maschinenbibliothek (Verfahrwege, Tisch, Spindel). Sonst lässt sich der G-Code nicht prüfen.".into()),
        Some(own) if m.differs_from(&own) => Some(format!(
            "Dieses Teil ist für die Maschine „{}“ eingerichtet, auf diesem Rechner ist „{}“ eingetragen. In der Maschinenbibliothek auf „Meine Fräse nehmen“ drücken.",
            m.name, own.name
        )),
        Some(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use solidjak_cam::machine::Frame;

    /// Eintragen, im neuen Teil da, und G-Code erst danach. Ein Test, weil alle dieselbe Datei nehmen.
    #[test]
    fn a_machine_is_entered_once_and_guards_the_g_code() {
        let file = std::env::temp_dir().join(format!("solidjak-maschine-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&file);
        // Nur für diesen Test: die anderen laufen im selben Programm ohne eingetragene Maschine.
        let own = |m: &Machine| {
            std::fs::write(&file, m.to_json().unwrap()).unwrap();
            Machine::from_json(&std::fs::read_to_string(&file).unwrap()).unwrap()
        };
        let jak = Machine::jak_mill();
        assert_eq!(own(&jak), jak);
        assert!(!jak.to_json().unwrap().contains("frame"), "die JAK Fräse steht in der Datei wie bisher");
        let other = Machine { name: "Portal".into(), frame: Some(Frame { table: [600.0, 400.0], spindle: [10.0, 10.0, 150.0], head: 80.0 }), ..jak.clone() };
        assert_eq!(own(&other), other);
        assert!(jak.differs_from(&other) && other.differs_from(&jak) && !other.differs_from(&other.clone()));
        let shorter = Machine { x: solidjak_cam::machine::Travel { min: 0.0, max: 300.0 }, ..other.clone() };
        assert!(shorter.differs_from(&other));
        // An der JAK Fräse zählen geänderte Zahlen nicht als andere Maschine: alte Teile bleiben brauchbar.
        assert!(!Machine { max_rpm: 3000.0, ..jak.clone() }.differs_from(&jak));
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn the_command_takes_a_whole_machine_or_nothing() {
        let mut s = crate::Session::default();
        let mut run = |p: serde_json::Value| s.execute("cam.machine_library", &p);
        let m = run(json!({"kind": "own", "name": "Portal", "x": [0, 600], "y": [0, 400], "z": [-120, 0], "table": [600, 400], "spindle": [0, 0, 130], "head": 80})).unwrap();
        assert_eq!(m["machine"]["frame"]["table"], json!([600.0, 400.0]));
        assert_eq!(m["machine"]["name"], "Portal");
        for bad in [json!({"spindle": [0, 0, 0]}), json!({"table": [0, 400]}), json!({"table": [600]}), json!({"kind": "x"}), json!({"name": " "}), json!({"x": [5, 5]})] {
            assert!(run(bad.clone()).is_err(), "{bad}");
        }
        assert_eq!(run(json!({})).unwrap()["machine"], m["machine"], "ein Fehler ändert nichts");
        // Zurück zur JAK Fräse: alles wie gezeichnet.
        let jak = run(json!({"kind": "jak"})).unwrap();
        assert_eq!(jak["machine"], serde_json::to_value(Machine::jak_mill()).unwrap());
        assert!(run(json!({"table": [600, 400]})).is_err(), "an der gezeichneten Fräse ist der Tisch fest");
    }
}

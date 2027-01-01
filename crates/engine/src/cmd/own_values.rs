//! 28 (JAK): die eigenen Schnittwerte dieses Computers, eine Datei für alle Teile. Was gemerkt
//! wird und wann es wieder passt, steht in [`cam::own_values`].

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use solidjak_cam as cam;
use solidjak_cam::own_values::{OwnLibrary, OwnValues, ToolShape};

/// Most bytes read from the file.
const MAX_BYTES: u64 = 16 * 1024 * 1024;

type Answer<T> = std::result::Result<T, String>;

/// One change after the other: each reads the file, changes it and writes it back.
static CHANGE: Mutex<()> = Mutex::new(());

/// Where they are kept (`SOLIDJAK_OWN_VALUES` overrides it, for tests).
pub fn path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("SOLIDJAK_OWN_VALUES").filter(|p| !p.is_empty()) {
        return Some(p.into());
    }
    crate::recovery::data_dir().map(|d| d.join("solidjak").join("schnittwerte.json"))
}

/// What the file says. No file: nothing remembered yet.
fn read(path: &Path) -> Answer<OwnLibrary> {
    match std::fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(OwnLibrary::default()),
        Err(e) => return Err(e.to_string()),
        Ok(m) if m.len() > MAX_BYTES => return Err("Die Datei ist zu groß".into()),
        Ok(_) => {}
    }
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

/// The own values of this computer; none when the file can't be read (logged).
pub fn library() -> OwnLibrary {
    let Some(path) = path() else { return OwnLibrary::default() };
    read(&path).unwrap_or_else(|e| {
        log::warn!("{}: {e}", path.display());
        OwnLibrary::default()
    })
}

fn change(path: &Path, change: impl FnOnce(&mut OwnLibrary) -> bool) -> Answer<bool> {
    let _one = CHANGE.lock().unwrap_or_else(PoisonError::into_inner);
    let named = |e: String| format!("Eigene Schnittwerte: {}: {e}", path.display());
    let mut lib = match read(path) {
        Ok(lib) => lib,
        // Eine beschädigte Datei nicht wegwerfen: vielleicht ist sie noch zu retten.
        Err(_) => {
            std::fs::rename(path, path.with_extension("defekt")).map_err(|e| named(e.to_string()))?;
            OwnLibrary::default()
        }
    };
    if !change(&mut lib) {
        return Ok(false);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| named(e.to_string()))?;
    }
    let text = serde_json::to_string_pretty(&lib).map_err(|e| named(e.to_string()))?;
    solidcraft_io::safe_write::write_atomic_no_follow(path, text.as_bytes()).map_err(|e| named(e.to_string()))?;
    Ok(true)
}

/// Remembers `new`. Wrong when its numbers make no sense.
pub fn put(new: OwnValues) -> Answer<bool> {
    let path = path().ok_or("Eigene Schnittwerte: kein Ordner dafür gefunden")?;
    change(&path, |lib| lib.put(new))
}

/// Forgets the values for this material, operation and tool. Wrong when there were none.
pub fn forget(material: cam::Material, operation: &str, tool: &ToolShape) -> Answer<bool> {
    let path = path().ok_or("Eigene Schnittwerte: kein Ordner dafür gefunden")?;
    change(&path, |lib| lib.remove(material, operation, tool))
}

/// Today, „27.12.2026“ (UTC: near midnight it may be the day before).
pub fn today() -> String {
    let days = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86_400);
    date(days)
}

/// The day `days` after 1.1.1970 (Hinnants `civil_from_days`).
fn date(days: u64) -> String {
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    format!("{d:02}.{m:02}.{}", yoe + era * 400 + u64::from(m <= 2))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cam::own_values::Values;

    #[test]
    fn days_as_on_the_calendar() {
        for (days, day) in [(0, "01.01.1970"), (11_016, "29.02.2000"), (20_814, "27.12.2026"), (20_819, "01.01.2027")] {
            assert_eq!(date(days), day);
        }
    }

    #[test]
    fn a_broken_file_is_set_aside_and_the_values_come_back() {
        let dir = std::env::temp_dir().join(format!("solidjak-eigene-{}", std::process::id()));
        let path = dir.join("tief").join("schnittwerte.json");
        let tool = cam::ToolLibrary::standard(4150.0).tools[0].clone();
        let own = OwnValues {
            material: cam::Material::Steel,
            operation: "cam.pocket".into(),
            tool: ToolShape::of(&tool),
            stickout: tool.stickout,
            values: Values { spindle_rpm: 2000.0, feed: 210.0, plunge_feed: 60.0, ramp_feed: 90.0, stepdown: 0.8, stepover: 4.0, step: None, coolant: cam::Coolant::Flood },
            day: "27.12.2026".into(),
        };
        assert_eq!(read(&path), Ok(OwnLibrary::default()));
        assert_eq!(change(&path, |l| l.put(own.clone())), Ok(true));
        assert_eq!(read(&path).unwrap().entries, [own.clone()]);
        std::fs::write(&path, "{ kaputt").unwrap();
        assert!(read(&path).is_err());
        assert_eq!(change(&path, |l| l.put(own.clone())), Ok(true));
        assert_eq!(std::fs::read_to_string(path.with_extension("defekt")).unwrap(), "{ kaputt");
        assert_eq!(change(&path, |l| l.remove(cam::Material::Steel, "cam.pocket", &ToolShape::of(&tool))), Ok(true));
        assert_eq!(read(&path), Ok(OwnLibrary::default()));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

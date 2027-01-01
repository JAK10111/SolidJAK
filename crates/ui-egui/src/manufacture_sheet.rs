//! 28: das Einrichteblatt aus dem Fenster heraus: rechnen im Hintergrund (die Prüfung für den
//! G-Code kann bei 3D-Bahnen eine Minute dauern), speichern und im Browser zeigen, wo man es druckt.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use solidcraft_engine::cmd::manufacture;

use crate::SolveApp;

/// Ein Blatt, das gerade entsteht.
#[derive(Clone, Debug)]
pub struct SheetJob {
    path: String,
    /// Leer, solange gerechnet wird.
    done: Arc<OnceLock<Result<(), String>>>,
}

/// Rechnet das Blatt für alle Setups und speichert es unter `path`; [`poll`] sagt, wann es da ist.
pub fn start(app: &mut SolveApp, path: String) -> Result<SheetJob, String> {
    let job = manufacture::post_job(&mut app.session, true, None)?;
    let sheet = SheetJob { path, done: Arc::default() };
    let (path, done) = (sheet.path.clone(), sheet.done.clone());
    let work = move || {
        let _ = done.set(job.sheet().and_then(|html| manufacture::save_text(&path, &html).map_err(|e| e.to_string())));
    };
    #[cfg(target_arch = "wasm32")]
    work();
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::Builder::new().name("einrichteblatt".into()).stack_size(16 << 20).spawn(work).map_err(|e| e.to_string())?;
    Ok(sheet)
}

/// Zeigt das fertige Blatt im Browser: die Meldung dazu und ob es ein Fehler ist. `None`, solange
/// es noch dauert.
pub fn poll(ctx: &egui::Context, job: &SheetJob) -> Option<(String, bool)> {
    let Some(saved) = job.done.get() else {
        // Nur noch das Fenster kennt den Auftrag: die Rechnung ist abgebrochen.
        if Arc::strong_count(&job.done) == 1 {
            return Some(("Kein Einrichteblatt: Die Berechnung ist abgebrochen.".into(), true));
        }
        ctx.request_repaint_after(Duration::from_millis(100));
        return None;
    };
    Some(match saved {
        Ok(()) => {
            ctx.open_url(egui::OpenUrl::new_tab(file_url(&job.path)));
            (format!("Einrichteblatt gespeichert: {} (öffnet sich im Browser, dort drucken)", job.path), false)
        }
        Err(e) => (format!("Kein Einrichteblatt: {e}"), true),
    })
}

/// `path` als Adresse für den Browser.
pub fn file_url(path: &str) -> String {
    let mut url = String::from(if path.starts_with('/') { "file://" } else { "file:///" });
    for b in path.replace('\\', "/").bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~:".contains(&b) {
            url.push(char::from(b));
        } else {
            url.push_str(&format!("%{b:02X}"));
        }
    }
    url
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_with_umlauts_and_blanks_is_a_proper_address() {
        assert_eq!(file_url("/Users/x/Fräse 1#2.html"), "file:///Users/x/Fr%C3%A4se%201%232.html");
        assert_eq!(file_url("C:\\Teile\\a.html"), "file:///C:/Teile/a.html");
    }
}

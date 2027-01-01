//! 31: Solid JAK holt seine Updates aus seiner öffentlichen Ablage bei GitHub, ohne Zugangscode.
//! Gefragt wird nur diese eine Ablage, geschickt wird nichts außer der Anfrage selbst.

use std::io::Write;

/// Die öffentliche Ablage von Solid JAK.
pub const REPO: &str = "JAK10111/SolidJAK";

/// Warum es nicht ging, so genau, dass das Fenster sagen kann, was zu tun ist.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum Refusal {
    /// Das Gesuchte gibt es dort nicht.
    #[error("In der Ablage von Solid JAK bei GitHub liegt gerade kein Paket")]
    Missing,
    #[error("Abgebrochen")]
    Stopped,
    #[error("{0}")]
    Other(String),
}

/// Sagt, wie viel da ist und wie viel es wird; `false` bricht ab.
pub type Progress<'a> = &'a dyn Fn(u64, Option<u64>) -> bool;

/// [`fetch`], wie es das Fenster bekommt.
pub type Fetch = std::sync::Arc<dyn Fn(&str, u64, &mut dyn Write, Progress) -> Result<(), Refusal> + Send + Sync>;

/// Dateien, die im Quelltext der Ablage liegen.
pub const CONTENTS: &str = "contents/";
/// Pakete an einer Veröffentlichung.
pub const ASSETS: &str = "releases/assets/";

/// Wohin eine Datei weitergereicht werden darf: nur zu GitHub selbst, nur verschlüsselt.
#[cfg(not(target_arch = "wasm32"))]
fn storage(url: &str) -> bool {
    url.strip_prefix("https://").and_then(|r| r.split('/').next()).is_some_and(|host| host.ends_with(".githubusercontent.com") && !host.contains(['@', ':']))
}

/// Der Weg in der Ablage: nur Buchstaben, Ziffern und was ihre Schnittstelle braucht, nie nach oben.
#[cfg(not(target_arch = "wasm32"))]
fn harmless(path: &str) -> bool {
    !path.contains("..") && path.chars().all(|c| c.is_ascii_alphanumeric() || "/_-=?&.".contains(c))
}

/// Holt `path` aus der Ablage: Angaben als JSON, unter [`CONTENTS`] und [`ASSETS`] die Datei selbst,
/// höchstens `most` Bytes.
#[cfg(not(target_arch = "wasm32"))]
pub fn fetch(path: &str, most: u64, out: &mut dyn Write, progress: Progress) -> Result<(), Refusal> {
    fetch_from(REPO, path, most, out, progress)
}

#[cfg(not(target_arch = "wasm32"))]
fn fetch_from(repo: &str, path: &str, most: u64, out: &mut dyn Write, progress: Progress) -> Result<(), Refusal> {
    use std::time::Duration;
    let other = |e: ureq::Error| Refusal::Other(format!("Keine Verbindung zu GitHub: {e}"));
    if !harmless(path) {
        return Err(Refusal::Missing);
    }
    let (seconds, kind) = if path.starts_with(ASSETS) {
        (3600, "application/octet-stream")
    } else if path.starts_with(CONTENTS) {
        (20, "application/vnd.github.raw+json")
    } else {
        (20, "application/vnd.github+json")
    };
    let client = super::github_http::agent(Duration::from_secs(seconds), 0);
    let mut answer = client
        .get(format!("https://api.github.com/repos/{repo}/{path}"))
        .header("Accept", kind)
        .header("X-GitHub-Api-Version", "2022-11-28")
        .call()
        .map_err(other)?;
    if matches!(answer.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
        let to = answer.headers().get("location").and_then(|v| v.to_str().ok()).filter(|u| storage(u)).ok_or_else(|| Refusal::Other("GitHub schickt an eine unbekannte Stelle weiter".into()))?;
        answer = client.get(to).call().map_err(other)?;
    }
    match answer.status().as_u16() {
        200 => {}
        404 => return Err(Refusal::Missing),
        403 | 429 => return Err(Refusal::Other("GitHub nimmt gerade keine Anfrage an. Bitte später noch einmal versuchen.".into())),
        n => return Err(Refusal::Other(format!("GitHub antwortet mit Fehler {n}"))),
    }
    let all = answer.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
    pour(answer.body_mut(), most, all, out, progress)
}

/// Schreibt die Antwort nach `out`, höchstens `most` Bytes.
#[cfg(not(target_arch = "wasm32"))]
fn pour(body: &mut ureq::Body, most: u64, all: Option<u64>, out: &mut dyn Write, progress: Progress) -> Result<(), Refusal> {
    use std::io::Read as _;
    // Eins mehr: genau an der Grenze meldet ureq auch dann einen Fehler, wenn nichts mehr kommt.
    let mut body = body.with_config().limit(most.saturating_add(1)).reader();
    let (mut buffer, mut done) = (vec![0u8; 1 << 17], 0u64);
    loop {
        if !progress(done, all) {
            return Err(Refusal::Stopped);
        }
        let n = body.read(&mut buffer).map_err(|e| Refusal::Other(format!("Die Verbindung ist abgerissen: {e}")))?;
        let Some(part) = buffer.get(..n).filter(|b| !b.is_empty()) else { return Ok(()) };
        done += n as u64;
        if done > most {
            return Err(Refusal::Other("GitHub schickt mehr als angekündigt".into()));
        }
        out.write_all(part).map_err(|e| Refusal::Other(e.to_string()))?;
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn files_come_only_from_github() {
        for good in ["https://release-assets.githubusercontent.com/x?sig=1", "https://objects.githubusercontent.com/a"] {
            assert!(storage(good), "{good}");
        }
        for bad in ["http://objects.githubusercontent.com/a", "https://githubusercontent.com.evil.io/a", "https://evil.io/.githubusercontent.com", "https://a@evil.githubusercontent.com:1/", "https://evilgithubusercontent.com/"] {
            assert!(!storage(bad), "{bad}");
        }
        assert!(harmless("contents/updates/mac/update.json") && harmless("releases/tags/v32") && harmless("releases/assets/7"));
        assert!(!harmless("../../user") && !harmless("a b") && !harmless("a#b") && !harmless("%2e%2e/x"));
    }

    /// Genau so groß wie angekündigt geht, ein Byte mehr nicht, und Abbrechen hält sofort an.
    #[test]
    fn a_file_may_be_exactly_as_big_as_announced() {
        let get = |most: u64, stop: bool| {
            let mut out = Vec::new();
            let r = pour(&mut ureq::Body::builder().data(vec![7u8; 300_000]), most, None, &mut out, &|_, _| !stop);
            (r, out.len())
        };
        assert_eq!(get(300_000, false), (Ok(()), 300_000));
        assert!(matches!(get(299_999, false), (Err(Refusal::Other(e)), _) if e.contains("mehr als angekündigt")));
        assert_eq!(get(300_000, true), (Err(Refusal::Stopped), 0));
    }

    /// Ein Weg, der aus der Ablage hinausführt, wird gar nicht erst gefragt.
    #[test]
    fn nothing_outside_the_shelf_is_asked() {
        let mut out = Vec::new();
        let said = |_, _| panic!("es wurde gefragt");
        assert_eq!(fetch("../x", 10, &mut out, &said), Err(Refusal::Missing));
        assert!(out.is_empty());
    }

    /// Mit echtem GitHub, darum nur auf Zuruf: Angaben, Datei im Quelltext und eine Datei an einer
    /// Veröffentlichung kommen ohne Zugangscode an (`SOLIDJAK_NETZ=besitzer/ablage`).
    #[test]
    #[ignore = "braucht das Internet"]
    fn a_public_shelf_answers_without_a_code() {
        let repo = std::env::var("SOLIDJAK_NETZ").unwrap();
        let get = |path: &str, most: u64| {
            let mut out = Vec::new();
            fetch_from(&repo, path, most, &mut out, &|_, _| true).map(|()| out)
        };
        assert!(get("contents/README.md", 1 << 20).unwrap().len() > 100);
        let release: serde_json::Value = serde_json::from_slice(&get("releases/latest", 4 << 20).unwrap()).unwrap();
        let small = release["assets"].as_array().unwrap().iter().filter(|a| a["size"].as_u64() > Some(0)).min_by_key(|a| a["size"].as_u64()).unwrap();
        let size = small["size"].as_u64().unwrap();
        assert_eq!(get(&format!("{ASSETS}{}", small["id"]), size).unwrap().len() as u64, size);
        assert_eq!(get("contents/gibt-es-nicht", 10), Err(Refusal::Missing));
    }
}

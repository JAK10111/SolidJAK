//! „Solid JAK entfernen“: ein Fenster (`ui/index.html`) und dahinter [`cleanup`]. Öffnen zeigt nur,
//! was da ist; gelöscht wird erst nach dem Klick.

mod cleanup;

// Dieselbe Regel, mit der Solid JAK sich bei Claude, Codex und anderen einträgt, trägt es hier aus.
// Das Modul schreibt über `solidcraft_io::safe_write`; das ist hier das kleine `safe_write` unten.
#[allow(dead_code)]
#[path = "../../../crates/engine/src/agent_setup.rs"]
mod agent_setup;
extern crate self as solidcraft_io;

pub mod safe_write {
    use std::{fs, io, path::Path};

    pub fn beside(path: &Path, end: &str) -> std::path::PathBuf {
        let mut n = path.as_os_str().to_owned();
        n.push(end);
        n.into()
    }

    /// Schreibt daneben und tauscht dann, mit denselben Rechten; die alte Fassung bleibt als `….bak`.
    pub fn write_atomic(path: &Path, bytes: &[u8], backup: bool) -> io::Result<()> {
        let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let new = beside(&target, ".solidjak-neu");
        if backup && target.exists() {
            fs::copy(&target, beside(&target, ".bak"))?;
        }
        fs::write(&new, bytes)?;
        if let Ok(m) = fs::metadata(&target) {
            fs::set_permissions(&new, m.permissions())?;
        }
        fs::File::open(&new)?.sync_all()?;
        fs::rename(&new, &target)
    }
}

use std::cell::Cell;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cleanup::{Done, Found, Kind, Mac, Step};
use serde_json::{Value, json};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::WindowBuilder;
use wry::WebViewBuilder;

const PAGE: &str = include_str!(concat!(env!("OUT_DIR"), "/index.html"));

enum Msg {
    Say(Value),
    /// Gerade wird gelöscht: Schließen wartet.
    Busy(bool),
    /// Alles ist weg: beim Schließen auch dieses Programm.
    Finished,
    Close,
}

/// Die Seite zeichnet höchstens 60-mal in der Sekunde.
const FRAME: Duration = Duration::from_millis(16);

fn listing(found: &Found, free: Option<u64>) -> Value {
    json!({
        "type": "found",
        "free": free,
        "closed": found.closed,
        "drawings": found.drawings.len(),
        "items": found.items.iter().map(|i| json!({"key": i.kind.key(), "title": i.kind.title(), "text": i.text, "bytes": i.bytes})).collect::<Vec<_>>(),
    })
}

fn kinds(found: &Found, keys: &Value) -> Vec<Kind> {
    let wanted: Vec<&str> = keys.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    found.items.iter().map(|i| i.kind).filter(|k| wanted.contains(&k.key())).collect()
}

/// Ein Auftrag der Seite; läuft neben dem Fenster.
fn work(order: &Value, last: &Mutex<Found>, tx: &EventLoopProxy<Msg>) {
    let say = |v: Value| {
        let _ = tx.send_event(Msg::Say(v));
    };
    let mac = match Mac::this() {
        Ok(m) => m,
        Err(e) => return say(json!({"type": "error", "text": e})),
    };
    let (begun, drawn) = (Instant::now(), Cell::new(None::<Instant>));
    let due = || {
        let now = drawn.get().is_none_or(|t| t.elapsed() >= FRAME);
        if now {
            drawn.set(Some(Instant::now()));
        }
        now
    };
    let report = |s: Step| {
        let ms = begun.elapsed().as_millis() as u64;
        match s {
            Step::Seen(b) if due() => say(json!({"type": "seen", "bytes": b})),
            Step::Bytes { done, total } if done >= total || due() => say(json!({"type": "bytes", "done": done, "total": total, "ms": ms})),
            Step::Seen(_) | Step::Bytes { .. } => {}
            Step::Begin(k) => say(json!({"type": "begin", "key": k.key()})),
            Step::Line(t) => say(json!({"type": "line", "ms": ms, "text": t})),
        }
    };
    match order["do"].as_str().unwrap_or_default() {
        "find" => {
            let found = mac.find(&report);
            say(listing(&found, mac.free()));
            if let Ok(mut l) = last.lock() {
                *l = found;
            }
        }
        "remove" => {
            let _ = tx.send_event(Msg::Busy(true));
            let found = last.lock().map(|l| l.clone()).unwrap_or_default();
            let chosen = kinds(&found, &order["keys"]);
            let result = if mac.close() { mac.remove(&found, &chosen, &report) } else { Err("Solid JAK ist noch offen. Bitte dort speichern und beenden, dann noch einmal versuchen. Es wurde nichts gelöscht.".into()) };
            say(match result {
                Ok(d) => {
                    // Ging etwas nicht, bleibt dieses Programm für einen zweiten Versuch da.
                    if d.failed.is_empty() {
                        let _ = tx.send_event(Msg::Finished);
                    }
                    summary(&d, &mac)
                }
                Err(e) => json!({"type": "error", "text": e}),
            });
            let _ = tx.send_event(Msg::Busy(false));
        }
        "close" => {
            let _ = tx.send_event(Msg::Close);
        }
        other => say(json!({"type": "error", "text": format!("Unbekannter Auftrag „{other}“")})),
    }
}

fn summary(d: &Done, mac: &Mac) -> Value {
    json!({
        "type": "done",
        "free": mac.free(),
        "dock": mac.in_dock(),
        "failed": d.failed,
        "trashed": d.trashed,
        "rescued": d.rescued.as_ref().map(|(p, n)| json!({"n": n, "folder": p.file_name().map(|n| n.to_string_lossy())})),
    })
}

/// `--ohne-fenster`: zeigt nur an. Mit `--entfernen` in einem Prüfordner (`SOLIDJAK_PROBE`) auch
/// löschen; auf dem echten Mac geht das nur über das Fenster.
fn in_text(remove: bool) -> Result<(), Box<dyn std::error::Error>> {
    let mac = Mac::this()?;
    let found = mac.find(&|_| {});
    for i in &found.items {
        println!("{:>9.3} GB  {}: {}", i.bytes as f64 / 1e9, i.kind.title(), i.text);
        for (p, how) in &i.paths {
            println!("              {how:?}  {}", p.display());
        }
    }
    println!("Nicht erlaubt: {:?}", found.closed);
    println!("Zeichnungen darin: {:?}", found.drawings);
    if remove {
        if mac.real {
            return Err("Ohne Fenster nur in einem Prüfordner".into());
        }
        let all: Vec<Kind> = found.items.iter().map(|i| i.kind).collect();
        let n = Cell::new((0u32, 0u64, 0u64));
        let begun = Instant::now();
        let done = mac.remove(&found, &all, &|s| match s {
            Step::Bytes { done, total } => n.set((n.get().0 + 1, done, total)),
            Step::Line(l) => println!("{:>6} ms  {l}", begun.elapsed().as_millis()),
            Step::Begin(k) => println!("{:>6} ms  == {}", begun.elapsed().as_millis(), k.title()),
            Step::Seen(_) => {}
        })?;
        println!("Fortschritt: {} Meldungen, zuletzt {} von {} Bytes", n.get().0, n.get().1, n.get().2);
        println!("{done:?}");
        mac.last();
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().any(|a| a == "--ohne-fenster") {
        return in_text(std::env::args().any(|a| a == "--entfernen"));
    }
    let events = EventLoopBuilder::<Msg>::with_user_event().build();
    let window = WindowBuilder::new().with_title("Solid JAK entfernen").with_inner_size(LogicalSize::new(860.0, 600.0)).with_resizable(false).with_background_color((0, 0, 0, 255));
    #[cfg(target_os = "macos")]
    let window = {
        use tao::platform::macos::WindowBuilderExtMacOS as _;
        window.with_titlebar_transparent(true).with_fullsize_content_view(true).with_title_hidden(true)
    };
    let window = window.build(&events)?;
    let tx = events.create_proxy();
    let orders = tx.clone();
    let last = Arc::new(Mutex::new(Found::default()));
    let view = WebViewBuilder::new()
        .with_html(PAGE)
        .with_background_color((0, 0, 0, 255))
        // Nichts aufheben: dieses Programm soll selbst keine Spuren lassen.
        .with_incognito(true)
        .with_navigation_handler(|url| !["http:", "https:", "file:", "ftp:"].iter().any(|s| url.to_ascii_lowercase().starts_with(s)))
        .with_ipc_handler(move |r| {
            let Ok(order) = serde_json::from_str::<Value>(r.body()) else { return };
            let (tx, last) = (orders.clone(), last.clone());
            std::thread::spawn(move || work(&order, &last, &tx));
        });
    #[cfg(target_os = "linux")]
    let view = {
        use tao::platform::unix::WindowExtUnix as _;
        use wry::WebViewBuilderExtUnix as _;
        view.build_gtk(window.default_vbox().ok_or("Kein Fensterinhalt")?)?
    };
    #[cfg(not(target_os = "linux"))]
    let view = view.build(&window)?;
    let (mut busy, mut finished) = (false, false);
    events.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        let _ = &window;
        let close = match event {
            Event::UserEvent(Msg::Say(v)) => {
                let _ = view.evaluate_script(&format!("sj({v})"));
                false
            }
            Event::UserEvent(Msg::Busy(b)) => {
                busy = b;
                false
            }
            Event::UserEvent(Msg::Finished) => {
                finished = true;
                false
            }
            Event::UserEvent(Msg::Close) | Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => !busy,
            _ => false,
        };
        if close {
            if finished && let Ok(mac) = Mac::this() {
                mac.last();
            }
            *flow = ControlFlow::Exit;
        }
    })
}

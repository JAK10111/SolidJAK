//! Das Fenster auf dem Mac: eine Seite (`ui/index.html`) in einem eigenen Fenster. Sie schickt
//! Aufträge, die Antworten kommen über `sj(…)` zurück.

use std::cell::Cell;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::WindowBuilder;
use wry::WebViewBuilder;

use crate::os;
use crate::setup::{self, Places, Step};

const PAGE: &str = include_str!(concat!(env!("OUT_DIR"), "/index.html"));

enum Msg {
    /// An die Seite.
    Say(Value),
    /// Gerade wird etwas verändert: Schließen wartet.
    Busy(bool),
    Close,
}

/// Die Seite zeichnet höchstens 60-mal in der Sekunde; dazwischen reicht der jeweils letzte Stand.
const FRAME: Duration = Duration::from_millis(16);

/// Gibt die Meldungen der Arbeit an die Seite weiter. Protokollzeilen und Abschnitte gehen alle
/// durch, von den Bytes nur, was die Seite auch zeichnen kann.
struct Relay<'a> {
    say: &'a dyn Fn(Value),
    begun: Instant,
    last: Cell<Option<Instant>>,
}

impl Relay<'_> {
    fn step(&self, s: Step) {
        let ms = self.begun.elapsed().as_millis() as u64;
        (self.say)(match s {
            Step::Phase(k) => json!({"type": "phase", "phase": k}),
            Step::Line(l) => json!({"type": "line", "ms": ms, "text": l}),
            Step::Item(k, c) => json!({"type": "item", "k": k, "ok": c.ok, "title": c.title, "text": c.text}),
            Step::Bytes { done, total } => {
                if done < total && self.last.get().is_some_and(|t| t.elapsed() < FRAME) {
                    return;
                }
                self.last.set(Some(Instant::now()));
                json!({"type": "bytes", "done": done, "total": total, "ms": ms})
            }
        });
    }
}

/// Ein Auftrag der Seite; läuft neben dem Fenster.
fn work(order: &Value, tx: &EventLoopProxy<Msg>) {
    let say = |v: Value| {
        let _ = tx.send_event(Msg::Say(v));
    };
    let places = match Places::of_this_app() {
        Ok(p) => p,
        Err(e) => return say(json!({"type": "error", "text": e})),
    };
    let relay = Relay { say: &say, begun: Instant::now(), last: Cell::new(None) };
    let report = |s: Step| relay.step(s);
    let check = || {
        places.check(&report);
        say(json!({"type": "checked"}));
    };
    let done = |r: Result<Value, String>| {
        say(r.unwrap_or_else(|e| json!({"type": "error", "text": e})));
        let _ = tx.send_event(Msg::Busy(false));
    };
    match order["do"].as_str().unwrap_or_default() {
        "check" => {
            if let Some(pid) = crate::update_of() {
                setup::wait_for_exit(pid, Duration::from_secs(60));
            }
            check();
        }
        "quit" => {
            places.quit();
            check();
        }
        "install" => {
            let _ = tx.send_event(Msg::Busy(true));
            done(places.install(&crate::stamp(), &report).map(|i| {
                json!({
                    "type": "installed",
                    "app": i.app.to_string_lossy(),
                    "backup": i.backup.as_deref().and_then(std::path::Path::parent).map(|b| b.to_string_lossy()),
                    "files": i.files,
                    "bytes": i.bytes,
                    "ms": relay.begun.elapsed().as_millis() as u64,
                })
            }));
        }
        "uninstall" => {
            let _ = tx.send_event(Msg::Busy(true));
            if !places.quit() {
                return done(Err("Solid JAK ist noch offen. Bitte dort speichern und beenden, dann noch einmal versuchen.".into()));
            }
            done(places.uninstall(order["settings"] != json!(false), order["backups"] != json!(false), &report).map(|()| json!({"type": "removed"})));
        }
        "start" => {
            if let Some(app) = places.installed().first() {
                os::start(app);
            }
            let _ = tx.send_event(Msg::Close);
        }
        "show" => {
            if let Some(app) = places.installed().first() {
                os::show(app);
            }
        }
        "close" => {
            let _ = tx.send_event(Msg::Close);
        }
        other => say(json!({"type": "error", "text": format!("Unbekannter Auftrag „{other}“")})),
    }
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let events = EventLoopBuilder::<Msg>::with_user_event().build();
    let window = WindowBuilder::new().with_title("Solid JAK installieren").with_inner_size(LogicalSize::new(800.0, 538.0)).with_resizable(false).with_background_color((0, 0, 0, 255));
    let window = {
        use tao::platform::macos::WindowBuilderExtMacOS as _;
        window.with_titlebar_transparent(true).with_fullsize_content_view(true).with_title_hidden(true)
    };
    let window = window.build(&events)?;
    let tx = events.create_proxy();
    let orders = tx.clone();
    let view = WebViewBuilder::new()
        .with_initialization_script(format!("self.auto={}", crate::update_of().is_some()))
        .with_html(PAGE)
        .with_background_color((0, 0, 0, 255))
        // Das Fenster zeigt nur die eigene Seite, nie etwas aus dem Netz.
        .with_navigation_handler(|url| !["http:", "https:", "file:", "ftp:"].iter().any(|s| url.to_ascii_lowercase().starts_with(s)))
        .with_ipc_handler(move |r| {
            let Ok(order) = serde_json::from_str::<Value>(r.body()) else { return };
            let tx = orders.clone();
            std::thread::spawn(move || work(&order, &tx));
        });
    let view = view.build(&window)?;
    let mut busy = false;
    events.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        let _ = &window;
        match event {
            Event::UserEvent(Msg::Say(v)) => {
                let _ = view.evaluate_script(&format!("sj({v})"));
            }
            Event::UserEvent(Msg::Busy(b)) => busy = b,
            Event::UserEvent(Msg::Close) => *flow = ControlFlow::Exit,
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } if !busy => *flow = ControlFlow::Exit,
            _ => {}
        }
    })
}

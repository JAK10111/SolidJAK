//! 29: Die Rechenanzeige beim Fräsen.
//!
//! JAK: „Nach OK geht nichts … ah doch, der arbeitet.“ Lange Bahnen rechnen darum neben der
//! Oberfläche ([`manufacture_wait`](wait)): Was JAK angeklickt hat, wartet hier sichtbar mit Uhr
//! und „Abbrechen“ und läuft weiter, sobald die Bahn da ist. Bis dahin ist nichts geändert.

use crate::SolveApp;
use crate::manufacture_panel::{Action, act};
use solidcraft_engine::cmd::manufacture_wait as wait;
use solidcraft_ui_kit::{self as ui_kit, Container, Surface};
use std::time::Duration;

/// Wartet eine Aktion öfter als so auf neue Bahnen, rechnet sie im Vordergrund zu Ende.
const TRIES: usize = 6;

/// Aktionen, die auf ihre Bahn warten; die erste ist gerade dran.
#[derive(Clone, Debug, Default)]
pub(crate) struct Waiting {
    actions: Vec<Action>,
    tries: usize,
}

thread_local! {
    /// Tests rufen Aktionen auf und sehen sofort nach: dort wird gewartet, außer der Test will es so.
    pub(crate) static IN_TESTS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Nicht auf Bahnen warten?
fn aside() -> bool {
    !cfg!(test) || IN_TESTS.with(std::cell::Cell::get)
}

// Die Liste der Rechnungen gilt für das ganze Programm. Tests laufen gleichzeitig in einem Programm:
// Wer nicht neben der Oberfläche rechnet, sieht darum auch nicht, was ein anderer Test rechnet.

/// Wie [`wait::busy`].
pub(crate) fn busy() -> Option<Duration> {
    if aside() { wait::busy() } else { None }
}

/// Wie [`wait::cancelled`].
pub(crate) fn cancelled() -> bool {
    aside() && wait::cancelled()
}

/// Wie [`wait::resume`].
pub(crate) fn resume() {
    if aside() {
        wait::resume();
    }
}

/// Wie [`wait::beside`], in Tests ohne besonderen Wunsch einfach warten.
pub(crate) fn beside<T>(f: impl FnOnce() -> T) -> (T, bool) {
    if aside() { wait::beside(f) } else { (f(), false) }
}

/// Ob dieser Text nur sagt, dass die Bahn noch fehlt.
pub(crate) fn is_pending(text: &str) -> bool {
    text.contains(wait::PENDING)
}

/// Führt Angeklicktes aus; was eine lange Rechnung braucht, wartet mit sichtbarer Anzeige.
pub(crate) fn perform(app: &mut SolveApp, actions: Vec<Action>) {
    if actions.is_empty() {
        return;
    }
    resume();
    run(app, actions, 0);
}

fn run(app: &mut SolveApp, mut actions: Vec<Action>, mut tries: usize) {
    while !actions.is_empty() {
        let action = actions.remove(0);
        // Die Bohrungserkennung legt mehrere Bearbeitungen an: nicht mittendrin aufhören.
        if tries >= TRIES || matches!(action, Action::RecognizeHoles) {
            act(app, action);
        } else {
            let again = action.clone();
            let ((), pending) = beside(|| act(app, action));
            if pending {
                forget_note(app);
                actions.insert(0, again);
                if let Some(p) = app.manufacture.as_mut() {
                    p.waiting = Some(Waiting { actions, tries: tries + 1 });
                }
                return;
            }
        }
        tries = 0;
    }
}

/// Die Dialoge zeigen „noch nicht fertig“ nicht als Fehler.
fn forget_note(app: &mut SolveApp) {
    let Some(p) = app.manufacture.as_mut() else { return };
    let errors = [
        p.op_dialog.as_mut().map(|d| &mut d.error),
        p.setup_dialog.as_mut().map(|d| &mut d.error),
        p.manual_dialog.as_mut().map(|d| &mut d.error),
        p.pattern_dialog.as_mut().map(|d| &mut d.error),
        p.path_edit.as_mut().map(|d| &mut d.error),
    ];
    for e in errors.into_iter().flatten() {
        if e.as_deref().is_some_and(is_pending) {
            *e = None;
        }
    }
}

/// Einmal je Bild: Fertiges weiterführen, Anzeige zeichnen.
pub(crate) fn show(app: &mut SolveApp, ctx: &egui::Context) {
    let computing = busy();
    if computing.is_none()
        && let Some(w) = app.manufacture.as_mut().and_then(|p| p.waiting.take())
    {
        run(app, w.actions, w.tries);
    }
    let Some(since) = busy() else { return };
    ctx.request_repaint_after(Duration::from_millis(100));
    let blocks = app.manufacture.as_ref().is_some_and(|p| p.waiting.is_some());
    // Kurzes Aufblitzen stört nur.
    if !blocks && since < Duration::from_millis(400) {
        return;
    }
    if cover(app, ctx, since, blocks) {
        wait::cancel();
        // Eine Aktion fängt nicht von selbst wieder an, neue Bahnen fürs Bild schon.
        let had = app.manufacture.as_mut().and_then(|p| p.waiting.take()).is_some();
        let text = if had { "Abgebrochen. Es wurde nichts geändert." } else { "Abgebrochen. Oben im Browser: „Bahnen berechnen“." };
        if had {
            resume();
        }
        app.set_status(text, false);
    }
}

/// `seconds` wie auf der Uhr: `0:07`, `1:23`.
fn clock(d: Duration) -> String {
    format!("{}:{:02}", d.as_secs() / 60, d.as_secs() % 60)
}

/// Das Fenster „Bahn wird berechnet“; `blocks`: alles andere wartet. `true`: Abbrechen.
fn cover(app: &SolveApp, ctx: &egui::Context, since: Duration, blocks: bool) -> bool {
    let screen = ctx.content_rect();
    // Die Titelleiste bleibt frei.
    let area = egui::Rect::from_min_max(egui::pos2(screen.left(), screen.top() + crate::toolbar::APP_BAR_HEIGHT), screen.max);
    if area.width() <= 0.0 || area.height() <= 0.0 {
        return false;
    }
    let id = egui::Id::unique("solidjak_busy");
    let card = id.with("card");
    if blocks {
        ctx.memory_mut(|m| {
            if let Some(f) = m.focused() {
                m.surrender_focus(f);
            }
        });
        Container::bring_to_front(ctx, egui::LayerId::new(egui::Order::Middle, id));
        Container::new(ctx, Surface::InputShield).area(id).order(egui::Order::Middle).fixed_pos(area.min).interactable(true).show(ctx, |ui| {
            ui.set_min_size(area.size());
            ui.interact(area, egui::Id::unique("solidjak_busy_block"), egui::Sense::click_and_drag());
        });
    }
    Container::bring_to_front(ctx, egui::LayerId::new(egui::Order::Middle, card));
    let view = app.viewport.rect.filter(|v| area.contains_rect(*v)).unwrap_or(area);
    // Beim Warten in der Mitte, sonst unten am Rand: dann stört es beim Ansehen nicht.
    let at = if blocks { egui::pos2(view.center().x, (view.center().y - 80.0).max(area.top() + 8.0)) } else { egui::pos2(view.center().x, (view.bottom() - 170.0).max(area.top() + 8.0)) };
    let (closed, action) = ui_kit::Window::new(card, "cam_simulate", "Bahn wird berechnet")
        .cards(1.3)
        .placed(egui::Align2::CENTER_TOP, at)
        .actions("", "Abbrechen", None)
        .show(ctx, true, |ui| {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(format!("Solid JAK rechnet … {}", clock(since)));
            });
            let note = if blocks { "Große Teile brauchen bis etwa eine Minute. Danach geht es von selbst weiter." } else { "Du kannst weiter ansehen und drehen." };
            ui_kit::text(ui, note, ui_kit::Text::Note("busy"));
        });
    if let Some(r) = ctx.memory(|m| m.area_rect(card)) {
        crate::scenario::publish_rect("cam:busy", r);
    }
    closed || matches!(action, ui_kit::Action::Cancel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::Harness;
    use serde_json::json;

    fn block(h: &mut Harness, name: &str, length: f64) -> serde_json::Value {
        h.app.run("solid.box", json!({"length": length, "width": 41, "height": 21, "body_name": name})).expect("Quader");
        h.app.run("cam.setup", json!({"body": name, "stock": {"mode": "relative_box", "offset_mode": "sides_top_bottom", "side": 8, "top": 2, "bottom": 0}, "origin": {"mode": "stock_box_point", "point": [0, 0, 2]}})).expect("Setup");
        let lib = h.app.run("cam.tool_library", json!({})).expect("Werkzeuge");
        let tool = lib["tools"].as_array().and_then(|t| t.iter().find(|t| t["kind"] == "Schaftfräser" && t["diameter"] == 10.0)).expect("Ø10")["number"].clone();
        crate::manufacture_panel::enter_cam(&mut h.app).expect("CAM");
        h.frames(2);
        tool
    }

    fn count(h: &Harness) -> usize {
        h.app.session.cam.as_ref().map_or(0, |c| c.program.operations.len())
    }

    fn waits(h: &Harness) -> bool {
        h.app.manufacture.as_ref().is_some_and(|p| p.waiting.is_some())
    }

    fn until_free(h: &mut Harness) {
        for _ in 0..12_000 {
            h.frames(1);
            if !waits(h) && wait::busy().is_none() && h.app.manufacture.as_ref().is_some_and(|p| !p.stale) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("wird nicht fertig");
    }

    /// 29 (JAK): nach OK sieht man, dass gerechnet wird; der Dialog bleibt bis dahin offen und
    /// zeigt keinen Fehler. Danach steht die Bearbeitung mit Laufzeit und Luftanteil im Browser.
    /// „Abbrechen“ ändert nichts, und danach geht dieselbe Bearbeitung noch.
    #[test]
    fn ok_shows_that_it_computes_and_can_be_cancelled() {
        IN_TESTS.with(|t| t.set(true));
        let mut h = Harness::new();
        let tool = block(&mut h, "Teil", 71.0);
        let ok = |h: &mut Harness| {
            act(&mut h.app, Action::OpenOp(crate::manufacture_panel::OpKind::Adaptive3D));
            perform(&mut h.app, vec![Action::OpOk("cam.adaptive3d", json!({"tool": tool, "name": "Schruppen", "stepdown": 10, "stepover": 0.5}))]);
        };
        // Mit SOLIDJAK_BILDER=<Ordner> zum Ansehen.
        let picture = |h: &Harness, name: &str| {
            if let Some(dir) = std::env::var_os("SOLIDJAK_BILDER") {
                h.picture().save(std::path::Path::new(&dir).join(format!("{name}.png"))).expect("Bild");
            }
        };
        ok(&mut h);
        assert!(waits(&h), "es wird gerechnet");
        h.frames(3);
        let d = h.app.manufacture.as_ref().and_then(|p| p.op_dialog.as_ref()).expect("der Dialog bleibt offen");
        assert_eq!(d.error, None);
        assert_eq!(count(&h), 0);
        // 30: Der Hinweis „wird noch gerechnet“ ist kein roter Fehler unten rechts.
        assert!(!h.app.status.as_ref().is_some_and(|(_, _, error)| *error), "{:?}", h.app.status);
        picture(&h, "1_rechnet");
        // Abbrechen: der Knopf im Fenster, der Dialog bleibt offen.
        h.step(&json!({"widget": "Abbrechen", "near": "Bahn wird berechnet"})).expect("Abbrechen");
        h.frames(3);
        assert!(!waits(&h), "wartet nicht mehr");
        assert!(h.app.manufacture.as_ref().is_some_and(|p| p.op_dialog.is_some()), "der Dialog ist noch da");
        assert_eq!(count(&h), 0);
        picture(&h, "2_abgebrochen");
        // Noch einmal, diesmal warten.
        ok(&mut h);
        until_free(&mut h);
        assert_eq!(count(&h), 1);
        let p = h.app.manufacture.as_ref().expect("Browser");
        assert!(p.op_dialog.is_none(), "fertig: der Dialog ist zu");
        let (seconds, air) = p.time_of("Schruppen").expect("Laufzeit");
        assert!(seconds > 30.0 && air.is_some_and(|a| (0.0..0.7).contains(&a)), "{seconds} s, {air:?}");
        let line = crate::manufacture_panel::time_text(seconds, air);
        h.frames(3);
        picture(&h, "3_browser");
        assert!(line.contains(" % Luft") && h.widget(&line).is_some(), "im Browser steht: {line}");
        if std::env::var_os("SOLIDJAK_BILDER").is_some() {
            act(&mut h.app, Action::Edit(0));
            for (tab, name) in [(crate::manufacture_op::Tab::Tool, "4_werkzeug"), (crate::manufacture_op::Tab::Passes, "5_durchgaenge")] {
                h.app.manufacture.as_mut().and_then(|p| p.op_dialog.as_mut()).expect("Dialog").tab = tab;
                h.frames(4);
                picture(&h, name);
            }
        }
        IN_TESTS.with(|t| t.set(false));
    }
}

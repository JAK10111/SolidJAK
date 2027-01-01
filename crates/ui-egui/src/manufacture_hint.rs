//! Solid JAK 9.3 (Punkt 11): Erklär-Fenster beim Drüberfahren über eine Strategie in der Leiste
//! oder im ▾-Menü. Unter dem Text steht ein kleines Bild: eine echte, mit Solid JAK gerechnete
//! Bahn an einem Beispielteil (Kern `cam::hint`), schräg von oben gezeichnet. Eigene Bilder und
//! eigene Texte, nichts von Autodesk.
//!
//! Das Rechnen dauert je Strategie bis zu ein paar Sekunden; es läuft einmal im Hintergrund,
//! danach liegt das Bild bereit.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use egui::{Color32, Pos2, Stroke, vec2};
use solidcraft_engine::cam;

enum Slot {
    Busy,
    Ready(Arc<cam::hint::Demo>),
    Failed,
}

fn cache() -> &'static Mutex<HashMap<String, Slot>> {
    static C: OnceLock<Mutex<HashMap<String, Slot>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Das Bild zu `command`, sobald es gerechnet ist; beim ersten Fragen startet das Rechnen.
fn picture(ctx: &egui::Context, command: &str) -> Option<Result<Arc<cam::hint::Demo>, ()>> {
    if !cam::hint::COMMANDS.contains(&command) {
        return Some(Err(()));
    }
    let mut c = cache().lock().ok()?;
    match c.get(command) {
        Some(Slot::Ready(d)) => Some(Ok(d.clone())),
        Some(Slot::Failed) => Some(Err(())),
        Some(Slot::Busy) => None,
        None => {
            c.insert(command.to_string(), Slot::Busy);
            let (id, ctx) = (command.to_string(), ctx.clone());
            std::thread::spawn(move || {
                let slot = match cam::hint::demo(&id) {
                    Ok(d) => Slot::Ready(Arc::new(d)),
                    Err(e) => {
                        log::warn!("Erklär-Bild {id}: {e}");
                        Slot::Failed
                    }
                };
                if let Ok(mut c) = cache().lock() {
                    c.insert(id, slot);
                }
                ctx.request_repaint();
            });
            None
        }
    }
}

/// Für die Zeilen im ▾-Menü: die Zeichenfunktion, wenn `command` ein Erklär-Bild hat.
pub fn row_picture(command: &str) -> Option<fn(&mut egui::Ui, &str)> {
    cam::hint::COMMANDS.contains(&command).then_some(show as fn(&mut egui::Ui, &str))
}

/// Schräg von oben (isometrisch): X nach rechts unten, Y nach rechts oben, Z nach oben.
fn project(p: [f64; 3]) -> [f32; 2] {
    let (c, s) = (0.866_f64, 0.5_f64);
    [((p[0] - p[1]) * c) as f32, (-(p[0] + p[1]) * s * 0.9 - p[2] * 1.1) as f32]
}

/// Das Erklär-Bild unter dem Tooltip-Text (nichts für Befehle ohne Bild).
pub fn show(ui: &mut egui::Ui, command: &str) {
    if !cam::hint::COMMANDS.contains(&command) {
        return;
    }
    let de = solidcraft_ui_text::language().starts_with("de");
    ui.add_space(4.0);
    let size = vec2(280.0, 160.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, Color32::from_rgb(24, 27, 33));
    let demo = match picture(ui.ctx(), command) {
        None => {
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, if de { "Bild wird gerechnet …" } else { "Computing picture …" }, egui::FontId::proportional(12.0), Color32::GRAY);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
            return;
        }
        Some(Err(())) => {
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, if de { "Kein Bild" } else { "No picture" }, egui::FontId::proportional(12.0), Color32::GRAY);
            return;
        }
        Some(Ok(d)) => d,
    };
    // Rahmen aus den Rohteil-Ecken.
    let (lo, hi) = demo.stock;
    let corners: Vec<[f32; 2]> = (0..8)
        .map(|i| project([if i & 1 == 0 { lo[0] } else { hi[0] }, if i & 2 == 0 { lo[1] } else { hi[1] }, if i & 4 == 0 { lo[2] } else { hi[2] + 6.0 }]))
        .collect();
    let (mut a, mut b) = ([f32::MAX; 2], [f32::MIN; 2]);
    for c in &corners {
        a = [a[0].min(c[0]), a[1].min(c[1])];
        b = [b[0].max(c[0]), b[1].max(c[1])];
    }
    let inner = rect.shrink(10.0);
    let k = (inner.width() / (b[0] - a[0]).max(1.0)).min(inner.height() / (b[1] - a[1]).max(1.0));
    let off = inner.center() - vec2((a[0] + b[0]) * 0.5 * k, (a[1] + b[1]) * 0.5 * k);
    let to = |p: [f64; 3]| {
        let q = project(p);
        Pos2::new(off.x + q[0] * k, off.y + q[1] * k)
    };
    // Rohteil dünn, Teil hell, dann die Bahn: Schnitt blau, Eilgang gelb (wie im 3D-Fenster).
    let stock = Stroke::new(1.0, Color32::from_rgba_unmultiplied(160, 165, 175, 70));
    let p = |i: usize| [if i & 1 == 0 { lo[0] } else { hi[0] }, if i & 2 == 0 { lo[1] } else { hi[1] }, if i & 4 == 0 { lo[2] } else { hi[2] }];
    for (i, j) in [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)] {
        painter.line_segment([to(p(i)), to(p(j))], stock);
    }
    let part = Stroke::new(1.0, Color32::from_rgb(150, 155, 165));
    for (a, b) in &demo.edges {
        painter.line_segment([to(*a), to(*b)], part);
    }
    let cut = Stroke::new(1.1, Color32::from_rgb(40, 130, 255));
    let rapid = Stroke::new(0.6, Color32::from_rgba_unmultiplied(235, 200, 40, 70));
    for (is_rapid, pts) in &demo.runs {
        let line: Vec<Pos2> = pts.iter().map(|&q| to(q)).collect();
        if line.len() >= 2 {
            painter.add(egui::Shape::line(line, if *is_rapid { rapid } else { cut }));
        }
    }
    let note = if de { format!("Mit Solid JAK gerechnet · {}", demo.tool) } else { format!("Computed by Solid JAK · {}", demo.tool) };
    painter.text(rect.left_bottom() + vec2(6.0, -4.0), egui::Align2::LEFT_BOTTOM, note, egui::FontId::proportional(10.0), Color32::from_gray(150));
}

// ---------------------------------------------------------------------------------------------
// 9.4 (JAK, Punkt 16): Erklär-Bilder bei einzelnen Feldern im Bearbeitungsdialog – zuerst
// Zustellungen, Höhen und Aufmaße. Eigene Skizzen (Schnitt von der Seite bzw. Draufsicht),
// mit egui gezeichnet, eigene Texte.

/// Welche Skizze zu einem Feld gehört.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldPic {
    /// Tiefenzustellung: Tasche von der Seite, Stufen mit Pfeil.
    Stepdown,
    /// Seitliche Zustellung / Optimale Last: Bahnen von oben mit Abstand.
    Stepover,
    /// Radiales Aufmaß: stehengelassene Schicht an der Wand.
    StockRadial,
    /// Axiales Aufmaß: stehengelassene Schicht auf dem Boden.
    StockAxial,
    /// Höhe Nr. 0…3 (Sicherheit, Rückzug, Obere, Endhöhe) von der Seite.
    Height(u8),
}

/// Text und Skizze zu einem Feld (nach seinem Namen), wenn es eine gibt.
pub fn field_hint(label: &str) -> Option<(FieldPic, &'static str)> {
    Some(match label {
        "Maximale Schrupp-Tiefenzustellung" | "Zustelltiefe" => (
            FieldPic::Stepdown,
            "Wie tief das Werkzeug pro Durchgang nach unten geht. Die Tasche wird Stufe für Stufe ausgeräumt; kleiner = weniger Last, aber mehr Durchgänge. Faustwert Stahl: ½ bis 1 × Ø, Alu mehr.",
        ),
        "Maximale Zustellung" | "Maximale Zustellung (Z)" | "Maximale Zustellung (außen)" | "Optimale Last" => (
            FieldPic::Stepover,
            "Abstand von Bahn zu Bahn (seitlich). So breit greift der Fräser neben der vorigen Bahn ins Material. Beim Adaptiv-Schruppen klein (10–25 % Ø) mit voller Tiefe, sonst etwa 40–60 % Ø.",
        ),
        "Radiales Aufmaß" | "Radiales Rohteil-Aufmaß" => (
            FieldPic::StockRadial,
            "So viel Material bleibt an den Wänden stehen (seitlich). Ein Schlichtdurchgang nimmt es später mit sauberer Oberfläche ab. 0 = auf Fertigmaß.",
        ),
        "Axiales Rohteil-Aufmaß" | "Axiales Aufmaß" => (
            FieldPic::StockAxial,
            "So viel Material bleibt auf Böden und ebenen Flächen stehen (in Z). Planen oder Flach schlichtet es danach ab.",
        ),
        _ => return None,
    })
}

/// Erklärung zu den Höhen im Reiter Höhen (0 Sicherheit … 4 Endhöhe).
pub fn height_hint(which: u8) -> &'static str {
    match which {
        0 => "Sicherheitshöhe: In dieser Höhe fährt das Werkzeug im Eilgang zur Bearbeitung hin und am Ende weg. Liegt über allem – Rohteil, Spannmittel, Pratzen.",
        1 => "Rückzugshöhe: Zwischen zwei Stellen innerhalb der Bearbeitung hebt das Werkzeug nur bis hier ab und fährt dann im Eilgang weiter. Knapp über dem Rohteil spart Zeit.",
        2 => "Vorschubhöhe: Bis hierher kommt das Werkzeug im Eilgang herunter, erst darunter fährt es mit Eintauchvorschub. Muss zwischen Oberer Höhe und Rückzugshöhe liegen. Achtung: Liegt hier noch Material (Obere Höhe zu tief gewählt), geht der Eilgang hinein – die Simulation meldet das.",
        3 => "Obere Höhe: Oberkante des Materials, das diese Bearbeitung abträgt. Ab hier zählen die Tiefenzustellungen.",
        _ => "Endhöhe: Wie tief die Bearbeitung geht (Boden der Tasche, Unterkante der Kontur). Minus-Versatz unter der Kontur = ganz durch.",
    }
}

/// Zeichnet die Skizze (Breite 260, Höhe 120) in `ui`.
pub fn field_picture(ui: &mut egui::Ui, pic: FieldPic) {
    let (rect, _) = ui.allocate_exact_size(vec2(260.0, 120.0), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 4.0, Color32::from_rgb(24, 27, 33));
    let at = |x: f32, y: f32| Pos2::new(rect.left() + x, rect.top() + y);
    let stock_fill = Color32::from_rgb(120, 125, 135);
    let part_fill = Color32::from_rgb(165, 170, 180);
    let leave = Color32::from_rgb(235, 140, 30);
    let path = Stroke::new(1.5, Color32::from_rgb(40, 130, 255));
    let dim = Stroke::new(1.2, Color32::from_rgb(240, 240, 240));
    let font = egui::FontId::proportional(11.0);
    // Maßpfeil mit Beschriftung; `left`: Text links vom Pfeil (sonst rechts).
    let arrow = |a: Pos2, b: Pos2, label: &str, left: bool| {
        p.line_segment([a, b], dim);
        for (tip, from) in [(a, b), (b, a)] {
            let d = (tip - from).normalized() * 6.0;
            let n = vec2(-d.y, d.x) * 0.5;
            p.add(egui::Shape::convex_polygon(vec![tip, tip - d + n, tip - d - n], dim.color, Stroke::NONE));
        }
        if left {
            p.text(Pos2::new(a.x.min(b.x) - 6.0, (a.y + b.y) / 2.0), egui::Align2::RIGHT_CENTER, label, font.clone(), dim.color);
        } else {
            p.text(Pos2::new(a.x.max(b.x) + 6.0, (a.y + b.y) / 2.0), egui::Align2::LEFT_CENTER, label, font.clone(), dim.color);
        }
    };
    // Fräser von der Seite: Schneide orange, Schaft grau.
    let cutter = |x: f32, bottom: f32, w: f32| {
        p.rect_filled(egui::Rect::from_min_max(at(x - w / 2.0, bottom - 22.0), at(x + w / 2.0, bottom)), 1.0, Color32::from_rgb(240, 140, 40));
        p.rect_filled(egui::Rect::from_min_max(at(x - w / 2.0, 4.0), at(x + w / 2.0, bottom - 22.0)), 1.0, Color32::from_rgb(170, 175, 185));
    };
    match pic {
        FieldPic::Stepdown => {
            // Rohteil; zwei Stufen sind schon ausgeräumt, die dritte (orange umrandet) kommt als
            // Nächstes – genau eine Zustellung tiefer.
            p.rect_filled(egui::Rect::from_min_max(at(10.0, 40.0), at(250.0, 112.0)), 0.0, stock_fill);
            p.rect_filled(egui::Rect::from_min_max(at(70.0, 40.0), at(190.0, 70.0)), 0.0, Color32::from_rgb(24, 27, 33));
            for y in [55.0_f32, 70.0] {
                p.line_segment([at(76.0, y - 2.0), at(184.0, y - 2.0)], path);
            }
            p.rect_stroke(egui::Rect::from_min_max(at(70.0, 70.0), at(190.0, 85.0)), 0.0, Stroke::new(1.2, leave), egui::StrokeKind::Inside);
            cutter(110.0, 85.0, 14.0);
            arrow(at(222.0, 70.0), at(222.0, 85.0), "", false);
            p.text(at(240.0, 100.0), egui::Align2::RIGHT_CENTER, "Zustellung", font.clone(), dim.color);
            p.text(at(16.0, 48.0), egui::Align2::LEFT_CENTER, "Rohteil", font.clone(), Color32::from_gray(40));
        }
        FieldPic::Stepover => {
            // Draufsicht: drei Bahnen nebeneinander, Werkzeugkreise.
            for k in 0..4 {
                let y = 24.0 + k as f32 * 20.0;
                p.line_segment([at(20.0, y), at(170.0, y)], path);
            }
            for k in 0..2 {
                let c = at(150.0, 24.0 + k as f32 * 20.0 + 20.0);
                p.circle_stroke(c, 16.0, Stroke::new(1.2, Color32::from_rgb(240, 140, 40)));
            }
            arrow(at(200.0, 44.0), at(200.0, 64.0), "Zustellung", false);
            p.text(at(20.0, 108.0), egui::Align2::LEFT_BOTTOM, "von oben", font.clone(), Color32::GRAY);
        }
        FieldPic::StockRadial => {
            // Wand des Teils, davor die orange Schicht, Werkzeug daneben.
            p.rect_filled(egui::Rect::from_min_max(at(10.0, 20.0), at(110.0, 112.0)), 0.0, part_fill);
            p.rect_filled(egui::Rect::from_min_max(at(110.0, 20.0), at(124.0, 112.0)), 0.0, leave);
            cutter(140.0, 100.0, 30.0);
            arrow(at(110.0, 12.0), at(124.0, 12.0), "Aufmaß", false);
            p.text(at(16.0, 108.0), egui::Align2::LEFT_BOTTOM, "Teil", font.clone(), Color32::from_gray(40));
        }
        FieldPic::StockAxial => {
            // Boden des Teils, darauf die orange Schicht.
            p.rect_filled(egui::Rect::from_min_max(at(10.0, 84.0), at(250.0, 112.0)), 0.0, part_fill);
            p.rect_filled(egui::Rect::from_min_max(at(10.0, 74.0), at(250.0, 84.0)), 0.0, leave);
            cutter(110.0, 74.0, 24.0);
            arrow(at(200.0, 74.0), at(200.0, 84.0), "Aufmaß", false);
            p.text(at(16.0, 108.0), egui::Align2::LEFT_BOTTOM, "Teil", font.clone(), Color32::from_gray(40));
        }
        FieldPic::Height(which) => {
            // Rohteil mit Tasche von der Seite, die fünf Höhen als Linien; die gefragte kräftig.
            p.rect_filled(egui::Rect::from_min_max(at(10.0, 62.0), at(250.0, 112.0)), 0.0, stock_fill);
            p.rect_filled(egui::Rect::from_min_max(at(90.0, 62.0), at(170.0, 92.0)), 0.0, Color32::from_rgb(24, 27, 33));
            let levels = [(14.0_f32, "Sicherheitshöhe"), (34.0, "Rückzugshöhe"), (50.0, "Vorschubhöhe"), (62.0, "Obere Höhe"), (92.0, "Endhöhe")];
            let colors = crate::manufacture_op::HEIGHT_COLORS;
            for (i, (y, name)) in levels.iter().enumerate() {
                let strong = i as u8 == which;
                let c = if strong { colors[i] } else { colors[i].gamma_multiply(0.35) };
                p.line_segment([at(10.0, *y), at(250.0, *y)], Stroke::new(if strong { 2.5 } else { 1.0 }, c));
                if strong {
                    // Schild mit dunklem Grund, damit die Schrift auch auf dem Rohteil lesbar ist.
                    let g = p.layout_no_wrap(name.to_string(), font.clone(), c);
                    let r = egui::Rect::from_min_size(at(172.0, *y - 4.0 - g.size().y), g.size() + vec2(8.0, 2.0));
                    p.rect_filled(r, 2.0, Color32::from_rgba_unmultiplied(24, 27, 33, 230));
                    p.galley(r.min + vec2(4.0, 1.0), g, c);
                }
            }
        }
    }
}

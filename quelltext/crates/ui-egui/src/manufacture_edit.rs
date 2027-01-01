//! Solid JAK 17, Teil 4: „Bahn bearbeiten“ wie Fusion (Manufacturing Extension, Werkzeugweg
//! bearbeiten). Die gerechnete Bahn einer Bearbeitung von Hand ändern: einen Durchgang
//! löschen, den Einstieg eines geschlossenen Durchgangs verschieben, die Richtung umkehren oder
//! die Bahn an einer Kette kürzen. Die Änderungen bleiben bei der Bearbeitung und wirken nach
//! jedem Neuberechnen wieder (der Reihe nach).
//!
//! Im Fenster: Art wählen, dann auf die Bahn klicken (der Durchgang unter der Maus leuchtet
//! orange). Kürzen: Kante am Modell anklicken und „Kette übernehmen“, oder ein Rechteck eintippen.

use serde_json::{Value, json};
use solidcraft_engine::cam;
use solidcraft_engine::cam::edit::PathEdit;

use crate::SolveApp;
use crate::manufacture_panel::WorkFrame;
use crate::ui_kit;

/// Was ein Klick auf die Bahn macht.
pub const MODES: [&str; 5] = ["Durchgang löschen", "Einstieg verschieben", "Richtung umkehren", "Kürzen", "Stück löschen"];

/// Die Bahn mit den Änderungen, wie sie gerade aussieht (Werkstück-Koordinaten).
#[derive(Clone, Debug, Default)]
pub struct Preview {
    /// Die Durchgänge als Linien (zum Anklicken).
    pub passes: Vec<Vec<[f64; 3]>>,
    /// Eilgänge (gestrichelt).
    pub rapids: Vec<[[f64; 3]; 2]>,
    /// Hinweise von Bahn bearbeiten (und der Bearbeitung).
    pub notes: Vec<String>,
    /// Rahmen der Bahn in X/Y (für das Rechteck).
    pub bounds: Option<([f64; 2], [f64; 2])>,
}

/// Der offene Dialog.
#[derive(Clone, Debug, Default)]
pub struct EditDialog {
    /// Die Bearbeitung (Name und Nummer im aktiven Setup).
    pub op: String,
    pub index: usize,
    /// Ebenen sind eigene Durchgänge (2D, 3D-Schruppen).
    pub levels: bool,
    /// Die Änderungen, wie sie nach OK gelten.
    pub edits: Vec<PathEdit>,
    pub mode: usize,
    /// Kürzen: 0 innerhalb behalten, 1 außerhalb.
    pub keep: usize,
    /// Kürzen mit Rechteck: X0, Y0, X1, Y1 (Werkstück).
    pub rect: [String; 4],
    pub preview: Preview,
    /// 22: Stück löschen – der erste Klick (Durchgang, Stelle), der zweite setzt das Ende.
    pub piece_from: Option<(usize, [f64; 3])>,
    /// Die Vorschau muss neu gerechnet werden.
    pub dirty: bool,
    pub error: Option<String>,
}

fn de(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    let s = if s == "-0" { "0" } else { s };
    s.replace('.', ",")
}

impl EditDialog {
    /// Für die Bearbeitung `name` im aktiven Setup (ihre bisherigen Änderungen stehen schon drin).
    pub fn open(app: &SolveApp, name: &str) -> Result<EditDialog, String> {
        let st = app.session.cam.as_ref().ok_or("Bahn bearbeiten: erst ein Setup mit Bearbeitungen anlegen.")?;
        let index = st.program.operations.iter().position(|o| o.name == name).ok_or_else(|| format!("Bahn bearbeiten: „{name}“ gibt es im aktiven Setup nicht."))?;
        let op = &st.program.operations[index];
        if op.kind.without_tool() {
            return Err(format!("Bahn bearbeiten: „{name}“ hat keine eigene Bahn."));
        }
        if !op.enabled {
            return Err(format!("Bahn bearbeiten: „{name}“ ist unterdrückt – erst aktivieren."));
        }
        let levels = !op.kind.is_3d() || matches!(op.kind, cam::OperationKind::Rough3D(_));
        let mut d = EditDialog { op: name.to_string(), index, levels, edits: op.edits.clone(), dirty: true, ..Default::default() };
        d.refresh(app);
        if let Some(e) = d.error.as_ref().filter(|e| crate::manufacture_busy::is_pending(e)) {
            return Err(e.clone());
        }
        if let Some((lo, hi)) = d.preview.bounds {
            d.rect = [de(lo[0]), de(lo[1]), de((lo[0] + hi[0]) / 2.0), de(hi[1])];
        }
        Ok(d)
    }

    /// Die Vorschau mit den Änderungen rechnen (das ganze Setup, wie OK es täte).
    pub fn refresh(&mut self, app: &SolveApp) {
        self.dirty = false;
        let Some(st) = app.session.cam.as_ref() else { return };
        let mut next = (**st).clone();
        let Some(op) = next.program.operations.get_mut(self.index).filter(|o| o.name == self.op) else {
            self.error = Some(format!("„{}“ gibt es nicht mehr.", self.op));
            return;
        };
        op.edits = self.edits.clone();
        match next.compute() {
            Ok(c) => {
                self.error = None;
                let Some(sec) = c.sections.iter().find(|s| s.name == self.op) else {
                    self.preview = Preview { notes: vec!["Die Bearbeitung hat keine Bahn (mehr).".into()], ..Default::default() };
                    return;
                };
                let tp = &sec.toolpath;
                let mut rapids = Vec::new();
                let mut at: Option<[f64; 3]> = None;
                for m in &tp.moves {
                    let to = match *m {
                        cam::Move::Rapid(p) => {
                            if let Some(a) = at {
                                rapids.push([a, p]);
                            }
                            p
                        }
                        cam::Move::Linear { to, .. } | cam::Move::Arc { to, .. } => to,
                        cam::Move::Drill { x, y, retract, .. } => [x, y, retract],
                    };
                    at = Some(to);
                }
                let passes = cam::edit::pass_lines(tp, self.levels);
                let mut lo = [f64::INFINITY; 2];
                let mut hi = [f64::NEG_INFINITY; 2];
                for q in passes.iter().flatten() {
                    lo = [lo[0].min(q[0]), lo[1].min(q[1])];
                    hi = [hi[0].max(q[0]), hi[1].max(q[1])];
                }
                let own = format!("{}:", self.op);
                let notes = c.warnings.iter().filter(|w| w.starts_with(&own)).map(|w| crate::manufacture_panel::de_decimals(w[own.len()..].trim())).collect();
                self.preview = Preview { passes, rapids, notes, bounds: lo[0].is_finite().then_some((lo, hi)) };
            }
            Err(e) => self.error = Some(crate::manufacture_panel::de_decimals(&e)),
        }
    }

    /// Ein Klick auf die Bahn (Bildschirmpunkt `at`): die Änderung der gewählten Art an der
    /// nächsten Stelle der Bahn. Gibt zurück, ob der Klick verbraucht wurde.
    pub fn click(&mut self, frame: WorkFrame, to_screen: &impl Fn([f64; 3]) -> Option<egui::Pos2>, at: egui::Pos2) -> bool {
        if self.mode == 3 {
            // Kürzen: der Klick wählt eine Kante am Modell (normale Auswahl).
            return false;
        }
        let Some((i, q)) = nearest(&self.preview.passes, frame, to_screen, at) else { return false };
        // 22: Stück löschen – zwei Klicks auf denselben Durchgang.
        if self.mode == 4 {
            match self.piece_from {
                Some((j, from)) if j == i => {
                    self.edits.push(PathEdit::DeletePiece { from, to: q });
                    self.piece_from = None;
                    self.dirty = true;
                }
                _ => self.piece_from = Some((i, q)),
            }
            return true;
        }
        self.edits.push(match self.mode {
            0 => PathEdit::DeletePass { at: q },
            1 => PathEdit::MoveEntry { at: q },
            _ => PathEdit::Reverse { at: q },
        });
        self.dirty = true;
        true
    }

    fn rect_shape(&self) -> Result<cam::Shape, String> {
        let mut v = [0.0; 4];
        for (k, (s, name)) in self.rect.iter().zip(["X0", "Y0", "X1", "Y1"]).enumerate() {
            v[k] = ui_kit::parse_number(s.trim()).ok_or_else(|| format!("Rechteck {name}: „{}“ ist keine Zahl", s.trim()))?;
        }
        let (lo, hi) = ([v[0].min(v[2]), v[1].min(v[3])], [v[0].max(v[2]), v[1].max(v[3])]);
        if hi[0] - lo[0] < 0.01 || hi[1] - lo[1] < 0.01 {
            return Err("Rechteck: X0/X1 und Y0/Y1 müssen sich unterscheiden".into());
        }
        Ok(cam::Shape::Rect { min: lo, max: hi, corner_radius: 0.0 })
    }

    /// Die Werte für `cam.path_edit`.
    pub fn params(&self) -> Value {
        json!({ "index": self.index, "edits": self.edits.iter().map(edit_json).collect::<Vec<_>>() })
    }
}

/// Eine Änderung so, wie `cam.path_edit` sie liest.
pub fn edit_json(e: &PathEdit) -> Value {
    match e {
        PathEdit::DeletePass { at } => json!({"kind": "delete", "at": at}),
        PathEdit::MoveEntry { at } => json!({"kind": "entry", "at": at}),
        PathEdit::Reverse { at } => json!({"kind": "reverse", "at": at}),
        PathEdit::Trim { shape, keep_inside } => json!({"kind": "trim", "shape": crate::manufacture_op::shape_json(shape), "keep": if *keep_inside { "inside" } else { "outside" }}),
        PathEdit::DeletePiece { from, to } => json!({"kind": "piece", "from": from, "to": to}),
    }
}

/// Der Durchgang unter dem Bildschirmpunkt `at` (höchstens 12 Pixel weg) und die Stelle darauf
/// (Werkstück).
fn nearest(passes: &[Vec<[f64; 3]>], frame: WorkFrame, to_screen: &impl Fn([f64; 3]) -> Option<egui::Pos2>, at: egui::Pos2) -> Option<(usize, [f64; 3])> {
    let mut best: Option<(f32, usize, [f64; 3])> = None;
    for (i, line) in passes.iter().enumerate() {
        let pts: Vec<Option<egui::Pos2>> = line.iter().map(|q| to_screen(frame.world(*q))).collect();
        let mut try_seg = |a: egui::Pos2, b: egui::Pos2, qa: [f64; 3], qb: [f64; 3]| {
            let d = b - a;
            let l2 = d.length_sq();
            let t = if l2 > 1e-6 { ((at - a).dot(d) / l2).clamp(0.0, 1.0) } else { 0.0 };
            let dist = (a + d * t - at).length();
            if dist <= 12.0 && best.is_none_or(|(b, _, _)| dist < b) {
                let t = f64::from(t);
                best = Some((dist, i, [qa[0] + (qb[0] - qa[0]) * t, qa[1] + (qb[1] - qa[1]) * t, qa[2] + (qb[2] - qa[2]) * t]));
            }
        };
        if line.len() == 1 {
            if let Some(a) = pts[0] {
                try_seg(a, a, line[0], line[0]);
            }
            continue;
        }
        for k in 0..line.len() - 1 {
            if let (Some(a), Some(b)) = (pts[k], pts[k + 1]) {
                try_seg(a, b, line[k], line[k + 1]);
            }
        }
    }
    best.map(|(_, i, q)| (i, q))
}

/// Die Vorschau zeichnen: Durchgänge blau (unter der Maus orange, dick), Eilgänge gelb
/// gestrichelt, Anfang jedes Durchgangs als kleiner Punkt.
pub fn paint(d: &EditDialog, frame: WorkFrame, painter: &egui::Painter, to_screen: &impl Fn([f64; 3]) -> Option<egui::Pos2>) {
    let hover_at = painter.ctx().pointer_hover_pos();
    let hover = if d.mode == 3 { None } else { hover_at.and_then(|p| nearest(&d.preview.passes, frame, to_screen, p)).map(|(i, _)| i) };
    let cut = egui::Stroke::new(1.8, egui::Color32::from_rgb(40, 130, 255));
    let hot = egui::Stroke::new(3.2, egui::Color32::from_rgb(255, 150, 40));
    let rapid = egui::Stroke::new(1.0, egui::Color32::from_rgb(235, 200, 40));
    for [a, b] in &d.preview.rapids {
        if let (Some(p), Some(q)) = (to_screen(frame.world(*a)), to_screen(frame.world(*b))) {
            painter.extend(egui::Shape::dashed_line(&[p, q], rapid, 4.0, 3.0));
        }
    }
    // 22: Stück löschen – nach dem ersten Klick nur noch dieser Durchgang hervorgehoben.
    let hover = match d.piece_from {
        Some((j, _)) if d.mode == 4 => Some(j),
        _ => hover,
    };
    for (i, line) in d.preview.passes.iter().enumerate() {
        let pts: Vec<egui::Pos2> = line.iter().filter_map(|q| to_screen(frame.world(*q))).collect();
        let st = if hover == Some(i) { hot } else { cut };
        if let Some(first) = pts.first() {
            painter.circle_filled(*first, 3.0, st.color);
        }
        if pts.len() > 1 {
            painter.add(egui::Shape::line(pts, st));
        }
    }
    if let Some((_, q)) = d.piece_from.filter(|_| d.mode == 4)
        && let Some(p) = to_screen(frame.world(q))
    {
        painter.circle_filled(p, 5.0, egui::Color32::from_rgb(220, 80, 200));
    }
    // Kürzen mit Rechteck: der Rahmen auf Höhe der Bahn-Oberkante.
    if d.mode == 3
        && let Ok(cam::Shape::Rect { min, max, .. }) = d.rect_shape()
    {
        let z = d.preview.passes.iter().flatten().map(|q| q[2]).fold(f64::NEG_INFINITY, f64::max);
        let z = if z.is_finite() { z } else { 0.0 };
        let c = [[min[0], min[1]], [max[0], min[1]], [max[0], max[1]], [min[0], max[1]], [min[0], min[1]]];
        let pts: Vec<egui::Pos2> = c.iter().filter_map(|p| to_screen(frame.world([p[0], p[1], z]))).collect();
        if pts.len() == 5 {
            painter.add(egui::Shape::line(pts, egui::Stroke::new(1.5, egui::Color32::from_rgb(220, 80, 200))));
        }
    }
}

/// Was der Dialog will.
pub enum Edit {
    Nothing,
    Close,
    /// OK: `cam.path_edit` mit diesen Werten.
    Ok(Value),
    /// Kürzen an der am Modell gewählten Kante (die Kette dazu sucht das Panel).
    TrimAtEdge(bool),
}

/// Zeigt den Dialog. `screen_top`: Oberkante des Ansichtsbereichs.
pub fn show(ctx: &egui::Context, d: &mut EditDialog, edge_picked: bool, screen_top: f32) -> Edit {
    let top = screen_top.max(150.0) + 10.0;
    let title = format!("BAHN BEARBEITEN : {}", d.op);
    let mut out = Edit::Nothing;
    let (closed, action) = ui_kit::Window::new(egui::Id::unique("solidjak_path_edit_17"), "cam_contour", &title)
        .cards(1.75)
        .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-12.0, top))
        .max_body_height(crate::manufacture_panel::room_below(ctx, top))
        .fields()
        .actions("OK", "Abbrechen", None)
        .show(ctx, true, |ui| {
            if let Some(e) = &d.error {
                ui_kit::text(ui, e, ui_kit::Text::Error("cam_path_edit_error"));
            }
            ui_kit::section(ui, "cam_path_edit_mode", "Werkzeug", true, |ui| {
                ui_kit::choice_row(ui, "Klick auf die Bahn", "cam_path_edit_mode_choice", &mut d.mode, &MODES);
                let hint = match d.mode {
                    0 => "Durchgang anklicken (leuchtet orange): er fällt weg. Ein Durchgang ist ein Stück Bahn zwischen zwei Eilgängen, bei 2D auch jede Ebene; bei Bohren ein Loch.",
                    1 => "Geschlossenen Durchgang an der Stelle anklicken, wo er beginnen soll. Seine Rampe wandert mit (gleich lang, gleich tief).",
                    2 => "Durchgang anklicken: er läuft andersherum (Gleichlauf ↔ Gegenlauf). Bei einem Umlauf mit Rampe wird die Rampe andersherum neu gelegt.",
                    3 => "Nur innerhalb oder außerhalb einer geschlossenen Kette bleibt die Bahn. Kante am Modell anklicken und „Kette übernehmen“, oder ein Rechteck eintippen.",
                    _ => {
                        if d.piece_from.is_some() {
                            "Jetzt das Ende des Stücks auf demselben Durchgang anklicken (der lila Punkt ist der Anfang)."
                        } else {
                            "Anfang des Stücks auf einem Durchgang anklicken, dann das Ende: das Stück dazwischen fällt weg, dahinter geht es von oben wieder hinein."
                        }
                    }
                };
                if d.mode != 4 {
                    d.piece_from = None;
                }
                ui_kit::text(ui, hint, ui_kit::Text::Hint("cam_path_edit_hint"));
                if d.mode == 3 {
                    ui_kit::choice_row(ui, "Behalten", "cam_path_edit_keep", &mut d.keep, &["innerhalb", "außerhalb"]);
                    ui.horizontal(|ui| {
                        if ui.add_enabled(edge_picked, egui::Button::new("Kette übernehmen")).on_hover_text("Die Kette der am Modell angeklickten Kante").clicked() {
                            out = Edit::TrimAtEdge(d.keep == 0);
                        }
                        if !edge_picked {
                            ui.weak("erst eine Kante anklicken");
                        }
                    });
                    for (k, name) in ["X0", "Y0", "X1", "Y1"].iter().enumerate() {
                        ui_kit::row(ui, name, |ui| {
                            ui.add(egui::TextEdit::singleline(&mut d.rect[k]).desired_width(80.0));
                            ui.weak("mm");
                        });
                    }
                    if ui.button("Rechteck übernehmen").clicked() {
                        match d.rect_shape() {
                            Ok(shape) => {
                                d.edits.push(PathEdit::Trim { shape, keep_inside: d.keep == 0 });
                                d.dirty = true;
                            }
                            Err(e) => d.error = Some(e),
                        }
                    }
                }
            });
            ui_kit::section(ui, "cam_path_edit_list", &format!("Änderungen ({})", d.edits.len()), true, |ui| {
                if d.edits.is_empty() {
                    ui.weak("Noch keine – auf die Bahn klicken.");
                }
                let mut remove = None;
                for (i, e) in d.edits.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if ui.small_button("×").on_hover_text("Diese Änderung weg").clicked() {
                            remove = Some(i);
                        }
                        ui.label(format!("{}. {}", i + 1, crate::manufacture_panel::de_decimals(&e.label())));
                    });
                }
                if let Some(i) = remove {
                    d.edits.remove(i);
                    d.dirty = true;
                }
                if !d.edits.is_empty() && ui.button("Alle entfernen").clicked() {
                    d.edits.clear();
                    d.dirty = true;
                }
            });
            if !d.preview.notes.is_empty() {
                ui_kit::section(ui, "cam_path_edit_notes", "Hinweise", true, |ui| {
                    for n in &d.preview.notes {
                        ui_kit::text(ui, &format!("• {n}"), ui_kit::Text::Hint("cam_path_edit_note"));
                    }
                });
            }
        });
    if closed || matches!(action, ui_kit::Action::Cancel) {
        return Edit::Close;
    }
    if matches!(action, ui_kit::Action::Ok) {
        return Edit::Ok(d.params());
    }
    out
}

/// Die Kette der am Modell gewählten Kante, in Werkstück-Koordinaten.
pub fn chain_from_selection(app: &SolveApp) -> Result<cam::Shape, String> {
    let (body, index) = app
        .session
        .selection
        .iter()
        .find_map(|s| match s {
            solidcraft_engine::Sel::Edge { body, index, .. } => Some((body.clone(), *index)),
            _ => None,
        })
        .ok_or("Erst eine Kante am Modell anklicken.")?;
    let origin = crate::manufacture_panel::work_origin(app);
    let st = app.session.world_state().map_err(|e| e.to_string())?;
    let mesh = st.body(&body).ok_or("Körper nicht gefunden")?.mesh();
    let edges: Vec<Vec<[f64; 3]>> = mesh.edges.iter().map(|e| e.iter().map(|p| [p.x, p.y, p.z]).collect()).collect();
    Ok(cam::pick::contour_from_edge(&edges, index, origin)?.shape)
}

/// Ob am Modell eine Kante gewählt ist.
pub fn edge_picked(app: &SolveApp) -> bool {
    app.session.selection.iter().any(|s| matches!(s, solidcraft_engine::Sel::Edge { .. }))
}

//! 27 (JAK): „Eigenen Schraubstock einrichten“, Schritt für Schritt.
//!
//! Zwei Wege: Maße eintragen, oder an einem 3D-Modell (STEP vom Hersteller oder selbst
//! gezeichnet) feste Backe, Auflage und lose Backe anklicken. Zu jedem Schritt gibt es ein Bild
//! und einen Satz; eine falsche Fläche wird mit Begründung abgelehnt. Zum Schluss fährt der
//! Schraubstock zur Probe auf und zu. Gespeichert wird er in der Bibliothek dieses Rechners.
//!
//! Der Kern steckt in [`cam::vise_setup`] und [`solidcraft_engine::cmd::vises`].

use std::sync::Arc;

use egui::{Color32, Pos2, Rect, Stroke, pos2, vec2};
use solidcraft_engine::cam;
use solidcraft_engine::cam::vise_setup::{Frame, Measures, Picks, Step};
use solidcraft_engine::cmd::vises::{self, Model};
use solidcraft_engine::geom::Aabb3;
use cad_values::Vec3;

use crate::SolveApp;
use crate::gpu::{GpuScene, InstanceLook, InstancedMesh, SharedTris};
use crate::ui_kit;

const BLUE: [u8; 3] = [40, 130, 255];
const GREEN: [u8; 3] = [60, 175, 90];
const ORANGE: [u8; 3] = [240, 140, 30];
const HOVER: [u8; 3] = [250, 215, 90];
/// So lange dauert ein Auf und Zu zur Probe, s.
const TRIAL_SECONDS: f64 = 4.0;
/// Bis zu so vielen Dreiecken leuchtet die Fläche unter dem Mauszeiger auf.
const HOVER_TRIS: usize = 400_000;

type Halves = (Arc<SharedTris>, Arc<SharedTris>);
type Reading = std::thread::JoinHandle<Result<Model, String>>;

/// Das Lesen einer Datei im Hintergrund; eine Kopie des Fensters liest nichts.
#[derive(Default)]
struct Load(Option<Reading>);

impl Clone for Load {
    fn clone(&self) -> Self {
        Load(None)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Choose,
    Measures,
    Bodies,
    Click,
}

/// Die Maße, in der Reihenfolge der Buchstaben im Bild.
const LETTERS: [(&str, &str, &str); 8] = [
    ("A", "Backenbreite", "100"),
    ("B", "Höhe der Backen", "40"),
    ("C", "Größte Öffnung", "100"),
    ("D", "Auflage über dem Tisch", "50"),
    ("E", "Dicke der festen Backe", "30"),
    ("F", "Dicke der losen Backe", "30"),
    ("G", "Ganze Länge", "300"),
    ("H", "Ganze Breite", "110"),
];

/// Das offene Fenster.
#[derive(Clone, Default)]
pub struct Wizard {
    page: Page,
    name: String,
    measures: [String; 8],
    max_open: String,
    /// Körper der Konstruktion und ob sie zum Schraubstock gehören.
    bodies: Vec<(String, bool)>,
    job: Load,
    model: Option<Model>,
    picks: Picks,
    /// Der letzte Schritt: größte Öffnung und Name.
    last: bool,
    error: Option<String>,
    /// Fläche unter dem Mauszeiger.
    hover: Option<u32>,
    /// So weit stehen die Backen zur Probe offen; `running`: Probe läuft seit so vielen Sekunden.
    open: f64,
    running: Option<f64>,
    halves: Option<Halves>,
    /// Woraus `halves` und die Szene gemacht sind.
    halves_key: String,
    scene_key: String,
    camera: Option<solidcraft_viewport::Camera>,
}

impl std::fmt::Debug for Wizard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Schraubstock einrichten ({:?}, {:?})", self.page, self.picks)
    }
}

fn number(s: &str) -> Option<f64> {
    ui_kit::parse_number(s.trim().trim_end_matches("mm").trim()).filter(|x| x.is_finite())
}

impl Wizard {
    pub fn new(app: &SolveApp) -> Wizard {
        let used = app.session.cam.as_ref().and_then(|c| c.program.setup.model_body.clone());
        let bodies = app.session.world_state().map(|w| w.bodies.iter().map(|b| (b.name.clone(), Some(&b.name) != used.as_ref())).collect()).unwrap_or_default();
        Wizard { bodies, measures: LETTERS.map(|l| l.2.to_string()), open: 40.0, camera: Some(app.cam), ..Wizard::default() }
    }

    fn typed(&self) -> Result<Measures, String> {
        let n = |k: usize| number(&self.measures[k]).ok_or_else(|| format!("{} ({}): „{}“ – Zahl in mm", LETTERS[k].1, LETTERS[k].0, self.measures[k].trim()));
        Ok(Measures { jaw_width: n(0)?, jaw_height: n(1)?, max_open: n(2)?, floor: n(3)?, fixed_jaw: n(4)?, loose_jaw: n(5)?, length: n(6)?, width: n(7)? })
    }

    /// Der eingetippte Schraubstock, solange er noch keinen Namen hat.
    fn draft(&self) -> Result<cam::fixture::Vise, String> {
        self.typed()?.vise("entwurf", "Entwurf")
    }

    fn take_model(&mut self, model: Result<Model, String>) {
        match model {
            Ok(m) => {
                self.model = Some(m);
                self.picks = Picks::default();
                self.page = Page::Click;
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
        self.scene_key.clear();
    }

    /// Eine STEP-Datei ist gewählt: im Hintergrund lesen.
    fn read(&mut self, path: String) {
        self.error = None;
        if self.name.trim().is_empty() {
            self.name = std::path::Path::new(&path).file_stem().map(|s| s.to_string_lossy().replace('_', " ")).unwrap_or_default();
        }
        // Große Dateien brauchen beim Lesen viel Stapelspeicher.
        match std::thread::Builder::new().name("schraubstock".into()).stack_size(64 << 20).spawn(move || Model::from_file(&path)) {
            Ok(job) => self.job = Load(Some(job)),
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    /// Größte Öffnung wie eingetragen, sonst wie gezeichnet.
    fn widest(&self) -> f64 {
        match self.page {
            Page::Measures => self.typed().map_or(0.0, |m| m.max_open),
            _ => number(&self.max_open).or_else(|| self.model.as_ref().and_then(|m| self.picks.drawn_open(&m.shape))).unwrap_or(0.0),
        }
    }

    /// Klick auf eine Fläche. Was schon angeklickt ist, bleibt bei einem Fehler, wie es war.
    fn click(&mut self, face: u32) {
        let Some(m) = self.model.as_ref().filter(|_| !self.last) else { return };
        let before = self.picks.step();
        self.error = self.picks.click(&m.shape, face).err();
        if before != Step::Opening && self.picks.step() == Step::Opening {
            // Alle Flächen da: gleich zeigen, wie er sich bewegt.
            self.open = self.picks.drawn_open(&m.shape).unwrap_or(0.0);
            self.max_open = crate::manufacture_panel::num_text((self.open * 10.0).round() / 10.0);
            self.running = Some(0.0);
        }
    }

    fn back(&mut self) {
        self.error = None;
        self.running = None;
        match self.page {
            _ if self.last => self.last = false,
            Page::Click if self.picks != Picks::default() => self.picks.back(),
            _ => {
                self.page = Page::Choose;
                self.model = None;
            }
        }
        self.scene_key.clear();
    }

    /// „Speichern“: der Schlüssel des neuen Schraubstocks.
    fn save(&mut self) -> Option<String> {
        let made = match (self.page, &self.model) {
            (Page::Measures, _) => self.typed().and_then(|m| vises::add_measured(&self.name, &m)),
            (_, Some(m)) => number(&self.max_open)
                .ok_or_else(|| format!("Größte Öffnung: „{}“ – Zahl in mm", self.max_open.trim()))
                .and_then(|open| vises::add_picked(&self.name, m, &self.picks, open)),
            _ => Err("Noch kein Schraubstock da.".into()),
        };
        match made {
            Ok(v) => Some(v.key),
            Err(e) => {
                self.error = Some(e);
                None
            }
        }
    }

    // ---------- 3D ----------

    /// Der Schraubstock-Bezug in der Ansicht.
    fn frame(&self) -> Option<Frame> {
        match self.page {
            Page::Measures => Some(Frame { x: [1.0, 0.0, 0.0], y: [0.0, 1.0, 0.0], z: [0.0, 0.0, 1.0], origin: [0.0; 3] }),
            _ => self.picks.frame(&self.model.as_ref()?.shape),
        }
    }

    /// Fester und beweglicher Teil als Dreiecke, im Bezug der Ansicht.
    fn refresh_halves(&mut self) {
        let key = match self.page {
            Page::Measures => format!("{:?}", self.measures),
            Page::Click => format!("{:?}", self.picks),
            _ => String::new(),
        };
        if key == self.halves_key {
            return;
        }
        self.halves = match (self.page, &self.model) {
            (Page::Measures, _) => self.draft().ok().and_then(|v| solidcraft_engine::cmd::manufacture::vise_meshes(&v).ok()).map(|m| (Arc::new(SharedTris::new(&m.fixed)), Arc::new(SharedTris::new(&m.loose)))),
            (Page::Click, Some(m)) => {
                let moves = if self.picks.step() == Step::Opening { self.picks.moves(&m.shape) } else { vec![false; m.shape.tris.len()] };
                let half = |want: bool| {
                    let mut out = solidcraft_engine::geom::Mesh { positions: m.mesh.positions.clone(), normals: m.mesh.normals.clone(), ..Default::default() };
                    out.triangles = m.mesh.triangles.iter().zip(&moves).filter(|(_, k)| **k == want).map(|(t, _)| *t).collect();
                    out.tri_face = vec![0; out.triangles.len()];
                    Arc::new(SharedTris::new(&out))
                };
                Some((half(false), half(true)))
            }
            _ => None,
        };
        self.halves_key = key;
    }

    /// Wie weit die lose Hälfte gegenüber der Zeichnung verschoben ist.
    fn moved(&self) -> f64 {
        match (self.page, &self.model) {
            (Page::Measures, _) => self.open,
            (_, Some(m)) if self.picks.step() == Step::Opening => self.open - self.picks.drawn_open(&m.shape).unwrap_or(self.open),
            _ => 0.0,
        }
    }

    fn scene(&self) -> GpuScene {
        let mut sc = GpuScene::default();
        let Some((still, moving)) = &self.halves else { return sc };
        let x = self.frame().map_or([0.0; 3], |f| f.x);
        let d = self.moved();
        for (k, (tris, by, rgb)) in [(still, 0.0, [104u8, 112, 126]), (moving, d, [142, 152, 170])].into_iter().enumerate() {
            let color = sc.color([rgb[0], rgb[1], rgb[2], 255]);
            let mut inst = InstancedMesh { key: 0x5649_5345_0200 + k as u64, tris: tris.clone(), instances: Vec::new(), look: InstanceLook::Opaque, levels: Vec::new(), closed: false, edges: None };
            let at = |i: usize| (x[i] * by) as f32;
            inst.place([[1.0, 0.0, 0.0, at(0)], [0.0, 1.0, 0.0, at(1)], [0.0, 0.0, 1.0, at(2)]], color);
            sc.instanced.push(inst);
        }
        // Angeklickte Flächen farbig, die unter dem Mauszeiger gelb.
        if let (Page::Click, Some(m)) = (self.page, &self.model) {
            let p = &self.picks;
            for (face, rgb, by) in [(self.hover, HOVER, 0.0), (p.fixed, BLUE, 0.0), (p.floor, GREEN, 0.0), (p.loose, ORANGE, d)] {
                let Some(face) = face else { continue };
                let by = if Some(face) == self.hover && rgb == HOVER && self.face_moves(face) { d } else { by };
                let color = sc.color([rgb[0], rgb[1], rgb[2], 255]);
                for (t, _) in m.shape.tris.iter().zip(&m.shape.face).filter(|(_, f)| **f == face) {
                    let (u, v) = ([0, 1, 2].map(|k| t[1][k] - t[0][k]), [0, 1, 2].map(|k| t[2][k] - t[0][k]));
                    let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
                    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-12);
                    let n = n.map(|a| a / l);
                    for q in t {
                        sc.tri([0, 1, 2].map(|k| (q[k] + n[k] * 0.05 + x[k] * by) as f32), n.map(|a| a as f32), color);
                    }
                }
            }
        }
        // Zur Probe: ein Klotz, so breit wie die Backen offen stehen.
        if let (Some(f), Some((w, h))) = (self.frame(), self.jaws())
            && self.open > 1.0
            && (self.page == Page::Measures || self.picks.step() == Step::Opening)
        {
            let color = sc.color([120, 200, 90, 110]);
            let tris = crate::manufacture_sim::box_tris([0.02, -w * 0.35, 0.02], [self.open - 0.02, w * 0.35, h * 1.15]);
            let mut inst = InstancedMesh { key: 0x5649_5345_0210, tris, instances: Vec::new(), look: InstanceLook::Faded, levels: Vec::new(), closed: true, edges: None };
            inst.place([0, 1, 2].map(|i| [f.x[i] as f32, f.y[i] as f32, f.z[i] as f32, f.origin[i] as f32]), color);
            sc.instanced.push(inst);
        }
        sc
    }

    fn face_moves(&self, face: u32) -> bool {
        self.picks.step() == Step::Opening && self.model.as_ref().and_then(|m| m.shape.body.get(face as usize)).is_some_and(|b| self.picks.moving.contains(b))
    }

    /// Backenbreite und -höhe.
    fn jaws(&self) -> Option<(f64, f64)> {
        match self.page {
            Page::Measures => self.draft().ok().map(|v| (v.jaw_width, v.jaw_height)),
            _ => {
                let (m, f) = (self.model.as_ref()?, self.frame()?);
                let jaw = self.picks.fixed?;
                let q = m.shape.tris.iter().zip(&m.shape.face).filter(|(_, g)| **g == jaw).flat_map(|(t, _)| *t).map(|p| f.local(p));
                Some(q.fold((0.0f64, 0.0f64), |(w, h), p| (w.max(2.0 * p[1].abs()), h.max(p[2]))))
            }
        }
    }

    fn bounds(&self) -> Option<Aabb3> {
        let mut b = Aabb3::EMPTY;
        let mut add = |p: [f64; 3]| {
            b.min = Vec3::new(b.min.x.min(p[0]), b.min.y.min(p[1]), b.min.z.min(p[2]));
            b.max = Vec3::new(b.max.x.max(p[0]), b.max.y.max(p[1]), b.max.z.max(p[2]));
        };
        match (self.page, &self.model) {
            (Page::Measures, _) => {
                let v = self.draft().ok()?;
                add(v.min);
                add([v.max[0].max(v.max_open + v.loose_jaw), v.max[1], v.max[2]]);
            }
            (Page::Click, Some(m)) => m.shape.tris.iter().flatten().for_each(|p| add(*p)),
            _ => return None,
        }
        Some(b)
    }

    /// Schraubstock statt des Modells zeigen, bei Änderungen neu.
    fn show_scene(&mut self, app: &mut SolveApp) {
        self.refresh_halves();
        let key = format!("{:?}|{}|{:?}|{:.2}", self.page, self.halves_key, self.hover, self.open);
        if key == self.scene_key && app.preview.showing_external() {
            return;
        }
        let first = self.scene_key.is_empty();
        self.scene_key = key;
        match self.bounds() {
            Some(b) => {
                let all = app.session.world_state().map(|w| w.bodies.iter().map(|b| b.name.clone()).collect()).unwrap_or_default();
                app.preview.show_external(self.scene(), all, b);
                if first {
                    app.fit_bounds(b);
                }
            }
            None => app.preview.release_external(),
        }
    }

    /// Fenster zu: Modell und Kamera wie vorher.
    pub fn leave(&mut self, app: &mut SolveApp) {
        app.preview.release_external();
        if let Some(c) = self.camera.take() {
            app.cancel_view_animation();
            app.cam = c;
        }
    }
}

/// Der Strahl unter `at`, weit genug vor allem beginnend.
pub(crate) fn ray(proj: &crate::viewport::Proj, at: Pos2) -> ([f64; 3], [f64; 3]) {
    let (o, d) = proj.ray(at);
    let o = if proj.cam.fov > 0.0 { o } else { o - d * 1.0e5 };
    ([o.x, o.y, o.z], [d.x, d.y, d.z])
}

fn face_at(w: &Wizard, proj: &crate::viewport::Proj, at: Pos2) -> Option<u32> {
    let m = w.model.as_ref().filter(|_| w.page == Page::Click)?;
    let (o, d) = ray(proj, at);
    let hit = m.shape.hit(o, d);
    // Was sich zur Probe bewegt hat, steht woanders als gezeichnet.
    let by = w.moved();
    if by.abs() < 0.01 {
        return hit.map(|h| h.0);
    }
    let x = w.frame()?.x;
    let moved = m.shape.hit([0, 1, 2].map(|k| o[k] - x[k] * by), d).filter(|h| w.face_moves(h.0));
    match (hit.filter(|h| !w.face_moves(h.0)), moved) {
        (Some(a), Some(b)) => Some(if a.1 <= b.1 { a.0 } else { b.0 }),
        (a, b) => a.or(b).map(|h| h.0),
    }
}

/// Klick im 3D-Fenster, solange das Fenster offen ist: nur auf den Schraubstock.
pub(crate) fn viewport_click(app: &mut SolveApp, proj: &crate::viewport::Proj, at: Pos2) -> bool {
    let Some(w) = app.manufacture.as_mut().and_then(|p| p.vise_wizard.as_mut()) else { return false };
    if let Some(face) = face_at(w, proj, at) {
        w.click(face);
    }
    true
}

/// Beschriftung im 3D-Fenster.
pub(crate) fn paint(w: &Wizard, painter: &egui::Painter, to_screen: &impl Fn([f64; 3]) -> Option<Pos2>) {
    let Some(m) = w.model.as_ref().filter(|_| w.page == Page::Click) else { return };
    let x = w.frame().map_or([0.0; 3], |f| f.x);
    for (face, text, rgb, by) in [(w.picks.fixed, "Feste Backe", BLUE, 0.0), (w.picks.floor, "Auflage", GREEN, 0.0), (w.picks.loose, "Lose Backe", ORANGE, w.moved())] {
        let Some(face) = face else { continue };
        let (mut sum, mut n) = ([0.0; 3], 0.0);
        for p in m.shape.tris.iter().zip(&m.shape.face).filter(|(_, f)| **f == face).flat_map(|(t, _)| *t) {
            (0..3).for_each(|k| sum[k] += p[k]);
            n += 1.0;
        }
        let Some(at) = to_screen([0, 1, 2].map(|k| sum[k] / f64::max(n, 1.0) + x[k] * by)) else { continue };
        let galley = painter.layout_no_wrap(text.to_string(), egui::FontId::proportional(13.0), Color32::WHITE);
        let r = Rect::from_center_size(at, galley.size() + vec2(12.0, 6.0));
        painter.rect_filled(r, 4.0, Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
        painter.galley(r.min + vec2(6.0, 3.0), galley, Color32::WHITE);
    }
}

/// Was das Fenster will.
#[derive(Debug, PartialEq)]
pub enum Done {
    Nothing,
    Close,
    /// Gespeichert, mit seinem Schlüssel.
    Saved(String),
}

pub fn show(ctx: &egui::Context, app: &mut SolveApp, w: &mut Wizard) -> Done {
    if w.job.0.as_ref().is_some_and(Reading::is_finished)
        && let Some(j) = w.job.0.take()
    {
        w.take_model(j.join().unwrap_or_else(|_| Err("Die Datei ließ sich nicht lesen.".into())));
    }
    if w.job.0.is_some() {
        ctx.request_repaint_after(std::time::Duration::from_millis(150));
    }
    // Probe: ganz auf, ganz zu, zurück.
    if let Some(t) = w.running.as_mut() {
        *t += ctx.input(|i| f64::from(i.stable_dt)).min(0.1);
        let k = *t / TRIAL_SECONDS;
        if k >= 1.0 {
            w.running = None;
        }
        let start = w.model.as_ref().and_then(|m| w.picks.drawn_open(&m.shape)).unwrap_or(40.0).min(w.widest());
        let most = w.widest();
        let ease = |a: f64, b: f64, k: f64| a + (b - a) * solidcraft_viewport::ease_in_out(k.clamp(0.0, 1.0));
        w.open = if k < 0.25 { ease(start, most, k * 4.0) } else if k < 0.75 { ease(most, 0.0, (k - 0.25) * 2.0) } else { ease(0.0, start, (k - 0.75) * 4.0) };
        ctx.request_repaint();
    }
    // Fläche unter dem Mauszeiger.
    let over = ctx.pointer_hover_pos().filter(|p| {
        app.viewport.rect.is_some_and(|r| r.contains(*p)) && ctx.layer_id_at(*p).is_none_or(|l| l.order == egui::Order::Background) && !ctx.input(|i| i.pointer.any_down())
    });
    let small = w.model.as_ref().is_some_and(|m| m.shape.tris.len() <= HOVER_TRIS);
    let proj = crate::viewport::display_proj(app);
    w.hover = over.filter(|_| small && !w.last && w.running.is_none()).and_then(|p| face_at(w, &proj, p));
    w.show_scene(app);

    let screen = crate::manufacture_panel::screen(app, ctx);
    let saving = w.page == Page::Measures || w.last;
    let next = w.page == Page::Click && w.picks.step() == Step::Opening;
    let label = if saving { "Speichern" } else { "Weiter" };
    let ready = saving || next || (w.page == Page::Bodies && w.bodies.iter().any(|b| b.1));
    let top = screen.top().max(150.0) + 2.0;
    let mut wish = None;
    let (closed, action) = ui_kit::Window::new(egui::Id::unique("solidjak_vise_wizard"), "cam_fixture_library", "EIGENEN SCHRAUBSTOCK EINRICHTEN")
        .cards(1.9)
        .anchor(egui::Align2::RIGHT_TOP, vec2(-(ctx.content_rect().right() - screen.right()).max(0.0) - 2.0, top))
        .max_body_height(crate::manufacture_panel::room_below(ctx, top))
        .fields()
        .actions(label, "Abbrechen", None)
        .show(ctx, ready, |ui| {
            match w.page {
                Page::Choose => choose(ui, w, &mut wish),
                Page::Measures => measures(ui, w),
                Page::Bodies => bodies(ui, w),
                Page::Click => click_page(ui, w),
            }
            if let Some(e) = &w.error {
                ui.add_space(4.0);
                ui_kit::text(ui, e, ui_kit::Text::Error("cam_vise_error"));
            }
            if w.page != Page::Choose && ui.button("‹ Zurück").clicked() {
                w.back();
            }
        });
    match wish {
        Some(Wish::File) => app.pick_file("STEP", &["step", "stp"], |app, path| {
            if let (Some(path), Some(w)) = (path, app.manufacture.as_mut().and_then(|p| p.vise_wizard.as_mut())) {
                w.read(path);
            }
        }),
        Some(Wish::Page(p)) => {
            w.page = p;
            w.error = None;
            w.scene_key.clear();
        }
        None => {}
    }
    match action {
        ui_kit::Action::Ok if saving => match w.save() {
            Some(key) => return Done::Saved(key),
            None => return Done::Nothing,
        },
        ui_kit::Action::Ok if next => {
            w.last = true;
            w.running = None;
            w.error = None;
        }
        ui_kit::Action::Ok if w.page == Page::Bodies => {
            let names: Vec<String> = w.bodies.iter().filter(|b| b.1).map(|b| b.0.clone()).collect();
            w.take_model(Model::from_design(&app.session, &names));
        }
        ui_kit::Action::Cancel => return Done::Close,
        _ if closed => return Done::Close,
        _ => {}
    }
    Done::Nothing
}

enum Wish {
    File,
    Page(Page),
}

/// Text über mehrere Zeilen: im Fenster schneidet `ui.label` sonst nach einer Zeile ab.
fn say(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(text).wrap());
}

/// Wie [`say`], in Grau.
fn aside(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(egui::RichText::new(text).weak()).wrap());
}

fn choose(ui: &mut egui::Ui, w: &Wizard, wish: &mut Option<Wish>) {
    say(ui, "Du richtest ihn einmal ein. Danach steht er bei „Spannmittel“ in der Auswahl, für jede Konstruktion.");
    ui.add_space(6.0);
    if w.job.0.is_some() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Datei wird gelesen …");
        });
        return;
    }
    let mut way = |ui: &mut egui::Ui, title: &str, text: &str, to: Wish| {
        if ui.add_sized([ui.available_width(), 30.0], egui::Button::new(egui::RichText::new(title).strong())).clicked() {
            *wish = Some(to);
        }
        aside(ui, text);
        ui.add_space(8.0);
    };
    way(ui, "Maße eintragen", "Für übliche Maschinenschraubstöcke: acht Maße mit dem Messschieber nehmen. Geht immer.", Wish::Page(Page::Measures));
    way(ui, "3D-Modell öffnen (STEP) …", "Für jede Bauform und genauer: Viele Hersteller bieten die Datei zum Herunterladen an. Danach klickst du drei Flächen an.", Wish::File);
    if !w.bodies.is_empty() {
        way(ui, "Körper aus dieser Konstruktion", "Wenn du den Schraubstock selbst gezeichnet hast. Danach klickst du drei Flächen an.", Wish::Page(Page::Bodies));
    }
}

fn mm_field(ui: &mut egui::Ui, label: &str, v: &mut String) -> bool {
    ui_kit::row(ui, label, |ui| {
        let r = ui.add(egui::TextEdit::singleline(v).desired_width(80.0));
        ui.weak("mm");
        r.changed()
    })
}

fn name_field(ui: &mut egui::Ui, w: &mut Wizard) {
    if ui_kit::row(ui, "Name", |ui| ui.add(egui::TextEdit::singleline(&mut w.name).hint_text("z. B. Großer Schraubstock 125").desired_width(f32::INFINITY))).changed() {
        w.error = None;
    }
}

fn trial(ui: &mut egui::Ui, w: &mut Wizard) {
    let most = w.widest().max(0.1);
    ui.horizontal(|ui| {
        let run = ui.add_enabled(w.running.is_none(), egui::Button::new("▶ Probe: auf und zu")).on_hover_text("Fährt die lose Backe einmal ganz auf und ganz zu. Alles, was sich am echten Schraubstock bewegt, muss mitfahren.");
        if run.clicked() {
            w.running = Some(0.0);
        }
        let mut open = w.open.clamp(0.0, most);
        if ui.add(egui::Slider::new(&mut open, 0.0..=most).show_value(false)).changed() {
            w.running = None;
            w.open = open;
        }
        ui.label(format!("{} mm", cam::fixture::de_mm((w.open * 10.0).round() / 10.0)));
    });
}

fn measures(ui: &mut egui::Ui, w: &mut Wizard) {
    let focus = measures_sketch(ui, w);
    let mut changed = false;
    for (k, (letter, label, _)) in LETTERS.iter().enumerate() {
        changed |= mm_field(ui, &format!("{letter}  {label}"), &mut w.measures[k]);
    }
    if changed || focus {
        w.error = None;
    }
    name_field(ui, w);
    match w.draft() {
        Ok(_) => trial(ui, w),
        Err(e) => {
            ui_kit::text(ui, &e, ui_kit::Text::Error("cam_vise_measure"));
        }
    }
    ui_kit::text(ui, "Lieber etwas zu groß als zu klein messen: Mit diesen Kästen prüft Solid JAK, ob Fräser oder Halter anstoßen.", ui_kit::Text::Hint("cam_vise_measure_hint"));
}

fn bodies(ui: &mut egui::Ui, w: &mut Wizard) {
    ui.label("Welche Körper gehören zum Schraubstock?");
    egui::ScrollArea::vertical().id_salt("cam_vise_bodies").max_height(240.0).show(ui, |ui| {
        for (name, on) in &mut w.bodies {
            ui.checkbox(on, name.as_str());
        }
    });
}

/// Schritt, Überschrift, was zu tun ist.
fn words(w: &Wizard) -> (usize, &'static str, &'static str) {
    if w.last {
        return (5, "Größte Öffnung und Name", "Wie weit geht der Schraubstock höchstens auf? Das steht im Datenblatt, oder du misst es: ganz aufdrehen und zwischen den Backen messen.");
    }
    match w.picks.step() {
        Step::Fixed => (1, "Feste Backe", "Klicke im 3D-Fenster die Fläche der FESTEN Backe an, die das Teil berührt. Die feste Backe ist die, die stehen bleibt. Drehe die Ansicht, bis du sie siehst."),
        Step::Floor => (2, "Auflage", "Klicke die Fläche UNTEN ZWISCHEN DEN BACKEN an: Darauf liegt das Teil oder liegen die Distanzblöcke."),
        Step::Loose => (3, "Lose Backe", "Klicke die Fläche der LOSEN Backe an, die das Teil berührt. Sie liegt der festen genau gegenüber: Drehe die Ansicht, bis du sie siehst."),
        Step::Opening => (4, "Was fährt mit?", "Sieh dir die Probe an: Fährt alles mit, was sich am echten Schraubstock bewegt? Wenn nicht, klicke das Teil im 3D-Fenster an oder setze hier den Haken."),
    }
}

fn click_page(ui: &mut egui::Ui, w: &mut Wizard) {
    let (n, title, text) = words(w);
    ui.horizontal(|ui| {
        for k in 1..=5 {
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), egui::Sense::hover());
            let fill = if k < n { Color32::from_rgb(GREEN[0], GREEN[1], GREEN[2]) } else if k == n { Color32::from_rgb(BLUE[0], BLUE[1], BLUE[2]) } else { ui.visuals().widgets.inactive.weak_bg_fill };
            ui.painter().circle_filled(r.center(), 8.5, fill);
            let ink = if k <= n { Color32::WHITE } else { ui.visuals().weak_text_color() };
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, if k < n { "✓".to_string() } else { k.to_string() }, egui::FontId::proportional(11.0), ink);
        }
        ui.strong(format!("Schritt {n} von 5: {title}"));
    });
    step_sketch(ui, n);
    say(ui, text);
    match n {
        4 => {
            trial(ui, w);
            body_list(ui, w);
        }
        5 => {
            if mm_field(ui, "Größte Öffnung", &mut w.max_open) {
                w.error = None;
            }
            name_field(ui, w);
            if let (Some((a, b)), Some(m)) = (w.jaws(), &w.model) {
                let mm = |x: f64| format!("{} mm", cam::fixture::de_mm((x * 10.0).round() / 10.0));
                ui_kit::row(ui, "Backenbreite", |ui| ui.label(mm(a)));
                ui_kit::row(ui, "Höhe der Backen", |ui| ui.label(mm(b)));
                ui_kit::row(ui, "Im Modell offen", |ui| ui.label(mm(w.picks.drawn_open(&m.shape).unwrap_or(0.0))));
                ui_kit::text(ui, "Stimmen Breite und Höhe mit deinem Schraubstock überein? Dann speichern.", ui_kit::Text::Hint("cam_vise_check"));
            }
            trial(ui, w);
        }
        _ => {}
    }
}

/// Schritt 4: welche Körper sich mit bewegen.
fn body_list(ui: &mut egui::Ui, w: &mut Wizard) {
    let Some(m) = &w.model else { return };
    if m.shape.names.len() < 2 {
        aside(ui, "Das Modell ist aus einem Stück: Alles ab der losen Backe fährt mit.");
        return;
    }
    let of = |f: Option<u32>| f.and_then(|f| m.shape.body.get(f as usize)).copied();
    let (fixed, floor, loose) = (of(w.picks.fixed), of(w.picks.floor), of(w.picks.loose));
    let moving = &mut w.picks.moving;
    egui::ScrollArea::vertical().id_salt("cam_vise_moving").max_height(150.0).show(ui, |ui| {
        for (k, name) in m.shape.names.iter().enumerate() {
            let b = Some(k as u32);
            let mut on = moving.contains(&(k as u32));
            let name = if name.trim().is_empty() { format!("Körper {}", k + 1) } else { name.clone() };
            let (free, note) = if b == loose { (false, " (lose Backe)") } else if b == fixed { (false, " (feste Backe)") } else if b == floor { (false, " (Auflage)") } else { (true, "") };
            if ui.add_enabled(free, egui::Checkbox::new(&mut on, format!("{name}{note}"))).changed() {
                moving.retain(|x| *x != k as u32);
                if on {
                    moving.push(k as u32);
                }
            }
        }
    });
}

// ---------- Bilder ----------

/// Ein Schraubstock von der Seite, 0 … 1 in der Breite. Gibt Umrechnung und Strichfarbe zurück.
struct Side {
    r: Rect,
}

impl Side {
    fn new(ui: &mut egui::Ui, height: f32) -> Side {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::hover());
        ui.painter().rect_filled(r, 4.0, ui.visuals().extreme_bg_color);
        Side { r: r.shrink(10.0) }
    }

    fn at(&self, x: f32, y: f32) -> Pos2 {
        pos2(self.r.left() + x * self.r.width(), self.r.top() + y * self.r.height())
    }

    fn part(&self, p: &egui::Painter, a: (f32, f32), b: (f32, f32), fill: Color32) {
        let r = Rect::from_two_pos(self.at(a.0, a.1), self.at(b.0, b.1));
        p.rect(r, 1.0, fill, Stroke::new(1.0, Color32::from_gray(70)), egui::StrokeKind::Middle);
    }
}

const BED: Color32 = Color32::from_rgb(120, 128, 142);
const JAW: Color32 = Color32::from_rgb(150, 160, 178);

/// Das kleine Bild zum Schritt `n`: die gemeinte Fläche leuchtet, ein Pfeil zeigt darauf.
fn step_sketch(ui: &mut egui::Ui, n: usize) {
    let s = Side::new(ui, 104.0);
    let p = ui.painter();
    s.part(p, (0.05, 0.72), (0.95, 0.95), BED);
    s.part(p, (0.10, 0.25), (0.25, 0.72), JAW);
    s.part(p, (0.62, 0.25), (0.75, 0.72), JAW);
    s.part(p, (0.75, 0.45), (0.93, 0.53), BED);
    let mark = |a: (f32, f32), b: (f32, f32), from: (f32, f32), rgb: [u8; 3]| {
        let c = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
        let (a, b, f) = (s.at(a.0, a.1), s.at(b.0, b.1), s.at(from.0, from.1));
        p.line_segment([a, b], Stroke::new(5.0, c));
        let tip = a + (b - a) * 0.5;
        p.arrow(f, (tip - f) * 0.92, Stroke::new(2.5, c));
    };
    match n {
        1 => mark((0.25, 0.27), (0.25, 0.71), (0.42, 0.30), BLUE),
        2 => mark((0.26, 0.72), (0.61, 0.72), (0.43, 0.25), GREEN),
        3 => mark((0.62, 0.27), (0.62, 0.71), (0.45, 0.30), ORANGE),
        4 => {
            let c = Stroke::new(2.5, Color32::from_rgb(ORANGE[0], ORANGE[1], ORANGE[2]));
            let m = s.at(0.685, 0.12);
            p.arrow(m, vec2(34.0, 0.0), c);
            p.arrow(m, vec2(-34.0, 0.0), c);
            for r in [((0.62, 0.25), (0.75, 0.72)), ((0.75, 0.45), (0.93, 0.53))] {
                p.rect_stroke(Rect::from_two_pos(s.at(r.0.0, r.0.1), s.at(r.1.0, r.1.1)), 1.0, c, egui::StrokeKind::Middle);
            }
        }
        _ => {
            let c = Stroke::new(2.0, Color32::from_rgb(BLUE[0], BLUE[1], BLUE[2]));
            let m = s.at(0.435, 0.45);
            let half = s.r.width() * 0.18;
            p.arrow(m, vec2(half, 0.0), c);
            p.arrow(m, vec2(-half, 0.0), c);
            p.text(m - vec2(0.0, 11.0), egui::Align2::CENTER_CENTER, "ganz offen", egui::FontId::proportional(12.0), ui.visuals().text_color());
        }
    }
}

/// Das Bild mit den Buchstaben A bis H: oben von der Seite, unten von oben gesehen.
fn measures_sketch(ui: &mut egui::Ui, _w: &Wizard) -> bool {
    let s = Side::new(ui, 216.0);
    let p = ui.painter();
    let ink = ui.visuals().text_color();
    let line = Stroke::new(1.2, Color32::from_rgb(BLUE[0], BLUE[1], BLUE[2]));
    // Von der Seite: Bett, Backen, Maschinentisch.
    s.part(p, (0.10, 0.33), (0.90, 0.46), BED);
    s.part(p, (0.10, 0.14), (0.24, 0.33), JAW);
    s.part(p, (0.60, 0.14), (0.74, 0.33), JAW);
    s.part(p, (0.02, 0.46), (0.98, 0.48), Color32::from_gray(90));
    // Von oben.
    s.part(p, (0.10, 0.62), (0.90, 0.96), BED);
    s.part(p, (0.10, 0.65), (0.24, 0.93), JAW);
    s.part(p, (0.60, 0.65), (0.74, 0.93), JAW);
    let dim = |a: (f32, f32), b: (f32, f32), letter: &str| {
        let (a, b) = (s.at(a.0, a.1), s.at(b.0, b.1));
        p.line_segment([a, b], line);
        let d = (b - a).normalized();
        let n = vec2(-d.y, d.x);
        for (tip, dir) in [(a, d), (b, -d)] {
            p.add(egui::Shape::convex_polygon(vec![tip, tip + dir * 6.0 + n * 2.5, tip + dir * 6.0 - n * 2.5], line.color, Stroke::NONE));
        }
        let m = a + (b - a) * 0.5;
        p.circle_filled(m, 8.0, line.color);
        p.text(m, egui::Align2::CENTER_CENTER, letter, egui::FontId::proportional(11.0), Color32::WHITE);
    };
    dim((0.24, 0.20), (0.60, 0.20), "C");
    dim((0.53, 0.14), (0.53, 0.33), "B");
    dim((0.33, 0.33), (0.33, 0.46), "D");
    dim((0.10, 0.06), (0.24, 0.06), "E");
    dim((0.60, 0.06), (0.74, 0.06), "F");
    dim((0.10, 0.55), (0.90, 0.55), "G");
    dim((0.30, 0.65), (0.30, 0.93), "A");
    dim((0.95, 0.62), (0.95, 0.96), "H");
    p.text(s.at(0.42, 0.72), egui::Align2::LEFT_CENTER, "von oben", egui::FontId::proportional(11.0), ink);
    p.text(s.at(0.77, 0.24), egui::Align2::LEFT_CENTER, "von der Seite", egui::FontId::proportional(11.0), ink);
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::Harness;
    use serde_json::json;

    /// Beide Tests speichern in denselben Ordner: nacheinander, sonst sieht der eine die Liste des anderen.
    static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Ein gezeichneter Schraubstock (vier Körper) und das Teil; der Setup-Dialog ist offen und
    /// „Eigenen Schraubstock einrichten …“ gedrückt.
    fn opened() -> Harness {
        vises::use_dir(std::env::temp_dir().join(format!("solidjak-vises-ui-{}", std::process::id())));
        let mut h = Harness::new();
        for (name, corner, size) in
            [("Teil", [400, 0, 0], [60, 40, 20]), ("Bett", [0, 0, 0], [300, 110, 40]), ("Fest", [20, 5, 40], [30, 100, 50]), ("Lose", [120, 5, 40], [25, 100, 50]), ("Spindel", [145, 47, 52], [150, 16, 16])]
        {
            h.app.run("solid.box", json!({"corner": corner, "length": size[0], "width": size[1], "height": size[2], "operation": "new", "body_name": name})).expect("box");
        }
        h.app.run("cam.setup", json!({"body": "Teil", "stock": {"mode": "relative_box", "offset_mode": "none"}, "origin": {"mode": "stock_box_point", "point": [1, 1, 2]}})).expect("setup");
        crate::manufacture_panel::enter_cam(&mut h.app).expect("CAM");
        h.frames(5);
        let d = crate::manufacture_setup::SetupDialog::new(&h.app);
        h.app.manufacture.as_mut().expect("panel").setup_dialog = Some(d);
        h.frames(3);
        press(&mut h, "Eigenen Schraubstock einrichten …");
        assert!(h.app.manufacture.as_ref().is_some_and(|p| p.vise_wizard.is_some()));
        h
    }

    fn press(h: &mut Harness, text: &str) {
        let at = h.widget(text).unwrap_or_else(|| panic!("„{text}“ ist nicht zu sehen"));
        h.step(&json!({"click": at})).expect("Klick");
        h.frames(4);
    }

    fn wizard(h: &mut Harness) -> &mut Wizard {
        h.app.manufacture.as_mut().and_then(|p| p.vise_wizard.as_mut()).expect("Fenster offen")
    }

    /// Die Ansicht drehen, bis die Stelle `at` der Fläche mit Richtung `n` zu sehen ist, und
    /// darauf klicken.
    fn click(h: &mut Harness, at: [f64; 3], n: [f64; 3]) {
        for k in 0..24 {
            h.app.cam.yaw = f64::from(k) * std::f64::consts::TAU / 24.0;
            h.frames(2);
            let proj = crate::viewport::display_proj(&h.app);
            let Some(p) = proj.to_screen(Vec3::new(at[0], at[1], at[2])) else { continue };
            let w = wizard(h);
            let m = w.model.as_ref().expect("Modell");
            let Some(face) = face_at(w, &proj, p) else { continue };
            let plane = m.shape.plane(face).expect("eben");
            let on = (0..3).map(|i| at[i] * plane.normal[i]).sum::<f64>() - plane.d;
            let free = h.app.viewport.rect.is_some_and(|r| r.contains(p)) && h.ctx.layer_id_at(p).is_none_or(|l| l.order == egui::Order::Background);
            if free && on.abs() < 1e-3 && (0..3).all(|i| (plane.normal[i] - n[i]).abs() < 1e-6) {
                h.step(&json!({"click": [p.x, p.y]})).expect("Klick");
                h.frames(3);
                return;
            }
        }
        panic!("{at:?} ist aus keiner Richtung zu sehen");
    }

    /// Der ganze Weg wie von Hand: Körper wählen, drei Flächen, Probe, Öffnung, Name, speichern.
    #[test]
    fn a_vise_is_set_up_by_clicking_and_then_chosen() {
        let _alone = ALONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut h = opened();
        let camera = h.app.cam;
        press(&mut h, "Körper aus dieser Konstruktion");
        assert_eq!(wizard(&mut h).bodies.iter().map(|b| b.1).collect::<Vec<_>>(), [false, true, true, true, true], "das Teil gehört nicht dazu");
        press(&mut h, "Weiter");
        h.frames(30);
        assert_eq!(wizard(&mut h).model.as_ref().map(|m| m.shape.names.len()), Some(4));
        assert!(h.app.preview.showing_external());
        // Erst eine falsche Fläche: die Auflage kommt nach der festen Backe.
        click(&mut h, [50.0, 80.0, 80.0], [1.0, 0.0, 0.0]);
        assert_eq!(wizard(&mut h).picks.step(), Step::Floor, "{:?}", wizard(&mut h).error);
        click(&mut h, [35.0, 80.0, 90.0], [0.0, 0.0, 1.0]);
        assert!(wizard(&mut h).error.as_deref().is_some_and(|e| e.contains("Oberseite einer Backe")) && wizard(&mut h).picks.floor.is_none());
        assert!(h.widget("‹ Zurück").is_some());
        click(&mut h, [100.0, 100.0, 40.0], [0.0, 0.0, 1.0]);
        assert_eq!((wizard(&mut h).picks.step(), wizard(&mut h).error.clone()), (Step::Loose, None));
        click(&mut h, [120.0, 80.0, 80.0], [-1.0, 0.0, 0.0]);
        let w = wizard(&mut h);
        assert_eq!((w.picks.step(), w.picks.moving.clone(), w.max_open.as_str()), (Step::Opening, vec![2, 3], "70"));
        // Die Probe läuft von selbst und kommt wieder zur Ruhe.
        assert!(w.running.is_some() && !w.halves_key.is_empty());
        w.running = Some(TRIAL_SECONDS * 0.5);
        h.frames(2);
        assert!(wizard(&mut h).open < 69.0);
        wizard(&mut h).running = Some(TRIAL_SECONDS);
        h.frames(2);
        assert!(wizard(&mut h).running.is_none() && (wizard(&mut h).open - 70.0).abs() < 1e-6);
        press(&mut h, "Weiter");
        assert!(wizard(&mut h).last);
        press(&mut h, "Speichern");
        assert!(wizard(&mut h).error.as_deref().is_some_and(|e| e.contains("Namen")), "ohne Namen geht es nicht");
        let w = wizard(&mut h);
        (w.name, w.max_open) = ("Selbst gezeichnet".into(), "160".into());
        h.frames(2);
        press(&mut h, "Speichern");
        let p = h.app.manufacture.as_ref().expect("panel");
        assert!(p.vise_wizard.is_none());
        assert_eq!((h.app.cam.yaw, h.app.cam.distance), (camera.yaw, camera.distance), "die Ansicht ist wie vorher");
        // Im Setup steht er schon in der Auswahl und ist zu sehen; OK übernimmt ihn.
        let seen = p.fixturing.as_ref().and_then(|f| f.holding.as_ref()).map(|h| h.vise.name.clone());
        assert_eq!(seen.as_deref(), Some("Selbst gezeichnet"));
        assert!(h.app.session.cam.as_ref().is_some_and(|c| c.program.setup.fixture.is_none()), "noch nicht übernommen");
        let params = p.setup_dialog.as_ref().expect("Setup").params().expect("gültig");
        let key = params["fixture"]["vise"].as_str().unwrap_or_default().to_string();
        assert!(vises::find(&key).is_some_and(|v| v.name == "Selbst gezeichnet" && v.max_open == 160.0), "{key}");
        h.app.run("cam.setup", params).expect("Setup mit eigenem Schraubstock");
        h.app.manufacture.as_mut().expect("panel").setup_dialog = None;
        h.app.manufacture.as_mut().expect("panel").picked_setup = true;
        h.frames(6);
        assert!(h.app.manufacture.as_ref().is_some_and(|p| p.fixturing.as_ref().is_some_and(|f| f.holding.is_some())));
        vises::remove(&key).expect("aufräumen");
    }

    #[test]
    fn a_vise_is_set_up_from_measures() {
        let _alone = ALONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut h = opened();
        press(&mut h, "Maße eintragen");
        h.frames(4);
        let w = wizard(&mut h);
        assert!(w.halves.is_some() && w.error.is_none());
        w.measures[1] = "abc".into();
        h.frames(2);
        press(&mut h, "Speichern");
        assert!(wizard(&mut h).error.as_deref().is_some_and(|e| e.contains("Höhe der Backen")));
        let w = wizard(&mut h);
        w.measures[1] = "42,5".into();
        w.name = "Aus Maßen".into();
        h.frames(2);
        press(&mut h, "Speichern");
        assert!(h.app.manufacture.as_ref().is_some_and(|p| p.vise_wizard.is_none()));
        let v = vises::own().into_iter().find(|v| v.name == "Aus Maßen").expect("gespeichert");
        assert_eq!(v.jaw_height, 42.5);
        vises::remove(&v.key).expect("aufräumen");
        // Abbrechen lässt alles, wie es war.
        let before = vises::own();
        press(&mut h, "Eigenen Schraubstock einrichten …");
        press(&mut h, "Abbrechen");
        let p = h.app.manufacture.as_ref().expect("panel");
        assert!(p.vise_wizard.is_none() && p.setup_dialog.is_some());
        assert_eq!(vises::own(), before);
    }
}

//! 26 (JAK): alle Setups am Stück simulieren. Jedes Setup ist eine eigene [`SimView`]; am Ende
//! hält die Simulation an wie die Fräse zum Umspannen, zeigt, was umzuspannen ist, und dreht das
//! Teil dann aus dem alten Schraubstock in den neuen.

use std::collections::BTreeMap;
use std::sync::Arc;

use egui::{Color32, Stroke, vec2};
use solidcraft_engine::cam;
use solidcraft_engine::cam::stocksim::ZMap;
use solidcraft_viewport::Quat;

use super::{DAMAGE, Fixturing, OP_COLORS, STOCK, SimView};
use crate::SolveApp;
use crate::gpu::{GpuScene, SharedTris};
use crate::ui_kit;

/// So lange dauert das Umspannen im Bild (s).
const FLIP_SECONDS: f64 = 3.2;
/// Höchstens so viele Dreiecke hat das Teil, während es sich dreht.
const FLIP_TRIS: usize = 400_000;

/// Ein Setup der Reihe.
#[derive(Clone, Debug)]
struct Stage {
    /// Nummer in [`CamState::all`](solidcraft_engine::cmd::manufacture::CamState::all).
    setup: usize,
    name: String,
    /// Meldungen am Ende (leer: noch nicht bis zum Ende gerechnet).
    problems: Option<usize>,
}

/// „Alle Setups“: welche es gibt und welches gezeigt wird.
#[derive(Clone, Debug)]
pub(super) struct Chain {
    stages: Vec<Stage>,
    at: usize,
    /// Was vor dem nächsten Setup zu tun ist (leer beim letzten).
    todo: Vec<String>,
}

/// Wohin die Simulation wechseln soll.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Go {
    /// Nur das aktive Setup.
    One,
    /// Alle, vom ersten an.
    All,
    /// Eins der Reihe.
    Stage(usize),
    /// Umspannen und mit dem nächsten weiter.
    Next,
}

/// Das Teil auf dem Weg von einem Setup ins nächste.
#[derive(Clone, Debug)]
pub(super) struct Flip {
    /// Je Farbe die Dreiecke des Teils, um seine Mitte.
    parts: Vec<([u8; 3], Tris)>,
    from: [f64; 3],
    to: [f64; 3],
    turn: Quat,
    lift: f64,
    /// Der Schraubstock des alten Setups.
    fix: Fixturing,
    /// 0 … 1.
    at: f64,
}

#[derive(Clone)]
struct Tris(Arc<SharedTris>);

impl std::fmt::Debug for Tris {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Tris({})", self.0.indices.len() / 3)
    }
}

/// Die Setups, in denen etwas zu fräsen ist.
fn stages(app: &SolveApp) -> Vec<Stage> {
    let Some(st) = app.session.cam.as_ref() else { return Vec::new() };
    let filled = |p: &cam::NcProgram| p.operations.iter().any(|o| o.enabled);
    st.all().iter().enumerate().filter(|(_, p)| filled(p)).map(|(setup, p)| Stage { setup, name: p.setup.name.clone(), problems: None }).collect()
}

/// `f` mit Setup `k` als aktivem; danach ist alles wie vorher.
fn with_setup<T>(app: &mut SolveApp, k: usize, f: impl FnOnce(&mut SolveApp) -> Result<T, String>) -> Result<T, String> {
    let saved = app.session.cam.clone();
    let st = app.session.cam.as_mut().ok_or("Erst ein Setup anlegen (SETUP → Setup).")?;
    if st.active == k {
        return f(app);
    }
    let result = st.activate(k).and_then(|()| f(app));
    app.session.cam = saved;
    result
}

/// Was beim Umspannen auf `next` zu tun ist, wie auf einem Zettel an der Maschine.
fn todo(prev: &cam::Setup, next: &cam::Setup, table: [f64; 2]) -> Vec<String> {
    let mut v = Vec::new();
    let turn = match next.orientation.turn % 4 {
        0 => String::new(),
        k => format!(", {}° gedreht", u32::from(k) * 90),
    };
    // 27: mehrere gleiche Teile.
    let part = match next.many().map_or(1, cam::Parts::count) {
        1 => "Teil".to_string(),
        n => format!("Alle {n} Teile"),
    };
    v.push(if prev.orientation == next.orientation {
        format!("{part} neu spannen, gleiche Seite oben")
    } else {
        format!("{part} umdrehen: {} nach oben{turn}", next.orientation.up.label())
    });
    let fix = Fixturing::of(next, table, crate::manufacture_panel::WorkFrame::default());
    v.push(match &fix.holding {
        Some(h) if h.place.parallels > 0.05 => format!("Schraubstock mit Distanzblöcken {} mm", super::num_de(h.place.parallels)),
        Some(_) => "Schraubstock ohne Distanzblöcke".into(),
        None => "Kein Spannmittel im Setup eingetragen".into(),
    });
    v.push(format!("Nullpunkt G{} setzen", next.wcs));
    v
}

impl SimView {
    /// Alle Setups nacheinander, vom ersten an; mit nur einem Setup wie [`SimView::open`].
    pub fn open_all(app: &mut SolveApp) -> Result<SimView, String> {
        let stages = stages(app);
        if stages.len() < 2 {
            return Self::open(app, None);
        }
        Self::open_stage(app, stages, 0, None)
    }

    fn open_stage(app: &mut SolveApp, stages: Vec<Stage>, at: usize, before: Option<&ZMap>) -> Result<SimView, String> {
        let stage = stages.get(at).ok_or("Dieses Setup gibt es nicht mehr")?;
        let mut v = with_setup(app, stage.setup, |app| Self::open_from(app, None, before)).map_err(|e| format!("{}: {e}", stage.name))?;
        let Some(st) = app.session.cam.as_ref() else { return Ok(v) };
        let all = st.all();
        let setup = |i: usize| stages.get(i).and_then(|s| all.get(s.setup)).map(|p| &p.setup);
        let todo = setup(at).zip(setup(at + 1)).map(|(a, b)| todo(a, b, st.program.machine.table())).unwrap_or_default();
        v.fix.locked = stage.setup != st.active;
        v.chain = Some(Chain { stages, at, todo });
        Ok(v)
    }

    /// Nach einer Änderung am Setup neu rechnen; es bleibt bei „Alle Setups“.
    pub(crate) fn reopen(&self, app: &mut SolveApp) -> Result<SimView, String> {
        match &self.chain {
            Some(c) => Self::open_stage(app, c.stages.clone(), c.at, None),
            None => Self::open(app, self.only.clone()),
        }
    }

    /// Ist dieses Setup fertig und kommt noch eins?
    pub(super) fn halted(&self) -> bool {
        self.flip.is_none() && self.t >= self.tl.total && self.chain.as_ref().is_some_and(|c| c.at + 1 < c.stages.len())
    }

    /// Zu einem anderen Setup wechseln.
    pub(crate) fn follow(&mut self, app: &mut SolveApp, go: Go) -> Result<(), String> {
        let new = match (go, &self.chain) {
            (Go::One, _) => Self::open(app, None)?,
            (Go::All, _) => Self::open_all(app)?,
            (Go::Stage(k), Some(c)) => Self::open_stage(app, c.stages.clone(), k, None)?,
            (Go::Next, Some(c)) => return self.next(app, c.clone()),
            (_, None) => return Ok(()),
        };
        self.replace(new);
        Ok(())
    }

    fn replace(&mut self, mut new: SimView) {
        new.look_from(self);
        *self = new;
    }

    fn next(&mut self, app: &mut SolveApp, c: Chain) -> Result<(), String> {
        // Das Rohteil muss fertig sein: es geht ins nächste Setup.
        while !self.compute(1000.0) {}
        let mut stages = c.stages;
        let from = stages.get(c.at).map_or(0, |s| s.setup);
        if let Some(s) = stages.get_mut(c.at) {
            s.problems = Some(self.problems.len());
        }
        let to = stages.get(c.at + 1).map_or(0, |s| s.setup);
        let before = (to == from + 1).then_some(&self.zmap);
        let mut new = Self::open_stage(app, stages, c.at + 1, before)?;
        if let Some(all) = app.session.cam.as_ref().map(|st| st.all())
            && let (Some(a), Some(b)) = (all.get(from), all.get(to))
        {
            // 27: mehrere Teile gehen einzeln hinüber, das zeigt kein Bild; es geht gleich weiter.
            if a.setup.many().is_none() && b.setup.many().is_none() {
                new.flip = Some(self.flip_to(&a.setup, &b.setup, new.origin));
            } else {
                new.playing = true;
            }
        }
        self.replace(new);
        Ok(())
    }

    fn flip_to(&self, a: &cam::Setup, b: &cam::Setup, origin: [f64; 3]) -> Flip {
        use cad_values::Vec3;
        let (o, z) = (self.origin, &self.zmap);
        let centre = [z.x0 + (z.nx as f64) * z.g / 2.0, z.y0 + (z.ny as f64) * z.g / 2.0, (z.top + z.bottom) / 2.0];
        let size = [(z.nx as f64) * z.g, (z.ny as f64) * z.g, z.top - z.bottom];
        // Werkstück davor → Werkstück danach, für dieselbe Stelle am Teil.
        let map = |p: [f64; 3]| b.to_work(a.to_world(p));
        let zero = map([0.0; 3]);
        let axis = |k: usize| {
            let mut e = [0.0; 3];
            e[k] = 1.0;
            let q = map(e);
            Vec3::new(q[0] - zero[0], q[1] - zero[1], q[2] - zero[2])
        };
        let there = map(centre);
        Flip {
            parts: self.loose_part(centre),
            from: [0, 1, 2].map(|i| centre[i] + o[i]),
            to: [0, 1, 2].map(|i| there[i] + origin[i]),
            turn: Quat::from_basis(axis(0), axis(1), axis(2)),
            // So hoch, dass das Teil beim Drehen über dem Schraubstock frei ist.
            lift: size.iter().map(|s| s * s).sum::<f64>().sqrt() / 2.0 + size[2] / 2.0 + 30.0,
            fix: self.fix.clone(),
            at: 0.0,
        }
    }

    /// Das gefräste Teil als eigene Netze, je Farbe eins, `centre` im Nullpunkt.
    fn loose_part(&self, centre: [f64; 3]) -> Vec<([u8; 3], Tris)> {
        use cad_values::Vec3;
        let z = &self.zmap;
        let mut meshes: BTreeMap<u16, solidcore_tess::Mesh> = BTreeMap::new();
        let mut put = |p: [[f32; 3]; 3], n: [[f32; 3]; 3], key: u16| {
            let m = meshes.entry(key).or_default();
            let base = m.positions.len() as u32;
            for (q, n) in p.iter().zip(n) {
                m.positions.push(Vec3::new(f64::from(q[0]) - centre[0], f64::from(q[1]) - centre[1], f64::from(q[2]) - centre[2]));
                m.normals.push(Vec3::new(f64::from(n[0]), f64::from(n[1]), f64::from(n[2])));
            }
            m.triangles.push([base, base + 1, base + 2]);
            m.tri_face.push(0);
        };
        let mut stride = 2;
        while stride < 8 && z.tiles_made() * 4 * super::TILE * super::TILE / (stride * stride) > FLIP_TRIS {
            stride *= 2;
        }
        for tj in 0..z.ty {
            for ti in 0..z.tx {
                z.tile_mesh_grown(ti, tj, stride, [false; 4], &|i, j| z.key(i, j), false, &mut put);
            }
        }
        z.sides(&mut |p, n| put(p, [n; 3], u16::MAX));
        self.underside(stride, &mut |p| put(p, [[0.0, 0.0, -1.0]; 3], u16::MAX));
        let color = |key: u16| match key {
            u16::MAX => STOCK,
            k if k == u16::MAX - 1 => DAMAGE,
            k => OP_COLORS[usize::from(k) % OP_COLORS.len()],
        };
        meshes.into_iter().map(|(k, m)| (color(k), Tris(Arc::new(SharedTris::new(&m))))).collect()
    }

    /// Die Unterseite, die sonst nie zu sehen ist: wo noch Material steht, in Streifen entlang X,
    /// gleich hohe Stücke zusammengefasst.
    fn underside(&self, stride: usize, out: &mut impl FnMut([[f32; 3]; 3])) {
        let z = &self.zmap;
        let nodes = |n: usize| (0..n - 1).step_by(stride).chain([n - 1]).collect::<Vec<_>>();
        let (xs, ys) = (nodes(z.nx), nodes(z.ny));
        let px = |i: usize| (z.x0 + i as f64 * z.g) as f32;
        let py = |j: usize| (z.y0 + j as f64 * z.g) as f32;
        let solid = |i: usize, j: usize| z.at(i, j) > z.base_floor(i, j) + 1e-3;
        for row in ys.windows(2) {
            let (j0, j1) = (row[0], row[1]);
            let column = |i: usize| (solid(i, j0) && solid(i, j1)).then(|| (z.base_floor(i, j0), z.base_floor(i, j1)));
            let mut k = 0;
            while k + 1 < xs.len() {
                let (Some(a), Some(mut b)) = (column(xs[k]), column(xs[k + 1])) else {
                    k += 1;
                    continue;
                };
                let mut e = k + 1;
                while a == b && e + 1 < xs.len() && column(xs[e + 1]) == Some(a) {
                    e += 1;
                    b = a;
                }
                let (x0, x1, y0, y1) = (px(xs[k]), px(xs[e]), py(j0), py(j1));
                let (p, q, r, s) = ([x0, y0, a.0], [x1, y0, b.0], [x1, y1, b.1], [x0, y1, a.1]);
                out([p, r, q]);
                out([p, s, r]);
                k = e;
            }
        }
    }

    /// Ein Bild des Umspannens; am Ende läuft das neue Setup los.
    pub(super) fn tick_flip(&mut self, app: &mut SolveApp, ctx: &egui::Context, dt: f64) {
        ctx.request_repaint();
        if self.fix.holding.is_some() {
            self.fix.load();
        }
        let Some(f) = self.flip.as_mut() else { return };
        f.at += dt / FLIP_SECONDS;
        if f.at >= 1.0 {
            self.flip = None;
            self.scene_rev = u64::MAX;
            self.playing = true;
            return;
        }
        let f = f.clone();
        let mut sc = GpuScene::default();
        f.scene(&mut sc);
        let fix = if f.at < 0.5 { &f.fix } else { &self.fix };
        if self.fix.show {
            fix.scene(&mut sc);
        }
        if self.show_machine {
            let shift = self.machine_scene(&mut sc).unwrap_or(self.cam_shift);
            self.follow_table(app, shift);
        }
        let r = f.lift;
        let lo = [0, 1, 2].map(|i| f.from[i].min(f.to[i]) - r);
        let hi = [0, 1, 2].map(|i| f.from[i].max(f.to[i]) + 2.0 * r);
        let bounds = solidcraft_engine::geom::Aabb3 {
            min: cad_values::Vec3::new(lo[0], lo[1], lo[2]),
            max: cad_values::Vec3::new(hi[0], hi[1], hi[2]),
        };
        app.preview.show_external(sc, self.model_body.clone().into_iter().collect(), bounds);
    }
}

impl Flip {
    /// Lage des Teils: erst nach oben heraus, dort drehen, dann hinunter.
    fn rows(&self) -> [[f32; 4]; 3] {
        let ease = |t: f64| solidcraft_viewport::ease_in_out(t.clamp(0.0, 1.0));
        let (up, turn, down) = (ease(self.at / 0.3), ease((self.at - 0.3) / 0.4), ease((self.at - 0.7) / 0.3));
        let (x, y, z) = Quat { w: 1.0, x: 0.0, y: 0.0, z: 0.0 }.slerp(self.turn, turn).basis();
        let mut at = [0, 1, 2].map(|i| self.from[i] + (self.to[i] - self.from[i]) * turn);
        at[2] += self.lift * (up - down);
        [[x.x, y.x, z.x, at[0]], [x.y, y.y, z.y, at[1]], [x.z, y.z, z.z, at[2]]].map(|r| r.map(|v| v as f32))
    }

    fn scene(&self, sc: &mut GpuScene) {
        for (i, (c, tris)) in self.parts.iter().enumerate() {
            let color = sc.color([c[0], c[1], c[2], 255]);
            let mut inst = crate::gpu::InstancedMesh {
                key: 0x464c_4950_0000 + i as u64,
                tris: tris.0.clone(),
                instances: Vec::new(),
                look: crate::gpu::InstanceLook::Opaque,
                levels: Vec::new(),
                closed: false,
                edges: None,
            };
            inst.place(self.rows(), color);
            sc.instanced.push(inst);
        }
    }
}

/// Fenster „SIMULIEREN“: nur dieses Setup oder alle nacheinander.
pub(super) fn choice(ui: &mut egui::Ui, s: &mut SimView) {
    let Some(c) = &s.chain else {
        if s.more_setups && s.only.is_none() && ui.button("Alle Setups nacheinander simulieren").clicked() {
            s.go = Some(Go::All);
        }
        return;
    };
    ui.horizontal(|ui| {
        ui.label(format!("Setup {} von {}", c.at + 1, c.stages.len()));
        if ui.button("Nur das aktive Setup").clicked() {
            s.go = Some(Go::One);
        }
    });
}

/// Prüfung: was in den Setups davor gemeldet wurde.
pub(super) fn results(ui: &mut egui::Ui, s: &SimView) {
    let Some(c) = &s.chain else { return };
    for (i, stage) in c.stages.iter().enumerate().take(c.at) {
        ui.push_id(("cam_sim_stage", i), |ui| match stage.problems {
            Some(0) => ui_kit::text(ui, &format!("{}: keine Meldung", stage.name), ui_kit::Text::Note("cam_sim_stage")),
            Some(1) => ui_kit::text(ui, &format!("⚠ {}: 1 Meldung", stage.name), ui_kit::Text::Error("cam_sim_stage")),
            Some(n) => ui_kit::text(ui, &format!("⚠ {}: {n} Meldungen", stage.name), ui_kit::Text::Error("cam_sim_stage")),
            None => ui_kit::text(ui, &format!("{}: nicht bis zum Ende abgespielt", stage.name), ui_kit::Text::Hint("cam_sim_stage")),
        });
    }
}

/// Abspielleiste: die Setups zum Anklicken.
pub(super) fn tabs(ui: &mut egui::Ui, s: &mut SimView) {
    let Some(c) = &s.chain else { return };
    let mut go = None;
    ui.horizontal(|ui| {
        for (i, stage) in c.stages.iter().enumerate() {
            if i > 0 {
                ui.weak("›");
            }
            if ui.selectable_label(i == c.at, &stage.name).on_hover_text("Dieses Setup simulieren").clicked() && i != c.at {
                go = Some(Go::Stage(i));
            }
        }
        if s.flip.is_some() {
            ui.weak("Teil wird umgespannt …");
        }
    });
    if go.is_some() {
        s.go = go;
    }
}

/// Der Halt zwischen zwei Setups: was umzuspannen ist, und „Weiter“.
pub(super) fn halt_card(ctx: &egui::Context, screen: egui::Rect, s: &mut SimView) {
    if !s.halted() {
        return;
    }
    let ready = s.computing().is_none();
    let Some(c) = &s.chain else { return };
    let name = |i: usize| c.stages.get(i).map_or("", |s| s.name.as_str());
    let mut next = false;
    // Neben der Abspielleiste, nicht darauf: darüber, oder darunter, wenn oben kein Platz ist.
    let bar = egui::AreaState::load(ctx, egui::Id::unique("solidjak_sim_bar_17"))
        .map_or_else(|| egui::Rect::from_min_size(egui::pos2(screen.left() + 300.0, screen.bottom() - 214.0), vec2(1.0, 1.0)), |a| a.rect());
    let (pivot, at) = if bar.top() - screen.top() > 260.0 {
        (egui::Align2::LEFT_BOTTOM, bar.left_top() - vec2(0.0, 8.0))
    } else {
        (egui::Align2::LEFT_TOP, bar.left_bottom() + vec2(0.0, 8.0))
    };
    egui::Area::new(egui::Id::unique("solidjak_sim_halt"))
        .order(egui::Order::Middle)
        .pivot(pivot)
        .fixed_pos(at)
        .constrain_to(ctx.content_rect())
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).inner_margin(14.0).stroke(Stroke::new(1.5, Color32::from_rgb(255, 170, 40))).show(ui, |ui| {
                ui.set_width(380.0);
                ui.label(egui::RichText::new(format!("Halt: umspannen für {}", name(c.at + 1))).strong().size(16.0));
                ui.add_space(4.0);
                for t in &c.todo {
                    ui.label(format!("•  {t}"));
                }
                ui.add_space(4.0);
                ui.weak("Mit allen Setups in einer Datei wartet die Fräse hier (M0), bis du Zyklusstart drückst.");
                ui.add_space(6.0);
                if ready {
                    next = ui.button(egui::RichText::new(format!("Umspannen und weiter mit {}", name(c.at + 1))).strong()).clicked();
                } else {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Rohteil wird fertig gerechnet …");
                    });
                }
            });
        });
    if next {
        s.go = Some(Go::Next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::Harness;
    use serde_json::json;

    /// Zwei Setups: oben planfräsen, umdrehen („Rohteil aus vorherigem Setup“), unten planfräsen.
    fn two_setups() -> Harness {
        let mut h = Harness::new();
        h.app.run("solid.box", json!({"length": 60, "width": 40, "height": 12})).expect("box");
        let stock = json!({"mode": "relative_box", "offset_mode": "sides_top_bottom", "side": 0.0, "top": 1.0, "bottom": 1.0});
        let point = json!({"mode": "stock_box_point", "point": [0, 0, 2]});
        let vise = json!({"vise": cam::fixture::library()[0].key});
        h.app.run("cam.setup", json!({"body": "Body1", "stock": stock, "origin": point, "fixture": vise})).expect("Setup 1");
        let lib = h.app.run("cam.tool_library", json!({})).expect("tools");
        let tool =
            lib["tools"].as_array().and_then(|t| t.iter().find(|t| t["kind"] == "Schaftfräser" && t["diameter"] == 8.0)).expect("Ø8")["number"]
                .clone();
        h.app.run("cam.face", json!({"tool": tool, "depth": 1.0})).expect("oben");
        h.app.run("cam.setup_new", json!({})).expect("Setup 2");
        h.app.run("cam.setup", json!({"body": "Body1", "orientation": "bottom_0", "wcs_call": 2, "stock": {"mode": "from_previous"}, "origin": point, "fixture": vise})).expect("gedreht");
        h.app.run("cam.face", json!({"tool": tool, "depth": 1.0})).expect("unten");
        crate::manufacture_panel::enter_cam(&mut h.app).expect("CAM");
        h.frames(5);
        h
    }

    fn sim(h: &mut Harness) -> &mut SimView {
        h.app.manufacture.as_mut().and_then(|p| p.sim3d.as_mut()).expect("Simulation")
    }

    /// 26 (JAK): alle Setups am Stück, Halt zum Umspannen, Teil dreht sich, Setup 2 läuft auf
    /// dem Ergebnis von Setup 1 weiter.
    #[test]
    fn both_setups_run_one_after_the_other_with_a_stop_to_reclamp() {
        let mut h = two_setups();
        let cam_before = serde_json::to_string(h.app.session.cam.as_ref().expect("cam")).expect("json");
        let v = SimView::open_all(&mut h.app).expect("Simulation");
        h.app.manufacture.as_mut().expect("panel").sim3d = Some(Box::new(v));
        assert_eq!(serde_json::to_string(h.app.session.cam.as_ref().expect("cam")).expect("json"), cam_before, "das Programm bleibt unverändert");
        h.frames(3);
        // Setup 1 ist nicht das aktive: ansehen ja, verstellen nein.
        let s = sim(&mut h);
        assert!(s.fix.locked && !s.halted());
        assert_eq!(s.chain.as_ref().map(|c| (c.at, c.stages.len())), Some((0, 2)));
        let total = s.total();
        s.seek(total);
        h.frames(60);
        let s = sim(&mut h);
        assert!(s.halted() && s.computing().is_none());
        let todo = s.chain.as_ref().expect("Reihe").todo.join("|");
        assert!(todo.contains("Unterseite nach oben") && todo.contains("Nullpunkt G55 setzen"), "{todo}");
        let left = s.zmap.clone();
        let at = h.widgets("Umspannen und weiter mit Setup2").into_iter().next().expect("Knopf");
        h.step(&json!({"click": at})).expect("Klick");
        h.frames(1);
        let s = sim(&mut h);
        let f = s.flip.as_ref().expect("das Teil wird umgespannt");
        assert!(!f.parts.is_empty());
        let (mut area, mut cells) = (0.0, 0);
        s.underside(2, &mut |p| {
            let (u, v) = ([p[1][0] - p[0][0], p[1][1] - p[0][1]], [p[2][0] - p[0][0], p[2][1] - p[0][1]]);
            let twice = u[0] * v[1] - u[1] * v[0];
            assert!(twice < 0.0, "die Unterseite zeigt nach unten");
            area -= twice / 2.0;
            cells += 1;
        });
        assert!((area - 60.0 * 40.0).abs() < 60.0 && cells < 3000, "Unterseite {area} mm² in {cells} Dreiecken");
        let f = s.flip.as_mut().expect("das Teil wird umgespannt");
        // Am Ende der Drehung liegt das Teil genau dort, wo Setup 2 es hat.
        f.at = 1.0;
        let rows = f.rows();
        let (from, to) = (f.from, f.to);
        let top = |r: &[[f32; 4]; 3]| [0, 1, 2].map(|i| r[i][2]);
        assert!((top(&rows)[2] + 1.0).abs() < 1e-5, "die alte Oberseite zeigt nach unten: {rows:?}");
        assert!((0..3).all(|i| (f64::from(rows[i][3]) - to[i]).abs() < 1e-3), "{rows:?} {from:?} {to:?}");
        h.frames(4);
        let s = sim(&mut h);
        assert!(s.flip.is_none() && s.playing, "danach läuft Setup 2 von selbst");
        assert!(s.chain.as_ref().is_some_and(|c| c.stages[0].problems.is_some()), "das Ergebnis von Setup 1 bleibt stehen");
        assert!(!s.fix.locked && s.zmap.is_carried());
        // Oben 1 mm abgefräst und umgedreht: das Teil liegt 1 mm tiefer, die Backen stehen im
        // Werkstück 1 mm höher, als das volle Rohteil sagt.
        assert!((s.zmap.sunk() - 1.0).abs() < 1e-3, "{}", s.zmap.sunk());
        let hold = s.fix.holding.clone().expect("Schraubstock");
        assert!((hold.work(hold.place.stock_base())[2] - (s.zmap.bottom + 1.0)).abs() < 1e-3);
        let jaws = s.zmap.fixture.iter().map(|b| b.max[2]).fold(f64::MIN, f64::max);
        assert!((jaws + hold.place.overhang).abs() < 1e-3, "Backen auf Z {jaws}, Überstand {}", hold.place.overhang);
        // Dasselbe Rohteil, als hätte man Setup 2 allein geöffnet.
        let mut alone = SimView::open(&mut h.app, None).expect("Setup 2");
        let s = sim(&mut h);
        s.playing = false;
        s.seek(0.0);
        alone.seek(0.0);
        assert_eq!((s.zmap.nx, s.zmap.ny), (alone.zmap.nx, alone.zmap.ny));
        let differs = (0..s.zmap.nx * s.zmap.ny).step_by(997).filter(|i| {
            let (x, y) = (i % s.zmap.nx, i / s.zmap.nx);
            (s.zmap.at(x, y) - alone.zmap.at(x, y)).abs() > 1e-4 || (s.zmap.base_floor(x, y) - alone.zmap.base_floor(x, y)).abs() > 1e-4
        });
        assert_eq!(differs.count(), 0);
        assert!(left.removed_cm3() > 1.0);
        // Am Ende von Setup 2 gibt es keinen Halt mehr.
        let total = s.total();
        s.seek(total);
        h.frames(40);
        assert!(!sim(&mut h).halted());
        // Zurück zu Setup 1 und auf „nur das aktive“.
        sim(&mut h).go = Some(Go::Stage(0));
        h.frames(2);
        assert_eq!(sim(&mut h).chain.as_ref().map(|c| c.at), Some(0));
        sim(&mut h).go = Some(Go::One);
        h.frames(2);
        assert!(sim(&mut h).chain.is_none() && sim(&mut h).more_setups);
        assert_eq!(serde_json::to_string(h.app.session.cam.as_ref().expect("cam")).expect("json"), cam_before);
    }

    #[test]
    fn one_setup_is_simulated_as_before() {
        let mut h = two_setups();
        h.app.run("cam.setup_delete", json!({"index": 1})).expect("löschen");
        let v = SimView::open_all(&mut h.app).expect("Simulation");
        assert!(v.chain.is_none() && !v.more_setups && !v.fix.locked);
    }

    /// 27: „Ab hier weitermachen …“ schließt die Simulation, sonst läge der Dialog unsichtbar dahinter.
    #[test]
    fn going_on_from_the_simulation_shows_the_dialog() {
        let mut h = two_setups();
        let v = SimView::open(&mut h.app, None).expect("Simulation");
        h.app.manufacture.as_mut().expect("panel").sim3d = Some(Box::new(v));
        h.frames(2);
        sim(&mut h).resume = Some(12);
        h.frames(3);
        assert!(h.app.manufacture.as_ref().is_some_and(|p| p.sim3d.is_none() && p.post_dialog.is_some()));
    }

    /// 27: mehrere gleiche Teile: die Simulation fräst alle, eine einzelne Bearbeitung nur Teil 1,
    /// und beim Umdrehen geht es ohne Bild gleich weiter.
    #[test]
    fn several_parts_are_simulated_together() {
        let mut h = two_setups();
        // Sonst steht das Rohteil bündig mit den Backen, und schon das Planen streift sie.
        let high = json!({"vise": cam::fixture::library()[0].key, "overhang": 6});
        for k in 0..2 {
            h.app.run("cam.setup_activate", json!({"index": k})).expect("aktiv");
            h.app.run("cam.setup", json!({"fixture": high})).expect("Überstand");
        }
        let alone = SimView::open(&mut h.app, None).expect("ein Teil");
        for k in 0..2 {
            h.app.run("cam.setup_activate", json!({"index": k})).expect("aktiv");
            h.app.run("cam.setup", json!({"parts": {"nx": 2, "ny": 1, "dx": 75, "dy": 40}})).expect("zwei Teile");
        }
        let one = SimView::open(&mut h.app, Some("Planen1".into()));
        let name = h.app.session.cam.as_ref().expect("cam").program.operations[0].name.clone();
        let one = one.or_else(|_| SimView::open(&mut h.app, Some(name))).expect("eine Bearbeitung");
        assert_eq!(one.zmap.nx, alone.zmap.nx, "nur Teil 1");
        let mut both = SimView::open(&mut h.app, None).expect("beide Teile");
        assert!((both.zmap.nx as f64 - alone.zmap.nx as f64) * both.zmap.g > 74.0);
        assert_eq!(both.tl.sections.len(), 2);
        assert!(both.zmap.is_carried());
        let total = both.total();
        both.seek(total);
        while !both.compute(1000.0) {}
        assert!(both.problems.is_empty(), "{:?}", both.problems);
        let mut alone = alone;
        let total = alone.total();
        alone.seek(total);
        while !alone.compute(1000.0) {}
        assert!(alone.problems.is_empty(), "{:?}", alone.problems);
        assert!((both.zmap.removed_cm3() - 2.0 * alone.zmap.removed_cm3()).abs() < 0.1, "{} {}", both.zmap.removed_cm3(), alone.zmap.removed_cm3());
        let v = SimView::open_all(&mut h.app).expect("Simulation");
        h.app.manufacture.as_mut().expect("panel").sim3d = Some(Box::new(v));
        h.frames(2);
        let s = sim(&mut h);
        assert!(s.chain.as_ref().is_some_and(|c| c.todo.join("|").contains("Alle 2 Teile umdrehen")));
        s.go = Some(Go::Next);
        h.frames(2);
        let s = sim(&mut h);
        assert!(s.flip.is_none() && s.playing && s.chain.as_ref().is_some_and(|c| c.at == 1));
    }
}

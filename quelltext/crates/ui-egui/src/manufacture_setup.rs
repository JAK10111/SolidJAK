//! Solid JAK 6a: the setup dialog, built like Fusion's „SETUP : SETUP1“.
//!
//! Docked on the right, three tabs (Setup · Rohteil · Postprozess), OK and Abbrechen at the
//! bottom. While it is open the 3D view shows the stock half see-through, the 27 points of the
//! stock box (click one: the work origin jumps there) and the axis cross at the origin (X red,
//! Y green, Z blue). Nothing changes in the program until OK; OK runs `cam.setup` with
//! everything at once, so a script does the same.

use egui::{Color32, Pos2, Stroke, pos2, vec2};
use serde_json::{Value, json};
use solidcraft_engine::cam;

use crate::SolveApp;
use crate::ui_kit;

/// The three tabs, like Fusion's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Setup,
    Stock,
    Post,
}

/// What a selection field waits for (Fusion: the blue, active field).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Picking {
    #[default]
    None,
    /// „Modell: Körper“ – click a body.
    Model,
    /// „Punkt auf Rohteil: Punkt auf Box“ – click one of the box points.
    BoxPoint,
    /// 17 Teil 4: „Ausgewählter Punkt“ – click a corner or an edge of the model.
    Point,
    /// 17 Teil 4: Lage per Flächenklick – the clicked face is to point up.
    UpFace,
}

/// The dialog's fields as typed. Numbers stay text until OK (German decimal comma).
#[derive(Clone, Debug)]
pub struct SetupDialog {
    /// 31: Größe des Tisches in X und Y.
    table: [f64; 2],
    pub tab: Tab,
    pub picking: Picking,
    pub model_body: Option<String>,
    /// The model's box and reach, made when the body is chosen.
    extent: Option<cam::ModelExtent>,
    origin_mode: usize,
    pub point: [u8; 3],
    /// 17 Teil 4: „Ausgewählter Punkt“ (Modellkoordinaten) und was angeklickt wurde.
    pub at: Option<[f64; 3]>,
    at_label: String,
    /// The selection the point was taken from (not taken twice).
    last_sel: Option<String>,
    stock_mode: usize,
    offset_mode: usize,
    side: String,
    /// 9.1: Rohteil auf allen Seiten: −X, +X, −Y, +Y, −Z, +Z.
    sides: [String; 6],
    top: String,
    bottom: String,
    round_up: String,
    size: [String; 3],
    diameter: String,
    length: String,
    inner_diameter: String,
    above_model: String,
    /// 17 Teil 4: Rohteil „Aus Körper“ – der gewählte Körper und alle Körper mit ihrem Kasten.
    pub solid: Option<String>,
    solids: Vec<(String, cam::ModelExtent)>,
    number: String,
    comment: String,
    /// 27: Material des Teils (0 = nicht gewählt, sonst [`cam::Material::ALL`]).
    material: usize,
    wcs_call: String,
    multiple_wcs: bool,
    /// 9: Spannmittel: 0 = keins, 1… = `vises`.
    fixture: usize,
    /// 27: die Schraubstöcke zur Auswahl: mitgelieferte, eigene und der dieses Setups.
    vises: Vec<cam::fixture::Vise>,
    /// 27: „Eigenen Schraubstock einrichten …“ gedrückt (das Fenster öffnet [`crate::manufacture_vise`]).
    pub new_vise: bool,
    /// 27: mehrere gleiche Teile: Anzahl und Lücke in X und Y, Reihenfolge, eigener Schraubstock.
    parts: [String; 2],
    parts_gap: [String; 2],
    parts_order: usize,
    parts_own_vise: bool,
    /// 9.1: Höhe der Distanzblöcke ab Spannboden, mm (leer: oben bündig mit den Backen).
    blocks: String,
    /// 17: Anzahl Schraubstöcke in einer Linie (0 → 1 Stück … 3 → 4 Stück), lichter Abstand,
    /// Versatz X/Y je weiterem Stock (JAK: jeder lässt sich unabhängig versetzen).
    vise_count: usize,
    vise_gap: String,
    vise_moved: [[String; 2]; 3],
    /// 9.1: Rohteil breiter als der Schraubstock öffnet: Rückfrage offen / „Trotzdem verwenden“.
    confirm_wide: bool,
    wide_ok: bool,
    /// The setup's name for the title („SETUP : SETUP1“).
    name: String,
    /// 16: welche Seite oben liegt ([`cam::PartSide::ALL`]) und wie oft um Z gedreht (0–3).
    up: usize,
    turn: usize,
    /// 14: das Setup davor (für „Aus vorherigem Setup“).
    prev: Option<cam::Setup>,
    /// The last error of the fields (shown under the tabs).
    pub error: Option<String>,
}

fn t(x: f64) -> String {
    crate::manufacture_panel::num_text(x)
}

fn mm(x: f64) -> String {
    format!("{} mm", t((x * 1000.0).round() / 1000.0))
}

/// 27: Platz in der Auswahl „Material“ (0 = nicht gewählt).
pub(crate) fn material_index(m: Option<cam::Material>) -> usize {
    m.and_then(|m| cam::Material::ALL.iter().position(|x| *x == m)).map_or(0, |i| i + 1)
}

/// 27: die Auswahl „Material“.
pub(crate) fn material_labels() -> Vec<&'static str> {
    std::iter::once("– nicht gewählt –").chain(cam::Material::ALL.iter().map(|m| m.label())).collect()
}

/// 27: Lücke zwischen zwei Rohteilen, wenn nichts eingetragen ist, mm.
const PARTS_GAP: f64 = 10.0;

/// 27: die Schraubstöcke zur Auswahl für das Setup `su`: alle bekannten, dazu seiner, auch wenn
/// ihn dieser Rechner nicht in der Bibliothek hat.
pub(crate) fn vise_choices(su: Option<&cam::Setup>) -> Vec<cam::fixture::Vise> {
    let mut list = solidcraft_engine::cmd::vises::library();
    if let Some(v) = su.and_then(|s| s.fixture.as_ref()).and_then(cam::fixture::FixtureSetup::vise)
        && !list.iter().any(|x| x.key == v.key)
    {
        list.push(v);
    }
    list
}

/// Body names in the model, in order.
fn bodies(app: &SolveApp) -> Vec<String> {
    app.session.world_state().map(|w| w.bodies.iter().map(|b| b.name.clone()).collect()).unwrap_or_default()
}

/// The box and reach of a body.
pub fn extent(app: &SolveApp, body: &str) -> Option<cam::ModelExtent> {
    let w = app.session.world_state().ok()?;
    let mesh = w.body(body)?.mesh();
    cam::ModelExtent::from_points(mesh.positions.iter().map(|q| [q.x, q.y, q.z]))
}

impl SetupDialog {
    /// The dialog filled from the program's setup. Without a model yet, the first body is taken
    /// (Fusion takes the model's bodies too) and the stock is the model's box plus nothing.
    pub fn new(app: &SolveApp) -> Self {
        let st = app.session.cam.as_ref();
        let default_setup = cam::Setup::new("Setup1", [100.0, 100.0, 20.0]);
        let su = st.map_or(&default_setup, |c| &c.program.setup);
        let model_body = su.model_body.clone().filter(|b| bodies(app).contains(b)).or_else(|| bodies(app).first().cloned());
        let spec = if su.model_body.is_some() { su.stock_spec.clone() } else { cam::StockSpec::default() };
        let vises = vise_choices(Some(su));
        let gap = |k: usize| {
            let n = su.parts.as_ref().map_or(1, |p| if k == 0 { p.nx } else { p.ny });
            su.parts.as_ref().filter(|_| n > 1).map_or(PARTS_GAP, |p| ((if k == 0 { p.dx } else { p.dy }) - su.stock.size()[k]).max(0.0))
        };
        let mut d = SetupDialog {
            table: st.map_or_else(|| solidcraft_engine::cmd::own_machine::get().unwrap_or_else(cam::Machine::jak_mill).table(), |c| c.program.machine.table()),
            tab: Tab::Setup,
            picking: Picking::BoxPoint,
            extent: model_body.as_deref().and_then(|b| extent(app, b)),
            model_body,
            origin_mode: cam::OriginMode::ALL.iter().position(|m| *m == su.origin_spec.mode).unwrap_or(1),
            point: su.origin_spec.point,
            at: su.origin_spec.at,
            at_label: su.origin_spec.at.map_or_else(String::new, |p| format!("Punkt X {} Y {} Z {}", t(p[0]), t(p[1]), t(p[2]))),
            last_sel: None,
            stock_mode: cam::StockMode::ALL.iter().position(|m| *m == spec.mode).unwrap_or(1),
            offset_mode: cam::OffsetMode::ALL.iter().position(|m| *m == spec.offset_mode).unwrap_or(1),
            side: t(spec.side),
            sides: if spec.sides.iter().all(|v| *v == 0.0) && spec.offset_mode == cam::OffsetMode::AllSides { [t(spec.side), t(spec.side), t(spec.side), t(spec.side), t(spec.side), t(spec.side)] } else { spec.sides.map(t) },
            top: t(spec.top),
            bottom: t(spec.bottom),
            round_up: t(spec.round_up),
            size: spec.size.map(t),
            diameter: t(spec.diameter),
            length: t(spec.length),
            inner_diameter: t(spec.inner_diameter),
            above_model: t(spec.above_model),
            solid: spec.solid.clone(),
            solids: bodies(app).into_iter().filter_map(|b| extent(app, &b).map(|e| (b, e))).collect(),
            number: st.map_or(1001, |c| c.program.number).to_string(),
            comment: st.map(|c| c.program.comment.clone()).unwrap_or_default(),
            material: material_index(su.material),
            wcs_call: su.wcs_call.to_string(),
            multiple_wcs: su.multiple_wcs,
            fixture: su.fixture.as_ref().and_then(|f| vises.iter().position(|v| v.key == f.vise)).map_or(0, |i| i + 1),
            vises,
            new_vise: false,
            parts: su.parts.as_ref().map_or([1, 1], |p| [p.nx, p.ny]).map(|n| n.to_string()),
            parts_gap: [t(gap(0)), t(gap(1))],
            parts_order: su.parts.as_ref().and_then(|p| cam::PartOrder::ALL.iter().position(|o| *o == p.order)).unwrap_or(0),
            parts_own_vise: su.parts.as_ref().is_some_and(|p| p.own_vise),
            blocks: su.fixture.as_ref().and_then(|f| f.blocks).map(t).unwrap_or_default(),
            vise_count: su.fixture.as_ref().map_or(0, |f| f.vises() - 1),
            vise_gap: t(su.fixture.as_ref().map_or(cam::fixture::DEFAULT_GAP, |f| f.gap)),
            vise_moved: [1, 2, 3].map(|i| {
                let m = su.fixture.as_ref().map_or([0.0, 0.0], |f| f.moved_of(i));
                [t(m[0]), t(m[1])]
            }),
            confirm_wide: false,
            wide_ok: false,
            name: su.name.clone(),
            up: cam::PartSide::ALL.iter().position(|s| *s == su.orientation.up).unwrap_or(0),
            turn: usize::from(su.orientation.turn % 4),
            prev: st.and_then(|c| c.previous_setup().cloned()),
            error: None,
        };
        // A fixed size starts at the model's size, as Fusion fills it in.
        if su.model_body.is_none()
            && let Some(e) = d.extent
        {
            d.size = e.size().map(t);
            d.diameter = t((2.0 * e.radius_xy * 1000.0).round() / 1000.0);
            d.length = t(e.size()[2]);
        }
        // 9.1: eine Datei von Update 9 (Überstand statt Distanzblöcke) zeigt die Blöcke, die sich
        // daraus ergeben.
        if let Some(f) = su.fixture.as_ref()
            && f.blocks.is_none()
            && f.overhang.abs() > 1e-9
            && let Some((_, pl)) = d.place_with(f.overhang)
        {
            d.blocks = t(pl.parallels);
        }
        d
    }

    /// 9.1: the chosen vise and where the stock would sit in it (table frame), for the hints.
    pub fn fixture_place(&self) -> Option<(cam::fixture::Vise, cam::fixture::Placement)> {
        self.place_with(0.0)
    }

    /// `overhang`: nur für eine Datei von Update 9, ohne Distanzblöcke.
    fn place_with(&self, overhang: f64) -> Option<(cam::fixture::Vise, cam::fixture::Placement)> {
        let v = self.vise()?;
        let mut size = self.stock_size()?;
        // 27: mehrere Teile: der Kasten um alle, oder je Teil ein Schraubstock.
        let mut grid = None;
        if let Some(q) = self.parts_value().ok().flatten() {
            size[0] += f64::from(q.nx - 1) * q.dx;
            size[1] += f64::from(q.ny - 1) * q.dy;
            grid = q.own_vise.then_some(cam::fixture::Grid { nx: q.nx, ny: q.ny, dx: q.dx, dy: q.dy });
        }
        let (count, gap, moved) = self.vises_value().unwrap_or((1, cam::fixture::DEFAULT_GAP, Vec::new()));
        let f = cam::fixture::FixtureSetup { blocks: self.blocks_value().ok().flatten(), overhang, count, gap, moved, grid, ..cam::fixture::FixtureSetup::new(&v.key) };
        let p = cam::fixture::place(&v, &f, size, self.table);
        Some((v, p))
    }

    /// 27: der gewählte Schraubstock.
    fn vise(&self) -> Option<cam::fixture::Vise> {
        self.fixture.checked_sub(1).and_then(|i| self.vises.get(i).cloned())
    }

    /// 27: die Auswahl neu lesen und `key` nehmen (gerade eingerichtet).
    pub fn take_vise(&mut self, key: &str) {
        self.vises = solidcraft_engine::cmd::vises::library();
        self.fixture = self.vises.iter().position(|v| v.key == key).map_or(0, |i| i + 1);
    }

    /// Größe eines Rohteils.
    fn stock_size(&self) -> Option<[f64; 3]> {
        let (min, max) = self.preview()?.0.bbox();
        Some([max[0] - min[0], max[1] - min[1], max[2] - min[2]])
    }

    /// 27: mehrere gleiche Teile wie eingetragen (`None`: nur eins).
    pub fn parts_value(&self) -> Result<Option<cam::Parts>, String> {
        let count = |k: usize| {
            let s = self.parts[k].trim();
            (if s.is_empty() { Some(1) } else { s.parse::<u32>().ok() })
                .filter(|n| (1..=cam::multi::MAX_PARTS).contains(n))
                .ok_or_else(|| format!("Mehrere Teile: Anzahl in {}: „{s}“ – eine ganze Zahl von 1 bis {}", ["X", "Y"][k], cam::multi::MAX_PARTS))
        };
        let (nx, ny) = (count(0)?, count(1)?);
        if nx * ny == 1 {
            return Ok(None);
        }
        let size = self.stock_size().ok_or("Mehrere Teile: erst Körper und Rohteil wählen.")?;
        let step = |k: usize, n: u32| {
            let s = self.parts_gap[k].trim().trim_end_matches("mm").trim();
            let gap = if s.is_empty() { Some(PARTS_GAP) } else { ui_kit::parse_number(s).filter(|g| g.is_finite() && *g >= 0.0) };
            match gap {
                Some(g) => Ok(size[k] + g),
                None if n == 1 => Ok(size[k]),
                None => Err(format!("Mehrere Teile: Lücke in {}: „{s}“ – 0 oder mehr mm", ["X", "Y"][k])),
            }
        };
        let mut p = cam::Parts::new(nx, ny, step(0, nx)?, step(1, ny)?);
        p.order = cam::PartOrder::ALL.get(self.parts_order).copied().unwrap_or_default();
        p.own_vise = self.parts_own_vise && self.fixture > 0;
        p.check(size)?;
        Ok(Some(p))
    }

    /// 17: Anzahl, Abstand und Versatz der Schraubstöcke wie eingetragen.
    fn vises_value(&self) -> Result<(u32, f64, Vec<[f64; 2]>), String> {
        let count = (self.vise_count + 1).min(cam::fixture::MAX_VISES as usize) as u32;
        let num = |s: &str, what: &str| -> Result<f64, String> {
            let v = s.trim().trim_end_matches("mm").trim();
            if v.is_empty() {
                return Ok(0.0);
            }
            ui_kit::parse_number(v).filter(|x| x.is_finite()).ok_or_else(|| format!("{what}: „{}“ – Zahl in mm", s.trim()))
        };
        let gap = if self.vise_gap.trim().is_empty() { cam::fixture::DEFAULT_GAP } else { num(&self.vise_gap, "Abstand")? };
        if gap < 0.0 {
            return Err("Abstand zwischen den Schraubstöcken: 0 oder mehr mm".into());
        }
        let mut moved = Vec::new();
        for (i, m) in self.vise_moved.iter().enumerate().take(count as usize - 1) {
            moved.push([num(&m[0], &format!("Schraubstock {} X", i + 2))?, num(&m[1], &format!("Schraubstock {} Y", i + 2))?]);
        }
        Ok((count, gap, moved))
    }

    /// 9.1: the typed block height (`None`: empty = flush with the jaws).
    fn blocks_value(&self) -> Result<Option<f64>, String> {
        let s = self.blocks.trim().trim_end_matches("mm").trim();
        if s.is_empty() {
            return Ok(None);
        }
        ui_kit::parse_number(s)
            .filter(|b| *b >= 0.0)
            .map(Some)
            .ok_or_else(|| format!("Distanzblöcke: „{}“ – Höhe in mm ab Spannboden, 0 oder mehr (leer = oben bündig)", self.blocks.trim()))
    }

    /// 14: wie das Teil in diesem Setup liegt.
    pub fn orientation(&self) -> cam::Orientation {
        cam::Orientation::new(cam::PartSide::ALL.get(self.up).copied().unwrap_or_default(), (self.turn % 4) as u8)
    }

    /// 16: Mitte des Modells (Welt) – darum dreht sich das Teil in der Ansicht.
    pub fn model_center(&self) -> Option<[f64; 3]> {
        self.extent.map(|e| [0, 1, 2].map(|k| (e.min[k] + e.max[k]) / 2.0))
    }

    /// 16: ein Punkt in den Richtungen des Setups (wie [`SetupDialog::preview`]) im Modellfenster:
    /// das Teil um seine Mitte gedreht, Tisch und Schraubstock stehen (wie nach OK).
    pub fn shown(&self, q: [f64; 3]) -> [f64; 3] {
        let o = self.orientation();
        match self.model_center() {
            Some(c) if !o.is_normal() => {
                let oc = o.apply(c);
                [q[0] - oc[0] + c[0], q[1] - oc[1] + c[1], q[2] - oc[2] + c[2]]
            }
            _ => q,
        }
    }

    /// 14: der Körper in den Richtungen des Setups.
    fn oriented_extent(&self) -> Option<cam::ModelExtent> {
        self.extent.map(|e| e.oriented(self.orientation()))
    }

    /// 14: das Rohteil (in den Richtungen des Setups) – „Aus vorherigem Setup“ vom Setup davor.
    fn stock_shape(&self, spec: &cam::StockSpec) -> Result<cam::StockShape, String> {
        if spec.mode == cam::StockMode::FromPrevious {
            return self
                .prev
                .as_ref()
                .map(|p| p.stock_in(self.orientation()))
                .ok_or_else(|| "Rohteil „Aus vorherigem Setup“: davor gibt es kein Setup. Im ersten Setup einen anderen Modus wählen.".to_string());
        }
        if spec.mode == cam::StockMode::FromSolid {
            if spec.solid.is_some() && spec.solid == self.model_body {
                return Err("Rohteil „Aus Körper“: das ist der Körper des Modells selbst – dann gibt es nichts abzutragen. Einen anderen Körper wählen.".into());
            }
            let e = spec.solid.as_ref().and_then(|b| self.solids.iter().find(|(n, _)| n == b)).map(|(_, e)| e.oriented(self.orientation()));
            return spec.resolve_solid(e.as_ref());
        }
        let e = self.oriented_extent().ok_or("Erst im Reiter Setup den Körper (Modell) wählen.")?;
        spec.resolve(&e)
    }

    fn origin_mode(&self) -> cam::OriginMode {
        cam::OriginMode::ALL.get(self.origin_mode).copied().unwrap_or_default()
    }

    fn stock_mode(&self) -> cam::StockMode {
        cam::StockMode::ALL.get(self.stock_mode).copied().unwrap_or_default()
    }

    /// The stock as typed. Errors name the field.
    fn spec(&self) -> Result<cam::StockSpec, String> {
        let n = |text: &str, label: &str| ui_kit::parse_number(text.trim().trim_end_matches("mm").trim()).ok_or_else(|| format!("{label}: „{}“ ist keine Zahl", text.trim()));
        Ok(cam::StockSpec {
            mode: self.stock_mode(),
            offset_mode: cam::OffsetMode::ALL.get(self.offset_mode).copied().unwrap_or_default(),
            side: n(&self.side, "Rohteilversatz seitlich")?,
            top: n(&self.top, "Rohteilversatz oben")?,
            bottom: n(&self.bottom, "Rohteilversatz unten")?,
            sides: {
                let mut e = [0.0; 6];
                for (k, what) in SIDE_LABELS.iter().enumerate() {
                    e[k] = n(&self.sides[k], what)?;
                }
                e
            },
            round_up: n(&self.round_up, "Aufrunden auf nächste(n/s)")?,
            size: [n(&self.size[0], "Rohteilbreite (X)")?, n(&self.size[1], "Rohteiltiefe (Y)")?, n(&self.size[2], "Rohteilhöhe (Z)")?],
            diameter: n(&self.diameter, "Durchmesser")?,
            length: n(&self.length, "Länge")?,
            inner_diameter: n(&self.inner_diameter, "Innendurchmesser")?,
            above_model: n(&self.above_model, "Versatz Oberkante")?,
            solid: self.solid.clone(),
        })
    }

    fn origin(&self) -> cam::OriginSpec {
        cam::OriginSpec { mode: self.origin_mode(), point: self.point, at: self.at }
    }

    /// Stock and origin as they would be after OK, in model coordinates.
    /// 14: in den Richtungen des Setups (gewendet: mit [`SetupDialog::orientation`] zurück aufs
    /// Modell drehen).
    pub fn preview(&self) -> Option<(cam::StockShape, [f64; 3])> {
        let e = self.oriented_extent()?;
        let shape = self.stock_shape(&self.spec().ok()?).ok()?;
        Some((shape, self.origin().resolve_turned(&shape, &e, self.orientation())))
    }

    /// The box whose points the origin can be put on, in model coordinates.
    fn point_box(&self) -> Option<([f64; 3], [f64; 3])> {
        match self.origin_mode() {
            cam::OriginMode::ModelOrigin => None,
            cam::OriginMode::StockBoxPoint => self.preview().map(|(s, _)| s.bbox()),
            cam::OriginMode::ModelBoxPoint => self.oriented_extent().map(|e| (e.min, e.max)),
            cam::OriginMode::SelectedPoint => None,
        }
    }

    /// `cam.setup`'s parameters for OK.
    pub fn params(&self) -> Result<Value, String> {
        let body = self.model_body.clone().ok_or("Modell: erst einen Körper anklicken.")?;
        if self.origin_mode() == cam::OriginMode::SelectedPoint && self.at.is_none() {
            return Err("Ursprung „Ausgewählter Punkt“: erst eine Ecke oder Kante am Modell anklicken.".into());
        }
        let spec = self.spec()?;
        if self.extent.is_some() {
            self.stock_shape(&spec)?;
        }
        let number: u64 = self.number.trim().parse().map_err(|_| format!("Programmname/-nummer: „{}“ – bitte eine Nummer wie 1001 (Mach4 braucht eine Zahl)", self.number.trim()))?;
        let wcs_call: u64 = self.wcs_call.trim().parse().ok().filter(|c| *c <= 6).ok_or_else(|| format!("WKS-Aufruf: „{}“ – 0 bis 6 (0 und 1 = G54, 2 = G55 …)", self.wcs_call.trim()))?;
        Ok(json!({
            "body": body,
            "stock": {
                "mode": spec.mode.key(),
                "offset_mode": spec.offset_mode.key(),
                "sides": spec.sides,
                "side": spec.side, "top": spec.top, "bottom": spec.bottom, "round_up": spec.round_up,
                "size": spec.size, "diameter": spec.diameter, "length": spec.length,
                "inner_diameter": spec.inner_diameter, "above_model": spec.above_model,
                "solid": spec.solid,
            },
            "origin": {"mode": self.origin_mode().key(), "point": self.point, "at": self.at},
            "orientation": self.orientation().key(),
            "number": number,
            "comment": self.comment.trim(),
            "wcs_call": wcs_call,
            "material": self.material.checked_sub(1).and_then(|i| cam::Material::ALL.get(i)).map(|m| m.key()),
            "multiple_wcs": self.multiple_wcs,
            "fixture": self.fixture_params()?,
            "parts": self.parts_value()?.map(|p| json!({"nx": p.nx, "ny": p.ny, "dx": p.dx, "dy": p.dy, "order": if p.order == cam::PartOrder::ByPart { "by_part" } else { "by_tool" }, "own_vise": p.own_vise})),
        }))
    }

    /// 9: `null` or {vise, blocks}; the place on the table stays as aligned.
    fn fixture_params(&self) -> Result<Value, String> {
        let Some(v) = self.vise() else { return Ok(Value::Null) };
        let (count, gap, moved) = self.vises_value()?;
        Ok(match self.blocks_value()? {
            Some(b) => json!({"vise": v.key, "blocks": b, "count": count, "gap": gap, "moved": moved}),
            None => json!({"vise": v.key, "blocks": null, "overhang": 0.0, "count": count, "gap": gap, "moved": moved}),
        })
    }

    /// 27: Schraubstock, Distanzblöcke und Teile in `su` so, wie sie hier gerade eingestellt sind:
    /// für das Bild, solange der Dialog offen ist. Was noch nicht stimmt, bleibt wie im Setup.
    pub fn show_in(&self, su: &mut cam::Setup) {
        let saved = su.fixture.take();
        su.fixture = self.vise().map(|v| {
            let mut f = saved.filter(|f| f.vise == v.key).unwrap_or_else(|| cam::fixture::FixtureSetup::new(&v.key));
            if let Ok(blocks) = self.blocks_value() {
                (f.blocks, f.overhang) = (blocks, 0.0);
            }
            if let Ok((count, gap, moved)) = self.vises_value() {
                (f.count, f.gap, f.moved) = (count, gap, moved);
            }
            f.own = cam::fixture::by_key(&v.key).is_none().then(|| Box::new(v));
            f
        });
        if let Ok(parts) = self.parts_value() {
            su.parts = parts;
        }
    }

    /// 27: „Ausrichten“ hat neue Distanzblöcke eingetragen, während der Dialog offen ist.
    pub fn aligned(&mut self, fixture: &Value) {
        if let Some(b) = fixture["blocks"].as_f64() {
            self.blocks = t(b);
        }
    }

    /// 9.1: the stock is wider than the vise opens (Y).
    fn too_wide(&self) -> Option<(f64, f64)> {
        let (v, _) = self.fixture_place()?;
        // 27: mehrere Teile hintereinander in einem Schraubstock zählen zusammen.
        let parts = self.parts_value().ok().flatten().filter(|p| !p.own_vise);
        let w = self.stock_size()?[1] + parts.map_or(0.0, |p| f64::from(p.ny - 1) * p.dy);
        (w > v.max_open + 1e-6).then_some((w, v.max_open))
    }

    /// Take the body of a picked item while „Modell“ waits for one.
    pub fn take_selection(&mut self, app: &SolveApp) {
        if self.picking == Picking::Point {
            self.take_point(app);
            return;
        }
        if self.picking == Picking::UpFace {
            self.take_up_face(app);
            return;
        }
        if self.picking != Picking::Model {
            return;
        }
        let picked = app.session.selection.iter().find_map(|s| match s {
            solidcraft_engine::Sel::Body { name } => Some(name.clone()),
            solidcraft_engine::Sel::Face { body, .. } | solidcraft_engine::Sel::Edge { body, .. } | solidcraft_engine::Sel::Vertex { body, .. } => Some(body.clone()),
            _ => None,
        });
        if let Some(b) = picked {
            self.extent = extent(app, &b);
            self.model_body = Some(b);
            self.picking = Picking::BoxPoint;
        }
    }
}

impl SetupDialog {
    /// 17 Teil 4: Lage per Flächenklick (Fusion: Z-Achse über eine Fläche) – die angeklickte
    /// ebene Fläche zeigt nach oben. Nur Flächen, die in eine Achsrichtung zeigen (die 6 Seiten).
    fn take_up_face(&mut self, app: &SolveApp) {
        let Some(sel) = app.session.selection.iter().find(|s| matches!(s, solidcraft_engine::Sel::Face { .. })) else { return };
        let key = format!("{sel:?}");
        if self.last_sel.as_deref() == Some(key.as_str()) {
            return;
        }
        self.last_sel = Some(key);
        let solidcraft_engine::Sel::Face { body, index, .. } = sel else { return };
        let st = crate::open_meshing::session_world(&app.session);
        let normal = st.body(body).and_then(|b| solidcraft_engine::kernel::guard("face for the setup", || Ok(solidcraft_engine::kernel::face_surface(&b.body, *index))).ok().flatten());
        let Some(solidcraft_engine::kernel::FaceSurface::Plane { normal, .. }) = normal else {
            self.error = Some("Lage per Fläche: bitte eine ebene Fläche anklicken.".into());
            return;
        };
        match cam::PartSide::from_normal([normal.x, normal.y, normal.z]) {
            Some(side) => {
                self.up = cam::PartSide::ALL.iter().position(|s| *s == side).unwrap_or(0);
                self.picking = Picking::None;
                self.error = None;
            }
            None => self.error = Some("Diese Fläche steht schräg. Nach oben legen geht mit Flächen, die gerade nach oben, unten, vorne, hinten, links oder rechts zeigen.".into()),
        }
    }

    /// 17 Teil 4: „Ausgewählter Punkt“ wie Fusion – eine Ecke (Endpunkt einer Kante), eine
    /// Kreis- oder Bogenkante (ihre Mitte) oder eine gerade Kante (das nähere Ende oder die
    /// Mitte, je nachdem, wo geklickt wurde).
    fn take_point(&mut self, app: &SolveApp) {
        let Some(sel) = app.session.selection.iter().find(|s| matches!(s, solidcraft_engine::Sel::Vertex { .. } | solidcraft_engine::Sel::Edge { .. } | solidcraft_engine::Sel::Face { .. })) else {
            return;
        };
        let key = format!("{sel:?}");
        if self.last_sel.as_deref() == Some(key.as_str()) {
            return;
        }
        self.last_sel = Some(key);
        let picked = match sel {
            solidcraft_engine::Sel::Vertex { point, .. } => Some(([point.x, point.y, point.z], "Ecke".to_string())),
            solidcraft_engine::Sel::Edge { body, index, point } => match crate::dialogs::edge_circle(&app.session, body, *index) {
                Some((c, _, r)) => Some(([c.x, c.y, c.z], format!("Kreismitte Ø{}", t(2.0 * r)))),
                None => app.session.world_state().ok().and_then(|w| {
                    let mesh = w.body(body)?.mesh();
                    let e: Vec<[f64; 3]> = mesh.edges.get(*index)?.iter().map(|p| [p.x, p.y, p.z]).collect();
                    let (q, what) = cam::pick::point_on_edge(&e, [point.x, point.y, point.z])?;
                    Some((q, what.to_string()))
                }),
            },
            _ => {
                self.error = Some("Ausgewählter Punkt: bitte eine Ecke oder Kante anklicken (keine Fläche).".into());
                return;
            }
        };
        match picked {
            Some((q, what)) => {
                self.at = Some(q);
                self.at_label = format!("{what} · X {} Y {} Z {}", t(q[0]), t(q[1]), t(q[2]));
                self.picking = Picking::None;
                self.error = None;
            }
            None => self.error = Some("Diese Kante gibt keinen Punkt her – eine Ecke anklicken.".into()),
        }
    }
}

/// A tab head: small own icon (not Fusion's) and the name; the open tab underlined.
fn tab_head(ui: &mut egui::Ui, open: bool, icon: Tab, label: &str) -> bool {
    let font = egui::FontId::proportional(13.0);
    let ink = ui.visuals().text_color();
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, ink);
    let size = vec2(22.0 + galley.size().x + 12.0, 26.0);
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
    let p = ui.painter();
    if open || r.hovered() {
        p.rect_filled(rect, 3.0, ui.visuals().widgets.hovered.weak_bg_fill.gamma_multiply(if open { 1.0 } else { 0.5 }));
    }
    if open {
        p.line_segment([rect.left_bottom() + vec2(2.0, -1.0), rect.right_bottom() + vec2(-2.0, -1.0)], Stroke::new(2.0, Color32::from_rgb(40, 130, 255)));
    }
    let c = pos2(rect.left() + 13.0, rect.center().y);
    match icon {
        Tab::Setup => {
            // Box with a corner arrow: the work coordinate system.
            p.rect_stroke(egui::Rect::from_center_size(c + vec2(1.0, 1.0), vec2(9.0, 9.0)), 1.0, Stroke::new(1.2, Color32::from_rgb(40, 130, 255)), egui::StrokeKind::Middle);
            p.line_segment([c + vec2(-4.0, 6.0), c + vec2(-4.0, -6.0)], Stroke::new(1.4, Color32::from_rgb(60, 110, 220)));
            p.line_segment([c + vec2(-4.0, 6.0), c + vec2(7.0, 6.0)], Stroke::new(1.4, Color32::from_rgb(210, 60, 50)));
        }
        Tab::Stock => {
            // Stock: a yellow block.
            let pts = vec![c + vec2(-6.0, -2.0), c + vec2(1.0, -6.0), c + vec2(7.0, -3.0), c + vec2(7.0, 4.0), c + vec2(0.0, 7.0), c + vec2(-6.0, 4.0)];
            p.add(egui::Shape::convex_polygon(pts, Color32::from_rgb(235, 190, 60), Stroke::new(1.0, Color32::from_rgb(150, 110, 20))));
        }
        Tab::Post => {
            // A sheet with lines: the program.
            let r = egui::Rect::from_center_size(c, vec2(11.0, 13.0));
            p.rect(r, 1.0, Color32::WHITE, Stroke::new(1.0, Color32::from_rgb(40, 130, 255)), egui::StrokeKind::Middle);
            for i in 0..3 {
                let y = r.top() + 3.5 + 3.0 * i as f32;
                p.line_segment([pos2(r.left() + 2.5, y), pos2(r.right() - 2.5, y)], Stroke::new(1.0, Color32::from_rgb(40, 130, 255)));
            }
        }
    }
    p.galley(pos2(rect.left() + 24.0, rect.center().y - galley.size().y / 2.0), galley, ink);
    r.clicked()
}

fn num_row(ui: &mut egui::Ui, label: &str, value: &mut String, unit: &str) -> bool {
    ui_kit::row(ui, label, |ui| {
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 30.0).max(40.0);
            let r = ui.add(egui::TextEdit::singleline(value).desired_width(w));
            ui.weak(unit);
            r.changed()
        })
        .inner
    })
}

/// 9.1: die sechs Felder von „Rohteil auf allen Seiten hinzufügen“ (wie Fusion).
const SIDE_LABELS: [&str; 6] = ["Rohteilversatz −X", "Rohteilversatz +X", "Rohteilversatz −Y", "Rohteilversatz +Y", "Rohteilversatz −Z", "Rohteilversatz +Z"];

fn shown_row(ui: &mut egui::Ui, label: &str, value: &str) {
    ui_kit::row(ui, label, |ui| ui.label(value));
}

/// A selection field like Fusion's: arrow, what is picked, × to clear; blue while it waits.
fn pick_field(ui: &mut egui::Ui, active: bool, text: &str, clear: bool) -> (bool, bool) {
    let mut cleared = false;
    let clicked = ui
        .horizontal(|ui| {
            let fill = if active { Color32::from_rgb(40, 130, 255) } else { ui.visuals().widgets.inactive.weak_bg_fill };
            let ink = if active { Color32::WHITE } else { ui.visuals().text_color() };
            let b = ui.add(egui::Button::new(egui::RichText::new(format!("↖ {text}")).color(ink)).fill(fill));
            if clear && ui.small_button("×").on_hover_text("Auswahl entfernen").clicked() {
                cleared = true;
            }
            b.clicked()
        })
        .inner;
    (clicked, cleared)
}

/// The dialog. Returns `Some(params)` on OK, `Some(Null)` on Abbrechen/close, `None` while open.
pub fn show(ctx: &egui::Context, app: &SolveApp, d: &mut SetupDialog) -> Option<Value> {
    d.take_selection(app);
    let screen = crate::manufacture_panel::screen(app, ctx);
    let title = format!("SETUP : {}", d.name.to_uppercase());
    let room = crate::manufacture_panel::room_below(ctx, screen.top().max(150.0) + 2.0);
    let mut result = None;
    let (closed, action) = ui_kit::Window::new(egui::Id::unique("solidjak_setup_dialog"), "box", &title)
        .cards(1.75)
        // 9.3 (Punkt 14): rechts angedockt wie Fusion – bündig am rechten Rand des 3D-Fensters.
        .anchor(egui::Align2::RIGHT_TOP, vec2(-(ctx.content_rect().right() - screen.right()).max(0.0) - 2.0, screen.top().max(150.0) + 2.0))
        // 28: Mit Schraubstock ist der Inhalt höher als der Bildschirm: er rollt.
        .max_body_height(room)
        .fields()
        .actions("OK", "Abbrechen", None)
        .show(ctx, true, |ui| {
            ui.horizontal(|ui| {
                for (tab, label) in [(Tab::Setup, "Setup"), (Tab::Stock, "Rohteil"), (Tab::Post, "Postprozess")] {
                    if tab_head(ui, d.tab == tab, tab, label) {
                        d.tab = tab;
                    }
                }
            });
            ui.separator();
            // Die Reiter bleiben stehen, darunter rollt es, bei jedem Öffnen und jedem Reiter von oben.
            crate::manufacture_panel::from_top(ui, ("cam_setup", d.tab as u8)).max_height(room - 50.0).auto_shrink([false, true]).show(ui, |ui| {
                if let Some(e) = &d.error {
                    ui_kit::text(ui, e, ui_kit::Text::Error("cam_setup_error"));
                }
                match d.tab {
                    Tab::Setup => tab_setup(ui, app, d),
                    Tab::Stock => tab_stock(ui, d),
                    Tab::Post => tab_post(ui, d),
                }
            });
        });
    // 9.1: Rohteil zu breit → nachfragen, mit „Trotzdem verwenden“.
    if d.confirm_wide {
        let (w, open) = d.too_wide().unwrap_or((0.0, 0.0));
        let mut answer = None;
        egui::Window::new("Rohteil zu breit für den Schraubstock")
            .id(egui::Id::unique("solidjak_setup_too_wide"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label(format!(
                    "Das Rohteil ist in Y {} mm breit, der Schraubstock öffnet nur {} mm.",
                    cam::fixture::de_mm(w),
                    cam::fixture::de_mm(open)
                ));
                ui.label("Trotzdem verwenden? Der Hinweis bleibt dann klein im Setup und in der Simulation stehen.");
                ui.horizontal(|ui| {
                    if ui.button("Trotzdem verwenden").clicked() {
                        answer = Some(true);
                    }
                    if ui.button("Abbrechen").clicked() {
                        answer = Some(false);
                    }
                });
            });
        match answer {
            Some(true) => {
                d.confirm_wide = false;
                d.wide_ok = true;
                match d.params() {
                    Ok(v) => return Some(v),
                    Err(e) => d.error = Some(e),
                }
            }
            Some(false) => d.confirm_wide = false,
            None => {}
        }
    }
    match action {
        ui_kit::Action::Ok if !d.wide_ok && d.too_wide().is_some() => d.confirm_wide = true,
        ui_kit::Action::Ok => match d.params() {
            Ok(v) => result = Some(v),
            Err(e) => d.error = Some(e),
        },
        ui_kit::Action::Cancel => result = Some(Value::Null),
        _ if closed => result = Some(Value::Null),
        _ => {}
    }
    result
}

fn tab_setup(ui: &mut egui::Ui, app: &SolveApp, d: &mut SetupDialog) {
    ui_kit::section(ui, "cam_setup_machine", "Maschine", true, |ui| {
        ui_kit::row(ui, "Maschine", |ui| {
            let name = app.session.cam.as_ref().map_or_else(|| "JAK Fräse".to_string(), |c| c.program.machine.name.clone());
            ui.label(name).on_hover_text("Maschine ändern: VERWALTEN ▾ → Maschinenbibliothek");
        });
    });
    ui_kit::section(ui, "cam_setup_setup", "Setup", true, |ui| {
        let mut op = 0usize;
        ui_kit::choice_row(ui, "Operationstyp", "cam_setup_optype", &mut op, &["Fräsen"]);
    });
    ui_kit::section(ui, "cam_setup_wcs", "Werkstück-Koordinatensystem (WKS)", true, |ui| {
        // 14/16: Lage des Teils im Schraubstock (Fusion stellt das über die WKS-Achsen ein):
        // welche Seite oben liegt, dann um Z gedreht – alle 24 Lagen.
        let labels: Vec<&str> = cam::PartSide::ALL.iter().map(|s| s.label()).collect();
        ui_kit::choice_row(ui, "Oben liegt", "cam_setup_orient", &mut d.up, &labels);
        // 17 Teil 4: oder die Fläche am Modell anklicken, die nach oben soll.
        ui_kit::row(ui, "", |ui| {
            let (clicked, _) = pick_field(ui, d.picking == Picking::UpFace, "Fläche nach oben anklicken", false);
            if clicked {
                d.picking = if d.picking == Picking::UpFace { Picking::None } else { Picking::UpFace };
                d.last_sel = app.session.selection.first().map(|s| format!("{s:?}"));
            }
        });
        ui_kit::choice_row(ui, "Drehen um Z", "cam_setup_turn", &mut d.turn, &["0°", "90°", "180°", "270°"]);
        let o = d.orientation();
        if !o.is_normal() {
            let mut hint = format!(
                "{}. Tisch und Schraubstock bleiben stehen, das Teil liegt so gedreht darin; X/Y/Z des Werkstücks wie an der Maschine. Genauso an der Fräse einspannen und den Nullpunkt neu antasten.",
                o.label()
            );
            if !o.keeps_z() {
                hint.push_str(" Auf der Seite: übernimmt das Rohteil aus dem Setup davor, sieht die Simulation nur, was von oben und unten frei ist – Taschen, die jetzt seitlich liegen, nicht.");
            }
            ui_kit::text(ui, &hint, ui_kit::Text::Hint("cam_setup_orient_hint"));
        }
        let labels: Vec<&str> = cam::OriginMode::ALL.iter().map(|m| m.label()).collect();
        let before = d.origin_mode;
        ui_kit::choice_row(ui, "Ursprung", "cam_setup_origin", &mut d.origin_mode, &labels);
        if d.origin_mode != before {
            d.picking = match d.origin_mode() {
                cam::OriginMode::ModelOrigin => Picking::None,
                cam::OriginMode::SelectedPoint => Picking::Point,
                _ => Picking::BoxPoint,
            };
            d.last_sel = app.session.selection.first().map(|s| format!("{s:?}"));
        }
        if d.origin_mode() == cam::OriginMode::SelectedPoint {
            // 17 Teil 4: Ecke oder Kante am Modell.
            ui_kit::row(ui, "Punkt", |ui| {
                let text = if d.at.is_some() { d.at_label.clone() } else { "Punkt".to_string() };
                let (clicked, cleared) = pick_field(ui, d.picking == Picking::Point, &text, d.at.is_some());
                if clicked {
                    d.picking = if d.picking == Picking::Point { Picking::None } else { Picking::Point };
                    d.last_sel = app.session.selection.first().map(|s| format!("{s:?}"));
                }
                if cleared {
                    d.at = None;
                    d.picking = Picking::Point;
                }
            });
            if d.picking == Picking::Point {
                ui_kit::text(
                    ui,
                    "Am Modell anklicken: eine Ecke, eine Kreis-/Bogenkante (= ihre Mitte) oder eine gerade Kante (= das nähere Ende oder ihre Mitte).",
                    ui_kit::Text::Hint("cam_setup_point_hint"),
                );
            }
        } else if d.origin_mode() != cam::OriginMode::ModelOrigin {
            let label = if d.origin_mode() == cam::OriginMode::StockBoxPoint { "Punkt auf Rohteil" } else { "Punkt auf Modell" };
            ui_kit::row(ui, label, |ui| {
                let text = format!("Punkt auf Box · {}", cam::stock::box_point_label(d.point));
                let (clicked, _) = pick_field(ui, d.picking == Picking::BoxPoint, &text, false);
                if clicked {
                    d.picking = if d.picking == Picking::BoxPoint { Picking::None } else { Picking::BoxPoint };
                }
            });
            if d.picking == Picking::BoxPoint {
                ui_kit::text(ui, "Einen der Punkte am Rohteil im 3D-Fenster anklicken.", ui_kit::Text::Hint("cam_setup_pick_hint"));
            }
        }
        let mut access = false;
        ui_kit::row(ui, "Zugänglichkeitsanalyse", |ui| {
            ui.add_enabled(false, egui::Checkbox::without_text(&mut access)).on_disabled_hover_text("Kommt später (mit der 5-Achs-Erweiterung)");
        });
    });
    ui_kit::section(ui, "cam_setup_model", "Modell", true, |ui| {
        ui_kit::row(ui, "Modell", |ui| {
            let text = d.model_body.clone().map_or_else(|| "Körper".to_string(), |b| format!("Körper · {b}"));
            let (clicked, cleared) = pick_field(ui, d.picking == Picking::Model, &text, d.model_body.is_some());
            if clicked {
                d.picking = Picking::Model;
            }
            if cleared {
                d.model_body = None;
                d.extent = None;
                d.picking = Picking::Model;
            }
        });
        if d.picking == Picking::Model {
            ui_kit::text(ui, "Den Körper im 3D-Fenster anklicken.", ui_kit::Text::Hint("cam_setup_model_hint"));
        }
    });
    ui_kit::section(ui, "cam_setup_fixture", "Spannmittel", true, |ui| {
        let mut labels = vec!["Keins".to_string()];
        labels.extend(d.vises.iter().map(|v| v.name.clone()));
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        ui_kit::choice_row(ui, "Spannmittel", "cam_setup_fixture_choice", &mut d.fixture, &labels);
        if ui.button("Eigenen Schraubstock einrichten …").on_hover_text("Schritt für Schritt: Maße eintragen oder am 3D-Modell die Backen anklicken. Er steht danach in dieser Auswahl.").clicked() {
            d.new_vise = true;
        }
        if d.fixture > 0 {
            // 17: mehrere Schraubstöcke für lange Platten.
            ui_kit::choice_row(ui, "Anzahl", "cam_setup_vise_count", &mut d.vise_count, &["1 Schraubstock", "2 Schraubstöcke", "3 Schraubstöcke", "4 Schraubstöcke"]);
            if d.vise_count > 0 {
                num_row(ui, "Abstand zwischen den Stöcken", &mut d.vise_gap, "mm");
                for i in 0..d.vise_count.min(3) {
                    num_row(ui, &format!("Schraubstock {} versetzen X", i + 2), &mut d.vise_moved[i][0], "mm");
                    num_row(ui, &format!("Schraubstock {} versetzen Y", i + 2), &mut d.vise_moved[i][1], "mm");
                }
                if let Err(e) = d.vises_value() {
                    ui_kit::text(ui, &e, ui_kit::Text::Error("cam_setup_vise_error"));
                }
                ui_kit::text(
                    ui,
                    "Die Schraubstöcke stehen in einer Linie entlang X (Backen in einer Flucht), das Rohteil mittig über alle. Abstand = Luft zwischen zwei Stöcken. Versetzen verschiebt nur diesen einen Stock (0 = in der Linie).",
                    ui_kit::Text::Hint("cam_setup_vise_hint"),
                );
            }
            num_row(ui, "Distanzblöcke (Höhe)", &mut d.blocks, "mm");
            match (d.blocks_value(), d.fixture_place()) {
                (Err(e), _) => {
                    ui_kit::text(ui, &e, ui_kit::Text::Error("cam_setup_blocks_error"));
                }
                (Ok(b), Some((_, p))) => {
                    if b.is_none() {
                        shown_row(ui, "Distanzblöcke (bündig)", &mm(p.parallels));
                    }
                    shown_row(ui, "Gespannt (in den Backen)", &mm(p.clamped));
                    shown_row(ui, "Überstand über den Backen", &mm(p.overhang));
                    for w in &p.warnings {
                        ui_kit::text(ui, &format!("⚠ {w}"), ui_kit::Text::Error("cam_setup_fixture_warning"));
                    }
                }
                (Ok(_), None) => {}
            }
            ui_kit::text(
                ui,
                "Distanzblöcke: Höhe ab Spannboden (Boden zwischen den Backen) bis Unterkante Rohteil, 0 = ohne Blöcke, leer = oben bündig. Schraubstock steht erst mittig auf dem Tisch, Rohteil an der festen Backe (hinten). Ausrichten: Rechtsklick auf Schraubstock oder Rohteil.",
                ui_kit::Text::Hint("cam_setup_fixture_hint"),
            );
        }
    });
}

fn tab_stock(ui: &mut egui::Ui, d: &mut SetupDialog) {
    ui_kit::section(ui, "cam_stock_stock", "Rohteil", true, |ui| {
        ui_kit::choice_row(ui, "Material", "cam_stock_material", &mut d.material, &material_labels());
        let labels: Vec<&str> = cam::StockMode::ALL.iter().map(|m| m.label()).collect();
        ui_kit::choice_row(ui, "Modus", "cam_stock_mode", &mut d.stock_mode, &labels);
        let mode = d.stock_mode();
        if mode == cam::StockMode::FromPrevious {
            ui_kit::text(
                ui,
                "Das Rohteil von Setup davor, gewendet wie im Reiter Setup eingestellt. Was dort weggefräst wurde, zeigt die Simulation.",
                ui_kit::Text::Hint("cam_stock_prev_hint"),
            );
        } else if mode == cam::StockMode::FromSolid {
            // 17 Teil 4: ein anderer Körper der Konstruktion ist das Rohteil.
            let names: Vec<String> = d.solids.iter().map(|(n, _)| n.clone()).filter(|n| Some(n) != d.model_body.as_ref()).collect();
            let mut labels = vec!["– Körper wählen –".to_string()];
            labels.extend(names.iter().cloned());
            let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
            let mut k = d.solid.as_ref().and_then(|b| names.iter().position(|n| n == b)).map_or(0, |i| i + 1);
            ui_kit::choice_row(ui, "Rohteil-Körper", "cam_stock_solid", &mut k, &labels);
            d.solid = k.checked_sub(1).and_then(|i| names.get(i).cloned());
            if names.is_empty() {
                ui_kit::text(ui, "Es gibt außer dem Modell keinen Körper. Erst im Konstruieren einen Körper für das Rohteil anlegen (z. B. Gussteil oder gesägter Rohling).", ui_kit::Text::Error("cam_stock_solid_none"));
            }
            ui_kit::text(
                ui,
                "Der Körper ist das Rohteil, ohne Aufmaß – z. B. ein Gussteil, ein gesägter Rohling oder ein schon gefrästes Teil. Die Bearbeitungen rechnen mit seinem Kasten (Rohteilrahmen), die Simulation mit seiner Form. Tipp: den Rohteil-Körper im Browser ausblenden, sonst verdeckt er das Teil.",
                ui_kit::Text::Hint("cam_stock_solid_hint"),
            );
        } else if mode.relative() {
            let labels: Vec<&str> = cam::OffsetMode::ALL.iter().map(|m| m.label()).collect();
            ui_kit::choice_row(ui, "Modus Rohteilversatz", "cam_stock_offset_mode", &mut d.offset_mode, &labels);
            match cam::OffsetMode::ALL.get(d.offset_mode).copied().unwrap_or_default() {
                cam::OffsetMode::None => {}
                cam::OffsetMode::SidesAndTopBottom => {
                    num_row(ui, "Rohteilversatz seitlich", &mut d.side, "mm");
                    num_row(ui, "Rohteilversatz oben", &mut d.top, "mm");
                    num_row(ui, "Rohteilversatz unten", &mut d.bottom, "mm");
                }
                cam::OffsetMode::AllSides => {
                    for (k, label) in SIDE_LABELS.iter().enumerate() {
                        num_row(ui, label, &mut d.sides[k], "mm");
                    }
                }
            }
            num_row(ui, "Aufrunden auf nächste(n/s)", &mut d.round_up, "mm");
        } else {
            match mode {
                cam::StockMode::FixedBox => {
                    num_row(ui, "Breite (X)", &mut d.size[0], "mm");
                    num_row(ui, "Tiefe (Y)", &mut d.size[1], "mm");
                    num_row(ui, "Höhe (Z)", &mut d.size[2], "mm");
                }
                _ => {
                    num_row(ui, "Durchmesser", &mut d.diameter, "mm");
                    num_row(ui, "Länge (Z)", &mut d.length, "mm");
                }
            }
            num_row(ui, "Versatz Oberkante über Modell", &mut d.above_model, "mm");
            ui_kit::text(ui, "Mittig auf dem Modell (X/Y).", ui_kit::Text::Hint("cam_stock_fixed_hint"));
        }
        if mode.tube() {
            num_row(ui, "Innendurchmesser", &mut d.inner_diameter, "mm");
        }
        if mode.round() {
            ui_kit::text(ui, "Zylinder/Rohr stehen auf der Z-Achse. Die Bearbeitungen rechnen mit dem Quader darum, die Simulation mit der runden Form.", ui_kit::Text::Hint("cam_stock_round_hint"));
        }
    });
    parts_section(ui, d);
    ui_kit::section(ui, "cam_stock_dims", "Rohteilbemaßungen", true, |ui| {
        let spec = match (d.spec(), d.extent) {
            (Err(e), _) => {
                ui_kit::text(ui, &e, ui_kit::Text::Error("cam_stock_dims_error"));
                return;
            }
            (Ok(_), None) => {
                ui_kit::text(ui, "Erst im Reiter Setup den Körper (Modell) wählen.", ui_kit::Text::Hint("cam_stock_no_model"));
                return;
            }
            (Ok(spec), Some(_)) => d.stock_shape(&spec),
        };
        match spec {
            Err(err) => {
                ui_kit::text(ui, &err, ui_kit::Text::Error("cam_stock_dims_error"));
            }
            Ok(cam::StockShape::Box { min, max }) => {
                shown_row(ui, "Rohteilbreite (X)", &mm(max[0] - min[0]));
                shown_row(ui, "Rohteiltiefe (Y)", &mm(max[1] - min[1]));
                shown_row(ui, "Rohteilhöhe (Z)", &mm(max[2] - min[2]));
            }
            Ok(cam::StockShape::Cylinder { radius, z0, z1, .. }) => {
                shown_row(ui, "Rohteildurchmesser", &mm(2.0 * radius));
                shown_row(ui, "Rohteillänge (Z)", &mm(z1 - z0));
            }
            Ok(cam::StockShape::Tube { radius, inner_radius, z0, z1, .. }) => {
                shown_row(ui, "Rohteildurchmesser", &mm(2.0 * radius));
                shown_row(ui, "Innendurchmesser", &mm(2.0 * inner_radius));
                shown_row(ui, "Rohteillänge (Z)", &mm(z1 - z0));
            }
        }
    });
}

/// 27: „Mehrere gleiche Teile“ in einem Programm.
fn parts_section(ui: &mut egui::Ui, d: &mut SetupDialog) {
    ui_kit::section(ui, "cam_stock_parts", "Mehrere gleiche Teile", true, |ui| {
        num_row(ui, "Anzahl nebeneinander (X)", &mut d.parts[0], "");
        num_row(ui, "Anzahl hintereinander (Y)", &mut d.parts[1], "");
        let many = |s: &str| s.trim().parse::<u32>().is_ok_and(|n| n > 1);
        let (x, y) = (many(&d.parts[0]), many(&d.parts[1]));
        if !x && !y {
            match d.parts_value() {
                Err(e) => ui_kit::text(ui, &e, ui_kit::Text::Error("cam_stock_parts_error")),
                Ok(_) => ui_kit::text(ui, "Für eine Serie: hier die Stückzahl eintragen. Programmiert wird nur ein Teil, die anderen fräst dasselbe Programm mit.", ui_kit::Text::Hint("cam_stock_parts_one")),
            };
            return;
        }
        if x {
            num_row(ui, "Lücke zwischen Rohteilen (X)", &mut d.parts_gap[0], "mm");
        }
        if y {
            num_row(ui, "Lücke zwischen Rohteilen (Y)", &mut d.parts_gap[1], "mm");
        }
        let labels: Vec<&str> = cam::PartOrder::ALL.iter().map(|o| o.label().split(" (").next().unwrap_or_default()).collect();
        ui_kit::choice_row(ui, "Reihenfolge", "cam_stock_parts_order", &mut d.parts_order, &labels);
        if d.fixture > 0 {
            ui_kit::row(ui, "Schraubstock je Teil", |ui| ui.add(egui::Checkbox::without_text(&mut d.parts_own_vise)))
                .on_hover_text("Aus: alle Teile liegen zusammen im Schraubstock des Setups. An: jedes Teil hat seinen eigenen, gleich gebauten Schraubstock.");
        }
        match (d.parts_value(), d.stock_size()) {
            (Err(e), _) => {
                ui_kit::text(ui, &e, ui_kit::Text::Error("cam_stock_parts_error"));
            }
            (Ok(Some(p)), Some(size)) => {
                shown_row(ui, "Stückzahl", &format!("{} Teile", p.count()));
                if x {
                    shown_row(ui, "Von Teil zu Teil (X)", &mm(p.dx));
                }
                if y {
                    shown_row(ui, "Von Teil zu Teil (Y)", &mm(p.dy));
                }
                shown_row(ui, "Platz für alle (X × Y)", &format!("{} × {} mm", t(size[0] + f64::from(p.nx - 1) * p.dx), t(size[1] + f64::from(p.ny - 1) * p.dy)));
            }
            _ => {}
        }
        ui_kit::text(
            ui,
            "Teil 1 liegt vorne links, die anderen rechts davon und dahinter. Alle haben einen gemeinsamen Nullpunkt, den von Teil 1: Die Rohteile müssen also genau im gezeigten Abstand liegen, gleich groß und gleich hoch sein. Lücke 0 = alle aus einer Platte.",
            ui_kit::Text::Hint("cam_stock_parts_hint"),
        );
    });
}

fn tab_post(ui: &mut egui::Ui, d: &mut SetupDialog) {
    ui_kit::section(ui, "cam_post_program", "Programm", true, |ui| {
        ui_kit::row(ui, "Programmname/-nummer", |ui| ui.add(egui::TextEdit::singleline(&mut d.number).desired_width(f32::INFINITY)));
        ui_kit::row(ui, "Programmkommentar", |ui| ui.add(egui::TextEdit::singleline(&mut d.comment).desired_width(f32::INFINITY)));
    });
    ui_kit::section(ui, "cam_post_wcs", "Werkstück-Koordinatensystem", true, |ui| {
        ui_kit::row(ui, "WKS-Aufruf", |ui| ui.add(egui::TextEdit::singleline(&mut d.wcs_call).desired_width(f32::INFINITY)))
            .on_hover_text("0 und 1 = G54, 2 = G55, 3 = G56 … 6 = G59");
        let g = d.wcs_call.trim().parse::<u32>().ok().and_then(cam::Setup::wcs_from_call);
        let note = g.map_or_else(|| "0 bis 6".to_string(), |g| format!("→ G{g}"));
        ui_kit::text(ui, &note, ui_kit::Text::Hint("cam_post_wcs_g"));
        ui_kit::row(ui, "Mehrfache Nullpunktaufrufe", |ui| ui.add(egui::Checkbox::without_text(&mut d.multiple_wcs)))
            .on_hover_text("G54 vor jeder Bearbeitung ausgeben, nicht nur beim Werkzeugwechsel");
    });
}

// ---------- 3D: stock, box points, axis cross ----------

/// 2D convex hull (monotone chain), for the stock's see-through outline.
fn hull(mut pts: Vec<Pos2>) -> Vec<Pos2> {
    pts.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    pts.dedup_by(|a, b| (a.x - b.x).abs() < 0.01 && (a.y - b.y).abs() < 0.01);
    if pts.len() < 3 {
        return pts;
    }
    let cross = |o: Pos2, a: Pos2, b: Pos2| (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x);
    let mut lower: Vec<Pos2> = Vec::new();
    for &p in &pts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<Pos2> = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

fn circle3(center: [f64; 2], r: f64, z: f64) -> Vec<[f64; 3]> {
    (0..=48).map(|i| {
        let a = f64::from(i) / 48.0 * std::f64::consts::TAU;
        [center[0] + r * a.cos(), center[1] + r * a.sin(), z]
    }).collect()
}

/// 27: die Rohteile der Teile 2, 3 … als Kästen mit ihrer Nummer, `one`: das des ersten.
pub(crate) fn paint_copies(painter: &egui::Painter, p: &cam::Parts, one: ([f64; 3], [f64; 3]), to_screen: &impl Fn([f64; 3]) -> Option<Pos2>) {
    let fill = Color32::from_rgba_unmultiplied(235, 190, 60, 26);
    let edge = Stroke::new(1.0, Color32::from_rgba_unmultiplied(190, 140, 20, 170));
    let (min, max) = one;
    for (i, at) in p.places().into_iter().enumerate() {
        let c = |i: usize| [at[0] + if i & 1 == 0 { min[0] } else { max[0] }, at[1] + if i & 2 == 0 { min[1] } else { max[1] }, if i & 4 == 0 { min[2] } else { max[2] }];
        if i > 0 {
            for (a, b) in [(0, 1), (1, 3), (3, 2), (2, 0), (4, 5), (5, 7), (7, 6), (6, 4), (0, 4), (1, 5), (2, 6), (3, 7)] {
                if let (Some(a), Some(b)) = (to_screen(c(a)), to_screen(c(b))) {
                    painter.line_segment([a, b], edge);
                }
            }
            let around = hull((0..8).filter_map(|k| to_screen(c(k))).collect());
            if around.len() > 2 {
                painter.add(egui::Shape::convex_polygon(around, fill, Stroke::NONE));
            }
        }
        if let Some(m) = to_screen([at[0] + (min[0] + max[0]) / 2.0, at[1] + (min[1] + max[1]) / 2.0, max[2]]) {
            painter.circle(m, 12.0, Color32::from_rgb(250, 236, 200), Stroke::new(1.5, Color32::from_rgb(120, 84, 0)));
            painter.text(m, egui::Align2::CENTER_CENTER, (i + 1).to_string(), egui::FontId::proportional(14.0), Color32::from_rgb(120, 84, 0));
        }
    }
}

/// The stock (half see-through, edges drawn), its box points and the axis cross.
pub(crate) fn paint(d: &SetupDialog, painter: &egui::Painter, to_screen0: &impl Fn([f64; 3]) -> Option<Pos2>) {
    let Some((shape, origin)) = d.preview() else { return };
    // 14/16: Vorschau in den Richtungen des Setups → wie im Modellfenster gezeigt.
    let to_screen = &|q: [f64; 3]| to_screen0(d.shown(q));
    let fill = Color32::from_rgba_unmultiplied(235, 190, 60, 45);
    let edge = Stroke::new(1.2, Color32::from_rgba_unmultiplied(190, 140, 20, 220));
    let line = |pts: &[[f64; 3]]| {
        let s: Vec<Pos2> = pts.iter().filter_map(|q| to_screen(*q)).collect();
        if s.len() > 1 {
            painter.add(egui::Shape::line(s, edge));
        }
    };
    let mut outline: Vec<[f64; 3]> = Vec::new();
    match shape {
        cam::StockShape::Box { min, max } => {
            let c = |i: usize| [if i & 1 == 0 { min[0] } else { max[0] }, if i & 2 == 0 { min[1] } else { max[1] }, if i & 4 == 0 { min[2] } else { max[2] }];
            outline = (0..8).map(c).collect();
            for (a, b) in [(0, 1), (1, 3), (3, 2), (2, 0), (4, 5), (5, 7), (7, 6), (6, 4), (0, 4), (1, 5), (2, 6), (3, 7)] {
                line(&[c(a), c(b)]);
            }
        }
        cam::StockShape::Cylinder { center, radius, z0, z1 } | cam::StockShape::Tube { center, radius, z0, z1, .. } => {
            for z in [z0, z1] {
                let ring = circle3(center, radius, z);
                line(&ring);
                outline.extend(ring);
            }
            if let cam::StockShape::Tube { inner_radius, .. } = shape {
                line(&circle3(center, inner_radius, z0));
                line(&circle3(center, inner_radius, z1));
            }
        }
    }
    let hull_pts = hull(outline.iter().filter_map(|q| to_screen(*q)).collect());
    if hull_pts.len() > 2 {
        painter.add(egui::Shape::convex_polygon(hull_pts, fill, Stroke::NONE));
    }
    // 27: die Rohteile der anderen Teile.
    if let Some(p) = d.parts_value().ok().flatten() {
        let (min, max) = shape.bbox();
        paint_copies(painter, &p, (min, max), to_screen);
    }
    // Box points (Fusion: little rings at corners, edge and face middles).
    if d.picking == Picking::BoxPoint
        && d.tab == Tab::Setup
        && let Some((lo, hi)) = d.point_box()
    {
        let hover = painter.ctx().pointer_hover_pos().and_then(|p| point_at(d, p, to_screen0));
        for (pt, q) in cam::stock::box_points(lo, hi) {
            let Some(s) = to_screen(q) else { continue };
            let chosen = pt == d.point;
            let hot = hover == Some(pt);
            let r = if hot { 6.5 } else { 4.5 };
            let fill = if chosen { Color32::from_rgb(40, 130, 255) } else if hot { Color32::from_rgb(200, 225, 255) } else { Color32::WHITE };
            painter.circle(s, r, fill, Stroke::new(1.2, Color32::from_rgb(70, 70, 70)));
        }
        if let Some(pt) = hover
            && let Some(s) = to_screen(cam::stock::box_point(lo, hi, pt))
        {
            let text = format!("Punkt auf Rohteil · {}", cam::stock::box_point_label(pt));
            let font = egui::FontId::proportional(12.0);
            let galley = painter.layout_no_wrap(text, font, Color32::BLACK);
            let r = egui::Rect::from_min_size(s + vec2(12.0, -24.0), galley.size() + vec2(8.0, 4.0));
            painter.rect(r, 2.0, Color32::from_rgb(250, 250, 245), Stroke::new(1.0, Color32::GRAY), egui::StrokeKind::Middle);
            painter.galley(r.min + vec2(4.0, 2.0), galley, Color32::BLACK);
        }
    }
    // Axis cross at the work origin, about 60 pixels long.
    let Some(o) = to_screen(origin) else { return };
    let per_mm = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
        .iter()
        .filter_map(|e| to_screen([origin[0] + e[0], origin[1] + e[1], origin[2] + e[2]]).map(|s| (s - o).length()))
        .fold(0.0f32, f32::max);
    if per_mm <= 1e-4 {
        return;
    }
    let len = f64::from(60.0 / per_mm);
    for (e, color, name) in [
        ([1.0, 0.0, 0.0], Color32::from_rgb(220, 40, 40), "X"),
        ([0.0, 1.0, 0.0], Color32::from_rgb(40, 180, 60), "Y"),
        ([0.0, 0.0, 1.0], Color32::from_rgb(40, 80, 230), "Z"),
    ] {
        let Some(tip) = to_screen([origin[0] + e[0] * len, origin[1] + e[1] * len, origin[2] + e[2] * len]) else { continue };
        painter.arrow(o, tip - o, Stroke::new(3.0, color));
        painter.text(tip + (tip - o).normalized() * 9.0, egui::Align2::CENTER_CENTER, name, egui::FontId::proportional(12.0), color);
    }
    painter.circle(o, 4.5, Color32::WHITE, Stroke::new(1.5, Color32::from_rgb(70, 70, 70)));
}

/// The box point nearest `p` on screen (within 12 pixels).
pub(crate) fn point_at(d: &SetupDialog, p: Pos2, to_screen0: &impl Fn([f64; 3]) -> Option<Pos2>) -> Option<[u8; 3]> {
    if d.picking != Picking::BoxPoint || d.tab != Tab::Setup {
        return None;
    }
    let to_screen = |q: [f64; 3]| to_screen0(d.shown(q));
    let (lo, hi) = d.point_box()?;
    cam::stock::box_points(lo, hi)
        .into_iter()
        .filter_map(|(pt, q)| to_screen(q).map(|s| (pt, (s - p).length())))
        .filter(|(_, dist)| *dist <= 12.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(pt, _)| pt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dialog_builds_fusions_setup_for_a_body() {
        let mut s = solidcraft_engine::Session::default();
        s.execute("solid.box", &json!({"length": 155.665, "width": 20, "height": 9})).expect("box");
        let mut app = SolveApp::new(s, Default::default());
        let mut d = SetupDialog::new(&app);
        assert!(d.model_body.is_some(), "the first body is the model");
        d.side = "1".into();
        d.top = "1,0".into();
        d.point = [1, 0, 2];
        let (shape, origin) = d.preview().expect("preview");
        let (lo, hi) = shape.bbox();
        assert!((hi[0] - lo[0] - 157.665).abs() < 1e-9 && (hi[2] - lo[2] - 10.0).abs() < 1e-9);
        assert!((origin[0] - (lo[0] + hi[0]) / 2.0).abs() < 1e-9 && (origin[1] - lo[1]).abs() < 1e-9 && (origin[2] - hi[2]).abs() < 1e-9);
        let params = d.params().expect("valid");
        assert_eq!(params["origin"]["point"], json!([1, 0, 2]));
        let r = app.run("cam.setup", params);
        assert!(r.is_ok(), "{r:?}");
        let su = &app.session.cam.as_ref().expect("cam").program.setup;
        assert!((su.stock.top()).abs() < 1e-9 && (su.stock.min[0] + 157.665 / 2.0).abs() < 1e-9, "{:?}", su.stock);
        d.wcs_call = "9".into();
        assert!(d.params().is_err());
        d.wcs_call = "2".into();
        d.number = "abc".into();
        assert!(d.params().is_err());
    }
    /// 27: Stückzahl und Lücke eintragen; gespeichert wird der Abstand von Teil zu Teil.
    #[test]
    fn several_parts_are_typed_as_a_count_and_a_gap() {
        let mut s = solidcraft_engine::Session::default();
        s.execute("solid.box", &json!({"length": 60, "width": 40, "height": 20})).expect("box");
        let mut app = SolveApp::new(s, Default::default());
        let mut d = SetupDialog::new(&app);
        d.offset_mode = 0;
        assert_eq!((d.parts_value(), d.params().expect("eins")["parts"].is_null()), (Ok(None), true));
        d.parts = ["3".into(), "2".into()];
        d.parts_gap = ["12,5".into(), String::new()];
        let p = d.parts_value().expect("gültig").expect("mehrere");
        assert_eq!((p.count(), p.dx, p.dy, p.own_vise), (6, 72.5, 50.0, false));
        app.run("cam.setup", d.params().expect("gültig")).expect("setup");
        assert_eq!(app.session.cam.as_ref().and_then(|c| c.program.setup.parts), Some(p));
        // Wieder geöffnet steht dasselbe da; ein breiteres Rohteil behält die Lücke.
        let mut d = SetupDialog::new(&app);
        assert_eq!((d.parts.clone(), d.parts_gap.clone()), (["3".to_string(), "2".to_string()], ["12,5".to_string(), "10".to_string()]));
        d.offset_mode = 1;
        d.side = "5".into();
        assert_eq!(d.parts_value().expect("gültig").map(|p| (p.dx, p.dy)), Some((82.5, 60.0)));
        // Der Schraubstock hält alle zusammen, oder jedes Teil hat seinen.
        d.fixture = 1;
        let together = d.fixture_place().expect("Schraubstock").1;
        assert!(together.vises.len() == 1 && (together.stock_max[0] - together.stock_min[0] - (70.0 + 2.0 * 82.5)).abs() < 1e-9);
        d.parts_own_vise = true;
        assert_eq!(d.fixture_place().expect("Schraubstöcke").1.vises.len(), 6);
        for bad in ["0", "2,5", "51", "x"] {
            d.parts[0] = bad.into();
            assert!(d.parts_value().is_err() && d.params().is_err(), "{bad}");
        }
        d.parts[0] = "2".into();
        d.parts_gap[0] = "-1".into();
        assert!(d.parts_value().is_err());
    }
}

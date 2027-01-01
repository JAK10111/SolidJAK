//! Setups, operations and the NC program, as in Fusion's browser:
//! Setup → operations, and an NC program that posts them.

use crate::geom2d::{P2, Shape};
use crate::heights::{Heights, Levels};
use crate::machine::Machine;
use crate::ops::mill3d::guided;
pub use crate::ops::mill3d::guided::{GuidedParams, GuidedPattern};
use crate::ops::{drilling, facing, mill2d, mill3d};
use crate::surface::TriMesh;
use crate::stock::{ModelExtent, Orientation, OriginSpec, StockMode, StockShape, StockSpec};
use crate::tool::{Coolant, Tool, ToolKind, ToolLibrary};
use crate::toolpath::{P3, Toolpath};

/// Rectangular stock in work coordinates, mm.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Stock {
    pub min: P3,
    pub max: P3,
}

impl Stock {
    pub fn top(&self) -> f64 {
        self.max[2]
    }
    pub fn size(&self) -> P3 {
        [self.max[0] - self.min[0], self.max[1] - self.min[1], self.max[2] - self.min[2]]
    }
}

/// A setup (`Setup`): work offset, stock and heights.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Setup {
    pub name: String,
    /// Work offset number: 54 … 59 (G54 … G59).
    pub wcs: u32,
    pub stock: Stock,
    /// Clearance height (absolute Z): moves between operations.
    pub clearance: f64,
    /// Retract height (absolute Z): moves between cuts and holes.
    pub retract: f64,
    /// 6a: the body the setup is made for (Fusion „Modell“); `None`: no model, the stock is
    /// typed in (`stock`).
    #[cfg_attr(feature = "serde", serde(default))]
    pub model_body: Option<String>,
    /// 6a: Fusion's tab „Rohteil“.
    #[cfg_attr(feature = "serde", serde(default))]
    pub stock_spec: StockSpec,
    /// 6a: Fusion's WKS „Ursprung“ and „Punkt auf Box“.
    #[cfg_attr(feature = "serde", serde(default))]
    pub origin_spec: OriginSpec,
    /// 6a: where work X0 Y0 Z0 is in the model (world coordinates), set by [`Setup::place`].
    #[cfg_attr(feature = "serde", serde(default))]
    pub origin_world: P3,
    /// 6a: the stock as placed, in work coordinates (a cylinder or tube; `stock` is its box).
    #[cfg_attr(feature = "serde", serde(default))]
    pub stock_shape: Option<StockShape>,
    /// 6a: Fusion „WKS-Aufruf“: 0 and 1 give G54, 2 G55 … 6 G59.
    #[cfg_attr(feature = "serde", serde(default))]
    pub wcs_call: u32,
    /// 6a: Fusion „Mehrfache Nullpunktaufrufe“: the work offset before every operation, not only
    /// at tool changes.
    #[cfg_attr(feature = "serde", serde(default))]
    pub multiple_wcs: bool,
    /// 6c: Z of the model's bottom and top in work coordinates (set by [`Setup::place`]), for
    /// the heights „Modellunterkante“ / „Modelloberkante“. `None`: no model, the stock's.
    #[cfg_attr(feature = "serde", serde(default))]
    pub model_z: Option<[f64; 2]>,
    /// 9: Spannmittel (vise) and where it and the stock sit on the table. `None`: none.
    #[cfg_attr(feature = "serde", serde(default))]
    pub fixture: Option<crate::fixture::FixtureSetup>,
    /// 14: how the part lies (as drawn, or turned over for the second clamping). Work
    /// coordinates are `orientation.apply(model point) − origin_world`; `origin_world` is in
    /// the turned directions.
    #[cfg_attr(feature = "serde", serde(default))]
    pub orientation: Orientation,
    /// 27: what the part is made of, for the suggested cutting data. `None`: not chosen.
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
    pub material: Option<crate::Material>,
    /// 27: several equal parts in one program, see [`crate::multi`]. `None`: one.
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
    pub parts: Option<crate::multi::Parts>,
}

impl Setup {
    /// A setup with the origin at the top-left-front corner of the stock, like Fusion's default
    /// "stock box point", clearance 15 mm and retract 5 mm above the stock.
    pub fn new(name: &str, size: P3) -> Self {
        Setup {
            name: name.into(),
            wcs: 54,
            stock: Stock { min: [0.0, 0.0, -size[2]], max: [size[0], size[1], 0.0] },
            clearance: 15.0,
            retract: 5.0,
            model_body: None,
            stock_spec: StockSpec { mode: StockMode::FixedBox, size, ..StockSpec::default() },
            origin_spec: OriginSpec::default(),
            origin_world: [0.0; 3],
            stock_shape: None,
            wcs_call: 0,
            multiple_wcs: false,
            model_z: None,
            fixture: None,
            orientation: Orientation::NORMAL,
            material: None,
            parts: None,
        }
    }

    /// 14: a model (world) point in work coordinates.
    pub fn to_work(&self, world: P3) -> P3 {
        let p = self.orientation.apply(world);
        let o = self.origin_world;
        [p[0] - o[0], p[1] - o[1], p[2] - o[2]]
    }

    /// 14: a work point in model (world) coordinates.
    pub fn to_world(&self, work: P3) -> P3 {
        let o = self.origin_world;
        self.orientation.unapply([work[0] + o[0], work[1] + o[1], work[2] + o[2]])
    }

    /// 14: the stock as placed, in model (world) coordinates turned with `o`.
    pub fn stock_in(&self, o: Orientation) -> StockShape {
        let own = self.stock_shape.unwrap_or(StockShape::Box { min: self.stock.min, max: self.stock.max });
        own.moved(self.origin_world).unoriented(self.orientation).oriented(o)
    }

    /// The G code of Fusion's „WKS-Aufruf“ (0 → 54, 1 → 54, 2 → 55 … 6 → 59).
    pub fn wcs_from_call(call: u32) -> Option<u32> {
        match call {
            0 => Some(54),
            1..=6 => Some(53 + call),
            _ => None,
        }
    }

    /// 6a: place stock and work origin for `model` as Fusion's setup does: the stock from
    /// [`Setup::stock_spec`], the origin from [`Setup::origin_spec`], both turned into work
    /// coordinates. Clearance and retract keep their height above the stock's top.
    ///
    /// Returns how far work coordinates moved (new = old + returned), so operations made for the
    /// old origin can follow ([`NcProgram::shift_work`]) and stay on the model.
    pub fn place(&mut self, model: &ModelExtent) -> Result<P3, String> {
        self.place_after(model, None)
    }

    /// 14: [`Setup::place`] for a setup after `prev`: the model (in model coordinates) is turned
    /// with [`Setup::orientation`]; the stock „Aus vorherigem Setup“ is the one `prev` was placed
    /// with, turned the same way. (What `prev` cut away the simulation carries over.)
    pub fn place_after(&mut self, model: &ModelExtent, prev: Option<&Setup>) -> Result<P3, String> {
        self.place_with(model, prev, None)
    }

    /// 17 Teil 4: [`Setup::place_after`] with the box of the body „Aus Körper“ (model
    /// coordinates, see [`crate::StockSpec::solid`]).
    pub fn place_with(&mut self, model: &ModelExtent, prev: Option<&Setup>, solid: Option<&ModelExtent>) -> Result<P3, String> {
        let model = &model.oriented(self.orientation);
        let shape = if self.stock_spec.mode == StockMode::FromPrevious {
            let p = prev.ok_or("Rohteil „Aus vorherigem Setup“: davor gibt es kein Setup. Im ersten Setup einen anderen Modus wählen.")?;
            p.stock_in(self.orientation)
        } else if self.stock_spec.mode == StockMode::FromSolid {
            self.stock_spec.resolve_solid(solid.map(|s| s.oriented(self.orientation)).as_ref())?
        } else {
            self.stock_spec.resolve(model)?
        };
        let origin = self.origin_spec.resolve_turned(&shape, model, self.orientation);
        let (lo, hi) = shape.bbox();
        let to_work = |p: P3| [p[0] - origin[0], p[1] - origin[1], p[2] - origin[2]];
        let old_top = self.stock.top();
        let (clear_above, retract_above) = (self.clearance - old_top, self.retract - old_top);
        let shift = [self.origin_world[0] - origin[0], self.origin_world[1] - origin[1], self.origin_world[2] - origin[2]];
        self.stock = Stock { min: to_work(lo), max: to_work(hi) };
        self.stock_shape = Some(shape.moved([-origin[0], -origin[1], -origin[2]]));
        self.origin_world = origin;
        self.model_z = Some([model.min[2] - origin[2], model.max[2] - origin[2]]);
        let top = self.stock.top();
        self.clearance = top + clear_above.max(1.0);
        self.retract = top + retract_above.clamp(0.5, clear_above.max(1.0));
        Ok(shift)
    }
}

/// Facing (`Planen`).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FacingParams {
    /// Top of the material to face; `None`: stock top.
    pub top: Option<f64>,
    /// Material to take off, mm.
    pub depth: f64,
    /// Stepdown; `None`: the tool's.
    pub stepdown: Option<f64>,
    /// Stepover as a fraction of the diameter; `None`: 0.7.
    pub stepover: Option<f64>,
    /// How far the tool runs past the stock's edge (beyond its radius), mm.
    pub overrun: f64,
}

/// Drilling (`Bohren`).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DrillParams {
    /// Hole centres, work coordinates.
    pub holes: Vec<[f64; 2]>,
    /// Top of the holes; `None`: stock top.
    pub top: Option<f64>,
    /// Hole depth from the top (to the full diameter if `tip_through`).
    pub depth: f64,
    /// Drill deeper by the point length so the full diameter reaches `depth` (Fusion:
    /// "Bohrspitze durchbohren").
    pub tip_through: bool,
    pub cycle: crate::toolpath::DrillCycle,
    /// Peck depth; `None`: the tool's stepdown.
    pub peck: Option<f64>,
    /// Chip-break retract, mm.
    pub chip_back: f64,
    /// Visit the holes nearest first instead of in the given order.
    pub optimize_order: bool,
    /// 6c2: Fusion's „Durchbruchtiefe“: with `tip_through`, this much deeper again, mm.
    #[cfg_attr(feature = "serde", serde(default))]
    pub breakthrough: f64,
}

/// Which side of the shape the tool runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Side {
    /// Outside (`Außen`): the part is inside the shape.
    Outside,
    /// Inside (`Innen`): a pocket, opening or hole.
    Inside,
    /// On the line (`Auf der Linie`), tool centre on the shape.
    On,
}

impl Side {
    pub fn label(self) -> &'static str {
        match self {
            Side::Outside => "Außen",
            Side::Inside => "Innen",
            Side::On => "Auf der Linie",
        }
    }
}

/// `2D-Kontur`.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ContourParams {
    pub shape: Shape,
    pub side: Side,
    /// Top of the material; `None`: stock top.
    pub top: Option<f64>,
    /// Depth below the top, mm.
    pub depth: f64,
    /// Stepdown; `None`: the tool's.
    pub stepdown: Option<f64>,
    /// Radial stock to leave (`Aufmaß`), mm.
    pub stock_to_leave: f64,
    /// Ramp angle in degrees (Fusion: 2°).
    pub ramp_angle: f64,
    /// Climb milling (`Gleichlauf`); false: conventional (`Gegenlauf`).
    pub climb: bool,
    /// 6c+: Fusion's „Haltestege“ – webs left standing at the bottom so the part stays in the
    /// stock. `None`: none.
    #[cfg_attr(feature = "serde", serde(default))]
    pub tabs: Option<Tabs>,
    /// Stufe B (JAK 28.11.): „Zu enge Stellen auslassen“ – wo der Fräser nicht hinpasst,
    /// bleibt Material stehen und die Bahn wird trotzdem gerechnet (mit Warnung und Ort).
    /// Aus: solche Stellen sind ein Fehler mit Ort.
    #[cfg_attr(feature = "serde", serde(default))]
    pub skip_narrow: bool,
}

/// 6c+: „Haltestege“ of a 2D-Kontur (Fusion: Haltestegform, -breite, -höhe, -abstand).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Tabs {
    /// Width of the web left standing (along the contour), mm.
    pub width: f64,
    /// Height of the web above the Endhöhe, mm.
    pub height: f64,
    /// Largest distance between two tabs along the contour, mm (Positionierung „Nach Abstand“).
    pub spacing: f64,
    /// „Dreieckig“: up and down at a slope over the tab; false: „Rechteckig“.
    pub triangular: bool,
    /// Stufe B (JAK 28.11.): Positionierung „An Punkten“ wie Fusion – je Punkt (XY,
    /// Werkstückkoordinaten, meist auf der Teilekante angeklickt) ein Steg an der nächsten
    /// Stelle der Bahn. Leer: „Nach Abstand“ (`spacing`).
    #[cfg_attr(feature = "serde", serde(default))]
    pub points: Vec<[f64; 2]>,
}

/// `2D-Tasche`.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PocketParams {
    pub shape: Shape,
    pub top: Option<f64>,
    pub depth: f64,
    pub stepdown: Option<f64>,
    /// Stepover as a fraction of the diameter; `None`: the tool's.
    pub stepover: Option<f64>,
    /// Stock to leave on the walls (`Aufmaß`), mm.
    pub stock_to_leave: f64,
    pub ramp_angle: f64,
    /// 19: offene Seiten erkennen (Fläche angeklickt, daneben keine Wand): dort über die Kante
    /// hinaus räumen, siehe [`crate::open_sides`]. Alte Dateien: aus.
    #[cfg_attr(feature = "serde", serde(default))]
    pub open_sides: bool,
}

/// 9.2: `Adaptives 2D-Schruppen` (Fusion „Adaptive Clearing 2D“): clears inside the picked
/// chains (all together: a chain inside another is an island) in waves of even load; with
/// `stock_contours` (Fusion „Rohteilkonturen“) it clears the stock *outside* the chains instead.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Adaptive2DParams {
    pub shape: Shape,
    pub top: Option<f64>,
    pub depth: f64,
    /// Maximale Schrupp-Tiefenzustellung; `None`: the tool's.
    pub stepdown: Option<f64>,
    /// Optimale Last (sideways), mm; `None`: the tool's.
    pub stepover: Option<f64>,
    /// Aufmaß on the walls, mm.
    pub stock_to_leave: f64,
    pub ramp_angle: f64,
    pub climb: bool,
    #[cfg_attr(feature = "serde", serde(default))]
    pub stock_contours: bool,
    pub tolerance: f64,
    /// 16: Fusion „Nach Tiefe sortieren“: an = alle Bereiche (z. B. Löcher) Ebene für Ebene
    /// abwechselnd; aus (Vorgabe) = ein Bereich nach dem anderen ganz bis unten.
    #[cfg_attr(feature = "serde", serde(default))]
    pub order_by_depth: bool,
    /// 19: offene Seiten erkennen (wie bei der 2D-Tasche; nicht mit Rohteilkonturen).
    #[cfg_attr(feature = "serde", serde(default))]
    pub open_sides: bool,
}

/// `Nut`: a slot as wide as the tool from `a` to `b` (tool centre).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SlotParams {
    pub a: P2,
    pub b: P2,
    pub top: Option<f64>,
    pub depth: f64,
    /// Stepdown; `None`: half the tool's (full width cut).
    pub stepdown: Option<f64>,
    pub ramp_angle: f64,
}

/// `Bohrfräsen`: holes milled on a helix.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BoreParams {
    pub holes: Vec<P2>,
    /// Hole diameter, mm.
    pub diameter: f64,
    pub top: Option<f64>,
    pub depth: f64,
    /// Helix pitch per turn; `None`: the tool's stepdown.
    pub pitch: Option<f64>,
    pub stock_to_leave: f64,
}

/// 7: `Adaptives 3D-Schruppen` (`adaptive`) and `3D-Versatz-Schruppen (Tasche)`.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Rough3DParams {
    pub adaptive: bool,
    /// Obere Höhe (absolute Z); `None`: stock top.
    pub top: Option<f64>,
    /// Endhöhe (absolute Z); `None`: model bottom.
    pub bottom: Option<f64>,
    /// Maximale Schrupp-Tiefenzustellung, mm; `None`: the tool's.
    pub stepdown: Option<f64>,
    /// Optimale/Maximale Zustellung sideways, mm; `None`: the tool's.
    pub stepover: Option<f64>,
    /// Radiales / axiales Rohteil-Aufmaß, mm.
    pub stock_radial: f64,
    pub stock_axial: f64,
    pub tolerance: f64,
    pub ramp_angle: f64,
    /// Gleichlauf.
    pub climb: bool,
    /// 29: Feine Tiefenzustellung (nur Adaptiv): nach jeder tiefen Ebene in diesen Stufen wieder
    /// hoch, wo an Schrägen noch Material steht, mm; `None`: ein Viertel der Tiefenzustellung.
    #[cfg_attr(feature = "serde", serde(default))]
    pub fine_stepdown: Option<f64>,
}

/// 7: `Parallel` (3D finishing in lines).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Parallel3DParams {
    pub top: Option<f64>,
    pub bottom: Option<f64>,
    /// Zustellung between the lines, mm; `None`: the tool's.
    pub stepover: Option<f64>,
    /// Bahnwinkel, degrees (0: along X).
    pub angle: f64,
    pub tolerance: f64,
    /// Beide Richtungen (zigzag).
    pub both_ways: bool,
    /// Begrenzung „Silhouette“: only over the model; otherwise the stock box.
    pub silhouette: bool,
    pub stock_to_leave: f64,
    /// 22 (JAK 24.12.): ganz ebene Flächen weglassen (die schlichtet Flach schneller).
    /// Gespeicherte Bearbeitungen ohne den Wert: an.
    #[cfg_attr(feature = "serde", serde(default = "yes"))]
    pub skip_flat: bool,
}

fn yes() -> bool {
    true
}

/// 8: the pattern of [`Surface3DParams`]: Fusion's `Kontur`, `Spirale`, `Radial`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum SurfacePattern {
    /// 3D-Kontur: Z levels along the model's steep walls (waterlines).
    Contour,
    /// Spirale: one spiral over the model from the centre outwards.
    Spiral,
    /// Radial: lines from the centre outwards, like spokes.
    Radial,
    /// 15: HSC-Kontur (Fusion „Scallop“): Bahnen mit gleichem Abstand über die Fläche gemessen,
    /// vom Rand des Bereichs nach innen.
    Scallop,
    /// 15: Hohlkehle (Fusion „Pencil“): eine Bahn in jeder Innenecke/Kehle, die das Werkzeug an
    /// zwei Flächen zugleich berührt.
    Pencil,
    /// 17 Teil 4 (Manufacturing Extension „Steil & Flach“): steile Bereiche ab dem Grenzwinkel
    /// (`min_slope`) mit Z-Ebenen wie 3D-Kontur, flache mit HSC-Kontur-Ringen – in einer
    /// Bearbeitung, die Bereiche überlappen um 3°.
    SteepShallow,
    /// 17 Teil 4 (Manufacturing Extension „Ecken“): wie Steil & Flach, aber nur dort, wo das
    /// Referenzwerkzeug (`ref_tool`) Rest lässt (Innenecken, Kehlen, enge Stellen).
    Corner,
}

impl SurfacePattern {
    pub fn label(self) -> &'static str {
        match self {
            SurfacePattern::Contour => "3D-Kontur",
            SurfacePattern::Spiral => "Spirale",
            SurfacePattern::Radial => "Radial",
            SurfacePattern::Scallop => "HSC-Kontur",
            SurfacePattern::Pencil => "Hohlkehle",
            SurfacePattern::SteepShallow => "Steil & Flach",
            SurfacePattern::Corner => "Ecken",
        }
    }
}

/// 8: 3D finishing `3D-Kontur`, `Spirale`, `Radial`.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Surface3DParams {
    pub pattern: SurfacePattern,
    pub top: Option<f64>,
    pub bottom: Option<f64>,
    /// 3D-Kontur: Maximale Zustellung (Z) between levels; Spirale: side step between the turns;
    /// Radial: largest gap between two spokes at the outer end. `None`: the tool's.
    pub stepover: Option<f64>,
    /// 3D-Kontur: only walls at least this steep (degrees from horizontal, Fusion's
    /// Kontaktwinkel). 0: all.
    pub min_slope: f64,
    /// Spirale/Radial: centre (work XY); `None`: the middle of the model.
    pub center: Option<[f64; 2]>,
    /// Spirale/Radial: radius out to (mm); `None`: to the farthest corner of the model.
    pub radius: Option<f64>,
    pub tolerance: f64,
    pub stock_to_leave: f64,
    /// 3D-Kontur / HSC-Kontur: Gleichlauf.
    pub climb: bool,
    /// 15: Hohlkehle: kleinster Knick (Grad) zwischen den zwei Flächen, ab dem eine Kehle
    /// erkannt wird (Fusion „Bitangenz-Winkel“ = 180 − Knick).
    #[cfg_attr(feature = "serde", serde(default = "default_crease"))]
    pub crease: f64,
    /// 17 Teil 4, Steil & Flach (wie Fusion getrennt): Zustellung in Z der steilen Bereiche;
    /// `None`: wie [`Surface3DParams::stepover`] (der Abstand der flachen Bahnen).
    #[cfg_attr(feature = "serde", serde(default))]
    pub steep_stepdown: Option<f64>,
    /// 17 Teil 4, Steil & Flach: flache Bereiche parallel statt als HSC-Kontur-Ringe (Fusion
    /// „Typ“ der flachen Durchgänge).
    #[cfg_attr(feature = "serde", serde(default))]
    pub shallow_parallel: bool,
    /// 17 Teil 4, Steil & Flach: ganz ebene Flächen auslassen (Fusion „Flache Bereiche meiden“,
    /// z. B. mit Kugelfräser).
    #[cfg_attr(feature = "serde", serde(default))]
    pub avoid_flat: bool,
    /// 17 Teil 4, Ecken: das Referenzwerkzeug (Nummer in der Werkzeugbibliothek), dessen Rest
    /// geschlichtet wird.
    #[cfg_attr(feature = "serde", serde(default))]
    pub ref_tool: Option<u32>,
    /// 17 Teil 4, Ecken: Rest ab dieser Dicke (mm); 0 = Vorgabe 0,05.
    #[cfg_attr(feature = "serde", serde(default))]
    pub rest_min: f64,
    /// 22: Hohlkehle – Durchgänge je Seite neben der Kehle (Fusion „Anzahl seitlicher
    /// Zustellungen“), Abstand = Zustellung; 1: nur die Bahn in der Kehle.
    #[cfg_attr(feature = "serde", serde(default = "one_pass"))]
    pub pencil_passes: u32,
}

#[cfg_attr(not(feature = "serde"), allow(dead_code))]
fn default_crease() -> f64 {
    20.0
}

/// 7: `Flach` (flat floors).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Flat3DParams {
    pub top: Option<f64>,
    pub bottom: Option<f64>,
    pub stepover: Option<f64>,
    pub tolerance: f64,
    pub stock_radial: f64,
    pub stock_axial: f64,
    /// 15: `Horizontal`: die flachen Flächen versetzt wie eine Tasche geräumt (Ringe von innen
    /// nach außen) statt in Zeilen.
    #[cfg_attr(feature = "serde", serde(default))]
    pub horizontal: bool,
    /// 15: Horizontal „Mehrere Tiefen“: so viele Durchgänge je Fläche (1: nur auf der Fläche).
    #[cfg_attr(feature = "serde", serde(default = "one_pass"))]
    pub passes: u32,
    /// 15: Abstand der Durchgänge in Z, mm.
    #[cfg_attr(feature = "serde", serde(default = "half_mm"))]
    pub pass_step: f64,
}

#[cfg_attr(not(feature = "serde"), allow(dead_code))]
fn one_pass() -> u32 {
    1
}

#[cfg_attr(not(feature = "serde"), allow(dead_code))]
fn half_mm() -> f64 {
    0.5
}

/// 10: `Kreisförmig` – runde Löcher (innen) oder Zapfen (außen) in ganzen Kreisen auf Maß.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CircularParams {
    /// Mittelpunkte (Werkstück-XY).
    pub holes: Vec<P2>,
    /// Fertigdurchmesser, mm.
    pub diameter: f64,
    /// Zapfen (außen) statt Loch (innen).
    pub boss: bool,
    /// Zapfen: Rohteil-Ø um den Zapfen (ab hier wird nach innen geräumt); `None`: Ø + 2 × Werkzeug-Ø.
    pub outer: Option<f64>,
    pub top: Option<f64>,
    pub depth: f64,
    /// Maximale Schrupp-Tiefenzustellung; `None`: des Werkzeugs.
    pub stepdown: Option<f64>,
    /// Maximale Zustellung seitlich (Kreis zu Kreis); `None`: des Werkzeugs.
    pub stepover: Option<f64>,
    pub stock_to_leave: f64,
    pub ramp_angle: f64,
    pub climb: bool,
}

/// 10: `Gewinde` – Gewindefräsen mit Einzahn-Gewindefräser auf einer Schraubenlinie.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ThreadParams {
    pub holes: Vec<P2>,
    /// Nenndurchmesser (Außen-Ø des Gewindes, z. B. 10 für M10), mm.
    pub diameter: f64,
    /// Steigung, mm (M10: 1,5).
    pub pitch: f64,
    /// Innengewinde (Mutter) statt Außengewinde (Bolzen).
    pub internal: bool,
    pub right_hand: bool,
    pub top: Option<f64>,
    /// Gewindelänge, mm.
    pub depth: f64,
    /// Radiale Durchgänge (1 … 10).
    pub passes: u32,
}

/// 10: `Gravieren` – Kette mit der Werkzeugspitze abfahren.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EngraveParams {
    pub shape: Shape,
    pub top: Option<f64>,
    /// Gravurtiefe, mm.
    pub depth: f64,
    pub stepdown: Option<f64>,
    pub ramp_angle: f64,
    pub climb: bool,
}

/// 17 Teil 4: Fusions „Manuelle NC“ – was zwischen zwei Bearbeitungen in den G-Code kommt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ManualKind {
    /// Halt (M0): Spindel aus, Z nach Hause, warten auf Zyklusstart.
    Stop,
    /// Optionaler Halt (M1): wie Halt, hält nur, wenn in Mach4 „Optional Stop“ an ist.
    OptionalStop,
    /// Kommentar im G-Code.
    Comment,
    /// Verweilzeit (G4 P… in Sekunden).
    Dwell,
    /// Durchreichen: eigener G-Code, ungeprüft hineingeschrieben.
    PassThrough,
}

impl ManualKind {
    pub const ALL: [ManualKind; 5] = [ManualKind::Stop, ManualKind::OptionalStop, ManualKind::Comment, ManualKind::Dwell, ManualKind::PassThrough];

    pub fn label(self) -> &'static str {
        match self {
            ManualKind::Stop => "Halt (M0)",
            ManualKind::OptionalStop => "Optionaler Halt (M1)",
            ManualKind::Comment => "Kommentar",
            ManualKind::Dwell => "Verweilzeit",
            ManualKind::PassThrough => "Durchreichen",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            ManualKind::Stop => "stop",
            ManualKind::OptionalStop => "optional_stop",
            ManualKind::Comment => "comment",
            ManualKind::Dwell => "dwell",
            ManualKind::PassThrough => "pass_through",
        }
    }

    pub fn from_key(k: &str) -> Option<ManualKind> {
        ManualKind::ALL.into_iter().find(|m| m.key() == k)
    }
}

/// 17 Teil 4: eine Manuelle NC – Art, Text (Kommentar, Hinweis beim Halt, durchgereichter
/// G-Code) und Sekunden (Verweilzeit).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ManualNcParams {
    pub kind: ManualKind,
    #[cfg_attr(feature = "serde", serde(default))]
    pub text: String,
    #[cfg_attr(feature = "serde", serde(default))]
    pub seconds: f64,
}

impl ManualNcParams {
    /// Höchstens so viele Zeichen Text (Durchreichen: mehrere Zeilen).
    pub const MAX_TEXT: usize = 2000;

    pub fn check(&self) -> Result<(), String> {
        if self.text.chars().count() > Self::MAX_TEXT {
            return Err(format!("Text höchstens {} Zeichen", Self::MAX_TEXT));
        }
        match self.kind {
            ManualKind::Dwell if !(self.seconds > 0.0 && self.seconds <= 3600.0) => Err("Verweilzeit: mehr als 0 und höchstens 3600 s".into()),
            ManualKind::Comment if self.text.trim().is_empty() => Err("Kommentar ist leer".into()),
            ManualKind::PassThrough if self.text.trim().is_empty() => Err("Durchreichen: kein G-Code eingetragen".into()),
            ManualKind::PassThrough if self.text.contains('%') => Err("Durchreichen: „%“ beendet in Mach4 das Programm – bitte weglassen".into()),
            _ => Ok(()),
        }
    }
}

/// 15: `Projizieren` – ausgewählte Ketten von oben auf das Modell gelegt und abgefahren.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ProjectParams {
    pub shape: Shape,
    pub top: Option<f64>,
    pub bottom: Option<f64>,
    /// Axialer Versatz, mm: negativ = so tief in die Fläche hinein (Gravur auf der Fläche),
    /// positiv = so hoch darüber.
    pub axial_offset: f64,
    pub tolerance: f64,
    pub climb: bool,
}

/// `2D-Fase`.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ChamferParams {
    pub shape: Shape,
    /// Outside edge of a part, or inside edge of a pocket or hole.
    pub side: Side,
    pub top: Option<f64>,
    /// Chamfer width measured flat (`Fasenbreite`), mm.
    pub width: f64,
    /// How far the tip goes below the chamfer (`Spitzenabstand`), mm.
    pub tip_offset: f64,
    pub ramp_angle: f64,
    pub climb: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum OperationKind {
    Facing(FacingParams),
    Drilling(DrillParams),
    Contour2D(ContourParams),
    Pocket2D(PocketParams),
    /// 9.2: Adaptives 2D-Schruppen.
    Adaptive2D(Adaptive2DParams),
    Slot(SlotParams),
    Bore(BoreParams),
    Chamfer2D(ChamferParams),
    Rough3D(Rough3DParams),
    Parallel3D(Parallel3DParams),
    Flat3D(Flat3DParams),
    /// 8: 3D-Kontur, Spirale, Radial.
    Surface3D(Surface3DParams),
    /// 10: Kreisförmig, Gewinde, Gravieren.
    Circular(CircularParams),
    Thread(ThreadParams),
    Engrave(EngraveParams),
    /// 15: Projizieren.
    Project(ProjectParams),
    /// 17 Teil 4: Manuelle NC (kein Werkzeug, keine Bahn).
    ManualNc(ManualNcParams),
    /// 17 Teil 4: Muster – Kopien anderer Bearbeitungen (kein eigenes Werkzeug).
    Pattern(crate::pattern::PatternParams),
    /// 17 Teil 4: Entgraten – kleine Fase an Kanten des Modells im Raum.
    Deburr(crate::ops::deburr::DeburrParams),
    /// 23: Projektion, Materialeinfahrt, Morph, Morph-Spirale, Leitkurven, Blend, Geodätische Linie.
    Guided(GuidedParams),
}

impl OperationKind {
    pub fn label(&self) -> &'static str {
        match self {
            OperationKind::Facing(_) => "Planen",
            OperationKind::Drilling(_) => "Bohren",
            OperationKind::Contour2D(_) => "2D-Kontur",
            OperationKind::Pocket2D(_) => "2D-Tasche",
            OperationKind::Adaptive2D(_) => "Adaptives 2D-Schruppen",
            OperationKind::Slot(_) => "Nut",
            OperationKind::Bore(_) => "Bohrfräsen",
            OperationKind::Chamfer2D(_) => "2D-Fase",
            OperationKind::Rough3D(p) if p.adaptive => "Adaptives 3D-Schruppen",
            OperationKind::Rough3D(_) => "3D-Versatz-Schruppen",
            OperationKind::Parallel3D(_) => "Parallel",
            OperationKind::Flat3D(p) if p.horizontal => "Horizontal",
            OperationKind::Flat3D(_) => "Flach",
            OperationKind::Surface3D(p) => p.pattern.label(),
            OperationKind::Circular(_) => "Kreisförmig",
            OperationKind::Thread(_) => "Gewinde",
            OperationKind::Engrave(_) => "Gravieren",
            OperationKind::Project(_) => "Projizieren",
            OperationKind::ManualNc(_) => "Manuelle NC",
            OperationKind::Pattern(_) => "Muster",
            OperationKind::Deburr(_) => "Entgraten",
            OperationKind::Guided(p) => p.pattern.label(),
        }
    }

    /// 17 Teil 4: Manuelle NC – ohne Werkzeug.
    pub fn is_manual(&self) -> bool {
        matches!(self, OperationKind::ManualNc(_))
    }

    /// 17 Teil 4: ohne eigenes Werkzeug (Manuelle NC, Muster).
    pub fn without_tool(&self) -> bool {
        matches!(self, OperationKind::ManualNc(_) | OperationKind::Pattern(_))
    }

    /// 7: a 3D strategy (needs the model mesh).
    pub fn is_3d(&self) -> bool {
        matches!(self, OperationKind::Rough3D(_) | OperationKind::Parallel3D(_) | OperationKind::Flat3D(_) | OperationKind::Surface3D(_) | OperationKind::Project(_) | OperationKind::Deburr(_) | OperationKind::Guided(_))
    }
}

/// One operation (`Bearbeitung`).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Operation {
    pub name: String,
    pub tool: u32,
    pub enabled: bool,
    /// Cutting data preset of the tool ("Stahl", "Aluminium"); `None`: the tool's default.
    pub preset: Option<String>,
    /// Overrides of the tool's cutting data.
    pub spindle_rpm: Option<f64>,
    pub feed: Option<f64>,
    pub plunge_feed: Option<f64>,
    /// 21 (Analyse C2): Fusion „Rampenvorschub“ – Helix und Rampe hinein. `None`: der
    /// Eintauchvorschub (vorher lief die Helix mit dem Schnittvorschub).
    #[cfg_attr(feature = "serde", serde(default))]
    pub ramp_feed: Option<f64>,
    pub coolant: Option<Coolant>,
    pub kind: OperationKind,
    /// 6c: Fusion's tab „Höhen“. `None`: as before 6c, the setup's clearance and retract and
    /// the operation's own top and depth.
    #[cfg_attr(feature = "serde", serde(default))]
    pub heights: Option<Heights>,
    /// 6c: more chains of the same operation („Geschlossene Kette 2, 3 …“), cut one after the
    /// other with the same values. Only for shapes: 2D-Tasche, 2D-Kontur, 2D-Fase.
    #[cfg_attr(feature = "serde", serde(default))]
    pub more_shapes: Vec<Shape>,
    /// 17: fingerprint of the model the operation's picked edges, faces or holes came from
    /// (`None`: not known, e.g. older files). A different model now: the picks may be wrong
    /// (Fusion: the operation is out of date).
    #[cfg_attr(feature = "serde", serde(default))]
    pub model_print: Option<u64>,
    /// 17 Teil 2: Fusions Reiter „Verbindung“ (Rückzugsart, Werkzeug unten halten, Ein-/
    /// Ausfahren, Rampentyp). `None`: wie vor 17 (voller Rückzug, keine Bögen).
    #[cfg_attr(feature = "serde", serde(default))]
    pub linking: Option<crate::linking::Linking>,
    /// 17 Teil 2: 3D – Bearbeitungsgrenze, Werkzeugeingrenzung, Neigung, Flächen meiden.
    #[cfg_attr(feature = "serde", serde(default))]
    pub limits: Option<crate::limits::Limits>,
    /// 17 Teil 4: Ordner im Browser (Fusion „Ordner“), nur zum Ordnen; die Bearbeitungen eines
    /// Ordners stehen hintereinander.
    #[cfg_attr(feature = "serde", serde(default))]
    pub folder: Option<String>,
    /// 29: Vorschub anpassen ([`crate::feeds`]): in der Luft schnell, beim Adaptiv-Schruppen nach
    /// der Last. Bearbeitungen aus älteren Dateien: an.
    #[cfg_attr(feature = "serde", serde(default = "yes"))]
    pub adapt_feed: bool,
    /// 30: „Nur Restmaterial“: nur dort fräsen, wo die Bearbeitungen davor noch Material stehen
    /// ließen ([`crate::rest_only`]). Nur beim Räumen ([`OperationKind::clears`]).
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "std::ops::Not::not"))]
    pub only_rest: bool,
    /// 17 Teil 4: Bahn bearbeiten – nach jedem Rechnen angewendet.
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Vec::is_empty"))]
    pub edits: Vec<crate::edit::PathEdit>,
}

impl OperationKind {
    /// 30: Strategien, die Material räumen und „Nur Restmaterial“ kennen.
    pub fn clears(&self) -> bool {
        matches!(self, OperationKind::Pocket2D(_) | OperationKind::Adaptive2D(_) | OperationKind::Rough3D(_))
    }

    /// 29: ob [`crate::feeds`] hier in der Luft schneller fahren darf. Gewinde, Fase, Gravieren
    /// und Entgraten nicht (der Fräser streift dort gewollt das Teil), Bohren hat seinen Zyklus.
    pub fn adapts_feed(&self) -> bool {
        !matches!(
            self,
            OperationKind::Drilling(_)
                | OperationKind::ManualNc(_)
                | OperationKind::Pattern(_)
                | OperationKind::Thread(_)
                | OperationKind::Chamfer2D(_)
                | OperationKind::Engrave(_)
                | OperationKind::Deburr(_)
                | OperationKind::Project(_)
        )
    }
}

impl Operation {
    pub fn new(name: &str, tool: u32, kind: OperationKind) -> Self {
        Operation {
            name: name.into(),
            tool,
            enabled: true,
            preset: None,
            spindle_rpm: None,
            feed: None,
            plunge_feed: None,
            ramp_feed: None,
            coolant: None,
            kind,
            heights: None,
            more_shapes: Vec::new(),
            model_print: None,
            linking: None,
            limits: None,
            folder: None,
            adapt_feed: true,
            only_rest: false,
            edits: Vec::new(),
        }
    }

    /// 17: whether the operation keeps geometry picked on the model (edges, faces, holes) that
    /// goes out of date when the model changes. 3D strategies read the model itself every time,
    /// facing only the stock.
    pub fn keeps_picks(&self) -> bool {
        // 17 Teil 2: a 3D boundary picked as chains or faces to avoid are picks too.
        let limits = self.limits.as_ref().is_some_and(|l| !l.shapes.is_empty() || !l.avoid.is_empty());
        // 17 Teil 4: Entgraten „Alle scharfen Kanten“ liest das Modell selbst.
        if let OperationKind::Deburr(p) = &self.kind {
            return limits || !p.all;
        }
        // 23: Materialeinfahrt liest das Modell selbst.
        if let OperationKind::Guided(p) = &self.kind {
            return limits || p.pattern != GuidedPattern::Ramp;
        }
        limits
            || !matches!(
                self.kind,
                OperationKind::Facing(_)
                    | OperationKind::Rough3D(_)
                    | OperationKind::Parallel3D(_)
                    | OperationKind::Flat3D(_)
                    | OperationKind::Surface3D(_)
                    | OperationKind::ManualNc(_)
                    | OperationKind::Pattern(_)
            )
    }

    /// 6c: all chains of the operation: its own shape first, then [`Operation::more_shapes`].
    pub fn shapes(&self) -> Vec<&Shape> {
        let own = match &self.kind {
            OperationKind::Contour2D(p) => Some(&p.shape),
            OperationKind::Pocket2D(p) => Some(&p.shape),
            OperationKind::Adaptive2D(p) => Some(&p.shape),
            OperationKind::Chamfer2D(p) => Some(&p.shape),
            OperationKind::Engrave(p) => Some(&p.shape),
            OperationKind::Project(p) => Some(&p.shape),
            _ => None,
        };
        own.into_iter().chain(self.more_shapes.iter()).collect()
    }
}

impl OperationKind {
    /// 6c: the same operation with another shape (for the next chain).
    fn with_shape(&self, shape: &Shape) -> OperationKind {
        let mut k = self.clone();
        match &mut k {
            OperationKind::Contour2D(p) => p.shape = shape.clone(),
            OperationKind::Pocket2D(p) => p.shape = shape.clone(),
            OperationKind::Adaptive2D(p) => p.shape = shape.clone(),
            OperationKind::Chamfer2D(p) => p.shape = shape.clone(),
            OperationKind::Engrave(p) => p.shape = shape.clone(),
            OperationKind::Project(p) => p.shape = shape.clone(),
            _ => {}
        }
        k
    }

    /// 6c: put the resolved „Obere Höhe“ and „Endhöhe“ in. Facing (6c2) takes off from top to
    /// bottom like the others; a chamfer has no floor (its depth comes from width and tip).
    fn with_heights(&self, top: f64, bottom: f64) -> OperationKind {
        let mut k = self.clone();
        let depth = top - bottom;
        match &mut k {
            // 6c2: wie Fusion – Planen nimmt von der Oberen Höhe bis zur Endhöhe ab
            // (Vorgabe Rohteiloberkante bis Modelloberkante).
            OperationKind::Facing(p) => (p.top, p.depth) = (Some(top), depth),
            OperationKind::Drilling(p) => (p.top, p.depth) = (Some(top), depth),
            OperationKind::Contour2D(p) => (p.top, p.depth) = (Some(top), depth),
            OperationKind::Pocket2D(p) => (p.top, p.depth) = (Some(top), depth),
            OperationKind::Adaptive2D(p) => (p.top, p.depth) = (Some(top), depth),
            OperationKind::Slot(p) => (p.top, p.depth) = (Some(top), depth),
            OperationKind::Bore(p) => (p.top, p.depth) = (Some(top), depth),
            OperationKind::Chamfer2D(p) => p.top = Some(top),
            OperationKind::Rough3D(p) => (p.top, p.bottom) = (Some(top), Some(bottom)),
            OperationKind::Parallel3D(p) => (p.top, p.bottom) = (Some(top), Some(bottom)),
            OperationKind::Flat3D(p) => (p.top, p.bottom) = (Some(top), Some(bottom)),
            OperationKind::Surface3D(p) => (p.top, p.bottom) = (Some(top), Some(bottom)),
            OperationKind::Circular(p) => (p.top, p.depth) = (Some(top), depth),
            OperationKind::Thread(p) => (p.top, p.depth) = (Some(top), depth),
            OperationKind::Engrave(p) => (p.top, p.depth) = (Some(top), depth),
            OperationKind::Project(p) => (p.top, p.bottom) = (Some(top), Some(bottom)),
            OperationKind::Guided(p) => (p.top, p.bottom) = (Some(top), Some(bottom)),
            OperationKind::ManualNc(_) | OperationKind::Pattern(_) | OperationKind::Deburr(_) => {}
        }
        let _ = depth;
        k
    }
}

impl Setup {
    /// 17 Teil 2: the Spannmittel (vises) as boxes in work coordinates, placed as the
    /// simulation places them on a `table` this big (empty without).
    pub fn fixture_boxes(&self, table: [f64; 2]) -> Vec<crate::fixture::Aabb> {
        let Some(f) = &self.fixture else { return Vec::new() };
        let Some(v) = f.vise() else { return Vec::new() };
        let place = crate::fixture::place(&v, f, self.stock.size(), table);
        let base = [(self.stock.min[0] + self.stock.max[0]) / 2.0, (self.stock.min[1] + self.stock.max[1]) / 2.0, self.stock.min[2]];
        let sb = place.stock_base();
        let d = [base[0] - sb[0], base[1] - sb[1], base[2] - sb[2]];
        place.boxes(&v).into_iter().map(|b| b.moved(d)).collect()
    }

    /// 21: what is wrong with how the stock is held (27: with several parts, how all are held).
    pub fn holding(&self, table: [f64; 2]) -> Vec<String> {
        let Some(f) = &self.fixture else { return Vec::new() };
        let Some(v) = f.vise() else { return vec![format!("Spannmittel „{}“ ist hier nicht bekannt. Im Setup neu wählen.", f.vise)] };
        crate::fixture::place(&v, f, self.stock.size(), table).warnings
    }

    /// 6c: stock and model top/bottom for the heights.
    pub fn levels(&self) -> Levels {
        let [mb, mt] = self.model_z.unwrap_or([self.stock.min[2], self.stock.max[2]]);
        Levels { stock_top: self.stock.max[2], stock_bottom: self.stock.min[2], model_top: mt, model_bottom: mb }
    }
}

/// A computed operation, ready to post.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub name: String,
    pub kind: &'static str,
    pub tool: Tool,
    pub spindle_rpm: f64,
    pub coolant: Coolant,
    pub toolpath: Toolpath,
    pub min_z: f64,
    /// 17 Teil 4: Manuelle NC, die vor dieser Bearbeitung in den G-Code kommt.
    pub before: Vec<ManualNcParams>,
    /// 17 Teil 4: Kopie aus diesem Muster (Name), sonst `None`.
    pub pattern: Option<String>,
    /// 17 Teil 4: so tief darf die Bearbeitung gewollt ins Modell, ohne „Teil verletzt“ in der
    /// Simulation (Fase und Entgraten: die Fasenhöhe, Gravieren: die Tiefe), mm.
    pub allow_cut: f64,
    /// 29: Weg und Zeit mit und ohne Schnitt.
    pub share: crate::feeds::Share,
    /// 29: womit der Vorschub angepasst wurde, und die Bahn davor (für Muster: an der Kopie kann
    /// anderes Material stehen, dort wird neu gerechnet).
    pub paced: Option<(crate::feeds::Pace, Toolpath)>,
}

/// The NC program (`NC-Programm`): a setup, its operations, and what to post them for.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct NcProgram {
    /// Program number, written first as `(1001)`.
    pub number: u32,
    pub name: String,
    pub comment: String,
    pub machine: Machine,
    pub setup: Setup,
    pub operations: Vec<Operation>,
}

/// The result of computing a program: sections, and warnings for the user.
impl Section {
    /// 22: fährt die Bearbeitung überhaupt im Vorschub oder bohrt (sonst ist sie leer).
    pub fn cuts(&self) -> bool {
        self.toolpath.moves.iter().any(|m| !matches!(m, crate::toolpath::Move::Rapid(_)))
    }
}

#[derive(Clone, Debug, Default)]
pub struct Computed {
    /// Findings that must stop NC output, independent of translated warning text.
    pub blockers: Vec<String>,
    pub sections: Vec<Section>,
    pub warnings: Vec<String>,
    /// 17 Teil 4: Manuelle NC nach der letzten Bearbeitung (vor dem Programmende).
    pub after: Vec<ManualNcParams>,
    /// 26: um so viel liegt das Teil tiefer im Schraubstock als das gezeichnete Rohteil (siehe
    /// [`crate::stocksim::ZMap::sunk`]); bekannt nach der Prüfung für die Ausgabe.
    pub sunk: f64,
    /// 27: beim Weitermachen nach einem Fräserbruch: so tief ist schon plangefräst (Z), siehe
    /// [`crate::resume`].
    pub faced: Option<f64>,
}

impl Computed {
    /// What [`Setup::holding`] found: 25: rules of thumb are only hints, the rest stops the output.
    pub(crate) fn add_holding(&mut self, findings: Vec<String>) {
        self.blockers.extend(findings.iter().filter(|w| !crate::fixture::only_a_hint(w)).cloned());
        self.warnings.extend(findings);
    }
}

/// 17 Teil 4: a length for a message: „120“, „12,5“ (deutsch, ohne Punkt am Ende).
pub(crate) fn mm(v: f64) -> String {
    let s = crate::fmt::num(v, 2);
    s.trim_end_matches('.').replace('.', ",")
}

/// 17 Teil 4: the copies of a pattern `p` named `name` from the sections computed so far
/// (Fusion „Muster“), in the pattern's order. Copies whose middle lies outside the stock are
/// warned about; a mirror says that climb becomes conventional.
fn pattern_sections(name: &str, p: &crate::pattern::PatternParams, done: &[Section], stock: &Stock, warnings: &mut Vec<String>) -> Result<Vec<Section>, String> {
    use crate::pattern::{PatternOrder, place_toolpath, xy_box};
    p.check().map_err(|e| format!("{name}: {e}"))?;
    // The patterned operations as computed (an original of an earlier pattern copy is not taken).
    let refs: Vec<&Section> = p.ops.iter().filter_map(|n| done.iter().find(|s| &s.name == n)).collect();
    for n in &p.ops {
        if !done.iter().any(|s| &s.name == n) {
            warnings.push(format!("{name}: „{n}“ fehlt (gelöscht, unterdrückt oder hinter dem Muster) – ohne sie weiter"));
        }
    }
    if refs.is_empty() {
        return Err(format!("{name}: keine der Bearbeitungen steht vor dem Muster – das Muster muss hinter den Bearbeitungen stehen, die es wiederholt"));
    }
    let places = p.places();
    let copy = |sec: &Section, k: usize| -> Section {
        let tp = place_toolpath(sec.paced.as_ref().map_or(&sec.toolpath, |p| &p.1), &places[k]);
        Section { name: format!("{} [{}]", sec.name, k + 2), toolpath: tp, before: Vec::new(), pattern: Some(name.to_string()), ..sec.clone() }
    };
    let mut out: Vec<Section> = Vec::new();
    match p.order {
        PatternOrder::ByInstance => {
            for k in 0..places.len() {
                out.extend(refs.iter().map(|s| copy(s, k)));
            }
        }
        PatternOrder::ByOperation => {
            for s in &refs {
                out.extend((0..places.len()).map(|k| copy(s, k)));
            }
        }
        PatternOrder::ByTool => {
            // Start with the tool already in the spindle, then in the order they come.
            let mut tools: Vec<u32> = Vec::new();
            if let Some(last) = done.last().map(|s| s.tool.number)
                && refs.iter().any(|s| s.tool.number == last)
            {
                tools.push(last);
            }
            for s in &refs {
                if !tools.contains(&s.tool.number) {
                    tools.push(s.tool.number);
                }
            }
            for t in tools {
                for k in 0..places.len() {
                    out.extend(refs.iter().filter(|s| s.tool.number == t).map(|s| copy(s, k)));
                }
            }
        }
    }
    // Kopien neben dem Rohteil.
    for k in 0..places.len() {
        let boxes: Vec<_> = out.iter().filter(|s| s.name.ends_with(&format!(" [{}]", k + 2))).filter_map(|s| xy_box(&s.toolpath)).collect();
        let Some((lo, hi)) = boxes.into_iter().reduce(|a, b| ([a.0[0].min(b.0[0]), a.0[1].min(b.0[1])], [a.1[0].max(b.1[0]), a.1[1].max(b.1[1])])) else { continue };
        let mid = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
        if mid[0] < stock.min[0] || mid[0] > stock.max[0] || mid[1] < stock.min[1] || mid[1] > stock.max[1] {
            warnings.push(format!("{name}: Kopie {} liegt außerhalb des Rohteils (Mitte bei X {} Y {}) – Abstand oder Rohteil prüfen", k + 2, mm(mid[0]), mm(mid[1])));
        }
    }
    if places.iter().any(|pl| pl.mirrored) {
        warnings.push(format!("{name}: gespiegelt – aus Gleichlauf wird Gegenlauf (wie in Fusion); fürs Schlichten prüfen"));
    }
    Ok(out)
}

/// A side-cutting tool is needed; ball and bull nose mills round the floor's edge.
fn needs_mill(op: &str, label: &str, tool: &Tool, warnings: &mut Vec<String>) -> Result<(), String> {
    if !tool.kind.mills() {
        return Err(format!("{op}: {label} geht nicht mit {} T{}", tool.kind.label(), tool.number));
    }
    if matches!(tool.kind, ToolKind::BallEndMill | ToolKind::BullNoseEndMill) {
        warnings.push(format!(
            "{op}: {} T{} rundet den Übergang von Wand zu Boden (Radius {:.1} mm)",
            tool.kind.label(),
            tool.number,
            tool.corner_radius
        ));
    }
    Ok(())
}

fn deeper_than_flutes(op: &str, depth: f64, tool: &Tool, warnings: &mut Vec<String>) {
    if depth > tool.flute_length {
        warnings.push(format!("{op}: Tiefe {depth:.1} mm ist größer als die Schneidenlänge {:.1} mm", tool.flute_length));
    }
}

fn shift2(p: &mut P2, d: P3) {
    p[0] += d[0];
    p[1] += d[1];
}

fn shift_top(t: &mut Option<f64>, d: P3) {
    if let Some(z) = t {
        *z += d[2];
    }
}

impl Shape {
    /// 6a: the same shape moved by `d` in X/Y.
    pub fn shift(&mut self, d: P3) {
        match self {
            Shape::Circle { center, .. } => shift2(center, d),
            Shape::Rect { min, max, .. } => {
                shift2(min, d);
                shift2(max, d);
            }
            Shape::Slot { a, b, .. } => {
                shift2(a, d);
                shift2(b, d);
            }
            Shape::Polygon { points } => points.iter_mut().for_each(|p| shift2(p, d)),
        }
    }
}

impl NcProgram {
    /// 6a: move every operation's geometry by `d` (work coordinates), after the origin moved
    /// ([`Setup::place`]), so the toolpaths stay on the same place of the model.
    pub fn shift_work(&mut self, d: P3) {
        if d == [0.0; 3] {
            return;
        }
        for op in &mut self.operations {
            op.more_shapes.iter_mut().for_each(|sh| sh.shift(d));
            if let Some(h) = &mut op.heights {
                shift_top(&mut h.contour_z, d);
            }
            // 17 Teil 4: Vorbohrpositionen und Bahn bearbeiten ziehen mit.
            if let Some(l) = &mut op.linking {
                l.predrill.iter_mut().for_each(|q| shift2(q, d));
            }
            op.edits.iter_mut().for_each(|e| e.shift(d));
            match &mut op.kind {
                OperationKind::Facing(p) => shift_top(&mut p.top, d),
                OperationKind::Drilling(p) => {
                    p.holes.iter_mut().for_each(|h| shift2(h, d));
                    shift_top(&mut p.top, d);
                }
                OperationKind::Contour2D(p) => {
                    p.shape.shift(d);
                    shift_top(&mut p.top, d);
                }
                OperationKind::Pocket2D(p) => {
                    p.shape.shift(d);
                    shift_top(&mut p.top, d);
                }
                OperationKind::Adaptive2D(p) => {
                    p.shape.shift(d);
                    shift_top(&mut p.top, d);
                }
                OperationKind::Slot(p) => {
                    shift2(&mut p.a, d);
                    shift2(&mut p.b, d);
                    shift_top(&mut p.top, d);
                }
                OperationKind::Bore(p) => {
                    p.holes.iter_mut().for_each(|h| shift2(h, d));
                    shift_top(&mut p.top, d);
                }
                OperationKind::Chamfer2D(p) => {
                    p.shape.shift(d);
                    shift_top(&mut p.top, d);
                }
                OperationKind::Rough3D(p) => {
                    shift_top(&mut p.top, d);
                    shift_top(&mut p.bottom, d);
                }
                OperationKind::Parallel3D(p) => {
                    shift_top(&mut p.top, d);
                    shift_top(&mut p.bottom, d);
                }
                OperationKind::Flat3D(p) => {
                    shift_top(&mut p.top, d);
                    shift_top(&mut p.bottom, d);
                }
                OperationKind::Surface3D(p) => {
                    shift_top(&mut p.top, d);
                    shift_top(&mut p.bottom, d);
                    if let Some(c) = p.center.as_mut() {
                        c[0] += d[0];
                        c[1] += d[1];
                    }
                }
                OperationKind::Circular(p) => {
                    p.holes.iter_mut().for_each(|h| shift2(h, d));
                    shift_top(&mut p.top, d);
                }
                OperationKind::Thread(p) => {
                    p.holes.iter_mut().for_each(|h| shift2(h, d));
                    shift_top(&mut p.top, d);
                }
                OperationKind::Engrave(p) => {
                    p.shape.shift(d);
                    shift_top(&mut p.top, d);
                }
                OperationKind::Project(p) => {
                    p.shape.shift(d);
                    shift_top(&mut p.top, d);
                    shift_top(&mut p.bottom, d);
                }
                OperationKind::ManualNc(_) => {}
                OperationKind::Guided(p) => {
                    p.curves.iter_mut().flatten().for_each(|q| *q = [q[0] + d[0], q[1] + d[1], q[2] + d[2]]);
                    shift_top(&mut p.top, d);
                    shift_top(&mut p.bottom, d);
                }
                OperationKind::Deburr(p) => p.edges.iter_mut().flatten().for_each(|q| *q = [q[0] + d[0], q[1] + d[1], q[2] + d[2]]),
                // 17 Teil 4: Muster rechnen mit den verschobenen Bearbeitungen; eine Spiegellinie
                // oder Mitte zieht mit.
                OperationKind::Pattern(p) => match &mut p.kind {
                    crate::pattern::PatternKind::Linear { .. } => {}
                    crate::pattern::PatternKind::Circular { center, .. } => shift2(center, d),
                    crate::pattern::PatternKind::Mirror { across_x, at } => *at += if *across_x { d[0] } else { d[1] },
                },
            }
        }
    }

    /// Computes the toolpaths of every enabled operation. Errors stop the program (a missing
    /// tool, a tool that cannot do the operation, bad parameters); warnings do not.
    pub fn compute(&self, lib: &ToolLibrary) -> Result<Computed, String> {
        self.compute_with(lib, None)
    }

    /// 7: [`NcProgram::compute`] with the model mesh (work coordinates) for 3D strategies.
    pub fn compute_with(&self, lib: &ToolLibrary, model: Option<&TriMesh>) -> Result<Computed, String> {
        self.compute_from(lib, model, None)
    }

    /// 21 (Analyse R7): wie [`NcProgram::compute_with`], aber mit dem Rohteil, das aus dem Setup
    /// davor kommt (`start`, in den Koordinaten dieses Setups): Schruppen fährt nur dort, wo
    /// noch Material ist, und die Verbindungen wissen, was schon weg ist.
    pub fn compute_from(&self, lib: &ToolLibrary, model: Option<&TriMesh>, start: Option<&crate::stocksim::ZMap>) -> Result<Computed, String> {
        self.compute_guarded(lib, model, start, false)
    }

    /// 25: wie [`NcProgram::compute_from`]; `careful` hält Eilgänge auch von Resten weg, die
    /// schmaler als das Raster sind (siehe [`crate::linking::guard_rapids`]).
    pub fn compute_guarded(&self, lib: &ToolLibrary, model: Option<&TriMesh>, start: Option<&crate::stocksim::ZMap>, careful: bool) -> Result<Computed, String> {
        let model = model.filter(|m| !m.is_empty());
        let initial = start.map(|z| crate::linking::Rest::from_stock_map(z, &self.setup.stock));
        let mut out = Computed::default();
        let s = &self.setup;
        if !(54..=59).contains(&s.wcs) {
            return Err(format!("Nullpunkt G{} gibt es nicht (G54 bis G59)", s.wcs));
        }
        if s.retract > s.clearance {
            return Err("Rückzugshöhe liegt über der Sicherheitshöhe".into());
        }
        if s.retract <= s.stock.top() {
            return Err("Rückzugshöhe muss über dem Rohteil liegen".into());
        }
        let size = s.stock.size();
        let m = &self.machine;
        if size[0] > m.x.length() || size[1] > m.y.length() {
            out.warnings.push(format!(
                "Rohteil {:.0} × {:.0} mm ist größer als der Verfahrweg {:.0} × {:.0} mm",
                size[0],
                size[1],
                m.x.length(),
                m.y.length()
            ));
        }
        // 17: das Restmaterial – erst gebraucht, sobald eine Bearbeitung eine Verbindung hat.
        let mut rest: Option<crate::linking::Rest> = None;
        // 17 Teil 4: Manuelle NC wartet auf die nächste Bearbeitung mit Werkzeug.
        let mut manual: Vec<ManualNcParams> = Vec::new();
        // 29: was vor der geänderten Bearbeitung liegt, ist schon gerechnet.
        let ops: Vec<&Operation> = self.operations.iter().filter(|o| o.enabled).collect();
        let mut memo = crate::memo::Memo::new(self, &ops, lib, model, start, careful);
        let mut ready = 0;
        if let Some((n, state)) = memo.furthest() {
            (ready, out, rest, manual) = (n, state.out, state.rest, state.manual);
        }
        for (n, op) in ops.into_iter().enumerate().skip(ready) {
            memo.begin();
            if let OperationKind::ManualNc(p) = &op.kind {
                p.check().map_err(|e| format!("{}: {e}", op.name))?;
                manual.push(p.clone());
                continue;
            }
            // 17 Teil 4: Muster – Kopien der schon gerechneten Bearbeitungen.
            if let OperationKind::Pattern(p) = &op.kind {
                let copies = pattern_sections(&op.name, p, &out.sections, &s.stock, &mut out.warnings)?;
                for (k, mut sec) in copies.into_iter().enumerate() {
                    if let Some(r) = rest.as_mut() {
                        let base = std::mem::take(&mut sec.toolpath);
                        let (tp, share) = crate::feeds::adapt(&base, r, &s.stock, &crate::stocksim::SimCutter::of(&sec.tool), self.machine.rapids(), sec.paced.as_ref().map(|p| &p.0));
                        (sec.toolpath, sec.share) = (tp, share);
                        if let Some(p) = &mut sec.paced {
                            p.1 = base;
                        }
                    }
                    if k == 0 {
                        sec.before = std::mem::take(&mut manual);
                    }
                    out.sections.push(sec);
                }
                continue;
            }
            let tool = lib.get(op.tool).ok_or_else(|| format!("{}: Werkzeug T{} fehlt in der Werkzeugbibliothek", op.name, op.tool))?;
            if let Some(l) = &op.linking {
                l.check().map_err(|e| format!("{}: Verbindung – {e}", op.name))?;
            }
            let linked = op.linking.is_some() && !matches!(op.kind, OperationKind::Drilling(_));
            // 21: das Restmaterial immer (auch ohne Verbindung) – jeder Eilgang wird damit geprüft.
            if rest.is_none() {
                let mut r = initial.clone().unwrap_or_else(|| crate::linking::Rest::new(&s.stock)).with_fixture(s.fixture_boxes(self.machine.table()));
                for sec in &out.sections {
                    r.cut_path(&crate::stocksim::SimCutter::of(&sec.tool), &sec.toolpath);
                }
                rest = Some(r);
            }
            let cutting = tool.cutting_for(op.preset.as_deref()).ok_or_else(|| {
                format!("{}: Schnittdaten-Vorlage „{}“ gibt es bei T{} nicht", op.name, op.preset.as_deref().unwrap_or(""), tool.number)
            })?;
            let rpm_wanted = op.spindle_rpm.unwrap_or(cutting.spindle_rpm);
            let (rpm, w) = m.clamp_rpm(rpm_wanted);
            if let Some(w) = w {
                out.warnings.push(format!("{}: {w}", op.name));
            }
            let (feed, w) = m.clamp_feed(op.feed.unwrap_or(cutting.feed));
            if let Some(w) = w {
                out.warnings.push(format!("{}: {w}", op.name));
            }
            if !(feed > 0.0) {
                return Err(format!("{}: Vorschub muss größer als 0 sein", op.name));
            }
            let (plunge, w) = m.clamp_plunge(op.plunge_feed.unwrap_or(cutting.plunge_feed).min(feed));
            if let Some(w) = w {
                out.warnings.push(format!("{}: {w}", op.name));
            }
            if !(plunge > 0.0) {
                return Err(format!("{}: Eintauchvorschub muss größer als 0 sein", op.name));
            }
            let stepdown = cutting.stepdown;
            let only_rest = op.only_rest && op.kind.clears();
            let name = op.name.as_str();
            let ws = &mut out.warnings;
            let with = |r: Result<mill2d::Out, String>, ws: &mut Vec<String>| -> Result<Toolpath, String> {
                let o = r.map_err(|e| format!("{name}: {e}"))?;
                ws.extend(o.warnings.into_iter().map(|w| format!("{name}: {w}")));
                Ok(o.toolpath)
            };
            // 6c: Höhen „Von … + Versatz“ der Bearbeitung, sonst die des Setups.
            let mut su = s.clone();
            let mut base = op.kind.clone();
            let mut feed_z: Option<f64> = None;
            if let Some(h) = &op.heights {
                let r = h.resolve(&s.levels()).map_err(|e| format!("{}: {e}", op.name))?;
                su.clearance = r.clearance;
                su.retract = r.retract;
                feed_z = Some(r.feed);
                base = base.with_heights(r.top, r.bottom);
            }
            // 6c: mehrere Ketten nacheinander, gleiche Werte. 9.2: Adaptives 2D nimmt alle
            // Ketten zusammen (eine Kette in einer anderen ist eine Insel).
            let mut kinds = vec![base.clone()];
            // 21 (Analyse A3): 2D-Tasche – eine Kette in einer anderen ist eine Insel dieser
            // Tasche (bleibt stehen), wie in Fusion.
            let mut islands_of: Vec<Vec<Shape>> = vec![Vec::new()];
            if matches!(base, OperationKind::Pocket2D(_)) && !op.more_shapes.is_empty() {
                let all: Vec<Shape> = op.shapes().into_iter().cloned().collect();
                let within = |inner: &Shape, outer: &Shape| -> bool {
                    inner.outline().ok().and_then(|o| o.points(1.0).first().copied()).is_some_and(|q| outer.contains(q))
                        && inner.bounds().zip(outer.bounds()).is_some_and(|((a, b), (c, d))| a[0] >= c[0] && a[1] >= c[1] && b[0] <= d[0] && b[1] <= d[1])
                };
                let outer: Vec<usize> = (0..all.len()).filter(|i| !(0..all.len()).any(|j| j != *i && within(&all[*i], &all[j]))).collect();
                kinds = outer.iter().map(|i| base.with_shape(&all[*i])).collect();
                islands_of = outer
                    .iter()
                    .map(|i| (0..all.len()).filter(|j| !outer.contains(j) && within(&all[*j], &all[*i])).map(|j| all[j].clone()).collect())
                    .collect();
            } else if !matches!(base, OperationKind::Adaptive2D(_)) {
                kinds.extend(op.more_shapes.iter().map(|sh| base.with_shape(sh)));
                islands_of = vec![Vec::new(); kinds.len()];
            }
            let links = op.linking.as_ref().filter(|_| linked).map(|l| mill2d::Links { linking: l, rest: rest.as_ref() });
            let mut toolpath = Toolpath::default();
            // 29: nur „Bahn bearbeiten“ oder der Vorschub geändert: die Bahn der Strategie ist da.
            let plan = memo.plan(n);
            let (known, said) = (plan.is_some(), (ws.len(), out.blockers.len()));
            if let Some(p) = plan {
                toolpath = p.toolpath;
                ws.extend(p.warnings);
                out.blockers.extend(p.blockers);
            }
            for (ki, kind) in kinds.iter().enumerate().filter(|_| !known) {
                let required = match kind {
                    OperationKind::Drilling(p) => p.depth,
                    OperationKind::Facing(p) => p.depth,
                    OperationKind::Contour2D(p) => p.depth,
                    OperationKind::Pocket2D(p) => p.depth,
                    OperationKind::Adaptive2D(p) => p.depth,
                    OperationKind::Slot(p) => p.depth,
                    OperationKind::Bore(p) => p.depth,
                    OperationKind::Circular(p) => p.depth,
                    OperationKind::Thread(p) => p.depth,
                    _ => 0.0,
                };
                if required > tool.flute_length {
                    out.blockers.push(format!("{name}: T{} – Tiefe {required:.3} mm über Schneidenlänge {:.3} mm.", tool.number, tool.flute_length));
                }
                let part = match &kind {
                    OperationKind::Facing(p) => {
                        if !tool.kind.mills() {
                            return Err(format!("{}: Planen geht nicht mit {} T{}", op.name, tool.kind.label(), tool.number));
                        }
                        facing::facing(&su, tool, p, feed, plunge, stepdown)?
                    }
                    OperationKind::Drilling(p) => {
                        if !tool.kind.drills() && !tool.kind.mills() {
                            return Err(format!("{}: Bohren geht nicht mit {} T{}", op.name, tool.kind.label(), tool.number));
                        }
                        if p.depth > tool.flute_length {
                            ws.push(format!("{}: Bohrtiefe {:.1} mm ist tiefer als die Schneidenlänge {:.1} mm", op.name, p.depth, tool.flute_length));
                        }
                        drilling::drilling(&su, tool, p, plunge, stepdown)?
                    }
                    OperationKind::Contour2D(p) => {
                        needs_mill(name, "2D-Kontur", tool, ws)?;
                        deeper_than_flutes(name, p.depth, tool, ws);
                        with(mill2d::contour(&su, tool, p, feed, plunge, stepdown, links.as_ref()), ws)?
                    }
                    OperationKind::Pocket2D(p) => {
                        needs_mill(name, "2D-Tasche", tool, ws)?;
                        deeper_than_flutes(name, p.depth, tool, ws);
                        let mut p = p.clone();
                        if p.open_sides {
                            let floor = p.top.unwrap_or(su.stock.top()) - p.depth;
                            let reach = tool.radius() + p.stock_to_leave.max(0.0) + OPEN_BEYOND;
                            if let Some(w) = widen_open(&[p.shape.clone()], floor, model, reach, name, ws)?.pop() {
                                p.shape = w;
                            }
                        }
                        match islands_of.get(ki).filter(|v| !v.is_empty()) {
                            Some(isl) => {
                                // 22: jede Insel nur bis zu ihrer Oberkante (aus dem Modell).
                                let isl: Vec<(Shape, f64)> = isl.iter().map(|sh| (sh.clone(), island_top(sh, model))).collect();
                                with(mill3d::pocket_islands(&su, tool, &p, &isl, feed, plunge, stepdown, cutting.stepover), ws)?
                            }
                            None => with(mill2d::pocket(&su, tool, &p, feed, plunge, stepdown, cutting.stepover, links.as_ref()), ws)?,
                        }
                    }
                    OperationKind::Adaptive2D(p) => {
                        needs_mill(name, "Adaptives 2D-Schruppen", tool, ws)?;
                        deeper_than_flutes(name, p.depth, tool, ws);
                        let mut all: Vec<Shape> = vec![p.shape.clone()];
                        all.extend(op.more_shapes.iter().cloned());
                        if p.open_sides && !p.stock_contours {
                            let floor = p.top.unwrap_or(su.stock.top()) - p.depth;
                            let reach = tool.radius() + p.stock_to_leave.max(0.0) + OPEN_BEYOND;
                            all = widen_open(&all, floor, model, reach, name, ws)?;
                        }
                        with(mill3d::adaptive2d(&su, tool, p, &all, feed, plunge, stepdown, cutting.stepover * tool.diameter, op.linking.as_ref(), crate::ops::adaptive3d::Pace::of(m, feed)), ws)?
                    }
                    OperationKind::Slot(p) => {
                        needs_mill(name, "Nut", tool, ws)?;
                        deeper_than_flutes(name, p.depth, tool, ws);
                        with(mill2d::slot(&su, tool, p, feed, plunge, stepdown), ws)?
                    }
                    OperationKind::Bore(p) => {
                        needs_mill(name, "Bohrfräsen", tool, ws)?;
                        deeper_than_flutes(name, p.depth, tool, ws);
                        with(mill2d::bore(&su, tool, p, feed, plunge, stepdown), ws)?
                    }
                    OperationKind::Chamfer2D(p) => with(mill2d::chamfer(&su, tool, p, feed, plunge, links.as_ref()), ws)?,
                    OperationKind::Circular(p) => {
                        needs_mill(name, "Kreisförmig", tool, ws)?;
                        deeper_than_flutes(name, p.depth, tool, ws);
                        with(mill2d::circular(&su, tool, p, feed, plunge, stepdown, cutting.stepover * tool.diameter), ws)?
                    }
                    OperationKind::Thread(p) => with(mill2d::thread(&su, tool, p, feed, plunge), ws)?,
                    OperationKind::Engrave(p) => with(mill2d::engrave(&su, tool, p, feed, plunge, stepdown), ws)?,
                    OperationKind::Project(p) => {
                        let mesh = model.ok_or_else(|| format!("{name}: 3D braucht ein Modell im Setup (SETUP → Setup → Modell)"))?;
                        with(mill3d::project(&su, tool, p, mesh, feed, plunge, cutting.stepover * tool.diameter), ws)?
                    }
                    // Taken out before the tool (17 Teil 4).
                    OperationKind::ManualNc(_) | OperationKind::Pattern(_) => Toolpath::default(),
                    OperationKind::Deburr(p) => {
                        let mesh = model.ok_or_else(|| format!("{name}: Entgraten braucht ein Modell im Setup (SETUP → Setup → Modell)"))?;
                        with(crate::ops::deburr::deburr(&su, tool, p, mesh, feed, plunge), ws)?
                    }
                    OperationKind::Guided(p) => with(guided::guided(&su, tool, p, model, feed, plunge, cutting.stepover * tool.diameter, stepdown, op.limits.as_ref()), ws)?,
                    OperationKind::Rough3D(p) => {
                        let mesh = model.ok_or_else(|| format!("{name}: 3D braucht ein Modell im Setup (SETUP → Setup → Modell)"))?;
                        // 30: beim Restmaterial das, was die Bearbeitungen davor stehen ließen.
                        let start = match (&rest, &initial) {
                            // Der Versatz rechnet schnell: ganz rechnen, dann weglassen.
                            (Some(r), _) if only_rest && p.adaptive && !out.sections.is_empty() => Some(mill3d::Start { rest: r, who: mill3d::Start::OPS }),
                            (_, Some(r)) => Some(mill3d::Start { rest: r, who: mill3d::Start::SETUP }),
                            _ => None,
                        };
                        with(mill3d::rough(&su, tool, p, mesh, feed, plunge, stepdown, cutting.stepover * tool.diameter, op.limits.as_ref(), op.linking.as_ref(), start, crate::ops::adaptive3d::Pace::of(m, feed)), ws)?
                    }
                    OperationKind::Parallel3D(p) => {
                        let mesh = model.ok_or_else(|| format!("{name}: 3D braucht ein Modell im Setup (SETUP → Setup → Modell)"))?;
                        with(mill3d::parallel(&su, tool, p, mesh, feed, plunge, cutting.stepover * tool.diameter, op.limits.as_ref()), ws)?
                    }
                    OperationKind::Flat3D(p) => {
                        let mesh = model.ok_or_else(|| format!("{name}: 3D braucht ein Modell im Setup (SETUP → Setup → Modell)"))?;
                        // 19: Horizontal braucht das Restmaterial (Einfahren mit Rampe darüber).
                        let own;
                        let r = match (&rest, p.horizontal) {
                            (Some(r), _) => Some(r),
                            (None, true) => {
                                let mut r = crate::linking::Rest::new(&s.stock);
                                for sec in &out.sections {
                                    r.cut_path(&crate::stocksim::SimCutter::of(&sec.tool), &sec.toolpath);
                                }
                                own = r;
                                Some(&own)
                            }
                            (None, false) => None,
                        };
                        with(mill3d::flat(&su, tool, p, mesh, feed, plunge, cutting.stepover * tool.diameter, op.limits.as_ref(), r), ws)?
                    }
                    // 17 Teil 4: Steil & Flach – steil Z-Ebenen, flach HSC-Kontur, 3° Überlappung.
                    OperationKind::Surface3D(p) if matches!(p.pattern, SurfacePattern::SteepShallow | SurfacePattern::Corner) => {
                        let mesh = model.ok_or_else(|| format!("{name}: 3D braucht ein Modell im Setup (SETUP → Setup → Modell)"))?;
                        let thr = if p.min_slope > 0.0 { p.min_slope } else { 45.0 };
                        let so = p.stepover.unwrap_or(cutting.stepover * tool.diameter);
                        // 17 Teil 4, Ecken: nur wo das Referenzwerkzeug Rest lässt.
                        let rest = if p.pattern == SurfacePattern::Corner {
                            let n = p.ref_tool.ok_or_else(|| format!("{name}: Ecken braucht ein Referenzwerkzeug (das größere Werkzeug, das vorher geschlichtet hat)"))?;
                            let rt = lib.get(n).ok_or_else(|| format!("{name}: Referenzwerkzeug T{n} fehlt in der Werkzeugbibliothek"))?;
                            let rc = mill3d::cutter(rt).map_err(|e| format!("{name}: Referenzwerkzeug: {e}"))?;
                            let c = mill3d::cutter(tool).map_err(|e| format!("{name}: {e}"))?;
                            if rc.radius <= c.radius + 1e-9 && rc.corner <= c.corner + 1e-9 {
                                ws.push(format!("{name}: Referenzwerkzeug T{n} ist nicht größer als T{} – es bleibt kaum Rest", tool.number));
                            }
                            let rest_min = if p.rest_min > 0.0 { p.rest_min } else { 0.05 };
                            let (region, thick, share) = crate::ops::corner::rest_map(mesh, &su.stock, rc.grown(p.stock_to_leave.max(0.0)), c.grown(p.stock_to_leave.max(0.0)), rest_min).map_err(|e| format!("{name}: {e}"))?;
                            if share <= 0.0 {
                                return Err(format!("{name}: T{n} lässt nirgends mehr als {rest_min:.2} mm Rest – Ecken hat nichts zu tun"));
                            }
                            let _ = thick;
                            Some(std::sync::Arc::new(region))
                        } else {
                            None
                        };
                        let limited = |range: [f64; 2]| {
                            let mut l = op.limits.clone().unwrap_or_default();
                            l.rest = rest.clone();
                            // Eine eigene Neigung der Bearbeitung schneidet den Bereich weiter ein.
                            l.slope = Some(match l.slope {
                                Some([a, b]) => [range[0].max(a), range[1].min(b)],
                                None => range,
                            });
                            l
                        };
                        let sd = p.steep_stepdown.filter(|v| *v > 0.0).unwrap_or(so);
                        let steep_lim = limited([(thr - 3.0).max(0.0), 90.0]);
                        // Flache Bereiche meiden: ab 1° Neigung (ganz Ebenes bleibt).
                        let flat_lim = limited([if p.avoid_flat { 1.0 } else { 0.0 }, (thr + 3.0).min(90.0)]);
                        let steep = Surface3DParams { pattern: SurfacePattern::Contour, min_slope: (thr - 3.0).max(0.0), stepover: Some(sd), ..p.clone() };
                        let flat = Surface3DParams { pattern: SurfacePattern::Scallop, min_slope: 0.0, stepover: Some(so), ..p.clone() };
                        let mut tp = Toolpath::default();
                        if steep_lim.slope.is_some_and(|[a, b]| a < b) {
                            tp.moves.extend(with(mill3d::surface(&su, tool, &steep, mesh, feed, plunge, sd, Some(&steep_lim)), ws)?.moves);
                        }
                        if p.shallow_parallel && flat_lim.slope.is_some_and(|[a, b]| a < b) {
                            let par = Parallel3DParams {
                                top: p.top,
                                bottom: p.bottom,
                                stepover: Some(so),
                                angle: 0.0,
                                tolerance: p.tolerance,
                                both_ways: true,
                                silhouette: true,
                                stock_to_leave: p.stock_to_leave,
                                skip_flat: false,
                            };
                            tp.moves.extend(with(mill3d::parallel(&su, tool, &par, mesh, feed, plunge, so, Some(&flat_lim)), ws)?.moves);
                        } else if flat_lim.slope.is_some_and(|[a, b]| a < b) {
                            // Die steilen Wände, die HSC-Kontur auslässt, fährt hier der steile Teil.
                            let flat_out = mill3d::surface(&su, tool, &flat, mesh, feed, plunge, so, Some(&flat_lim)).map(|mut o| {
                                o.warnings.retain(|w| !w.starts_with("steile Wände"));
                                o
                            });
                            tp.moves.extend(with(flat_out, ws)?.moves);
                        }
                        tp
                    }
                    OperationKind::Surface3D(p) => {
                        let mesh = model.ok_or_else(|| format!("{name}: 3D braucht ein Modell im Setup (SETUP → Setup → Modell)"))?;
                        let so = match p.pattern {
                            SurfacePattern::Contour => stepdown,
                            _ => cutting.stepover * tool.diameter,
                        };
                        with(mill3d::surface(&su, tool, p, mesh, feed, plunge, so, op.limits.as_ref()), ws)?
                    }
                };
                toolpath.moves.extend(part.moves);
            }
            drop(links);
            // 30: Nur Restmaterial.
            if only_rest && !known && out.sections.is_empty() && initial.is_none() {
                out.warnings.push(format!("{name}: „Nur Restmaterial“ spart hier nichts – davor wurde noch nichts weggenommen (nur Hinweis)"));
            } else if only_rest && !known && !toolpath.moves.is_empty() {
                let c = crate::stocksim::SimCutter::of(tool);
                let (mut left, margin) = match &initial {
                    Some(r) => (r.clone(), 0.5 * r.cell()),
                    None => (crate::linking::Rest::fine(&s.stock), 0.0),
                };
                for sec in &out.sections {
                    left.cut_path(&crate::stocksim::SimCutter::of(&sec.tool), &sec.toolpath);
                }
                let k = crate::rest_only::only_rest(&toolpath, &mut left, &c, margin, crate::rest_only::Ways { safe: su.retract, plunge, air: m.max_feed.max(feed), rapids: m.rapids() });
                toolpath = k.toolpath;
                out.warnings.push(if toolpath.moves.is_empty() {
                    format!("{name}: kein Restmaterial – die Bearbeitungen davor haben hier schon alles weggenommen (kommt nicht in den G-Code)")
                } else if k.after < 0.995 * k.before {
                    format!("{name}: nur Restmaterial – {:.0} von {:.0} mm Fräsweg bleiben (nur Hinweis)", k.after, k.before)
                } else {
                    format!("{name}: „Nur Restmaterial“ spart hier nichts – fast überall steht noch Material (nur Hinweis)")
                });
            }
            if !known {
                memo.planned(n, || crate::memo::Plan { toolpath: toolpath.clone(), warnings: out.warnings[said.0..].to_vec(), blockers: out.blockers[said.1..].to_vec() });
            }
            // 21 (Analyse C2): Helix und Rampen hinein mit dem Rampenvorschub (Fusion), nicht
            // mit dem Schnittvorschub. Nur wo abwärts mit Seitwärtsbewegung eine Rampe ist –
            // bei Kreisförmig, Bohrfräsen, Gewinde und 3D-Schlichten ist das der Schnitt selbst.
            if matches!(
                op.kind,
                OperationKind::Pocket2D(_)
                    | OperationKind::Adaptive2D(_)
                    | OperationKind::Contour2D(_)
                    | OperationKind::Slot(_)
                    | OperationKind::Rough3D(_)
                    | OperationKind::Facing(_)
                    | OperationKind::Chamfer2D(_)
                    | OperationKind::Engrave(_)
            ) {
                let ramp = match op.ramp_feed {
                    Some(f) if f > 0.0 => m.clamp_feed(f).0.min(feed),
                    _ => plunge,
                };
                // 29: der neue Rechenkern gibt Helix und Rampe schon den Eintauchvorschub.
                let core = matches!(op.kind, OperationKind::Adaptive2D(_)) || matches!(&op.kind, OperationKind::Rough3D(p) if p.adaptive);
                toolpath = ramp_feed(toolpath, feed, ramp, core.then_some(plunge));
            }
            // 17 Teil 4: Bahn bearbeiten (Durchgang löschen, Einstieg verschieben, umkehren, kürzen).
            if !op.edits.is_empty() {
                // Ebenen sind eigene Durchgänge bei 2D und beim 3D-Schruppen.
                let levels = !op.kind.is_3d() || matches!(op.kind, OperationKind::Rough3D(_));
                let (tp, notes) = crate::edit::apply(&toolpath, &op.edits, su.retract, su.clearance, plunge, levels);
                toolpath = tp;
                out.warnings.extend(notes.into_iter().map(|n| format!("{}: {n}", op.name)));
            }
            // 13: Vorschubhöhe – im Eilgang bis dorthin, erst dann mit Eintauchvorschub.
            if let Some(fz) = feed_z {
                toolpath = toolpath.with_feed_height(su.retract, fz);
            }
            // 17: Verbindungen (Rückzugsart, Werkzeug unten halten) mit dem Restmaterial; das
            // Restmaterial geht mit jeder Bearbeitung mit.
            let mut share = crate::feeds::Share::default();
            let mut paced = None;
            if let Some(r) = rest.as_mut() {
                let c = crate::stocksim::SimCutter::of(tool);
                // 22 (JAK 24.12.): zweite Aufspannung – Stücke der Bahn, die nur noch Luft fräsen
                // (das Setup davor hat dort schon alles weggenommen), fallen weg; für alle
                // Strategien (vorher kannte nur das Schruppen das Material aus Setup 1).
                if initial.is_some() && !matches!(op.kind, OperationKind::Drilling(_) | OperationKind::ManualNc(_)) {
                    let (t, gone, kept) = crate::linking::drop_air(&toolpath, r, c.radius, su.retract);
                    if gone > 0 {
                        toolpath = t;
                        out.warnings.push(if kept == 0 {
                            format!("{}: hier ist nichts mehr zu fräsen – das Setup davor hat das Material schon weggenommen (kommt nicht in den G-Code)", op.name)
                        } else {
                            format!("{}: {gone} von {} Stück(en) der Bahn weggelassen – dort hat das Setup davor schon alles weggenommen", op.name, gone + kept)
                        });
                    }
                }
                let mut uncut = r.clone();
                let before = r.clone();
                if let Some(l) = op.linking.as_ref().filter(|_| linked) {
                    toolpath = crate::linking::relink(&toolpath, l, r, &c, feed).0;
                }
                // 21 (A1/R6): kein Eilgang ins Material, das noch steht (z. B. eine Bohrung, die ein
                // größerer Fräser davor nicht räumen konnte) – dort mit Eintauchvorschub hinein.
                if !matches!(op.kind, OperationKind::Drilling(_)) {
                    let mut probe = before;
                    let (t, n) = crate::linking::guard_rapids(&toolpath, &mut probe, &c, su.clearance, plunge, careful);
                    if n > 0 {
                        toolpath = t;
                        out.warnings.push(format!(
                            "{}: {n} Verbindungsfahrt(en) wären im Eilgang durchs Material gegangen – automatisch höher gelegt bzw. mit Eintauchvorschub (nur Hinweis)",
                            op.name
                        ));
                    }
                    *r = probe;
                } else {
                    r.cut_path(&c, &toolpath);
                }
                // 29: Vorschub anpassen, Luftanteil messen.
                let pace = (op.adapt_feed && op.kind.adapts_feed()).then(|| {
                    let accel = m.accel.unwrap_or([300.0, 300.0, 80.0]);
                    crate::feeds::Pace {
                        feed,
                        air: m.max_feed.max(feed),
                        air_z: m.rapids()[2],
                        accel: [accel[0].min(accel[1]), accel[2]],
                        load: match &op.kind {
                            OperationKind::Rough3D(p) if p.adaptive => Some([p.stepdown.unwrap_or(stepdown), p.stepover.unwrap_or(cutting.stepover * tool.diameter)]),
                            OperationKind::Adaptive2D(p) => Some([p.stepdown.unwrap_or(stepdown), p.stepover.unwrap_or(cutting.stepover * tool.diameter)]),
                            _ => None,
                        },
                    }
                });
                if !op.adapt_feed {
                    // Der Rechenkern fährt Wege ohne Schnitt von sich aus schneller.
                    for mv in &mut toolpath.moves {
                        if let crate::toolpath::Move::Linear { feed: f, .. } | crate::toolpath::Move::Arc { feed: f, .. } = mv {
                            *f = f.min(feed.max(plunge));
                        }
                    }
                }
                let (tp, sh) = crate::feeds::adapt(&toolpath, &mut uncut, &s.stock, &c, m.rapids(), pace.as_ref());
                share = sh;
                let base = std::mem::replace(&mut toolpath, tp);
                paced = pace.map(|p| (p, base));
            }
            // A3: 2D-Strategien kennen das Modell nicht (wie in Fusion). Darum hier prüfen, ob
            // die Bahn ins Teil schneidet – Gravieren, Fase und Gewinde sollen das, die anderen nicht.
            if let Some(mesh) = model
                && matches!(
                    op.kind,
                    OperationKind::Facing(_)
                        | OperationKind::Contour2D(_)
                        | OperationKind::Pocket2D(_)
                        | OperationKind::Adaptive2D(_)
                        | OperationKind::Slot(_)
                        | OperationKind::Bore(_)
                        | OperationKind::Circular(_)
                )
                && let Some(g) = model_gouge(&toolpath, tool, mesh)
            {
                out.blockers.push(format!("{}: Die Bahn verletzt das Modell bei X {} Y {} Z {}.",op.name,gmm(g.at[0]),gmm(g.at[1]),gmm(g.at[2])));
                out.warnings.push(format!(
                    "{}: Achtung – die Bahn fräst bis {} mm tief ins Teil (bei X {} Y {}, Z {}). \
                     2D-Strategien schützen das Modell nicht. Stehen bleibende Stellen (Zapfen, Inseln) \
                     als eigene Kette auswählen oder Adaptives 3D-Schruppen nehmen.",
                    op.name,
                    gmm(g.depth),
                    gmm(g.at[0]),
                    gmm(g.at[1]),
                    gmm(g.at[2])
                ));
            }
            let min_z = toolpath.min_z().unwrap_or(su.clearance);
            if min_z < s.stock.min[2] - 1e-9 {
                out.warnings.push(format!("{}: Werkzeug fährt {:.2} mm unter das Rohteil (Tisch!)", op.name, s.stock.min[2] - min_z));
            }
            out.sections.push(Section {
                name: op.name.clone(),
                kind: op.kind.label(),
                tool: tool.clone(),
                spindle_rpm: rpm.round(),
                coolant: op.coolant.unwrap_or(tool.coolant),
                toolpath,
                min_z,
                before: std::mem::take(&mut manual),
                pattern: None,
                share,
                paced,
                allow_cut: {
                    // Fase/Entgraten: die Fase ist (meist) nicht im Modell gezeichnet.
                    let fase = |w: f64| w / (tool.tip_angle / 2.0).clamp(5.0, 85.0).to_radians().tan() + 0.02;
                    match &op.kind {
                        OperationKind::Chamfer2D(p) => fase(p.width),
                        OperationKind::Deburr(p) => fase(p.width),
                        OperationKind::Engrave(p) => p.depth + 0.02,
                        // 25: das Gewinde schneidet gewollt in die Wand des Kernlochs bzw. in den
                        // Bolzen – nur wenn im Modell auch eines steht.
                        OperationKind::Thread(p) if model.is_some_and(|m| thread_has_core(p, su.stock.top(), m)) => p.depth + p.pitch + 0.02,
                        // Projektion fährt mit der Mitte auf der Kante: der Fräser schneidet gewollt ins Teil.
                        OperationKind::Guided(p) if p.pattern == GuidedPattern::Trace => guided::trace_depth(p),
                        _ => 0.0,
                    }
                },
            });
            // 29: abgebrochen: nichts Halbes weitergeben.
            crate::stop::check().map_err(|_| "Rechnung abgebrochen".to_string())?;
            memo.done(n, || crate::memo::State { out: out.clone(), rest: rest.clone(), manual: manual.clone() });
        }
        out.after = manual;
        if out.sections.is_empty() {
            return Err(if self.operations.iter().all(|o| o.kind.without_tool()) {
                "Noch keine Bearbeitung im Setup. So geht es: in der Leiste z. B. 2D ▾ → 2D-Tasche wählen, \
                 die Kante am Modell anklicken und mit OK anlegen."
                    .into()
            } else {
                "Alle Bearbeitungen sind unterdrückt. Im Browser mit Rechtsklick → „Aktivieren“ wieder einschalten.".into()
            });
        }
        // 21 (Analyse R8): Spannung prüfen (Rohteil unter den Backen, nicht gespannt …).
        out.add_holding(s.holding(self.machine.table()));
        // 21 (Analyse B6): Löcher und Vertiefungen im Modell, die noch keine Bearbeitung ausräumt.
        if let (Some(mesh), Some(r)) = (model, rest.as_ref()) {
            if let Some(w) = unmachined_note(s, mesh, r) {
                out.warnings.push(w);
            }
        }
        // 6c: mehrere Ketten geben dieselben Hinweise mehrfach – jeden nur einmal zeigen.
        let mut seen = std::collections::BTreeSet::new();
        out.warnings.retain(|w| seen.insert(w.clone()));
        let tools: std::collections::BTreeSet<u32> = out.sections.iter().map(|s| s.tool.number).collect();
        if m.tool_change == crate::machine::ToolChangeMode::Automatic && m.magazine_pockets > 0 {
            for t in &tools {
                if *t > m.magazine_pockets {
                    out.warnings.push(format!("T{t} hat keinen Platz im Magazin ({} Plätze)", m.magazine_pockets));
                }
            }
        }
        Ok(out)
    }

    /// As JSON. Never panics: a failure (not expected for plain numbers and text) is returned.
    #[cfg(feature = "serde")]
    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| format!("NC-Programm nicht speicherbar: {e}"))
    }

    #[cfg(feature = "serde")]
    pub fn from_json(s: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(s)
    }
}

/// German number with comma, two decimals at most ("9", "0,35").
fn gmm(v: f64) -> String {
    let s = format!("{:.2}", (v * 100.0).round() / 100.0 + 0.0);
    let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    s.replace('.', ",")
}

/// A3: Where a toolpath cuts into the model the deepest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gouge {
    /// How far the tip is below the lowest allowed Z there, mm.
    pub depth: f64,
    /// Tip position (work coordinates).
    pub at: P3,
}

/// 25: Whether the model has the core hole (inside thread) or the free space round the stud
/// (outside thread) that a thread needs at every place. Without it the thread mill would run into
/// solid part.
fn thread_has_core(p: &ThreadParams, stock_top: f64, mesh: &TriMesh) -> bool {
    let h = mill2d::thread_height(p.pitch, p.internal);
    let bottom = p.top.unwrap_or(stock_top) - p.depth;
    let probe = crate::surface::Cutter::new(0.01, 0.0);
    // Innen: knapp innerhalb des Kernlochs ist Luft bis zur Gewindetiefe. Außen: knapp neben
    // dem Nenndurchmesser ebenso. 0,1 mm Luft für die Facetten des Modells.
    let r = if p.internal { p.diameter / 2.0 - h - 0.1 } else { p.diameter / 2.0 + 0.1 };
    r > 0.0
        && p.holes.iter().all(|c| {
            (0..16).all(|i| {
                let a = std::f64::consts::TAU * i as f64 / 16.0;
                mesh.drop(probe, c[0] + r * a.cos(), c[1] + r * a.sin()).is_none_or(|z| z <= bottom + 0.05)
            })
        })
}

/// A3: Checks the cutting moves of `path` against `mesh` with the tool's cutter (made 0,03 mm
/// slimmer, so a contour that just touches a wall is fine). Returns the deepest cut into the
/// model deeper than 0,05 mm, or `None`. Rapids are not checked here (the simulation does).
pub fn model_gouge(path: &Toolpath, tool: &Tool, mesh: &TriMesh) -> Option<Gouge> {
    use crate::toolpath::Move;
    const SLIM: f64 = 0.03;
    const DEEP: f64 = 0.05;
    let r = (tool.radius() - SLIM).max(0.01);
    let corner = match tool.kind {
        ToolKind::BallEndMill => r,
        ToolKind::BullNoseEndMill => tool.corner_radius.min(r),
        _ => 0.0,
    };
    let c = crate::surface::Cutter::new(r, corner);
    let mut buf = Vec::new();
    let mut worst: Option<Gouge> = None;
    let mut check = |p: P3, buf: &mut Vec<u32>| {
        if let Some(z) = mesh.drop_with(c, p[0], p[1], buf) {
            let d = z - p[2];
            if d > DEEP && worst.is_none_or(|w| d > w.depth) {
                worst = Some(Gouge { depth: d, at: p });
            }
        }
    };
    // Samples about every 0,5 mm, at most 400 000 in all.
    let e = path.expanded();
    let (_, cut, _) = e.lengths([0.0, 0.0, 0.0]);
    let step = (cut / 400_000.0).max(0.5);
    let mut cur: Option<P3> = None;
    for mv in &e.moves {
        match *mv {
            Move::Rapid(p) => cur = Some(p),
            Move::Linear { to, .. } => {
                if let Some(a) = cur {
                    let l = crate::toolpath::dist(a, to);
                    let n = ((l / step).ceil() as usize).max(1);
                    for i in 1..=n {
                        let k = i as f64 / n as f64;
                        check([a[0] + (to[0] - a[0]) * k, a[1] + (to[1] - a[1]) * k, a[2] + (to[2] - a[2]) * k], &mut buf);
                    }
                } else {
                    check(to, &mut buf);
                }
                cur = Some(to);
            }
            Move::Arc { to, center, clockwise, .. } => {
                if let Some(a) = cur {
                    let rad = (a[0] - center[0]).hypot(a[1] - center[1]);
                    let a0 = (a[1] - center[1]).atan2(a[0] - center[0]);
                    let a1 = (to[1] - center[1]).atan2(to[0] - center[0]);
                    let mut sweep = if clockwise { a0 - a1 } else { a1 - a0 };
                    sweep = sweep.rem_euclid(std::f64::consts::TAU);
                    if sweep < 1e-12 {
                        sweep = std::f64::consts::TAU;
                    }
                    let n = (((rad * sweep) / step).ceil() as usize).max(1);
                    let sign = if clockwise { -1.0 } else { 1.0 };
                    for i in 1..=n {
                        let k = i as f64 / n as f64;
                        let ang = a0 + sign * sweep * k;
                        check([center[0] + rad * ang.cos(), center[1] + rad * ang.sin(), a[2] + (to[2] - a[2]) * k], &mut buf);
                    }
                }
                cur = Some(to);
            }
            Move::Drill { .. } => {}
        }
    }
    worst
}

#[cfg(test)]
mod setup_6a_tests {
    use super::*;
    use crate::stock::{OriginMode, StockSpec};

    fn bar() -> ModelExtent {
        ModelExtent::from_points([[0.0, 0.0, 0.0], [155.665, 20.0, 9.0]]).expect("points")
    }

    /// 14: zweite Aufspannung. Setup 1 wie gezeichnet mit 1 mm Rohteil oben und 2 mm unten;
    /// Setup 2 „Gewendet um X“ mit dem Rohteil aus Setup 1: gleiches Rohteil, die frühere
    /// Unterseite ist jetzt oben, Nullpunkt wieder links vorne oben. Modellpunkte kommen über
    /// to_work/to_world unverändert zurück; die Oberkante des Modells liegt in Setup 2 unten.
    #[test]
    fn a_second_setup_turned_over_takes_the_stock_from_the_first() {
        use crate::stock::OriginMode;
        let mut s1 = Setup::new("Setup1", [1.0; 3]);
        s1.stock_spec = StockSpec { mode: StockMode::RelativeBox, top: 1.0, bottom: 2.0, ..StockSpec::default() };
        s1.origin_spec = OriginSpec { mode: OriginMode::StockBoxPoint, point: [0, 0, 2], at: None };
        s1.place(&bar()).expect("setup 1");
        assert_eq!((s1.stock.min, s1.stock.max), ([0.0, 0.0, -12.0], [155.665, 20.0, 0.0]));
        for o in [Orientation::FLIP_X, Orientation::FLIP_Y] {
            let mut s2 = Setup::new("Setup2", [1.0; 3]);
            s2.orientation = o;
            s2.stock_spec = StockSpec { mode: StockMode::FromPrevious, ..StockSpec::default() };
            s2.origin_spec = s1.origin_spec;
            assert!(s2.place(&bar()).is_err(), "ohne Setup davor");
            s2.place_after(&bar(), Some(&s1)).expect("setup 2");
            let d = |a: P3, b: P3| (0..3).map(|i| (a[i] - b[i]).abs()).fold(0.0, f64::max);
            assert!(d(s2.stock.min, [0.0, 0.0, -12.0]) < 1e-9 && d(s2.stock.max, [155.665, 20.0, 0.0]) < 1e-9, "{o:?}: {:?}", s2.stock);
            // Modell-Oberkante (Z 9) liegt 1 mm Rohteil + 9 mm Teil tiefer als vorher die Unterseite:
            // jetzt Unterseite des Modells oben, 2 mm unter der Rohteiloberkante.
            let [zb, zt] = s2.model_z.expect("model z");
            assert!((zt + 2.0).abs() < 1e-9 && (zb + 11.0).abs() < 1e-9, "{o:?}: {zb} {zt}");
            for w in [[0.0, 0.0, 0.0], [155.665, 20.0, 9.0], [10.0, 3.0, 4.5]] {
                assert!(d(s2.to_world(s2.to_work(w)), w) < 1e-9);
                assert!(d(s1.to_world(s1.to_work(w)), w) < 1e-9);
            }
            // Ein Punkt oben links vorne am Modell ist in Setup 2 unten.
            let p = s2.to_work([0.0, 0.0, 9.0]);
            assert!((p[2] + 11.0).abs() < 1e-9, "{o:?}: {p:?}");
        }
    }

    /// 16: Setup 2 mit der Vorderseite oben (Teil auf die Seite gelegt), Rohteil aus Setup 1:
    /// aus 155,665 × 20 × 12 wird 155,665 × 12 × 20; die Vorderseite des Modells (Y 0) liegt
    /// oben; hin und zurück bleibt jeder Punkt gleich.
    #[test]
    fn a_setup_with_the_part_on_its_side() {
        use crate::stock::{OriginMode, PartSide};
        let mut s1 = Setup::new("Setup1", [1.0; 3]);
        s1.stock_spec = StockSpec { mode: StockMode::RelativeBox, top: 1.0, bottom: 2.0, ..StockSpec::default() };
        s1.origin_spec = OriginSpec { mode: OriginMode::StockBoxPoint, point: [0, 0, 2], at: None };
        s1.place(&bar()).expect("setup 1");
        for turn in 0..4 {
            let mut s2 = Setup::new("Setup2", [1.0; 3]);
            s2.orientation = Orientation::new(PartSide::Front, turn);
            s2.stock_spec = StockSpec { mode: StockMode::FromPrevious, ..StockSpec::default() };
            s2.origin_spec = s1.origin_spec;
            s2.place_after(&bar(), Some(&s1)).expect("setup 2");
            let size = s2.stock.size();
            let want = if turn % 2 == 0 { [155.665, 12.0, 20.0] } else { [12.0, 155.665, 20.0] };
            assert!((0..3).all(|k| (size[k] - want[k]).abs() < 1e-9), "{turn}: {size:?}");
            // Vorderseite (Modell Y 0) ist oben bündig mit dem Rohteil (Rohteil hat vorne 0 Zugabe).
            assert!(s2.to_work([10.0, 0.0, 4.0])[2].abs() < 1e-9, "{turn}");
            let d = |a: P3, b: P3| (0..3).map(|i| (a[i] - b[i]).abs()).fold(0.0, f64::max);
            for w in [[0.0, 0.0, 0.0], [155.665, 20.0, 9.0], [10.0, 3.0, 4.5]] {
                assert!(d(s2.to_world(s2.to_work(w)), w) < 1e-9);
            }
        }
    }

    #[test]
    fn placing_turns_model_stock_into_work_coordinates() {
        let mut s = Setup::new("Setup1", [100.0, 100.0, 20.0]);
        s.stock_spec = StockSpec { side: 1.0, top: 1.0, ..StockSpec::default() };
        s.place(&bar()).expect("placed");
        // Links vorne oben of the stock is X0 Y0 Z0: the stock runs from Z-10 to Z0.
        assert_eq!(s.origin_world, [-1.0, -1.0, 10.0]);
        assert!(s.stock.min[0].abs() < 1e-9 && (s.stock.max[0] - 157.665).abs() < 1e-9 && (s.stock.min[2] + 10.0).abs() < 1e-9);
        assert!(s.stock.top().abs() < 1e-9 && (s.clearance - 15.0).abs() < 1e-9 && (s.retract - 5.0).abs() < 1e-9);
        // Origin at the bottom middle: the top is Z+10, heights move with it.
        s.origin_spec = OriginSpec { mode: OriginMode::StockBoxPoint, point: [1, 1, 0], at: None };
        let d = s.place(&bar()).expect("placed");
        assert!((s.stock.top() - 10.0).abs() < 1e-9 && (s.clearance - 25.0).abs() < 1e-9 && (s.retract - 15.0).abs() < 1e-9);
        assert!((d[0] + 157.665 / 2.0).abs() < 1e-9, "{d:?}");
        assert!((d[2] - 10.0).abs() < 1e-9);
        assert_eq!(Setup::wcs_from_call(0), Some(54));
        assert_eq!(Setup::wcs_from_call(2), Some(55));
        assert_eq!(Setup::wcs_from_call(7), None);
    }

    #[test]
    fn operations_follow_a_moved_origin() {
        let lib = ToolLibrary::standard(24_000.0);
        let mut setup = Setup::new("Setup1", [100.0, 100.0, 20.0]);
        setup.stock_spec = StockSpec { side: 1.0, top: 1.0, ..StockSpec::default() };
        setup.place(&bar()).expect("placed");
        let tool = lib.tools.iter().find(|t| t.kind.mills()).expect("a mill").number;
        // A hole Ø10 at model X 20, Y 10 (work X 21, Y 11 with origin links vorne oben).
        let hole = Shape::Circle { center: [21.0, 11.0], diameter: 10.0 };
        let op = Operation::new(
            "Tasche1",
            tool,
            OperationKind::Pocket2D(PocketParams { open_sides: false, shape: hole, top: None, depth: 3.0, stepdown: None, stepover: None, stock_to_leave: 0.0, ramp_angle: 2.0 }),
        );
        let mut prog = NcProgram { number: 1001, name: "P".into(), comment: String::new(), machine: Machine::jak_mill(), setup, operations: vec![op] };
        let before = prog.compute(&lib).expect("computes");
        let world_min = |c: &Computed, o: P3| c.sections[0].toolpath.min_z().map(|z| z + o[2]);
        let o1 = prog.setup.origin_world;
        prog.setup.origin_spec = OriginSpec { mode: OriginMode::StockBoxPoint, point: [1, 1, 0], at: None };
        let d = prog.setup.place(&bar()).expect("placed");
        prog.shift_work(d);
        let OperationKind::Pocket2D(p) = &prog.operations[0].kind else { panic!("pocket") };
        let Shape::Circle { center, .. } = p.shape else { panic!("circle") };
        // Same model point: work + origin.
        assert!((center[0] + prog.setup.origin_world[0] - 20.0).abs() < 1e-9 && (center[1] + prog.setup.origin_world[1] - 10.0).abs() < 1e-9);
        let after = prog.compute(&lib).expect("computes");
        let (a, b) = (world_min(&before, o1).expect("z"), world_min(&after, prog.setup.origin_world).expect("z"));
        assert!((a - b).abs() < 1e-9, "floor at the same model height: {a} {b}");
    }

    #[test]
    fn no_operation_gives_a_clear_way_on() {
        let lib = ToolLibrary::standard(24_000.0);
        let prog = NcProgram {
            number: 1001,
            name: "P".into(),
            comment: String::new(),
            machine: Machine::jak_mill(),
            setup: Setup::new("Setup1", [100.0, 100.0, 20.0]),
            operations: vec![],
        };
        let e = prog.compute(&lib).expect_err("nothing to do");
        assert!(e.contains("2D-Tasche") && !e.contains("aktive Bearbeitung"), "{e}");
    }
}

/// 19: so weit fährt der Fräser an einer offenen Seite über die Kante hinaus, mm.
const OPEN_BEYOND: f64 = 1.0;

/// 19: „Offene Seiten erkennen“ für die Ketten einer Tasche: äußere Ketten (nicht in einer
/// anderen) mit offenen Seiten werden erweitert, Inseln bleiben. Ohne Modell bleibt alles und
/// es kommt ein Hinweis.
/// 22 (JAK 24.12.: 2D-Tasche mit niedrigerer Insel): Oberkante einer Insel = höchste Stelle
/// des Modells in ihr (Nadel von oben an bis zu 49 Punkten, 0,3 mm vom Rand weg). Ohne Modell
/// oder ohne Treffer: unbekannt (`f64::INFINITY`, Insel über die ganze Tiefe wie bisher).
fn island_top(sh: &Shape, model: Option<&TriMesh>) -> f64 {
    let (Some(mesh), Ok(out), Some((lo, hi))) = (model.filter(|m| !m.is_empty()), sh.outline(), sh.bounds()) else {
        return f64::INFINITY;
    };
    let line = out.polyline_step(0.2);
    let needle = crate::surface::Cutter::new(0.01, 0.0);
    let mut buf = Vec::new();
    let mut best = f64::NEG_INFINITY;
    for j in 0..7 {
        for i in 0..7 {
            let q = [lo[0] + (hi[0] - lo[0]) * (i as f64 + 0.5) / 7.0, lo[1] + (hi[1] - lo[1]) * (j as f64 + 0.5) / 7.0];
            if !line.contains(q) || line.distance(q) < 0.3 {
                continue;
            }
            if let Some(t) = mesh.drop_with(needle, q[0], q[1], &mut buf) {
                best = best.max(t);
            }
        }
    }
    if best.is_finite() { best } else { f64::INFINITY }
}

fn widen_open(shapes: &[Shape], floor: f64, model: Option<&TriMesh>, reach: f64, name: &str, ws: &mut Vec<String>) -> Result<Vec<Shape>, String> {
    let Some(mesh) = model else {
        ws.push(format!("{name}: Offene Seiten erkennen braucht das Modell im Setup – die Tasche bleibt, wie angeklickt"));
        return Ok(shapes.to_vec());
    };
    let lines: Vec<Option<crate::geom2d::Polyline>> = shapes.iter().map(|s| s.outline().ok().map(|o| o.polyline_step(0.5))).collect();
    let mut out = Vec::with_capacity(shapes.len());
    let (mut widened, mut blocked, mut tried) = (0usize, 0usize, 0usize);
    for (i, sh) in shapes.iter().enumerate() {
        let probe = lines[i].as_ref().and_then(|l| l.pts.first().copied());
        let island = probe.is_some_and(|q| lines.iter().enumerate().any(|(j, l)| j != i && l.as_ref().is_some_and(|l| l.contains(q))));
        if island {
            out.push(sh.clone());
            continue;
        }
        tried += 1;
        match crate::open_sides::detect(sh, floor, mesh, reach)? {
            crate::open_sides::OpenSides::Widened(w, n) => {
                widened += n;
                out.push(w);
            }
            crate::open_sides::OpenSides::Blocked(n) => {
                blocked += n;
                out.push(sh.clone());
            }
            crate::open_sides::OpenSides::None => out.push(sh.clone()),
        }
    }
    let r = if widened > 0 {
        crate::open_sides::OpenSides::Widened(Shape::Polygon { points: Vec::new() }, widened)
    } else if blocked > 0 {
        crate::open_sides::OpenSides::Blocked(blocked)
    } else {
        crate::open_sides::OpenSides::None
    };
    if tried > 0
        && let Some(n) = crate::open_sides::note(&r, OPEN_BEYOND)
    {
        ws.push(format!("{name}: {n}"));
    }
    Ok(out)
}

/// 21 (Analyse B6): Stellen im Teil (rundum vom bearbeiteten Teil umgeben), wo nach allen
/// Bearbeitungen noch mehr als 2 mm Material über dem Modell steht – meist ein Loch, das noch
/// niemand bohrt. Was bis an den Rand des Rohteils reicht (Aufmaß außen, ungeplante Oberseite),
/// zählt nicht.
fn unmachined_note(s: &Setup, mesh: &TriMesh, rest: &crate::linking::Rest) -> Option<String> {
    let g = 0.5;
    let (x0, y0) = (s.stock.min[0], s.stock.min[1]);
    let nx = ((s.stock.max[0] - x0) / g).floor() as usize + 1;
    let ny = ((s.stock.max[1] - y0) / g).floor() as usize + 1;
    if nx * ny > 400_000 || nx < 3 || ny < 3 {
        return None;
    }
    let probe = crate::surface::Cutter::new(0.01, 0.0);
    let bottom = s.stock.min[2];
    // 28: Wo das Modell offen ist (Durchgangsloch), reicht es bis zur Unterkante des Teils.
    // Darunter ist nur Abfall, den niemand ausräumt.
    let under = mesh.min[2].max(bottom);
    let mut open = vec![false; nx * ny];
    let mut floor = vec![bottom; nx * ny];
    for j in 0..ny {
        for i in 0..nx {
            let (x, y) = (x0 + i as f64 * g, y0 + j as f64 * g);
            let m = mesh.drop(probe, x, y).unwrap_or(under).max(bottom);
            let h = rest.height_at(x, y).unwrap_or(bottom);
            open[j * nx + i] = h - m > 2.0;
            floor[j * nx + i] = m;
        }
    }
    // Kern: rundum 1 mm offen – ein schmaler Ring (Aufmaß an einer Wand) ist kein Loch.
    let core = |k: usize| -> bool {
        let (i, j) = ((k % nx) as isize, (k / nx) as isize);
        (-2..=2isize).all(|dj| (-2..=2isize).all(|di| {
            let (a, b) = (i + di, j + dj);
            a >= 0 && b >= 0 && (a as usize) < nx && (b as usize) < ny && open[b as usize * nx + a as usize]
        }))
    };
    // Zusammenhängende Stellen; die den Rand berühren, fallen weg.
    let mut lab = vec![usize::MAX; nx * ny];
    let mut found: Vec<([f64; 2], f64, f64)> = Vec::new();
    for start in 0..nx * ny {
        if !open[start] || lab[start] != usize::MAX {
            continue;
        }
        let id = start;
        let mut stack = vec![start];
        lab[start] = id;
        let (mut n, mut sx, mut sy, mut low, mut edge, mut wide) = (0usize, 0.0, 0.0, f64::MAX, false, false);
        while let Some(k) = stack.pop() {
            let (i, j) = (k % nx, k / nx);
            n += 1;
            wide |= core(k);
            sx += i as f64;
            sy += j as f64;
            low = low.min(floor[k]);
            if i == 0 || j == 0 || i + 1 == nx || j + 1 == ny {
                edge = true;
            }
            let nb = [(i > 0).then(|| k - 1), (i + 1 < nx).then(|| k + 1), (j > 0).then(|| k - nx), (j + 1 < ny).then(|| k + nx)];
            for q in nb.into_iter().flatten() {
                if open[q] && lab[q] == usize::MAX {
                    lab[q] = id;
                    stack.push(q);
                }
            }
        }
        // 29: Die Treppe des Schruppens an einer Schräge (Kegel, Buckel) ist kein Loch: dort geht
        // es am Rand der Stelle weiter hinunter. Aus einem Loch geht es am Rand überall hinauf.
        // (Mehr als 3 mm auf einmal hinunter: ein gebohrtes Loch in einer Tasche, die noch steht.)
        let (mut rim, mut sloping) = (0usize, 0usize);
        if !edge && wide {
            for k in (0..nx * ny).filter(|k| lab[*k] == id) {
                for q in [k - 1, k + 1, k - nx, k + nx] {
                    if lab[q] != id {
                        rim += 1;
                        sloping += usize::from(floor[q] < floor[k] - 0.02 && floor[q] > floor[k] - 3.0);
                    }
                }
            }
        }
        if !edge && wide && 4 * sloping < rim {
            let area = n as f64 * g * g;
            found.push(([x0 + sx / n as f64 * g, y0 + sy / n as f64 * g], 2.0 * (area / std::f64::consts::PI).sqrt(), low));
        }
    }
    if found.is_empty() {
        return None;
    }
    let list: Vec<String> = found.iter().take(6).map(|(c, d, z)| format!("X{:.1} Y{:.1} (ca. Ø{:.0}, bis Z{:.1})", c[0], c[1], d, z)).collect();
    let more = if found.len() > 6 { format!(" und {} weitere", found.len() - 6) } else { String::new() };
    Some(format!(
        "Hinweis: {} Loch/Vertiefung(en) im Teil räumt in diesem Setup noch keine Bearbeitung aus: {}{more}. Für Löcher: BOHREN ▾ → Bohrungserkennung legt Bohren bzw. Kreisförmig selbst an; sonst 2D-Tasche.",
        found.len(),
        list.join(", ")
    ))
}

/// 21 (C2): Bewegungen abwärts mit Seitwärtsanteil, die mit dem Schnittvorschub `feed` laufen
/// (Helix, Rampe), bekommen `ramp`; `set`: auch die mit diesem Vorschub.
fn ramp_feed(mut tp: Toolpath, feed: f64, ramp: f64, set: Option<f64>) -> Toolpath {
    use crate::toolpath::Move;
    if (ramp - feed).abs() < 1e-9 && set.is_none() {
        return tp;
    }
    let mut at: Option<P3> = None;
    for mv in &mut tp.moves {
        // 29: eine ganze Helix-Umdrehung endet, wo sie anfing.
        let round = matches!(mv, Move::Arc { .. });
        match mv {
            Move::Rapid(p) => at = Some(*p),
            Move::Linear { to, feed: f } | Move::Arc { to, feed: f, .. } => {
                if let Some(a) = at
                    && to[2] < a[2] - 1e-6
                    && (round || (to[0] - a[0]).hypot(to[1] - a[1]) > 1e-6)
                {
                    if (*f - feed).abs() < 1e-9 || set.is_some_and(|s| (*f - s).abs() < 1e-9) {
                        *f = ramp;
                    } else if *f < feed && *f > ramp + 1e-9 {
                        // 22: auch Rampen mit halbem Vorschub (enge Nut) – nie schneller als die Rampe.
                        *f = ramp;
                    }
                }
                at = Some(*to);
            }
            _ => at = None,
        }
    }
    tp
}

//! Solid JAK 6a: stock and work origin of a setup, as in Fusion's setup dialog.
//!
//! Fusion's tab "Rohteil" offers six modes (Quader/Zylinder/Rohr, each with a fixed or a
//! relative size); the tab "Setup" places the work origin (WKS-Ursprung) on one of the 27 points
//! of the stock box ("Punkt auf Rohteilrahmen" → "Punkt auf Box"), on the model box, or at the
//! model origin. Everything here is in model (world) coordinates, mm; [`crate::program::Setup::place`]
//! turns it into work coordinates.
//!
//! Cylinders and tubes stand on the Z axis (along Z). Operations compute with the box around
//! the stock; a cylinder or tube is kept for showing and simulating it.

use crate::toolpath::P3;

/// Fusion „Modus“ on the tab „Rohteil“.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum StockMode {
    FixedBox,
    #[default]
    RelativeBox,
    FixedCylinder,
    RelativeCylinder,
    FixedTube,
    RelativeTube,
    /// Solid JAK 14: Fusion „Aus vorherigem Setup“ – the stock the setup before left (turned
    /// with this setup's orientation), see [`crate::program::Setup::place_after`].
    FromPrevious,
    /// 17 Teil 4: Fusion „Aus Volumenkörper“ – another body of the design is the stock (a
    /// casting, a sawn blank, a part made before), see [`StockSpec::solid`]. The operations use
    /// its box, the simulation its shape.
    FromSolid,
}

impl StockMode {
    pub const ALL: [StockMode; 8] = [
        StockMode::FixedBox,
        StockMode::RelativeBox,
        StockMode::FixedCylinder,
        StockMode::RelativeCylinder,
        StockMode::FixedTube,
        StockMode::RelativeTube,
        StockMode::FromPrevious,
        StockMode::FromSolid,
    ];

    /// The entries of Fusion's list, in its order (JAK's photo, 20.11.2026).
    pub fn label(self) -> &'static str {
        match self {
            StockMode::FixedBox => "Quader mit fester Größe",
            StockMode::RelativeBox => "Relative Quadergröße",
            StockMode::FixedCylinder => "Zylinder mit fester Größe",
            StockMode::RelativeCylinder => "Relative Zylindergröße",
            StockMode::FixedTube => "Rohr mit fester Größe",
            StockMode::RelativeTube => "Rohr mit relativer Größe",
            StockMode::FromPrevious => "Aus vorherigem Setup",
            StockMode::FromSolid => "Aus Körper",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            StockMode::FixedBox => "fixed_box",
            StockMode::RelativeBox => "relative_box",
            StockMode::FixedCylinder => "fixed_cylinder",
            StockMode::RelativeCylinder => "relative_cylinder",
            StockMode::FixedTube => "fixed_tube",
            StockMode::RelativeTube => "relative_tube",
            StockMode::FromPrevious => "from_previous",
            StockMode::FromSolid => "from_solid",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        StockMode::ALL.into_iter().find(|m| m.key() == k)
    }

    pub fn relative(self) -> bool {
        matches!(self, StockMode::RelativeBox | StockMode::RelativeCylinder | StockMode::RelativeTube)
    }

    pub fn round(self) -> bool {
        matches!(self, StockMode::FixedCylinder | StockMode::RelativeCylinder | StockMode::FixedTube | StockMode::RelativeTube)
    }

    pub fn tube(self) -> bool {
        matches!(self, StockMode::FixedTube | StockMode::RelativeTube)
    }
}

/// Fusion „Modus Rohteilversatz“ (relative sizes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum OffsetMode {
    /// Nothing added: the stock is the model's box.
    None,
    /// Sides, top and bottom each their own offset (Fusion's default).
    #[default]
    SidesAndTopBottom,
    /// One offset all round.
    AllSides,
}

impl OffsetMode {
    pub const ALL: [OffsetMode; 3] = [OffsetMode::None, OffsetMode::SidesAndTopBottom, OffsetMode::AllSides];

    /// „Rohteil seitlich und oben/unten hinzufügen“ is from JAK's photo; the other two are
    /// Fusion's English entries put into German (not yet checked against a photo).
    pub fn label(self) -> &'static str {
        match self {
            OffsetMode::None => "Kein zusätzliches Rohteil",
            OffsetMode::SidesAndTopBottom => "Rohteil seitlich und oben/unten hinzufügen",
            OffsetMode::AllSides => "Rohteil auf allen Seiten hinzufügen",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            OffsetMode::None => "none",
            OffsetMode::SidesAndTopBottom => "sides_top_bottom",
            OffsetMode::AllSides => "all",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        OffsetMode::ALL.into_iter().find(|m| m.key() == k)
    }
}

/// What the stock is: Fusion's tab „Rohteil“.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct StockSpec {
    pub mode: StockMode,
    pub offset_mode: OffsetMode,
    /// „Rohteilversatz seitlich“ (all sides with [`OffsetMode::AllSides`]), mm.
    pub side: f64,
    /// „Rohteilversatz oben“, mm.
    pub top: f64,
    /// „Rohteilversatz unten“, mm.
    pub bottom: f64,
    /// 9.1: „Rohteil auf allen Seiten hinzufügen“ wie Fusion: −X, +X, −Y, +Y, −Z, +Z, mm.
    pub sides: [f64; 6],
    /// „Aufrunden auf nächste(n/s)“: sizes rounded up to a multiple of this; 0: not rounded.
    pub round_up: f64,
    /// Fixed box: width X, depth Y, height Z, mm.
    pub size: P3,
    /// Fixed cylinder/tube: outside diameter and length (along Z), mm.
    pub diameter: f64,
    pub length: f64,
    /// Tube: inside diameter, mm.
    pub inner_diameter: f64,
    /// Fixed sizes: how far the stock's top is above the model's top, mm. The stock is centred
    /// on the model in X and Y.
    pub above_model: f64,
    /// 17 Teil 4: „Aus Körper“: the body of the design that is the stock.
    pub solid: Option<String>,
}

impl Default for StockSpec {
    fn default() -> Self {
        StockSpec {
            mode: StockMode::RelativeBox,
            offset_mode: OffsetMode::SidesAndTopBottom,
            side: 0.0,
            top: 0.0,
            bottom: 0.0,
            sides: [0.0; 6],
            round_up: 0.0,
            size: [100.0, 100.0, 20.0],
            diameter: 50.0,
            length: 50.0,
            inner_diameter: 0.0,
            above_model: 0.0,
            solid: None,
        }
    }
}

/// The model the stock is made around: its box and how far it reaches from the box's centre
/// line (for a relative cylinder), in model coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelExtent {
    pub min: P3,
    pub max: P3,
    /// Largest distance in XY of any model point from the box's centre line, mm.
    pub radius_xy: f64,
}

impl ModelExtent {
    /// From the model's points (e.g. its mesh). `None` without points or with non-finite ones.
    pub fn from_points(points: impl IntoIterator<Item = P3>) -> Option<Self> {
        let pts: Vec<P3> = points.into_iter().collect();
        let (mut min, mut max) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for p in &pts {
            for i in 0..3 {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
        if pts.is_empty() || !min.iter().chain(&max).all(|v| v.is_finite()) {
            return None;
        }
        let c = [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0];
        let radius_xy = pts.iter().map(|p| (p[0] - c[0]).hypot(p[1] - c[1])).fold(0.0, f64::max);
        Some(ModelExtent { min, max, radius_xy })
    }

    pub fn size(&self) -> P3 {
        [self.max[0] - self.min[0], self.max[1] - self.min[1], self.max[2] - self.min[2]]
    }

    /// 14: the model turned with a setup's [`Orientation`] (the box turns, the reach round the
    /// centre line stays).
    pub fn oriented(&self, o: Orientation) -> ModelExtent {
        // A quarter-turn matrix takes opposite corners to opposite corners.
        let (a, b) = (o.apply(self.min), o.apply(self.max));
        ModelExtent { min: [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])], max: [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])], radius_xy: self.radius_xy }
    }
}

/// Solid JAK 16: which side of the model points up in a setup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PartSide {
    /// Oberseite (+Z des Modells).
    #[default]
    Top,
    /// Unterseite (−Z).
    Bottom,
    /// Vorderseite (−Y).
    Front,
    /// Rückseite (+Y).
    Back,
    /// Linke Seite (−X).
    Left,
    /// Rechte Seite (+X).
    Right,
}

impl PartSide {
    pub const ALL: [PartSide; 6] = [PartSide::Top, PartSide::Bottom, PartSide::Front, PartSide::Back, PartSide::Left, PartSide::Right];

    pub fn label(self) -> &'static str {
        match self {
            PartSide::Top => "Oberseite",
            PartSide::Bottom => "Unterseite",
            PartSide::Front => "Vorderseite",
            PartSide::Back => "Rückseite",
            PartSide::Left => "Linke Seite",
            PartSide::Right => "Rechte Seite",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            PartSide::Top => "top",
            PartSide::Bottom => "bottom",
            PartSide::Front => "front",
            PartSide::Back => "back",
            PartSide::Left => "left",
            PartSide::Right => "right",
        }
    }

    /// 17 Teil 4 (Lage per Flächenklick): the side whose direction is the face normal `n` (a
    /// plane face pointing along an axis, within about half a degree); `None` for a slanted face.
    pub fn from_normal(n: P3) -> Option<PartSide> {
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if !(l > 1e-12) {
            return None;
        }
        PartSide::ALL.into_iter().find(|s| {
            let d = s.normal();
            (d[0] * n[0] + d[1] * n[1] + d[2] * n[2]) / l > 0.99996
        })
    }

    /// The model direction of this side.
    pub fn normal(self) -> P3 {
        match self {
            PartSide::Top => [0.0, 0.0, 1.0],
            PartSide::Bottom => [0.0, 0.0, -1.0],
            PartSide::Front => [0.0, -1.0, 0.0],
            PartSide::Back => [0.0, 1.0, 0.0],
            PartSide::Left => [-1.0, 0.0, 0.0],
            PartSide::Right => [1.0, 0.0, 0.0],
        }
    }
}

/// Solid JAK 14/16: how the part lies in a setup (Fusion sets this with the WKS axes): which
/// side of the model is up, then turned `turn` quarter turns round the machine's Z (counter-
/// clockwise seen from above) – 24 ways a block can lie in a vise. [`Orientation::apply`] turns
/// model into setup directions, [`Orientation::unapply`] back.
///
/// Up to 15 there were only „wie gezeichnet“, „gewendet um X“ and „gewendet um Y“; those are
/// [`Orientation::NORMAL`], [`Orientation::FLIP_X`] (Unterseite oben) and [`Orientation::FLIP_Y`]
/// (Unterseite oben, 180° gedreht), and old files read as them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Orientation {
    pub up: PartSide,
    /// Quarter turns round Z, 0–3.
    pub turn: u8,
}

#[cfg(feature = "serde")]
impl serde::Serialize for Orientation {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.key())
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for Orientation {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let k = <String as serde::Deserialize>::deserialize(d)?;
        Orientation::from_key(&k).ok_or_else(|| serde::de::Error::custom(format!("unbekannte Ausrichtung „{k}“")))
    }
}

impl Orientation {
    pub const NORMAL: Orientation = Orientation { up: PartSide::Top, turn: 0 };
    /// 14 „Gewendet um X“: vorne ↔ hinten, Unterseite oben.
    pub const FLIP_X: Orientation = Orientation { up: PartSide::Bottom, turn: 0 };
    /// 14 „Gewendet um Y“: links ↔ rechts, Unterseite oben.
    pub const FLIP_Y: Orientation = Orientation { up: PartSide::Bottom, turn: 2 };

    pub fn new(up: PartSide, turn: u8) -> Orientation {
        Orientation { up, turn: turn % 4 }
    }

    pub fn is_normal(self) -> bool {
        self == Orientation::NORMAL
    }

    /// 16: the machine Z stays the model's Z axis (only Ober-/Unterseite oben): what a setup
    /// before cut from above or below stays a column.
    pub fn keeps_z(self) -> bool {
        matches!(self.up, PartSide::Top | PartSide::Bottom)
    }

    pub fn label(self) -> String {
        let up = format!("{} oben", self.up.label());
        match self.turn % 4 {
            0 => up,
            t => format!("{up}, um Z {}° gedreht", u32::from(t) * 90),
        }
    }

    /// For the browser and the G code header: empty when as drawn.
    pub fn note(self) -> String {
        if self.is_normal() { String::new() } else { self.label() }
    }

    pub fn key(self) -> String {
        if self == Orientation::NORMAL {
            return "normal".into();
        }
        if self == Orientation::FLIP_X {
            return "flip_x".into();
        }
        if self == Orientation::FLIP_Y {
            return "flip_y".into();
        }
        format!("{}_{}", self.up.key(), u32::from(self.turn % 4) * 90)
    }

    /// `normal`, `flip_x`, `flip_y` (also the names 14 saved: `Normal`, `FlipX`, `FlipY`), or
    /// `<side>_<0|90|180|270>` such as `front_90`.
    pub fn from_key(k: &str) -> Option<Self> {
        match k {
            "normal" | "Normal" => return Some(Orientation::NORMAL),
            "flip_x" | "FlipX" => return Some(Orientation::FLIP_X),
            "flip_y" | "FlipY" => return Some(Orientation::FLIP_Y),
            _ => {}
        }
        let (side, deg) = k.rsplit_once('_')?;
        let up = PartSide::ALL.into_iter().find(|s| s.key() == side)?;
        let turn = match deg {
            "0" => 0,
            "90" => 1,
            "180" => 2,
            "270" => 3,
            _ => return None,
        };
        Some(Orientation { up, turn })
    }

    /// All 24, as drawn first.
    pub fn all() -> Vec<Orientation> {
        PartSide::ALL.into_iter().flat_map(|up| (0..4).map(move |turn| Orientation { up, turn })).collect()
    }

    /// The turn as a matrix (rows: setup X, Y, Z in model directions); entries 0 or ±1.
    pub fn matrix(self) -> [[f64; 3]; 3] {
        // Erst die gewählte Seite nach oben kippen …
        let base: [[f64; 3]; 3] = match self.up {
            PartSide::Top => [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            // um X halb herum: (x, −y, −z)
            PartSide::Bottom => [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]],
            // −Y nach oben, um X: (x, z, −y)
            PartSide::Front => [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]],
            // +Y nach oben: (x, −z, y)
            PartSide::Back => [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]],
            // −X nach oben, um Y: (z, y, −x)
            PartSide::Left => [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]],
            // +X nach oben: (−z, y, x)
            PartSide::Right => [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]],
        };
        // … dann um die Maschinen-Z drehen (von oben gesehen gegen den Uhrzeiger).
        let (c, s) = match self.turn % 4 {
            0 => (1.0, 0.0),
            1 => (0.0, 1.0),
            2 => (-1.0, 0.0),
            _ => (0.0, -1.0),
        };
        let rz = [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]];
        let mut m = [[0.0; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] = (0..3).map(|k| rz[i][k] * base[k][j]).sum();
            }
        }
        m
    }

    /// Model directions to setup directions.
    pub fn apply(self, p: P3) -> P3 {
        let m = self.matrix();
        [0, 1, 2].map(|i| m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2])
    }

    /// Setup directions back to model directions.
    pub fn unapply(self, p: P3) -> P3 {
        let m = self.matrix();
        [0, 1, 2].map(|i| m[0][i] * p[0] + m[1][i] * p[1] + m[2][i] * p[2])
    }
}

/// The stock as placed, in model coordinates (or work coordinates once moved).
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum StockShape {
    Box { min: P3, max: P3 },
    /// Stands on Z: centre line at `center`, from `z0` up to `z1`.
    Cylinder { center: [f64; 2], radius: f64, z0: f64, z1: f64 },
    Tube { center: [f64; 2], radius: f64, inner_radius: f64, z0: f64, z1: f64 },
}

impl StockShape {
    /// The box around it ("Rohteilrahmen"): what the operations and the box points use.
    pub fn bbox(&self) -> (P3, P3) {
        match *self {
            StockShape::Box { min, max } => (min, max),
            StockShape::Cylinder { center, radius, z0, z1 } | StockShape::Tube { center, radius, z0, z1, .. } => {
                ([center[0] - radius, center[1] - radius, z0], [center[0] + radius, center[1] + radius, z1])
            }
        }
    }

    /// 14: the same shape turned with `o` (model → setup directions, see [`Orientation`]).
    pub fn oriented(&self, o: Orientation) -> StockShape {
        self.turned(o.keeps_z(), |p| o.apply(p))
    }

    /// 16: the same shape turned back with `o` (setup → model directions).
    pub fn unoriented(&self, o: Orientation) -> StockShape {
        self.turned(o.keeps_z(), |p| o.unapply(p))
    }

    /// A turn by a quarter-turn matrix `f`. A cylinder or tube stays one only while its axis
    /// stays upright (`keeps_z`); lying on its side it becomes the box round it (the Rohteil-
    /// rahmen the operations use anyway).
    fn turned(&self, keeps_z: bool, f: impl Fn(P3) -> P3) -> StockShape {
        let boxed = |(min, max): (P3, P3)| {
            let (a, b) = (f(min), f(max));
            StockShape::Box { min: [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])], max: [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])] }
        };
        if !keeps_z {
            return boxed(self.bbox());
        }
        match *self {
            StockShape::Box { min, max } => boxed((min, max)),
            StockShape::Cylinder { center, radius, z0, z1 } => {
                let c = f([center[0], center[1], z0]);
                let d = f([center[0], center[1], z1]);
                StockShape::Cylinder { center: [c[0], c[1]], radius, z0: c[2].min(d[2]), z1: c[2].max(d[2]) }
            }
            StockShape::Tube { center, radius, inner_radius, z0, z1 } => {
                let c = f([center[0], center[1], z0]);
                let d = f([center[0], center[1], z1]);
                StockShape::Tube { center: [c[0], c[1]], radius, inner_radius, z0: c[2].min(d[2]), z1: c[2].max(d[2]) }
            }
        }
    }

    /// The same shape moved by `d`.
    pub fn moved(&self, d: P3) -> StockShape {
        match *self {
            StockShape::Box { min, max } => StockShape::Box { min: add(min, d), max: add(max, d) },
            StockShape::Cylinder { center, radius, z0, z1 } => {
                StockShape::Cylinder { center: [center[0] + d[0], center[1] + d[1]], radius, z0: z0 + d[2], z1: z1 + d[2] }
            }
            StockShape::Tube { center, radius, inner_radius, z0, z1 } => {
                StockShape::Tube { center: [center[0] + d[0], center[1] + d[1]], radius, inner_radius, z0: z0 + d[2], z1: z1 + d[2] }
            }
        }
    }
}

/// 17 Teil 4: „Aus Körper“ without a body.
pub const SOLID_MISSING: &str = "Rohteil „Aus Körper“: erst den Körper wählen, der das Rohteil ist (Rohteil → Körper).";

impl StockSpec {
    /// 17 Teil 4: the stock „Aus Körper“: the box of the body `solid` (model coordinates, turned
    /// like the setup). Like Fusion no offset is added – the body is the stock.
    pub fn resolve_solid(&self, solid: Option<&ModelExtent>) -> Result<StockShape, String> {
        let s = solid.ok_or(SOLID_MISSING)?;
        let size = s.size();
        if !size.iter().all(|v| v.is_finite() && *v > 1e-6) {
            return Err("Rohteil „Aus Körper“: der Körper hat in X, Y oder Z keine Größe".into());
        }
        Ok(StockShape::Box { min: s.min, max: s.max })
    }
}

fn add(a: P3, b: P3) -> P3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// `x` rounded up to a multiple of `step` (`step` ≤ 0: `x`).
fn round_up(x: f64, step: f64) -> f64 {
    if step > 0.0 { (x / step - 1e-9).ceil() * step } else { x }
}

fn check(v: f64, what: &str) -> Result<f64, String> {
    if v.is_finite() && (0.0..=10_000.0).contains(&v) { Ok(v) } else { Err(format!("{what}: 0 bis 10 000 mm")) }
}

impl StockSpec {
    /// The stock for `model`, in model coordinates.
    ///
    /// Relative sizes grow the model's box (or the cylinder around it) by the offsets, then
    /// round each size up: the extra goes half to each side in X and Y and under the stock in Z,
    /// so the top stays at the model's top plus „oben“. Fixed sizes are centred on the model in
    /// X/Y, their top [`StockSpec::above_model`] above the model's top.
    pub fn resolve(&self, model: &ModelExtent) -> Result<StockShape, String> {
        let side = check(self.side, "Rohteilversatz seitlich")?;
        let top = check(self.top, "Rohteilversatz oben")?;
        let bottom = check(self.bottom, "Rohteilversatz unten")?;
        let step = check(self.round_up, "Aufrunden auf")?;
        let above = self.above_model;
        if !above.is_finite() || above.abs() > 10_000.0 {
            return Err("Versatz über dem Modell: keine gültige Zahl".into());
        }
        // −X, +X, −Y, +Y, −Z (unten), +Z (oben).
        let each = match self.offset_mode {
            OffsetMode::None => [0.0; 6],
            OffsetMode::SidesAndTopBottom => [side, side, side, side, bottom, top],
            OffsetMode::AllSides => {
                // Dateien vor 9.1: ein Wert für alle Seiten.
                if self.sides.iter().all(|v| *v == 0.0) && side != 0.0 {
                    [side; 6]
                } else {
                    let mut e = [0.0; 6];
                    for (k, (v, what)) in self.sides.iter().zip(["−X", "+X", "−Y", "+Y", "−Z", "+Z"]).enumerate() {
                        e[k] = check(*v, &format!("Rohteilversatz {what}"))?;
                    }
                    e
                }
            }
        };
        let (s, t, b) = (each[0].max(each[1]).max(each[2]).max(each[3]), each[5], each[4]);
        let (lo, hi) = (model.min, model.max);
        // Mitte des Rohteils in X/Y: bei ungleichen Seiten verschoben.
        let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
        let cb = [(lo[0] - each[0] + hi[0] + each[1]) / 2.0, (lo[1] - each[2] + hi[1] + each[3]) / 2.0];
        let model_top = hi[2];
        let shape = match self.mode {
            StockMode::RelativeBox => {
                let z1 = hi[2] + t;
                let mut z0 = lo[2] - b;
                let mut w = [hi[0] - lo[0] + each[0] + each[1], hi[1] - lo[1] + each[2] + each[3]];
                for v in &mut w {
                    *v = round_up(*v, step);
                }
                z0 = z1 - round_up(z1 - z0, step);
                StockShape::Box { min: [cb[0] - w[0] / 2.0, cb[1] - w[1] / 2.0, z0], max: [cb[0] + w[0] / 2.0, cb[1] + w[1] / 2.0, z1] }
            }
            StockMode::FixedBox => {
                let size = self.size;
                for (v, what) in size.iter().zip(["Breite X", "Tiefe Y", "Höhe Z"]) {
                    if !(v.is_finite() && *v > 0.0 && *v <= 10_000.0) {
                        return Err(format!("Rohteil {what} muss größer als 0 sein"));
                    }
                }
                let z1 = model_top + above;
                StockShape::Box { min: [c[0] - size[0] / 2.0, c[1] - size[1] / 2.0, z1 - size[2]], max: [c[0] + size[0] / 2.0, c[1] + size[1] / 2.0, z1] }
            }
            StockMode::RelativeCylinder | StockMode::RelativeTube => {
                let z1 = hi[2] + t;
                let z0 = z1 - round_up(z1 - (lo[2] - b), step);
                let d = round_up(2.0 * (model.radius_xy + s), step);
                let radius = d / 2.0;
                if self.mode == StockMode::RelativeCylinder {
                    StockShape::Cylinder { center: c, radius, z0, z1 }
                } else {
                    StockShape::Tube { center: c, radius, inner_radius: self.inner_radius(radius)?, z0, z1 }
                }
            }
            StockMode::FixedCylinder | StockMode::FixedTube => {
                if !(self.diameter.is_finite() && self.diameter > 0.0 && self.diameter <= 10_000.0) {
                    return Err("Rohteil-Durchmesser muss größer als 0 sein".into());
                }
                if !(self.length.is_finite() && self.length > 0.0 && self.length <= 10_000.0) {
                    return Err("Rohteil-Länge muss größer als 0 sein".into());
                }
                let radius = self.diameter / 2.0;
                let z1 = model_top + above;
                let z0 = z1 - self.length;
                if self.mode == StockMode::FixedCylinder {
                    StockShape::Cylinder { center: c, radius, z0, z1 }
                } else {
                    StockShape::Tube { center: c, radius, inner_radius: self.inner_radius(radius)?, z0, z1 }
                }
            }
            StockMode::FromPrevious => {
                return Err("Rohteil „Aus vorherigem Setup“: davor gibt es kein Setup. Im ersten Setup einen anderen Modus wählen.".into());
            }
            StockMode::FromSolid => return Err(SOLID_MISSING.into()),
        };
        Ok(shape)
    }

    fn inner_radius(&self, radius: f64) -> Result<f64, String> {
        let r = self.inner_diameter / 2.0;
        if !(r.is_finite() && r > 0.0) {
            return Err("Rohr: Innendurchmesser muss größer als 0 sein".into());
        }
        if r >= radius {
            return Err(format!("Rohr: Innendurchmesser {:.2} mm muss kleiner als der Außendurchmesser {:.2} mm sein", 2.0 * r, 2.0 * radius));
        }
        Ok(r)
    }
}

/// Fusion „Ursprung“ on the tab „Setup“ (work coordinate system).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum OriginMode {
    /// „Modellursprung“: the model's 0,0,0.
    ModelOrigin,
    /// „Punkt auf Rohteilrahmen“: one of the 27 points of the stock box.
    #[default]
    StockBoxPoint,
    /// „Punkt auf Modellrahmen“: one of the 27 points of the model box.
    ModelBoxPoint,
    /// 17 Teil 4: „Ausgewählter Punkt“ – a corner, an edge's point or a circle's centre
    /// clicked on the model ([`OriginSpec::at`], model coordinates).
    SelectedPoint,
}

impl OriginMode {
    pub const ALL: [OriginMode; 4] = [OriginMode::ModelOrigin, OriginMode::StockBoxPoint, OriginMode::ModelBoxPoint, OriginMode::SelectedPoint];

    pub fn label(self) -> &'static str {
        match self {
            OriginMode::ModelOrigin => "Modellursprung",
            OriginMode::StockBoxPoint => "Punkt auf Rohteilrahmen",
            OriginMode::ModelBoxPoint => "Punkt auf Modellrahmen",
            OriginMode::SelectedPoint => "Ausgewählter Punkt",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            OriginMode::ModelOrigin => "model_origin",
            OriginMode::StockBoxPoint => "stock_box_point",
            OriginMode::ModelBoxPoint => "model_box_point",
            OriginMode::SelectedPoint => "selected_point",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        OriginMode::ALL.into_iter().find(|m| m.key() == k)
    }
}

/// Where the work origin is: Fusion's WKS on the tab „Setup“.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct OriginSpec {
    pub mode: OriginMode,
    /// Per axis X, Y, Z: 0 low end (links / vorne / unten), 1 middle, 2 high end
    /// (rechts / hinten / oben). Default: links vorne oben.
    pub point: [u8; 3],
    /// 17 Teil 4: the clicked point for [`OriginMode::SelectedPoint`], model coordinates (as
    /// drawn, before the setup's orientation).
    pub at: Option<P3>,
}

impl Default for OriginSpec {
    fn default() -> Self {
        OriginSpec { mode: OriginMode::StockBoxPoint, point: [0, 0, 2], at: None }
    }
}

/// The point `pt` (0/1/2 per axis) of the box `min`…`max`.
pub fn box_point(min: P3, max: P3, pt: [u8; 3]) -> P3 {
    let mut out = [0.0; 3];
    for i in 0..3 {
        out[i] = match pt[i] {
            0 => min[i],
            1 => (min[i] + max[i]) / 2.0,
            _ => max[i],
        };
    }
    out
}

/// All 27 points of a box (corners, edge middles, face middles, centre), with their index.
pub fn box_points(min: P3, max: P3) -> Vec<([u8; 3], P3)> {
    let mut out = Vec::with_capacity(27);
    for z in 0..3u8 {
        for y in 0..3u8 {
            for x in 0..3u8 {
                out.push(([x, y, z], box_point(min, max, [x, y, z])));
            }
        }
    }
    out
}

/// How a box point is called: „links vorne oben“, „Mitte vorne oben“, „Mitte“ …
pub fn box_point_label(pt: [u8; 3]) -> String {
    let x = ["links", "", "rechts"][usize::from(pt[0].min(2))];
    let y = ["vorne", "", "hinten"][usize::from(pt[1].min(2))];
    let z = ["unten", "", "oben"][usize::from(pt[2].min(2))];
    let words: Vec<&str> = [x, y, z].into_iter().filter(|w| !w.is_empty()).collect();
    match words.len() {
        0 => "Mitte".into(),
        3 => words.join(" "),
        _ => format!("Mitte {}", words.join(" ")),
    }
}

impl OriginSpec {
    /// The origin in model coordinates for this stock and model (both already turned with the
    /// setup's orientation `o`).
    pub fn resolve(&self, stock: &StockShape, model: &ModelExtent) -> P3 {
        self.resolve_turned(stock, model, Orientation::default())
    }

    /// 17 Teil 4: like [`OriginSpec::resolve`]; a selected point (model coordinates as drawn)
    /// is turned with `o` like the model.
    pub fn resolve_turned(&self, stock: &StockShape, model: &ModelExtent, o: Orientation) -> P3 {
        match self.mode {
            OriginMode::ModelOrigin => [0.0; 3],
            OriginMode::StockBoxPoint => {
                let (lo, hi) = stock.bbox();
                box_point(lo, hi, self.point)
            }
            OriginMode::ModelBoxPoint => box_point(model.min, model.max, self.point),
            // Without a point (not picked yet): the model's origin.
            OriginMode::SelectedPoint => self.at.map_or([0.0; 3], |p| o.apply(p)),
        }
    }
}

#[cfg(test)]
mod tests {
    /// 16: alle 24 Lagen sind echte Drehungen (kein Spiegeln), verschieden, hin und zurück
    /// gleich; die gewählte Seite zeigt nach oben; die Namen aus 14 lesen sich wie vorher.
    #[test]
    fn the_24_orientations_turn_and_turn_back() {
        let all = Orientation::all();
        assert_eq!(all.len(), 24);
        let mut seen = Vec::new();
        for o in &all {
            let m = o.matrix();
            let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
            assert!((det - 1.0).abs() < 1e-12, "{o:?}: det {det}");
            assert!(!seen.contains(&m), "{o:?} doppelt");
            seen.push(m);
            let up = o.apply(o.up.normal());
            assert!((up[2] - 1.0).abs() < 1e-12, "{o:?}: {up:?}");
            for p in [[1.0, 2.0, 3.0], [-4.0, 5.5, -6.0]] {
                let q = o.unapply(o.apply(p));
                assert!((0..3).all(|k| (q[k] - p[k]).abs() < 1e-12));
            }
            assert_eq!(Orientation::from_key(&o.key()), Some(*o));
        }
        // 14: FlipX = (x, −y, −z), FlipY = (−x, y, −z).
        assert_eq!(Orientation::FLIP_X.apply([1.0, 2.0, 3.0]), [1.0, -2.0, -3.0]);
        assert_eq!(Orientation::FLIP_Y.apply([1.0, 2.0, 3.0]), [-1.0, 2.0, -3.0]);
        assert_eq!(Orientation::from_key("FlipX"), Some(Orientation::FLIP_X));
        assert_eq!(Orientation::from_key("Normal"), Some(Orientation::NORMAL));
        // Um Z 90° gegen den Uhrzeiger: X → Y.
        assert_eq!(Orientation::new(PartSide::Top, 1).apply([1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]);
    }

    use super::*;

    fn bar() -> ModelExtent {
        // JAK's „tastatur halter“: 155,665 × 20 × 9, lying at the model origin.
        ModelExtent::from_points([[0.0, 0.0, 0.0], [155.665, 20.0, 9.0], [155.665, 0.0, 0.0], [0.0, 20.0, 9.0]]).expect("points")
    }

    #[test]
    fn relative_box_adds_the_offsets_like_fusion() {
        let spec = StockSpec { side: 1.0, top: 1.0, bottom: 0.0, ..StockSpec::default() };
        let StockShape::Box { min, max } = spec.resolve(&bar()).expect("box") else { panic!("box") };
        let size = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
        assert!((size[0] - 157.665).abs() < 1e-9 && (size[1] - 22.0).abs() < 1e-9 && (size[2] - 10.0).abs() < 1e-9, "{size:?}");
        assert!((min[0] + 1.0).abs() < 1e-9 && (max[2] - 10.0).abs() < 1e-9 && min[2].abs() < 1e-9);
        // Nothing added: exactly the model's box (JAK's photo: 155,665 × 20 × 9).
        // 9.1: jede Seite einzeln.
        let model = bar();
        let each = StockSpec { offset_mode: OffsetMode::AllSides, sides: [1.0, 2.0, 3.0, 4.0, 5.0, 6.0], ..StockSpec::default() };
        if let StockShape::Box { min, max } = each.resolve(&model).unwrap() {
            assert!((min[0] - (model.min[0] - 1.0)).abs() < 1e-9 && (max[0] - (model.max[0] + 2.0)).abs() < 1e-9);
            assert!((min[1] - (model.min[1] - 3.0)).abs() < 1e-9 && (max[1] - (model.max[1] + 4.0)).abs() < 1e-9);
            assert!((min[2] - (model.min[2] - 5.0)).abs() < 1e-9 && (max[2] - (model.max[2] + 6.0)).abs() < 1e-9);
        } else {
            panic!("Quader erwartet");
        }
        let none = StockSpec { offset_mode: OffsetMode::None, side: 5.0, ..StockSpec::default() };
        assert_eq!(none.resolve(&bar()).expect("box"), StockShape::Box { min: [0.0; 3], max: [155.665, 20.0, 9.0] });
    }

    #[test]
    fn round_up_keeps_the_top_and_centres_x_and_y() {
        let spec = StockSpec { side: 1.0, top: 1.0, round_up: 5.0, ..StockSpec::default() };
        let (min, max) = spec.resolve(&bar()).expect("box").bbox();
        assert!((max[0] - min[0] - 160.0).abs() < 1e-9 && (max[1] - min[1] - 25.0).abs() < 1e-9 && (max[2] - min[2] - 10.0).abs() < 1e-9);
        assert!((max[2] - 10.0).abs() < 1e-9);
        assert!(((min[0] + max[0]) / 2.0 - 155.665 / 2.0).abs() < 1e-9);
    }

    #[test]
    fn cylinders_and_tubes_stand_on_z() {
        // A disc Ø40 × 10: its points reach 20 from the centre line.
        let pts: Vec<P3> = (0..36).flat_map(|i| {
            let a = f64::from(i) * 10f64.to_radians();
            [[20.0 * a.cos(), 20.0 * a.sin(), 0.0], [20.0 * a.cos(), 20.0 * a.sin(), 10.0]]
        }).collect();
        let disc = ModelExtent::from_points(pts).expect("points");
        let cyl = StockSpec { mode: StockMode::RelativeCylinder, side: 2.0, top: 1.0, ..StockSpec::default() };
        let StockShape::Cylinder { radius, z0, z1, .. } = cyl.resolve(&disc).expect("cyl") else { panic!("cylinder") };
        assert!((radius - 22.0).abs() < 1e-9 && z0.abs() < 1e-9 && (z1 - 11.0).abs() < 1e-9);
        let tube = StockSpec { mode: StockMode::FixedTube, diameter: 50.0, length: 30.0, inner_diameter: 20.0, ..StockSpec::default() };
        let StockShape::Tube { radius, inner_radius, z0, z1, .. } = tube.resolve(&disc).expect("tube") else { panic!("tube") };
        assert!((radius - 25.0).abs() < 1e-9 && (inner_radius - 10.0).abs() < 1e-9 && (z1 - 10.0).abs() < 1e-9 && (z0 + 20.0).abs() < 1e-9);
        let bad = StockSpec { inner_diameter: 60.0, ..tube };
        assert!(bad.resolve(&disc).is_err());
        let lo = cyl.resolve(&disc).expect("cyl").bbox().0;
        assert!((lo[0] + 22.0).abs() < 1e-9 && (lo[1] + 22.0).abs() < 1e-9 && lo[2].abs() < 1e-9, "{lo:?}");
    }

    #[test]
    fn the_origin_sits_on_any_of_the_27_box_points() {
        let stock = StockSpec { side: 1.0, top: 1.0, ..StockSpec::default() }.resolve(&bar()).expect("box");
        assert_eq!(box_points([0.0; 3], [1.0; 3]).len(), 27);
        let left_front_top = OriginSpec::default().resolve(&stock, &bar());
        assert_eq!(left_front_top, [-1.0, -1.0, 10.0]);
        let mid_top = OriginSpec { mode: OriginMode::StockBoxPoint, point: [1, 1, 2], at: None }.resolve(&stock, &bar());
        assert!((mid_top[0] - 155.665 / 2.0).abs() < 1e-9 && (mid_top[1] - 10.0).abs() < 1e-9);
        assert_eq!(OriginSpec { mode: OriginMode::ModelBoxPoint, point: [0, 0, 0], at: None }.resolve(&stock, &bar()), [0.0; 3]);
        assert_eq!(OriginSpec { mode: OriginMode::ModelOrigin, point: [2, 2, 2], at: None }.resolve(&stock, &bar()), [0.0; 3]);
        // 17 Teil 4: Ausgewählter Punkt – wie angeklickt, im gewendeten Setup mitgedreht.
        let sel = OriginSpec { mode: OriginMode::SelectedPoint, point: [0, 0, 2], at: Some([10.0, 5.0, 12.0]) };
        assert_eq!(sel.resolve(&stock, &bar()), [10.0, 5.0, 12.0]);
        let flip = Orientation::from_key("flip_x").unwrap();
        assert_eq!(sel.resolve_turned(&stock, &bar(), flip), flip.apply([10.0, 5.0, 12.0]));
        assert_eq!(OriginMode::from_key("selected_point"), Some(OriginMode::SelectedPoint));
        // 17 Teil 4: Lage per Flächenklick – die angeklickte Fläche zeigt nach oben.
        assert_eq!(PartSide::from_normal([0.0, 0.0, -2.0]), Some(PartSide::Bottom));
        assert_eq!(PartSide::from_normal([0.0, -1.0, 0.004]), Some(PartSide::Front));
        assert_eq!(PartSide::from_normal([0.0, 0.7071, 0.7071]), None);
        assert_eq!(PartSide::from_normal([0.0; 3]), None);
        assert_eq!(box_point_label([0, 0, 2]), "links vorne oben");
        assert_eq!(box_point_label([1, 0, 2]), "Mitte vorne oben");
        assert_eq!(box_point_label([1, 1, 1]), "Mitte");
    }
}

//! Machine kinematics (`Maschinenkinematik`, phase 2): how the assemblies of JAK's mill move
//! with X, Y and Z, so the drawn machine (`fraesmaschine_v22.step`) can run a program on screen
//! ("Mit Maschine simulieren").
//!
//! The model is drawn at the reference position (home): table fully right and fully back, Z at
//! the top. A machine position is given in Mach4 machine coordinates; [`MachineModel::home`] is
//! the machine position the drawing shows (0, 0, 0 if Mach4 sets its machine zero at home).
//!
//! Axes of the model (millimetres, from the STEP file):
//! - Front is model +X (the cross beam runs from the column to +X).
//! - Machine X: the table moves along model −Y (to the left), the tool relative to it along +Y.
//! - Machine Y: the table moves along model +X (to the front), the tool relative to it along −X.
//! - Machine Z: the spindle slide moves along model +Z; the counterweight moves 1:1 against it.
//!
//! Work coordinates (G54 …) assume JAK's manual tool change: Z is touched off with every tool
//! and the tool lengths in Mach4's tool table are 0, so the work offset already contains the tool
//! length and `machine = work + offset`.
//!
//! The energy chain cannot follow yet (its links have to be laid out along the bend again); it is
//! hidden while the machine moves, as is the steel cable (only drawn for Z at the top).

use crate::machine::Machine;
use crate::toolpath::{Move, P3, Toolpath};

/// How a component moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Role {
    /// Does not move (bed, frame, column, struts, cable pulleys).
    Fixed,
    /// Moves with machine X (lower cross slide).
    TableX,
    /// Moves with machine X and Y (upper cross slide, the table and what is clamped on it).
    TableY,
    /// Moves with machine Z (spindle slide, holder, tool).
    Spindle,
    /// Moves against Z (counterweight).
    Counterweight,
    /// Not drawn while the machine is away from home (energy chain, steel cable).
    HiddenWhenMoving,
}

impl Role {
    pub fn label(self) -> &'static str {
        match self {
            Role::Fixed => "Fest",
            Role::TableX => "Bewegt mit X",
            Role::TableY => "Bewegt mit X und Y",
            Role::Spindle => "Bewegt mit Z",
            Role::Counterweight => "Gegengewicht (gegen Z)",
            Role::HiddenWhenMoving => "Ausgeblendet beim Verfahren",
        }
    }
}

/// One top-level component of the machine model.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Component {
    /// The number the component's name starts with ("5 X-Achse …" → 5).
    pub number: u32,
    pub name: String,
    pub role: Role,
}

/// A machine position in Mach4 machine coordinates, mm.
pub type MachinePos = [f64; 3];

/// One sampled point of a simulated program.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// Machine coordinates.
    pub machine: MachinePos,
    /// The tool tip in table coordinates (model coordinates of the table as drawn at home).
    pub tip_on_table: P3,
    /// Rapid move (true) or cutting move.
    pub rapid: bool,
}

/// The kinematic description of a drawn machine.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MachineModel {
    pub name: String,
    /// The STEP file the model comes from.
    pub step_file: String,
    /// Model direction the table moves for +1 mm machine X (unit vector).
    pub table_x_dir: P3,
    /// Model direction the table moves for +1 mm machine Y (unit vector).
    pub table_y_dir: P3,
    /// Model direction the spindle moves for +1 mm machine Z (unit vector).
    pub z_dir: P3,
    /// Counterweight travel per mm of Z (1.0: 1:1, against Z).
    pub counterweight_ratio: f64,
    /// Machine coordinates of the position the model is drawn in (home).
    pub home: MachinePos,
    /// Centre of the spindle nose (BT30 face) in the model at home.
    pub spindle_nose: P3,
    /// From the spindle nose to the face of the collet nut, mm (BT30-ER20 as drawn: 70).
    pub holder_projection: f64,
    /// Top of the table (T-slot bars), model Z.
    pub table_top_z: f64,
    /// Table outline in the model at home, X/Y min and max.
    pub table_min: [f64; 2],
    pub table_max: [f64; 2],
    pub components: Vec<Component>,
}

/// The role of a component from its name in the STEP file ("7 Z-Achse (…)"), by its leading
/// number as JAK numbered them in `fraesmaschine_v22`. `None`: no or an unknown number.
pub fn role_for_name(name: &str) -> Option<(u32, Role)> {
    let digits: String = name.trim_start().chars().take_while(char::is_ascii_digit).collect();
    let number: u32 = digits.parse().ok()?;
    let role = match number {
        1..=4 | 11 => Role::Fixed,
        5 => Role::TableX,
        6 => Role::TableY,
        7 | 8 => Role::Spindle,
        9 | 12 => Role::HiddenWhenMoving,
        10 => Role::Counterweight,
        _ => return None,
    };
    Some((number, role))
}

fn add(a: P3, b: P3) -> P3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(a: P3, k: f64) -> P3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Coordinates are written like in Mach4's DRO: `X12.500`.
fn mm(v: f64) -> String {
    format!("{v:.3}")
}

impl MachineModel {
    /// JAK's mill as drawn in `fraesmaschine_v22.step` (evaluated 15.11.2026).
    /// 31: Die Energiekette ist aus der Datei genommen, sie war das Modell eines Herstellers (nur Optik).
    /// 11.6: fixed parts hanging next to the spindle that the table (stock, Spannmittel) moves
    /// under: `[x0, x1, y0, y1, z0, z1]` – X/Y in work directions relative to the spindle axis,
    /// Z above the table top. JAK's v22: plate with the Z rails and BF12 (STEP
    /// „Komponente26:1 / Körper1 (9)“, model X 1219,0…1294,7, Y −158,0…22,5, Z bis 1923,2) and
    /// the Flacheisen stopper underneath (180 × 50 × 8, screw heads lowest). Lowest point
    /// measured by JAK 01.12.2026 ≈ 430 mm over the table, he chose 428. 5 mm extra at the
    /// back and sides, 10 mm at the front (towards the spindle).
    pub fn fixed_near_spindle(&self) -> Vec<[f64; 6]> {
        if self.step_file != "fraesmaschine_v22.step" {
            return Vec::new();
        }
        let n = self.spindle_nose;
        let (mx0, mx1, my0, my1) = (1219.0 - 5.0, 1294.7 + 10.0, -158.0 - 5.0, 22.5 + 5.0);
        // Work X = model Y, work Y = −model X (as SpindleShape::from_triangles).
        vec![[my0 - n[1], my1 - n[1], -(mx1 - n[0]), -(mx0 - n[0]), 428.0, 1923.2 - self.table_top_z]]
    }

    pub fn jak_v22() -> Self {
        let names = [
            "1 Maschinenbett",
            "2 Rahmengestell",
            "3 Säule (Z-Mast, hinterer Mast)",
            "4 Streben",
            "5 X-Achse (Kreuztisch unten, X+ = Tisch nach links)",
            "6 Y-Achse (Kreuztisch oben, Y+ = Tisch nach vorne)",
            "7 Z-Achse (Spindelschlitten, Z+ = hoch)",
            "8 Werkzeug (BT30-ER20, Fräser D11)",
            "9 Energiekette",
            "10 Gegengewicht (bewegt gegen Z: Z+ = Gewicht runter)",
            "11 Seilumlenkung und Gegengewichtsführung (fest)",
            "12 Stahlseil (nur Optik, Stellung Z oben)",
        ];
        let components =
            names.iter().filter_map(|n| role_for_name(n).map(|(number, role)| Component { number, name: (*n).to_string(), role })).collect();
        MachineModel {
            name: "JAK Fräse".into(),
            step_file: "fraesmaschine_v22.step".into(),
            table_x_dir: [0.0, -1.0, 0.0],
            table_y_dir: [1.0, 0.0, 0.0],
            z_dir: [0.0, 0.0, 1.0],
            counterweight_ratio: 1.0,
            // 11.5: Gezeichnet ist der Z-Schlitten ganz oben am Schienenende. Der Z-Endschalter
            // schaltet real tiefer (Restschiene, Foto JAK 30.11.2026): gemessen Spindelnase →
            // Tischoberkante bei Maschinen-Z 0 ≈ 688 mm (Zollstock), Modell 1392,9 − 691 = 701,9.
            // Die gezeichnete Stellung ist also Maschinen-Z +13,9.
            home: [0.0, 0.0, 13.9],
            spindle_nose: [1373.2, -70.0, 1392.9],
            holder_projection: 70.0,
            table_top_z: 691.0,
            table_min: [967.7, -64.5],
            table_max: [1367.7, 685.5],
            components,
        }
    }

    /// 31: eine eigene Maschine nur aus Tisch und Spindellage, ohne gezeichnetes Modell. Die Achsen
    /// laufen wie bei der JAK Fräse: X+ Werkzeug nach rechts über dem Tisch, Y+ nach hinten, Z+ hoch;
    /// ob sich dafür Tisch oder Spindel bewegt, ist gleich.
    pub fn own(name: &str, f: &crate::machine::Frame) -> Self {
        let [length, depth] = f.table;
        MachineModel {
            name: name.into(),
            step_file: String::new(),
            table_x_dir: [0.0, -1.0, 0.0],
            table_y_dir: [1.0, 0.0, 0.0],
            z_dir: [0.0, 0.0, 1.0],
            counterweight_ratio: 1.0,
            home: [0.0; 3],
            spindle_nose: [depth - f.spindle[1], f.spindle[0], f.spindle[2]],
            holder_projection: 70.0,
            table_top_z: 0.0,
            table_min: [0.0, 0.0],
            table_max: [depth, length],
            components: Vec::new(),
        }
    }

    /// Größe des Tisches in Werkstückrichtung X und Y.
    pub fn table(&self) -> [f64; 2] {
        [self.table_max[1] - self.table_min[1], self.table_max[0] - self.table_min[0]]
    }

    /// Checks the model's own numbers; German messages.
    pub fn validate(&self) -> Result<(), String> {
        let unit = |v: P3, what: &str| {
            let l = dot(v, v).sqrt();
            if !l.is_finite() || (l - 1.0).abs() > 1e-6 { Err(format!("Maschinenmodell: Richtung {what} muss die Länge 1 haben")) } else { Ok(()) }
        };
        unit(self.table_x_dir, "X")?;
        unit(self.table_y_dir, "Y")?;
        unit(self.z_dir, "Z")?;
        let ortho = dot(self.table_x_dir, self.table_y_dir).abs() + dot(self.table_x_dir, self.z_dir).abs() + dot(self.table_y_dir, self.z_dir).abs();
        if ortho > 1e-6 {
            return Err("Maschinenmodell: die Richtungen X, Y und Z müssen senkrecht aufeinander stehen".into());
        }
        let scalars = [self.holder_projection, self.table_top_z, self.counterweight_ratio];
        if self.home.iter().chain(&self.spindle_nose).chain(&scalars).any(|v| !v.is_finite()) {
            return Err("Maschinenmodell: ungültige Zahl".into());
        }
        Ok(())
    }

    fn delta(&self, pos: MachinePos) -> P3 {
        sub(pos, self.home)
    }

    /// Where a component with `role` is moved to, as a translation of the model drawn at home.
    /// `None`: not drawn at this position.
    pub fn offset(&self, role: Role, pos: MachinePos) -> Option<P3> {
        let d = self.delta(pos);
        let tx = scale(self.table_x_dir, d[0]);
        let ty = scale(self.table_y_dir, d[1]);
        let tz = scale(self.z_dir, d[2]);
        Some(match role {
            Role::Fixed => [0.0; 3],
            Role::TableX => tx,
            Role::TableY => add(tx, ty),
            Role::Spindle => tz,
            Role::Counterweight => scale(tz, -self.counterweight_ratio),
            Role::HiddenWhenMoving => {
                if d.iter().all(|v| v.abs() < 1e-6) {
                    [0.0; 3]
                } else {
                    return None;
                }
            }
        })
    }

    /// Gauge length from the spindle nose to the tool tip for a tool sticking out `stickout` mm
    /// from the collet nut.
    pub fn gauge_length(&self, stickout: f64) -> f64 {
        self.holder_projection + stickout
    }

    /// Stufe B: gauge length for `tool`: its holder's projection from the holder library (JAK's
    /// BT30-ER20-70: 69,78) plus its stick-out; without a holder shape the model's
    /// `holder_projection`.
    pub fn tool_gauge(&self, tool: &crate::tool::Tool) -> f64 {
        tool.holder_shape.as_ref().filter(|h| !h.segments.is_empty()).map_or(self.holder_projection, |h| h.gauge_length()) + tool.stickout
    }

    /// The tool tip in model coordinates.
    pub fn tip(&self, pos: MachinePos, gauge: f64) -> P3 {
        let d = self.delta(pos);
        add(self.spindle_nose, scale(self.z_dir, d[2] - gauge))
    }

    /// The tool tip in table coordinates (the table as drawn at home): what the tool touches.
    pub fn tip_on_table(&self, pos: MachinePos, gauge: f64) -> P3 {
        let d = self.delta(pos);
        let table = add(scale(self.table_x_dir, d[0]), scale(self.table_y_dir, d[1]));
        sub(self.tip(pos, gauge), table)
    }

    /// The machine position that puts the tool tip on `point` (table coordinates). With JAK's
    /// manual tool change this is also the work offset (G54 …) for a part zero at `point`.
    pub fn machine_for_table_point(&self, point: P3, gauge: f64) -> MachinePos {
        let r = sub(point, self.spindle_nose);
        let d = [-dot(r, self.table_x_dir), -dot(r, self.table_y_dir), dot(r, self.z_dir) + gauge];
        add(self.home, d)
    }

    /// Whether a table point (X/Y) is on the table.
    pub fn on_table(&self, p: P3) -> bool {
        (self.table_min[0]..=self.table_max[0]).contains(&p[0]) && (self.table_min[1]..=self.table_max[1]).contains(&p[1])
    }
}

/// Work coordinates to machine coordinates (tool length 0 in Mach4, see the module docs).
pub fn work_to_machine(work: P3, wcs: P3) -> MachinePos {
    add(work, wcs)
}

/// Samples a toolpath (work coordinates) every `step` mm, after expanding drilling cycles and
/// splitting arcs. `start` is where the tool is before the first move (work coordinates).
/// At most `max_samples` points; returns an error if the path needs more.
pub fn sample(path: &Toolpath, start: P3, step: f64, max_samples: usize) -> Result<Vec<(P3, bool)>, String> {
    if !step.is_finite() || step < 0.01 {
        return Err("Simulation: Schrittweite muss mindestens 0,01 mm sein".into());
    }
    let mut out: Vec<(P3, bool)> = vec![(start, true)];
    let mut at = start;
    let push = |out: &mut Vec<(P3, bool)>, p: P3, rapid: bool| -> Result<(), String> {
        if out.len() >= max_samples {
            return Err(format!("Simulation: mehr als {max_samples} Punkte, Schrittweite größer wählen"));
        }
        out.push((p, rapid));
        Ok(())
    };
    for m in &path.expanded().moves {
        match *m {
            Move::Rapid(to) | Move::Linear { to, .. } => {
                let rapid = matches!(m, Move::Rapid(_));
                let l = dist(at, to);
                if !l.is_finite() {
                    return Err("Simulation: ungültige Koordinate im Werkzeugweg".into());
                }
                let n = (l / step).ceil().max(1.0);
                if n > max_samples as f64 {
                    return Err(format!("Simulation: mehr als {max_samples} Punkte, Schrittweite größer wählen"));
                }
                let n = n as usize;
                for i in 1..=n {
                    let t = i as f64 / n as f64;
                    push(&mut out, add(at, scale(sub(to, at), t)), rapid)?;
                }
                at = to;
            }
            Move::Arc { to, center, clockwise, .. } => {
                let r = (at[0] - center[0]).hypot(at[1] - center[1]);
                let a0 = (at[1] - center[1]).atan2(at[0] - center[0]);
                let a1 = (to[1] - center[1]).atan2(to[0] - center[0]);
                let mut sweep = if clockwise { a0 - a1 } else { a1 - a0 };
                sweep = sweep.rem_euclid(std::f64::consts::TAU);
                if sweep < 1e-12 {
                    sweep = std::f64::consts::TAU;
                }
                let len = (r * sweep).hypot(to[2] - at[2]);
                if !len.is_finite() {
                    return Err("Simulation: ungültiger Kreisbogen im Werkzeugweg".into());
                }
                let n = (len / step).ceil().max(1.0);
                if n > max_samples as f64 {
                    return Err(format!("Simulation: mehr als {max_samples} Punkte, Schrittweite größer wählen"));
                }
                let n = n as usize;
                let sign = if clockwise { -1.0 } else { 1.0 };
                for i in 1..=n {
                    let t = i as f64 / n as f64;
                    let p = if i == n {
                        to
                    } else {
                        let a = a0 + sign * sweep * t;
                        [center[0] + r * a.cos(), center[1] + r * a.sin(), at[2] + (to[2] - at[2]) * t]
                    };
                    push(&mut out, p, false)?;
                }
                at = to;
            }
            // `expanded` leaves no drilling cycles.
            Move::Drill { .. } => return Err("Simulation: Bohrzyklus nicht aufgelöst".into()),
        }
    }
    Ok(out)
}

pub fn dist(a: P3, b: P3) -> f64 {
    let d = sub(a, b);
    dot(d, d).sqrt()
}

/// The result of running a toolpath on the drawn machine.
#[derive(Clone, Debug, Default)]
pub struct Simulation {
    pub samples: Vec<Sample>,
    /// Smallest and largest machine coordinate per axis.
    pub min: MachinePos,
    pub max: MachinePos,
    /// Warnings in German: travel exceeded, tool in the table.
    pub warnings: Vec<String>,
}

/// Runs `path` (work coordinates, work offset `wcs` in machine coordinates) on the machine:
/// checks the travel (Mach4 soft limits as entered in the machine library) and whether the tool
/// tip goes below the table top on the table.
pub fn simulate(model: &MachineModel, machine: &Machine, path: &Toolpath, wcs: P3, gauge: f64, start: P3, step: f64) -> Result<Simulation, String> {
    model.validate()?;
    if !gauge.is_finite() || gauge <= 0.0 {
        return Err("Simulation: Werkzeuglänge muss größer als 0 sein".into());
    }
    let points = sample(path, start, step, 5_000_000)?;
    let mut sim =
        Simulation { samples: Vec::with_capacity(points.len()), min: [f64::INFINITY; 3], max: [f64::NEG_INFINITY; 3], warnings: Vec::new() };
    let mut deepest_in_table: Option<(f64, P3)> = None;
    for (p, rapid) in points {
        let m = work_to_machine(p, wcs);
        for (i, v) in m.iter().enumerate() {
            sim.min[i] = sim.min[i].min(*v);
            sim.max[i] = sim.max[i].max(*v);
        }
        let tip = model.tip_on_table(m, gauge);
        if model.on_table(tip) && tip[2] < model.table_top_z - 1e-6 {
            let below = model.table_top_z - tip[2];
            if deepest_in_table.is_none_or(|(b, _)| below > b) {
                deepest_in_table = Some((below, p));
            }
        }
        sim.samples.push(Sample { machine: m, tip_on_table: tip, rapid });
    }
    for (i, (axis, travel)) in [("X", machine.x), ("Y", machine.y), ("Z", machine.z)].into_iter().enumerate() {
        if sim.min[i] < travel.min - 1e-6 {
            sim.warnings.push(format!(
                "{axis} fährt bis {} und damit {} mm über das Softlimit {} hinaus",
                mm(sim.min[i]),
                mm(travel.min - sim.min[i]),
                mm(travel.min)
            ));
        }
        if sim.max[i] > travel.max + 1e-6 {
            sim.warnings.push(format!(
                "{axis} fährt bis {} und damit {} mm über das Softlimit {} hinaus",
                mm(sim.max[i]),
                mm(sim.max[i] - travel.max),
                mm(travel.max)
            ));
        }
    }
    if let Some((below, p)) = deepest_in_table {
        sim.warnings.push(format!("Werkzeug fährt {} mm in den Tisch (Werkstück X{} Y{} Z{})", mm(below), mm(p[0]), mm(p[1]), mm(p[2])));
    }
    Ok(sim)
}

/// A2/A4: shift from work coordinates to the machine table as drawn: the tool tip at work point
/// `w` is at table point `[-w[1] + t[0], w[0] + t[1], w[2] + t[2]]`. The stock stands with the
/// middle of its underside on the middle of the table, or where the vise of the setup holds it
/// (table front left = model X max / Y min; work Y backwards = model −X).
pub fn table_shift(model: &MachineModel, setup: &crate::program::Setup) -> P3 {
    let st = &setup.stock;
    let b = [(st.min[0] + st.max[0]) / 2.0, (st.min[1] + st.max[1]) / 2.0, st.min[2]];
    let table = model.table();
    let held = setup.fixture.as_ref().and_then(|f| {
        let vise = f.vise()?;
        Some(crate::fixture::place(&vise, f, st.size(), table).stock_base())
    });
    let tc = match held {
        Some(sb) => [model.table_max[0] - sb[1], model.table_min[1] + sb[0], model.table_top_z + sb[2]],
        None => [(model.table_min[0] + model.table_max[0]) / 2.0, (model.table_min[1] + model.table_max[1]) / 2.0, model.table_top_z],
    };
    [tc[0] + b[1], tc[1] - b[0], tc[2] - b[2]]
}

/// A2: the machine home (where `G28` goes) in work coordinates with a tool sticking out
/// `stickout` mm.
pub fn work_home(model: &MachineModel, setup: &crate::program::Setup, stickout: f64) -> P3 {
    work_home_gauge(model, setup, model.gauge_length(stickout))
}

/// Stufe B: [`work_home`] for a whole gauge length (spindle nose to tip, see
/// [`MachineModel::tool_gauge`]).
pub fn work_home_gauge(model: &MachineModel, setup: &crate::program::Setup, gauge: f64) -> P3 {
    let t = table_shift(model, setup);
    // G28 fährt auf Maschinen-Null (Referenzpunkt), nicht auf die gezeichnete Stellung.
    let tip = model.tip_on_table([0.0; 3], gauge);
    [tip[1] - t[1], -(tip[0] - t[0]), tip[2] - t[2]]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: P3, b: P3) -> bool {
        dist(a, b) < 1e-9
    }

    #[test]
    fn components_of_v22() {
        let m = MachineModel::jak_v22();
        assert_eq!(m.components.len(), 12);
        let role = |n: u32| m.components.iter().find(|c| c.number == n).map(|c| c.role);
        assert_eq!(role(1), Some(Role::Fixed));
        assert_eq!(role(5), Some(Role::TableX));
        assert_eq!(role(6), Some(Role::TableY));
        assert_eq!(role(7), Some(Role::Spindle));
        assert_eq!(role(8), Some(Role::Spindle));
        assert_eq!(role(9), Some(Role::HiddenWhenMoving));
        assert_eq!(role(10), Some(Role::Counterweight));
        assert_eq!(role(11), Some(Role::Fixed));
        assert_eq!(role(12), Some(Role::HiddenWhenMoving));
        assert_eq!(role_for_name("Komponente13"), None);
        assert_eq!(role_for_name("99 Neu"), None);
        assert_eq!(role_for_name(""), None);
        assert_eq!(role_for_name("99999999999999999999 x"), None);
        assert!(m.validate().is_ok());
    }

    #[test]
    fn home_is_the_drawing() {
        let m = MachineModel::jak_v22();
        // The drawn D11 cutter: 30 mm out of the ER20 nut, tip at Z 1292.9.
        let g = m.gauge_length(30.0);
        assert!(close(m.tip(m.home, g), [1373.2, -70.0, 1292.9]));
        for r in [Role::Fixed, Role::TableX, Role::TableY, Role::Spindle, Role::Counterweight, Role::HiddenWhenMoving] {
            assert_eq!(m.offset(r, m.home), Some([0.0; 3]));
        }
        // At home the tool is just off the table (front left corner), above it.
        let tip = m.tip_on_table(m.home, g);
        assert!(!m.on_table(tip));
    }

    #[test]
    fn axes_move_as_on_the_machine() {
        let m = MachineModel::jak_v22();
        let g = 100.0;
        // Relative to the drawn position (11.5: machine Z +13,9).
        let h = m.home[2];
        // X+: table to the left (model −Y), tool relatively to +Y.
        let p = [10.0, 0.0, h];
        assert_eq!(m.offset(Role::TableX, p), Some([0.0, -10.0, 0.0]));
        assert_eq!(m.offset(Role::TableY, p), Some([0.0, -10.0, 0.0]));
        assert_eq!(m.offset(Role::Spindle, p), Some([0.0; 3]));
        assert!(close(m.tip_on_table(p, g), [1373.2, -60.0, 1292.9]));
        // Y+: upper slide to the front (model +X), the lower one stays; tool relatively to the back.
        let p = [0.0, 10.0, h];
        assert_eq!(m.offset(Role::TableX, p), Some([0.0; 3]));
        assert_eq!(m.offset(Role::TableY, p), Some([10.0, 0.0, 0.0]));
        assert!(close(m.tip_on_table(p, g), [1363.2, -70.0, 1292.9]));
        // Z−: spindle down, counterweight up 1:1; chain and cable hidden.
        let p = [0.0, 0.0, h - 50.0];
        assert_eq!(m.offset(Role::Spindle, p), Some([0.0, 0.0, -50.0]));
        assert_eq!(m.offset(Role::Counterweight, p), Some([0.0, 0.0, 50.0]));
        assert_eq!(m.offset(Role::HiddenWhenMoving, p), None);
    }

    #[test]
    fn reference_height_matches_jak_measurement() {
        // 11.5: bei Maschinen-Z 0 (nach der Referenzfahrt) steht die Spindelnase ca. 688 mm über
        // dem Tisch (gemessen 30.11.2026), und beim Softlimit Z −610 die Mutter des
        // BT30-ER20-70 (69,78) ca. 8 mm darüber.
        let m = MachineModel::jak_v22();
        let nose = m.tip([0.0; 3], 0.0);
        assert!((nose[2] - m.table_top_z - 688.0).abs() < 0.05, "{nose:?}");
        let nut = m.tip([0.0, 0.0, crate::machine::Machine::jak_mill().z.min], 69.78);
        assert!((nut[2] - m.table_top_z - 8.22).abs() < 0.05, "{nut:?}");
    }

    #[test]
    fn table_point_round_trip() {
        let m = MachineModel::jak_v22();
        let g = m.gauge_length(25.0);
        // A part zero 100 mm in from the table's back left corner, 20 mm above the table.
        let zero = [m.table_min[0] + 100.0, m.table_min[1] + 100.0, m.table_top_z + 20.0];
        let wcs = m.machine_for_table_point(zero, g);
        assert!(close(m.tip_on_table(wcs, g), zero));
        assert!(wcs[0] > 0.0 && wcs[1] > 0.0 && wcs[2] < 0.0, "{wcs:?}");
        assert!(close(work_to_machine([0.0; 3], wcs), wcs));
    }

    #[test]
    fn simulation_warns_for_travel_and_table() {
        let model = MachineModel::jak_v22();
        let machine = Machine::jak_mill();
        let g = model.gauge_length(30.0);
        let zero = [model.table_min[0] + 200.0, model.table_min[1] + 300.0, model.table_top_z + 10.0];
        let wcs = model.machine_for_table_point(zero, g);
        // A square at Z −2 on a 10 mm plate, with an arc: inside the table, above it.
        let mut ok = Toolpath::default();
        ok.rapid([0.0, 0.0, 15.0]);
        ok.line([0.0, 0.0, -2.0], 100.0);
        ok.line([50.0, 0.0, -2.0], 300.0);
        ok.moves.push(Move::Arc { to: [50.0, 40.0, -2.0], center: [50.0, 20.0], clockwise: false, feed: 300.0 });
        ok.line([0.0, 40.0, -2.0], 300.0);
        ok.rapid([0.0, 40.0, 15.0]);
        let sim = simulate(&model, &machine, &ok, wcs, g, [0.0, 0.0, 15.0], 0.5).unwrap();
        assert!(sim.warnings.is_empty(), "{:?}", sim.warnings);
        assert!(sim.samples.len() > 100);
        // The arc bulges to X 70.
        assert!((sim.max[0] - (wcs[0] + 70.0)).abs() < 0.01, "{:?}", sim.max);
        // 12 mm deep into a 10 mm plate: 2 mm into the table.
        let mut deep = ok.clone();
        deep.moves[1] = Move::Linear { to: [0.0, 0.0, -12.0], feed: 100.0 };
        let sim = simulate(&model, &machine, &deep, wcs, g, [0.0, 0.0, 15.0], 0.5).unwrap();
        assert!(sim.warnings.iter().any(|w| w.starts_with("Werkzeug fährt 2.000 mm in den Tisch")), "{:?}", sim.warnings);
        // Far beyond X travel.
        let mut far = ok.clone();
        far.moves[2] = Move::Linear { to: [2000.0, 0.0, -2.0], feed: 300.0 };
        let sim = simulate(&model, &machine, &far, wcs, g, [0.0, 0.0, 15.0], 5.0).unwrap();
        assert!(sim.warnings.iter().any(|w| w.starts_with("X fährt bis") && w.contains("Softlimit 750.000")), "{:?}", sim.warnings);
    }

    #[test]
    fn hostile_input_never_panics() {
        let model = MachineModel::jak_v22();
        let machine = Machine::jak_mill();
        let mut p = Toolpath::default();
        p.rapid([f64::NAN, 0.0, 0.0]);
        assert!(simulate(&model, &machine, &p, [0.0; 3], 100.0, [0.0; 3], 1.0).is_err());
        let mut p = Toolpath::default();
        p.rapid([1e300, 0.0, 0.0]);
        assert!(simulate(&model, &machine, &p, [0.0; 3], 100.0, [0.0; 3], 1.0).is_err());
        assert!(simulate(&model, &machine, &Toolpath::default(), [0.0; 3], 100.0, [0.0; 3], 0.0).is_err());
        assert!(simulate(&model, &machine, &Toolpath::default(), [0.0; 3], -1.0, [0.0; 3], 1.0).is_err());
        let mut bad = model.clone();
        bad.z_dir = [0.0, 0.0, 2.0];
        assert!(simulate(&bad, &machine, &Toolpath::default(), [0.0; 3], 100.0, [0.0; 3], 1.0).is_err());
        assert!(sample(&Toolpath::default(), [0.0; 3], 1.0, 10).is_ok());
        let mut long = Toolpath::default();
        long.line([100.0, 0.0, 0.0], 100.0);
        assert!(sample(&long, [0.0; 3], 1.0, 10).is_err());
    }
}

//! 27: Werkstoff des Teils und vorsichtige Startwerte für Drehzahl, Vorschub und Zustellung.
//!
//! Die Zahlen sind die untere Hälfte öffentlicher Richtwerttabellen (26.12.2026: mywerkzeug.de
//! „Schnittwerte Fräsen“ und „Schnittwerte Bohren“, cncrechner.de „Schnittdaten-Tabelle“,
//! Stepcraft und Sorotec „Fräsparameter“), für Stahl die Werte, mit denen die
//! Standardbibliothek schon immer rechnet. Eine kleine Fräse in Schraubstock und ER-Spannzange
//! ist kein Bearbeitungszentrum: lieber zu wenig Zustellung als ein Fräserbruch. Das Datenblatt
//! des Werkzeugs geht immer vor.

use crate::machine::Machine;
use crate::tool::{Coolant, CuttingData, Tool, ToolKind, ToolMaterial, rpm_for};

/// The material of the part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize), serde(rename_all = "snake_case"))]
pub enum Material {
    Steel,
    Stainless,
    Aluminium,
    Brass,
    Copper,
    Plastic,
    Wood,
}

impl Material {
    pub const ALL: [Material; 7] = [Material::Steel, Material::Stainless, Material::Aluminium, Material::Brass, Material::Copper, Material::Plastic, Material::Wood];

    pub fn label(self) -> &'static str {
        match self {
            Material::Steel => "Stahl",
            Material::Stainless => "Edelstahl",
            Material::Aluminium => "Aluminium",
            Material::Brass => "Messing",
            Material::Copper => "Kupfer",
            Material::Plastic => "Kunststoff",
            Material::Wood => "Holz",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Material::Steel => "steel",
            Material::Stainless => "stainless",
            Material::Aluminium => "aluminium",
            Material::Brass => "brass",
            Material::Copper => "copper",
            Material::Plastic => "plastic",
            Material::Wood => "wood",
        }
    }

    /// From its key or its German name.
    pub fn from_key(k: &str) -> Option<Material> {
        Material::ALL.into_iter().find(|m| m.key().eq_ignore_ascii_case(k.trim()) || m.label().eq_ignore_ascii_case(k.trim()))
    }

    fn data(self) -> &'static Data {
        match self {
            Material::Steel => &STEEL,
            Material::Stainless => &STAINLESS,
            Material::Aluminium => &ALUMINIUM,
            Material::Brass => &BRASS,
            Material::Copper => &COPPER,
            Material::Plastic => &PLASTIC,
            Material::Wood => &WOOD,
        }
    }
}

struct Data {
    /// Fräsen: Schnittgeschwindigkeit m/min mit Hartmetall und mit HSS.
    mill: [f64; 2],
    /// Bohren: dasselbe.
    drill: [f64; 2],
    /// Bohren: Vorschub je Umdrehung als Anteil vom Durchmesser.
    drill_feed: f64,
    /// Fräsen: Vorschub je Zahn, mm, bei Ø 1, 2, 3, 4, 6, 8, 10, 12 mm (darüber wie 12).
    tooth: [f64; 8],
    /// Zustellung in Z beim Fräsen: Anteil vom Durchmesser und höchstens so viel mm.
    depth: [f64; 2],
    /// Seitliche Zustellung beim Taschenfräsen, Anteil vom Durchmesser.
    side: f64,
    /// Gravieren: Tiefe je Durchgang, mm.
    engrave: f64,
    coolant: Coolant,
    note: &'static str,
}

const SIZES: [f64; 8] = [1.0, 2.0, 3.0, 4.0, 6.0, 8.0, 10.0, 12.0];

static STEEL: Data = Data {
    mill: [80.0, 25.0],
    drill: [80.0, 25.0],
    drill_feed: 0.016,
    tooth: [0.005, 0.008, 0.012, 0.015, 0.02, 0.03, 0.03, 0.035],
    depth: [0.12, 1.0],
    side: 0.4,
    engrave: 0.05,
    coolant: Coolant::Flood,
    note: "Gilt für Baustahl. Harter oder hochfester Stahl: Drehzahl und Zustellung etwa halbieren.",
};
static STAINLESS: Data = Data {
    mill: [60.0, 12.0],
    drill: [40.0, 8.0],
    drill_feed: 0.012,
    tooth: [0.005, 0.008, 0.01, 0.014, 0.02, 0.025, 0.028, 0.03],
    depth: [0.08, 0.8],
    side: 0.3,
    engrave: 0.05,
    coolant: Coolant::Flood,
    note: "Nie mit stehendem Vorschub reiben, sonst wird Edelstahl hart. Viel Kühlmittel, scharfes Werkzeug.",
};
static ALUMINIUM: Data = Data {
    mill: [300.0, 100.0],
    drill: [200.0, 60.0],
    drill_feed: 0.025,
    tooth: [0.01, 0.018, 0.022, 0.03, 0.04, 0.05, 0.06, 0.07],
    depth: [0.2, 2.0],
    side: 0.4,
    engrave: 0.1,
    coolant: Coolant::Flood,
    note: "Kühlen oder blasen, damit keine Späne an der Schneide festkleben. Am besten 1 bis 3 Schneiden.",
};
static BRASS: Data = Data {
    mill: [150.0, 50.0],
    drill: [100.0, 40.0],
    drill_feed: 0.02,
    tooth: [0.01, 0.015, 0.02, 0.025, 0.03, 0.04, 0.05, 0.06],
    depth: [0.2, 2.0],
    side: 0.4,
    engrave: 0.1,
    coolant: Coolant::Off,
    note: "Messing lässt sich trocken fräsen. Bohrer können sich hineinziehen: Teil fest spannen.",
};
static COPPER: Data = Data {
    mill: [120.0, 40.0],
    drill: [80.0, 30.0],
    drill_feed: 0.016,
    tooth: [0.01, 0.014, 0.018, 0.022, 0.028, 0.035, 0.042, 0.05],
    depth: [0.15, 1.5],
    side: 0.3,
    engrave: 0.08,
    coolant: Coolant::Flood,
    note: "Kupfer schmiert und klebt: kühlen und nur scharfe Werkzeuge nehmen.",
};
static PLASTIC: Data = Data {
    mill: [200.0, 100.0],
    drill: [100.0, 30.0],
    drill_feed: 0.025,
    tooth: [0.015, 0.02, 0.025, 0.04, 0.05, 0.07, 0.09, 0.12],
    depth: [0.4, 4.0],
    side: 0.4,
    engrave: 0.2,
    coolant: Coolant::Off,
    note: "Schmilzt der Kunststoff oder schmiert er: Drehzahl runter, nicht den Vorschub.",
};
static WOOD: Data = Data {
    mill: [400.0, 200.0],
    drill: [40.0, 40.0],
    drill_feed: 0.02,
    tooth: [0.02, 0.025, 0.03, 0.045, 0.07, 0.08, 0.09, 0.12],
    depth: [0.5, 5.0],
    side: 0.4,
    engrave: 0.3,
    coolant: Coolant::Off,
    note: "Ohne Kühlmittel und mit Absaugung. Bleibt der Fräser stehen, brennt das Holz.",
};

/// What [`suggest`] recommends for one tool in one material.
#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub cutting: CuttingData,
    pub ramp_feed: f64,
    pub coolant: Coolant,
    /// What comes out: cutting speed, m/min, and feed per tooth, mm.
    pub vc: f64,
    pub tooth: f64,
    /// Worth knowing for the person at the machine.
    pub notes: Vec<String>,
}

/// Feed per tooth between the diameters of the table.
fn tooth_at(d: &Data, diameter: f64) -> f64 {
    if diameter <= SIZES[0] {
        return d.tooth[0] * (diameter / SIZES[0]).clamp(0.2, 1.0);
    }
    for i in 1..SIZES.len() {
        if diameter <= SIZES[i] {
            let f = (diameter - SIZES[i - 1]) / (SIZES[i] - SIZES[i - 1]);
            return d.tooth[i - 1] + f * (d.tooth[i] - d.tooth[i - 1]);
        }
    }
    d.tooth[SIZES.len() - 1]
}

/// Abgerundet auf eine Zahl, die man auch eintippen würde.
fn tidy(v: f64) -> f64 {
    let step = if v >= 1000.0 { 10.0 } else if v >= 200.0 { 5.0 } else { 1.0 };
    ((v / step + 1e-9).floor() * step).max(1.0)
}

/// Cautious starting values for `tool` in `material` on `machine`.
pub fn suggest(material: Material, tool: &Tool, machine: &Machine) -> Suggestion {
    let m = material.data();
    let hss = usize::from(tool.material == ToolMaterial::Hss);
    let d = tool.diameter.max(0.05);
    let mut notes = Vec::new();
    // Der Durchmesser, der wirklich schneidet: beim Stichel und kleinen Kugeln nur die Spitze.
    let (vc, cutting_d) = match tool.kind {
        ToolKind::Drill => (m.drill[hss], d),
        ToolKind::Countersink => (m.drill[hss] * 2.0 / 3.0, d),
        ToolKind::Engraver => (m.mill[hss], tool.cone().map_or(1.0, |c| 2.0 * c.radius_at(m.engrave)).clamp(0.2, d)),
        _ => (m.mill[hss], d),
    };
    let wanted = rpm_for(vc, cutting_d);
    let max = if machine.max_rpm > 0.0 { machine.max_rpm } else { f64::INFINITY };
    let rpm = tidy(wanted.min(max)).max(machine.min_rpm).min(max);
    if wanted > max * 1.5 && !matches!(tool.kind, ToolKind::Drill | ToolKind::Countersink) {
        // An einer Stichelspitze kämen Hunderttausende heraus: eine Zahl, mit der niemand etwas anfängt.
        let better = if wanted <= 40_000.0 { format!("mehr Drehzahl besser ({:.0} U/min)", tidy(wanted)) } else { "viel mehr Drehzahl besser".into() };
        let what = if tool.kind == ToolKind::Engraver { "die feine Spitze" } else { "diesen Durchmesser" };
        notes.push(format!("Für {what} wäre {better}, deine Spindel kann {max:.0}. Der Vorschub ist dazu passend kleiner."));
    }
    // Weit ausgespannte Werkzeuge biegen sich: weniger Zustellung und Vorschub.
    let long = tool.stickout > 5.0 * d.min(tool.shank_diameter.max(d)) && !tool.kind.drills() && tool.kind != ToolKind::Engraver;
    let soft = if long { 0.7 } else { 1.0 };
    if long {
        notes.push("Das Werkzeug steht weit heraus: Zustellung und Vorschub sind deshalb kleiner.".into());
    }
    let teeth = f64::from(tool.flutes.max(1));
    let limit = |f: f64| if machine.max_feed > 0.0 { tidy(f).min(machine.max_feed) } else { tidy(f) };
    let plunge_limit = |f: f64| machine.max_plunge.filter(|p| *p > 0.0).map_or(limit(f), |p| limit(f).min(p));
    let hundredth = |v: f64| ((v * 100.0 + 1e-6).floor() / 100.0).max(0.01);
    let (feed, plunge, ramp, stepdown, stepover) = match tool.kind {
        ToolKind::Drill => {
            let f = plunge_limit(rpm * m.drill_feed * d);
            (f, f, f, hundredth(d * 0.25), 0.0)
        }
        ToolKind::Countersink => {
            let f = plunge_limit(rpm * 0.5 * m.drill_feed * d);
            (f, f, f, 0.0, 0.0)
        }
        ToolKind::Engraver => {
            let f = limit(rpm * tooth_at(m, 1.0) * teeth);
            (f, plunge_limit(f / 2.0), plunge_limit(f / 2.0), m.engrave, 0.1)
        }
        kind => {
            // Fasen- und Gewindefräser schneiden nur mit einem Teil der Schneide.
            let part = if matches!(kind, ToolKind::ChamferMill | ToolKind::ThreadMill) { 0.6 } else { 1.0 };
            let f = limit(rpm * tooth_at(m, d) * teeth * part * soft);
            let deep = if kind == ToolKind::FaceMill { m.depth[1] * 0.5 } else { (m.depth[0] * d).min(m.depth[1]) };
            (f, plunge_limit(f / 3.0), plunge_limit(f / 2.0), hundredth(deep * soft), m.side)
        }
    };
    notes.push(m.note.into());
    let coolant = if machine.coolant { m.coolant } else { Coolant::Off };
    let tooth = if rpm > 0.0 { feed / rpm / teeth } else { 0.0 };
    Suggestion {
        cutting: CuttingData { spindle_rpm: rpm, feed, plunge_feed: plunge, stepdown, stepover },
        ramp_feed: ramp,
        coolant,
        vc: std::f64::consts::PI * cutting_d * rpm / 1000.0,
        tooth,
        notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ToolLibrary;

    fn tool(kind: ToolKind, d: f64) -> Tool {
        ToolLibrary::standard(4150.0).tools.into_iter().find(|t| t.kind == kind && t.diameter == d).unwrap()
    }

    /// Von Hand gerechnet: VHM Ø10, 3 Schneiden, Edelstahl: 60 m/min → 1909 U/min,
    /// 1900 · 0,028 · 3 = 159 mm/min, Zustellung 0,8 mm.
    #[test]
    fn stainless_with_a_10_mm_mill() {
        let mut t = tool(ToolKind::FlatEndMill, 10.0);
        t.stickout = 30.0;
        let s = suggest(Material::Stainless, &t, &Machine::jak_mill());
        assert_eq!(s.cutting, CuttingData { spindle_rpm: 1900.0, feed: 159.0, plunge_feed: 53.0, stepdown: 0.8, stepover: 0.3 });
        assert!((s.vc - 59.69).abs() < 0.01 && (s.tooth - 0.0279).abs() < 1e-3);
        assert_eq!(s.coolant, Coolant::Flood);
        // Weit ausgespannt: weniger.
        t.stickout = 60.0;
        let l = suggest(Material::Stainless, &t, &Machine::jak_mill());
        assert!(l.cutting.feed < s.cutting.feed && l.cutting.stepdown < s.cutting.stepdown);
    }

    /// Jede Kombination bleibt in den Grenzen der Maschine und unter den Obergrenzen der Tabellen.
    #[test]
    fn every_tool_in_every_material_stays_within_the_machine() {
        let mut machine = Machine::jak_mill();
        machine.max_plunge = Some(400.0);
        for m in Material::ALL {
            assert_eq!(Material::from_key(m.key()), Some(m));
            assert_eq!(Material::from_key(m.label()), Some(m));
            for t in &ToolLibrary::standard(4150.0).tools {
                let s = suggest(m, t, &machine);
                let c = &s.cutting;
                let what = format!("{} {}: {c:?}", m.label(), t.description);
                assert!(c.spindle_rpm > 0.0 && c.spindle_rpm <= 4150.0, "{what}");
                assert!(c.feed >= 1.0 && c.feed <= 3000.0 && c.plunge_feed >= 1.0 && c.plunge_feed <= 400.0 && s.ramp_feed <= 400.0, "{what}");
                assert!((0.0..=5.0).contains(&c.stepdown) && (0.0..=0.4).contains(&c.stepover), "{what}");
                assert!(c.stepdown <= 0.5 * t.diameter, "{what}");
                assert!(s.tooth <= 0.31, "{what}");
            }
        }
    }

    /// Härter heißt langsamer: Reihenfolge der Schnittgeschwindigkeit wie in den Tabellen.
    #[test]
    fn harder_materials_turn_slower() {
        let fast = Machine { max_rpm: 60_000.0, ..Machine::jak_mill() };
        for (kind, d) in [(ToolKind::FlatEndMill, 12.0), (ToolKind::Drill, 5.0)] {
            let rpm = |m| suggest(m, &tool(kind, d), &fast).cutting.spindle_rpm;
            assert!(rpm(Material::Stainless) < rpm(Material::Steel));
            assert!(rpm(Material::Steel) < rpm(Material::Copper));
            assert!(rpm(Material::Copper) < rpm(Material::Brass));
            assert!(rpm(Material::Brass) < rpm(Material::Aluminium));
        }
    }
}

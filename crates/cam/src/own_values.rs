//! 28 (JAK): eigene Schnittwerte. Was im Dialog einer Bearbeitung geändert und mit OK bestätigt
//! wurde, steht beim nächsten Mal wieder da: für dasselbe Material, dieselbe Art von Bearbeitung
//! und dasselbe Werkzeug.
//!
//! Die Art der Bearbeitung gehört dazu, weil dieselbe Schneide in einer Nut viel weniger verträgt
//! als beim Adaptiven Schruppen mit schmaler Zustellung.

use crate::material::Material;
use crate::tool::{Coolant, Tool, ToolKind, ToolMaterial};

/// Most entries kept; the oldest go first.
const MAX_ENTRIES: usize = 2000;

/// What makes a tool the same one again. The T number doesn't: it changes from part to part.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ToolShape {
    pub kind: ToolKind,
    pub description: String,
    pub diameter: f64,
    pub corner_radius: f64,
    pub tip_angle: f64,
    pub tip_width: f64,
    pub flutes: u32,
    pub material: ToolMaterial,
}

impl ToolShape {
    pub fn of(t: &Tool) -> ToolShape {
        ToolShape {
            kind: t.kind,
            description: t.description.trim().to_string(),
            diameter: t.diameter,
            corner_radius: t.corner_radius,
            tip_angle: t.tip_angle,
            tip_width: t.tip_width,
            flutes: t.flutes,
            material: t.material,
        }
    }

    fn same(&self, o: &ToolShape) -> bool {
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
        self.kind == o.kind
            && self.flutes == o.flutes
            && self.material == o.material
            && self.description.trim() == o.description.trim()
            && near(self.diameter, o.diameter)
            && near(self.corner_radius, o.corner_radius)
            && near(self.tip_angle, o.tip_angle)
            && near(self.tip_width, o.tip_width)
    }
}

/// The values themselves, as they stand in the dialog.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Values {
    pub spindle_rpm: f64,
    pub feed: f64,
    pub plunge_feed: f64,
    pub ramp_feed: f64,
    /// Zustellung in Z, mm.
    pub stepdown: f64,
    /// Seitliche Zustellung, mm.
    pub stepover: f64,
    /// Bohren: Zustelltiefe; Bohrfräsen: Steigung je Umdrehung, mm. `None`: wie vorgeschlagen.
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
    pub step: Option<f64>,
    pub coolant: Coolant,
}

impl Values {
    /// Numbers a dialog can start from.
    fn usable(&self) -> bool {
        let moves = [self.spindle_rpm, self.feed, self.plunge_feed, self.ramp_feed];
        let steps = [self.stepdown, self.stepover];
        moves.iter().all(|v| v.is_finite() && *v > 0.0 && *v <= 200_000.0)
            && steps.iter().all(|v| v.is_finite() && (0.0..=1000.0).contains(v))
            && self.step.is_none_or(|v| v.is_finite() && v > 0.0 && v <= 1000.0)
    }
}

/// One remembered set of values.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct OwnValues {
    pub material: Material,
    /// The command of the operation, z. B. „cam.pocket“.
    pub operation: String,
    pub tool: ToolShape,
    /// How far the tool stuck out then, mm.
    pub stickout: f64,
    pub values: Values,
    /// The day it was remembered, „27.12.2026“ (empty: not known).
    #[cfg_attr(feature = "serde", serde(default))]
    pub day: String,
}

impl OwnValues {
    /// Steht das Werkzeug jetzt deutlich weiter heraus als damals?
    pub fn longer_now(&self, tool: &Tool) -> bool {
        self.stickout > 0.0 && tool.stickout > 1.2 * self.stickout
    }
}

/// Everything remembered on this computer, oldest first.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct OwnLibrary {
    pub entries: Vec<OwnValues>,
}

impl OwnLibrary {
    /// Everything for this tool in this material: first the one for `operation` itself, then the
    /// others, newest first.
    pub fn matching(&self, material: Material, operation: &str, tool: &Tool) -> Vec<OwnValues> {
        let shape = ToolShape::of(tool);
        let mut v: Vec<OwnValues> = self.entries.iter().rev().filter(|e| e.material == material && e.tool.same(&shape) && e.values.usable()).cloned().collect();
        v.sort_by_key(|e| e.operation != operation);
        v
    }

    /// Remembers `new`, in place of what was there for the same material, operation and tool.
    /// Wrong when its numbers make no sense; then nothing changes.
    pub fn put(&mut self, new: OwnValues) -> bool {
        if !new.values.usable() {
            return false;
        }
        self.remove(new.material, &new.operation, &new.tool);
        self.entries.push(new);
        let over = self.entries.len().saturating_sub(MAX_ENTRIES);
        self.entries.drain(..over);
        true
    }

    /// Forgets the values for this material, operation and tool. Wrong when there were none.
    pub fn remove(&mut self, material: Material, operation: &str, tool: &ToolShape) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| !(e.material == material && e.operation == operation && e.tool.same(tool)));
        self.entries.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ToolLibrary;

    fn tool(d: f64) -> Tool {
        ToolLibrary::standard(4150.0).tools.into_iter().find(|t| t.kind == ToolKind::FlatEndMill && t.diameter == d).unwrap()
    }

    fn own(material: Material, operation: &str, tool: &Tool, feed: f64) -> OwnValues {
        OwnValues {
            material,
            operation: operation.into(),
            tool: ToolShape::of(tool),
            stickout: tool.stickout,
            values: Values { spindle_rpm: 2000.0, feed, plunge_feed: 60.0, ramp_feed: 90.0, stepdown: 0.8, stepover: 4.0, step: None, coolant: Coolant::Flood },
            day: "27.12.2026".into(),
        }
    }

    #[test]
    fn the_same_tool_material_and_operation_come_back_and_nothing_else() {
        let (ten, six) = (tool(10.0), tool(6.0));
        let mut lib = OwnLibrary::default();
        assert!(lib.put(own(Material::Steel, "cam.pocket", &ten, 200.0)));
        assert!(lib.put(own(Material::Steel, "cam.contour", &ten, 210.0)));
        assert!(lib.put(own(Material::Aluminium, "cam.pocket", &ten, 700.0)));
        let feeds = |m, o, t: &Tool| lib.matching(m, o, t).iter().map(|e| e.values.feed).collect::<Vec<_>>();
        assert_eq!(feeds(Material::Steel, "cam.pocket", &ten), [200.0, 210.0], "die eigene Art zuerst");
        assert_eq!(feeds(Material::Steel, "cam.face", &ten), [210.0, 200.0], "sonst die neuesten zuerst");
        assert_eq!(feeds(Material::Aluminium, "cam.pocket", &ten), [700.0]);
        assert!(feeds(Material::Steel, "cam.pocket", &six).is_empty());
        // Eine andere Nummer oder ein anderer Halter ändert nichts, eine andere Schneide schon.
        let mut moved = ten.clone();
        moved.number = 77;
        moved.stickout *= 1.5;
        assert_eq!(feeds(Material::Steel, "cam.pocket", &moved).len(), 2);
        assert!(lib.matching(Material::Steel, "cam.pocket", &moved)[0].longer_now(&moved));
        assert!(!lib.matching(Material::Steel, "cam.pocket", &ten)[0].longer_now(&ten));
        let mut other = ten.clone();
        other.flutes += 1;
        assert!(feeds(Material::Steel, "cam.pocket", &other).is_empty());
        let mut named = ten.clone();
        named.description = "Schlichter".into();
        assert!(feeds(Material::Steel, "cam.pocket", &named).is_empty());
    }

    #[test]
    fn new_values_replace_the_old_ones_and_can_be_forgotten() {
        let ten = tool(10.0);
        let mut lib = OwnLibrary::default();
        lib.put(own(Material::Steel, "cam.pocket", &ten, 200.0));
        lib.put(own(Material::Steel, "cam.pocket", &ten, 260.0));
        assert_eq!(lib.entries.len(), 1);
        assert_eq!(lib.entries[0].values.feed, 260.0);
        let shape = ToolShape::of(&ten);
        assert!(!lib.remove(Material::Brass, "cam.pocket", &shape));
        assert!(lib.remove(Material::Steel, "cam.pocket", &shape));
        assert!(lib.entries.is_empty());
    }

    #[test]
    fn senseless_numbers_are_never_kept_nor_offered() {
        let ten = tool(10.0);
        let mut lib = OwnLibrary::default();
        for bad in [0.0, -5.0, f64::NAN, f64::INFINITY, 1e9] {
            assert!(!lib.put(own(Material::Steel, "cam.pocket", &ten, bad)));
        }
        assert!(lib.entries.is_empty());
        // Von Hand in die Datei geschrieben: bleibt stehen, wird aber nicht vorgeschlagen.
        lib.entries.push(own(Material::Steel, "cam.pocket", &ten, -1.0));
        assert!(lib.matching(Material::Steel, "cam.pocket", &ten).is_empty());
    }

    #[test]
    fn the_oldest_go_when_there_are_too_many() {
        let ten = tool(10.0);
        let mut lib = OwnLibrary::default();
        for i in 0..MAX_ENTRIES + 5 {
            lib.put(own(Material::Steel, &format!("cam.{i}"), &ten, 100.0));
        }
        assert_eq!(lib.entries.len(), MAX_ENTRIES);
        assert_eq!(lib.entries[0].operation, "cam.5");
    }
}

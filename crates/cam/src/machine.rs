//! The machine library (`Maschinenbibliothek`): limits and behaviour of a machine.

/// What happens at a tool change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ToolChangeMode {
    /// One file; before every tool after the first the spindle stops, Z goes home and the
    /// program halts (M0) so the tool can be changed by hand and Z touched off.
    ManualStop,
    /// One file; `T… M6` and the machine's M6 macro does the rest (automatic tool changer).
    Automatic,
    /// One file per tool, as with Fusion for personal use.
    SeparateFiles,
}

impl ToolChangeMode {
    pub fn label(self) -> &'static str {
        match self {
            ToolChangeMode::ManualStop => "Manuell (Halt bei M6)",
            ToolChangeMode::Automatic => "Automatisch (Werkzeugwechsler)",
            ToolChangeMode::SeparateFiles => "Eine Datei pro Werkzeug",
        }
    }
}

/// An axis' travel in machine coordinates, mm.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Travel {
    pub min: f64,
    pub max: f64,
}

impl Travel {
    pub fn length(&self) -> f64 {
        self.max - self.min
    }
}

/// 31: der Tisch einer eigenen Maschine und wo die Spindel über ihm steht, wenn alle Achsen auf
/// Maschinen-Null sind. Damit prüft Solid JAK Verfahrwege, Tisch und Aufspannung.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Frame {
    /// Größe des Tisches in X und Y, mm.
    pub table: [f64; 2],
    /// Bei Maschinen-Null: Spindelmitte ab linker Tischkante (nach rechts) und ab vorderer
    /// Tischkante (nach hinten), Spindelnase über der Tischoberfläche, mm.
    pub spindle: [f64; 3],
    /// Breite des Spindelkopfs, mm (0: unbekannt, dann prüft Solid JAK nur Werkzeug und Halter).
    #[cfg_attr(feature = "serde", serde(default))]
    pub head: f64,
}

impl Frame {
    /// Zahlen, die zu einer Fräse passen; sagt sonst, was nicht stimmt.
    pub fn check(&self) -> Result<(), String> {
        let ok = |v: f64, lo: f64, hi: f64| v.is_finite() && (lo..=hi).contains(&v);
        if !self.table.iter().all(|v| ok(*v, 10.0, 20_000.0)) {
            return Err("Tischgröße: X und Y müssen zwischen 10 und 20000 mm liegen".into());
        }
        if !self.spindle[..2].iter().all(|v| ok(*v, -20_000.0, 20_000.0)) {
            return Err("Spindel bei Maschinen-Null: Abstand zur Tischkante ist keine sinnvolle Zahl".into());
        }
        if !ok(self.spindle[2], 1.0, 10_000.0) {
            return Err("Spindelnase über dem Tisch: muss größer als 0 sein (gemessen, wenn Z auf Maschinen-Null steht)".into());
        }
        if !ok(self.head, 0.0, 5_000.0) {
            return Err("Breite des Spindelkopfs: 0 oder größer".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Machine {
    pub name: String,
    pub description: String,
    /// Spindle speed limits, rpm.
    pub min_rpm: f64,
    pub max_rpm: f64,
    /// Largest cutting feed, mm/min.
    pub max_feed: f64,
    /// Rapid traverse, mm/min (used for the run-time estimate).
    pub rapid: f64,
    pub x: Travel,
    pub y: Travel,
    pub z: Travel,
    /// Pockets in the tool magazine (0: no changer).
    pub magazine_pockets: u32,
    pub tool_change: ToolChangeMode,
    /// Time for one tool change, seconds (estimate).
    pub tool_change_seconds: f64,
    /// Whether M7/M8 are output.
    pub coolant: bool,
    /// 9.4: Eilgang je Achse X/Y/Z, mm/min (Mach4 „Motor Tuning“ → Velocity). Leer: alle
    /// Achsen mit [`Machine::rapid`].
    #[cfg_attr(feature = "serde", serde(default))]
    pub rapid_axes: Option<[f64; 3]>,
    /// 9.4: größter Eintauchvorschub (Z nach unten beim Schneiden), mm/min. Leer: keine Grenze.
    #[cfg_attr(feature = "serde", serde(default))]
    pub max_plunge: Option<f64>,
    /// A4: Beschleunigung je Achse X/Y/Z, mm/s² (Mach4 „Motor Tuning“ → Acceleration). Leer:
    /// Zeit ohne Beschleunigung (wie bis Update 10).
    #[cfg_attr(feature = "serde", serde(default))]
    pub accel: Option<[f64; 3]>,
    /// 31: Tisch und Spindel einer eigenen Maschine. Leer: die JAK Fräse, wie sie gezeichnet ist.
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
    pub frame: Option<Frame>,
}

impl Machine {
    /// JAK's mill as known on 13.11.2026: Mach4 Hobby, WXHC MK6-M4, spindle up to 4150 rpm,
    /// working area 750 × 400 mm, 600 mm high, no tool changer yet. Feed and rapid are
    /// placeholders until read from Mach4 (Motors → Velocity).
    pub fn jak_mill() -> Self {
        Machine {
            name: "JAK Fräse".into(),
            description: "Eigenbau, Mach4 Hobby, WXHC MK6-M4, Kreuztisch, SBR20".into(),
            min_rpm: 0.0,
            max_rpm: 4150.0,
            max_feed: 3000.0,
            rapid: 3000.0,
            x: Travel { min: 0.0, max: 750.0 },
            y: Travel { min: 0.0, max: 400.0 },
            // 11.5: JAKs Mach4-Softlimit Z (gemessen 30.11.2026): BT30-ER20-Halter ohne Fräser,
            // Mutter ca. 5 mm über dem Tisch = Maschinen-Z −610. Oben (Referenz) = 0.
            z: Travel { min: -610.0, max: 0.0 },
            magazine_pockets: 0,
            tool_change: ToolChangeMode::ManualStop,
            tool_change_seconds: 60.0,
            coolant: true,
            // 10: JAKs Mach4 (Motor Tuning, Foto 26.11.2026): X/Y 3000, Z 1200 mm/min.
            rapid_axes: Some([3000.0, 3000.0, 1200.0]),
            max_plunge: None,
            // A4: JAKs Mach4 (Motor Tuning, Foto 26.11.2026): X/Y 300, Z 80 mm/s².
            accel: Some([300.0, 300.0, 80.0]),
            frame: None,
        }
    }

    /// 31: die Maschine als Modell für Prüfung und Simulation.
    pub fn model(&self) -> crate::kinematics::MachineModel {
        match &self.frame {
            None => crate::kinematics::MachineModel::jak_v22(),
            Some(f) => crate::kinematics::MachineModel::own(&self.name, f),
        }
    }

    /// 31: Größe des Tisches in X und Y, mm.
    pub fn table(&self) -> [f64; 2] {
        self.model().table()
    }

    /// 31: ein Teil, das für `self` eingerichtet ist, passt ungeprüft nicht auf `other`: anderer
    /// Tisch, oder bei einer eigenen Maschine andere Verfahrwege.
    pub fn differs_from(&self, other: &Machine) -> bool {
        self.frame != other.frame || (self.frame.is_some() && [self.x, self.y, self.z] != [other.x, other.y, other.z])
    }

    /// 31: was an Verfahrwegen und Tisch nicht zusammenpasst. Nichts davon hindert am Eintragen,
    /// die Prüfung vor dem G-Code rechnet immer mit den Zahlen, wie sie sind.
    pub fn doubts(&self) -> Vec<String> {
        let Some(f) = &self.frame else { return Vec::new() };
        let mut out = Vec::new();
        for (axis, t, at, table) in [("X", self.x, f.spindle[0], f.table[0]), ("Y", self.y, f.spindle[1], f.table[1])] {
            if at + t.max <= 0.0 || at + t.min >= table {
                out.push(format!("In {axis} erreicht die Spindel den Tisch nie. Verfahrweg und Abstand bei Maschinen-Null prüfen."));
            }
        }
        for (axis, t) in [("X", self.x), ("Y", self.y), ("Z", self.z)] {
            if t.min > 0.0 || t.max < 0.0 {
                out.push(format!("Maschinen-Null liegt in {axis} außerhalb des Verfahrwegs. Dorthin fährt die Maschine aber am Ende (G28)."));
            }
        }
        if f.spindle[2] + self.z.min > 300.0 {
            out.push("Z kommt nicht näher als 300 mm an den Tisch. Verfahrweg Z und Spindelnase prüfen.".into());
        }
        out
    }

    /// Clamps a spindle speed to the machine; returns the speed and a warning if it changed.
    pub fn clamp_rpm(&self, rpm: f64) -> (f64, Option<String>) {
        if rpm > self.max_rpm {
            (self.max_rpm, Some(format!("Drehzahl {rpm:.0} U/min über Maschinengrenze, begrenzt auf {:.0} U/min", self.max_rpm)))
        } else if rpm < self.min_rpm {
            (self.min_rpm, Some(format!("Drehzahl {rpm:.0} U/min unter Maschinengrenze, angehoben auf {:.0} U/min", self.min_rpm)))
        } else {
            (rpm, None)
        }
    }

    /// 9.4: Eilgang je Achse (X, Y, Z), mm/min.
    pub fn rapids(&self) -> [f64; 3] {
        self.rapid_axes.unwrap_or([self.rapid; 3]).map(|v| v.max(1.0))
    }

    /// 9.4: Minuten für einen Eilgang um `d` (mm je Achse). Mach4 fährt G0 gemeinsam: jede Achse
    /// höchstens mit ihrem Eilgang, also bestimmt die langsamste Achse die Zeit.
    pub fn rapid_minutes(&self, d: [f64; 3]) -> f64 {
        let v = self.rapids();
        (0..3).map(|i| d[i].abs() / v[i]).fold(0.0, f64::max)
    }

    /// 9.4: Eintauchvorschub auf die Maschinengrenze begrenzen.
    pub fn clamp_plunge(&self, plunge: f64) -> (f64, Option<String>) {
        match self.max_plunge {
            Some(max) if plunge > max => (max, Some(format!("Eintauchvorschub {plunge:.0} mm/min über Maschinengrenze, begrenzt auf {max:.0} mm/min"))),
            _ => (plunge, None),
        }
    }

    /// Clamps a feed to the machine.
    pub fn clamp_feed(&self, feed: f64) -> (f64, Option<String>) {
        if feed > self.max_feed {
            (self.max_feed, Some(format!("Vorschub {feed:.0} mm/min über Maschinengrenze, begrenzt auf {:.0} mm/min", self.max_feed)))
        } else {
            (feed, None)
        }
    }

    /// As JSON. Never panics: a failure (not expected for plain numbers and text) is returned.
    #[cfg(feature = "serde")]
    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| format!("Maschine nicht speicherbar: {e}"))
    }

    #[cfg(feature = "serde")]
    pub fn from_json(s: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rapids_per_axis_take_the_slowest_axis() {
        let mut m = Machine::jak_mill();
        assert_eq!(m.rapid_axes, Some([3000.0, 3000.0, 1200.0]), "JAKs Mach4-Werte");
        assert!((m.rapid_minutes([300.0, 0.0, 0.0]) - 0.1).abs() < 1e-12, "X 3000");
        assert!((m.rapid_minutes([0.0, 0.0, 120.0]) - 0.1).abs() < 1e-12, "Z 1200");
        m.rapid_axes = Some([6000.0, 6000.0, 1500.0]);
        assert!((m.rapid_minutes([300.0, 0.0, 0.0]) - 0.05).abs() < 1e-12);
        assert!((m.rapid_minutes([300.0, 300.0, 150.0]) - 0.1).abs() < 1e-12, "Z mit 1500 bremst");
        m.max_plunge = Some(400.0);
        assert_eq!(m.clamp_plunge(500.0).0, 400.0);
        assert!(m.clamp_plunge(300.0).1.is_none());
    }
}

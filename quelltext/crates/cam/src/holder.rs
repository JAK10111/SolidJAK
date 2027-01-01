//! Stufe B: Werkzeughalter als eigene Objekte (Halterbibliothek), wie in Fusion.
//!
//! Ein Halter ist eine Folge von Abschnitten (Kegelstümpfe) **von der Werkzeugseite nach oben**
//! bis zur Plananlage am Flansch (BT: kegelseitige Flanschfläche, die Bezugsfläche der
//! Spindel). Die Summe der Höhen ist die Auskraglänge des Halters. Was oberhalb der Plananlage
//! steckt (Kegel, Anzugsbolzen), sitzt in der Spindel und gehört nicht zur Kollisionsform;
//! Kegel- und Bolzenlänge stehen nur als Angabe für den späteren Werkzeugwechsler dabei.
//!
//! Ein Werkzeug trägt eine Kopie seines Halters (`Tool::holder_shape`), wie in Fusion; die
//! Bibliothek (`ToolLibrary::holders`) ist die Vorlage, aus der man wählt.

/// Ein Abschnitt des Halters: Höhe und Durchmesser unten/oben (gleich = Zylinder).
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct HolderSegment {
    /// Höhe, mm.
    pub height: f64,
    /// Durchmesser an der Unterkante (Werkzeugseite), mm.
    pub lower_diameter: f64,
    /// Durchmesser an der Oberkante, mm.
    pub upper_diameter: f64,
}

impl HolderSegment {
    pub fn cylinder(diameter: f64, height: f64) -> Self {
        HolderSegment { height, lower_diameter: diameter, upper_diameter: diameter }
    }

    /// Der größere der beiden Durchmesser (für die Kollisionsprüfung: lieber zu dick).
    pub fn max_diameter(&self) -> f64 {
        self.lower_diameter.max(self.upper_diameter)
    }
}

/// Ein Werkzeughalter.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Holder {
    /// Eindeutiger Name in der Bibliothek, steht auch in `Tool::holder`.
    pub name: String,
    #[cfg_attr(feature = "serde", serde(default))]
    pub description: String,
    #[cfg_attr(feature = "serde", serde(default))]
    pub vendor: String,
    /// Spindelseite, z. B. „BT30“.
    #[cfg_attr(feature = "serde", serde(default))]
    pub interface: String,
    /// Spannsystem, z. B. „ER20“.
    #[cfg_attr(feature = "serde", serde(default))]
    pub collet: String,
    /// Größter spannbarer Schaft-Ø, mm (0 = unbekannt).
    #[cfg_attr(feature = "serde", serde(default))]
    pub max_clamp: f64,
    /// Länge des Kegels über der Plananlage, mm (0 = unbekannt). Nur Angabe.
    #[cfg_attr(feature = "serde", serde(default))]
    pub taper_length: f64,
    /// Länge des Anzugsbolzens über dem Kegel, mm (0 = unbekannt). Für den Werkzeugwechsler.
    #[cfg_attr(feature = "serde", serde(default))]
    pub pull_stud_length: f64,
    /// Schlüsselweite der Spannmutter, mm (0 = rund/unbekannt). Nur Angabe, liegt innerhalb
    /// des runden Durchmessers.
    #[cfg_attr(feature = "serde", serde(default))]
    pub nut_wrench: f64,
    /// Abschnitte von der Werkzeugseite nach oben bis zur Plananlage.
    pub segments: Vec<HolderSegment>,
    /// Aufmaß auf den Durchmesser für die Kollisionsprüfung, mm (JAK: „lieber haben und nicht
    /// brauchen“). Ältere Dateien ohne den Wert bekommen 0,3.
    #[cfg_attr(feature = "serde", serde(default = "default_clearance"))]
    pub clearance: f64,
    /// Nur für die Anzeige: genaue Kontur als (Höhe über der Unterkante, Radius), von unten nach
    /// oben. Leer: aus den Abschnitten. Die Kollision rechnet immer mit den Abschnitten.
    #[cfg_attr(feature = "serde", serde(default))]
    pub outline: Vec<[f64; 2]>,
    /// Länge des Sechskants der Spannmutter ab Unterkante, mm (0 = keiner), nur für die Anzeige.
    #[cfg_attr(feature = "serde", serde(default))]
    pub hex_length: f64,
    /// Die Anzeigekontur ist aus einem Foto geschätzt (nicht gemessen).
    #[cfg_attr(feature = "serde", serde(default))]
    pub outline_estimated: bool,
}

/// Standard-Aufmaß für die Kollisionsprüfung, mm auf den Durchmesser.
pub const DEFAULT_CLEARANCE: f64 = 0.3;

#[cfg_attr(not(feature = "serde"), allow(dead_code))]
fn default_clearance() -> f64 {
    DEFAULT_CLEARANCE
}

impl Holder {
    /// Auskraglänge: Plananlage bis Unterkante Spannmutter = Summe der Abschnitte.
    pub fn gauge_length(&self) -> f64 {
        self.segments.iter().map(|s| s.height).sum()
    }

    /// Größter Durchmesser unterhalb der Plananlage.
    pub fn max_diameter(&self) -> f64 {
        self.segments.iter().map(HolderSegment::max_diameter).fold(0.0, f64::max)
    }

    /// Die Abschnitte als Zylinder für die Prüfung: (Radius, von, bis) in mm über der
    /// Unterkante des Halters; Kegelstümpfe mit dem größeren Durchmesser, plus Aufmaß.
    pub fn rings(&self) -> Vec<(f64, f64, f64)> {
        let mut z = 0.0;
        let extra = self.clearance.max(0.0);
        self.segments
            .iter()
            .map(|s| {
                let r = ((s.max_diameter() + extra) / 2.0, z, z + s.height);
                z += s.height;
                r
            })
            .collect()
    }

    /// Die Kontur zum Zeichnen: (Höhe über der Unterkante, Radius) von unten nach oben – die
    /// genaue Kontur, sonst die Abschnitte als Stufen.
    pub fn profile(&self) -> Vec<[f64; 2]> {
        if self.outline.len() >= 2 {
            return self.outline.clone();
        }
        let mut out = Vec::new();
        let mut z = 0.0;
        for s in &self.segments {
            out.push([z, s.lower_diameter / 2.0]);
            z += s.height;
            out.push([z, s.upper_diameter / 2.0]);
        }
        out
    }

    /// Prüft die Werte; Fehlertext auf Deutsch.
    pub fn check(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("Halter: Name fehlt".into());
        }
        if self.segments.is_empty() {
            return Err(format!("Halter „{}“: mindestens ein Abschnitt nötig", self.name));
        }
        if self.segments.len() > MAX_SEGMENTS {
            return Err(format!("Halter „{}“: höchstens {MAX_SEGMENTS} Abschnitte", self.name));
        }
        for (i, s) in self.segments.iter().enumerate() {
            let ok = |v: f64| v.is_finite() && v > 0.0 && v <= 500.0;
            if !ok(s.height) || !ok(s.lower_diameter) || !ok(s.upper_diameter) {
                return Err(format!("Halter „{}“, Abschnitt {}: Höhe und Durchmesser größer als 0 bis 500 mm", self.name, i + 1));
            }
        }
        if !(self.clearance.is_finite() && (0.0..=10.0).contains(&self.clearance)) {
            return Err(format!("Halter „{}“: Aufmaß 0 bis 10 mm", self.name));
        }
        if self.outline.len() > 200 || self.outline.iter().any(|p| !(p[0].is_finite() && p[1].is_finite() && p[1] >= 0.0 && p[1] <= 250.0)) {
            return Err(format!("Halter „{}“: Anzeigekontur ungültig", self.name));
        }
        for (v, what) in [(self.max_clamp, "Spann-Ø"), (self.taper_length, "Kegellänge"), (self.pull_stud_length, "Anzugsbolzen"), (self.nut_wrench, "Schlüsselweite"), (self.hex_length, "Sechskantlänge")] {
            if !(v.is_finite() && (0.0..=500.0).contains(&v)) {
                return Err(format!("Halter „{}“: {what} 0 bis 500 mm", self.name));
            }
        }
        Ok(())
    }

    /// JAKs Halter, an der Maschine gemessen (29.11.2026): BT30-ER20-70 mit Sechskant-
    /// Spannmutter „ER20-A“. Von unten: Spannmutter mit Gewinde Ø33,78 (SW 30) bis zum Körper,
    /// Körper Ø38,06 × 20, Flansch Ø46 × 20; Plananlage bis Mutterkante 69,78. Kegel 48,4
    /// (BT30-Norm, Katalog), Anzugsbolzen ≈ 25 (Zollstock).
    ///
    /// Anzeigekontur aus JAKs Foto **geschätzt** (29.11.): Mutter 19 lang (Sechskant 11, runder
    /// Bund 8), Gewindeabsatz ≈ Ø30, Ringnut im Körper ≈ Ø35 × 3, V-Nut im Flansch ≈ Grund Ø40,
    /// oben 8 breit, kleine Fasen. Die Kollision rechnet mit den gemessenen Ø plus 0,3 Aufmaß.
    pub fn jak_bt30_er20_70() -> Self {
        Holder {
            name: "BT30-ER20-70".into(),
            description: "BT30 ER20 Spannzangenfutter, Auskraglänge 70, Sechskantmutter ER20-A (gemessen)".into(),
            vendor: String::new(),
            interface: "BT30".into(),
            collet: "ER20".into(),
            max_clamp: 13.0,
            taper_length: 48.4,
            pull_stud_length: 25.0,
            nut_wrench: 30.0,
            segments: vec![HolderSegment::cylinder(33.78, 29.78), HolderSegment::cylinder(38.06, 20.0), HolderSegment::cylinder(46.0, 20.0)],
            clearance: DEFAULT_CLEARANCE,
            outline: vec![
                // Spannmutter: Fase vorne, Sechskant (über Ecken rund gedreht Ø33,78), Bund, Fase.
                [0.0, 15.4],
                [1.0, 16.89],
                [18.0, 16.89],
                [19.0, 15.9],
                // Gewindeabsatz bis zum Körper.
                [19.0, 15.0],
                [29.78, 15.0],
                // Körper Ø38,06 mit Fase und Ringnut.
                [29.78, 18.0],
                [30.8, 19.03],
                [38.0, 19.03],
                [38.0, 17.5],
                [41.0, 17.5],
                [41.0, 19.03],
                [49.78, 19.03],
                // Flansch Ø46 mit V-Nut, Fase zur Plananlage.
                [49.78, 22.4],
                [50.4, 23.0],
                [57.8, 23.0],
                [61.8, 20.0],
                [65.8, 23.0],
                [69.2, 23.0],
                [69.78, 22.4],
            ],
            hex_length: 11.0,
            outline_estimated: true,
        }
    }

    /// Die Halter einer neuen Bibliothek: nur, was an JAKs Maschine gemessen ist.
    pub fn standard() -> Vec<Holder> {
        vec![Holder::jak_bt30_er20_70()]
    }
}

/// Höchstzahl der Abschnitte (die Simulation hält sie in einer festen Liste).
pub const MAX_SEGMENTS: usize = 12;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jak_holder_adds_up_to_the_measured_gauge() {
        let h = Holder::jak_bt30_er20_70();
        assert!((h.gauge_length() - 69.78).abs() < 1e-9);
        assert!((h.max_diameter() - 46.0).abs() < 1e-9);
        assert!(h.check().is_ok());
        let r = h.rings();
        assert_eq!(r.len(), 3);
        // Gemessener Ø plus 0,3 Aufmaß.
        assert!((r[0].0 - 17.04).abs() < 1e-9 && r[0].1 == 0.0);
        assert!((r[1].0 - 19.18).abs() < 1e-9 && (r[1].1 - 29.78).abs() < 1e-9);
        // Die Anzeigekontur geht von der Mutter bis zur Plananlage und ragt nirgends über die
        // Kollisionsform hinaus.
        let p = h.profile();
        assert_eq!(p[0][0], 0.0);
        assert!((p.last().unwrap()[0] - 69.78).abs() < 1e-9);
        for q in &p {
            // An einer Stufe gilt der größere der beiden Ringe.
            let lim = r.iter().filter(|(_, a, b)| q[0] >= *a - 1e-9 && q[0] <= *b + 1e-9).map(|x| x.0).fold(0.0, f64::max);
            assert!(q[1] <= lim + 1e-9, "{q:?} über {lim}");
        }
        assert!((r[2].2 - 69.78).abs() < 1e-9);
    }

    #[test]
    fn bad_holders_are_refused() {
        let mut h = Holder::jak_bt30_er20_70();
        h.segments.clear();
        assert!(h.check().is_err());
        let mut h = Holder::jak_bt30_er20_70();
        h.segments[1].height = 0.0;
        assert!(h.check().unwrap_err().contains("Abschnitt 2"));
        let mut h = Holder::jak_bt30_er20_70();
        h.name = " ".into();
        assert!(h.check().is_err());
    }
}

//! Tools and the tool library (`Werkzeugbibliothek`).

/// The kinds of tool, with their German names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ToolKind {
    /// Flat end mill.
    FlatEndMill,
    /// Ball nose end mill.
    BallEndMill,
    /// Bull nose (corner radius) end mill.
    BullNoseEndMill,
    /// Twist drill.
    Drill,
    /// Countersink.
    Countersink,
    /// Chamfer mill.
    ChamferMill,
    /// Face mill.
    FaceMill,
    /// 10: Gewindefräser (Einzahn/Einprofil). `diameter` = Schneiden-Ø, `tip_angle` = Profilwinkel
    /// (60° metrisch), `flute_length` = nutzbare Länge.
    ThreadMill,
    /// 27: Gravierstichel: Kegel mit flacher oder runder Spitze. `diameter` = größter Ø des Kegels
    /// (meist der Schaft), `tip_angle` = Winkel über beide Seiten, `tip_width` = Breite der
    /// flachen Spitze oder, mit `corner_radius` > 0, eine Kugel mit diesem Radius.
    Engraver,
}

impl ToolKind {
    pub fn label(self) -> &'static str {
        match self {
            ToolKind::FlatEndMill => "Schaftfräser",
            ToolKind::BallEndMill => "Kugelfräser",
            ToolKind::BullNoseEndMill => "Eckradiusfräser",
            ToolKind::Drill => "Bohrer",
            ToolKind::Countersink => "Senker",
            ToolKind::ChamferMill => "Fasenfräser",
            ToolKind::FaceMill => "Planfräser",
            ToolKind::ThreadMill => "Gewindefräser",
            ToolKind::Engraver => "Gravierstichel",
        }
    }

    /// Tools that cut sideways (can face, contour, pocket).
    pub fn mills(self) -> bool {
        matches!(self, ToolKind::FlatEndMill | ToolKind::BallEndMill | ToolKind::BullNoseEndMill | ToolKind::FaceMill)
    }

    /// Tools that make holes on the spot.
    pub fn drills(self) -> bool {
        matches!(self, ToolKind::Drill | ToolKind::Countersink | ToolKind::ChamferMill)
    }

    /// Tools with a conical cutting edge that can chamfer an edge (`2D-Fase`).
    pub fn chamfers(self) -> bool {
        matches!(self, ToolKind::Countersink | ToolKind::ChamferMill)
    }

    /// 27: Tools that can engrave a line (`Gravieren`, `Projektion`).
    pub fn engraves(self) -> bool {
        self == ToolKind::Engraver || self.chamfers() || self.mills()
    }

    /// 27: Tools with a point angle to enter and to name.
    pub fn pointed(self) -> bool {
        self == ToolKind::Engraver || self.drills()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ToolMaterial {
    /// Solid carbide.
    Carbide,
    /// High speed steel.
    Hss,
}

impl ToolMaterial {
    pub fn label(self) -> &'static str {
        match self {
            ToolMaterial::Carbide => "VHM",
            ToolMaterial::Hss => "HSS",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Coolant {
    Off,
    /// Flood (M8).
    Flood,
    /// Mist (M7).
    Mist,
}

/// Cutting data a new operation starts from.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CuttingData {
    /// Spindle speed, rpm.
    pub spindle_rpm: f64,
    /// Cutting feed, mm/min.
    pub feed: f64,
    /// Plunge / drilling feed, mm/min.
    pub plunge_feed: f64,
    /// Maximum stepdown, mm.
    pub stepdown: f64,
    /// Stepover as a fraction of the diameter (0…1).
    pub stepover: f64,
}

/// A named set of cutting data, as Fusion's presets ("Stahl", "Aluminium" …).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Preset {
    pub name: String,
    pub cutting: CuttingData,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Tool {
    /// T number, also the magazine pocket and (by default) the length offset H.
    pub number: u32,
    pub kind: ToolKind,
    pub description: String,
    /// Cutting diameter, mm.
    pub diameter: f64,
    /// Corner radius, mm (ball: diameter / 2, flat: 0).
    pub corner_radius: f64,
    /// Point or countersink angle, degrees (drills, countersinks, chamfer mills, engravers).
    pub tip_angle: f64,
    /// 27: Width of an engraver's flat tip, mm (0: ground to a point).
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "is_zero"))]
    pub tip_width: f64,
    pub flutes: u32,
    /// Flute length, mm.
    pub flute_length: f64,
    /// Stick-out from the holder, mm (Fusion: „Länge unter Halter“).
    pub stickout: f64,
    /// Overall length of the tool, mm (Fusion: „Gesamtlänge“). 0 = unknown, see
    /// [`Tool::overall`].
    #[cfg_attr(feature = "serde", serde(default))]
    pub overall_length: f64,
    /// Shoulder length from the tip, mm (Fusion: „Schulterlänge“, where the shank steps down to
    /// the neck). 0 = same as the flute length.
    #[cfg_attr(feature = "serde", serde(default))]
    pub shoulder_length: f64,
    pub shank_diameter: f64,
    pub material: ToolMaterial,
    /// Holder, e.g. "BT30-ER20-70" (the name in the holder library).
    pub holder: String,
    /// Stufe B: the holder's shape, copied from the holder library when chosen (as Fusion keeps
    /// the holder in the tool). `None`: only the name is known, the simulation estimates the
    /// collet nut from the ER size in the name.
    #[cfg_attr(feature = "serde", serde(default))]
    pub holder_shape: Option<crate::holder::Holder>,
    /// Length offset register (G43 H…).
    pub length_offset: u32,
    /// Radius compensation register (D…), for later contour operations.
    pub diameter_offset: u32,
    /// Vendor and order number, free text.
    pub vendor: String,
    pub coolant: Coolant,
    /// Default cutting data (also the first preset's when imported).
    pub cutting: CuttingData,
    /// Further cutting data by material.
    pub presets: Vec<Preset>,
}

#[cfg(feature = "serde")]
fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// 27: The shape of a conical tool from its tip up: a flat or a ball, then the cone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cone {
    /// Tan of half the point angle.
    pub tan: f64,
    /// Radius of the flat tip (0: sharp).
    pub flat: f64,
    /// Radius of the ball tip (0: none).
    pub ball: f64,
}

impl Cone {
    /// Where the ball goes over into the cone: distance from the axis and height.
    fn seam(&self) -> (f64, f64) {
        let c = 1.0 / self.tan.hypot(1.0);
        (self.ball * c, self.ball * (1.0 - self.tan * c))
    }

    /// Height above the tip at distance `d` from the axis.
    #[inline]
    pub fn height(&self, d: f64) -> f64 {
        if self.ball > 0.0 {
            let (r, z) = self.seam();
            if d <= r { self.ball - (self.ball * self.ball - d * d).max(0.0).sqrt() } else { z + (d - r) / self.tan }
        } else {
            (d - self.flat).max(0.0) / self.tan
        }
    }

    /// Radius of the cut `depth` above the tip.
    pub fn radius_at(&self, depth: f64) -> f64 {
        let h = depth.max(0.0);
        if self.ball > 0.0 {
            let (r, z) = self.seam();
            if h <= z { (2.0 * self.ball * h - h * h).max(0.0).sqrt() } else { r + (h - z) * self.tan }
        } else {
            self.flat + h * self.tan
        }
    }
}

impl Tool {
    /// 27: the cone of a pointed tool; `None` for the others or an angle that is none.
    pub fn cone(&self) -> Option<Cone> {
        if !self.kind.pointed() || !(self.tip_angle > 1.0 && self.tip_angle < 179.0) {
            return None;
        }
        let tan = (self.tip_angle.to_radians() / 2.0).tan();
        let own = self.kind == ToolKind::Engraver;
        let ball = if own { self.corner_radius.max(0.0) } else { 0.0 };
        let flat = if own && ball <= 0.0 { (self.tip_width / 2.0).clamp(0.0, self.radius()) } else { 0.0 };
        Some(Cone { tan, flat, ball })
    }

    /// Cutting data of the preset `name`, or the default with `None`.
    pub fn cutting_for(&self, preset: Option<&str>) -> Option<&CuttingData> {
        match preset {
            None => Some(&self.cutting),
            Some(n) => self.presets.iter().find(|p| p.name.eq_ignore_ascii_case(n)).map(|p| &p.cutting),
        }
    }

    /// Overall length: the given one, else stick-out plus a clamped length of 3 × shank (at
    /// least 20 mm) – an estimate, flagged by [`Tool::overall_estimated`].
    pub fn overall(&self) -> f64 {
        if self.overall_length > 0.0 { self.overall_length.max(self.stickout) } else { self.stickout + (3.0 * self.shank_diameter).max(20.0) }
    }

    pub fn overall_estimated(&self) -> bool {
        self.overall_length <= 0.0
    }

    /// Shoulder length: the given one, else the flute length; never below the flute length.
    pub fn shoulder(&self) -> f64 {
        self.shoulder_length.max(self.flute_length)
    }

    pub fn radius(&self) -> f64 {
        self.diameter / 2.0
    }

    /// Length of the conical point of a drill, from tip to full diameter.
    pub fn point_length(&self) -> f64 {
        if self.kind == ToolKind::Drill && self.tip_angle > 0.0 && self.tip_angle < 180.0 {
            self.radius() / (self.tip_angle.to_radians() / 2.0).tan()
        } else {
            0.0
        }
    }

    /// One line for comments and lists: `T3 D=8. CR=0. - Schaftfräser Ø8`.
    pub fn summary(&self) -> String {
        use crate::fmt::xyz;
        let mut s = format!("T{} D={} CR={}", self.number, xyz(self.diameter), xyz(self.corner_radius));
        if self.kind.pointed() {
            s.push_str(&format!(" TAPER={}DEG", xyz(self.tip_angle).trim_end_matches('.')));
        }
        s.push_str(&format!(" - {}", self.description));
        s
    }
}

/// Starting values for aluminium: carbide vc 250 m/min, HSS vc 60 m/min, chip loads higher than
/// in steel, stepdown 2 mm; all capped by the spindle.
fn aluminium(t: &Tool, max_rpm: f64) -> CuttingData {
    let vc = if t.material == ToolMaterial::Carbide { 250.0 } else { 60.0 };
    let rpm = rpm_for(vc, t.diameter).min(max_rpm).round();
    match t.kind {
        ToolKind::Drill => {
            let feed = (rpm * 0.025 * t.diameter).round();
            CuttingData { spindle_rpm: rpm, feed, plunge_feed: feed, stepdown: (t.diameter * 0.5 * 100.0).round() / 100.0, stepover: 0.0 }
        }
        ToolKind::Countersink | ToolKind::ChamferMill => {
            CuttingData { spindle_rpm: rpm, feed: t.cutting.feed * 2.0, plunge_feed: t.cutting.plunge_feed * 2.0, ..t.cutting.clone() }
        }
        _ => {
            let fz = if t.diameter < 7.0 { 0.04 } else { 0.06 };
            let feed = (rpm * fz * t.flutes as f64).round();
            CuttingData { spindle_rpm: rpm, feed, plunge_feed: (feed / 3.0).round(), stepdown: 2.0, stepover: 0.4 }
        }
    }
}

/// Spindle speed for a cutting speed `vc` (m/min) and diameter `d` (mm).
pub fn rpm_for(vc: f64, d: f64) -> f64 {
    vc * 1000.0 / (std::f64::consts::PI * d)
}

/// The tool library: tools by T number.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ToolLibrary {
    pub name: String,
    pub tools: Vec<Tool>,
    /// Stufe B: the holder library (older files without it get JAK's measured holder).
    #[cfg_attr(feature = "serde", serde(default = "crate::holder::Holder::standard"))]
    pub holders: Vec<crate::holder::Holder>,
}

impl ToolLibrary {
    pub fn get(&self, number: u32) -> Option<&Tool> {
        self.tools.iter().find(|t| t.number == number)
    }

    /// Adds or replaces the tool with the same number; keeps the list sorted by number.
    pub fn put(&mut self, tool: Tool) {
        self.tools.retain(|t| t.number != tool.number);
        self.tools.push(tool);
        self.tools.sort_by_key(|t| t.number);
    }

    /// Stufe B: the holder `name` from [`ToolLibrary::holders`].
    pub fn holder(&self, name: &str) -> Option<&crate::holder::Holder> {
        self.holders.iter().find(|h| h.name.eq_ignore_ascii_case(name.trim()))
    }

    /// Stufe B: adds or replaces a holder (by name) after checking it; tools using that holder
    /// get the new shape. Returns how many tools were updated.
    pub fn put_holder(&mut self, h: crate::holder::Holder) -> Result<usize, String> {
        h.check()?;
        let name = h.name.trim().to_string();
        let h = crate::holder::Holder { name: name.clone(), ..h };
        self.holders.retain(|o| !o.name.eq_ignore_ascii_case(&name));
        self.holders.push(h.clone());
        self.holders.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        let mut n = 0;
        for t in self.tools.iter_mut().filter(|t| t.holder.trim().eq_ignore_ascii_case(&name)) {
            t.holder = name.clone();
            t.holder_shape = Some(h.clone());
            n += 1;
        }
        Ok(n)
    }

    /// Stufe B: gives holder `name` to every tool whose shank it can clamp (all, when its
    /// clamping range is unknown). Returns how many tools got it; 0 if there is no such holder.
    pub fn assign_holder(&mut self, name: &str) -> usize {
        let Some(h) = self.holder(name).cloned() else { return 0 };
        let mut n = 0;
        for t in self.tools.iter_mut().filter(|t| h.max_clamp <= 0.0 || t.shank_diameter <= h.max_clamp + 1e-9) {
            t.holder = h.name.clone();
            t.holder_shape = Some(h.clone());
            n += 1;
        }
        n
    }

    /// Tool numbers used more than once (a library error).
    pub fn duplicate_numbers(&self) -> Vec<u32> {
        let mut seen = std::collections::BTreeSet::new();
        let mut dup = std::collections::BTreeSet::new();
        for t in &self.tools {
            if !seen.insert(t.number) {
                dup.insert(t.number);
            }
        }
        dup.into_iter().collect()
    }

    /// As JSON. Never panics: a failure (not expected for plain numbers and text) is returned.
    #[cfg(feature = "serde")]
    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| format!("Werkzeugbibliothek nicht speicherbar: {e}"))
    }

    #[cfg(feature = "serde")]
    pub fn from_json(s: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(s)
    }

    /// JAK's starting library: end mills Ø5…Ø12, ball and bull nose mills, drills for
    /// common tapping and clearance sizes, 90° countersinks and a chamfer mill.
    ///
    /// The cutting data are cautious starting values for steel on a light machine (stepdown
    /// 1 mm, which JAK's mill takes in steel), capped at `max_rpm`. They must be checked
    /// against the tool maker's data before cutting.
    pub fn standard(max_rpm: f64) -> Self {
        let mut lib = ToolLibrary { name: "Solid JAK Standard".into(), tools: Vec::new(), holders: crate::holder::Holder::standard() };
        let mut n = 0;
        let mut next = || {
            n += 1;
            n
        };
        // Carbide in steel: vc 80 m/min, fz by diameter.
        let mill = |number: u32, kind: ToolKind, d: f64, cr: f64, desc: String| {
            let rpm = rpm_for(80.0, d).min(max_rpm).round();
            let fz = if d < 7.0 {
                0.02
            } else if d < 11.0 {
                0.03
            } else {
                0.035
            };
            let flutes = if kind == ToolKind::FlatEndMill { 3 } else { 2 };
            let feed = (rpm * fz * flutes as f64).round();
            Tool {
                number,
                kind,
                description: desc,
                diameter: d,
                corner_radius: cr,
                tip_angle: 0.0,
                tip_width: 0.0,
                flutes,
                flute_length: (d * 2.5).round(),
                stickout: (d * 4.0).round().max(25.0),
                shank_diameter: d,
                material: ToolMaterial::Carbide,
                holder: "BT30 ER32".into(),
                holder_shape: None,
                overall_length: 0.0,
                shoulder_length: 0.0,
                length_offset: number,
                diameter_offset: number,
                vendor: String::new(),
                coolant: Coolant::Flood,
                cutting: CuttingData { spindle_rpm: rpm, feed, plunge_feed: (feed / 3.0).round(), stepdown: 1.0, stepover: 0.4 },
                presets: Vec::new(),
            }
        };
        for d in [5.0, 6.0, 8.0, 10.0, 12.0] {
            let t = next();
            lib.put(mill(t, ToolKind::FlatEndMill, d, 0.0, format!("Schaftfräser Ø{d}")));
        }
        for d in [6.0, 8.0, 10.0] {
            let t = next();
            lib.put(mill(t, ToolKind::BallEndMill, d, d / 2.0, format!("Kugelfräser Ø{d}")));
        }
        for (d, r) in [(8.0, 1.0), (10.0, 1.0)] {
            let t = next();
            lib.put(mill(t, ToolKind::BullNoseEndMill, d, r, format!("Eckradiusfräser Ø{d} R{r}")));
        }
        // HSS drills in steel: vc 25 m/min, f = 0.016·d per revolution (JAK's Ø5: S1600 F128).
        let drill = |t: u32, d: f64, description: String| {
            let rpm = rpm_for(25.0, d).min(max_rpm).round();
            let feed = (rpm * 0.016 * d).round();
            Tool {
                number: t,
                kind: ToolKind::Drill,
                description,
                diameter: d,
                corner_radius: 0.0,
                tip_angle: 118.0,
                tip_width: 0.0,
                flutes: 2,
                flute_length: (d * 8.0).round(),
                stickout: (d * 10.0).round(),
                shank_diameter: d,
                material: ToolMaterial::Hss,
                holder: "BT30 ER32".into(),
                holder_shape: None,
                overall_length: 0.0,
                shoulder_length: 0.0,
                length_offset: t,
                diameter_offset: t,
                vendor: String::new(),
                coolant: Coolant::Flood,
                cutting: CuttingData { spindle_rpm: rpm, feed, plunge_feed: feed, stepdown: (d * 0.25 * 100.0).round() / 100.0, stepover: 0.0 },
                presets: Vec::new(),
            }
        };
        for (d, note) in [(3.3, "M4"), (4.2, "M5"), (5.0, "M6"), (6.8, "M8"), (8.5, "M10"), (10.2, "M12")] {
            let t = next();
            lib.put(drill(t, d, format!("Bohrer Ø{d} (Kernloch {note})")));
        }
        for d in [12.4, 16.5] {
            let t = next();
            let rpm = rpm_for(15.0, d).min(max_rpm).round();
            lib.put(Tool {
                number: t,
                kind: ToolKind::Countersink,
                description: format!("Kegelsenker 90° Ø{d}"),
                diameter: d,
                corner_radius: 0.0,
                tip_angle: 90.0,
                tip_width: 0.0,
                flutes: 3,
                flute_length: d / 2.0,
                stickout: 40.0,
                shank_diameter: 10.0,
                material: ToolMaterial::Hss,
                holder: "BT30 ER32".into(),
                holder_shape: None,
                overall_length: 0.0,
                shoulder_length: 0.0,
                length_offset: t,
                diameter_offset: t,
                vendor: String::new(),
                coolant: Coolant::Flood,
                cutting: CuttingData { spindle_rpm: rpm, feed: 60.0, plunge_feed: 60.0, stepdown: 0.0, stepover: 0.0 },
                presets: Vec::new(),
            });
        }
        let t = next();
        let rpm = rpm_for(60.0, 10.0).min(max_rpm).round();
        lib.put(Tool {
            number: t,
            kind: ToolKind::ChamferMill,
            description: "Fasenfräser 90° Ø10".into(),
            diameter: 10.0,
            corner_radius: 0.0,
            tip_angle: 90.0,
            tip_width: 0.0,
            flutes: 3,
            flute_length: 5.0,
            stickout: 40.0,
            shank_diameter: 10.0,
            material: ToolMaterial::Carbide,
            holder: "BT30 ER32".into(),
            holder_shape: None,
            overall_length: 0.0,
            shoulder_length: 0.0,
            length_offset: t,
            diameter_offset: t,
            vendor: String::new(),
            coolant: Coolant::Flood,
            cutting: CuttingData { spindle_rpm: rpm, feed: 200.0, plunge_feed: 80.0, stepdown: 0.5, stepover: 0.0 },
            presets: Vec::new(),
        });
        // 10: Einzahn-Gewindefräser 60° (VHM): Ø4,7 ab M6 innen, Ø7,9 ab M10 innen.
        for (d, from) in [(4.7, "M6"), (7.9, "M10")] {
            let t = next();
            let rpm = rpm_for(60.0, d).min(max_rpm).round();
            let feed = (rpm * 0.02 * 3.0).round();
            lib.put(Tool {
                number: t,
                kind: ToolKind::ThreadMill,
                description: format!("Gewindefräser Einzahn 60° Ø{} (ab {from})", d.to_string().replace('.', ",")),
                diameter: d,
                corner_radius: 0.0,
                tip_angle: 60.0,
                tip_width: 0.0,
                flutes: 3,
                flute_length: (d * 3.0).round(),
                stickout: (d * 4.0).round(),
                shank_diameter: if d < 6.0 { 6.0 } else { 8.0 },
                material: ToolMaterial::Carbide,
                holder: "BT30 ER32".into(),
                holder_shape: None,
                overall_length: 0.0,
                shoulder_length: 0.0,
                length_offset: t,
                diameter_offset: t,
                vendor: String::new(),
                coolant: Coolant::Flood,
                cutting: CuttingData { spindle_rpm: rpm, feed, plunge_feed: (feed / 2.0).round(), stepdown: 0.0, stepover: 0.0 },
                presets: Vec::new(),
            });
        }
        // 22 (JAK 24.12.): Durchgangsbohrer nach DIN EN 20273 „mittel“ (M3 … M12). Hinten
        // angehängt, damit die Nummern T1 … T21 bleiben, wie sie in JAKs Dateien stehen.
        for (d, note) in [(3.4, "M3"), (4.5, "M4"), (5.5, "M5"), (6.6, "M6"), (9.0, "M8"), (11.0, "M10"), (13.5, "M12")] {
            let t = next();
            let ds = format!("{d}").replace('.', ",");
            lib.put(drill(t, d, format!("Bohrer Ø{ds} (Durchgang {note})")));
        }
        // 27: Gravierstichel (Gesamtwinkel, Breite der flachen Spitze) und kleine Kugelfräser, auch
        // hinten angehängt.
        for (angle, tip) in [(60.0, 0.2), (90.0, 0.2), (30.0, 0.1)] {
            let t = next();
            let mut e = mill(t, ToolKind::Engraver, 6.0, 0.0, format!("Gravierstichel {angle}° Spitze {}", tip.to_string().replace('.', ",")));
            (e.tip_angle, e.tip_width, e.flutes) = (angle, tip, 1);
            e.flute_length = ((3.0 - tip / 2.0) / (angle.to_radians() / 2.0).tan() * 10.0).floor() / 10.0;
            e.stickout = 25.0;
            e.cutting = CuttingData { spindle_rpm: max_rpm, feed: 60.0, plunge_feed: 30.0, stepdown: 0.1, stepover: 0.1 };
            lib.put(e);
        }
        for d in [1.0, 2.0] {
            let t = next();
            let mut e = mill(t, ToolKind::BallEndMill, d, d / 2.0, format!("Kugelfräser Ø{d}"));
            (e.shank_diameter, e.flute_length, e.stickout) = (3.0, d * 2.0, 20.0);
            e.cutting = CuttingData { spindle_rpm: max_rpm, feed: (max_rpm * 0.005 * d * 2.0).round(), plunge_feed: (max_rpm * 0.002 * d * 2.0).round(), stepdown: 0.05 * d, stepover: 0.1 };
            lib.put(e);
        }
        for t in &mut lib.tools {
            let steel = t.cutting.clone();
            t.presets = vec![Preset { name: "Stahl".into(), cutting: steel }, Preset { name: "Aluminium".into(), cutting: aluminium(t, max_rpm) }];
        }
        // Stufe B: JAK's measured BT30-ER20-70 on every tool it can clamp (shank ≤ 13 mm).
        let jak = crate::holder::Holder::jak_bt30_er20_70().name;
        lib.assign_holder(&jak);
        lib
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_library_is_consistent() {
        let lib = ToolLibrary::standard(4150.0);
        assert!(lib.duplicate_numbers().is_empty());
        assert!(lib.tools.len() >= 15);
        for t in &lib.tools {
            assert!(t.cutting.spindle_rpm <= 4150.0, "{}", t.description);
            assert!(t.cutting.spindle_rpm > 0.0 && t.cutting.feed > 0.0);
            assert_eq!(t.length_offset, t.number);
        }
        // Ø5 drill matches what JAK ran: S1600 F128.
        let d5 = lib.tools.iter().find(|t| t.kind == ToolKind::Drill && t.diameter == 5.0).unwrap();
        assert_eq!(d5.cutting.spindle_rpm, 1592.0);
        assert!((d5.cutting.feed - 127.0).abs() <= 1.0);
        // Small carbide mills are capped by the spindle.
        let m5 = lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill && t.diameter == 5.0).unwrap();
        assert_eq!(m5.cutting.spindle_rpm, 4150.0);
    }

    #[cfg(feature = "serde")]
    #[test]
    fn json_round_trip() {
        let lib = ToolLibrary::standard(4150.0);
        let back = ToolLibrary::from_json(&lib.to_json().unwrap()).unwrap();
        assert_eq!(lib, back);
    }

    /// 27: Gravierstichel: Breite der Linie bei einer Tiefe, von Hand gerechnet.
    #[test]
    fn the_cone_of_an_engraver_has_a_flat_or_a_ball_tip() {
        let mut t = ToolLibrary::standard(4150.0).tools.into_iter().find(|t| t.kind == ToolKind::Engraver && t.tip_angle == 60.0).unwrap();
        // 60°, Spitze 0,2: 0,3 mm tief → 0,2 + 2 · 0,3 · tan 30° = 0,5464 mm.
        let c = t.cone().unwrap();
        assert!((2.0 * c.radius_at(0.3) - 0.5464).abs() < 1e-4);
        assert_eq!((c.height(0.0), c.height(0.1)), (0.0, 0.0));
        assert!((c.height(0.2) - 0.1 / 30f64.to_radians().tan()).abs() < 1e-9);
        // 90°, Kugel R0,5: Übergang bei 0,5 · cos 45° = 0,3536, dort 0,1464 hoch.
        (t.tip_angle, t.corner_radius, t.tip_width) = (90.0, 0.5, 0.0);
        let c = t.cone().unwrap();
        assert!((c.radius_at(0.05) - (0.05f64 - 0.0025).sqrt()).abs() < 1e-9);
        assert!((c.radius_at(0.1464466) - 0.3535534).abs() < 1e-6);
        assert!((c.radius_at(0.3464466) - 0.5535534).abs() < 1e-6);
        // Höhe und Breite passen zusammen.
        for d in [0.05, 0.2, 0.35, 0.5, 1.5] {
            assert!((c.radius_at(c.height(d)) - d).abs() < 1e-9, "{d}");
        }
        // Ein Fasenfräser bleibt spitz, ein Schaftfräser hat keinen Kegel.
        let lib = ToolLibrary::standard(4150.0);
        let of = |k| lib.tools.iter().find(|t| t.kind == k).unwrap().cone();
        assert_eq!((of(ToolKind::ChamferMill).unwrap().flat, of(ToolKind::FlatEndMill)), (0.0, None));
    }

    #[test]
    fn drill_point_length() {
        let lib = ToolLibrary::standard(4150.0);
        let d5 = lib.tools.iter().find(|t| t.kind == ToolKind::Drill && t.diameter == 5.0).unwrap();
        // 2.5 / tan(59°) = 1.502 – the extra depth in JAK's file (-12.502).
        assert!((d5.point_length() - 1.502).abs() < 0.001);
    }
}

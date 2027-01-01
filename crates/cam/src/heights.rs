//! Solid JAK 6c: Fusion's tab „Höhen“ – every height is „Von [Bezug] + Versatz“.
//!
//! Five heights, from the top down: Sicherheitshöhe (moves between operations), Rückzugshöhe
//! (moves between cuts), Vorschubhöhe (down to here in rapid, then at the plunge feed – Solid
//! JAK 13), Obere Höhe (top of the material the operation cuts), Endhöhe (the floor). Each one names what it is measured from and an offset (mm, up is positive).
//! They are kept as references, not as numbers, so they follow the stock when the setup
//! changes – as in Fusion.
//!
//! Defaults as in Fusion: Sicherheitshöhe = Rückzugshöhe + 10, Rückzugshöhe = Rohteiloberkante
//! + 5, Obere Höhe = Rohteiloberkante + 0, Endhöhe = Ausgewählte Kontur(en) + 0.
//! Vorschubhöhe = Obere Höhe + 5 (Fusion's help names no default; with the other defaults it is
//! the Rückzugshöhe, so nothing changes until the Obere Höhe or the offset is changed).

/// What a height is measured from (Fusion: „Von“).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum HeightFrom {
    /// „Rückzugshöhe“ (only for the Sicherheitshöhe).
    Retract,
    /// „Obere Höhe“ (only for the Endhöhe).
    Top,
    /// „Rohteiloberkante“.
    #[default]
    StockTop,
    /// „Rohteilunterkante“.
    StockBottom,
    /// „Modelloberkante“.
    ModelTop,
    /// „Modellunterkante“.
    ModelBottom,
    /// „Ausgewählte Kontur(en)“: the Z of the picked chains.
    Contour,
    /// „Ursprung“: work Z0 (the offset is the absolute Z).
    Origin,
}

impl HeightFrom {
    pub const ALL: [HeightFrom; 8] = [
        HeightFrom::Retract,
        HeightFrom::Top,
        HeightFrom::StockTop,
        HeightFrom::StockBottom,
        HeightFrom::ModelTop,
        HeightFrom::ModelBottom,
        HeightFrom::Contour,
        HeightFrom::Origin,
    ];

    pub fn label(self) -> &'static str {
        match self {
            HeightFrom::Retract => "Rückzugshöhe",
            HeightFrom::Top => "Obere Höhe",
            HeightFrom::StockTop => "Rohteiloberkante",
            HeightFrom::StockBottom => "Rohteilunterkante",
            HeightFrom::ModelTop => "Modelloberkante",
            HeightFrom::ModelBottom => "Modellunterkante",
            HeightFrom::Contour => "Ausgewählte Kontur(en)",
            HeightFrom::Origin => "Ursprung (WKS Z0)",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            HeightFrom::Retract => "retract",
            HeightFrom::Top => "top",
            HeightFrom::StockTop => "stock_top",
            HeightFrom::StockBottom => "stock_bottom",
            HeightFrom::ModelTop => "model_top",
            HeightFrom::ModelBottom => "model_bottom",
            HeightFrom::Contour => "contour",
            HeightFrom::Origin => "origin",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.key() == k)
    }

    /// The references each height may use (Fusion shows only these in its list).
    pub fn choices(which: Which) -> &'static [HeightFrom] {
        use HeightFrom::*;
        match which {
            Which::Clearance => &[Retract, StockTop, StockBottom, ModelTop, ModelBottom, Contour, Origin],
            Which::Retract | Which::Top => &[StockTop, StockBottom, ModelTop, ModelBottom, Contour, Origin],
            Which::Feed => &[Top, Retract, StockTop, StockBottom, ModelTop, ModelBottom, Contour, Origin],
            Which::Bottom => &[Top, StockTop, StockBottom, ModelTop, ModelBottom, Contour, Origin],
        }
    }
}

/// Which of the heights.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Clearance,
    Retract,
    /// 13: Fusion's „Vorschubhöhe“.
    Feed,
    Top,
    Bottom,
}

impl Which {
    pub const ALL: [Which; 5] = [Which::Clearance, Which::Retract, Which::Feed, Which::Top, Which::Bottom];

    pub fn label(self) -> &'static str {
        match self {
            Which::Clearance => "Sicherheitshöhe",
            Which::Retract => "Rückzugshöhe",
            Which::Feed => "Vorschubhöhe",
            Which::Top => "Obere Höhe",
            Which::Bottom => "Endhöhe",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Which::Clearance => "clearance",
            Which::Retract => "retract",
            Which::Feed => "feed",
            Which::Top => "top",
            Which::Bottom => "bottom",
        }
    }
}

/// One height: „Von [from] + Versatz [offset]“.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct HeightSpec {
    pub from: HeightFrom,
    pub offset: f64,
}

impl HeightSpec {
    pub const fn new(from: HeightFrom, offset: f64) -> Self {
        HeightSpec { from, offset }
    }

    /// The Vorschubhöhe of operations made before it existed: the Rückzugshöhe.
    pub const fn old_feed() -> Self {
        HeightSpec::new(HeightFrom::Retract, 0.0)
    }
}

/// The tab „Höhen“ of one operation.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Heights {
    pub clearance: HeightSpec,
    pub retract: HeightSpec,
    /// 13: Vorschubhöhe. Operations saved before 13 have none: they fed down from the
    /// Rückzugshöhe, and so they stay.
    #[cfg_attr(feature = "serde", serde(default = "HeightSpec::old_feed"))]
    pub feed: HeightSpec,
    pub top: HeightSpec,
    pub bottom: HeightSpec,
    /// Z of the picked chains (work coordinates), for „Ausgewählte Kontur(en)“.
    #[cfg_attr(feature = "serde", serde(default))]
    pub contour_z: Option<f64>,
}

impl Default for Heights {
    fn default() -> Self {
        Heights {
            clearance: HeightSpec::new(HeightFrom::Retract, 10.0),
            retract: HeightSpec::new(HeightFrom::StockTop, 5.0),
            feed: HeightSpec::new(HeightFrom::Top, 5.0),
            top: HeightSpec::new(HeightFrom::StockTop, 0.0),
            bottom: HeightSpec::new(HeightFrom::Contour, 0.0),
            contour_z: None,
        }
    }
}

impl Heights {
    pub fn get(&self, w: Which) -> HeightSpec {
        match w {
            Which::Clearance => self.clearance,
            Which::Retract => self.retract,
            Which::Feed => self.feed,
            Which::Top => self.top,
            Which::Bottom => self.bottom,
        }
    }

    pub fn get_mut(&mut self, w: Which) -> &mut HeightSpec {
        match w {
            Which::Clearance => &mut self.clearance,
            Which::Retract => &mut self.retract,
            Which::Feed => &mut self.feed,
            Which::Top => &mut self.top,
            Which::Bottom => &mut self.bottom,
        }
    }
}

/// What the references stand for (work Z, mm).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Levels {
    pub stock_top: f64,
    pub stock_bottom: f64,
    /// Model top and bottom; without a model the stock's.
    pub model_top: f64,
    pub model_bottom: f64,
}

/// The heights as numbers (work Z).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Resolved {
    pub clearance: f64,
    pub retract: f64,
    pub feed: f64,
    pub top: f64,
    pub bottom: f64,
}

impl Resolved {
    pub fn get(&self, w: Which) -> f64 {
        match w {
            Which::Clearance => self.clearance,
            Which::Retract => self.retract,
            Which::Feed => self.feed,
            Which::Top => self.top,
            Which::Bottom => self.bottom,
        }
    }
}

impl Heights {
    /// The heights as numbers. Errors say which height is wrong and how to fix it.
    pub fn resolve(&self, lv: &Levels) -> Result<Resolved, String> {
        let base = |w: Which, spec: HeightSpec, retract: Option<f64>, top: Option<f64>| -> Result<f64, String> {
            if !spec.offset.is_finite() || spec.offset.abs() > 10_000.0 {
                return Err(format!("{}: Versatz ist keine gültige Zahl", w.label()));
            }
            let b = match spec.from {
                HeightFrom::Retract => retract.ok_or_else(|| format!("{}: „Rückzugshöhe“ geht hier nicht", w.label()))?,
                HeightFrom::Top => top.ok_or_else(|| format!("{}: „Obere Höhe“ geht hier nicht", w.label()))?,
                HeightFrom::StockTop => lv.stock_top,
                HeightFrom::StockBottom => lv.stock_bottom,
                HeightFrom::ModelTop => lv.model_top,
                HeightFrom::ModelBottom => lv.model_bottom,
                HeightFrom::Contour => self.contour_z.ok_or_else(|| {
                    format!("{}: „Ausgewählte Kontur(en)“ – erst im Reiter Geometrie eine Kette am Modell anklicken", w.label())
                })?,
                HeightFrom::Origin => 0.0,
            };
            Ok(b + spec.offset)
        };
        let retract = base(Which::Retract, self.retract, None, None)?;
        let clearance = base(Which::Clearance, self.clearance, Some(retract), None)?;
        let top = base(Which::Top, self.top, None, None)?;
        let bottom = base(Which::Bottom, self.bottom, None, Some(top))?;
        let feed = base(Which::Feed, self.feed, Some(retract), Some(top))?;
        if clearance < retract - 1e-9 {
            return Err("Sicherheitshöhe liegt unter der Rückzugshöhe. Im Reiter Höhen den Versatz der Sicherheitshöhe größer machen.".into());
        }
        if retract <= top + 1e-9 {
            return Err("Rückzugshöhe muss über der Oberen Höhe liegen. Im Reiter Höhen den Versatz der Rückzugshöhe größer machen.".into());
        }
        if bottom >= top - 1e-9 {
            return Err("Endhöhe muss unter der Oberen Höhe liegen. Im Reiter Höhen den Versatz der Endhöhe kleiner (z. B. −1) machen.".into());
        }
        if feed > retract + 1e-9 {
            return Err("Vorschubhöhe liegt über der Rückzugshöhe. Im Reiter Höhen den Versatz der Vorschubhöhe kleiner machen (oder „Von Rückzugshöhe + 0“).".into());
        }
        if feed < top - 1e-9 {
            return Err("Vorschubhöhe liegt unter der Oberen Höhe – das Werkzeug käme im Eilgang ins Material. Im Reiter Höhen den Versatz der Vorschubhöhe größer machen (z. B. „Von Obere Höhe + 5“).".into());
        }
        Ok(Resolved { clearance, retract, feed, top, bottom })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LV: Levels = Levels { stock_top: 0.0, stock_bottom: -10.0, model_top: -1.0, model_bottom: -10.0 };

    #[test]
    fn fusions_defaults_resolve_from_the_stock_and_the_contour() {
        let h = Heights { contour_z: Some(-5.0), ..Heights::default() };
        let r = h.resolve(&LV).expect("valid");
        assert_eq!(r, Resolved { clearance: 15.0, retract: 5.0, feed: 5.0, top: 0.0, bottom: -5.0 });
    }

    #[test]
    fn the_end_height_can_follow_the_top_and_go_through() {
        let mut h = Heights::default();
        h.bottom = HeightSpec::new(HeightFrom::ModelBottom, -0.5);
        assert_eq!(h.resolve(&LV).expect("valid").bottom, -10.5);
        h.bottom = HeightSpec::new(HeightFrom::Top, -3.0);
        assert_eq!(h.resolve(&LV).expect("valid").bottom, -3.0);
    }

    #[test]
    fn the_feed_height_follows_the_top_and_stays_between_top_and_retract() {
        let mut h = Heights { contour_z: Some(-5.0), ..Heights::default() };
        // Tasche weiter unten: Obere Höhe an der Kontur, Vorschub 5 darüber – nicht von der Rückzugshöhe.
        h.top = HeightSpec::new(HeightFrom::Contour, 0.0);
        h.bottom = HeightSpec::new(HeightFrom::Top, -3.0);
        let r = h.resolve(&LV).expect("valid");
        assert_eq!((r.retract, r.feed, r.top, r.bottom), (5.0, 0.0, -5.0, -8.0));
        h.feed = HeightSpec::new(HeightFrom::Top, 12.0);
        assert!(h.resolve(&LV).unwrap_err().contains("über der Rückzugshöhe"));
        h.feed = HeightSpec::new(HeightFrom::Top, -1.0);
        assert!(h.resolve(&LV).unwrap_err().contains("unter der Oberen Höhe"));
        h.feed = HeightSpec::old_feed();
        assert_eq!(h.resolve(&LV).expect("valid").feed, 5.0);
    }

    #[test]
    fn wrong_heights_say_how_to_fix_them() {
        let h = Heights::default();
        assert!(h.resolve(&LV).unwrap_err().contains("Geometrie"));
        let mut h = Heights { contour_z: Some(-5.0), ..Heights::default() };
        h.retract.offset = -1.0;
        assert!(h.resolve(&LV).unwrap_err().contains("Rückzugshöhe"));
        h.retract.offset = 5.0;
        h.bottom = HeightSpec::new(HeightFrom::StockTop, 1.0);
        assert!(h.resolve(&LV).unwrap_err().contains("Endhöhe"));
        h.bottom = HeightSpec::new(HeightFrom::Retract, 0.0);
        assert!(h.resolve(&LV).is_err());
    }
}

//! Solid JAK 17, Teil 4: Fusions „Muster“ – Bearbeitungen wiederholen: linear (Raster in X und
//! Y, z. B. mehrere Teile im Schraubstock), kreisförmig (um eine Mitte) oder gespiegelt (an einer
//! Linie parallel zu X oder Y). Die Originale bleiben, wo sie sind; das Muster setzt die Kopien
//! dahinter in den G-Code.

use crate::toolpath::{Move, P3, Toolpath};

/// Wie wiederholt wird.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PatternKind {
    /// Raster: `count_x` × `count_y` Stück (mit dem Original), Abstand `dx`, `dy` (mm, auch
    /// negativ: in die andere Richtung).
    Linear { dx: f64, dy: f64, count_x: u32, count_y: u32 },
    /// Um `center` (Werkstück X/Y): `count` Stück (mit dem Original) über `angle` Grad
    /// (360: gleichmäßig rundum).
    Circular { center: [f64; 2], count: u32, angle: f64 },
    /// Gespiegelt an der Linie X = `at` (`across_x`: links ↔ rechts) bzw. Y = `at`.
    Mirror { across_x: bool, at: f64 },
}

/// Reihenfolge der Kopien (Fusion „Reihenfolge der Bearbeitung“).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PatternOrder {
    /// Kopie für Kopie: alle Bearbeitungen an Kopie 2, dann alle an Kopie 3 …
    #[default]
    ByInstance,
    /// Bearbeitung für Bearbeitung: die erste an allen Kopien, dann die zweite …
    ByOperation,
    /// Nach Werkzeug: so wenige Werkzeugwechsel wie möglich (Reihenfolge der Werkzeuge wie in
    /// den Bearbeitungen).
    ByTool,
}

impl PatternOrder {
    pub const ALL: [PatternOrder; 3] = [PatternOrder::ByInstance, PatternOrder::ByOperation, PatternOrder::ByTool];

    pub fn label(self) -> &'static str {
        match self {
            PatternOrder::ByInstance => "Nach Kopie",
            PatternOrder::ByOperation => "Nach Bearbeitung",
            PatternOrder::ByTool => "Nach Werkzeug",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            PatternOrder::ByInstance => "instance",
            PatternOrder::ByOperation => "operation",
            PatternOrder::ByTool => "tool",
        }
    }

    pub fn from_key(k: &str) -> Option<PatternOrder> {
        PatternOrder::ALL.into_iter().find(|o| o.key() == k)
    }
}

/// Ein Muster: welche Bearbeitungen (Namen im selben Setup, vor dem Muster), wie, in welcher
/// Reihenfolge.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PatternParams {
    pub ops: Vec<String>,
    pub kind: PatternKind,
    #[cfg_attr(feature = "serde", serde(default))]
    pub order: PatternOrder,
}

/// Höchstens so viele Kopien in einem Muster.
pub const MAX_COPIES: u32 = 200;

/// One copy's placement: XY → XY (Z stays), and whether arcs turn the other way (mirror).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// Row-major 2×3: x' = a x + b y + c, y' = d x + e y + f.
    pub m: [f64; 6],
    pub mirrored: bool,
}

impl Place {
    pub fn apply(&self, x: f64, y: f64) -> [f64; 2] {
        let m = &self.m;
        [m[0] * x + m[1] * y + m[2], m[3] * x + m[4] * y + m[5]]
    }

    fn p3(&self, p: P3) -> P3 {
        let q = self.apply(p[0], p[1]);
        [q[0], q[1], p[2]]
    }
}

impl PatternParams {
    pub fn check(&self) -> Result<(), String> {
        if self.ops.is_empty() {
            return Err("Muster: keine Bearbeitung ausgewählt".into());
        }
        let n = self.copies();
        if n < 1 {
            return Err("Muster: mindestens 2 Stück (mit dem Original)".into());
        }
        if n > MAX_COPIES {
            return Err(format!("Muster: höchstens {} Kopien", MAX_COPIES));
        }
        match self.kind {
            PatternKind::Linear { dx, dy, count_x, count_y } => {
                if !(dx.is_finite() && dy.is_finite()) {
                    return Err("Muster: Abstand ist keine Zahl".into());
                }
                if count_x > 1 && dx.abs() < 1e-6 || count_y > 1 && dy.abs() < 1e-6 {
                    return Err("Muster: Abstand 0 – alle Kopien lägen aufeinander".into());
                }
            }
            PatternKind::Circular { center, angle, .. } => {
                if !(center[0].is_finite() && center[1].is_finite() && angle.is_finite() && angle.abs() > 1e-6 && angle.abs() <= 360.0) {
                    return Err("Muster: Winkel mehr als 0 und höchstens 360 Grad".into());
                }
            }
            PatternKind::Mirror { at, .. } => {
                if !at.is_finite() {
                    return Err("Muster: Spiegellinie ist keine Zahl".into());
                }
            }
        }
        Ok(())
    }

    /// Kopien ohne das Original.
    pub fn copies(&self) -> u32 {
        match self.kind {
            PatternKind::Linear { count_x, count_y, .. } => (count_x.max(1) * count_y.max(1)).saturating_sub(1),
            PatternKind::Circular { count, .. } => count.saturating_sub(1),
            PatternKind::Mirror { .. } => 1,
        }
    }

    /// Where each copy goes (without the original), in order: X first, then Y.
    pub fn places(&self) -> Vec<Place> {
        match self.kind {
            PatternKind::Linear { dx, dy, count_x, count_y } => {
                let mut out = Vec::new();
                for j in 0..count_y.max(1) {
                    for i in 0..count_x.max(1) {
                        if i == 0 && j == 0 {
                            continue;
                        }
                        out.push(Place { m: [1.0, 0.0, dx * f64::from(i), 0.0, 1.0, dy * f64::from(j)], mirrored: false });
                    }
                }
                out
            }
            PatternKind::Circular { center, count, angle } => {
                // 360°: gleichmäßig verteilt (die letzte fiele aufs Original); sonst bis zum Winkel.
                let n = count.max(1);
                let step = if (angle.abs() - 360.0).abs() < 1e-9 { angle / f64::from(n) } else if n > 1 { angle / f64::from(n - 1) } else { 0.0 };
                (1..n)
                    .map(|k| {
                        let a = (step * f64::from(k)).to_radians();
                        let (s, c) = a.sin_cos();
                        // Turn about the centre: p' = C + R (p − C).
                        let (cx, cy) = (center[0], center[1]);
                        Place { m: [c, -s, cx - c * cx + s * cy, s, c, cy - s * cx - c * cy], mirrored: false }
                    })
                    .collect()
            }
            PatternKind::Mirror { across_x, at } => {
                let m = if across_x { [-1.0, 0.0, 2.0 * at, 0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0, 0.0, -1.0, 2.0 * at] };
                vec![Place { m, mirrored: true }]
            }
        }
    }
}

/// A toolpath moved to `place`. A mirrored copy runs its arcs the other way round (and so climb
/// milling becomes conventional – as in Fusion).
pub fn place_toolpath(tp: &Toolpath, place: &Place) -> Toolpath {
    let moves = tp
        .moves
        .iter()
        .map(|m| match *m {
            Move::Rapid(p) => Move::Rapid(place.p3(p)),
            Move::Linear { to, feed } => Move::Linear { to: place.p3(to), feed },
            Move::Arc { to, center, clockwise, feed } => Move::Arc { to: place.p3(to), center: place.apply(center[0], center[1]), clockwise: clockwise != place.mirrored, feed },
            Move::Drill { x, y, retract, top, bottom, peck, chip_back, cycle, feed } => {
                let q = place.apply(x, y);
                Move::Drill { x: q[0], y: q[1], retract, top, bottom, peck, chip_back, cycle, feed }
            }
        })
        .collect();
    Toolpath { moves }
}

/// The XY box a toolpath's moves reach (tool centre), if any.
pub fn xy_box(tp: &Toolpath) -> Option<([f64; 2], [f64; 2])> {
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for m in &tp.moves {
        let p = match *m {
            Move::Rapid(p) | Move::Linear { to: p, .. } | Move::Arc { to: p, .. } => [p[0], p[1]],
            Move::Drill { x, y, .. } => [x, y],
        };
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    lo[0].is_finite().then_some((lo, hi))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f64; 2], b: [f64; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9
    }

    #[test]
    fn linear_circular_and_mirror_places() {
        let lin = PatternParams { ops: vec!["a".into()], kind: PatternKind::Linear { dx: 50.0, dy: -30.0, count_x: 3, count_y: 2 }, order: PatternOrder::ByInstance };
        assert_eq!(lin.copies(), 5);
        let p = lin.places();
        assert_eq!(p.len(), 5);
        assert!(close(p[0].apply(1.0, 2.0), [51.0, 2.0]) && close(p[1].apply(1.0, 2.0), [101.0, 2.0]) && close(p[2].apply(1.0, 2.0), [1.0, -28.0]));
        let cir = PatternParams { ops: vec!["a".into()], kind: PatternKind::Circular { center: [10.0, 10.0], count: 4, angle: 360.0 }, order: PatternOrder::ByInstance };
        let p = cir.places();
        assert_eq!(p.len(), 3);
        assert!(close(p[0].apply(20.0, 10.0), [10.0, 20.0]), "{:?}", p[0].apply(20.0, 10.0));
        assert!(close(p[1].apply(20.0, 10.0), [0.0, 10.0]));
        // 90° mit 3 Stück: 0°, 45°, 90°.
        let quarter = PatternParams { kind: PatternKind::Circular { center: [0.0, 0.0], count: 3, angle: 90.0 }, ..cir.clone() };
        assert!(close(quarter.places()[0].apply(1.0, 0.0), [0.5f64.sqrt(), 0.5f64.sqrt()]) && close(quarter.places()[1].apply(1.0, 0.0), [0.0, 1.0]));
        let mir = PatternParams { ops: vec!["a".into()], kind: PatternKind::Mirror { across_x: true, at: 40.0 }, order: PatternOrder::ByInstance };
        let p = mir.places();
        assert!(p[0].mirrored && close(p[0].apply(30.0, 5.0), [50.0, 5.0]));
        assert!(mir.check().is_ok() && lin.check().is_ok());
        let zero = PatternParams { kind: PatternKind::Linear { dx: 0.0, dy: 0.0, count_x: 2, count_y: 1 }, ..lin.clone() };
        assert!(zero.check().is_err());
        let many = PatternParams { kind: PatternKind::Linear { dx: 1.0, dy: 1.0, count_x: 100, count_y: 100 }, ..lin };
        assert!(many.check().is_err());
    }

    /// Gespiegelt laufen Bögen andersherum, Mitte und Ende gespiegelt; Z bleibt.
    #[test]
    fn a_mirrored_arc_turns_the_other_way() {
        let tp = Toolpath { moves: vec![Move::Rapid([0.0, 0.0, 5.0]), Move::Arc { to: [10.0, 0.0, -1.0], center: [5.0, 0.0], clockwise: true, feed: 100.0 }] };
        let p = Place { m: [-1.0, 0.0, 0.0, 0.0, 1.0, 0.0], mirrored: true };
        let out = place_toolpath(&tp, &p);
        assert_eq!(out.moves[1], Move::Arc { to: [-10.0, 0.0, -1.0], center: [-5.0, 0.0], clockwise: false, feed: 100.0 });
        assert_eq!(xy_box(&out), Some(([-10.0, 0.0], [0.0, 0.0])));
    }
}

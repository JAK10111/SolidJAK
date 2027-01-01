//! Solid JAK 17, Teil 2: Fusions Reiter „Verbindung“ – Rückzugsart, Werkzeug unten halten,
//! Ein-/Ausfahren und Rampe.
//!
//! Besser als Fusion: Solid JAK rechnet beim Verbinden mit dem **Restmaterial** ([`Rest`]) –
//! dem Rohteil, wie es nach den Bearbeitungen davor und nach den Bahnen dieser Bearbeitung bis
//! hierher aussieht (Höhenkarte wie in der Simulation). So
//!
//! - geht „Minimaler Rückzug“ nur so hoch, wie das Material unter der Verbindung wirklich steht
//!   (+ Sicherheitsabstand),
//! - bleibt das Werkzeug bei „Werkzeug unten halten“ nur unten, wenn der gerade Weg durch
//!   schon geräumten Bereich führt,
//! - kommt ein Einfahrbogen nur dort, wo das Werkzeug am Bogenanfang im Freien nach unten
//!   fährt. Sonst fährt es wie bisher mit der Rampe entlang der Bahn ein – nie senkrecht ins
//!   Volle. (Fusion taucht am Bogenanfang ein, auch wenn dort noch Rohteil ist.)

use crate::geom2d::{self, P2, Path2, Polyline, Seg};
use crate::program::Stock;
use crate::stocksim::{SimCutter, ZMap};
use crate::toolpath::{Move, P3, Toolpath};

/// Fusions „Rückzugsart“.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Retract {
    /// „Voller Rückzug“: zwischen den Bahnen ganz hoch auf die Rückzugshöhe (wie vor 17).
    #[default]
    Full,
    /// „Minimaler Rückzug“: nur so hoch, dass das Werkzeug über dem Material unter dem Weg
    /// bleibt, plus Sicherheitsabstand.
    Minimum,
    /// „Kürzester Weg“: nur so weit hoch wie nötig und dann schräg gerade hinüber – nur wo der
    /// schräge Weg den Sicherheitsabstand zum Material hält, sonst wie „Minimaler Rückzug“.
    Shortest,
}

impl Retract {
    pub const ALL: [Retract; 3] = [Retract::Full, Retract::Minimum, Retract::Shortest];

    pub fn label(self) -> &'static str {
        match self {
            Retract::Full => "Voller Rückzug",
            Retract::Minimum => "Minimaler Rückzug",
            Retract::Shortest => "Kürzester Weg",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Retract::Full => "full",
            Retract::Minimum => "minimum",
            Retract::Shortest => "shortest",
        }
    }

    pub fn from_key(k: &str) -> Option<Retract> {
        Retract::ALL.into_iter().find(|r| r.key() == k)
    }
}

/// Fusions „Einfahren“ bzw. „Ausfahren“.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Lead {
    pub on: bool,
    /// „Horizontaler Einfahrradius“, mm.
    pub radius: f64,
    /// „Einfahrwinkel“ (Bogenwinkel), Grad: 0 … 180.
    pub sweep: f64,
    /// „Linearer Einfahrabstand“, mm.
    pub linear: f64,
    /// „Senkrecht“: die Gerade senkrecht zum Bogen statt tangential.
    pub perpendicular: bool,
    /// „Vertikaler Einfahrradius“, mm (0: keiner).
    pub vertical: f64,
}

impl Lead {
    pub fn off() -> Lead {
        Lead { on: false, radius: 0.0, sweep: 90.0, linear: 0.0, perpendicular: false, vertical: 0.0 }
    }

    /// Ein Viertelkreis mit `radius`.
    pub fn arc(radius: f64) -> Lead {
        Lead { on: true, radius, sweep: 90.0, linear: 0.0, perpendicular: false, vertical: 0.0 }
    }

    fn check(&self, what: &str) -> Result<(), String> {
        let ok = |v: f64, lo: f64, hi: f64| v.is_finite() && v >= lo && v <= hi;
        if !ok(self.radius, 0.0, 100.0) {
            return Err(format!("{what}: Horizontaler Radius 0 bis 100 mm"));
        }
        if !ok(self.sweep, 0.0, 180.0) {
            return Err(format!("{what}: Bogenwinkel 0 bis 180°"));
        }
        if !ok(self.linear, 0.0, 100.0) {
            return Err(format!("{what}: Linearer Abstand 0 bis 100 mm"));
        }
        if !ok(self.vertical, 0.0, 50.0) {
            return Err(format!("{what}: Vertikaler Radius 0 bis 50 mm"));
        }
        if self.on && self.radius < 1e-6 && self.linear < 1e-6 && self.vertical < 1e-6 {
            return Err(format!("{what}: eingeschaltet, aber Radius und Abstände sind 0"));
        }
        Ok(())
    }
}

/// Fusions „Rampentyp“ (wo die Strategie ihn wählen lässt).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum RampKind {
    /// Entlang der Bahn schräg nach unten (2D-Kontur), bei der Tasche wie bisher (Helix auf
    /// dem innersten Ring bzw. Zickzack entlang einer Zeile).
    Profile,
    /// Senkrecht eintauchen (Fusion „Eintauchen“) – nur mit über Mitte schneidendem Fräser.
    Plunge,
}

impl RampKind {
    pub const ALL: [RampKind; 2] = [RampKind::Profile, RampKind::Plunge];

    pub fn key(self) -> &'static str {
        match self {
            RampKind::Profile => "profile",
            RampKind::Plunge => "plunge",
        }
    }

    pub fn from_key(k: &str) -> Option<RampKind> {
        RampKind::ALL.into_iter().find(|r| r.key() == k)
    }
}

#[cfg_attr(not(feature = "serde"), allow(dead_code))]
fn yes() -> bool {
    true
}

/// Fusions Reiter „Verbindung“ einer Bearbeitung.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Linking {
    pub retract: Retract,
    /// „Eilgangrückzug zulassen“: aus – hoch mit Vorschub statt im Eilgang.
    #[cfg_attr(feature = "serde", serde(default = "yes"))]
    pub rapid_retract: bool,
    /// „Sicherheitsabstand“ über dem Material bei „Minimaler Rückzug“/„Kürzester Weg“, mm.
    pub safe_distance: f64,
    /// „Werkzeug unten halten“.
    pub keep_down: bool,
    /// „Maximaler Abstand“ fürs Untenbleiben, mm.
    pub stay_down: f64,
    pub lead_in: Lead,
    /// „Wie Einfahren“: das Ausfahren wie das Einfahren.
    pub same_out: bool,
    pub lead_out: Lead,
    /// `None`: die Rampe der Strategie.
    #[cfg_attr(feature = "serde", serde(default))]
    pub ramp: Option<RampKind>,
    /// „Rampen-Sicherheitshöhe“: die erste Rampe beginnt so weit über der Oberen Höhe, mm.
    #[cfg_attr(feature = "serde", serde(default))]
    pub ramp_clearance: f64,
    /// 17 Teil 4: Fusion „Vorbohrpositionen“ (Werkstück X/Y): Adaptives Schruppen taucht dort
    /// senkrecht in ein vorgebohrtes Loch statt mit der Helix. Leer: Helix wie bisher.
    #[cfg_attr(feature = "serde", serde(default))]
    pub predrill: Vec<[f64; 2]>,
}

impl Linking {
    /// Die Vorgabe in Solid JAK (an Fusion angelehnt, Werte selbst gewählt): Minimaler Rückzug
    /// mit 2 mm Abstand, Werkzeug unten halten bis 4 × Ø, Ein- und Ausfahrbogen mit dem halben
    /// Werkzeugdurchmesser (so liegt der Bogenanfang eine Werkzeugbreite neben der Wand).
    pub fn standard(tool_diameter: f64) -> Linking {
        let d = if tool_diameter.is_finite() && tool_diameter > 0.0 { tool_diameter } else { 6.0 };
        Linking {
            retract: Retract::Minimum,
            rapid_retract: true,
            safe_distance: 2.0,
            keep_down: true,
            stay_down: (4.0 * d).max(10.0),
            lead_in: Lead::arc(d / 2.0),
            same_out: true,
            lead_out: Lead::arc(d / 2.0),
            ramp: None,
            ramp_clearance: 0.0,
            predrill: Vec::new(),
        }
    }

    /// Das Ausfahren, wie es gilt („Wie Einfahren“).
    pub fn out(&self) -> &Lead {
        if self.same_out { &self.lead_in } else { &self.lead_out }
    }

    pub fn check(&self) -> Result<(), String> {
        if !(self.safe_distance.is_finite() && (0.0..=50.0).contains(&self.safe_distance)) {
            return Err("Sicherheitsabstand 0 bis 50 mm".into());
        }
        if !(self.stay_down.is_finite() && (0.0..=10_000.0).contains(&self.stay_down)) {
            return Err("Maximaler Abstand (Werkzeug unten halten) 0 bis 10000 mm".into());
        }
        if !(self.ramp_clearance.is_finite() && (0.0..=50.0).contains(&self.ramp_clearance)) {
            return Err("Rampen-Sicherheitshöhe 0 bis 50 mm".into());
        }
        self.lead_in.check("Einfahren")?;
        if !self.same_out {
            self.lead_out.check("Ausfahren")?;
        }
        Ok(())
    }
}

/// Points along an XY arc (helix if Z changes) from `from` to `to`, without `from`, at most 5°
/// or `step` mm apart.
pub fn arc_points(from: P3, to: P3, center: [f64; 2], cw: bool, step: f64) -> Vec<P3> {
    let r = (from[0] - center[0]).hypot(from[1] - center[1]);
    let sw = geom2d::sweep([from[0], from[1]], [to[0], to[1]], center, cw);
    let n = ((sw / 5f64.to_radians()).max(r * sw / step.max(0.01))).ceil().clamp(1.0, 10_000.0) as usize;
    let a0 = (from[1] - center[1]).atan2(from[0] - center[0]);
    (1..=n)
        .map(|k| {
            let f = k as f64 / n as f64;
            if k == n {
                return to;
            }
            let a = if cw { a0 - sw * f } else { a0 + sw * f };
            [center[0] + r * a.cos(), center[1] + r * a.sin(), from[2] + (to[2] - from[2]) * f]
        })
        .collect()
}

fn seg_dist2(p: P2, a: P2, b: P2) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 < 1e-18 { 0.0 } else { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) };
    let (ex, ey) = (p[0] - a[0] - t * dx, p[1] - a[1] - t * dy);
    ex * ex + ey * ey
}

/// The in-process stock („Restmaterial“) as a height map: the setup's stock box, lowered by
/// every toolpath cut into it. Off the map (beside the stock box) is air.
#[derive(Clone, Debug)]
pub struct Rest {
    map: ZMap,
    /// The Spannmittel (work coordinates): solid up to their top, links keep off them too.
    fixture: Vec<crate::fixture::Aabb>,
}

impl Rest {
    pub fn new(stock: &Stock) -> Rest {
        Rest { map: ZMap::new(stock, 0.25, 2_000_000, None), fixture: Vec::new() }
    }

    /// 30: mit feinem Raster, für „Nur Restmaterial“.
    pub fn fine(stock: &Stock) -> Rest {
        Rest { map: ZMap::new(stock, crate::rest_only::CELL, crate::rest_only::MAX_CELLS, None), fixture: Vec::new() }
    }

    /// 27: the stock as `map` holds it.
    pub fn of_map(map: ZMap) -> Rest {
        Rest { map, fixture: Vec::new() }
    }

    /// With the setup's Spannmittel (vises) as solid boxes.
    pub fn with_fixture(mut self, boxes: Vec<crate::fixture::Aabb>) -> Rest {
        self.fixture = boxes;
        self
    }

    /// Distance (XY) from the segment `a`–`b` to the box `f`.
    fn box_dist(f: &crate::fixture::Aabb, a: P2, b: P2) -> f64 {
        let n = (((b[0] - a[0]).hypot(b[1] - a[1])) / 0.5).ceil().clamp(1.0, 10_000.0) as usize;
        (0..=n)
            .map(|k| {
                let t = k as f64 / n as f64;
                let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                let dx = (f.min[0] - p[0]).max(p[0] - f.max[0]).max(0.0);
                let dy = (f.min[1] - p[1]).max(p[1] - f.max[1]).max(0.0);
                dx.hypot(dy)
            })
            .fold(f64::INFINITY, f64::min)
    }

    /// Spacing of the samples, mm.
    pub fn cell(&self) -> f64 {
        self.map.g
    }

    fn range(o: f64, g: f64, n: usize, lo: f64, hi: f64) -> Option<(usize, usize)> {
        let a = ((lo - o) / g).ceil();
        let b = ((hi - o) / g).floor();
        if b < 0.0 || a > (n - 1) as f64 || a > b {
            return None;
        }
        Some((a.max(0.0) as usize, (b as usize).min(n - 1)))
    }

    /// 21 (R7): Rest aus einem schon vorhandenen Rohteil dieses Setups (z. B. aus dem Setup davor
    /// übernommen), in der Auflösung des Restmaterials.
    pub fn from_stock_map(start: &ZMap, stock: &Stock) -> Rest {
        Rest { map: ZMap::carried(start, |p| p, stock, 0.4, 1_500_000, None), fixture: Vec::new() }
    }

    /// 21 (R7): Material an der Stelle: (Unterkante, Oberkante); `None` neben dem Rohteil oder
    /// wo nichts mehr ist.
    pub fn column_at(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        let m = &self.map;
        let i = ((x - m.x0) / m.g).round();
        let j = ((y - m.y0) / m.g).round();
        if i < 0.0 || j < 0.0 || i > (m.nx - 1) as f64 || j > (m.ny - 1) as f64 {
            return None;
        }
        let (i, j) = (i as usize, j as usize);
        let (lo, hi) = (m.base_floor(i, j) as f64, m.at(i, j) as f64);
        (hi > lo + 1e-4).then_some((lo, hi))
    }

    /// Material height at the sample nearest to `(x, y)`; `None` beside the stock.
    pub fn height_at(&self, x: f64, y: f64) -> Option<f64> {
        let m = &self.map;
        let i = ((x - m.x0) / m.g).round();
        let j = ((y - m.y0) / m.g).round();
        if i < 0.0 || j < 0.0 || i > (m.nx - 1) as f64 || j > (m.ny - 1) as f64 {
            return None;
        }
        Some(m.at(i as usize, j as usize) as f64)
    }

    /// Calls `f(x, y, height)` for every sample within `r` of the segment `a`–`b`; stops when
    /// `f` returns false. Returns whether it ran through.
    fn each(&self, a: P2, b: P2, r: f64, mut f: impl FnMut(f64, f64, f64) -> bool) -> bool {
        let m = &self.map;
        let Some((i0, i1)) = Self::range(m.x0, m.g, m.nx, a[0].min(b[0]) - r, a[0].max(b[0]) + r) else { return true };
        let Some((j0, j1)) = Self::range(m.y0, m.g, m.ny, a[1].min(b[1]) - r, a[1].max(b[1]) + r) else { return true };
        let r2 = r * r;
        for j in j0..=j1 {
            let y = m.y0 + j as f64 * m.g;
            for i in i0..=i1 {
                let x = m.x0 + i as f64 * m.g;
                if seg_dist2([x, y], a, b) <= r2 && !f(x, y, m.at(i, j) as f64) {
                    return false;
                }
            }
        }
        true
    }

    /// 22: wie [`Self::each`], mit der Unterkante der Säule (leer: Oberkante = Unterkante).
    fn each_col(&self, a: P2, b: P2, r: f64, mut f: impl FnMut(f64, f64, f64, f64) -> bool) -> bool {
        let m = &self.map;
        let Some((i0, i1)) = Self::range(m.x0, m.g, m.nx, a[0].min(b[0]) - r, a[0].max(b[0]) + r) else { return true };
        let Some((j0, j1)) = Self::range(m.y0, m.g, m.ny, a[1].min(b[1]) - r, a[1].max(b[1]) + r) else { return true };
        let r2 = r * r;
        for j in j0..=j1 {
            let y = m.y0 + j as f64 * m.g;
            for i in i0..=i1 {
                let x = m.x0 + i as f64 * m.g;
                if seg_dist2([x, y], a, b) <= r2 && !f(x, y, m.at(i, j) as f64, m.base_floor(i, j) as f64) {
                    return false;
                }
            }
        }
        true
    }

    /// Highest material within `r` of the segment `a`–`b` (XY); −∞ where there is none.
    pub fn highest(&self, a: P2, b: P2, r: f64) -> f64 {
        let mut h = f64::NEG_INFINITY;
        self.each(a, b, r, |_, _, z| {
            h = h.max(z);
            true
        });
        for f in &self.fixture {
            if Self::box_dist(f, a, b) <= r {
                h = h.max(f.max[2]);
            }
        }
        h
    }

    /// Whether a tool of radius `r` moving straight from `a` to `b` stays at least `clear` mm
    /// above the material (negative `clear`: may touch it that much). The tool is taken as flat
    /// at the bottom – for a ball or bull nose that is on the safe side.
    pub fn free(&self, a: P3, b: P3, r: f64, clear: f64) -> bool {
        // Spannmittel: the whole move above their top (on the safe side).
        let low = a[2].min(b[2]);
        if self.fixture.iter().any(|f| f.max[2] + clear > low + 1e-9 && Self::box_dist(f, [a[0], a[1]], [b[0], b[1]]) <= r) {
            return false;
        }
        self.material_free(a, b, r, clear)
    }

    /// 22: wie [`Self::free`], nur das Material (ohne Spannmittel).
    pub fn material_free(&self, a: P3, b: P3, r: f64, clear: f64) -> bool {
        let (dx, dy, dz) = (b[0] - a[0], b[1] - a[1], b[2] - a[2]);
        let l2 = dx * dx + dy * dy;
        let r2 = r * r;
        self.each_col([a[0], a[1]], [b[0], b[1]], r, |x, y, h, floor| {
            // Leere Säule (alles weg bis zur Unterkante): nichts im Weg.
            if h <= floor + 1e-4 {
                return true;
            }
            let (px, py) = (x - a[0], y - a[1]);
            // The part of the move where the sample is under the tool, and the lowest Z there.
            let (t0, t1) = if l2 < 1e-18 {
                (0.0, 1.0)
            } else {
                let s = px * dx + py * dy;
                let disc = s * s - l2 * (px * px + py * py - r2);
                if disc < 0.0 {
                    return true;
                }
                let sq = disc.sqrt();
                (((s - sq) / l2).max(0.0), ((s + sq) / l2).min(1.0))
            };
            let low = (a[2] + t0 * dz).min(a[2] + t1 * dz);
            h + clear <= low + 1e-9
        })
    }

    /// The tool moving straight from `a` to `b` takes the material under it off.
    pub fn cut(&mut self, c: &SimCutter, a: P3, b: P3) {
        self.map.sweep(c, a, b, 0);
    }

    /// 29: [`Self::cut`], and what it took off.
    pub fn take(&mut self, c: &SimCutter, a: P3, b: P3) -> crate::stocksim::Swept {
        self.map.sweep(c, a, b, 0)
    }

    /// One move from `from`; returns where the tool ends.
    pub fn cut_move(&mut self, c: &SimCutter, from: P3, m: &Move) -> P3 {
        match *m {
            Move::Rapid(p) | Move::Linear { to: p, .. } => {
                self.cut(c, from, p);
                p
            }
            Move::Arc { to, center, clockwise, .. } => {
                let mut at = from;
                for q in arc_points(from, to, center, clockwise, (self.map.g * 2.0).max(0.2)) {
                    self.cut(c, at, q);
                    at = q;
                }
                to
            }
            Move::Drill { .. } => {
                let mut at = from;
                for e in (Toolpath { moves: vec![m.clone()] }).expanded().moves {
                    at = self.cut_move(c, at, &e);
                }
                at
            }
        }
    }

    /// A whole toolpath (it starts where its first move goes).
    pub fn cut_path(&mut self, c: &SimCutter, tp: &Toolpath) {
        let mut at: Option<P3> = None;
        for m in &tp.moves {
            at = Some(match at {
                Some(a) => self.cut_move(c, a, m),
                None => match *m {
                    Move::Rapid(p) | Move::Linear { to: p, .. } | Move::Arc { to: p, .. } => p,
                    Move::Drill { x, y, retract, .. } => self.cut_move(c, [x, y, retract], m),
                },
            });
        }
    }
}

fn end_of(m: &Move) -> P3 {
    match *m {
        Move::Rapid(p) | Move::Linear { to: p, .. } | Move::Arc { to: p, .. } => p,
        Move::Drill { x, y, retract, .. } => [x, y, retract],
    }
}

fn is_cut(m: &Move) -> bool {
    matches!(m, Move::Linear { .. } | Move::Arc { .. })
}

/// What [`relink`] did, for the hints.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Relinked {
    /// Links where the tool stayed down.
    pub stayed_down: usize,
    /// Links made lower than the Rückzugshöhe.
    pub lowered: usize,
    /// … of them straight across („Kürzester Weg“).
    pub straight: usize,
}

/// 17: the links of one operation as its „Verbindung“ says. A link is every run of rapids
/// between two cuts (the first approach and the last retract stay as they are). `rest` must be
/// the stock before the operation; it is cut along as the operation goes, so every link sees
/// what the operation took off before it. Returns the new toolpath.
pub fn relink(tp: &Toolpath, l: &Linking, rest: &mut Rest, c: &SimCutter, feed: f64) -> (Toolpath, Relinked) {
    let mv = &tp.moves;
    let mut out = Toolpath::default();
    let mut done = Relinked::default();
    let mut at: Option<P3> = None;
    let mut last_cut = false;
    let r = c.radius;
    let pad = r + rest.cell();
    let mut i = 0;
    // Pushes a move, cutting the stock along.
    let push = |out: &mut Toolpath, rest: &mut Rest, at: &mut Option<P3>, m: Move| {
        if let Some(a) = *at {
            *at = Some(rest.cut_move(c, a, &m));
        } else {
            *at = Some(end_of(&m));
        }
        out.moves.push(m);
    };
    while i < mv.len() {
        if !matches!(mv[i], Move::Rapid(_)) {
            last_cut = is_cut(&mv[i]);
            push(&mut out, rest, &mut at, mv[i].clone());
            i += 1;
            continue;
        }
        let mut k = i;
        while k < mv.len() && matches!(mv[k], Move::Rapid(_)) {
            k += 1;
        }
        let targets: Vec<P3> = mv[i..k].iter().map(end_of).collect();
        let next = mv.get(k);
        let up = |p: P3| if l.rapid_retract { Move::Rapid(p) } else { Move::Linear { to: p, feed } };
        if let (true, Some(a), Some(n)) = (last_cut, at, next.filter(|n| is_cut(n))) {
            let b = targets[targets.len() - 1];
            let h = targets.iter().map(|p| p[2]).fold(a[2], f64::max);
            // The plunge after the link (straight down from where the rapids end).
            let plunge = match *n {
                Move::Linear { to, .. } if (to[0] - b[0]).hypot(to[1] - b[1]) < 1e-6 && to[2] < b[2] - 1e-9 => Some(to),
                _ => None,
            };
            let target = plunge.unwrap_or(b);
            // Werkzeug unten halten: straight through what is already cleared.
            if l.keep_down
                && target[2] < h - 1e-6
                && (a[0] - target[0]).hypot(a[1] - target[1]) <= l.stay_down + 1e-9
                && rest.free(a, target, r - 1e-6, -0.02)
            {
                push(&mut out, rest, &mut at, Move::Linear { to: target, feed });
                done.stayed_down += 1;
                i = k + usize::from(plunge.is_some());
                last_cut = true;
                continue;
            }
            if l.retract != Retract::Full {
                let zl = (rest.highest([a[0], a[1]], [b[0], b[1]], pad) + l.safe_distance).max(a[2]);
                if zl < h - 1e-6 {
                    let mut straight = false;
                    if l.retract == Retract::Shortest {
                        let za = (rest.highest([a[0], a[1]], [a[0], a[1]], pad) + l.safe_distance).max(a[2]);
                        let zb = (rest.highest([b[0], b[1]], [b[0], b[1]], pad) + l.safe_distance).min(zl).max(b[2].min(zl));
                        let (a2, b2) = ([a[0], a[1], za], [b[0], b[1], zb]);
                        if rest.free(a2, b2, pad, l.safe_distance - 1e-6) {
                            if za > a[2] + 1e-9 {
                                push(&mut out, rest, &mut at, up(a2));
                            }
                            push(&mut out, rest, &mut at, Move::Rapid(b2));
                            if b[2] < zb - 1e-9 {
                                push(&mut out, rest, &mut at, Move::Rapid(b));
                            }
                            straight = true;
                        }
                    }
                    if !straight {
                        if zl > a[2] + 1e-9 {
                            push(&mut out, rest, &mut at, up([a[0], a[1], zl]));
                        }
                        push(&mut out, rest, &mut at, Move::Rapid([b[0], b[1], zl]));
                        if b[2] < zl - 1e-9 {
                            push(&mut out, rest, &mut at, Move::Rapid(b));
                        }
                    } else {
                        done.straight += 1;
                    }
                    done.lowered += 1;
                    i = k;
                    last_cut = false;
                    continue;
                }
            }
        }
        // As it was; „Eilgangrückzug zulassen“ aus: straight up from a cut with the feed.
        for (n, p) in targets.into_iter().enumerate() {
            let straight_up = n == 0 && last_cut && at.is_some_and(|a| (a[0] - p[0]).hypot(a[1] - p[1]) < 1e-9 && p[2] > a[2]);
            let m = if straight_up { up(p) } else { Move::Rapid(p) };
            push(&mut out, rest, &mut at, m);
        }
        i = k;
        last_cut = false;
    }
    (out, done)
}

/// 21 (Analyse 13.12., A1/R6): kein Eilgang ins Material. Geht die ganze Bahn durch (das
/// Restmaterial `rest` = Rohteil vor der Bearbeitung, wird mitgeschnitten) und ersetzt jeden
/// Eilgang, der das Material berühren würde: erst hoch auf `safe` (über allem Material),
/// hinüber, im Eilgang nur bis knapp über das Material am Ziel, den Rest mit `plunge`
/// (Eintauchvorschub). Gibt die neue Bahn und die Zahl der ersetzten Eilgänge zurück.
/// 22 (JAK 24.12., zweite Aufspannung): Stücke der Bahn (zwischen zwei Eilgängen), die
/// nirgends Material wegnehmen – das Restmaterial `rest` liegt überall mindestens 0,02 mm unter
/// dem Werkzeug (Radius `r` weniger eine halbe Rasterweite) –, fallen weg; die Eilgänge davor und danach werden zu einem: hoch
/// auf die höchste Höhe darunter (mindestens `safe`), hinüber, hinunter. Ein Stück, das irgendwo
/// schneidet, bleibt ganz. Rückgabe: neue Bahn, weggelassene und gebliebene Stücke.
pub fn drop_air(tp: &Toolpath, rest: &Rest, r: f64, safe: f64) -> (Toolpath, usize, usize) {
    const CLEAR: f64 = 0.02;
    // Ein Hauch kleiner als der Fräser: das Raster ist grob (an Ecken stünden sonst halbe
    // Rasterpunkte „im Fräser“, die er in Setup 1 genau gestreift hat).
    let r = (r - 0.5 * rest.cell()).max(0.05);
    // Stücke als Bereiche in `tp.moves` (die Bögen werden nur zum Prüfen in Strecken zerlegt).
    let mut pieces: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < tp.moves.len() {
        if matches!(tp.moves[i], Move::Rapid(_)) {
            i += 1;
            continue;
        }
        let s = i;
        while i < tp.moves.len() && !matches!(tp.moves[i], Move::Rapid(_)) {
            i += 1;
        }
        pieces.push((s, i));
    }
    if pieces.is_empty() {
        return (tp.clone(), 0, 0);
    }
    let mut air = vec![false; pieces.len()];
    let start_of = |k: usize| -> Option<P3> { (k > 0).then(|| end_of(&tp.moves[k - 1])) };
    for (n, (s, e)) in pieces.iter().enumerate() {
        let Some(mut a) = start_of(*s) else { continue };
        let mut free = true;
        for m in &tp.moves[*s..*e] {
            let segs: Vec<P3> = match m {
                Move::Arc { to, center, clockwise, .. } => {
                    // In Stücke von höchstens 0,5 mm (die Sehne schnitte sonst an Ecken ins Teil).
                    let (a0, a1) = ((a[1] - center[1]).atan2(a[0] - center[0]), (to[1] - center[1]).atan2(to[0] - center[0]));
                    let rr = (a[0] - center[0]).hypot(a[1] - center[1]);
                    let mut sweep = a1 - a0;
                    if *clockwise {
                        while sweep >= -1e-12 {
                            sweep -= std::f64::consts::TAU;
                        }
                    } else {
                        while sweep <= 1e-12 {
                            sweep += std::f64::consts::TAU;
                        }
                    }
                    if (a[0] - to[0]).hypot(a[1] - to[1]) > 1e-9 && sweep.abs() > std::f64::consts::TAU - 1e-9 {
                        sweep = sweep.signum() * (sweep.abs() - std::f64::consts::TAU);
                    }
                    let n = ((rr * sweep.abs() / 0.5).ceil() as usize).clamp(1, 2000);
                    (1..=n)
                        .map(|k| {
                            let f = k as f64 / n as f64;
                            let t = a0 + sweep * f;
                            if k == n { *to } else { [center[0] + rr * t.cos(), center[1] + rr * t.sin(), a[2] + f * (to[2] - a[2])] }
                        })
                        .collect()
                }
                _ => vec![end_of(m)],
            };
            for b in segs {
                if !rest.material_free(a, b, r, CLEAR) {
                    free = false;
                    break;
                }
                a = b;
            }
            if !free {
                break;
            }
        }
        air[n] = free;
    }
    let gone = air.iter().filter(|a| **a).count();
    if gone == 0 {
        return (tp.clone(), 0, pieces.len());
    }
    let mut out = Toolpath::default();
    let mut skip = vec![false; tp.moves.len()];
    for (n, (s, e)) in pieces.iter().enumerate() {
        if air[n] {
            for k in skip.iter_mut().take(*e).skip(*s) {
                *k = true;
            }
        }
    }
    // Eilgänge zusammenfassen, wo ein Stück fehlt.
    let mut k = 0;
    let mut at: Option<P3> = None;
    while k < tp.moves.len() {
        if skip[k] {
            k += 1;
            continue;
        }
        if let Move::Rapid(_) = tp.moves[k] {
            // Alle Eilgänge bis zum nächsten gebliebenen Vorschub (übersprungene Stücke dazwischen).
            let mut j = k;
            let mut high = at.map_or(f64::NEG_INFINITY, |a| a[2]);
            let mut last = end_of(&tp.moves[k]);
            let mut merged = false;
            while j < tp.moves.len() && (skip[j] || matches!(tp.moves[j], Move::Rapid(_))) {
                if skip[j] {
                    merged = true;
                } else {
                    last = end_of(&tp.moves[j]);
                }
                high = high.max(end_of(&tp.moves[j])[2]);
                j += 1;
            }
            if merged {
                let z = high.max(safe);
                if let Some(a) = at
                    && a[2] < z - 1e-9
                {
                    out.moves.push(Move::Rapid([a[0], a[1], z]));
                }
                if j < tp.moves.len() {
                    out.moves.push(Move::Rapid([last[0], last[1], z]));
                    if last[2] < z - 1e-9 {
                        out.moves.push(Move::Rapid(last));
                    }
                } else {
                    out.moves.push(Move::Rapid([last[0], last[1], last[2].max(z)]));
                }
            } else {
                for m in &tp.moves[k..j] {
                    out.moves.push(m.clone());
                }
            }
            at = out.moves.last().map(end_of);
            k = j;
            continue;
        }
        out.moves.push(tp.moves[k].clone());
        at = Some(end_of(&tp.moves[k]));
        k += 1;
    }
    if out.moves.iter().all(|m| matches!(m, Move::Rapid(_))) {
        out.moves.clear();
    }
    (out, gone, pieces.len() - gone)
}

/// `careful` (25): die genaue Simulation hat danach noch einen Eilgang durch einen schmalen Rest
/// gefunden – das Raster hier sieht solche Streifen nicht. Dann zählt alles bis eine halbe Zelle
/// neben dem Fräser: mehr Fahrten gehen hoch oder im Vorschub hinein, keine durch Material.
pub fn guard_rapids(tp: &Toolpath, rest: &mut Rest, c: &SimCutter, safe: f64, plunge: f64, careful: bool) -> (Toolpath, usize) {
    // Ein Hauch kleiner als der Fräser (das Raster ist 0,25 mm grob; die Simulation prüft genau).
    let r = if careful { c.radius + 0.5 * rest.cell() } else { (c.radius - 0.5 * rest.cell()).max(0.05) };
    const CLEAR: f64 = 0.02;
    const OVER: f64 = 1.0;
    let mut out = Toolpath::default();
    let mut at: Option<P3> = None;
    let mut fixed = 0usize;
    let push = |out: &mut Toolpath, rest: &mut Rest, at: &mut Option<P3>, m: Move| {
        if let Some(a) = *at {
            *at = Some(rest.cut_move(c, a, &m));
        } else {
            *at = Some(end_of(&m));
        }
        out.moves.push(m);
    };
    for m in &tp.moves {
        let (Move::Rapid(p), Some(a)) = (m, at) else {
            push(&mut out, rest, &mut at, m.clone());
            continue;
        };
        let p = *p;
        // Senkrecht nach oben, wo das Werkzeug schon steht: da ist nichts im Weg (das Raster
        // sähe sonst Reste, die der Fräser genau mit der Schneidenkante gestreift hat).
        let up = (a[0] - p[0]).hypot(a[1] - p[1]) < 1e-9 && p[2] >= a[2];
        if up || rest.free(a, p, r, CLEAR) {
            push(&mut out, rest, &mut at, m.clone());
            continue;
        }
        fixed += 1;
        let flat = (a[0] - p[0]).hypot(a[1] - p[1]) < 1e-9;
        // Hoch (falls quer und unten), quer über allem, dann bis knapp über das Material.
        let mut cur = a;
        if !flat {
            // 23 (JAK 25.12.): quer ein Hauch breiter als der Fräser: ein Streifen, schmaler als
            // das Raster, stand sonst noch im Weg (Blend, Bahnen am Rand dicht beieinander).
            let top = rest.highest([a[0], a[1]], [p[0], p[1]], c.radius + 0.5 * rest.cell()) + OVER;
            let z = top.max(a[2]).max(p[2]).min(safe.max(a[2]).max(p[2]));
            let z = if rest.free([a[0], a[1], z], [p[0], p[1], z], r, CLEAR) { z } else { safe.max(a[2]).max(p[2]) };
            if z > cur[2] + 1e-9 {
                cur = [cur[0], cur[1], z];
                push(&mut out, rest, &mut at, Move::Rapid(cur));
            }
            cur = [p[0], p[1], cur[2]];
            push(&mut out, rest, &mut at, Move::Rapid(cur));
        }
        if p[2] < cur[2] - 1e-9 {
            // Abwärts: im Eilgang bis 1 mm über das Material unter dem Fräser, dann Vorschub.
            let mat = rest.highest([p[0], p[1]], [p[0], p[1]], r);
            let zr = (mat + OVER).min(cur[2]).max(p[2]);
            if zr < cur[2] - 1e-9 {
                cur = [p[0], p[1], zr];
                push(&mut out, rest, &mut at, Move::Rapid(cur));
            }
            if p[2] < cur[2] - 1e-9 {
                push(&mut out, rest, &mut at, Move::Linear { to: p, feed: plunge });
            }
        } else if p[2] > cur[2] + 1e-9 {
            push(&mut out, rest, &mut at, Move::Rapid(p));
        }
    }
    (out, fixed)
}

// ---------- Ein-/Ausfahren ----------

fn rot(p: P2, c: P2, a: f64) -> P2 {
    let (s, co) = a.sin_cos();
    let (x, y) = (p[0] - c[0], p[1] - c[1]);
    [c[0] + x * co - y * s, c[1] + x * s + y * co]
}

/// Travel direction on a circle round `c` at `p` (counter-clockwise or clockwise).
fn tangent_on(p: P2, c: P2, ccw: bool) -> P2 {
    let (x, y) = (p[0] - c[0], p[1] - c[1]);
    let l = x.hypot(y).max(1e-12);
    if ccw { [-y / l, x / l] } else { [y / l, -x / l] }
}

/// Unit travel direction at the start of `path`.
pub fn start_tangent(path: &Path2) -> P2 {
    match path.segs.first() {
        Some(&Seg::Line { to }) => {
            let (x, y) = (to[0] - path.start[0], to[1] - path.start[1]);
            let l = x.hypot(y).max(1e-12);
            [x / l, y / l]
        }
        Some(&Seg::Arc { center, cw, .. }) => tangent_on(path.start, center, !cw),
        None => [1.0, 0.0],
    }
}

/// Unit travel direction at the end of `path`.
pub fn end_tangent(path: &Path2) -> P2 {
    let n = path.segs.len();
    if n == 0 {
        return [1.0, 0.0];
    }
    let from = if n >= 2 { path.segs[n - 2].to() } else { path.start };
    match path.segs[n - 1] {
        Seg::Line { to } => {
            let (x, y) = (to[0] - from[0], to[1] - from[1]);
            let l = x.hypot(y).max(1e-12);
            [x / l, y / l]
        }
        Seg::Arc { to, center, cw } => tangent_on(to, center, !cw),
    }
}

/// The moves of one lead and the tool centres along it (for the checks).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LeadPath {
    /// Where the lead begins (lead-in: where the tool comes down to; lead-out: the path's end).
    pub start: P3,
    pub moves: Vec<Move>,
    /// Tool centres along the lead, about every 0,5 mm (with `start`).
    pub pts: Vec<P3>,
}

impl LeadPath {
    pub fn end(&self) -> P3 {
        self.moves.last().map_or(self.start, end_of)
    }
}

fn line_pts(a: P3, b: P3, out: &mut Vec<P3>) {
    let n = (((b[0] - a[0]).hypot(b[1] - a[1]).hypot(b[2] - a[2])) / 0.5).ceil().max(1.0) as usize;
    for k in 1..=n {
        let f = k as f64 / n as f64;
        out.push([a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, a[2] + (b[2] - a[2]) * f]);
    }
}

/// Vertical quarter circle of radius `rv` in the plane of the travel direction `d`: lead-in
/// from above-behind down onto `p` (arriving level), or lead-out from `p` up and away.
fn vertical_arc(p: P3, d: P2, rv: f64, down: bool) -> Vec<P3> {
    const N: usize = 8;
    let c = [p[0], p[1], p[2] + rv];
    let at = |th: f64| [c[0] + rv * th.cos() * d[0], c[1] + rv * th.cos() * d[1], c[2] + rv * th.sin()];
    let (pi, h) = (std::f64::consts::PI, std::f64::consts::FRAC_PI_2);
    if down {
        (0..=N).map(|k| at(pi + h * k as f64 / N as f64)).collect()
    } else {
        (0..=N).map(|k| at(3.0 * h + h * k as f64 / N as f64)).collect()
    }
}

/// 17: lead-in ending at `s` (height `z`) arriving in the travel direction `t`. `left`: the
/// lead lies left of the travel direction (the side away from the wall being cut).
pub fn lead_in(lead: &Lead, s: P2, t: P2, left: bool, z: f64, feed: f64) -> LeadPath {
    let nl = [-t[1], t[0]];
    let side = if left { nl } else { [-nl[0], -nl[1]] };
    let ccw = left;
    let arc = lead.radius > 1e-6 && lead.sweep > 1e-6;
    let (a, ta, cc) = if arc {
        let cc = [s[0] + side[0] * lead.radius, s[1] + side[1] * lead.radius];
        let sw = lead.sweep.to_radians();
        let a = rot(s, cc, if ccw { -sw } else { sw });
        (a, tangent_on(a, cc, ccw), Some(cc))
    } else {
        (s, t, None)
    };
    // The straight part and the direction it runs in.
    let (l0, d0) = if lead.linear > 1e-6 {
        if lead.perpendicular {
            let out = match cc {
                Some(c) => {
                    let (x, y) = (a[0] - c[0], a[1] - c[1]);
                    let l = x.hypot(y).max(1e-12);
                    [x / l, y / l]
                }
                None => side,
            };
            ([a[0] + out[0] * lead.linear, a[1] + out[1] * lead.linear], [-out[0], -out[1]])
        } else {
            ([a[0] - ta[0] * lead.linear, a[1] - ta[1] * lead.linear], ta)
        }
    } else {
        (a, ta)
    };
    let mut moves = Vec::new();
    let mut pts = Vec::new();
    let start;
    if lead.vertical > 1e-6 {
        let v = vertical_arc([l0[0], l0[1], z], d0, lead.vertical, true);
        start = v[0];
        pts.push(start);
        for q in &v[1..] {
            moves.push(Move::Linear { to: *q, feed });
            pts.push(*q);
        }
    } else {
        start = [l0[0], l0[1], z];
        pts.push(start);
    }
    if lead.linear > 1e-6 {
        let a3 = [a[0], a[1], z];
        line_pts([l0[0], l0[1], z], a3, &mut pts);
        moves.push(Move::Linear { to: a3, feed });
    }
    if let Some(c) = cc {
        let to = [s[0], s[1], z];
        pts.extend(arc_points([a[0], a[1], z], to, c, !ccw, 0.5));
        moves.push(Move::Arc { to, center: c, clockwise: !ccw, feed });
    }
    LeadPath { start, moves, pts }
}

/// 17: lead-out from `s` (height `z`), leaving in the travel direction `t`, on the side `left`.
pub fn lead_out(lead: &Lead, s: P2, t: P2, left: bool, z: f64, feed: f64) -> LeadPath {
    let nl = [-t[1], t[0]];
    let side = if left { nl } else { [-nl[0], -nl[1]] };
    let ccw = left;
    let start = [s[0], s[1], z];
    let mut moves = Vec::new();
    let mut pts = vec![start];
    let arc = lead.radius > 1e-6 && lead.sweep > 1e-6;
    let (b, tb, cc) = if arc {
        let cc = [s[0] + side[0] * lead.radius, s[1] + side[1] * lead.radius];
        let b = rot(s, cc, if ccw { lead.sweep.to_radians() } else { -lead.sweep.to_radians() });
        let to = [b[0], b[1], z];
        pts.extend(arc_points(start, to, cc, !ccw, 0.5));
        moves.push(Move::Arc { to, center: cc, clockwise: !ccw, feed });
        (b, tangent_on(b, cc, ccw), Some(cc))
    } else {
        (s, t, None)
    };
    let (e, d1) = if lead.linear > 1e-6 {
        let dir = if lead.perpendicular {
            match cc {
                Some(c) => {
                    let (x, y) = (b[0] - c[0], b[1] - c[1]);
                    let l = x.hypot(y).max(1e-12);
                    [x / l, y / l]
                }
                None => side,
            }
        } else {
            tb
        };
        let e = [b[0] + dir[0] * lead.linear, b[1] + dir[1] * lead.linear];
        line_pts([b[0], b[1], z], [e[0], e[1], z], &mut pts);
        moves.push(Move::Linear { to: [e[0], e[1], z], feed });
        (e, dir)
    } else {
        (b, tb)
    };
    if lead.vertical > 1e-6 {
        for q in vertical_arc([e[0], e[1], z], d1, lead.vertical, false).into_iter().skip(1) {
            moves.push(Move::Linear { to: q, feed });
            pts.push(q);
        }
    }
    LeadPath { start, moves, pts }
}

/// 17: whether a lead is free: the tool (radius `r`) at every centre of the lead meets only
/// material it would cut anyway on the path at this level (samples within `r` + a cell of
/// `band`, the path), and comes down to the lead's start through air (`descent`: checked
/// without that exception). `rest`: the stock before the operation.
pub fn lead_free(rest: &Rest, lead: &LeadPath, r: f64, band: &Polyline, descent: bool) -> bool {
    let near = r + rest.cell();
    if descent {
        let s = lead.start;
        if !rest.free([s[0], s[1], s[2]], s, r + 0.5 * rest.cell(), -0.02) {
            return false;
        }
    }
    let mut checked: Vec<P2> = Vec::new();
    lead.pts.iter().all(|q| {
        // Points closer than a quarter cell to one checked already add nothing.
        let p2 = [q[0], q[1]];
        if checked.iter().any(|c| geom2d::dist(*c, p2) < rest.cell() * 0.25) {
            return true;
        }
        checked.push(p2);
        // Spannmittel: never into them, not even beside the path.
        if rest.fixture.iter().any(|f| f.max[2] > q[2] + 0.02 && Rest::box_dist(f, p2, p2) <= r) {
            return false;
        }
        rest.each(p2, p2, r, |x, y, h| h <= q[2] + 0.02 || band.distance([x, y]) <= near)
    })
}

/// 17: „Ausfahren“ where a lead-out arc is not free: on along the path (in the slot just cut)
/// for `length`, rising to `rise` above `z` – so the tool leaves the wall moving and does not
/// stand on the spot it lifts off. Returns where it ends.
pub fn exit_along(tp: &mut Toolpath, path: &Path2, z: f64, length: f64, rise: f64, feed: f64) -> P3 {
    let total = path.length();
    let length = length.min(total);
    let mut done = 0.0;
    let mut at = path.start;
    let mut end = [at[0], at[1], z];
    for (s, l) in path.segs.iter().zip(path.seg_lengths()) {
        if done >= length - 1e-9 {
            break;
        }
        let take = (length - done).min(l);
        let f = if l > 1e-12 { take / l } else { 1.0 };
        let zz = z + rise * ((done + take) / length.max(1e-9));
        match *s {
            Seg::Line { to } => {
                let p = [at[0] + (to[0] - at[0]) * f, at[1] + (to[1] - at[1]) * f];
                end = [p[0], p[1], zz];
                tp.line(end, feed);
            }
            Seg::Arc { to, center, cw } => {
                let sw = geom2d::sweep(at, to, center, cw) * f;
                let p = rot(at, center, if cw { -sw } else { sw });
                end = [p[0], p[1], zz];
                tp.arc(end, center, cw, feed);
            }
        }
        done += take;
        at = s.to();
    }
    end
}

/// 17: the closed `path` starting in the middle of its longest straight piece (a lead arc fits
/// there best; at a corner it would not run tangentially into the wall). Unchanged without a
/// straight piece.
pub fn start_on_longest_line(path: &Path2) -> Path2 {
    let lens = path.seg_lengths();
    let mut best: Option<(f64, f64)> = None;
    let mut done = 0.0;
    for (s, l) in path.segs.iter().zip(&lens) {
        if matches!(s, Seg::Line { .. }) && best.is_none_or(|(bl, _)| *l > bl + 1e-9) {
            best = Some((*l, done + l / 2.0));
        }
        done += l;
    }
    let Some((_, m)) = best else { return path.clone() };
    let total = done;
    if m < 1e-3 || m > total - 1e-3 {
        return path.clone();
    }
    let parts = path.split(&[m]);
    if parts.len() != 2 {
        return path.clone();
    }
    let mut segs = parts[1].segs.clone();
    segs.extend(parts[0].segs.iter().cloned());
    Path2 { start: parts[1].start, segs }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::program::Stock;
    use crate::tool::{Tool, ToolKind};

    fn stock() -> Stock {
        Stock { min: [0.0, 0.0, -10.0], max: [100.0, 60.0, 0.0] }
    }

    fn mill(d: f64) -> SimCutter {
        let lib = crate::tool::ToolLibrary::standard(4150.0);
        let mut t: Tool = lib.tools.iter().find(|t| t.kind == ToolKind::FlatEndMill).unwrap().clone();
        t.diameter = d;
        SimCutter::of(&t)
    }

    #[test]
    fn lead_in_arc_ends_tangentially_on_the_path() {
        // Path along +X at the origin, lead on the left (+Y): a quarter circle of radius 5
        // from (−5, 5) down onto (0, 0).
        let lp = lead_in(&Lead::arc(5.0), [0.0, 0.0], [1.0, 0.0], true, -2.0, 300.0);
        assert!((lp.start[0] + 5.0).abs() < 1e-9 && (lp.start[1] - 5.0).abs() < 1e-9 && (lp.start[2] + 2.0).abs() < 1e-12);
        match lp.moves.last() {
            Some(Move::Arc { to, center, clockwise, .. }) => {
                assert!(to[0].abs() < 1e-12 && to[1].abs() < 1e-12);
                assert!((center[1] - 5.0).abs() < 1e-12 && !clockwise);
            }
            other => panic!("{other:?}"),
        }
        // With a straight piece and a vertical radius: it comes down from above-behind.
        let lead = Lead { linear: 3.0, vertical: 2.0, ..Lead::arc(5.0) };
        let lp = lead_in(&lead, [0.0, 0.0], [1.0, 0.0], true, -2.0, 300.0);
        assert!((lp.start[2] - 0.0).abs() < 1e-9, "vertical arc starts 2 mm above: {:?}", lp.start);
        assert!((lp.start[1] - 5.0 - 3.0 - 2.0).abs() < 1e-9, "{:?}", lp.start);
        // Lead-out on the same side leaves away from the path.
        let lo = lead_out(&Lead::arc(5.0), [0.0, 0.0], [1.0, 0.0], true, -2.0, 300.0);
        let e = lo.end();
        assert!((e[0] - 5.0).abs() < 1e-9 && (e[1] - 5.0).abs() < 1e-9);
    }

    #[test]
    fn rest_knows_what_was_cut_and_links_go_low_or_stay_down() {
        let c = mill(10.0);
        let mut rest = Rest::new(&stock());
        // A slot along X at Z −2, then a rapid up and over to the next slot 8 mm beside it.
        let mut tp = Toolpath::default();
        tp.rapid([10.0, 20.0, 15.0]);
        tp.rapid([10.0, 20.0, 5.0]);
        tp.line([10.0, 20.0, -2.0], 100.0);
        tp.line([90.0, 20.0, -2.0], 300.0);
        tp.rapid([90.0, 20.0, 5.0]);
        tp.rapid([90.0, 28.0, 5.0]);
        tp.line([90.0, 28.0, -2.0], 100.0);
        tp.line([10.0, 28.0, -2.0], 300.0);
        tp.rapid([10.0, 28.0, 15.0]);
        // Voller Rückzug: unchanged.
        let full = Linking { retract: Retract::Full, keep_down: false, ..Linking::standard(10.0) };
        let (same, _) = relink(&tp, &full, &mut rest.clone(), &c, 300.0);
        assert_eq!(same, tp);
        // Minimaler Rückzug: over the stock (Z 0) + 2 mm, not up to 5.
        let min = Linking { retract: Retract::Minimum, keep_down: false, ..Linking::standard(10.0) };
        let (low, n) = relink(&tp, &min, &mut rest.clone(), &c, 300.0);
        assert_eq!(n.lowered, 1);
        assert!(low.moves.contains(&Move::Rapid([90.0, 28.0, 2.0])), "{low:?}");
        // Werkzeug unten halten: the second slot overlaps the first (8 mm apart, Ø10), but the
        // straight way down there runs through uncut stock (Z −2 needs the slot cleared) –
        // 2 mm beside the first slot is still material, so it must not stay down …
        let keep = Linking { retract: Retract::Minimum, keep_down: true, ..Linking::standard(10.0) };
        let (k, n) = relink(&tp, &keep, &mut rest.clone(), &c, 300.0);
        assert_eq!(n.stayed_down, 0, "{k:?}");
        // … but between two passes of the same slot it does.
        let mut tp2 = Toolpath::default();
        tp2.rapid([10.0, 20.0, 15.0]);
        tp2.line([10.0, 20.0, -2.0], 100.0);
        tp2.line([90.0, 20.0, -2.0], 300.0);
        tp2.rapid([90.0, 20.0, 5.0]);
        tp2.rapid([50.0, 20.0, 5.0]);
        tp2.line([50.0, 20.0, -2.0], 100.0);
        tp2.line([60.0, 20.0, -2.0], 300.0);
        let (k, n) = relink(&tp2, &keep, &mut rest, &c, 300.0);
        assert_eq!(n.stayed_down, 1, "{k:?}");
        assert!(k.moves.contains(&Move::Linear { to: [50.0, 20.0, -2.0], feed: 300.0 }));
        // And the stock is cut along: the slot is now at −2.
        assert!((rest.height_at(50.0, 20.0).unwrap() + 2.0).abs() < 1e-3);
        assert!((rest.height_at(50.0, 40.0).unwrap() - 0.0).abs() < 1e-6);
    }

    #[test]
    fn leads_are_free_only_where_the_stock_is_gone() {
        let rest = Rest::new(&stock());
        // A contour along the stock's front edge (Y 0), tool Ø10 outside at Y −5, lead on
        // the outside (−Y): the arc start lies beside the stock – free.
        let path = Path2::rounded_rect([50.0, 30.0], 55.0, 35.0, 0.0);
        let band = path.polyline();
        let lp = lead_in(&Lead::arc(5.0), [50.0, -5.0], [1.0, 0.0], false, -3.0, 300.0);
        assert!(lead_free(&rest, &lp, 5.0, &band, true));
        // The same arc on a path well inside the stock: the arc start is in uncut stock.
        let inner = Path2::rounded_rect([50.0, 30.0], 30.0, 20.0, 0.0);
        let lp = lead_in(&Lead::arc(5.0), [50.0, 10.0], [1.0, 0.0], false, -3.0, 300.0);
        assert!(!lead_free(&rest, &lp, 5.0, &inner.polyline(), true));
    }

    #[test]
    fn links_keep_off_the_vise() {
        // A jaw 4 mm above the stock top beside the link: minimal goes over it.
        let jaw = crate::fixture::Aabb { min: [40.0, -20.0, -10.0], max: [60.0, -2.0, 4.0] };
        let rest = Rest::new(&stock()).with_fixture(vec![jaw]);
        assert!((rest.highest([30.0, 1.0], [70.0, 1.0], 5.0) - 4.0).abs() < 1e-9);
        assert!((rest.highest([30.0, 30.0], [70.0, 30.0], 5.0) - 0.0).abs() < 1e-9);
        assert!(!rest.free([30.0, 1.0, 3.0], [70.0, 1.0, 3.0], 5.0, 0.0));
        assert!(rest.free([30.0, 1.0, 9.0], [70.0, 1.0, 9.0], 5.0, 2.0));
    }

    #[test]
    fn exit_along_rises_on_the_path() {
        let path = Path2::rounded_rect([0.0, 0.0], 20.0, 10.0, 0.0);
        let mut tp = Toolpath::default();
        let e = exit_along(&mut tp, &path, -3.0, 6.0, 2.0, 300.0);
        assert!((e[2] + 1.0).abs() < 1e-9, "{e:?}");
        // From the middle of the right side (20, 0) on up the right side.
        assert!((e[0] - 20.0).abs() < 1e-9 && (e[1] - 6.0).abs() < 1e-9, "{e:?}");
    }

    #[test]
    fn start_moves_to_the_longest_straight_piece() {
        let p = Path2::rounded_rect([0.0, 0.0], 20.0, 5.0, 2.0);
        let q = start_on_longest_line(&p);
        // The long sides are 36 mm, the short ones 6 mm: start in the middle of the top side.
        assert!(q.start[0].abs() < 1e-9 && (q.start[1] - 5.0).abs() < 1e-9, "{:?}", q.start);
        assert!((q.length() - p.length()).abs() < 1e-9);
    }
}

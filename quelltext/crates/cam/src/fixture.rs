//! Solid JAK 9: Spannmittel (work holding) – JAK's WABECO 40592 Niederzug-Schraubstock on the
//! T-slot table.
//!
//! The vise is placed on the table by two measures, as JAK aligns it on the real mill:
//! from the table's left edge to the vise's left outer edge (X) and from the table's front edge
//! (operator side) to the vise's front outer edge (Y). Without measures it stands in the middle
//! of the table. The fixed jaw is at the back, the loose jaw at the front: the jaws close in Y.
//!
//! The stock lies against the fixed jaw (it cannot be anywhere else in the clamping direction),
//! centred along the jaws in X (plus a shift), its top flush with the top of the jaws (plus an
//! overhang). The loose jaw closes on it. If the stock is lower than the jaws it needs parallels
//! underneath: their height is reported.
//!
//! Frames:
//! - **vise frame** (the STEP file): X along the jaw travel, 0 = face of the fixed jaw, + towards
//!   the loose jaw; Y across the jaws (centre 0); Z 0 = the floor between the jaws.
//! - **table frame**: origin at the table's front-left corner on its top face, X to the right,
//!   Y to the back (away from the operator), Z up. Work X/Y/Z point the same way.

use crate::toolpath::P3;

/// A vise's measures, in its own frame (see the module docs).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Vise {
    /// Key stored in the setup.
    pub key: String,
    pub name: String,
    /// Outer box of the whole vise (jaws open as drawn).
    pub min: P3,
    pub max: P3,
    /// Height of the jaws above the floor.
    pub jaw_height: f64,
    /// Width of the jaws (across, = Y of the vise frame).
    pub jaw_width: f64,
    /// Thickness of the fixed jaw (behind its face).
    pub fixed_jaw: f64,
    /// Thickness of the loose jaw (from its face).
    pub loose_jaw: f64,
    /// Widest opening between the jaws.
    pub max_open: f64,
    /// Where the loose jaw's face is in the drawing (vise X).
    pub drawn_open: f64,
    /// 27: an own vise's shape as boxes in its own frame, for the collision checks: what stands
    /// still, and what moves with the loose jaw (where it is drawn). Both empty: base and jaws
    /// from the measures.
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Vec::is_empty"))]
    pub still: Vec<Aabb>,
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Vec::is_empty"))]
    pub moving: Vec<Aabb>,
}

/// JAK's WABECO 40592 Niederzug-Schraubstock 88 (STEP from JAK, 23.11.2026): 220 × 88 × 85 mm,
/// jaws 88 wide and 40 high, opens to 125 mm (JAK).
pub fn wabeco_40592() -> Vise {
    Vise {
        key: "wabeco_40592".into(),
        name: "WABECO 40592 Niederzug 88".into(),
        min: [-40.0, -44.0, -45.0],
        max: [180.0, 44.0, 40.0],
        jaw_height: 40.0,
        jaw_width: 88.0,
        fixed_jaw: 40.0,
        loose_jaw: 50.0,
        max_open: 125.0,
        drawn_open: 38.0,
        still: Vec::new(),
        moving: Vec::new(),
    }
}

/// All vises Solid JAK knows (the Spannmittel library).
pub fn library() -> Vec<Vise> {
    vec![wabeco_40592()]
}

pub fn by_key(key: &str) -> Option<Vise> {
    library().into_iter().find(|v| v.key == key)
}

/// The fixture of a setup, as stored with it.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FixtureSetup {
    /// [`Vise::key`].
    pub vise: String,
    /// 27: an own vise with all its measures, so the file also works on a computer whose library
    /// doesn't have it. `None`: one that Solid JAK brings along.
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
    pub own: Option<Box<Vise>>,
    /// Table's left edge → vise's left outer edge, mm. `None`: in the middle of the table.
    #[cfg_attr(feature = "serde", serde(default))]
    pub x: Option<f64>,
    /// Table's front edge → vise's front outer edge, mm. `None`: in the middle of the table.
    #[cfg_attr(feature = "serde", serde(default))]
    pub y: Option<f64>,
    /// Stock top above the top of the jaws, mm (0: flush). Update 9; since 9.1 only used when
    /// [`Self::blocks`] is not set (older files).
    #[cfg_attr(feature = "serde", serde(default))]
    pub overhang: f64,
    /// 9.1 (JAK, „Variante A“): height of the distance blocks (parallels) under the stock,
    /// from the floor between the jaws (Spannboden) to the stock's bottom, mm. 0: the stock lies
    /// on the floor. `None`: as high as needed for the top to be flush with the jaws.
    #[cfg_attr(feature = "serde", serde(default))]
    pub blocks: Option<f64>,
    /// Stock moved along the jaws (work X) from the middle, mm.
    #[cfg_attr(feature = "serde", serde(default))]
    pub shift_x: f64,
    /// 17 (JAK): how many vises of this kind stand in a line along the table's X (1–4), for
    /// long plates. 0 in older files: one.
    #[cfg_attr(feature = "serde", serde(default = "one"))]
    pub count: u32,
    /// 17: clear gap between two vises in the line (side face to side face), mm.
    #[cfg_attr(feature = "serde", serde(default = "default_gap"))]
    pub gap: f64,
    /// 17: each further vise (2nd, 3rd, 4th) moved by hand from its place in the line, [X, Y] mm
    /// (JAK: „unabhängig von den anderen versetzen“). Missing: [0, 0].
    #[cfg_attr(feature = "serde", serde(default))]
    pub moved: Vec<[f64; 2]>,
    /// 27: every part in its own vise (set by [`crate::multi::layout`], never stored).
    #[cfg_attr(feature = "serde", serde(skip))]
    pub grid: Option<Grid>,
}

/// 27: vises (each with one part) in columns and rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub nx: u32,
    pub ny: u32,
    /// From part to part along the table's X and Y, mm.
    pub dx: f64,
    pub dy: f64,
}

fn one() -> u32 {
    1
}

fn default_gap() -> f64 {
    DEFAULT_GAP
}

/// 17: gap between vises in a line when nothing is given, mm.
pub const DEFAULT_GAP: f64 = 100.0;
/// 17: most vises in one setup.
pub const MAX_VISES: u32 = 4;

impl FixtureSetup {
    pub fn new(vise: &str) -> Self {
        FixtureSetup { vise: vise.into(), own: None, x: None, y: None, overhang: 0.0, blocks: None, shift_x: 0.0, count: 1, gap: DEFAULT_GAP, moved: Vec::new(), grid: None }
    }

    /// The vise itself: the own one stored here, or the one from [`library`].
    pub fn vise(&self) -> Option<Vise> {
        self.own.as_deref().cloned().or_else(|| by_key(&self.vise))
    }

    /// 17: the number of vises, 1 … [`MAX_VISES`].
    pub fn vises(&self) -> usize {
        self.count.clamp(1, MAX_VISES) as usize
    }

    /// 17: how far vise `i` (from 0) is moved by hand from its place in the line.
    pub fn moved_of(&self, i: usize) -> [f64; 2] {
        if i == 0 { [0.0, 0.0] } else { self.moved.get(i - 1).copied().unwrap_or([0.0, 0.0]) }
    }
}

/// An axis-aligned box.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Aabb {
    pub min: P3,
    pub max: P3,
}

impl Aabb {
    pub fn moved(self, d: P3) -> Aabb {
        Aabb { min: [self.min[0] + d[0], self.min[1] + d[1], self.min[2] + d[2]], max: [self.max[0] + d[0], self.max[1] + d[1], self.max[2] + d[2]] }
    }

    /// Does a vertical cylinder (axis through `x, y`, radius `r`, from `z0` up to `z1`) touch the
    /// box?
    pub fn hits_cylinder(&self, x: f64, y: f64, r: f64, z0: f64, z1: f64) -> bool {
        if z1 <= self.min[2] || z0 >= self.max[2] {
            return false;
        }
        let dx = (self.min[0] - x).max(0.0).max(x - self.max[0]);
        let dy = (self.min[1] - y).max(0.0).max(y - self.max[1]);
        dx * dx + dy * dy < r * r
    }
}

/// Where everything ends up (table frame), worked out by [`place`].
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    /// Measures as used (X from the left, Y from the front), mm.
    pub x: f64,
    pub y: f64,
    /// The vise frame's origin (fixed jaw face, floor, middle) in the table frame.
    pub vise_origin: P3,
    /// The stock box in the table frame.
    pub stock_min: P3,
    pub stock_max: P3,
    /// Opening of the jaws (= stock depth in Y), mm.
    pub open: f64,
    /// Parallels (distance blocks) under the stock, mm (0: on the floor).
    pub parallels: f64,
    /// 9.1: how deep the stock sits between the jaws, mm (0: not clamped at all).
    pub clamped: f64,
    /// 9.1: stock top above the top of the jaws, mm (negative: below).
    pub overhang: f64,
    /// German warnings: stock too wide for the vise, vise off the table …
    pub warnings: Vec<String>,
    /// 17: every vise's frame origin in the table frame, the first = [`Placement::vise_origin`].
    pub vises: Vec<P3>,
}

impl Placement {
    /// A point of the vise frame in the table frame (vise X → −table Y, vise Y → table X).
    pub fn vise_to_table(&self, p: P3) -> P3 {
        vise_to_table_at(self.vise_origin, p)
    }

    /// Middle of the stock's bottom face, table frame.
    pub fn stock_base(&self) -> P3 {
        [(self.stock_min[0] + self.stock_max[0]) / 2.0, (self.stock_min[1] + self.stock_max[1]) / 2.0, self.stock_min[2]]
    }

    /// How far the loose jaw (with its screw and bolt) is moved from where it is drawn, along
    /// the vise X.
    pub fn loose_jaw_shift(&self, v: &Vise) -> f64 {
        self.open - v.drawn_open
    }

    /// The vises as boxes (base, fixed jaw, loose jaw each) in the table frame, for collision
    /// checks (17: every vise of the line).
    pub fn boxes(&self, v: &Vise) -> Vec<Aabb> {
        let w = v.jaw_width / 2.0;
        let open = self.open;
        let origins = if self.vises.is_empty() { vec![self.vise_origin] } else { self.vises.clone() };
        let mut out = Vec::new();
        for o in origins {
            let vise_box = |min: P3, max: P3| {
                let a = vise_to_table_at(o, min);
                let b = vise_to_table_at(o, max);
                Aabb { min: [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])], max: [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])] }
            };
            // 27: an own vise as it was measured; the loose jaw stands at the stock.
            if !(v.still.is_empty() && v.moving.is_empty()) {
                let d = self.loose_jaw_shift(v);
                out.extend(v.still.iter().map(|b| vise_box(b.min, b.max)));
                out.extend(v.moving.iter().map(|b| b.moved([d, 0.0, 0.0])).map(|b| vise_box(b.min, b.max)));
                continue;
            }
            // Base up to the floor, fixed jaw, loose jaw.
            out.push(vise_box([v.min[0], v.min[1], v.min[2]], [v.max[0], v.max[1], 0.0]));
            out.push(vise_box([-v.fixed_jaw, -w, 0.0], [0.0, w, v.jaw_height]));
            out.push(vise_box([open, -w, 0.0], [open + v.loose_jaw, w, v.jaw_height]));
        }
        out
    }
}

/// A point of the frame of a vise standing at `o` in the table frame (vise X → −table Y, vise Y
/// → table X).
pub fn vise_to_table_at(o: P3, p: P3) -> P3 {
    [o[0] + p[1], o[1] - p[0], o[2] + p[2]]
}

/// German number: up to one decimal, comma.
pub fn de_mm(x: f64) -> String {
    let r = (x * 10.0).round() / 10.0;
    if (r - r.round()).abs() < 1e-9 { format!("{}", r.round() as i64) } else { format!("{r:.1}").replace('.', ",") }
}

fn hardly_clamped(clamped: f64) -> String {
    format!("Rohteil nur {} mm gespannt – das hält nicht. Niedrigere Distanzblöcke nehmen (mindestens {} mm, besser {} mm)", de_mm(clamped), de_mm(LEAST_CLAMP), de_mm(MIN_CLAMP))
}

/// Places vise and stock on a table `table` = [width X, depth Y] for a stock of `stock` =
/// [X, Y, Z] mm.
pub fn place(v: &Vise, f: &FixtureSetup, stock: P3, table: [f64; 2]) -> Placement {
    let mut warnings = Vec::new();
    let (len, wid) = (v.max[0] - v.min[0], v.max[1] - v.min[1]);
    // 17: n vises in a line along table X, `gap` apart; without X the whole line in the middle.
    let gap = if f.gap.is_finite() { f.gap.max(0.0) } else { DEFAULT_GAP };
    // 27: or one for each part, as far apart as the parts; `stock` is the box round all of them.
    let (columns, rows, step) = match f.grid {
        Some(g) => (g.nx.max(1) as usize, g.ny.max(1) as usize, [g.dx, g.dy]),
        None => (f.vises(), 1, [wid + gap, 0.0]),
    };
    let n = columns * rows;
    let x = f.x.unwrap_or((table[0] - (columns as f64 - 1.0) * step[0] - wid) / 2.0);
    let y = f.y.unwrap_or((table[1] - (rows as f64 - 1.0) * step[1] - len) / 2.0);
    let mut vises = Vec::with_capacity(n);
    for i in 0..n {
        let m = if f.grid.is_some() { [0.0, 0.0] } else { f.moved_of(i) };
        let (xi, yi) = (x + (i % columns) as f64 * step[0] + m[0], y + (i / columns) as f64 * step[1] + m[1]);
        if xi < -1e-6 || yi < -1e-6 || xi + wid > table[0] + 1e-6 || yi + len > table[1] + 1e-6 {
            let which = if n == 1 { "Schraubstock".to_string() } else { format!("Schraubstock {}", i + 1) };
            warnings.push(format!("{which} steht über den Tisch hinaus (Tisch {} × {} mm)", de_mm(table[0]), de_mm(table[1])));
        }
        // Vise frame origin: left edge + half the width; front edge + the part in front of the
        // fixed jaw face (vise max X); on the table: the base's bottom is at vise Z min.
        vises.push([xi - v.min[1], yi + v.max[0], -v.min[2]]);
    }
    for i in 1..n {
        let (a, b) = (vises[i - 1], vises[i]);
        if f.grid.is_none() && b[0] - a[0] < wid - 1e-6 && (b[1] - a[1]).abs() < len {
            warnings.push(format!("Schraubstock {} und {} stehen ineinander – Abstand oder Versatz ändern", i, i + 1));
        }
    }
    if f.grid.is_some() {
        for (axis, n, step, needs) in [("X", columns, step[0], wid), ("Y", rows, step[1], len)] {
            if n > 1 && step < needs - 1e-6 {
                warnings.push(format!("Je Teil ein Schraubstock: sie stehen in {axis} ineinander. Abstand in {axis} mindestens {} mm", de_mm(needs)));
            }
        }
    }
    let vise_origin = vises[0];
    // The jaws hold one stock (27: of the first row).
    let open = stock[1] - (rows as f64 - 1.0) * step[1];
    if open > v.max_open + 1e-6 {
        warnings.push(format!(
            "Rohteil zu breit für den Schraubstock: {} mm in Y, er öffnet nur {} mm",
            de_mm(open),
            de_mm(v.max_open)
        ));
    }
    let floor = vise_origin[2];
    let bottom = match f.blocks {
        Some(b) => floor + b.max(0.0),
        None => (floor + v.jaw_height + f.overhang - stock[2]).max(floor),
    };
    let parallels = bottom - floor;
    let jaw_top = floor + v.jaw_height;
    let clamped = (jaw_top.min(bottom + stock[2]) - bottom).max(0.0);
    let overhang = bottom + stock[2] - jaw_top;
    if clamped <= 1e-6 {
        warnings.push(format!(
            "Rohteil liegt über den Backen (Distanzblöcke {} mm, Backen {} mm hoch) – es ist nicht gespannt",
            de_mm(parallels),
            de_mm(v.jaw_height)
        ));
    } else if overhang < -0.05 {
        // 21 (Analyse R8): Rohteil-Oberkante unter den Backen – jede Bahn am Rand fährt in
        // die Backen.
        warnings.push(format!(
            "Rohteil steht {} mm unter der Backenoberkante – der Fräser fährt am Rand in die Backen. Distanzblöcke {} mm höher nehmen (Rohteil mindestens bündig, besser einige mm darüber)",
            de_mm(-overhang),
            de_mm(-overhang)
        ));
        if clamped < LEAST_CLAMP - 1e-6 {
            warnings.push(hardly_clamped(clamped));
        } else if clamped < MIN_CLAMP - 1e-6 {
            warnings.push(format!("Rohteil nur {} mm gespannt – Faustwert mindestens {} mm", de_mm(clamped), de_mm(MIN_CLAMP)));
        }
    } else if clamped < LEAST_CLAMP - 1e-6 {
        warnings.push(hardly_clamped(clamped));
    } else if clamped < MIN_CLAMP - 1e-6 {
        warnings.push(format!(
            "Rohteil nur {} mm gespannt – Faustwert mindestens {} mm; niedrigere Distanzblöcke nehmen",
            de_mm(clamped),
            de_mm(MIN_CLAMP)
        ));
    }
    // 17: the stock in the middle of the whole line (one vise: of that vise), along the jaws.
    let first = vises[0][0];
    let last = vises[n - 1][0];
    let cx = (first + last) / 2.0 + f.shift_x;
    if n > 1 && f.grid.is_none() {
        let (s0, s1) = (cx - stock[0] / 2.0, cx + stock[0] / 2.0);
        let w = v.jaw_width / 2.0;
        for (i, o) in vises.iter().enumerate() {
            if s1 < o[0] - w + 1.0 || s0 > o[0] + w - 1.0 {
                warnings.push(format!("Rohteil reicht nicht bis in Schraubstock {} – er spannt nichts", i + 1));
            }
            if (o[1] - vise_origin[1]).abs() > 0.05 {
                warnings.push(format!("Schraubstock {} steht in Y versetzt – feste Backen nicht in einer Flucht", i + 1));
            }
        }
    }
    Placement {
        x,
        y,
        vise_origin,
        stock_min: [cx - stock[0] / 2.0, vise_origin[1] - open, bottom],
        stock_max: [cx + stock[0] / 2.0, vise_origin[1] - open + stock[1], bottom + stock[2]],
        open: open.min(v.max_open),
        parallels,
        clamped,
        overhang,
        warnings,
        vises,
    }
}

/// 9.1: below this the stock is held by too little of the jaws (rule of thumb, mm).
pub const MIN_CLAMP: f64 = 5.0;

/// 25: weniger als das ist nicht gespannt: der Export bleibt gesperrt (mm).
pub const LEAST_CLAMP: f64 = 2.0;

/// 25: Hinweise aus [`place`], die den Export nicht sperren: ein Faustwert, oder ein weiterer
/// Schraubstock, der nur nicht mithilft.
pub fn only_a_hint(w: &str) -> bool {
    w.contains("Faustwert") || w.ends_with("er spannt nichts")
}

/// 9.1: the distance-block height that puts the stock's top flush with the jaws (0 when the stock
/// is taller than the jaws).
pub fn flush_blocks(v: &Vise, stock_height: f64) -> f64 {
    (v.jaw_height - stock_height).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: [f64; 2] = [750.0, 400.0];

    #[test]
    fn the_vise_starts_in_the_middle_of_the_table() {
        let v = wabeco_40592();
        let p = place(&v, &FixtureSetup::new(&v.key), [100.0, 60.0, 30.0], TABLE);
        assert!((p.x - 331.0).abs() < 1e-9 && (p.y - 90.0).abs() < 1e-9, "{p:?}");
        // The whole vise box is centred on the table.
        let b = p.boxes(&v)[0];
        assert!(((b.min[0] + b.max[0]) / 2.0 - 375.0).abs() < 1e-9);
        assert!(((b.min[1] + b.max[1]) / 2.0 - 200.0).abs() < 1e-9);
        assert!(b.min[2].abs() < 1e-9 && p.warnings.is_empty());
    }

    #[test]
    fn two_vises_stand_in_a_line_and_one_can_be_moved_on_its_own() {
        let v = wabeco_40592();
        // 17: two in a line, 100 mm apart, the whole line in the middle of the table.
        let f = FixtureSetup { count: 2, gap: 100.0, ..FixtureSetup::new(&v.key) };
        let p = place(&v, &f, [400.0, 60.0, 10.0], TABLE);
        assert_eq!(p.vises.len(), 2);
        assert!((p.x - 237.0).abs() < 1e-9, "{p:?}");
        assert!((p.vises[1][0] - p.vises[0][0] - 188.0).abs() < 1e-9, "{:?}", p.vises);
        assert!((p.vises[1][1] - p.vises[0][1]).abs() < 1e-9);
        // The plate sits in the middle of the line and in both vises; 6 boxes (3 per vise).
        assert!(((p.stock_min[0] + p.stock_max[0]) / 2.0 - 375.0).abs() < 1e-9);
        assert_eq!(p.boxes(&v).len(), 6);
        assert!(p.warnings.is_empty(), "{:?}", p.warnings);
        // The second one moved by hand: only it moves, and it says the jaws are not in line.
        let g = FixtureSetup { moved: vec![[30.0, 5.0]], ..f.clone() };
        let q = place(&v, &g, [400.0, 60.0, 10.0], TABLE);
        assert_eq!(q.vises[0], p.vises[0]);
        assert!((q.vises[1][0] - p.vises[1][0] - 30.0).abs() < 1e-9 && (q.vises[1][1] - p.vises[1][1] - 5.0).abs() < 1e-9);
        assert!(q.warnings.iter().any(|w| w.contains("Schraubstock 2 steht in Y versetzt")), "{:?}", q.warnings);
        // A short stock does not reach into the second vise.
        let r = place(&v, &f, [80.0, 60.0, 10.0], TABLE);
        assert!(r.warnings.iter().any(|w| w.contains("nicht bis in Schraubstock")), "{:?}", r.warnings);
        // Older files: no count = one vise, as before.
        let one = FixtureSetup { count: 0, ..FixtureSetup::new(&v.key) };
        assert_eq!(place(&v, &one, [100.0, 60.0, 30.0], TABLE).vises.len(), 1);
    }

    #[test]
    fn the_measures_go_from_the_table_edges_to_the_vise_edges() {
        let v = wabeco_40592();
        let f = FixtureSetup { x: Some(120.0), y: Some(50.0), ..FixtureSetup::new(&v.key) };
        let p = place(&v, &f, [100.0, 60.0, 30.0], TABLE);
        let all = p.boxes(&v);
        let left = all.iter().map(|b| b.min[0]).fold(f64::MAX, f64::min);
        let front = all.iter().map(|b| b.min[1]).fold(f64::MAX, f64::min);
        assert!((left - 120.0).abs() < 1e-9, "links {left}");
        assert!((front - 50.0).abs() < 1e-9, "vorne {front}");
        // Fixed jaw at the back, loose jaw in front of it.
        assert!(all[1].min[1] > all[2].max[1]);
    }

    #[test]
    fn the_stock_lies_on_the_fixed_jaw_flush_on_top_and_the_jaw_closes() {
        let v = wabeco_40592();
        let p = place(&v, &FixtureSetup::new(&v.key), [100.0, 60.0, 30.0], TABLE);
        // Back face on the fixed jaw's face.
        assert!((p.stock_max[1] - p.vise_origin[1]).abs() < 1e-9);
        // Top flush with the jaws (85 above the table), parallels of 10 under 30 mm stock.
        assert!((p.stock_max[2] - 85.0).abs() < 1e-9 && (p.parallels - 10.0).abs() < 1e-9, "{p:?}");
        // Middle in X.
        assert!(((p.stock_min[0] + p.stock_max[0]) / 2.0 - 375.0).abs() < 1e-9);
        // Loose jaw face on the stock's front face.
        let jaw = p.boxes(&v)[2];
        assert!((jaw.max[1] - p.stock_min[1]).abs() < 1e-9);
        assert!((p.open - 60.0).abs() < 1e-9 && p.warnings.is_empty());
    }

    #[test]
    fn overhang_shift_tall_stock_and_too_wide() {
        let v = wabeco_40592();
        let f = FixtureSetup { overhang: 5.0, shift_x: -20.0, ..FixtureSetup::new(&v.key) };
        let p = place(&v, &f, [100.0, 60.0, 30.0], TABLE);
        assert!((p.stock_max[2] - 90.0).abs() < 1e-9 && (p.parallels - 15.0).abs() < 1e-9);
        assert!(((p.stock_min[0] + p.stock_max[0]) / 2.0 - 355.0).abs() < 1e-9);
        // Taller than jaws: on the floor, sticks out.
        let p = place(&v, &FixtureSetup::new(&v.key), [100.0, 60.0, 50.0], TABLE);
        assert!(p.parallels.abs() < 1e-9 && (p.stock_max[2] - 95.0).abs() < 1e-9);
        // Too wide.
        let p = place(&v, &FixtureSetup::new(&v.key), [100.0, 130.0, 30.0], TABLE);
        assert!(p.warnings.iter().any(|w| w.contains("zu breit")), "{:?}", p.warnings);
        // Off the table.
        let f = FixtureSetup { x: Some(700.0), ..FixtureSetup::new(&v.key) };
        assert!(place(&v, &f, [10.0, 10.0, 10.0], TABLE).warnings.iter().any(|w| w.contains("über den Tisch")));
    }

    #[test]
    fn distance_blocks_from_the_floor_set_the_stock_height() {
        let v = wabeco_40592();
        // JAK's sketch: blocks 15, stock 30 → 25 in the jaws, 5 above them.
        let f = FixtureSetup { blocks: Some(15.0), ..FixtureSetup::new(&v.key) };
        let p = place(&v, &f, [100.0, 60.0, 30.0], TABLE);
        assert!((p.parallels - 15.0).abs() < 1e-9 && (p.clamped - 25.0).abs() < 1e-9 && (p.overhang - 5.0).abs() < 1e-9, "{p:?}");
        assert!((p.stock_min[2] - (45.0 + 15.0)).abs() < 1e-9 && p.warnings.is_empty());
        // No blocks: on the floor.
        let f = FixtureSetup { blocks: Some(0.0), ..FixtureSetup::new(&v.key) };
        let p = place(&v, &f, [100.0, 60.0, 30.0], TABLE);
        assert!(p.parallels.abs() < 1e-9 && (p.overhang + 10.0).abs() < 1e-9);
        // Too high blocks: barely held, then not at all.
        let f = FixtureSetup { blocks: Some(37.0), ..FixtureSetup::new(&v.key) };
        assert!(place(&v, &f, [100.0, 60.0, 30.0], TABLE).warnings.iter().any(|w| w.contains("nur 3 mm gespannt")));
        let f = FixtureSetup { blocks: Some(45.0), ..FixtureSetup::new(&v.key) };
        assert!(place(&v, &f, [100.0, 60.0, 30.0], TABLE).warnings.iter().any(|w| w.contains("nicht gespannt")));
        assert!((flush_blocks(&v, 30.0) - 10.0).abs() < 1e-9 && flush_blocks(&v, 50.0) == 0.0);
    }

    #[test]
    fn cylinders_against_boxes() {
        let b = Aabb { min: [0.0, 0.0, 0.0], max: [10.0, 10.0, 10.0] };
        assert!(b.hits_cylinder(5.0, 5.0, 1.0, 5.0, 20.0));
        assert!(b.hits_cylinder(12.0, 5.0, 2.5, 5.0, 20.0));
        assert!(!b.hits_cylinder(12.0, 5.0, 1.5, 5.0, 20.0));
        assert!(!b.hits_cylinder(5.0, 5.0, 3.0, 10.5, 20.0));
        // Corner: distance √2·2 ≈ 2.83.
        assert!(!b.hits_cylinder(12.0, 12.0, 2.8, 0.0, 5.0));
        assert!(b.hits_cylinder(12.0, 12.0, 2.9, 0.0, 5.0));
    }

    #[test]
    fn the_simulation_reports_the_tool_running_into_the_vise() {
        use crate::stocksim::{SimCutter, ZMap};
        use crate::Stock;
        let stock = Stock { min: [0.0, 0.0, -20.0], max: [60.0, 40.0, 0.0] };
        let mut z = ZMap::new(&stock, 0.5, 100_000, None);
        // A jaw right behind the stock, as high as its top.
        z.fixture = vec![Aabb { min: [-10.0, 40.0, -30.0], max: [70.0, 80.0, 0.0] }];
        let tool = crate::ToolLibrary::standard(4150.0).tools.into_iter().find(|t| t.kind == crate::ToolKind::FlatEndMill && (t.diameter - 10.0).abs() < 1e-9).expect("Schaftfräser Ø10");
        let c = SimCutter::of(&tool);
        assert_eq!(z.fixture_problem(&c, [30.0, 20.0, -5.0]), None);
        assert_eq!(z.fixture_problem(&c, [30.0, 38.0, -5.0]), Some("Werkzeug berührt Spannmittel"));
        assert_eq!(z.fixture_problem(&c, [30.0, 60.0, 1.0]), None);
    }
}

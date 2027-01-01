//! 28 (JAK, „sehr tolle Idee“): die Bilder im Einrichteblatt – die Spannung von der Seite und
//! von oben und das Teil schräg, mit dem Nullpunkt. Alles in Werkstück-Koordinaten und aus
//! denselben Zahlen wie Prüfung und Simulation.

use std::fmt::Write as _;

use crate::checklist::mm;
use crate::fixture::{Aabb, Placement, Vise};
use crate::picture::{self, Shot};
use crate::program::Setup;
use crate::surface::TriMesh;

const JAW: &str = "#a9b4c2";
const BASE: &str = "#c9d0d9";
const BLOCK: &str = "#f0a92e";
const STOCK: &str = "#cfe3fb";
const RED: &str = "#d21f1f";
/// How much of a jaw is shown, mm.
const JAW_SHOWN: f64 = 30.0;

/// Where a setup's vise and stock are, in work coordinates.
pub struct Scene<'a> {
    setup: &'a Setup,
    /// One box per part.
    stocks: Vec<Aabb>,
    vise: Option<Clamped>,
    /// Deepest cut (Z).
    deepest: Option<f64>,
    model: Option<&'a TriMesh>,
}

struct Clamped {
    boxes: Vec<Aabb>,
    /// Top of the floor between the jaws (Z).
    floor: f64,
    parallels: f64,
}

pub(crate) fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

impl<'a> Scene<'a> {
    /// `sunk`: see [`crate::program::Computed::sunk`].
    pub fn new(setup: &'a Setup, place: Option<(&Placement, &Vise)>, sunk: f64, deepest: Option<f64>, model: Option<&'a TriMesh>) -> Self {
        let one = setup.one_stock();
        let low = one.min[2] + sunk;
        let places = setup.laid_out().map_or_else(|| vec![[0.0; 2]], crate::multi::Parts::places);
        let stocks = places
            .iter()
            .map(|d| Aabb { min: [one.min[0] + d[0], one.min[1] + d[1], low], max: [one.max[0] + d[0], one.max[1] + d[1], one.max[2]] })
            .collect();
        let vise = place.map(|(p, v)| {
            let to_work = [setup.stock.min[0] - p.stock_min[0], setup.stock.min[1] - p.stock_min[1], low - p.stock_min[2]];
            Clamped { boxes: p.boxes(v).into_iter().map(|b| b.moved(to_work)).collect(), floor: p.vise_origin[2] + to_work[2], parallels: p.parallels }
        });
        Scene { setup, stocks, vise, deepest, model }
    }

    /// The box around all stocks.
    fn around(&self) -> Aabb {
        let first = self.stocks[0];
        self.stocks.iter().fold(first, |a, b| Aabb {
            min: std::array::from_fn(|k| a.min[k].min(b.min[k])),
            max: std::array::from_fn(|k| a.max[k].max(b.max[k])),
        })
    }

    /// Von rechts gesehen: links ist vorne.
    pub fn side(&self) -> String {
        let all = self.around();
        let mut lo = [all.min[1], all.min[2]];
        let mut hi = [all.max[1], all.max[2]];
        if let Some(v) = &self.vise {
            lo = [lo[0] - JAW_SHOWN, v.floor];
            hi = [hi[0] + JAW_SHOWN, v.boxes.iter().fold(hi[1], |z, b| z.max(b.max[2]))];
        } else {
            let air = 0.12 * (hi[0] - lo[0]);
            (lo[0], hi[0]) = (lo[0] - air, hi[0] + air);
        }
        // Der Nullpunkt gehört ins Bild, auch wenn er neben dem Rohteil liegt.
        for (k, z) in [0.0, 0.0].into_iter().enumerate() {
            lo[k] = lo[k].min(z);
            hi[k] = hi[k].max(z);
        }
        lo[1] = self.deepest.map_or(lo[1], |z| lo[1].min(z));
        let mut p = Paper::new(lo, hi, 470.0, 220.0, 40.0, 30.0);
        let ground = self.vise.as_ref().map_or(self.stocks[0].min[2], |v| v.floor);
        if let Some(v) = &self.vise {
            for b in &v.boxes {
                p.rect([b.min[1], b.min[2]], [b.max[1], b.max[2]], if b.max[2] > v.floor + 0.01 { JAW } else { BASE });
            }
        }
        p.strip(ground);
        let mut rows: Vec<&Aabb> = Vec::new();
        for s in &self.stocks {
            if rows.iter().all(|r| (r.min[1] - s.min[1]).abs() > 0.01) {
                rows.push(s);
            }
        }
        for s in &rows {
            if let Some(v) = self.vise.as_ref().filter(|v| v.parallels > 0.05) {
                let w = ((s.max[1] - s.min[1]) / 4.0).min(8.0);
                for y in [s.min[1], s.max[1] - w] {
                    p.rect([y, v.floor], [y + w, v.floor + v.parallels], BLOCK);
                }
            }
            p.rect([s.min[1], s.min[2]], [s.max[1], s.max[2]], STOCK);
        }
        if let Some(shot) = self.model.and_then(|m| picture::shot(m, &picture::SIDE)) {
            for s in &rows {
                p.image(&shot, [s.min[1] - self.stocks[0].min[1], 0.0], 0.55);
            }
        }
        let s = &self.stocks[0];
        let size = [s.max[0] - s.min[0], s.max[1] - s.min[1], s.max[2] - s.min[2]];
        let middle = (s.min[1] + s.max[1]) / 2.0;
        // Die Schrift steht dort im Rohteil, wo neben der Linie mehr Platz ist.
        let line = self.deepest.filter(|z| *z > s.min[2] && *z < s.max[2]).unwrap_or(s.min[2]);
        let (below, above) = (line - s.min[2], s.max[2] - line);
        let (z, room) = if below > above { (s.min[2] + below / 2.0, below) } else { (line + above / 2.0, above) };
        let label = format!("Rohteil {} × {} × {}", mm(size[0]), mm(size[1]), mm(size[2]));
        if room * p.scale > 18.0 && size[1] * p.scale > 8.0 * label.chars().count() as f64 {
            p.text([middle, z], [0.0, 5.0], "middle", "#123", &label);
        }
        if let Some(v) = &self.vise {
            let blocks = format!("Distanzblöcke {} mm", mm(v.parallels));
            let gap = size[1] - 2.0 * (size[1] / 4.0).min(8.0);
            if v.parallels <= 0.05 {
                p.note(ground, "middle", "#333", "ohne Distanzblöcke");
            } else if v.parallels * p.scale > 18.0 && gap * p.scale > 8.0 * blocks.chars().count() as f64 {
                p.text([middle, v.floor + v.parallels / 2.0], [0.0, 5.0], "middle", "#8a5a00", &blocks);
            } else {
                p.note(ground, "middle", "#8a5a00", &blocks);
            }
            p.note(ground, "start", "#333", "vorne: lose Backe");
            p.note(ground, "end", "#333", "hinten: feste Backe");
        } else {
            p.note(ground, "start", "#333", "vorne");
            p.note(ground, "end", "#333", "hinten");
            p.note(ground, "middle", "#a40000", "Kein Spannmittel im Setup");
        }
        if let Some(z) = self.deepest {
            p.dashed([lo[0], z], [hi[0], z], RED);
            p.text([hi[0], z], [-4.0, 15.0], "end", RED, &format!("tiefster Punkt Z {}", mm(z)));
        }
        p.zero([0.0, 0.0], &format!("Nullpunkt G{}", self.setup.wcs));
        p.done("Aufspannung von der Seite, links ist vorne")
    }

    /// Von oben gesehen: unten ist vorne.
    pub fn top(&self) -> String {
        let all = self.around();
        let (mut lo, mut hi) = ([all.min[0], all.min[1]], [all.max[0], all.max[1]]);
        let jaws: Vec<Aabb> = self.vise.iter().flat_map(|v| v.boxes.iter().filter(|b| b.max[2] > v.floor + 0.01).copied()).collect();
        if jaws.is_empty() {
            let air = 0.08 * (hi[0] - lo[0]).max(hi[1] - lo[1]);
            (lo, hi) = (lo.map(|c| c - air), hi.map(|c| c + air));
        } else {
            for b in &jaws {
                lo[0] = lo[0].min(b.min[0]);
                hi[0] = hi[0].max(b.max[0]);
            }
            lo[1] -= JAW_SHOWN;
            hi[1] += JAW_SHOWN;
        }
        for k in 0..2 {
            lo[k] = lo[k].min(0.0);
            hi[k] = hi[k].max(0.0);
        }
        let mut p = Paper::new(lo, hi, 330.0, 260.0, 8.0, 8.0);
        for b in &jaws {
            p.rect([b.min[0], b.min[1]], [b.max[0], b.max[1]], JAW);
        }
        let shot = self.model.and_then(|m| picture::shot(m, &picture::TOP));
        for (i, s) in self.stocks.iter().enumerate() {
            p.rect([s.min[0], s.min[1]], [s.max[0], s.max[1]], STOCK);
            if let Some(shot) = &shot {
                p.image(shot, [s.min[0] - self.stocks[0].min[0], s.min[1] - self.stocks[0].min[1]], 1.0);
            }
            if self.stocks.len() > 1 {
                p.text([(s.min[0] + s.max[0]) / 2.0, (s.min[1] + s.max[1]) / 2.0], [0.0, 5.0], "middle", "#123", &format!("Teil {}", i + 1));
            }
        }
        if !jaws.is_empty() {
            let x = (lo[0] + hi[0]) / 2.0;
            p.text([x, hi[1]], [0.0, 18.0], "middle", "#333", "feste Backe (hinten)");
            p.text([x, lo[1]], [0.0, -8.0], "middle", "#333", "lose Backe (vorne)");
        }
        p.arrow([0.0, 0.0], [1.0, 0.0], "X");
        p.arrow([0.0, 0.0], [0.0, 1.0], "Y");
        p.zero([0.0, 0.0], "");
        p.done("Aufspannung von oben, unten ist vorne")
    }

    /// Das fertige Teil schräg im Rohteil. `None` ohne Modell.
    pub fn part(&self) -> Option<String> {
        let view = picture::corner();
        let shot = picture::shot(self.model?, &view)?;
        let s = &self.stocks[0];
        let corner = |i: usize| view.at(std::array::from_fn(|k| if i >> k & 1 == 0 { s.min[k] } else { s.max[k] }));
        let (mut lo, mut hi) = (shot.min, [shot.min[0] + shot.size[0], shot.min[1] + shot.size[1]]);
        for q in (0..8).map(corner).chain([[0.0; 2]]) {
            for k in 0..2 {
                lo[k] = lo[k].min(q[k]);
                hi[k] = hi[k].max(q[k]);
            }
        }
        let mut p = Paper::new(lo, hi, 330.0, 260.0, 26.0, 8.0);
        // Hinter dem Teil die Kanten der hinteren linken unteren Ecke, davor die übrigen.
        let edges: Vec<(usize, usize)> = (0..8).flat_map(|i| (0..3).filter(move |k| i >> k & 1 == 0).map(move |k| (i, i | 1 << k))).collect();
        let hidden = |(i, j): (usize, usize)| {
            // x klein, y groß, z klein liegt am weitesten hinten.
            let far = 0b010;
            i == far || j == far
        };
        for e in edges.iter().filter(|e| hidden(**e)) {
            p.dashed(corner(e.0), corner(e.1), "#7d9cc4");
        }
        p.image(&shot, [0.0; 2], 1.0);
        for e in edges.iter().filter(|e| !hidden(**e)) {
            p.dashed(corner(e.0), corner(e.1), "#7d9cc4");
        }
        for (axis, name) in [([1.0, 0.0, 0.0], "X"), ([0.0, 1.0, 0.0], "Y"), ([0.0, 0.0, 1.0], "Z")] {
            p.arrow([0.0; 2], view.at(axis), name);
        }
        p.zero([0.0; 2], "");
        Some(p.done("Das fertige Teil im Rohteil"))
    }
}

/// An SVG in the making; places in mm, Y up.
struct Paper {
    svg: String,
    lo: [f64; 2],
    hi: [f64; 2],
    scale: f64,
    /// Drawing size and the margins above and below it, pixels.
    size: [f64; 2],
    above: f64,
    below: f64,
}

/// Side margin, pixels.
const LEFT: f64 = 8.0;

impl Paper {
    fn new(lo: [f64; 2], hi: [f64; 2], width: f64, height: f64, above: f64, below: f64) -> Paper {
        let span = [(hi[0] - lo[0]).max(1e-6), (hi[1] - lo[1]).max(1e-6)];
        let scale = ((width - 2.0 * LEFT) / span[0]).min(height / span[1]);
        Paper { svg: String::new(), lo, hi, scale, size: [span[0] * scale, span[1] * scale], above, below }
    }

    fn at(&self, p: [f64; 2]) -> [f64; 2] {
        [LEFT + (p[0] - self.lo[0]) * self.scale, self.above + (self.hi[1] - p[1]) * self.scale]
    }

    /// A filled box, cut off at the edge of the paper.
    fn rect(&mut self, min: [f64; 2], max: [f64; 2], fill: &str) {
        let a = self.at([min[0].max(self.lo[0]), max[1].min(self.hi[1])]);
        let b = self.at([max[0].min(self.hi[0]), min[1].max(self.lo[1])]);
        if b[0] - a[0] > 0.05 && b[1] - a[1] > 0.05 {
            let _ = write!(self.svg, r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="{fill}" stroke="#44505e"/>"##, a[0], a[1], b[0] - a[0], b[1] - a[1]);
        }
    }

    /// The band below the ground at `z`, for notes.
    fn strip(&mut self, z: f64) {
        let a = self.at([self.lo[0], z]);
        let h = self.above + self.size[1] + self.below - a[1];
        let _ = write!(self.svg, r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="{BASE}" stroke="#44505e"/>"##, a[0], a[1], self.size[0], h - 1.0);
    }

    fn image(&mut self, shot: &Shot, moved: [f64; 2], opacity: f64) {
        let a = self.at([shot.min[0] + moved[0], shot.min[1] + shot.size[1] + moved[1]]);
        let _ = write!(
            self.svg,
            r#"<image x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" opacity="{opacity}" preserveAspectRatio="none" href="{}"/>"#,
            a[0],
            a[1],
            shot.size[0] * self.scale,
            shot.size[1] * self.scale,
            shot.address
        );
    }

    fn write(&mut self, x: f64, y: f64, anchor: &str, color: &str, text: &str) {
        let _ = write!(self.svg, r#"<text x="{x:.1}" y="{y:.1}" text-anchor="{anchor}" fill="{color}">{}</text>"#, esc(text));
    }

    /// `text` at a place, moved by `by` pixels.
    fn text(&mut self, p: [f64; 2], by: [f64; 2], anchor: &str, color: &str, text: &str) {
        let a = self.at(p);
        self.write(a[0] + by[0], a[1] + by[1], anchor, color, text);
    }

    /// `text` in the [`Paper::strip`].
    fn note(&mut self, ground: f64, anchor: &str, color: &str, text: &str) {
        let x = match anchor {
            "start" => LEFT + 8.0,
            "end" => LEFT + self.size[0] - 8.0,
            _ => LEFT + self.size[0] / 2.0,
        };
        let y = (self.at([0.0, ground])[1] + self.above + self.size[1] + self.below) / 2.0 + 4.0;
        self.write(x, y, anchor, color, text);
    }

    fn dashed(&mut self, a: [f64; 2], b: [f64; 2], color: &str) {
        let (a, b) = (self.at(a), self.at(b));
        let _ = write!(self.svg, r#"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="{color}" stroke-width="1.4" stroke-dasharray="6 4"/>"#, a[0], a[1], b[0], b[1]);
    }

    /// An axis from `p` in `direction` (a unit, shortened when it points at the viewer).
    fn arrow(&mut self, p: [f64; 2], direction: [f64; 2], name: &str) {
        const LONG: f64 = 40.0;
        let a = self.at(p);
        let l = (direction[0].powi(2) + direction[1].powi(2)).sqrt();
        if l < 1e-6 {
            return;
        }
        let d = [direction[0] / l, -direction[1] / l];
        let tip = [a[0] + d[0] * LONG * l, a[1] + d[1] * LONG * l];
        let wing = |side: f64| [tip[0] - 9.0 * d[0] - side * 4.0 * d[1], tip[1] - 9.0 * d[1] + side * 4.0 * d[0]];
        let (w1, w2) = (wing(1.0), wing(-1.0));
        let _ = write!(
            self.svg,
            r#"<path d="M{:.1} {:.1}L{:.1} {:.1}" stroke="{RED}" stroke-width="2.4"/><path d="M{:.1} {:.1}L{:.1} {:.1}L{:.1} {:.1}Z" fill="{RED}"/>"#,
            a[0], a[1], tip[0], tip[1], tip[0], tip[1], w1[0], w1[1], w2[0], w2[1]
        );
        self.write(tip[0] + 9.0 * d[0] + 9.0 * d[1].abs(), tip[1] + 9.0 * d[1] - 9.0 * d[0].abs() + 5.0, "middle", RED, name);
    }

    /// The red dot of the zero point.
    fn zero(&mut self, p: [f64; 2], text: &str) {
        let a = self.at(p);
        let _ = write!(self.svg, r##"<circle cx="{:.1}" cy="{:.1}" r="6.5" fill="{RED}" stroke="#fff" stroke-width="1.6"/>"##, a[0], a[1]);
        if !text.is_empty() {
            let left = a[0] < LEFT + self.size[0] / 2.0;
            // Über allem anderen, mit einem Strich zum Punkt.
            let y = 18.0;
            let _ = write!(self.svg, r#"<line x1="{0:.1}" y1="{1:.1}" x2="{0:.1}" y2="{2:.1}" stroke="{RED}" stroke-width="1.4"/>"#, a[0], a[1] - 6.0, y + 6.0);
            self.write(if left { a[0] - 6.0 } else { a[0] + 6.0 }, y, if left { "start" } else { "end" }, RED, text);
        }
    }

    fn done(self, title: &str) -> String {
        let (w, h) = (self.size[0] + 2.0 * LEFT, self.above + self.size[1] + self.below);
        format!(r#"<svg viewBox="0 0 {w:.1} {h:.1}" role="img" aria-label="{0}" style="max-width:{w:.0}px"><title>{0}</title>{1}</svg>"#, esc(title), self.svg)
    }
}

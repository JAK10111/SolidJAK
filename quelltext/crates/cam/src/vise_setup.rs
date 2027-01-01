//! 27 (JAK): einen eigenen Schraubstock Schritt für Schritt einrichten.
//!
//! Aus einem beliebigen Modell (STEP vom Hersteller oder selbst gezeichnet) wird mit vier
//! Klicks ein [`Vise`]: Spannfläche der festen Backe, Auflage, Spannfläche der losen Backe, und
//! die größte Öffnung. Jeder Klick wird geprüft; passt die Fläche nicht, sagt eine Meldung, was
//! an ihr nicht stimmt und welche gemeint ist. Wie der Schraubstock im Modell liegt, ist egal.

use crate::fixture::{Aabb, Vise, de_mm};
use crate::toolpath::P3;

/// Das Modell als Dreiecke: je Dreieck die Fläche, je Fläche ihr Körper.
#[derive(Clone, Debug, Default)]
pub struct Shape {
    pub tris: Vec<[P3; 3]>,
    /// Je Dreieck die Nummer seiner Fläche.
    pub face: Vec<u32>,
    /// Je Fläche die Nummer ihres Körpers.
    pub body: Vec<u32>,
    /// Namen der Körper.
    pub names: Vec<String>,
}

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: P3, b: P3) -> P3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn unit(a: P3) -> Option<P3> {
    let l = dot(a, a).sqrt();
    (l > 1e-12).then(|| [a[0] / l, a[1] / l, a[2] / l])
}

/// Eine ebene Fläche des Modells.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    /// Nach außen, vom Material weg.
    pub normal: P3,
    /// Abstand vom Ursprung längs der Normalen.
    pub d: f64,
    pub area: f64,
}

/// So groß muss eine Spannfläche oder Auflage mindestens sein, mm².
const SMALLEST: f64 = 25.0;

impl Shape {
    /// Alle Ecken der Fläche `f`.
    fn corners(&self, f: u32) -> impl Iterator<Item = P3> + '_ {
        self.tris.iter().zip(&self.face).filter(move |(_, g)| **g == f).flat_map(|(t, _)| *t)
    }

    /// Die Fläche `f`, wenn sie eben ist.
    pub fn plane(&self, f: u32) -> Option<Plane> {
        let mut sum = [0.0; 3];
        for (t, _) in self.tris.iter().zip(&self.face).filter(|(_, g)| **g == f) {
            let n = cross(sub(t[1], t[0]), sub(t[2], t[0]));
            (0..3).for_each(|k| sum[k] += n[k] / 2.0);
        }
        let area = dot(sum, sum).sqrt();
        let normal = unit(sum)?;
        let (lo, hi) = self.corners(f).map(|p| dot(p, normal)).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| (a.min(x), b.max(x)));
        (hi - lo < 0.02).then_some(Plane { normal, d: (lo + hi) / 2.0, area })
    }

    fn body_of(&self, f: u32) -> Option<u32> {
        self.body.get(f as usize).copied()
    }

    /// Von wo bis wo die Fläche `f` längs `u` reicht.
    fn span(&self, f: u32, u: P3) -> (f64, f64) {
        self.corners(f).map(|p| dot(p, u)).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| (a.min(x), b.max(x)))
    }

    /// Das nächste Dreieck, das der Strahl von `from` in Richtung `dir` trifft: seine Fläche und
    /// der Abstand. Rückseiten und was hinter `from` liegt zählen nicht.
    pub fn hit(&self, from: P3, dir: P3) -> Option<(u32, f64)> {
        let mut best: Option<(u32, f64)> = None;
        for (t, f) in self.tris.iter().zip(&self.face) {
            let (e1, e2) = (sub(t[1], t[0]), sub(t[2], t[0]));
            let p = cross(dir, e2);
            let det = dot(e1, p);
            if det < 1e-12 {
                continue;
            }
            let s = sub(from, t[0]);
            let u = dot(s, p) / det;
            let q = cross(s, e1);
            let v = dot(dir, q) / det;
            let k = dot(e2, q) / det;
            if u >= -1e-9 && v >= -1e-9 && u + v <= 1.0 + 1e-9 && k > 0.0 && best.is_none_or(|(_, b)| k < b) {
                best = Some((*f, k));
            }
        }
        best
    }
}

/// Die Schritte in ihrer Reihenfolge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Step {
    /// Spannfläche der festen Backe anklicken.
    #[default]
    Fixed,
    /// Auflage (Spannboden) anklicken.
    Floor,
    /// Spannfläche der losen Backe anklicken.
    Loose,
    /// Was sich mit der losen Backe bewegt; größte Öffnung.
    Opening,
}

/// Was schon angeklickt ist.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picks {
    pub fixed: Option<u32>,
    pub floor: Option<u32>,
    pub loose: Option<u32>,
    /// Körper, die sich mit der losen Backe bewegen.
    pub moving: Vec<u32>,
}

/// Die Lage des Schraubstocks im Modell: Achsen und Ursprung des Schraubstock-Bezugs
/// (siehe [`crate::fixture`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// Längs der Backenbewegung, von der festen zur losen Backe.
    pub x: P3,
    /// Quer, längs der Backen.
    pub y: P3,
    /// Nach oben.
    pub z: P3,
    pub origin: P3,
}

impl Frame {
    pub fn local(&self, p: P3) -> P3 {
        let q = sub(p, self.origin);
        [dot(q, self.x), dot(q, self.y), dot(q, self.z)]
    }
}

impl Picks {
    /// Was als Nächstes anzuklicken ist.
    pub fn step(&self) -> Step {
        match (self.fixed, self.floor, self.loose) {
            (None, ..) => Step::Fixed,
            (_, None, _) => Step::Floor,
            (_, _, None) => Step::Loose,
            _ => Step::Opening,
        }
    }

    /// Einen Schritt zurück.
    pub fn back(&mut self) {
        if self.loose.take().is_some() {
            self.moving.clear();
        } else if self.floor.take().is_none() {
            self.fixed = None;
        }
    }

    /// Den Klick auf Fläche `f` für den nächsten Schritt prüfen und merken. Der Fehler sagt, was
    /// nicht stimmt und welche Fläche gemeint ist.
    pub fn click(&mut self, shape: &Shape, f: u32) -> Result<(), String> {
        let step = self.step();
        if step == Step::Opening {
            return self.toggle(shape, f);
        }
        let p = shape.plane(f).ok_or(match step {
            Step::Floor => "Diese Fläche ist gebogen. Die Auflage ist eben: die Fläche, auf der das Teil oder die Distanzblöcke liegen.",
            _ => "Diese Fläche ist gebogen. Eine Spannfläche ist eben: die Fläche der Backe, die das Teil berührt.",
        })?;
        if p.area < SMALLEST {
            return Err(format!("Diese Fläche ist nur {} mm² groß, vermutlich eine Fase oder Kante. Bitte die große Fläche daneben anklicken.", de_mm(p.area)));
        }
        if [self.fixed, self.floor].contains(&Some(f)) {
            return Err("Diese Fläche ist schon vergeben. Bitte eine andere anklicken.".into());
        }
        match step {
            Step::Fixed => self.fixed = Some(f),
            Step::Floor => {
                self.check_floor(shape, f, &p)?;
                self.floor = Some(f);
            }
            Step::Loose => {
                self.check_loose(shape, f, &p)?;
                self.loose = Some(f);
                self.moving = self.suggest(shape, f);
            }
            Step::Opening => {}
        }
        Ok(())
    }

    fn check_floor(&self, shape: &Shape, f: u32, p: &Plane) -> Result<(), String> {
        let Some((jaw, jaw_face)) = self.fixed.and_then(|j| Some((shape.plane(j)?, j))) else { return Err("Erst die feste Backe anklicken.".into()) };
        let c = dot(p.normal, jaw.normal);
        if c > 0.99 {
            return Err("Diese Fläche steht genauso wie die feste Backe. Die Auflage liegt quer dazu, unten zwischen den Backen.".into());
        }
        if c < -0.99 {
            return Err("Das ist eine Backenfläche, sie steht der festen Backe gegenüber. Erst kommt die Auflage: die Fläche unten zwischen den Backen.".into());
        }
        if c.abs() > 0.01 {
            return Err("Diese Fläche steht schräg zur festen Backe. Die Auflage steht genau rechtwinklig zu ihr.".into());
        }
        let (low, high) = shape.span(jaw_face, p.normal);
        if high < p.d + 1.0 {
            return Err(if low < p.d - 1.0 && (p.d - high).abs() < 1.0 {
                "Das ist die Oberseite einer Backe. Gemeint ist die Fläche darunter, auf der das Teil oder die Distanzblöcke liegen.".into()
            } else {
                "Von dieser Fläche aus zeigt die feste Backe nach unten. Vielleicht ist es die Unterseite oder die Oberseite: gemeint ist die Fläche unten zwischen den Backen.".into()
            });
        }
        // Seitenfläche: die Backe reicht auf beiden Seiten gleich weit? Dann gibt es davor nichts.
        let (_, front) = shape.span(f, jaw.normal);
        if front < jaw.d + 1.0 {
            return Err("Diese Fläche liegt hinter der festen Backe. Gemeint ist die Fläche davor, zwischen den Backen.".into());
        }
        Ok(())
    }

    fn check_loose(&self, shape: &Shape, f: u32, p: &Plane) -> Result<(), String> {
        let (Some(jaw), Some(floor)) = (self.fixed.and_then(|j| shape.plane(j)), self.floor.and_then(|j| shape.plane(j))) else {
            return Err("Erst feste Backe und Auflage anklicken.".into());
        };
        let c = dot(p.normal, jaw.normal);
        if c > 0.99 {
            return Err("Diese Fläche zeigt in dieselbe Richtung wie die feste Backe. Gemeint ist die Fläche gegenüber: die der losen Backe, die das Teil berührt.".into());
        }
        if c > -0.999 {
            return Err("Diese Fläche steht der festen Backe nicht genau gegenüber. Gemeint ist die Spannfläche der losen Backe.".into());
        }
        // Beide Normalen zeigen aufeinander zu: die lose steht bei −d.
        if -p.d < jaw.d - 0.01 {
            return Err("Diese Fläche liegt hinter der festen Backe. Gemeint ist die Spannfläche der losen Backe davor.".into());
        }
        let (_, high) = shape.span(f, floor.normal);
        if high < floor.d + 1.0 {
            return Err("Diese Fläche liegt unter der Auflage. Gemeint ist die Spannfläche der losen Backe darüber.".into());
        }
        Ok(())
    }

    /// Was sich mit der losen Backe bewegt, als Vorschlag: ihr Körper und jeder, der ganz hinter
    /// ihrer Spannfläche liegt und über die Auflage reicht (Trägerblock, Schrauben).
    fn suggest(&self, shape: &Shape, loose: u32) -> Vec<u32> {
        let (own, still) = (shape.body_of(loose), [self.fixed, self.floor].map(|f| f.and_then(|f| shape.body_of(f))));
        if own.is_none() || own == still[0] {
            return Vec::new();
        }
        let (Some(fr), Some(open)) = (self.frame(shape), self.drawn_open(shape)) else { return own.into_iter().collect() };
        let mut reach = vec![(f64::INFINITY, f64::NEG_INFINITY); shape.names.len()];
        for (t, f) in shape.tris.iter().zip(&shape.face) {
            if let Some(r) = shape.body_of(*f).and_then(|b| reach.get_mut(b as usize)) {
                for q in t.iter().map(|p| fr.local(*p)) {
                    *r = (r.0.min(q[0]), r.1.max(q[2]));
                }
            }
        }
        (0..shape.names.len() as u32).filter(|b| own == Some(*b) || (!still.contains(&Some(*b)) && reach[*b as usize].0 >= open - 0.02 && reach[*b as usize].1 > 1.0)).collect()
    }

    /// Schritt 4: einen Körper, der sich mit bewegt (Spindel, Bolzen), dazunehmen oder weglassen.
    fn toggle(&mut self, shape: &Shape, f: u32) -> Result<(), String> {
        let Some(b) = shape.body_of(f) else { return Ok(()) };
        if self.fixed.and_then(|j| shape.body_of(j)) == Some(b) {
            return Err("Das gehört zur festen Backe und steht still.".into());
        }
        if self.floor.and_then(|j| shape.body_of(j)) == Some(b) {
            return Err("Das ist das Teil mit der Auflage, es steht still.".into());
        }
        if self.loose.and_then(|j| shape.body_of(j)) == Some(b) {
            return Err("Das ist die lose Backe selbst, sie bewegt sich immer.".into());
        }
        match self.moving.iter().position(|m| *m == b) {
            Some(i) => {
                self.moving.remove(i);
            }
            None => self.moving.push(b),
        }
        Ok(())
    }

    /// Der Schraubstock-Bezug, sobald alle drei Flächen da sind.
    pub fn frame(&self, shape: &Shape) -> Option<Frame> {
        let (jaw_face, floor_face) = (self.fixed?, self.floor?);
        self.loose?;
        let (jaw, floor) = (shape.plane(jaw_face)?, shape.plane(floor_face)?);
        let x = jaw.normal;
        // Genau rechtwinklig, auch wenn das Modell einen Hauch daneben liegt.
        let k = dot(floor.normal, x);
        let z = unit(sub(floor.normal, [x[0] * k, x[1] * k, x[2] * k]))?;
        let y = cross(z, x);
        let (a, b) = shape.span(jaw_face, y);
        let m = (a + b) / 2.0;
        Some(Frame { x, y, z, origin: [0, 1, 2].map(|i| x[i] * jaw.d + y[i] * m + z[i] * floor.d) })
    }

    /// Je Dreieck: bewegt es sich mit der losen Backe?
    pub fn moves(&self, shape: &Shape) -> Vec<bool> {
        let one_piece = self.fixed.and_then(|f| shape.body_of(f)) == self.loose.and_then(|f| shape.body_of(f));
        // Alles in einem Körper: beweglich ist, was hinter der Spannfläche der losen Backe über
        // der Auflage liegt.
        let beyond = one_piece.then(|| Some((self.frame(shape)?, -shape.plane(self.loose?)?.d - shape.plane(self.fixed?)?.d))).flatten();
        shape
            .tris
            .iter()
            .zip(&shape.face)
            .map(|(t, f)| match &beyond {
                Some((fr, open)) => t.iter().map(|p| fr.local(*p)).all(|q| q[0] >= open - 0.02 && q[2] >= -0.02),
                None => shape.body_of(*f).is_some_and(|b| self.moving.contains(&b)),
            })
            .collect()
    }

    /// Wie weit der Schraubstock im Modell offen gezeichnet ist.
    pub fn drawn_open(&self, shape: &Shape) -> Option<f64> {
        Some(-shape.plane(self.loose?)?.d - shape.plane(self.fixed?)?.d)
    }

    /// Der fertige Schraubstock mit der größten Öffnung `max_open` (mm).
    pub fn vise(&self, shape: &Shape, key: &str, name: &str, max_open: f64) -> Result<Vise, String> {
        let (Some(fr), Some(open), Some(jaw), Some(loose)) = (self.frame(shape), self.drawn_open(shape), self.fixed, self.loose) else {
            return Err("Noch nicht alle Flächen angeklickt.".into());
        };
        if !(max_open.is_finite() && max_open >= 1.0 && max_open <= 2000.0) {
            return Err("Größte Öffnung: in mm, wie im Datenblatt oder selbst gemessen.".into());
        }
        if open > max_open + 0.05 {
            return Err(format!("Im Modell stehen die Backen {} mm offen, das ist mehr als die eingetragene größte Öffnung von {} mm.", de_mm(open), de_mm(max_open)));
        }
        let moves = self.moves(shape);
        if !moves.iter().any(|m| *m) {
            return Err("Hinter der losen Backe liegt kein Körper, der sich bewegen kann.".into());
        }
        let local: Vec<[P3; 3]> = shape.tris.iter().map(|t| t.map(|p| fr.local(p))).collect();
        let (mut min, mut max) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for p in local.iter().flatten() {
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        let part = |want: bool| -> Vec<[P3; 3]> { local.iter().zip(&moves).filter(|(_, m)| **m == want).map(|(t, _)| *t).collect() };
        let (still, moving) = (part(false), part(true));
        // Backenhöhe und -breite: was beide Spannflächen gemeinsam haben.
        let floor = dot(fr.origin, fr.z);
        let top = |f: u32| shape.span(f, fr.z).1 - floor;
        let wide = |f: u32| {
            let (a, b) = shape.span(f, fr.y);
            b - a
        };
        let jaw_height = top(jaw).min(top(loose));
        let behind = |tris: &[[P3; 3]], inside: &dyn Fn(f64) -> bool| tris.iter().flatten().filter(|p| p[2] > 0.5 && inside(p[0])).map(|p| p[0]).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| (a.min(x), b.max(x)));
        let fixed_jaw = -behind(&still, &|x| x <= 0.01).0;
        let loose_jaw = behind(&moving, &|x| x >= open - 0.01).1 - open;
        Ok(Vise {
            key: key.into(),
            name: name.into(),
            min,
            max,
            jaw_height,
            jaw_width: wide(jaw).min(wide(loose)),
            fixed_jaw: if fixed_jaw.is_finite() { fixed_jaw.max(0.0) } else { 0.0 },
            loose_jaw: if loose_jaw.is_finite() { loose_jaw.max(0.0) } else { 0.0 },
            max_open,
            drawn_open: open,
            still: boxes(&still, 0.0, jaw_height),
            moving: boxes(&moving, open, jaw_height),
        })
    }
}

/// Kantenlänge der Felder, aus denen die Kästen zusammengesetzt werden, mm.
const CELL: f64 = 1.0;
/// Höchstens so viele Kästen je Hälfte (die Prüfung geht für jede Bewegung alle durch).
const MOST: usize = 60;

/// Die Form von oben als Kästen: jedes Feld so hoch wie die höchste Stelle darin, nach unten
/// voll. Das ist nie kleiner als der Schraubstock. `edge`: hier beginnt ein Feld (die
/// Spannfläche, damit kein Kasten ins Rohteil ragt); `top`: die Backenhöhe bleibt genau.
fn boxes(tris: &[[P3; 3]], edge: f64, top: f64) -> Vec<Aabb> {
    let (mut min, mut max) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in tris.iter().flatten() {
        for k in 0..3 {
            min[k] = min[k].min(p[k]);
            max[k] = max[k].max(p[k]);
        }
    }
    if !min[0].is_finite() {
        return Vec::new();
    }
    // Sehr große Schraubstöcke gröber.
    let cell = CELL.max((max[0] - min[0]).max(max[1] - min[1]) / 600.0);
    let first = |lo: f64, at: f64| at - ((at - lo) / cell - 1e-6).ceil() * cell;
    let (x0, y0) = (first(min[0], edge), first(min[1], 0.0));
    let count = |lo: f64, hi: f64| (((hi - lo) / cell - 1e-6).ceil().max(1.0)) as usize;
    let (nx, ny) = (count(x0, max[0]), count(y0, max[1]));
    let mut high = vec![f64::NEG_INFINITY; nx * ny];
    // Oben ist nur, was nach oben zeigt; offene Modelle ohne solche Flächen ganz nehmen.
    let normal = |t: &[P3; 3]| unit(cross(sub(t[1], t[0]), sub(t[2], t[0]))).unwrap_or([0.0; 3]);
    let ups: Vec<([P3; 3], P3)> = tris.iter().map(|t| (*t, normal(t))).filter(|(_, n)| n[2] > 1e-3).collect();
    for (t, n) in &ups {
        let (mut lo, mut hi, mut peak) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2], f64::NEG_INFINITY);
        for p in t {
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
            peak = peak.max(p[2]);
        }
        const HAIR: f64 = 0.01;
        let range = |lo: f64, hi: f64, o: f64, n: usize| {
            let a = ((lo - o + HAIR) / cell).floor().max(0.0) as usize;
            let b = (((hi - o - HAIR) / cell).floor().max(0.0) as usize).min(n - 1);
            a..=b.max(a).min(n - 1)
        };
        for j in range(lo[1], hi[1], y0, ny) {
            for i in range(lo[0], hi[0], x0, nx) {
                let (a, b) = ([x0 + i as f64 * cell, y0 + j as f64 * cell], [x0 + (i + 1) as f64 * cell, y0 + (j + 1) as f64 * cell]);
                if !touches(t, a, b) {
                    continue;
                }
                // Höchste Stelle der Ebene über dem Feld, nie höher als das Dreieck.
                let at = |x: f64, y: f64| t[0][2] - ((x - t[0][0]) * n[0] + (y - t[0][1]) * n[1]) / n[2];
                let z = at(a[0], a[1]).max(at(a[0], b[1])).max(at(b[0], a[1])).max(at(b[0], b[1])).min(peak);
                let h = &mut high[j * nx + i];
                *h = h.max(z);
            }
        }
    }
    if ups.is_empty() {
        return vec![Aabb { min, max }];
    }
    let mut step = 0.5;
    loop {
        let out = merge(&level(&high, step, top), nx, ny).into_iter().map(|(i, j, w, h, z)| Aabb {
            min: [x0 + i as f64 * cell, y0 + j as f64 * cell, min[2]],
            max: [x0 + (i + w) as f64 * cell, y0 + (j + h) as f64 * cell, z],
        });
        let out: Vec<Aabb> = out.collect();
        if out.len() <= MOST {
            return out;
        }
        step *= 1.5;
        if step > 2000.0 {
            // Kommt bei keinem Schraubstock vor: ein Kasten um alles.
            return vec![Aabb { min, max }];
        }
    }
}

/// Berührt das Dreieck (von oben gesehen) das Feld `a`…`b`? Trennende Achsen.
fn touches(t: &[P3; 3], a: [f64; 2], b: [f64; 2]) -> bool {
    const HAIR: f64 = 0.005;
    let corners = [[a[0], a[1]], [b[0], a[1]], [b[0], b[1]], [a[0], b[1]]];
    (0..3).all(|k| {
        let (p, q) = (t[k], t[(k + 1) % 3]);
        let (nx, ny) = (q[1] - p[1], p[0] - q[0]);
        let l = nx.hypot(ny);
        if l < 1e-12 {
            return true;
        }
        let (nx, ny) = (nx / l, ny / l);
        let range = |v: &mut dyn Iterator<Item = f64>| v.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| (a.min(x), b.max(x)));
        let (t0, t1) = range(&mut t.iter().map(|p| p[0] * nx + p[1] * ny));
        let (c0, c1) = range(&mut corners.iter().map(|p| p[0] * nx + p[1] * ny));
        t1 > c0 + HAIR && c1 > t0 + HAIR
    })
}

/// Fast gleiche Höhen zusammenfassen, immer auf die größte; `top` bleibt eine eigene Stufe.
fn level(high: &[f64], step: f64, top: f64) -> Vec<Option<f64>> {
    let mut all: Vec<f64> = high.iter().copied().filter(|z| z.is_finite()).collect();
    all.sort_by(|a, b| b.total_cmp(a));
    all.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    let mut stairs: Vec<f64> = Vec::new();
    for z in all {
        let new = match stairs.last() {
            None => true,
            Some(s) => s - z > step || (*s > top + 1e-3 && z <= top + 1e-3),
        };
        if new {
            stairs.push(z);
        }
    }
    high.iter().map(|z| z.is_finite().then(|| stairs.iter().copied().rfind(|s| *s >= z - 1e-6)).flatten()).collect()
}

/// Gleich hohe Felder zu möglichst wenigen Rechtecken: (Spalte, Reihe, Breite, Tiefe, Höhe).
fn merge(high: &[Option<f64>], nx: usize, ny: usize) -> Vec<(usize, usize, usize, usize, f64)> {
    let mut left = high.to_vec();
    let mut out = Vec::new();
    for j in 0..ny {
        for i in 0..nx {
            let Some(z) = left[j * nx + i] else { continue };
            let same = |k: usize, l: usize| left[l * nx + k] == Some(z);
            // Erst breit, dann tief, oder umgekehrt: was mehr Fläche gibt.
            let wide = (i..nx).take_while(|k| same(*k, j)).count();
            let deep_of_wide = (j..ny).take_while(|l| (i..i + wide).all(|k| same(k, *l))).count();
            let deep = (j..ny).take_while(|l| same(i, *l)).count();
            let wide_of_deep = (i..nx).take_while(|k| (j..j + deep).all(|l| same(*k, l))).count();
            let (w, h) = if wide * deep_of_wide >= deep * wide_of_deep { (wide, deep_of_wide) } else { (wide_of_deep, deep) };
            for l in j..j + h {
                left[l * nx + i..l * nx + i + w].fill(None);
            }
            out.push((i, j, w, h, z));
        }
    }
    out
}

/// Die Maße für einen Schraubstock ohne Modell.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Measures {
    /// Länge der Backen (quer zur Spannrichtung).
    pub jaw_width: f64,
    /// Von der Auflage bis zur Oberkante der Backen.
    pub jaw_height: f64,
    pub max_open: f64,
    /// Vom Maschinentisch bis zur Auflage.
    pub floor: f64,
    /// Dicke der Backen in Spannrichtung.
    pub fixed_jaw: f64,
    pub loose_jaw: f64,
    /// Ganzer Schraubstock: Länge in Spannrichtung und Breite.
    pub length: f64,
    pub width: f64,
}

impl Measures {
    pub fn vise(&self, key: &str, name: &str) -> Result<Vise, String> {
        for (what, v) in [
            ("Backenbreite", self.jaw_width),
            ("Backenhöhe", self.jaw_height),
            ("Größte Öffnung", self.max_open),
            ("Höhe der Auflage", self.floor),
            ("Dicke der festen Backe", self.fixed_jaw),
            ("Dicke der losen Backe", self.loose_jaw),
            ("Länge", self.length),
            ("Breite", self.width),
        ] {
            if !(v.is_finite() && v > 0.0 && v <= 2000.0) {
                return Err(format!("{what}: mehr als 0 und höchstens 2000 mm"));
            }
        }
        if self.width < self.jaw_width - 1e-6 {
            return Err(format!("Der ganze Schraubstock ist {} mm breit, die Backen {} mm. Die Gesamtbreite ist immer mindestens so groß wie die Backen.", de_mm(self.width), de_mm(self.jaw_width)));
        }
        let least = self.fixed_jaw + self.loose_jaw;
        if self.length < least {
            return Err(format!("Länge: mindestens {} mm (beide Backen zusammen)", de_mm(least)));
        }
        let w = self.width / 2.0;
        Ok(Vise {
            key: key.into(),
            name: name.into(),
            min: [-self.fixed_jaw, -w, -self.floor],
            max: [self.length - self.fixed_jaw, w, self.jaw_height],
            jaw_height: self.jaw_height,
            jaw_width: self.jaw_width,
            fixed_jaw: self.fixed_jaw,
            loose_jaw: self.loose_jaw,
            max_open: self.max_open,
            drawn_open: 0.0,
            still: Vec::new(),
            moving: Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{FixtureSetup, place};

    /// Ein Quader als sechs Flächen des Körpers `body`.
    fn cube(s: &mut Shape, body: u32, a: P3, b: P3, turn: &dyn Fn(P3) -> P3) -> u32 {
        let q = |x: usize, y: usize, z: usize| turn([[a[0], b[0]][x], [a[1], b[1]][y], [a[2], b[2]][z]]);
        // −X, +X, −Y, +Y, −Z, +Z, gegen den Uhrzeigersinn von außen.
        let faces = [
            [q(0, 0, 0), q(0, 0, 1), q(0, 1, 1), q(0, 1, 0)],
            [q(1, 0, 0), q(1, 1, 0), q(1, 1, 1), q(1, 0, 1)],
            [q(0, 0, 0), q(1, 0, 0), q(1, 0, 1), q(0, 0, 1)],
            [q(0, 1, 0), q(0, 1, 1), q(1, 1, 1), q(1, 1, 0)],
            [q(0, 0, 0), q(0, 1, 0), q(1, 1, 0), q(1, 0, 0)],
            [q(0, 0, 1), q(1, 0, 1), q(1, 1, 1), q(0, 1, 1)],
        ];
        let first = s.body.len() as u32;
        for (k, f) in faces.iter().enumerate() {
            s.body.push(body);
            for t in [[f[0], f[1], f[2]], [f[0], f[2], f[3]]] {
                s.tris.push(t);
                s.face.push(first + k as u32);
            }
        }
        first
    }

    const XM: u32 = 0;
    const XP: u32 = 1;
    const YP: u32 = 3;
    const ZM: u32 = 4;
    const ZP: u32 = 5;

    /// Ein Maschinenschraubstock, wie ihn der Hersteller zeichnet: hier liegt er schräg im Raum.
    /// Bett 300 lang, feste Backe 30 dick und 50 hoch, lose 25 dick, 60 offen; Spindel vorne.
    fn example() -> (Shape, [u32; 4]) {
        let turn = |p: P3| {
            // Um Z um 30° gedreht, dann auf die Seite gelegt und verschoben.
            let (s, c) = 30.0_f64.to_radians().sin_cos();
            let q = [c * p[0] - s * p[1], s * p[0] + c * p[1], p[2]];
            [q[0] + 500.0, -q[2] + 20.0, q[1] - 70.0]
        };
        let mut s = Shape { names: ["Bett", "Feste Backe", "Lose Backe", "Spindel"].map(String::from).to_vec(), ..Shape::default() };
        let bed = cube(&mut s, 0, [-60.0, -55.0, -40.0], [240.0, 55.0, 0.0], &turn);
        let fixed = cube(&mut s, 1, [-30.0, -50.0, 0.0], [0.0, 50.0, 50.0], &turn);
        let loose = cube(&mut s, 2, [60.0, -50.0, 0.0], [85.0, 50.0, 50.0], &turn);
        let screw = cube(&mut s, 3, [85.0, -8.0, 12.0], [290.0, 8.0, 28.0], &turn);
        (s, [bed, fixed, loose, screw])
    }

    #[test]
    fn four_steps_make_a_vise_however_it_lies_in_the_model() {
        let (s, [bed, fixed, loose, screw]) = example();
        let mut p = Picks::default();
        assert_eq!(p.step(), Step::Fixed);
        p.click(&s, fixed + XP).unwrap();
        p.click(&s, bed + ZP).unwrap();
        p.click(&s, loose + XM).unwrap();
        // Die Spindel dahinter ist als mitfahrend vorgeschlagen; ein Klick nimmt sie weg.
        assert_eq!((p.step(), &p.moving), (Step::Opening, &vec![2, 3]));
        p.click(&s, screw + YP).unwrap();
        assert_eq!(p.moving, vec![2]);
        p.click(&s, screw + YP).unwrap();
        assert_eq!(p.moving, vec![2, 3]);
        assert!((p.drawn_open(&s).unwrap() - 60.0).abs() < 1e-6);
        let v = p.vise(&s, "eigen_test", "Test 100", 150.0).unwrap();
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
        assert!(near(v.jaw_height, 50.0) && near(v.jaw_width, 100.0) && near(v.fixed_jaw, 30.0), "{v:?}");
        assert!(near(v.min[0], -60.0) && near(v.max[0], 290.0) && near(v.min[2], -40.0) && near(v.max[1], 55.0), "{v:?}");
        // Auf dem Tisch: feste Backe hinten, das Rohteil liegt an ihr, die lose schließt.
        let f = FixtureSetup { own: Some(Box::new(v.clone())), blocks: Some(30.0), ..FixtureSetup::new(&v.key) };
        assert_eq!(f.vise().unwrap(), v);
        let q = place(&v, &f, [90.0, 70.0, 30.0], [750.0, 400.0]);
        assert!(q.warnings.is_empty(), "{:?}", q.warnings);
        let hits = |x: f64, y: f64, z: f64| q.boxes(&v).iter().any(|b| b.hits_cylinder(x, y, 0.5, z, z + 5.0));
        let (cx, back, floor) = (q.vise_origin[0], q.vise_origin[1], q.vise_origin[2]);
        assert!(hits(cx, back + 5.0, floor + 40.0), "feste Backe");
        assert!(!hits(cx, back + 5.0, floor + 50.1), "darüber ist Luft");
        assert!(!hits(cx, back - 35.0, floor + 0.1), "zwischen den Backen ist Luft");
        assert!(hits(cx, back - 35.0, floor - 5.0), "darunter ist das Bett");
        assert!(hits(cx, back - 70.0 - 5.0, floor + 40.0), "lose Backe ist bis ans Rohteil gefahren");
        assert!(!hits(cx, back - 60.0 - 5.0, floor + 40.0), "und nicht mehr da, wo sie gezeichnet ist");
        assert!(hits(cx, back - 70.0 - 25.0 - 100.0, floor + 20.0), "Spindel fährt mit");
        assert!(!hits(cx + 20.0, back - 70.0 - 25.0 - 100.0, floor + 20.0), "neben der Spindel ist Luft");
        // Genau an den Spannflächen ragt nichts ins Rohteil.
        assert!(!hits(cx, back - 0.51, floor + 10.0) && !hits(cx, back - 69.49, floor + 10.0));
    }

    #[test]
    fn wrong_faces_are_refused_and_say_which_one_is_meant() {
        let (s, [bed, fixed, loose, _]) = example();
        let mut p = Picks::default();
        p.click(&s, fixed + XP).unwrap();
        let no = |p: &mut Picks, f: u32, words: &str| {
            let before = p.clone();
            let e = p.click(&s, f).unwrap_err();
            assert!(e.contains(words), "{words}: {e}");
            assert_eq!(*p, before, "eine falsche Fläche ändert nichts");
        };
        no(&mut p, fixed + XP, "schon vergeben");
        no(&mut p, loose + XM, "Backenfläche");
        no(&mut p, bed + XP, "genauso wie die feste Backe");
        no(&mut p, bed + ZM, "nach unten");
        no(&mut p, fixed + ZP, "Oberseite einer Backe");
        p.click(&s, bed + ZP).unwrap();
        no(&mut p, bed + XP, "dieselbe Richtung");
        no(&mut p, bed + XM, "hinter der festen Backe");
        no(&mut p, loose + ZP, "nicht genau gegenüber");
        p.click(&s, loose + XM).unwrap();
        no(&mut p, bed + YP, "mit der Auflage");
        no(&mut p, fixed + ZP, "steht still");
        no(&mut p, loose + ZP, "bewegt sich immer");
        assert!(p.vise(&s, "k", "n", 40.0).unwrap_err().contains("60 mm offen"));
        // Zurück, Schritt für Schritt.
        p.back();
        assert_eq!((p.step(), p.moving.len()), (Step::Loose, 0));
        p.back();
        p.back();
        assert_eq!(p, Picks::default());
    }

    #[test]
    fn a_round_face_or_a_chamfer_is_no_jaw() {
        let mut s = Shape::default();
        let block = cube(&mut s, 0, [0.0; 3], [40.0, 30.0, 0.5], &|p| p);
        // Eine Viertelrundung als eine Fläche.
        let round = s.body.len() as u32;
        s.body.push(0);
        for k in 0..6 {
            let at = |k: usize, z: f64| {
                let a = k as f64 * 15.0_f64.to_radians();
                [50.0 + 10.0 * a.cos(), 10.0 * a.sin(), z]
            };
            s.tris.push([at(k, 0.0), at(k + 1, 0.0), at(k + 1, 30.0)]);
            s.tris.push([at(k, 0.0), at(k + 1, 30.0), at(k, 30.0)]);
            s.face.extend([round, round]);
        }
        let mut p = Picks::default();
        assert!(p.click(&s, round).unwrap_err().contains("gebogen"));
        assert!(p.click(&s, block + XP).unwrap_err().contains("mm² groß"));
        // Ein Strahl von oben trifft die Oberseite, nicht die Unterseite dahinter.
        assert_eq!(s.hit([10.0, 10.0, 100.0], [0.0, 0.0, -1.0]).map(|h| h.0), Some(block + ZP));
        assert_eq!(s.hit([10.0, 10.0, -100.0], [0.0, 0.0, 1.0]).map(|h| h.0), Some(block + ZM));
        assert_eq!(s.hit([200.0, 10.0, 100.0], [0.0, 0.0, -1.0]), None);
    }

    #[test]
    fn a_vise_drawn_in_one_piece_still_closes() {
        let turn = |p: P3| p;
        let mut s = Shape { names: vec!["Schraubstock".into()], ..Shape::default() };
        let bed = cube(&mut s, 0, [-40.0, -40.0, -30.0], [160.0, 40.0, 0.0], &turn);
        let fixed = cube(&mut s, 0, [-20.0, -40.0, 0.0], [0.0, 40.0, 30.0], &turn);
        let loose = cube(&mut s, 0, [50.0, -40.0, 0.0], [75.0, 40.0, 30.0], &turn);
        let mut p = Picks::default();
        for f in [fixed + XP, bed + ZP, loose + XM] {
            p.click(&s, f).unwrap();
        }
        let v = p.vise(&s, "k", "Ein Stück", 100.0).unwrap();
        assert_eq!(v.moving, vec![Aabb { min: [50.0, -40.0, 0.0], max: [75.0, 40.0, 30.0] }]);
        assert!(v.still.len() <= 3 && (v.loose_jaw - 25.0).abs() < 1e-9, "{v:?}");
    }

    #[test]
    fn a_vise_can_be_typed_in() {
        let m = Measures { jaw_width: 100.0, jaw_height: 40.0, max_open: 120.0, floor: 50.0, fixed_jaw: 25.0, loose_jaw: 30.0, length: 280.0, width: 110.0 };
        let v = m.vise("eigen_1", "Mein 100er").unwrap();
        let q = place(&v, &FixtureSetup::new("eigen_1"), [80.0, 60.0, 40.0], [750.0, 400.0]);
        assert!(q.warnings.is_empty(), "{:?}", q.warnings);
        assert_eq!(q.boxes(&v).len(), 3);
        assert!(Measures { width: 80.0, ..m.clone() }.vise("k", "n").unwrap_err().contains("Gesamtbreite"));
        assert!(Measures { max_open: 0.0, ..m }.vise("k", "n").unwrap_err().contains("Größte Öffnung"));
    }

    #[test]
    fn a_curved_top_becomes_few_boxes_and_never_less_than_the_shape() {
        // Eine halbe Walze, quer: oben rund, Radius 20.
        let mut tris = Vec::new();
        let at = |k: usize, y: f64| {
            let a = k as f64 * std::f64::consts::PI / 48.0;
            [20.0 * a.cos(), y, 20.0 * a.sin()]
        };
        for k in 0..48 {
            tris.push([at(k, -30.0), at(k + 1, 30.0), at(k + 1, -30.0)]);
            tris.push([at(k, -30.0), at(k, 30.0), at(k + 1, 30.0)]);
        }
        let b = boxes(&tris, 0.0, 20.0);
        assert!(!b.is_empty() && b.len() <= MOST, "{}", b.len());
        for k in 0..200 {
            let x = -19.9 + k as f64 * 0.199;
            let z = (400.0 - x * x).sqrt();
            let high = b.iter().filter(|b| b.min[0] <= x && b.max[0] >= x).map(|b| b.max[2]).fold(f64::NEG_INFINITY, f64::max);
            assert!(high >= z - 0.02, "bei X {x}: {high} statt {z}");
        }
    }
}

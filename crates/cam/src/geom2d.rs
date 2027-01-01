//! Plane geometry for 2D operations (`2D-Kontur`, `2D-Tasche`, `Nut`, `2D-Fase`): the shapes a
//! user picks, closed paths of lines and arcs, and their offsets (tool radius + stock to leave).
//!
//! Every closed path runs counter-clockwise (seen from above, +Z) unless reversed on purpose.
//! Offsets are signed: positive = outward, negative = inward. Circle, rectangle and slot are
//! offset exactly; a polygon is offset with arcs around convex corners (outward) or concave
//! corners (inward), and the result is checked: if an offset edge turns around or the path
//! crosses itself, the shape has spots narrower than the tool and an error says so. Nothing
//! here panics on bad input.

pub type P2 = [f64; 2];

const EPS: f64 = 1e-9;

fn sub(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}
fn add(a: P2, b: P2) -> P2 {
    [a[0] + b[0], a[1] + b[1]]
}
fn mul(a: P2, k: f64) -> P2 {
    [a[0] * k, a[1] * k]
}
fn dot(a: P2, b: P2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn cross(a: P2, b: P2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
pub fn len(a: P2) -> f64 {
    a[0].hypot(a[1])
}
pub fn dist(a: P2, b: P2) -> f64 {
    len(sub(a, b))
}
fn finite(p: P2) -> bool {
    p[0].is_finite() && p[1].is_finite()
}

/// A shape picked for a 2D operation, in work coordinates (mm).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Shape {
    /// Circle (`Kreis`).
    Circle { center: P2, diameter: f64 },
    /// Axis-parallel rectangle (`Rechteck`) with rounded corners (0: sharp).
    Rect { min: P2, max: P2, corner_radius: f64 },
    /// Slot (`Langloch`): the centre line from `a` to `b` and the full width.
    Slot { a: P2, b: P2, width: f64 },
    /// Closed polygon (`Polygon`), corners in order; closed automatically.
    Polygon { points: Vec<P2> },
}

impl Shape {
    pub fn label(&self) -> &'static str {
        match self {
            Shape::Circle { .. } => "Kreis",
            Shape::Rect { .. } => "Rechteck",
            Shape::Slot { .. } => "Langloch",
            Shape::Polygon { .. } => "Polygon",
        }
    }

    /// Checks the shape's numbers; German messages.
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Shape::Circle { center, diameter } => {
                if !finite(*center) || !diameter.is_finite() || *diameter <= 0.0 {
                    return Err("Kreis: Durchmesser muss größer als 0 sein".into());
                }
            }
            Shape::Rect { min, max, corner_radius } => {
                if !finite(*min) || !finite(*max) || max[0] - min[0] <= 0.0 || max[1] - min[1] <= 0.0 {
                    return Err("Rechteck: Breite und Länge müssen größer als 0 sein".into());
                }
                let half = ((max[0] - min[0]) / 2.0).min((max[1] - min[1]) / 2.0);
                if !corner_radius.is_finite() || *corner_radius < 0.0 || *corner_radius > half + EPS {
                    return Err(format!("Rechteck: Eckradius muss zwischen 0 und {half:.3} mm liegen"));
                }
            }
            Shape::Slot { a, b, width } => {
                if !finite(*a) || !finite(*b) || !width.is_finite() || *width <= 0.0 {
                    return Err("Langloch: Breite muss größer als 0 sein".into());
                }
            }
            Shape::Polygon { points } => {
                let pts = clean(points);
                if pts.len() < 3 {
                    return Err("Polygon: mindestens 3 verschiedene Eckpunkte nötig".into());
                }
                if pts.iter().any(|p| !finite(*p)) {
                    return Err("Polygon: ungültige Koordinate".into());
                }
                if signed_area(&pts).abs() < 1e-6 {
                    return Err("Polygon: hat keine Fläche".into());
                }
                let segs: Vec<(P2, P2)> = (0..pts.len()).map(|i| (pts[i], pts[(i + 1) % pts.len()])).collect();
                if crosses_itself(&segs, true) {
                    return Err("Polygon: Kanten kreuzen sich".into());
                }
            }
        }
        Ok(())
    }

    /// The shape's outline as a closed counter-clockwise path.
    pub fn outline(&self) -> Result<Path2, String> {
        self.validate()?;
        match self.offset(0.0)? {
            Some(p) => Ok(p),
            None => Err("Form hat keine Fläche".into()),
        }
    }

    /// The closed counter-clockwise path at distance `d` (positive outward). `Ok(None)`: an
    /// inward offset swallowed the whole shape (circle, rectangle or slot too small).
    /// `Err`: a polygon too narrow in places for this offset.
    pub fn offset(&self, d: f64) -> Result<Option<Path2>, String> {
        match self.offset_checked(d)? {
            None => Ok(None),
            Some((path, spots)) => match spots.first() {
                None => Ok(Some(path)),
                Some(sp) => Err(too_narrow_at(d, sp)),
            },
        }
    }

    /// Stufe B (JAK 28.11.): like [`Shape::offset`], but a polygon that is too narrow in places
    /// is repaired as a CAM system does: small loops at inner corners (rounding smaller than the
    /// tool) are cut off silently, larger parts the tool cannot reach (a notch or slot narrower
    /// than the tool, a pocket behind a narrow neck) are left out and returned as spots.
    pub fn offset_checked(&self, d: f64) -> Result<Option<(Path2, Vec<NarrowSpot>)>, String> {
        if let Shape::Polygon { points } = self {
            self.validate()?;
            if !d.is_finite() {
                return Err("Versatz ist keine Zahl".into());
            }
            let mut pts = clean(points);
            if signed_area(&pts) < 0.0 {
                pts.reverse();
            }
            // 19: a polygon from a picked chain carries its arcs as fine chords – the path gets
            // them back as arcs (G2/G3 instead of facets).
            return match offset_polygon(&pts, d) {
                Ok(p) => Ok(Some((p.fit_arcs(FIT_TOL), Vec::new()))),
                Err(e) if e == too_narrow(d) => repair_offset(&pts, d).map(|(p, spots)| Some((p.fit_arcs(FIT_TOL), spots))),
                Err(e) => Err(e),
            };
        }
        Ok(self.offset_plain(d)?.map(|p| (p, Vec::new())))
    }

    fn offset_plain(&self, d: f64) -> Result<Option<Path2>, String> {
        self.validate()?;
        if !d.is_finite() {
            return Err("Versatz ist keine Zahl".into());
        }
        Ok(match self {
            Shape::Circle { center, diameter } => {
                let r = diameter / 2.0 + d;
                if r <= 1e-6 { None } else { Some(Path2::circle(*center, r, false)) }
            }
            Shape::Rect { min, max, corner_radius } => {
                let c = mul(add(*min, *max), 0.5);
                let hx = (max[0] - min[0]) / 2.0 + d;
                let hy = (max[1] - min[1]) / 2.0 + d;
                let rc = (corner_radius + d).max(0.0).min(hx.min(hy));
                if hx <= 1e-6 || hy <= 1e-6 { None } else { Some(Path2::rounded_rect(c, hx, hy, rc)) }
            }
            Shape::Slot { a, b, width } => {
                let h = width / 2.0 + d;
                if h <= 1e-6 {
                    None
                } else if dist(*a, *b) < 1e-6 {
                    Some(Path2::circle(*a, h, false))
                } else {
                    Some(Path2::stadium(*a, *b, h))
                }
            }
            Shape::Polygon { points } => {
                let mut pts = clean(points);
                if signed_area(&pts) < 0.0 {
                    pts.reverse();
                }
                Some(offset_polygon(&pts, d)?.fit_arcs(FIT_TOL))
            }
        })
    }

    /// Whether a point lies inside the shape (on the edge counts as inside).
    pub fn contains(&self, p: P2) -> bool {
        match self.outline() {
            Ok(path) => path.contains(p),
            Err(_) => false,
        }
    }

    /// Bounding box of the shape: (min, max).
    pub fn bounds(&self) -> Option<(P2, P2)> {
        self.outline().ok().map(|p| p.bounds())
    }
}

/// Removes repeated points (also a last point equal to the first).
fn clean(points: &[P2]) -> Vec<P2> {
    let mut out: Vec<P2> = Vec::with_capacity(points.len());
    for p in points {
        if out.last().is_none_or(|q| dist(*q, *p) > 1e-9) {
            out.push(*p);
        }
    }
    while out.len() > 1 && out.first().zip(out.last()).is_some_and(|(a, b)| dist(*a, *b) <= 1e-9) {
        out.pop();
    }
    out
}

fn signed_area(pts: &[P2]) -> f64 {
    let n = pts.len();
    (0..n).map(|i| cross(pts[i], pts[(i + 1) % n])).sum::<f64>() / 2.0
}

/// 19: how far a path may move when its fine pieces are joined to arcs and lines, mm.
pub const FIT_TOL: f64 = 0.002;

/// One piece of a path: a line or an XY arc to `to`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    Line { to: P2 },
    Arc { to: P2, center: P2, cw: bool },
}

impl Seg {
    pub fn to(&self) -> P2 {
        match *self {
            Seg::Line { to } | Seg::Arc { to, .. } => to,
        }
    }
}

/// A path of lines and arcs from `start`; closed paths end at `start`.
#[derive(Clone, Debug, PartialEq)]
pub struct Path2 {
    pub start: P2,
    pub segs: Vec<Seg>,
}

/// 19: angle step of chords on a circle of radius `r` that stay within `chord` of it.
pub fn arc_step(r: f64, chord: f64) -> f64 {
    if r <= chord {
        return std::f64::consts::FRAC_PI_2;
    }
    (2.0 * (1.0 - chord / r).clamp(-1.0, 1.0).acos()).clamp(1e-4, std::f64::consts::FRAC_PI_2)
}

/// Circle through three points: centre and radius.
pub fn circle3(a: P2, b: P2, c: P2) -> Option<(P2, f64)> {
    let d = 2.0 * (a[0] * (b[1] - c[1]) + b[0] * (c[1] - a[1]) + c[0] * (a[1] - b[1]));
    if d.abs() < 1e-12 {
        return None;
    }
    let sq = |p: P2| p[0] * p[0] + p[1] * p[1];
    let ux = (sq(a) * (b[1] - c[1]) + sq(b) * (c[1] - a[1]) + sq(c) * (a[1] - b[1])) / d;
    let uy = (sq(a) * (c[0] - b[0]) + sq(b) * (a[0] - c[0]) + sq(c) * (b[0] - a[0])) / d;
    Some(([ux, uy], dist(a, [ux, uy])))
}

/// 19: the arc from the first to the last point that passes all `pts` (and the middles between
/// them) within `tol`, turning one way and less than a full turn: (centre, clockwise).
fn arc_through(pts: &[P2], tol: f64) -> Option<(P2, bool)> {
    let (a, b) = (pts[0], pts[pts.len() - 1]);
    let m = pts[pts.len() / 2];
    let (c, r) = circle3(a, m, b)?;
    if !(r > tol * 4.0 && r < 5_000.0) {
        return None;
    }
    let on = |p: P2| (dist(p, c) - r).abs() <= tol;
    if !pts.iter().all(|p| on(*p)) || !pts.windows(2).all(|w| on(mul(add(w[0], w[1]), 0.5))) {
        return None;
    }
    // Direction from the turn a → m → b; every point must come further along it.
    let cw = cross(sub(m, a), sub(b, m)) < 0.0;
    let ang = |p: P2| (p[1] - c[1]).atan2(p[0] - c[0]);
    let a0 = ang(a);
    let along = |p: P2| {
        let d = if cw { a0 - ang(p) } else { ang(p) - a0 };
        d.rem_euclid(std::f64::consts::TAU)
    };
    let mut last = 0.0;
    for p in &pts[1..] {
        let t = along(*p);
        if t + 1e-9 < last || t > std::f64::consts::TAU - 0.05 {
            return None;
        }
        last = t;
    }
    Some((c, cw))
}

/// Sweep angle of an arc from `a` to `b` around `c` (full turn if `a` = `b`).
pub fn sweep(a: P2, b: P2, c: P2, cw: bool) -> f64 {
    let a0 = (a[1] - c[1]).atan2(a[0] - c[0]);
    let a1 = (b[1] - c[1]).atan2(b[0] - c[0]);
    let mut s = if cw { a0 - a1 } else { a1 - a0 };
    s = s.rem_euclid(std::f64::consts::TAU);
    if s < 1e-12 {
        s = std::f64::consts::TAU;
    }
    s
}

impl Path2 {
    /// A full circle as two half arcs, starting on the +X side.
    pub fn circle(c: P2, r: f64, cw: bool) -> Self {
        let s = [c[0] + r, c[1]];
        let m = [c[0] - r, c[1]];
        Path2 { start: s, segs: vec![Seg::Arc { to: m, center: c, cw }, Seg::Arc { to: s, center: c, cw }] }
    }

    /// A rectangle with half sizes `hx`, `hy` around `c` and corner radius `rc`,
    /// counter-clockwise, starting in the middle of the right side.
    pub fn rounded_rect(c: P2, hx: f64, hy: f64, rc: f64) -> Self {
        let (x0, x1, y0, y1) = (c[0] - hx, c[0] + hx, c[1] - hy, c[1] + hy);
        let mut p = Path2 { start: [x1, c[1]], segs: Vec::new() };
        let corners = [
            ([x1, y1 - rc], [x1 - rc, y1], [x1 - rc, y1 - rc]),
            ([x0 + rc, y1], [x0, y1 - rc], [x0 + rc, y1 - rc]),
            ([x0, y0 + rc], [x0 + rc, y0], [x0 + rc, y0 + rc]),
            ([x1 - rc, y0], [x1, y0 + rc], [x1 - rc, y0 + rc]),
        ];
        for (into, out, centre) in corners {
            p.line_to(into);
            if rc > 1e-9 {
                p.segs.push(Seg::Arc { to: out, center: centre, cw: false });
            }
        }
        p.line_to(p.start);
        p
    }

    /// A slot outline around the centre line `a`–`b` with half width `h`, counter-clockwise.
    pub fn stadium(a: P2, b: P2, h: f64) -> Self {
        let u = mul(sub(b, a), 1.0 / dist(a, b));
        let n = [-u[1], u[0]];
        let mut p = Path2 { start: sub(a, mul(n, h)), segs: Vec::new() };
        p.line_to(sub(b, mul(n, h)));
        p.segs.push(Seg::Arc { to: add(b, mul(n, h)), center: b, cw: false });
        p.line_to(add(a, mul(n, h)));
        p.segs.push(Seg::Arc { to: p.start, center: a, cw: false });
        p
    }

    fn line_to(&mut self, to: P2) {
        let from = self.end();
        if dist(from, to) > 1e-9 {
            self.segs.push(Seg::Line { to });
        }
    }

    pub fn end(&self) -> P2 {
        self.segs.last().map(Seg::to).unwrap_or(self.start)
    }

    pub fn is_closed(&self) -> bool {
        !self.segs.is_empty() && dist(self.start, self.end()) < 1e-6
    }

    /// Length of each segment.
    pub fn seg_lengths(&self) -> Vec<f64> {
        let mut at = self.start;
        self.segs
            .iter()
            .map(|s| {
                let l = match *s {
                    Seg::Line { to } => dist(at, to),
                    Seg::Arc { to, center, cw } => dist(at, center) * sweep(at, to, center, cw),
                };
                at = s.to();
                l
            })
            .collect()
    }

    pub fn length(&self) -> f64 {
        self.seg_lengths().iter().sum()
    }

    /// The same path the other way round.
    pub fn reversed(&self) -> Self {
        let mut pts = vec![self.start];
        pts.extend(self.segs.iter().map(Seg::to));
        let mut segs = Vec::with_capacity(self.segs.len());
        for i in (0..self.segs.len()).rev() {
            let to = pts[i];
            segs.push(match self.segs[i] {
                Seg::Line { .. } => Seg::Line { to },
                Seg::Arc { center, cw, .. } => Seg::Arc { to, center, cw: !cw },
            });
        }
        Path2 { start: self.end(), segs }
    }

    /// 6c+: the path cut at the arc lengths `cuts` (sorted, between 0 and the length) into
    /// pieces that follow each other; arcs stay arcs. Cuts closer than 1 µm to a corner or
    /// to each other are dropped.
    pub fn split(&self, cuts: &[f64]) -> Vec<Path2> {
        let mut out = Vec::new();
        let mut cur = Path2 { start: self.start, segs: Vec::new() };
        let mut done = 0.0;
        let mut at = self.start;
        let mut next = cuts.iter().copied().filter(|c| c.is_finite()).peekable();
        for s in &self.segs {
            let l = match *s {
                Seg::Line { to } => dist(at, to),
                Seg::Arc { to, center, cw } => dist(at, center) * sweep(at, to, center, cw),
            };
            // Cuts inside this segment (each point from the segment's own start).
            let mut used = 0.0;
            while let Some(&c) = next.peek() {
                if c <= done + used + 1e-6 {
                    next.next();
                    continue;
                }
                if c >= done + l - 1e-6 {
                    break;
                }
                next.next();
                let f = (c - done) / l;
                let p = match *s {
                    Seg::Line { to } => add(at, mul(sub(to, at), f)),
                    Seg::Arc { to, center, cw } => {
                        let r = dist(at, center);
                        let a0 = (at[1] - center[1]).atan2(at[0] - center[0]);
                        let sign = if cw { -1.0 } else { 1.0 };
                        let a = a0 + sign * sweep(at, to, center, cw) * f;
                        [center[0] + r * a.cos(), center[1] + r * a.sin()]
                    }
                };
                cur.segs.push(match *s {
                    Seg::Line { .. } => Seg::Line { to: p },
                    Seg::Arc { center, cw, .. } => Seg::Arc { to: p, center, cw },
                });
                out.push(std::mem::replace(&mut cur, Path2 { start: p, segs: Vec::new() }));
                used = c - done;
            }
            cur.segs.push(*s);
            done += l;
            at = s.to();
            // A cut right at the corner closes the piece there.
            if next.peek().is_some_and(|c| (c - done).abs() <= 1e-6) {
                next.next();
                out.push(std::mem::replace(&mut cur, Path2 { start: at, segs: Vec::new() }));
            }
        }
        if !cur.segs.is_empty() {
            out.push(cur);
        }
        out
    }

    /// 19: the corners of the path – line ends as they are, arcs as chords no more than
    /// `chord` (sagitta, mm) off the arc; first and last included.
    pub fn vertices(&self, chord: f64) -> Vec<P2> {
        let chord = chord.max(1e-5);
        let mut out = vec![self.start];
        let mut at = self.start;
        for s in &self.segs {
            match *s {
                Seg::Line { to } => out.push(to),
                Seg::Arc { to, center, cw } => {
                    let r = dist(at, center);
                    let sw = sweep(at, to, center, cw);
                    let step = arc_step(r, chord);
                    let n = (sw / step).ceil().clamp(1.0, 100_000.0) as usize;
                    let a0 = (at[1] - center[1]).atan2(at[0] - center[0]);
                    let sign = if cw { -1.0 } else { 1.0 };
                    for i in 1..n {
                        let a = a0 + sign * sw * i as f64 / n as f64;
                        out.push([center[0] + r * a.cos(), center[1] + r * a.sin()]);
                    }
                    out.push(to);
                }
            }
            at = s.to();
        }
        out
    }

    /// 19 (JAK 06.12.: Radien wurden zu Facetten): runs of short pieces that lie on one circle
    /// (within `tol`, mm, also between the corners) become one arc, straight runs one line. The
    /// shape of the path stays within `tol`; corners stay corners.
    pub fn fit_arcs(&self, tol: f64) -> Path2 {
        let mut pts = self.vertices(tol / 4.0);
        pts.dedup_by(|a, b| dist(*a, *b) < 1e-7);
        let n = pts.len();
        if n < 4 {
            return self.clone();
        }
        let mut out = Path2 { start: pts[0], segs: Vec::new() };
        let mut i = 0;
        while i + 1 < n {
            // Longest arc from i (at least three pieces).
            let mut best: Option<(usize, P2, bool)> = None;
            let mut j = i + 3;
            while j < n {
                match arc_through(&pts[i..=j], tol) {
                    Some((c, cw)) => {
                        best = Some((j, c, cw));
                        j += 1;
                    }
                    None => break,
                }
            }
            if let Some((j, center, cw)) = best {
                out.segs.push(Seg::Arc { to: pts[j], center, cw });
                i = j;
                continue;
            }
            // Otherwise a line, as long as the corners stay on it (straight edges are exact, so
            // much tighter – it must not swallow the start of an arc).
            let mut j = i + 1;
            while j + 1 < n && pts[i + 1..=j].iter().all(|p| distance_to_segment(*p, pts[i], pts[j + 1]) <= tol / 10.0) {
                j += 1;
            }
            out.segs.push(Seg::Line { to: pts[j] });
            i = j;
        }
        out
    }

    /// Points along the path no more than `step` apart (arcs as chords), first and last
    /// included.
    pub fn points(&self, step: f64) -> Vec<P2> {
        let step = if step.is_finite() && step > 1e-6 { step } else { 1.0 };
        let mut out = vec![self.start];
        let mut at = self.start;
        for s in &self.segs {
            match *s {
                Seg::Line { to } => {
                    let n = (dist(at, to) / step).ceil().clamp(1.0, 1e6) as usize;
                    for i in 1..=n {
                        let t = i as f64 / n as f64;
                        out.push(add(at, mul(sub(to, at), t)));
                    }
                }
                Seg::Arc { to, center, cw } => {
                    let r = dist(at, center);
                    let sw = sweep(at, to, center, cw);
                    let a0 = (at[1] - center[1]).atan2(at[0] - center[0]);
                    let n = (r * sw / step).ceil().clamp(2.0, 1e6) as usize;
                    let sign = if cw { -1.0 } else { 1.0 };
                    for i in 1..=n {
                        if i == n {
                            out.push(to);
                        } else {
                            let a = a0 + sign * sw * i as f64 / n as f64;
                            out.push([center[0] + r * a.cos(), center[1] + r * a.sin()]);
                        }
                    }
                }
            }
            at = s.to();
        }
        out
    }

    pub fn bounds(&self) -> (P2, P2) {
        let pts = self.points(0.5);
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        for p in pts {
            for i in 0..2 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i]);
            }
        }
        (lo, hi)
    }

    /// The path as a fine polyline (0.05 mm), for repeated point tests.
    pub fn polyline(&self) -> Polyline {
        self.polyline_step(0.05)
    }

    /// The path as a polyline with points at most `step` apart.
    pub fn polyline_step(&self, step: f64) -> Polyline {
        Polyline { pts: self.points(step) }
    }

    /// Point in the closed path (on the edge counts as inside).
    pub fn contains(&self, p: P2) -> bool {
        self.polyline().contains(p)
    }

    /// Shortest distance from `p` to the path.
    pub fn distance(&self, p: P2) -> f64 {
        self.polyline().distance(p)
    }

    /// The x positions where the horizontal line at `y` crosses the closed path, sorted.
    pub fn crossings_at(&self, y: f64) -> Vec<f64> {
        self.polyline().crossings_at(y)
    }
}

/// A closed path as points, for many point tests in a row.
#[derive(Clone, Debug, PartialEq)]
pub struct Polyline {
    pub pts: Vec<P2>,
}

impl Polyline {
    /// Even-odd test; on the edge counts as inside.
    pub fn contains(&self, p: P2) -> bool {
        let n = self.pts.len();
        let mut inside = false;
        for i in 0..n {
            let (a, b) = (self.pts[i], self.pts[(i + 1) % n]);
            if distance_to_segment(p, a, b) < 1e-6 {
                return true;
            }
            if (a[1] > p[1]) != (b[1] > p[1]) {
                let x = a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
                if p[0] < x {
                    inside = !inside;
                }
            }
        }
        inside
    }

    pub fn distance(&self, p: P2) -> f64 {
        let n = self.pts.len();
        (0..n).map(|i| distance_to_segment(p, self.pts[i], self.pts[(i + 1) % n])).fold(f64::INFINITY, f64::min)
    }

    pub fn crossings_at(&self, y: f64) -> Vec<f64> {
        let n = self.pts.len();
        let mut xs = Vec::new();
        for i in 0..n {
            let (a, b) = (self.pts[i], self.pts[(i + 1) % n]);
            if (a[1] > y) != (b[1] > y) {
                xs.push(a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]));
            }
        }
        xs.sort_by(f64::total_cmp);
        xs
    }
}

pub fn distance_to_segment(p: P2, a: P2, b: P2) -> f64 {
    let ab = sub(b, a);
    let l2 = dot(ab, ab);
    if l2 < 1e-18 {
        return dist(p, a);
    }
    let t = (dot(sub(p, a), ab) / l2).clamp(0.0, 1.0);
    dist(p, add(a, mul(ab, t)))
}

fn segments_cross(a: P2, b: P2, c: P2, d: P2) -> bool {
    let d1 = cross(sub(b, a), sub(c, a));
    let d2 = cross(sub(b, a), sub(d, a));
    let d3 = cross(sub(d, c), sub(a, c));
    let d4 = cross(sub(d, c), sub(b, c));
    ((d1 > 1e-12 && d2 < -1e-12) || (d1 < -1e-12 && d2 > 1e-12)) && ((d3 > 1e-12 && d4 < -1e-12) || (d3 < -1e-12 && d4 > 1e-12))
}

/// Whether any two non-neighbouring segments of a (closed if `closed`) chain cross.
fn crosses_itself(segs: &[(P2, P2)], closed: bool) -> bool {
    let n = segs.len();
    if n > 20_000 {
        return false; // too many to check; offsets of such paths are not made here
    }
    for i in 0..n {
        for j in i + 2..n {
            if closed && i == 0 && j == n - 1 {
                continue;
            }
            if segments_cross(segs[i].0, segs[i].1, segs[j].0, segs[j].1) {
                return true;
            }
        }
    }
    false
}

/// Offset of a counter-clockwise polygon (see the module docs).
fn offset_polygon(pts: &[P2], d: f64) -> Result<Path2, String> {
    let n = pts.len();
    let mut path = Path2 { start: pts[0], segs: Vec::new() };
    if d.abs() < 1e-12 {
        for p in pts.iter().skip(1) {
            path.segs.push(Seg::Line { to: *p });
        }
        path.segs.push(Seg::Line { to: pts[0] });
        return Ok(path);
    }
    // Outward normal and direction of edge i (pts[i] → pts[i+1]).
    let edge = |i: usize| {
        let e = sub(pts[(i + 1) % n], pts[i]);
        let l = len(e);
        (mul(e, 1.0 / l), [e[1] / l, -e[0] / l])
    };
    // At each corner i (between edge i-1 and edge i): where the offset path arrives, leaves,
    // and whether it goes round the corner on an arc.
    struct Join {
        arrive: P2,
        leave: P2,
        arc: Option<bool>, // Some(clockwise)
    }
    let mut joins = Vec::with_capacity(n);
    for (i, &p) in pts.iter().enumerate() {
        let (u0, n0) = edge((i + n - 1) % n);
        let (u1, n1) = edge(i);
        let turn = cross(u0, u1);
        let a = add(p, mul(n0, d));
        let b = add(p, mul(n1, d));
        if turn.abs() < 1e-9 && dot(u0, u1) > 0.0 {
            joins.push(Join { arrive: b, leave: b, arc: None });
        } else if (d > 0.0) == (turn > 0.0) {
            // Outward round a convex corner, or inward round a concave one: arc round the corner.
            joins.push(Join { arrive: a, leave: b, arc: Some(d < 0.0) });
        } else {
            // The two offset edges meet: intersection of the lines a + s·u0 and b + t·u1.
            let den = cross(u0, u1);
            if den.abs() < 1e-12 {
                return Err("Kontur hat eine Spitze, die nicht versetzt werden kann".into());
            }
            let s = cross(sub(b, a), u1) / den;
            let q = add(a, mul(u0, s));
            joins.push(Join { arrive: q, leave: q, arc: None });
        }
    }
    path.start = joins[0].leave;
    for i in 0..n {
        let j = (i + 1) % n;
        let from = joins[i].leave;
        let to = joins[j].arrive;
        let (u, _) = edge(i);
        let along = dot(sub(to, from), u);
        if along < -1e-7 {
            return Err(too_narrow(d));
        }
        path.line_to(to);
        if let Some(cw) = joins[j].arc {
            path.segs.push(Seg::Arc { to: joins[j].leave, center: pts[j], cw });
        }
    }
    if path.segs.is_empty() {
        return Err(too_narrow(d));
    }
    // The offset must not cross itself.
    let poly = path.points(path.length() / 400.0 + 0.05);
    let segs: Vec<(P2, P2)> = poly.windows(2).map(|w| (w[0], w[1])).filter(|(a, b)| dist(*a, *b) > 1e-9).collect();
    if crosses_itself(&segs, true) {
        return Err(too_narrow(d));
    }
    // No point of the offset may come closer to the polygon than the offset distance.
    let orig = Path2 { start: pts[0], segs: pts.iter().skip(1).chain(std::iter::once(&pts[0])).map(|p| Seg::Line { to: *p }).collect() };
    let orig = orig.polyline();
    for p in poly.iter().step_by((poly.len() / 100).max(1)) {
        if orig.distance(*p) < d.abs() - 1e-3 {
            return Err(too_narrow(d));
        }
    }
    Ok(path)
}

fn too_narrow(d: f64) -> String {
    format!("Kontur hat Stellen, die für den Versatz von {:.3} mm (Werkzeugradius + Aufmaß) zu eng sind", d.abs())
}

/// Stufe B: a place where an offset path had to leave something out – the tool does not fit
/// (work coordinates, middle of the part left out; `size`: its largest extent, mm).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NarrowSpot {
    pub at: P2,
    pub size: f64,
}

fn gnum(v: f64) -> String {
    let s = format!("{:.1}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    s.replace('.', ",")
}

/// Message for a spot the tool cannot reach.
pub fn too_narrow_at(d: f64, sp: &NarrowSpot) -> String {
    format!(
        "Kontur ist bei X {} Y {} zu eng für den Versatz von {} mm (Fräserradius + Aufmaß) – etwa {} mm lang erreicht der Fräser dort nicht",
        gnum(sp.at[0]),
        gnum(sp.at[1]),
        gnum(d.abs()),
        gnum(sp.size)
    )
}

/// The raw offset of a ccw polygon as points (convex corners as fine arcs), without any check –
/// it may cross itself where the polygon is too narrow.
fn raw_offset_points(pts: &[P2], d: f64) -> Result<Vec<P2>, String> {
    let n = pts.len();
    let edge = |i: usize| {
        let e = sub(pts[(i + 1) % n], pts[i]);
        let l = len(e);
        (mul(e, 1.0 / l), [e[1] / l, -e[0] / l])
    };
    let mut out = Vec::new();
    for (i, &p) in pts.iter().enumerate() {
        let (u0, n0) = edge((i + n - 1) % n);
        let (u1, n1) = edge(i);
        let turn = cross(u0, u1);
        let a = add(p, mul(n0, d));
        let b = add(p, mul(n1, d));
        if turn.abs() < 1e-9 && dot(u0, u1) > 0.0 {
            out.push(b);
        } else if (d > 0.0) == (turn > 0.0) {
            // Arc round the corner from a to b, chord error ≤ 2 µm.
            let a0 = (a[1] - p[1]).atan2(a[0] - p[0]);
            let mut sw = (b[1] - p[1]).atan2(b[0] - p[0]) - a0;
            let cw = d < 0.0;
            if cw {
                sw = -((-sw).rem_euclid(std::f64::consts::TAU));
            } else {
                sw = sw.rem_euclid(std::f64::consts::TAU);
            }
            let step = 2.0 * (1.0 - 0.002 / d.abs()).clamp(-1.0, 1.0).acos();
            let k = ((sw.abs() / step.max(1e-3)).ceil() as usize).clamp(1, 720);
            for j in 0..=k {
                let ang = a0 + sw * j as f64 / k as f64;
                out.push([p[0] + d.abs() * ang.cos(), p[1] + d.abs() * ang.sin()]);
            }
        } else {
            let den = cross(u0, u1);
            if den.abs() < 1e-12 {
                return Err("Kontur hat eine Spitze, die nicht versetzt werden kann".into());
            }
            let s = cross(sub(b, a), u1) / den;
            out.push(add(a, mul(u0, s)));
        }
    }
    out.dedup_by(|x, y| dist(*x, *y) < 1e-9);
    Ok(out)
}

/// Where segments `a–b` and `c–e` cross strictly inside both: the parameters along each.
fn seg_hit(a: P2, b: P2, c: P2, e: P2) -> Option<(f64, f64)> {
    let r = sub(b, a);
    let q = sub(e, c);
    let den = cross(r, q);
    if den.abs() < 1e-15 {
        return None;
    }
    let ac = sub(c, a);
    let t = cross(ac, q) / den;
    let u = cross(ac, r) / den;
    (t > 1e-9 && t < 1.0 - 1e-9 && u > 1e-9 && u < 1.0 - 1e-9).then_some((t, u))
}

/// Stufe B: offset of a ccw polygon that is too narrow in places, repaired: the raw offset is cut
/// at its self-crossings, pieces that come closer to the polygon than `|d|` are dropped, the
/// rest is joined again and the largest loop kept. Dropped pieces larger than a corner rounding
/// (`2·|d|`) and further loops (regions behind a narrow neck) are reported as spots.
fn repair_offset(pts: &[P2], d: f64) -> Result<(Path2, Vec<NarrowSpot>), String> {
    let raw = raw_offset_points(pts, d)?;
    let m = raw.len();
    if m < 3 || m > 20_000 {
        return Err(too_narrow(d));
    }
    let seg = |i: usize| (raw[i], raw[(i + 1) % m]);
    // Crossings: per segment the (t, node) list; node positions.
    let mut on: Vec<Vec<(f64, usize)>> = vec![Vec::new(); m];
    let mut nodes: Vec<P2> = Vec::new();
    let bb = |a: P2, b: P2| (a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1]));
    let boxes: Vec<_> = (0..m).map(|i| { let (a, b) = seg(i); bb(a, b) }).collect();
    for i in 0..m {
        for j in i + 2..m {
            if i == 0 && j == m - 1 {
                continue;
            }
            let (x, y) = (boxes[i], boxes[j]);
            if x.2 < y.0 || y.2 < x.0 || x.3 < y.1 || y.3 < x.1 {
                continue;
            }
            let (a, b) = seg(i);
            let (c, e) = seg(j);
            if let Some((t, u)) = seg_hit(a, b, c, e) {
                let id = nodes.len();
                nodes.push(add(a, mul(sub(b, a), t)));
                on[i].push((t, id));
                on[j].push((u, id));
            }
        }
    }
    if nodes.is_empty() {
        return Err(too_narrow(d));
    }
    // The curve as a cyclic list of points, each crossing as a node.
    #[derive(Clone, Copy)]
    enum Pt {
        P(P2),
        N(usize),
    }
    let mut seq = Vec::with_capacity(m + 2 * nodes.len());
    for (i, list) in on.iter_mut().enumerate() {
        seq.push(Pt::P(raw[i]));
        list.sort_by(|x, y| x.0.total_cmp(&y.0));
        seq.extend(list.iter().map(|&(_, id)| Pt::N(id)));
    }
    let first = seq.iter().position(|p| matches!(p, Pt::N(_))).unwrap_or(0);
    seq.rotate_left(first);
    let pos = |p: &Pt| match *p {
        Pt::P(q) => q,
        Pt::N(id) => nodes[id],
    };
    // Pieces from node to node.
    struct Piece {
        from: usize,
        to: usize,
        pts: Vec<P2>,
    }
    let mut pieces = Vec::new();
    let mut cur: Vec<P2> = Vec::new();
    let mut from = match seq[0] {
        Pt::N(id) => id,
        Pt::P(_) => unreachable!(),
    };
    cur.push(nodes[from]);
    for p in seq.iter().skip(1).chain(std::iter::once(&seq[0])) {
        cur.push(pos(p));
        if let Pt::N(id) = *p {
            pieces.push(Piece { from, to: id, pts: std::mem::take(&mut cur) });
            from = id;
            cur.push(nodes[id]);
        }
    }
    let orig = Polyline { pts: pts.to_vec() };
    let tol = 0.005;
    let valid: Vec<bool> = pieces
        .iter()
        .map(|pc| {
            // Inner points and middles of the pieces' segments.
            let mut probe: Vec<P2> = pc.pts[1..pc.pts.len().saturating_sub(1)].to_vec();
            probe.extend(pc.pts.windows(2).map(|w| mul(add(w[0], w[1]), 0.5)));
            probe.iter().all(|q| orig.distance(*q) >= d.abs() - tol)
        })
        .collect();
    let extent = |v: &[P2]| {
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for q in v {
            lo = [lo[0].min(q[0]), lo[1].min(q[1])];
            hi = [hi[0].max(q[0]), hi[1].max(q[1])];
        }
        ((hi[0] - lo[0]).hypot(hi[1] - lo[1]), mul(add(lo, hi), 0.5))
    };
    let mut spots = Vec::new();
    for (pc, ok) in pieces.iter().zip(&valid) {
        if !ok {
            let (size, at) = extent(&pc.pts);
            if size > 2.0 * d.abs() + 0.05 {
                spots.push(NarrowSpot { at, size });
            }
        }
    }
    // Join the valid pieces into loops.
    let mut used = vec![false; pieces.len()];
    let mut loops: Vec<Vec<P2>> = Vec::new();
    for k in 0..pieces.len() {
        if used[k] || !valid[k] {
            continue;
        }
        used[k] = true;
        let start = pieces[k].from;
        let mut lp = pieces[k].pts.clone();
        let mut end = pieces[k].to;
        let mut closed = end == start;
        while !closed {
            let Some(n) = (0..pieces.len()).find(|&i| !used[i] && valid[i] && pieces[i].from == end) else { break };
            used[n] = true;
            lp.extend_from_slice(&pieces[n].pts[1..]);
            end = pieces[n].to;
            closed = end == start;
        }
        if closed && lp.len() > 3 {
            lp.pop();
            loops.push(lp);
        }
    }
    loops.retain(|l| signed_area(l) > 1e-9);
    let main = loops.iter().enumerate().max_by(|a, b| signed_area(a.1).total_cmp(&signed_area(b.1))).map(|(i, _)| i).ok_or_else(|| too_narrow(d))?;
    for (i, l) in loops.iter().enumerate() {
        if i != main {
            let (size, at) = extent(l);
            spots.push(NarrowSpot { at, size });
        }
    }
    let lp = &loops[main];
    // Check: nowhere closer to the polygon than the offset.
    if lp.iter().any(|q| orig.distance(*q) < d.abs() - tol) {
        return Err(too_narrow(d));
    }
    let mut path = Path2 { start: lp[0], segs: Vec::with_capacity(lp.len()) };
    for q in lp.iter().skip(1) {
        path.segs.push(Seg::Line { to: *q });
    }
    path.segs.push(Seg::Line { to: lp[0] });
    if d < 0.0 && spots.is_empty() {
        spots.extend(left_out(&orig, &path, d));
    }
    Ok((path, spots))
}

/// 25: what an inward offset lost without a word: a region where the tool fits, but which the
/// path doesn't enclose (a second region behind a narrow neck whose loop didn't close). Looked
/// for on a grid of 1/100 of the polygon.
fn left_out(orig: &Polyline, path: &Path2, d: f64) -> Option<NarrowSpot> {
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for q in &orig.pts {
        lo = [lo[0].min(q[0]), lo[1].min(q[1])];
        hi = [hi[0].max(q[0]), hi[1].max(q[1])];
    }
    let step = ((hi[0] - lo[0]).max(hi[1] - lo[1]) / 100.0).max(0.05);
    let inside = Polyline { pts: path.points(step) };
    let (mut a, mut b) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    let count = |k: usize| ((hi[k] - lo[k]) / step).floor() as usize;
    for j in 0..=count(1) {
        for i in 0..=count(0) {
            let q = [lo[0] + step * i as f64, lo[1] + step * j as f64];
            if orig.contains(q) && orig.distance(q) > d.abs() + 0.5 * step && !inside.contains(q) && inside.distance(q) > step {
                a = [a[0].min(q[0]), a[1].min(q[1])];
                b = [b[0].max(q[0]), b[1].max(q[1])];
            }
        }
    }
    let size = (b[0] - a[0]).hypot(b[1] - a[1]);
    (a[0] <= b[0]).then(|| NarrowSpot { at: mul(add(a, b), 0.5), size: size.max(step) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn split_keeps_arcs_and_lengths() {
        // Rounded rectangle: lines and arcs; cut at 5 places, one right at a corner.
        let p = Path2::rounded_rect([0.0, 0.0], 20.0, 10.0, 3.0);
        let l = p.length();
        let first = p.seg_lengths()[0];
        let cuts = [1.0, first, 30.0, 31.0, l - 2.0];
        let parts = p.split(&cuts);
        assert_eq!(parts.len(), 6);
        let sum: f64 = parts.iter().map(Path2::length).sum();
        assert!(near(sum, l), "{sum} {l}");
        assert!(near(parts[0].length(), 1.0) && near(parts[2].length(), 30.0 - first) && near(parts[3].length(), 1.0));
        for w in parts.windows(2) {
            assert!(dist(w[0].end(), w[1].start) < 1e-9);
        }
        assert!(dist(parts[5].end(), p.end()) < 1e-9);
    }

    #[test]
    fn circle_rect_slot_offsets() {
        let c = Shape::Circle { center: [10.0, 20.0], diameter: 30.0 };
        let p = c.offset(-5.0).unwrap().unwrap();
        assert!(near(p.length(), std::f64::consts::TAU * 10.0));
        assert!(p.is_closed());
        assert!(c.offset(-15.0).unwrap().is_none());

        let r = Shape::Rect { min: [0.0, 0.0], max: [100.0, 40.0], corner_radius: 8.0 };
        let o = r.outline().unwrap();
        let expected = 2.0 * (100.0 - 16.0) + 2.0 * (40.0 - 16.0) + std::f64::consts::TAU * 8.0;
        assert!(near(o.length(), expected), "{}", o.length());
        // Inward by 10: sharp corners, 80 × 20.
        let i = r.offset(-10.0).unwrap().unwrap();
        assert!(near(i.length(), 200.0));
        assert!(r.offset(-20.0).unwrap().is_none());
        // Outward by 2: corner radius 10.
        let g = r.offset(2.0).unwrap().unwrap();
        assert!(near(g.length(), 2.0 * 84.0 + 2.0 * 24.0 + std::f64::consts::TAU * 10.0));

        let s = Shape::Slot { a: [0.0, 0.0], b: [50.0, 0.0], width: 12.0 };
        let so = s.outline().unwrap();
        assert!(near(so.length(), 100.0 + std::f64::consts::TAU * 6.0));
        assert!(s.contains([25.0, 5.9]) && !s.contains([25.0, 6.1]) && s.contains([-5.9, 0.0]));
    }

    #[test]
    fn polygon_offsets() {
        // An L shape, given clockwise on purpose.
        let l = Shape::Polygon { points: vec![[0.0, 0.0], [0.0, 60.0], [20.0, 60.0], [20.0, 20.0], [80.0, 20.0], [80.0, 0.0]] };
        let o = l.outline().unwrap();
        assert!(near(o.length(), 60.0 + 20.0 + 40.0 + 60.0 + 20.0 + 80.0));
        // Outward 5: five convex corners get quarter arcs, the concave one a sharp corner.
        let out = l.offset(5.0).unwrap().unwrap();
        let arcs = out.segs.iter().filter(|s| matches!(s, Seg::Arc { .. })).count();
        assert_eq!(arcs, 5, "{:?}", out.segs);
        for p in out.points(0.5) {
            assert!((o.distance(p) - 5.0).abs() < 1e-3, "{p:?} {}", o.distance(p));
        }
        // Inward 5: one arc round the concave corner, the rest sharp; stays 5 mm inside.
        let inn = l.offset(-5.0).unwrap().unwrap();
        assert_eq!(inn.segs.iter().filter(|s| matches!(s, Seg::Arc { .. })).count(), 1);
        for p in inn.points(0.5) {
            assert!((o.distance(p) - 5.0).abs() < 1e-3);
            assert!(o.contains(p));
        }
        // The legs are 20 wide: inward 10.5 does not fit.
        assert!(l.offset(-10.5).is_err());
        // Bad polygons.
        assert!(Shape::Polygon { points: vec![[0.0, 0.0], [1.0, 1.0]] }.validate().is_err());
        assert!(Shape::Polygon { points: vec![[0.0, 0.0], [10.0, 10.0], [10.0, 0.0], [0.0, 10.0]] }.validate().is_err());
        assert!(Shape::Polygon { points: vec![[0.0, 0.0], [f64::NAN, 1.0], [1.0, 0.0]] }.validate().is_err());
    }

    #[test]
    fn reversed_path() {
        let r = Shape::Rect { min: [0.0, 0.0], max: [10.0, 10.0], corner_radius: 2.0 }.outline().unwrap();
        let b = r.reversed();
        assert!(near(b.length(), r.length()));
        assert_eq!(b.start, r.end());
        assert!(b.segs.iter().any(|s| matches!(s, Seg::Arc { cw: true, .. })));
    }
}

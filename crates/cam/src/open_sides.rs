//! Solid JAK 19 (JAK 07.12.: „nur den Absatzboden anklicken, Solid JAK erkennt selbst, dass
//! 3 Seiten offen sind, und räumt nur den Absatz“): offene Seiten einer Tasche erkennen.
//!
//! Eine gerade Seite der angeklickten Fläche ist offen, wenn gleich daneben (nach außen) kein
//! Modell über dem Taschenboden liegt – dort ist keine Wand, nur Luft oder tieferes Material.
//! Offene Seiten werden um `reach` nach außen geschoben (die Nachbarseiten verlängert bis zum
//! Schnittpunkt): die Tasche reicht dann über die Kante hinaus, der Fräser räumt bis an die
//! Kante und an den Ecken bleibt nichts stehen. Wände (geschlossene Seiten) und Bögen bleiben,
//! wo sie sind. Ist im dazugekommenen Streifen doch irgendwo Modell über dem Boden, bleibt die
//! Tasche, wie gezeichnet (lieber Material stehen lassen als ins Teil fräsen).

use crate::geom2d::{P2, Shape};
use crate::surface::{Cutter, TriMesh};

/// Was die Erkennung ergeben hat.
#[derive(Clone, Debug, PartialEq)]
pub enum OpenSides {
    /// Die erweiterte Tasche und wie viele Seiten offen sind.
    Widened(Shape, usize),
    /// Keine Seite offen: die Tasche bleibt.
    None,
    /// Seiten wären offen, aber im erweiterten Bereich liegt Modell über dem Boden (Hinweis).
    Blocked(usize),
}

/// Kürzeste gerade Seite, die offen sein kann (kürzere sind Stücke von Bögen), mm.
const MIN_SIDE: f64 = 1.0;
/// So viel höher als der Boden darf das Modell neben einer offenen Seite liegen, mm.
const ABOVE: f64 = 0.02;

fn sub(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn len(a: P2) -> f64 {
    a[0].hypot(a[1])
}

/// Höhe des Modells unter einem Punkt (Nadel), `None` wo kein Modell ist.
fn model_at(mesh: &TriMesh, q: P2, buf: &mut Vec<u32>) -> Option<f64> {
    mesh.drop_with(Cutter::new(0.01, 0.0), q[0], q[1], buf)
}

/// Erkennt offene Seiten der Tasche `shape` mit dem Boden auf `floor` am Modell `mesh` und
/// schiebt sie um `reach` nach außen.
pub fn detect(shape: &Shape, floor: f64, mesh: &TriMesh, reach: f64) -> Result<OpenSides, String> {
    let outline = shape.outline()?;
    let mut pts = outline.vertices(0.002);
    if pts.len() > 1 && len(sub(pts[0], pts[pts.len() - 1])) < 1e-9 {
        pts.pop();
    }
    // Gleiche Punkte hintereinander raus, und Punkte mitten auf einer Geraden (ein Rechteck
    // beginnt mitten auf einer Seite): eine Seite ist eine Seite.
    pts.dedup_by(|b, a| len(sub(*a, *b)) < 1e-9);
    loop {
        let m = pts.len();
        if m < 4 {
            break;
        }
        let straight = (0..m).find(|&i| {
            let (a, b, c) = (pts[(i + m - 1) % m], pts[i], pts[(i + 1) % m]);
            let (u, v) = (sub(b, a), sub(c, b));
            let cross = u[0] * v[1] - u[1] * v[0];
            cross.abs() <= 1e-9 * len(u) * len(v) && u[0] * v[0] + u[1] * v[1] > 0.0
        });
        match straight {
            Some(i) => {
                pts.remove(i);
            }
            None => break,
        }
    }
    let n = pts.len();
    if n < 3 || !(reach > 0.0) {
        return Ok(OpenSides::None);
    }
    let mut buf = Vec::new();
    // Seite i: von pts[i] nach pts[i+1]; die Kontur läuft gegen den Uhrzeiger, außen ist rechts.
    let normal = |i: usize| {
        let d = sub(pts[(i + 1) % n], pts[i]);
        let l = len(d).max(1e-12);
        [d[1] / l, -d[0] / l]
    };
    let side_len = |i: usize| len(sub(pts[(i + 1) % n], pts[i]));
    let mut open = vec![false; n];
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        let d = sub(b, a);
        let l = len(d);
        if l < 1e-9 {
            continue;
        }
        let nn = normal(i);
        // Proben alle ≤ 1 mm entlang der Seite (nicht ganz an den Ecken), in drei Abständen.
        // 21 (JAK 14.12., Platte mit runden Ecken): auch die kurzen Sehnen eines Eckradius
        // werden geprüft (Mitte) – vorher galten sie als Wand, und an jeder runden Ecke blieb
        // eine Kerbe Rohteil stehen.
        let samples: Vec<f64> = if l < MIN_SIDE {
            vec![0.5]
        } else {
            let k = (l / 1.0).ceil().max(2.0) as usize;
            (0..=k).map(|j| 0.1 / l + (1.0 - 0.2 / l) * j as f64 / k as f64).collect()
        };
        let mut free = true;
        'side: for t in samples {
            let on = [a[0] + d[0] * t, a[1] + d[1] * t];
            for off in [0.1, 0.5 * reach, reach] {
                let q = [on[0] + nn[0] * off, on[1] + nn[1] * off];
                if model_at(mesh, q, &mut buf).is_some_and(|h| h > floor + ABOVE) {
                    free = false;
                    break 'side;
                }
            }
        }
        open[i] = free;
    }
    // Gezählt (für den Hinweis) werden nur echte Seiten, nicht die Sehnen eines Radius.
    let long: Vec<usize> = (0..n).filter(|i| side_len(*i) >= MIN_SIDE).collect();
    let count = long.iter().filter(|i| open[**i]).count();
    if count == 0 {
        return Ok(OpenSides::None);
    }
    // 21 (Analyse A4): rundum offen (Fläche ganz oben, z. B. eine Stufe ums ganze Teil) heißt
    // alle Seiten erweitern – vorher blieb dann alles, wie angeklickt, und um die Kante stand
    // eine dünne Wand („Wanne“).
    // Die Ecken neu: Schnittpunkt der (verschobenen) Nachbarseiten.
    let shifted = |i: usize| {
        let o = if open[i] { reach } else { 0.0 };
        let nn = normal(i);
        let a = [pts[i][0] + nn[0] * o, pts[i][1] + nn[1] * o];
        let b = [pts[(i + 1) % n][0] + nn[0] * o, pts[(i + 1) % n][1] + nn[1] * o];
        (a, b)
    };
    let meet = |p: usize, i: usize| -> Option<P2> {
        let (a1, b1) = shifted(p);
        let (a2, b2) = shifted(i);
        let (d1, d2) = (sub(b1, a1), sub(b2, a2));
        let cross = d1[0] * d2[1] - d1[1] * d2[0];
        if cross.abs() <= 1e-9 * len(d1) * len(d2) {
            return None;
        }
        let t = ((a2[0] - a1[0]) * d2[1] - (a2[1] - a1[1]) * d2[0]) / cross;
        Some([a1[0] + d1[0] * t, a1[1] + d1[1] * t])
    };
    // Ecke an Punkt v (zwischen Seite v−1 und v).
    let corner = |v: usize, out: &mut Vec<P2>| {
        let p = (v + n - 1) % n;
        if !open[p] && !open[v] {
            out.push(pts[v]);
            return;
        }
        // Nur in der Nähe der Ecke (spitze Ecken und fast gerade Übergänge: Stufe).
        match meet(p, v).filter(|x| len(sub(*x, pts[v])) <= 3.0 * reach) {
            Some(x) => out.push(x),
            None => {
                out.push(shifted(p).1);
                out.push(shifted(v).0);
            }
        }
    };
    let mut out: Vec<P2> = Vec::with_capacity(n + 8);
    if long.len() < 2 {
        for v in 0..n {
            corner(v, &mut out);
        }
    } else {
        for k in 0..long.len() {
            let (p, i) = (long[(k + long.len() - 1) % long.len()], long[k]);
            // Kurze Stücke (Radius) zwischen den zwei Seiten p und i.
            let run: Vec<usize> = (1..n).map(|s| (p + s) % n).take_while(|j| *j != i).collect();
            if run.is_empty() {
                corner(i, &mut out);
                continue;
            }
            // Beide Seiten und der ganze Radius offen: wie ein Rohteil eckig weiterfräsen –
            // die verschobenen Seiten treffen sich (sonst bliebe die Rohteilecke stehen).
            let span = len(sub(pts[i], pts[(p + 1) % n]));
            let sharp = (open[p] && open[i] && run.iter().all(|j| open[*j]))
                .then(|| meet(p, i))
                .flatten()
                .filter(|x| len(sub(*x, pts[i])) <= span + 3.0 * reach);
            match sharp {
                Some(x) => out.push(x),
                None => {
                    for &j in &run {
                        corner(j, &mut out);
                    }
                    corner(i, &mut out);
                }
            }
        }
    }
    out.dedup_by(|b, a| len(sub(*a, *b)) < 1e-6);
    let widened = Shape::Polygon { points: out };
    if widened.validate().is_err() {
        return Ok(OpenSides::Blocked(count));
    }
    let wide = widened.outline()?;
    // Der dazugekommene Streifen muss frei sein (Raster 0,5 mm).
    let (lo, hi) = wide.bounds();
    let orig = outline.polyline_step(0.2);
    let wpoly = wide.polyline_step(0.2);
    let g = 0.5;
    let nx = ((hi[0] - lo[0]) / g).ceil() as usize + 1;
    let ny = ((hi[1] - lo[1]) / g).ceil() as usize + 1;
    if nx.saturating_mul(ny) > 4_000_000 {
        return Ok(OpenSides::Blocked(count));
    }
    for jy in 0..ny {
        for ix in 0..nx {
            let q = [lo[0] + ix as f64 * g, lo[1] + jy as f64 * g];
            if !wpoly.contains(q) || orig.contains(q) || orig.distance(q) < 0.1 {
                continue;
            }
            if model_at(mesh, q, &mut buf).is_some_and(|h| h > floor + ABOVE) {
                return Ok(OpenSides::Blocked(count));
            }
        }
    }
    Ok(OpenSides::Widened(widened, count))
}

/// Der Hinweis zur Erkennung (für die Warnungen der Bearbeitung).
pub fn note(r: &OpenSides, reach_beyond: f64) -> Option<String> {
    let mm = |x: f64| format!("{x:.1}").replace('.', ",");
    match r {
        OpenSides::Widened(_, n) => Some(format!(
            "Offene Seiten erkannt: {n} Seite(n) ohne Wand – dort fährt der Fräser {} mm über die Kante hinaus, an den Ecken bleibt nichts stehen",
            mm(reach_beyond)
        )),
        // 21 (Analyse B7): eine geschlossene Tasche ist der Normalfall – kein Hinweis.
        OpenSides::None => None,
        OpenSides::Blocked(n) => Some(format!(
            "Offene Seiten erkennen: {n} Seite(n) wären offen, aber daneben liegt Teil über dem Boden – die Tasche bleibt, wie angeklickt (nichts erweitert)"
        )),
    }
}

/// 21 (Analyse 13.12., A2/R1): Auf welcher Seite einer angeklickten Kette steht das Teil?
/// `Some(true)`: innen (Zapfen, Außenkante einer Platte → Kontur/Fase **außen**),
/// `Some(false)`: außen (Loch, Tasche → **innen**), `None`: nicht zu erkennen. Proben 0,3 mm
/// neben der Kette auf beiden Seiten: höher als die Kette = Teil (Unterkante eines Zapfens);
/// ist das auf keiner Seite so (Oberkante), zählt, wo das Teil bis zur Kette reicht.
pub fn material_inside(shape: &Shape, z: f64, mesh: &TriMesh) -> Option<bool> {
    let pts = shape.outline().ok()?.vertices(0.05);
    let n = pts.len();
    if n < 3 {
        return None;
    }
    let mut a2 = 0.0;
    for i in 0..n {
        let (p, q) = (pts[i], pts[(i + 1) % n]);
        a2 += p[0] * q[1] - q[0] * p[1];
    }
    let ccw = if a2 >= 0.0 { 1.0 } else { -1.0 };
    let mut buf = Vec::new();
    let mut samples: Vec<(Option<f64>, Option<f64>)> = Vec::new();
    // Höchstens ~200 Proben gleichmäßig über die Kette.
    let total: f64 = (0..n).map(|i| len(sub(pts[(i + 1) % n], pts[i]))).sum();
    let step = (total / 200.0).max(0.2);
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        let d = sub(b, a);
        let l = len(d);
        if l < 1e-9 {
            continue;
        }
        let nl = [-d[1] / l * ccw, d[0] / l * ccw];
        let k = (l / step).ceil().max(1.0) as usize;
        for j in 0..k {
            let t = (j as f64 + 0.5) / k as f64;
            let m = [a[0] + d[0] * t, a[1] + d[1] * t];
            let inn = model_at(mesh, [m[0] + nl[0] * 0.3, m[1] + nl[1] * 0.3], &mut buf);
            let out = model_at(mesh, [m[0] - nl[0] * 0.3, m[1] - nl[1] * 0.3], &mut buf);
            samples.push((inn, out));
        }
    }
    let vote = |f: &dyn Fn(Option<f64>) -> bool| {
        let i = samples.iter().filter(|s| f(s.0)).count();
        let o = samples.iter().filter(|s| f(s.1)).count();
        (i, o)
    };
    let tot = samples.len().max(1);
    for f in [&(|h: Option<f64>| h.is_some_and(|h| h > z + 0.05)) as &dyn Fn(Option<f64>) -> bool, &|h: Option<f64>| h.is_some_and(|h| h >= z - 0.05)] {
        let (i, o) = vote(f);
        // Deutlich mehr auf einer Seite (mindestens ein Viertel der Proben Unterschied).
        if i.abs_diff(o) * 4 >= tot {
            return Some(i > o);
        }
    }
    None
}

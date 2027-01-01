//! 29: Vorschub anpassen: in der Luft schnell, beim Schruppen nach der Last.
//!
//! Die fertige Bahn fährt in Stücken von einem halben Millimeter durch das mitgefräste Rohteil.
//! - Luft: Das Werkzeug hat rundum Abstand zu allem Material und zum Spannmittel. Dort gilt der
//!   größte Vorschub der Maschine. Vor dem nächsten Material wird so früh umgeschaltet, dass die
//!   Maschine bis dahin sicher abgebremst hat.
//! - Last (nur Adaptiv): Nimmt der Fräser weniger als eingestellt, fährt er schneller (höchstens
//!   1,5-fach, der Span höchstens ein Viertel dicker), nimmt er mehr, langsamer.
//! - Eintauchen, Rampen und Helix im Material behalten ihren Vorschub.
//! Der Weg selbst ändert sich nicht, nur der Vorschub (Bewegungen werden dafür geteilt).

use crate::linking::Rest;
use crate::load::{STEP, points};
use crate::stocksim::SimCutter;
use crate::toolpath::{Move, P3, Toolpath, dist};

/// Womit gerechnet wird.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    /// Eingestellter Vorschub der Bearbeitung, mm/min.
    pub feed: f64,
    /// Vorschub in der Luft, mm/min.
    pub air: f64,
    /// Eilgang in Z, mm/min: schneller geht es auch in der Luft nicht hinunter.
    pub air_z: f64,
    /// Beschleunigung in X/Y und in Z, mm/s².
    pub accel: [f64; 2],
    /// Nur beim Adaptiv-Schruppen: Tiefe und Breite der Einstellung, mm.
    pub load: Option<[f64; 2]>,
}

/// Was in einer Bahn steckt.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Share {
    /// Weg im Vorschub und davon ohne Schnitt, mm.
    pub feed_mm: f64,
    pub air_mm: f64,
    /// Zeit ohne Beschleunigung, s: schneidend, und ohne Schnitt (Eilgänge zählen dazu).
    pub cut_s: f64,
    pub air_s: f64,
}

impl Share {
    /// Anteil der Zeit, in der nichts geschnitten wird, 0…1.
    pub fn air(&self) -> f64 {
        let all = self.cut_s + self.air_s;
        if all > 0.0 { self.air_s / all } else { 0.0 }
    }
}

/// Unter so viel Spanquerschnitt gilt ein Stück als Luft, mm².
const NOTHING: f64 = 0.02;
/// Seitlicher Abstand zum Material, damit eine Stelle als Luft gilt, mm.
const SIDE: f64 = 0.5;
/// Abstand zum rohen Rohteil: das ist in Wirklichkeit oft etwas größer als gezeichnet, mm.
const RAW: f64 = 2.0;
/// Näher als [`SIDE`], aber noch so weit weg, dass die Simulation nichts sieht, mm: dort nur
/// [`BESIDE`]-mal der eingestellte Vorschub, und nur beim Adaptiv-Schruppen.
const NEAR: f64 = 0.1;
const BESIDE: f64 = 2.5;
/// Höhe über dem Material beim Schlichten, mm (beim Schruppen darf der Boden berührt werden).
const ABOVE: f64 = 0.3;
/// So weit vor dem Material ist der Vorschub schon wieder normal, mm.
const EARLY: f64 = 1.0;
/// Kürzere schnelle Stücke lohnen nicht, mm.
const SHORT: f64 = 2.0;
/// Zwischenstufen beim Abbremsen aus der Luft (Anteil am Luftvorschub).
const BRAKE: [f64; 4] = [1.0, 0.6, 0.3, 0.15];
/// Stufen beim Schruppen (die Maschine soll nicht ständig umschalten).
const STEPS: [f64; 11] = [0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0, 1.1, 1.2, 1.35, 1.5];

struct Bit {
    mv: usize,
    to: P3,
    len: f64,
    /// Grundvorschub.
    base: f64,
    rapid: bool,
    /// Senkrecht hinunter, Rampe hinunter oder eben/hinauf.
    down: bool,
    steep: bool,
    /// Größter Vorschub, wenn hier Luft ist; `None`: Material in der Nähe.
    air: Option<f64>,
    area: f64,
    depth: f64,
    want: f64,
}

/// Dicke des Spans bei der Breite `x` (Anteil am Durchmesser) gegenüber der vollen Dicke.
fn chip(x: f64) -> f64 {
    if x >= 0.5 { 1.0 } else { 2.0 * (x.max(1e-4) * (1.0 - x)).sqrt() }
}

/// Faktor auf den eingestellten Vorschub bei Spanquerschnitt `area` und Schnitttiefe `depth`.
pub fn factor(area: f64, depth: f64, [deep, wide]: [f64; 2], diameter: f64) -> f64 {
    let nominal = deep * wide;
    if area <= 0.0 || nominal <= 0.0 {
        return STEPS[STEPS.len() - 1];
    }
    if area > nominal * 1.02 {
        return (nominal / area).max(STEPS[0]);
    }
    // Kraft: mit weniger Querschnitt steigt der Vorschub nur mit der Wurzel.
    let force = (nominal / area).sqrt();
    // Span: höchstens ein Viertel dicker als bei der eingestellten Breite.
    let width = (area / depth.max(0.05)).min(diameter);
    let thin = 1.25 * chip(wide / diameter) / chip(width / diameter);
    force.min(thin).clamp(1.0, STEPS[STEPS.len() - 1])
}

/// Wie frei es um `a`–`b` ist.
#[derive(Clone, Copy, PartialEq)]
enum Room {
    /// Material im Weg oder daneben.
    None,
    /// Es wird nichts geschnitten, aber dicht daneben steht Material (geräumte Wand, rohes Rohteil).
    Near,
    /// Rundum Abstand.
    Free,
}

fn room(rest: &Rest, stock: &crate::program::Stock, a: P3, b: P3, r: f64, floor_ok: bool) -> Room {
    let half = 0.5 * rest.cell();
    let above = if floor_ok { -0.02 } else { ABOVE };
    if !rest.free(a, b, r + NEAR + half, above) {
        return Room::None;
    }
    let beside = |q: P3| q[0] < stock.min[0] || q[0] > stock.max[0] || q[1] < stock.min[1] || q[1] > stock.max[1];
    let side = if beside(a) || beside(b) { RAW } else { SIDE };
    if !rest.free(a, b, r + side + half, above) {
        return Room::Near;
    }
    // Über der rohen Oberseite mehr Abstand.
    let low = a[2].min(b[2]);
    if low > stock.max[2] - 1e-6 && low < stock.max[2] + EARLY && !rest.free(a, b, r + RAW, EARLY) {
        return Room::Near;
    }
    Room::Free
}

/// Teilt `from`→`m` an den Stellen `cuts` und gibt jedem Stück seinen Vorschub.
fn split(m: &Move, parts: &[(P3, f64)], out: &mut Vec<Move>) {
    for (to, feed) in parts {
        out.push(match *m {
            Move::Arc { center, clockwise, .. } => Move::Arc { to: *to, center, clockwise, feed: *feed },
            _ => Move::Linear { to: *to, feed: *feed },
        });
    }
}

/// Passt die Vorschübe an (`pace`) oder misst nur (`None`). `rest` ist das Material vor der
/// Bearbeitung; danach steht das Material nach ihr darin.
pub fn adapt(tp: &Toolpath, rest: &mut Rest, stock: &crate::program::Stock, c: &SimCutter, rapids: [f64; 3], pace: Option<&Pace>) -> (Toolpath, Share) {
    let r = c.radius;
    let mut bits: Vec<Bit> = Vec::new();
    let mut share = Share::default();
    let mut at: Option<P3> = None;
    let rapid_s = |a: P3, b: P3| -> f64 { (0..3).map(|k| (b[k] - a[k]).abs() / rapids[k].max(1.0) * 60.0).fold(0.0, f64::max) };
    for (mv, m) in tp.moves.iter().enumerate() {
        let Some(a0) = at else {
            at = (Toolpath { moves: vec![m.clone()] }).last_point();
            if matches!(m, Move::Drill { .. }) {
                rest.cut_path(c, &Toolpath { moves: vec![m.clone()] });
            }
            continue;
        };
        match *m {
            Move::Drill { feed, top, bottom, .. } => {
                share.cut_s += (top - bottom).max(0.0) / feed.max(1.0) * 60.0;
                at = Some(rest.cut_move(c, a0, m));
            }
            Move::Rapid(p) => {
                share.air_s += rapid_s(a0, p);
                rest.cut_move(c, a0, m);
                bits.push(Bit { mv, to: p, len: 0.0, base: 0.0, rapid: true, down: false, steep: false, air: None, area: 0.0, depth: 0.0, want: 0.0 });
                at = Some(p);
            }
            Move::Linear { feed, .. } | Move::Arc { feed, .. } => {
                let bend = match *m {
                    Move::Arc { center, .. } => (a0[0] - center[0]).hypot(a0[1] - center[1]),
                    _ => f64::INFINITY,
                };
                let mut a = a0;
                for b in points(a0, m, STEP) {
                    let len = dist(a, b);
                    let flat = (b[0] - a[0]).hypot(b[1] - a[1]);
                    let dz = b[2] - a[2];
                    let free = pace.map_or(Room::None, |p| room(rest, stock, a, b, r, p.load.is_some()));
                    let air = pace.filter(|p| free == Room::Free || free == Room::Near && p.load.is_some()).map(|p| {
                        let mut v = if free == Room::Free { p.air } else { p.air.min(BESIDE * p.feed) };
                        if dz.abs() > 1e-9 {
                            v = v.min(p.air_z * len / dz.abs());
                        }
                        if bend.is_finite() {
                            v = v.min(60.0 * (p.accel[0] * bend).sqrt());
                        }
                        v
                    });
                    let s = rest.take(c, a, b);
                    let area = if len > 1e-9 { s.volume / len } else { 0.0 };
                    share.feed_mm += len;
                    if area <= NOTHING {
                        share.air_mm += len;
                    }
                    let base = pace.map_or(feed, |p| feed.min(p.feed));
                    bits.push(Bit { mv, to: b, len, base, rapid: false, down: dz < -1e-6, steep: dz < -1e-6 && flat < 1e-6, air, area, depth: s.most, want: base });
                    a = b;
                }
                at = Some(a);
            }
        }
    }
    let Some(p) = pace else {
        for b in bits.iter().filter(|b| !b.rapid) {
            let t = b.len / b.base.max(1.0) * 60.0;
            if b.area <= NOTHING { share.air_s += t } else { share.cut_s += t }
        }
        return (tp.clone(), share);
    };

    // Wunsch je Stück.
    if let Some(load) = p.load {
        loads(&mut bits, load, p.feed, 2.0 * r);
    }
    for b in bits.iter_mut().filter(|b| !b.rapid) {
        if let Some(v) = b.air {
            b.want = b.want.max(v);
        }
    }
    // Rechtzeitig langsamer: vom Ende her. `slow` ist der Vorschub dahinter, `gone` der Abstand.
    let (mut slow, mut gone) = (0.0f64, f64::INFINITY);
    for b in bits.iter_mut().rev() {
        if b.rapid {
            // Vor einem Eilgang hält die Maschine ohnehin an.
            (slow, gone) = (f64::INFINITY, 0.0);
            continue;
        }
        if b.want <= slow + 1e-9 {
            (slow, gone) = (b.want, 0.0);
        } else {
            let a = 0.7 * if b.steep { p.accel[1] } else { p.accel[0] };
            let need = |v: f64| EARLY + ((v / 60.0).powi(2) - (slow / 60.0).powi(2)) / (2.0 * a);
            if need(b.want) <= gone {
                (slow, gone) = (b.want, 0.0);
            } else if let Some(v) = BRAKE.iter().map(|k| k * p.air).find(|v| *v < b.want && *v > 1.5 * slow && need(*v) <= gone) {
                b.want = v;
                (slow, gone) = (v, 0.0);
            } else {
                b.want = slow;
            }
        }
        gone += b.len;
    }
    // Kurze schnelle Stücke glätten: jedes Stück gleichen Vorschubs mit seinen Nachbarn.
    let mut i = 0;
    while i < bits.len() {
        if bits[i].rapid {
            i += 1;
            continue;
        }
        let mut k = i;
        let mut len = 0.0;
        while k < bits.len() && !bits[k].rapid && (bits[k].want - bits[i].want).abs() < 1e-9 {
            len += bits[k].len;
            k += 1;
        }
        let before = (i > 0 && !bits[i - 1].rapid).then(|| bits[i - 1].want);
        let after = bits.get(k).filter(|b| !b.rapid).map(|b| b.want);
        let v = bits[i].want;
        if len < SHORT
            && let Some(n) = match (before, after) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            }
            && n < v - 1e-9
        {
            for b in &mut bits[i..k] {
                b.want = n.max(b.base.min(v));
            }
        }
        i = k;
    }

    // Bahn mit den neuen Vorschüben.
    let mut out = Toolpath { moves: Vec::with_capacity(tp.moves.len() + bits.len() / 8) };
    let mut k = 0;
    for (mv, m) in tp.moves.iter().enumerate() {
        let s = k;
        while k < bits.len() && bits[k].mv == mv {
            k += 1;
        }
        if s == k || bits[s].rapid {
            out.moves.push(m.clone());
            continue;
        }
        let mut parts: Vec<(P3, f64)> = Vec::new();
        for b in &bits[s..k] {
            let v = b.want.round().max(1.0);
            let t = b.len / v * 60.0;
            if b.area <= NOTHING { share.air_s += t } else { share.cut_s += t }
            match parts.last_mut() {
                Some(l) if (l.1 - v).abs() < 0.5 => l.0 = b.to,
                _ => parts.push((b.to, v)),
            }
        }
        if parts.len() == 1 && (parts[0].1 - feed_of(m)).abs() < 0.5 {
            out.moves.push(m.clone());
        } else {
            split(m, &parts, &mut out.moves);
        }
    }
    (out, share)
}

fn feed_of(m: &Move) -> f64 {
    match m {
        Move::Linear { feed, .. } | Move::Arc { feed, .. } => *feed,
        _ => 0.0,
    }
}

/// Schruppen: Vorschub nach dem Spanquerschnitt, über einen Fräserradius gemittelt und nach vorn
/// geschaut (die größte Last der nächsten Strecke zählt).
fn loads(bits: &mut [Bit], load: [f64; 2], feed: f64, diameter: f64) {
    let window = diameter / 2.0;
    let usable = |b: &Bit| !b.rapid && !b.down;
    let n = bits.len();
    // Mittel über das Fenster, das an diesem Stück endet: Querschnitt und größte Tiefe.
    let mut mean = vec![(0.0f64, 0.0f64); n];
    let mut run: std::collections::VecDeque<usize> = std::collections::VecDeque::new();
    let (mut len, mut vol) = (0.0, 0.0);
    for i in 0..n {
        if !usable(&bits[i]) {
            run.clear();
            (len, vol) = (0.0, 0.0);
            continue;
        }
        run.push_back(i);
        len += bits[i].len;
        vol += bits[i].len * bits[i].area;
        while let Some(&f) = run.front()
            && len - bits[f].len >= window - 1e-9
        {
            run.pop_front();
            len -= bits[f].len;
            vol -= bits[f].len * bits[f].area;
        }
        mean[i] = (vol / len.max(window), run.iter().map(|k| bits[*k].depth).fold(0.0, f64::max));
    }
    for i in 0..n {
        if !usable(&bits[i]) || bits[i].base < feed - 0.5 {
            continue;
        }
        let (mut ahead, mut f) = (0.0, f64::INFINITY);
        let mut k = i;
        while k < n && ahead <= window && usable(&bits[k]) {
            f = f.min(factor(mean[k].0, mean[k].1, load, diameter));
            ahead += bits[k].len;
            k += 1;
        }
        let step = STEPS.iter().rev().find(|s| **s <= f + 1e-9).copied().unwrap_or(STEPS[0]);
        bits[i].want = bits[i].base * step;
    }
}

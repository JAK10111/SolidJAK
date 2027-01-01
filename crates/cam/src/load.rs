//! 29: Die Last des Fräsers, Stück für Stück an einem mitgefrästen Rohteil nachgemessen.
//!
//! Maß ist der Spanquerschnitt: abgenommenes Volumen je Millimeter Weg (mm²). Beim geraden Schnitt
//! ist das Tiefe × Breite, also genau Tiefenzustellung × seitliche Zustellung.

use crate::linking::Rest;
use crate::stocksim::SimCutter;
use crate::toolpath::{Move, P3, Toolpath, dist};

/// Ein Stück der Bahn von höchstens [`STEP`] Länge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bite {
    /// Nummer der Bewegung in der Bahn.
    pub mv: usize,
    pub from: P3,
    pub to: P3,
    pub rapid: bool,
    pub feed: f64,
    /// Abgenommenes Volumen, mm³.
    pub volume: f64,
    /// Tiefster Schnitt in diesem Stück, mm.
    pub depth: f64,
}

impl Bite {
    pub fn len(&self) -> f64 {
        dist(self.from, self.to)
    }
    pub fn is_empty(&self) -> bool {
        self.len() < 1e-9
    }
    /// Waagrecht (kein Eintauchen, keine Rampe, kein Abheben).
    pub fn level(&self) -> bool {
        (self.from[2] - self.to[2]).abs() < 1e-6
    }
}

/// Länge eines Stücks beim Messen, mm.
pub const STEP: f64 = 0.5;

/// Punkte einer Bewegung, höchstens `step` auseinander (Bögen genau auf dem Bogen).
pub fn points(from: P3, m: &Move, step: f64) -> Vec<P3> {
    match *m {
        Move::Rapid(p) | Move::Linear { to: p, .. } => {
            let n = (dist(from, p) / step).ceil().max(1.0) as usize;
            (1..=n)
                .map(|k| {
                    let t = k as f64 / n as f64;
                    if k == n { p } else { [from[0] + (p[0] - from[0]) * t, from[1] + (p[1] - from[1]) * t, from[2] + (p[2] - from[2]) * t] }
                })
                .collect()
        }
        Move::Arc { to, center, clockwise, .. } => crate::linking::arc_points(from, to, center, clockwise, step),
        Move::Drill { .. } => Vec::new(),
    }
}

/// Fährt die Bahn durch `rest` und misst jedes Stück. Bohrzyklen werden mitgeschnitten, aber
/// nicht gemessen.
pub fn measure(tp: &Toolpath, rest: &mut Rest, c: &SimCutter) -> Vec<Bite> {
    let mut out = Vec::new();
    let mut at: Option<P3> = None;
    for (mv, m) in tp.moves.iter().enumerate() {
        let Some(mut a) = at else {
            at = (Toolpath { moves: vec![m.clone()] }).last_point();
            continue;
        };
        if matches!(m, Move::Drill { .. }) {
            at = Some(rest.cut_move(c, a, m));
            continue;
        }
        let (rapid, feed) = match m {
            Move::Linear { feed, .. } | Move::Arc { feed, .. } => (false, *feed),
            _ => (true, 0.0),
        };
        for b in points(a, m, STEP) {
            let s = rest.take(c, a, b);
            out.push(Bite { mv, from: a, to: b, rapid, feed, volume: s.volume, depth: s.most });
            a = b;
        }
        at = Some(a);
    }
    out
}

/// Zusammenfassung für Tests und Vergleiche.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Summary {
    /// Weg im Vorschub und davon ohne Schnitt, mm.
    pub cut_mm: f64,
    pub air_mm: f64,
    pub rapid_mm: f64,
    /// Zahl der Eilgänge.
    pub rapids: usize,
    /// Größter Spanquerschnitt (mm²) auf waagrechtem Weg, über `window` mm gemittelt, und wo.
    pub peak: f64,
    pub peak_at: P3,
    /// 99 % des schneidenden Wegs liegen darunter, mm².
    pub p99: f64,
    /// Im Eilgang abgenommen, mm³.
    pub rapid_volume: f64,
}

/// Unter so viel Spanquerschnitt gilt ein Stück als Luft, mm².
const AIR: f64 = 0.02;

/// Die Last über gleitende Fenster von `window` mm (Fräserradius: so weit reicht ein Eingriff).
pub fn summary(bites: &[Bite], window: f64) -> Summary {
    let mut s = Summary::default();
    let mut areas: Vec<(f64, f64)> = Vec::new();
    let mut run: std::collections::VecDeque<(f64, f64)> = std::collections::VecDeque::new();
    let (mut len, mut vol) = (0.0, 0.0);
    let mut last_rapid = usize::MAX;
    for b in bites {
        let l = b.len();
        if b.rapid {
            s.rapid_mm += l;
            s.rapid_volume += b.volume;
            if last_rapid != b.mv {
                s.rapids += 1;
                last_rapid = b.mv;
            }
        } else {
            s.cut_mm += l;
            if b.volume <= AIR * l {
                s.air_mm += l;
            }
        }
        if b.rapid || !b.level() {
            run.clear();
            (len, vol) = (0.0, 0.0);
            continue;
        }
        run.push_back((l, b.volume));
        len += l;
        vol += b.volume;
        while let Some(&(l0, v0)) = run.front()
            && len - l0 >= window - 1e-9
        {
            run.pop_front();
            len -= l0;
            vol -= v0;
        }
        if len >= window - 1e-6 {
            let a = vol / len;
            areas.push((a, l));
            if a > s.peak {
                (s.peak, s.peak_at) = (a, b.to);
            }
        }
    }
    areas.retain(|a| a.0 > AIR);
    areas.sort_by(|a, b| b.0.total_cmp(&a.0));
    let all: f64 = areas.iter().map(|a| a.1).sum();
    let mut over = 0.0;
    for (a, l) in areas {
        over += l;
        if over >= 0.01 * all {
            s.p99 = a;
            break;
        }
    }
    s
}

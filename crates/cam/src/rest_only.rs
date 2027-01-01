//! 30: „Nur Restmaterial“: ein kleiner Fräser räumt nur, was die Bearbeitungen davor stehen ließen.
//!
//! Die Bahn wird gerechnet wie immer und fährt dann durch das Material, das noch da ist. Strecken,
//! auf denen nichts mehr steht, fallen weg; dazwischen hebt der Fräser ab (oder bleibt unten, wenn
//! das schneller ist). Was übrig bleibt, schneidet genau wie vorher – nie mehr als ohne Häkchen –
//! und jedes neue Stück beginnt in der Luft, kurz vor dem Material.

use crate::linking::Rest;
use crate::load::{STEP, points};
use crate::stocksim::SimCutter;
use crate::toolpath::{Move, P3, Toolpath, dist};

/// Feines Raster für das stehen gebliebene Material, mm, und höchstens so viele Punkte.
pub const CELL: f64 = 0.15;
pub const MAX_CELLS: usize = 4_000_000;
/// Rest unter dieser Dicke am Boden zählt nicht, mm.
const FLOOR: f64 = 0.05;
/// So viel kleiner rechnet der Fräser seitlich, damit eine gerade gefräste Wand nicht als Rest gilt.
const SIDE: f64 = 0.08;
/// Höhe über dem Einstieg, ab der es mit Eintauchvorschub hinuntergeht, mm.
const ABOVE: f64 = 1.0;
/// Seitlicher Abstand, ab dem es in der Luft schneller gehen darf (wie `feeds::SIDE`), mm.
const BESIDE: f64 = 0.5;
/// Anfahren und Anhalten bei einem Abheben, s.
const LIFT_S: f64 = 0.4;

/// Womit gerechnet wird.
#[derive(Clone, Copy, Debug)]
pub struct Ways {
    /// Rückzugshöhe.
    pub safe: f64,
    pub plunge: f64,
    /// Vorschub in der Luft und Eilgang (X, Y, Z), mm/min.
    pub air: f64,
    pub rapids: [f64; 3],
}

/// Was von der Bahn blieb.
#[derive(Clone, Debug)]
pub struct Kept {
    pub toolpath: Toolpath,
    /// Weg im Vorschub vorher und nachher, mm.
    pub before: f64,
    pub after: f64,
}

struct Bit {
    mv: usize,
    from: P3,
    to: P3,
    hot: bool,
    /// Höchstes Material unter und dicht neben dem Fräser am Anfang; −∞: der Einstieg ist frei.
    over: f64,
    /// Vorschub, mit dem es hier wirklich geht, mm/min: neben einer geräumten Wand nicht schneller als beim Schnitt.
    pace: f64,
}

/// Läuft die Bahn durch `rest` (Material vor der Bearbeitung, wird mitgeschnitten) und lässt weg,
/// was nur Luft fräst. `margin`: Unschärfe des Rasters, aus dem `rest` stammt, mm.
pub fn only_rest(tp: &Toolpath, rest: &mut Rest, c: &SimCutter, margin: f64, w: Ways) -> Kept {
    let r = (c.radius - margin.max(SIDE)).max(0.05);
    // Einstieg im Eilgang nur, wo auch dicht daneben nichts steht.
    let wide = c.radius + 0.5 * rest.cell() + 0.05;
    // Stücke zwischen zwei Eilgängen, mit den Eilgängen davor.
    let mut pieces: Vec<(Vec<P3>, Vec<Bit>)> = Vec::new();
    let mut rapids: Vec<P3> = Vec::new();
    let mut at: Option<P3> = None;
    let mut open = false;
    for (mv, m) in tp.moves.iter().enumerate() {
        match *m {
            Move::Rapid(p) => {
                rapids.push(p);
                open = false;
                at = Some(p);
            }
            Move::Linear { to, feed, .. } | Move::Arc { to, feed, .. } => {
                let Some(mut a) = at else {
                    at = Some(to);
                    continue;
                };
                if !open {
                    pieces.push((std::mem::take(&mut rapids), Vec::new()));
                    open = true;
                }
                for b in points(a, m, STEP) {
                    let hot = !rest.material_free(a, b, r, -FLOOR);
                    let over = rest.highest([a[0], a[1]], [a[0], a[1]], wide);
                    let over = if over <= a[2] + FLOOR { f64::NEG_INFINITY } else { over };
                    let pace = if rest.material_free(a, b, c.radius + BESIDE + 0.5 * rest.cell(), -FLOOR) { w.air } else { feed };
                    if hot {
                        rest.cut(c, a, b);
                    }
                    if let Some(p) = pieces.last_mut() {
                        p.1.push(Bit { mv, from: a, to: b, hot, over, pace });
                    }
                    a = b;
                }
                at = Some(to);
            }
            // Bohrzyklen gibt es bei diesen Strategien nicht; käme einer, bliebe die Bahn, wie sie ist.
            Move::Drill { .. } => {
                let all = length(tp);
                return Kept { toolpath: tp.clone(), before: all, after: all };
            }
        }
    }
    let lead = (0.5 * c.radius).clamp(0.5, 3.0);
    let mut out = Toolpath::default();
    // Wo die neue Bahn steht, und welches Stück sie zuletzt bis zum Ende gefahren ist.
    let mut here: Option<P3> = None;
    let mut whole: Option<usize> = None;
    for (n, (before, bits)) in pieces.iter().enumerate() {
        for (i, j) in stretches(bits, lead, w) {
            let s = bits[i].from;
            if i == 0 && (n == 0 || whole == Some(n - 1)) {
                // Nichts dazwischen weggelassen: hinüber wie gerechnet.
                out.moves.extend(before.iter().map(|p| Move::Rapid(*p)));
            } else {
                let high = |z: f64| z.max(w.safe);
                match here {
                    Some(h) => {
                        if h[2] < w.safe - 1e-9 {
                            out.moves.push(Move::Rapid([h[0], h[1], w.safe]));
                        }
                        out.moves.push(Move::Rapid([s[0], s[1], high(h[2])]));
                    }
                    // Der erste Einstieg: von ganz oben, wie die gerechnete Bahn.
                    None => {
                        let top = tp.moves.iter().find_map(|m| if let Move::Rapid(p) = m { Some(p[2]) } else { None }).unwrap_or(w.safe);
                        out.moves.push(Move::Rapid([s[0], s[1], high(top)]));
                    }
                }
                if i == 0 {
                    out.moves.push(Move::Rapid(s));
                } else {
                    let z = s[2].max(bits[i].over) + ABOVE;
                    if z < w.safe {
                        out.moves.push(Move::Rapid([s[0], s[1], z]));
                    }
                    out.moves.push(Move::Linear { to: s, feed: w.plunge });
                }
            }
            emit(tp, &bits[i..j], &mut out);
            here = Some(bits[j - 1].to);
            whole = (j == bits.len()).then_some(n);
        }
    }
    if let (Some(h), Some(Move::Rapid(p))) = (here, tp.moves.last()) {
        out.moves.push(Move::Rapid([h[0], h[1], p[2].max(w.safe)]));
    }
    let (before, after) = (length(tp), length(&out));
    // Nichts gespart: die Bahn bleibt, wie sie gerechnet ist.
    if after >= 0.995 * before {
        return Kept { toolpath: tp.clone(), before, after: before };
    }
    Kept { toolpath: out, before, after }
}

/// Die Strecken eines Stücks, die bleiben: wo geschnitten wird, `lead` mm Anlauf und Auslauf dazu,
/// und kurze Lücken, über die der Fräser schneller unten hinwegfährt.
fn stretches(bits: &[Bit], lead: f64, w: Ways) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut k = 0;
    while k < bits.len() {
        if !bits[k].hot {
            k += 1;
            continue;
        }
        let (mut i, mut j) = (k, k);
        while j < bits.len() && bits[j].hot {
            j += 1;
        }
        k = j;
        let mut gone = 0.0;
        // Mindestens der Anlauf; weiter zurück, bis der Einstieg frei ist (höchstens das Sechsfache).
        while i > 0 && (gone < lead || bits[i].over > f64::NEG_INFINITY && gone < 6.0 * lead) {
            i -= 1;
            gone += dist(bits[i].from, bits[i].to);
        }
        gone = 0.0;
        while j < bits.len() && gone < lead {
            gone += dist(bits[j].from, bits[j].to);
            j += 1;
        }
        match out.last_mut() {
            Some(l) if i <= l.1 || stay(bits, l.1, i, w) => l.1 = l.1.max(j),
            _ => out.push((i, j)),
        }
    }
    out
}

/// Ob der Fräser zwischen `from` und `to` schneller unten bleibt als über die Rückzugshöhe fährt.
fn stay(bits: &[Bit], from: usize, to: usize, w: Ways) -> bool {
    let (a, b) = (bits[from].from, bits[to].from);
    let down: f64 = bits[from..to].iter().map(|x| dist(x.from, x.to) / x.pace.max(1.0)).sum();
    let up = ((w.safe - a[2]).max(0.0) + (w.safe - b[2]).max(0.0)) / w.rapids[2].max(1.0)
        + (b[0] - a[0]).abs().max((b[1] - a[1]).abs()) / w.rapids[0].min(w.rapids[1]).max(1.0)
        + ABOVE / w.plunge.max(1.0)
        + LIFT_S / 60.0;
    down <= up
}

/// Die Bewegungen zu `bits`; halbe Strecken und Bögen enden dort, wo das Stück endet.
fn emit(tp: &Toolpath, bits: &[Bit], out: &mut Toolpath) {
    for (k, b) in bits.iter().enumerate() {
        if bits.get(k + 1).is_some_and(|n| n.mv == b.mv) {
            continue;
        }
        out.moves.push(match tp.moves[b.mv] {
            Move::Arc { center, clockwise, feed, .. } => Move::Arc { to: b.to, center, clockwise, feed },
            Move::Linear { feed, .. } => Move::Linear { to: b.to, feed },
            ref m => m.clone(),
        });
    }
}

/// Weg im Vorschub, mm.
fn length(tp: &Toolpath) -> f64 {
    let mut at: Option<P3> = None;
    let mut l = 0.0;
    for m in &tp.moves {
        if let (Some(a), Move::Linear { .. } | Move::Arc { .. }) = (at, m) {
            let mut a = a;
            for b in points(a, m, 1.0) {
                l += dist(a, b);
                a = b;
            }
        }
        at = (Toolpath { moves: vec![m.clone()] }).last_point();
    }
    l
}

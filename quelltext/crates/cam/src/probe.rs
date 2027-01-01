//! 23: `WKS antasten` (Fusion „Probe WCS“): den Werkstück-Nullpunkt an der Maschine messen.
//!
//! Heraus kommt ein Mach4-Makro (Lua, `m1031.mcs`): Rechnen im G-Code („Macro B“) gibt es bei Mach4
//! nur mit Industrie-Lizenz, Makros gehen auch mit Hobby. Es fährt mit `G31` an, liest die
//! Berührstelle in Werkstück-Koordinaten (#5061–#5063) und verschiebt den Nullpunkt (#5221 ff.) um
//! „gemessen minus gewollt“ – das stimmt mit und ohne Werkzeuglänge.
//!
//! Nur als Vorlage für ein geprüftes Maschinenprofil. Ohne bestätigte Freigabe
//! keine Achsbewegung. Die Sperre muss im Profil auch Neustarts überstehen.

use crate::program::Setup;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeWhat {
    /// Z auf einer Tastplatte mit dem Fräser (oder mit dem Taster, Plattendicke 0).
    Plate,
    /// X und Y an einer Ecke des Rohteils.
    Corner,
    /// X und Y in der Mitte einer Bohrung.
    Hole,
}

impl ProbeWhat {
    pub const ALL: [ProbeWhat; 3] = [ProbeWhat::Plate, ProbeWhat::Corner, ProbeWhat::Hole];
    pub fn key(self) -> &'static str {
        match self {
            ProbeWhat::Plate => "plate",
            ProbeWhat::Corner => "corner",
            ProbeWhat::Hole => "hole",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            ProbeWhat::Plate => "Z – Oberseite (Tastplatte)",
            ProbeWhat::Corner => "X und Y – Ecke",
            ProbeWhat::Hole => "X und Y – Bohrungsmitte",
        }
    }
    pub fn from_key(k: &str) -> Option<ProbeWhat> {
        Self::ALL.into_iter().find(|w| w.key() == k)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProbeParams {
    pub what: ProbeWhat,
    /// Wo die gemessene Stelle im Setup liegt: Ecke bzw. Bohrungsmitte (X, Y), Oberseite (Z).
    pub at: [f64; 3],
    /// Ecke: das Teil liegt in +X / +Y von ihr (vorne links: beide).
    pub plus: [bool; 2],
    /// Ø der Tasterkugel (Ecke), mm.
    pub ball: f64,
    /// Dicke der Tastplatte, mm.
    pub plate: f64,
    /// Ecke: Startabstand zu beiden Seiten; Platte: höchster Suchweg nach unten; Bohrung:
    /// höchster Suchweg von der Startstelle zur Wand, mm.
    pub search: f64,
    pub feed: f64,
    pub slow: f64,
}

impl ProbeParams {
    /// Vorgaben aus dem Setup: Ecke vorne links bzw. Oberseite des Rohteils.
    pub fn new(what: ProbeWhat, su: &Setup) -> ProbeParams {
        ProbeParams { what, at: [su.stock.min[0], su.stock.min[1], su.stock.top()], plus: [true, true], ball: 4.0, plate: 10.0, search: 10.0, feed: 100.0, slow: 25.0 }
    }

    pub fn check(&self) -> Result<(), String> {
        let ok = |v: f64, lo: f64, hi: f64, what: &str| if v >= lo && v <= hi { Ok(()) } else { Err(format!("{what}: {lo} bis {hi}")) };
        if !self.at.iter().all(|v| v.is_finite() && v.abs() < 10_000.0) {
            return Err("Lage der Messstelle: Zahlen in mm".into());
        }
        ok(self.search, 2.0, 50.0, "Suchweg (mm)")?;
        ok(self.feed, 5.0, 300.0, "Vorschub Suchen (mm/min)")?;
        ok(self.slow, 1.0, 100.0, "Vorschub Messen (mm/min)")?;
        if self.slow > self.feed {
            return Err("Vorschub Messen darf nicht größer sein als Suchen".into());
        }
        match self.what {
            ProbeWhat::Plate => ok(self.plate, 0.0, 100.0, "Dicke der Tastplatte (mm)"),
            ProbeWhat::Corner => ok(self.ball, 0.1, 20.0, "Kugel-Ø (mm)"),
            ProbeWhat::Hole => Ok(()),
        }
    }
}

/// Eine Stelle auf einer Achse: Startstelle oder Messung, plus ein fester Weg.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Base {
    Start,
    Touch(usize),
    /// Mitte zweier Messungen.
    Mid(usize, usize),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Vorsichtig fahren (G31): berührt der Taster etwas, bricht das Makro ab.
    Go { axis: usize, base: Base, add: f64 },
    /// Messen: schnell antasten, 1 mm zurück, langsam antasten, wieder 1 mm zurück. Ergebnis
    /// `id`; Suchweg `dist` mit Vorzeichen.
    Touch { axis: usize, dist: f64, id: usize },
    /// Nullpunkt dieser Achse so setzen, dass `base` den Wert `want` hat.
    Set { axis: usize, base: Base, want: f64 },
}

/// Der Ablauf.
pub fn steps(p: &ProbeParams) -> Result<Vec<Step>, String> {
    p.check()?;
    let r = p.ball / 2.0;
    let mut v = Vec::new();
    match p.what {
        ProbeWhat::Plate => {
            v.push(Step::Touch { axis: 2, dist: -p.search, id: 0 });
            v.push(Step::Go { axis: 2, base: Base::Touch(0), add: 10.0 });
            v.push(Step::Set { axis: 2, base: Base::Touch(0), want: p.at[2] + p.plate });
        }
        ProbeWhat::Corner => {
            // Start: außen vor der Ecke, neben beiden Seiten. Je Achse erst an der Seite entlang
            // hinter die Ecke, antasten, zurück zum Start.
            for axis in 0..2 {
                let other = 1 - axis;
                let dir = |a: usize| if p.plus[a] { 1.0 } else { -1.0 };
                v.push(Step::Go { axis: other, base: Base::Start, add: dir(other) * (p.search + r + 5.0) });
                v.push(Step::Touch { axis, dist: dir(axis) * (p.search + 5.0), id: axis });
                v.push(Step::Go { axis, base: Base::Start, add: 0.0 });
                v.push(Step::Go { axis: other, base: Base::Start, add: 0.0 });
            }
            for axis in 0..2 {
                let want = if p.plus[axis] { p.at[axis] - r } else { p.at[axis] + r };
                v.push(Step::Set { axis, base: Base::Touch(axis), want });
            }
        }
        ProbeWhat::Hole => {
            // Erst X, dann Y durch die X-Mitte, dann X noch einmal durch die Y-Mitte.
            let mut id = 0;
            for axis in [0, 1, 0] {
                for d in [-1.0, 1.0] {
                    v.push(Step::Touch { axis, dist: d * p.search, id });
                    if d < 0.0 {
                        v.push(Step::Go { axis, base: Base::Start, add: 0.0 });
                    }
                    id += 1;
                }
                v.push(Step::Go { axis, base: Base::Mid(id - 2, id - 1), add: 0.0 });
            }
            v.push(Step::Set { axis: 0, base: Base::Mid(4, 5), want: p.at[0] });
            v.push(Step::Set { axis: 1, base: Base::Mid(2, 3), want: p.at[1] });
        }
    }
    Ok(v)
}

pub const MACRO: u32 = 1031;

fn n(v: f64) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

/// Was vor dem Start zu tun ist (für Dialog und Kopf des Makros).
pub fn before(p: &ProbeParams) -> Vec<String> {
    let mut v = match p.what {
        ProbeWhat::Plate => vec![
            format!("Tastplatte ({} mm) auf die Oberseite legen, Klemme an den Fräser. Mit einem Taster statt Fräser: Plattendicke 0.", n(p.plate)),
            format!("Werkzeugspitze von Hand 2 bis {} mm über die Platte fahren.", n((p.search - 1.0).max(2.0))),
            "Z gilt nur für das Werkzeug, das jetzt in der Spindel steckt – nach jedem Werkzeugwechsel neu messen (oder Werkzeuglängen benutzen).".to_string(),
        ],
        ProbeWhat::Corner => vec![
            format!(
                "Tasterkugel von Hand {} neben die Ecke fahren: etwa {} mm Abstand zu beiden Seiten, die Kugel 3 bis 5 mm tiefer als die Oberkante.",
                match p.plus {
                    [true, true] => "vorne links",
                    [false, true] => "vorne rechts",
                    [true, false] => "hinten links",
                    [false, false] => "hinten rechts",
                },
                n(p.search)
            ),
            format!("Neben beiden Seiten müssen {} mm frei sein (Backen, Spanneisen).", n(p.search + p.ball + 5.0)),
        ],
        ProbeWhat::Hole => vec![format!("Tasterkugel von Hand ungefähr in die Mitte der Bohrung fahren, 3 bis 5 mm tief. Bis zur Wand höchstens {} mm.", n(p.search - 0.5))],
    };
    v.insert(0, "Gesperrte Vorlage. Vor dem Einrichten Maschine gegen Anlauf sichern. Keine Handgriffe während des Makros.".into());
    v.push("Messfahrt nur mit geprüftem Maschinenprofil, bestätigtem Spindelstillstand und geprüftem Taster. Bei Abbruch Nullpunkt und Betriebsarten prüfen.".into());
    v
}

/// Das Mach4-Makro.
pub fn mach4_macro(p: &ProbeParams, wcs: u32) -> Result<String, String> {
    if !(54..=59).contains(&wcs) {
        return Err(format!("Nullpunkt G{wcs} gibt es nicht (G54 bis G59)"));
    }
    let st = steps(p)?;
    let var0 = 5221 + 20 * (wcs - 54);
    let ax = ["X", "Y", "Z"];
    let base = |axis: usize, b: Base| match b {
        Base::Start => format!("start[{}]", axis + 1),
        Base::Touch(i) => format!("t[{}]", i + 1),
        Base::Mid(i, j) => format!("(t[{}] + t[{}]) / 2", i + 1, j + 1),
    };
    let ascii = |s: &str| {
        let c = crate::post::comment(s);
        c[1..c.len() - 1].to_string()
    };
    let mut o = String::new();
    let mut l = |s: String| {
        o.push_str(&s);
        o.push_str("\r\n");
    };
    l(format!("-- SOLID JAK: WKS ANTASTEN G{wcs} - {}", ascii(p.what.label())));
    for (i, s) in before(p).iter().enumerate() {
        l(format!("-- {}. {}", i + 1, ascii(s)));
    }
    for s in include_str!("probe_head.lua").replace("@MACRO@", &MACRO.to_string()).replace("@FEED@", &n(p.feed)).replace("@SLOW@", &n(p.slow)).replace("@WCS@", &wcs.to_string()).lines() {
        l(s.to_string());
    }
    let mut sets = Vec::new();
    for s in &st {
        match s {
            Step::Go { axis, base: b, add } => l(format!("    go(\"{}\", {}, {} + ({}))", ax[*axis], axis + 1, base(*axis, *b), n(*add))),
            Step::Touch { axis, dist, id } => l(format!("    t[{}] = touch(\"{}\", {}, {})", id + 1, ax[*axis], axis + 1, n(*dist))),
            Step::Set { axis, base: b, want } => sets.push((*axis, base(*axis, *b), *want)),
        }
    }
    l("    -- ALLES GEMESSEN: JETZT ERST DEN NULLPUNKT SETZEN".into());
    // Erst alle Werte lesen und prüfen, dann schreiben.
    for (axis, b, want) in &sets {
        l(format!("    local new{} = snapshot({}) + {b} - ({})", ax[*axis], var0 + *axis as u32, n(*want)));
    }
    l("    check_guard()".into());
    l("    dirty = true".into());
    for (axis, ..) in &sets {
        l(format!("    set({}, new{})", var0 + *axis as u32, ax[*axis]));
    }
    for (axis, ..) in &sets {
        l(format!("    verify({}, new{})", var0 + *axis as u32, ax[*axis]));
    }
    for s in include_str!("probe_tail.lua").replace("@MACRO@", &MACRO.to_string()).replace("@WCS@", &wcs.to_string()).lines() {
        l(s.to_string());
    }
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fährt den Ablauf an einem gedachten Teil ab: `hit(Achse, von, Weg)` gibt die Berührstelle.
    /// Rückgabe: Verschiebung des Nullpunkts je Achse. Kein `Go` darf etwas berühren.
    fn run(p: &ProbeParams, start: [f64; 3], solid: &dyn Fn([f64; 3]) -> bool) -> Result<[f64; 3], String> {
        let mut at = start;
        let mut t = [0.0f64; 8];
        let mut off = [0.0; 3];
        let walk = |at: &mut [f64; 3], axis: usize, to: f64| -> bool {
            let d = to - at[axis];
            let k = ((d.abs() / 0.001).ceil() as usize).max(1);
            let from = at[axis];
            for i in 1..=k {
                at[axis] = from + d * i as f64 / k as f64;
                if solid(*at) {
                    return true;
                }
            }
            false
        };
        for s in steps(p)? {
            let val = |b: Base, axis: usize, t: &[f64; 8]| match b {
                Base::Start => start[axis],
                Base::Touch(i) => t[i],
                Base::Mid(i, j) => (t[i] + t[j]) / 2.0,
            };
            match s {
                Step::Go { axis, base, add } => {
                    let to = val(base, axis, &t) + add;
                    if walk(&mut at, axis, to) {
                        return Err(format!("angestoßen auf Achse {axis} bei {at:?}"));
                    }
                }
                Step::Touch { axis, dist, id } => {
                    let to = at[axis] + dist;
                    if !walk(&mut at, axis, to) {
                        return Err("nichts berührt".into());
                    }
                    t[id] = at[axis];
                    at[axis] -= dist.signum();
                }
                Step::Set { axis, base, want } => off[axis] = val(base, axis, &t) - want,
            }
        }
        Ok(off)
    }

    fn setup() -> Setup {
        Setup::new("S", [60.0, 40.0, 20.0])
    }

    /// Der eingestellte Nullpunkt ist um (1,3 / −0,8 / 0,45) falsch: genau das kommt heraus.
    const WRONG: [f64; 3] = [1.3, -0.8, 0.45];

    #[test]
    fn every_corner_gives_the_true_zero() {
        let su = setup();
        for plus in [[true, true], [false, true], [true, false], [false, false]] {
            let mut p = ProbeParams::new(ProbeWhat::Corner, &su);
            p.plus = plus;
            p.at = [if plus[0] { su.stock.min[0] } else { su.stock.max[0] }, if plus[1] { su.stock.min[1] } else { su.stock.max[1] }, 0.0];
            let r = p.ball / 2.0;
            // Kugel am Quader (auf Tasterhöhe): Abstand zum Rechteck unter r.
            let solid = |q: [f64; 3]| {
                let d = |k: usize| (su.stock.min[k] + WRONG[k] - q[k]).max(q[k] - su.stock.max[k] - WRONG[k]).max(0.0);
                d(0).hypot(d(1)) < r
            };
            let s = |k: usize| if plus[k] { -1.0 } else { 1.0 };
            for gap in [6.0, 10.0, 13.0] {
                let start = [p.at[0] + WRONG[0] + s(0) * (gap + r), p.at[1] + WRONG[1] + s(1) * (gap + r), -4.0];
                let off = run(&p, start, &solid).unwrap();
                assert!((off[0] - WRONG[0]).abs() < 0.003 && (off[1] - WRONG[1]).abs() < 0.003, "{plus:?} {gap}: {off:?}");
            }
        }
    }

    #[test]
    fn hole_and_plate_give_the_true_zero() {
        let su = setup();
        let mut p = ProbeParams::new(ProbeWhat::Hole, &su);
        p.at = [30.0, 20.0, 0.0];
        // Bohrung Ø16, Kugel Ø4: die Mitte des Tasters bleibt in Ø12; Start 1,5/−1 neben der Mitte.
        let solid = |q: [f64; 3]| (q[0] - 30.0 - WRONG[0]).hypot(q[1] - 20.0 - WRONG[1]) >= 6.0;
        let off = run(&p, [30.0 + WRONG[0] + 1.5, 20.0 + WRONG[1] - 1.0, -4.0], &solid).unwrap();
        assert!((off[0] - WRONG[0]).abs() < 0.003 && (off[1] - WRONG[1]).abs() < 0.003, "{off:?}");
        let p = ProbeParams::new(ProbeWhat::Plate, &su);
        let top = su.stock.top() + WRONG[2] + p.plate;
        let off = run(&p, [5.0, 5.0, top + 6.0], &|q| q[2] <= top).unwrap();
        assert!((off[2] - WRONG[2]).abs() < 0.003, "{off:?}");
        // Zu weit weg: Abbruch, kein falscher Nullpunkt.
        assert!(run(&p, [5.0, 5.0, top + 15.0], &|q| q[2] <= top).is_err());
    }

    #[test]
    fn the_macro_writes_the_offset_last_and_only_ascii() {
        let su = setup();
        for what in ProbeWhat::ALL {
            let m = mach4_macro(&ProbeParams::new(what, &su), 55).unwrap();
            assert!(m.is_ascii() && m.contains("function m1031(") && !m.contains('@'), "{m}");
            let first_set = m.find("    set(52").unwrap();
            assert!(m.rfind("touch(\"").unwrap() < first_set && m.rfind("    go(\"").unwrap() < first_set, "Nullpunkt zu früh: {m}");
            // Wartezeiten immer mit Punkt: ohne liest Mach4 Millisekunden.
            assert!(m.split("G4 P").skip(1).all(|r| r.split('"').next().unwrap().contains('.')), "{m}");
            assert!(m.find("run(\"M5\")").unwrap() < m.find("    run(\"G21").unwrap());
            assert!(!m.contains("mcInEditor") && !m.contains("wait_for") && !m.contains("FINGER"));
            assert!(m.contains("guard.ready(inst) ~= true") && m.contains("guard.begin(inst, 55)"));
            assert!(m.rfind("= snapshot(").unwrap() < first_set);
            assert!(m.contains("pcall(verify, nr, old[nr])"));
            assert!(m.rfind("    set(52").unwrap() < m.find("    verify(52").unwrap());
            assert!(m.rfind("    verify(52").unwrap() < m.find("guard.finish(inst, 55)").unwrap());
            // G55: #5241 ff.
            assert!(m.contains(if what == ProbeWhat::Plate { "set(5243, newZ)" } else { "set(5241, newX)" }), "{m}");
        }
        assert!(mach4_macro(&ProbeParams::new(ProbeWhat::Plate, &su), 60).is_err());
        let mut p = ProbeParams::new(ProbeWhat::Plate, &su);
        p.search = 500.0;
        assert!(mach4_macro(&p, 54).is_err());
    }
}

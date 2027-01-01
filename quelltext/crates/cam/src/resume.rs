//! 27: Weitermachen nach einem Fräserbruch: der Rest eines Programms ab einer Zeile, die Mach4
//! gezeigt hat, oder ab einer Stelle in der Simulation.
//!
//! In Mach4 mitten im G-Code zu starten ist gefährlich: Werkzeug, Drehzahl, Nullpunkt und
//! Längenkorrektur stehen weiter oben, und der erste Eilgang führt quer durchs Teil. Hier
//! entsteht ein vollständiges neues Programm: Kopf und Werkzeugaufruf wie immer, dann im
//! Eilgang über die Stelle, im Eintauchvorschub hinunter und ab dort die alte Bahn. Senkrecht
//! über der Stelle ist frei, denn dort stand das Werkzeug schon einmal.

use crate::post::mach4::{Mach4Options, Origin, post_setups_traced, sim_origins};
use crate::program::{Computed, NcProgram, Section};
use crate::toolpath::{Move, P3, Toolpath, arc_length, dist};

/// Where to go on, as entered.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Resume {
    /// The line in the file, from 1 (the `N` number, what Mach4 shows).
    pub line: usize,
    /// Which file (one per tool: several), from 0.
    #[cfg_attr(feature = "serde", serde(default))]
    pub file: usize,
    /// The line counts in the simulation's G-code (always one file, only the active setup).
    #[cfg_attr(feature = "serde", serde(default))]
    pub simulated: bool,
    /// Start at least this far before the line, mm along the path.
    #[cfg_attr(feature = "serde", serde(default))]
    pub back: f64,
}

/// The place found for a [`Resume`].
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    /// Which of the posted setups, which of its sections, and with which move it goes on.
    pub part: usize,
    pub section: usize,
    pub mv: usize,
    /// The first line that is milled again, from 1.
    pub line: usize,
    /// Where the tool goes down.
    pub at: P3,
}

/// Position before move `k`, if known.
fn before(path: &Toolpath, k: usize) -> Option<P3> {
    path.moves[..k].iter().rev().map(end).next()
}

fn end(m: &Move) -> P3 {
    match *m {
        Move::Rapid(p) => p,
        Move::Linear { to, .. } | Move::Arc { to, .. } => to,
        Move::Drill { x, y, retract, .. } => [x, y, retract],
    }
}

fn length(path: &Toolpath, k: usize) -> f64 {
    let Some(from) = before(path, k) else { return 0.0 };
    match path.moves[k] {
        Move::Rapid(p) => dist(from, p),
        Move::Linear { to, .. } => dist(from, to),
        Move::Arc { to, center, clockwise, .. } => arc_length(from, to, center, clockwise),
        Move::Drill { top, bottom, .. } => top - bottom,
    }
}

/// Der Punkt, an dem die Bahn vor Bewegung `mv` wieder aufgenommen wird: mindestens `back` mm
/// davor, am Anfang einer Bewegung. Eine Eilgang-Verbindung davor wird an ihrer höchsten Stelle
/// aufgenommen, eine Bohrung immer ganz neu.
fn start_of(path: &Toolpath, mv: usize, back: f64) -> usize {
    let rapid = |k: usize| matches!(path.moves[k], Move::Rapid(_));
    let drill = |k: usize| matches!(path.moves[k], Move::Drill { .. });
    let mut k = mv;
    // Auf einem Eilgang: erst zur nächsten schneidenden Bewegung.
    while k + 1 < path.moves.len() && rapid(k) {
        k += 1;
    }
    let mut gone = 0.0;
    while k > 0 && !drill(k) && !rapid(k - 1) && !drill(k - 1) && gone < back {
        k -= 1;
        gone += length(path, k);
    }
    if k > 0 && !drill(k) && rapid(k - 1) {
        let first = (0..k).rev().take_while(|&i| rapid(i)).last().unwrap_or(k - 1);
        // Die letzte höchste Stelle der Verbindung.
        let z = |i: usize| end(&path.moves[i])[2];
        k = (first..k).fold(first, |best, i| if z(i) >= z(best) - 1e-9 { i } else { best });
    }
    k
}

/// Finds the place for `r` in the files that `parts` (setups in order) are posted as.
pub fn locate(parts: &[(&NcProgram, &Computed)], opts: &Mach4Options, r: &Resume) -> Result<Place, String> {
    let origins: Vec<Origin> = if r.simulated {
        let [(p, c)] = parts else { return Err("Aus der Simulation geht es nur mit einem Setup weiter.".into()) };
        sim_origins(p, c, opts)
    } else {
        let mut files = post_setups_traced(parts, opts);
        if r.file >= files.len() {
            return Err(format!("Datei {} gibt es nicht.", r.file + 1));
        }
        let (file, origins) = files.swap_remove(r.file);
        let lines = file.content.lines().count();
        if r.line == 0 || r.line > lines {
            return Err(format!("Zeile {} gibt es nicht. Das Programm hat {lines} Zeilen.", r.line));
        }
        origins
    };
    if !(0.0..=1000.0).contains(&r.back) {
        return Err("Sicherheitsabstand: 0 bis 1000 mm".into());
    }
    let line = r.line.saturating_sub(1);
    // Die Bewegung, die Mach4 bei dieser Zeile fährt; im Kopf eines Abschnitts die erste danach.
    let last = origins.iter().rposition(|o| o.line <= line);
    let next = origins.iter().position(|o| o.line >= line);
    let found = match (last, next) {
        // Zwischen zwei Abschnitten (Werkzeugwechsel, Titel): der neue Abschnitt.
        (Some(a), Some(b)) if (origins[a].part, origins[a].section) != (origins[b].part, origins[b].section) => b,
        (Some(a), _) => a,
        (None, Some(b)) => b,
        (None, None) => return Err("Im Programm ist keine Bewegung.".into()),
    };
    let o = origins[found];
    if next.is_none() && line > o.line + 1 {
        return Err("Diese Zeile steht hinter der letzten Bewegung: das Programm war schon fertig.".into());
    }
    let (_, c) = parts.get(o.part).ok_or("Setup fehlt.")?;
    let sec = c.sections.get(o.section).ok_or("Bearbeitung fehlt.")?;
    let k = start_of(&sec.toolpath, o.mv, r.back);
    // Am Anfang beginnt die Bearbeitung einfach noch einmal.
    let k = if sec.toolpath.moves[..k].iter().all(|m| matches!(m, Move::Rapid(_))) { 0 } else { k };
    let at = match sec.toolpath.moves.get(k) {
        Some(Move::Linear { .. } | Move::Arc { .. }) => before(&sec.toolpath, k).unwrap_or_default(),
        Some(m) => end(m),
        None => return Err("Bewegung fehlt.".into()),
    };
    let first = origins.iter().filter(|q| (q.part, q.section) == (o.part, o.section) && q.mv >= k).map(|q| q.line).min().unwrap_or(o.line);
    Ok(Place { part: o.part, section: o.section, mv: k, line: first + 1, at })
}

/// What was milled before `at`, for the stock the rest starts with.
pub fn done(c: &Computed, at: &Place) -> Computed {
    let mut sections: Vec<Section> = c.sections.iter().take(at.section).cloned().collect();
    if at.mv > 0
        && let Some(s) = c.sections.get(at.section)
    {
        let mut s = s.clone();
        s.toolpath.moves.truncate(at.mv);
        sections.push(s);
    }
    Computed { sections, sunk: c.sunk, faced: c.faced, ..Computed::default() }
}

/// The rest of `c` from `at` on: its section goes on from there, the ones before are left out.
pub fn rest(p: &NcProgram, c: &Computed, at: &Place) -> Result<Computed, String> {
    let setup = &p.setup;
    let mut sections: Vec<Section> = c.sections.iter().skip(at.section).cloned().collect();
    let s = sections.first_mut().ok_or("Bearbeitung fehlt.")?;
    if at.mv > 0 {
        let old = std::mem::take(&mut s.toolpath);
        // So langsam, wie die Bearbeitung an ihrer langsamsten Stelle fährt (Eintauchen).
        let slow = old.slowest_feed();
        let go_on = &old.moves[at.mv..];
        let (x, y, z) = (at.at[0], at.at[1], at.at[2]);
        let top = setup.clearance.max(z);
        s.toolpath.rapid([x, y, top]);
        if !matches!(go_on.first(), Some(Move::Drill { .. })) {
            let near = setup.retract.min(top);
            if z < near - 1e-9 {
                s.toolpath.rapid([x, y, near]);
                s.toolpath.line([x, y, z], slow);
            } else if z < top - 1e-9 {
                s.toolpath.rapid([x, y, z]);
            }
        }
        // Der Eilgang an den Startpunkt ist damit schon gefahren.
        let skip = usize::from(matches!(go_on.first(), Some(Move::Rapid(_))));
        s.toolpath.moves.extend_from_slice(&go_on[skip..]);
        s.min_z = s.toolpath.min_z().unwrap_or(s.min_z);
        s.name = format!("{} (weiter)", s.name);
        // Halte und Hinweise davor sind schon gewesen.
        s.before.clear();
    }
    if !sections.iter().any(Section::cuts) {
        return Err("Ab dieser Stelle gibt es nichts mehr zu fräsen.".into());
    }
    // Wo vorher plangefräst wurde, liegt die Oberkante jetzt tiefer.
    let rough = setup.stock.top();
    let faced = c.sections.iter().take(at.section).filter(|s| s.kind == "Planen" && s.cuts()).map(|s| s.min_z).fold(c.faced.unwrap_or(rough), f64::min);
    Ok(Computed { sections, blockers: c.blockers.clone(), warnings: c.warnings.clone(), after: c.after.clone(), sunk: c.sunk, faced: (faced < rough - 1e-9).then_some(faced) })
}

/// The program for the rest: named so that it never replaces the original file.
pub fn program(p: &NcProgram, c: &Computed, at: &Place) -> NcProgram {
    let name = c.sections.get(at.section).map(|s| s.name.as_str()).unwrap_or_default();
    NcProgram {
        name: format!("{} weiter ab N{}", p.name, at.line),
        comment: format!("WEITER NACH FRAESERBRUCH AB ALTER ZEILE N{} ({name})", at.line),
        ..p.clone()
    }
}

/// What to do at the machine first (for the checklist).
pub fn advice(p: &NcProgram, rest: &Computed, at: &Place) -> crate::checklist::Point {
    let mm = crate::checklist::mm;
    let mut lines = vec!["Alle Bruchstücke sind aus dem Teil heraus, auch aus Nuten und Bohrungen".to_string()];
    if let Some(s) = rest.sections.iter().find(|s| s.cuts()) {
        lines.push(format!("Neues Werkzeug T{} {} ist eingespannt", s.tool.number, s.tool.description));
        let rough = p.setup.stock.top();
        lines.push(match rest.faced {
            Some(z) => format!("Z ist mit diesem Werkzeug neu angetastet: auf der Planfläche, dort Z {} eingeben", mm(z)),
            None if s.kind == "Planen" => format!("Z ist mit diesem Werkzeug neu angetastet: auf der noch nicht gefrästen Oberkante, dort Z {} eingeben", mm(rough)),
            None => format!("Z ist mit diesem Werkzeug neu angetastet: auf der Oberkante vom Rohteil, dort Z {} eingeben", mm(rough)),
        });
        lines.push(format!("Es geht bei „{}“ weiter: X {} Y {} Z {}. Bis dorthin ist wirklich alles gefräst", s.name, mm(at.at[0]), mm(at.at[1]), mm(at.at[2])));
    }
    lines.push("Das Teil wurde nicht bewegt, X und Y vom Nullpunkt sind unverändert".into());
    lines.push("War die Fräse blockiert oder hat Schritte verloren: erst Referenzfahrt und X/Y prüfen".into());
    crate::checklist::Point { title: "Nach dem Fräserbruch", lines, attention: true }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Machine, Setup, ToolLibrary};

    fn path(moves: Vec<Move>) -> Toolpath {
        Toolpath { moves }
    }

    fn line(x: f64, y: f64, z: f64) -> Move {
        Move::Linear { to: [x, y, z], feed: 300.0 }
    }

    /// Ein Programm mit zwei Werkzeugen: Planen (T5), dann eine Nut in zwei Bahnen (T3).
    fn example() -> (NcProgram, Computed) {
        let lib = ToolLibrary::standard(4150.0);
        let sec = |name: &str, kind, t: usize, moves| {
            let toolpath = path(moves);
            Section { name: name.into(), kind, tool: lib.tools[t].clone(), spindle_rpm: 2000.0, coolant: crate::Coolant::Off, min_z: toolpath.min_z().unwrap(), toolpath, before: Vec::new(), pattern: None, allow_cut: 0.0, share: Default::default(), paced: None }
        };
        let plunge = |x: f64, y: f64, z: f64| Move::Linear { to: [x, y, z], feed: 80.0 };
        let c = Computed {
            sections: vec![
                sec("Planen1", "Planen", 4, vec![Move::Rapid([-20.0, 10.0, 15.0]), Move::Rapid([-20.0, 10.0, 5.0]), plunge(-20.0, 10.0, -0.5), line(80.0, 10.0, -0.5), Move::Rapid([80.0, 10.0, 15.0])]),
                sec(
                    "Nut1",
                    "Nut",
                    2,
                    vec![
                        Move::Rapid([10.0, 10.0, 15.0]),
                        Move::Rapid([10.0, 10.0, 5.0]),
                        plunge(10.0, 10.0, -1.5),
                        line(14.0, 10.0, -1.5),
                        line(18.0, 10.0, -1.5),
                        line(50.0, 10.0, -1.5),
                        Move::Rapid([50.0, 10.0, 5.0]),
                        Move::Rapid([10.0, 10.0, 5.0]),
                        plunge(10.0, 10.0, -2.5),
                        line(50.0, 10.0, -2.5),
                        Move::Rapid([50.0, 10.0, 15.0]),
                    ],
                ),
            ],
            ..Computed::default()
        };
        let p = NcProgram { number: 1001, name: "P".into(), comment: String::new(), machine: Machine::jak_mill(), setup: Setup::new("S", [60.0, 20.0, 10.0]), operations: Vec::new() };
        (p, c)
    }

    fn number_of(text: &str, code: &str) -> usize {
        text.lines().position(|l| l.contains(code)).unwrap_or_else(|| panic!("{code} in\n{text}")) + 1
    }

    #[test]
    fn a_broken_mill_goes_on_a_little_before_the_line() {
        let (p, c) = example();
        let opts = Mach4Options::default();
        let text = crate::post::mach4::post(&p, &c, &opts).remove(0).content;
        // Mach4 zeigte die lange Bahn nach X50 in der ersten Tiefe.
        let line = number_of(&text, "X50.");
        let at = locate(&[(&p, &c)], &opts, &Resume { line, file: 0, simulated: false, back: 5.0 }).unwrap();
        // 5 mm zurück: 4 mm (von 14 nach 18) reichen nicht, also noch die Bahn von 10 nach 14.
        assert_eq!((at.section, at.mv, at.at), (1, 3, [10.0, 10.0, -1.5]));
        let r = rest(&p, &c, &at).unwrap();
        assert_eq!(r.sections.len(), 1);
        assert_eq!(r.faced, Some(-0.5));
        assert_eq!(
            r.sections[0].toolpath.moves[..4],
            [Move::Rapid([10.0, 10.0, 15.0]), Move::Rapid([10.0, 10.0, 5.0]), Move::Linear { to: [10.0, 10.0, -1.5], feed: 80.0 }, line_300(14.0)]
        );
        assert_eq!(r.sections[0].min_z, -2.5);
        // Ganzes Programm: Werkzeug, Drehzahl, Nullpunkt und Längenkorrektur stehen wieder da.
        let text = crate::post::mach4::post(&program(&p, &c, &at), &r, &opts).remove(0);
        for code in ["T3 M6", "S2000 M3", "G54", "G0 X10. Y10.", "G43 Z15. H3", "WEITER NACH FRAESERBRUCH", "M30"] {
            assert!(text.content.contains(code), "{code}\n{}", text.content);
        }
        assert!(!text.content.contains("PLANEN1") && text.name.contains("weiter") || text.name.contains("WEITER"), "{}", text.name);
        // Was vorher gefräst war, endet genau dort.
        let d = done(&c, &at);
        assert_eq!((d.sections.len(), d.sections[1].toolpath.last_point()), (2, Some([10.0, 10.0, -1.5])));
        // Der Prüfer vergleicht G-Code und Bahn wie bei jedem Programm.
        let mut stock = crate::stocksim::ZMap::new(&p.setup.stock, 0.25, 1_000_000, None);
        let mut problems = Vec::new();
        let (run, marks) = crate::ncread::of_program(&p, &d, &opts).unwrap();
        let tl = crate::stocksim::Timeline::from_nc(&p.machine, &d.sections, &run, &marks, 0.25, 1_000_000).unwrap();
        let cutters: Vec<_> = tl.sections.iter().map(crate::stocksim::SimCutter::of_part).collect();
        stock.run(&tl, &cutters, 0, tl.steps.len(), &mut problems);
        crate::preflight::check(&program(&p, &c, &at), &r, &opts, stock).unwrap();
    }

    fn line_300(x: f64) -> Move {
        line(x, 10.0, -1.5)
    }

    #[test]
    fn rapids_headers_and_ends_are_understood() {
        let (p, c) = example();
        let opts = Mach4Options::default();
        let text = crate::post::mach4::post(&p, &c, &opts).remove(0).content;
        let find = |line, back| locate(&[(&p, &c)], &opts, &Resume { line, file: 0, simulated: false, back });
        // Auf dem Werkzeugwechsel: das neue Werkzeug ganz von vorne.
        let at = find(number_of(&text, "T3 M6"), 5.0).unwrap();
        assert_eq!((at.section, at.mv), (1, 0));
        // Ganz am Anfang: alles noch einmal.
        assert_eq!(find(1, 5.0).map(|a| (a.section, a.mv)).unwrap(), (0, 0));
        // Zweite Tiefe: der Eilgang dorthin wird oben aufgenommen, nicht in der ersten Tiefe.
        let at = find(number_of(&text, "Z-2.5"), 5.0).unwrap();
        assert_eq!((at.section, at.mv, at.at), (1, 7, [10.0, 10.0, 5.0]));
        let r = rest(&p, &c, &at).unwrap();
        assert_eq!(r.sections[0].toolpath.moves[..3], [Move::Rapid([10.0, 10.0, 15.0]), Move::Rapid([10.0, 10.0, 5.0]), Move::Linear { to: [10.0, 10.0, -2.5], feed: 80.0 }]);
        // Hinter dem Ende und Zeilen, die es nicht gibt.
        assert!(find(number_of(&text, "M30"), 5.0).is_err());
        assert!(find(100_000, 5.0).is_err() && find(0, 5.0).is_err());
    }

    #[test]
    fn a_broken_drill_starts_the_hole_again() {
        let (p, mut c) = example();
        let hole = |x: f64| Move::Drill { x, y: 5.0, retract: 5.0, top: 0.0, bottom: -8.0, peck: 2.0, chip_back: 0.1, cycle: crate::toolpath::DrillCycle::Deep, feed: 100.0 };
        c.sections[1].toolpath = path(vec![Move::Rapid([10.0, 5.0, 15.0]), hole(10.0), hole(30.0), hole(50.0), Move::Rapid([50.0, 5.0, 15.0])]);
        for canned_cycles in [false, true] {
            let opts = Mach4Options { canned_cycles, ..Default::default() };
            let text = crate::post::mach4::post(&p, &c, &opts).remove(0).content;
            // Im zweiten Loch (die letzte Zeile, bevor es zum dritten geht).
            let line = number_of(&text, "X50.") - usize::from(!canned_cycles) * 2;
            let line = if canned_cycles { number_of(&text, "X30.") } else { line };
            let at = locate(&[(&p, &c)], &opts, &Resume { line, file: 0, simulated: true, back: 5.0 }).unwrap();
            assert_eq!((at.section, at.mv), (1, 2), "{canned_cycles}\n{text}");
            let r = rest(&p, &c, &at).unwrap();
            assert_eq!(r.sections[0].toolpath.moves[..2], [Move::Rapid([30.0, 5.0, 15.0]), hole(30.0)]);
        }
    }

    /// Eine Datei je Werkzeug: die Zeile gilt in der gewählten Datei.
    #[test]
    fn separate_files_are_counted_on_their_own() {
        let (mut p, c) = example();
        p.machine.tool_change = crate::ToolChangeMode::SeparateFiles;
        let opts = Mach4Options::default();
        let files = crate::post::mach4::post(&p, &c, &opts);
        assert_eq!(files.len(), 2);
        let line = number_of(&files[1].content, "X50.");
        let at = locate(&[(&p, &c)], &opts, &Resume { line, file: 1, simulated: false, back: 0.0 }).unwrap();
        assert_eq!((at.section, at.mv, at.at), (1, 5, [18.0, 10.0, -1.5]));
        assert!(locate(&[(&p, &c)], &opts, &Resume { line, file: 2, simulated: false, back: 0.0 }).is_err());
    }
}

//! Export checks use the rounded Mach4 moves, including rapid and home moves.
//! A machine model is an estimate, never a live measurement of the work offset.
use crate::kinematics::{MachineModel, table_shift, work_home_gauge};
use crate::post::mach4::Mach4Options;
use crate::program::Computed;
use crate::stocksim::{SimCutter, Timeline, ZMap};
use crate::{ManualKind, NcProgram, ToolChangeMode};

/// 25: so tief unter das Rohteil darf es ohne eingetragenes Spannmittel gehen (mm).
pub const THROUGH_ROOM: f64 = 5.0;

/// Whether [`check`] stopped at a rapid move through material (then
/// [`crate::NcProgram::compute_guarded`] may find a way round it).
pub fn rapid_hit(e: &str) -> bool {
    e.contains(crate::stocksim::RAPID_HIT)
}

/// Consume a fresh stock map once per setup. Separate tool files share the remaining material.
pub fn check(p: &NcProgram, c: &Computed, opts: &Mach4Options, mut stock: ZMap) -> Result<(), String> {
    let su = &p.setup;
    let m = &p.machine;
    if !c.blockers.is_empty() {
        return Err(c.blockers.join("\n"));
    }
    if c.sections.len() > u16::MAX as usize || !c.sections.iter().any(|s| s.cuts()) {
        return Err("Keine schneidende Bearbeitung oder zu viele Abschnitte.".into());
    }
    if !(1..=99999).contains(&p.number)
        || opts.extension.is_empty()
        || opts.extension.len() > 12
        || !opts.extension.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return Err("Programmnummer oder Dateiendung ungültig.".into());
    }
    if c.sections.iter().flat_map(|s| &s.before).chain(&c.after).any(|n| n.kind == ManualKind::PassThrough) {
        return Err("Ungeprüften manuellen G-Code entfernen. Seine Bewegungen sind nicht zuverlässig simulierbar.".into());
    }
    let model = m.model();
    let mut table_z = model.table_top_z - table_shift(&model, su)[2];
    // 25: ohne eingetragenes Spannmittel ist nicht bekannt, was unter dem Rohteil liegt. Ein
    // Durchgangsloch braucht dort Luft oder eine Opferplatte: bis THROUGH_ROOM erlaubt (die
    // Bearbeitung meldet „Werkzeug fährt … unter das Rohteil“), tiefer nicht.
    if su.fixture.is_none() {
        table_z -= THROUGH_ROOM;
    }
    // 26: das Teil liegt mit der abgefrästen Seite auf, Schraubstock und Tisch stehen höher.
    let sunk = stock.sunk();
    table_z += sunk;
    stock.fixed = model.fixed_near_spindle().into_iter().map(|b| [b[0], b[1], b[2], b[3], table_z + b[4], table_z + b[5]]).collect();
    stock.fixture = su.fixture_boxes(model.table()).into_iter().map(|b| b.moved([0.0, 0.0, sunk])).collect();
    if su.fixture.is_some() && stock.fixture.is_empty() {
        return Err("Spannmittel kann nicht geprüft werden.".into());
    }
    for s in c.sections.iter().filter(|s| s.cuts()) {
        let t = &s.tool;
        let depth = su.stock.top() - s.min_z;
        if t.number == 0
            || t.length_offset == 0
            || ![t.diameter, t.stickout, t.flute_length, s.spindle_rpm].iter().all(|x| x.is_finite() && *x > 0.0)
            || !(m.min_rpm..=m.max_rpm).contains(&s.spindle_rpm)
        {
            return Err(format!("{}: T{} – Werkzeugdaten, Längenkorrektur oder Drehzahl prüfen.", s.name, t.number));
        }
        // 25: die Schneidenlänge prüft die Simulation dort, wo wirklich Material steht (in einer
        // schon geräumten Tasche reicht ein kurzer Fräser), ebenso Halter und Schaft.
        if !depth.is_finite() {
            return Err(format!("{}: T{} – Tiefe ungültig.", s.name, t.number));
        }
        // Planfräsen geht über das ganze Rohteil und nie darunter: das wäre im Tisch.
        if su.fixture.is_none() && s.kind == "Planen" && s.min_z < su.stock.min[2] - 1e-6 {
            return Err(format!("{}: Planfräsen tiefer als das Rohteil, also unter Tischhöhe. Tiefe prüfen.", s.name));
        }
        if m.tool_change == ToolChangeMode::Automatic && m.magazine_pockets > 0 && t.number > m.magazine_pockets {
            return Err(format!("T{} hat keinen Platz im Magazin.", t.number));
        }
    }
    if m.tool_change == ToolChangeMode::SeparateFiles {
        for (i, group) in c.sections.chunk_by(|a, b| a.tool.number == b.tool.number).enumerate() {
            if p.number as usize + i > 99999 {
                return Err("Programmnummer der Teildatei über 99999.".into());
            }
            if !group.iter().any(|s| s.cuts()) {
                continue;
            }
            let file = Computed { sections: group.to_vec(), ..Default::default() };
            check_run(p, &file, opts, &model, table_z, &mut stock)?;
        }
        Ok(())
    } else {
        check_run(p, c, opts, &model, table_z, &mut stock)
    }
}

fn check_run(p: &NcProgram, c: &Computed, opts: &Mach4Options, model: &MachineModel, table_z: f64, stock: &mut ZMap) -> Result<(), String> {
    let m = &p.machine;
    let (run, marks) = crate::ncread::of_program(p, c, opts)?;
    compare_cuts(&c.sections, &run)?;
    if !run.moves.iter().any(|mv| !mv.rapid) {
        return Err("Keine Vorschubbewegung im G-Code.".into());
    }
    let homes: std::collections::BTreeMap<_, _> =
        c.sections.iter().map(|s| (s.tool.number, work_home_gauge(model, &p.setup, model.tool_gauge(&s.tool)))).collect();
    for mv in &run.moves {
        let home = homes.get(&mv.tool).ok_or("Werkzeugwechsel nicht eindeutig.")?;
        let line = mv.line + 1;
        if !mv.rapid && !(mv.feed > 0. && mv.feed <= m.max_feed + 1e-6) {
            return Err(format!("Zeile {line}: Vorschub außerhalb der Maschinengrenzen."));
        }
        let check_point = |q: [f64; 3]| -> Result<(), String> {
            for (i, (axis, lim)) in [("X", m.x), ("Y", m.y), ("Z", m.z)].into_iter().enumerate() {
                let v = q[i] - home[i];
                if !(v.is_finite() && lim.min.is_finite() && lim.max.is_finite() && v >= lim.min - 1e-6 && v <= lim.max + 1e-6) {
                    return Err(format!(
                        "Zeile {line}, T{}: Achse {axis} bei {v:.3} mm außerhalb des Verfahrwegs {:.3} bis {:.3} mm. Aufspannung prüfen.",
                        mv.tool, lim.min, lim.max
                    ));
                }
            }
            if q[2] < table_z - 1e-6 {
                return Err(if p.setup.fixture.is_none() {
                    format!("Zeile {line}: Werkzeug mehr als {THROUGH_ROOM} mm unter dem Rohteil. Tiefe prüfen oder das Spannmittel im Setup eintragen.")
                } else {
                    format!("Zeile {line}: Werkzeug unter Tischhöhe.")
                });
            }
            Ok(())
        };
        check_point(mv.from)?;
        check_point(mv.to)?;
        if let Some(([x, y], cw)) = mv.arc {
            use std::f64::consts::{FRAC_PI_2, TAU};
            let angle = |q: [f64; 3]| (q[1] - y).atan2(q[0] - x);
            let start = angle(mv.from);
            let delta = |a: f64| (if cw { start - a } else { a - start }).rem_euclid(TAU);
            let span = delta(angle(mv.to));
            let r = (mv.from[0] - x).hypot(mv.from[1] - y);
            if !(r > 0.0 && span > 1e-9) {
                return Err(format!("Zeile {line}: Kreisbogen nach Rundung nicht eindeutig."));
            }
            for k in 0..4 {
                let a = k as f64 * FRAC_PI_2;
                if delta(a) <= span {
                    check_point([x + r * a.cos(), y + r * a.sin(), mv.to[2]])?;
                }
            }
        }
    }
    let tl = Timeline::from_nc(m, &c.sections, &run, &marks, 0.25, 1_500_000)?;
    let cutters: Vec<_> = tl.sections.iter().map(SimCutter::of_part).collect();
    let mut problems = Vec::new();
    stock.run(&tl, &cutters, 0, tl.steps.len(), &mut problems);
    if let Some(hit) = problems.first() {
        let s = &tl.sections[hit.section as usize];
        return Err(format!(
            "{} (T{}): {} bei X{:.3} Y{:.3} Z{:.3} mm. Bahn in der Simulation prüfen.",
            s.name, s.tool.number, hit.what, hit.p[0], hit.p[1], hit.p[2]
        ));
    }
    Ok(())
}

/// 25: the checks that depend on the program's number, name, comment or line numbers. After a
/// complete [`check`] of the same paths these are enough when only such a text has changed.
pub fn check_text(p: &NcProgram, c: &Computed, opts: &Mach4Options) -> Result<(), String> {
    if !(1..=99999).contains(&p.number) {
        return Err("Programmnummer oder Dateiendung ungültig.".into());
    }
    let one = |c: &Computed| compare_cuts(&c.sections, &crate::ncread::of_program(p, c, opts)?.0);
    if p.machine.tool_change != ToolChangeMode::SeparateFiles {
        return one(c);
    }
    for (i, group) in c.sections.chunk_by(|a, b| a.tool.number == b.tool.number).enumerate() {
        if p.number as usize + i > 99999 {
            return Err("Programmnummer der Teildatei über 99999.".into());
        }
        if group.iter().any(|s| s.cuts()) {
            one(&Computed { sections: group.to_vec(), ..Default::default() })?;
        }
    }
    Ok(())
}

/// Check the posted cutting moves against the plan, independently of collision checks.
/// Added rapid moves (tool changes and parking) are checked by check_run instead.
fn compare_cuts(sections: &[crate::Section], run: &crate::ncread::NcRun) -> Result<(), String> {
    use crate::Move;
    use crate::toolpath::{arc_length, is_tiny_arc};
    let mut actual = run.moves.iter().filter(|mv| !mv.rapid);
    let same = |a: [f64; 3], b: [f64; 3]| (0..3).all(|k| (a[k] - b[k]).abs() <= 0.000501);
    let grid = |p: [f64; 3]| p.map(|x| (x * 1000.).round());
    for s in sections.iter().filter(|s| s.cuts()) {
        let mut previous = None;
        for movement in s.toolpath.expanded().moves {
            let (to, feed, arc) = match movement {
                Move::Rapid(p) => {
                    previous = Some(p);
                    continue;
                }
                Move::Linear { to, feed } => (to, feed, None),
                Move::Arc { to, feed, center, clockwise } => (to, feed, Some((center, clockwise))),
                Move::Drill { .. } => return Err("Bohrzyklus nicht aufgelöst.".into()),
            };
            let from = previous.replace(to).ok_or_else(|| format!("{}: sichere Anfahrt fehlt.", s.name))?;
            // Winzige Bögen gibt der Post als Gerade aus.
            let arc = arc.filter(|(center, cw)| !is_tiny_arc(from, to, *center, *cw));
            if arc.is_none() && grid(from) == grid(to) {
                continue;
            }
            let mut start = from;
            let mut length = 0.;
            for piece in 0..2 {
                let mv = actual.next().ok_or_else(|| format!("{}: Vorschubbewegung fehlt im G-Code.", s.name))?;
                let mismatch = || format!("{}: G-Code weicht in Zeile {} von der geplanten Bahn ab.", s.name, mv.line + 1);
                if mv.tool != s.tool.number || !same(start, mv.from) || (mv.feed - feed).abs() > 0.050001 {
                    return Err(mismatch());
                }
                match (arc, mv.arc) {
                    (None, None) if same(to, mv.to) => break,
                    (Some((center, cw)), Some((posted, right))) if cw == right && (0..2).all(|i| (center[i] - posted[i]).abs() <= 0.001001) => {
                        length += arc_length(mv.from, mv.to, posted, right);
                        if same(to, mv.to) {
                            if (length - arc_length(from, to, center, cw)).abs() > 0.015 {
                                return Err(mismatch());
                            }
                            break;
                        }
                        if piece == 1 || (mv.to[2] - (from[2] + to[2]) * 0.5).abs() > 0.000501 {
                            return Err(mismatch());
                        }
                        start = mv.to;
                    }
                    _ => return Err(mismatch()),
                }
            }
        }
    }
    if actual.next().is_some() {
        return Err("Zusätzliche Vorschubbewegung im G-Code.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inconsistent_feed_move_or_extra_cut_is_rejected() {
        let tool = crate::ToolLibrary::standard(4150.).tools[0].clone();
        let mut toolpath = crate::Toolpath::default();
        toolpath.rapid([0., 0., 5.]);
        toolpath.line([3., 0., 0.], 100.);
        let sections = [crate::Section {
            name: "Test".into(),
            kind: "Test",
            tool,
            toolpath,
            spindle_rpm: 1000.,
            coolant: crate::tool::Coolant::Off,
            before: vec![],
            min_z: 0.,
            pattern: None,
            allow_cut: 0., share: Default::default(), paced: None,
        }];
        let read = |code: &str| crate::ncread::read(code, [0., 0., 5.], &|_| [0., 0., 5.]).unwrap();
        let normal = read("T1 M6\nG1 X3 Z0 F100");
        compare_cuts(&sections, &normal).unwrap();
        for bad in ["T1 M6\nG1 X4 Z0 F100", "T1 M6\nG1 X3 Z0 F101", "T2 M6\nG1 X3 Z0 F100", "T1 M6\nG1 X3 Z0 F100\nG1 X4", "T1 M6"] {
            assert!(compare_cuts(&sections, &read(bad)).is_err(), "{bad}");
        }
    }
}

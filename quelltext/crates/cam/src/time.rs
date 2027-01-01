//! Run-time estimate (`Bearbeitungszeit`): rapid at the machine's rapid speed, cutting at the
//! programmed feeds, plus the tool changes.
//!
//! [`section`]/[`program`] (bis Update 10) ignore acceleration. A4: [`durations`] plans the moves
//! read back from the G-code ([`crate::ncread`]) like a motion controller in constant-velocity
//! mode: each axis accelerates at most at its rate (Mach4 „Motor Tuning“ → Acceleration), corners
//! are taken at the speed the junction allows (the junction-deviation rule known from grbl),
//! arcs no faster than their radius allows, rapids stop at both ends. Mach4's own planner is not
//! published; this is an estimate that is much closer than ignoring acceleration, not a copy.

use crate::machine::Machine;
use crate::program::Section;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Estimate {
    pub rapid_mm: f64,
    pub cut_mm: f64,
    pub seconds: f64,
}

pub fn section(m: &Machine, s: &Section, start: [f64; 3]) -> Estimate {
    let (rapid_mm, cut_mm, feeds) = s.toolpath.lengths(start);
    // 9.4: Eilgänge je Achse (langsamste Achse bestimmt die Zeit).
    let mut minutes = 0.0;
    let mut cur = start;
    for mv in &s.toolpath.expanded().moves {
        let to = match *mv {
            crate::toolpath::Move::Rapid(p) => {
                minutes += m.rapid_minutes([p[0] - cur[0], p[1] - cur[1], p[2] - cur[2]]);
                p
            }
            crate::toolpath::Move::Linear { to, .. } | crate::toolpath::Move::Arc { to, .. } => to,
            crate::toolpath::Move::Drill { .. } => cur,
        };
        cur = to;
    }
    for (l, f) in feeds {
        minutes += l / f.max(1.0);
    }
    Estimate { rapid_mm, cut_mm, seconds: minutes * 60.0 }
}

/// Bis Update 10: from the toolpaths, without acceleration and without the moves between
/// operations. Use [`estimate`].
pub fn program(m: &Machine, sections: &[Section], clearance: f64) -> Estimate {
    program_old(m, sections, clearance)
}

fn program_old(m: &Machine, sections: &[Section], clearance: f64) -> Estimate {
    let mut total = Estimate::default();
    let mut prev = None;
    for s in sections {
        let start = match s.toolpath.moves.first() {
            Some(crate::toolpath::Move::Rapid(p)) => [p[0], p[1], clearance],
            _ => [0.0, 0.0, clearance],
        };
        let e = section(m, s, start);
        total.rapid_mm += e.rapid_mm;
        total.cut_mm += e.cut_mm;
        total.seconds += e.seconds;
        if prev.is_some_and(|p| p != s.tool.number) {
            total.seconds += m.tool_change_seconds;
        }
        prev = Some(s.tool.number);
    }
    total
}

/// `1 h 02 min 05 s`, `3 min 20 s`.
pub fn format(seconds: f64) -> String {
    let s = seconds.round() as u64;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h} h {m:02} min {s:02} s") } else { format!("{m} min {s:02} s") }
}

/// A4: how far a corner may round off in the estimate (grbl's „junction deviation“), mm.
pub const JUNCTION_DEVIATION: f64 = 0.02;

/// Unit vector of `d`, or `None` for a zero length.
fn unit(d: [f64; 3]) -> Option<[f64; 3]> {
    let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    (l > 1e-9).then(|| [d[0] / l, d[1] / l, d[2] / l])
}

/// Largest speed (mm/s) along `u` that no axis exceeds `per_axis` (mm/s each).
fn along(u: [f64; 3], per_axis: [f64; 3]) -> f64 {
    let mut v = f64::INFINITY;
    for k in 0..3 {
        if u[k].abs() > 1e-9 {
            v = v.min(per_axis[k] / u[k].abs());
        }
    }
    v
}

struct Seg {
    len: f64,
    start: [f64; 3],
    end: [f64; 3],
    vmax: f64,
    acc: f64,
    rapid: bool,
}

/// A4: seconds for every move of `run` (same order), with acceleration when the machine has it.
pub fn durations(m: &Machine, run: &crate::ncread::NcRun) -> Vec<f64> {
    let rapids = m.rapids();
    let vaxis = [rapids[0] / 60.0, rapids[1] / 60.0, rapids[2] / 60.0];
    let segs: Vec<Seg> = run
        .moves
        .iter()
        .map(|mv| {
            let d = [mv.to[0] - mv.from[0], mv.to[1] - mv.from[1], mv.to[2] - mv.from[2]];
            let (len, start, end, arc_r) = match mv.arc {
                None => {
                    let u = unit(d).unwrap_or([0.0, 0.0, 1.0]);
                    (crate::toolpath::dist(mv.from, mv.to), u, u, None)
                }
                Some((c, cw)) => {
                    let r = (mv.from[0] - c[0]).hypot(mv.from[1] - c[1]);
                    let a0 = (mv.from[1] - c[1]).atan2(mv.from[0] - c[0]);
                    let a1 = (mv.to[1] - c[1]).atan2(mv.to[0] - c[0]);
                    let mut sweep = if cw { a0 - a1 } else { a1 - a0 };
                    sweep = sweep.rem_euclid(std::f64::consts::TAU);
                    if sweep < 1e-12 {
                        sweep = std::f64::consts::TAU;
                    }
                    let len = (r * sweep).hypot(d[2]);
                    let s = if cw { -1.0 } else { 1.0 };
                    let dz = if len > 1e-9 { d[2] / len } else { 0.0 };
                    let flat = (1.0 - dz * dz).max(0.0).sqrt();
                    let tan = |a: f64| [-s * a.sin() * flat, s * a.cos() * flat, dz];
                    (len, tan(a0), tan(a1), Some(r))
                }
            };
            let mid = unit([start[0] + end[0], start[1] + end[1], start[2] + end[2]]).unwrap_or(start);
            let mut vmax = along(mid, vaxis);
            if !mv.rapid {
                vmax = vmax.min(mv.feed / 60.0);
            }
            let acc = match m.accel {
                Some(a) => {
                    let mut acc = along(mid, a);
                    if let Some(r) = arc_r {
                        // Arcs: the speed is also limited by the sideways pull v²/r.
                        acc = acc.min(a[0].min(a[1]));
                        vmax = vmax.min((acc * r).sqrt());
                    }
                    acc
                }
                None => f64::INFINITY,
            };
            Seg { len, start, end, vmax: vmax.max(1e-6), acc, rapid: mv.rapid }
        })
        .collect();
    let n = segs.len();
    // Speeds at the nodes between moves (mm/s): node k is the start of move k.
    let mut v = vec![0.0_f64; n + 1];
    for k in 1..n {
        let (a, b) = (&segs[k - 1], &segs[k]);
        if a.rapid || b.rapid || a.len < 1e-9 || b.len < 1e-9 {
            continue;
        }
        let cos = -(a.end[0] * b.start[0] + a.end[1] * b.start[1] + a.end[2] * b.start[2]);
        let cap = a.vmax.min(b.vmax);
        v[k] = if cos > 0.999_999 {
            0.0
        } else if cos < -0.999_999 || !a.acc.is_finite() {
            cap
        } else {
            let sh = (0.5 * (1.0 - cos)).sqrt();
            (a.acc.min(b.acc) * JUNCTION_DEVIATION * sh / (1.0 - sh)).sqrt().min(cap)
        };
    }
    if m.accel.is_some() {
        for k in (0..n).rev() {
            v[k] = v[k].min((v[k + 1] * v[k + 1] + 2.0 * segs[k].acc * segs[k].len).sqrt());
        }
        for k in 0..n {
            v[k + 1] = v[k + 1].min((v[k] * v[k] + 2.0 * segs[k].acc * segs[k].len).sqrt());
        }
    }
    segs.iter()
        .enumerate()
        .map(|(k, s)| {
            if s.len < 1e-9 {
                return 0.0;
            }
            if !s.acc.is_finite() {
                return s.len / s.vmax;
            }
            let (vi, vo, a) = (v[k].min(s.vmax), v[k + 1].min(s.vmax), s.acc);
            let peak = ((2.0 * a * s.len + vi * vi + vo * vo) / 2.0).sqrt();
            if peak <= s.vmax {
                (peak - vi) / a + (peak - vo) / a
            } else {
                let d1 = (s.vmax * s.vmax - vi * vi) / (2.0 * a);
                let d3 = (s.vmax * s.vmax - vo * vo) / (2.0 * a);
                (s.vmax - vi) / a + (s.vmax - vo) / a + (s.len - d1 - d3).max(0.0) / s.vmax
            }
        })
        .collect()
}

/// A4: the estimate from the G-code, per section (`marks`: lines of the section titles) and in
/// all, with acceleration and the tool changes after the first.
pub fn of_run(m: &Machine, run: &crate::ncread::NcRun, marks: &[usize]) -> (Estimate, Vec<Estimate>) {
    let dur = durations(m, run);
    let mut per = vec![Estimate::default(); marks.len().max(1)];
    let section_of = |line: usize| marks.iter().rposition(|&l| l <= line).unwrap_or(0);
    for (mv, t) in run.moves.iter().zip(&dur) {
        let e = &mut per[section_of(mv.line).min(marks.len().max(1) - 1)];
        let l = match mv.arc {
            None => crate::toolpath::dist(mv.from, mv.to),
            Some((c, cw)) => crate::toolpath::arc_length(mv.from, mv.to, c, cw),
        };
        if mv.rapid {
            e.rapid_mm += l;
        } else {
            e.cut_mm += l;
        }
        e.seconds += t;
    }
    let mut total = Estimate::default();
    for e in &per {
        total.rapid_mm += e.rapid_mm;
        total.cut_mm += e.cut_mm;
        total.seconds += e.seconds;
    }
    let changes = run.events.len().saturating_sub(1);
    total.seconds += changes as f64 * m.tool_change_seconds;
    (total, per)
}

/// A4: [`of_run`] for a computed program (G-code as [`crate::post::mach4`] writes it, machine home
/// from JAK's mill). `Err` when the G-code cannot be read back (e.g. canned cycles).
pub fn of_program(program: &crate::program::NcProgram, computed: &crate::program::Computed, opts: &crate::post::mach4::Mach4Options) -> Result<(Estimate, Vec<Estimate>), String> {
    let (run, marks) = crate::ncread::of_program(program, computed, opts)?;
    Ok(of_run(&program.machine, &run, &marks))
}

/// A4: the estimate everyone shows (Simulation, Liste, Einstellblatt): from the G-code with
/// acceleration; if that cannot be read back, as before from the toolpaths.
pub fn estimate(program: &crate::program::NcProgram, computed: &crate::program::Computed, opts: &crate::post::mach4::Mach4Options) -> (Estimate, Vec<Estimate>) {
    if let Ok(r) = of_program(program, computed, opts) {
        return r;
    }
    let m = &program.machine;
    let clearance = program.setup.clearance;
    let per = computed
        .sections
        .iter()
        .map(|s| {
            let start = match s.toolpath.moves.first() {
                Some(crate::toolpath::Move::Rapid(p)) => [p[0], p[1], clearance],
                _ => [0.0, 0.0, clearance],
            };
            section(m, s, start)
        })
        .collect();
    (program_old(m, &computed.sections, clearance), per)
}


//! Stufe A2 (Master-Auftrag): reads G-code back into moves, so the simulation runs exactly what
//! the machine gets – including the moves the post adds between operations (`G28 G91 Z0.` up to
//! the machine top, `T… M6`, `G43 Z… H…`, `G28 G91 X0. Y0.` at the end). Before, the simulation
//! drove the toolpaths directly and went straight across at the clearance height between
//! operations, which the G-code never does (Fusion had the same gap; see `fusion-recherche.md`).
//!
//! Understood: `G0 G1 G2 G3` (XY plane, centres `I J` incremental with `G91.1`, absolute with
//! `G90.1`), `G90 G91`, `G28` (with `G91`: the named axes go to the machine home given by the
//! caller), `G43 … H`, `F`, `T … M6`, comments, line numbers. Ignored: `G17 G21 G40 G49 G54…G59
//! G80 G94 G98 M3 M5 M7 M8 M9 M30 S` and anything else without motion. Not understood (error):
//! canned drilling cycles `G73 G81 G83`, `G18/G19`, `G20` (inch).
//!
//! All positions are work coordinates (G54 …) with the tool tip, as the toolpaths. Where a move
//! goes to the machine home, the caller says where that is in work coordinates for the tool in
//! the spindle (it depends on the tool length).

use crate::toolpath::P3;

/// One move read from the G-code.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NcMove {
    pub from: P3,
    pub to: P3,
    /// `G0` (or a move to home).
    pub rapid: bool,
    /// `G2`/`G3`: centre (absolute XY) and clockwise.
    pub arc: Option<([f64; 2], bool)>,
    /// Feed, mm/min (0 for rapids).
    pub feed: f64,
    /// Line in the file, counted from 0.
    pub line: usize,
    /// Tool in the spindle (0: none yet).
    pub tool: u32,
    /// A `G28` move to the machine home.
    pub home: bool,
}

/// Something else that happens on the way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NcEvent {
    /// `T… M6` before move number `before` (index into [`NcRun::moves`]).
    ToolChange { tool: u32, before: usize, line: usize },
}

/// The G-code as moves.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NcRun {
    pub moves: Vec<NcMove>,
    pub events: Vec<NcEvent>,
}

fn words(line: &str) -> Vec<(char, f64)> {
    // Comments in brackets and after ';' go.
    let mut clean = String::new();
    let mut depth = 0;
    for c in line.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = (depth - 1).max(0),
            ';' if depth == 0 => break,
            c if depth == 0 => clean.push(c),
            _ => {}
        }
    }
    let up = clean.to_ascii_uppercase();
    let b = up.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i] as char;
        if c.is_ascii_alphabetic() {
            let mut j = i + 1;
            while j < b.len() && (b[j] == b' ' || b[j] == b'\t') {
                j += 1;
            }
            let st = j;
            while j < b.len() && (b[j].is_ascii_digit() || b[j] == b'.' || b[j] == b'-' || b[j] == b'+') {
                j += 1;
            }
            if let Ok(v) = up[st..j].parse::<f64>() {
                out.push((c, v));
            }
            i = j.max(i + 1);
        } else {
            i += 1;
        }
    }
    out
}

fn is(v: f64, g: f64) -> bool {
    (v - g).abs() < 1e-6
}

/// Reads `text`. `start`: where the tool is before the first move (work coordinates; usually the
/// machine home). `home(tool)`: the machine home in work coordinates with `tool` in the spindle.
pub fn read(text: &str, start: P3, home: &dyn Fn(u32) -> P3) -> Result<NcRun, String> {
    let mut run = NcRun::default();
    let mut pos = start;
    let mut motion: Option<u8> = None; // 0, 1, 2, 3
    let mut absolute = true;
    let mut arc_absolute = false;
    let mut feed = 0.0_f64;
    let mut tool = 0u32;
    let mut next_tool: Option<u32> = None;
    for (ln, raw) in text.lines().enumerate() {
        let w = words(raw);
        if w.is_empty() {
            continue;
        }
        let err = |m: &str| format!("G-Code Zeile {}: {m} ({})", ln + 1, raw.trim());
        let mut g28 = false;
        let mut new_motion = None;
        let mut axes: [Option<f64>; 3] = [None; 3];
        let (mut i, mut j) = (None, None);
        let mut m6 = false;
        for &(c, v) in &w {
            match c {
                'G' => {
                    if is(v, 0.0) || is(v, 1.0) || is(v, 2.0) || is(v, 3.0) {
                        new_motion = Some(v.round() as u8);
                    } else if is(v, 90.0) {
                        absolute = true;
                    } else if is(v, 91.0) {
                        absolute = false;
                    } else if is(v, 91.1) {
                        arc_absolute = false;
                    } else if is(v, 90.1) {
                        arc_absolute = true;
                    } else if is(v, 28.0) {
                        g28 = true;
                    } else if is(v, 73.0) || is(v, 81.0) || is(v, 82.0) || is(v, 83.0) {
                        return Err(err("Bohrzyklen kann die Simulation noch nicht lesen – im Postprozess „Bohrzyklen“ aus"));
                    } else if is(v, 18.0) || is(v, 19.0) {
                        return Err(err("nur Kreisbögen in der XY-Ebene (G17)"));
                    } else if is(v, 20.0) {
                        return Err(err("Zoll (G20) wird nicht gelesen"));
                    }
                }
                'X' => axes[0] = Some(v),
                'Y' => axes[1] = Some(v),
                'Z' => axes[2] = Some(v),
                'I' => i = Some(v),
                'J' => j = Some(v),
                'F' => feed = v,
                'T' => next_tool = Some(v.round() as u32),
                'M' if is(v, 6.0) => m6 = true,
                _ => {}
            }
        }
        if m6 {
            let t = next_tool.ok_or_else(|| err("M6 ohne T"))?;
            run.events.push(NcEvent::ToolChange { tool: t, before: run.moves.len(), line: ln });
            // The spindle stays where it is; the new tool's tip is lower or higher by the
            // difference of the tool lengths.
            pos[2] += home(t)[2] - home(tool)[2];
            tool = t;
        }
        if g28 {
            // With G91 the given values are the (incremental) intermediate point; ours are 0.
            // The named axes then go to the machine home.
            let h = home(tool);
            let mut to = pos;
            for k in 0..3 {
                if let Some(v) = axes[k] {
                    if absolute {
                        to[k] = v; // intermediate point (absolute) – then home
                    } else if v.abs() > 1e-9 {
                        to[k] = pos[k] + v;
                    }
                }
            }
            if to != pos {
                run.moves.push(NcMove { from: pos, to, rapid: true, arc: None, feed: 0.0, line: ln, tool, home: false });
                pos = to;
            }
            let mut end = pos;
            for k in 0..3 {
                if axes[k].is_some() {
                    end[k] = h[k];
                }
            }
            if axes.iter().all(|a| a.is_none()) {
                end = h;
            }
            if end != pos {
                run.moves.push(NcMove { from: pos, to: end, rapid: true, arc: None, feed: 0.0, line: ln, tool, home: true });
                pos = end;
            }
            continue;
        }
        if let Some(m) = new_motion {
            motion = Some(m);
        }
        if axes.iter().all(|a| a.is_none()) {
            continue;
        }
        let mut to = pos;
        for k in 0..3 {
            if let Some(v) = axes[k] {
                to[k] = if absolute { v } else { pos[k] + v };
            }
        }
        match motion {
            None => return Err(err("Bewegung ohne G0/G1/G2/G3")),
            Some(0) => run.moves.push(NcMove { from: pos, to, rapid: true, arc: None, feed: 0.0, line: ln, tool, home: false }),
            Some(1) => {
                if !(feed > 0.0) {
                    return Err(err("G1 ohne Vorschub F"));
                }
                run.moves.push(NcMove { from: pos, to, rapid: false, arc: None, feed, line: ln, tool, home: false });
            }
            Some(m) => {
                if !(feed > 0.0) {
                    return Err(err("Kreisbogen ohne Vorschub F"));
                }
                let (Some(ii), Some(jj)) = (i, j) else { return Err(err("Kreisbogen ohne I/J")) };
                let c = if arc_absolute { [ii, jj] } else { [pos[0] + ii, pos[1] + jj] };
                let r0 = (pos[0] - c[0]).hypot(pos[1] - c[1]);
                let r1 = (to[0] - c[0]).hypot(to[1] - c[1]);
                if (r0 - r1).abs() > 0.01 {
                    return Err(err(&format!("Kreisbogen: Anfangsradius {r0:.3} ≠ Endradius {r1:.3}")));
                }
                run.moves.push(NcMove { from: pos, to, rapid: false, arc: Some((c, m == 2)), feed, line: ln, tool, home: false });
            }
        }
        pos = to;
    }
    Ok(run)
}

/// A2: the G-code of a computed program read back, with the home of its machine
/// ([`crate::kinematics::work_home_gauge`], per tool by its holder and stick-out). Returns the moves and, per
/// section, the line of its title.
pub fn of_program(program: &crate::program::NcProgram, computed: &crate::program::Computed, opts: &crate::post::mach4::Mach4Options) -> Result<(NcRun, Vec<usize>), String> {
    of_program_text(program, computed, opts).map(|(run, marks, _)| (run, marks))
}

/// 22: wie [`of_program`], dazu der G-Code selbst (für die Anzeige der Zeile in der Simulation).
pub fn of_program_text(program: &crate::program::NcProgram, computed: &crate::program::Computed, opts: &crate::post::mach4::Mach4Options) -> Result<(NcRun, Vec<usize>, String), String> {
    let first = computed.sections.first().ok_or("Nichts zu simulieren")?.tool.number;
    let model = program.machine.model();
    let gauge: std::collections::HashMap<u32, f64> = computed.sections.iter().map(|s| (s.tool.number, model.tool_gauge(&s.tool))).collect();
    let setup = &program.setup;
    let home = |tool: u32| {
        let tool = if tool == 0 { first } else { tool };
        crate::kinematics::work_home_gauge(&model, setup, gauge.get(&tool).copied().unwrap_or_else(|| model.gauge_length(30.0)))
    };
    let (text, marks) = crate::post::mach4::sim_text(program, computed, opts);
    let run = read(&text, home(0), &home)?;
    Ok((run, marks, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_moves_home_and_tool_change() {
        let g = "(1)\nG90 G94 G91.1 G40 G49 G17\nG28 G91 Z0.\nG90\n\n(TASCHE)\nT2 M6\nS1000 M3\nG54\nG0 X10. Y5.\nG43 Z15. H2\nG1 Z-1. F100.\nG3 X20. Y5. I5. J0.\nG1 X30. F200.\nG28 G91 Z0.\nG90\nG28 G91 X0. Y0.\nM30\n";
        let home = |t: u32| [-100.0, 300.0, if t == 2 { 120.0 } else { 150.0 }];
        let r = read(g, home(0), &home).unwrap();
        assert_eq!(r.events, vec![NcEvent::ToolChange { tool: 2, before: 0, line: 6 }]);
        // Starts at home (header G28 Z: no move), T2 is 30 mm longer: tip at Z 120. Then XY at
        // the top, G43 down, cut, arc, line, up, home XY.
        let to: Vec<P3> = r.moves.iter().map(|m| m.to).collect();
        assert_eq!(to[0], [10.0, 5.0, 120.0]);
        assert_eq!(to[1], [10.0, 5.0, 15.0]);
        assert_eq!(to[2], [10.0, 5.0, -1.0]);
        assert_eq!(r.moves[3].arc, Some(([15.0, 5.0], false)));
        assert_eq!(to[4], [30.0, 5.0, -1.0]);
        assert_eq!(r.moves[4].feed, 200.0);
        assert!(r.moves[5].home && to[5] == [30.0, 5.0, 120.0]);
        assert!(r.moves[6].home && to[6] == [-100.0, 300.0, 120.0]);
        assert_eq!(r.moves.len(), 7);
    }

    #[test]
    fn refuses_what_it_does_not_know() {
        let home = |_| [0.0, 0.0, 100.0];
        assert!(read("G0 X0 Y0\nG98 G81 X1 Y1 Z-5 R2 F100\n", [0.0; 3], &home).unwrap_err().contains("Bohrzyklen"));
        assert!(read("G0 X0 Y0\nG2 X10 Y0 I3 J0 F100\n", [0.0; 3], &home).unwrap_err().contains("Endradius"));
        assert!(read("X5\n", [0.0; 3], &home).unwrap_err().contains("ohne G0"));
    }
}

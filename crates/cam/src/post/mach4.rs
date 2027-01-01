//! Mach4 post processor, modelled on Fusion's Mach3/Mach4 post and the program JAK's mill has
//! run (`Bildschirm_konsole_schaltschrank.tap`):
//!
//! ```text
//! (1001)
//! (T1 D=5. CR=0. TAPER=118DEG - ZMIN=-12.502 - BOHRER)
//! G90 G94 G91.1 G40 G49 G17
//! G21
//! G28 G91 Z0.
//! G90
//!
//! (BOHREN3)
//! T1 M6
//! S1600 M3
//! G17 G90 G94
//! G54
//! M8
//! G0 X35.171 Y32.
//! G43 Z15. H1
//! …
//! M9
//! M5
//! G28 G91 Z0.
//! G90
//! G28 G91 X0. Y0.
//! G90
//! M30
//! ```
//!
//! Arcs are written as G2/G3 with incremental centres (`G91.1`, I/J from the start point), at
//! most a half circle per block, so Mach4 never has to guess a full circle.
//!
//! Tool changes follow the machine's [`ToolChangeMode`].

use super::{NcFile, comment, file_stem};
use crate::fmt::{feed, xyz};
use crate::machine::ToolChangeMode;
use crate::program::{Computed, ManualKind, ManualNcParams, NcProgram, Section};
use crate::tool::Coolant;
use crate::toolpath::{DrillCycle, Move, P3, Toolpath};

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Mach4Options {
    /// Drilling as canned cycles (G81/G73/G83) instead of plain moves. Plain moves are what
    /// JAK's mill has run; Mach4 also knows the cycles.
    pub canned_cycles: bool,
    /// File extension, `tap` like Fusion.
    pub extension: String,
    /// Return to machine home in X/Y at the end (`G28 G91 X0. Y0.`).
    pub home_xy_at_end: bool,
    /// Halt before the first tool too (manual tool change mode).
    pub stop_before_first_tool: bool,
    /// Manual tool change: halt with an extra `M0`. Off by default: JAK's Mach4 already
    /// halts at `M6` and waits for Cycle Start (tested 15.11.2026), so `M0` would halt twice.
    /// Turn on if Mach4 is set to ignore tool changes.
    pub stop_with_m0: bool,
    /// 19 (JAK 07.12.): jede Zeile mit `N` + ihrer Zeilennummer in der Datei (N1, N2, …), so
    /// findet man eine Zeile aus Mach4 im G-Code wieder. Bewegt nichts. Vorgabe: an.
    #[cfg_attr(feature = "serde", serde(default = "yes"))]
    pub line_numbers: bool,
}

#[cfg_attr(not(feature = "serde"), allow(dead_code))]
fn yes() -> bool {
    true
}

/// 19: über so viele Zeilen keine Zeilennummern (ältere Steuerungen kennen N nur bis 99999; ob
/// Mach4 mehr nimmt, ist nicht geprüft).
pub const MAX_LINE_NUMBER: usize = 99_999;

impl Default for Mach4Options {
    fn default() -> Self {
        Mach4Options { canned_cycles: false, extension: "tap".into(), home_xy_at_end: true, stop_before_first_tool: false, stop_with_m0: false, line_numbers: true }
    }
}

/// Modal state while writing.
struct Writer {
    lines: Vec<String>,
    motion: Option<&'static str>,
    pos: [Option<f64>; 3],
    feed: Option<f64>,
    /// 27: where each written move comes from.
    trace: Vec<Origin>,
}

/// 27: the first line written for a move: which setup of the file, which of its sections and
/// which move of the section's toolpath.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Origin {
    /// From 0.
    pub line: usize,
    pub part: usize,
    pub section: usize,
    pub mv: usize,
}

impl Writer {
    fn new() -> Self {
        Writer { lines: Vec::new(), motion: None, pos: [None; 3], feed: None, trace: Vec::new() }
    }

    fn line(&mut self, s: impl Into<String>) {
        self.lines.push(s.into());
    }

    fn forget_position(&mut self) {
        self.pos = [None; 3];
        self.motion = None;
    }

    /// 17 Teil 4: after G-code we did not write (Durchreichen) nothing modal is known.
    fn forget_all(&mut self) {
        self.forget_position();
        self.feed = None;
    }

    /// Axis words for the coordinates that change.
    fn axes(&mut self, p: P3) -> String {
        let mut s = String::new();
        for (i, a) in ["X", "Y", "Z"].iter().enumerate() {
            let v = xyz(p[i]);
            if self.pos[i].map(xyz).as_deref() != Some(v.as_str()) {
                s.push_str(&format!(" {a}{v}"));
                self.pos[i] = Some(p[i]);
            }
        }
        s
    }

    fn motion_word(&mut self, g: &'static str) -> String {
        if self.motion == Some(g) {
            String::new()
        } else {
            self.motion = Some(g);
            format!("{g} ")
        }
    }

    fn rapid(&mut self, p: P3) {
        let a = self.axes(p);
        if a.is_empty() {
            return;
        }
        let g = self.motion_word("G0");
        self.line(format!("{g}{}", a.trim_start()));
    }

    fn linear(&mut self, p: P3, f: f64) {
        let a = self.axes(p);
        if a.is_empty() {
            return;
        }
        let after_rapid = self.after_rapid();
        let g = self.motion_word("G1");
        let fw = self.feed_word(f, after_rapid);
        self.line(format!("{g}{}{fw}", a.trim_start()));
    }

    /// Whether the last motion was a rapid (or unknown): the feed is written again then.
    fn after_rapid(&self) -> bool {
        matches!(self.motion, None | Some("G0"))
    }

    fn feed_word(&mut self, f: f64, after_rapid: bool) -> String {
        // After a rapid the feed is written again, as Fusion does.
        if self.feed.map(feed) == Some(feed(f)) && !after_rapid {
            String::new()
        } else {
            self.feed = Some(f);
            format!(" F{}", feed(f))
        }
    }

    /// One arc block. Arcs sweeping more than half a turn are split, so no block is a full
    /// circle (start = end), which controls read differently.
    fn arc(&mut self, from: P3, to: P3, c: [f64; 2], cw: bool, f: f64) {
        if crate::toolpath::is_tiny_arc(from, to, c, cw) {
            return self.linear(to, f);
        }
        let r = (from[0] - c[0]).hypot(from[1] - c[1]);
        let a0 = (from[1] - c[1]).atan2(from[0] - c[0]);
        let a1 = (to[1] - c[1]).atan2(to[0] - c[0]);
        let mut sweep = if cw { a0 - a1 } else { a1 - a0 };
        sweep = sweep.rem_euclid(std::f64::consts::TAU);
        if sweep < 1e-9 {
            sweep = std::f64::consts::TAU;
        }
        let parts = (sweep / std::f64::consts::PI - 1e-9).ceil().max(1.0) as usize;
        let sign = if cw { -1.0 } else { 1.0 };
        let mut at = from;
        for i in 1..=parts {
            let t = i as f64 / parts as f64;
            let end = if i == parts {
                to
            } else {
                let a = a0 + sign * sweep * t;
                [c[0] + r * a.cos(), c[1] + r * a.sin(), from[2] + (to[2] - from[2]) * t]
            };
            self.arc_block(at, end, c, cw, f);
            at = end;
        }
    }

    fn arc_block(&mut self, from: P3, to: P3, c: [f64; 2], cw: bool, f: f64) {
        let g = if cw { "G2" } else { "G3" };
        let after_rapid = self.after_rapid();
        self.motion = Some(g);
        let mut s = format!("{g} X{} Y{}", xyz(to[0]), xyz(to[1]));
        if xyz(to[2]) != xyz(from[2]) {
            s.push_str(&format!(" Z{}", xyz(to[2])));
        }
        s.push_str(&format!(" I{} J{}", xyz(c[0] - from[0]), xyz(c[1] - from[1])));
        s.push_str(&self.feed_word(f, after_rapid));
        self.pos = [Some(to[0]), Some(to[1]), Some(to[2])];
        self.line(s);
    }

    fn current(&self) -> P3 {
        [self.pos[0].unwrap_or(0.0), self.pos[1].unwrap_or(0.0), self.pos[2].unwrap_or(0.0)]
    }
}

/// 27: a file and where its moves come from.
type Traced = (NcFile, Vec<Origin>);

/// Posts a computed program. In [`ToolChangeMode::SeparateFiles`] there is one file per run of
/// operations with the same tool; otherwise one file.
pub fn post(program: &NcProgram, computed: &Computed, opts: &Mach4Options) -> Vec<NcFile> {
    post_traced(program, computed, opts).into_iter().map(|(f, _)| f).collect()
}

fn post_traced(program: &NcProgram, computed: &Computed, opts: &Mach4Options) -> Vec<Traced> {
    let sections = &computed.sections;
    let stem = file_stem(&program.name);
    let stem = if stem.is_empty() { "PROGRAMM".to_string() } else { stem };
    match program.machine.tool_change {
        ToolChangeMode::SeparateFiles => {
            let mut groups: Vec<Vec<&Section>> = Vec::new();
            for s in sections {
                match groups.last_mut() {
                    Some(g) if g[0].tool.number == s.tool.number => g.push(s),
                    _ => groups.push(vec![s]),
                }
            }
            let n = groups.len();
            let mut before = 0;
            groups
                .iter()
                .enumerate()
                .map(|(i, g)| {
                    let first = before;
                    before += g.len();
                    let number = program.number + i as u32;
                    // 17 Teil 4: Manuelle NC am Ende in die letzte Datei.
                    let after: &[ManualNcParams] = if i + 1 == n { &computed.after } else { &[] };
                    let part = Part { program, sections: g.clone(), all: sections, after, faced: computed.faced };
                    let (content, _, mut trace) = write_parts(&[part], number, opts);
                    trace.iter_mut().for_each(|o| o.section += first);
                    (NcFile { name: format!("{number}_{stem}_{}von{n}_T{}.{}", i + 1, g[0].tool.number, opts.extension), content }, trace)
                })
                .collect()
        }
        _ => {
            let (content, _, trace) = write_parts(&[Part::whole(program, computed)], program.number, opts);
            vec![(NcFile { name: format!("{}_{stem}.{}", program.number, opts.extension), content }, trace)]
        }
    }
}

/// Where Z is touched off for `s` with the manual tool change: the work zero is the original
/// stock top, so after facing the new tool is touched on the faced surface and that Z is entered.
fn touch_off_hint(program: &NcProgram, all: &[Section], faced: Option<f64>, s: &Section) -> String {
    // 27: beim Weitermachen ist vielleicht schon plangefräst.
    let rough = program.setup.stock.top();
    let top = faced.map_or(rough, |z| z.min(rough));
    let before = all.iter().take_while(|o| !std::ptr::eq(*o, s));
    let faced = before.filter(|o| o.kind == "Planen").map(|o| o.min_z).fold(top, f64::min);
    if faced < rough - 1e-9 {
        format!("Z AUF PLANFLAECHE ANTASTEN UND Z{} EINGEBEN", xyz(faced))
    } else {
        format!("Z AUF ROHTEIL-OBERKANTE ANTASTEN UND Z{} EINGEBEN", xyz(top))
    }
}

/// A2: the whole program as one file (also with „eigene Datei je Werkzeug“) and, per section, the
/// line where its title comment stands – for the simulation, which reads this G-code back
/// ([`crate::ncread`]) instead of driving the toolpaths itself.
pub fn sim_text(program: &NcProgram, computed: &Computed, opts: &Mach4Options) -> (String, Vec<usize>) {
    let (text, marks, _) = write_parts(&[Part::whole(program, computed)], program.number, opts);
    (text, marks)
}

/// 27: where the moves in the simulation's G-code ([`sim_text`]) come from.
pub fn sim_origins(program: &NcProgram, computed: &Computed, opts: &Mach4Options) -> Vec<Origin> {
    write_parts(&[Part::whole(program, computed)], program.number, opts).2
}

/// 17 Teil 3: one setup's share of a file.
struct Part<'a> {
    program: &'a NcProgram,
    sections: Vec<&'a Section>,
    all: &'a [Section],
    /// 17 Teil 4: Manuelle NC after the setup's last operation.
    after: &'a [ManualNcParams],
    /// 27: see [`Computed::faced`].
    faced: Option<f64>,
}

impl<'a> Part<'a> {
    fn whole(program: &'a NcProgram, c: &'a Computed) -> Part<'a> {
        Part { program, sections: c.sections.iter().collect(), all: &c.sections, after: &c.after, faced: c.faced }
    }
}

/// 17 Teil 3 (Fusion: several setups posted together): all setups in one file, in their order.
/// Between two setups the spindle stops, Z goes home (and X/Y, as at the end, so the table is
/// out of the way), a comment says how the part must lie and `M0` waits for Cycle Start after
/// re-clamping and setting the work zero. Each setup's own tool list and warnings stay with
/// [`post`]; this is for the machine. In [`ToolChangeMode::SeparateFiles`] the setups' files
/// one after the other (setup number in front).
pub fn post_setups(parts: &[(&NcProgram, &Computed)], opts: &Mach4Options) -> Vec<NcFile> {
    post_setups_traced(parts, opts).into_iter().map(|(f, _)| f).collect()
}

/// 27: [`post_setups`] and, per file, where its moves come from.
pub fn post_setups_traced(parts: &[(&NcProgram, &Computed)], opts: &Mach4Options) -> Vec<Traced> {
    let Some((first, _)) = parts.first() else { return Vec::new() };
    if parts.len() == 1 || first.machine.tool_change == ToolChangeMode::SeparateFiles {
        return parts
            .iter()
            .enumerate()
            .flat_map(|(k, (p, c))| {
                post_traced(p, c, opts).into_iter().map(move |(mut f, mut trace)| {
                    if parts.len() > 1 {
                        f.name = format!("Setup{}_{}", k + 1, f.name);
                    }
                    trace.iter_mut().for_each(|o| o.part = k);
                    (f, trace)
                })
            })
            .collect();
    }
    let ps: Vec<Part> = parts.iter().map(|(p, c)| Part::whole(p, c)).collect();
    let stem = file_stem(&first.name);
    let stem = if stem.is_empty() { "PROGRAMM".to_string() } else { stem };
    let (content, _, trace) = write_parts(&ps, first.number, opts);
    vec![(NcFile { name: format!("{}_{stem}_{}Setups.{}", first.number, parts.len(), opts.extension), content }, trace)]
}

fn write_parts(parts: &[Part], number: u32, opts: &Mach4Options) -> (String, Vec<usize>, Vec<Origin>) {
    let mut marks = Vec::new();
    let program = parts[0].program;
    let m = &program.machine;
    let setup = &program.setup;
    let mut w = Writer::new();
    w.line(format!("({number})"));
    if !program.comment.is_empty() {
        w.line(comment(&program.comment));
    }
    // 14: zweite Aufspannung – an der Maschine sichtbar, wie das Teil liegen muss.
    // 16: jede der 24 Lagen.
    if !setup.orientation.is_normal() {
        w.line(comment(&format!("{} - TEIL GEDREHT: {}", setup.name, setup.orientation.label().to_uppercase())));
    }
    // 27: mehrere gleiche Teile, je Aufspannung.
    for part in parts {
        if let Some(p) = part.program.setup.laid_out() {
            let mut line = if parts.len() > 1 { format!("{}: ", part.program.setup.name) } else { String::new() };
            line.push_str(&format!("{} GLEICHE TEILE", p.count()));
            if p.nx > 1 {
                line.push_str(&format!(" - {} IN X ALLE {}MM", p.nx, xyz(p.dx)));
            }
            if p.ny > 1 {
                line.push_str(&format!(" - {} IN Y ALLE {}MM", p.ny, xyz(p.dy)));
            }
            w.line(comment(&line));
        }
    }
    // Tool list: each tool once, with the deepest Z it goes to (17 Teil 3: over all setups).
    // 22: leere Bearbeitungen (Setup 2: alles schon weg) kommen nicht in die Liste.
    let every: Vec<&Section> = parts.iter().flat_map(|p| p.sections.iter().copied()).filter(|s| s.cuts()).collect();
    let mut seen: Vec<u32> = Vec::new();
    for s in &every {
        if seen.contains(&s.tool.number) {
            continue;
        }
        seen.push(s.tool.number);
        let zmin = every.iter().filter(|o| o.tool.number == s.tool.number).map(|o| o.min_z).fold(f64::INFINITY, f64::min);
        let t = &s.tool;
        let mut line = format!("T{} D={} CR={}", t.number, xyz(t.diameter), xyz(t.corner_radius));
        if t.kind.pointed() {
            line.push_str(&format!(" TAPER={}DEG", xyz(t.tip_angle).trim_end_matches('.')));
        }
        line.push_str(&format!(" - ZMIN={} - {}", xyz(zmin), t.kind.label()));
        w.line(comment(&line));
    }
    w.line("G90 G94 G91.1 G40 G49 G17");
    w.line("G21");
    w.line("G28 G91 Z0.");
    w.line("G90");

    let mut prev_tool: Option<u32> = None;
    let mut prev_coolant = Coolant::Off;
    let mut prev_rpm: Option<f64> = None;
    // 17 Teil 4: spindle off and Z at home (program start, after a stop or re-clamping) – no
    // second stop before the next tool; `fresh`: the next operation positions like after a
    // tool change (X/Y first, then G43 Z H).
    let mut parked = true;
    let mut fresh = false;
    for (k, part) in parts.iter().enumerate() {
        let (program, setup, all) = (part.program, &part.program.setup, part.all);
        // 17 Teil 3: re-clamp between two setups.
        if k > 0 {
            w.line("");
            if !parked {
                if prev_coolant != Coolant::Off && m.coolant {
                    w.line("M9");
                }
                w.line("M5");
                w.line("G28 G91 Z0.");
                w.line("G90");
            }
            if opts.home_xy_at_end {
                w.line("G28 G91 X0. Y0.");
                w.line("G90");
            }
            w.line(comment(&format!("AUFSPANNUNG {}: {}", k + 1, setup.name)));
            if !setup.orientation.is_normal() {
                w.line(comment(&format!("TEIL GEDREHT: {}", setup.orientation.label().to_uppercase())));
            }
            // 26: den Nullpunkt der neuen Aufspannung schon vor der Pause aktiv machen: die
            // Null-Tasten in Mach4 ändern den gerade aktiven, sonst träfe es den der alten.
            w.line(format!("G{}", setup.wcs));
            // 26: bleibt das Werkzeug, kommt kein Wechsel mit seinem Z-Hinweis mehr – dann hier.
            if let Some(s) = part.sections.iter().copied().find(|s| s.cuts()).filter(|s| prev_tool == Some(s.tool.number)) {
                w.line(comment(&touch_off_hint(program, all, part.faced, s)));
            }
            w.line(comment(&format!("TEIL UMSPANNEN, NULLPUNKT G{} SETZEN, DANN ZYKLUSSTART", setup.wcs)));
            w.line("M0");
            w.forget_position();
            prev_coolant = Coolant::Off;
            prev_rpm = None;
            parked = true;
            fresh = true;
        }
        for (n, s) in part.sections.iter().enumerate() {
            // 17 Teil 4: Manuelle NC vor dieser Bearbeitung.
            for nc in &s.before {
                let mut st = Parking { parked, fresh, coolant: prev_coolant, rpm: prev_rpm };
                write_manual(&mut w, nc, &mut st, m.coolant);
                (parked, fresh, prev_coolant, prev_rpm) = (st.parked, st.fresh, st.coolant, st.rpm);
            }
            // 22 (JAK 24.12.): nichts zu fräsen (die Aufspannung davor hat alles weggenommen) –
            // nur ein Kommentar, kein Werkzeugwechsel, keine Spindel.
            if !s.cuts() {
                w.line("");
                marks.push(w.lines.len());
                w.line(comment(&format!("{} - NICHTS ZU FRAESEN", s.name)));
                continue;
            }
            let tool_change = prev_tool != Some(s.tool.number);
            // The previous tool stops and goes up before the next operation's title, as Fusion writes it.
            if tool_change && prev_tool.is_some() && !parked {
                if prev_coolant != Coolant::Off && m.coolant {
                    w.line("M9");
                }
                w.line("M5");
                w.line("G28 G91 Z0.");
                w.line("G90");
                w.forget_position();
                prev_coolant = Coolant::Off;
                prev_rpm = None;
            }
            w.line("");
            marks.push(w.lines.len());
            w.line(comment(&s.name));
            if tool_change {
                let first = prev_tool.is_none();
                if m.tool_change == ToolChangeMode::ManualStop && (!first || opts.stop_before_first_tool) {
                    w.line(comment(&format!("WERKZEUGWECHSEL: T{} {} EINSETZEN", s.tool.number, s.tool.description)));
                    w.line(comment(&touch_off_hint(program, all, part.faced, s)));
                    w.line(comment("Z ETWAS HOCH, DANN ZYKLUSSTART"));
                    // Mach4 halts here and waits for Cycle Start.
                    w.line(format!("T{} M6", s.tool.number));
                    if opts.stop_with_m0 {
                        w.line("M0");
                    }
                    // After touching off, Z may stand anywhere: back to the top before any XY move.
                    w.line("G28 G91 Z0.");
                    w.line("G90");
                    w.forget_position();
                } else {
                    w.line(format!("T{} M6", s.tool.number));
                }
                prev_tool = Some(s.tool.number);
            }
            if prev_rpm != Some(s.spindle_rpm) {
                w.line(format!("S{} M3", s.spindle_rpm.round() as i64));
                prev_rpm = Some(s.spindle_rpm);
            }
            if tool_change || fresh {
                w.line("G17 G90 G94");
                w.line(format!("G{}", setup.wcs));
            } else if setup.multiple_wcs {
                // 6a: Fusion „Mehrfache Nullpunktaufrufe“: the work offset before every operation.
                w.line(format!("G{}", setup.wcs));
            }
            // 17 Teil 3: after re-clamping (Z went home, the operator may have touched off) the
            // first move goes in fresh like after a tool change: XY first, then G43 Z H again –
            // as Fusion does after a retract. Never a diagonal from an unknown position.
            let go_fresh = tool_change || fresh;
            fresh = false;
            parked = false;
            if m.coolant && s.coolant != prev_coolant {
                match s.coolant {
                    Coolant::Flood => w.line("M8"),
                    Coolant::Mist => w.line("M7"),
                    Coolant::Off => w.line("M9"),
                }
                prev_coolant = s.coolant;
            }
            let from = w.trace.len();
            write_moves(&mut w, s, go_fresh, setup.clearance, opts);
            w.trace[from..].iter_mut().for_each(|o| (o.part, o.section) = (k, n));
        }
        // 17 Teil 4: Manuelle NC nach der letzten Bearbeitung.
        for nc in part.after {
            let mut st = Parking { parked, fresh, coolant: prev_coolant, rpm: prev_rpm };
            write_manual(&mut w, nc, &mut st, m.coolant);
            (parked, fresh, prev_coolant, prev_rpm) = (st.parked, st.fresh, st.coolant, st.rpm);
        }
    }

    w.line("");
    if !parked {
        if prev_coolant != Coolant::Off && m.coolant {
            w.line("M9");
        }
        w.line("M5");
        w.line("G28 G91 Z0.");
        w.line("G90");
    }
    if opts.home_xy_at_end {
        w.line("G28 G91 X0. Y0.");
        w.line("G90");
    }
    w.line("M30");
    // Eine Zeile kann Umbrüche enthalten (Durchreichen): die Datei zählt jede.
    let mut extra = 0;
    let shift: Vec<usize> = w
        .lines
        .iter()
        .map(|l| {
            let before = extra;
            extra += l.matches('\n').count();
            before
        })
        .collect();
    w.trace.iter_mut().for_each(|o| o.line += shift.get(o.line).copied().unwrap_or(extra));
    (numbered(&w.lines, opts.line_numbers), marks, w.trace)
}

/// 19: die Zeilen als Datei; mit `on` steht vor jeder Zeile `N` + ihre Zeilennummer in der
/// Datei (leere Zeilen bleiben leer, zählen aber mit). Über [`MAX_LINE_NUMBER`] Zeilen ohne
/// Nummern, das steht dann in der ersten Zeile.
fn numbered(lines: &[String], on: bool) -> String {
    let all: Vec<&str> = lines.iter().flat_map(|l| l.split('\n')).collect();
    let on = on && all.len() <= MAX_LINE_NUMBER;
    let mut out = String::with_capacity(all.iter().map(|l| l.len() + 8).sum());
    for (i, l) in all.iter().enumerate() {
        if on && !l.trim().is_empty() {
            out.push('N');
            out.push_str(&(i + 1).to_string());
            out.push(' ');
        }
        out.push_str(l);
        if i == 0 && !on && all.len() > MAX_LINE_NUMBER && lines.len() > 1 {
            out.push_str(" (OHNE ZEILENNUMMERN - UEBER 99999 ZEILEN)");
        }
        out.push('\n');
    }
    out
}

/// 17 Teil 4: what the machine is doing while Manuelle NC is written.
struct Parking {
    parked: bool,
    fresh: bool,
    coolant: Coolant,
    rpm: Option<f64>,
}

/// 17 Teil 4: one Manuelle NC. A stop (M0/M1) first switches the spindle (and coolant) off and
/// takes Z home – the operator reaches in (chips, measuring); afterwards the spindle starts
/// again and the next operation goes in like after a tool change (X/Y, then G43 Z H). A dwell
/// is written `G4 P<seconds>` with a decimal point: Mach4 reads P with a point as seconds,
/// without as milliseconds (Mach4 programming guide). Durchreichen goes in line by line,
/// unchecked; afterwards nothing modal is taken as known.
fn write_manual(w: &mut Writer, nc: &ManualNcParams, st: &mut Parking, machine_coolant: bool) {
    let lines = |t: &str| t.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect::<Vec<_>>();
    match nc.kind {
        ManualKind::Stop | ManualKind::OptionalStop => {
            w.line("");
            if !st.parked {
                if st.coolant != Coolant::Off && machine_coolant {
                    w.line("M9");
                }
                w.line("M5");
                w.line("G28 G91 Z0.");
                w.line("G90");
                w.forget_position();
                st.coolant = Coolant::Off;
                st.rpm = None;
                st.parked = true;
                st.fresh = true;
            }
            for l in lines(&nc.text) {
                w.line(comment(&l));
            }
            w.line(if nc.kind == ManualKind::Stop { "M0" } else { "M1" });
        }
        ManualKind::Comment => {
            for l in lines(&nc.text) {
                w.line(comment(&l));
            }
        }
        ManualKind::Dwell => w.line(format!("G4 P{}", xyz(nc.seconds))),
        ManualKind::PassThrough => {
            for l in lines(&nc.text) {
                w.line(l);
            }
            w.forget_all();
            st.fresh = true;
        }
    }
}

/// `fresh`: the position is unknown (after a tool change or re-clamping): XY first, then Z with G43.
fn write_moves(w: &mut Writer, s: &Section, fresh: bool, clearance: f64, opts: &Mach4Options) {
    // 27: jede Bewegung mit ihrer Nummer in der Bahn.
    let path: Vec<(usize, Move)> = s
        .toolpath
        .moves
        .iter()
        .enumerate()
        .flat_map(|(i, m)| {
            let one = Toolpath { moves: vec![m.clone()] };
            let done = if opts.canned_cycles { one } else { one.expanded() };
            done.moves.into_iter().map(move |m| (i, m))
        })
        .collect();
    let mut moves = path.iter().peekable();
    // First move: XY first, then down to Z with the length offset (Fusion's order).
    if let Some((i, Move::Rapid(p))) = moves.peek() {
        let p = *p;
        w.trace.push(Origin { line: w.lines.len(), part: 0, section: 0, mv: *i });
        moves.next();
        if fresh {
            w.line(format!("G0 X{} Y{}", xyz(p[0]), xyz(p[1])));
            w.line(format!("G43 Z{} H{}", xyz(p[2]), s.tool.length_offset));
            w.pos = [Some(p[0]), Some(p[1]), Some(p[2])];
            // Fusion writes G0 again on the next rapid.
            w.motion = None;
        } else {
            w.rapid([w.current()[0], w.current()[1], clearance.max(w.current()[2])]);
            w.rapid([p[0], p[1], clearance.max(w.current()[2])]);
            w.rapid(p);
        }
    }
    let mut in_cycle = false;
    for (i, m) in moves {
        let at = w.lines.len();
        if in_cycle && !matches!(m, Move::Drill { .. }) {
            w.line("G80");
            w.motion = None;
            in_cycle = false;
        }
        match *m {
            Move::Rapid(p) => w.rapid(p),
            Move::Linear { to, feed } => w.linear(to, feed),
            Move::Arc { to, center, clockwise, feed } => {
                let from = w.current();
                w.arc(from, to, center, clockwise, feed);
            }
            Move::Drill { x, y, retract, top, bottom, peck, chip_back: _, cycle, feed: f } => {
                // Canned cycle from the retract plane (G98: back to the start height).
                if !in_cycle {
                    w.rapid([w.current()[0], w.current()[1], retract.max(w.current()[2])]);
                }
                let code = match cycle {
                    DrillCycle::Simple => "G81",
                    DrillCycle::ChipBreak => "G73",
                    DrillCycle::Deep => "G83",
                };
                let q = if cycle == DrillCycle::Simple { String::new() } else { format!(" Q{}", xyz(peck.min(top - bottom))) };
                if in_cycle {
                    w.line(format!("X{} Y{}", xyz(x), xyz(y)));
                } else {
                    w.line(format!("G98 {code} X{} Y{} Z{} R{}{q} F{}", xyz(x), xyz(y), xyz(bottom), xyz(retract), feed(f)));
                    in_cycle = true;
                }
                w.pos = [Some(x), Some(y), Some(retract)];
                w.feed = Some(f);
            }
        }
        if w.lines.len() > at {
            w.trace.push(Origin { line: at, part: 0, section: 0, mv: *i });
        }
    }
    if in_cycle {
        w.line("G80");
        w.motion = None;
    }
}

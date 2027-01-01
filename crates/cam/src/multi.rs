//! 27: mehrere gleiche Teile in einem Programm.
//!
//! Gerechnet wird ein Teil, wie immer. [`lay_out`] legt es dann in Reihen: Teil 1 bleibt, wo es
//! ist (vorne links), die anderen stehen im festen Abstand rechts davon und dahinter. Das
//! Ergebnis ist ein gewöhnliches Programm mit einem großen Rohteil. Post, Prüfung, Simulation,
//! Checkliste und das Weitermachen nach einem Fräserbruch kennen deshalb nur dieses eine
//! Programm und prüfen alle Teile, auch wie sie sich gegenseitig im Weg stehen.
//!
//! Alle Teile haben einen gemeinsamen Nullpunkt, den von Teil 1.

use crate::fixture::{Grid, de_mm};
use crate::linking::{Rest, arc_points, guard_rapids};
use crate::pattern::{Place, place_toolpath};
use crate::program::{Computed, NcProgram, Section, Setup, Stock};
use crate::stocksim::{SimCutter, ZMap};
use crate::surface::TriMesh;
use crate::toolpath::{Move, P3, Toolpath};

/// In welcher Reihenfolge die Teile gefräst werden.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum PartOrder {
    /// Ein Werkzeug fräst erst alle Teile, dann kommt das nächste: wenige Werkzeugwechsel.
    #[default]
    ByTool,
    /// Ein Teil wird ganz fertig, dann kommt das nächste.
    ByPart,
}

impl PartOrder {
    pub const ALL: [PartOrder; 2] = [PartOrder::ByTool, PartOrder::ByPart];

    pub fn label(self) -> &'static str {
        match self {
            PartOrder::ByTool => "Werkzeug für Werkzeug (wenige Wechsel)",
            PartOrder::ByPart => "Teil für Teil",
        }
    }
}

/// Wie viele gleiche Teile, und wie sie liegen.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Parts {
    /// Anzahl nebeneinander (X) und hintereinander (Y).
    pub nx: u32,
    pub ny: u32,
    /// Von Teil zu Teil (z. B. linke Kante bis linke Kante), mm.
    pub dx: f64,
    pub dy: f64,
    #[cfg_attr(feature = "serde", serde(default))]
    pub order: PartOrder,
    /// Jedes Teil in einem eigenen Schraubstock (sonst alle zusammen in dem des Setups).
    #[cfg_attr(feature = "serde", serde(default))]
    pub own_vise: bool,
    /// Schon ausgelegt: das Rohteil des Setups ist der Kasten um alle Teile.
    #[cfg_attr(feature = "serde", serde(skip))]
    placed: bool,
}

/// Höchstens so viele Teile in einem Programm.
pub const MAX_PARTS: u32 = 50;

/// So viel Luft ist noch „ohne Abstand“, mm.
const TOUCHING: f64 = 0.01;

impl Parts {
    pub fn new(nx: u32, ny: u32, dx: f64, dy: f64) -> Parts {
        Parts { nx, ny, dx, dy, order: PartOrder::default(), own_vise: false, placed: false }
    }

    pub fn count(&self) -> u32 {
        self.nx.max(1).saturating_mul(self.ny.max(1))
    }

    /// Wo die Teile stehen, vom ersten aus gesehen: X zuerst, dann die nächste Reihe dahinter.
    pub fn places(&self) -> Vec<[f64; 2]> {
        (0..self.ny.max(1)).flat_map(|j| (0..self.nx.max(1)).map(move |i| (i, j))).map(|(i, j)| [f64::from(i) * self.dx, f64::from(j) * self.dy]).collect()
    }

    /// Vom ersten bis zum letzten Teil.
    fn span(&self) -> [f64; 2] {
        [f64::from(self.nx.max(1) - 1) * self.dx, f64::from(self.ny.max(1) - 1) * self.dy]
    }

    /// Luft zwischen zwei Rohteilen der Größe `size` in X und Y, wo es mehrere gibt.
    fn gaps(&self, size: P3) -> [Option<f64>; 2] {
        [(self.nx > 1).then_some(self.dx - size[0]), (self.ny > 1).then_some(self.dy - size[1])]
    }

    /// Geht das mit einem Rohteil der Größe `size`?
    pub fn check(&self, size: P3) -> Result<(), String> {
        if self.nx < 1 || self.ny < 1 || u64::from(self.nx) * u64::from(self.ny) > u64::from(MAX_PARTS) {
            return Err(format!("Mehrere Teile: zusammen höchstens {MAX_PARTS} Stück"));
        }
        for (axis, n, step, needs) in [("X", self.nx, self.dx, size[0]), ("Y", self.ny, self.dy, size[1])] {
            if !step.is_finite() || !(0.0..=100_000.0).contains(&step) {
                return Err(format!("Mehrere Teile: Abstand in {axis} ist keine brauchbare Zahl"));
            }
            if n > 1 && step < needs - 1e-6 {
                return Err(format!(
                    "Mehrere Teile: Abstand in {axis} mindestens {} mm, so groß ist ein Rohteil. Genau {} mm heißt: alle aus einer Platte",
                    crate::checklist::mm(needs),
                    crate::checklist::mm(needs)
                ));
            }
        }
        Ok(())
    }
}

impl Setup {
    /// Mehrere Teile gewünscht und noch nicht ausgelegt.
    pub fn many(&self) -> Option<&Parts> {
        self.parts.as_ref().filter(|p| !p.placed && p.count() > 1)
    }

    /// Schon ausgelegt (siehe [`layout`]): wie viele Teile und wie.
    pub fn laid_out(&self) -> Option<&Parts> {
        self.parts.as_ref().filter(|p| p.placed)
    }

    /// Das Rohteil eines Teils (ausgelegt: des ersten).
    pub fn one_stock(&self) -> Stock {
        let span = self.laid_out().map_or([0.0; 2], Parts::span);
        let b = self.stock.max;
        Stock { min: self.stock.min, max: [b[0] - span[0], b[1] - span[1], b[2]] }
    }
}

/// „Planen1“ aus „Planen1 - Teil 2“ (so heißt es in [`lay_out`]).
pub(crate) fn without_part(name: &str) -> &str {
    name.rsplit_once(" - Teil ").map_or(name, |(n, _)| n)
}

/// Das Setup für alle Teile: Rohteil ist der Kasten um alle, je Teil ein Schraubstock, wenn
/// gewünscht. Ein einzelnes Teil bleibt, wie es ist.
pub fn layout(su: &Setup) -> Result<Setup, String> {
    let mut out = su.clone();
    let Some(p) = su.many() else { return Ok(out) };
    p.check(su.stock.size())?;
    let span = p.span();
    out.stock.max = [su.stock.max[0] + span[0], su.stock.max[1] + span[1], su.stock.max[2]];
    out.stock_shape = Some(crate::StockShape::Box { min: out.stock.min, max: out.stock.max });
    out.parts = Some(Parts { placed: true, ..*p });
    if let Some(f) = out.fixture.as_mut().filter(|_| p.own_vise) {
        f.grid = Some(Grid { nx: p.nx, ny: p.ny, dx: p.dx, dy: p.dy });
    }
    Ok(out)
}

/// Das Rohteil für alle Teile von `su` (noch nicht ausgelegt) aus dem ungefrästen `one` des
/// ersten. Ein einzelnes Teil bekommt nur sein Modell.
pub fn stock_map(one: ZMap, su: &Setup, cell: f64, max_cells: usize, model: Option<std::sync::Arc<TriMesh>>) -> Result<ZMap, String> {
    let Some(p) = su.many() else { return Ok(one.with_model(model)) };
    Ok(ZMap::repeated(&one, &su.stock, &p.places(), &layout(su)?.stock, cell, max_cells, model))
}

/// Der Kasten, den der Fräser unterhalb von `top` erreicht (mit seinem Radius).
fn reach(tp: &Toolpath, r: f64, top: f64) -> Option<([f64; 2], [f64; 2])> {
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    let mut add = |p: P3| {
        if p[2] < top - 1e-6 {
            for k in 0..2 {
                lo[k] = lo[k].min(p[k] - r);
                hi[k] = hi[k].max(p[k] + r);
            }
        }
    };
    let mut at: Option<P3> = None;
    for m in tp.expanded().moves {
        let to = match m {
            Move::Rapid(p) | Move::Linear { to: p, .. } => p,
            Move::Arc { to, center, clockwise, .. } => {
                if let Some(a) = at {
                    arc_points(a, to, center, clockwise, 0.5).into_iter().for_each(&mut add);
                }
                to
            }
            Move::Drill { x, y, bottom, .. } => [x, y, bottom],
        };
        add(to);
        at = Some(to);
    }
    lo[0].is_finite().then_some((lo, hi))
}

/// Was an der Spannung der Teile nicht stimmt (`all`: ausgelegt).
fn holding(all: &Setup, table: [f64; 2]) -> Vec<String> {
    let mut out = all.holding(table);
    let (Some(p), Some(f)) = (all.laid_out(), &all.fixture) else { return out };
    let Some(v) = f.vise().filter(|_| !p.own_vise) else { return out };
    let one = all.one_stock();
    let [gx, gy] = p.gaps(one.size());
    if let Some(g) = gy.filter(|g| *g > 0.05) {
        out.push(format!(
            "Zwischen den Rohteilen sind in Y {} mm Luft: die Backen spannen sie so nicht. Abstand in Y genau {} mm (ohne Luft) oder jedes Teil in einen eigenen Schraubstock",
            de_mm(g),
            crate::checklist::mm(one.size()[1])
        ));
    }
    // Einzelne Rohteile: jedes muss selbst zwischen den Backen liegen.
    if gx.is_some_and(|g| g > TOUCHING) {
        let place = crate::fixture::place(&v, f, all.stock.size(), table);
        let (w, len) = (v.jaw_width / 2.0, one.size()[0]);
        for k in 0..p.nx {
            let a = place.stock_min[0] + f64::from(k) * p.dx;
            let held: f64 = place.vises.iter().map(|o| ((a + len).min(o[0] + w) - a.max(o[0] - w)).max(0.0)).sum();
            if held < crate::fixture::LEAST_CLAMP {
                out.push(format!("Teil {} liegt neben den Backen und ist nicht gespannt. Weniger Teile, kleinerer Abstand oder jedes Teil in einen eigenen Schraubstock", k + 1));
            } else if held < 0.5 * len {
                out.push(format!("Teil {}: nur {} von {} mm liegen zwischen den Backen – Faustwert mindestens die Hälfte", k + 1, de_mm(held), de_mm(len)));
            }
        }
    }
    out
}

/// Das ganze Programm für alle Teile aus dem gerechneten ersten (`c`). `one` liefert das
/// ungefräste Rohteil des ersten Teils; gebraucht wird es nur, wenn die Teile so dicht liegen,
/// dass der Fräser beim Nachbarn ankommt. Ein einzelnes Teil kommt unverändert zurück.
pub fn lay_out(p: &NcProgram, c: &Computed, one: impl FnOnce() -> Result<ZMap, String>, careful: bool) -> Result<(NcProgram, Computed), String> {
    let Some(parts) = p.setup.many().copied() else { return Ok((p.clone(), c.clone())) };
    let all = NcProgram { setup: layout(&p.setup)?, ..p.clone() };
    let (first, top) = (&p.setup.stock, p.setup.stock.top());
    let places = parts.places();
    let copy = |s: &Section, k: usize| Section {
        name: format!("{} - Teil {}", s.name, k + 1),
        toolpath: place_toolpath(&s.toolpath, &Place { m: [1.0, 0.0, places[k][0], 0.0, 1.0, places[k][1]], mirrored: false }),
        before: if k == 0 || parts.order == PartOrder::ByPart { s.before.clone() } else { Vec::new() },
        ..s.clone()
    };
    let mut sections: Vec<Section> = Vec::with_capacity(c.sections.len() * places.len());
    match parts.order {
        PartOrder::ByPart => (0..places.len()).for_each(|k| sections.extend(c.sections.iter().map(|s| copy(s, k)))),
        // Nur was hintereinander schon dasselbe Werkzeug hat: die Reihenfolge an jedem Teil bleibt.
        PartOrder::ByTool => {
            for same in c.sections.chunk_by(|a, b| a.tool.number == b.tool.number) {
                (0..places.len()).for_each(|k| sections.extend(same.iter().map(|s| copy(s, k))));
            }
        }
    }
    let mut out = Computed { sections, ..c.clone() };

    // Die Spannung wird für alle Teile neu beurteilt.
    let old = p.setup.holding(p.machine.table());
    out.blockers.retain(|w| !old.contains(w));
    out.warnings.retain(|w| !old.contains(w));
    out.add_holding(holding(&all.setup, p.machine.table()));

    let size = all.setup.stock.size();
    let m = &p.machine;
    if size[0] > m.x.length() || size[1] > m.y.length() {
        out.warnings.push(format!("Alle Teile zusammen ({} × {} mm) sind größer als der Verfahrweg ({} × {} mm)", de_mm(size[0]), de_mm(size[1]), de_mm(m.x.length()), de_mm(m.y.length())));
    }

    // Wie weit die Bahnen über das eigene Rohteil hinausreichen.
    let mut over = [(0.0_f64, 0_u32); 2];
    for s in c.sections.iter().filter(|s| s.cuts()) {
        let Some((lo, hi)) = reach(&s.toolpath, s.tool.diameter / 2.0, top) else { continue };
        for k in 0..2 {
            let by = (first.min[k] - lo[k]).max(hi[k] - first.max[k]);
            if by > over[k].0 {
                over[k] = (by, s.tool.number);
            }
        }
    }
    let mut close = false;
    for (k, gap) in parts.gaps(first.size()).into_iter().enumerate() {
        let Some(gap) = gap.filter(|g| *g < over[k].0 + 0.5) else { continue };
        close = true;
        if gap > TOUCHING && gap < over[k].0 - TOUCHING {
            let axis = ["X", "Y"][k];
            out.warnings.push(format!(
                "Teile liegen in {axis} sehr dicht: T{} reicht {} mm über das Rohteil hinaus und streift das nächste. Abstand in {axis} besser mindestens {} mm",
                over[k].1,
                de_mm(over[k].0),
                de_mm((first.size()[k] + over[k].0 + 1.0).ceil())
            ));
        }
    }
    if close {
        // Wo beim einzelnen Teil Luft war, steht hier vielleicht der Nachbar.
        const CELL: f64 = 0.4;
        const MAX: usize = 1_500_000;
        let map = ZMap::repeated(&one()?, first, &places, &all.setup.stock, CELL, MAX, None);
        let mut rest = Rest::of_map(map).with_fixture(all.setup.fixture_boxes(p.machine.table()));
        let mut changed = 0;
        for s in &mut out.sections {
            let cutter = SimCutter::of(&s.tool);
            if s.toolpath.moves.iter().any(|m| matches!(m, Move::Drill { .. })) {
                rest.cut_path(&cutter, &s.toolpath);
                continue;
            }
            let feed = s.toolpath.slowest_feed();
            if !feed.is_finite() {
                continue;
            }
            let (tp, n) = guard_rapids(&s.toolpath, &mut rest, &cutter, p.setup.clearance, feed, careful);
            if n > 0 {
                s.toolpath = tp;
                changed += n;
            }
        }
        if changed > 0 {
            out.warnings.push(format!("{changed} Verbindungsfahrt(en) wären im Eilgang in das Rohteil daneben gegangen: automatisch höher gelegt bzw. im Vorschub (nur Hinweis)"));
        }
    }
    Ok((all, out))
}

/// Was dazu an der Fräse stimmen muss.
pub(crate) fn point(su: &Setup) -> Option<crate::checklist::Point> {
    use crate::checklist::mm;
    let p = su.laid_out()?;
    let size = su.one_stock().size();
    let mut how = Vec::new();
    if p.nx > 1 {
        how.push(format!("{} in X, alle {} mm", p.nx, mm(p.dx)));
    }
    if p.ny > 1 {
        how.push(format!("{} in Y, alle {} mm", p.ny, mm(p.dy)));
    }
    let mut lines = vec![format!("{} Teile: {}", p.count(), how.join("; "))];
    let gaps = p.gaps(size);
    if gaps.iter().flatten().all(|g| *g <= TOUCHING) {
        let all = su.stock.size();
        lines.push(format!("Alle aus einer Platte: {} × {} × {} mm", mm(all[0]), mm(all[1]), mm(all[2])));
    } else {
        let air: Vec<String> = gaps.iter().zip(["X", "Y"]).filter_map(|(g, a)| g.map(|g| format!("{} mm in {a}", mm(g)))).collect();
        lines.push(format!("Einzelne Rohteile, dazwischen Luft: {}. Alle müssen gleich groß sein und genau so liegen", air.join(" und ")));
    }
    lines.push("Der Nullpunkt gehört zu Teil 1 (vorne links). Die anderen rechnet das Programm von dort aus".into());
    if su.fixture.is_some() {
        if p.own_vise {
            lines.push("Jedes Teil hat seinen eigenen Schraubstock: Abstand und Höhe der Schraubstöcke messen, feste Backen in einer Flucht".into());
        } else if gaps[0].is_some_and(|g| g > TOUCHING) {
            lines.push("Alle Rohteile müssen in Y gleich breit sein, sonst hält die Backe nur das breiteste. An jedem Teil rütteln".into());
        }
    }
    lines.push(match p.order {
        PartOrder::ByTool => "Reihenfolge: ein Werkzeug fräst erst alle Teile, dann kommt das nächste".into(),
        PartOrder::ByPart => "Reihenfolge: ein Teil wird ganz fertig, dann kommt das nächste".into(),
    });
    Some(crate::checklist::Point { title: "Mehrere gleiche Teile", lines, attention: true })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::FixtureSetup;
    use crate::post::mach4::{Mach4Options, post};
    use crate::program::{ContourParams, FacingParams, Operation, OperationKind};
    use crate::{Machine, Shape, Side, ToolLibrary};

    /// Ein Klotz 40 × 30 × 10, plangefräst und außen herum 4 mm tief konturiert.
    fn program(parts: Option<Parts>) -> (NcProgram, ToolLibrary) {
        let lib = ToolLibrary::standard(4150.0);
        let mut setup = Setup::new("Setup1", [40.0, 30.0, 10.0]);
        setup.parts = parts;
        let face = lib.tools.iter().find(|t| t.number == 5).unwrap().number;
        let operations = vec![
            Operation::new("Planen1", face, OperationKind::Facing(FacingParams { top: None, depth: 0.5, stepdown: None, stepover: None, overrun: 2.0 })),
            Operation::new(
                "Kontur1",
                3,
                OperationKind::Contour2D(ContourParams {
                    shape: Shape::Rect { min: [5.0, 5.0], max: [35.0, 25.0], corner_radius: 0.0 },
                    side: Side::Outside,
                    top: None,
                    depth: 4.0,
                    stepdown: None,
                    stock_to_leave: 0.0,
                    ramp_angle: 2.0,
                    climb: true,
                    tabs: None,
                    skip_narrow: false,
                }),
            ),
        ];
        (NcProgram { number: 1001, name: "Teile".into(), comment: String::new(), machine: Machine::jak_mill(), setup, operations }, lib)
    }

    fn all_of(parts: Parts) -> Result<(NcProgram, Computed), String> {
        let (p, lib) = program(Some(parts));
        let c = p.compute(&lib)?;
        lay_out(&p, &c, || Ok(ZMap::new(&p.setup.stock, 0.25, 1_000_000, None)), false)
    }

    #[test]
    fn one_tool_mills_all_parts_before_the_next_one() {
        let (p, c) = all_of(Parts::new(3, 1, 60.0, 0.0)).unwrap();
        let names: Vec<&str> = c.sections.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Planen1 - Teil 1", "Planen1 - Teil 2", "Planen1 - Teil 3", "Kontur1 - Teil 1", "Kontur1 - Teil 2", "Kontur1 - Teil 3"]);
        assert_eq!(p.setup.stock.size(), [160.0, 30.0, 10.0]);
        assert_eq!(p.setup.one_stock().size(), [40.0, 30.0, 10.0]);
        // Genau dieselbe Bahn, nur 120 mm weiter rechts.
        let (a, b) = (c.sections[3].toolpath.moves.clone(), c.sections[5].toolpath.moves.clone());
        assert_eq!(a.len(), b.len());
        for (m, n) in a.iter().zip(&b) {
            let end = |m: &Move| match *m {
                Move::Rapid(p) | Move::Linear { to: p, .. } | Move::Arc { to: p, .. } => p,
                Move::Drill { x, y, bottom, .. } => [x, y, bottom],
            };
            let (e, f) = (end(m), end(n));
            assert!((f[0] - e[0] - 120.0).abs() < 1e-9 && f[1] == e[1] && f[2] == e[2]);
        }
        let text = &post(&p, &c, &Mach4Options::default())[0].content;
        assert_eq!(text.matches(" M6").count(), 2, "zwei Werkzeuge, zwei Wechsel");
        assert!(text.contains("3 GLEICHE TEILE - 3 IN X ALLE 60.MM"), "{}", &text[..400]);
        // Noch einmal auslegen ändert nichts: es ist schon ausgelegt.
        let again = lay_out(&p, &c, || Err("nicht gebraucht".into()), false).unwrap();
        assert_eq!((again.0.setup.stock, again.1.sections.len()), (p.setup.stock, 6));
    }

    #[test]
    fn part_by_part_finishes_each_one_first() {
        let (p, c) = all_of(Parts { order: PartOrder::ByPart, ..Parts::new(2, 2, 60.0, 50.0) }).unwrap();
        let names: Vec<&str> = c.sections.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names[..4], ["Planen1 - Teil 1", "Kontur1 - Teil 1", "Planen1 - Teil 2", "Kontur1 - Teil 2"]);
        assert_eq!(names.len(), 8);
        // Teil 3 steht hinter Teil 1.
        let q = c.sections[4].toolpath.last_point().unwrap();
        let o = c.sections[0].toolpath.last_point().unwrap();
        assert!((q[0] - o[0]).abs() < 1e-9 && (q[1] - o[1] - 50.0).abs() < 1e-9);
        assert_eq!(p.setup.stock.size(), [100.0, 80.0, 10.0]);
        let one = point(&p.setup).unwrap();
        assert!(one.lines[0].starts_with("4 Teile: 2 in X, alle 60 mm; 2 in Y, alle 50 mm"), "{:?}", one.lines);
        assert!(one.lines[1].contains("20 mm in X und 20 mm in Y"), "{:?}", one.lines);
    }

    #[test]
    fn the_whole_table_is_checked_and_the_gap_between_parts_is_air() {
        for parts in [Parts::new(3, 2, 60.0, 50.0), Parts::new(3, 1, 40.0, 0.0), Parts { order: PartOrder::ByPart, ..Parts::new(2, 2, 40.0, 30.0) }] {
            let (single, lib) = program(Some(parts));
            let c = single.compute(&lib).unwrap();
            let one = ZMap::new(&single.setup.stock, 0.1, 4_000_000, None);
            let (p, c) = lay_out(&single, &c, || Ok(one.clone()), false).unwrap();
            let z = stock_map(one, &single.setup, 0.1, 4_000_000, None).unwrap();
            assert_eq!(z.z_near(20.0, 15.0), 0.0);
            assert_eq!(z.z_near(20.0 + parts.dx, 15.0), 0.0);
            assert_eq!(z.z_near(50.0, 15.0), if parts.dx > 40.0 { -10.0 } else { 0.0 }, "zwischen den Teilen");
            crate::preflight::check(&p, &c, &Mach4Options::default(), z).unwrap_or_else(|e| panic!("{parts:?}: {e}"));
        }
    }

    #[test]
    fn a_tool_that_reaches_the_next_part_is_found() {
        // Kontur bei 5 mm vom Rand, Fräser Ø 6: reicht 1 mm über den Rand.
        let (_, c) = all_of(Parts::new(2, 1, 40.5, 0.0)).unwrap();
        assert!(c.warnings.iter().any(|w| w.contains("sehr dicht")), "{:?}", c.warnings);
        let (_, c) = all_of(Parts::new(2, 1, 120.0, 0.0)).unwrap();
        assert!(!c.warnings.iter().any(|w| w.contains("sehr dicht")), "{:?}", c.warnings);
        // Zu eng geht gar nicht, und die Meldung nennt das Maß.
        let e = all_of(Parts::new(2, 1, 39.0, 0.0)).unwrap_err();
        assert!(e.contains("mindestens 40 mm"), "{e}");
        assert!(all_of(Parts::new(60, 1, 50.0, 0.0)).unwrap_err().contains("höchstens 50"));
    }

    #[test]
    fn the_next_part_s_finished_model_is_guarded_too() {
        // Das fertige Teil 1 steht als Modell da; Teil 2 so dicht, dass sein Fräser hineinfährt.
        let model = {
            let (a, b) = ([5.0, 5.0, -10.0], [39.9, 25.0, 0.0]);
            let q = |x: usize, y: usize, z: usize| [[a[0], b[0]][x], [a[1], b[1]][y], [a[2], b[2]][z]];
            let faces = [
                [q(0, 0, 1), q(1, 0, 1), q(1, 1, 1), q(0, 1, 1)],
                [q(0, 0, 0), q(0, 1, 0), q(1, 1, 0), q(1, 0, 0)],
                [q(0, 0, 0), q(1, 0, 0), q(1, 0, 1), q(0, 0, 1)],
                [q(0, 1, 0), q(0, 1, 1), q(1, 1, 1), q(1, 1, 0)],
                [q(0, 0, 0), q(0, 0, 1), q(0, 1, 1), q(0, 1, 0)],
                [q(1, 0, 0), q(1, 1, 0), q(1, 1, 1), q(1, 0, 1)],
            ];
            std::sync::Arc::new(TriMesh::new(faces.iter().flat_map(|f| [[f[0], f[1], f[2]], [f[0], f[2], f[3]]]).collect()))
        };
        let (mut single, lib) = program(Some(Parts::new(2, 1, 40.0, 0.0)));
        // Teil 2 fräst links bis 3 mm vor seinen Rand hinaus: das ist im Modell von Teil 1.
        single.operations.remove(0);
        if let OperationKind::Contour2D(c) = &mut single.operations[0].kind {
            c.shape = Shape::Rect { min: [2.0, 5.0], max: [35.0, 25.0], corner_radius: 0.0 };
        }
        let c = single.compute(&lib).unwrap();
        let one = ZMap::new(&single.setup.stock, 0.1, 4_000_000, None);
        let (p, c) = lay_out(&single, &c, || Ok(one.clone()), false).unwrap();
        let z = stock_map(one, &single.setup, 0.1, 4_000_000, Some(model)).unwrap();
        let e = crate::preflight::check(&p, &c, &Mach4Options::default(), z).unwrap_err();
        assert!(e.contains("Teil verletzt"), "{e}");
    }

    #[test]
    fn together_in_one_vise_or_each_in_its_own() {
        let held = |parts: Parts, count: u32| {
            let mut su = Setup::new("Setup1", [40.0, 30.0, 30.0]);
            su.fixture = Some(FixtureSetup { blocks: Some(15.0), count, ..FixtureSetup::new("wabeco_40592") });
            su.parts = Some(parts);
            let all = layout(&su).unwrap();
            (holding(&all, Machine::jak_mill().table()), all)
        };
        // Zwei nebeneinander: 85 mm in 88 mm breiten Backen.
        let (w, all) = held(Parts::new(2, 1, 45.0, 0.0), 1);
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(all.fixture_boxes(Machine::jak_mill().table()).len(), 3);
        // Vier mit Luft dazwischen: die äußeren liegen daneben.
        let (w, _) = held(Parts::new(4, 1, 70.0, 0.0), 1);
        assert!(w.iter().any(|w| w.starts_with("Teil 1 liegt neben den Backen")), "{w:?}");
        // Hintereinander mit Luft: so spannt kein Schraubstock.
        let (w, _) = held(Parts::new(1, 2, 0.0, 35.0), 1);
        assert!(w.iter().any(|w| w.contains("in Y 5 mm Luft")), "{w:?}");
        let (w, _) = held(Parts::new(1, 2, 0.0, 30.0), 1);
        assert!(w.is_empty(), "{w:?}");
        // Jedes im eigenen Schraubstock, genau im Abstand der Teile.
        let own = |dx, dy, nx, ny| Parts { own_vise: true, ..Parts::new(nx, ny, dx, dy) };
        let (w, all) = held(own(150.0, 0.0, 3, 1), 1);
        assert!(w.is_empty(), "{w:?}");
        let boxes = all.fixture_boxes(Machine::jak_mill().table());
        assert_eq!(boxes.len(), 9);
        // Feste Backe von Schraubstock 3 liegt hinten an Teil 3 an, die lose vorne.
        assert!((boxes[7].min[1] - 30.0).abs() < 1e-9 && (boxes[8].max[1] - 0.0).abs() < 1e-9, "{boxes:?}");
        assert!(((boxes[7].min[0] + boxes[7].max[0]) / 2.0 - 320.0).abs() < 1e-9);
        // Zu eng: der Schraubstock ist 88 mm breit.
        let (w, _) = held(own(80.0, 0.0, 2, 1), 1);
        assert!(w.iter().any(|w| w.contains("mindestens 88 mm")), "{w:?}");
    }

    #[test]
    fn a_round_stock_is_repeated_round() {
        let mut su = Setup::new("Setup1", [40.0, 40.0, 10.0]);
        su.stock_shape = Some(crate::StockShape::Cylinder { center: [20.0, 20.0], radius: 20.0, z0: -10.0, z1: 0.0 });
        su.parts = Some(Parts::new(2, 1, 40.0, 0.0));
        let one = ZMap::of_shape(&su.stock, su.stock_shape.as_ref(), 0.25, 1_000_000, None);
        let z = stock_map(one, &su, 0.25, 1_000_000, None).unwrap();
        assert_eq!((z.z_near(20.0, 20.0), z.z_near(60.0, 20.0)), (0.0, 0.0));
        assert_eq!((z.z_near(40.0, 2.0), z.z_near(42.0, 38.0)), (-10.0, -10.0));
    }

    #[test]
    fn a_manual_stop_is_repeated_only_part_by_part() {
        let halt = crate::ManualNcParams { kind: crate::ManualKind::Stop, text: String::new(), seconds: 0.0 };
        for (order, times) in [(PartOrder::ByTool, 1), (PartOrder::ByPart, 3)] {
            let (p, lib) = program(Some(Parts { order, ..Parts::new(3, 1, 60.0, 0.0) }));
            let mut c = p.compute(&lib).unwrap();
            c.sections[1].before = vec![halt.clone()];
            let (_, c) = lay_out(&p, &c, || Err("nicht gebraucht".into()), false).unwrap();
            assert_eq!(c.sections.iter().filter(|s| !s.before.is_empty()).count(), times);
        }
    }
}

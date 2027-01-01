//! 26 (JAK): was vor dem Speichern des G-Codes an der Fräse stimmen muss – je Setup Nullpunkt,
//! Spannung, Werkzeuge und tiefster Punkt, in Klartext und aus denselben Zahlen wie der G-Code.

use crate::program::{Computed, NcProgram, Setup};

/// Ein Punkt zum Abhaken.
#[derive(Clone, Debug, PartialEq)]
pub struct Point {
    pub title: &'static str,
    pub lines: Vec<String>,
    /// Hier besonders hinsehen.
    pub attention: bool,
}

/// Zahl wie im Dialog: Komma, höchstens zwei Stellen, richtiges Minus.
pub(crate) fn mm(x: f64) -> String {
    let r = (x * 100.0).round() / 100.0;
    let s = format!("{:.2}", r.abs());
    let s = s.trim_end_matches('0').trim_end_matches('.').replace('.', ",");
    if r < 0.0 { format!("−{s}") } else { s }
}

/// Wo die Null zwischen `min` und `max` liegt.
fn zero_at(axis: &str, min: f64, max: f64, [low, high]: [&str; 2], [below, above]: [&str; 2]) -> String {
    const NEAR: f64 = 0.005;
    if min.abs() < NEAR {
        return format!("{axis}0: {low}");
    }
    if max.abs() < NEAR {
        return format!("{axis}0: {high}");
    }
    if (min + max).abs() < 2.0 * NEAR {
        return format!("{axis}0: Mitte vom Rohteil");
    }
    // Von der näheren Kante aus gemessen.
    if min.abs() <= max.abs() {
        format!("{axis}0: {} mm {} {low}", mm(min.abs()), if min < 0.0 { above } else { below })
    } else {
        format!("{axis}0: {} mm {} {high}", mm(max.abs()), if max > 0.0 { below } else { above })
    }
}

fn zero(su: &Setup, sunk: f64, faced: Option<f64>) -> Point {
    // 27: bei mehreren Teilen gehört der Nullpunkt zum ersten.
    let one = su.one_stock();
    let (a, b) = (one.min, one.max);
    let mut p = Point {
        title: "Nullpunkt",
        lines: vec![
            format!("G{}, am Rohteil{} {} × {} × {} mm", su.wcs, if su.laid_out().is_some() { " von Teil 1:" } else { "" }, mm(b[0] - a[0]), mm(b[1] - a[1]), mm(b[2] - a[2] - sunk)),
            zero_at("X", a[0], b[0], ["linke Kante", "rechte Kante"], ["links von:", "rechts von:"]),
            zero_at("Y", a[1], b[1], ["vordere Kante", "hintere Kante"], ["vor:", "hinter:"]),
            zero_at("Z", a[2] + sunk, b[2], ["Unterkante Rohteil", "Oberkante Rohteil"], ["unter:", "über:"]),
        ],
        attention: false,
    };
    // 27: beim Weitermachen ist die alte Oberkante schon weg.
    if let Some(z) = faced {
        p.lines.push(format!("Oben ist schon plangefräst: die Planfläche liegt auf Z {}", mm(z)));
    }
    p
}

/// Spannung und die Höhe der Backenoberkante (Werkstück-Z).
fn holding(su: &Setup, table: [f64; 2], sunk: f64) -> (Point, Option<f64>) {
    let mut lines = Vec::new();
    if let Some(m) = su.material {
        lines.push(format!("Material: {}", m.label()));
    }
    lines.push(if su.orientation.is_normal() { "Teil liegt wie gezeichnet".to_string() } else { format!("Teil gedreht: {}", su.orientation.label()) });
    let place = su.fixture.as_ref().and_then(|f| {
        let vise = f.vise()?;
        Some((crate::fixture::place(&vise, f, su.stock.size(), table), vise))
    });
    let Some((p, vise)) = place else {
        lines.push("Im Setup ist kein Spannmittel eingetragen. Spannung und Kollisionen selbst prüfen.".into());
        return (Point { title: "Spannung", lines, attention: true }, None);
    };
    lines.push(match su.laid_out().filter(|p| p.own_vise) {
        Some(p) => format!("{} × {}", p.count(), vise.name),
        None => vise.name.clone(),
    });
    lines.push(if p.parallels > 0.05 {
        format!("Distanzblöcke: {} mm hoch", mm(p.parallels))
    } else {
        "Keine Distanzblöcke, Rohteil liegt auf dem Spannboden".into()
    });
    lines.push(format!("Gespannt: {} mm tief, {} mm stehen über die Backen", mm(p.clamped), mm(p.overhang - sunk)));
    let attention = !p.warnings.is_empty();
    lines.extend(p.warnings);
    (Point { title: "Schraubstock und Distanzblöcke", lines, attention }, Some(su.stock.min[2] + sunk + p.clamped))
}

/// „Schaftfräser Ø 8 mm, 3 Schneiden“.
pub(crate) fn tool(t: &crate::Tool) -> String {
    let teeth = if t.kind.drills() || t.flutes == 0 {
        String::new()
    } else if t.flutes == 1 {
        ", 1 Schneide".into()
    } else {
        format!(", {} Schneiden", t.flutes)
    };
    let tip = if t.kind != crate::ToolKind::Engraver {
        String::new()
    } else if t.corner_radius > 0.0 {
        format!(" {}° Kugelspitze R {}", mm(t.tip_angle), mm(t.corner_radius))
    } else {
        format!(" {}° Spitze {}", mm(t.tip_angle), mm(t.tip_width))
    };
    format!("{}{tip} Ø {} mm{teeth}", t.kind.label(), mm(t.diameter))
}

fn tools(computed: &Computed) -> Point {
    let mut seen: Vec<u32> = Vec::new();
    let mut lines = Vec::new();
    for t in computed.sections.iter().filter(|s| s.cuts()).map(|s| &s.tool) {
        if seen.contains(&t.number) {
            continue;
        }
        seen.push(t.number);
        lines.push(format!("T{}: {}, {} mm aus dem Halter", t.number, tool(t), mm(t.stickout)));
    }
    Point { title: "Werkzeuge", lines, attention: false }
}

fn lowest(su: &Setup, computed: &Computed, jaws: Option<f64>) -> Option<Point> {
    let (z, name) =
        computed.sections.iter().filter(|s| s.cuts() && s.min_z.is_finite()).map(|s| (s.min_z, &s.name)).min_by(|a, b| a.0.total_cmp(&b.0))?;
    let over = z - su.stock.min[2] - computed.sunk;
    let through = over < -0.005;
    let mut lines = vec![format!("Z {} bei „{name}“", mm(z))];
    lines.push(if through {
        format!("Das ist {} mm UNTER der Rohteil-Unterkante. Ist darunter alles frei (Distanzblöcke, Schraubstock, Tisch)?", mm(-over))
    } else if over < 0.005 {
        "Genau auf der Rohteil-Unterkante".into()
    } else {
        format!("{} mm über der Rohteil-Unterkante", mm(over))
    });
    if let Some(j) = jaws.filter(|j| z < j - 0.005) {
        lines.push(format!("{} mm tiefer als die Backenoberkante", mm(j - z)));
    }
    Some(Point { title: "Tiefster Punkt", lines, attention: through })
}

/// 31: was Solid JAK an einer eigenen Maschine nicht prüfen kann.
fn own_machine(m: &crate::Machine) -> Option<Point> {
    let f = m.frame.as_ref()?;
    let mut lines = vec![format!(
        "Geprüft mit „{}“: X {} bis {}, Y {} bis {}, Z {} bis {}, Tisch {} × {} mm",
        m.name, mm(m.x.min), mm(m.x.max), mm(m.y.min), mm(m.y.max), mm(m.z.min), mm(m.z.max), mm(f.table[0]), mm(f.table[1])
    )];
    lines.push("Säule, Portal, Schläuche und Kabel dieser Maschine kennt Solid JAK nicht: erst in der Luft abfahren".into());
    if f.head <= 0.0 {
        lines.push("Auch die Breite des Spindelkopfs ist nicht eingetragen: Abstand zu Schraubstock und Rohteil selbst prüfen".into());
    }
    Some(Point { title: "Maschine", lines, attention: true })
}

/// Die Punkte eines Setups.
pub fn points(program: &NcProgram, computed: &Computed) -> Vec<Point> {
    let su = &program.setup;
    let (hold, jaws) = holding(su, program.machine.table(), computed.sunk);
    let mut v = vec![zero(su, computed.sunk, computed.faced)];
    v.extend(crate::multi::point(su));
    v.extend([hold, tools(computed)]);
    v.extend(lowest(su, computed, jaws));
    v.extend(own_machine(&program.machine));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_zero_is_described_from_the_nearer_edge() {
        let at = |min: f64, max: f64| zero_at("X", min, max, ["linke Kante", "rechte Kante"], ["links von:", "rechts von:"]);
        assert_eq!(at(0.0, 60.0), "X0: linke Kante");
        assert_eq!(at(-60.0, 0.0), "X0: rechte Kante");
        assert_eq!(at(-30.0, 30.0), "X0: Mitte vom Rohteil");
        assert_eq!(at(-2.5, 57.5), "X0: 2,5 mm rechts von: linke Kante");
        assert_eq!(at(3.0, 63.0), "X0: 3 mm links von: linke Kante");
        assert_eq!(at(-58.0, 2.0), "X0: 2 mm links von: rechte Kante");
        assert_eq!(at(-63.0, -3.0), "X0: 3 mm rechts von: rechte Kante");
        assert_eq!(mm(-0.001), "0");
        assert_eq!(mm(-1.25), "−1,25");
    }
}

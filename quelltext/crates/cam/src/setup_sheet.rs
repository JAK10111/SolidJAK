//! Setup sheet (`Einrichteblatt`): a printable HTML page with the setup, the tools and the
//! operations, in German. 28: je Setup eine Seite mit Bildern der Spannung und Kästchen zum
//! Abhaken, darunter die genauen Werte.

use crate::fmt::xyz;
use crate::program::{Computed, NcProgram};
use crate::sheet_drawing::{Scene, esc};
use crate::surface::TriMesh;
use crate::time;

fn mm(v: f64) -> String {
    format!("{} mm", crate::checklist::mm(v))
}

/// One setup on the sheet.
pub struct Sheet<'a> {
    pub program: &'a NcProgram,
    pub computed: &'a Computed,
    /// The model in the setup's work coordinates, for the pictures.
    pub model: Option<&'a TriMesh>,
    /// Why there is no G-code for this setup yet.
    pub locked: Option<String>,
}

const STYLE: &str = "\
:root{color-scheme:light}*{box-sizing:border-box}\
body{font:14px/1.45 system-ui,-apple-system,sans-serif;margin:0 auto;padding:24px;max-width:1000px;color:#111;background:#fff}\
h1{font-size:23px;margin:0}h2{font-size:15px;margin:18px 0 6px}\
.head{display:flex;justify-content:space-between;align-items:baseline;gap:16px;border-bottom:3px solid #2563c9;padding-bottom:8px}\
.of{font-weight:600;color:#2563c9;white-space:nowrap}.sub{color:#444;margin:6px 0 12px}\
.hold{display:grid;grid-template-columns:3fr 2fr;gap:14px;align-items:start}.two{display:grid;grid-template-columns:1fr 1fr;gap:14px;margin-top:12px}\
figure{margin:0;border:1px solid #c4ccd6;border-radius:8px;padding:8px;text-align:center;break-inside:avoid}\
figcaption{font-size:12.5px;color:#444;margin-top:4px}svg{width:100%;height:auto;max-height:340px;display:block;margin:auto}\
svg text{font:600 13px system-ui,-apple-system,sans-serif;paint-order:stroke;stroke:#fff;stroke-width:3px;stroke-linejoin:round}\
.say h3{font-size:13.5px;margin:0 0 2px;color:#2563c9}.say div{margin-bottom:9px}.say p{margin:0}.say .look h3,.warn{color:#a40000}\
.tick{display:flex;flex-wrap:wrap;gap:10px;margin:14px 0}\
.tick label{flex:1 1 200px;display:flex;gap:10px;align-items:center;border:2px solid #111;border-radius:8px;padding:9px 12px;font-weight:600;font-size:15px}\
input{width:22px;height:22px;margin:0;flex:none}\
table{border-collapse:collapse;width:100%}th,td{border:1px solid #b5bdc7;padding:4px 8px;text-align:left;vertical-align:top}\
th{background:#eef3fb}tr{break-inside:avoid}td.box{text-align:center;width:44px}.locked{border:2px solid #a40000;border-radius:8px;padding:8px 12px;color:#a40000;font-weight:600}\
.exact{break-before:page}.setup+.setup{break-before:page;margin-top:48px}.exact th:first-child{width:38%}.exact .wide th:first-child{width:auto}\
.print{font:600 14px system-ui,sans-serif;padding:8px 18px;border:0;border-radius:8px;background:#2563c9;color:#fff;cursor:pointer}\
@page{size:A4;margin:11mm}@media print{body{padding:1px;max-width:none;font-size:12.5px;-webkit-print-color-adjust:exact;print-color-adjust:exact}\
.print{display:none}.setup+.setup{margin-top:0}svg{max-height:250px}}\
@media(max-width:700px){.hold,.two{grid-template-columns:1fr}}";

/// The page for `sheets`, the setups in the order they are milled.
pub fn html(sheets: &[Sheet]) -> String {
    let title = sheets.first().map_or_else(String::new, |s| name(s.program));
    let mut h = format!(
        "<!DOCTYPE html>\n<html lang=\"de\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>Einrichteblatt {title}</title><style>{STYLE}</style></head><body>\
         <p style=\"text-align:right;margin:0 0 8px\"><button class=\"print\" onclick=\"print()\">Drucken</button></p>"
    );
    for (i, s) in sheets.iter().enumerate() {
        h.push_str("<section class=\"setup\">");
        first_page(&mut h, s, i, sheets.len());
        exact(&mut h, s);
        h.push_str("</section>");
    }
    h.push_str("<p>Erstellt mit Solid JAK. Programm vor dem ersten Lauf in der Mach4-Vorschau prüfen und mit Z in der Luft testen.</p>");
    h.push_str("</body></html>\n");
    h
}

/// „1001 Halteplatte“, escaped.
fn name(program: &NcProgram) -> String {
    esc(format!("{} {}", program.number, program.name).trim())
}

fn placed(program: &NcProgram) -> Option<(crate::fixture::Placement, crate::fixture::Vise)> {
    let f = program.setup.fixture.as_ref()?;
    let v = f.vise()?;
    let table = program.machine.table();
    Some((crate::fixture::place(&v, f, program.setup.stock.size(), table), v))
}

/// What to do at the machine: pictures, words, tools and the boxes to tick.
fn first_page(h: &mut String, sheet: &Sheet, index: usize, count: usize) {
    let Sheet { program, computed, .. } = sheet;
    let s = &program.setup;
    let of = if count > 1 { format!("Setup {} von {count}: {}", index + 1, esc(&s.name)) } else { esc(&s.name) };
    h.push_str(&format!("<div class=\"head\"><h1>Einrichteblatt: {}</h1><span class=\"of\">{of}</span></div>", name(program)));
    let (total, _) = time::estimate(program, computed, &crate::post::mach4::Mach4Options::default());
    h.push_str(&format!("<p class=\"sub\">{} · Bearbeitungszeit etwa {}", esc(&program.machine.name), time::format(total.seconds)));
    if !program.comment.is_empty() {
        h.push_str(&format!("<br>{}", esc(&program.comment)));
    }
    h.push_str("</p>");
    if let Some(why) = &sheet.locked {
        h.push_str(&format!("<p class=\"locked\">Für dieses Setup gibt es noch keinen G-Code: {}</p>", esc(why)));
    }
    let deepest = computed.sections.iter().filter(|s| s.cuts() && s.min_z.is_finite()).map(|s| s.min_z).min_by(f64::total_cmp);
    let place = placed(program);
    let scene = Scene::new(s, place.as_ref().map(|(p, v)| (p, v)), computed.sunk, deepest, sheet.model);
    let figure = |svg: String, text: &str| format!("<figure>{svg}<figcaption>{text}</figcaption></figure>");
    h.push_str("<div class=\"hold\">");
    h.push_str(&figure(scene.side(), "Von der Seite gesehen: links ist vorne, wo du stehst"));
    h.push_str("<div class=\"say\">");
    for p in crate::checklist::points(program, computed).iter().filter(|p| p.title != "Werkzeuge") {
        let lines: Vec<String> = p.lines.iter().map(|l| esc(l)).collect();
        h.push_str(&format!("<div{}><h3>{}</h3><p>{}</p></div>", if p.attention { " class=\"look\"" } else { "" }, p.title, lines.join("<br>")));
    }
    h.push_str("</div></div><div class=\"two\">");
    h.push_str(&figure(scene.top(), "Von oben: unten ist vorne, der rote Punkt ist der Nullpunkt"));
    h.push_str(&match scene.part() {
        Some(svg) => figure(svg, "So liegt das fertige Teil im Rohteil (gestrichelt)"),
        None => "<figure><figcaption>Kein Bild vom Teil: im Setup ist kein Modell ausgewählt</figcaption></figure>".into(),
    });
    h.push_str("</div><h2>Werkzeuge</h2><table><tr><th>Nr.</th><th>Werkzeug</th><th>Wofür</th><th>Aus dem Halter</th><th>Tiefster Punkt</th><th>Drin</th></tr>");
    let cutting = || computed.sections.iter().filter(|s| s.cuts());
    let mut seen = Vec::new();
    for sec in cutting() {
        let t = &sec.tool;
        if seen.contains(&t.number) {
            continue;
        }
        seen.push(t.number);
        let mut jobs: Vec<String> = Vec::new();
        for o in cutting().filter(|o| o.tool.number == t.number) {
            // Bei mehreren gleichen Teilen heißt jede Bearbeitung je Teil gleich.
            let name = if s.laid_out().is_some() { crate::multi::without_part(&o.name) } else { &o.name };
            if jobs.iter().all(|j| *j != esc(name)) {
                jobs.push(esc(name));
            }
        }
        let low = cutting().filter(|o| o.tool.number == t.number).map(|o| o.min_z).fold(f64::INFINITY, f64::min);
        h.push_str(&format!(
            "<tr><td><b>T{}</b></td><td>{}</td><td>{}</td><td>{}</td><td>Z {}</td><td class=\"box\"><input type=\"checkbox\" aria-label=\"T{} ist drin\"></td></tr>",
            t.number,
            crate::checklist::tool(t),
            jobs.join(", "),
            mm(t.stickout),
            crate::checklist::mm(low),
            t.number
        ));
    }
    h.push_str("</table><div class=\"tick\">");
    for tick in ["Gespannt", "Nullpunkt gesetzt", "Werkzeuge drin"] {
        h.push_str(&format!("<label><input type=\"checkbox\">{tick}</label>"));
    }
    h.push_str("</div>");
    if !computed.warnings.is_empty() {
        h.push_str("<h2 class=\"warn\">Warnungen</h2><ul class=\"warn\">");
        for w in &computed.warnings {
            h.push_str(&format!("<li>{}</li>", esc(w)));
        }
        h.push_str("</ul>");
    }
}

/// Every number of the setup, to look something up.
fn exact(h: &mut String, sheet: &Sheet) {
    let Sheet { program, computed, .. } = sheet;
    let s = &program.setup;
    let m = &program.machine;
    let size = s.stock.size();
    // A4: Zeiten aus dem G-Code mit Beschleunigung.
    let (total, per) = time::estimate(program, computed, &crate::post::mach4::Mach4Options::default());
    h.push_str(&format!("<div class=\"exact\"><h2>Genaue Werte: {}</h2><table>", esc(&s.name)));
    let rows = [
        ("Setup", esc(&s.name)),
        ("Ausrichtung", esc(&s.orientation.label())),
        ("Maschine", esc(&m.name)),
        ("Nullpunkt", format!("G{}", s.wcs)),
        ("Material", s.material.map_or("nicht angegeben", crate::Material::label).to_string()),
        ("Rohteil (X × Y × Z)", format!("{} × {} × {}", mm(size[0]), mm(size[1]), mm(size[2]))),
        ("Mehrere gleiche Teile", crate::multi::point(s).map_or("nein".to_string(), |p| esc(&p.lines.join(". ")))),
        ("Rohteil von", format!("X{} Y{} Z{}", xyz(s.stock.min[0]), xyz(s.stock.min[1]), xyz(s.stock.min[2]))),
        ("Rohteil bis", format!("X{} Y{} Z{}", xyz(s.stock.max[0]), xyz(s.stock.max[1]), xyz(s.stock.max[2]))),
        ("Sicherheitshöhe", format!("Z{}", xyz(s.clearance))),
        ("Rückzugshöhe", format!("Z{}", xyz(s.retract))),
        ("Werkzeugwechsel", m.tool_change.label().to_string()),
        ("Bearbeitungszeit (geschätzt)", time::format(total.seconds)),
    ];
    for (k, v) in rows {
        h.push_str(&format!("<tr><th>{k}</th><td>{v}</td></tr>"));
    }
    h.push_str("</table>");

    // 9: Spannmittel – so an der Maschine aufbauen.
    if let Some(f) = &s.fixture
        && let Some((p, v)) = placed(program)
    {
        h.push_str("<h2>Spannmittel</h2><table>");
        let mid = if f.x.is_none() && f.y.is_none() { " (Tischmitte)" } else { "" };
        let rows = [
            ("Schraubstock", format!("{} – feste Backe hinten, lose Backe vorne", esc(&v.name))),
            ("X: linke Tischkante → Schraubstock links", format!("{}{mid}", mm(p.x))),
            ("Y: vordere Tischkante → Schraubstock vorne", format!("{}{mid}", mm(p.y))),
            ("Rohteil", format!("an der festen Backe, {} längs der Backen verschoben", mm(f.shift_x))),
            ("Distanzblöcke (ab Spannboden)", if p.parallels > 0.05 { mm(p.parallels) } else { "keine (auf dem Spannboden)".into() }),
            ("Gespannt (in den Backen)", mm(p.clamped)),
            ("Überstand über den Backen", mm(p.overhang)),
            ("Backen offen", mm(p.open)),
        ];
        for (k, val) in rows {
            h.push_str(&format!("<tr><th>{k}</th><td>{val}</td></tr>"));
        }
        // 17: weitere Schraubstöcke in der Linie.
        if p.vises.len() > 1 {
            let wid = v.max[1] - v.min[1];
            for (i, o) in p.vises.iter().enumerate().skip(1) {
                let (x, y) = (o[0] + v.min[1], o[1] - v.max[0]);
                h.push_str(&format!(
                    "<tr><th>Schraubstock {}: linke Tischkante / vordere Tischkante</th><td>{} / {} (Abstand zum vorigen {})</td></tr>",
                    i + 1,
                    mm(x),
                    mm(y),
                    mm(o[0] - p.vises[i - 1][0] - wid)
                ));
            }
        }
        h.push_str("</table>");
        for w in &p.warnings {
            h.push_str(&format!("<p class=\"warn\">⚠ {}</p>", esc(w)));
        }
    }

    h.push_str("<h2>Werkzeuge</h2><table class=\"wide\"><tr><th>T</th><th>Typ</th><th>Beschreibung</th><th>Ø</th><th>Eckradius</th><th>Ausspannlänge</th><th>Halter</th><th>Min. Z</th></tr>");
    let mut seen = Vec::new();
    for sec in &computed.sections {
        if seen.contains(&sec.tool.number) {
            continue;
        }
        seen.push(sec.tool.number);
        let zmin = computed.sections.iter().filter(|o| o.tool.number == sec.tool.number).map(|o| o.min_z).fold(f64::INFINITY, f64::min);
        let t = &sec.tool;
        h.push_str(&format!(
            "<tr><td>T{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>Z{}</td></tr>",
            t.number,
            t.kind.label(),
            esc(&t.description),
            mm(t.diameter),
            mm(t.corner_radius),
            mm(t.stickout),
            esc(&t.holder),
            xyz(zmin)
        ));
    }
    h.push_str("</table>");

    h.push_str("<h2>Bearbeitungen</h2><table class=\"wide\"><tr><th>#</th><th>Name</th><th>Strategie</th><th>Werkzeug</th><th>Drehzahl</th><th>Min. Z</th><th>Zeit</th></tr>");
    for (i, sec) in computed.sections.iter().enumerate() {
        let e = per.get(i).copied().unwrap_or_default();
        h.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>T{}</td><td>{} U/min</td><td>Z{}</td><td>{}</td></tr>",
            i + 1,
            esc(&sec.name),
            sec.kind,
            sec.tool.number,
            sec.spindle_rpm,
            xyz(sec.min_z),
            time::format(e.seconds)
        ));
    }
    h.push_str("</table>");
    h.push_str("</div>");
}

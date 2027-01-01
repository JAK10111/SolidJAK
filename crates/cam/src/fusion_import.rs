//! Import of a tool library exported from Fusion (Fertigen → Werkzeugbibliothek → Bibliothek
//! exportieren, JSON).
//!
//! The field names (`type`, `geometry.DC`, `post-process.number`, `start-values.presets` …)
//! follow Fusion's tool library JSON as far as known; it is not yet checked against a file
//! exported by JAK's Fusion. Unknown tool types are skipped and reported, never guessed.

use crate::json::{self, Value};
use crate::tool::{Coolant, CuttingData, Preset, Tool, ToolKind, ToolLibrary, ToolMaterial};

/// The result of an import: the tools read, and notes on what was skipped or assumed.
#[derive(Clone, Debug, Default)]
pub struct Imported {
    pub library: ToolLibrary,
    pub notes: Vec<String>,
}

fn kind(t: &str) -> Option<ToolKind> {
    Some(match t.to_ascii_lowercase().as_str() {
        "flat end mill" => ToolKind::FlatEndMill,
        "ball end mill" => ToolKind::BallEndMill,
        "bull nose end mill" | "radius mill" => ToolKind::BullNoseEndMill,
        "drill" => ToolKind::Drill,
        "counter sink" | "countersink" => ToolKind::Countersink,
        "chamfer mill" | "spot drill" => ToolKind::ChamferMill,
        "face mill" => ToolKind::FaceMill,
        _ => return None,
    })
}

pub fn import(text: &str, name: &str) -> Result<Imported, String> {
    let root = json::parse(text)?;
    let list = match root.get("data") {
        Some(d) => d.arr(),
        None => root.arr(),
    };
    if list.is_empty() {
        return Err("Keine Werkzeuge in der Datei gefunden (Fusion-Werkzeugbibliothek als JSON exportieren)".into());
    }
    let mut out = Imported { library: ToolLibrary { name: name.into(), tools: Vec::new(), holders: Vec::new() }, notes: Vec::new() };
    let mut next_free = 1;
    for (i, t) in list.iter().enumerate() {
        let ty = t.get("type").and_then(Value::str).unwrap_or("");
        if matches!(ty, "holder" | "probe") {
            continue;
        }
        let desc = t.get("description").and_then(Value::str).unwrap_or("").to_string();
        let Some(kind) = kind(ty) else {
            out.notes.push(format!("Werkzeug {} „{desc}“: Typ „{ty}“ wird noch nicht unterstützt, übersprungen", i + 1));
            continue;
        };
        let inch = t.get("unit").and_then(Value::str).is_some_and(|u| u.to_ascii_lowercase().starts_with("inch"));
        let k = if inch { 25.4 } else { 1.0 };
        let g = |key: &str| t.path(&format!("geometry.{key}")).and_then(Value::num);
        let Some(d) = g("DC") else {
            out.notes.push(format!("Werkzeug {} „{desc}“: kein Durchmesser (DC), übersprungen", i + 1));
            continue;
        };
        let d = d * k;
        let pp = |key: &str| t.path(&format!("post-process.{key}")).and_then(Value::num).map(|v| v as u32);
        let number = match pp("number") {
            Some(n) if n > 0 => n,
            _ => {
                while out.library.get(next_free).is_some() {
                    next_free += 1;
                }
                out.notes.push(format!("„{desc}“ hatte keine Werkzeugnummer, bekommt T{next_free}"));
                next_free
            }
        };
        if out.library.get(number).is_some() {
            out.notes.push(format!("T{number} kommt doppelt vor, „{desc}“ ersetzt das frühere"));
        }
        let material = match t.get("BMC").and_then(Value::str).unwrap_or("").to_ascii_lowercase().as_str() {
            "hss" => ToolMaterial::Hss,
            _ => ToolMaterial::Carbide,
        };
        let mut corner_radius = g("RE").unwrap_or(0.0) * k;
        if kind == ToolKind::BallEndMill {
            corner_radius = d / 2.0;
        }
        let tip_angle = match kind {
            ToolKind::Drill | ToolKind::Countersink => g("SIG").unwrap_or(if kind == ToolKind::Drill { 118.0 } else { 90.0 }),
            // Fusion gives a chamfer mill's taper as the half angle (TA); not yet checked.
            ToolKind::ChamferMill => g("TA").map(|a| a * 2.0).or(g("SIG")).unwrap_or(90.0),
            _ => 0.0,
        };
        let flute_length = g("LCF").map(|v| v * k).unwrap_or(d * 2.0);
        let stickout = g("LB").or(g("OAL")).map(|v| v * k).unwrap_or(flute_length + d);
        let presets: Vec<Preset> = t
            .path("start-values.presets")
            .map(Value::arr)
            .unwrap_or(&[])
            .iter()
            .enumerate()
            .map(|(j, p)| {
                let f = |key: &str| p.get(key).and_then(Value::num);
                let feed = f("v_f").map(|v| v * k).unwrap_or(0.0);
                Preset {
                    name: p.get("name").and_then(Value::str).map(str::to_string).unwrap_or_else(|| format!("Vorlage {}", j + 1)),
                    cutting: CuttingData {
                        spindle_rpm: f("n").unwrap_or(0.0),
                        feed,
                        plunge_feed: f("v_f_plunge").map(|v| v * k).unwrap_or(feed / 3.0),
                        stepdown: f("stepdown").map(|v| v * k).unwrap_or(d * 0.1),
                        stepover: f("stepover").map(|v| (v * k / d).clamp(0.01, 1.0)).unwrap_or(0.4),
                    },
                }
            })
            .filter(|p| p.cutting.spindle_rpm > 0.0 && p.cutting.feed > 0.0)
            .collect();
        let cutting = match presets.first() {
            Some(p) => p.cutting.clone(),
            None => {
                out.notes.push(format!("T{number} „{desc}“: keine Schnittdaten, bitte eintragen"));
                CuttingData { spindle_rpm: 0.0, feed: 0.0, plunge_feed: 0.0, stepdown: d * 0.1, stepover: 0.4 }
            }
        };
        let coolant =
            match t.path("start-values.presets").map(Value::arr).and_then(|a| a.first()).and_then(|p| p.get("tool-coolant")).and_then(Value::str) {
                Some("disabled") => Coolant::Off,
                Some("mist") => Coolant::Mist,
                _ => Coolant::Flood,
            };
        let holder = t.path("holder.description").and_then(Value::str).unwrap_or("").to_string();
        let vendor = [t.get("vendor").and_then(Value::str), t.get("product-id").and_then(Value::str)]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        out.library.put(Tool {
            number,
            kind,
            description: if desc.is_empty() { format!("{} Ø{}", kind.label(), crate::fmt::xyz(d).trim_end_matches('.')) } else { desc },
            diameter: d,
            corner_radius,
            tip_angle,
            tip_width: 0.0,
            flutes: g("NOF").map(|v| v as u32).unwrap_or(2),
            flute_length,
            stickout,
            shank_diameter: g("SFDM").map(|v| v * k).unwrap_or(d),
            material,
            holder,
            holder_shape: None,
            overall_length: g("OAL").map(|v| v * k).unwrap_or(0.0),
            shoulder_length: g("shoulder-length").map(|v| v * k).unwrap_or(0.0),
            length_offset: pp("length-offset").filter(|v| *v > 0).unwrap_or(number),
            diameter_offset: pp("diameter-offset").filter(|v| *v > 0).unwrap_or(number),
            vendor,
            coolant,
            cutting,
            presets,
        });
    }
    if out.library.tools.is_empty() {
        return Err("Keines der Werkzeuge konnte übernommen werden".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"data":[
      {"type":"flat end mill","description":"VHM 3S 8mm","unit":"millimeters","BMC":"carbide","vendor":"Acme","product-id":"E8",
       "geometry":{"DC":8,"NOF":3,"LCF":20,"LB":32,"OAL":60,"SFDM":8,"RE":0},
       "post-process":{"number":3,"length-offset":3,"diameter-offset":3},
       "holder":{"description":"BT30 ER32"},
       "start-values":{"presets":[{"name":"Alu","n":4000,"v_f":800,"v_f_plunge":200,"stepdown":2,"stepover":3.2,"tool-coolant":"flood"},
                                  {"name":"Stahl","n":3000,"v_f":270}]}},
      {"type":"drill","description":"Bohrer 1/4","unit":"inches","BMC":"hss","geometry":{"DC":0.25,"SIG":135,"LCF":2},
       "post-process":{"number":0},"start-values":{"presets":[]}},
      {"type":"holder","description":"nur Halter"},
      {"type":"thread mill","description":"Gewinde","geometry":{"DC":6}}
    ]}"#;

    #[test]
    fn imports_fusion_library() {
        let r = import(SAMPLE, "Fusion").unwrap();
        let lib = &r.library;
        assert_eq!(lib.tools.len(), 2);
        let t3 = lib.get(3).unwrap();
        assert_eq!(t3.kind, ToolKind::FlatEndMill);
        assert_eq!(t3.flutes, 3);
        assert_eq!(t3.stickout, 32.0);
        assert_eq!(t3.holder, "BT30 ER32");
        assert_eq!(t3.vendor, "Acme E8");
        assert_eq!(t3.presets.len(), 2);
        assert_eq!(t3.cutting.spindle_rpm, 4000.0);
        assert!((t3.cutting.stepover - 0.4).abs() < 1e-9);
        assert_eq!(t3.cutting_for(Some("stahl")).unwrap().feed, 270.0);
        // Inches converted, missing number gets the first free one.
        let d = lib.get(1).unwrap();
        assert!((d.diameter - 6.35).abs() < 1e-9);
        assert_eq!(d.tip_angle, 135.0);
        assert_eq!(d.material, ToolMaterial::Hss);
        assert!(r.notes.iter().any(|n| n.contains("thread mill")));
        assert!(r.notes.iter().any(|n| n.contains("keine Schnittdaten")));
    }
}

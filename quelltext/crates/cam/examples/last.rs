//! 29: Laufzeit, Luftanteil und Last der Probeteile (Vergleich zwischen Fassungen).
#[path = "../tests/common/mod.rs"]
mod common;
#[path = "../tests/common/teile.rs"]
mod teile;

fn main() {
    let only: Vec<String> = std::env::args().skip(1).collect();
    for (name, d, sd, so) in teile::FAELLE {
        let id = format!("{name}-{d}");
        if !only.is_empty() && !only.iter().any(|o| id.contains(o.as_str())) {
            continue;
        }
        let t0 = std::time::Instant::now();
        let r = teile::rechnen(name, *d, *sd, *so);
        println!("{id:<18} {}  ({:.1} s Rechnen)", r.zeile(), t0.elapsed().as_secs_f64());
        for w in &r.warnings {
            println!("    {w}");
        }
    }
}

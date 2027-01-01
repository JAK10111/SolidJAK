//! Solid JAK Stufe A4: Bearbeitungszeit mit Beschleunigung (JAKs Mach4: X/Y 300, Z 80 mm/s²),
//! an Fällen, die sich von Hand nachrechnen lassen.

use solidjak_cam::ncread::read;
use solidjak_cam::time::durations;
use solidjak_cam::*;

fn secs(m: &Machine, g: &str) -> f64 {
    let home = |_| [0.0, 0.0, 50.0];
    let run = read(g, [0.0, 0.0, 0.0], &home).unwrap();
    durations(m, &run).iter().sum()
}

#[test]
fn straight_line_accelerates_and_brakes() {
    // 300 mm mit 3000 mm/min = 50 mm/s, a = 300 mm/s²: t = L/v + v/a = 6 + 1/6 s.
    let m = Machine::jak_mill();
    let t = secs(&m, "G1 X300. F3000.\n");
    assert!((t - (6.0 + 50.0 / 300.0)).abs() < 1e-6, "{t}");
    // In 100 geraden Stücken genauso schnell (keine Ecken).
    let mut g = String::new();
    for i in 1..=100 {
        g.push_str(&format!("G1 X{}. F3000.\n", i * 3));
    }
    assert!((secs(&m, &g) - t).abs() < 1e-6);
    // Ohne Beschleunigung (wie früher): 6 s.
    let mut m0 = m.clone();
    m0.accel = None;
    assert!((secs(&m0, "G1 X300. F3000.\n") - 6.0).abs() < 1e-6);
}

#[test]
fn z_is_slower_to_accelerate() {
    // 100 mm Z mit 1200 mm/min = 20 mm/s, a = 80 mm/s²: t = 5 + 0,25 s.
    let m = Machine::jak_mill();
    let t = secs(&m, "G1 Z-100. F1200.\n");
    assert!((t - 5.25).abs() < 1e-6, "{t}");
}

#[test]
fn sharp_corners_cost_time() {
    // Ein 10-mm-Quadrat mit F3000: an jeder 90°-Ecke fast Stillstand.
    let m = Machine::jak_mill();
    let g = "G1 X10. F3000.\nY10.\nX0.\nY0.\n";
    let t = secs(&m, g);
    let plain = 40.0 / 50.0;
    assert!(t > 1.5 * plain, "{t} s gegen {plain} s ohne Beschleunigung");
    // Rechnung: jede 10-mm-Seite von/bis Eckgeschwindigkeit vj, a = 300.
    let sh = (0.5_f64).sqrt();
    let vj = (300.0 * solidjak_cam::time::JUNCTION_DEVIATION * sh / (1.0 - sh)).sqrt();
    // Auf 10 mm wird die volle Geschwindigkeit 50 mm/s kurz erreicht (Trapez).
    let side = |vi: f64, vo: f64| {
        let (a, v) = (300.0, 50.0);
        let d1 = (v * v - vi * vi) / (2.0 * a);
        let d3 = (v * v - vo * vo) / (2.0 * a);
        assert!(d1 + d3 < 10.0);
        (v - vi) / a + (v - vo) / a + (10.0 - d1 - d3) / v
    };
    let expect = side(0.0, vj) + 2.0 * side(vj, vj) + side(vj, 0.0);
    assert!((t - expect).abs() < 1e-6, "{t} vs {expect}");
}

#[test]
fn small_arcs_are_slow() {
    // Vollkreis R1 als zwei Halbkreise mit F3000: höchstens sqrt(a·r) = sqrt(300) ≈ 17,3 mm/s.
    let m = Machine::jak_mill();
    let t = secs(&m, "G91.1\nG0 X1.\nG3 X-1. Y0. I-1. J0. F3000.\nG3 X1. Y0. I1. J0.\n");
    let circle = 2.0 * std::f64::consts::PI;
    assert!(t > circle / 300_f64.sqrt(), "{t}");
}

#[test]
fn rapids_use_each_axis_speed_and_stop() {
    // G0 300 mm in X: Eilgang X 3000 mm/min, a 300: 6 + 1/6 s.
    let m = Machine::jak_mill();
    assert!((secs(&m, "G0 X300.\n") - (6.0 + 1.0 / 6.0)).abs() < 1e-6);
}

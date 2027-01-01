//! Toolpath strategies: facing and drilling (phase 1), 2D contour, 2D pocket, slot, bore
//! milling and 2D chamfer (phase 3, first part).

pub mod adaptive3d;
pub mod drilling;
pub mod facing;
pub mod mill2d;
pub mod mill3d;
pub mod deburr;
pub mod corner;

use crate::geom2d::{P2, Path2, Seg, dist};
use crate::toolpath::Toolpath;

/// Z levels from `top` down to `bottom`, no step larger than `step`, the last one exactly at
/// `bottom`, all steps equal.
pub fn levels(top: f64, bottom: f64, step: f64) -> Vec<f64> {
    let depth = top - bottom;
    if depth <= 1e-9 {
        return Vec::new();
    }
    let n = if step > 0.0 { (depth / step - 1e-9).ceil().max(1.0) as usize } else { 1 };
    (1..=n).map(|i| if i == n { bottom } else { top - depth * i as f64 / n as f64 }).collect()
}

/// Most passes a ramp may take; more means the ramp angle or the path is far too small.
const MAX_RAMP_PASSES: usize = 2000;

/// Follows `path` at constant `z`; the tool stands at the path's start.
pub fn follow(tp: &mut Toolpath, path: &Path2, z: f64, feed: f64) {
    for s in &path.segs {
        match *s {
            Seg::Line { to } => tp.line([to[0], to[1], z], feed),
            Seg::Arc { to, center, cw } => tp.arc([to[0], to[1], z], center, cw, feed),
        }
    }
}

/// Goes down from `z_from` to `z_to` along the closed `path` (helix-like, as many laps as the
/// ramp angle needs) and ends at the path's start at `z_to`. The tool stands at the start at
/// `z_from`.
pub fn ramp_closed(tp: &mut Toolpath, path: &Path2, z_from: f64, z_to: f64, angle_deg: f64, feed: f64) -> Result<(), String> {
    let depth = z_from - z_to;
    if depth <= 1e-9 {
        return Ok(());
    }
    let lens = path.seg_lengths();
    let total: f64 = lens.iter().sum();
    if total < 1e-6 {
        tp.line([path.start[0], path.start[1], z_to], feed);
        return Ok(());
    }
    let per_lap = total * ramp_slope(angle_deg)?;
    let laps = (depth / per_lap - 1e-9).ceil().max(1.0);
    if laps > MAX_RAMP_PASSES as f64 {
        return Err(format!("Rampe bräuchte über {MAX_RAMP_PASSES} Umläufe, Rampenwinkel größer wählen"));
    }
    let laps = laps as usize;
    let all = total * laps as f64;
    let mut done = 0.0;
    for _ in 0..laps {
        for (s, l) in path.segs.iter().zip(&lens) {
            done += l;
            let z = z_from - depth * (done / all).min(1.0);
            match *s {
                Seg::Line { to } => tp.line([to[0], to[1], z], feed),
                Seg::Arc { to, center, cw } => tp.arc([to[0], to[1], z], center, cw, feed),
            }
        }
    }
    Ok(())
}

/// Goes down from `z_from` to `z_to` zig-zagging along the line `a`–`b`. The tool stands at
/// `a` at `z_from`; returns the end it stops at (at `z_to`).
pub fn ramp_line(tp: &mut Toolpath, a: P2, b: P2, z_from: f64, z_to: f64, angle_deg: f64, feed: f64) -> Result<P2, String> {
    let depth = z_from - z_to;
    if depth <= 1e-9 {
        return Ok(a);
    }
    let l = dist(a, b);
    if l < 1e-6 {
        tp.line([a[0], a[1], z_to], feed);
        return Ok(a);
    }
    let per_pass = l * ramp_slope(angle_deg)?;
    let passes = (depth / per_pass - 1e-9).ceil().max(1.0);
    if passes > MAX_RAMP_PASSES as f64 {
        return Err(format!("Rampe bräuchte über {MAX_RAMP_PASSES} Wege, Rampenwinkel größer wählen"));
    }
    let passes = passes as usize;
    let mut at = a;
    for i in 1..=passes {
        let next = if at == a { b } else { a };
        let z = z_from - depth * i as f64 / passes as f64;
        tp.line([next[0], next[1], z], feed);
        at = next;
    }
    Ok(at)
}

fn ramp_slope(angle_deg: f64) -> Result<f64, String> {
    if !angle_deg.is_finite() || !(0.1..=45.0).contains(&angle_deg) {
        return Err("Rampenwinkel muss zwischen 0,1° und 45° liegen".into());
    }
    Ok(angle_deg.to_radians().tan())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::toolpath::Move;

    #[test]
    fn even_levels() {
        assert_eq!(levels(0.0, -3.0, 1.0), vec![-1.0, -2.0, -3.0]);
        assert_eq!(levels(0.0, -2.5, 1.0), vec![-2.5 / 3.0, -5.0 / 3.0, -2.5]);
        assert_eq!(levels(0.0, -0.5, 1.0), vec![-0.5]);
        assert!(levels(0.0, 0.0, 1.0).is_empty());
    }

    #[test]
    fn ramps_keep_their_angle() {
        let path = Path2::circle([0.0, 0.0], 10.0, false);
        let mut tp = Toolpath::default();
        ramp_closed(&mut tp, &path, 0.0, -2.0, 2.0, 100.0).unwrap();
        // 62.8 mm per lap at 2° → 2.19 mm per lap: one lap.
        assert_eq!(tp.moves.len(), 2);
        assert!(matches!(tp.moves[1], Move::Arc { to: [10.0, 0.0, z], .. } if (z + 2.0).abs() < 1e-12));
        let mut tp = Toolpath::default();
        let end = ramp_line(&mut tp, [0.0, 0.0], [20.0, 0.0], 0.0, -1.0, 2.0, 100.0).unwrap();
        // 20 mm at 2° → 0.698 mm per pass: two passes, back at the start.
        assert_eq!(tp.moves.len(), 2);
        assert_eq!(end, [0.0, 0.0]);
        assert!(ramp_line(&mut Toolpath::default(), [0.0, 0.0], [1.0, 0.0], 0.0, -10.0, 0.1, 1.0).is_err());
        assert!(ramp_closed(&mut Toolpath::default(), &path, 0.0, -1.0, f64::NAN, 1.0).is_err());
    }
}

//! Facing (`Planen`): zig-zag passes along X over the whole stock, in even stepdowns.

use super::levels;
use crate::program::{FacingParams, Setup};
use crate::tool::Tool;
use crate::toolpath::Toolpath;

/// Y positions of the tool centre so the band [y − r, y + r] of every pass covers
/// [ymin, ymax] with passes at most `step` apart.
pub fn pass_centres(ymin: f64, ymax: f64, r: f64, step: f64) -> Vec<f64> {
    let first = ymin - r + step.min(2.0 * r);
    let last = ymax + r - step.min(2.0 * r);
    if last <= first {
        return vec![(ymin + ymax) / 2.0];
    }
    let n = ((last - first) / step - 1e-9).ceil().max(1.0) as usize;
    (0..=n).map(|i| first + (last - first) * i as f64 / n as f64).collect()
}

pub fn facing(s: &Setup, tool: &Tool, p: &FacingParams, feed: f64, plunge: f64, tool_stepdown: f64) -> Result<Toolpath, String> {
    if p.depth <= 0.0 || !p.depth.is_finite() {
        return Err("Planen: Abtragtiefe muss größer als 0 sein".into());
    }
    let stepover = p.stepover.unwrap_or(0.7);
    if !(0.05..=0.95).contains(&stepover) {
        return Err("Planen: seitliche Zustellung muss zwischen 5 % und 95 % liegen".into());
    }
    let stepdown = p.stepdown.unwrap_or(tool_stepdown);
    if !(stepdown > 0.0) {
        return Err("Planen: Zustellung muss größer als 0 sein".into());
    }
    let r = tool.radius();
    let top = p.top.unwrap_or(s.stock.top());
    let bottom = top - p.depth;
    let x0 = s.stock.min[0] - r - p.overrun;
    let x1 = s.stock.max[0] + r + p.overrun;
    let ys = pass_centres(s.stock.min[1], s.stock.max[1], r, stepover * tool.diameter);
    let (Some(&y_first), Some(&y_last)) = (ys.first(), ys.last()) else {
        return Err("Planen: keine Bahn berechnet".into());
    };
    let mut tp = Toolpath::default();
    tp.rapid([x0, y_first, s.clearance]);
    for z in levels(top, bottom, stepdown) {
        // Enter beside the stock, so the plunge is in air.
        tp.rapid([x0, y_first, s.retract]);
        tp.line([x0, y_first, z], plunge);
        let mut at_start = true;
        for (i, &y) in ys.iter().enumerate() {
            if i > 0 {
                let x = if at_start { x0 } else { x1 };
                tp.line([x, y, z], feed);
            }
            let x = if at_start { x1 } else { x0 };
            tp.line([x, y, z], feed);
            at_start = !at_start;
        }
        let end_x = if at_start { x0 } else { x1 };
        tp.rapid([end_x, y_last, s.retract]);
    }
    let last = tp.last_point().unwrap_or([x0, y_first, s.retract]);
    tp.rapid([last[0], last[1], s.clearance]);
    Ok(tp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passes_cover_the_stock() {
        for (w, d, so) in [(100.0, 10.0, 7.0), (30.0, 12.0, 8.4), (5.0, 12.0, 8.4), (123.4, 5.0, 2.0)] {
            let r: f64 = d / 2.0;
            let ys = pass_centres(0.0, w, r, so);
            // Every y in the stock is under some pass.
            let mut y = 0.0;
            while y <= w {
                assert!(ys.iter().any(|c| (y - c).abs() <= r + 1e-9), "y {y} uncovered for w {w}");
                y += 0.05;
            }
            for pair in ys.windows(2) {
                assert!(pair[1] - pair[0] <= so + 1e-9);
            }
        }
    }
}

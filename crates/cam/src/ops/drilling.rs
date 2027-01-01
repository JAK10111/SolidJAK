//! Drilling (`Bohren`): one drilling cycle per hole.

use crate::program::{DrillParams, Setup};
use crate::tool::Tool;
use crate::toolpath::{Move, Toolpath};

/// Visits holes nearest first, starting with the first given.
pub fn nearest_order(holes: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let mut left: Vec<[f64; 2]> = holes.to_vec();
    let mut out = Vec::with_capacity(holes.len());
    if left.is_empty() {
        return out;
    }
    let mut at = left.remove(0);
    out.push(at);
    while let Some((i, _)) = left.iter().enumerate().map(|(i, h)| (i, (h[0] - at[0]).hypot(h[1] - at[1]))).min_by(|a, b| a.1.total_cmp(&b.1)) {
        at = left.remove(i);
        out.push(at);
    }
    out
}

pub fn drilling(s: &Setup, tool: &Tool, p: &DrillParams, feed: f64, tool_peck: f64) -> Result<Toolpath, String> {
    if p.depth <= 0.0 || !p.depth.is_finite() {
        return Err("Bohren: Bohrtiefe muss größer als 0 sein".into());
    }
    let holes = if p.optimize_order { nearest_order(&p.holes) } else { p.holes.clone() };
    let (Some(first), Some(last)) = (holes.first().copied(), holes.last().copied()) else {
        return Err("Bohren: keine Bohrung ausgewählt".into());
    };
    let top = p.top.unwrap_or(s.stock.top());
    let bottom = top - p.depth - if p.tip_through { tool.point_length() + p.breakthrough.max(0.0) } else { 0.0 };
    let peck = p.peck.unwrap_or(tool_peck);
    let mut tp = Toolpath::default();
    tp.rapid([first[0], first[1], s.clearance]);
    for h in &holes {
        tp.moves.push(Move::Drill { x: h[0], y: h[1], retract: s.retract, top, bottom, peck, chip_back: p.chip_back, cycle: p.cycle, feed });
    }
    tp.rapid([last[0], last[1], s.clearance]);
    Ok(tp)
}

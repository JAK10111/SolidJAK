//! Toolpaths: the moves of one operation, in work coordinates.

pub type P3 = [f64; 3];

/// How a drilling cycle retracts between pecks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum DrillCycle {
    /// Straight to depth (G81).
    Simple,
    /// Chip breaking: back a little after each peck (G73).
    ChipBreak,
    /// Deep hole: out to the retract plane after each peck (G83).
    Deep,
}

impl DrillCycle {
    pub fn label(self) -> &'static str {
        match self {
            DrillCycle::Simple => "Bohren (G81)",
            DrillCycle::ChipBreak => "Spanbrechen (G73)",
            DrillCycle::Deep => "Tieflochbohren (G83)",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Move {
    Rapid(P3),
    Linear {
        to: P3,
        feed: f64,
    },
    /// An arc in the XY plane (G17) with optional Z change (helix); centre absolute.
    Arc {
        to: P3,
        center: [f64; 2],
        clockwise: bool,
        feed: f64,
    },
    /// One hole: from the current position (at `clearance` above the hole) drill to `bottom`.
    Drill {
        x: f64,
        y: f64,
        retract: f64,
        top: f64,
        bottom: f64,
        peck: f64,
        chip_back: f64,
        cycle: DrillCycle,
        feed: f64,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Toolpath {
    pub moves: Vec<Move>,
}

impl Toolpath {
    /// 27: the slowest feed of the path (infinite without a feed move).
    pub fn slowest_feed(&self) -> f64 {
        self.moves
            .iter()
            .filter_map(|m| match m {
                Move::Linear { feed, .. } | Move::Arc { feed, .. } | Move::Drill { feed, .. } => Some(*feed),
                Move::Rapid(_) => None,
            })
            .fold(f64::INFINITY, f64::min)
    }

    pub fn rapid(&mut self, p: P3) {
        self.moves.push(Move::Rapid(p));
    }

    pub fn line(&mut self, p: P3, feed: f64) {
        self.moves.push(Move::Linear { to: p, feed });
    }

    /// An XY arc (or helix if Z changes) from the current position to `to` around `center`.
    pub fn arc(&mut self, to: P3, center: [f64; 2], clockwise: bool, feed: f64) {
        self.moves.push(Move::Arc { to, center, clockwise, feed });
    }

    /// The end point of the last move, if it has one.
    pub fn last_point(&self) -> Option<P3> {
        self.moves.last().map(|m| match *m {
            Move::Rapid(p) => p,
            Move::Linear { to, .. } | Move::Arc { to, .. } => to,
            Move::Drill { x, y, retract, .. } => [x, y, retract],
        })
    }

    /// The deepest Z the tool reaches.
    pub fn min_z(&self) -> Option<f64> {
        self.moves
            .iter()
            .map(|m| match m {
                Move::Rapid(p) => p[2],
                Move::Linear { to, .. } | Move::Arc { to, .. } => to[2],
                Move::Drill { bottom, .. } => *bottom,
            })
            .reduce(f64::min)
    }

    /// Expands drilling cycles into plain moves (what Fusion writes without canned cycles,
    /// and what JAK's machine has run).
    pub fn expanded(&self) -> Toolpath {
        let mut out = Toolpath::default();
        for m in &self.moves {
            match *m {
                Move::Drill { x, y, retract, top, bottom, peck, chip_back, cycle, feed } => {
                    out.rapid([x, y, retract]);
                    let peck = if cycle == DrillCycle::Simple || peck <= 0.0 { top - bottom } else { peck };
                    let mut z = top;
                    loop {
                        let next = (z - peck).max(bottom);
                        out.line([x, y, next], feed);
                        z = next;
                        if z <= bottom + 1e-9 {
                            break;
                        }
                        match cycle {
                            DrillCycle::ChipBreak => out.rapid([x, y, z + chip_back]),
                            DrillCycle::Deep => {
                                out.rapid([x, y, retract]);
                                out.rapid([x, y, z + chip_back.max(DEEP_GAP)]);
                            }
                            DrillCycle::Simple => {}
                        }
                    }
                    out.rapid([x, y, retract]);
                }
                ref other => out.moves.push(other.clone()),
            }
        }
        out
    }

    /// 13: Fusion's „Vorschubhöhe“. The operations come down from the Rückzugshöhe at the plunge
    /// feed; with a lower `feed_z` the tool comes down in rapid to there and only then at the feed.
    /// Only straight down moves that start where a rapid left the tool at or above `retract` are
    /// split – ramps and helixes stay as they are. Drilling starts its feed (and pecks back to)
    /// `feed_z`, moving between holes at `retract` as before.
    pub fn with_feed_height(&self, retract: f64, feed_z: f64) -> Toolpath {
        if !(feed_z < retract - 1e-9) {
            return self.clone();
        }
        let mut out = Toolpath::default();
        let mut at: Option<P3> = None;
        let mut after_rapid = false;
        for m in &self.moves {
            match *m {
                Move::Linear { to, feed }
                    if after_rapid
                        && at.is_some_and(|a| {
                            a[2] >= retract - 1e-6 && a[2] > feed_z + 1e-9 && to[2] < a[2] - 1e-9 && (to[0] - a[0]).hypot(to[1] - a[1]) < 1e-6
                        }) =>
                {
                    let a = at.unwrap_or(to);
                    if to[2] >= feed_z - 1e-9 {
                        // Ends above the Vorschubhöhe: all of it in the air.
                        out.rapid(to);
                    } else {
                        out.rapid([a[0], a[1], feed_z]);
                        out.line(to, feed);
                    }
                }
                Move::Drill { x, y, retract: r, top, bottom, peck, chip_back, cycle, feed } if feed_z < r - 1e-9 && feed_z >= top - 1e-9 => {
                    out.rapid([x, y, r]);
                    out.moves.push(Move::Drill { x, y, retract: feed_z, top, bottom, peck, chip_back, cycle, feed });
                    out.rapid([x, y, r]);
                }
                ref other => out.moves.push(other.clone()),
            }
            after_rapid = matches!(m, Move::Rapid(_));
            at = out.last_point();
        }
        out
    }

    /// Path lengths (rapid, feed) in mm, starting from `start`.
    pub fn lengths(&self, start: P3) -> (f64, f64, Vec<(f64, f64)>) {
        let e = self.expanded();
        let mut at = start;
        let (mut rapid, mut cut) = (0.0, 0.0);
        let mut feeds = Vec::new();
        for m in &e.moves {
            match *m {
                Move::Rapid(p) => {
                    rapid += dist(at, p);
                    at = p;
                }
                Move::Linear { to, feed } => {
                    let l = dist(at, to);
                    cut += l;
                    feeds.push((l, feed));
                    at = to;
                }
                Move::Arc { to, center, feed, clockwise } => {
                    let l = arc_length(at, to, center, clockwise);
                    cut += l;
                    feeds.push((l, feed));
                    at = to;
                }
                // `expanded` leaves no drilling cycles; counted as nothing if one were left.
                Move::Drill { .. } => {}
            }
        }
        (rapid, cut, feeds)
    }
}

pub fn dist(a: P3, b: P3) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// 25: Whether an arc is so short (under 0,02 mm) that it is posted as a straight line. Rounded to
/// 0,001 mm its start and end can be the same point, or lie the wrong way round – the control
/// reads that as a full circle and would go once round at depth.
pub fn is_tiny_arc(from: P3, to: P3, c: [f64; 2], clockwise: bool) -> bool {
    let r = (from[0] - c[0]).hypot(from[1] - c[1]);
    let (a0, a1) = ((from[1] - c[1]).atan2(from[0] - c[0]), (to[1] - c[1]).atan2(to[0] - c[0]));
    let sweep = (if clockwise { a0 - a1 } else { a1 - a0 }).rem_euclid(std::f64::consts::TAU);
    r * if sweep < 1e-9 { std::f64::consts::TAU } else { sweep } < 0.02
}

/// 25: at least this far above the bottom of the hole (mm) the rapid back in ends when drilling
/// deep: with „Rückzug beim Spanbrechen“ 0 the drill would hit the bottom in rapid.
const DEEP_GAP: f64 = 0.1;

/// Length of an XY arc with linear Z (helix).
pub fn arc_length(from: P3, to: P3, c: [f64; 2], clockwise: bool) -> f64 {
    let r = ((from[0] - c[0]).powi(2) + (from[1] - c[1]).powi(2)).sqrt();
    let a0 = (from[1] - c[1]).atan2(from[0] - c[0]);
    let a1 = (to[1] - c[1]).atan2(to[0] - c[0]);
    let tau = std::f64::consts::TAU;
    let mut sweep = if clockwise { a0 - a1 } else { a1 - a0 };
    sweep = sweep.rem_euclid(tau);
    if sweep < 1e-12 {
        sweep = tau; // full circle
    }
    let planar = r * sweep;
    (planar.powi(2) + (to[2] - from[2]).powi(2)).sqrt()
}

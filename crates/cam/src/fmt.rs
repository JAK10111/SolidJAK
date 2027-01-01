//! Number formatting for G-code, in the style Fusion's Mach3/Mach4 post writes and JAK's
//! machine has run: three decimals, trailing zeros dropped, a whole number keeps its point
//! (`15.`, `-12.502`, `128.`).

/// Formats `v` with at most `decimals` places; integers end in a point.
pub fn num(v: f64, decimals: usize) -> String {
    let scale = 10f64.powi(decimals as i32);
    let mut r = (v * scale).round() / scale;
    if r == 0.0 {
        r = 0.0; // no "-0."
    }
    let s = format!("{r:.decimals$}");
    if !s.contains('.') {
        return format!("{s}.");
    }
    let t = s.trim_end_matches('0');
    t.to_string()
}

/// Coordinates with three decimals.
pub fn xyz(v: f64) -> String {
    num(v, 3)
}

/// Feed rates with at most one decimal.
pub fn feed(v: f64) -> String {
    num(v, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_fusion() {
        assert_eq!(xyz(15.0), "15.");
        assert_eq!(xyz(-12.502), "-12.502");
        assert_eq!(xyz(35.1710), "35.171");
        assert_eq!(xyz(-0.0001), "0.");
        assert_eq!(feed(128.0), "128.");
        assert_eq!(xyz(0.1), "0.1");
    }
}

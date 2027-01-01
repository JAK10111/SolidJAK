//! Post processors (`Postprozessor`). Phase 1: Mach4 (Mach3-compatible G-code).

pub mod mach4;

/// One posted file.
#[derive(Clone, Debug, PartialEq)]
pub struct NcFile {
    /// File name with extension, e.g. `1001_Konsole.tap`.
    pub name: String,
    pub content: String,
}

/// Comments as Fusion's Mach3/Mach4 post writes them: upper case, ASCII only, no brackets.
pub fn comment(text: &str) -> String {
    let mut s = String::new();
    for c in text.chars() {
        match c {
            'Ø' | 'ø' | '⌀' => s.push('D'),
            'ä' | 'Ä' => s.push_str("AE"),
            'ö' | 'Ö' => s.push_str("OE"),
            'ü' | 'Ü' => s.push_str("UE"),
            'ß' => s.push_str("SS"),
            '°' => s.push_str("DEG"),
            '×' => s.push('X'),
            '(' | '[' | '{' => s.push('<'),
            ')' | ']' | '}' => s.push('>'),
            c if c.is_ascii() && !c.is_ascii_control() => s.push(c.to_ascii_uppercase()),
            _ => s.push('_'),
        }
    }
    format!("({s})")
}

/// A file name from a program name: letters, digits, `-` and `_`.
pub fn file_stem(text: &str) -> String {
    let c = comment(text);
    let inner = &c[1..c.len() - 1];
    let s: String = inner.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    s.trim_matches('_').to_string()
}

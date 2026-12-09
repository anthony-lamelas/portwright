//! `pygments.console`: ANSI escape codes.

use crate::text::PyStr;

/// `console.esc`.
pub const ESC: &str = "\x1b[";

/// `console.dark_colors`.
pub const DARK_COLORS: [&str; 8] = [
    "black", "red", "green", "yellow", "blue", "magenta", "cyan", "gray",
];
/// `console.light_colors`.
pub const LIGHT_COLORS: [&str; 8] = [
    "brightblack",
    "brightred",
    "brightgreen",
    "brightyellow",
    "brightblue",
    "brightmagenta",
    "brightcyan",
    "white",
];

/// The `codes` dict in the original's insertion order.
#[must_use]
pub fn codes() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![
        (String::new(), String::new()),
        ("reset".into(), format!("{ESC}39;49;00m")),
        ("bold".into(), format!("{ESC}01m")),
        ("faint".into(), format!("{ESC}02m")),
        ("standout".into(), format!("{ESC}03m")),
        ("underline".into(), format!("{ESC}04m")),
        ("blink".into(), format!("{ESC}05m")),
        ("overline".into(), format!("{ESC}06m")),
    ];
    for (i, (dark, light)) in DARK_COLORS.iter().zip(LIGHT_COLORS).enumerate() {
        out.push(((*dark).into(), format!("{ESC}{}m", 30 + i)));
        out.push((light.into(), format!("{ESC}{}m", 90 + i)));
    }
    // `codes["white"] = codes["bold"]` replaces the value, keeping the position.
    let bold = format!("{ESC}01m");
    for (k, v) in &mut out {
        if k == "white" {
            v.clone_from(&bold);
        }
    }
    out
}

/// The attribute markers of `ansiformat` found around `attr`, in order
/// (`"blink"`, `"bold"`, `"underline"`), and the remaining colour key.
#[must_use]
pub fn ansiformat_split(attr: &[u32]) -> (Vec<&'static str>, PyStr) {
    let mut names = Vec::new();
    let mut rest = attr;
    for (marker, name) in [('+', "blink"), ('*', "bold"), ('_', "underline")] {
        let m = u32::from(marker);
        if rest.first() == Some(&m) && rest.last() == Some(&m) {
            names.push(name);
            rest = rest.get(1..rest.len().saturating_sub(1)).unwrap_or(&[]);
        }
    }
    (names, rest.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::cps;

    #[test]
    fn split() {
        let (n, r) = ansiformat_split(&cps("+*_red_*+"));
        assert_eq!(n, ["blink", "bold", "underline"]);
        assert_eq!(r, cps("red"));
        let (n, r) = ansiformat_split(&cps("+"));
        assert_eq!(n, ["blink"]);
        assert!(r.is_empty());
    }
}

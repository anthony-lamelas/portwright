//! Style definition parsing (`pygments.style`), independent of Python.

use crate::text::PyStr;

/// Default mapping of `ansixxx` names to RGB colors.
pub const ANSIMAP: [(&str, &str); 16] = [
    ("ansiblack", "000000"),
    ("ansired", "7f0000"),
    ("ansigreen", "007f00"),
    ("ansiyellow", "7f7fe0"),
    ("ansiblue", "00007f"),
    ("ansimagenta", "7f007f"),
    ("ansicyan", "007f7f"),
    ("ansigray", "e5e5e5"),
    ("ansibrightblack", "555555"),
    ("ansibrightred", "ff0000"),
    ("ansibrightgreen", "00ff00"),
    ("ansibrightyellow", "ffff00"),
    ("ansibrightblue", "0000ff"),
    ("ansibrightmagenta", "ff00ff"),
    ("ansibrightcyan", "00ffff"),
    ("ansiwhite", "ffffff"),
];

/// Deprecated `#ansixxx` colors and their replacements.
pub const DEPRECATED_ANSICOLORS: [(&str, &str); 16] = [
    ("#ansiblack", "ansiblack"),
    ("#ansidarkred", "ansired"),
    ("#ansidarkgreen", "ansigreen"),
    ("#ansibrown", "ansiyellow"),
    ("#ansidarkblue", "ansiblue"),
    ("#ansipurple", "ansimagenta"),
    ("#ansiteal", "ansicyan"),
    ("#ansilightgray", "ansigray"),
    ("#ansidarkgray", "ansibrightblack"),
    ("#ansired", "ansibrightred"),
    ("#ansigreen", "ansibrightgreen"),
    ("#ansiyellow", "ansibrightyellow"),
    ("#ansiblue", "ansibrightblue"),
    ("#ansifuchsia", "ansibrightmagenta"),
    ("#ansiturquoise", "ansibrightcyan"),
    ("#ansiwhite", "ansiwhite"),
];

fn eq(s: &[u32], lit: &str) -> bool {
    s.len() == lit.chars().count() && s.iter().zip(lit.chars()).all(|(&a, b)| a == u32::from(b))
}

fn starts(s: &[u32], lit: &str) -> bool {
    let n = lit.chars().count();
    s.len() >= n && eq(&s[..n], lit)
}

fn from_str(s: &str) -> PyStr {
    s.chars().map(u32::from).collect()
}

fn is_ansicolor(s: &[u32]) -> bool {
    ANSIMAP.iter().any(|(k, _)| eq(s, k))
}

/// A style entry: the nine-slot list upstream keeps per token.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StyleDef {
    pub color: PyStr,
    pub bold: i64,
    pub italic: i64,
    pub underline: i64,
    pub bgcolor: PyStr,
    pub border: PyStr,
    pub roman: i64,
    pub sans: i64,
    pub mono: i64,
}

/// The wrong-colour failure: carries the offending text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrongColor(pub PyStr);

/// Upstream's `colorformat`.
///
/// # Errors
/// [`WrongColor`] for text that is no known colour format.
pub fn colorformat(text: &[u32]) -> Result<PyStr, WrongColor> {
    if is_ansicolor(text) {
        return Ok(text.to_vec());
    }
    if text.first() == Some(&u32::from('#')) {
        let col = &text[1..];
        if col.len() == 6 {
            return Ok(col.to_vec());
        }
        if col.len() == 3 {
            return Ok(col.iter().flat_map(|&c| [c, c]).collect());
        }
    } else if text.is_empty() {
        return Ok(Vec::new());
    } else if eq(text, "transparent") || starts(text, "var") || starts(text, "calc") {
        return Ok(text.to_vec());
    }
    Err(WrongColor(text.to_vec()))
}

impl StyleDef {
    /// Fresh entry for tokens with no parent.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// Applies one whitespace-separated style definition.
    ///
    /// # Errors
    /// [`WrongColor`] when a colour is malformed.
    pub fn apply(&mut self, def: &[u32]) -> Result<(), WrongColor> {
        if eq(def, "noinherit") {
        } else if eq(def, "bold") {
            self.bold = 1;
        } else if eq(def, "nobold") {
            self.bold = 0;
        } else if eq(def, "italic") {
            self.italic = 1;
        } else if eq(def, "noitalic") {
            self.italic = 0;
        } else if eq(def, "underline") {
            self.underline = 1;
        } else if eq(def, "nounderline") {
            self.underline = 0;
        } else if starts(def, "bg:") {
            self.bgcolor = colorformat(&def[3..])?;
        } else if starts(def, "border:") {
            self.border = colorformat(&def[7..])?;
        } else if eq(def, "roman") {
            self.roman = 1;
        } else if eq(def, "sans") {
            self.sans = 1;
        } else if eq(def, "mono") {
            self.mono = 1;
        } else {
            self.color = colorformat(def)?;
        }
        Ok(())
    }

    /// The resolved view of this entry (upstream `style_for_token`).
    #[must_use]
    pub fn resolve(&self) -> Resolved {
        let (color, ansicolor) = resolve_color(&self.color);
        let (bgcolor, bgansicolor) = resolve_color(&self.bgcolor);
        Resolved {
            color,
            bold: self.bold != 0,
            italic: self.italic != 0,
            underline: self.underline != 0,
            bgcolor,
            border: self.border.clone(),
            roman: self.roman != 0,
            sans: self.sans != 0,
            mono: self.mono != 0,
            ansicolor,
            bgansicolor,
        }
    }
}

fn resolve_color(c: &[u32]) -> (PyStr, Option<PyStr>) {
    let mut color = c.to_vec();
    if let Some((_, to)) = DEPRECATED_ANSICOLORS.iter().find(|(k, _)| eq(c, k)) {
        color = from_str(to);
    }
    if let Some((k, rgb)) = ANSIMAP.iter().find(|(k, _)| eq(&color, k)) {
        return (from_str(rgb), Some(from_str(k)));
    }
    (color, None)
}

/// Result of [`StyleDef::resolve`]; empty strings mean `None` upstream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub color: PyStr,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub bgcolor: PyStr,
    pub border: PyStr,
    pub roman: bool,
    pub sans: bool,
    pub mono: bool,
    pub ansicolor: Option<PyStr>,
    pub bgansicolor: Option<PyStr>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_hex_expands() {
        let t: PyStr = "#abc".chars().map(u32::from).collect();
        assert_eq!(colorformat(&t).map(|v| v.len()), Ok(6));
    }
}

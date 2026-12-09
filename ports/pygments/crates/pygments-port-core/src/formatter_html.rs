//! Pure string logic of `pygments.formatters.html`.

/// `webify(color)` for a color that is not `transparent`/`calc*`/`var*`
/// (the caller handles those and returns the input unchanged).
pub fn webify(color: &str) -> String {
    if color == "transparent" || color.starts_with("calc") || color.starts_with("var") {
        return color.to_owned();
    }
    let up = color.to_uppercase();
    // Logical characters: `ESC` + x encodes one lone surrogate or a literal ESC.
    let esc = '\u{10FFFF}';
    let mut c: Vec<String> = Vec::new();
    let mut it = up.chars();
    while let Some(ch) = it.next() {
        if ch == esc {
            let mut t = String::from(ch);
            if let Some(n) = it.next() {
                t.push(n);
            }
            c.push(t);
        } else {
            c.push(ch.to_string());
        }
    }
    if c.len() == 6 && c[0] == c[1] && c[2] == c[3] && c[4] == c[5] {
        format!("#{}{}{}", c[0], c[2], c[4])
    } else {
        format!("#{up}")
    }
}

/// `html.escape(value, quote=False).split('\n')`.
pub fn translate_parts(value: &str) -> Vec<String> {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
    out.split('\n').map(str::to_owned).collect()
}

/// `os.path.isabs` on POSIX.
pub fn posix_isabs(p: &str) -> bool {
    p.starts_with('/')
}

/// `os.path.dirname` on POSIX.
pub fn posix_dirname(p: &str) -> String {
    let i = p.rfind('/').map_or(0, |i| i + 1);
    let head = &p[..i];
    if !head.is_empty() && head.chars().any(|c| c != '/') {
        head.trim_end_matches('/').to_owned()
    } else {
        head.to_owned()
    }
}

/// `os.path.join(a, b)` on POSIX.
pub fn posix_join(a: &str, b: &str) -> String {
    if b.starts_with('/') || a.is_empty() {
        b.to_owned()
    } else if a.ends_with('/') {
        format!("{a}{b}")
    } else {
        format!("{a}/{b}")
    }
}

/// Builds source lines out of tokens (the state of `_format_lines`).
#[derive(Debug, Default)]
pub struct LineBuilder {
    line: Vec<String>,
    lspan: String,
}

fn close(span: &str) -> &'static str {
    if span.is_empty() {
        ""
    } else {
        "</span>"
    }
}

impl LineBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds one token (already escaped and split by newline) and returns the
    /// lines completed by it.
    pub fn push(&mut self, cspan: &str, parts: &[String], lsep: &str) -> Vec<String> {
        let mut out = Vec::new();
        let Some((last, init)) = parts.split_last() else {
            return out;
        };
        for part in init {
            if !self.line.is_empty() {
                if self.lspan != cspan && !part.is_empty() {
                    self.line.push(close(&self.lspan).to_owned());
                    self.line.push(cspan.to_owned());
                    self.line.push(part.clone());
                    self.line.push(close(cspan).to_owned());
                    self.line.push(lsep.to_owned());
                } else {
                    self.line.push(part.clone());
                    self.line.push(close(&self.lspan).to_owned());
                    self.line.push(lsep.to_owned());
                }
                out.push(self.line.concat());
                self.line.clear();
            } else if !part.is_empty() {
                out.push(format!("{cspan}{part}{}{lsep}", close(cspan)));
            } else {
                out.push(lsep.to_owned());
            }
        }
        if !self.line.is_empty() && !last.is_empty() {
            if self.lspan != cspan {
                self.line.push(close(&self.lspan).to_owned());
                self.line.push(cspan.to_owned());
                self.line.push(last.clone());
                self.lspan = cspan.to_owned();
            } else {
                self.line.push(last.clone());
            }
        } else if !last.is_empty() {
            self.line = vec![cspan.to_owned(), last.clone()];
            self.lspan = cspan.to_owned();
        }
        out
    }

    /// The trailing line, if any.
    pub fn finish(&mut self, lsep: &str) -> Option<String> {
        if self.line.is_empty() {
            return None;
        }
        self.line.push(close(&self.lspan).to_owned());
        self.line.push(lsep.to_owned());
        let s = self.line.concat();
        self.line.clear();
        Some(s)
    }
}

/// Parameters shared by both line number wrappers.
#[derive(Debug, Clone, Copy)]
pub struct Numbering {
    pub step: i64,
    pub special: i64,
}

impl Numbering {
    /// `(print_line, special_line)` for number `n`; `None` on modulo by zero.
    pub fn flags(&self, n: i64) -> Option<(bool, bool)> {
        let print = n.checked_rem(self.step)? == 0;
        let special = self.special != 0 && n.checked_rem(self.special)? == 0;
        Some((print, special))
    }
}

/// `'%*d' % (width, n)` or blanks.
pub fn number_text(width: usize, n: i64, print: bool) -> String {
    if print {
        format!("{n:>width$}")
    } else {
        " ".repeat(width)
    }
}

/// Width of the widest line number: `len(str(last))`.
pub fn number_width(last: i64) -> usize {
    last.to_string().chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webify_short() {
        assert_eq!(webify("aabbcc"), "#ABC");
        assert_eq!(webify("transparent"), "transparent");
        assert_eq!(webify("123456"), "#123456");
    }

    #[test]
    fn dirname() {
        assert_eq!(posix_dirname("/a/b"), "/a");
        assert_eq!(posix_dirname("//a"), "//");
        assert_eq!(posix_dirname("a"), "");
    }
}

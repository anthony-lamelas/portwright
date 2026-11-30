//! A JSON reader with the grammar and error positions of CPython's `json.loads`.

/// A parsed JSON value. Numbers keep their source text so the caller builds `int`/`float`.
#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    /// `null`.
    Null,
    /// `true` / `false`.
    Bool(bool),
    /// An integer literal (arbitrary size).
    Int(String),
    /// A float literal (or `NaN`, `Infinity`, `-Infinity`).
    Float(String),
    /// A string as UTF-32 code points (may hold lone surrogates).
    Str(Vec<u32>),
    /// An array.
    Array(Vec<Json>),
    /// An object, in source order; later duplicate keys replace earlier ones in Python.
    Object(Vec<(Vec<u32>, Json)>),
}

/// A `JSONDecodeError`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonError {
    /// The bare message.
    pub msg: &'static str,
    /// Position in code points.
    pub pos: usize,
    /// Line number (1-based).
    pub lineno: usize,
    /// Column number (1-based).
    pub colno: usize,
}

impl JsonError {
    /// The text of the exception.
    pub fn message(&self) -> String {
        format!(
            "{}: line {} column {} (char {})",
            self.msg, self.lineno, self.colno, self.pos
        )
    }
}

struct Parser<'a> {
    s: &'a [char],
    depth: usize,
}

type R<T> = Result<T, (&'static str, usize)>;

const MAX_DEPTH: usize = 900;

impl Parser<'_> {
    fn at(&self, i: usize) -> Option<char> {
        self.s.get(i).copied()
    }

    fn ws(&self, mut i: usize) -> usize {
        while matches!(self.at(i), Some(' ' | '\t' | '\n' | '\r')) {
            i += 1;
        }
        i
    }

    fn starts(&self, i: usize, word: &str) -> bool {
        word.chars()
            .enumerate()
            .all(|(k, c)| self.at(i + k) == Some(c))
    }

    fn value(&mut self, i: usize) -> R<(Json, usize)> {
        let expecting = ("Expecting value", i);
        let Some(c) = self.at(i) else {
            return Err(expecting);
        };
        match c {
            '"' => {
                let (v, e) = self.string(i + 1)?;
                Ok((Json::Str(v), e))
            }
            '{' => self.object(i + 1),
            '[' => self.array(i + 1),
            'n' if self.starts(i, "null") => Ok((Json::Null, i + 4)),
            't' if self.starts(i, "true") => Ok((Json::Bool(true), i + 4)),
            'f' if self.starts(i, "false") => Ok((Json::Bool(false), i + 5)),
            'N' if self.starts(i, "NaN") => Ok((Json::Float("nan".into()), i + 3)),
            'I' if self.starts(i, "Infinity") => Ok((Json::Float("inf".into()), i + 8)),
            '-' if self.starts(i, "-Infinity") => Ok((Json::Float("-inf".into()), i + 9)),
            _ => self.number(i).ok_or(expecting),
        }
    }

    fn digits(&self, mut i: usize) -> usize {
        while matches!(self.at(i), Some('0'..='9')) {
            i += 1;
        }
        i
    }

    fn number(&self, start: usize) -> Option<(Json, usize)> {
        let mut i = start;
        if self.at(i) == Some('-') {
            i += 1;
        }
        match self.at(i) {
            Some('1'..='9') => i = self.digits(i),
            Some('0') => i += 1,
            _ => return None,
        }
        let mut is_float = false;
        if self.at(i) == Some('.') && matches!(self.at(i + 1), Some('0'..='9')) {
            i = self.digits(i + 1);
            is_float = true;
        }
        if matches!(self.at(i), Some('e' | 'E')) {
            let mut j = i + 1;
            if matches!(self.at(j), Some('+' | '-')) {
                j += 1;
            }
            if matches!(self.at(j), Some('0'..='9')) {
                i = self.digits(j);
                is_float = true;
            }
        }
        let text: String = self.s.get(start..i)?.iter().collect();
        Some((
            if is_float {
                Json::Float(text)
            } else {
                Json::Int(text)
            },
            i,
        ))
    }

    fn string(&self, mut i: usize) -> R<(Vec<u32>, usize)> {
        let begin = i - 1;
        let mut out: Vec<u32> = Vec::new();
        loop {
            let Some(c) = self.at(i) else {
                return Err(("Unterminated string starting at", begin));
            };
            match c {
                '"' => return Ok((out, i + 1)),
                '\\' => {
                    let Some(e) = self.at(i + 1) else {
                        return Err(("Unterminated string starting at", begin));
                    };
                    i += 2;
                    let ch = match e {
                        '"' => '"',
                        '\\' => '\\',
                        '/' => '/',
                        'b' => '\u{8}',
                        'f' => '\u{c}',
                        'n' => '\n',
                        'r' => '\r',
                        't' => '\t',
                        'u' => {
                            let bad = ("Invalid \\uXXXX escape", i - 1);
                            let mut cp = self.hex4(i).ok_or(bad)?;
                            i += 4;
                            if (0xd800..0xdc00).contains(&cp)
                                && self.at(i) == Some('\\')
                                && self.at(i + 1) == Some('u')
                            {
                                let bad2 = ("Invalid \\uXXXX escape", i + 1);
                                let lo = self.hex4(i + 2).ok_or(bad2)?;
                                if (0xdc00..0xe000).contains(&lo) {
                                    cp = 0x10000 + (((cp - 0xd800) << 10) | (lo - 0xdc00));
                                    i += 6;
                                }
                            }
                            out.push(cp);
                            continue;
                        }
                        _ => return Err(("Invalid \\escape", i - 2)),
                    };
                    out.push(u32::from(ch));
                }
                c if (c as u32) < 0x20 => return Err(("Invalid control character at", i)),
                c => {
                    out.push(c as u32);
                    i += 1;
                }
            }
        }
    }

    fn hex4(&self, i: usize) -> Option<u32> {
        let mut v = 0u32;
        for k in 0..4 {
            v = v * 16 + self.at(i + k)?.to_digit(16)?;
        }
        Some(v)
    }

    fn enter(&mut self, i: usize) -> R<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(("Expecting value", i));
        }
        Ok(())
    }

    fn object(&mut self, i: usize) -> R<(Json, usize)> {
        self.enter(i)?;
        let mut items = Vec::new();
        let mut i = self.ws(i);
        if self.at(i) == Some('}') {
            self.depth -= 1;
            return Ok((Json::Object(items), i + 1));
        }
        loop {
            if self.at(i) != Some('"') {
                return Err(("Expecting property name enclosed in double quotes", i));
            }
            let (key, e) = self.string(i + 1)?;
            i = self.ws(e);
            if self.at(i) != Some(':') {
                return Err(("Expecting ':' delimiter", i));
            }
            i = self.ws(i + 1);
            let (val, e) = self.value(i)?;
            items.push((key, val));
            i = self.ws(e);
            if self.at(i) == Some('}') {
                self.depth -= 1;
                return Ok((Json::Object(items), i + 1));
            }
            if self.at(i) != Some(',') {
                return Err(("Expecting ',' delimiter", i));
            }
            i = self.ws(i + 1);
        }
    }

    fn array(&mut self, i: usize) -> R<(Json, usize)> {
        self.enter(i)?;
        let mut items = Vec::new();
        let mut i = self.ws(i);
        if self.at(i) == Some(']') {
            self.depth -= 1;
            return Ok((Json::Array(items), i + 1));
        }
        loop {
            let (val, e) = self.value(i)?;
            items.push(val);
            i = self.ws(e);
            if self.at(i) == Some(']') {
                self.depth -= 1;
                return Ok((Json::Array(items), i + 1));
            }
            if self.at(i) != Some(',') {
                return Err(("Expecting ',' delimiter", i));
            }
            i = self.ws(i + 1);
        }
    }
}

/// `json.loads(text)`.
pub fn loads(text: &str) -> Result<Json, JsonError> {
    let chars: Vec<char> = text.chars().collect();
    let mut p = Parser {
        s: &chars,
        depth: 0,
    };
    let start = p.ws(0);
    let res = p.value(start).and_then(|(v, e)| {
        let end = p.ws(e);
        if end != chars.len() {
            Err(("Extra data", end))
        } else {
            Ok(v)
        }
    });
    res.map_err(|(msg, pos)| {
        let before = chars.get(..pos).unwrap_or(&[]);
        let lineno = before.iter().filter(|c| **c == '\n').count() + 1;
        let colno = match before.iter().rposition(|c| *c == '\n') {
            Some(p) => pos - p,
            None => pos + 1,
        };
        JsonError {
            msg,
            pos,
            lineno,
            colno,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_metadata() {
        let v = loads("{\"metadata_version\": 2.0, \"tzversion\": \"2020a\"}");
        assert!(matches!(v, Ok(Json::Object(ref o)) if o.len() == 2));
    }

    #[test]
    fn reports_positions() {
        assert_eq!(
            loads("[1,]").map_err(|e| e.message()),
            Err("Expecting value: line 1 column 4 (char 3)".to_string())
        );
    }
}

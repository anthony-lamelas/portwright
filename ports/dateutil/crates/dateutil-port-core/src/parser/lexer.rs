//! `dateutil.parser._timelex`: splits a date/time string into lexical units.

/// Where characters come from: `instream.read(1)`.
pub trait CharSource {
    /// The error a read (or a classification hook) can raise.
    type Err;
    /// `instream.read(1)`; an empty string means end of input.
    fn read1(&mut self) -> Result<String, Self::Err>;
    /// `_timelex.isword`.
    fn isword(&mut self, c: &str) -> Result<bool, Self::Err>;
    /// `_timelex.isnum`.
    fn isnum(&mut self, c: &str) -> Result<bool, Self::Err>;
    /// `_timelex.isspace`.
    fn isspace(&mut self, c: &str) -> Result<bool, Self::Err>;
}

/// The lexer state that survives between `get_token` calls.
#[derive(Debug, Clone, Default)]
pub struct LexState {
    /// Characters pushed back.
    pub charstack: Vec<String>,
    /// Tokens already produced but not yet returned.
    pub tokenstack: Vec<String>,
    /// End of input reached.
    pub eof: bool,
}

/// The lexer: pure state machine over a [`CharSource`].
#[derive(Debug, Default)]
pub struct Lexer {
    /// The persistent state.
    pub state: LexState,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum St {
    None,
    Word,
    Num,
    WordDot,
    NumDot,
}

/// `str.split(sep)` on a regex split of `([.,])`: the pieces with the separators kept.
fn split_decimal(token: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in token.chars() {
        if c == '.' || c == ',' {
            out.push(std::mem::take(&mut cur));
            out.push(c.to_string());
        } else {
            cur.push(c);
        }
    }
    out.push(cur);
    out
}

fn last_char(s: &str) -> Option<char> {
    s.chars().next_back()
}

impl Lexer {
    /// A lexer with empty stacks.
    pub fn new() -> Self {
        Self::default()
    }

    /// `_timelex.get_token`; `None` at the end of the input.
    pub fn get_token<S: CharSource>(&mut self, src: &mut S) -> Result<Option<String>, S::Err> {
        if !self.state.tokenstack.is_empty() {
            return Ok(Some(self.state.tokenstack.remove(0)));
        }
        let mut seenletters = false;
        let mut token: Option<String> = None;
        let mut state = St::None;

        while !self.state.eof {
            let nextchar = if !self.state.charstack.is_empty() {
                self.state.charstack.remove(0)
            } else {
                let mut c = src.read1()?;
                while c == "\0" {
                    c = src.read1()?;
                }
                c
            };
            if nextchar.is_empty() {
                self.state.eof = true;
                break;
            }
            match state {
                St::None => {
                    token = Some(nextchar.clone());
                    if src.isword(&nextchar)? {
                        state = St::Word;
                    } else if src.isnum(&nextchar)? {
                        state = St::Num;
                    } else if src.isspace(&nextchar)? {
                        token = Some(" ".to_string());
                        break;
                    } else {
                        break;
                    }
                }
                St::Word => {
                    seenletters = true;
                    if src.isword(&nextchar)? {
                        push(&mut token, &nextchar);
                    } else if nextchar == "." {
                        push(&mut token, &nextchar);
                        state = St::WordDot;
                    } else {
                        self.state.charstack.push(nextchar);
                        break;
                    }
                }
                St::Num => {
                    let toklen = token.as_ref().map_or(0, |t| t.chars().count());
                    if src.isnum(&nextchar)? {
                        push(&mut token, &nextchar);
                    } else if nextchar == "." || (nextchar == "," && toklen >= 2) {
                        push(&mut token, &nextchar);
                        state = St::NumDot;
                    } else {
                        self.state.charstack.push(nextchar);
                        break;
                    }
                }
                St::WordDot => {
                    seenletters = true;
                    let after_dot = token.as_deref().and_then(last_char) == Some('.');
                    if nextchar == "." || src.isword(&nextchar)? {
                        push(&mut token, &nextchar);
                    } else if src.isnum(&nextchar)? && after_dot {
                        push(&mut token, &nextchar);
                        state = St::NumDot;
                    } else {
                        self.state.charstack.push(nextchar);
                        break;
                    }
                }
                St::NumDot => {
                    let after_dot = token.as_deref().and_then(last_char) == Some('.');
                    if nextchar == "." || src.isnum(&nextchar)? {
                        push(&mut token, &nextchar);
                    } else if src.isword(&nextchar)? && after_dot {
                        push(&mut token, &nextchar);
                        state = St::WordDot;
                    } else {
                        self.state.charstack.push(nextchar);
                        break;
                    }
                }
            }
        }

        let Some(mut tok) = token else {
            return Ok(None);
        };
        if matches!(state, St::WordDot | St::NumDot) {
            let dots = tok.matches('.').count();
            let ends = matches!(last_char(&tok), Some('.') | Some(','));
            if seenletters || dots > 1 || ends {
                let mut pieces = split_decimal(&tok).into_iter();
                tok = pieces.next().unwrap_or_default();
                for p in pieces {
                    if !p.is_empty() {
                        self.state.tokenstack.push(p);
                    }
                }
            }
        }
        if state == St::NumDot && tok.matches('.').count() == 0 {
            tok = tok.replace(',', ".");
        }
        Ok(Some(tok))
    }
}

fn push(token: &mut Option<String>, c: &str) {
    match token {
        Some(t) => t.push_str(c),
        None => *token = Some(c.to_string()),
    }
}

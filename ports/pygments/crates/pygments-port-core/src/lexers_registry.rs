//! Registry data of `pygments.lexers._mapping` plus `fnmatch.translate`.

/// One `LEXERS` entry: key, module, name, aliases, filenames, mimetypes.
pub struct LexerInfo {
    pub key: &'static str,
    pub module: &'static str,
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub filenames: &'static [&'static str],
    pub mimetypes: &'static [&'static str],
}

/// The built-in lexers, in `_mapping.LEXERS` order.
pub const LEXERS: &[LexerInfo] = &[
    LexerInfo {
        key: "BashLexer",
        module: "pygments.lexers.shell",
        name: "Bash",
        aliases: &["bash", "sh", "ksh", "zsh", "shell", "openrc"],
        filenames: &[
            "*.sh",
            "*.ksh",
            "*.bash",
            "*.ebuild",
            "*.eclass",
            "*.exheres-0",
            "*.exlib",
            "*.zsh",
            ".bashrc",
            "bashrc",
            ".bash_*",
            "bash_*",
            "zshrc",
            ".zshrc",
            ".kshrc",
            "kshrc",
            "PKGBUILD",
        ],
        mimetypes: &[
            "application/x-sh",
            "application/x-shellscript",
            "text/x-shellscript",
        ],
    },
    LexerInfo {
        key: "BashSessionLexer",
        module: "pygments.lexers.shell",
        name: "Bash Session",
        aliases: &["console", "shell-session"],
        filenames: &["*.sh-session", "*.shell-session"],
        mimetypes: &["application/x-shell-session", "application/x-sh-session"],
    },
    LexerInfo {
        key: "CLexer",
        module: "pygments.lexers.c_cpp",
        name: "C",
        aliases: &["c"],
        filenames: &["*.c", "*.h", "*.idc", "*.x[bp]m"],
        mimetypes: &[
            "text/x-chdr",
            "text/x-csrc",
            "image/x-xbitmap",
            "image/x-xpixmap",
        ],
    },
    LexerInfo {
        key: "CssLexer",
        module: "pygments.lexers.css",
        name: "CSS",
        aliases: &["css"],
        filenames: &["*.css"],
        mimetypes: &["text/css"],
    },
    LexerInfo {
        key: "DiffLexer",
        module: "pygments.lexers.diff",
        name: "Diff",
        aliases: &["diff", "udiff"],
        filenames: &["*.diff", "*.patch"],
        mimetypes: &["text/x-diff", "text/x-patch"],
    },
    LexerInfo {
        key: "HtmlLexer",
        module: "pygments.lexers.html",
        name: "HTML",
        aliases: &["html"],
        filenames: &["*.html", "*.htm", "*.xhtml", "*.xslt"],
        mimetypes: &["text/html", "application/xhtml+xml"],
    },
    LexerInfo {
        key: "JavascriptLexer",
        module: "pygments.lexers.javascript",
        name: "JavaScript",
        aliases: &["javascript", "js"],
        filenames: &["*.js", "*.jsm", "*.mjs", "*.cjs"],
        mimetypes: &[
            "application/javascript",
            "application/x-javascript",
            "text/x-javascript",
            "text/javascript",
        ],
    },
    LexerInfo {
        key: "JsonBareObjectLexer",
        module: "pygments.lexers.data",
        name: "JSONBareObject",
        aliases: &[],
        filenames: &[],
        mimetypes: &[],
    },
    LexerInfo {
        key: "JsonLdLexer",
        module: "pygments.lexers.data",
        name: "JSON-LD",
        aliases: &["jsonld", "json-ld"],
        filenames: &["*.jsonld"],
        mimetypes: &["application/ld+json"],
    },
    LexerInfo {
        key: "JsonLexer",
        module: "pygments.lexers.data",
        name: "JSON",
        aliases: &["json", "json-object"],
        filenames: &[
            "*.json",
            "*.jsonl",
            "*.ndjson",
            "Pipfile.lock",
            "*.module",
            "*.xc",
        ],
        mimetypes: &[
            "application/json",
            "application/json-object",
            "application/x-ndjson",
            "application/jsonl",
            "application/json-seq",
        ],
    },
    LexerInfo {
        key: "MarkdownLexer",
        module: "pygments.lexers.markup",
        name: "Markdown",
        aliases: &["markdown", "md"],
        filenames: &["*.md", "*.markdown"],
        mimetypes: &["text/x-markdown"],
    },
    LexerInfo {
        key: "OutputLexer",
        module: "pygments.lexers.special",
        name: "Text output",
        aliases: &["output"],
        filenames: &[],
        mimetypes: &[],
    },
    LexerInfo {
        key: "Python2Lexer",
        module: "pygments.lexers.python",
        name: "Python 2.x",
        aliases: &["python2", "py2"],
        filenames: &[],
        mimetypes: &["text/x-python2", "application/x-python2"],
    },
    LexerInfo {
        key: "Python2TracebackLexer",
        module: "pygments.lexers.python",
        name: "Python 2.x Traceback",
        aliases: &["py2tb"],
        filenames: &["*.py2tb"],
        mimetypes: &["text/x-python2-traceback"],
    },
    LexerInfo {
        key: "PythonConsoleLexer",
        module: "pygments.lexers.python",
        name: "Python console session",
        aliases: &["pycon", "python-console"],
        filenames: &[],
        mimetypes: &["text/x-python-doctest"],
    },
    LexerInfo {
        key: "PythonLexer",
        module: "pygments.lexers.python",
        name: "Python",
        aliases: &[
            "python", "py", "sage", "python3", "py3", "bazel", "starlark", "pyi",
        ],
        filenames: &[
            "*.py",
            "*.pyw",
            "*.pyi",
            "*.jy",
            "*.sage",
            "*.sc",
            "SConstruct",
            "SConscript",
            "*.bzl",
            "BUCK",
            "BUILD",
            "BUILD.bazel",
            "WORKSPACE",
            "*.tac",
            "*.pye",
        ],
        mimetypes: &[
            "text/x-python",
            "application/x-python",
            "text/x-python3",
            "application/x-python3",
        ],
    },
    LexerInfo {
        key: "PythonTracebackLexer",
        module: "pygments.lexers.python",
        name: "Python Traceback",
        aliases: &["pytb", "py3tb"],
        filenames: &["*.pytb", "*.py3tb"],
        mimetypes: &["text/x-python-traceback", "text/x-python3-traceback"],
    },
    LexerInfo {
        key: "RawTokenLexer",
        module: "pygments.lexers.special",
        name: "Raw token data",
        aliases: &[],
        filenames: &[],
        mimetypes: &["application/x-pygments-tokens"],
    },
    LexerInfo {
        key: "SqlLexer",
        module: "pygments.lexers.sql",
        name: "SQL",
        aliases: &["sql"],
        filenames: &["*.sql"],
        mimetypes: &["text/x-sql"],
    },
    LexerInfo {
        key: "TextLexer",
        module: "pygments.lexers.special",
        name: "Text only",
        aliases: &["text"],
        filenames: &["*.txt"],
        mimetypes: &["text/plain"],
    },
    LexerInfo {
        key: "YamlLexer",
        module: "pygments.lexers.data",
        name: "YAML",
        aliases: &["yaml", "yml"],
        filenames: &["*.yaml", "*.yml"],
        mimetypes: &["text/x-yaml"],
    },
];

const SPECIAL: &str = "()[]{}?*+-|^$\\.&~# \t\n\r\x0b\x0c";

fn escape_char(c: char, out: &mut String) {
    if SPECIAL.contains(c) {
        out.push('\\');
    }
    out.push(c);
}

enum Piece {
    Star,
    Text(String),
}

/// `fnmatch.translate` (CPython 3.12) on code points.
pub fn fnmatch_translate(pat: &[char]) -> String {
    let n = pat.len();
    let mut res: Vec<Piece> = Vec::new();
    let mut i = 0;
    while i < n {
        let c = pat[i];
        i += 1;
        match c {
            '*' => {
                if !matches!(res.last(), Some(Piece::Star)) {
                    res.push(Piece::Star);
                }
            }
            '?' => res.push(Piece::Text(".".into())),
            '[' => {
                let mut j = i;
                if j < n && pat[j] == '!' {
                    j += 1;
                }
                if j < n && pat[j] == ']' {
                    j += 1;
                }
                while j < n && pat[j] != ']' {
                    j += 1;
                }
                if j >= n {
                    res.push(Piece::Text("\\[".into()));
                } else {
                    let raw = &pat[i..j];
                    let mut stuff: String;
                    if !raw.contains(&'-') {
                        stuff = raw.iter().collect::<String>().replace('\\', "\\\\");
                    } else {
                        let mut chunks: Vec<Vec<char>> = Vec::new();
                        let mut k = if pat[i] == '!' { i + 2 } else { i + 1 };
                        loop {
                            let found = if k <= j {
                                (k..j).find(|&x| pat[x] == '-')
                            } else {
                                None
                            };
                            let Some(f) = found else { break };
                            chunks.push(pat[i..f].to_vec());
                            i = f + 1;
                            k = f + 3;
                        }
                        let chunk = pat[i..j].to_vec();
                        if !chunk.is_empty() {
                            chunks.push(chunk);
                        } else if let Some(last) = chunks.last_mut() {
                            last.push('-');
                        }
                        let mut k = chunks.len();
                        while k > 1 {
                            k -= 1;
                            let a_last = chunks[k - 1].last().copied();
                            let b_first = chunks[k].first().copied();
                            if let (Some(a), Some(b)) = (a_last, b_first) {
                                if a > b {
                                    let tail: Vec<char> = chunks[k][1..].to_vec();
                                    let prev = &mut chunks[k - 1];
                                    prev.pop();
                                    prev.extend(tail);
                                    chunks.remove(k);
                                }
                            }
                        }
                        stuff = chunks
                            .iter()
                            .map(|s| {
                                s.iter()
                                    .collect::<String>()
                                    .replace('\\', "\\\\")
                                    .replace('-', "\\-")
                            })
                            .collect::<Vec<_>>()
                            .join("-");
                    }
                    let mut esc = String::new();
                    for ch in stuff.chars() {
                        if matches!(ch, '&' | '~' | '|') {
                            esc.push('\\');
                        }
                        esc.push(ch);
                    }
                    stuff = esc;
                    i = j + 1;
                    if stuff.is_empty() {
                        res.push(Piece::Text("(?!)".into()));
                    } else if stuff == "!" {
                        res.push(Piece::Text(".".into()));
                    } else {
                        if let Some(rest) = stuff.strip_prefix('!') {
                            stuff = format!("^{rest}");
                        } else if stuff.starts_with('^') || stuff.starts_with('[') {
                            stuff = format!("\\{stuff}");
                        }
                        res.push(Piece::Text(format!("[{stuff}]")));
                    }
                }
            }
            _ => {
                let mut s = String::new();
                escape_char(c, &mut s);
                res.push(Piece::Text(s));
            }
        }
    }
    let mut out = String::new();
    let m = res.len();
    let mut i = 0;
    while i < m {
        match &res[i] {
            Piece::Text(t) => {
                out.push_str(t);
                i += 1;
            }
            Piece::Star => break,
        }
    }
    while i < m {
        i += 1;
        if i == m {
            out.push_str(".*");
            break;
        }
        let mut fixed = String::new();
        while i < m {
            match &res[i] {
                Piece::Text(t) => fixed.push_str(t),
                Piece::Star => break,
            }
            i += 1;
        }
        if i == m {
            out.push_str(".*");
            out.push_str(&fixed);
        } else {
            out.push_str(&format!("(?>.*?{fixed})"));
        }
    }
    format!("(?s:{out})\\Z")
}

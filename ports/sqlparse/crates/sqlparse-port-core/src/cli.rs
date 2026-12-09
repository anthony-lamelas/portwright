//! Command line parsing and help text for `sqlformat`, mimicking the parts of
//! Python's `argparse` that the original parser uses. Contains no Python.

use std::collections::BTreeSet;

/// What an option does when it is seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `-h/--help`.
    Help,
    /// `--version`.
    Version,
    /// `action='store_true'`.
    StoreTrue,
    /// Takes exactly one argument.
    Store,
}

/// The `type=` of an option.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ty {
    /// No conversion.
    Str,
    /// `int`.
    Int,
    /// `bool`.
    Bool,
}

/// One option of the parser.
#[derive(Debug)]
pub struct Opt {
    /// Option strings in the order they were given.
    pub flags: &'static [&'static str],
    /// Attribute name in the namespace (`None` for help/version).
    pub dest: Option<&'static str>,
    /// `metavar=`.
    pub metavar: Option<&'static str>,
    /// `choices=`.
    pub choices: Option<&'static [&'static str]>,
    /// Action.
    pub kind: Kind,
    /// Conversion.
    pub ty: Ty,
    /// Help text.
    pub help: &'static str,
    /// Section of the help: 0 = options, 1 = Formatting Options.
    pub group: usize,
}

const CASES: &[&str] = &["upper", "lower", "capitalize"];

macro_rules! opt {
    ($flags:expr, $dest:expr, $mv:expr, $ch:expr, $kind:expr, $ty:expr, $help:expr, $g:expr) => {
        Opt {
            flags: $flags,
            dest: $dest,
            metavar: $mv,
            choices: $ch,
            kind: $kind,
            ty: $ty,
            help: $help,
            group: $g,
        }
    };
}

/// Options in the order `argparse` registers them.
pub const OPTS: &[Opt] = &[
    opt!(
        &["-h", "--help"],
        None,
        None,
        None,
        Kind::Help,
        Ty::Str,
        "show this help message and exit",
        0
    ),
    opt!(
        &["-o", "--outfile"],
        Some("outfile"),
        Some("FILE"),
        None,
        Kind::Store,
        Ty::Str,
        "write output to FILE (defaults to stdout)",
        0
    ),
    opt!(
        &["--in-place"],
        Some("inplace"),
        None,
        None,
        Kind::StoreTrue,
        Ty::Str,
        "format files in-place (overwrite existing files)",
        0
    ),
    opt!(
        &["--version"],
        None,
        None,
        None,
        Kind::Version,
        Ty::Str,
        "show program's version number and exit",
        0
    ),
    opt!(
        &["-k", "--keywords"],
        Some("keyword_case"),
        Some("CHOICE"),
        Some(CASES),
        Kind::Store,
        Ty::Str,
        "change case of keywords, CHOICE is one of \"upper\", \"lower\", \"capitalize\"",
        1
    ),
    opt!(
        &["-i", "--identifiers"],
        Some("identifier_case"),
        Some("CHOICE"),
        Some(CASES),
        Kind::Store,
        Ty::Str,
        "change case of identifiers, CHOICE is one of \"upper\", \"lower\", \"capitalize\"",
        1
    ),
    opt!(
        &["-l", "--language"],
        Some("output_format"),
        Some("LANG"),
        Some(&["python", "php"]),
        Kind::Store,
        Ty::Str,
        "output a snippet in programming language LANG, choices are \"python\", \"php\"",
        1
    ),
    opt!(
        &["--strip-comments"],
        Some("strip_comments"),
        None,
        None,
        Kind::StoreTrue,
        Ty::Str,
        "remove comments",
        1
    ),
    opt!(
        &["-r", "--reindent"],
        Some("reindent"),
        None,
        None,
        Kind::StoreTrue,
        Ty::Str,
        "reindent statements",
        1
    ),
    opt!(
        &["--indent_width"],
        Some("indent_width"),
        None,
        None,
        Kind::Store,
        Ty::Int,
        "indentation width (defaults to 2 spaces)",
        1
    ),
    opt!(
        &["--indent_after_first"],
        Some("indent_after_first"),
        None,
        None,
        Kind::StoreTrue,
        Ty::Str,
        "indent after first line of statement (e.g. SELECT)",
        1
    ),
    opt!(
        &["--indent_columns"],
        Some("indent_columns"),
        None,
        None,
        Kind::StoreTrue,
        Ty::Str,
        "indent all columns by indent_width instead of keyword length",
        1
    ),
    opt!(
        &["-a", "--reindent_aligned"],
        Some("reindent_aligned"),
        None,
        None,
        Kind::StoreTrue,
        Ty::Str,
        "reindent statements to aligned format",
        1
    ),
    opt!(
        &["-s", "--use_space_around_operators"],
        Some("use_space_around_operators"),
        None,
        None,
        Kind::StoreTrue,
        Ty::Str,
        "place spaces around mathematical operators",
        1
    ),
    opt!(
        &["--wrap_after"],
        Some("wrap_after"),
        None,
        None,
        Kind::Store,
        Ty::Int,
        "Column after which lists should be wrapped",
        1
    ),
    opt!(
        &["--comma_first"],
        Some("comma_first"),
        None,
        None,
        Kind::Store,
        Ty::Bool,
        "Insert linebreak before comma (default False)",
        1
    ),
    opt!(
        &["--compact"],
        Some("compact"),
        None,
        None,
        Kind::Store,
        Ty::Bool,
        "Try to produce more compact output (default False)",
        1
    ),
    opt!(
        &["--encoding"],
        Some("encoding"),
        None,
        None,
        Kind::Store,
        Ty::Str,
        "Specify the input encoding (default utf-8)",
        1
    ),
];

/// Program name.
pub const PROG: &str = "sqlformat";
/// The `usage=` template.
pub const USAGE: &str = "%(prog)s [OPTIONS] FILE [FILE ...]";
/// The description.
pub const DESCRIPTION: &str =
    "Format FILE according to OPTIONS. Use \"-\" as FILE to read from stdin.";
const POSITIONAL: &str = "filename";
const POSITIONAL_HELP: &str = "file(s) to format (use \"-\" for stdin)";

/// Why parsing stopped before producing a namespace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    /// `parser.error(message)`.
    Error(String),
    /// `-h/--help` was seen.
    Help,
    /// `--version` was seen.
    Version,
}

/// Receives the parsed values.
pub trait Sink {
    /// A `store_true` option was seen.
    fn flag(&mut self, opt: usize);
    /// An option with an argument was seen; the error is the message after `argument X: `.
    fn value(&mut self, opt: usize, raw: &str) -> Result<(), String>;
    /// The positional `filename` received values.
    fn positionals(&mut self, values: Vec<String>);
}

#[derive(Clone)]
struct Cand {
    opt: Option<usize>,
    flag: String,
    sep: Option<String>,
    explicit: Option<String>,
}

/// All option strings in registration order, with their option index.
fn option_strings() -> impl Iterator<Item = (&'static str, usize)> {
    OPTS.iter()
        .enumerate()
        .flat_map(|(i, o)| o.flags.iter().map(move |f| (*f, i)))
}

fn lookup(flag: &str) -> Option<usize> {
    option_strings().find(|(f, _)| *f == flag).map(|(_, i)| i)
}

fn action_name(opt: usize) -> String {
    OPTS.get(opt).map(|o| o.flags.join("/")).unwrap_or_default()
}

fn arg_err(opt: usize, msg: &str) -> Stop {
    Stop::Error(format!("argument {}: {}", action_name(opt), msg))
}

fn takes_arg(opt: usize) -> bool {
    OPTS.get(opt).is_some_and(|o| o.kind == Kind::Store)
}

fn is_negative_number(s: &str) -> bool {
    // '^-\d+$|^-\d*\.\d+$' with Unicode decimal digits.
    let Some(rest) = s.strip_prefix('-') else {
        return false;
    };
    let digit = |c: char| crate::pyregex::in_ranges(crate::unicode_tables::DIGIT, c as u32);
    let all = |t: &str| !t.is_empty() && t.chars().all(digit);
    if all(rest) {
        return true;
    }
    match rest.split_once('.') {
        Some((a, b)) => (a.is_empty() || a.chars().all(digit)) && all(b),
        None => false,
    }
}

fn slice_from(s: &str, n: usize) -> String {
    s.chars().skip(n).collect()
}

fn option_tuples(arg: &str) -> Vec<Cand> {
    let chars: Vec<char> = arg.chars().collect();
    let mut result = Vec::new();
    let first = chars.first().copied().unwrap_or(' ');
    let second = chars.get(1).copied().unwrap_or(' ');
    let part = |s: &str| match s.split_once('=') {
        Some((p, e)) => (p.to_string(), Some("=".to_string()), Some(e.to_string())),
        None => (s.to_string(), None, None),
    };
    if first == '-' && second == '-' {
        let (prefix, sep, explicit) = part(arg);
        for (flag, i) in option_strings() {
            if flag.starts_with(&prefix) {
                result.push(Cand {
                    opt: Some(i),
                    flag: flag.to_string(),
                    sep: sep.clone(),
                    explicit: explicit.clone(),
                });
            }
        }
    } else if first == '-' {
        let (prefix, sep, explicit) = part(arg);
        let short: String = chars.iter().take(2).collect();
        let short_explicit = slice_from(arg, 2);
        for (flag, i) in option_strings() {
            if flag == short {
                result.push(Cand {
                    opt: Some(i),
                    flag: flag.to_string(),
                    sep: Some(String::new()),
                    explicit: Some(short_explicit.clone()),
                });
            } else if flag.starts_with(&prefix) {
                result.push(Cand {
                    opt: Some(i),
                    flag: flag.to_string(),
                    sep: sep.clone(),
                    explicit: explicit.clone(),
                });
            }
        }
    }
    result
}

fn parse_optional(arg: &str) -> Option<Vec<Cand>> {
    if !arg.starts_with('-') {
        return None;
    }
    if let Some(i) = lookup(arg) {
        return Some(vec![Cand {
            opt: Some(i),
            flag: arg.to_string(),
            sep: None,
            explicit: None,
        }]);
    }
    if arg.chars().count() == 1 {
        return None;
    }
    if let Some((flag, explicit)) = arg.split_once('=') {
        if let Some(i) = lookup(flag) {
            return Some(vec![Cand {
                opt: Some(i),
                flag: flag.to_string(),
                sep: Some("=".to_string()),
                explicit: Some(explicit.to_string()),
            }]);
        }
    }
    let tuples = option_tuples(arg);
    if !tuples.is_empty() {
        return Some(tuples);
    }
    if is_negative_number(arg) {
        return None;
    }
    if arg.contains(' ') {
        return None;
    }
    Some(vec![Cand {
        opt: None,
        flag: arg.to_string(),
        sep: None,
        explicit: None,
    }])
}

/// Match the positional `filename` (`nargs='+'`) against a pattern; returns the count.
fn match_positional(pattern: &[u8]) -> Option<usize> {
    let mut i = 0;
    while pattern.get(i) == Some(&b'-') {
        i += 1;
    }
    if pattern.get(i) != Some(&b'A') {
        return None;
    }
    i += 1;
    while matches!(pattern.get(i), Some(b'A' | b'-')) {
        i += 1;
    }
    Some(i)
}

/// Parse `args`; returns the unrecognized arguments (the caller reports them).
pub fn parse(args: &[String], sink: &mut dyn Sink) -> Result<Vec<String>, Stop> {
    let mut indices: Vec<(usize, Vec<Cand>)> = Vec::new();
    let mut pattern: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--" {
            pattern.push(b'-');
            pattern.extend(std::iter::repeat_n(b'A', args.len() - i - 1));
            break;
        }
        match parse_optional(a) {
            None => pattern.push(b'A'),
            Some(c) => {
                indices.push((i, c));
                pattern.push(b'O');
            }
        }
        i += 1;
    }

    let mut seen_positional = false;
    let mut positional_pending = true;
    let mut extras: Vec<String> = Vec::new();

    let consume_positionals =
        |start: usize, pending: &mut bool, seen: &mut bool, sink: &mut dyn Sink| -> usize {
            if !*pending {
                return start;
            }
            let Some(count) = match_positional(&pattern[start..]) else {
                return start;
            };
            let mut vals: Vec<String> = args[start..start + count].to_vec();
            if pattern[start..start + count].contains(&b'-') {
                if let Some(p) = vals.iter().position(|v| v == "--") {
                    vals.remove(p);
                }
            }
            sink.positionals(vals);
            *pending = false;
            *seen = true;
            start + count
        };

    let max_index = indices.iter().map(|(i, _)| *i).max();
    let mut start = 0usize;
    if let Some(max_index) = max_index {
        while start <= max_index {
            let next = indices
                .iter()
                .map(|(i, _)| *i)
                .filter(|i| *i >= start)
                .min()
                .unwrap_or(max_index);
            if start != next {
                let end =
                    consume_positionals(start, &mut positional_pending, &mut seen_positional, sink);
                if end > start {
                    start = end;
                    continue;
                }
            }
            if !indices.iter().any(|(i, _)| *i == start) {
                extras.extend(args[start..next].iter().cloned());
                start = next;
            }
            let cands = indices
                .iter()
                .find(|(i, _)| *i == start)
                .map(|(_, c)| c.clone())
                .unwrap_or_default();
            start = consume_optional(args, &pattern, start, &cands, &mut extras, sink)?;
        }
    }
    let stop = consume_positionals(start, &mut positional_pending, &mut seen_positional, sink);
    extras.extend(args[stop..].iter().cloned());

    if !seen_positional {
        return Err(Stop::Error(format!(
            "the following arguments are required: {POSITIONAL}"
        )));
    }
    Ok(extras)
}

fn take(opt: usize, args: &[String], sink: &mut dyn Sink) -> Result<(), Stop> {
    let Some(o) = OPTS.get(opt) else {
        return Ok(());
    };
    match o.kind {
        Kind::Help => Err(Stop::Help),
        Kind::Version => Err(Stop::Version),
        Kind::StoreTrue => {
            sink.flag(opt);
            Ok(())
        }
        Kind::Store => {
            let raw = args.first().map(String::as_str).unwrap_or("");
            sink.value(opt, raw).map_err(|m| arg_err(opt, &m))
        }
    }
}

fn consume_optional(
    args: &[String],
    pattern: &[u8],
    start_index: usize,
    cands: &[Cand],
    extras: &mut Vec<String>,
    sink: &mut dyn Sink,
) -> Result<usize, Stop> {
    if cands.len() > 1 {
        let options: Vec<&str> = cands.iter().map(|c| c.flag.as_str()).collect();
        return Err(Stop::Error(format!(
            "ambiguous option: {} could match {}",
            args[start_index],
            options.join(", ")
        )));
    }
    let Some(first) = cands.first() else {
        return Ok(start_index + 1);
    };
    let mut opt = first.opt;
    let mut option_string = first.flag.clone();
    let mut sep = first.sep.clone();
    let mut explicit = first.explicit.clone();
    let mut tuples: Vec<(usize, Vec<String>)> = Vec::new();
    let stop;
    loop {
        let Some(o) = opt else {
            extras.push(args[start_index].clone());
            return Ok(start_index + 1);
        };
        if let Some(ex) = explicit.clone() {
            // match_argument(action, 'A')
            let arg_count = usize::from(takes_arg(o));
            let second_is_dash = option_string.chars().nth(1) == Some('-');
            if arg_count == 0 && !second_is_dash && !ex.is_empty() {
                let ex_first = ex.chars().next().unwrap_or('-');
                if sep.is_some() && sep.as_deref() != Some("") || ex_first == '-' {
                    return Err(arg_err(
                        o,
                        &format!("ignored explicit argument {}", py_repr(&ex)),
                    ));
                }
                tuples.push((o, Vec::new()));
                let next = format!("-{ex_first}");
                if let Some(n) = lookup(&next) {
                    opt = Some(n);
                    option_string = next;
                    let rest = slice_from(&ex, 1);
                    if rest.is_empty() {
                        sep = None;
                        explicit = None;
                    } else if let Some(r) = rest.strip_prefix('=') {
                        sep = Some("=".to_string());
                        explicit = Some(r.to_string());
                    } else {
                        sep = Some(String::new());
                        explicit = Some(rest);
                    }
                } else {
                    extras.push(format!("-{ex}"));
                    stop = start_index + 1;
                    break;
                }
            } else if arg_count == 1 {
                stop = start_index + 1;
                tuples.push((o, vec![ex]));
                break;
            } else {
                return Err(arg_err(
                    o,
                    &format!("ignored explicit argument {}", py_repr(&ex)),
                ));
            }
        } else {
            let s = start_index + 1;
            let count = if takes_arg(o) {
                if pattern.get(s) == Some(&b'A') {
                    1
                } else {
                    return Err(arg_err(o, "expected one argument"));
                }
            } else {
                0
            };
            stop = s + count;
            tuples.push((o, args[s..stop].to_vec()));
            break;
        }
    }
    for (o, a) in tuples {
        take(o, &a, sink)?;
    }
    Ok(stop)
}

/// Python's `repr()` of a string (used in a few messages).
pub fn py_repr(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::new();
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

// ---------------------------------------------------------------- help text

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Split text into the chunks `textwrap` works with (words, single spaces,
/// hyphen-broken words).
fn chunks(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut first = true;
    for word in text.split(' ') {
        if !first {
            out.push(" ".to_string());
        }
        first = false;
        if word.is_empty() {
            continue;
        }
        let cs: Vec<char> = word.chars().collect();
        let mut cur = String::new();
        for (i, &c) in cs.iter().enumerate() {
            cur.push(c);
            if c == '-' && i >= 2 {
                let b1 = cs[i - 1];
                let b2 = cs[i - 2];
                let run: Vec<char> = cs[i + 1..]
                    .iter()
                    .copied()
                    .take_while(|c| is_word(*c))
                    .collect();
                let after_ok = run.len() >= 2
                    && run[1..]
                        .iter()
                        .any(|c| !c.is_ascii_digit() && !c.is_numeric());
                if is_word(b2) && is_word(b1) && !b1.is_numeric() && after_ok {
                    out.push(std::mem::take(&mut cur));
                }
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
    }
    out
}

/// `textwrap.wrap(text, width)` for text whose whitespace is already collapsed.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut chunks: Vec<String> = chunks(text);
    chunks.reverse();
    let mut lines = Vec::new();
    while !chunks.is_empty() {
        let mut cur: Vec<String> = Vec::new();
        let mut cur_len = 0usize;
        if !lines.is_empty() && chunks.last().is_some_and(|c| c.trim().is_empty()) {
            chunks.pop();
        }
        while let Some(last) = chunks.last() {
            let l = last.chars().count();
            if cur_len + l <= width {
                cur_len += l;
                if let Some(c) = chunks.pop() {
                    cur.push(c);
                }
            } else {
                break;
            }
        }
        if chunks.last().is_some_and(|c| c.chars().count() > width) {
            let space_left = if width < 1 {
                1
            } else {
                width.saturating_sub(cur_len)
            };
            if let Some(c) = chunks.pop() {
                let head: String = c.chars().take(space_left).collect();
                let tail: String = c.chars().skip(space_left).collect();
                cur.push(head);
                if !tail.is_empty() {
                    chunks.push(tail);
                }
            }
        }
        if cur.last().is_some_and(|c| c.trim().is_empty()) {
            cur.pop();
        }
        if !cur.is_empty() {
            lines.push(cur.concat());
        }
    }
    lines
}

fn collapse_ws(text: &str) -> String {
    text.split(|c: char| crate::pyregex::in_ranges(crate::unicode_tables::SPACE, c as u32))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn invocation(opt: &Opt) -> String {
    if opt.kind != Kind::Store {
        return opt.flags.join(", ");
    }
    let mv = match (opt.metavar, opt.dest) {
        (Some(m), _) => m.to_string(),
        (None, Some(d)) => d.to_uppercase(),
        _ => String::new(),
    };
    opt.flags
        .iter()
        .map(|f| format!("{f} {mv}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// `parser.format_usage()`.
pub fn format_usage() -> String {
    format!("usage: {}\n", USAGE.replace("%(prog)s", PROG))
}

fn format_item(out: &mut String, header: &str, help: &str, help_position: usize, width: usize) {
    let indent = 2usize;
    let help_width = width.saturating_sub(help_position).max(11);
    let action_width = help_position.saturating_sub(indent + 2);
    let lines = wrap(&collapse_ws(help), help_width);
    let pad = |n: usize| " ".repeat(n);
    let hlen = header.chars().count();
    if lines.is_empty() {
        out.push_str(&format!("{}{}\n", pad(indent), header));
        return;
    }
    let mut it = lines.iter();
    if hlen <= action_width {
        let first = it.next().map(String::as_str).unwrap_or("");
        out.push_str(&format!(
            "{}{}{}  {}\n",
            pad(indent),
            header,
            pad(action_width - hlen),
            first
        ));
    } else {
        out.push_str(&format!("{}{}\n", pad(indent), header));
    }
    for l in it {
        out.push_str(&format!("{}{}\n", pad(help_position), l));
    }
}

/// `parser.format_help()` for a terminal of `columns` columns.
pub fn format_help(columns: usize) -> String {
    let width = columns.saturating_sub(2);
    let max_help_position = 24usize.min(width.saturating_sub(20).max(4));
    let mut longest = POSITIONAL.chars().count() + 2;
    for o in OPTS {
        longest = longest.max(invocation(o).chars().count() + 2);
    }
    let help_position = (longest + 2).min(max_help_position);
    let mut out = format_usage();
    out.push('\n');
    let text_width = width.max(11);
    out.push_str(&wrap(&collapse_ws(DESCRIPTION), text_width).join("\n"));
    out.push_str("\n\n");
    out.push_str("positional arguments:\n");
    format_item(&mut out, POSITIONAL, POSITIONAL_HELP, help_position, width);
    out.push('\n');
    out.push_str("options:\n");
    for o in OPTS.iter().filter(|o| o.group == 0) {
        format_item(&mut out, &invocation(o), o.help, help_position, width);
    }
    out.push('\n');
    out.push_str("Formatting Options:\n");
    for o in OPTS.iter().filter(|o| o.group == 1) {
        format_item(&mut out, &invocation(o), o.help, help_position, width);
    }
    out.push('\n');
    let trimmed = out.trim_matches('\n');
    format!("{trimmed}\n")
}

/// `--version` output: the version wrapped like `add_text`.
pub fn format_version(version: &str, columns: usize) -> String {
    let width = columns.saturating_sub(2).max(11);
    let mut s = wrap(&collapse_ws(version), width).join("\n");
    s.push('\n');
    s
}

/// Names of the namespace attributes in the order `argparse` sets defaults.
pub fn namespace_order() -> Vec<&'static str> {
    let mut v = vec![POSITIONAL];
    v.extend(OPTS.iter().filter_map(|o| o.dest));
    let mut seen = BTreeSet::new();
    v.retain(|d| seen.insert(*d));
    v
}

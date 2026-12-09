//! TOML parser: a port of `tomli._parser` and `tomli._re`, operating on code points.
use std::collections::HashMap;

use crate::types::{
    ErrorKind, Failure, FloatHost, ParseError, ReprArg, Table, Temporal, Text, Value,
};

type Key = Vec<Text>;
type R<T, H> = Result<T, Failure<<H as FloatHost>::Error>>;

const FROZEN: u8 = 1;
const EXPLICIT_NEST: u8 = 2;
const MAX_INLINE_NESTING: usize = 400;
/// CPython's default recursion limit.
const PY_RECURSION_LIMIT: usize = 1000;
/// Python frames live when the original's `key_value_rule` runs under a worker's `loads` call.
const BASE_FRAMES: usize = 5;
const MAX_KEY_PARTS: usize = 1000;
const MAX_STR_DIGITS: usize = 4300;

const fn ch(c: char) -> u32 {
    c as u32
}

#[derive(Default)]
struct FlagNode {
    flags: u8,
    recursive: u8,
    nested: HashMap<Text, FlagNode>,
}

#[derive(Default)]
struct Flags {
    root: HashMap<Text, FlagNode>,
    pending: Vec<(Key, u8)>,
}

impl Flags {
    fn add_pending(&mut self, key: Key, flag: u8) {
        self.pending.push((key, flag));
    }

    fn finalize_pending(&mut self) {
        let pending = std::mem::take(&mut self.pending);
        for (key, flag) in pending {
            self.set(&key, flag, false);
        }
    }

    fn unset_all(&mut self, key: &[Text]) {
        let Some((stem, parent)) = key.split_last() else {
            return;
        };
        let mut cont = &mut self.root;
        for k in parent {
            match cont.get_mut(k) {
                None => return,
                Some(n) => cont = &mut n.nested,
            }
        }
        cont.remove(stem);
    }

    fn set(&mut self, key: &[Text], flag: u8, recursive: bool) {
        let Some((stem, parent)) = key.split_last() else {
            return;
        };
        let mut cont = &mut self.root;
        for k in parent {
            cont = &mut cont.entry(k.clone()).or_default().nested;
        }
        let n = cont.entry(stem.clone()).or_default();
        if recursive {
            n.recursive |= flag;
        } else {
            n.flags |= flag;
        }
    }

    fn is(&self, key: &[Text], flag: u8) -> bool {
        let Some((stem, parent)) = key.split_last() else {
            return false;
        };
        let mut cont = &self.root;
        for k in parent {
            match cont.get(k) {
                None => return false,
                Some(n) => {
                    if n.recursive & flag != 0 {
                        return true;
                    }
                    cont = &n.nested;
                }
            }
        }
        match cont.get(stem) {
            Some(n) => (n.flags | n.recursive) & flag != 0,
            None => false,
        }
    }
}

/// Walk (creating as needed) to the table behind `key`. `Err(())` is the original's `KeyError`.
fn get_or_create_nest<'t>(
    root: &'t mut Table,
    key: &[Text],
    access_lists: bool,
) -> Result<&'t mut Table, ()> {
    let mut cont = root;
    for k in key {
        if !cont.contains_key(k) {
            cont.insert(k.clone(), Value::Table(Table::new()));
        }
        let Some(entry) = cont.get_mut(k) else {
            return Err(());
        };
        cont = match entry {
            Value::Table(t) => t,
            Value::Array(a) if access_lists => match a.last_mut() {
                Some(Value::Table(t)) => t,
                _ => return Err(()),
            },
            _ => return Err(()),
        };
    }
    Ok(cont)
}

fn append_nest_to_list(root: &mut Table, key: &[Text]) -> Result<(), ()> {
    let Some((last, parent)) = key.split_last() else {
        return Err(());
    };
    let cont = get_or_create_nest(root, parent, true)?;
    match cont.get_mut(last) {
        Some(Value::Array(list)) => list.push(Value::Table(Table::new())),
        Some(_) => return Err(()),
        None => {
            cont.insert(last.clone(), Value::Array(vec![Value::Table(Table::new())]));
        }
    }
    Ok(())
}

fn is_container(v: &Value) -> bool {
    matches!(v, Value::Table(_) | Value::Array(_))
}

fn illegal(c: u32, allow_newline: bool) -> bool {
    (c < 32 && c != 9 && !(allow_newline && c == 10)) || c == 127
}

fn repr_ctrl(c: u32) -> String {
    match c {
        9 => "'\\t'".to_string(),
        10 => "'\\n'".to_string(),
        13 => "'\\r'".to_string(),
        _ => format!("'\\x{c:02x}'"),
    }
}

fn digit(c: Option<u32>) -> Option<u32> {
    match c {
        Some(c @ 0x30..=0x39) => Some(c - 0x30),
        _ => None,
    }
}

fn is_bare_key_char(c: u32) -> bool {
    matches!(c, 0x61..=0x7a | 0x41..=0x5a | 0x30..=0x39) || c == ch('-') || c == ch('_')
}

fn decode_err(msg: &str, pos: usize) -> ParseError {
    ParseError {
        kind: ErrorKind::Decode,
        msg: msg.to_string(),
        arg: None,
        suffix: "",
        pos,
    }
}

fn decode_err_arg(msg: &str, arg: ReprArg, suffix: &'static str, pos: usize) -> ParseError {
    ParseError {
        kind: ErrorKind::Decode,
        msg: msg.to_string(),
        arg: Some(arg),
        suffix,
        pos,
    }
}

fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        2 => {
            if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) {
                29
            } else {
                28
            }
        }
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

struct Time {
    end: usize,
    hour: u8,
    minute: u8,
    second: u8,
    micro: u32,
}

struct Parser<'a, H: FloatHost> {
    src: &'a [u32],
    host: &'a mut H,
    /// Emulated depth of CPython's Python-frame stack at the function being run.
    frames: usize,
}

/// Parse a newline-normalised document into a top-level table.
pub fn parse<H: FloatHost>(src: &[u32], host: &mut H) -> Result<Table, Failure<H::Error>> {
    let mut p = Parser {
        src,
        host,
        frames: BASE_FRAMES,
    };
    p.run()
}

impl<H: FloatHost> Parser<'_, H> {
    /// Enter an emulated Python frame; CPython raises `RecursionError` past its limit.
    fn enter(&mut self, pos: usize) -> Result<(), ParseError> {
        self.frames += 1;
        self.probe(0, pos)
    }

    /// Check that calls `extra` frames deeper than the current one still fit.
    fn probe(&self, extra: usize, pos: usize) -> Result<(), ParseError> {
        if self.frames + extra > PY_RECURSION_LIMIT {
            return Err(ParseError {
                kind: ErrorKind::Recursion,
                msg: "maximum recursion depth exceeded".to_string(),
                arg: None,
                suffix: "",
                pos,
            });
        }
        Ok(())
    }

    fn at(&self, pos: usize) -> Option<u32> {
        self.src.get(pos).copied()
    }

    fn starts_with(&self, s: &str, pos: usize) -> bool {
        let b = s.as_bytes();
        match self.src.get(pos..pos + b.len()) {
            Some(w) => w.iter().zip(b).all(|(a, b)| *a == u32::from(*b)),
            None => false,
        }
    }

    fn skip_ws(&self, mut pos: usize) -> usize {
        while matches!(self.at(pos), Some(9 | 32)) {
            pos += 1;
        }
        pos
    }

    fn skip_ws_nl(&self, mut pos: usize) -> usize {
        while matches!(self.at(pos), Some(9 | 10 | 32)) {
            pos += 1;
        }
        pos
    }

    fn skip_until(
        &self,
        pos: usize,
        expect: &str,
        expect_repr: &str,
        allow_newline: bool,
        error_on_eof: bool,
    ) -> Result<usize, ParseError> {
        let n = self.src.len();
        let mut found = None;
        let mut i = pos;
        while i + expect.len() <= n {
            if self.starts_with(expect, i) {
                found = Some(i);
                break;
            }
            i += 1;
        }
        let new_pos = match found {
            Some(i) => i,
            None => {
                if error_on_eof {
                    return Err(decode_err(&format!("Expected {expect_repr}"), n));
                }
                n
            }
        };
        if pos < new_pos {
            for (i, &c) in self.src[pos..new_pos].iter().enumerate() {
                if illegal(c, allow_newline) {
                    return Err(decode_err(
                        &format!("Found invalid character {}", repr_ctrl(c)),
                        pos + i,
                    ));
                }
            }
        }
        Ok(new_pos)
    }

    fn skip_comment(&self, pos: usize) -> Result<usize, ParseError> {
        if self.at(pos) == Some(ch('#')) {
            self.skip_until(pos + 1, "\n", "'\\n'", false, false)
        } else {
            Ok(pos)
        }
    }

    fn skip_comments_and_array_ws(&self, mut pos: usize) -> Result<usize, ParseError> {
        loop {
            let before = pos;
            pos = self.skip_ws_nl(pos);
            pos = self.skip_comment(pos)?;
            if pos == before {
                return Ok(pos);
            }
        }
    }

    fn run(&mut self) -> Result<Table, Failure<H::Error>> {
        let mut pos = 0;
        let mut data = Table::new();
        let mut flags = Flags::default();
        let mut header: Key = Vec::new();
        loop {
            pos = self.skip_ws(pos);
            let Some(c) = self.at(pos) else { break };
            if c == 10 {
                pos += 1;
                continue;
            }
            if is_bare_key_char(c) || c == ch('"') || c == ch('\'') {
                pos = self.key_value_rule(pos, &mut data, &mut flags, &header)?;
                pos = self.skip_ws(pos);
            } else if c == ch('[') {
                flags.finalize_pending();
                if self.at(pos + 1) == Some(ch('[')) {
                    (pos, header) = self.create_list_rule(pos, &mut data, &mut flags)?;
                } else {
                    (pos, header) = self.create_dict_rule(pos, &mut data, &mut flags)?;
                }
                pos = self.skip_ws(pos);
            } else if c != ch('#') {
                return Err(decode_err("Invalid statement", pos).into());
            }
            pos = self.skip_comment(pos)?;
            match self.at(pos) {
                None => break,
                Some(10) => pos += 1,
                Some(_) => {
                    return Err(decode_err(
                        "Expected newline or end of document after a statement",
                        pos,
                    )
                    .into())
                }
            }
        }
        Ok(data)
    }

    fn create_dict_rule(
        &mut self,
        mut pos: usize,
        data: &mut Table,
        flags: &mut Flags,
    ) -> R<(usize, Key), H> {
        pos += 1;
        pos = self.skip_ws(pos);
        let key;
        (pos, key) = self.parse_key(pos)?;
        if flags.is(&key, EXPLICIT_NEST) || flags.is(&key, FROZEN) {
            return Err(
                decode_err_arg("Cannot declare ", ReprArg::Tuple(key), " twice", pos).into(),
            );
        }
        flags.set(&key, EXPLICIT_NEST, false);
        if get_or_create_nest(data, &key, true).is_err() {
            return Err(decode_err("Cannot overwrite a value", pos).into());
        }
        if !self.starts_with("]", pos) {
            return Err(decode_err("Expected ']' at the end of a table declaration", pos).into());
        }
        Ok((pos + 1, key))
    }

    fn create_list_rule(
        &mut self,
        mut pos: usize,
        data: &mut Table,
        flags: &mut Flags,
    ) -> R<(usize, Key), H> {
        pos += 2;
        pos = self.skip_ws(pos);
        let key;
        (pos, key) = self.parse_key(pos)?;
        if flags.is(&key, FROZEN) {
            return Err(decode_err_arg(
                "Cannot mutate immutable namespace ",
                ReprArg::Tuple(key),
                "",
                pos,
            )
            .into());
        }
        flags.unset_all(&key);
        flags.set(&key, EXPLICIT_NEST, false);
        if append_nest_to_list(data, &key).is_err() {
            return Err(decode_err("Cannot overwrite a value", pos).into());
        }
        if !self.starts_with("]]", pos) {
            return Err(decode_err("Expected ']]' at the end of an array declaration", pos).into());
        }
        Ok((pos + 2, key))
    }

    fn key_value_rule(
        &mut self,
        pos: usize,
        data: &mut Table,
        flags: &mut Flags,
        header: &[Text],
    ) -> R<usize, H> {
        let (pos, key, value) = self.parse_key_value_pair(pos, 0)?;
        let Some((key_stem, key_parent)) = key.split_last() else {
            return Err(decode_err("Invalid statement", pos).into());
        };
        let mut abs_key_parent: Key = header.to_vec();
        abs_key_parent.extend_from_slice(key_parent);

        for i in 1..key.len() {
            let mut cont_key: Key = header.to_vec();
            cont_key.extend_from_slice(&key[..i]);
            if flags.is(&cont_key, EXPLICIT_NEST) {
                return Err(decode_err_arg(
                    "Cannot redefine namespace ",
                    ReprArg::Tuple(cont_key),
                    "",
                    pos,
                )
                .into());
            }
            flags.add_pending(cont_key, EXPLICIT_NEST);
        }

        if flags.is(&abs_key_parent, FROZEN) {
            return Err(decode_err_arg(
                "Cannot mutate immutable namespace ",
                ReprArg::Tuple(abs_key_parent),
                "",
                pos,
            )
            .into());
        }
        let Ok(nest) = get_or_create_nest(data, &abs_key_parent, true) else {
            return Err(decode_err("Cannot overwrite a value", pos).into());
        };
        if nest.contains_key(key_stem) {
            return Err(decode_err("Cannot overwrite a value", pos).into());
        }
        if is_container(&value) {
            let mut full: Key = header.to_vec();
            full.extend_from_slice(&key);
            flags.set(&full, FROZEN, true);
        }
        nest.insert(key_stem.clone(), value);
        Ok(pos)
    }

    fn parse_key_value_pair(&mut self, pos: usize, nest_lvl: usize) -> R<(usize, Key, Value), H> {
        self.enter(pos)?;
        let r = self.parse_key_value_pair_inner(pos, nest_lvl);
        self.frames -= 1;
        r
    }

    fn parse_key_value_pair_inner(
        &mut self,
        pos: usize,
        nest_lvl: usize,
    ) -> R<(usize, Key, Value), H> {
        // parse_key -> parse_key_part -> skip_chars / string parsers.
        self.probe(
            if matches!(self.at(pos), Some(0x22 | 0x27)) {
                4
            } else {
                3
            },
            pos,
        )?;
        let (mut pos, key) = self.parse_key(pos)?;
        if self.at(pos) != Some(ch('=')) {
            return Err(decode_err("Expected '=' after a key in a key/value pair", pos).into());
        }
        pos += 1;
        pos = self.skip_ws(pos);
        let (pos, value) = self.parse_value(pos, nest_lvl)?;
        Ok((pos, key, value))
    }

    fn parse_key(&mut self, pos: usize) -> R<(usize, Key), H> {
        let (mut pos, part) = self.parse_key_part(pos)?;
        let mut key = vec![part];
        pos = self.skip_ws(pos);
        loop {
            if self.at(pos) != Some(ch('.')) {
                return Ok((pos, key));
            }
            pos += 1;
            pos = self.skip_ws(pos);
            let part;
            (pos, part) = self.parse_key_part(pos)?;
            key.push(part);
            if key.len() > MAX_KEY_PARTS {
                return Err(ParseError {
                    kind: ErrorKind::Recursion,
                    msg: format!("TOML key has more than the allowed {MAX_KEY_PARTS} parts"),
                    arg: None,
                    suffix: "",
                    pos,
                }
                .into());
            }
            pos = self.skip_ws(pos);
        }
    }

    fn parse_key_part(&mut self, pos: usize) -> R<(usize, Text), H> {
        match self.at(pos) {
            Some(c) if is_bare_key_char(c) => {
                let mut end = pos;
                while self.at(end).is_some_and(is_bare_key_char) {
                    end += 1;
                }
                Ok((end, self.src[pos..end].to_vec()))
            }
            Some(0x27) => Ok(self.parse_literal_str(pos)?),
            Some(0x22) => Ok(self.parse_basic_str(pos + 1, false)?),
            _ => Err(decode_err("Invalid initial character for a key part", pos).into()),
        }
    }

    fn parse_array(&mut self, pos: usize, nest_lvl: usize) -> R<(usize, Value), H> {
        self.enter(pos)?;
        let r = self.parse_array_inner(pos, nest_lvl);
        self.frames -= 1;
        r
    }

    fn parse_array_inner(&mut self, pos: usize, nest_lvl: usize) -> R<(usize, Value), H> {
        let mut pos = pos + 1;
        let mut array = Vec::new();
        self.probe(2, pos)?;
        pos = self.skip_comments_and_array_ws(pos)?;
        if self.starts_with("]", pos) {
            return Ok((pos + 1, Value::Array(array)));
        }
        loop {
            let val;
            (pos, val) = self.parse_value(pos, nest_lvl)?;
            array.push(val);
            pos = self.skip_comments_and_array_ws(pos)?;
            match self.at(pos) {
                Some(0x5d) => return Ok((pos + 1, Value::Array(array))),
                Some(0x2c) => {}
                _ => return Err(decode_err("Unclosed array", pos).into()),
            }
            pos += 1;
            pos = self.skip_comments_and_array_ws(pos)?;
            if self.starts_with("]", pos) {
                return Ok((pos + 1, Value::Array(array)));
            }
        }
    }

    fn parse_inline_table(&mut self, pos: usize, nest_lvl: usize) -> R<(usize, Value), H> {
        self.enter(pos)?;
        let r = self.parse_inline_table_inner(pos, nest_lvl);
        self.frames -= 1;
        r
    }

    fn parse_inline_table_inner(&mut self, pos: usize, nest_lvl: usize) -> R<(usize, Value), H> {
        let mut pos = pos + 1;
        let mut data = Table::new();
        let mut flags = Flags::default();
        self.probe(2, pos)?;
        pos = self.skip_comments_and_array_ws(pos)?;
        if self.starts_with("}", pos) {
            return Ok((pos + 1, Value::Table(data)));
        }
        loop {
            let (p, key, value) = self.parse_key_value_pair(pos, nest_lvl)?;
            pos = p;
            let Some((key_stem, key_parent)) = key.split_last() else {
                return Err(decode_err("Invalid statement", pos).into());
            };
            if flags.is(&key, FROZEN) {
                return Err(decode_err_arg(
                    "Cannot mutate immutable namespace ",
                    ReprArg::Tuple(key),
                    "",
                    pos,
                )
                .into());
            }
            let Ok(nest) = get_or_create_nest(&mut data, key_parent, false) else {
                return Err(decode_err("Cannot overwrite a value", pos).into());
            };
            if nest.contains_key(key_stem) {
                return Err(decode_err_arg(
                    "Duplicate inline table key ",
                    ReprArg::Str(key_stem.clone()),
                    "",
                    pos,
                )
                .into());
            }
            let container = is_container(&value);
            nest.insert(key_stem.clone(), value);
            pos = self.skip_comments_and_array_ws(pos)?;
            match self.at(pos) {
                Some(0x7d) => return Ok((pos + 1, Value::Table(data))),
                Some(0x2c) => {}
                _ => return Err(decode_err("Unclosed inline table", pos).into()),
            }
            pos += 1;
            pos = self.skip_comments_and_array_ws(pos)?;
            if self.starts_with("}", pos) {
                return Ok((pos + 1, Value::Table(data)));
            }
            if container {
                flags.set(&key, FROZEN, true);
            }
        }
    }

    fn parse_hex_char(&self, pos: usize, hex_len: usize) -> Result<(usize, u32), ParseError> {
        let bad = || decode_err("Invalid hex value", pos);
        let Some(w) = self.src.get(pos..pos + hex_len) else {
            return Err(bad());
        };
        let mut v: u32 = 0;
        for &c in w {
            let d = char::from_u32(c)
                .and_then(|c| c.to_digit(16))
                .ok_or_else(bad)?;
            // Only ASCII hex digits are accepted by the original.
            if c > 0x7f {
                return Err(bad());
            }
            v = v.wrapping_mul(16).wrapping_add(d);
        }
        let pos = pos + hex_len;
        if (0xd800..=0xdfff).contains(&v) || v > 0x10ffff {
            return Err(decode_err(
                "Escaped character is not a Unicode scalar value",
                pos,
            ));
        }
        Ok((pos, v))
    }

    /// Returns the position after the escape and pushes the result onto `out`.
    fn parse_basic_str_escape(
        &self,
        pos: usize,
        multiline: bool,
        out: &mut Text,
    ) -> Result<usize, ParseError> {
        let c0 = self.at(pos);
        let c1 = self.at(pos + 1);
        let mut pos = pos + 2;
        if multiline && matches!(c1, Some(32 | 9 | 10)) {
            if c1 != Some(10) {
                pos = self.skip_ws(pos);
                match self.at(pos) {
                    None => return Ok(pos),
                    Some(10) => pos += 1,
                    Some(_) => return Err(decode_err("Unescaped '\\' in a string", pos)),
                }
            }
            return Ok(self.skip_ws_nl(pos));
        }
        debug_assert_eq!(c0, Some(0x5c));
        let rep = match c1 {
            Some(0x78) => return self.hex_escape(pos, 2, out),
            Some(0x75) => return self.hex_escape(pos, 4, out),
            Some(0x55) => return self.hex_escape(pos, 8, out),
            Some(0x62) => 8,
            Some(0x74) => 9,
            Some(0x6e) => 10,
            Some(0x66) => 12,
            Some(0x72) => 13,
            Some(0x65) => 27,
            Some(0x22) => 0x22,
            Some(0x5c) => 0x5c,
            _ => return Err(decode_err("Unescaped '\\' in a string", pos)),
        };
        out.push(rep);
        Ok(pos)
    }

    fn hex_escape(&self, pos: usize, len: usize, out: &mut Text) -> Result<usize, ParseError> {
        let (p, v) = self.parse_hex_char(pos, len)?;
        out.push(v);
        Ok(p)
    }

    fn parse_literal_str(&self, pos: usize) -> Result<(usize, Text), ParseError> {
        let start = pos + 1;
        let end = self.skip_until(start, "'", "\"'\"", false, true)?;
        Ok((end + 1, self.src[start..end].to_vec()))
    }

    fn parse_multiline_str(&self, pos: usize, literal: bool) -> Result<(usize, Text), ParseError> {
        let mut pos = pos + 3;
        if self.starts_with("\n", pos) {
            pos += 1;
        }
        let (delim, mut result);
        if literal {
            delim = "'";
            let end = self.skip_until(pos, "'''", "\"'''\"", true, true)?;
            result = self.src[pos..end].to_vec();
            pos = end + 3;
        } else {
            delim = "\"";
            (pos, result) = self.parse_basic_str(pos, true)?;
        }
        let d = u32::from(delim.as_bytes()[0]);
        if !self.starts_with(delim, pos) {
            return Ok((pos, result));
        }
        pos += 1;
        result.push(d);
        if !self.starts_with(delim, pos) {
            return Ok((pos, result));
        }
        pos += 1;
        result.push(d);
        Ok((pos, result))
    }

    fn parse_basic_str(
        &self,
        mut pos: usize,
        multiline: bool,
    ) -> Result<(usize, Text), ParseError> {
        let mut result = Text::new();
        let mut start = pos;
        loop {
            let Some(c) = self.at(pos) else {
                return Err(decode_err("Unterminated string", pos));
            };
            if c == 0x22 {
                if !multiline {
                    result.extend_from_slice(&self.src[start..pos]);
                    return Ok((pos + 1, result));
                }
                if self.starts_with("\"\"\"", pos) {
                    result.extend_from_slice(&self.src[start..pos]);
                    return Ok((pos + 3, result));
                }
                pos += 1;
                continue;
            }
            if c == 0x5c {
                result.extend_from_slice(&self.src[start..pos]);
                pos = self.parse_basic_str_escape(pos, multiline, &mut result)?;
                start = pos;
                continue;
            }
            if illegal(c, multiline) {
                return Err(decode_err(
                    &format!("Illegal character {}", repr_ctrl(c)),
                    pos,
                ));
            }
            pos += 1;
        }
    }

    fn parse_value(&mut self, pos: usize, nest_lvl: usize) -> R<(usize, Value), H> {
        self.enter(pos)?;
        let r = self.parse_value_inner(pos, nest_lvl);
        self.frames -= 1;
        r
    }

    fn parse_value_inner(&mut self, pos: usize, nest_lvl: usize) -> R<(usize, Value), H> {
        if nest_lvl > MAX_INLINE_NESTING {
            return Err(ParseError {
                kind: ErrorKind::Recursion,
                msg: format!(
                    "TOML inline arrays/tables are nested more than the allowed {MAX_INLINE_NESTING} levels"
                ),
                arg: None,
                suffix: "",
                pos,
            }
            .into());
        }
        let c = self.at(pos);
        match c {
            Some(0x22 | 0x27) => self.probe(2, pos)?,
            Some(0x5b | 0x7b) => {}
            _ => self.probe(1, pos)?,
        }
        match c {
            Some(0x22) => {
                let (p, s) = if self.starts_with("\"\"\"", pos) {
                    self.parse_multiline_str(pos, false)?
                } else {
                    self.parse_basic_str(pos + 1, false)?
                };
                return Ok((p, Value::Str(s)));
            }
            Some(0x27) => {
                let (p, s) = if self.starts_with("'''", pos) {
                    self.parse_multiline_str(pos, true)?
                } else {
                    self.parse_literal_str(pos)?
                };
                return Ok((p, Value::Str(s)));
            }
            Some(0x74) if self.starts_with("true", pos) => return Ok((pos + 4, Value::Bool(true))),
            Some(0x66) if self.starts_with("false", pos) => {
                return Ok((pos + 5, Value::Bool(false)))
            }
            Some(0x5b) => return self.parse_array(pos, nest_lvl + 1),
            Some(0x7b) => return self.parse_inline_table(pos, nest_lvl + 1),
            _ => {}
        }

        if let Some(r) = self.match_datetime(pos) {
            let (end, t) = r.map_err(|msg| ParseError {
                kind: ErrorKind::InvalidDate,
                msg: msg.to_string(),
                arg: None,
                suffix: "",
                pos,
            })?;
            return Ok((end, Value::Temporal(t)));
        }
        if let Some(t) = self.match_time(pos) {
            return Ok((
                t.end,
                Value::Temporal(Temporal::Time {
                    hour: t.hour,
                    minute: t.minute,
                    second: t.second,
                    micro: t.micro,
                }),
            ));
        }
        if let Some((end, is_float)) = self.match_number(pos) {
            let lit: String = self.src[pos..end]
                .iter()
                .filter_map(|&c| char::from_u32(c))
                .collect();
            if is_float {
                let v = self.host.parse_float(&lit).map_err(Failure::Host)?;
                return Ok((end, v));
            }
            let v = make_int(&lit).map_err(|msg| ParseError {
                kind: ErrorKind::Value,
                msg,
                arg: None,
                suffix: "",
                pos,
            })?;
            return Ok((end, v));
        }

        for (len, set) in [
            (3, &["inf", "nan"][..]),
            (4, &["-inf", "+inf", "-nan", "+nan"][..]),
        ] {
            if let Some(w) = self.src.get(pos..pos + len) {
                for s in set {
                    if w.iter().zip(s.as_bytes()).all(|(a, b)| *a == u32::from(*b)) {
                        let v = self.host.parse_float(s).map_err(Failure::Host)?;
                        return Ok((pos + len, v));
                    }
                }
            }
        }
        Err(decode_err("Invalid value", pos).into())
    }

    /// `RE_NUMBER.match`: returns (end, is_float).
    fn match_number(&self, pos: usize) -> Option<(usize, bool)> {
        let at = |i: usize| self.at(i);
        let dig = |i: usize| digit(at(i));
        if at(pos) == Some(ch('0')) {
            let radix = match at(pos + 1) {
                Some(0x78) => 16,
                Some(0x62) => 2,
                Some(0x6f) => 8,
                _ => 0,
            };
            if radix != 0 {
                let is_d = |i: usize| {
                    at(i)
                        .and_then(char::from_u32)
                        .is_some_and(|c| c.is_digit(radix) && c.is_ascii())
                };
                if is_d(pos + 2) {
                    let mut i = pos + 3;
                    loop {
                        if is_d(i) {
                            i += 1;
                        } else if at(i) == Some(ch('_')) && is_d(i + 1) {
                            i += 2;
                        } else {
                            break;
                        }
                    }
                    return Some((i, false));
                }
            }
        }
        let mut i = pos;
        if matches!(at(i), Some(0x2b | 0x2d)) {
            i += 1;
        }
        match at(i) {
            Some(0x30) => i += 1,
            Some(0x31..=0x39) => {
                i += 1;
                i = self.digits_with_underscores(i);
            }
            _ => return None,
        }
        let int_end = i;
        if at(i) == Some(ch('.')) && dig(i + 1).is_some() {
            i = self.digits_with_underscores(i + 2);
        }
        if matches!(at(i), Some(0x65 | 0x45)) {
            let mut j = i + 1;
            if matches!(at(j), Some(0x2b | 0x2d)) {
                j += 1;
            }
            if dig(j).is_some() {
                i = self.digits_with_underscores(j + 1);
            }
        }
        Some((i, i != int_end))
    }

    /// Consume `(?:_?[0-9])*` from `i`.
    fn digits_with_underscores(&self, mut i: usize) -> usize {
        loop {
            if digit(self.at(i)).is_some() {
                i += 1;
            } else if self.at(i) == Some(ch('_')) && digit(self.at(i + 1)).is_some() {
                i += 2;
            } else {
                return i;
            }
        }
    }

    fn two_digits(&self, i: usize) -> Option<u32> {
        Some(digit(self.at(i))? * 10 + digit(self.at(i + 1))?)
    }

    /// `RE_LOCALTIME.match`.
    fn match_time(&self, pos: usize) -> Option<Time> {
        let hour = self.two_digits(pos).filter(|&h| h <= 23)?;
        if self.at(pos + 2) != Some(ch(':')) {
            return None;
        }
        let minute = self.two_digits(pos + 3).filter(|&m| m <= 59)?;
        let mut end = pos + 5;
        let mut second = 0;
        let mut micro = 0;
        if self.at(end) == Some(ch(':')) {
            if let Some(s) = self.two_digits(end + 1).filter(|&s| s <= 59) {
                second = s;
                end += 3;
                if self.at(end) == Some(ch('.')) && digit(self.at(end + 1)).is_some() {
                    let mut i = end + 1;
                    let mut n = 0;
                    let mut v = 0u32;
                    while let Some(d) = digit(self.at(i)) {
                        if n < 6 {
                            v = v * 10 + d;
                            n += 1;
                        }
                        i += 1;
                    }
                    for _ in n..6 {
                        v *= 10;
                    }
                    micro = v;
                    end = i;
                }
            }
        }
        Some(Time {
            end,
            hour: hour as u8,
            minute: minute as u8,
            second: second as u8,
            micro,
        })
    }

    /// `RE_DATETIME.match` plus `match_to_datetime`.
    fn match_datetime(&self, pos: usize) -> Option<Result<(usize, Temporal), &'static str>> {
        let mut year = 0u32;
        for i in 0..4 {
            year = year * 10 + digit(self.at(pos + i))?;
        }
        if self.at(pos + 4) != Some(ch('-')) {
            return None;
        }
        let month = self.two_digits(pos + 5).filter(|m| (1..=12).contains(m))?;
        if self.at(pos + 7) != Some(ch('-')) {
            return None;
        }
        let day = self.two_digits(pos + 8).filter(|d| (1..=31).contains(d))?;
        let end = pos + 10;
        let (year, month, day) = (year as i32, month as u8, day as u8);
        let validate = || -> Result<(), &'static str> {
            if year == 0 {
                return Err("year 0 is out of range");
            }
            if day > days_in_month(year, month) {
                return Err("day is out of range for month");
            }
            Ok(())
        };
        let time = match self.at(end) {
            Some(0x54 | 0x74 | 0x20) => self.match_time(end + 1),
            _ => None,
        };
        let Some(t) = time else {
            return Some(validate().map(|()| (end, Temporal::Date { year, month, day })));
        };
        let mut tend = t.end;
        let mut offset_minutes = None;
        let mut zulu = false;
        match self.at(tend) {
            Some(0x5a | 0x7a) => {
                tend += 1;
                zulu = true;
                offset_minutes = Some(0);
            }
            Some(s @ (0x2b | 0x2d)) => {
                let h = self.two_digits(tend + 1).filter(|&h| h <= 23);
                let m = self.two_digits(tend + 4).filter(|&m| m <= 59);
                if let (Some(h), Some(m), Some(0x3a)) = (h, m, self.at(tend + 3)) {
                    let total = (h * 60 + m) as i32;
                    offset_minutes = Some(if s == 0x2b { total } else { -total });
                    tend += 6;
                }
            }
            _ => {}
        }
        Some(validate().map(|()| {
            (
                tend,
                Temporal::DateTime {
                    year,
                    month,
                    day,
                    hour: t.hour,
                    minute: t.minute,
                    second: t.second,
                    micro: t.micro,
                    offset_minutes,
                    zulu,
                },
            )
        }))
    }
}

/// `int(literal, 0)` for a literal matched by `RE_NUMBER`. `Err` is the `ValueError` message.
fn make_int(lit: &str) -> Result<Value, String> {
    let (negative, rest) = match lit.as_bytes().first() {
        Some(b'-') => (true, &lit[1..]),
        Some(b'+') => (false, &lit[1..]),
        _ => (false, lit),
    };
    let (radix, body) = match rest.as_bytes() {
        [b'0', b'x', ..] => (16, &rest[2..]),
        [b'0', b'b', ..] => (2, &rest[2..]),
        [b'0', b'o', ..] => (8, &rest[2..]),
        _ => (10, rest),
    };
    let digits: String = body.chars().filter(|&c| c != '_').collect();
    if radix == 10 && digits.len() > MAX_STR_DIGITS {
        return Err(format!(
            "Exceeds the limit ({MAX_STR_DIGITS} digits) for integer string conversion: value has {} digits; use sys.set_int_max_str_digits() to increase the limit",
            digits.len()
        ));
    }
    let mut acc: Option<u64> = Some(0);
    for c in digits.chars() {
        let d = u64::from(c.to_digit(radix).unwrap_or(0));
        acc = acc
            .and_then(|a| a.checked_mul(u64::from(radix)))
            .and_then(|a| a.checked_add(d));
    }
    if let Some(a) = acc {
        if !negative {
            if let Ok(v) = i64::try_from(a) {
                return Ok(Value::Int(v));
            }
        } else if a <= i64::MAX as u64 + 1 {
            return Ok(Value::Int((a as i128).wrapping_neg() as i64));
        }
    }
    Ok(Value::BigInt {
        negative,
        radix,
        digits,
    })
}

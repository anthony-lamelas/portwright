//! A reader for the tar archives `tarfile.TarFile.open(fileobj=...)` accepts: uncompressed
//! ustar, GNU long names/links and pax headers, with `tarfile`'s header checks and messages.

use std::collections::HashMap;

const BLOCK: usize = 512;
const MAX_CHAIN: usize = 400;

/// A parsed member of the archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// Name bytes (decoded by the caller with `surrogateescape`).
    pub name: Vec<u8>,
    /// Link target bytes.
    pub linkname: Vec<u8>,
    /// The type flag byte.
    pub kind: u8,
    /// Offset of the data in the archive.
    pub offset_data: usize,
    /// File data (regular members only; shorter than `size` if the archive is truncated).
    pub data: Vec<u8>,
}

impl Member {
    /// `TarInfo.isreg()` (and `isfile()`).
    pub fn is_file(&self) -> bool {
        matches!(self.kind, b'0' | 0 | b'7' | b'S')
    }
    /// `TarInfo.islnk()`.
    pub fn is_hard_link(&self) -> bool {
        self.kind == b'1'
    }
    /// `TarInfo.issym()`.
    pub fn is_sym_link(&self) -> bool {
        self.kind == b'2'
    }
}

/// Why reading failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TarFailure {
    /// The first header could not be read: `tarfile.open` falls through to its summary error.
    Open(String),
    /// A later failure: a plain `ReadError(message)`.
    Late(String),
}

#[derive(Debug)]
enum HeaderErr {
    Empty,
    Truncated,
    Eof,
    Invalid(&'static str),
}

impl HeaderErr {
    fn message(&self) -> &'static str {
        match self {
            HeaderErr::Empty => "empty header",
            HeaderErr::Truncated => "truncated header",
            HeaderErr::Eof => "end of file header",
            HeaderErr::Invalid(m) => m,
        }
    }
}

struct Raw {
    name: Vec<u8>,
    linkname: Vec<u8>,
    kind: u8,
    size: i64,
    is_gnu: bool,
}

fn nts(s: &[u8]) -> &[u8] {
    match s.iter().position(|b| *b == 0) {
        Some(p) => s.get(..p).unwrap_or(s),
        None => s,
    }
}

fn nti(s: &[u8]) -> Result<i64, HeaderErr> {
    let Some(first) = s.first() else {
        return Ok(0);
    };
    if *first == 0o200 || *first == 0o377 {
        let mut n: i128 = 0;
        for b in s.iter().skip(1) {
            n = (n << 8) + i128::from(*b);
            if n > i128::from(i64::MAX) * 4 {
                break;
            }
        }
        if *first == 0o377 {
            n -= 1i128 << (8 * (s.len() as u32 - 1)).min(120);
        }
        return Ok(n.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64);
    }
    let t = nts(s);
    if !t.is_ascii() {
        return Err(HeaderErr::Invalid("invalid header"));
    }
    let text = String::from_utf8_lossy(t);
    let trimmed = text.trim_matches(|c: char| c.is_ascii_whitespace());
    if trimmed.is_empty() {
        return Ok(0);
    }
    let digits = trimmed.strip_prefix(['+', '-']).unwrap_or(trimmed);
    let digits = digits.replace('_', "");
    if digits.is_empty() || trimmed.contains("__") || trimmed.starts_with('_') {
        return Err(HeaderErr::Invalid("invalid header"));
    }
    match i64::from_str_radix(&digits, 8) {
        Ok(v) if trimmed.starts_with('-') => Ok(-v),
        Ok(v) => Ok(v),
        Err(_) => Err(HeaderErr::Invalid("invalid header")),
    }
}

fn block_round(n: i64) -> Result<usize, HeaderErr> {
    if n < 0 {
        return Err(HeaderErr::Invalid("invalid offset"));
    }
    let n = usize::try_from(n).unwrap_or(usize::MAX / 2);
    Ok(n.div_ceil(BLOCK).saturating_mul(BLOCK))
}

struct Reader<'a> {
    data: &'a [u8],
    offset: usize,
    global: HashMap<String, String>,
}

impl Reader<'_> {
    fn slice(&self, from: usize, len: usize) -> &[u8] {
        let start = from.min(self.data.len());
        let end = from.saturating_add(len).min(self.data.len());
        self.data.get(start..end).unwrap_or(&[])
    }

    fn header(&mut self) -> Result<Raw, HeaderErr> {
        let buf = self.slice(self.offset, BLOCK);
        if buf.is_empty() {
            return Err(HeaderErr::Empty);
        }
        if buf.len() != BLOCK {
            return Err(HeaderErr::Truncated);
        }
        if buf.iter().all(|b| *b == 0) {
            return Err(HeaderErr::Eof);
        }
        let field = |a: usize, b: usize| buf.get(a..b).unwrap_or(&[]);
        let chksum = nti(field(148, 156))?;
        let (mut unsigned, mut signed) = (256i64, 256i64);
        for (i, b) in buf.iter().enumerate() {
            if !(148..156).contains(&i) {
                unsigned += i64::from(*b);
                signed += i64::from(*b as i8);
            }
        }
        if chksum != unsigned && chksum != signed {
            return Err(HeaderErr::Invalid("bad checksum"));
        }
        let mut name = nts(field(0, 100)).to_vec();
        nti(field(100, 108))?;
        nti(field(108, 116))?;
        nti(field(116, 124))?;
        let size = nti(field(124, 136))?;
        nti(field(136, 148))?;
        let mut kind = buf.get(156).copied().unwrap_or(0);
        let linkname = nts(field(157, 257)).to_vec();
        if kind == b'3' || kind == b'4' {
            nti(field(329, 337))?;
            nti(field(337, 345))?;
        }
        let prefix = nts(field(345, 500)).to_vec();
        if kind == 0 && name.ends_with(b"/") {
            kind = b'5';
        }
        let is_gnu = matches!(kind, b'L' | b'K' | b'S');
        if !prefix.is_empty() && !is_gnu {
            let mut full = prefix;
            full.push(b'/');
            full.extend_from_slice(&name);
            name = full;
        }
        self.offset += BLOCK;
        Ok(Raw {
            name,
            linkname,
            kind,
            size,
            is_gnu,
        })
    }

    /// `TarInfo._fromtarfile` plus `_proc_member`.
    fn member(&mut self, depth: usize) -> Result<Member, HeaderErr> {
        if depth > MAX_CHAIN {
            return Err(HeaderErr::Invalid("invalid header"));
        }
        let mut raw = self.header()?;
        match raw.kind {
            b'L' | b'K' => {
                let n = block_round(raw.size)?;
                let buf = nts(self.slice(self.offset, n)).to_vec();
                self.offset = self.offset.saturating_add(n);
                let mut next = self.member_sub(depth + 1)?;
                if raw.kind == b'L' {
                    next.name = buf;
                } else {
                    next.linkname = buf;
                }
                if next.kind == b'5' {
                    while next.name.ends_with(b"/") {
                        next.name.pop();
                    }
                }
                Ok(next)
            }
            b'x' | b'g' | b'X' => {
                let n = block_round(raw.size)?;
                let buf = self.slice(self.offset, n).to_vec();
                self.offset = self.offset.saturating_add(n);
                let records = parse_pax(&buf, usize::try_from(raw.size).unwrap_or(0))?;
                if raw.kind == b'g' {
                    self.global.extend(records.clone());
                }
                let mut next = self.member_sub(depth + 1)?;
                if raw.kind != b'g' {
                    apply_pax(&mut next, &records, self);
                }
                if next.kind == b'5' {
                    while next.name.ends_with(b"/") {
                        next.name.pop();
                    }
                }
                Ok(next)
            }
            _ => {
                let supported = matches!(
                    raw.kind,
                    b'0' | 0 | b'1' | b'2' | b'5' | b'6' | b'7' | b'3' | b'4' | b'L' | b'K' | b'S'
                );
                let regular = matches!(raw.kind, b'0' | 0 | b'7' | b'S');
                let data_start = self.offset;
                let mut size = raw.size;
                let global = self.global.clone();
                let mut tmp = Member {
                    name: std::mem::take(&mut raw.name),
                    linkname: std::mem::take(&mut raw.linkname),
                    kind: raw.kind,
                    offset_data: data_start,
                    data: Vec::new(),
                };
                for (k, v) in &global {
                    if k == "size" {
                        size = v.trim().parse::<i64>().unwrap_or(0);
                    }
                }
                apply_pax_names(&mut tmp, &global);
                if regular || !supported {
                    let n = block_round(size)?;
                    self.offset = data_start.saturating_add(n);
                }
                if regular || !supported {
                    let len = usize::try_from(size).unwrap_or(0);
                    tmp.data = self.slice(data_start, len).to_vec();
                }
                if tmp.kind == b'5' {
                    while tmp.name.ends_with(b"/") {
                        tmp.name.pop();
                    }
                }
                let _ = raw.is_gnu;
                Ok(tmp)
            }
        }
    }

    fn member_sub(&mut self, depth: usize) -> Result<Member, HeaderErr> {
        // Errors inside a chained header become `SubsequentHeaderError`, a `ReadError`.
        self.member(depth)
    }
}

fn parse_pax(buf: &[u8], size: usize) -> Result<HashMap<String, String>, HeaderErr> {
    let mut out = HashMap::new();
    let buf = buf.get(..size.min(buf.len())).unwrap_or(buf);
    let mut pos = 0usize;
    while pos < buf.len() {
        let rest = buf.get(pos..).unwrap_or(&[]);
        let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
        if digits == 0 || rest.get(digits) != Some(&b' ') {
            break;
        }
        let len: usize = String::from_utf8_lossy(rest.get(..digits).unwrap_or(&[]))
            .parse()
            .unwrap_or(0);
        let kstart = digits + 1;
        let Some(eq) = rest
            .get(kstart..)
            .and_then(|r| r.iter().position(|b| *b == b'='))
        else {
            break;
        };
        if eq == 0 {
            break;
        }
        if len == 0 {
            return Err(HeaderErr::Invalid("invalid header"));
        }
        let key = rest.get(kstart..kstart + eq).unwrap_or(&[]);
        let vstart = kstart + eq + 1;
        let vend = len.saturating_sub(1);
        let value = rest.get(vstart..vend.max(vstart)).unwrap_or(&[]);
        out.insert(
            String::from_utf8_lossy(key).into_owned(),
            String::from_utf8_lossy(value).into_owned(),
        );
        pos += len;
    }
    Ok(out)
}

fn apply_pax_names(m: &mut Member, h: &HashMap<String, String>) {
    if let Some(p) = h.get("path") {
        m.name = p.clone().into_bytes();
    }
    if let Some(p) = h.get("linkpath") {
        m.linkname = p.clone().into_bytes();
    }
}

fn apply_pax(m: &mut Member, h: &HashMap<String, String>, r: &Reader<'_>) {
    apply_pax_names(m, h);
    if let Some(v) = h.get("size") {
        // The data of the following member was already sized by its own header; re-slice.
        let size = v.trim().parse::<i64>().unwrap_or(0);
        if matches!(m.kind, b'0' | 0 | b'7' | b'S') {
            let len = usize::try_from(size).unwrap_or(0);
            let start = r.offset.saturating_sub(block_round(size).unwrap_or(0));
            m.data = r.slice(start, len).to_vec();
        }
    }
}

/// Whether `data` begins like a gzip, bzip2 or xz stream (not supported here).
pub fn is_compressed(data: &[u8]) -> bool {
    data.starts_with(&[0x1f, 0x8b])
        || data.starts_with(b"BZh")
        || data.starts_with(&[0xfd, b'7', b'z', b'X', b'Z', 0])
}

/// The summary message `TarFile.open` raises when no method can read `data`.
pub fn open_failure_message(data: &[u8], tar_error: &str) -> String {
    let gz = if data.is_empty() {
        "empty file"
    } else {
        "not a gzip file"
    };
    format!(
        "file could not be opened successfully:\n- method gz: ReadError('{gz}')\n- method bz2: ReadError('not a bzip2 file')\n- method xz: ReadError('not an lzma file')\n- method tar: ReadError('{tar_error}')"
    )
}

/// The members and the stream position `tarfile` leaves after reading the headers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Archive {
    /// The members, in archive order.
    pub members: Vec<Member>,
    /// Where the stream is positioned after the last header read.
    pub end_pos: usize,
}

/// Read every member, as `TarFile.open(...)` followed by `getmembers()` does.
pub fn parse(data: &[u8]) -> Result<Archive, TarFailure> {
    let mut r = Reader {
        data,
        offset: 0,
        global: HashMap::new(),
    };
    let mut members = Vec::new();
    loop {
        // `next()` re-seeks to offset-1 and needs a byte there.
        if r.offset != 0 && r.offset > r.data.len() {
            return Err(TarFailure::Late("unexpected end of data".to_string()));
        }
        let first = members.is_empty() && r.offset == 0;
        let start = r.offset;
        match r.member(0) {
            Ok(m) => members.push(m),
            Err(e) => {
                let chained = r.offset != start;
                if chained {
                    // A header after a long-name/pax header: `SubsequentHeaderError`.
                    let msg = e.message().to_string();
                    return Err(if first {
                        TarFailure::Open(msg)
                    } else {
                        TarFailure::Late(msg)
                    });
                }
                match e {
                    HeaderErr::Eof => return Ok(finish(&r, members)),
                    HeaderErr::Empty if first => {
                        return Err(TarFailure::Open("empty file".to_string()))
                    }
                    HeaderErr::Invalid(m) if first => {
                        return Err(TarFailure::Open(m.to_string()));
                    }
                    HeaderErr::Truncated if first => {
                        return Err(TarFailure::Open("truncated header".to_string()));
                    }
                    _ => return Ok(finish(&r, members)),
                }
            }
        }
    }
}

fn finish(r: &Reader<'_>, members: Vec<Member>) -> Archive {
    Archive {
        end_pos: r.offset.saturating_add(BLOCK).min(r.data.len()),
        members,
    }
}

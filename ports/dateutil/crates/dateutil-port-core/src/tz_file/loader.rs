//! Reading the TZif binary format through an abstract stream.

use std::convert::Infallible;

/// The calls the original makes on a file object.
pub trait Stream {
    /// Error of the underlying object.
    type Err;
    /// `read(n)`; a negative `n` reads to the end.
    fn read(&mut self, n: i64) -> Result<Vec<u8>, Self::Err>;
    /// `seek(off, 1)`.
    fn seek_cur(&mut self, off: i64) -> Result<(), Self::Err>;
    /// `readline()`.
    fn readline(&mut self) -> Result<Vec<u8>, Self::Err>;
}

/// An in-memory stream with `io.BytesIO` semantics.
pub struct MemStream {
    data: Vec<u8>,
    pos: usize,
}

impl MemStream {
    /// Wrap bytes.
    pub fn new(data: Vec<u8>) -> Self {
        MemStream { data, pos: 0 }
    }
}

impl Stream for MemStream {
    type Err = Infallible;

    fn read(&mut self, n: i64) -> Result<Vec<u8>, Infallible> {
        let start = self.pos.min(self.data.len());
        let end = match usize::try_from(n) {
            Ok(n) => start.saturating_add(n).min(self.data.len()),
            Err(_) => self.data.len(),
        };
        self.pos = end.max(self.pos);
        Ok(self.data.get(start..end).unwrap_or_default().to_vec())
    }

    fn seek_cur(&mut self, off: i64) -> Result<(), Infallible> {
        let cur = i64::try_from(self.pos).unwrap_or(i64::MAX);
        self.pos = usize::try_from(cur.saturating_add(off).max(0)).unwrap_or(usize::MAX);
        Ok(())
    }

    fn readline(&mut self) -> Result<Vec<u8>, Infallible> {
        let start = self.pos.min(self.data.len());
        let rest = self.data.get(start..).unwrap_or_default();
        let end = match rest.iter().position(|&b| b == b'\n') {
            Some(i) => start + i + 1,
            None => self.data.len(),
        };
        self.pos = end.max(self.pos);
        Ok(self.data.get(start..end).unwrap_or_default().to_vec())
    }
}

/// What `load_data` returns.
#[derive(Debug, Clone, PartialEq)]
pub struct RawData {
    /// Local time type index of each transition.
    pub trans_idx: Vec<u8>,
    /// Transition times, seconds since the epoch.
    pub trans_utc: Vec<i64>,
    /// UTC offset of each local time type.
    pub utcoff: Vec<i64>,
    /// `isdst` flag of each local time type (raw byte).
    pub isdst: Vec<i64>,
    /// Abbreviation of each local time type.
    pub abbr: Vec<String>,
    /// The footer, for version 2+ files.
    pub tz_str: Option<Vec<u8>>,
}

/// Why loading failed.
#[derive(Debug)]
pub enum LoadError<E> {
    /// `ValueError(msg)`.
    Value(String),
    /// `int(version_byte)` failed for these bytes.
    BadVersion(Vec<u8>),
    /// `bytes.decode()` failed for these bytes.
    Decode(Vec<u8>),
    /// The stream raised.
    Stream(E),
}

impl<E> From<E> for LoadError<E> {
    fn from(e: E) -> Self {
        LoadError::Stream(e)
    }
}

const EOF_MSG: &str = "Invalid TZif file: unexpected end of file";

fn eof<E>() -> LoadError<E> {
    LoadError::Value(EOF_MSG.to_string())
}

struct Header {
    version: i64,
    isutcnt: i64,
    isstdcnt: i64,
    leapcnt: i64,
    timecnt: i64,
    typecnt: i64,
    charcnt: i64,
}

fn be_i32(b: &[u8]) -> i64 {
    let mut a = [0u8; 4];
    a.copy_from_slice(b);
    i64::from(i32::from_be_bytes(a))
}

fn read_header<S: Stream>(s: &mut S) -> Result<Header, LoadError<S::Err>> {
    if s.read(4)? != b"TZif" {
        return Err(LoadError::Value(
            "Invalid TZif file: magic not found".to_string(),
        ));
    }
    let v = s.read(1)?;
    let version = if v == [0] {
        1
    } else {
        match v.as_slice() {
            [d @ b'0'..=b'9'] => i64::from(d - b'0'),
            _ => return Err(LoadError::BadVersion(v)),
        }
    };
    s.read(15)?;
    let body = s.read(24)?;
    if body.len() != 24 {
        return Err(eof());
    }
    let f = |i: usize| be_i32(body.get(i * 4..i * 4 + 4).unwrap_or(&[0, 0, 0, 0]));
    Ok(Header {
        version,
        isutcnt: f(0),
        isstdcnt: f(1),
        leapcnt: f(2),
        timecnt: f(3),
        typecnt: f(4),
        charcnt: f(5),
    })
}

/// Python's `bytes.find(b"\0", start)` followed by the slice `[start:end]`, decoded as UTF-8.
fn get_abbr<E>(chars: &[u8], idx: i64) -> Result<String, LoadError<E>> {
    let len = i64::try_from(chars.len()).unwrap_or(i64::MAX);
    let mut start = idx;
    if start < 0 {
        start = (start + len).max(0);
    }
    let end: i64 = if start > len {
        -1
    } else {
        let from = usize::try_from(start).unwrap_or(0);
        match chars
            .get(from..)
            .and_then(|r| r.iter().position(|&b| b == 0))
        {
            Some(p) => start + i64::try_from(p).unwrap_or(0),
            None => -1,
        }
    };
    let norm = |i: i64| {
        let i = if i < 0 { i + len } else { i };
        usize::try_from(i.clamp(0, len)).unwrap_or(0)
    };
    let (a, b) = (norm(idx), norm(end));
    let slice = if a < b {
        chars.get(a..b).unwrap_or_default()
    } else {
        &[]
    };
    match std::str::from_utf8(slice) {
        Ok(s) => Ok(s.to_string()),
        Err(_) => Err(LoadError::Decode(slice.to_vec())),
    }
}

/// Port of `_load_data`.
pub fn load_data<S: Stream>(s: &mut S) -> Result<RawData, LoadError<S::Err>> {
    let mut header = read_header(s)?;
    let time_size: i64;
    if header.version == 1 {
        time_size = 4;
    } else {
        time_size = 8;
        let skip = header.timecnt * 5
            + header.typecnt * 6
            + header.charcnt
            + header.leapcnt * 8
            + header.isstdcnt
            + header.isutcnt;
        s.seek_cur(skip)?;
        header = read_header(s)?;
    }
    let (typecnt, timecnt, charcnt) = (header.typecnt, header.timecnt, header.charcnt);

    let mut trans_utc = Vec::new();
    let mut trans_idx = Vec::new();
    if timecnt != 0 {
        let raw = s.read(timecnt.saturating_mul(time_size))?;
        if timecnt < 0 || i64::try_from(raw.len()).ok() != Some(timecnt * time_size) {
            return Err(eof());
        }
        let step = usize::try_from(time_size).unwrap_or(4);
        for c in raw.chunks_exact(step) {
            trans_utc.push(if step == 4 {
                be_i32(c)
            } else {
                let mut a = [0u8; 8];
                a.copy_from_slice(c);
                i64::from_be_bytes(a)
            });
        }
        trans_idx = s.read(timecnt)?;
        if i64::try_from(trans_idx.len()).ok() != Some(timecnt) {
            return Err(eof());
        }
        let max = trans_idx.iter().copied().max().unwrap_or(0);
        if i64::from(max) >= typecnt {
            return Err(LoadError::Value(format!(
                "Invalid transition index found while reading TZif: {max}"
            )));
        }
    }

    let mut utcoff = Vec::new();
    let mut isdst = Vec::new();
    let mut abbrind = Vec::new();
    if typecnt != 0 {
        if typecnt < 0 {
            return Err(LoadError::Value(
                "not enough values to unpack (expected 3, got 0)".to_string(),
            ));
        }
        for _ in 0..typecnt {
            let b = s.read(6)?;
            if b.len() != 6 {
                return Err(eof());
            }
            utcoff.push(be_i32(b.get(0..4).unwrap_or(&[0; 4])));
            isdst.push(i64::from(i8::from_be_bytes([b
                .get(4)
                .copied()
                .unwrap_or(0)])));
            abbrind.push(i64::from(i8::from_be_bytes([b
                .get(5)
                .copied()
                .unwrap_or(0)])));
        }
    }

    let abbr_chars = s.read(charcnt)?;
    let mut abbr = Vec::with_capacity(abbrind.len());
    for &i in &abbrind {
        abbr.push(get_abbr(&abbr_chars, i)?);
    }

    s.seek_cur(header.isutcnt + header.isstdcnt + header.leapcnt * (time_size + 4))?;
    let tz_str = if header.version >= 2 {
        let c = s.read(1)?;
        if c != b"\n" {
            return Err(LoadError::Value(format!(
                "Invalid TZif file: expected newline, got {}",
                bytes_repr(&c)
            )));
        }
        let mut line = s.readline()?;
        if line.last() != Some(&b'\n') {
            return Err(eof());
        }
        while line.last() == Some(&b'\n') {
            line.pop();
        }
        Some(line)
    } else {
        None
    };
    Ok(RawData {
        trans_idx,
        trans_utc,
        utcoff,
        isdst,
        abbr,
        tz_str,
    })
}

/// `repr(bytes)` as CPython prints it.
pub fn bytes_repr(b: &[u8]) -> String {
    let quote = if b.contains(&b'\'') && !b.contains(&b'"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::from("b");
    out.push(quote);
    for &c in b {
        match c {
            b'\\' => out.push_str("\\\\"),
            b'\t' => out.push_str("\\t"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            c if char::from(c) == quote => {
                out.push('\\');
                out.push(quote);
            }
            0x20..=0x7e => out.push(char::from(c)),
            c => out.push_str(&format!("\\x{c:02x}")),
        }
    }
    out.push(quote);
    out
}

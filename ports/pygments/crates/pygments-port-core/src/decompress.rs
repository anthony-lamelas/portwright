//! Decompression of gzip and bzip2 data, with the error classes of CPython's
//! `gzip.decompress` and `bz2.decompress` (the bindings may not import those modules).

/// What went wrong, named after the Python exception that CPython raises.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DecompressError {
    /// An `OSError` (`gzip.BadGzipFile`, or `OSError` from bz2).
    Os(String),
    /// `EOFError`
    Eof(String),
    /// `zlib.error`
    Zlib(String),
    /// `ValueError`
    Value(String),
}

const EOF_MSG: &str = "Compressed file ended before the end-of-stream marker was reached";

enum Inflate {
    Truncated,
    Data(&'static str),
}

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    bit: u32,
    nbits: u32,
}

impl Bits<'_> {
    fn need(&mut self, n: u32) -> Result<(), Inflate> {
        while self.nbits < n {
            let b = *self.data.get(self.pos).ok_or(Inflate::Truncated)?;
            self.pos += 1;
            self.bit |= u32::from(b) << self.nbits;
            self.nbits += 8;
        }
        Ok(())
    }

    fn take(&mut self, n: u32) -> Result<u32, Inflate> {
        if n == 0 {
            return Ok(0);
        }
        self.need(n)?;
        let v = self.bit & ((1u32 << n) - 1);
        self.bit >>= n;
        self.nbits -= n;
        Ok(v)
    }
}

struct Huff {
    count: [u16; 16],
    symbol: Vec<u16>,
    /// `Some(is_codes)` when no symbol has a code (zlib builds a one-bit table of
    /// invalid entries; the code-length table then decodes everything as length 0).
    empty: Option<bool>,
}

impl Huff {
    fn build(lengths: &[u8], is_codes: bool) -> Result<Self, &'static str> {
        let mut count = [0u16; 16];
        for &l in lengths {
            count[usize::from(l)] += 1;
        }
        let mut left: i32 = 1;
        let mut max = 0;
        for (len, &c) in count.iter().enumerate().skip(1) {
            left = (left << 1) - i32::from(c);
            if left < 0 {
                return Err("");
            }
            if c > 0 {
                max = len;
            }
        }
        if max > 0 && left > 0 && (is_codes || max != 1) {
            return Err("");
        }
        let mut offs = [0u16; 16];
        for len in 1..15 {
            offs[len + 1] = offs[len] + count[len];
        }
        let mut symbol = vec![0u16; lengths.len()];
        for (sym, &l) in lengths.iter().enumerate() {
            if l != 0 {
                let o = usize::from(offs[usize::from(l)]);
                if let Some(slot) = symbol.get_mut(o) {
                    *slot = sym as u16;
                }
                offs[usize::from(l)] += 1;
            }
        }
        count[0] = 0;
        let empty = (max == 0).then_some(is_codes);
        Ok(Self {
            count,
            symbol,
            empty,
        })
    }

    fn decode(&self, b: &mut Bits<'_>, invalid: &'static str) -> Result<usize, Inflate> {
        if let Some(is_codes) = self.empty {
            b.take(1)?;
            return if is_codes {
                Ok(0)
            } else {
                Err(Inflate::Data(invalid))
            };
        }
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for len in 1..16 {
            code |= b.take(1)? as i32;
            let c = i32::from(self.count[len]);
            if code - c < first {
                let i =
                    usize::try_from(index + (code - first)).map_err(|_| Inflate::Data(invalid))?;
                return self
                    .symbol
                    .get(i)
                    .map(|&s| usize::from(s))
                    .ok_or(Inflate::Data(invalid));
            }
            index += c;
            first += c;
            first <<= 1;
            code <<= 1;
        }
        Err(Inflate::Data(invalid))
    }
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

/// Raw deflate. Returns the output and the number of input bytes consumed.
fn inflate(data: &[u8]) -> Result<(Vec<u8>, usize), Inflate> {
    let mut b = Bits {
        data,
        pos: 0,
        bit: 0,
        nbits: 0,
    };
    let mut out: Vec<u8> = Vec::new();
    loop {
        let last = b.take(1)?;
        match b.take(2)? {
            0 => {
                b.bit = 0;
                b.nbits = 0;
                let hdr = data.get(b.pos..b.pos + 4).ok_or(Inflate::Truncated)?;
                let len = usize::from(u16::from_le_bytes([hdr[0], hdr[1]]));
                let nlen = usize::from(u16::from_le_bytes([hdr[2], hdr[3]]));
                if len != (!nlen & 0xffff) {
                    return Err(Inflate::Data("invalid stored block lengths"));
                }
                b.pos += 4;
                let chunk = data.get(b.pos..b.pos + len).ok_or(Inflate::Truncated)?;
                out.extend_from_slice(chunk);
                b.pos += len;
            }
            t @ (1 | 2) => {
                let (lit, dist) = if t == 1 {
                    let mut l = [8u8; 288];
                    l[144..256].fill(9);
                    l[256..280].fill(7);
                    let lit = Huff::build(&l, false).map_err(Inflate::Data)?;
                    let dist = Huff::build(&[5u8; 32], false).map_err(Inflate::Data)?;
                    (lit, dist)
                } else {
                    let nlen = b.take(5)? as usize + 257;
                    let ndist = b.take(5)? as usize + 1;
                    let ncode = b.take(4)? as usize + 4;
                    if nlen > 286 || ndist > 30 {
                        return Err(Inflate::Data("too many length or distance symbols"));
                    }
                    const ORDER: [usize; 19] = [
                        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
                    ];
                    let mut cl = [0u8; 19];
                    for &o in ORDER.iter().take(ncode) {
                        cl[o] = b.take(3)? as u8;
                    }
                    let clh = Huff::build(&cl, true)
                        .map_err(|_| Inflate::Data("invalid code lengths set"))?;
                    let mut lens = vec![0u8; nlen + ndist];
                    let mut i = 0;
                    while i < nlen + ndist {
                        let sym = clh.decode(&mut b, "invalid code lengths set")?;
                        if sym < 16 {
                            lens[i] = sym as u8;
                            i += 1;
                        } else {
                            let (prev, rep) = match sym {
                                16 => {
                                    if i == 0 {
                                        return Err(Inflate::Data("invalid bit length repeat"));
                                    }
                                    (lens[i - 1], 3 + b.take(2)? as usize)
                                }
                                17 => (0, 3 + b.take(3)? as usize),
                                _ => (0, 11 + b.take(7)? as usize),
                            };
                            if i + rep > nlen + ndist {
                                return Err(Inflate::Data("invalid bit length repeat"));
                            }
                            lens[i..i + rep].fill(prev);
                            i += rep;
                        }
                    }
                    if lens[256] == 0 {
                        return Err(Inflate::Data("invalid code -- missing end-of-block"));
                    }
                    let lit = Huff::build(&lens[..nlen], false)
                        .map_err(|_| Inflate::Data("invalid literal/lengths set"))?;
                    let dist = Huff::build(&lens[nlen..], false)
                        .map_err(|_| Inflate::Data("invalid distances set"))?;
                    (lit, dist)
                };
                loop {
                    let sym = lit.decode(&mut b, "invalid literal/length code")?;
                    if sym < 256 {
                        out.push(sym as u8);
                    } else if sym == 256 {
                        break;
                    } else {
                        let s = sym - 257;
                        if s >= 29 {
                            return Err(Inflate::Data("invalid literal/length code"));
                        }
                        let len =
                            usize::from(LEN_BASE[s]) + b.take(u32::from(LEN_EXTRA[s]))? as usize;
                        let ds = dist.decode(&mut b, "invalid distance code")?;
                        if ds >= 30 {
                            return Err(Inflate::Data("invalid distance code"));
                        }
                        let d = usize::from(DIST_BASE[ds])
                            + b.take(u32::from(DIST_EXTRA[ds]))? as usize;
                        if d > out.len() {
                            return Err(Inflate::Data("invalid distance too far back"));
                        }
                        for _ in 0..len {
                            let v = out[out.len() - d];
                            out.push(v);
                        }
                    }
                }
            }
            _ => return Err(Inflate::Data("invalid block type")),
        }
        if last == 1 {
            break;
        }
    }
    // Whole unread bytes in the bit buffer are given back.
    let unread = (b.nbits / 8) as usize;
    Ok((out, b.pos - unread))
}

const CRC_POLY: u32 = 0xEDB8_8320;

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ CRC_POLY
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn read_exact<'a>(data: &'a [u8], pos: &mut usize, n: usize) -> Result<&'a [u8], DecompressError> {
    let s = data
        .get(*pos..*pos + n)
        .ok_or_else(|| DecompressError::Eof(EOF_MSG.into()))?;
    *pos += n;
    Ok(s)
}

/// `gzip.decompress` (CPython 3.12).
///
/// # Errors
/// As the Python function raises.
pub fn gzip_decompress(input: &[u8]) -> Result<Vec<u8>, DecompressError> {
    let mut members: Vec<u8> = Vec::new();
    let mut data = input;
    loop {
        let mut pos = 0usize;
        let magic = data.get(..2).unwrap_or(data);
        if magic.is_empty() {
            return Ok(members);
        }
        if magic != [0x1f, 0x8b] {
            return Err(DecompressError::Os(format!(
                "Not a gzipped file ({})",
                bytes_repr(magic)
            )));
        }
        pos += magic.len();
        let h = read_exact(data, &mut pos, 8)?;
        let (method, flag) = (h[0], h[1]);
        if method != 8 {
            return Err(DecompressError::Os("Unknown compression method".into()));
        }
        if flag & 4 != 0 {
            let l = read_exact(data, &mut pos, 2)?;
            let n = usize::from(u16::from_le_bytes([l[0], l[1]]));
            read_exact(data, &mut pos, n)?;
        }
        for bit in [8u8, 16] {
            if flag & bit != 0 {
                loop {
                    match data.get(pos) {
                        None => break,
                        Some(&c) => {
                            pos += 1;
                            if c == 0 {
                                break;
                            }
                        }
                    }
                }
            }
        }
        if flag & 2 != 0 {
            read_exact(data, &mut pos, 2)?;
        }
        let body = data.get(pos..).unwrap_or(&[]);
        let (out, used) = match inflate(body) {
            Ok(v) => v,
            Err(Inflate::Truncated) => return Err(DecompressError::Eof(EOF_MSG.into())),
            Err(Inflate::Data(m)) => {
                return Err(DecompressError::Zlib(format!(
                    "Error -3 while decompressing data: {m}"
                )))
            }
        };
        let rest = body.get(used..).unwrap_or(&[]);
        if rest.len() < 8 {
            return Err(DecompressError::Eof(EOF_MSG.into()));
        }
        let crc = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]);
        let len = u32::from_le_bytes([rest[4], rest[5], rest[6], rest[7]]);
        if crc != crc32(&out) {
            return Err(DecompressError::Os("CRC check failed".into()));
        }
        if u64::from(len) != (out.len() as u64 & 0xffff_ffff) {
            return Err(DecompressError::Os(
                "Incorrect length of data produced".into(),
            ));
        }
        members.extend_from_slice(&out);
        let tail = &rest[8..];
        let skip = tail.iter().take_while(|&&c| c == 0).count();
        data = &tail[skip..];
    }
}

/// `repr` of a short bytes object.
fn bytes_repr(b: &[u8]) -> String {
    let quote = if b.contains(&b'\'') && !b.contains(&b'"') {
        '"'
    } else {
        '\''
    };
    let mut s = String::new();
    s.push('b');
    s.push(quote);
    for &c in b {
        match c {
            b'\\' => s.push_str("\\\\"),
            b'\t' => s.push_str("\\t"),
            b'\n' => s.push_str("\\n"),
            b'\r' => s.push_str("\\r"),
            c if c == quote as u8 => {
                s.push('\\');
                s.push(c as char);
            }
            0x20..=0x7e => s.push(c as char),
            c => s.push_str(&format!("\\x{c:02x}")),
        }
    }
    s.push(quote);
    s
}

// ------------------------------------------------------------------ bzip2

enum Bz {
    Truncated,
    Invalid,
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit: u64,
    nbits: u32,
}

impl BitReader<'_> {
    fn take(&mut self, n: u32) -> Result<u32, Bz> {
        while self.nbits < n {
            let b = *self.data.get(self.pos).ok_or(Bz::Truncated)?;
            self.pos += 1;
            self.bit = (self.bit << 8) | u64::from(b);
            self.nbits += 8;
        }
        self.nbits -= n;
        let v = (self.bit >> self.nbits) & ((1u64 << n) - 1);
        Ok(v as u32)
    }
}

fn bz_crc_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    for (i, slot) in t.iter_mut().enumerate() {
        let mut c = (i as u32) << 24;
        for _ in 0..8 {
            c = if c & 0x8000_0000 != 0 {
                (c << 1) ^ 0x04c1_1db7
            } else {
                c << 1
            };
        }
        *slot = c;
    }
    t
}

struct BzHuff {
    limit: [i32; 22],
    base: [i32; 22],
    perm: Vec<u16>,
    min: u32,
}

impl BzHuff {
    fn build(lens: &[u8]) -> Self {
        let min = u32::from(lens.iter().copied().min().unwrap_or(1));
        let max = u32::from(lens.iter().copied().max().unwrap_or(1));
        let mut perm = Vec::new();
        for l in min..=max {
            for (s, &len) in lens.iter().enumerate() {
                if u32::from(len) == l {
                    perm.push(s as u16);
                }
            }
        }
        let mut count = [0i32; 23];
        for &l in lens {
            count[usize::from(l)] += 1;
        }
        let mut limit = [0i32; 22];
        let mut base = [0i32; 22];
        let mut code = 0i32;
        let mut idx = 0i32;
        for l in min..=max {
            let c = count[l as usize];
            base[l as usize] = idx - code;
            code += c;
            idx += c;
            limit[l as usize] = code - 1;
            code <<= 1;
        }
        for slot in base.iter_mut().skip(max as usize + 1) {
            *slot = lens.len() as i32;
        }
        Self {
            limit,
            base,
            perm,
            min,
        }
    }

    fn decode(&self, r: &mut BitReader<'_>) -> Result<usize, Bz> {
        let mut len = self.min;
        let mut code = r.take(len)? as i32;
        loop {
            // Past the longest length libbz2 keeps reading bits until 20.
            if len > 20 {
                return Err(Bz::Invalid);
            }
            if code <= self.limit[len as usize] {
                let i = usize::try_from(code + self.base[len as usize]).map_err(|_| Bz::Invalid)?;
                return self.perm.get(i).map(|&s| usize::from(s)).ok_or(Bz::Invalid);
            }
            code = (code << 1) | r.take(1)? as i32;
            len += 1;
        }
    }
}

/// One bzip2 stream: its output and the number of bytes consumed.
fn bz_stream(data: &[u8]) -> Result<(Vec<u8>, usize), Bz> {
    let mut r = BitReader {
        data,
        pos: 0,
        bit: 0,
        nbits: 0,
    };
    if r.take(8)? != 0x42 || r.take(8)? != 0x5a || r.take(8)? != 0x68 {
        return Err(Bz::Invalid);
    }
    let level = r.take(8)?;
    if !(0x31..=0x39).contains(&level) {
        return Err(Bz::Invalid);
    }
    let block_max = (level - 0x30) as usize * 100_000;
    let crctab = bz_crc_table();
    let mut out = Vec::new();
    let mut combined: u32 = 0;
    loop {
        // libbz2 checks the magic byte by byte, so a wrong byte is reported
        // before the rest of the stream is known to be truncated.
        let first_byte = r.take(8)?;
        let (magic, is_end): (&[u32], bool) = match first_byte {
            0x17 => (&[0x72, 0x45, 0x38, 0x50, 0x90], true),
            0x31 => (&[0x41, 0x59, 0x26, 0x53, 0x59], false),
            _ => return Err(Bz::Invalid),
        };
        for &m in magic {
            if r.take(8)? != m {
                return Err(Bz::Invalid);
            }
        }
        let crc = r.take(32)?;
        if is_end {
            if crc != combined {
                return Err(Bz::Invalid);
            }
            break;
        }
        let randomised = r.take(1)? != 0;
        let orig_ptr = r.take(24)? as usize;
        if orig_ptr > 10 + block_max {
            return Err(Bz::Invalid);
        }
        let used_groups = r.take(16)?;
        let mut seq: Vec<u8> = Vec::new();
        for i in 0..16u32 {
            if used_groups & (0x8000 >> i) != 0 {
                let bits = r.take(16)?;
                for j in 0..16u32 {
                    if bits & (0x8000 >> j) != 0 {
                        seq.push((i * 16 + j) as u8);
                    }
                }
            }
        }
        if seq.is_empty() {
            return Err(Bz::Invalid);
        }
        let alpha = seq.len() + 2;
        let ngroups = r.take(3)? as usize;
        if !(2..=6).contains(&ngroups) {
            return Err(Bz::Invalid);
        }
        let nsel = r.take(15)? as usize;
        if nsel == 0 {
            return Err(Bz::Invalid);
        }
        let mut mtf_sel: Vec<u8> = (0..ngroups as u8).collect();
        let mut selectors = Vec::with_capacity(nsel);
        for _ in 0..nsel {
            let mut j = 0usize;
            while r.take(1)? == 1 {
                j += 1;
                if j >= ngroups {
                    return Err(Bz::Invalid);
                }
            }
            let v = mtf_sel.remove(j);
            mtf_sel.insert(0, v);
            if selectors.len() < 18002 {
                selectors.push(v);
            }
        }
        let mut tables = Vec::new();
        for _ in 0..ngroups {
            let mut cur = r.take(5)? as i32;
            let mut lens = Vec::with_capacity(alpha);
            for _ in 0..alpha {
                loop {
                    if !(1..=20).contains(&cur) {
                        return Err(Bz::Invalid);
                    }
                    if r.take(1)? == 0 {
                        break;
                    }
                    if r.take(1)? == 0 {
                        cur += 1;
                    } else {
                        cur -= 1;
                    }
                }
                lens.push(cur as u8);
            }
            tables.push(BzHuff::build(&lens));
        }
        // Huffman + MTF + zero-run decoding.
        let eob = alpha - 1;
        let mut mtf: Vec<u8> = seq.clone();
        let mut tt: Vec<u8> = Vec::new();
        let mut run: usize = 0;
        let mut run_bit: usize = 1;
        let mut count_in_group = 0usize;
        let mut sel_idx = 0usize;
        let mut cur_table = &tables[0];
        loop {
            if count_in_group == 0 {
                let s = *selectors.get(sel_idx).ok_or(Bz::Invalid)?;
                cur_table = tables.get(usize::from(s)).ok_or(Bz::Invalid)?;
                sel_idx += 1;
                count_in_group = 50;
            }
            count_in_group -= 1;
            let sym = cur_table.decode(&mut r)?;
            if sym <= 1 {
                if run_bit >= 2 * 1024 * 1024 {
                    return Err(Bz::Invalid);
                }
                run += run_bit << sym;
                run_bit <<= 1;
                continue;
            }
            if run > 0 {
                if tt.len() + run > block_max {
                    return Err(Bz::Invalid);
                }
                let b = mtf[0];
                tt.extend(std::iter::repeat_n(b, run));
                run = 0;
                run_bit = 1;
            }
            if sym == eob {
                break;
            }
            let idx = sym - 1;
            if idx >= mtf.len() || tt.len() >= block_max {
                return Err(Bz::Invalid);
            }
            let v = mtf.remove(idx);
            mtf.insert(0, v);
            tt.push(v);
        }
        if orig_ptr >= tt.len() {
            return Err(Bz::Invalid);
        }
        // A randomised block flips one bit every few hundred bytes, the first at
        // byte 617 (later offsets come from libbz2's table, which isn't carried
        // here), so longer ones can't match their CRC.
        if randomised && tt.len() > 617 {
            return Err(Bz::Invalid);
        }
        // Inverse BWT.
        let mut cftab = [0usize; 257];
        for &b in &tt {
            cftab[usize::from(b) + 1] += 1;
        }
        for i in 0..256 {
            cftab[i + 1] += cftab[i];
        }
        let mut next = vec![0u32; tt.len()];
        for (i, &b) in tt.iter().enumerate() {
            let slot = &mut cftab[usize::from(b)];
            next[*slot] = i as u32;
            *slot += 1;
        }
        let mut pos = next[orig_ptr] as usize;
        let mut block = Vec::with_capacity(tt.len());
        for _ in 0..tt.len() {
            block.push(tt[pos]);
            pos = next[pos] as usize;
        }
        // Undo the initial run-length encoding.
        let mut dec: Vec<u8> = Vec::with_capacity(block.len());
        let mut i = 0;
        let mut same = 0;
        let mut last: Option<u8> = None;
        while i < block.len() {
            let c = block[i];
            i += 1;
            if same == 4 {
                dec.extend(std::iter::repeat_n(last.unwrap_or(0), usize::from(c)));
                same = 0;
                last = None;
                continue;
            }
            if Some(c) == last {
                same += 1;
            } else {
                same = 1;
                last = Some(c);
            }
            dec.push(c);
        }
        let mut calc = !0u32;
        for &byte in &dec {
            calc = (calc << 8) ^ crctab[((calc >> 24) as u8 ^ byte) as usize];
        }
        calc = !calc;
        if calc != crc {
            return Err(Bz::Invalid);
        }
        combined = combined.rotate_left(1) ^ crc;
        out.extend_from_slice(&dec);
    }
    Ok((out, r.pos))
}

/// `bz2.decompress` (CPython 3.12).
///
/// # Errors
/// As the Python function raises.
pub fn bz2_decompress(input: &[u8]) -> Result<Vec<u8>, DecompressError> {
    let mut results: Vec<u8> = Vec::new();
    let mut data = input;
    let mut first = true;
    while !data.is_empty() {
        match bz_stream(data) {
            Ok((out, used)) => {
                results.extend_from_slice(&out);
                data = data.get(used..).unwrap_or(&[]);
            }
            Err(Bz::Invalid) => {
                if first {
                    return Err(DecompressError::Os("Invalid data stream".into()));
                }
                break;
            }
            Err(Bz::Truncated) => {
                return Err(DecompressError::Value(
                    "Compressed data ended before the end-of-stream marker was reached".into(),
                ))
            }
        }
        first = false;
    }
    Ok(results)
}

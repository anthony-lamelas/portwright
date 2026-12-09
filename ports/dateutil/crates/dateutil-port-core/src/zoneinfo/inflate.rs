//! A small DEFLATE / gzip decoder (RFC 1951, RFC 1952) for legacy zoneinfo tarballs.

/// Why a stream could not be decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InflateError;

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    bit: u32,
    count: u32,
}

impl<'a> Bits<'a> {
    fn need(&mut self, n: u32) -> Result<(), InflateError> {
        while self.count < n {
            let b = *self.data.get(self.pos).ok_or(InflateError)?;
            self.pos += 1;
            self.bit |= u32::from(b) << self.count;
            self.count += 8;
        }
        Ok(())
    }

    fn take(&mut self, n: u32) -> Result<u32, InflateError> {
        if n == 0 {
            return Ok(0);
        }
        self.need(n)?;
        let v = self.bit & ((1u32 << n) - 1);
        self.bit >>= n;
        self.count -= n;
        Ok(v)
    }
}

struct Huffman {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Huffman {
    fn new(lengths: &[u8]) -> Self {
        let mut counts = [0u16; 16];
        for &l in lengths {
            counts[usize::from(l)] += 1;
        }
        counts[0] = 0;
        let mut offs = [0u16; 16];
        for i in 1..16 {
            offs[i] = offs[i - 1] + counts[i - 1];
        }
        let mut symbols = vec![0u16; lengths.len()];
        for (sym, &l) in lengths.iter().enumerate() {
            if l != 0 {
                let o = &mut offs[usize::from(l)];
                if let Some(slot) = symbols.get_mut(usize::from(*o)) {
                    *slot = sym as u16;
                }
                *o += 1;
            }
        }
        Huffman { counts, symbols }
    }

    fn decode(&self, bits: &mut Bits<'_>) -> Result<u16, InflateError> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= bits.take(1)? as i32;
            let count = i32::from(self.counts[len]);
            if code - count < first {
                let i = usize::try_from(index + (code - first)).map_err(|_| InflateError)?;
                return self.symbols.get(i).copied().ok_or(InflateError);
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        Err(InflateError)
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

fn codes(
    bits: &mut Bits<'_>,
    out: &mut Vec<u8>,
    lit: &Huffman,
    dist: &Huffman,
) -> Result<(), InflateError> {
    loop {
        let sym = usize::from(lit.decode(bits)?);
        if sym < 256 {
            out.push(sym as u8);
        } else if sym == 256 {
            return Ok(());
        } else {
            let s = sym - 257;
            let base = *LEN_BASE.get(s).ok_or(InflateError)?;
            let extra = *LEN_EXTRA.get(s).ok_or(InflateError)?;
            let len = usize::from(base) + bits.take(u32::from(extra))? as usize;
            let ds = usize::from(dist.decode(bits)?);
            let db = *DIST_BASE.get(ds).ok_or(InflateError)?;
            let de = *DIST_EXTRA.get(ds).ok_or(InflateError)?;
            let d = usize::from(db) + bits.take(u32::from(de))? as usize;
            if d > out.len() {
                return Err(InflateError);
            }
            let start = out.len() - d;
            for i in 0..len {
                let b = out[start + i];
                out.push(b);
            }
        }
    }
}

fn dynamic(bits: &mut Bits<'_>) -> Result<(Huffman, Huffman), InflateError> {
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let nlen = bits.take(5)? as usize + 257;
    let ndist = bits.take(5)? as usize + 1;
    let ncode = bits.take(4)? as usize + 4;
    if nlen > 286 || ndist > 30 {
        return Err(InflateError);
    }
    let mut lengths = [0u8; 19];
    for &o in ORDER.iter().take(ncode) {
        lengths[o] = bits.take(3)? as u8;
    }
    let lencode = Huffman::new(&lengths);
    let mut all = vec![0u8; nlen + ndist];
    let mut i = 0;
    while i < nlen + ndist {
        let sym = lencode.decode(bits)?;
        if sym < 16 {
            all[i] = sym as u8;
            i += 1;
        } else {
            let (prev, rep) = match sym {
                16 => {
                    if i == 0 {
                        return Err(InflateError);
                    }
                    (all[i - 1], 3 + bits.take(2)? as usize)
                }
                17 => (0, 3 + bits.take(3)? as usize),
                _ => (0, 11 + bits.take(7)? as usize),
            };
            if i + rep > nlen + ndist {
                return Err(InflateError);
            }
            for slot in all.iter_mut().skip(i).take(rep) {
                *slot = prev;
            }
            i += rep;
        }
    }
    Ok((Huffman::new(&all[..nlen]), Huffman::new(&all[nlen..])))
}

/// Decode a raw DEFLATE stream; returns the data and the number of input bytes used.
pub fn inflate(data: &[u8]) -> Result<(Vec<u8>, usize), InflateError> {
    let mut bits = Bits {
        data,
        pos: 0,
        bit: 0,
        count: 0,
    };
    let mut out = Vec::new();
    loop {
        let last = bits.take(1)?;
        match bits.take(2)? {
            0 => {
                bits.bit = 0;
                bits.count = 0;
                let p = bits.pos;
                let hdr = data.get(p..p + 4).ok_or(InflateError)?;
                let len = usize::from(u16::from_le_bytes([hdr[0], hdr[1]]));
                let nlen = u16::from_le_bytes([hdr[2], hdr[3]]);
                if nlen != !(len as u16) {
                    return Err(InflateError);
                }
                let body = data.get(p + 4..p + 4 + len).ok_or(InflateError)?;
                out.extend_from_slice(body);
                bits.pos = p + 4 + len;
            }
            1 => {
                let mut l = [8u8; 288];
                for x in l.iter_mut().take(256).skip(144) {
                    *x = 9;
                }
                for x in l.iter_mut().take(280).skip(256) {
                    *x = 7;
                }
                codes(
                    &mut bits,
                    &mut out,
                    &Huffman::new(&l),
                    &Huffman::new(&[5u8; 30]),
                )?;
            }
            2 => {
                let (lit, dist) = dynamic(&mut bits)?;
                codes(&mut bits, &mut out, &lit, &dist)?;
            }
            _ => return Err(InflateError),
        }
        if last == 1 {
            // Whole unused bytes in the bit buffer go back to the input.
            let used = bits.pos - (bits.count / 8) as usize;
            return Ok((out, used));
        }
    }
}

/// Decode concatenated gzip members.
pub fn gunzip(data: &[u8]) -> Result<Vec<u8>, InflateError> {
    let mut out = Vec::new();
    let mut p = 0usize;
    while p < data.len() {
        let h = data.get(p..p + 10).ok_or(InflateError)?;
        if h[0] != 0x1f || h[1] != 0x8b || h[2] != 8 {
            if p > 0 {
                break;
            }
            return Err(InflateError);
        }
        let flg = h[3];
        p += 10;
        if flg & 4 != 0 {
            let l = data.get(p..p + 2).ok_or(InflateError)?;
            p += 2 + usize::from(u16::from_le_bytes([l[0], l[1]]));
        }
        for bit in [8u8, 16] {
            if flg & bit != 0 {
                let n = data
                    .get(p..)
                    .and_then(|s| s.iter().position(|&b| b == 0))
                    .ok_or(InflateError)?;
                p += n + 1;
            }
        }
        if flg & 2 != 0 {
            p += 2;
        }
        let (chunk, used) = inflate(data.get(p..).ok_or(InflateError)?)?;
        out.extend_from_slice(&chunk);
        p += used + 8;
    }
    Ok(out)
}

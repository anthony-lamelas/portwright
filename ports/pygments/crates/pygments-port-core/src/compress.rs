//! Minimal gzip (stored deflate blocks) and bzip2 (flat Huffman) writers.
//!
//! The output is valid for any standard decompressor; it is not size-optimal.

fn crc32_gzip(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// The 10-byte gzip header written by `gzip.GzipFile('', 'wb', 9, ...)`.
pub fn gzip_header() -> Vec<u8> {
    vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 2, 3]
}

/// Deflate (stored blocks) body and trailer for `data`.
pub fn gzip_body(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 16);
    if data.is_empty() {
        out.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
    } else {
        let mut chunks = data.chunks(65535).peekable();
        while let Some(c) = chunks.next() {
            let last = chunks.peek().is_none();
            out.push(u8::from(last));
            let n = c.len() as u16;
            out.extend_from_slice(&n.to_le_bytes());
            out.extend_from_slice(&(!n).to_le_bytes());
            out.extend_from_slice(c);
        }
    }
    out.extend_from_slice(&crc32_gzip(data).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

struct BitWriter {
    out: Vec<u8>,
    acc: u64,
    nbits: u32,
}

impl BitWriter {
    fn put(&mut self, value: u64, n: u32) {
        self.acc = (self.acc << n) | (value & ((1u64 << n) - 1));
        self.nbits += n;
        while self.nbits >= 8 {
            self.nbits -= 8;
            self.out.push((self.acc >> self.nbits) as u8);
        }
        self.acc &= (1u64 << self.nbits) - 1;
    }
    fn finish(mut self) -> Vec<u8> {
        if self.nbits > 0 {
            let pad = 8 - self.nbits;
            self.put(0, pad);
        }
        self.out
    }
}

fn crc32_bz2_table() -> [u32; 256] {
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

fn rle1(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len() / 4 + 1);
    let mut i = 0;
    while i < data.len() {
        let b = data[i];
        let mut run = 1;
        while i + run < data.len() && data[i + run] == b && run < 255 {
            run += 1;
        }
        if run >= 4 {
            out.extend_from_slice(&[b, b, b, b, (run - 4) as u8]);
        } else {
            out.extend(std::iter::repeat_n(b, run));
        }
        i += run;
    }
    out
}

fn fallback_simple_sort(fmap: &mut [usize], eclass: &[usize], lo: usize, hi: usize) {
    if lo >= hi {
        return;
    }
    if hi - lo > 3 {
        let mut i = hi - 4;
        loop {
            let tmp = fmap[i];
            let ec = eclass[tmp];
            let mut j = i + 4;
            while j <= hi && ec > eclass[fmap[j]] {
                fmap[j - 4] = fmap[j];
                j += 4;
            }
            fmap[j - 4] = tmp;
            if i == lo {
                break;
            }
            i -= 1;
        }
    }
    let mut i = hi - 1;
    loop {
        let tmp = fmap[i];
        let ec = eclass[tmp];
        let mut j = i + 1;
        while j <= hi && ec > eclass[fmap[j]] {
            fmap[j - 1] = fmap[j];
            j += 1;
        }
        fmap[j - 1] = tmp;
        if i == lo {
            break;
        }
        i -= 1;
    }
}

/// libbz2's `fallbackQSort3` (same pivot sequence, so ties land identically).
fn fallback_qsort3(fmap: &mut [usize], eclass: &[usize], lo_st: usize, hi_st: usize) {
    let mut stack: Vec<(isize, isize)> = vec![(lo_st as isize, hi_st as isize)];
    let mut r: u32 = 0;
    while let Some((lo, hi)) = stack.pop() {
        if hi - lo < 10 {
            // Empty ranges (`hi < lo`) are pushed by the partition step.
            if hi > lo {
                fallback_simple_sort(fmap, eclass, lo as usize, hi as usize);
            }
            continue;
        }
        r = (r * 7621 + 1) % 32768;
        let pivot_pos = match r % 3 {
            0 => lo,
            1 => (lo + hi) >> 1,
            _ => hi,
        };
        let med = eclass[fmap[pivot_pos as usize]] as i64;
        let (mut un_lo, mut lt_lo) = (lo, lo);
        let (mut un_hi, mut gt_hi) = (hi, hi);
        loop {
            while un_lo <= un_hi {
                let n = eclass[fmap[un_lo as usize]] as i64 - med;
                if n == 0 {
                    fmap.swap(un_lo as usize, lt_lo as usize);
                    lt_lo += 1;
                    un_lo += 1;
                    continue;
                }
                if n > 0 {
                    break;
                }
                un_lo += 1;
            }
            while un_lo <= un_hi {
                let n = eclass[fmap[un_hi as usize]] as i64 - med;
                if n == 0 {
                    fmap.swap(un_hi as usize, gt_hi as usize);
                    gt_hi -= 1;
                    un_hi -= 1;
                    continue;
                }
                if n < 0 {
                    break;
                }
                un_hi -= 1;
            }
            if un_lo > un_hi {
                break;
            }
            fmap.swap(un_lo as usize, un_hi as usize);
            un_lo += 1;
            un_hi -= 1;
        }
        if gt_hi < lt_lo {
            continue;
        }
        let n = (lt_lo - lo).min(un_lo - lt_lo);
        for t in 0..n {
            fmap.swap((lo + t) as usize, (un_lo - n + t) as usize);
        }
        let m = (hi - gt_hi).min(gt_hi - un_hi);
        for t in 0..m {
            fmap.swap((un_lo + t) as usize, (hi - m + 1 + t) as usize);
        }
        let n = lo + un_lo - lt_lo - 1;
        let m = hi - (gt_hi - un_hi) + 1;
        if n - lo > hi - m {
            stack.push((lo, n));
            stack.push((m, hi));
        } else {
            stack.push((m, hi));
            stack.push((lo, n));
        }
    }
}

/// Returns (last column, index of rotation 0 in sorted order).
///
/// A port of libbz2's `fallbackSort`, so rotations that compare equal (periodic
/// blocks) end up in the same order as in CPython's `bz2`.
fn bwt(data: &[u8]) -> (Vec<u8>, usize) {
    let n = data.len();
    if n == 0 {
        return (Vec::new(), 0);
    }
    let mut ftab = [0usize; 257];
    for &b in data {
        ftab[usize::from(b)] += 1;
    }
    for i in 1..257 {
        ftab[i] += ftab[i - 1];
    }
    let mut fmap = vec![0usize; n];
    for (i, &b) in data.iter().enumerate() {
        let j = usize::from(b);
        ftab[j] -= 1;
        fmap[ftab[j]] = i;
    }
    // ftab[j] is now the start of bucket j.
    let mut bh = vec![false; n + 70];
    for &start in ftab.iter().take(256) {
        bh[start] = true;
    }
    for i in 0..32 {
        bh[n + 2 * i] = true;
        bh[n + 2 * i + 1] = false;
    }
    let mut eclass = vec![0usize; n];
    let mut h = 1usize;
    loop {
        let mut j = 0;
        for i in 0..n {
            if bh[i] {
                j = i;
            }
            let k = (fmap[i] + n - h) % n;
            eclass[k] = j;
        }
        let mut not_done = 0usize;
        let mut r: isize = -1;
        loop {
            let mut k = (r + 1) as usize;
            while bh[k] {
                k += 1;
            }
            let l = k - 1;
            if l >= n {
                break;
            }
            while !bh[k] {
                k += 1;
            }
            r = k as isize - 1;
            if r as usize >= n {
                break;
            }
            let ru = r as usize;
            if ru > l {
                not_done += ru - l + 1;
                fallback_qsort3(&mut fmap, &eclass, l, ru);
                let mut cc = usize::MAX;
                for i in l..=ru {
                    let cc1 = eclass[fmap[i]];
                    if cc != cc1 {
                        bh[i] = true;
                        cc = cc1;
                    }
                }
            }
        }
        h *= 2;
        if h > n || not_done == 0 {
            break;
        }
    }
    let mut last = Vec::with_capacity(n);
    let mut orig = 0;
    for (pos, &i) in fmap.iter().enumerate() {
        if i == 0 {
            orig = pos;
        }
        last.push(data[(i + n - 1) % n]);
    }
    (last, orig)
}

fn write_block(w: &mut BitWriter, orig: &[u8], table: &[u32; 256]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in orig {
        crc = (crc << 8) ^ table[usize::from((crc >> 24) as u8 ^ b)];
    }
    let crc = !crc;
    let (last, orig_ptr) = bwt(&rle1(orig));

    let mut used = [false; 256];
    for &b in &last {
        used[usize::from(b)] = true;
    }
    let mut mtf: Vec<u8> = (0..=255u8).filter(|&b| used[usize::from(b)]).collect();
    let n_in_use = mtf.len();
    let eob = (n_in_use + 1) as u32;
    let alpha = n_in_use + 2;

    let mut syms: Vec<u32> = Vec::with_capacity(last.len() + 1);
    let mut zeros = 0usize;
    let flush_zeros = |syms: &mut Vec<u32>, mut n: usize| {
        while n > 0 {
            if n % 2 == 1 {
                syms.push(0);
                n = (n - 1) / 2;
            } else {
                syms.push(1);
                n = (n - 2) / 2;
            }
        }
    };
    for &b in &last {
        let pos = mtf.iter().position(|&x| x == b).unwrap_or(0);
        if pos == 0 {
            zeros += 1;
        } else {
            flush_zeros(&mut syms, zeros);
            zeros = 0;
            let v = mtf.remove(pos);
            mtf.insert(0, v);
            syms.push(pos as u32 + 1);
        }
    }
    flush_zeros(&mut syms, zeros);
    syms.push(eob);

    w.put(0x3141_5926, 32);
    w.put(0x5359, 16);
    w.put(u64::from(crc), 32);
    w.put(0, 1);
    w.put(orig_ptr as u64, 24);
    let mut groups = 0u64;
    for g in 0..16 {
        if used[g * 16..g * 16 + 16].iter().any(|&u| u) {
            groups |= 1 << (15 - g);
        }
    }
    w.put(groups, 16);
    for g in 0..16 {
        if groups & (1 << (15 - g)) != 0 {
            for j in 0..16 {
                w.put(u64::from(used[g * 16 + j]), 1);
            }
        }
    }
    let n_mtf = syms.len();
    let mut mtf_freq = vec![0i32; alpha];
    for &s in &syms {
        mtf_freq[s as usize] += 1;
    }
    let n_groups: usize = match n_mtf {
        0..=199 => 2,
        200..=599 => 3,
        600..=1199 => 4,
        1200..=2399 => 5,
        _ => 6,
    };
    let mut lens = vec![vec![15u8; alpha]; n_groups];
    // Initial partition of the alphabet into tables.
    let mut n_part = n_groups;
    let mut rem_f = n_mtf as i64;
    let mut gs: i64 = 0;
    while n_part > 0 {
        let t_freq = rem_f / n_part as i64;
        let mut ge = gs - 1;
        let mut a_freq: i64 = 0;
        while a_freq < t_freq && ge < alpha as i64 - 1 {
            ge += 1;
            a_freq += i64::from(mtf_freq[ge as usize]);
        }
        if ge > gs && n_part != n_groups && n_part != 1 && (n_groups - n_part) % 2 == 1 {
            a_freq -= i64::from(mtf_freq[ge as usize]);
            ge -= 1;
        }
        for (v, slot) in lens[n_part - 1].iter_mut().enumerate() {
            *slot = if (v as i64) >= gs && (v as i64) <= ge {
                0
            } else {
                15
            };
        }
        n_part -= 1;
        gs = ge + 1;
        rem_f -= a_freq;
    }
    let mut selectors: Vec<usize> = Vec::new();
    for _ in 0..4 {
        let mut rfreq = vec![vec![0i32; alpha]; n_groups];
        selectors.clear();
        for group in syms.chunks(50) {
            let mut best = 0usize;
            let mut best_cost = i64::MAX;
            for (t, l) in lens.iter().enumerate() {
                let cost: i64 = group.iter().map(|&s| i64::from(l[s as usize])).sum();
                if cost < best_cost {
                    best_cost = cost;
                    best = t;
                }
            }
            selectors.push(best);
            for &s in group {
                rfreq[best][s as usize] += 1;
            }
        }
        for t in 0..n_groups {
            lens[t] = make_code_lengths(&rfreq[t], 17);
        }
    }
    // Selector MTF.
    let mut pos: Vec<usize> = (0..n_groups).collect();
    let mut sel_mtf: Vec<usize> = Vec::with_capacity(selectors.len());
    for &sel in &selectors {
        let j = pos.iter().position(|&p| p == sel).unwrap_or(0);
        let v = pos.remove(j);
        pos.insert(0, v);
        sel_mtf.push(j);
    }
    // Canonical codes.
    let mut codes = vec![vec![0u32; alpha]; n_groups];
    for t in 0..n_groups {
        let min_len = lens[t].iter().copied().min().unwrap_or(0);
        let max_len = lens[t].iter().copied().max().unwrap_or(0);
        let mut vec_ = 0u32;
        for n in min_len..=max_len {
            for i in 0..alpha {
                if lens[t][i] == n {
                    codes[t][i] = vec_;
                    vec_ += 1;
                }
            }
            vec_ <<= 1;
        }
    }

    w.put(n_groups as u64, 3);
    w.put(selectors.len() as u64, 15);
    for &j in &sel_mtf {
        for _ in 0..j {
            w.put(1, 1);
        }
        w.put(0, 1);
    }
    for l in &lens {
        let mut curr = i32::from(l[0]);
        w.put(curr as u64, 5);
        for &x in l {
            let x = i32::from(x);
            while curr < x {
                w.put(2, 2);
                curr += 1;
            }
            while curr > x {
                w.put(3, 2);
                curr -= 1;
            }
            w.put(0, 1);
        }
    }
    for (gi, group) in syms.chunks(50).enumerate() {
        let t = selectors[gi];
        for &s in group {
            w.put(
                u64::from(codes[t][s as usize]),
                u32::from(lens[t][s as usize]),
            );
        }
    }
    crc
}

/// Compress `data` into a complete bzip2 stream (level 9 header).
pub fn bzip2(data: &[u8]) -> Vec<u8> {
    let table = crc32_bz2_table();
    let mut w = BitWriter {
        out: b"BZh9".to_vec(),
        acc: 0,
        nbits: 0,
    };
    let mut combined = 0u32;
    for chunk in data.chunks(40000) {
        let crc = write_block(&mut w, chunk, &table);
        combined = combined.rotate_left(1) ^ crc;
    }
    w.put(0x1772_4538, 32);
    w.put(0x5090, 16);
    w.put(u64::from(combined), 32);
    w.finish()
}

/// libbz2's `BZ2_hbMakeCodeLengths`, including its heap tie-breaking.
fn make_code_lengths(freq: &[i32], max_len: i32) -> Vec<u8> {
    let alpha = freq.len();
    let mut weight = vec![0i64; alpha * 2 + 2];
    for (i, &f) in freq.iter().enumerate() {
        weight[i + 1] = i64::from(if f == 0 { 1 } else { f }) << 8;
    }
    loop {
        let mut heap = vec![0usize; alpha + 3];
        let mut parent = vec![-1i64; alpha * 2 + 2];
        let mut n_nodes = alpha;
        let mut n_heap = 0usize;
        weight[0] = 0;
        parent[0] = -2;
        fn up(heap: &mut [usize], weight: &[i64], z: usize) {
            let mut zz = z;
            let tmp = heap[zz];
            while weight[tmp] < weight[heap[zz >> 1]] {
                heap[zz] = heap[zz >> 1];
                zz >>= 1;
            }
            heap[zz] = tmp;
        }
        fn down(heap: &mut [usize], weight: &[i64], n_heap: usize, z: usize) {
            let mut zz = z;
            let tmp = heap[zz];
            loop {
                let mut yy = zz << 1;
                if yy > n_heap {
                    break;
                }
                if yy < n_heap && weight[heap[yy + 1]] < weight[heap[yy]] {
                    yy += 1;
                }
                if weight[tmp] < weight[heap[yy]] {
                    break;
                }
                heap[zz] = heap[yy];
                zz = yy;
            }
            heap[zz] = tmp;
        }
        for i in 1..=alpha {
            n_heap += 1;
            heap[n_heap] = i;
            up(&mut heap, &weight, n_heap);
        }
        while n_heap > 1 {
            let n1 = heap[1];
            heap[1] = heap[n_heap];
            n_heap -= 1;
            down(&mut heap, &weight, n_heap, 1);
            let n2 = heap[1];
            heap[1] = heap[n_heap];
            n_heap -= 1;
            down(&mut heap, &weight, n_heap, 1);
            n_nodes += 1;
            parent[n1] = n_nodes as i64;
            parent[n2] = n_nodes as i64;
            let w1 = weight[n1];
            let w2 = weight[n2];
            weight[n_nodes] = ((w1 & !0xff) + (w2 & !0xff)) | (1 + (w1 & 0xff).max(w2 & 0xff));
            parent[n_nodes] = -1;
            n_heap += 1;
            heap[n_heap] = n_nodes;
            up(&mut heap, &weight, n_heap);
        }
        let mut too_long = false;
        let mut lens = vec![0u8; alpha];
        for i in 1..=alpha {
            let mut j = 0i32;
            let mut k = i;
            while parent[k] >= 0 {
                k = parent[k] as usize;
                j += 1;
            }
            lens[i - 1] = j.min(255) as u8;
            if j > max_len {
                too_long = true;
            }
        }
        if !too_long {
            return lens;
        }
        for wt in weight.iter_mut().take(alpha + 1).skip(1) {
            let j = *wt >> 8;
            *wt = (1 + j / 2) << 8;
        }
    }
}

/// Decode bytes as code points (4 bytes each, masked to the Unicode range incl. surrogates).
pub fn cps(data: &[u8]) -> Vec<u32> {
    if data.iter().all(|b| *b < 0x80) || data.len() % 4 != 0 {
        return String::from_utf8_lossy(data).chars().map(|c| c as u32).collect();
    }
    data.chunks(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]) % 0x11_0000)
        .collect()
}

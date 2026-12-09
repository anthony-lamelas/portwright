#![no_main]
use libfuzzer_sys::fuzz_target;
use pygments_port_core::{compress, decompress};
fuzz_target!(|data: &[u8]| {
    let mut g = compress::gzip_header();
    g.extend(compress::gzip_body(data));
    let _ = decompress::gzip_decompress(&g);
    let b = compress::bzip2(data);
    let _ = decompress::bz2_decompress(&b);
});

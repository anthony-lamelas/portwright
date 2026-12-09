#![no_main]
use libfuzzer_sys::fuzz_target;
use pygments_port_core::decompress;
fuzz_target!(|data: &[u8]| {
    let _ = decompress::gzip_decompress(data);
    let _ = decompress::bz2_decompress(data);
});

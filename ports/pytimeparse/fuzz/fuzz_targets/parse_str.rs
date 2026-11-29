#![no_main]
use libfuzzer_sys::fuzz_target;
use pytimeparse_port_core::{parse, Granularity};

// Valid UTF-8 text, including non-ASCII digits and whitespace.
fuzz_target!(|data: &[u8]| {
    let Ok(s) = std::str::from_utf8(data) else { return };
    let cps: Vec<u32> = s.chars().map(u32::from).collect();
    for g in [Granularity::Seconds, Granularity::Minutes] {
        let _ = parse(&cps, g);
    }
});

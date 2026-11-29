#![no_main]
use libfuzzer_sys::fuzz_target;
use pytimeparse_port_core::{parse, Granularity};

// Arbitrary code points, including lone surrogates; the first byte picks
// granularity and bytes are biased toward time-like ASCII.
fuzz_target!(|data: &[u8]| {
    let Some((&first, rest)) = data.split_first() else { return };
    let g = if first & 1 == 1 { Granularity::Minutes } else { Granularity::Seconds };
    let cps: Vec<u32> = if first & 2 == 0 {
        rest.iter().map(|&b| u32::from(b)).collect()
    } else {
        rest.chunks(3)
            .map(|c| c.iter().fold(0u32, |a, &b| (a << 8) | u32::from(b)) % 0x11_0000)
            .collect()
    };
    let _ = parse(&cps, g);
});

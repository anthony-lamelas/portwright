#![no_main]
use libfuzzer_sys::fuzz_target;
use pygments_port_core::filters;
mod common { include!("common.rs"); }

fuzz_target!(|data: &[u8]| {
    let t = common::cps(data);
    for flags in [0, 2, 8, 16] {
        let _ = filters::compile_with_flags(&t, flags);
    }
    let tags: Vec<Vec<u32>> = t.split(|&c| c == 0x20).map(|w| w.to_vec()).collect();
    if let Ok(p) = filters::code_tag_pattern(&tags) {
        let _ = filters::split_special(&p, &t);
    }
    if let Ok(p) = filters::whitespace_pattern() {
        let _ = filters::split_special(&p, &t);
    }
});

#![no_main]
use libfuzzer_sys::fuzz_target;
use pygments_port_core::regexopt;
mod common { include!("common.rs"); }

fuzz_target!(|data: &[u8]| {
    let t = common::cps(data);
    let words: Vec<Vec<u32>> = t.split(|&c| c == 0x20 || c == 0x2c).map(|w| w.to_vec()).collect();
    let _ = regexopt::commonprefix(&words);
    let _ = regexopt::make_charset(&words);
    let _ = regexopt::regex_opt_inner(&words, &[0x28]);
    let _ = regexopt::regex_opt(&words, &[], &[]);
    let _ = regexopt::regex_opt(&words, &[0x5c, 0x62], &[0x5c, 0x62]);
});

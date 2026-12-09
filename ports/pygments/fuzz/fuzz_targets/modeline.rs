#![no_main]
use libfuzzer_sys::fuzz_target;
use pygments_port_core::modeline;
mod common { include!("common.rs"); }

fuzz_target!(|data: &[u8]| {
    let t = common::cps(data);
    let _ = modeline::get_filetype_from_line(&t);
    let _ = modeline::splitlines(&t);
    let lines = modeline::splitlines(&t);
    let _ = modeline::get_filetype_from_buffer(&lines, 5);
    let _ = modeline::get_filetype_from_buffer(&lines, -1);
});

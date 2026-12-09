#![no_main]
use humanize_port_core::{lists::join_natural, number::scientific_from_exp_format};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &str| {
    let _ = scientific_from_exp_format(data);
    let items: Vec<String> = data.split('\n').map(str::to_owned).collect();
    let _ = join_natural(&items);
});

#![no_main]
use humanize_port_core::i18n::Catalog;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = Catalog::parse(data);
});

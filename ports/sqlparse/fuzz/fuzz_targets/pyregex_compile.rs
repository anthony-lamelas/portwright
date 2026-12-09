#![no_main]
use libfuzzer_sys::fuzz_target;
use sqlparse_port_core::pyregex;

fuzz_target!(|text: &str| {
    let _ = pyregex::translate(text);
    let _ = pyregex::translate_with(text, false);
    let _ = pyregex::compile(text);
});

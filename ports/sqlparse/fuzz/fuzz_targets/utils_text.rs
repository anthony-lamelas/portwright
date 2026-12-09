#![no_main]
use libfuzzer_sys::fuzz_target;
use sqlparse_port_core::{delimited, utils};

fuzz_target!(|text: &str| {
    let chars: Vec<char> = text.chars().collect();
    let _ = utils::split_unquoted_newlines(&chars);
    let _ = utils::remove_quotes(text);
    let _ = delimited::find_delimited_spans(&chars);
});

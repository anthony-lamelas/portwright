#![no_main]
use libfuzzer_sys::fuzz_target;
use sqlparse_port_core::filters;

fuzz_target!(|text: &str| {
    let chars: Vec<char> = text.chars().collect();
    let _ = filters::trailing_line_breaks(&chars);
    let _ = filters::break_segments(text);
    let _ = filters::line_len_step(text, text.len() % 97);
});

#![no_main]
use libfuzzer_sys::fuzz_target;
use sqlparse_port_core::lexer::Lexer;
use sqlparse_port_core::splitter::{python_split_first, Splitter};
use std::sync::OnceLock;

fn lexer() -> &'static Lexer {
    static L: OnceLock<Lexer> = OnceLock::new();
    L.get_or_init(|| Lexer::with_defaults().expect("defaults"))
}

fuzz_target!(|text: &str| {
    let _ = python_split_first(text);
    let chars: Vec<char> = text.chars().collect();
    let Ok(tokens) = lexer().tokenize(&chars) else { return };
    let mut s = Splitter::new();
    for (tt, v) in &tokens {
        if s.push(Some(*tt), v).is_err() {
            return;
        }
    }
    let _ = s.finish();
});

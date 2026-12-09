#![no_main]
use libfuzzer_sys::fuzz_target;
use std::sync::OnceLock;
use sqlparse_port_core::lexer::Lexer;

fn lexer() -> &'static Lexer {
    static L: OnceLock<Lexer> = OnceLock::new();
    L.get_or_init(|| Lexer::with_defaults().expect("defaults"))
}

fuzz_target!(|text: &str| {
    let chars: Vec<char> = text.chars().collect();
    let _ = lexer().tokenize(&chars);
    let _ = lexer().is_keyword(text);
});

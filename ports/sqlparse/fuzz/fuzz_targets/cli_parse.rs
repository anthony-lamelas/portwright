#![no_main]
use libfuzzer_sys::fuzz_target;
use sqlparse_port_core::cli::{self, Sink};

struct S;
impl Sink for S {
    fn flag(&mut self, _opt: usize) {}
    fn value(&mut self, _opt: usize, _raw: &str) -> Result<(), String> {
        Ok(())
    }
    fn positionals(&mut self, _values: Vec<String>) {}
}

fuzz_target!(|text: &str| {
    let args: Vec<String> = text.split('\0').map(str::to_string).collect();
    let _ = cli::parse(&args, &mut S);
    let _ = cli::py_repr(text);
    let _ = cli::wrap(text, text.len() % 80);
    let _ = cli::format_help(text.len() % 200);
    let _ = cli::format_version(text, text.len() % 200);
});

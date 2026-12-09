#![no_main]
use libfuzzer_sys::fuzz_target;
use tomli_port_core::parser::parse;
use tomli_port_core::types::{FloatHost, Value};

struct Host;
impl FloatHost for Host {
    type Error = ();
    fn parse_float(&mut self, literal: &str) -> Result<Value, ()> {
        let s: String = literal.chars().filter(|&c| c != '_').collect();
        s.parse::<f64>().map(Value::Float).map_err(|_| ())
    }
}

fuzz_target!(|data: &[u8]| {
    // Interpret input as UTF-8 text when valid, otherwise as raw u32 code units
    // (including surrogates), since the parser works on code points.
    let src: Vec<u32> = match std::str::from_utf8(data) {
        Ok(s) => s.replace("\r\n", "\n").chars().map(|c| c as u32).collect(),
        Err(_) => data
            .chunks(3)
            .map(|c| c.iter().fold(0u32, |a, &b| (a << 8) | b as u32) % 0x110000)
            .collect(),
    };
    let _ = parse(&src, &mut Host);
});

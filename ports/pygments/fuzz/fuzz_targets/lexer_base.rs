#![no_main]
use libfuzzer_sys::fuzz_target;
use pygments_port_core::{lexer_base as lb, lexer_regex, style};
mod common { include!("common.rs"); }

fuzz_target!(|data: &[u8]| {
    let (flags, rest) = match data.split_first() { Some(x) => x, None => return };
    let t = common::cps(rest);
    let opts = lb::Preprocess {
        stripall: flags & 1 != 0,
        stripnl: flags & 2 != 0,
        tabsize: i64::from(flags >> 2) - 4,
        ensurenl: flags & 0x80 != 0,
    };
    let _ = lb::preprocess(&t, opts);
    let _ = lb::next_line(&t, usize::from(*flags));
    let _ = lb::literal_eval_str(&t);
    let _ = lb::literal_eval_str_warn(&t);
    let _ = lexer_regex::name_kind(&t);
    let _ = lexer_regex::has_pop_prefix(&t);
    let _ = lexer_regex::int_pop_start(t.len(), i64::from(*flags) - 128);
    let _ = style::colorformat(&t);
    let mut d = style::StyleDef::empty();
    for w in t.split(|&c| c == 0x20) { let _ = d.apply(w); }
    let _ = d.resolve();
});

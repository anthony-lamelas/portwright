#![no_main]
use libfuzzer_sys::fuzz_target;
use pygments_port_core::{lexers_registry, util};
mod common { include!("common.rs"); }

fuzz_target!(|data: &[u8]| {
    let t = common::cps(data);
    let _ = util::xml_decl_match(&t);
    let _ = util::doctype_lookup(&t);
    let _ = util::tag_search(&t);
    let _ = util::looks_like_xml(&t);
    let _ = util::lower(&t);
    let _ = util::strip(&t);
    let _ = util::lstrip(&t);
    let _ = util::split_whitespace(&t);
    let _ = util::shebang_found(&t);
    let _ = util::shebang_regex_source(&t);
    let _ = util::html_escape(&t, true);
    let _ = util::html_escape(&t, false);
    let _ = util::quoted_item(&t);
    let _ = util::docstring_headline(&t);
    let _ = util::bool_word(&t);
    let chars: Vec<char> = t.iter().filter_map(|&c| char::from_u32(c)).collect();
    let _ = lexers_registry::fnmatch_translate(&chars);
});

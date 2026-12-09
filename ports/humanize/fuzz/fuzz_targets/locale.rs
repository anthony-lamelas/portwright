#![no_main]
use humanize_port_core::i18n::{candidate_dirs, decimal_separator, expand_lang, normalize_locale, thousands_separator};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &str| {
    let _ = normalize_locale(data);
    let _ = expand_lang(data);
    let _ = thousands_separator(Some(data));
    let _ = decimal_separator(Some(data));
    let parts: Vec<&str> = data.split(':').collect();
    let _ = candidate_dirs(&parts);
});

#![no_main]
use humanize_port_core::i18n::Plural;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: (&str, Vec<i64>, i128)| {
    let (s, ns, big) = data;
    if let Ok(p) = Plural::compile(s) {
        for n in ns {
            let _ = p.eval(i128::from(n));
        }
        let _ = p.eval(big);
    }
});

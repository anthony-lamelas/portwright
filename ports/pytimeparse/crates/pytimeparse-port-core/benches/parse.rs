use criterion::{criterion_group, criterion_main, Criterion};
use pc_re_port_core::text::cps;
use pytimeparse_port_core::{parse, Granularity};

fn bench(c: &mut Criterion) {
    let cases = [
        ("simple", "1m24s", Granularity::Seconds),
        (
            "full",
            "1 week, 2 days, 3 hours, 4 minutes, 5.5 seconds",
            Granularity::Seconds,
        ),
        ("clock", "1-02:03:04.5", Granularity::Seconds),
        ("minutes_gran", "1:30", Granularity::Minutes),
        ("decimal", "4.1m 2.5h", Granularity::Seconds),
        ("invalid", "not a time at all", Granularity::Seconds),
    ];
    for (name, s, g) in cases {
        let t = cps(s);
        c.bench_function(name, |b| b.iter(|| parse(std::hint::black_box(&t), g)));
    }
}
criterion_group!(benches, bench);
criterion_main!(benches);

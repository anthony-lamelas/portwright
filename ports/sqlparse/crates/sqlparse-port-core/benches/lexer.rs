use criterion::{criterion_group, criterion_main, Criterion};
use sqlparse_port_core::lexer::{Lexer, SourceText};

const STMT: &str = "select a, b, c from t1 join t2 on t1.id = t2.id where x = 1 and y in (1,2,3) group by a order by b desc limit 10;\n";

fn bench(c: &mut Criterion) {
    let lexer = Lexer::with_defaults().unwrap_or_default();
    let chars: Vec<char> = STMT.repeat(50).chars().collect();
    c.bench_function("tokenize_50_statements", |b| {
        b.iter(|| lexer.tokenize(&chars).unwrap_or_default())
    });
    c.bench_function("source_text_new", |b| b.iter(|| SourceText::new(&chars)));
}

criterion_group!(benches, bench);
criterion_main!(benches);

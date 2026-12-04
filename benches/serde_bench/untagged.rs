//! Untagged (`_`) fallback benchmarks (`untagged/json`).

use core::hint::black_box;

use criterion::Criterion;

use crate::internal::{Config, JSON_TAG_FIRST};

const JSON_UNTAGGED: &str = r#"{"legacy":"service-alpha"}"#;

pub fn bench(c: &mut Criterion) {
    let mut group = c.benchmark_group("untagged/json");

    group.bench_function("tagged_fast_path", |b| {
        b.iter(|| serde_json::from_str::<Config>(black_box(JSON_TAG_FIRST)).expect("valid tagged JSON"));
    });

    group.bench_function("untagged_fallback", |b| {
        b.iter(|| serde_json::from_str::<Config>(black_box(JSON_UNTAGGED)).expect("valid untagged JSON"));
    });

    group.finish();
}

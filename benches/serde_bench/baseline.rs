//! Plain `serde` + `serde_json` baseline benchmarks (`baseline/json`).

use core::hint::black_box;

use criterion::Criterion;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct BaselineConfig {
    name: String,
    host: String,
    port: u16,
    enabled: bool,
    tags: Vec<String>,
}

const JSON_BASELINE: &str =
    r#"{"name":"service-alpha","host":"127.0.0.1","port":8080,"enabled":true,"tags":["api","prod","v3"]}"#;

fn sample() -> BaselineConfig {
    BaselineConfig {
        name: "service-alpha".to_owned(),
        host: "127.0.0.1".to_owned(),
        port: 8080,
        enabled: true,
        tags: vec!["api".to_owned(), "prod".to_owned(), "v3".to_owned()],
    }
}

pub fn bench(c: &mut Criterion) {
    let baseline = sample();
    let mut group = c.benchmark_group("baseline/json");

    group.bench_function("deserialize", |b| {
        b.iter(|| {
            serde_json::from_str::<BaselineConfig>(black_box(JSON_BASELINE)).expect("valid baseline JSON")
        });
    });

    group.bench_function("serialize", |b| {
        b.iter(|| serde_json::to_string(black_box(&baseline)).expect("serialize baseline JSON"));
    });

    group.finish();
}

//! Adjacent tagging benchmarks (`adjacent/json`).

use core::hint::black_box;

use backwards_compat::backwards_compat;
use criterion::Criterion;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
struct AdjacentConfigV1 {
    name: String,
}

#[backwards_compat(
    tag = "version",
    content = "data",
    versions(1: AdjacentConfigV1, #[current] 2: Self)
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdjacentConfig {
    name: String,
    host: String,
    port: u16,
    enabled: bool,
    tags: Vec<String>,
}

impl From<AdjacentConfigV1> for AdjacentConfig {
    fn from(v1: AdjacentConfigV1) -> Self {
        Self {
            name: v1.name,
            host: "127.0.0.1".to_owned(),
            port: 8080,
            enabled: true,
            tags: Vec::new(),
        }
    }
}

const JSON_ADJ_TAG_FIRST: &str = r#"{"version":2,"data":{"name":"service-alpha","host":"127.0.0.1","port":8080,"enabled":true,"tags":["api","prod","v3"]}}"#;
const JSON_ADJ_CONTENT_FIRST: &str = r#"{"data":{"name":"service-alpha","host":"127.0.0.1","port":8080,"enabled":true,"tags":["api","prod","v3"]},"version":2}"#;
const JSON_ADJ_V1: &str = r#"{"version":1,"data":{"name":"service-alpha"}}"#;

pub fn sample() -> AdjacentConfig {
    AdjacentConfig {
        name: "service-alpha".to_owned(),
        host: "127.0.0.1".to_owned(),
        port: 8080,
        enabled: true,
        tags: vec!["api".to_owned(), "prod".to_owned(), "v3".to_owned()],
    }
}

pub fn bench(c: &mut Criterion) {
    let adjacent = sample();
    let mut group = c.benchmark_group("adjacent/json");

    group.bench_function("tag_first", |b| {
        b.iter(|| {
            serde_json::from_str::<AdjacentConfig>(black_box(JSON_ADJ_TAG_FIRST))
                .expect("valid adjacent tag-first JSON")
        });
    });

    group.bench_function("content_first_buffering", |b| {
        b.iter(|| {
            serde_json::from_str::<AdjacentConfig>(black_box(JSON_ADJ_CONTENT_FIRST))
                .expect("valid adjacent content-first JSON")
        });
    });

    group.bench_function("migrate_v1_to_v2", |b| {
        b.iter(|| {
            serde_json::from_str::<AdjacentConfig>(black_box(JSON_ADJ_V1)).expect("valid adjacent v1 JSON")
        });
    });

    group.bench_function("serialize", |b| {
        b.iter(|| serde_json::to_string(black_box(&adjacent)).expect("serialize adjacent JSON"));
    });

    group.finish();
}

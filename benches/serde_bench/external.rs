//! External tagging benchmarks (`external/postcard`).

use core::hint::black_box;

use backwards_compat::{BackwardsCompatSerialize, backwards_compat};
use criterion::Criterion;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ExternalConfigV1 {
    name: String,
}

#[backwards_compat(
    external,
    versions(
        #[serializable]
        1: ExternalConfigV1,
        #[current]
        2: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ExternalConfig {
    name: String,
    host: String,
    port: u16,
    enabled: bool,
    tags: Vec<String>,
}

impl From<ExternalConfigV1> for ExternalConfig {
    fn from(v1: ExternalConfigV1) -> Self {
        Self {
            name: v1.name,
            host: "127.0.0.1".to_owned(),
            port: 8080,
            enabled: true,
            tags: Vec::new(),
        }
    }
}

impl From<&ExternalConfig> for ExternalConfigV1 {
    fn from(cfg: &ExternalConfig) -> Self {
        Self {
            name: cfg.name.clone(),
        }
    }
}

fn sample() -> ExternalConfig {
    ExternalConfig {
        name: "service-alpha".to_owned(),
        host: "127.0.0.1".to_owned(),
        port: 8080,
        enabled: true,
        tags: vec!["api".to_owned(), "prod".to_owned(), "v3".to_owned()],
    }
}

pub fn bench(c: &mut Criterion) {
    let external = sample();
    let postcard_v2 = postcard::to_allocvec(&external).expect("serialize postcard v2");
    let postcard_v1 = postcard::to_allocvec(&external.as_version(1)).expect("serialize postcard v1");

    let mut group = c.benchmark_group("external/postcard");

    group.bench_function("serialize_current", |b| {
        b.iter(|| postcard::to_allocvec(black_box(&external)).expect("serialize postcard v2"));
    });

    group.bench_function("deserialize_current", |b| {
        b.iter(|| {
            postcard::from_bytes::<ExternalConfig>(black_box(&postcard_v2)).expect("deserialize postcard v2")
        });
    });

    group.bench_function("migrate_v1_to_v2", |b| {
        b.iter(|| {
            postcard::from_bytes::<ExternalConfig>(black_box(&postcard_v1)).expect("deserialize postcard v1")
        });
    });

    group.finish();
}

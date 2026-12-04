//! Field-level versioning benchmarks (`field_versioning/json`).

use core::hint::black_box;

use backwards_compat::backwards_compat;
use criterion::Criterion;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize)]
struct EndpointV1 {
    host: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Endpoint {
    host: String,
    port: u16,
}

impl From<EndpointV1> for Endpoint {
    fn from(v1: EndpointV1) -> Self {
        Self {
            host: v1.host,
            port: 8080,
        }
    }
}

#[backwards_compat]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct FieldVersionedConfig {
    name: String,
    #[backwards_compat(tag = "v", versions(1: EndpointV1, #[current] 2: Self))]
    endpoint: Endpoint,
    enabled: bool,
    tags: Vec<String>,
}

const JSON_FIELD_CURRENT: &str = r#"{"name":"service-alpha","endpoint":{"v":2,"data":{"host":"127.0.0.1","port":8080}},"enabled":true,"tags":["api","prod","v3"]}"#;
const JSON_FIELD_V1: &str = r#"{"name":"service-alpha","endpoint":{"v":1,"data":{"host":"127.0.0.1"}},"enabled":true,"tags":["api","prod","v3"]}"#;

fn sample() -> FieldVersionedConfig {
    FieldVersionedConfig {
        name: "service-alpha".to_owned(),
        endpoint: Endpoint {
            host: "127.0.0.1".to_owned(),
            port: 8080,
        },
        enabled: true,
        tags: vec!["api".to_owned(), "prod".to_owned(), "v3".to_owned()],
    }
}

pub fn bench(c: &mut Criterion) {
    let cfg = sample();
    let mut group = c.benchmark_group("field_versioning/json");

    group.bench_function("current_field", |b| {
        b.iter(|| {
            serde_json::from_str::<FieldVersionedConfig>(black_box(JSON_FIELD_CURRENT))
                .expect("valid current field JSON")
        });
    });

    group.bench_function("upgrade_v1_field", |b| {
        b.iter(|| {
            serde_json::from_str::<FieldVersionedConfig>(black_box(JSON_FIELD_V1))
                .expect("valid v1 field JSON")
        });
    });

    group.bench_function("serialize", |b| {
        b.iter(|| serde_json::to_string(black_box(&cfg)).expect("serialize field-versioned JSON"));
    });

    group.finish();
}

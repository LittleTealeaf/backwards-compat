//! Benchmarks for `#[cold]` / container-level `cold` version outlining (`cold_versions/json`).

use core::hint::black_box;

use backwards_compat::{BackwardsCompatSerialize, backwards_compat};
use criterion::Criterion;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ColdConfigV1 {
    name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ColdConfigV2 {
    name: String,
    host: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ColdConfigV3 {
    name: String,
    host: String,
    port: u16,
}

#[backwards_compat(
    cold,
    tag = "version",
    versions(
        #[serializable]
        1: ColdConfigV1,
        2: ColdConfigV2,
        3: ColdConfigV3,
        #[current]
        4: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ColdConfig {
    name: String,
    host: String,
    port: u16,
    enabled: bool,
    tags: Vec<String>,
}

impl From<ColdConfigV1> for ColdConfigV2 {
    fn from(v1: ColdConfigV1) -> Self {
        Self {
            name: v1.name,
            host: "127.0.0.1".to_owned(),
        }
    }
}

impl From<ColdConfigV2> for ColdConfigV3 {
    fn from(v2: ColdConfigV2) -> Self {
        Self {
            name: v2.name,
            host: v2.host,
            port: 8080,
        }
    }
}

impl From<ColdConfigV3> for ColdConfig {
    fn from(v3: ColdConfigV3) -> Self {
        Self {
            name: v3.name,
            host: v3.host,
            port: v3.port,
            enabled: true,
            tags: Vec::new(),
        }
    }
}

impl From<&ColdConfig> for ColdConfigV1 {
    fn from(cfg: &ColdConfig) -> Self {
        Self {
            name: cfg.name.clone(),
        }
    }
}

const JSON_CURRENT: &str = r#"{"version":4,"name":"service-alpha","host":"127.0.0.1","port":8080,"enabled":true,"tags":["api","prod","v4"]}"#;
const JSON_COLD_V1: &str = r#"{"version":1,"name":"service-alpha"}"#;

pub fn bench(c: &mut Criterion) {
    let config = ColdConfig {
        name: "service-alpha".to_owned(),
        host: "127.0.0.1".to_owned(),
        port: 8080,
        enabled: true,
        tags: vec!["api".to_owned(), "prod".to_owned(), "v4".to_owned()],
    };

    let mut group = c.benchmark_group("cold_versions/json");

    group.bench_function("current_hot_path", |b| {
        b.iter(|| serde_json::from_str::<ColdConfig>(black_box(JSON_CURRENT)).expect("valid current JSON"));
    });

    group.bench_function("cold_v1_chain", |b| {
        b.iter(|| serde_json::from_str::<ColdConfig>(black_box(JSON_COLD_V1)).expect("valid v1 JSON"));
    });

    group.bench_function("as_version_cold_v1", |b| {
        b.iter(|| serde_json::to_string(black_box(&config.as_version(1))).expect("serialize v1"));
    });

    group.finish();
}

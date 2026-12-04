//! Rolling-deploy (`#[serializable]`, `as_version`) and `via = Proxy` benchmarks
//! (`rolling_deploys/json`).

use core::hint::black_box;

use backwards_compat::{BackwardsCompatSerialize, backwards_compat};
use criterion::Criterion;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RollingConfigV1 {
    name: String,
    host: String,
}

#[backwards_compat(
    tag = "version",
    versions(
        #[serializable]
        1: RollingConfigV1,
        #[current]
        2: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct RollingConfig {
    name: String,
    host: String,
    port: u16,
    enabled: bool,
    tags: Vec<String>,
}

impl From<RollingConfigV1> for RollingConfig {
    fn from(v1: RollingConfigV1) -> Self {
        Self {
            name: v1.name,
            host: v1.host,
            port: 8080,
            enabled: true,
            tags: Vec::new(),
        }
    }
}

impl From<&RollingConfig> for RollingConfigV1 {
    fn from(cfg: &RollingConfig) -> Self {
        Self {
            name: cfg.name.clone(),
            host: cfg.host.clone(),
        }
    }
}

#[backwards_compat(via = RollingConfig)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ProxyConfig {
    name: String,
    host: String,
    port: u16,
    enabled: bool,
    tags: Vec<String>,
}

impl From<RollingConfig> for ProxyConfig {
    fn from(wire: RollingConfig) -> Self {
        Self {
            name: wire.name,
            host: wire.host,
            port: wire.port,
            enabled: wire.enabled,
            tags: wire.tags,
        }
    }
}

impl From<&ProxyConfig> for RollingConfig {
    fn from(domain: &ProxyConfig) -> Self {
        Self {
            name: domain.name.clone(),
            host: domain.host.clone(),
            port: domain.port,
            enabled: domain.enabled,
            tags: domain.tags.clone(),
        }
    }
}

const JSON_ROLLING_V1: &str = r#"{"version":1,"name":"service-alpha","host":"127.0.0.1"}"#;

fn sample_rolling() -> RollingConfig {
    RollingConfig {
        name: "service-alpha".to_owned(),
        host: "127.0.0.1".to_owned(),
        port: 8080,
        enabled: true,
        tags: vec!["api".to_owned(), "prod".to_owned(), "v3".to_owned()],
    }
}

fn sample_proxy() -> ProxyConfig {
    ProxyConfig {
        name: "service-alpha".to_owned(),
        host: "127.0.0.1".to_owned(),
        port: 8080,
        enabled: true,
        tags: vec!["api".to_owned(), "prod".to_owned(), "v3".to_owned()],
    }
}

pub fn bench(c: &mut Criterion) {
    let rolling = sample_rolling();
    let proxy = sample_proxy();
    let mut group = c.benchmark_group("rolling_deploys/json");

    group.bench_function("as_version_v1_serialize", |b| {
        b.iter(|| {
            serde_json::to_string(black_box(&rolling.as_version(1))).expect("serialize as_version(1) JSON")
        });
    });

    group.bench_function("proxy_via_deserialize_v1", |b| {
        b.iter(|| {
            serde_json::from_str::<ProxyConfig>(black_box(JSON_ROLLING_V1))
                .expect("deserialize proxy v1 JSON")
        });
    });

    group.bench_function("proxy_via_serialize", |b| {
        b.iter(|| serde_json::to_string(black_box(&proxy)).expect("serialize proxy JSON"));
    });

    group.finish();
}

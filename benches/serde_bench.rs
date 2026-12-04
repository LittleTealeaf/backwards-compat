//! Standardized Criterion benchmark suite aligned with the focused feature examples.
//!
//! Each benchmark group corresponds to a runtime axis in the canonical feature matrix:
//! - `baseline/json`: plain `serde` + `serde_json` control floor
//! - `internal/json`: internal tagging (streaming tag-first, out-of-order buffering, v1->v3 chain, serialize)
//! - `adjacent/json`: adjacent tagging (tag-first, content-first, v1->v2 upgrade, serialize)
//! - `external/postcard`: external tagging on a non-self-describing binary format
//! - `untagged/json`: tagged fast path vs. untagged (`_`) fallback probing
//! - `migrations/json`: DAG `try_from` / `try_with` / same-type `with` chains and `Migrated<T>`
//! - `field_versioning/json`: field-level current vs. upgraded deserialization and serialization
//! - `rolling_deploys/json`: `as_version(1)` downgrade serialization and `via = Proxy` round-trip
//! - `formats`: multi-format (`ron`, `toml`) sanity benchmarks

use core::hint::black_box;
use core::num::ParseIntError;

use backwards_compat::{BackwardsCompatSerialize, Migrated, backwards_compat};
use criterion::{Criterion, criterion_group, criterion_main};
use serde::{Deserialize, Serialize};
use thiserror::Error;

// =============================================================================
// 1. Baseline plain Serde model (control floor)
// =============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct BaselineConfig {
    name: String,
    host: String,
    port: u16,
    enabled: bool,
    tags: Vec<String>,
}

// =============================================================================
// 2. Internal tagging & untagged fallback model
// =============================================================================

#[derive(Debug, Clone, Deserialize)]
struct ConfigV0 {
    legacy: String,
}

#[derive(Debug, Clone, Deserialize)]
struct ConfigV1 {
    name: String,
}

#[derive(Debug, Clone, Deserialize)]
struct ConfigV2 {
    name: String,
    host: String,
}

#[backwards_compat(
    tag = "version",
    versions(
        _: ConfigV0 => Self,
        1: ConfigV1,
        2: ConfigV2,
        #[current] 3: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct Config {
    name: String,
    host: String,
    port: u16,
    enabled: bool,
    tags: Vec<String>,
}

impl From<ConfigV0> for Config {
    fn from(v0: ConfigV0) -> Self {
        Self {
            name: v0.legacy,
            host: "127.0.0.1".to_owned(),
            port: 8080,
            enabled: true,
            tags: Vec::new(),
        }
    }
}

impl From<ConfigV1> for ConfigV2 {
    fn from(v1: ConfigV1) -> Self {
        Self {
            name: v1.name,
            host: "127.0.0.1".to_owned(),
        }
    }
}

impl From<ConfigV2> for Config {
    fn from(v2: ConfigV2) -> Self {
        Self {
            name: v2.name,
            host: v2.host,
            port: 8080,
            enabled: true,
            tags: Vec::new(),
        }
    }
}

// =============================================================================
// 3. Adjacent tagging model
// =============================================================================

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
struct AdjacentConfig {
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

// =============================================================================
// 4. External tagging model (postcard)
// =============================================================================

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

// =============================================================================
// 5. DAG & same-type migration model
// =============================================================================

#[derive(Debug, Error)]
enum DagMigrationError {
    #[error("invalid port: {0}")]
    InvalidPort(#[from] ParseIntError),
    #[error("name must not be empty")]
    EmptyName,
}

#[derive(Debug, Clone, Deserialize)]
struct DagConfigV1 {
    name: String,
    port_text: String,
}

#[derive(Debug, Clone, Deserialize)]
struct DagConfigV2 {
    name: String,
    host: String,
    port: u16,
}

impl TryFrom<DagConfigV1> for DagConfigV2 {
    type Error = DagMigrationError;

    fn try_from(v1: DagConfigV1) -> Result<Self, Self::Error> {
        let port = v1.port_text.parse::<u16>()?;
        Ok(Self {
            name: v1.name,
            host: "127.0.0.1".to_owned(),
            port,
        })
    }
}

fn validate_dag_v2(v2: DagConfigV2) -> Result<DagConfig, DagMigrationError> {
    if v2.name.is_empty() {
        return Err(DagMigrationError::EmptyName);
    }
    Ok(DagConfig {
        name: v2.name,
        host: v2.host,
        port: v2.port,
        enabled: true,
        tags: Vec::new(),
    })
}

fn normalize_dag_tags(mut cfg: DagConfig) -> DagConfig {
    if cfg.tags.is_empty() {
        cfg.tags.push("default".to_owned());
    }
    cfg
}

#[backwards_compat(
    tag = "version",
    versions(
        #[migrate(try_from)]
        1: DagConfigV1 => 2,
        #[migrate(try_with = validate_dag_v2)]
        2: DagConfigV2 => 3,
        #[migrate(with = normalize_dag_tags)]
        3: Self => 4,
        #[current]
        4: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct DagConfig {
    name: String,
    host: String,
    port: u16,
    enabled: bool,
    tags: Vec<String>,
}

// =============================================================================
// 6. Field-level versioning model
// =============================================================================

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

// =============================================================================
// 7. Rolling deploys (`#[serializable]`) & `via = Proxy` models
// =============================================================================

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

// =============================================================================
// Shared fixtures
// =============================================================================

const JSON_BASELINE: &str =
    r#"{"name":"service-alpha","host":"127.0.0.1","port":8080,"enabled":true,"tags":["api","prod","v3"]}"#;

const JSON_TAG_FIRST: &str = r#"{"version":3,"name":"service-alpha","host":"127.0.0.1","port":8080,"enabled":true,"tags":["api","prod","v3"]}"#;
const JSON_OUT_OF_ORDER: &str = r#"{"name":"service-alpha","host":"127.0.0.1","port":8080,"enabled":true,"tags":["api","prod","v3"],"version":3}"#;
const JSON_UNTAGGED: &str = r#"{"legacy":"service-alpha"}"#;
const JSON_V1_CHAIN: &str = r#"{"version":1,"name":"service-alpha"}"#;

const JSON_ADJ_TAG_FIRST: &str = r#"{"version":2,"data":{"name":"service-alpha","host":"127.0.0.1","port":8080,"enabled":true,"tags":["api","prod","v3"]}}"#;
const JSON_ADJ_CONTENT_FIRST: &str = r#"{"data":{"name":"service-alpha","host":"127.0.0.1","port":8080,"enabled":true,"tags":["api","prod","v3"]},"version":2}"#;
const JSON_ADJ_V1: &str = r#"{"version":1,"data":{"name":"service-alpha"}}"#;

const JSON_DAG_V1: &str = r#"{"version":1,"name":"service-alpha","port_text":"8080"}"#;
const JSON_DAG_V3: &str =
    r#"{"version":3,"name":"service-alpha","host":"127.0.0.1","port":8080,"enabled":true,"tags":[]}"#;

const JSON_FIELD_CURRENT: &str = r#"{"name":"service-alpha","endpoint":{"v":2,"data":{"host":"127.0.0.1","port":8080}},"enabled":true,"tags":["api","prod","v3"]}"#;
const JSON_FIELD_V1: &str = r#"{"name":"service-alpha","endpoint":{"v":1,"data":{"host":"127.0.0.1"}},"enabled":true,"tags":["api","prod","v3"]}"#;

const JSON_ROLLING_V1: &str = r#"{"version":1,"name":"service-alpha","host":"127.0.0.1"}"#;

const RON_TAG_FIRST: &str =
    r#"(version:3,name:"service-alpha",host:"127.0.0.1",port:8080,enabled:true,tags:["api","prod","v3"])"#;
const RON_OUT_OF_ORDER: &str =
    r#"(name:"service-alpha",host:"127.0.0.1",port:8080,enabled:true,tags:["api","prod","v3"],version:3)"#;
const RON_UNTAGGED: &str = r#"(legacy:"service-alpha")"#;
const RON_V1_CHAIN: &str = r#"(version:1,name:"service-alpha")"#;

const TOML_TAG_FIRST: &str = "\
version = 3
name = \"service-alpha\"
host = \"127.0.0.1\"
port = 8080
enabled = true
tags = [\"api\", \"prod\", \"v3\"]
";
const TOML_OUT_OF_ORDER: &str = "\
name = \"service-alpha\"
host = \"127.0.0.1\"
port = 8080
enabled = true
tags = [\"api\", \"prod\", \"v3\"]
version = 3
";
const TOML_UNTAGGED: &str = "legacy = \"service-alpha\"\n";
const TOML_V1_CHAIN: &str = "version = 1\nname = \"service-alpha\"\n";

fn sample_baseline() -> BaselineConfig {
    BaselineConfig {
        name: "service-alpha".to_owned(),
        host: "127.0.0.1".to_owned(),
        port: 8080,
        enabled: true,
        tags: vec!["api".to_owned(), "prod".to_owned(), "v3".to_owned()],
    }
}

fn sample_config() -> Config {
    Config {
        name: "service-alpha".to_owned(),
        host: "127.0.0.1".to_owned(),
        port: 8080,
        enabled: true,
        tags: vec!["api".to_owned(), "prod".to_owned(), "v3".to_owned()],
    }
}

fn sample_adjacent_config() -> AdjacentConfig {
    AdjacentConfig {
        name: "service-alpha".to_owned(),
        host: "127.0.0.1".to_owned(),
        port: 8080,
        enabled: true,
        tags: vec!["api".to_owned(), "prod".to_owned(), "v3".to_owned()],
    }
}

fn sample_external_config() -> ExternalConfig {
    ExternalConfig {
        name: "service-alpha".to_owned(),
        host: "127.0.0.1".to_owned(),
        port: 8080,
        enabled: true,
        tags: vec!["api".to_owned(), "prod".to_owned(), "v3".to_owned()],
    }
}

fn sample_field_config() -> FieldVersionedConfig {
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

fn sample_rolling_config() -> RollingConfig {
    RollingConfig {
        name: "service-alpha".to_owned(),
        host: "127.0.0.1".to_owned(),
        port: 8080,
        enabled: true,
        tags: vec!["api".to_owned(), "prod".to_owned(), "v3".to_owned()],
    }
}

fn sample_proxy_config() -> ProxyConfig {
    ProxyConfig {
        name: "service-alpha".to_owned(),
        host: "127.0.0.1".to_owned(),
        port: 8080,
        enabled: true,
        tags: vec!["api".to_owned(), "prod".to_owned(), "v3".to_owned()],
    }
}

// =============================================================================
// Benchmark groups
// =============================================================================

fn bench_baseline(c: &mut Criterion) {
    let baseline = sample_baseline();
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

fn bench_internal(c: &mut Criterion) {
    let config = sample_config();
    let mut group = c.benchmark_group("internal/json");

    group.bench_function("tag_first_streaming", |b| {
        b.iter(|| serde_json::from_str::<Config>(black_box(JSON_TAG_FIRST)).expect("valid tag-first JSON"));
    });

    group.bench_function("out_of_order_buffering", |b| {
        b.iter(|| {
            serde_json::from_str::<Config>(black_box(JSON_OUT_OF_ORDER)).expect("valid out-of-order JSON")
        });
    });

    group.bench_function("migrate_v1_to_v3", |b| {
        b.iter(|| serde_json::from_str::<Config>(black_box(JSON_V1_CHAIN)).expect("valid v1 JSON"));
    });

    group.bench_function("serialize", |b| {
        b.iter(|| serde_json::to_string(black_box(&config)).expect("serialize internal JSON"));
    });

    group.finish();
}

fn bench_adjacent(c: &mut Criterion) {
    let adjacent = sample_adjacent_config();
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

fn bench_external(c: &mut Criterion) {
    let external = sample_external_config();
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

fn bench_untagged(c: &mut Criterion) {
    let mut group = c.benchmark_group("untagged/json");

    group.bench_function("tagged_fast_path", |b| {
        b.iter(|| serde_json::from_str::<Config>(black_box(JSON_TAG_FIRST)).expect("valid tagged JSON"));
    });

    group.bench_function("untagged_fallback", |b| {
        b.iter(|| serde_json::from_str::<Config>(black_box(JSON_UNTAGGED)).expect("valid untagged JSON"));
    });

    group.finish();
}

fn bench_migrations(c: &mut Criterion) {
    let mut group = c.benchmark_group("migrations/json");

    group.bench_function("dag_v1_to_v4", |b| {
        b.iter(|| serde_json::from_str::<DagConfig>(black_box(JSON_DAG_V1)).expect("valid DAG v1 JSON"));
    });

    group.bench_function("same_type_v3_to_v4", |b| {
        b.iter(|| {
            serde_json::from_str::<DagConfig>(black_box(JSON_DAG_V3)).expect("valid same-type v3 JSON")
        });
    });

    group.bench_function("migrated_wrapper_v1", |b| {
        b.iter(|| {
            serde_json::from_str::<Migrated<DagConfig>>(black_box(JSON_DAG_V1))
                .expect("valid Migrated<DagConfig> v1 JSON")
        });
    });

    group.finish();
}

fn bench_field_versioning(c: &mut Criterion) {
    let cfg = sample_field_config();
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

fn bench_rolling_deploys(c: &mut Criterion) {
    let rolling = sample_rolling_config();
    let proxy = sample_proxy_config();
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

fn bench_formats(c: &mut Criterion) {
    let config = sample_config();
    let adjacent = sample_adjacent_config();

    let mut group = c.benchmark_group("formats");

    group.bench_function("ron", |b| {
        b.iter(|| {
            let a = ron::from_str::<Config>(black_box(RON_TAG_FIRST)).expect("valid tag-first RON");
            let c_ooo = ron::from_str::<Config>(black_box(RON_OUT_OF_ORDER)).expect("valid out-of-order RON");
            let u = ron::from_str::<Config>(black_box(RON_UNTAGGED)).expect("valid untagged RON");
            let m = ron::from_str::<Config>(black_box(RON_V1_CHAIN)).expect("valid v1 RON");
            let s_int = ron::to_string(black_box(&config)).expect("serialize RON");
            let s_adj = ron::to_string(black_box(&adjacent)).expect("serialize adjacent RON");
            black_box((a, c_ooo, u, m, s_int, s_adj))
        });
    });

    group.bench_function("toml", |b| {
        b.iter(|| {
            let a = toml::from_str::<Config>(black_box(TOML_TAG_FIRST)).expect("valid tag-first TOML");
            let c_ooo =
                toml::from_str::<Config>(black_box(TOML_OUT_OF_ORDER)).expect("valid out-of-order TOML");
            let u = toml::from_str::<Config>(black_box(TOML_UNTAGGED)).expect("valid untagged TOML");
            let m = toml::from_str::<Config>(black_box(TOML_V1_CHAIN)).expect("valid v1 TOML");
            let s_int = toml::to_string(black_box(&config)).expect("serialize TOML");
            let s_adj = toml::to_string(black_box(&adjacent)).expect("serialize adjacent TOML");
            black_box((a, c_ooo, u, m, s_int, s_adj))
        });
    });

    group.finish();
}

criterion_group!(
    benches,
    bench_baseline,
    bench_internal,
    bench_adjacent,
    bench_external,
    bench_untagged,
    bench_migrations,
    bench_field_versioning,
    bench_rolling_deploys,
    bench_formats
);
criterion_main!(benches);

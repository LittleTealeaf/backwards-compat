//! DAG migration, same-type migration, and `Migrated<T>` benchmarks (`migrations/json`).

use core::hint::black_box;
use core::num::ParseIntError;

use backwards_compat::{Migrated, backwards_compat};
use criterion::Criterion;
use serde::Deserialize;
use thiserror::Error;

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

const JSON_DAG_V1: &str = r#"{"version":1,"name":"service-alpha","port_text":"8080"}"#;
const JSON_DAG_V3: &str =
    r#"{"version":3,"name":"service-alpha","host":"127.0.0.1","port":8080,"enabled":true,"tags":[]}"#;

pub fn bench(c: &mut Criterion) {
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

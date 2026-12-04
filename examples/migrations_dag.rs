//! Focused example isolating DAG migration graphs, fallible migrations (`try_from`, `try_with`),
//! custom migration functions (`with`), same-type (`Self => Self`) migrations, and `Migrated<T>`.
//!
//! Uses `serde_json` so release binary size isolates migration-DAG codegen overhead.

use core::hint::black_box;
use core::num::ParseIntError;

use backwards_compat::{Migrated, backwards_compat};
use serde::Deserialize;
use thiserror::Error;

#[derive(Debug, Error)]
enum MigrationError {
    #[error("invalid port: {0}")]
    InvalidPort(#[from] ParseIntError),
    #[error("name must not be empty")]
    EmptyName,
}

#[derive(Debug, Clone, Deserialize)]
struct ConfigV1 {
    name: String,
    port_text: String,
}

#[derive(Debug, Clone, Deserialize)]
struct ConfigV2 {
    name: String,
    host: String,
    port: u16,
}

impl TryFrom<ConfigV1> for ConfigV2 {
    type Error = MigrationError;

    fn try_from(v1: ConfigV1) -> Result<Self, Self::Error> {
        let port = v1.port_text.parse::<u16>()?;
        Ok(Self {
            name: v1.name,
            host: "127.0.0.1".to_owned(),
            port,
        })
    }
}

fn validate_and_upgrade(v2: ConfigV2) -> Result<Config, MigrationError> {
    if v2.name.is_empty() {
        return Err(MigrationError::EmptyName);
    }
    Ok(Config {
        name: v2.name,
        host: v2.host,
        port: v2.port,
        enabled: true,
        tags: Vec::new(),
    })
}

fn normalize_tags(mut cfg: Config) -> Config {
    if cfg.tags.is_empty() {
        cfg.tags.push("default".to_owned());
    }
    cfg
}

// Demonstrates:
// - `try_from` on v1 -> v2
// - `try_with` on v2 -> v3 (`=> 3`)
// - Same-type `with` on v3 (`Self`) -> v4 (`Self`)
#[backwards_compat(
    tag = "version",
    versions(
        #[migrate(try_from)]
        1: ConfigV1 => 2,
        #[migrate(try_with = validate_and_upgrade)]
        2: ConfigV2 => 3,
        #[migrate(with = normalize_tags)]
        3: Self => 4,
        #[current]
        4: Self,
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

fn main() {
    // 1. Multi-hop v1 -> v2 (try_from) -> v3 (try_with) -> v4 (same-type with).
    let v1_json = black_box(r#"{"version":1,"name":"service-alpha","port_text":"8080"}"#);
    let from_v1: Config = serde_json::from_str(v1_json).expect("v1 DAG migration");
    assert_eq!(
        from_v1,
        Config {
            name: "service-alpha".to_owned(),
            host: "127.0.0.1".to_owned(),
            port: 8080,
            enabled: true,
            tags: vec!["default".to_owned()],
        },
        "v1 must traverse try_from -> try_with -> same-type with"
    );

    // 2. Direct same-type v3 -> v4 hop.
    let v3_json = black_box(
        r#"{"version":3,"name":"service-alpha","host":"127.0.0.1","port":8080,"enabled":true,"tags":[]}"#,
    );
    let from_v3: Config = serde_json::from_str(v3_json).expect("v3 same-type migration");
    assert_eq!(
        from_v3.tags,
        vec!["default".to_owned()],
        "v3 -> v4 same-type migration must populate default tag"
    );

    // 3. `Migrated<Config>` reports whether a migration occurred and the source version tag.
    let migrated: Migrated<Config> =
        serde_json::from_str(black_box(v1_json)).expect("Migrated<Config> from v1");
    assert!(
        migrated.was_migrated(),
        "v1 payload must report was_migrated() == true"
    );
    assert_eq!(
        migrated.source_version(),
        Some(1),
        "v1 payload must report source_version == Some(1)"
    );
    let inner = black_box(migrated.into_inner());
    assert_eq!(inner, from_v1, "Migrated::into_inner must match Config");

    // 4. Current-version payload does not run v3's same-type migration.
    let v4_json = black_box(
        r#"{"version":4,"name":"service-alpha","host":"127.0.0.1","port":8080,"enabled":true,"tags":[]}"#,
    );
    let current: Migrated<Config> = serde_json::from_str(v4_json).expect("Migrated<Config> from v4");
    assert!(
        !current.was_migrated(),
        "v4 payload must report was_migrated() == false"
    );
    assert!(
        current.into_inner().tags.is_empty(),
        "v4 payload must bypass v3 -> v4 migration"
    );

    let encoded = serde_json::to_string(black_box(&from_v1)).expect("serialize Config");
    assert!(
        encoded.contains(r#""version":4"#),
        "serialized Config must emit version 4"
    );
}

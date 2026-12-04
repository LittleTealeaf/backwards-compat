//! Focused example isolating cold version outlining (`#[cold]`, container-level `cold`,
//! `#[migrate(..., cold)]`, `#[serializable(..., cold)]`, and `#[serialize(..., cold)]`).
//!
//! Uses `serde_json` and the canonical 5-field `Config` shape for direct binary-size comparison
//! against `baseline_serde` and `internal_tagging`.

use core::hint::black_box;

use backwards_compat::{BackwardsCompatSerialize, backwards_compat};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ConfigV1 {
    name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ConfigV2 {
    name: String,
    host: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ConfigV3 {
    name: String,
    host: String,
    port: u16,
}

impl From<ConfigV1> for ConfigV2 {
    fn from(v1: ConfigV1) -> Self {
        Self {
            name: v1.name,
            host: "127.0.0.1".to_owned(),
        }
    }
}

impl From<ConfigV2> for ConfigV3 {
    fn from(v2: ConfigV2) -> Self {
        Self {
            name: v2.name,
            host: v2.host,
            port: 8080,
        }
    }
}

impl From<ConfigV3> for Config {
    fn from(v3: ConfigV3) -> Self {
        Self {
            name: v3.name,
            host: v3.host,
            port: v3.port,
            enabled: true,
            tags: Vec::new(),
        }
    }
}

impl From<&Config> for ConfigV1 {
    fn from(cfg: &Config) -> Self {
        Self {
            name: cfg.name.clone(),
        }
    }
}

impl From<&Config> for ConfigV2 {
    fn from(cfg: &Config) -> Self {
        Self {
            name: cfg.name.clone(),
            host: cfg.host.clone(),
        }
    }
}

impl From<&Config> for ConfigV3 {
    fn from(cfg: &Config) -> Self {
        Self {
            name: cfg.name.clone(),
            host: cfg.host.clone(),
            port: cfg.port,
        }
    }
}

// 1. Granular per-version and per-attribute coldness:
//    - v1: `#[cold]` outlines both deserialization/migration and `as_version(1)`.
//    - v2: `#[serializable(into, cold)]` keeps reading v2 warm while outlining `as_version(2)`.
//    - v3: `#[migrate(from, cold)]` outlines reading v3 while keeping `as_version(3)` warm.
//    - v4: `#[current]` stays hot and is checked first in the generated `match`.
#[backwards_compat(
    tag = "version",
    versions(
        #[cold]
        #[serializable]
        1: ConfigV1,
        #[serializable(into, cold)]
        2: ConfigV2,
        #[migrate(from, cold)]
        #[serializable]
        3: ConfigV3,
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

// 2. Container-level `cold`: marks every version except `#[current]` (and `#[serialize]`) cold.
#[backwards_compat(
    cold,
    tag = "version",
    versions(
        1: ConfigV1,
        2: ConfigV2,
        #[current]
        3: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ColdLegacyConfig {
    name: String,
    host: String,
    port: u16,
    enabled: bool,
    tags: Vec<String>,
}

impl From<ConfigV2> for ColdLegacyConfig {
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

fn main() {
    let sample = black_box(Config {
        name: "service-alpha".to_owned(),
        host: "127.0.0.1".to_owned(),
        port: 8080,
        enabled: true,
        tags: vec!["api".to_owned(), "prod".to_owned()],
    });

    // Hot current v4 roundtrip.
    let v4_json = black_box(serde_json::to_string(&sample).expect("serialize v4"));
    let roundtrip: Config = serde_json::from_str(black_box(&v4_json)).expect("deserialize v4");
    assert_eq!(black_box(&roundtrip), &sample, "v4 roundtrip must preserve value");

    // Cold v1 multi-hop migration (v1 -> v2 -> v3 -> v4) and cold as_version(1).
    let from_v1: Config =
        serde_json::from_str(black_box(r#"{"version":1,"name":"service-alpha"}"#)).expect("v1");
    assert_eq!(
        black_box(&from_v1).port,
        8080,
        "v1 must migrate through v2 and v3"
    );

    let as_v1 = black_box(serde_json::to_string(&sample.as_version(1)).expect("as_version(1)"));
    assert!(as_v1.contains(r#""version":1"#), "as_version(1) must emit v1 tag");

    // Warm read v2 + cold as_version(2), and cold read v3 + warm as_version(3).
    let from_v2: Config =
        serde_json::from_str(black_box(r#"{"version":2,"name":"svc","host":"10.0.0.1"}"#)).expect("v2");
    assert_eq!(black_box(&from_v2).host, "10.0.0.1", "v2 must preserve host");

    let as_v2 = black_box(serde_json::to_string(&sample.as_version(2)).expect("as_version(2)"));
    assert!(as_v2.contains(r#""version":2"#), "as_version(2) must emit v2 tag");

    let from_v3: Config = serde_json::from_str(black_box(
        r#"{"version":3,"name":"svc","host":"10.0.0.1","port":9090}"#,
    ))
    .expect("v3");
    assert_eq!(black_box(&from_v3).port, 9090, "v3 must preserve port");

    let as_v3 = black_box(serde_json::to_string(&sample.as_version(3)).expect("as_version(3)"));
    assert!(as_v3.contains(r#""version":3"#), "as_version(3) must emit v3 tag");

    // Container-level `cold` marks v1 and v2 cold while keeping current v3 hot.
    let legacy_from_v1: ColdLegacyConfig =
        serde_json::from_str(black_box(r#"{"version":1,"name":"legacy"}"#)).expect("legacy v1");
    assert_eq!(
        black_box(&legacy_from_v1).name,
        "legacy",
        "cold legacy v1 must migrate name"
    );
    let legacy_json = black_box(serde_json::to_string(&legacy_from_v1).expect("serialize legacy v3"));
    assert!(
        legacy_json.contains(r#""version":3"#),
        "ColdLegacyConfig must serialize at current version 3"
    );
}

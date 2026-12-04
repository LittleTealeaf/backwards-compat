//! Focused example isolating unversioned (`_`) schema fallbacks:
//! - Single untagged legacy schema (`_: LegacyV0 => Self`)
//! - Multiple untagged fallback schemas tried in declaration order
//! - Inline alias combining a version tag with untagged (`1 | _: Self`)
//!
//! Uses `serde_json` and the canonical 5-field `Config` shape for direct binary-size comparison
//! against `examples/baseline_serde.rs` and `examples/internal_tagging.rs`.

use core::hint::black_box;

use backwards_compat::backwards_compat;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigLegacyMinimal {
    legacy_name: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigLegacyWithHost {
    legacy_name: String,
    host: String,
}

#[derive(Debug, Clone, Deserialize)]
struct ConfigV1 {
    name: String,
}

#[backwards_compat(
    tag = "version",
    versions(
        _: ConfigLegacyMinimal => Self,
        _: ConfigLegacyWithHost => Self,
        1: ConfigV1,
        #[current] 2: Self,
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

impl From<ConfigLegacyMinimal> for Config {
    fn from(v0: ConfigLegacyMinimal) -> Self {
        Self {
            name: v0.legacy_name,
            host: "127.0.0.1".to_owned(),
            port: 8080,
            enabled: true,
            tags: Vec::new(),
        }
    }
}

impl From<ConfigLegacyWithHost> for Config {
    fn from(v0: ConfigLegacyWithHost) -> Self {
        Self {
            name: v0.legacy_name,
            host: v0.host,
            port: 8080,
            enabled: true,
            tags: Vec::new(),
        }
    }
}

impl From<ConfigV1> for Config {
    fn from(v1: ConfigV1) -> Self {
        Self {
            name: v1.name,
            host: "127.0.0.1".to_owned(),
            port: 8080,
            enabled: true,
            tags: Vec::new(),
        }
    }
}

// `1 | _: Self` accepts both explicitly tagged version 1 and untagged payloads directly as `Self`.
#[backwards_compat(tag = "version", versions(1 | _: Self))]
#[derive(Debug, PartialEq, Eq)]
struct FlexibleConfig {
    name: String,
    port: u16,
}

fn main() {
    // 1. Tagged fast path.
    let tagged = black_box(
        r#"{"version":2,"name":"service-alpha","host":"127.0.0.1","port":8080,"enabled":true,"tags":["api"]}"#,
    );
    let current: Config = serde_json::from_str(tagged).expect("tagged v2 JSON");
    assert_eq!(current.name, "service-alpha", "tagged v2 name must match");

    // 2. First untagged fallback (`ConfigLegacyMinimal`).
    let untagged_min = black_box(r#"{"legacy_name":"service-alpha"}"#);
    let from_min: Config = serde_json::from_str(untagged_min).expect("first untagged fallback");
    assert_eq!(
        from_min.host, "127.0.0.1",
        "minimal untagged fallback must populate default host"
    );

    // 3. Second untagged fallback (`ConfigLegacyWithHost`).
    let untagged_host = black_box(r#"{"legacy_name":"service-alpha","host":"10.0.0.5"}"#);
    let from_host: Config = serde_json::from_str(untagged_host).expect("second untagged fallback");
    assert_eq!(
        from_host.host, "10.0.0.5",
        "second untagged fallback must preserve host"
    );

    // 4. `1 | _: Self` accepts both untagged and tagged payloads.
    let flex_untagged: FlexibleConfig =
        serde_json::from_str(black_box(r#"{"name":"edge","port":9090}"#)).expect("untagged FlexibleConfig");
    let flex_tagged: FlexibleConfig =
        serde_json::from_str(black_box(r#"{"version":1,"name":"edge","port":9090}"#))
            .expect("tagged FlexibleConfig");
    assert_eq!(
        flex_untagged, flex_tagged,
        "1 | _: Self must decode tagged and untagged identically"
    );

    let encoded = serde_json::to_string(black_box(&current)).expect("serialize Config");
    assert!(
        encoded.contains(r#""version":2"#),
        "serialized Config must include version 2 tag"
    );
}

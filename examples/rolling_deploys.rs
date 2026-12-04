//! Focused example isolating rolling-deploy serialization (`#[serialize(...)]`), runtime version
//! selection (`#[serializable(...)]` + `as_version`), proxy redirection (`via = Proxy`), and
//! one-way (`serialize = false`) toggles.
//!
//! Uses `serde_json` and the canonical 5-field `Config` shape for direct binary-size comparison.

use core::hint::black_box;

use backwards_compat::{BackwardsCompatSerialize, backwards_compat};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ConfigV1 {
    name: String,
    host: String,
}

// `#[serializable]` enables runtime `cfg.as_version(1)` for gradual rollouts and versioned APIs.
#[backwards_compat(
    tag = "version",
    versions(
        #[serializable]
        1: ConfigV1,
        #[current]
        2: Self,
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

impl From<ConfigV1> for Config {
    fn from(v1: ConfigV1) -> Self {
        Self {
            name: v1.name,
            host: v1.host,
            port: 8080,
            enabled: true,
            tags: Vec::new(),
        }
    }
}

impl From<&Config> for ConfigV1 {
    fn from(cfg: &Config) -> Self {
        Self {
            name: cfg.name.clone(),
            host: cfg.host.clone(),
        }
    }
}

// `#[serialize(into)]` emits the older v1 format by default while still reading v1 and v2.
#[backwards_compat(
    tag = "version",
    versions(
        #[serialize(into)]
        1: ConfigV1,
        #[current]
        2: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct RollingOutConfig {
    name: String,
    host: String,
    port: u16,
}

impl From<ConfigV1> for RollingOutConfig {
    fn from(v1: ConfigV1) -> Self {
        Self {
            name: v1.name,
            host: v1.host,
            port: 8080,
        }
    }
}

impl From<&RollingOutConfig> for ConfigV1 {
    fn from(cfg: &RollingOutConfig) -> Self {
        Self {
            name: cfg.name.clone(),
            host: cfg.host.clone(),
        }
    }
}

// Proxy redirection (`via = ...`) delegates wire formatting to a dedicated versioned DTO.
#[derive(Debug, Clone, Deserialize)]
struct WireEndpointV1 {
    host: String,
}

#[backwards_compat(tag = "version", versions(1: WireEndpointV1, #[current] 2: Self))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct WireEndpoint {
    host: String,
    port: u16,
}

impl From<WireEndpointV1> for WireEndpoint {
    fn from(v1: WireEndpointV1) -> Self {
        Self {
            host: v1.host,
            port: 8080,
        }
    }
}

#[backwards_compat(via = WireEndpoint)]
#[derive(Debug, PartialEq, Eq)]
struct DomainEndpoint {
    host: String,
    port: u16,
}

impl From<WireEndpoint> for DomainEndpoint {
    fn from(wire: WireEndpoint) -> Self {
        Self {
            host: wire.host,
            port: wire.port,
        }
    }
}

impl From<&DomainEndpoint> for WireEndpoint {
    fn from(domain: &DomainEndpoint) -> Self {
        Self {
            host: domain.host.clone(),
            port: domain.port,
        }
    }
}

// One-way `serialize = false` generates only `Deserialize` (no `Serialize` codegen).
#[backwards_compat(serialize = false, versions(1: ConfigV1, #[current] 2: Self))]
#[derive(Debug, PartialEq, Eq)]
struct ReadOnlyConfig {
    name: String,
    host: String,
}

impl From<ConfigV1> for ReadOnlyConfig {
    fn from(v1: ConfigV1) -> Self {
        Self {
            name: v1.name,
            host: v1.host,
        }
    }
}

fn main() {
    let cfg = Config {
        name: "service-alpha".to_owned(),
        host: "127.0.0.1".to_owned(),
        port: 8080,
        enabled: true,
        tags: vec!["api".to_owned(), "prod".to_owned()],
    };

    // 1. Runtime version selection with `as_version(1)`.
    let v1_json = serde_json::to_string(black_box(&cfg.as_version(1))).expect("serialize v1");
    assert!(
        v1_json.contains(r#""version":1"#),
        "as_version(1) must emit version 1 tag"
    );
    let upgraded: Config = serde_json::from_str(black_box(&v1_json)).expect("read v1 back");
    assert_eq!(upgraded.name, cfg.name, "upgraded v1 name must match");

    // 2. Rolling-deploy default serialization (`#[serialize(into)]`).
    let rolling = RollingOutConfig {
        name: "service-alpha".to_owned(),
        host: "127.0.0.1".to_owned(),
        port: 9090,
    };
    let rolling_json = serde_json::to_string(black_box(&rolling)).expect("serialize RollingOutConfig");
    assert!(
        rolling_json.contains(r#""version":1"#),
        "#[serialize(into)] must emit v1 wire format by default"
    );

    // 3. Proxy redirection (`via = WireEndpoint`).
    let domain: DomainEndpoint = serde_json::from_str(black_box(r#"{"version":1,"host":"10.0.0.1"}"#))
        .expect("decode DomainEndpoint via proxy");
    assert_eq!(
        domain,
        DomainEndpoint {
            host: "10.0.0.1".to_owned(),
            port: 8080,
        },
        "proxy v1 must upgrade into DomainEndpoint"
    );
    let domain_json = serde_json::to_string(black_box(&domain)).expect("serialize DomainEndpoint via proxy");
    assert!(
        domain_json.contains(r#""version":2"#),
        "proxy serialization must emit v2 tag"
    );

    // 4. One-way read-only config (`serialize = false`).
    let ro: ReadOnlyConfig =
        serde_json::from_str(black_box(r#"{"version":1,"name":"ro","host":"127.0.0.1"}"#))
            .expect("decode ReadOnlyConfig");
    assert_eq!(black_box(ro).name, "ro", "ReadOnlyConfig must decode v1");
}

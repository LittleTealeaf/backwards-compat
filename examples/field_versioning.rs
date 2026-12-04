//! Focused example isolating field-level versioning on standalone structs, combined
//! container+field versioned structs, and enum variants.
//!
//! Uses `serde_json` so release binary size isolates field-level adapter codegen overhead.

use core::hint::black_box;

use backwards_compat::backwards_compat;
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

// 1. Standalone unversioned struct with a field-level versioned field.
#[backwards_compat]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ServiceConfig {
    name: String,
    #[backwards_compat(tag = "v", versions(1: EndpointV1, #[current] 2: Self))]
    endpoint: Endpoint,
    enabled: bool,
    tags: Vec<String>,
}

// 2. Combined container-level versioning + inner field-level versioning.
#[derive(Debug, Deserialize)]
struct EnvelopeV1 {
    name: String,
}

#[backwards_compat(tag = "version", versions(1: EnvelopeV1, #[current] 2: Self))]
#[derive(Debug, PartialEq, Eq)]
struct Envelope {
    name: String,
    #[backwards_compat(tag = "v", versions(1: EndpointV1, #[current] 2: Self))]
    endpoint: Endpoint,
}

impl From<EnvelopeV1> for Envelope {
    fn from(v1: EnvelopeV1) -> Self {
        Self {
            name: v1.name,
            endpoint: Endpoint {
                host: "127.0.0.1".to_owned(),
                port: 8080,
            },
        }
    }
}

// 3. Enum variant with field-level versioning.
#[backwards_compat]
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Target {
    Direct(#[backwards_compat(tag = "v", versions(1: EndpointV1, #[current] 2: Self))] Endpoint),
    Disabled,
}

fn main() {
    // Field-level versioning defaults to adjacent tagging (`tag` + `content = "data"`).
    // 1. Standalone struct with v1 field upgraded to v2.
    let v1_field_json = black_box(
        r#"{"name":"service-alpha","endpoint":{"v":1,"data":{"host":"127.0.0.1"}},"enabled":true,"tags":["api"]}"#,
    );
    let cfg: ServiceConfig = serde_json::from_str(v1_field_json).expect("ServiceConfig with v1 endpoint");
    assert_eq!(
        cfg.endpoint,
        Endpoint {
            host: "127.0.0.1".to_owned(),
            port: 8080,
        },
        "v1 endpoint field must upgrade to v2"
    );
    let encoded_cfg = serde_json::to_string(black_box(&cfg)).expect("serialize ServiceConfig");
    assert!(
        encoded_cfg.contains(r#""v":2"#),
        "serialized endpoint field must emit v2 tag"
    );

    // 2. Combined container + field versioning.
    let env_json = black_box(
        r#"{"version":2,"name":"service-alpha","endpoint":{"v":1,"data":{"host":"10.0.0.1"}}}"#,
    );
    let env: Envelope = serde_json::from_str(env_json).expect("Envelope with v1 endpoint");
    assert_eq!(
        env.endpoint.port, 8080,
        "Envelope v2 with v1 endpoint must upgrade inner field"
    );
    let _encoded_env = black_box(serde_json::to_string(black_box(&env)).expect("serialize env"));

    // 3. Enum variant field-level versioning.
    let target: Target = serde_json::from_str(black_box(
        r#"{"Direct":{"v":1,"data":{"host":"10.0.0.2"}}}"#,
    ))
    .expect("Target::Direct with v1 endpoint");
    assert_eq!(
        target,
        Target::Direct(Endpoint {
            host: "10.0.0.2".to_owned(),
            port: 8080,
        }),
        "enum variant field must upgrade v1 endpoint"
    );
    let _encoded_target = black_box(serde_json::to_string(black_box(&target)).expect("serialize target"));
}

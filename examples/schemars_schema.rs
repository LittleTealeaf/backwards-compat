//! Focused example isolating optional `schemars` JSON Schema generation (`--features schemars`).
//!
//! Declared with `required-features = ["schemars"]` in `Cargo.toml` so default builds skip it and
//! `--all-features` builds isolate the exact binary-size cost of `schemars::JsonSchema` codegen.

use core::hint::black_box;

use backwards_compat::backwards_compat;
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize, JsonSchema)]
struct ConfigV1 {
    name: String,
}

#[backwards_compat(tag = "version", versions(1: ConfigV1, #[current] 2: Self))]
#[derive(Debug, Clone, PartialEq, Eq, JsonSchema)]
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
            host: "127.0.0.1".to_owned(),
            port: 8080,
            enabled: true,
            tags: Vec::new(),
        }
    }
}

fn main() {
    let schema = black_box(schemars::schema_for!(Config));
    let schema_json = serde_json::to_string(black_box(&schema)).expect("serialize JSON Schema");
    assert!(
        schema_json.contains("oneOf") && schema_json.contains("version"),
        "generated JSON Schema must describe versioned oneOf union"
    );

    let decoded: Config =
        serde_json::from_str(black_box(r#"{"version":1,"name":"service-alpha"}"#)).expect("decode v1 JSON");
    let encoded = serde_json::to_string(black_box(&decoded)).expect("serialize v2 JSON");
    assert!(
        encoded.contains(r#""version":2"#),
        "serialized Config must include version 2 tag"
    );
}

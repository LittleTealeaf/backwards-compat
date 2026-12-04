//! Focused example isolating internal tagging (`tag = "version"`), sequential `From` migrations,
//! string tags, and inline `|` tag aliases.
//!
//! Uses the canonical 5-field `Config` shape with `serde_json` so release binary size can be
//! compared directly against `examples/baseline_serde.rs`.

use core::hint::black_box;

use backwards_compat::backwards_compat;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
struct ConfigV1 {
    name: String,
}

#[derive(Debug, Clone, Deserialize)]
struct ConfigV2 {
    name: String,
    host: String,
}

impl From<ConfigV1> for ConfigV2 {
    fn from(v1: ConfigV1) -> Self {
        Self {
            name: v1.name,
            host: "127.0.0.1".to_owned(),
        }
    }
}

#[backwards_compat(
    tag = "version",
    versions(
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

#[derive(Debug, Deserialize)]
struct StringTaggedV1 {
    name: String,
}

// String tags and `|` aliases let multiple wire labels map to the same schema version.
#[backwards_compat(
    tag = "schema",
    versions(
        "v1" | "1.0": StringTaggedV1,
        #[current] "v2" | "2.0": Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
struct StringTaggedConfig {
    name: String,
    port: u16,
}

impl From<StringTaggedV1> for StringTaggedConfig {
    fn from(v1: StringTaggedV1) -> Self {
        Self {
            name: v1.name,
            port: 8080,
        }
    }
}

fn main() {
    // 1. Tag-first streaming fast path (current version).
    let tag_first = black_box(
        r#"{"version":3,"name":"service-alpha","host":"127.0.0.1","port":8080,"enabled":true,"tags":["api","prod"]}"#,
    );
    let current: Config = serde_json::from_str(tag_first).expect("tag-first v3 JSON");
    assert_eq!(current.name, "service-alpha", "v3 name must match");
    assert_eq!(current.port, 8080, "v3 port must match");

    // 2. Out-of-order tag path (buffers prefix fields until `"version"` is seen).
    let out_of_order = black_box(
        r#"{"name":"service-alpha","host":"127.0.0.1","port":8080,"enabled":true,"tags":["api","prod"],"version":3}"#,
    );
    let buffered: Config = serde_json::from_str(out_of_order).expect("out-of-order v3 JSON");
    assert_eq!(buffered, current, "out-of-order v3 must match tag-first decode");

    // 3. Sequential v1 -> v2 -> v3 upgrade.
    let v1_json = black_box(r#"{"version":1,"name":"service-alpha"}"#);
    let upgraded: Config = serde_json::from_str(v1_json).expect("v1 JSON");
    assert_eq!(
        upgraded,
        Config {
            name: "service-alpha".to_owned(),
            host: "127.0.0.1".to_owned(),
            port: 8080,
            enabled: true,
            tags: Vec::new(),
        },
        "v1 must upgrade through v2 to v3"
    );

    // 4. Serialize emits the current tag `"version":3`.
    let encoded = serde_json::to_string(black_box(&current)).expect("serialize v3 JSON");
    assert!(
        encoded.contains(r#""version":3"#),
        "serialized JSON must include version 3 tag"
    );
    let reparsed: Config = serde_json::from_str(black_box(&encoded)).expect("reparse v3 JSON");
    assert_eq!(black_box(reparsed), current, "round-tripped Config must match");

    // 5. String tags with `|` aliases.
    let alias_v1 = black_box(r#"{"schema":"1.0","name":"edge"}"#);
    let decoded_alias: StringTaggedConfig = serde_json::from_str(alias_v1).expect("string-alias v1 JSON");
    assert_eq!(
        decoded_alias,
        StringTaggedConfig {
            name: "edge".to_owned(),
            port: 8080,
        },
        "string alias 1.0 must upgrade to v2"
    );
    let encoded_alias =
        serde_json::to_string(black_box(&decoded_alias)).expect("serialize string-tagged JSON");
    assert!(
        encoded_alias.contains(r#""schema":"v2""#),
        "primary string tag must be emitted on serialize"
    );
}

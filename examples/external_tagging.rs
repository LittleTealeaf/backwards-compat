//! Focused example isolating external tagging (`external`) with a non-self-describing binary
//! format (`postcard`).
//!
//! External tagging wraps payloads as Serde enum variants, making it compatible with compact
//! binary codecs like `postcard` and `bitcode` that do not carry field names on the wire.

use core::hint::black_box;

use backwards_compat::{BackwardsCompatSerialize, backwards_compat};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ConfigV1 {
    name: String,
}

#[backwards_compat(
    external,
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
            host: "127.0.0.1".to_owned(),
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
        }
    }
}

fn main() {
    let current = Config {
        name: "service-alpha".to_owned(),
        host: "127.0.0.1".to_owned(),
        port: 8080,
        enabled: true,
        tags: vec!["api".to_owned(), "prod".to_owned()],
    };

    // 1. Current-version postcard round-trip.
    let current_bytes = postcard::to_allocvec(black_box(&current)).expect("serialize current postcard");
    let decoded_current: Config =
        postcard::from_bytes(black_box(&current_bytes)).expect("deserialize current postcard");
    assert_eq!(
        decoded_current, current,
        "external-tagged current version must round-trip via postcard"
    );

    // 2. Prior-version postcard payload produced with `as_version(1)` and upgraded on read.
    let v1_bytes = postcard::to_allocvec(black_box(&current.as_version(1))).expect("serialize v1 postcard");
    let upgraded: Config =
        postcard::from_bytes(black_box(&v1_bytes)).expect("deserialize and upgrade v1 postcard");
    assert_eq!(
        upgraded,
        Config {
            name: "service-alpha".to_owned(),
            host: "127.0.0.1".to_owned(),
            port: 8080,
            enabled: true,
            tags: Vec::new(),
        },
        "external-tagged v1 postcard payload must upgrade to v2"
    );
}

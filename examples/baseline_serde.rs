//! Plain `serde` + `serde_json` baseline for binary-size comparison.
//!
//! Defines the same 5-field `Config` shape used across the focused `backwards-compat` examples,
//! without any versioning macro, so release binary-size measurements show the exact baseline floor
//! of `std` + `serde` + `serde_json`.

use core::hint::black_box;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Config {
    name: String,
    host: String,
    port: u16,
    enabled: bool,
    tags: Vec<String>,
}

fn main() {
    let input = black_box(
        r#"{"name":"service-alpha","host":"127.0.0.1","port":8080,"enabled":true,"tags":["api","prod"]}"#,
    );
    let decoded: Config = serde_json::from_str(input).expect("valid baseline JSON");
    assert_eq!(
        decoded,
        Config {
            name: "service-alpha".to_owned(),
            host: "127.0.0.1".to_owned(),
            port: 8080,
            enabled: true,
            tags: vec!["api".to_owned(), "prod".to_owned()],
        },
        "baseline Config must round-trip from JSON"
    );

    let encoded = serde_json::to_string(black_box(&decoded)).expect("serialize baseline JSON");
    let reparsed: Config = serde_json::from_str(black_box(&encoded)).expect("reparse baseline JSON");
    assert_eq!(
        black_box(reparsed),
        decoded,
        "re-encoded baseline Config must match original"
    );
}

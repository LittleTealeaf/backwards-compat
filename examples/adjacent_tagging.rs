//! Focused example isolating adjacent tagging (`tag = "..."`, `content = "..."`) across structs,
//! enums, tuple structs, and unit structs.
//!
//! Uses the canonical 5-field `Config` shape with `serde_json` so release binary size can be
//! compared directly against `examples/baseline_serde.rs` and `examples/internal_tagging.rs`.

use core::hint::black_box;

use backwards_compat::backwards_compat;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
struct ConfigV1 {
    name: String,
}

#[backwards_compat(
    tag = "version",
    content = "data",
    versions(1: ConfigV1, #[current] 2: Self)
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

#[derive(Debug, Deserialize)]
enum EventV1 {
    Started(String),
}

// Enums use adjacent tagging so Serde does not collide with the enum's own variant tagging.
#[backwards_compat(
    tag = "version",
    content = "payload",
    versions(1: EventV1, #[current] 2: Self)
)]
#[derive(Debug, PartialEq, Eq)]
enum Event {
    Started { service: String, port: u16 },
    Stopped,
}

impl From<EventV1> for Event {
    fn from(v1: EventV1) -> Self {
        match v1 {
            EventV1::Started(service) => Self::Started { service, port: 8080 },
        }
    }
}

#[derive(Debug, Deserialize)]
struct UserIdV1(u32);

#[backwards_compat(tag = "v", content = "id", versions(1: UserIdV1, #[current] 2: Self))]
#[derive(Debug, PartialEq, Eq)]
struct UserId(u64);

impl From<UserIdV1> for UserId {
    fn from(v1: UserIdV1) -> Self {
        Self(u64::from(v1.0))
    }
}

#[backwards_compat(tag = "v", content = "data", versions(1: Self))]
#[derive(Debug, PartialEq, Eq)]
struct HealthPing;

fn main() {
    // 1. Tag-first adjacent struct.
    let tag_first = black_box(
        r#"{"version":2,"data":{"name":"service-alpha","host":"127.0.0.1","port":8080,"enabled":true,"tags":["api","prod"]}}"#,
    );
    let current: Config = serde_json::from_str(tag_first).expect("tag-first adjacent JSON");
    assert_eq!(current.name, "service-alpha", "adjacent v2 name must match");

    // 2. Content-first (out-of-order) adjacent struct.
    let content_first = black_box(
        r#"{"data":{"name":"service-alpha","host":"127.0.0.1","port":8080,"enabled":true,"tags":["api","prod"]},"version":2}"#,
    );
    let buffered: Config = serde_json::from_str(content_first).expect("content-first adjacent JSON");
    assert_eq!(
        buffered, current,
        "content-first adjacent decode must match tag-first"
    );

    // 3. Prior version upgrade and round-trip serialize.
    let v1_json = black_box(r#"{"version":1,"data":{"name":"service-alpha"}}"#);
    let upgraded: Config = serde_json::from_str(v1_json).expect("adjacent v1 JSON");
    assert_eq!(upgraded.port, 8080, "adjacent v1 must upgrade with default port");

    let encoded = serde_json::to_string(black_box(&current)).expect("serialize adjacent JSON");
    assert!(
        encoded.contains(r#""version":2"#) && encoded.contains(r#""data":"#),
        "adjacent serialization must include both tag and content keys"
    );

    // 4. Enum, tuple struct, and unit struct.
    let ev: Event = serde_json::from_str(black_box(r#"{"version":1,"payload":{"Started":"api"}}"#))
        .expect("adjacent enum v1 JSON");
    assert_eq!(
        ev,
        Event::Started {
            service: "api".to_owned(),
            port: 8080,
        },
        "adjacent enum v1 must upgrade to v2"
    );
    let _ev_json = black_box(serde_json::to_string(black_box(&ev)).expect("serialize enum"));

    let uid: UserId = serde_json::from_str(black_box(r#"{"v":1,"id":42}"#)).expect("tuple v1 JSON");
    assert_eq!(uid, UserId(42), "tuple struct v1 must widen u32 to u64");
    let _uid_json = black_box(serde_json::to_string(black_box(&uid)).expect("serialize tuple"));

    let ping: HealthPing =
        serde_json::from_str(black_box(r#"{"v":1,"data":null}"#)).expect("unit struct JSON");
    assert_eq!(ping, HealthPing, "unit struct must deserialize");
    let _ping_json = black_box(serde_json::to_string(black_box(&ping)).expect("serialize unit"));
}

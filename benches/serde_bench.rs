use core::hint::black_box;

use backwards_compat::{BackwardsCompatSerialize, backwards_compat};
use criterion::{Criterion, criterion_group, criterion_main};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize)]
struct ConfigV0 {
    legacy: String,
}

#[derive(Debug, Clone, Deserialize)]
struct ConfigV1 {
    name: String,
}

#[derive(Debug, Clone, Deserialize)]
struct ConfigV2 {
    name: String,
    host: String,
}

#[backwards_compat(
    tag = "version",
    versions(
        _: ConfigV0 => Self,
        1: ConfigV1,
        2: ConfigV2,
        3: Self,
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

impl From<ConfigV0> for Config {
    fn from(v0: ConfigV0) -> Self {
        Self {
            name: v0.legacy,
            host: "127.0.0.1".to_owned(),
            port: 8080,
            enabled: true,
            tags: Vec::new(),
        }
    }
}

impl From<ConfigV1> for ConfigV2 {
    fn from(v1: ConfigV1) -> Self {
        Self {
            name: v1.name,
            host: "127.0.0.1".to_owned(),
        }
    }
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

#[derive(Debug, Clone, Deserialize)]
struct AdjacentConfigV1 {
    name: String,
}

#[backwards_compat(
    tag = "version",
    content = "data",
    versions(1: AdjacentConfigV1, 2: Self)
)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct AdjacentConfig {
    name: String,
    host: String,
    port: u16,
    enabled: bool,
    tags: Vec<String>,
}

impl From<AdjacentConfigV1> for AdjacentConfig {
    fn from(v1: AdjacentConfigV1) -> Self {
        Self {
            name: v1.name,
            host: "127.0.0.1".to_owned(),
            port: 8080,
            enabled: true,
            tags: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ExternalConfigV1 {
    name: String,
}

#[backwards_compat(
    external,
    versions(
        #[serializable]
        1: ExternalConfigV1,
        2: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ExternalConfig {
    name: String,
    host: String,
    port: u16,
    enabled: bool,
    tags: Vec<String>,
}

impl From<ExternalConfigV1> for ExternalConfig {
    fn from(v1: ExternalConfigV1) -> Self {
        Self {
            name: v1.name,
            host: "127.0.0.1".to_owned(),
            port: 8080,
            enabled: true,
            tags: Vec::new(),
        }
    }
}

impl From<&ExternalConfig> for ExternalConfigV1 {
    fn from(cfg: &ExternalConfig) -> Self {
        Self {
            name: cfg.name.clone(),
        }
    }
}

const JSON_TAG_FIRST: &str = r#"{"version":3,"name":"service-alpha","host":"127.0.0.1","port":8080,"enabled":true,"tags":["api","prod","v3"]}"#;
const JSON_OUT_OF_ORDER: &str = r#"{"name":"service-alpha","host":"127.0.0.1","port":8080,"enabled":true,"tags":["api","prod","v3"],"version":3}"#;
const JSON_UNTAGGED: &str = r#"{"legacy":"service-alpha"}"#;
const JSON_V1_CHAIN: &str = r#"{"version":1,"name":"service-alpha"}"#;

const RON_TAG_FIRST: &str =
    r#"(version:3,name:"service-alpha",host:"127.0.0.1",port:8080,enabled:true,tags:["api","prod","v3"])"#;
const RON_OUT_OF_ORDER: &str =
    r#"(name:"service-alpha",host:"127.0.0.1",port:8080,enabled:true,tags:["api","prod","v3"],version:3)"#;
const RON_UNTAGGED: &str = r#"(legacy:"service-alpha")"#;
const RON_V1_CHAIN: &str = r#"(version:1,name:"service-alpha")"#;

const TOML_TAG_FIRST: &str = "\
version = 3
name = \"service-alpha\"
host = \"127.0.0.1\"
port = 8080
enabled = true
tags = [\"api\", \"prod\", \"v3\"]
";
const TOML_OUT_OF_ORDER: &str = "\
name = \"service-alpha\"
host = \"127.0.0.1\"
port = 8080
enabled = true
tags = [\"api\", \"prod\", \"v3\"]
version = 3
";
const TOML_UNTAGGED: &str = "legacy = \"service-alpha\"\n";
const TOML_V1_CHAIN: &str = "version = 1\nname = \"service-alpha\"\n";

fn sample_config() -> Config {
    Config {
        name: "service-alpha".to_owned(),
        host: "127.0.0.1".to_owned(),
        port: 8080,
        enabled: true,
        tags: vec!["api".to_owned(), "prod".to_owned(), "v3".to_owned()],
    }
}

fn sample_adjacent_config() -> AdjacentConfig {
    AdjacentConfig {
        name: "service-alpha".to_owned(),
        host: "127.0.0.1".to_owned(),
        port: 8080,
        enabled: true,
        tags: vec!["api".to_owned(), "prod".to_owned(), "v3".to_owned()],
    }
}

fn sample_external_config() -> ExternalConfig {
    ExternalConfig {
        name: "service-alpha".to_owned(),
        host: "127.0.0.1".to_owned(),
        port: 8080,
        enabled: true,
        tags: vec!["api".to_owned(), "prod".to_owned(), "v3".to_owned()],
    }
}

fn bench_deserialize_json(c: &mut Criterion) {
    let mut group = c.benchmark_group("deserialize/json");

    group.bench_function("tag_first_streaming", |b| {
        b.iter(|| serde_json::from_str::<Config>(black_box(JSON_TAG_FIRST)).expect("valid tag-first JSON"));
    });

    group.bench_function("out_of_order_buffering", |b| {
        b.iter(|| {
            serde_json::from_str::<Config>(black_box(JSON_OUT_OF_ORDER)).expect("valid out-of-order JSON")
        });
    });

    group.bench_function("untagged_fallback", |b| {
        b.iter(|| serde_json::from_str::<Config>(black_box(JSON_UNTAGGED)).expect("valid untagged JSON"));
    });

    group.bench_function("migrate_v1_to_v3", |b| {
        b.iter(|| serde_json::from_str::<Config>(black_box(JSON_V1_CHAIN)).expect("valid v1 JSON"));
    });

    group.finish();
}

fn bench_serialize_json(c: &mut Criterion) {
    let config = sample_config();
    let adjacent = sample_adjacent_config();

    let mut group = c.benchmark_group("serialize/json");
    group.bench_function("internally_tagged", |b| {
        b.iter(|| serde_json::to_string(black_box(&config)).expect("serialize JSON"));
    });
    group.bench_function("adjacently_tagged", |b| {
        b.iter(|| serde_json::to_string(black_box(&adjacent)).expect("serialize adjacent JSON"));
    });
    group.finish();
}

fn bench_formats(c: &mut Criterion) {
    let config = sample_config();
    let adjacent = sample_adjacent_config();
    let external = sample_external_config();
    let postcard_v1 = postcard::to_allocvec(&external.as_version(1)).expect("serialize postcard v1");

    let mut group = c.benchmark_group("formats");

    group.bench_function("ron", |b| {
        b.iter(|| {
            let a = ron::from_str::<Config>(black_box(RON_TAG_FIRST)).expect("valid tag-first RON");
            let c_ooo = ron::from_str::<Config>(black_box(RON_OUT_OF_ORDER)).expect("valid out-of-order RON");
            let u = ron::from_str::<Config>(black_box(RON_UNTAGGED)).expect("valid untagged RON");
            let m = ron::from_str::<Config>(black_box(RON_V1_CHAIN)).expect("valid v1 RON");
            let s_int = ron::to_string(black_box(&config)).expect("serialize RON");
            let s_adj = ron::to_string(black_box(&adjacent)).expect("serialize adjacent RON");
            black_box((a, c_ooo, u, m, s_int, s_adj))
        });
    });

    group.bench_function("toml", |b| {
        b.iter(|| {
            let a = toml::from_str::<Config>(black_box(TOML_TAG_FIRST)).expect("valid tag-first TOML");
            let c_ooo =
                toml::from_str::<Config>(black_box(TOML_OUT_OF_ORDER)).expect("valid out-of-order TOML");
            let u = toml::from_str::<Config>(black_box(TOML_UNTAGGED)).expect("valid untagged TOML");
            let m = toml::from_str::<Config>(black_box(TOML_V1_CHAIN)).expect("valid v1 TOML");
            let s_int = toml::to_string(black_box(&config)).expect("serialize TOML");
            let s_adj = toml::to_string(black_box(&adjacent)).expect("serialize adjacent TOML");
            black_box((a, c_ooo, u, m, s_int, s_adj))
        });
    });

    group.bench_function("postcard", |b| {
        b.iter(|| {
            let bytes = postcard::to_allocvec(black_box(&external)).expect("serialize postcard v2");
            let cur =
                postcard::from_bytes::<ExternalConfig>(black_box(&bytes)).expect("deserialize postcard v2");
            let upgraded = postcard::from_bytes::<ExternalConfig>(black_box(&postcard_v1))
                .expect("deserialize postcard v1");
            black_box((cur, upgraded))
        });
    });

    group.finish();
}

criterion_group!(
    benches,
    bench_deserialize_json,
    bench_serialize_json,
    bench_formats
);
criterion_main!(benches);

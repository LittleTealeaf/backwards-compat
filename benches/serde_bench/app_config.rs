//! Benchmarks for the `app_config` workload, importing models directly from `examples/app_config.rs`.

#[allow(dead_code, reason = "example main() is unused when imported by benchmark")]
#[path = "../../examples/app_config.rs"]
mod model;

use core::hint::black_box;

use backwards_compat::Migrated;
use gungraun::{library_benchmark, library_benchmark_group};
use model::{AppConfig, sample_config};

const V4_TAG_LAST: &str = r#"{"workspace_dir":"/home/dev/project","editor":{"theme":"catppuccin","tab_size":2,"soft_wrap":false,"format_on_save":true},"telemetry":false,"plugins":["lsp","git","fmt"],"channel":"stable","schema_version":4}"#;
const V4_PARTIAL_DEFAULTS: &str = r#"{"schema_version":4,"work_dir":"/home/dev/project"}"#;
const V1_JSON: &str = r#"{"schema_version":1,"workspace_dir":"/home/dev/project","theme":"gruvbox","tab_size":4,"telemetry":true}"#;
const UNTAGGED_MINIMAL: &str = r#"{"workspace_dir":"/home/dev/project"}"#;

fn setup_config() -> AppConfig {
    sample_config()
}

fn setup_v4_tag_first() -> String {
    serde_json::to_string(&sample_config()).expect("serialize v4 JSON")
}

fn setup_v4_toml() -> String {
    toml::to_string(&sample_config()).expect("serialize v4 TOML")
}

#[library_benchmark]
#[bench::run(setup = setup_config)]
fn json_serialize_v4(cfg: AppConfig) -> String {
    black_box(serde_json::to_string(black_box(&cfg)).expect("serialize v4 JSON"))
}

#[library_benchmark]
#[bench::run(setup = setup_v4_tag_first)]
fn json_deserialize_v4_tag_first(v4_tag_first: String) -> AppConfig {
    black_box(serde_json::from_str::<AppConfig>(black_box(&v4_tag_first)).expect("decode v4"))
}

#[library_benchmark]
fn json_deserialize_v4_tag_last() -> AppConfig {
    black_box(serde_json::from_str::<AppConfig>(black_box(V4_TAG_LAST)).expect("decode v4"))
}

#[library_benchmark]
fn json_deserialize_v4_partial_defaults() -> AppConfig {
    black_box(
        serde_json::from_str::<AppConfig>(black_box(V4_PARTIAL_DEFAULTS))
            .expect("decode partial v4 with defaults and alias"),
    )
}

#[library_benchmark]
fn json_deserialize_v1_cold_chain() -> AppConfig {
    black_box(serde_json::from_str::<AppConfig>(black_box(V1_JSON)).expect("decode v1"))
}

#[library_benchmark]
fn json_deserialize_untagged_second_probe() -> Migrated<AppConfig> {
    black_box(
        serde_json::from_str::<Migrated<AppConfig>>(black_box(UNTAGGED_MINIMAL)).expect("decode untagged"),
    )
}

#[library_benchmark]
#[bench::run(setup = setup_v4_toml)]
fn toml_roundtrip_v4(v4_toml: String) -> String {
    let decoded: AppConfig = toml::from_str(black_box(&v4_toml)).expect("decode TOML");
    black_box(toml::to_string(black_box(&decoded)).expect("encode TOML"))
}

library_benchmark_group!(
    name = group,
    benchmarks = [
        json_serialize_v4,
        json_deserialize_v4_tag_first,
        json_deserialize_v4_tag_last,
        json_deserialize_v4_partial_defaults,
        json_deserialize_v1_cold_chain,
        json_deserialize_untagged_second_probe,
        toml_roundtrip_v4,
    ]
);

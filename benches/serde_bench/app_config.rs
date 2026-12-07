//! Benchmarks for the `app_config` workload, importing models directly from `examples/app_config.rs`.

#[allow(dead_code, reason = "example main() is unused when imported by benchmark")]
#[path = "../../examples/app_config.rs"]
mod model;

use core::hint::black_box;

use backwards_compat::Migrated;
use criterion::Criterion;
use model::{AppConfig, sample_config};

pub fn bench(c: &mut Criterion) {
    let mut group = c.benchmark_group("app_config");
    let cfg = sample_config();

    let v4_tag_first = serde_json::to_string(&cfg).expect("serialize v4 JSON");
    let v4_tag_last = r#"{"workspace_dir":"/home/dev/project","editor":{"theme":"catppuccin","tab_size":2,"soft_wrap":false,"format_on_save":true},"telemetry":false,"plugins":["lsp","git","fmt"],"channel":"stable","schema_version":4}"#;
    let v4_partial_defaults = r#"{"schema_version":4,"work_dir":"/home/dev/project"}"#;
    let v1_json = r#"{"schema_version":1,"workspace_dir":"/home/dev/project","theme":"gruvbox","tab_size":4,"telemetry":true}"#;
    let untagged_minimal = r#"{"workspace_dir":"/home/dev/project"}"#;
    let v4_toml = toml::to_string(&cfg).expect("serialize v4 TOML");

    group.bench_function("json_serialize_v4", |b| {
        b.iter(|| serde_json::to_string(black_box(&cfg)).expect("serialize v4 JSON"));
    });
    group.bench_function("json_deserialize_v4_tag_first", |b| {
        b.iter(|| serde_json::from_str::<AppConfig>(black_box(&v4_tag_first)).expect("decode v4"));
    });
    group.bench_function("json_deserialize_v4_tag_last", |b| {
        b.iter(|| serde_json::from_str::<AppConfig>(black_box(v4_tag_last)).expect("decode v4"));
    });
    group.bench_function("json_deserialize_v4_partial_defaults", |b| {
        b.iter(|| {
            serde_json::from_str::<AppConfig>(black_box(v4_partial_defaults))
                .expect("decode partial v4 with defaults and alias")
        });
    });
    group.bench_function("json_deserialize_v1_cold_chain", |b| {
        b.iter(|| serde_json::from_str::<AppConfig>(black_box(v1_json)).expect("decode v1"));
    });
    group.bench_function("json_deserialize_untagged_second_probe", |b| {
        b.iter(|| {
            serde_json::from_str::<Migrated<AppConfig>>(black_box(untagged_minimal)).expect("decode untagged")
        });
    });
    group.bench_function("toml_roundtrip_v4", |b| {
        b.iter(|| {
            let decoded: AppConfig = toml::from_str(black_box(&v4_toml)).expect("decode TOML");
            toml::to_string(black_box(&decoded)).expect("encode TOML")
        });
    });

    group.finish();
}

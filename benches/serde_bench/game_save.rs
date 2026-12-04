//! Benchmarks for the `game_save` workload, importing models directly from `examples/game_save.rs`.

#[allow(dead_code, reason = "example main() is unused when imported by benchmark")]
#[path = "../../examples/game_save.rs"]
mod model;

use core::hint::black_box;

use backwards_compat::{BackwardsCompatSerialize, Migrated};
use criterion::Criterion;
use model::{SaveFile, sample_save};

pub fn bench(c: &mut Criterion) {
    let mut group = c.benchmark_group("game_save");
    let save = sample_save();

    let v4_json = serde_json::to_string(&save).expect("serialize v4 JSON");
    let v4_ron = ron::to_string(&save).expect("serialize v4 RON");
    let classic_json = r#"{"save_format":"classic","hero_name":"Bram","level":12,"hp":240,"gold":500}"#;
    let alpha_json = r#"{"hero":"Aria","hp":85}"#;

    group.bench_function("json_serialize_v4", |b| {
        b.iter(|| serde_json::to_string(black_box(&save)).expect("serialize JSON"));
    });
    group.bench_function("json_deserialize_v4", |b| {
        b.iter(|| serde_json::from_str::<SaveFile>(black_box(&v4_json)).expect("decode v4"));
    });
    group.bench_function("json_deserialize_classic_cold_dag", |b| {
        b.iter(|| {
            serde_json::from_str::<Migrated<SaveFile>>(black_box(classic_json)).expect("decode classic")
        });
    });
    group.bench_function("json_deserialize_alpha_untagged", |b| {
        b.iter(|| serde_json::from_str::<Migrated<SaveFile>>(black_box(alpha_json)).expect("decode alpha"));
    });
    group.bench_function("json_serialize_crossplay_v3", |b| {
        b.iter(|| serde_json::to_string(black_box(&save.as_version("3.0"))).expect("serialize v3"));
    });
    group.bench_function("ron_deserialize_v4", |b| {
        b.iter(|| ron::from_str::<SaveFile>(black_box(&v4_ron)).expect("decode RON"));
    });

    group.finish();
}

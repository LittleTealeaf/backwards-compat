//! Benchmarks for the `game_save` workload, importing models directly from `examples/game_save.rs`.

#[allow(dead_code, reason = "example main() is unused when imported by benchmark")]
#[path = "../../examples/game_save.rs"]
mod model;

use core::hint::black_box;

use backwards_compat::{BackwardsCompatSerialize, Migrated};
use gungraun::{library_benchmark, library_benchmark_group};
use model::{SaveFile, sample_save};

const CLASSIC_JSON: &str = r#"{"save_format":"classic","hero_name":"Bram","level":12,"hp":240,"gold":500}"#;
const ALPHA_JSON: &str = r#"{"hero":"Aria","hp":85}"#;

fn setup_save() -> SaveFile {
    sample_save()
}

fn setup_v4_json() -> String {
    serde_json::to_string(&sample_save()).expect("serialize v4 JSON")
}

fn setup_v4_ron() -> String {
    ron::to_string(&sample_save()).expect("serialize v4 RON")
}

#[library_benchmark]
#[bench::run(setup = setup_save)]
fn json_serialize_v4(save: SaveFile) -> String {
    black_box(serde_json::to_string(black_box(&save)).expect("serialize JSON"))
}

#[library_benchmark]
#[bench::run(setup = setup_v4_json)]
fn json_deserialize_v4(v4_json: String) -> SaveFile {
    black_box(serde_json::from_str::<SaveFile>(black_box(&v4_json)).expect("decode v4"))
}

#[library_benchmark]
fn json_deserialize_classic_cold_dag() -> Migrated<SaveFile> {
    black_box(serde_json::from_str::<Migrated<SaveFile>>(black_box(CLASSIC_JSON)).expect("decode classic"))
}

#[library_benchmark]
fn json_deserialize_alpha_untagged() -> Migrated<SaveFile> {
    black_box(serde_json::from_str::<Migrated<SaveFile>>(black_box(ALPHA_JSON)).expect("decode alpha"))
}

#[library_benchmark]
#[bench::run(setup = setup_save)]
fn json_serialize_crossplay_v3(save: SaveFile) -> String {
    black_box(serde_json::to_string(black_box(&save.as_version("3.0"))).expect("serialize v3"))
}

#[library_benchmark]
#[bench::run(setup = setup_v4_ron)]
fn ron_deserialize_v4(v4_ron: String) -> SaveFile {
    black_box(ron::from_str::<SaveFile>(black_box(&v4_ron)).expect("decode RON"))
}

library_benchmark_group!(
    name = group,
    benchmarks = [
        json_serialize_v4,
        json_deserialize_v4,
        json_deserialize_classic_cold_dag,
        json_deserialize_alpha_untagged,
        json_serialize_crossplay_v3,
        ron_deserialize_v4,
    ]
);

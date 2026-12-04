//! Multi-format (`ron`, `toml`) benchmarks (`formats`).

use core::hint::black_box;

use criterion::Criterion;

use crate::adjacent;
use crate::internal::{self, Config};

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

pub fn bench(c: &mut Criterion) {
    let config = internal::sample();
    let adjacent = adjacent::sample();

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

    group.finish();
}

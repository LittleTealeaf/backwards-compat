//! Benchmarks for the `rolling_api` workload, importing models directly from
//! `examples/rolling_api.rs`.

#[allow(dead_code, reason = "example main() is unused when imported by benchmark")]
#[path = "../../examples/rolling_api.rs"]
mod model;

use core::hint::black_box;

use backwards_compat::BackwardsCompatSerialize;
use criterion::Criterion;
use model::{UserProfile, sample_profile, sample_session};

pub fn bench(c: &mut Criterion) {
    let mut group = c.benchmark_group("rolling_api");

    let session = sample_session();
    let profile = sample_profile();
    let profile_v2_json = serde_json::to_string(&profile).expect("serialize profile");

    group.bench_function("session_serialize_default_v3_rolling", |b| {
        b.iter(|| serde_json::to_string(black_box(&session)).expect("serialize v3"));
    });
    group.bench_function("session_serialize_as_version_4", |b| {
        b.iter(|| serde_json::to_string(black_box(&session.as_version(4))).expect("serialize v4"));
    });
    group.bench_function("session_serialize_as_version_2_try_with", |b| {
        b.iter(|| serde_json::to_string(black_box(&session.as_version(2))).expect("serialize v2"));
    });
    group.bench_function("proxy_serialize_borrowed_v2", |b| {
        b.iter(|| serde_json::to_string(black_box(&profile)).expect("serialize proxy"));
    });
    group.bench_function("proxy_deserialize_v2", |b| {
        b.iter(|| {
            serde_json::from_str::<UserProfile>(black_box(&profile_v2_json)).expect("deserialize proxy")
        });
    });

    group.finish();
}

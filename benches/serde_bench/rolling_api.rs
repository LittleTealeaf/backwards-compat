//! Benchmarks for the `rolling_api` workload, importing models directly from
//! `examples/rolling_api.rs`.

#[allow(dead_code, reason = "example main() is unused when imported by benchmark")]
#[path = "../../examples/rolling_api.rs"]
mod model;

use core::hint::black_box;

use backwards_compat::BackwardsCompatSerialize;
use gungraun::{library_benchmark, library_benchmark_group};
use model::{SessionState, UserProfile, sample_profile, sample_session};

fn setup_session() -> SessionState {
    sample_session()
}

fn setup_profile() -> UserProfile {
    sample_profile()
}

fn setup_profile_v2_json() -> String {
    serde_json::to_string(&sample_profile()).expect("serialize profile")
}

#[library_benchmark]
#[bench::run(setup = setup_session)]
fn session_serialize_default_v3_rolling(session: SessionState) -> String {
    black_box(serde_json::to_string(black_box(&session)).expect("serialize v3"))
}

#[library_benchmark]
#[bench::run(setup = setup_session)]
fn session_serialize_as_version_4(session: SessionState) -> String {
    black_box(serde_json::to_string(black_box(&session.as_version(4))).expect("serialize v4"))
}

#[library_benchmark]
#[bench::run(setup = setup_session)]
fn session_serialize_as_version_2_try_with(session: SessionState) -> String {
    black_box(serde_json::to_string(black_box(&session.as_version(2))).expect("serialize v2"))
}

#[library_benchmark]
#[bench::run(setup = setup_profile)]
fn proxy_serialize_borrowed_v2(profile: UserProfile) -> String {
    black_box(serde_json::to_string(black_box(&profile)).expect("serialize proxy"))
}

#[library_benchmark]
#[bench::run(setup = setup_profile_v2_json)]
fn proxy_deserialize_v2(profile_v2_json: String) -> UserProfile {
    black_box(serde_json::from_str::<UserProfile>(black_box(&profile_v2_json)).expect("deserialize proxy"))
}

library_benchmark_group!(
    name = group,
    benchmarks = [
        session_serialize_default_v3_rolling,
        session_serialize_as_version_4,
        session_serialize_as_version_2_try_with,
        proxy_serialize_borrowed_v2,
        proxy_deserialize_v2,
    ]
);

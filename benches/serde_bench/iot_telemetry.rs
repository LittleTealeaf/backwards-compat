//! Benchmarks for the `iot_telemetry` workload, importing models directly from
//! `examples/iot_telemetry.rs`.

#[allow(dead_code, reason = "example main() is unused when imported by benchmark")]
#[path = "../../examples/iot_telemetry.rs"]
mod model;

use core::hint::black_box;

use backwards_compat::{BackwardsCompatSerialize, Migrated};
use criterion::Criterion;
use model::{FirmwareV1, LegacyWireFrame, TelemetryFrame, sample_frame};

pub fn bench(c: &mut Criterion) {
    let mut group = c.benchmark_group("iot_telemetry");

    let frame = sample_frame();
    let postcard_v4 = postcard::to_allocvec(&frame).expect("encode postcard v4");
    let postcard_v1 = postcard::to_allocvec(&LegacyWireFrame::V1(FirmwareV1 {
        device_id: 1001,
        temp_c: 23,
    }))
    .expect("encode postcard v1");
    let bitcode_v4 = bitcode::serialize(&frame).expect("encode bitcode v4");

    group.bench_function("postcard_serialize_v4", |b| {
        b.iter(|| postcard::to_allocvec(black_box(&frame)).expect("encode postcard"));
    });
    group.bench_function("postcard_deserialize_v4", |b| {
        b.iter(|| postcard::from_bytes::<TelemetryFrame>(black_box(&postcard_v4)).expect("decode"));
    });
    group.bench_function("postcard_deserialize_v1_cold_migrated", |b| {
        b.iter(|| {
            postcard::from_bytes::<Migrated<TelemetryFrame>>(black_box(&postcard_v1)).expect("decode v1")
        });
    });
    group.bench_function("postcard_serialize_as_version_3", |b| {
        b.iter(|| postcard::to_allocvec(black_box(&frame.as_version(3))).expect("encode v3 downgrade"));
    });
    group.bench_function("bitcode_deserialize_v4", |b| {
        b.iter(|| bitcode::deserialize::<TelemetryFrame>(black_box(&bitcode_v4)).expect("decode"));
    });

    group.finish();
}

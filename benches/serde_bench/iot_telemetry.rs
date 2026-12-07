//! Benchmarks for the `iot_telemetry` workload, importing models directly from
//! `examples/iot_telemetry.rs`.

#[allow(dead_code, reason = "example main() is unused when imported by benchmark")]
#[path = "../../examples/iot_telemetry.rs"]
mod model;

use core::hint::black_box;

use backwards_compat::{BackwardsCompatSerialize, Migrated};
use gungraun::{library_benchmark, library_benchmark_group};
use model::{FirmwareV1, LegacyWireFrame, TelemetryFrame, sample_frame};

fn setup_frame() -> TelemetryFrame {
    sample_frame()
}

fn setup_postcard_v4() -> Vec<u8> {
    postcard::to_allocvec(&sample_frame()).expect("encode postcard v4")
}

fn setup_postcard_v1() -> Vec<u8> {
    postcard::to_allocvec(&LegacyWireFrame::V1(FirmwareV1 {
        device_id: 1001,
        temp_c: 23,
    }))
    .expect("encode postcard v1")
}

fn setup_bitcode_v4() -> Vec<u8> {
    bitcode::serialize(&sample_frame()).expect("encode bitcode v4")
}

#[library_benchmark]
#[bench::run(setup = setup_frame)]
fn postcard_serialize_v4(frame: TelemetryFrame) -> Vec<u8> {
    black_box(postcard::to_allocvec(black_box(&frame)).expect("encode postcard"))
}

#[library_benchmark]
#[bench::run(setup = setup_postcard_v4)]
fn postcard_deserialize_v4(postcard_v4: Vec<u8>) -> TelemetryFrame {
    black_box(postcard::from_bytes::<TelemetryFrame>(black_box(&postcard_v4)).expect("decode"))
}

#[library_benchmark]
#[bench::run(setup = setup_postcard_v1)]
fn postcard_deserialize_v1_cold_migrated(postcard_v1: Vec<u8>) -> Migrated<TelemetryFrame> {
    black_box(postcard::from_bytes::<Migrated<TelemetryFrame>>(black_box(&postcard_v1)).expect("decode v1"))
}

#[library_benchmark]
#[bench::run(setup = setup_frame)]
fn postcard_serialize_as_version_3(frame: TelemetryFrame) -> Vec<u8> {
    black_box(postcard::to_allocvec(black_box(&frame.as_version(3))).expect("encode v3 downgrade"))
}

#[library_benchmark]
#[bench::run(setup = setup_bitcode_v4)]
fn bitcode_deserialize_v4(bitcode_v4: Vec<u8>) -> TelemetryFrame {
    black_box(bitcode::deserialize::<TelemetryFrame>(black_box(&bitcode_v4)).expect("decode"))
}

library_benchmark_group!(
    name = group,
    benchmarks = [
        postcard_serialize_v4,
        postcard_deserialize_v4,
        postcard_deserialize_v1_cold_migrated,
        postcard_serialize_as_version_3,
        bitcode_deserialize_v4,
    ]
);

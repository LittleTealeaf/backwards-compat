//! Benchmarks for the `webhook_events` workload, importing models directly from
//! `examples/webhook_events.rs`.

#[allow(dead_code, reason = "example main() is unused when imported by benchmark")]
#[path = "../../examples/webhook_events.rs"]
mod model;

use core::hint::black_box;

use gungraun::{library_benchmark, library_benchmark_group};
use model::{DomainEvent, EventEnvelope, sample_envelope};

const NESTED_V1_JSON: &str = r#"{"envelope_version":1,"envelope":{"tenant":"acme-corp","body":{"event_version":1,"payload":{"UserSignedUp":"usr_123"}}}}"#;
const VARIANT_FIELD_V1_JSON: &str = r#"{"event_version":3,"payload":{"ResourceUpdated":{"resource_id":"doc_77","actor":{"v":1,"data":{"email":"alice@example.com"}}}}}"#;

fn setup_envelope() -> EventEnvelope<DomainEvent> {
    sample_envelope()
}

fn setup_current_json() -> String {
    serde_json::to_string(&sample_envelope()).expect("serialize envelope JSON")
}

fn setup_cbor_bytes() -> Vec<u8> {
    let mut cbor_buf = Vec::new();
    ciborium::into_writer(&sample_envelope(), &mut cbor_buf).expect("serialize envelope CBOR");
    cbor_buf
}

#[library_benchmark]
#[bench::run(setup = setup_envelope)]
fn json_serialize_envelope_v2(envelope: EventEnvelope<DomainEvent>) -> String {
    black_box(serde_json::to_string(black_box(&envelope)).expect("serialize JSON"))
}

#[library_benchmark]
#[bench::run(setup = setup_current_json)]
fn json_deserialize_envelope_v2(current_json: String) -> EventEnvelope<DomainEvent> {
    black_box(
        serde_json::from_str::<EventEnvelope<DomainEvent>>(black_box(&current_json)).expect("decode JSON"),
    )
}

#[library_benchmark]
fn json_deserialize_nested_v1_migration() -> EventEnvelope<DomainEvent> {
    black_box(
        serde_json::from_str::<EventEnvelope<DomainEvent>>(black_box(NESTED_V1_JSON))
            .expect("decode v1 envelope"),
    )
}

#[library_benchmark]
fn json_deserialize_enum_variant_field_v1() -> DomainEvent {
    black_box(
        serde_json::from_str::<DomainEvent>(black_box(VARIANT_FIELD_V1_JSON))
            .expect("decode variant field v1"),
    )
}

#[library_benchmark]
#[bench::run(setup = setup_cbor_bytes)]
fn cbor_deserialize_envelope_v2(cbor_buf: Vec<u8>) -> EventEnvelope<DomainEvent> {
    black_box(
        ciborium::from_reader::<EventEnvelope<DomainEvent>, _>(black_box(cbor_buf.as_slice()))
            .expect("decode CBOR"),
    )
}

library_benchmark_group!(
    name = group,
    benchmarks = [
        json_serialize_envelope_v2,
        json_deserialize_envelope_v2,
        json_deserialize_nested_v1_migration,
        json_deserialize_enum_variant_field_v1,
        cbor_deserialize_envelope_v2,
    ]
);

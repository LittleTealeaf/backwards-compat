//! Benchmarks for the `webhook_events` workload, importing models directly from
//! `examples/webhook_events.rs`.

#[allow(dead_code, reason = "example main() is unused when imported by benchmark")]
#[path = "../../examples/webhook_events.rs"]
mod model;

use core::hint::black_box;

use criterion::Criterion;
use model::{DomainEvent, EventEnvelope, sample_envelope};

pub fn bench(c: &mut Criterion) {
    let mut group = c.benchmark_group("webhook_events");
    let envelope = sample_envelope();

    let current_json = serde_json::to_string(&envelope).expect("serialize envelope JSON");
    let nested_v1_json = r#"{"envelope_version":1,"envelope":{"tenant":"acme-corp","body":{"event_version":1,"payload":{"UserSignedUp":"usr_123"}}}}"#;
    let variant_field_v1_json = r#"{"event_version":3,"payload":{"ResourceUpdated":{"resource_id":"doc_77","actor":{"v":1,"data":{"email":"alice@example.com"}}}}}"#;

    let mut cbor_buf = Vec::new();
    ciborium::into_writer(&envelope, &mut cbor_buf).expect("serialize envelope CBOR");

    group.bench_function("json_serialize_envelope_v2", |b| {
        b.iter(|| serde_json::to_string(black_box(&envelope)).expect("serialize JSON"));
    });
    group.bench_function("json_deserialize_envelope_v2", |b| {
        b.iter(|| {
            serde_json::from_str::<EventEnvelope<DomainEvent>>(black_box(&current_json)).expect("decode JSON")
        });
    });
    group.bench_function("json_deserialize_nested_v1_migration", |b| {
        b.iter(|| {
            serde_json::from_str::<EventEnvelope<DomainEvent>>(black_box(nested_v1_json))
                .expect("decode v1 envelope")
        });
    });
    group.bench_function("json_deserialize_enum_variant_field_v1", |b| {
        b.iter(|| {
            serde_json::from_str::<DomainEvent>(black_box(variant_field_v1_json))
                .expect("decode variant field v1")
        });
    });
    group.bench_function("cbor_deserialize_envelope_v2", |b| {
        b.iter(|| {
            ciborium::from_reader::<EventEnvelope<DomainEvent>, _>(black_box(cbor_buf.as_slice()))
                .expect("decode CBOR")
        });
    });

    group.finish();
}

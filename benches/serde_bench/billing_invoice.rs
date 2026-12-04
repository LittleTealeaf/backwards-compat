//! Benchmarks for the `billing_invoice` workload, importing models directly from
//! `examples/billing_invoice.rs`.

#[allow(dead_code, reason = "example main() is unused when imported by benchmark")]
#[path = "../../examples/billing_invoice.rs"]
mod model;

use core::hint::black_box;

use criterion::Criterion;
use model::{Invoice, sample_invoice};

pub fn bench(c: &mut Criterion) {
    let mut group = c.benchmark_group("billing_invoice");
    let inv = sample_invoice();

    let current_json = serde_json::to_string(&inv).expect("serialize invoice JSON");
    let us_alias_json = r#"{"schema":"v2-us","id":"INV-2","cents":14995,"state_tax_percent":8}"#;
    let eu_direct_json =
        r#"{"schema":"v2-eu","id":"INV-3","eur_cents":14995,"vat_country":"DE","reverse_charge":true}"#;
    let same_type_v1_tax = r#"{"schema":"2024-v1","id":"INV-4","amount_minor":14995,"currency":"gbp","tax":{"v":1,"data":{"rate_percent":20}},"normalized":false}"#;
    let msgpack_bytes = rmp_serde::to_vec_named(&inv).expect("serialize MessagePack");

    group.bench_function("json_serialize_current", |b| {
        b.iter(|| serde_json::to_string(black_box(&inv)).expect("serialize JSON"));
    });
    group.bench_function("json_deserialize_current", |b| {
        b.iter(|| serde_json::from_str::<Invoice>(black_box(&current_json)).expect("decode JSON"));
    });
    group.bench_function("json_deserialize_dag_us_try_from", |b| {
        b.iter(|| serde_json::from_str::<Invoice>(black_box(us_alias_json)).expect("decode US"));
    });
    group.bench_function("json_deserialize_dag_eu_try_with", |b| {
        b.iter(|| serde_json::from_str::<Invoice>(black_box(eu_direct_json)).expect("decode EU"));
    });
    group.bench_function("json_deserialize_same_type_with_field_v1", |b| {
        b.iter(|| serde_json::from_str::<Invoice>(black_box(same_type_v1_tax)).expect("decode 2024-v1"));
    });
    group.bench_function("msgpack_deserialize_current", |b| {
        b.iter(|| rmp_serde::from_slice::<Invoice>(black_box(&msgpack_bytes)).expect("decode MessagePack"));
    });

    group.finish();
}

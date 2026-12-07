//! Benchmarks for the `billing_invoice` workload, importing models directly from
//! `examples/billing_invoice.rs`.

#[allow(dead_code, reason = "example main() is unused when imported by benchmark")]
#[path = "../../examples/billing_invoice.rs"]
mod model;

use core::hint::black_box;

use gungraun::{library_benchmark, library_benchmark_group};
use model::{Invoice, sample_invoice};

const US_ALIAS_JSON: &str = r#"{"schema":"v2-us","id":"INV-2","cents":14995,"state_tax_percent":8}"#;
const EU_DIRECT_JSON: &str =
    r#"{"schema":"v2-eu","id":"INV-3","eur_cents":14995,"vat_country":"DE","reverse_charge":true}"#;
const SAME_TYPE_V1_TAX: &str = r#"{"schema":"2024-v1","id":"INV-4","amount_minor":14995,"currency":"gbp","tax":{"v":1,"data":{"rate_percent":20}},"normalized":false}"#;

fn setup_invoice() -> Invoice {
    sample_invoice()
}

fn setup_current_json() -> String {
    serde_json::to_string(&sample_invoice()).expect("serialize invoice JSON")
}

fn setup_msgpack_bytes() -> Vec<u8> {
    rmp_serde::to_vec_named(&sample_invoice()).expect("serialize MessagePack")
}

#[library_benchmark]
#[bench::run(setup = setup_invoice)]
fn json_serialize_current(inv: Invoice) -> String {
    black_box(serde_json::to_string(black_box(&inv)).expect("serialize JSON"))
}

#[library_benchmark]
#[bench::run(setup = setup_current_json)]
fn json_deserialize_current(current_json: String) -> Invoice {
    black_box(serde_json::from_str::<Invoice>(black_box(&current_json)).expect("decode JSON"))
}

#[library_benchmark]
fn json_deserialize_dag_us_try_from() -> Invoice {
    black_box(serde_json::from_str::<Invoice>(black_box(US_ALIAS_JSON)).expect("decode US"))
}

#[library_benchmark]
fn json_deserialize_dag_eu_try_with() -> Invoice {
    black_box(serde_json::from_str::<Invoice>(black_box(EU_DIRECT_JSON)).expect("decode EU"))
}

#[library_benchmark]
fn json_deserialize_same_type_with_field_v1() -> Invoice {
    black_box(serde_json::from_str::<Invoice>(black_box(SAME_TYPE_V1_TAX)).expect("decode 2024-v1"))
}

#[library_benchmark]
#[bench::run(setup = setup_msgpack_bytes)]
fn msgpack_deserialize_current(msgpack_bytes: Vec<u8>) -> Invoice {
    black_box(rmp_serde::from_slice::<Invoice>(black_box(&msgpack_bytes)).expect("decode MessagePack"))
}

library_benchmark_group!(
    name = group,
    benchmarks = [
        json_serialize_current,
        json_deserialize_current,
        json_deserialize_dag_us_try_from,
        json_deserialize_dag_eu_try_with,
        json_deserialize_same_type_with_field_v1,
        msgpack_deserialize_current,
    ]
);

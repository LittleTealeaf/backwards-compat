//! Criterion benchmark suite mirroring the six realistic domain examples.
//!
//! Rather than isolating synthetic single-feature micro-benchmarks, each module benchmarks a
//! cohesive multi-version domain workload covering its realistic hot paths, historical
//! migrations, downgrade paths, and wire formats:
//! - `app_config`: linear chain + multi-untagged legacy fallback (JSON, TOML)
//! - `billing_invoice`: branching/merging DAG + fallible/custom converters + field versioning (JSON, `MessagePack`)
//! - `webhook_events`: adjacent-tagged enums + generics + enum-variant field versioning (JSON, CBOR)
//! - `rolling_api`: rolling-deploy `#[serialize]`, runtime `as_version`, `via = Proxy` (JSON)
//! - `iot_telemetry`: external-tagged binary telemetry (Postcard, Bitcode)
//! - `game_save`: deep nested multi-version save file + cross-play export (JSON, RON)

mod app_config;
mod billing_invoice;
mod game_save;
mod iot_telemetry;
mod rolling_api;
mod webhook_events;

use criterion::{criterion_group, criterion_main};

criterion_group!(
    benches,
    app_config::bench,
    billing_invoice::bench,
    webhook_events::bench,
    rolling_api::bench,
    iot_telemetry::bench,
    game_save::bench,
);
criterion_main!(benches);

//! Gungraun instruction-counting benchmark suite mirroring the six realistic domain examples.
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

#![allow(
    clippy::significant_drop_tightening,
    reason = "triggered inside gungraun #[library_benchmark] macro expansion"
)]

#[path = "app_config.rs"]
mod app_config_mod;
#[path = "billing_invoice.rs"]
mod billing_invoice_mod;
#[path = "game_save.rs"]
mod game_save_mod;
#[path = "iot_telemetry.rs"]
mod iot_telemetry_mod;
#[path = "rolling_api.rs"]
mod rolling_api_mod;
#[path = "webhook_events.rs"]
mod webhook_events_mod;

use app_config_mod::group as app_config;
use billing_invoice_mod::group as billing_invoice;
use game_save_mod::group as game_save;
use gungraun::main;
use iot_telemetry_mod::group as iot_telemetry;
use rolling_api_mod::group as rolling_api;
use webhook_events_mod::group as webhook_events;

main!(
    library_benchmark_groups = [
        app_config,
        billing_invoice,
        webhook_events,
        rolling_api,
        iot_telemetry,
        game_save,
    ]
);

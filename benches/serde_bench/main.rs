//! Standardized Criterion benchmark suite aligned with the focused feature examples.
//!
//! Organized into per-feature modules under a single `serde_bench` binary so Cargo links Criterion
//! once while keeping each feature axis isolated and easy to maintain:
//! - `baseline`: plain `serde` + `serde_json` control floor (`baseline/json`)
//! - `internal`: internal tagging (`internal/json`)
//! - `adjacent`: adjacent tagging (`adjacent/json`)
//! - `external`: external tagging with `postcard` (`external/postcard`)
//! - `untagged`: tagged fast path vs. untagged (`_`) fallback probing (`untagged/json`)
//! - `migrations`: DAG `try_from` / `try_with` / same-type `with` and `Migrated<T>` (`migrations/json`)
//! - `field_versioning`: field-level versioning (`field_versioning/json`)
//! - `rolling_deploys`: `as_version(1)` and `via = Proxy` (`rolling_deploys/json`)
//! - `formats`: multi-format (`ron`, `toml`) sanity benchmarks (`formats`)

mod adjacent;
mod baseline;
mod cold_versions;
mod external;
mod field_versioning;
mod formats;
mod internal;
mod migrations;
mod rolling_deploys;
mod untagged;

use criterion::{criterion_group, criterion_main};

criterion_group!(
    benches,
    baseline::bench,
    internal::bench,
    adjacent::bench,
    external::bench,
    untagged::bench,
    migrations::bench,
    field_versioning::bench,
    rolling_deploys::bench,
    cold_versions::bench,
    formats::bench,
);
criterion_main!(benches);

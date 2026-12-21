# backwards-compat

[![Documentation](https://img.shields.io/badge/docs-github_pages-blue.svg)](https://littletealeaf.github.io/backwards-compat/backwards_compat/)
[![CI](https://github.com/LittleTealeaf/backwards-compat/actions/workflows/ci.yml/badge.svg)](https://github.com/LittleTealeaf/backwards-compat/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)

Declarative, compile-time verified schema versioning and backwards compatibility for [Serde](https://serde.rs/).

`#[backwards_compat]` declaratively defines schema transitions on `struct` and `enum` domain models—or on individual fields—and generates `serde::Serialize`, `serde::Deserialize`, `BackwardsCompat`, `BackwardsCompatDeserialize`, and optionally `BackwardsCompatSerialize` and `schemars::JsonSchema` with streaming-first deserialization, zero-clone serialization, and always-inlined migration chains.

## Table of Contents

- [Installation](#installation)
- [Quick Start](#quick-start)
- [Tagging Strategies](#tagging-strategies)
- [Migrations](#migrations)
- [Composition Patterns](#composition-patterns)
- [Serde Attributes](#serde-attributes)
- [Deployment and Introspection](#deployment-and-introspection)
- [Ecosystem Integration](#ecosystem-integration)
- [Reference](#reference)
- [Examples](#examples)
- [How It Works](#how-it-works)
- [Upgrade Notes](#upgrade-notes)
- [License](#license)

### Highlights

- **Streaming-First Deserialization**: Zero-buffer fast path when the version tag appears first, prefix-only buffering when out-of-order, direct version dispatch, fail-fast unknown/disabled version errors, and single-pass `_` untagged fallback.
- **Zero-Copy & Zero-Clone Serialization**: Your domain model needs neither `Clone` nor manual `Serialize`/`Deserialize` derives—serialization borrows fields directly and emits native integer (`u64`) or string (`&'static str`) tags.
- **Internal, Adjacent, & External Tagging**: Default internal map/struct tagging, `content = "..."` adjacent tagging for enums/tuple/unit/newtype types, and `external` enum-variant tagging for non-self-describing binary formats (`postcard`, `bitcode`, positional `rmp-serde`).
- **Field-Level & Proxy Versioning**: Version individual struct or enum-variant fields (standalone or combined with outer versioning) and decouple domain types via `#[backwards_compat(via = ProxyType)]`.
- **First-Class `#[serde(...)]` Support**: Forward and directionally split container, variant, and field `#[serde(...)]` attributes (`default`, `alias`, `rename`, `skip_serializing_if`, `with`, `bound`, and more) with automatic dereferencing shims on borrowed wires.
- **DAG & Custom Migrations**: Linear chains, branching/merging DAG hops (`=> tag`, `=> Type`, `=> Self`), same-type normalization (`Self => Self`), inline `|` tag aliases, and infallible or fallible `From` / `TryFrom` / `with` / `try_with` converters.
- **Rolling Deploys, Runtime Selection, & Cold Outlining**: Pin default output with `#[serialize]`, export older versions on demand via `#[serializable]` / `as_version(...)`, toggle one-way `serialize = false` / `deserialize = false`, gate entries with `#[cfg(...)]`, and outline cold paths with `cold` / `#[cold]` / `#[hot]`.
- **Embedded & Schema Ready**: Supports `#![no_std]` + `alloc` (`default-features = false`), generics, lifetimes, const generics, and optional `schemars` `JsonSchema` generation.

---

## Installation

`backwards-compat` requires **Rust 1.88+** (Edition 2024). Add `backwards-compat` and `serde` to your `Cargo.toml`:

```toml
[dependencies]
backwards-compat = "4.6"
serde = { version = "1.0", features = ["derive"] }
```

Cargo features:
- `std` *(enabled by default)*: Enables standard-library support across `backwards-compat` and `serde`. Disable via `default-features = false` for `#![no_std]` + `alloc` targets.
- `schemars`: Enables `schemars::JsonSchema` generation when `#[derive(..., JsonSchema)]` is placed on a `#[backwards_compat]` type (and `Migrated<T>`).

---

## Quick Start

Define historical schemas with `Deserialize`, declare the active schema using `N: Self` inside `versions(...)`, and implement `From`:

```rust
use backwards_compat::backwards_compat;
use serde::Deserialize;

// 1. Historical schemas only need Deserialize:
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ConfigV1 {
    pub name: String,
}

// 2. Current domain model needs no #[derive(Serialize, Deserialize)] or Clone:
#[backwards_compat(tag = "version", versions(1: ConfigV1, 2: Self))]
#[derive(Debug, PartialEq)]
pub struct Config {
    pub name: String,
    pub port: u16,
}

// 3. Implement the migration step:
impl From<ConfigV1> for Config {
    fn from(v1: ConfigV1) -> Self {
        Self {
            name: v1.name,
            port: 8080,
        }
    }
}

fn main() {
    // Deserializing v1 automatically upgrades to Config:
    let legacy_json = r#"{"version": 1, "name": "my-service"}"#;
    let config: Config = serde_json::from_str(legacy_json).unwrap();
    assert_eq!(config.port, 8080);

    // Serializing Config automatically emits native integer version 2:
    let json = serde_json::to_string(&config).unwrap();
    assert!(json.contains(r#""version":2"#));

    // Direct in-code conversion via From / Into:
    let v1 = ConfigV1 { name: "my-service".into() };
    let config_from: Config = Config::from(v1.clone());
    let config_into: Config = v1.into();
    assert_eq!(config_from, config);
    assert_eq!(config_into, config);
}
```

---

## Tagging Strategies

### Internal Tagging and Inline Aliases

By default, `#[backwards_compat]` uses **internal tagging** with `tag = "version"`, merging the version field into the serialized struct/map. All concrete keys on a type must be homogeneous—either all integers (`u64`) or all strings (`&'static str`)—and match strictly by type (`1` and `"1"` are distinct).

Combine multiple wire tags that share the same schema and migration path on a single row with `|`. The first non-`_` tag is canonical when serializing:

```rust
use backwards_compat::backwards_compat;
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RecordV1 {
    pub id: u64,
}

impl From<RecordV1> for Record {
    fn from(v1: RecordV1) -> Self {
        Self { id: v1.id, data: String::new() }
    }
}

#[backwards_compat(
    tag = "version",
    versions(
        "1" | "v1": RecordV1,
        "2" | "v2": Self,
    )
)]
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub id: u64,
    pub data: String,
}
```

Internal tagging works across self-describing formats including JSON, JSON5, TOML, YAML, RON, CBOR, named `MessagePack`, BSON, `FlexBuffers`, URL-encoded forms, query strings, and XML.

### Adjacent Tagging and Enum Models

For Rust `enum`s, tuple structs, unit structs, newtypes, or scalar payloads that cannot be flattened into a map, specify `content = "..."` for **adjacent tagging** (`{"tag": ..., "content": ...}`). Adjacent tagging works across both self-describing and positional binary formats:

```rust
use backwards_compat::backwards_compat;
use serde::Deserialize;

#[derive(Debug, PartialEq, Deserialize)]
pub struct EventV1 {
    pub text: String,
}

#[backwards_compat(
    tag = "type",
    content = "payload",
    versions(1: EventV1, 2: Self)
)]
#[derive(Debug, PartialEq)]
pub enum Event {
    Ping,
    Message(String),
}

impl From<EventV1> for Event {
    fn from(v1: EventV1) -> Self {
        Self::Message(v1.text)
    }
}
```

### External Tagging

Use `external` for **externally tagged** enum-variant encoding (`Tagging::External`), where the version discriminant wraps the payload as a newtype variant (`{"1": ...}` in JSON, or a compact variant index at the start of positional binary frames). This enables zero-overhead versioning in non-self-describing binary formats such as `postcard`, `bitcode`, and positional `rmp-serde`:

```rust
use backwards_compat::{BackwardsCompat, Tagging, backwards_compat};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub struct ReadingV1 {
    pub temp_c: i8,
}

#[backwards_compat(external, versions(1: ReadingV1, 2: Self))]
#[derive(Debug, PartialEq)]
pub struct Reading {
    pub temp_deci_c: i16,
}

impl From<ReadingV1> for Reading {
    fn from(v1: ReadingV1) -> Self {
        Self { temp_deci_c: i16::from(v1.temp_c) * 10 }
    }
}

#[derive(Serialize)]
enum LegacyWire {
    #[serde(rename = "1")]
    V1(ReadingV1),
}

# fn main() {
assert_eq!(Reading::TAGGING, Tagging::External);

let legacy_bytes = postcard::to_allocvec(&LegacyWire::V1(ReadingV1 { temp_c: 23 })).unwrap();
let decoded: Reading = postcard::from_bytes(&legacy_bytes).unwrap();
assert_eq!(decoded, Reading { temp_deci_c: 230 });

let current_bytes = postcard::to_allocvec(&decoded).unwrap();
assert_eq!(postcard::from_bytes::<Reading>(&current_bytes).unwrap(), decoded);
# }
```

`external` is mutually exclusive with `tag = ...`, `content = ...`, and unversioned `_` entries.

### Unversioned Schemas

When adopting `#[backwards_compat]` on data that was previously serialized without a version tag, declare `_` entries inside `versions(...)`. Multiple `_` entries are tried in declaration order (like `#[serde(untagged)]`). If an incoming payload has the tag field with a mismatched value type (such as a legacy string tag on an integer-tagged model, or an unversioned struct that happened to define a `version` field), `backwards-compat` falls through to `_` entries automatically:

```rust
use backwards_compat::backwards_compat;
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ConfigV0 {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ConfigV1 {
    pub name: String,
    pub host: String,
}

impl From<ConfigV0> for ConfigV1 {
    fn from(v0: ConfigV0) -> Self {
        Self { name: v0.name, host: "localhost".into() }
    }
}

impl From<ConfigV1> for Config {
    fn from(v1: ConfigV1) -> Self {
        Self { name: v1.name, host: v1.host, port: 8080 }
    }
}

#[backwards_compat(
    tag = "version",
    versions(
        _ | 1: ConfigV1 => Self,
        _: ConfigV0 => 1,
        2: Self,
    )
)]
#[derive(Debug, PartialEq)]
pub struct Config {
    pub name: String,
    pub host: String,
    pub port: u16,
}
```

If your struct fields have not changed yet and you want to start emitting `"version": 1` while still accepting untagged payloads, combine `1` and `_` on one row with `1 | _: Self`:

```rust
use backwards_compat::backwards_compat;

#[backwards_compat(tag = "version", versions(1 | _: Self))]
#[derive(Debug, PartialEq)]
pub struct Config {
    pub name: String,
    pub port: u16,
}
```

---

## Migrations

### Sequential and Fallible Migrations

By default, each entry uses `#[migrate(from)]` (requiring `From<Old> for Next`). When a step can fail validation, annotate it with `#[migrate(try_from)]` and implement `TryFrom`. Migration chains are always inlined into each version's deserialization arm, so fallible error types only need to implement `core::fmt::Display`—heterogeneous error types across steps require no unified error enum:

```rust
use backwards_compat::backwards_compat;
use serde::Deserialize;
use thiserror::Error;

#[derive(Debug, Error, PartialEq)]
pub enum ConfigError {
    #[error("Port {0} is out of range")]
    InvalidPort(u32),
    #[error("Validation error: {0}")]
    Validation(String),
}

#[derive(Debug, Clone, Deserialize)]
pub struct ServerConfigV1 {
    pub port: u32,
}

#[backwards_compat(
    tag = "version",
    versions(
        #[migrate(try_from)] 1: ServerConfigV1,
        2: Self,
    )
)]
#[derive(Debug, PartialEq)]
pub struct ServerConfig {
    pub port: u16,
}

impl TryFrom<ServerConfigV1> for ServerConfig {
    type Error = ConfigError;

    fn try_from(v1: ServerConfigV1) -> Result<Self, Self::Error> {
        let port: u16 = v1.port.try_into().map_err(|_| ConfigError::InvalidPort(v1.port))?;
        if port == 0 {
            return Err(ConfigError::Validation("Port cannot be 0".into()));
        }
        Ok(Self { port })
    }
}
```

### Custom Converters and DAG Transitions

Use `=> <target_version>`, `=> <TargetType>`, or `=> Self` to jump directly across versions, and `#[migrate(with = fn_path)]` or `#[migrate(try_with = fn_path)]` to supply a standalone conversion function instead of implementing `From` / `TryFrom`.

- **Type targets**: `=> TargetType` resolves to the declared version whose wire type matches `TargetType` (or the domain model itself).
- **Same-type normalization (`Self => Self`)**: An earlier version can share `Self`'s layout and run an in-place fixup via `#[migrate(with = normalize)] 1: Self => Self`.
- **Reused types & `|` aliases**: Combining tags that share the same wire type and attributes with `|` is concise and merges their deserialization arm (identical separate rows with zero differences emit a warning suggesting combining them with `|`). On a `|` row, `#[serializable]` applies to every tag on the row, and `#[serialize]` uses the first tag for default `Serialize` while making the remaining tags runtime-`#[serializable]`. When individual versions sharing a wire type need distinct per-row attributes (such as unversioned `_`, `#[serialize]`, `#[serializable]`, `#[cfg(...)]`, or `#[cold]`), declare them on separate rows—rows without an explicit `=>` or `#[migrate(...)]` automatically inherit the transition from a matching row of the same type, and identical deserialization arms are still merged. Explicit `=>` transitions also allow back-and-forth type reuse across non-adjacent rows (e.g., `1: TypeA => 2, 2: TypeB => 3, 3: TypeA`).

```rust
use backwards_compat::backwards_compat;
use serde::Deserialize;

#[derive(Deserialize)]
pub struct AppConfigV1 {
    pub val: i32,
}

#[derive(Deserialize)]
pub struct AppConfigV2 {
    pub val: i32,
}

#[derive(Deserialize)]
pub struct AppConfigV3 {
    pub val: i32,
}

fn upgrade_v1(v1: AppConfigV1) -> AppConfigV3 {
    AppConfigV3 { val: v1.val * 10 }
}

impl From<AppConfigV2> for AppConfig {
    fn from(v2: AppConfigV2) -> Self {
        Self { val: v2.val + 1 }
    }
}

impl From<AppConfigV3> for AppConfig {
    fn from(v3: AppConfigV3) -> Self {
        Self { val: v3.val }
    }
}

#[backwards_compat(
    tag = "version",
    versions(
        #[migrate(with = upgrade_v1)] _ | 1: AppConfigV1 => AppConfigV3,
        2: AppConfigV2 => Self,
        3: AppConfigV3 => AppConfig,           // equivalent to `=> Self`
        4: Self,
    )
)]
#[derive(Debug, PartialEq)]
pub struct AppConfig {
    pub val: i32,
}

# fn main() {
let from_untagged: AppConfig = serde_json::from_str(r#"{"val": 3}"#).unwrap();
assert_eq!(from_untagged, AppConfig { val: 30 });

let from_v1: AppConfig = serde_json::from_str(r#"{"version": 1, "val": 3}"#).unwrap();
assert_eq!(from_v1, AppConfig { val: 30 });

let from_v2: AppConfig = serde_json::from_str(r#"{"version": 2, "val": 3}"#).unwrap();
assert_eq!(from_v2, AppConfig { val: 4 });
# }
```

---

## Composition Patterns

### Field-Level Versioning

You can version individual fields of a `struct` or `enum` variant without versioning the entire container by placing a bare `#[backwards_compat]` on the container (alongside `#[derive(Serialize, Deserialize)]`) and `#[backwards_compat(...)]` on specific fields. Field-level attributes automatically default to adjacent tagging with `content = "data"` (overridable via `content = "..."`), supporting primitives, foreign types (`#[migrate(with = ...)]` / `#[migrate(try_with = ...)]`), `Option<T>`, `Vec<T>`, generics, and multiple fields of the same Rust type with independent chains:

```rust
use backwards_compat::backwards_compat;
use serde::{Deserialize, Serialize};

fn parse_port(s: String) -> Result<u16, core::num::ParseIntError> {
    s.parse()
}

fn u8_to_bool(n: u8) -> bool {
    n != 0
}

#[backwards_compat]
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct AppSettings {
    pub name: String,
    // Default adjacent tagging: {"version": 2, "data": 8080}
    #[backwards_compat(versions(
        #[migrate(try_with = parse_port)] 1: String,
        2: Self,
    ))]
    pub port: u16,
    // Custom tag and content field names: {"v": 2, "val": true}
    #[backwards_compat(
        tag = "v",
        content = "val",
        versions(
            #[migrate(with = u8_to_bool)] 1: u8,
            2: Self,
        )
    )]
    pub enabled: bool,
}

# fn main() {
let legacy = r#"{
    "name": "billing",
    "port": {"version": 1, "data": "8080"},
    "enabled": {"v": 1, "val": 1}
}"#;
let settings: AppSettings = serde_json::from_str(legacy).unwrap();
assert_eq!(settings, AppSettings { name: "billing".into(), port: 8080, enabled: true });

let json = serde_json::to_string(&settings).unwrap();
assert!(json.contains(r#""port":{"version":2,"data":8080}"#));
assert!(json.contains(r#""enabled":{"v":2,"val":true}"#));
# }
```

Field-level `#[backwards_compat(...)]` also composes with an outer versioned `#[backwards_compat(...)]` container without requiring `Clone` on the outer type:

```rust
use backwards_compat::backwards_compat;
use serde::Deserialize;

#[derive(Deserialize)]
pub struct ServerV1 {
    pub host: String,
    pub port: u16,
}

#[backwards_compat(tag = "schema", versions(1: ServerV1, 2: Self))]
#[derive(Debug, PartialEq)]
pub struct Server {
    pub host: String,
    #[backwards_compat(versions(
        #[migrate(with = u32::from)] 1: u16,
        2: Self,
    ))]
    pub port: u32,
}

impl From<ServerV1> for Server {
    fn from(v1: ServerV1) -> Self {
        Self { host: v1.host, port: u32::from(v1.port) }
    }
}

# fn main() {
// Upgrade outer v1 payload:
let from_v1: Server = serde_json::from_str(r#"{"schema":1,"host":"db","port":5432}"#).unwrap();
assert_eq!(from_v1, Server { host: "db".into(), port: 5432 });

// Upgrade inner field v1 inside outer v2 payload:
let from_v2: Server = serde_json::from_str(
    r#"{"schema":2,"host":"db","port":{"version":1,"data":5432}}"#,
).unwrap();
assert_eq!(from_v2, from_v1);
# }
```

### Proxy Redirection

When you want to keep a domain model decoupled from its versioned DTO (for example, keeping wire structs in a separate module or enforcing domain invariants), apply `#[backwards_compat(via = ProxyType, ...)]` (or `#[backwards_compat(via(ProxyType), ...)]`). Your domain type automatically delegates `Serialize`, `Deserialize`, `BackwardsCompat`, `BackwardsCompatDeserialize`, `BackwardsCompatSerialize`, and `Migrated<T>` through `ProxyType`:

```rust
use backwards_compat::{BackwardsCompat, Migrated, backwards_compat};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct TournamentWireV1 {
    pub title: String,
}

#[backwards_compat(tag = "version", versions(1: TournamentWireV1, 2: Self))]
pub struct SerializedTournament {
    pub title: String,
    pub max_players: u32,
}

impl From<TournamentWireV1> for SerializedTournament {
    fn from(v1: TournamentWireV1) -> Self {
        Self { title: v1.title, max_players: 16 }
    }
}

// Domain model does not need #[derive(Clone, Serialize, Deserialize)].
#[backwards_compat(via = SerializedTournament)]
#[derive(Debug, PartialEq)]
pub struct Tournament {
    pub title: String,
    pub max_players: u32,
}

impl From<SerializedTournament> for Tournament {
    fn from(w: SerializedTournament) -> Self {
        Self { title: w.title, max_players: w.max_players }
    }
}

// Zero-clone serialization via From<&Tournament> (falls back to Clone + Into if omitted):
impl From<&Tournament> for SerializedTournament {
    fn from(t: &Tournament) -> Self {
        Self { title: t.title.clone(), max_players: t.max_players }
    }
}

# fn main() {
// Metadata and Migrated<T> delegate directly to SerializedTournament:
assert_eq!(Tournament::CURRENT_VERSION, 2);

let migrated: Migrated<Tournament> =
    serde_json::from_str(r#"{"version": 1, "title": "Spring Cup"}"#).unwrap();
assert!(migrated.was_migrated());
assert_eq!(migrated.source_version, Some(1));
let tournament = migrated.into_inner();
assert_eq!(tournament, Tournament { title: "Spring Cup".into(), max_players: 16 });

let json = serde_json::to_string(&tournament).unwrap();
assert!(json.contains(r#""version":2"#));
# }
```

`#[backwards_compat(via = ...)]` also supports fallible conversions (`try_from`, `try_into`, or `fallible` for both), custom conversion functions (`from = fn_path`, `to = fn_path`, `try_from = fn_path`, `try_into = fn_path`), and `serialize = false` / `deserialize = false`:

```rust
use backwards_compat::backwards_compat;

#[backwards_compat(tag = "version", versions(1: Self))]
pub struct PortWire {
    pub port: u32,
}

fn decode_port(w: PortWire) -> Result<ValidPort, &'static str> {
    let port = u16::try_from(w.port).map_err(|_| "port out of range")?;
    if port == 0 {
        return Err("port cannot be zero");
    }
    Ok(ValidPort(port))
}

fn encode_port(p: &ValidPort) -> PortWire {
    PortWire { port: u32::from(p.0) }
}

#[backwards_compat(via = PortWire, try_from = decode_port, to = encode_port)]
#[derive(Debug, PartialEq)]
pub struct ValidPort(u16);

# fn main() {
let ok: ValidPort = serde_json::from_str(r#"{"version": 1, "port": 8080}"#).unwrap();
assert_eq!(ok, ValidPort(8080));
assert!(serde_json::from_str::<ValidPort>(r#"{"version": 1, "port": 0}"#).is_err());
# }
```

### Generics and Lifetimes

Domain models with lifetimes, type parameters, const generics, and `where` clauses are supported out of the box:

```rust
use backwards_compat::backwards_compat;
use serde::Deserialize;

#[derive(Debug, PartialEq, Deserialize)]
pub struct RecordV1<'a, T> {
    pub key: &'a str,
    pub val: T,
}

#[backwards_compat(
    tag = "version",
    versions(1: RecordV1<'a, T>, 2: Self)
)]
#[derive(Debug, PartialEq)]
pub struct Record<'a, T: Clone>
where
    T: std::fmt::Debug,
{
    pub key: &'a str,
    pub val: T,
    pub active: bool,
}

impl<'a, T: Clone> From<RecordV1<'a, T>> for Record<'a, T>
where
    T: std::fmt::Debug,
{
    fn from(v1: RecordV1<'a, T>) -> Self {
        Self { key: v1.key, val: v1.val, active: true }
    }
}
```

---

## Serde Attributes

`#[backwards_compat]` provides first-class support for container, variant, and field `#[serde(...)]` attributes, directionally splitting attributes between the owned deserialization wire type and the borrowed zero-clone serialization wire type (and emitting dereferencing shims automatically for `skip_serializing_if`, `serialize_with`, and `with`):

- **Container attributes**: `default`, `default = "path"`, `rename`, `rename_all`, `rename_all_fields`, `deny_unknown_fields`, `transparent`, `from`, `try_from`, `into`, `bound`, `crate`, `expecting`, `untagged`, `tag`, `content`, `variant_identifier`, and `field_identifier`.
- **Variant & field attributes**: `rename`, `alias`, `default`, `skip`, `skip_serializing`, `skip_deserializing`, `skip_serializing_if`, `serialize_with`, `deserialize_with`, `with`, `flatten`, `borrow`, `other`, and `bound`.
- **Unsupported attributes**: `#[serde(remote = "...")]` and `#[serde(getter = "...")]` are rejected with a compile-time error; use `#[backwards_compat(via = ProxyType)]` instead.

```rust
use backwards_compat::backwards_compat;

#[backwards_compat(versions(1 | _: Self))]
#[derive(Debug, Clone, PartialEq)]
#[serde(default)]
pub struct ServiceConfig {
    #[serde(alias = "service_name")]
    pub name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

impl Default for ServiceConfig {
    fn default() -> Self {
        Self { name: "default".into(), tags: Vec::new() }
    }
}

# fn main() {
let cfg: ServiceConfig = serde_json::from_str(r#"{"service_name": "auth"}"#).unwrap();
assert_eq!(cfg, ServiceConfig { name: "auth".into(), tags: Vec::new() });

// Empty `tags` is omitted while the version tag is still emitted:
let json = serde_json::to_string(&cfg).unwrap();
assert_eq!(json, r#"{"version":1,"name":"auth"}"#);
# }
```

---

## Deployment and Introspection

### Metadata and Migration Tracking

Every `#[backwards_compat]` type implements `BackwardsCompat` (exposing `CURRENT_VERSION`, `SERIALIZE_VERSION`, `SUPPORTED_VERSIONS`, `ACCEPTS_UNTAGGED`, and `TAGGING`) and `BackwardsCompatDeserialize`. Deserialize into `Migrated<T>` to inspect the source version and check whether a payload was upgraded (`was_migrated()`, `is_untagged()`, `source_version()`, `map(...)`, `into_inner()`, plus `Deref` / `DerefMut` / `AsRef`).

### Rolling Deployments

During a rolling deployment, annotate an older version with `#[serialize]` (or `#[serialize(into)]`, `#[serialize(try_into)]`, `#[serialize(with = fn_path)]`, `#[serialize(try_with = fn_path)]`) so new nodes understand the latest `#[current]` schema while still emitting the older wire version until all nodes have upgraded:

```rust
use backwards_compat::{BackwardsCompat, Migrated, Tagging, backwards_compat};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DocV1 {
    pub title: String,
}

impl From<DocV1> for Doc {
    fn from(v1: DocV1) -> Self {
        Self { title: v1.title, rev: 1 }
    }
}

fn downgrade_to_v1(doc: &Doc) -> DocV1 {
    DocV1 { title: doc.title.clone() }
}

#[backwards_compat(
    tag = "version",
    versions(
        #[serialize(with = downgrade_to_v1)] 1: DocV1,
        #[current] 2: Self,
    )
)]
#[derive(Debug, PartialEq)]
pub struct Doc {
    pub title: String,
    pub rev: u32,
}

// Introspect metadata:
assert_eq!(Doc::CURRENT_VERSION, 2);
assert_eq!(Doc::SERIALIZE_VERSION, 1);
assert_eq!(Doc::TAGGING, Tagging::Internal { tag: "version" });

// Track whether an incoming payload was upgraded:
let migrated: Migrated<Doc> = serde_json::from_str(r#"{"version": 1, "title": "hi"}"#).unwrap();
assert!(migrated.was_migrated());
assert!(!migrated.is_untagged());
assert_eq!(migrated.source_version(), Some(1));
assert_eq!(migrated.title, "hi"); // Deref / DerefMut / AsRef<Doc>
let upper = migrated.map(|mut d| {
    d.title = d.title.to_uppercase();
    d
});
```

### Runtime Version Selection

When you want to keep serializing at `CURRENT_VERSION` by default while allowing callers to emit older wire versions on demand (such as per-client API negotiation or legacy exports), mark older entries with `#[serializable]` / `#[serializable(into | try_into | with = ... | try_with = ...)]`. This implements `BackwardsCompatSerialize` with `SERIALIZABLE_VERSIONS`, `serialize_as_version`, and `as_version(...)`:

```rust
use backwards_compat::{BackwardsCompatSerialize, backwards_compat};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemV1 {
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemV2 {
    pub label: String,
    pub weight: u32,
}

impl From<ItemV1> for ItemV2 {
    fn from(v1: ItemV1) -> Self {
        Self { label: v1.label, weight: 1 }
    }
}

impl From<ItemV2> for Item {
    fn from(v2: ItemV2) -> Self {
        Self { label: v2.label, weight: v2.weight, active: true }
    }
}

fn to_v1(item: &Item) -> ItemV1 {
    ItemV1 { label: item.label.clone() }
}

fn try_to_v2(item: &Item) -> Result<ItemV2, &'static str> {
    if !item.active {
        return Err("inactive items cannot be downgraded to v2");
    }
    Ok(ItemV2 { label: item.label.clone(), weight: item.weight })
}

#[backwards_compat(
    tag = "version",
    versions(
        #[serializable(with = to_v1)] 1: ItemV1,
        #[serializable(try_with = try_to_v2)] 2: ItemV2,
        3: Self,
    )
)]
#[derive(Debug, PartialEq)]
pub struct Item {
    pub label: String,
    pub weight: u32,
    pub active: bool,
}

# fn main() {
let item = Item { label: "widget".into(), weight: 5, active: true };
assert_eq!(Item::SERIALIZABLE_VERSIONS, &[1, 2, 3]);

// Default Serialize still writes version 3, while as_version(...) picks v1 or v2 at runtime:
let v1_json = serde_json::to_string(&item.as_version(1)).unwrap();
assert_eq!(v1_json, r#"{"version":1,"label":"widget"}"#);

let v2_json = serde_json::to_string(&item.as_version(2)).unwrap();
assert_eq!(v2_json, r#"{"version":2,"label":"widget","weight":5}"#);
# }
```

- `#[serializable]` / `#[serializable(into)]` converts via `From<&Self>` (or `Clone` + `From<Self>`), `#[serializable(try_into)]` converts via `TryFrom<&Self>` (or `Clone` + `TryFrom<Self>`), `#[serializable(with = fn_path)]` calls `fn(&Self) -> OldType`, and `#[serializable(try_with = fn_path)]` calls `fn(&Self) -> Result<OldType, E>` where `E: core::fmt::Display`.

### One-Way Serialization or Deserialization

Both `serialize` and `deserialize` default to `true` on struct/enum-level `#[backwards_compat(...)]` (including `via = ...`). Set one to `false` when a type only needs one direction—for example, when fields only implement `Deserialize` or `Serialize`, or when you provide your own implementation for the disabled direction (disabling both is a compile-time error):

```rust
use backwards_compat::backwards_compat;
use serde::{Deserialize, Serialize};

// Deserialize-only field (does not implement Serialize):
#[derive(Debug, PartialEq, Deserialize)]
pub struct IncomingToken(String);

#[derive(Deserialize)]
pub struct RequestV1 {
    pub token: IncomingToken,
}

#[backwards_compat(serialize = false, versions(1: RequestV1, 2: Self))]
#[derive(Debug, PartialEq)]
pub struct Request {
    pub token: IncomingToken,
    pub retries: u8,
}

impl From<RequestV1> for Request {
    fn from(v1: RequestV1) -> Self {
        Self { token: v1.token, retries: 3 }
    }
}

// Serialize-only field (does not implement Deserialize):
#[derive(Debug, PartialEq, Serialize)]
pub struct OutgoingMetric(u64);

#[backwards_compat(deserialize = false, versions(1: Self))]
#[derive(Debug, PartialEq)]
pub struct TelemetryEvent {
    pub latency_ms: OutgoingMetric,
}

# fn main() {
let req: Request = serde_json::from_str(r#"{"version": 1, "token": "abc"}"#).unwrap();
assert_eq!(req, Request { token: IncomingToken("abc".into()), retries: 3 });

let event = TelemetryEvent { latency_ms: OutgoingMetric(42) };
let json = serde_json::to_string(&event).unwrap();
assert_eq!(json, r#"{"version":1,"latency_ms":42}"#);
# }
```

### Feature-Gated Versions

Historical and unversioned (`_`) entries can be gated behind `#[cfg(...)]` attributes so legacy wire types and migration paths are only compiled when enabled:

```rust
use backwards_compat::backwards_compat;
use serde::Deserialize;

#[cfg(feature = "legacy-v1")]
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ConfigV1 {
    pub name: String,
}

#[cfg(feature = "legacy-v1")]
impl From<ConfigV1> for Config {
    fn from(v1: ConfigV1) -> Self {
        Self { name: v1.name, port: 8080 }
    }
}

#[backwards_compat(
    tag = "version",
    versions(
        #[cfg(feature = "legacy-v1")] 1: ConfigV1,
        2: Self,
    )
)]
#[derive(Debug, PartialEq)]
pub struct Config {
    pub name: String,
    pub port: u16,
}
```

- Multiple `#[cfg(...)]` predicates on an entry or along a migration path are automatically combined with `all(...)`.
- Neither the active `#[current]` version nor the `#[serialize]` version may be `#[cfg(...)]`-gated, and unconditional entries cannot migrate through a gated entry.

### Cold Version Outlining

When a schema accumulates rarely used historical versions, mark them cold so their deserialization arms, exclusive migration helpers, and `as_version` arms are outlined into `#[cold] #[inline(never)]` functions and dispatched after warm versions:

```rust
use backwards_compat::{BackwardsCompatSerialize, backwards_compat};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConfigV1 {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConfigV2 {
    pub name: String,
    pub host: String,
}

impl From<ConfigV1> for ConfigV2 {
    fn from(v1: ConfigV1) -> Self {
        Self { name: v1.name, host: "127.0.0.1".into() }
    }
}

impl From<ConfigV2> for Config {
    fn from(v2: ConfigV2) -> Self {
        Self { name: v2.name, host: v2.host, port: 8080 }
    }
}

impl From<&Config> for ConfigV1 {
    fn from(cfg: &Config) -> Self {
        Self { name: cfg.name.clone() }
    }
}

impl From<&Config> for ConfigV2 {
    fn from(cfg: &Config) -> Self {
        Self { name: cfg.name.clone(), host: cfg.host.clone() }
    }
}

#[backwards_compat(
    tag = "version",
    versions(
        // Outlines both deserialization/migration and as_version(1):
        #[cold]
        #[serializable]
        1: ConfigV1,
        // Keeps reading v2 warm, but outlines as_version(2):
        #[serializable(into, cold)]
        2: ConfigV2,
        #[current]
        3: Self,
    )
)]
#[derive(Debug, PartialEq)]
pub struct Config {
    pub name: String,
    pub host: String,
    pub port: u16,
}

fn main() {
    let cfg: Config = serde_json::from_str(r#"{"version":1,"name":"api"}"#).unwrap();
    assert_eq!(cfg.port, 8080);
    let v1_json = serde_json::to_string(&cfg.as_version(1)).unwrap();
    assert!(v1_json.contains(r#""version":1"#));
}
```

- **Container / field shorthand (`cold`)**: Adding `cold` to `#[backwards_compat(cold, ...)]` marks every version entry except `#[current]` and `#[serialize]` (and their `|` aliases) cold for both deserialization and serialization.
- **Entry-level `#[cold]` / `#[hot]`**: `#[cold]` marks both directions cold on an entry (allowed on any entry, including `#[current]` and `_`). `#[hot]` overrides container/field-level `cold` for both directions.
- **Per-attribute `cold` / `hot`**: Pass `cold` or `hot` inside `#[migrate(..., cold | hot)]`, `#[serializable(..., cold | hot)]`, or `#[serialize(..., cold | hot)]` (including bare `#[migrate(cold | hot)]`, `#[serializable(cold | hot)]`, `#[serialize(cold | hot)]`) to control one direction independently. Per-attribute `hot` requires a higher-level `cold`.
- **Dispatch order**: Tagged arms are emitted in `(warm current) -> (warm reverse-DAG) -> (cold reverse-DAG)` order while preserving external-tagging variant indices and `_` declaration probing order.

---

## Ecosystem Integration

### `no_std` and `alloc` Support

`backwards-compat` works in `#![no_std]` environments that provide an `alloc` crate by disabling the default `std` feature:

```toml
[dependencies]
backwards-compat = { version = "4.6", default-features = false }
serde = { version = "1.0", default-features = false, features = ["derive", "alloc"] }
```

All generated `Serialize`, `Deserialize`, `BackwardsCompat`, `BackwardsCompatDeserialize`, `BackwardsCompatSerialize`, and `Migrated<T>` implementations compile and run without `std`.

### JSON Schema Generation

Enable the `schemars` feature to generate versioned JSON Schemas reflecting every active version and tagging layout (`oneOf` across versions):

```toml
[dependencies]
backwards-compat = { version = "4.6", features = ["schemars"] }
schemars = "1.0"
```

Place `#[derive(schemars::JsonSchema)]` below `#[backwards_compat(...)]` on your model (and on historical version types):

```rust
# #[cfg(feature = "schemars")]
# fn main() {
use backwards_compat::backwards_compat;
use schemars::{JsonSchema, schema_for};
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
pub struct PayloadV1 {
    pub name: String,
}

#[backwards_compat(tag = "version", versions(1: PayloadV1, 2: Self))]
#[derive(JsonSchema)]
pub struct Payload {
    pub name: String,
    pub count: u32,
}

impl From<PayloadV1> for Payload {
    fn from(v1: PayloadV1) -> Self {
        Self { name: v1.name, count: 0 }
    }
}

let schema = schema_for!(Payload);
let json = serde_json::to_string(&schema).unwrap();
assert!(json.contains("oneOf"));
# }
# #[cfg(not(feature = "schemars"))]
# fn main() {}
```

`Migrated<T>` also implements `schemars::JsonSchema` whenever `T: BackwardsCompat + JsonSchema`.

---

## Reference

### Macro Parameters

| Parameter | Syntax / Type | Default | Description |
|-----------|---------------|---------|-------------|
| `tag` | string (`tag = "..."` / `tag("...")`) | `"version"` | Serialized version tag field name (mutually exclusive with `external`). |
| `content` | string (`content = "..."` / `content("...")`) | *none* (type) / `"data"` (field) | Content field name for adjacent tagging (mutually exclusive with `external`). |
| `external` | flag | *disabled* | Uses externally tagged enum-variant encoding (`Tagging::External`); mutually exclusive with `tag`, `content`, and `_`. |
| `via` | type path (`via = T` / `via(T)`) | *none* | Unified proxy redirection mode; mutually exclusive with `tag`, `content`, `external`, `versions`, and field-level attributes. |
| `serialize` | bool (`serialize = false` / `serialize(false)`) | `true` | Enables/disables generating `Serialize`, `BackwardsCompatSerialize`, and the borrowed wire type (struct/enum-level only). |
| `deserialize` | bool (`deserialize = false` / `deserialize(false)`) | `true` | Enables/disables generating `Deserialize`, `BackwardsCompatDeserialize`, and migration chains (struct/enum-level only). |
| `cold` | flag | *disabled* | Marks every version entry except `#[current]` and `#[serialize]` (and their `\|` aliases) cold for both deserialization and serialization. |
| `dump` | flag | *disabled* | Prints the generated Rust token stream to `stderr` during compilation. |
| `versions` | `(...)`, `= [...]`, or `= { ... }` | *empty* | Declares schema version entries, transitions, and per-version directives. |

### Proxy Mode Options

When using `#[backwards_compat(via = ProxyType, ...)]`, the following companion options are supported:

| Option | Description |
|--------|-------------|
| `try_from` / `try_into` / `fallible` | Uses `TryFrom<ProxyType>` for deserialization, `TryFrom<&Self>` (or `Clone` + `TryFrom<Self>`) for serialization, or both (`fallible`). |
| `from = fn_path` / `from(fn_path)` | Custom infallible converter `fn(ProxyType) -> Self`. |
| `to = fn_path` / `to(fn_path)` | Custom infallible converter `fn(&Self) -> ProxyType`. |
| `try_from = fn_path` / `try_from(fn_path)` | Custom fallible converter `fn(ProxyType) -> Result<Self, E>` (`E: Display`). |
| `try_into = fn_path` / `try_into(fn_path)` | Custom fallible converter `fn(&Self) -> Result<ProxyType, E>` (`E: Display`). |
| `serialize` / `deserialize` | Same one-way `= true \| false` toggles as standard mode. |
| `dump` | Prints the generated proxy delegation code to `stderr` during compilation. |

### Version Entry Directives

| Directive | Description |
|-----------|-------------|
| `tag: Type` / `tag1 \| tag2: Type` | Version tag (`u64`, `&str`, or `_`) or homogeneous `\|` aliases mapped to a wire type. |
| `_: Type` / `_: Self` | Unversioned pre-backwards-compat fallback entry tried in declaration order (`#[serde(untagged)]`). |
| `=> target` / `=> Type` / `=> Self` | Explicit DAG jump target (including same-type `Self => Self` normalization). |
| `#[current]` | Designates the active schema version (defaults to the last non-untagged primary entry). |
| `#[migrate(...)]` | Configures deserialization conversion: `from` (default), `try_from`, `with = fn`, `try_with = fn`, plus optional `cold` / `hot`. |
| `#[serialize]` / `#[serialize(...)]` | Overrides default output wire version; supports `into` (default), `try_into`, `with = fn`, `try_with = fn`, plus optional `cold` / `hot`. |
| `#[serializable]` / `#[serializable(...)]` | Enables runtime `as_version(...)` / `serialize_as_version(...)` export; supports the same modes and `cold` / `hot` flags as `#[serialize(...)]`. |
| `#[cold]` / `#[hot]` | Entry-level cold outlining or container-`cold` override for both deserialization and serialization. |
| `#[cfg(...)]` | Conditionally compiles a historical or `_` entry and its migration chain. |

---

## Examples

The [`examples/`](https://github.com/LittleTealeaf/backwards-compat/tree/master/examples) directory contains six runnable end-to-end domain examples exercising the full feature set (run with `cargo run --example <name> --all-features`):

| Example | Domain & Highlights |
|---------|---------------------|
| [`app_config`](https://github.com/LittleTealeaf/backwards-compat/blob/master/examples/app_config.rs) | CLI/desktop config: internal integer tags, multi-`_` fallback probing, linear `From` chain, `#[cold]`, `#[serde(default \| alias \| skip_serializing_if)]`, `Migrated<T>`, `schemars`, JSON/JSON5/TOML/YAML. |
| [`billing_invoice`](https://github.com/LittleTealeaf/backwards-compat/blob/master/examples/billing_invoice.rs) | Multi-region billing: string tags, `\|` aliases, branching/merging DAG (`=>`), `try_from`, `try_with`, `with`, `Self => Self`, container-level `cold` + `#[hot]`, standalone & combined field versioning, JSON/`MessagePack`/BSON. |
| [`webhook_events`](https://github.com/LittleTealeaf/backwards-compat/blob/master/examples/webhook_events.rs) | `SaaS` event bus: adjacent tagging, `enum` models, enum-variant field versioning, generics, lifetimes, tuple (`1 \| _: Self`) & unit structs, `#[cfg(...)]`, `schemars`, JSON/RON/CBOR. |
| [`rolling_api`](https://github.com/LittleTealeaf/backwards-compat/blob/master/examples/rolling_api.rs) | Rolling deployment API: `#[serialize]` pinned to non-current version, runtime `#[serializable]` (`as_version`, `try_with`, zero-clone `From<&T>`), `via = Proxy`, `serialize = false` / `deserialize = false`, JSON/`FlexBuffers`/URL-encoded. |
| [`iot_telemetry`](https://github.com/LittleTealeaf/backwards-compat/blob/master/examples/iot_telemetry.rs) | Embedded `IoT` telemetry: `external` tagging, non-self-describing binary formats (`postcard`, `bitcode`), shortcut DAG hops, `try_from`, `#[cold]`, `#[serializable(with = ...)]`, `Migrated<T>`. |
| [`game_save`](https://github.com/LittleTealeaf/backwards-compat/blob/master/examples/game_save.rs) | RPG save files: string tags + aliases + untagged alpha fallback, 6-schema branching DAG, nested adjacent-tagged enums + field-level stats, `#[cold]`, `try_with`, cross-play `as_version`, `schemars`, JSON/RON/`MessagePack`/CBOR. |

---

## How It Works

Under the hood, `#[backwards_compat]` generates:

1. **Streaming-First Deserialization**:
   - **Zero-buffer fast path**: When the version tag appears first in a map or adjacent sequence, the deserializer dispatches straight into the matched version's `Deserialize` impl without buffering, preserving zero-copy `&'de str` borrowing.
   - **Prefix-only slow path**: When other keys precede the version tag, only the prefix entries are buffered and replayed ahead of the remaining stream.
   - **Direct version dispatch & fail-fast errors**: Native `u64` and `&str` tags dispatch directly in `(warm current) -> (warm reverse-DAG) -> (cold reverse-DAG)` order with no intermediate enum, outlining cold arms into `#[cold] #[inline(never)]` helpers and failing immediately on unknown, future, or `#[cfg]`-disabled tags.
   - **Single-pass untagged fallback**: When `_` entries are present and the tag field is absent (or mismatches tag type), the collected payload is tried once per `_` entry in declaration order via `ContentRefDeserializer`.
2. **Always-Inlined Migrations**: Multi-step `from`, `try_from`, `with`, and `try_with` chains are inlined per version arm, so fallible steps only require `core::fmt::Display` and can mix distinct error types freely.
3. **Zero-Copy Native-Tag Serialization**:
   - Internally tagged named structs embed the native version tag directly as the first field of a borrowed shadow wire type (`__<T>BorrowedWire`).
   - Unit, adjacent, external, and non-struct internal payloads serialize through lightweight runtime helpers (`serialize_unit_tagged`, `serialize_adjacently_tagged`, `serialize_internally_tagged`) or `serialize_newtype_variant` using borrowed references—guaranteeing zero clones.
4. **Field-Level Helpers & Proxy Redirection**: Field-level `#[backwards_compat(...)]` emits private same-scope Serde modules (`__BcField_...`) so multiple fields of the same type can have independent chains with zero trait collisions and zero-clone serialization. `#[backwards_compat(via = ProxyType, ...)]` delegates all trait implementations directly through `ProxyType`.

---

## Upgrade Notes

- **4.x Deprecations (planned for removal in 5.0)**:
  - `#[fallible]` -> use `#[migrate(try_from)]`
  - `#[with(fn_path)]` -> use `#[migrate(with = fn_path)]`
  - `#[fallible] #[with(fn_path)]` -> use `#[migrate(try_with = fn_path)]`
- **3.x to 4.0**:
  - Concrete version keys on a type must be homogeneous (all integers or all strings; mixed integer/string keys are rejected at compile time).
  - `BackwardsCompat::TAG_FIELD` and `BackwardsCompat::CONTENT_FIELD` were replaced by `BackwardsCompat::TAGGING: Tagging`.
- **2.x to 3.0**:
  - `#[backwards_compat_via(...)]` was unified into `#[backwards_compat(via = ProxyType, ...)]`.
  - Auto-generated transitive `From` / `TryFrom` impls and the `error = ...` macro parameter were removed in favor of always-inlined migrations requiring only `core::fmt::Display`.
- **1.x to 2.0**:
  - Top-level `version = N` moved inside `versions(...)` as `N: Self` or `#[current]`.
  - Integer keys serialize as native integers instead of strings.
  - Legacy aliases (`#[try_from]`, `#[try]`, `none`, `None`, `untagged`) were replaced by `#[migrate(try_from)]` and `_`.

---

## License

Dual-licensed under either of:

- [Apache License, Version 2.0](https://www.apache.org/licenses/LICENSE-2.0)
- [MIT license](https://opensource.org/licenses/MIT)

at your option.

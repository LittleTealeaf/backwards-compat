//! Comprehensive showcase and release binary-size canary for `backwards-compat`.
//!
//! Exercises every public feature of the crate in a single runnable binary so it serves as both
//! living documentation and a realistic measure of compiled `.text` size across models, versions,
//! tagging modes, and Serde formats.

use core::fmt;
use core::hint::black_box;
use core::num::ParseIntError;

use backwards_compat::{BackwardsCompat, BackwardsCompatSerialize, Migrated, Tagging, backwards_compat};
use serde::{Deserialize, Serialize};
use thiserror::Error;

// =============================================================================
// 1. Core struct versioning & sequential infallible migrations (`From`)
// =============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
struct ServiceConfigV1 {
    name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
struct ServiceConfigV2 {
    name: String,
    port: u16,
}

impl From<ServiceConfigV1> for ServiceConfigV2 {
    fn from(v1: ServiceConfigV1) -> Self {
        Self {
            name: v1.name,
            port: 8080,
        }
    }
}

// Default tag is `"version"`. `#[current]` explicitly marks version 3 as active.
// Notice `ServiceConfig` does not need `#[derive(Serialize, Deserialize)]` or `Clone`.
#[backwards_compat(versions(1: ServiceConfigV1, 2: ServiceConfigV2, #[current] 3: Self))]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, PartialEq, Eq)]
struct ServiceConfig {
    name: String,
    port: u16,
    tls: bool,
}

impl From<ServiceConfigV2> for ServiceConfig {
    fn from(v2: ServiceConfigV2) -> Self {
        Self {
            name: v2.name,
            port: v2.port,
            tls: true,
        }
    }
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
struct CustomTagV1 {
    label: String,
}

#[backwards_compat(tag = "schema_ver", versions(1: CustomTagV1, #[current] 2: Self))]
#[derive(Debug, PartialEq, Eq)]
struct CustomTagConfig {
    label: String,
    enabled: bool,
}

impl From<CustomTagV1> for CustomTagConfig {
    fn from(v1: CustomTagV1) -> Self {
        Self {
            label: v1.label,
            enabled: true,
        }
    }
}

// Unit struct and tuple struct use adjacent tagging (`content = "..."`) because they have no
// named fields to merge an internal tag into.
#[backwards_compat(tag = "version", content = "data", versions(1: Self))]
#[derive(Debug, PartialEq, Eq)]
struct HealthPing;

#[derive(Debug, PartialEq, Eq, Deserialize)]
struct UserIdV1(u32);

#[backwards_compat(tag = "v", content = "id", versions(1: UserIdV1, 2: Self))]
#[derive(Debug, PartialEq, Eq)]
struct UserId(u64);

impl From<UserIdV1> for UserId {
    fn from(v1: UserIdV1) -> Self {
        Self(u64::from(v1.0))
    }
}

fn run_core_struct_versioning() {
    // Sequential v1 -> v2 -> v3 upgrade
    let v1_json = black_box(r#"{"version":1,"name":"gateway"}"#);
    let from_v1: ServiceConfig = serde_json::from_str(v1_json).expect("v1 ServiceConfig");
    assert_eq!(
        from_v1,
        ServiceConfig {
            name: "gateway".to_owned(),
            port: 8080,
            tls: true,
        },
        "v1 ServiceConfig must upgrade through v2 to v3"
    );

    // Serialize emits native integer tag `"version":3`
    let encoded = serde_json::to_string(black_box(&from_v1)).expect("serialize ServiceConfig");
    assert!(
        encoded.contains(r#""version":3"#),
        "serialized ServiceConfig must include version 3 tag"
    );

    // Custom tag field name
    let custom_v1: CustomTagConfig =
        serde_json::from_str(black_box(r#"{"schema_ver":1,"label":"alpha"}"#)).expect("custom tag v1");
    assert_eq!(
        custom_v1,
        CustomTagConfig {
            label: "alpha".to_owned(),
            enabled: true,
        },
        "custom tag v1 must upgrade to v2"
    );
    let custom_json = serde_json::to_string(black_box(&custom_v1)).expect("serialize CustomTagConfig");
    assert!(
        custom_json.contains(r#""schema_ver":2"#),
        "custom tag serialization must emit schema_ver:2"
    );

    // Unit struct round-trip
    let ping_json = serde_json::to_string(black_box(&HealthPing)).expect("serialize HealthPing");
    let ping_de: HealthPing = serde_json::from_str(&ping_json).expect("deserialize HealthPing");
    assert_eq!(ping_de, HealthPing, "HealthPing must round-trip cleanly");

    // Tuple struct upgrade & round-trip
    let uid: UserId = serde_json::from_str(black_box(r#"{"v":1,"id":42}"#)).expect("UserId v1");
    assert_eq!(uid, UserId(42), "UserId v1 must widen u32 to u64");
    let uid_json = serde_json::to_string(black_box(&uid)).expect("serialize UserId");
    assert_eq!(
        uid_json, r#"{"v":2,"id":42}"#,
        "UserId must serialize adjacently as v2"
    );
}

// =============================================================================
// 2. DAG transitions & all 4 migration modes
// =============================================================================

#[derive(Debug, Error, PartialEq, Eq)]
enum PipelineError {
    #[error("pipeline step count {0} exceeds limit")]
    TooManySteps(u32),
}

// A second, distinct `Display` error type to prove fallible steps need no unified error enum.
#[derive(Debug, PartialEq, Eq)]
struct ParseRateError(String);

impl fmt::Display for ParseRateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid sample rate '{}'", self.0)
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
struct PipeV1 {
    steps: u16,
}

#[derive(Debug, Deserialize)]
struct PipeV2 {
    rate_text: String,
}

#[derive(Debug, Deserialize)]
struct PipeV3 {
    steps: u32,
}

#[derive(Debug, Deserialize)]
struct PipeV4 {
    steps: u32,
    sample_rate: u32,
}

const fn upgrade_pipe_v1(v1: PipeV1) -> PipeV3 {
    PipeV3 {
        steps: v1.steps as u32 * 2,
    }
}

fn try_upgrade_pipe_v2(v2: PipeV2) -> Result<PipeV4, ParseRateError> {
    let sample_rate = v2
        .rate_text
        .parse::<u32>()
        .map_err(|_| ParseRateError(v2.rate_text))?;
    Ok(PipeV4 {
        steps: 1,
        sample_rate,
    })
}

impl TryFrom<PipeV3> for Pipeline {
    type Error = PipelineError;

    fn try_from(v3: PipeV3) -> Result<Self, Self::Error> {
        if v3.steps > 100 {
            return Err(PipelineError::TooManySteps(v3.steps));
        }
        Ok(Self {
            steps: v3.steps,
            sample_rate: 60,
        })
    }
}

impl From<PipeV4> for Pipeline {
    fn from(v4: PipeV4) -> Self {
        Self {
            steps: v4.steps,
            sample_rate: v4.sample_rate,
        }
    }
}

// Exercises all 3 DAG target forms (`=> Type`, `=> tag`, `=> Self`) and all 4 migration modes
// (`with`, `try_with`, `try_from`, `from`).
#[backwards_compat(
    tag = "version",
    versions(
        #[migrate(with = upgrade_pipe_v1)] 1: PipeV1 => PipeV3,
        #[migrate(try_with = try_upgrade_pipe_v2)] 2: PipeV2 => 4,
        #[migrate(try_from)] 3: PipeV3 => Self,
        #[migrate(from)] 4: PipeV4,
        5: Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
struct Pipeline {
    steps: u32,
    sample_rate: u32,
}

fn run_dag_and_migration_modes() {
    // v1 -> PipeV3 (with) -> Self (try_from)
    let from_v1: Pipeline =
        serde_json::from_str(black_box(r#"{"version":1,"steps":10}"#)).expect("PipeV1 ok");
    assert_eq!(
        from_v1,
        Pipeline {
            steps: 20,
            sample_rate: 60,
        },
        "v1 DAG jump through PipeV3 must succeed"
    );

    // v1 failing downstream in PipeV3::try_from
    let v1_err = serde_json::from_str::<Pipeline>(black_box(r#"{"version":1,"steps":60}"#))
        .expect_err("PipeV1 exceeding step limit must fail");
    assert!(
        v1_err.to_string().contains("exceeds limit"),
        "PipeV3 error message must propagate"
    );

    // v2 -> 4 (try_with) -> Self (from)
    let from_v2: Pipeline =
        serde_json::from_str(black_box(r#"{"version":2,"rate_text":"120"}"#)).expect("PipeV2 ok");
    assert_eq!(
        from_v2,
        Pipeline {
            steps: 1,
            sample_rate: 120,
        },
        "v2 DAG jump to v4 must parse rate_text"
    );

    // v2 failing with ParseRateError
    let v2_err = serde_json::from_str::<Pipeline>(black_box(r#"{"version":2,"rate_text":"bad"}"#))
        .expect_err("PipeV2 invalid rate must fail");
    assert!(
        v2_err.to_string().contains("invalid sample rate"),
        "ParseRateError message must propagate"
    );

    // v4 -> Self (explicit #[migrate(from)])
    let from_v4: Pipeline =
        serde_json::from_str(black_box(r#"{"version":4,"steps":5,"sample_rate":30}"#)).expect("PipeV4 ok");
    assert_eq!(
        from_v4,
        Pipeline {
            steps: 5,
            sample_rate: 30,
        },
        "v4 must convert via From"
    );
}

// =============================================================================
// 3. `enum` domain models & adjacent tagging (`content = "..."`)
// =============================================================================

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
enum AuditEventV1 {
    Heartbeat,
    Note(String),
}

#[backwards_compat(
    tag = "kind",
    content = "payload",
    versions(1: AuditEventV1, 2: Self)
)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Debug, PartialEq, Eq)]
enum AuditEvent {
    Heartbeat,
    Note(String),
    Metric { key: String, value: i64 },
}

impl From<AuditEventV1> for AuditEvent {
    fn from(v1: AuditEventV1) -> Self {
        match v1 {
            AuditEventV1::Heartbeat => Self::Heartbeat,
            AuditEventV1::Note(text) => Self::Note(text),
        }
    }
}

fn run_enum_adjacent_tagging() {
    let v1_note: AuditEvent = serde_json::from_str(black_box(r#"{"kind":1,"payload":{"Note":"boot"}}"#))
        .expect("AuditEvent v1 Note");
    assert_eq!(
        v1_note,
        AuditEvent::Note("boot".to_owned()),
        "v1 enum variant must migrate"
    );

    for event in [
        AuditEvent::Heartbeat,
        AuditEvent::Note("ready".to_owned()),
        AuditEvent::Metric {
            key: "rps".to_owned(),
            value: 4200,
        },
    ] {
        let json = serde_json::to_string(black_box(&event)).expect("serialize AuditEvent");
        assert!(
            json.contains(r#""kind":2"#) && json.contains(r#""payload":"#),
            "AuditEvent must use adjacent kind/payload fields"
        );
        let roundtrip: AuditEvent = serde_json::from_str(&json).expect("deserialize AuditEvent roundtrip");
        assert_eq!(roundtrip, event, "AuditEvent must round-trip all variants");
    }
}

// =============================================================================
// 4. External tagging (`external`) & multiple Serde formats
// =============================================================================

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct BinaryEnvelopeV1 {
    count: u16,
}

// External tagging encodes the version as a Serde enum variant, which is required by positional
// binary formats such as `postcard` that do not carry self-describing map keys.
#[backwards_compat(
    external,
    versions(
        #[serializable]
        1 | 10: BinaryEnvelopeV1,
        2: Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
struct BinaryEnvelope {
    count: u32,
    tag: String,
}

impl From<BinaryEnvelopeV1> for BinaryEnvelope {
    fn from(v1: BinaryEnvelopeV1) -> Self {
        Self {
            count: u32::from(v1.count),
            tag: "migrated".to_owned(),
        }
    }
}

impl From<&BinaryEnvelope> for BinaryEnvelopeV1 {
    fn from(e: &BinaryEnvelope) -> Self {
        Self {
            count: u16::try_from(e.count).unwrap_or(u16::MAX),
        }
    }
}

fn run_external_and_formats() {
    let env = BinaryEnvelope {
        count: 512,
        tag: "edge".to_owned(),
    };

    // Postcard binary round-trip (current v2)
    let bytes_v2 = postcard::to_allocvec(black_box(&env)).expect("postcard serialize v2");
    let dec_v2: Migrated<BinaryEnvelope> = postcard::from_bytes(&bytes_v2).expect("postcard deserialize v2");
    assert_eq!(dec_v2.source_version(), Some(2), "postcard v2 source version");
    assert!(!dec_v2.was_migrated(), "postcard v2 must not be migrated");
    assert_eq!(dec_v2.into_inner(), env, "postcard v2 round-trip");

    // Postcard binary v1 downgrade via runtime version selection -> upgrade back to v2
    let bytes_v1 = postcard::to_allocvec(black_box(&env.as_version(1))).expect("postcard serialize v1");
    let dec_v1: Migrated<BinaryEnvelope> = postcard::from_bytes(&bytes_v1).expect("postcard deserialize v1");
    assert_eq!(dec_v1.source_version(), Some(1), "postcard v1 source version");
    assert!(dec_v1.was_migrated(), "postcard v1 must be migrated");
    assert_eq!(
        dec_v1.into_inner(),
        BinaryEnvelope {
            count: 512,
            tag: "migrated".to_owned(),
        },
        "postcard v1 must upgrade cleanly"
    );

    // RON round-trip on ServiceConfig
    let svc = ServiceConfig {
        name: "ron-svc".to_owned(),
        port: 9000,
        tls: false,
    };
    let ron_str = ron::to_string(black_box(&svc)).expect("RON serialize");
    let ron_de: ServiceConfig = ron::from_str(&ron_str).expect("RON deserialize");
    assert_eq!(ron_de, svc, "RON round-trip must preserve ServiceConfig");

    // TOML round-trip on ServiceConfig
    let toml_str = toml::to_string(black_box(&svc)).expect("TOML serialize");
    let toml_de: ServiceConfig = toml::from_str(&toml_str).expect("TOML deserialize");
    assert_eq!(toml_de, svc, "TOML round-trip must preserve ServiceConfig");
}

// =============================================================================
// 5. Generics, lifetimes, const generics, and `where` clauses
// =============================================================================

#[derive(Debug, PartialEq, Eq, Deserialize)]
struct TaggedWindowV1<'a, T> {
    label: &'a str,
    value: T,
}

// In Rust, `const N: usize` is a compile-time constant generic parameter (unlike Python generics).
// Here `N` supplies the default window capacity when upgrading from v1.
#[backwards_compat(tag = "version", versions(1: TaggedWindowV1<'a, T>, 2: Self))]
#[derive(Debug, PartialEq, Eq)]
struct TaggedWindow<'a, T, const N: usize>
where
    T: fmt::Debug + Clone,
{
    label: &'a str,
    value: T,
    capacity: usize,
}

impl<'a, T, const N: usize> From<TaggedWindowV1<'a, T>> for TaggedWindow<'a, T, N>
where
    T: fmt::Debug + Clone,
{
    fn from(v1: TaggedWindowV1<'a, T>) -> Self {
        Self {
            label: v1.label,
            value: v1.value,
            capacity: N,
        }
    }
}

fn run_generics_lifetimes_const() {
    let raw_v1 = black_box(r#"{"version":1,"label":"metrics","value":77}"#);
    let win_v1: TaggedWindow<'_, u32, 16> = serde_json::from_str(raw_v1).expect("generic v1 deserialize");
    assert_eq!(
        win_v1,
        TaggedWindow {
            label: "metrics",
            value: 77,
            capacity: 16,
        },
        "const generic N must populate upgraded capacity"
    );

    let encoded = serde_json::to_string(black_box(&win_v1)).expect("generic serialize");
    let win_v2: TaggedWindow<'_, u32, 16> = serde_json::from_str(&encoded).expect("generic v2 deserialize");
    assert_eq!(win_v2, win_v1, "generic TaggedWindow must round-trip");
}

// =============================================================================
// 6. Field-level versioning (standalone, combined container, enum variants)
// =============================================================================

#[allow(
    clippy::needless_pass_by_value,
    reason = "backwards_compat try_with converter takes the deserialized String by value"
)]
fn parse_port(s: String) -> Result<u16, ParseIntError> {
    s.parse()
}

const fn u8_to_bool(n: u8) -> bool {
    n != 0
}

// 6a. Standalone unversioned container with field-level versioning
#[backwards_compat]
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct AppSettings {
    name: String,
    // Default adjacent tagging: {"version": 2, "data": 8080}
    #[backwards_compat(versions(
        #[migrate(try_with = parse_port)] 1: String,
        2: Self,
    ))]
    port: u16,
    // Custom tag & content: {"v": 2, "val": true}
    #[backwards_compat(
        tag = "v",
        content = "val",
        versions(
            #[migrate(with = u8_to_bool)] 1: u8,
            2: Self,
        )
    )]
    enabled: bool,
}

// 6b. Combined container-level versioning + inner field-level versioning
#[derive(Debug, Deserialize)]
struct ClusterNodeV1 {
    host: String,
    port: u16,
}

#[backwards_compat(tag = "schema", versions(1: ClusterNodeV1, 2: Self))]
#[derive(Debug, PartialEq, Eq)]
struct ClusterNode {
    host: String,
    #[backwards_compat(versions(
        #[migrate(with = u32::from)] 1: u16,
        2: Self,
    ))]
    port: u32,
}

impl From<ClusterNodeV1> for ClusterNode {
    fn from(v1: ClusterNodeV1) -> Self {
        Self {
            host: v1.host,
            port: u32::from(v1.port),
        }
    }
}

// 6c. Enum variant field-level versioning (tuple and struct variants)
#[backwards_compat]
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
enum UiAction {
    Idle,
    Move(
        #[backwards_compat(versions(
            #[migrate(with = u32::from)] 1: u16,
            2: Self,
        ))]
        u32,
        i32,
    ),
    Resize {
        #[backwards_compat(versions(
            #[migrate(with = u32::from)] 1: u16,
            2: Self,
        ))]
        width: u32,
        height: u32,
    },
}

fn run_field_level_versioning() {
    // 6a. Standalone container
    let legacy_settings =
        black_box(r#"{"name":"billing","port":{"version":1,"data":"8080"},"enabled":{"v":1,"val":1}}"#);
    let settings: AppSettings = serde_json::from_str(legacy_settings).expect("AppSettings field migration");
    assert_eq!(
        settings,
        AppSettings {
            name: "billing".to_owned(),
            port: 8080,
            enabled: true,
        },
        "AppSettings fields must migrate independently"
    );
    let settings_json = serde_json::to_string(black_box(&settings)).expect("AppSettings serialize");
    assert!(
        settings_json.contains(r#""port":{"version":2,"data":8080}"#)
            && settings_json.contains(r#""enabled":{"v":2,"val":true}"#),
        "AppSettings must serialize fields with default and custom tag/content"
    );

    // 6b. Combined outer + inner field versioning
    let from_outer_v1: ClusterNode =
        serde_json::from_str(black_box(r#"{"schema":1,"host":"db","port":5432}"#))
            .expect("ClusterNode outer v1");
    let from_inner_v1: ClusterNode = serde_json::from_str(black_box(
        r#"{"schema":2,"host":"db","port":{"version":1,"data":5432}}"#,
    ))
    .expect("ClusterNode outer v2 + inner v1");
    assert_eq!(
        from_outer_v1, from_inner_v1,
        "outer v1 and outer v2 + inner v1 must yield identical ClusterNode"
    );

    // 6c. Enum variant field-level versioning
    let moved: UiAction = serde_json::from_str(black_box(r#"{"Move":[{"version":1,"data":12},-5]}"#))
        .expect("UiAction Move v1");
    assert_eq!(
        moved,
        UiAction::Move(12, -5),
        "UiAction tuple variant field must migrate"
    );
    let resized: UiAction = serde_json::from_str(black_box(
        r#"{"Resize":{"width":{"version":1,"data":640},"height":480}}"#,
    ))
    .expect("UiAction Resize v1");
    assert_eq!(
        resized,
        UiAction::Resize {
            width: 640,
            height: 480,
        },
        "UiAction struct variant field must migrate"
    );
    let idle_json = serde_json::to_string(black_box(&UiAction::Idle)).expect("UiAction Idle");
    assert_eq!(
        serde_json::from_str::<UiAction>(&idle_json).expect("UiAction Idle de"),
        UiAction::Idle,
        "UiAction unit variant must round-trip"
    );
}

// =============================================================================
// 7. Proxy redirection (`#[backwards_compat(via = ...)]`)
// =============================================================================

#[derive(Debug, Deserialize)]
struct TournamentWireV1 {
    title: String,
}

#[backwards_compat(tag = "version", versions(1: TournamentWireV1, 2: Self))]
#[derive(Debug, PartialEq, Eq)]
struct TournamentWire {
    title: String,
    max_players: u32,
}

impl From<TournamentWireV1> for TournamentWire {
    fn from(v1: TournamentWireV1) -> Self {
        Self {
            title: v1.title,
            max_players: 16,
        }
    }
}

// 7a. Infallible proxy with zero-clone `From<&Self>` (Tournament does not derive `Clone`)
#[backwards_compat(via = TournamentWire)]
#[derive(Debug, PartialEq, Eq)]
struct Tournament {
    title: String,
    max_players: u32,
}

impl From<TournamentWire> for Tournament {
    fn from(w: TournamentWire) -> Self {
        Self {
            title: w.title,
            max_players: w.max_players,
        }
    }
}

impl From<&Tournament> for TournamentWire {
    fn from(t: &Tournament) -> Self {
        Self {
            title: t.title.clone(),
            max_players: t.max_players,
        }
    }
}

// 7b. Fallible & custom-function proxy redirections
#[backwards_compat(tag = "version", versions(1: Self))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PortWire {
    port: u32,
}

fn decode_port(w: PortWire) -> Result<ValidPort, &'static str> {
    let port = u16::try_from(w.port).map_err(|_| "port out of range")?;
    if port == 0 {
        return Err("port cannot be zero");
    }
    Ok(ValidPort(port))
}

const fn encode_port(p: &ValidPort) -> PortWire {
    PortWire { port: p.0 as u32 }
}

#[backwards_compat(via = PortWire, try_from = decode_port, to = encode_port)]
#[derive(Debug, PartialEq, Eq)]
struct ValidPort(u16);

#[backwards_compat(via = PortWire, fallible)]
#[derive(Debug, PartialEq, Eq)]
struct StrictPort(u32);

impl TryFrom<PortWire> for StrictPort {
    type Error = &'static str;

    fn try_from(w: PortWire) -> Result<Self, Self::Error> {
        if w.port == 0 {
            return Err("strict port cannot be zero");
        }
        Ok(Self(w.port))
    }
}

impl TryFrom<&StrictPort> for PortWire {
    type Error = &'static str;

    fn try_from(p: &StrictPort) -> Result<Self, Self::Error> {
        if p.0 > u32::from(u16::MAX) {
            return Err("strict port exceeds u16");
        }
        Ok(Self { port: p.0 })
    }
}

#[backwards_compat(via = PortWire, try_from)]
#[derive(Debug, PartialEq, Eq)]
struct CheckedReadPort(u16);

impl TryFrom<PortWire> for CheckedReadPort {
    type Error = &'static str;

    fn try_from(w: PortWire) -> Result<Self, Self::Error> {
        u16::try_from(w.port).map(Self).map_err(|_| "read port overflow")
    }
}

impl From<&CheckedReadPort> for PortWire {
    fn from(p: &CheckedReadPort) -> Self {
        Self { port: u32::from(p.0) }
    }
}

#[backwards_compat(via = PortWire, try_into)]
#[derive(Debug, PartialEq, Eq)]
struct CheckedWritePort(u32);

impl From<PortWire> for CheckedWritePort {
    fn from(w: PortWire) -> Self {
        Self(w.port)
    }
}

impl TryFrom<&CheckedWritePort> for PortWire {
    type Error = &'static str;

    fn try_from(p: &CheckedWritePort) -> Result<Self, Self::Error> {
        if p.0 == 0 {
            return Err("write port cannot be zero");
        }
        Ok(Self { port: p.0 })
    }
}

fn run_proxy_redirection() {
    // 7a. Infallible proxy inherits BackwardsCompat & Migrated<T>
    assert_eq!(
        Tournament::CURRENT_VERSION,
        2,
        "via proxy must inherit CURRENT_VERSION"
    );
    let mig: Migrated<Tournament> = serde_json::from_str(black_box(r#"{"version":1,"title":"Spring Cup"}"#))
        .expect("Tournament v1 via proxy");
    assert!(mig.was_migrated(), "Tournament v1 must report migrated");
    let tourney = mig.into_inner();
    assert_eq!(
        tourney,
        Tournament {
            title: "Spring Cup".to_owned(),
            max_players: 16,
        },
        "Tournament v1 must upgrade via proxy"
    );
    let tourney_json = serde_json::to_string(black_box(&tourney)).expect("Tournament ser");
    assert!(
        tourney_json.contains(r#""version":2"#),
        "Tournament must serialize via proxy at v2"
    );

    // 7b. Custom `try_from = fn, to = fn`
    let vp: ValidPort =
        serde_json::from_str(black_box(r#"{"version":1,"port":8080}"#)).expect("ValidPort ok");
    assert_eq!(vp, ValidPort(8080), "ValidPort must decode");
    let vp_json = serde_json::to_string(black_box(&vp)).expect("ValidPort ser");
    assert_eq!(
        vp_json, r#"{"version":1,"port":8080}"#,
        "ValidPort must encode via custom fn"
    );
    let _ = serde_json::from_str::<ValidPort>(black_box(r#"{"version":1,"port":0}"#))
        .expect_err("ValidPort must reject zero");

    // 7c. `fallible` shorthand
    let sp: StrictPort =
        serde_json::from_str(black_box(r#"{"version":1,"port":443}"#)).expect("StrictPort ok");
    let sp_json = serde_json::to_string(black_box(&sp)).expect("StrictPort ser");
    assert_eq!(
        sp_json, r#"{"version":1,"port":443}"#,
        "StrictPort must serialize"
    );
    let _ = serde_json::to_string(black_box(&StrictPort(70_000)))
        .expect_err("StrictPort must reject overflow on serialize");

    // 7d. `try_from` and `try_into`
    let crp: CheckedReadPort =
        serde_json::from_str(black_box(r#"{"version":1,"port":80}"#)).expect("CheckedReadPort ok");
    assert_eq!(crp, CheckedReadPort(80), "CheckedReadPort must decode");
    let _ = serde_json::to_string(black_box(&crp)).expect("CheckedReadPort ser");

    let cwp: CheckedWritePort =
        serde_json::from_str(black_box(r#"{"version":1,"port":80}"#)).expect("CheckedWritePort ok");
    let _ = serde_json::to_string(black_box(&cwp)).expect("CheckedWritePort ser ok");
    let _ = serde_json::to_string(black_box(&CheckedWritePort(0)))
        .expect_err("CheckedWritePort must reject zero on serialize");
}

// =============================================================================
// 8. String tags & inline `|` tag aliases
// =============================================================================

#[derive(Debug, Deserialize)]
struct StringRecordV1 {
    id: u64,
}

#[backwards_compat(
    tag = "version",
    versions(
        "1.0" | "v1": StringRecordV1,
        "2.0" | "v2": Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
struct StringRecord {
    id: u64,
    note: String,
}

impl From<StringRecordV1> for StringRecord {
    fn from(v1: StringRecordV1) -> Self {
        Self {
            id: v1.id,
            note: "upgraded".to_owned(),
        }
    }
}

#[derive(Debug, Deserialize)]
struct CombinedAliasV1 {
    key: String,
}

#[backwards_compat(
    tag = "version",
    versions(
        _ | 1 | 10: CombinedAliasV1,
        2: Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
struct CombinedAliasConfig {
    key: String,
    retries: u8,
}

impl From<CombinedAliasV1> for CombinedAliasConfig {
    fn from(v1: CombinedAliasV1) -> Self {
        Self {
            key: v1.key,
            retries: 3,
        }
    }
}

fn run_string_tags_and_aliases() {
    for raw in [r#"{"version":"1.0","id":7}"#, r#"{"version":"v1","id":7}"#] {
        let rec: StringRecord = serde_json::from_str(black_box(raw)).expect("string alias v1");
        assert_eq!(
            rec,
            StringRecord {
                id: 7,
                note: "upgraded".to_owned(),
            },
            "string tag aliases must both migrate to StringRecord"
        );
    }

    let current: StringRecord =
        serde_json::from_str(black_box(r#"{"version":"v2","id":9,"note":"ok"}"#)).expect("string alias v2");
    let encoded = serde_json::to_string(black_box(&current)).expect("StringRecord ser");
    assert!(
        encoded.contains(r#""version":"2.0""#),
        "StringRecord must serialize with primary string tag 2.0"
    );

    // Combined `_ | 1 | 10`
    for raw in [
        r#"{"key":"k"}"#,
        r#"{"version":1,"key":"k"}"#,
        r#"{"version":10,"key":"k"}"#,
    ] {
        let cfg: CombinedAliasConfig = serde_json::from_str(black_box(raw)).expect("combined alias");
        assert_eq!(
            cfg,
            CombinedAliasConfig {
                key: "k".to_owned(),
                retries: 3,
            },
            "combined _ | 1 | 10 must all upgrade identically"
        );
    }
}

// =============================================================================
// 9. Unversioned (`_`) schemas (single `_`, multiple `_`, and `1 | _: Self`)
// =============================================================================

#[derive(Debug, Deserialize)]
struct MultiLegacyV0 {
    name: String,
}

#[derive(Debug, Deserialize)]
struct MultiLegacyV1 {
    name: String,
    host: String,
}

impl From<MultiLegacyV0> for MultiLegacyV1 {
    fn from(v0: MultiLegacyV0) -> Self {
        Self {
            name: v0.name,
            host: "localhost".to_owned(),
        }
    }
}

impl From<MultiLegacyV1> for MultiUntaggedConfig {
    fn from(v1: MultiLegacyV1) -> Self {
        Self {
            name: v1.name,
            host: v1.host,
            port: 8080,
        }
    }
}

// Two unversioned (`_`) entries tried in declaration order: more specific `MultiLegacyV1` first,
// then `MultiLegacyV0` fallback.
#[backwards_compat(
    tag = "version",
    versions(
        _ | 1: MultiLegacyV1 => Self,
        _: MultiLegacyV0 => 1,
        2: Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
struct MultiUntaggedConfig {
    name: String,
    host: String,
    port: u16,
}

// `1 | _: Self` accepts both tagged v1 and untagged current payloads.
#[backwards_compat(tag = "version", versions(1 | _: Self))]
#[derive(Debug, PartialEq, Eq)]
struct SelfUntaggedConfig {
    title: String,
}

fn run_unversioned_schemas() {
    let from_v1_untagged: Migrated<MultiUntaggedConfig> =
        serde_json::from_str(black_box(r#"{"name":"app","host":"db.internal"}"#)).expect("multi untagged v1");
    assert!(
        from_v1_untagged.is_untagged(),
        "untagged v1 payload must report is_untagged()"
    );
    assert_eq!(
        from_v1_untagged.into_inner(),
        MultiUntaggedConfig {
            name: "app".to_owned(),
            host: "db.internal".to_owned(),
            port: 8080,
        },
        "first untagged schema must match payload with host"
    );

    let from_v0_untagged: Migrated<MultiUntaggedConfig> =
        serde_json::from_str(black_box(r#"{"name":"app"}"#)).expect("multi untagged v0");
    assert!(
        from_v0_untagged.is_untagged(),
        "untagged v0 payload must report is_untagged()"
    );
    assert_eq!(
        from_v0_untagged.into_inner(),
        MultiUntaggedConfig {
            name: "app".to_owned(),
            host: "localhost".to_owned(),
            port: 8080,
        },
        "second untagged schema must catch minimal payload"
    );

    let self_untagged: Migrated<SelfUntaggedConfig> =
        serde_json::from_str(black_box(r#"{"title":"hello"}"#)).expect("Self untagged");
    assert!(
        self_untagged.is_untagged(),
        "1 | _: Self untagged payload must report is_untagged()"
    );
    assert_eq!(
        self_untagged.into_inner(),
        SelfUntaggedConfig {
            title: "hello".to_owned(),
        },
        "1 | _: Self must decode untagged payload"
    );
}

// =============================================================================
// 10. Metadata, `Migrated<T>`, rolling deploys (`#[serialize]`), and
//     runtime version selection (`#[serializable]` / `BackwardsCompatSerialize`)
// =============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct DocV1 {
    title: String,
}

fn downgrade_doc_v1(doc: &RollingWith) -> DocV1 {
    DocV1 {
        title: doc.title.clone(),
    }
}

fn try_downgrade_doc_v1(doc: &RollingTryWith) -> Result<DocV1, &'static str> {
    if doc.title.is_empty() {
        return Err("title cannot be empty");
    }
    Ok(DocV1 {
        title: doc.title.clone(),
    })
}

// 10a. Rolling deploy: `#[serialize(into)]`
#[backwards_compat(
    tag = "version",
    versions(
        #[serialize(into)] 1: DocV1,
        #[current] 2: Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
struct RollingInto {
    title: String,
    rev: u32,
}

impl From<DocV1> for RollingInto {
    fn from(v1: DocV1) -> Self {
        Self {
            title: v1.title,
            rev: 1,
        }
    }
}

impl From<&RollingInto> for DocV1 {
    fn from(doc: &RollingInto) -> Self {
        Self {
            title: doc.title.clone(),
        }
    }
}

// 10b. Rolling deploy: `#[serialize(try_into)]`
#[backwards_compat(
    tag = "version",
    versions(
        #[serialize(try_into)] 1: DocV1,
        #[current] 2: Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
struct RollingTryInto {
    title: String,
    rev: u32,
}

impl From<DocV1> for RollingTryInto {
    fn from(v1: DocV1) -> Self {
        Self {
            title: v1.title,
            rev: 1,
        }
    }
}

impl TryFrom<&RollingTryInto> for DocV1 {
    type Error = &'static str;

    fn try_from(doc: &RollingTryInto) -> Result<Self, Self::Error> {
        if doc.title.is_empty() {
            return Err("empty title cannot be downgraded");
        }
        Ok(Self {
            title: doc.title.clone(),
        })
    }
}

// 10c. Rolling deploy: `#[serialize(with = fn_path)]`
#[backwards_compat(
    tag = "version",
    versions(
        #[serialize(with = downgrade_doc_v1)] 1: DocV1,
        #[current] 2: Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
struct RollingWith {
    title: String,
    rev: u32,
}

impl From<DocV1> for RollingWith {
    fn from(v1: DocV1) -> Self {
        Self {
            title: v1.title,
            rev: 1,
        }
    }
}

// 10d. Rolling deploy: `#[serialize(try_with = fn_path)]`
#[backwards_compat(
    tag = "version",
    versions(
        #[serialize(try_with = try_downgrade_doc_v1)] 1: DocV1,
        #[current] 2: Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
struct RollingTryWith {
    title: String,
    rev: u32,
}

impl From<DocV1> for RollingTryWith {
    fn from(v1: DocV1) -> Self {
        Self {
            title: v1.title,
            rev: 1,
        }
    }
}

// 10e. Runtime version selection exercising all 4 `#[serializable(...)]` modes
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CatalogItemV1 {
    label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CatalogItemV2 {
    label: String,
    weight: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CatalogItemV3 {
    label: String,
    weight: u32,
    sku: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CatalogItemV4 {
    label: String,
    weight: u32,
    sku: String,
    active: bool,
}

impl From<CatalogItemV1> for CatalogItemV2 {
    fn from(v1: CatalogItemV1) -> Self {
        Self {
            label: v1.label,
            weight: 1,
        }
    }
}

impl From<CatalogItemV2> for CatalogItemV3 {
    fn from(v2: CatalogItemV2) -> Self {
        Self {
            label: v2.label,
            weight: v2.weight,
            sku: "SKU-0".to_owned(),
        }
    }
}

impl From<CatalogItemV3> for CatalogItemV4 {
    fn from(v3: CatalogItemV3) -> Self {
        Self {
            label: v3.label,
            weight: v3.weight,
            sku: v3.sku,
            active: true,
        }
    }
}

impl From<CatalogItemV4> for CatalogItem {
    fn from(v4: CatalogItemV4) -> Self {
        Self {
            label: v4.label,
            weight: v4.weight,
            sku: v4.sku,
            active: v4.active,
            featured: false,
        }
    }
}

impl From<&CatalogItem> for CatalogItemV1 {
    fn from(item: &CatalogItem) -> Self {
        Self {
            label: item.label.clone(),
        }
    }
}

impl TryFrom<&CatalogItem> for CatalogItemV2 {
    type Error = &'static str;

    fn try_from(item: &CatalogItem) -> Result<Self, Self::Error> {
        if item.weight == 0 {
            return Err("zero weight cannot be serialized as v2");
        }
        Ok(Self {
            label: item.label.clone(),
            weight: item.weight,
        })
    }
}

fn item_to_v3(item: &CatalogItem) -> CatalogItemV3 {
    CatalogItemV3 {
        label: item.label.clone(),
        weight: item.weight,
        sku: item.sku.clone(),
    }
}

fn item_try_to_v4(item: &CatalogItem) -> Result<CatalogItemV4, &'static str> {
    if !item.active {
        return Err("inactive item cannot be serialized as v4");
    }
    Ok(CatalogItemV4 {
        label: item.label.clone(),
        weight: item.weight,
        sku: item.sku.clone(),
        active: item.active,
    })
}

#[backwards_compat(
    tag = "version",
    versions(
        #[serializable(into)] 1: CatalogItemV1,
        #[serializable(try_into)] 2: CatalogItemV2,
        #[serializable(with = item_to_v3)] 3: CatalogItemV3,
        #[serializable(try_with = item_try_to_v4)] 4: CatalogItemV4,
        5: Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
struct CatalogItem {
    label: String,
    weight: u32,
    sku: String,
    active: bool,
    featured: bool,
}

fn run_metadata_migrated_rolling_and_serializable() {
    // Metadata inspection across tagging modes
    assert_eq!(ServiceConfig::CURRENT_VERSION, 3, "ServiceConfig CURRENT_VERSION");
    assert_eq!(
        ServiceConfig::SERIALIZE_VERSION,
        3,
        "ServiceConfig SERIALIZE_VERSION"
    );
    assert_eq!(
        ServiceConfig::SUPPORTED_VERSIONS,
        &[1, 2, 3],
        "ServiceConfig SUPPORTED_VERSIONS"
    );
    const {
        assert!(
            !ServiceConfig::ACCEPTS_UNTAGGED,
            "ServiceConfig must not accept untagged"
        );
    }
    assert_eq!(
        ServiceConfig::TAGGING,
        Tagging::Internal { tag: "version" },
        "ServiceConfig internal tagging"
    );
    assert_eq!(
        AuditEvent::TAGGING,
        Tagging::Adjacent {
            tag: "kind",
            content: "payload",
        },
        "AuditEvent adjacent tagging"
    );
    assert_eq!(
        BinaryEnvelope::TAGGING,
        Tagging::External,
        "BinaryEnvelope external tagging"
    );
    const {
        assert!(
            MultiUntaggedConfig::ACCEPTS_UNTAGGED,
            "MultiUntaggedConfig must accept untagged"
        );
    }

    // Migrated<T> API: was_migrated, is_untagged, source_version, Deref, DerefMut, AsRef, map, into_inner
    let mut mig: Migrated<ServiceConfig> =
        serde_json::from_str(black_box(r#"{"version":1,"name":"api"}"#)).expect("Migrated<ServiceConfig> v1");
    assert!(mig.was_migrated(), "v1 payload must report was_migrated");
    assert!(!mig.is_untagged(), "v1 payload must not report is_untagged");
    assert_eq!(mig.source_version(), Some(1), "v1 source_version");
    assert_eq!(mig.name, "api", "Deref exposes inner fields");
    assert_eq!(mig.as_ref().port, 8080, "AsRef exposes inner reference");
    mig.port = 9090; // DerefMut mutation
    let mapped = mig.map(|mut cfg| {
        cfg.name = cfg.name.to_uppercase();
        cfg
    });
    assert_eq!(
        mapped.source_version(),
        Some(1),
        "map must preserve source_version"
    );
    assert_eq!(
        mapped.into_inner(),
        ServiceConfig {
            name: "API".to_owned(),
            port: 9090,
            tls: true,
        },
        "into_inner returns transformed value"
    );

    // Rolling deploys (#[serialize(...)])
    assert_eq!(RollingInto::CURRENT_VERSION, 2, "RollingInto current");
    assert_eq!(RollingInto::SERIALIZE_VERSION, 1, "RollingInto serialize");
    let r_into = serde_json::to_string(black_box(&RollingInto {
        title: "doc".to_owned(),
        rev: 4,
    }))
    .expect("RollingInto ser");
    assert_eq!(
        r_into, r#"{"version":1,"title":"doc"}"#,
        "RollingInto must emit v1"
    );

    let r_try_into = serde_json::to_string(black_box(&RollingTryInto {
        title: "doc".to_owned(),
        rev: 4,
    }))
    .expect("RollingTryInto ser ok");
    assert_eq!(
        r_try_into, r#"{"version":1,"title":"doc"}"#,
        "RollingTryInto must emit v1"
    );
    let _ = serde_json::to_string(black_box(&RollingTryInto {
        title: String::new(),
        rev: 4,
    }))
    .expect_err("RollingTryInto must fail on empty title");

    let r_with = serde_json::to_string(black_box(&RollingWith {
        title: "doc".to_owned(),
        rev: 4,
    }))
    .expect("RollingWith ser");
    assert_eq!(
        r_with, r#"{"version":1,"title":"doc"}"#,
        "RollingWith must emit v1"
    );

    let r_try_with = serde_json::to_string(black_box(&RollingTryWith {
        title: "doc".to_owned(),
        rev: 4,
    }))
    .expect("RollingTryWith ser ok");
    assert_eq!(
        r_try_with, r#"{"version":1,"title":"doc"}"#,
        "RollingTryWith must emit v1"
    );
    let _ = serde_json::to_string(black_box(&RollingTryWith {
        title: String::new(),
        rev: 4,
    }))
    .expect_err("RollingTryWith must fail on empty title");

    // Runtime version selection (#[serializable(...)])
    assert_eq!(
        CatalogItem::SERIALIZABLE_VERSIONS,
        &[1, 2, 3, 4, 5],
        "CatalogItem SERIALIZABLE_VERSIONS"
    );
    let item = CatalogItem {
        label: "widget".to_owned(),
        weight: 5,
        sku: "W-5".to_owned(),
        active: true,
        featured: true,
    };

    for (ver, expected_tag) in [
        (1, r#""version":1"#),
        (2, r#""version":2"#),
        (3, r#""version":3"#),
        (4, r#""version":4"#),
        (5, r#""version":5"#),
    ] {
        let json = serde_json::to_string(black_box(&item.as_version(ver))).expect("CatalogItem as_version");
        assert!(
            json.contains(expected_tag),
            "as_version must emit requested version tag"
        );
    }

    // Direct `serialize_as_version` call with a Serde `Serializer`
    let mut buf = Vec::new();
    let mut ser = serde_json::Serializer::new(&mut buf);
    black_box(&item)
        .serialize_as_version(2, &mut ser)
        .expect("direct serialize_as_version");
    let direct_json = String::from_utf8(buf).expect("valid utf-8");
    assert_eq!(
        direct_json, r#"{"version":2,"label":"widget","weight":5}"#,
        "direct serialize_as_version must match v2 wire format"
    );

    // Unsupported version fails at runtime
    let _ = serde_json::to_string(black_box(&item.as_version(99)))
        .expect_err("unsupported runtime version must error");
}

// =============================================================================
// 11. One-way toggles (`serialize = false` / `deserialize = false`)
// =============================================================================

// Only implements `Deserialize` (not `Serialize`).
#[derive(Debug, PartialEq, Eq, Deserialize)]
struct IncomingToken(String);

#[derive(Debug, Deserialize)]
struct IncomingRequestV1 {
    token: IncomingToken,
}

#[backwards_compat(serialize = false, versions(1: IncomingRequestV1, 2: Self))]
#[derive(Debug, PartialEq, Eq)]
struct IncomingRequest {
    token: IncomingToken,
    retries: u8,
}

impl From<IncomingRequestV1> for IncomingRequest {
    fn from(v1: IncomingRequestV1) -> Self {
        Self {
            token: v1.token,
            retries: 3,
        }
    }
}

// Only implements `Serialize` (not `Deserialize`).
#[derive(Debug, PartialEq, Eq, Serialize)]
struct OutgoingMetric(u64);

#[backwards_compat(deserialize = false, versions(1: Self))]
#[derive(Debug, PartialEq, Eq)]
struct OutgoingTelemetry {
    latency_ms: OutgoingMetric,
}

fn run_one_way_toggles() {
    let req: IncomingRequest =
        serde_json::from_str(black_box(r#"{"version":1,"token":"tok_123"}"#)).expect("IncomingRequest v1");
    assert_eq!(
        req,
        IncomingRequest {
            token: IncomingToken("tok_123".to_owned()),
            retries: 3,
        },
        "serialize = false model must deserialize and migrate"
    );

    let event = OutgoingTelemetry {
        latency_ms: OutgoingMetric(42),
    };
    let json = serde_json::to_string(black_box(&event)).expect("OutgoingTelemetry ser");
    assert_eq!(
        json, r#"{"version":1,"latency_ms":42}"#,
        "deserialize = false model must serialize with version tag"
    );
}

// =============================================================================
// 12. Feature-gated versions (`#[cfg(feature = "schemars")]`)
// =============================================================================

#[cfg(feature = "schemars")]
#[derive(Debug, Deserialize)]
struct FeatureGatedV1 {
    title: String,
}

#[backwards_compat(
    tag = "version",
    versions(
        #[cfg(feature = "schemars")]
        1: FeatureGatedV1,
        2: Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
struct FeatureGatedDoc {
    title: String,
    revision: u32,
}

#[cfg(feature = "schemars")]
impl From<FeatureGatedV1> for FeatureGatedDoc {
    fn from(v1: FeatureGatedV1) -> Self {
        Self {
            title: v1.title,
            revision: 1,
        }
    }
}

fn run_feature_gated_versions() {
    let raw_v1 = black_box(r#"{"version":1,"title":"gated"}"#);

    #[cfg(feature = "schemars")]
    {
        let doc: FeatureGatedDoc =
            serde_json::from_str(raw_v1).expect("feature-gated v1 active under schemars");
        assert_eq!(
            doc,
            FeatureGatedDoc {
                title: "gated".to_owned(),
                revision: 1,
            },
            "feature-gated v1 must upgrade when feature is enabled"
        );
    }

    #[cfg(not(feature = "schemars"))]
    {
        let _ = serde_json::from_str::<FeatureGatedDoc>(raw_v1)
            .expect_err("feature-gated v1 must be rejected when feature is disabled");
    }

    let v2: FeatureGatedDoc = serde_json::from_str(black_box(r#"{"version":2,"title":"cur","revision":5}"#))
        .expect("FeatureGatedDoc v2");
    let encoded = serde_json::to_string(black_box(&v2)).expect("FeatureGatedDoc ser");
    assert!(
        encoded.contains(r#""version":2"#),
        "FeatureGatedDoc must serialize at v2"
    );
}

// =============================================================================
// 13. Streaming (tag-first) vs out-of-order (prefix-buffered) deserialization
// =============================================================================

fn run_streaming_vs_out_of_order() {
    // Fast path: version tag appears first, streaming directly into the matched deserializer.
    let tag_first = black_box(r#"{"version":3,"name":"edge","port":443,"tls":true}"#);
    // Slow path: payload fields appear before the tag, buffering only the prefix.
    let tag_last = black_box(r#"{"name":"edge","tls":true,"port":443,"version":3}"#);

    let fast: ServiceConfig = serde_json::from_str(tag_first).expect("tag-first deserialize");
    let slow: ServiceConfig = serde_json::from_str(tag_last).expect("out-of-order deserialize");
    assert_eq!(
        fast, slow,
        "streaming fast path and out-of-order slow path must match"
    );

    let v1_out_of_order: ServiceConfig =
        serde_json::from_str(black_box(r#"{"name":"legacy","version":1}"#)).expect("out-of-order v1 upgrade");
    assert_eq!(
        v1_out_of_order.port, 8080,
        "out-of-order v1 payload must still upgrade"
    );
}

// =============================================================================
// 14. Optional `schemars` JSON Schema integration
// =============================================================================

#[cfg(feature = "schemars")]
fn run_schemars_integration() {
    let svc_schema = schemars::schema_for!(ServiceConfig);
    let svc_json = serde_json::to_string(black_box(&svc_schema)).expect("serialize ServiceConfig schema");
    assert!(
        svc_json.contains("oneOf"),
        "versioned ServiceConfig schema must contain oneOf"
    );

    let migrated_schema = schemars::schema_for!(Migrated<ServiceConfig>);
    let migrated_json =
        serde_json::to_string(black_box(&migrated_schema)).expect("serialize Migrated<ServiceConfig> schema");
    assert!(
        migrated_json.contains("oneOf"),
        "Migrated<ServiceConfig> schema must mirror ServiceConfig oneOf"
    );

    let enum_schema = schemars::schema_for!(AuditEvent);
    let enum_json = serde_json::to_string(black_box(&enum_schema)).expect("serialize AuditEvent schema");
    assert!(
        enum_json.contains("oneOf"),
        "adjacently tagged AuditEvent schema must contain oneOf"
    );
}

#[cfg(not(feature = "schemars"))]
const fn run_schemars_integration() {}

// =============================================================================
// 15. Same-type migrations (`Self` -> `Self` and field-level same-type)
// =============================================================================

#[derive(Debug, Error, PartialEq, Eq)]
enum QuotaMigrationError {
    #[error("quota limit {0} must be positive")]
    NonPositiveLimit(u32),
}

const fn scale_quota_v1(mut cfg: QuotaConfig) -> QuotaConfig {
    cfg.limit = cfg.limit.saturating_mul(10);
    cfg.steps += 1;
    cfg
}

const fn validate_quota_v2(mut cfg: QuotaConfig) -> Result<QuotaConfig, QuotaMigrationError> {
    if cfg.limit == 0 {
        return Err(QuotaMigrationError::NonPositiveLimit(cfg.limit));
    }
    cfg.limit += 5;
    cfg.steps += 1;
    Ok(cfg)
}

const fn normalize_quota_v3(mut cfg: QuotaConfig) -> QuotaConfig {
    cfg.limit *= 2;
    cfg.steps += 1;
    cfg
}

// Same-type container migrations: the wire layout of `QuotaConfig` is unchanged, while
// semantic values transform through sequential (`1 -> 2`), explicit tag (`2 => 3`),
// pipe-aliased (`3 | 30 => Self`), and current (`4: Self`) entries.
#[backwards_compat(
    tag = "version",
    versions(
        #[migrate(with = scale_quota_v1)] 1: Self,
        #[migrate(try_with = validate_quota_v2)] 2: Self => 3,
        #[migrate(with = normalize_quota_v3)] 3 | 30: Self => Self,
        #[current] 4: Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
struct QuotaConfig {
    limit: u32,
    steps: u8,
}

const fn seconds_to_millis(seconds: u64) -> u64 {
    seconds.saturating_mul(1_000)
}

// Field-level same-type migration: v1 stored seconds (`u64`), v2 stores milliseconds (`u64`).
#[backwards_compat]
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct TimeoutPolicy {
    #[backwards_compat(versions(
        #[migrate(with = seconds_to_millis)] 1: u64,
        2: Self,
    ))]
    timeout_ms: u64,
}

fn run_same_type_migrations() {
    // v1 -> v2 (with) -> v3 (try_with) -> v4 (with)
    let from_v1: QuotaConfig =
        serde_json::from_str(black_box(r#"{"version":1,"limit":2,"steps":0}"#)).expect("QuotaConfig v1 ok");
    assert_eq!(
        black_box(&from_v1),
        &QuotaConfig { limit: 50, steps: 3 },
        "v1 same-type chain must run v1 -> v2 -> v3 -> v4"
    );

    // v1 failing downstream in v2's try_with validator
    let v1_err = serde_json::from_str::<QuotaConfig>(black_box(r#"{"version":1,"limit":0,"steps":0}"#))
        .expect_err("QuotaConfig v1 with zero limit must fail in v2");
    assert!(
        black_box(v1_err.to_string()).contains("must be positive"),
        "v2 try_with error must propagate from v1 chain"
    );

    // v2 -> 3 (try_with) -> Self (with)
    let from_v2: QuotaConfig =
        serde_json::from_str(black_box(r#"{"version":2,"limit":10,"steps":0}"#)).expect("QuotaConfig v2 ok");
    assert_eq!(
        black_box(&from_v2),
        &QuotaConfig { limit: 30, steps: 2 },
        "v2 same-type jump to v3 must reach v4"
    );

    // v2 failing directly in try_with
    let v2_err = serde_json::from_str::<QuotaConfig>(black_box(r#"{"version":2,"limit":0,"steps":0}"#))
        .expect_err("QuotaConfig v2 with zero limit must fail");
    assert!(
        black_box(v2_err.to_string()).contains("must be positive"),
        "v2 try_with error must propagate"
    );

    // v3 and pipe alias v30 must each execute normalize_quota_v3 exactly once
    let from_v3: QuotaConfig =
        serde_json::from_str(black_box(r#"{"version":3,"limit":7,"steps":0}"#)).expect("QuotaConfig v3 ok");
    let from_v30: QuotaConfig =
        serde_json::from_str(black_box(r#"{"version":30,"limit":7,"steps":0}"#)).expect("QuotaConfig v30 ok");
    assert_eq!(
        black_box(&from_v3),
        &QuotaConfig { limit: 14, steps: 1 },
        "v3 same-type migration must run once"
    );
    assert_eq!(
        black_box(&from_v30),
        &from_v3,
        "pipe alias v30 must execute normalize_quota_v3 once"
    );

    // Current v4 bypasses all migrations and serializes at version 4
    let from_v4: QuotaConfig =
        serde_json::from_str(black_box(r#"{"version":4,"limit":99,"steps":0}"#)).expect("QuotaConfig v4 ok");
    assert_eq!(
        black_box(&from_v4),
        &QuotaConfig { limit: 99, steps: 0 },
        "current v4 must not run any migration"
    );
    let encoded = serde_json::to_string(black_box(&from_v4)).expect("serialize QuotaConfig");
    assert!(
        black_box(&encoded).contains(r#""version":4"#),
        "QuotaConfig must serialize at current version 4"
    );

    // Field-level same-type migration (u64 seconds -> u64 milliseconds)
    let legacy_policy: TimeoutPolicy =
        serde_json::from_str(black_box(r#"{"timeout_ms":{"version":1,"data":5}}"#))
            .expect("TimeoutPolicy v1 field migration");
    assert_eq!(
        black_box(&legacy_policy),
        &TimeoutPolicy { timeout_ms: 5_000 },
        "field-level same-type v1 must convert seconds to milliseconds"
    );
    let current_policy: TimeoutPolicy =
        serde_json::from_str(black_box(r#"{"timeout_ms":{"version":2,"data":250}}"#))
            .expect("TimeoutPolicy v2 field");
    assert_eq!(
        black_box(&current_policy),
        &TimeoutPolicy { timeout_ms: 250 },
        "field-level same-type v2 must keep milliseconds unchanged"
    );
    let policy_json = serde_json::to_string(black_box(&legacy_policy)).expect("serialize TimeoutPolicy");
    assert_eq!(
        black_box(&policy_json),
        r#"{"timeout_ms":{"version":2,"data":5000}}"#,
        "TimeoutPolicy must serialize field at current version 2"
    );
}

// =============================================================================
// 16. Cold version outlining (`cold`, `#[cold]`, `#[migrate(..., cold)]`, `#[serializable(..., cold)]`)
// =============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ArchiveEntryV1 {
    title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ArchiveEntryV2 {
    title: String,
    year: u16,
}

impl From<ArchiveEntryV1> for ArchiveEntryV2 {
    fn from(v1: ArchiveEntryV1) -> Self {
        Self {
            title: v1.title,
            year: 2020,
        }
    }
}

impl From<ArchiveEntryV2> for ArchiveEntry {
    fn from(v2: ArchiveEntryV2) -> Self {
        Self {
            title: v2.title,
            year: v2.year,
            archived: false,
        }
    }
}

impl From<&ArchiveEntry> for ArchiveEntryV1 {
    fn from(entry: &ArchiveEntry) -> Self {
        Self {
            title: entry.title.clone(),
        }
    }
}

#[backwards_compat(
    cold,
    tag = "version",
    versions(
        #[serializable(into, cold)]
        1: ArchiveEntryV1,
        #[migrate(from, cold)]
        2: ArchiveEntryV2,
        #[current]
        3: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ArchiveEntry {
    title: String,
    year: u16,
    archived: bool,
}

fn run_cold_versions() {
    let from_v1: ArchiveEntry =
        serde_json::from_str(black_box(r#"{"version":1,"title":"legacy"}"#)).expect("cold ArchiveEntry v1");
    assert_eq!(
        black_box(&from_v1),
        &ArchiveEntry {
            title: "legacy".to_owned(),
            year: 2020,
            archived: false,
        },
        "cold v1 ArchiveEntry must migrate to v3"
    );

    let as_v1 = black_box(serde_json::to_string(&from_v1.as_version(1)).expect("cold as_version(1)"));
    assert!(
        as_v1.contains(r#""version":1"#),
        "cold as_version(1) must emit v1 tag"
    );

    let encoded = black_box(serde_json::to_string(&from_v1).expect("serialize ArchiveEntry v3"));
    let roundtrip: ArchiveEntry = serde_json::from_str(black_box(&encoded)).expect("hot ArchiveEntry v3");
    assert_eq!(
        black_box(&roundtrip),
        &from_v1,
        "hot ArchiveEntry v3 roundtrip must preserve value"
    );
}

fn main() {
    run_core_struct_versioning();
    run_dag_and_migration_modes();
    run_enum_adjacent_tagging();
    run_external_and_formats();
    run_generics_lifetimes_const();
    run_field_level_versioning();
    run_proxy_redirection();
    run_string_tags_and_aliases();
    run_unversioned_schemas();
    run_metadata_migrated_rolling_and_serializable();
    run_one_way_toggles();
    run_feature_gated_versions();
    run_streaming_vs_out_of_order();
    run_schemars_integration();
    run_same_type_migrations();
    run_cold_versions();
}

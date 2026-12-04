//! `SaaS` webhook & event bus using adjacent tagging, enums, generics, lifetimes, and `#[cfg]`.
//!
//! # Scenario
//! A multi-tenant `SaaS` event bus publishes `DomainEvent` values wrapped in a generic
//! `EventEnvelope<T>`. Because `DomainEvent` is a Rust `enum` with unit, tuple, and struct
//! variants, adjacent tagging (`tag = "event_version", content = "payload"`) keeps the version
//! discriminant cleanly separated from the enum payload across JSON, RON, and CBOR.
//!
//! # Features Demonstrated
//! - Adjacent tagging (`tag = "...", content = "..."`)
//! - `enum` domain models with unit, tuple, and struct variants
//! - Enum-variant field-level versioning (`Actor` inside `DomainEvent::ResourceUpdated`)
//! - Generic versioned containers (`EventEnvelope<T>`) and lifetime-bearing structs (`EventNote<'a>`)
//! - Tuple structs (`TraceId`) with `1 | _: Self` combined tag + untagged alias
//! - Unit structs (`HeartbeatAck`) with adjacent tagging
//! - Feature-gated legacy version (`#[cfg(feature = "std")]`)
//! - Optional `schemars::JsonSchema` generation
//! - Multi-format round-trips: JSON, RON, and CBOR (`ciborium`)

use core::hint::black_box;

use backwards_compat::{BackwardsCompat, Tagging, backwards_compat};
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// 1. Tuple struct with `1 | _: Self` and unit struct with adjacent tagging
// ---------------------------------------------------------------------------

/// Tuple struct accepting both `{"v": 1, "id": "..."}` and bare untagged `"..."` payloads.
#[backwards_compat(
    tag = "v",
    content = "id",
    versions(1 | _: Self)
)]
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
struct TraceId(String);

/// Unit struct representing a lightweight keepalive acknowledgement.
#[backwards_compat(
    tag = "v",
    content = "data",
    versions(#[current] 1: Self)
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
struct HeartbeatAck;

// ---------------------------------------------------------------------------
// 2. Versioned `Actor` embedded inside a `DomainEvent` enum variant
// ---------------------------------------------------------------------------

/// Legacy actor schema (v1): only stored a raw email string.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
struct ActorV1 {
    email: String,
}

/// Current actor schema (v2): structured user ID + role.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct Actor {
    user_id: String,
    role: String,
}

impl From<ActorV1> for Actor {
    fn from(v1: ActorV1) -> Self {
        Self {
            user_id: v1.email,
            role: "member".to_owned(),
        }
    }
}

// ---------------------------------------------------------------------------
// 3. `DomainEvent` enum evolving across 4 versions (including a `#[cfg]`-gated v0)
// ---------------------------------------------------------------------------

/// Pre-release v0 event format, compiled in only when `feature = "std"` is enabled.
#[cfg(feature = "std")]
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
struct DomainEventV0 {
    legacy_kind: String,
}

/// Event schema v1: simple string-typed enum.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
enum DomainEventV1 {
    Ping,
    UserSignedUp(String),
}

/// Event schema v2: added `ResourceUpdated` with flat actor email.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
enum DomainEventV2 {
    Ping,
    UserSignedUp {
        user_id: String,
        plan: String,
    },
    ResourceUpdated {
        resource_id: String,
        actor_email: String,
    },
}

/// Current (v3) `DomainEvent` enum with enum-variant field-level versioning on `actor`.
#[backwards_compat(
    tag = "event_version",
    content = "payload",
    versions(
        #[cfg(feature = "std")]
        #[cold]
        0: DomainEventV0 => 1,
        #[cold] 1: DomainEventV1,
        2: DomainEventV2,
        #[current] 3: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub enum DomainEvent {
    /// Unit variant.
    Ping,
    /// Tuple variant carrying an opaque correlation token.
    Checkpoint(u64),
    /// Struct variant for user onboarding.
    UserSignedUp {
        user_id: String,
        plan: String,
        verified: bool,
    },
    /// Struct variant with an independently versioned `Actor` field!
    ResourceUpdated {
        resource_id: String,
        #[backwards_compat(tag = "v", versions(1: ActorV1, #[current] 2: Actor))]
        actor: Actor,
    },
}

#[cfg(feature = "std")]
impl From<DomainEventV0> for DomainEventV1 {
    fn from(v0: DomainEventV0) -> Self {
        if v0.legacy_kind == "ping" {
            Self::Ping
        } else {
            Self::UserSignedUp(v0.legacy_kind)
        }
    }
}

impl From<DomainEventV1> for DomainEventV2 {
    fn from(v1: DomainEventV1) -> Self {
        match v1 {
            DomainEventV1::Ping => Self::Ping,
            DomainEventV1::UserSignedUp(user_id) => Self::UserSignedUp {
                user_id,
                plan: "free".to_owned(),
            },
        }
    }
}

impl From<DomainEventV2> for DomainEvent {
    fn from(v2: DomainEventV2) -> Self {
        match v2 {
            DomainEventV2::Ping => Self::Ping,
            DomainEventV2::UserSignedUp { user_id, plan } => Self::UserSignedUp {
                user_id,
                plan,
                verified: false,
            },
            DomainEventV2::ResourceUpdated {
                resource_id,
                actor_email,
            } => Self::ResourceUpdated {
                resource_id,
                actor: Actor {
                    user_id: actor_email,
                    role: "legacy".to_owned(),
                },
            },
        }
    }
}

// ---------------------------------------------------------------------------
// 4. Generic envelope `EventEnvelope<T>` and lifetime-bearing `EventNote<'a>`
// ---------------------------------------------------------------------------

/// v1 generic envelope without delivery attempt tracking.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
struct EventEnvelopeV1<T> {
    tenant: String,
    body: T,
}

/// Current (v2) generic envelope wrapping any serializable payload `T`.
///
/// Note for Python developers: `T` is a generic type parameter (like Python's `Generic[T]`),
/// checked at compile time with zero runtime boxing overhead.
#[backwards_compat(
    tag = "envelope_version",
    content = "envelope",
    versions(1: EventEnvelopeV1<T>, #[current] 2: Self)
)]
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct EventEnvelope<T> {
    tenant: String,
    attempt: u8,
    body: T,
}

impl<T> From<EventEnvelopeV1<T>> for EventEnvelope<T> {
    fn from(v1: EventEnvelopeV1<T>) -> Self {
        Self {
            tenant: v1.tenant,
            attempt: 1,
            body: v1.body,
        }
    }
}

/// Lifetime-bearing v1 note borrowing directly from the input buffer.
///
/// Note for Python developers: `'a` is a lifetime parameter telling the Rust compiler how long
/// the borrowed string slice `&'a str` remains valid without copying bytes to the heap.
#[derive(Debug, Clone, Deserialize)]
struct EventNoteV1<'a> {
    summary: &'a str,
}

/// Current (v2) lifetime-bearing note.
#[backwards_compat(
    tag = "v",
    versions(1: EventNoteV1<'a>, #[current] 2: Self)
)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct EventNote<'a> {
    summary: &'a str,
    urgent: bool,
}

impl<'a> From<EventNoteV1<'a>> for EventNote<'a> {
    fn from(v1: EventNoteV1<'a>) -> Self {
        Self {
            summary: v1.summary,
            urgent: false,
        }
    }
}

/// Construct a representative current `EventEnvelope<DomainEvent>` instance.
#[must_use]
pub fn sample_envelope() -> EventEnvelope<DomainEvent> {
    EventEnvelope {
        tenant: "acme-corp".to_owned(),
        attempt: 1,
        body: DomainEvent::ResourceUpdated {
            resource_id: "doc_77".to_owned(),
            actor: Actor {
                user_id: "alice@example.com".to_owned(),
                role: "admin".to_owned(),
            },
        },
    }
}

fn main() {
    // Verify adjacent tagging metadata on DomainEvent.
    assert_eq!(
        DomainEvent::TAGGING,
        Tagging::Adjacent {
            tag: "event_version",
            content: "payload"
        },
        "DomainEvent must report adjacent tagging metadata"
    );

    // 1. Tuple struct `1 | _: Self` and unit struct.
    let untagged_trace: TraceId =
        serde_json::from_str(black_box(r#""trc_9981""#)).expect("decode untagged TraceId");
    let tagged_trace: TraceId =
        serde_json::from_str(black_box(r#"{"v":1,"id":"trc_9981"}"#)).expect("decode tagged TraceId");
    assert_eq!(
        untagged_trace, tagged_trace,
        "untagged and v1-tagged TraceId must produce equal values"
    );

    let ack_json = serde_json::to_string(black_box(&HeartbeatAck)).expect("serialize unit struct");
    let ack_back: HeartbeatAck = serde_json::from_str(black_box(&ack_json)).expect("deserialize unit struct");
    assert_eq!(ack_back, HeartbeatAck, "unit struct must round-trip");

    // 2. Feature-gated v0 event migration (when `std` is active).
    #[cfg(feature = "std")]
    {
        let v0_json = r#"{"event_version":0,"payload":{"legacy_kind":"u_alpha"}}"#;
        let from_v0: DomainEvent = serde_json::from_str(black_box(v0_json)).expect("decode v0 DomainEvent");
        assert_eq!(
            from_v0,
            DomainEvent::UserSignedUp {
                user_id: "u_alpha".to_owned(),
                plan: "free".to_owned(),
                verified: false,
            },
            "v0 -> v1 -> v2 -> v3 chain must upgrade legacy_kind into UserSignedUp"
        );
    }

    // 3. Enum-variant field-level versioning: v3 DomainEvent carrying a v1 Actor payload!
    let v3_with_v1_actor = r#"{
        "event_version": 3,
        "payload": {
            "ResourceUpdated": {
                "resource_id": "doc_77",
                "actor": {"v": 1, "data": {"email": "alice@example.com"}}
            }
        }
    }"#;
    let updated: DomainEvent =
        serde_json::from_str(black_box(v3_with_v1_actor)).expect("decode v3 event with v1 actor");
    assert_eq!(
        updated,
        DomainEvent::ResourceUpdated {
            resource_id: "doc_77".to_owned(),
            actor: Actor {
                user_id: "alice@example.com".to_owned(),
                role: "member".to_owned(),
            },
        },
        "enum-variant field versioning must upgrade Actor v1 -> v2"
    );

    // 4. Generic envelope v1 wrapping a v1 DomainEvent -> both upgrade seamlessly!
    let nested_v1 = r#"{
        "envelope_version": 1,
        "envelope": {
            "tenant": "acme",
            "body": {"event_version": 1, "payload": {"UserSignedUp": "usr_123"}}
        }
    }"#;
    let envelope: EventEnvelope<DomainEvent> =
        serde_json::from_str(black_box(nested_v1)).expect("decode generic envelope v1");
    assert_eq!(envelope.attempt, 1, "envelope v1 must default attempt to 1");

    // Round-trip a representative current envelope across JSON, RON, and CBOR.
    let sample = sample_envelope();
    let env_json = serde_json::to_string(black_box(&sample)).expect("serialize envelope JSON");
    let env_from_json: EventEnvelope<DomainEvent> =
        serde_json::from_str(black_box(&env_json)).expect("deserialize envelope JSON");
    assert_eq!(env_from_json, sample, "JSON envelope round-trip must match");

    let env_ron = ron::to_string(black_box(&sample)).expect("serialize envelope RON");
    let env_from_ron: EventEnvelope<DomainEvent> =
        ron::from_str(black_box(&env_ron)).expect("deserialize envelope RON");
    assert_eq!(env_from_ron, sample, "RON envelope round-trip must match");

    let mut cbor_buf = Vec::new();
    ciborium::into_writer(black_box(&sample), &mut cbor_buf).expect("serialize envelope CBOR");
    let env_from_cbor: EventEnvelope<DomainEvent> =
        ciborium::from_reader(black_box(cbor_buf.as_slice())).expect("deserialize envelope CBOR");
    assert_eq!(env_from_cbor, sample, "CBOR envelope round-trip must match");

    // 5. Lifetime-bearing zero-copy struct.
    let note_json = r#"{"v":1,"summary":"deploy completed"}"#;
    let note: EventNote<'_> = serde_json::from_str(black_box(note_json)).expect("decode borrowed EventNote");
    assert_eq!(
        note.summary, "deploy completed",
        "borrowed EventNote must preserve summary without heap allocation"
    );

    // 6. Optional JSON Schema generation.
    #[cfg(feature = "schemars")]
    {
        let schema = black_box(schemars::schema_for!(EventEnvelope<DomainEvent>));
        let schema_json = serde_json::to_string(black_box(&schema)).expect("serialize schema");
        assert!(
            schema_json.contains("envelope_version") && schema_json.contains("event_version"),
            "generated schema must include both envelope and event version tags"
        );
    }
}

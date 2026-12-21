//! Zero-downtime rolling deployment API with runtime version negotiation, proxy redirection,
//! and one-way endpoints.
//!
//! # Scenario
//! A microservice cluster is upgrading its distributed `SessionState` from v3 to v4 without
//! downtime:
//! - New nodes understand v1, v2, v3, and v4 (`#[current]`), but **default-serialize as v3**
//!   (`#[serialize]`) until every old node in the cluster has been replaced.
//! - API gateways also negotiate client versions at runtime (`#[serializable]`), converting
//!   v4 `SessionState` down to v2 (fallible `try_with` that rejects MFA-only sessions), v3
//!   (borrowed zero-clone `From<&SessionState>`), or v4 (current) via `as_version(v)`.
//! - `UserProfile` keeps its domain type clean by delegating wire representation to a
//!   `UserProfileWire` proxy (`via = UserProfileWire`).
//! - `AuditIngestRecord` is deserialize-only (`serialize = false`) for append-only log ingestion.
//! - `OutboundWebhook` is serialize-only (`deserialize = false`) for emit-only notifications.
//!
//! # Features Demonstrated
//! - Rolling deployment `#[serialize]` pinned to a prior version (v3 while v4 is `#[current]`)
//! - Separate rows sharing a wire type (`SessionV3`) with distinct per-row attributes (`_`,
//!   `#[serialize]`, and `#[cfg(feature = "std")]`) and automatic transition inheritance
//! - Runtime version selection: `#[serializable]`, `#[serializable(with = ...)]`,
//!   `#[serializable(try_with = ...)]`, `BackwardsCompatSerialize`, `as_version`,
//!   `serialize_as_version`, `SERIALIZABLE_VERSIONS`
//! - Zero-clone borrowed serialization (`From<&Domain> for Wire`)
//! - Proxy redirection (`via = UserProfileWire`)
//! - One-way toggles (`serialize = false` and `deserialize = false`)
//! - Formats: JSON, `FlexBuffers`, and `serde_urlencoded`

use core::hint::black_box;

use backwards_compat::{BackwardsCompat, BackwardsCompatSerialize, backwards_compat};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Error returned when a session cannot be downgraded for an older API client.
#[derive(Debug, Error)]
enum DowngradeError {
    #[error("v2 clients do not support hardware-key MFA sessions")]
    UnsupportedMfaForV2,
}

// ---------------------------------------------------------------------------
// 1. `SessionState`: 4-version rolling-deploy model with multi-version serialization
// ---------------------------------------------------------------------------

/// v1 session: bare user ID only (upgrade-only, never serialized).
#[derive(Debug, Clone, Deserialize)]
struct SessionV1 {
    user_id: String,
}

/// v2 session: user ID + expiry timestamp (serializable via fallible `try_with`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SessionV2 {
    user_id: String,
    expires_at: u64,
}

/// v3 session: borrowed/owned wire model used as the rolling-deploy default (`#[serialize]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SessionV3 {
    user_id: String,
    expires_at: u64,
    scopes: Vec<String>,
}

/// Current (v4) session state.
///
/// Notice that `#[serialize]` is on v3 while `#[current]` is on v4, and `SessionV3` is shared
/// across separate rows so each version can carry its own attributes:
/// - `_: SessionV3` accepts unversioned legacy v3 payloads, inheriting `=> Self` from v3.
/// - `#[serialize] 3: SessionV3 => Self` emits **v3** by default so legacy cluster nodes can still
///   read it.
/// - `#[cfg(feature = "std")] 30: SessionV3 => Self` accepts an optional feature-gated wire tag.
/// - `session.as_version(4)` emits **v4** for upgraded peers.
/// - `session.as_version(2)` emits **v2** (failing cleanly if `mfa_verified` is required).
#[backwards_compat(
    tag = "v",
    versions(
        #[cold] 1: SessionV1,
        #[serializable(try_with = downgrade_to_v2)]
        2: SessionV2,
        _: SessionV3,
        #[serialize]
        3: SessionV3 => Self,
        #[cfg(feature = "std")]
        30: SessionV3 => Self,
        #[current]
        #[serializable]
        4: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionState {
    user_id: String,
    expires_at: u64,
    scopes: Vec<String>,
    mfa_verified: bool,
}

impl From<SessionV1> for SessionV2 {
    fn from(v1: SessionV1) -> Self {
        Self {
            user_id: v1.user_id,
            expires_at: 0,
        }
    }
}

impl From<SessionV2> for SessionV3 {
    fn from(v2: SessionV2) -> Self {
        Self {
            user_id: v2.user_id,
            expires_at: v2.expires_at,
            scopes: vec!["read".to_owned()],
        }
    }
}

impl From<SessionV3> for SessionState {
    fn from(v3: SessionV3) -> Self {
        Self {
            user_id: v3.user_id,
            expires_at: v3.expires_at,
            scopes: v3.scopes,
            mfa_verified: false,
        }
    }
}

/// Borrowed downgrade (`&SessionState -> SessionV3`) avoids cloning `SessionState` itself.
impl From<&SessionState> for SessionV3 {
    fn from(current: &SessionState) -> Self {
        Self {
            user_id: current.user_id.clone(),
            expires_at: current.expires_at,
            scopes: current.scopes.clone(),
        }
    }
}

/// Fallible runtime downgrade for v2 clients (`#[serializable(try_with = ...)]`).
fn downgrade_to_v2(current: &SessionState) -> Result<SessionV2, DowngradeError> {
    if current.mfa_verified {
        return Err(DowngradeError::UnsupportedMfaForV2);
    }
    Ok(SessionV2 {
        user_id: current.user_id.clone(),
        expires_at: current.expires_at,
    })
}

// ---------------------------------------------------------------------------
// 2. Proxy redirection (`via = UserProfileWire`) with borrowed zero-clone serialization
// ---------------------------------------------------------------------------

/// v1 wire representation of a user profile.
#[derive(Debug, Clone, Deserialize)]
struct UserProfileV1 {
    handle: String,
}

/// Current (v2) wire proxy decoupled from the in-memory `UserProfile` domain struct.
#[backwards_compat(tag = "v", versions(1: UserProfileV1, #[current] 2: Self))]
#[derive(Debug, Clone)]
pub struct UserProfileWire {
    handle: String,
    display_name: String,
    locale: String,
}

/// Domain model whose serialization/deserialization is routed through `UserProfileWire`.
///
/// Notice `UserProfile` does NOT need to implement `Clone` because `From<&UserProfile>` is
/// implemented for `UserProfileWire` (zero-clone borrowed wire conversion).
#[backwards_compat(via = UserProfileWire)]
#[derive(Debug, PartialEq, Eq)]
pub struct UserProfile {
    handle: String,
    display_name: String,
    locale: String,
    /// Ephemeral runtime-only field never sent over the wire.
    cache_generation: u32,
}

impl From<UserProfileV1> for UserProfileWire {
    fn from(v1: UserProfileV1) -> Self {
        Self {
            display_name: v1.handle.clone(),
            handle: v1.handle,
            locale: "en-US".to_owned(),
        }
    }
}

impl From<UserProfileWire> for UserProfile {
    fn from(wire: UserProfileWire) -> Self {
        Self {
            handle: wire.handle,
            display_name: wire.display_name,
            locale: wire.locale,
            cache_generation: 1,
        }
    }
}

impl From<&UserProfile> for UserProfileWire {
    fn from(domain: &UserProfile) -> Self {
        Self {
            handle: domain.handle.clone(),
            display_name: domain.display_name.clone(),
            locale: domain.locale.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// 3. One-way models: `serialize = false` (ingest-only) and `deserialize = false` (emit-only)
// ---------------------------------------------------------------------------

/// Historical audit log record (v1) for ingest-only pipeline.
#[derive(Debug, Clone, Deserialize)]
struct AuditIngestV1 {
    event: String,
}

/// Ingest-only audit record (`serialize = false`): never serialized back out.
#[backwards_compat(
    tag = "v",
    serialize = false,
    versions(1: AuditIngestV1, #[current] 2: Self)
)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct AuditIngestRecord {
    event: String,
    severity: u8,
}

impl From<AuditIngestV1> for AuditIngestRecord {
    fn from(v1: AuditIngestV1) -> Self {
        Self {
            event: v1.event,
            severity: 1,
        }
    }
}

/// Emit-only outbound notification (`deserialize = false`): only ever serialized.
#[backwards_compat(
    tag = "v",
    deserialize = false,
    versions(#[current] 2: Self)
)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct OutboundNotification {
    topic: String,
    priority: u8,
}

/// Construct a representative v4 `SessionState` instance.
#[must_use]
pub fn sample_session() -> SessionState {
    SessionState {
        user_id: "usr_42".to_owned(),
        expires_at: 1_900_000_000,
        scopes: vec!["read".to_owned(), "write".to_owned()],
        mfa_verified: false,
    }
}

/// Construct a representative `UserProfile` instance.
#[must_use]
pub fn sample_profile() -> UserProfile {
    UserProfile {
        handle: "tealeaf".to_owned(),
        display_name: "Tea Leaf".to_owned(),
        locale: "en-US".to_owned(),
        cache_generation: 7,
    }
}

fn main() {
    // 1. Verify rolling-deploy metadata on `SessionState`.
    assert_eq!(
        SessionState::CURRENT_VERSION,
        4,
        "current session schema must be v4"
    );
    assert_eq!(
        SessionState::SERIALIZE_VERSION,
        3,
        "default rolling-deploy serialize version must be pinned to v3"
    );
    assert_eq!(
        SessionState::SERIALIZABLE_VERSIONS,
        &[2, 3, 4],
        "v2, v3, and v4 must be runtime-serializable"
    );

    let session = sample_session();

    // Default `Serialize` emits v3 for rolling-deploy safety.
    let default_json = serde_json::to_string(black_box(&session)).expect("serialize default v3");
    assert!(
        default_json.contains(r#""v":3"#),
        "default serialization must emit v3 during rolling deploy"
    );

    // Separate rows sharing `SessionV3`: unversioned `_`, default-serialized v3, and cfg-gated v30.
    let from_untagged_v3: SessionState = serde_json::from_str(black_box(
        r#"{"user_id":"usr_42","expires_at":1900000000,"scopes":["read","write"]}"#,
    ))
    .expect("decode unversioned SessionV3");
    assert_eq!(
        from_untagged_v3, session,
        "unversioned SessionV3 must inherit `=> Self` from v3"
    );

    let from_v3: SessionState =
        serde_json::from_str(black_box(&default_json)).expect("decode tagged v3 SessionV3");
    assert_eq!(from_v3, session, "tagged v3 must round-trip to SessionState");

    #[cfg(feature = "std")]
    {
        let from_v30: SessionState = serde_json::from_str(black_box(
            r#"{"v":30,"user_id":"usr_42","expires_at":1900000000,"scopes":["read","write"]}"#,
        ))
        .expect("decode cfg-gated v30 SessionV3");
        assert_eq!(
            from_v30, session,
            "cfg-gated v30 row sharing SessionV3 must decode to SessionState"
        );
    }

    // Runtime version selection via `as_version`.
    let v4_json = serde_json::to_string(black_box(&session.as_version(4))).expect("serialize as v4");
    assert!(
        v4_json.contains(r#""v":4"#) && v4_json.contains(r#""mfa_verified":false"#),
        "as_version(4) must emit full v4 schema"
    );

    let v2_json = serde_json::to_string(black_box(&session.as_version(2))).expect("serialize as v2");
    assert!(
        v2_json.contains(r#""v":2"#),
        "as_version(2) must emit downgraded v2 schema"
    );

    // Fallible downgrade rejects MFA sessions for v2 clients.
    let mfa_session = SessionState {
        mfa_verified: true,
        ..session.clone()
    };
    assert!(
        serde_json::to_string(black_box(&mfa_session.as_version(2))).is_err(),
        "downgrading an MFA session to v2 must fail cleanly"
    );

    // Unsupported version (v1 is deserialize-only) fails cleanly at runtime.
    assert!(
        serde_json::to_string(black_box(&session.as_version(1))).is_err(),
        "requesting non-serializable v1 must return a serialization error"
    );

    // FlexBuffers round-trip of v4 payload.
    let flex_bytes = flexbuffers::to_vec(black_box(&session.as_version(4))).expect("serialize FlexBuffers");
    let from_flex: SessionState =
        flexbuffers::from_slice(black_box(&flex_bytes)).expect("decode FlexBuffers");
    assert_eq!(
        from_flex, session,
        "FlexBuffers round-trip must preserve v4 SessionState"
    );

    // 2. Proxy redirection (`via = UserProfileWire`) without `Clone` on `UserProfile`.
    let profile_v1 = r#"{"v":1,"handle":"tealeaf"}"#;
    let profile: UserProfile =
        serde_json::from_str(black_box(profile_v1)).expect("decode v1 UserProfile via proxy");
    assert_eq!(
        profile.cache_generation, 1,
        "proxy conversion must populate ephemeral domain fields"
    );
    let profile_json = serde_json::to_string(black_box(&profile)).expect("serialize UserProfile");
    assert!(
        profile_json.contains(r#""v":2"#) && !profile_json.contains("cache_generation"),
        "proxy serialization must emit v2 wire fields without ephemeral domain fields"
    );

    let sample_prof = sample_profile();
    let sample_prof_json =
        serde_json::to_string(black_box(&sample_prof)).expect("serialize sample UserProfile");
    assert!(
        sample_prof_json.contains(r#""handle":"tealeaf""#),
        "sample profile serialization must include handle"
    );

    // 3. One-way endpoints (`serialize = false` and `deserialize = false`).
    let audit: AuditIngestRecord = serde_json::from_str(black_box(r#"{"v":1,"event":"login"}"#))
        .expect("decode ingest-only audit record");
    assert_eq!(audit.severity, 1, "audit v1 must default severity to 1");

    let notification = OutboundNotification {
        topic: "deployments".to_owned(),
        priority: 5,
    };
    let encoded_form = serde_urlencoded::to_string(black_box(&notification))
        .expect("serialize emit-only notification as URL-encoded form");
    assert!(
        encoded_form.contains("v=2") && encoded_form.contains("topic=deployments"),
        "URL-encoded emit-only notification must include v=2 and topic"
    );
}

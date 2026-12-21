//! Integration tests for first-class Serde container-, variant-, and field-level
//! `#[serde(...)]` attribute support in `#[backwards_compat]`.

use std::borrow::Cow;
use std::collections::BTreeMap;

use backwards_compat::backwards_compat;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

// =========================================================================
// 1. GameConfig: #[serde(default)] + #[serde(alias = ...)] + 2 | _: Self
// =========================================================================

#[derive(Debug, Clone, PartialEq)]
#[backwards_compat(versions(2 | _: Self))]
#[serde(default)]
struct GameConfig {
    #[serde(alias = "starting_elo")]
    initial_elo: f64,
    logistic_scale: f64,
    initial_k: f64,
    base_k: f64,
    calibration_games: u32,
    momentum_alpha: f64,
    momentum_k: f64,
    momentum_wins: i32,
    momentum_losses: i32,
}

impl Default for GameConfig {
    fn default() -> Self {
        Self {
            initial_elo: 1500.0,
            logistic_scale: 400.0,
            initial_k: 24.0,
            base_k: 12.0,
            calibration_games: 15,
            momentum_alpha: 0.25,
            momentum_k: 18.0,
            momentum_wins: 4,
            momentum_losses: 7,
        }
    }
}

#[test]
fn game_config_default_and_alias_json_toml_ron() {
    // Partial untagged JSON using field alias
    let partial_untagged = r#"{"starting_elo": 1620.0}"#;
    let cfg: GameConfig =
        serde_json::from_str(partial_untagged).expect("untagged partial GameConfig should parse");
    assert!(
        (cfg.initial_elo - 1620.0).abs() < f64::EPSILON,
        "initial_elo should come from alias: {}",
        cfg.initial_elo
    );
    assert!(
        (cfg.logistic_scale - 400.0).abs() < f64::EPSILON,
        "logistic_scale should come from Default: {}",
        cfg.logistic_scale
    );
    assert!(
        (cfg.initial_k - 24.0).abs() < f64::EPSILON,
        "initial_k should come from Default: {}",
        cfg.initial_k
    );
    assert_eq!(cfg.momentum_losses, 7, "momentum_losses should come from Default");

    // Empty v2 JSON populates all fields from impl Default
    let empty_v2 = r#"{"version": 2}"#;
    let default_cfg: GameConfig = serde_json::from_str(empty_v2).expect("v2 empty GameConfig should parse");
    assert_eq!(
        default_cfg,
        GameConfig::default(),
        "empty v2 JSON should produce GameConfig::default()"
    );

    // Full v2 JSON roundtrip
    let serialized_json = serde_json::to_string(&cfg).expect("GameConfig JSON serialize");
    let roundtrip_json: GameConfig =
        serde_json::from_str(&serialized_json).expect("GameConfig JSON roundtrip");
    assert_eq!(roundtrip_json, cfg, "JSON roundtrip should preserve GameConfig");

    // TOML partial untagged + full roundtrip
    let partial_toml = "starting_elo = 1750.0\ncalibration_games = 20\n";
    let cfg_toml: GameConfig = toml::from_str(partial_toml).expect("GameConfig partial TOML");
    assert!(
        (cfg_toml.initial_elo - 1750.0).abs() < f64::EPSILON,
        "TOML alias should set initial_elo"
    );
    assert_eq!(cfg_toml.calibration_games, 20, "TOML explicit field should apply");
    assert_eq!(cfg_toml.momentum_wins, 4, "TOML missing field should use Default");
    let serialized_toml = toml::to_string(&cfg_toml).expect("GameConfig TOML serialize");
    let roundtrip_toml: GameConfig = toml::from_str(&serialized_toml).expect("GameConfig TOML roundtrip");
    assert_eq!(
        roundtrip_toml, cfg_toml,
        "TOML roundtrip should preserve GameConfig"
    );

    // RON partial untagged + full roundtrip
    let partial_ron = "(starting_elo: 1800.0)";
    let cfg_ron: GameConfig = ron::from_str(partial_ron).expect("GameConfig partial RON");
    assert!(
        (cfg_ron.initial_elo - 1800.0).abs() < f64::EPSILON,
        "RON alias should set initial_elo"
    );
    assert_eq!(cfg_ron.momentum_losses, 7, "RON missing field should use Default");
    let serialized_ron = ron::to_string(&cfg_ron).expect("GameConfig RON serialize");
    let roundtrip_ron: GameConfig = ron::from_str(&serialized_ron).expect("GameConfig RON roundtrip");
    assert_eq!(roundtrip_ron, cfg_ron, "RON roundtrip should preserve GameConfig");
}

// =========================================================================
// 2. Container: #[serde(default = "path")] + #[serde(deny_unknown_fields)]
//    + #[serde(rename_all = ...)] + #[serde(expecting = ...)]
// =========================================================================

const fn default_match_limits() -> MatchLimits {
    MatchLimits {
        max_players: 16,
        round_seconds: 300,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(versions(1 | _: Self))]
#[serde(
    default = "default_match_limits",
    deny_unknown_fields,
    rename_all(serialize = "camelCase", deserialize = "camelCase"),
    expecting = "a MatchLimits configuration object"
)]
struct MatchLimits {
    max_players: u32,
    round_seconds: u32,
}

#[test]
fn container_default_path_deny_unknown_rename_all_expecting() {
    let limits: MatchLimits =
        serde_json::from_str(r#"{"version":1,"maxPlayers":8}"#).expect("MatchLimits should parse");
    assert_eq!(
        limits,
        MatchLimits {
            max_players: 8,
            round_seconds: 300,
        },
        "missing field should be filled by default_match_limits"
    );

    let serialized = serde_json::to_string(&limits).expect("MatchLimits should serialize");
    assert!(
        serialized.contains(r#""maxPlayers":8"#),
        "rename_all should serialize camelCase: {serialized}"
    );
    assert!(
        serialized.contains(r#""roundSeconds":300"#),
        "rename_all should serialize camelCase: {serialized}"
    );

    assert!(
        serde_json::from_str::<MatchLimits>(r#"{"version":1,"bogus":true}"#).is_err(),
        "deny_unknown_fields must reject unknown fields"
    );
}

// =========================================================================
// 3. Container: #[serde(rename = ...)], #[serde(tag = ...)] on struct,
//    and RON default type name preservation (no ShadowWire/BorrowedWire leak)
// =========================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(content = "data", versions(1: Self))]
#[serde(rename(serialize = "WirePlayer", deserialize = "WirePlayer"))]
struct RenamedStruct {
    id: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(content = "data", versions(1: Self))]
#[serde(tag = "struct_kind", rename = "TaggedRecord")]
struct StructWithSerdeTagAdjacent {
    value: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(versions(1: Self))]
#[serde(tag = "struct_kind", rename = "InternalTaggedRecord")]
struct StructWithSerdeTagInternal {
    value: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(versions(1: Self))]
struct PlainNamedStruct {
    count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(content = "data", versions(1: Self))]
enum PlainNamedEnum {
    Ready(u32),
}

#[test]
fn container_rename_and_struct_serde_tag_adjacent_and_internal() {
    let renamed = RenamedStruct { id: 7 };
    let renamed_json = serde_json::to_string(&renamed).expect("serialize RenamedStruct");
    assert_eq!(
        serde_json::from_str::<RenamedStruct>(&renamed_json).expect("de RenamedStruct"),
        renamed,
        "RenamedStruct should roundtrip"
    );

    // Adjacent tagging + struct-level #[serde(tag = "struct_kind")]
    let tagged_adj = StructWithSerdeTagAdjacent { value: 99 };
    let tagged_adj_json = serde_json::to_string(&tagged_adj).expect("serialize StructWithSerdeTagAdjacent");
    assert!(
        tagged_adj_json.contains(r#""struct_kind":"TaggedRecord""#),
        "adjacent struct-level #[serde(tag)] must emit struct_kind: {tagged_adj_json}"
    );
    assert_eq!(
        serde_json::from_str::<StructWithSerdeTagAdjacent>(&tagged_adj_json)
            .expect("de StructWithSerdeTagAdjacent"),
        tagged_adj,
        "StructWithSerdeTagAdjacent should roundtrip"
    );

    // Internal tagging + non-colliding struct-level #[serde(tag = "struct_kind")]
    let tagged_int = StructWithSerdeTagInternal { value: 42 };
    let tagged_int_json = serde_json::to_string(&tagged_int).expect("serialize StructWithSerdeTagInternal");
    assert!(
        tagged_int_json.contains(r#""version":1"#),
        "internal tagging must emit version tag: {tagged_int_json}"
    );
    assert!(
        tagged_int_json.contains(r#""struct_kind":"InternalTaggedRecord""#),
        "internal struct-level #[serde(tag)] must emit struct_kind: {tagged_int_json}"
    );
    assert_eq!(
        serde_json::from_str::<StructWithSerdeTagInternal>(&tagged_int_json)
            .expect("de StructWithSerdeTagInternal"),
        tagged_int,
        "StructWithSerdeTagInternal should roundtrip"
    );
}

#[test]
fn ron_preserves_domain_type_name_without_leaking_shadow_names() {
    let pretty = ron::ser::PrettyConfig::new().struct_names(true);

    let s = PlainNamedStruct { count: 12 };
    let s_ron = ron::ser::to_string_pretty(&s, pretty.clone()).expect("serialize PlainNamedStruct RON");
    assert!(
        s_ron.contains("PlainNamedStruct"),
        "RON output should contain domain struct name: {s_ron}"
    );
    assert!(
        !s_ron.contains("ShadowWire") && !s_ron.contains("BorrowedWire"),
        "RON output must never leak shadow wire names: {s_ron}"
    );
    let s_back: PlainNamedStruct = ron::from_str(&s_ron).expect("deserialize PlainNamedStruct RON");
    assert_eq!(s_back, s, "PlainNamedStruct RON should roundtrip");

    let e = PlainNamedEnum::Ready(5);
    let e_ron = ron::ser::to_string_pretty(&e, pretty).expect("serialize PlainNamedEnum RON");
    assert!(
        !e_ron.contains("ShadowWire") && !e_ron.contains("BorrowedWire"),
        "RON enum output must never leak shadow wire names: {e_ron}"
    );
    let e_compact = ron::to_string(&e).expect("serialize PlainNamedEnum compact RON");
    let e_back: PlainNamedEnum = ron::from_str(&e_compact).expect("deserialize PlainNamedEnum RON");
    assert_eq!(e_back, e, "PlainNamedEnum RON should roundtrip");
}

// =========================================================================
// 4. Container: #[serde(transparent)]
// =========================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(content = "data", versions(1: Self))]
#[serde(transparent)]
struct TransparentScore {
    points: u64,
}

#[test]
fn container_transparent() {
    let score = TransparentScore { points: 42 };
    let score_json = serde_json::to_string(&score).expect("serialize TransparentScore");
    assert_eq!(
        score_json, r#"{"version":1,"data":42}"#,
        "transparent struct should serialize inner field directly"
    );
    assert_eq!(
        serde_json::from_str::<TransparentScore>(&score_json).expect("de TransparentScore"),
        score,
        "TransparentScore should roundtrip"
    );
}

// =========================================================================
// 5. Container: #[serde(from = ...)], #[serde(try_from = ...)], #[serde(into = ...)]
//    (structs, enums, and unit structs)
// =========================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct RawPercent {
    pct: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(content = "data", versions(1: Self))]
#[serde(from = "RawPercent", into = "RawPercent")]
struct ClampedPercent {
    pct: u8,
}

impl From<RawPercent> for ClampedPercent {
    fn from(raw: RawPercent) -> Self {
        Self {
            pct: raw.pct.min(100),
        }
    }
}

impl From<ClampedPercent> for RawPercent {
    fn from(val: ClampedPercent) -> Self {
        Self { pct: val.pct }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(content = "data", versions(1: Self))]
#[serde(try_from = "RawPercent")]
struct ValidatedPercent {
    pct: u8,
}

impl TryFrom<RawPercent> for ValidatedPercent {
    type Error = &'static str;

    fn try_from(raw: RawPercent) -> Result<Self, Self::Error> {
        if raw.pct <= 100 {
            Ok(Self { pct: raw.pct })
        } else {
            Err("percent must be <= 100")
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct RawMode(String);

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(content = "data", versions(1: Self))]
#[serde(from = "RawMode", into = "RawMode")]
enum ModeFromInto {
    Fast,
    Safe,
}

impl From<RawMode> for ModeFromInto {
    fn from(raw: RawMode) -> Self {
        if raw.0 == "fast" { Self::Fast } else { Self::Safe }
    }
}

impl From<ModeFromInto> for RawMode {
    fn from(mode: ModeFromInto) -> Self {
        match mode {
            ModeFromInto::Fast => Self(String::from("fast")),
            ModeFromInto::Safe => Self(String::from("safe")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(content = "data", versions(1: Self))]
#[serde(try_from = "RawMode")]
enum ModeTryFrom {
    Fast,
    Safe,
}

impl TryFrom<RawMode> for ModeTryFrom {
    type Error = &'static str;

    fn try_from(raw: RawMode) -> Result<Self, Self::Error> {
        match raw.0.as_str() {
            "fast" => Ok(Self::Fast),
            "safe" => Ok(Self::Safe),
            _ => Err("invalid mode"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(content = "data", versions(1: Self))]
#[serde(from = "String", into = "String")]
struct UnitMarker;

impl From<String> for UnitMarker {
    fn from(_: String) -> Self {
        Self
    }
}

impl From<UnitMarker> for String {
    fn from(_: UnitMarker) -> Self {
        Self::from("UNIT_MARKER")
    }
}

#[test]
fn container_from_try_from_into_struct_enum_and_unit() {
    let clamped: ClampedPercent =
        serde_json::from_str(r#"{"version":1,"data":{"pct":150}}"#).expect("from ClampedPercent");
    assert_eq!(
        clamped,
        ClampedPercent { pct: 100 },
        "from should clamp pct to 100"
    );
    let clamped_json = serde_json::to_string(&clamped).expect("into ClampedPercent");
    assert_eq!(
        clamped_json, r#"{"version":1,"data":{"pct":100}}"#,
        "into should serialize via RawPercent"
    );

    assert!(
        serde_json::from_str::<ValidatedPercent>(r#"{"version":1,"data":{"pct":150}}"#).is_err(),
        "try_from must reject pct > 100"
    );
    let valid_pct: ValidatedPercent =
        serde_json::from_str(r#"{"version":1,"data":{"pct":75}}"#).expect("try_from ValidatedPercent");
    assert_eq!(
        valid_pct,
        ValidatedPercent { pct: 75 },
        "valid pct should succeed"
    );

    // Enum from + into
    let mode: ModeFromInto = serde_json::from_str(r#"{"version":1,"data":"fast"}"#).expect("enum from");
    assert_eq!(mode, ModeFromInto::Fast, "enum from should map fast -> Fast");
    let mode_json = serde_json::to_string(&mode).expect("enum into");
    assert_eq!(
        mode_json, r#"{"version":1,"data":"fast"}"#,
        "enum into should serialize via RawMode"
    );

    // Enum try_from
    let ok_mode: ModeTryFrom =
        serde_json::from_str(r#"{"version":1,"data":"safe"}"#).expect("enum try_from ok");
    assert_eq!(ok_mode, ModeTryFrom::Safe, "enum try_from should accept safe");
    assert!(
        serde_json::from_str::<ModeTryFrom>(r#"{"version":1,"data":"unknown"}"#).is_err(),
        "enum try_from should reject unknown"
    );

    // Unit struct with #[serde(into = "String")]
    let marker_json = serde_json::to_string(&UnitMarker).expect("unit struct into");
    assert_eq!(
        marker_json, r#"{"version":1,"data":"UNIT_MARKER"}"#,
        "unit struct into should serialize as UNIT_MARKER"
    );
    let marker_back: UnitMarker = serde_json::from_str(&marker_json).expect("unit struct from");
    assert_eq!(marker_back, UnitMarker, "unit struct should roundtrip");
}

// =========================================================================
// 6. Container: #[serde(bound(...))], #[serde(crate = ...)], and generics
//    with #[serde(default)], #[serde(from/try_from/into)], generic skip_serializing_if
// =========================================================================

mod reexported_serde {
    pub use serde::*;
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(versions(1: Self))]
#[serde(
    crate = "reexported_serde",
    bound(serialize = "T: Serialize", deserialize = "T: Deserialize<'de>")
)]
struct BoundedBox<T> {
    item: T,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct NonSerdeMarker;

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(versions(1: Self))]
#[serde(bound = "")]
struct PhantomTagged<T> {
    value: u32,
    #[serde(skip)]
    marker: core::marker::PhantomData<T>,
}

fn is_default<T: Default + PartialEq>(val: &T) -> bool {
    *val == T::default()
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(versions(1: Self))]
#[serde(default, bound(serialize = "T: Serialize + Default + PartialEq"))]
struct GenericDefaultAndSkip<T: Default + PartialEq> {
    #[serde(skip_serializing_if = "is_default")]
    concrete_count: u32,
    #[serde(skip_serializing_if = "is_default")]
    generic_val: T,
}

impl<T: Default + PartialEq> Default for GenericDefaultAndSkip<T> {
    fn default() -> Self {
        Self {
            concrete_count: 0,
            generic_val: T::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct GenericRaw<T> {
    inner: T,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(content = "data", versions(1: Self))]
#[serde(from = "GenericRaw<T>", into = "GenericRaw<T>")]
struct GenericFromInto<T: Clone> {
    inner: T,
}

impl<T: Clone> From<GenericRaw<T>> for GenericFromInto<T> {
    fn from(raw: GenericRaw<T>) -> Self {
        Self { inner: raw.inner }
    }
}

impl<T: Clone> From<GenericFromInto<T>> for GenericRaw<T> {
    fn from(val: GenericFromInto<T>) -> Self {
        Self { inner: val.inner }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(content = "data", versions(1: Self))]
#[serde(try_from = "GenericRaw<T>")]
struct GenericTryFrom<T> {
    inner: T,
}

impl<T> TryFrom<GenericRaw<T>> for GenericTryFrom<T> {
    type Error = &'static str;

    fn try_from(raw: GenericRaw<T>) -> Result<Self, Self::Error> {
        Ok(Self { inner: raw.inner })
    }
}

#[test]
fn container_bound_crate_and_generic_serde_attrs() {
    let boxed = BoundedBox { item: 123_u32 };
    let boxed_json = serde_json::to_string(&boxed).expect("serialize BoundedBox");
    assert_eq!(
        serde_json::from_str::<BoundedBox<u32>>(&boxed_json).expect("de BoundedBox"),
        boxed,
        "BoundedBox should roundtrip"
    );

    let phantom: PhantomTagged<NonSerdeMarker> = PhantomTagged {
        value: 5,
        marker: core::marker::PhantomData,
    };
    let phantom_json = serde_json::to_string(&phantom).expect("serialize PhantomTagged");
    assert_eq!(
        serde_json::from_str::<PhantomTagged<NonSerdeMarker>>(&phantom_json).expect("de PhantomTagged"),
        phantom,
        "PhantomTagged with bound = \"\" should roundtrip without T: Serialize/Deserialize"
    );

    // Generic #[serde(default)] + generic skip_serializing_if on both concrete and generic fields
    let empty_gen: GenericDefaultAndSkip<String> =
        serde_json::from_str(r#"{"version":1}"#).expect("generic default should parse");
    assert_eq!(
        empty_gen,
        GenericDefaultAndSkip {
            concrete_count: 0,
            generic_val: String::new(),
        },
        "generic #[serde(default)] should fill missing fields"
    );
    let empty_gen_json = serde_json::to_string(&empty_gen).expect("serialize default generic");
    assert!(
        !empty_gen_json.contains("concrete_count") && !empty_gen_json.contains("generic_val"),
        "is_default should omit default concrete & generic fields: {empty_gen_json}"
    );

    let populated_gen = GenericDefaultAndSkip {
        concrete_count: 3,
        generic_val: String::from("hi"),
    };
    let pop_json = serde_json::to_string(&populated_gen).expect("serialize populated generic");
    assert!(
        pop_json.contains(r#""concrete_count":3"#) && pop_json.contains(r#""generic_val":"hi""#),
        "non-default concrete & generic fields should be serialized: {pop_json}"
    );

    // Generic from / into / try_from
    let gfi = GenericFromInto {
        inner: String::from("abc"),
    };
    let gfi_json = serde_json::to_string(&gfi).expect("serialize GenericFromInto");
    assert_eq!(
        serde_json::from_str::<GenericFromInto<String>>(&gfi_json).expect("de GenericFromInto"),
        gfi,
        "GenericFromInto should roundtrip"
    );

    let gtf: GenericTryFrom<u32> =
        serde_json::from_str(r#"{"version":1,"data":{"inner":77}}"#).expect("de GenericTryFrom");
    assert_eq!(
        gtf,
        GenericTryFrom { inner: 77 },
        "GenericTryFrom should deserialize"
    );
}

// =========================================================================
// 7. Field attributes: skip, skip_serializing, skip_deserializing,
//    skip_serializing_if, serialize_with, deserialize_with, with,
//    default, default = "path", flatten, borrow, rename, alias,
//    with + skip_serializing / skip_deserializing
// =========================================================================

fn default_tag_label() -> String {
    String::from("standard")
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde skip_serializing_if requires &T signature"
)]
const fn is_zero_u32(val: &u32) -> bool {
    *val == 0
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde serialize_with requires &T signature"
)]
fn ser_doubled<S: Serializer>(val: &u32, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_u32(val.saturating_mul(2))
}

fn de_halved<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    let raw = u32::deserialize(deserializer)?;
    Ok(raw / 2)
}

mod csv_u16_list {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(vals: &[u16], serializer: S) -> Result<S::Ok, S::Error> {
        let joined: Vec<String> = vals.iter().map(ToString::to_string).collect();
        serializer.serialize_str(&joined.join(","))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u16>, D::Error> {
        let s = String::deserialize(deserializer)?;
        if s.is_empty() {
            return Ok(Vec::new());
        }
        s.split(',')
            .map(|p| p.parse::<u16>().map_err(serde::de::Error::custom))
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
struct ExtraMetadata {
    region: String,
    #[serde(flatten)]
    extras: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(versions(1: Self))]
struct RichFields<'a> {
    #[serde(
        rename(serialize = "displayName", deserialize = "displayName"),
        alias = "name"
    )]
    display_name: String,

    #[serde(default)]
    retries: u32,

    #[serde(default = "default_tag_label")]
    label: String,

    #[serde(skip_serializing_if = "Option::is_none", default)]
    optional_note: Option<String>,

    #[serde(skip_serializing_if = "is_zero_u32", default)]
    bonus_points: u32,

    #[serde(skip_serializing_if = "is_default", default)]
    extra_lives: u32,

    #[serde(serialize_with = "ser_doubled", deserialize_with = "de_halved")]
    half_value: u32,

    #[serde(with = "csv_u16_list")]
    ports: Vec<u16>,

    #[serde(skip)]
    runtime_cache: u64,

    #[serde(skip_serializing, default)]
    write_only_token: String,

    #[serde(skip_deserializing)]
    read_only_flag: bool,

    #[serde(borrow)]
    borrowed_slice: Cow<'a, str>,

    #[serde(flatten)]
    meta: ExtraMetadata,
}

#[test]
fn field_level_serde_attributes_comprehensive() {
    let rich_json = r#"{"version":1,"name":"Alice","half_value":20,"ports":"80,443","write_only_token":"tok","borrowed_slice":"hi","region":"us-east","tier":"gold"}"#;
    let rich: RichFields<'_> = serde_json::from_str(rich_json).expect("de RichFields");
    assert_eq!(
        rich.display_name, "Alice",
        "alias should deserialize display_name"
    );
    assert_eq!(rich.retries, 0, "default should set retries = 0");
    assert_eq!(rich.label, "standard", "default = path should set label");
    assert_eq!(rich.optional_note, None, "default Option should be None");
    assert_eq!(rich.bonus_points, 0, "default bonus_points should be 0");
    assert_eq!(rich.extra_lives, 0, "default extra_lives should be 0");
    assert_eq!(rich.half_value, 10, "deserialize_with should halve 20 -> 10");
    assert_eq!(rich.ports, vec![80, 443], "with module should parse CSV ports");
    assert_eq!(rich.runtime_cache, 0, "skip should default runtime_cache");
    assert_eq!(
        rich.write_only_token, "tok",
        "skip_serializing still deserializes"
    );
    assert!(!rich.read_only_flag, "skip_deserializing defaults read_only_flag");
    assert_eq!(rich.borrowed_slice, "hi", "borrow should deserialize Cow");
    assert_eq!(rich.meta.region, "us-east", "flatten should capture region");
    assert_eq!(
        rich.meta.extras.get("tier").map(String::as_str),
        Some("gold"),
        "nested flatten should capture tier"
    );

    let rich_out = serde_json::to_string(&rich).expect("ser RichFields");
    assert!(
        rich_out.contains(r#""displayName":"Alice""#),
        "rename serialize should emit displayName: {rich_out}"
    );
    assert!(
        !rich_out.contains("optional_note"),
        "skip_serializing_if Option::is_none should omit None: {rich_out}"
    );
    assert!(
        !rich_out.contains("bonus_points"),
        "skip_serializing_if custom fn should omit 0: {rich_out}"
    );
    assert!(
        !rich_out.contains("extra_lives"),
        "skip_serializing_if generic is_default should omit 0: {rich_out}"
    );
    assert!(
        rich_out.contains(r#""half_value":20"#),
        "serialize_with should double 10 -> 20: {rich_out}"
    );
    assert!(
        rich_out.contains(r#""ports":"80,443""#),
        "with module should format CSV ports: {rich_out}"
    );
    assert!(
        !rich_out.contains("write_only_token"),
        "skip_serializing should omit write_only_token: {rich_out}"
    );
    assert!(
        rich_out.contains(r#""read_only_flag":false"#),
        "skip_deserializing still serializes read_only_flag: {rich_out}"
    );
}

// `with` combined with `skip_serializing` (only `deserialize` exists in module)
// and `with` combined with `skip_deserializing` (only `serialize` exists in module).
mod de_only_with_mod {
    use serde::{Deserialize, Deserializer};

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
        Ok(u32::deserialize(deserializer)?.saturating_add(10))
    }
}

mod ser_only_with_mod {
    use serde::Serializer;

    #[allow(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde with::serialize requires &T signature"
    )]
    pub fn serialize<S: Serializer>(val: &u32, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u32(val.saturating_add(100))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(versions(1: Self))]
struct WithAndDirectionalSkip {
    #[serde(with = "de_only_with_mod", skip_serializing)]
    in_only: u32,
    #[serde(with = "ser_only_with_mod", skip_deserializing)]
    out_only: u32,
}

#[test]
fn with_combined_with_skip_serializing_and_skip_deserializing() {
    let parsed: WithAndDirectionalSkip = serde_json::from_str(r#"{"version":1,"in_only":5,"out_only":999}"#)
        .expect("WithAndDirectionalSkip should deserialize");
    assert_eq!(parsed.in_only, 15, "de_only_with_mod should add 10");
    assert_eq!(
        parsed.out_only, 0,
        "skip_deserializing should default out_only to 0"
    );

    let value = WithAndDirectionalSkip {
        in_only: 5,
        out_only: 7,
    };
    let out = serde_json::to_string(&value).expect("WithAndDirectionalSkip should serialize");
    assert!(
        !out.contains("in_only"),
        "skip_serializing must omit in_only: {out}"
    );
    assert!(
        out.contains(r#""out_only":107"#),
        "ser_only_with_mod should add 100: {out}"
    );
}

// =========================================================================
// 8. Generic `serialize_with` using a custom trait NOT implemented for `&T`
//    on both a struct field and a tuple enum variant
// =========================================================================

trait CustomHex {
    fn to_hex(&self) -> String;
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct HexNum(u32);

// Intentionally implemented ONLY for `HexNum` (not `&HexNum`), verifying that
// the generated dereferencing shim passes `&T` (not `&&T`) to `ser_custom_hex`.
impl CustomHex for HexNum {
    fn to_hex(&self) -> String {
        format!("{:#x}", self.0)
    }
}

fn ser_custom_hex<T: CustomHex, S: Serializer>(val: &T, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&val.to_hex())
}

fn ser_custom_hex_pair<T: CustomHex, S: Serializer>(a: &T, b: &T, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&format!("{}:{}", a.to_hex(), b.to_hex()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(versions(1: Self))]
#[serde(bound(serialize = "T: CustomHex", deserialize = "T: Deserialize<'de>"))]
struct GenericSerializeWithStruct<T> {
    #[serde(serialize_with = "ser_custom_hex")]
    code: T,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(content = "data", versions(1: Self))]
#[serde(bound(serialize = "T: CustomHex", deserialize = "T: Deserialize<'de>"))]
enum GenericSerializeWithEnum<T> {
    #[serde(serialize_with = "ser_custom_hex_pair")]
    Pair(T, T),
}

#[test]
fn generic_serialize_with_trait_not_impl_for_ref_struct_and_tuple_variant() {
    let s = GenericSerializeWithStruct { code: HexNum(255) };
    let s_json = serde_json::to_string(&s).expect("serialize GenericSerializeWithStruct");
    assert_eq!(
        s_json, r#"{"version":1,"code":"0xff"}"#,
        "struct field generic serialize_with should deref &T"
    );

    let e = GenericSerializeWithEnum::Pair(HexNum(10), HexNum(16));
    let e_json = serde_json::to_string(&e).expect("serialize GenericSerializeWithEnum");
    assert_eq!(
        e_json, r#"{"version":1,"data":{"Pair":"0xa:0x10"}}"#,
        "tuple variant generic serialize_with should deref each &T"
    );
}

// =========================================================================
// 9. Enum container + variant attributes & identifier enums
// =========================================================================

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde variant serialize_with requires &T signature"
)]
fn ser_pair_variant<S: Serializer>(a: &u32, b: &u32, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&format!("{a}:{b}"))
}

fn de_pair_variant<'de, D: Deserializer<'de>>(deserializer: D) -> Result<(u32, u32), D::Error> {
    let s = String::deserialize(deserializer)?;
    let (left, right) = s
        .split_once(':')
        .ok_or_else(|| serde::de::Error::custom("expected a:b"))?;
    let a = left.parse::<u32>().map_err(serde::de::Error::custom)?;
    let b = right.parse::<u32>().map_err(serde::de::Error::custom)?;
    Ok((a, b))
}

mod custom_variant_mod {
    use serde::{Deserialize, Deserializer, Serializer};

    #[allow(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde with::serialize requires &T signature"
    )]
    pub fn serialize<S: Serializer>(val: &u32, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u32(val + 1)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
        Ok(u32::deserialize(deserializer)?.saturating_sub(1))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(content = "data", versions(1: Self))]
#[serde(
    tag = "kind",
    content = "payload",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
enum AdjacentlyTaggedEvent<'a> {
    #[serde(rename = "player_joined", alias = "joined")]
    PlayerJoined { player_id: u64, team_name: String },

    #[serde(rename_all = "kebab-case")]
    MatchEnded { winning_team: String },

    #[serde(serialize_with = "ser_pair_variant", deserialize_with = "de_pair_variant")]
    ScorePair(u32, u32),

    #[serde(with = "custom_variant_mod")]
    CustomCode(u32),

    #[serde(borrow)]
    RawNote(Cow<'a, str>),

    #[serde(skip)]
    #[allow(dead_code, reason = "exercises #[serde(skip)] variant")]
    InternalOnly(u8),

    #[serde(skip_serializing)]
    LegacyInputOnly,

    #[serde(skip_deserializing)]
    OutboundOnly,

    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(content = "data", versions(1: Self))]
#[serde(untagged, expecting = "an integer or string value")]
enum UntaggedValue {
    Number(i64),
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(content = "data", versions(1: Self))]
enum MixedUntaggedVariantEnum {
    Tagged {
        id: u32,
    },
    #[serde(untagged)]
    Fallback(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(content = "data", serialize = false, versions(1: Self))]
#[serde(variant_identifier)]
enum VariantId {
    Alpha,
    Beta,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[backwards_compat(content = "data", serialize = false, versions(1: Self))]
#[serde(field_identifier)]
enum FieldId {
    Host,
    Port,
    Other(String),
}

#[test]
fn enum_adjacently_tagged_variant_attrs() {
    let joined: AdjacentlyTaggedEvent<'_> = serde_json::from_str(
        r#"{"version":1,"data":{"kind":"joined","payload":{"playerId":7,"teamName":"Red"}}}"#,
    )
    .expect("de PlayerJoined via alias");
    assert_eq!(
        joined,
        AdjacentlyTaggedEvent::PlayerJoined {
            player_id: 7,
            team_name: String::from("Red"),
        },
        "alias + rename_all_fields should deserialize PlayerJoined"
    );

    let ended = AdjacentlyTaggedEvent::MatchEnded {
        winning_team: String::from("Blue"),
    };
    let ended_json = serde_json::to_string(&ended).expect("ser MatchEnded");
    assert!(
        ended_json.contains(r#""winning-team":"Blue""#),
        "variant rename_all = kebab-case should override container rename_all_fields: {ended_json}"
    );
    assert_eq!(
        serde_json::from_str::<AdjacentlyTaggedEvent<'_>>(&ended_json).expect("de MatchEnded"),
        ended,
        "MatchEnded should roundtrip"
    );

    let pair = AdjacentlyTaggedEvent::ScorePair(3, 5);
    let pair_json = serde_json::to_string(&pair).expect("ser ScorePair");
    assert!(
        pair_json.contains(r#""3:5""#),
        "variant serialize_with should format pair: {pair_json}"
    );
    assert_eq!(
        serde_json::from_str::<AdjacentlyTaggedEvent<'_>>(&pair_json).expect("de ScorePair"),
        pair,
        "ScorePair should roundtrip"
    );

    let custom = AdjacentlyTaggedEvent::CustomCode(41);
    let custom_json = serde_json::to_string(&custom).expect("ser CustomCode");
    assert!(
        custom_json.contains("42"),
        "variant #[serde(with)] should serialize 41 + 1 = 42: {custom_json}"
    );
    assert_eq!(
        serde_json::from_str::<AdjacentlyTaggedEvent<'_>>(&custom_json).expect("de CustomCode"),
        custom,
        "CustomCode should roundtrip"
    );

    let note: AdjacentlyTaggedEvent<'_> =
        serde_json::from_str(r#"{"version":1,"data":{"kind":"raw_note","payload":"hello"}}"#)
            .expect("de RawNote");
    assert_eq!(
        note,
        AdjacentlyTaggedEvent::RawNote(Cow::Borrowed("hello")),
        "variant #[serde(borrow)] should borrow Cow"
    );

    // skip_serializing variant deserializes, errors on serialize
    let legacy: AdjacentlyTaggedEvent<'_> =
        serde_json::from_str(r#"{"version":1,"data":{"kind":"legacy_input_only"}}"#)
            .expect("de LegacyInputOnly");
    assert_eq!(
        legacy,
        AdjacentlyTaggedEvent::LegacyInputOnly,
        "LegacyInputOnly should deserialize"
    );
    assert!(
        serde_json::to_string(&legacy).is_err(),
        "skip_serializing variant should fail serialization"
    );

    // skip_deserializing variant serializes, falls through to Unknown on deserialize
    let outbound_json =
        serde_json::to_string(&AdjacentlyTaggedEvent::OutboundOnly).expect("ser OutboundOnly");
    assert!(
        outbound_json.contains("outbound_only"),
        "skip_deserializing variant should still serialize: {outbound_json}"
    );

    // Unit #[serde(other)] variant under adjacent tagging has no "payload" field
    let unknown: AdjacentlyTaggedEvent<'_> =
        serde_json::from_str(r#"{"version":1,"data":{"kind":"future_event"}}"#).expect("de #[serde(other)]");
    assert_eq!(
        unknown,
        AdjacentlyTaggedEvent::Unknown,
        "#[serde(other)] should catch unknown variant tags"
    );
}

#[test]
fn enum_untagged_and_identifier_attrs() {
    let uval_num: UntaggedValue =
        serde_json::from_str(r#"{"version":1,"data":42}"#).expect("de UntaggedValue number");
    assert_eq!(
        uval_num,
        UntaggedValue::Number(42),
        "untagged enum should parse number"
    );
    let uval_txt: UntaggedValue =
        serde_json::from_str(r#"{"version":1,"data":"hello"}"#).expect("de UntaggedValue text");
    assert_eq!(
        uval_txt,
        UntaggedValue::Text(String::from("hello")),
        "untagged enum should parse text"
    );

    let mixed_tagged: MixedUntaggedVariantEnum =
        serde_json::from_str(r#"{"version":1,"data":{"Tagged":{"id":9}}}"#)
            .expect("de MixedUntaggedVariantEnum tagged");
    assert_eq!(
        mixed_tagged,
        MixedUntaggedVariantEnum::Tagged { id: 9 },
        "tagged variant should parse"
    );
    let mixed_fb: MixedUntaggedVariantEnum = serde_json::from_str(r#"{"version":1,"data":"fallback"}"#)
        .expect("de MixedUntaggedVariantEnum fallback");
    assert_eq!(
        mixed_fb,
        MixedUntaggedVariantEnum::Fallback(String::from("fallback")),
        "untagged variant should parse fallback string"
    );

    let vid: VariantId = serde_json::from_str(r#"{"version":1,"data":"Beta"}"#).expect("de VariantId");
    assert_eq!(vid, VariantId::Beta, "variant_identifier should parse Beta");

    let fid: FieldId = serde_json::from_str(r#"{"version":1,"data":"unknown_field"}"#).expect("de FieldId");
    assert_eq!(
        fid,
        FieldId::Other(String::from("unknown_field")),
        "field_identifier should capture unknown field"
    );
}

// =========================================================================
// 10. Complete #[serde(skip)] field omission from shadow wire types
// =========================================================================

#[derive(Debug, Default, PartialEq, Eq)]
struct NonSerdeDefault(u32);

#[derive(Debug, PartialEq, Eq)]
struct NonSerdeNoDefault(u32);

const fn custom_skipped_default() -> NonSerdeNoDefault {
    NonSerdeNoDefault(77)
}

#[derive(Debug, PartialEq, Eq)]
#[backwards_compat(versions(1: Self))]
struct StructWithCompleteSkips {
    id: u32,
    #[serde(skip)]
    cache: NonSerdeDefault,
    #[serde(skip, default = "custom_skipped_default")]
    custom: NonSerdeNoDefault,
    #[serde(skip_serializing, skip_deserializing)]
    both_dirs: NonSerdeDefault,
}

#[derive(Debug, PartialEq, Eq)]
#[backwards_compat(versions(1: Self))]
struct AllFieldsSkippedInternal {
    #[serde(skip)]
    cache: NonSerdeDefault,
}

#[derive(Debug, PartialEq, Eq)]
#[backwards_compat(content = "data", versions(1: Self))]
struct AllFieldsSkippedAdjacent {
    #[serde(skip)]
    cache: NonSerdeDefault,
}

#[derive(Debug, PartialEq, Eq)]
#[backwards_compat(deserialize = false, versions(1: Self))]
struct SerOnlyWithNonDefaultSkipped {
    id: u32,
    #[serde(skip)]
    handle: NonSerdeNoDefault,
}

#[derive(Debug, PartialEq, Eq)]
#[backwards_compat(versions(1: Self))]
#[serde(default)]
struct ContainerDefaultWithSkipped {
    id: u32,
    #[serde(skip)]
    from_container_default: NonSerdeNoDefault,
}

impl Default for ContainerDefaultWithSkipped {
    fn default() -> Self {
        Self {
            id: 10,
            from_container_default: NonSerdeNoDefault(99),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
#[backwards_compat(content = "data", versions(1: Self))]
struct Tuple3WithSkip(u32, #[serde(skip)] NonSerdeDefault, u64);

#[derive(Debug, PartialEq, Eq)]
#[backwards_compat(content = "data", versions(1: Self))]
struct Tuple2WithSkip(u32, #[serde(skip)] NonSerdeDefault);

#[derive(Debug, PartialEq, Eq)]
#[backwards_compat(content = "data", versions(1: Self))]
enum EnumWithSkippedFields {
    Named {
        id: u32,
        #[serde(skip)]
        cache: NonSerdeDefault,
        #[serde(skip, default = "custom_skipped_default")]
        custom: NonSerdeNoDefault,
    },
    Tuple3(u32, #[serde(skip)] NonSerdeDefault, u64),
    Tuple2(u32, #[serde(skip)] NonSerdeDefault),
    SingleSkipped(#[serde(skip, default = "custom_skipped_default")] NonSerdeNoDefault),
}

#[derive(Debug, PartialEq, Eq)]
#[backwards_compat(versions(1: Self))]
struct GenericWithOnlySkippedUse<T> {
    id: u32,
    #[serde(skip)]
    marker: core::marker::PhantomData<T>,
}

#[test]
fn complete_serde_skip_omission_structs_tuples_enums_and_generics() {
    // 1. Named struct with #[serde(skip)], #[serde(skip, default = "...")], and both directional skips
    let s = StructWithCompleteSkips {
        id: 5,
        cache: NonSerdeDefault(123),
        custom: NonSerdeNoDefault(456),
        both_dirs: NonSerdeDefault(789),
    };
    let s_json = serde_json::to_string(&s).expect("serialize StructWithCompleteSkips");
    assert_eq!(
        s_json, r#"{"version":1,"id":5}"#,
        "skipped fields must not be serialized"
    );
    let s_de: StructWithCompleteSkips =
        serde_json::from_str(&s_json).expect("deserialize StructWithCompleteSkips");
    assert_eq!(
        s_de,
        StructWithCompleteSkips {
            id: 5,
            cache: NonSerdeDefault(0),
            custom: NonSerdeNoDefault(77),
            both_dirs: NonSerdeDefault(0),
        }
    );

    // 2. All fields skipped (internal + adjacent)
    let all_int = AllFieldsSkippedInternal {
        cache: NonSerdeDefault(42),
    };
    let all_int_json = serde_json::to_string(&all_int).expect("ser AllFieldsSkippedInternal");
    assert_eq!(all_int_json, r#"{"version":1}"#);
    assert_eq!(
        serde_json::from_str::<AllFieldsSkippedInternal>(&all_int_json).expect("de AllFieldsSkippedInternal"),
        AllFieldsSkippedInternal {
            cache: NonSerdeDefault(0),
        }
    );

    let all_adj = AllFieldsSkippedAdjacent {
        cache: NonSerdeDefault(42),
    };
    let all_adj_json = serde_json::to_string(&all_adj).expect("ser AllFieldsSkippedAdjacent");
    assert_eq!(all_adj_json, r#"{"version":1,"data":{}}"#);
    assert_eq!(
        serde_json::from_str::<AllFieldsSkippedAdjacent>(&all_adj_json).expect("de AllFieldsSkippedAdjacent"),
        AllFieldsSkippedAdjacent {
            cache: NonSerdeDefault(0),
        }
    );

    // 3. deserialize = false with non-Default, non-Serde skipped field
    let ser_only = SerOnlyWithNonDefaultSkipped {
        id: 8,
        handle: NonSerdeNoDefault(999),
    };
    assert_eq!(
        serde_json::to_string(&ser_only).expect("ser SerOnlyWithNonDefaultSkipped"),
        r#"{"version":1,"id":8}"#
    );

    // 4. Container #[serde(default)] preserves container-default value for skipped field
    let cd: ContainerDefaultWithSkipped =
        serde_json::from_str(r#"{"version":1,"id":3}"#).expect("de ContainerDefaultWithSkipped");
    assert_eq!(
        cd,
        ContainerDefaultWithSkipped {
            id: 3,
            from_container_default: NonSerdeNoDefault(99),
        }
    );
    assert_eq!(
        serde_json::to_string(&cd).expect("ser ContainerDefaultWithSkipped"),
        r#"{"version":1,"id":3}"#
    );

    // 5. Tuple structs preserve Style::Tuple wire format ([1, 2] and [1], not scalar 1)
    let t3 = Tuple3WithSkip(1, NonSerdeDefault(99), 2);
    let t3_json = serde_json::to_string(&t3).expect("ser Tuple3WithSkip");
    assert_eq!(t3_json, r#"{"version":1,"data":[1,2]}"#);
    assert_eq!(
        serde_json::from_str::<Tuple3WithSkip>(&t3_json).expect("de Tuple3WithSkip"),
        Tuple3WithSkip(1, NonSerdeDefault(0), 2)
    );

    let t2 = Tuple2WithSkip(1, NonSerdeDefault(99));
    let t2_json = serde_json::to_string(&t2).expect("ser Tuple2WithSkip");
    assert_eq!(
        t2_json, r#"{"version":1,"data":[1]}"#,
        "2-field tuple struct with 1 skipped field must remain a 1-element JSON array"
    );
    assert_eq!(
        serde_json::from_str::<Tuple2WithSkip>(&t2_json).expect("de Tuple2WithSkip"),
        Tuple2WithSkip(1, NonSerdeDefault(0))
    );

    // 6. Enum variants with skipped fields
    let e_named = EnumWithSkippedFields::Named {
        id: 4,
        cache: NonSerdeDefault(5),
        custom: NonSerdeNoDefault(6),
    };
    let e_named_json = serde_json::to_string(&e_named).expect("ser Named");
    assert_eq!(e_named_json, r#"{"version":1,"data":{"Named":{"id":4}}}"#);
    assert_eq!(
        serde_json::from_str::<EnumWithSkippedFields>(&e_named_json).expect("de Named"),
        EnumWithSkippedFields::Named {
            id: 4,
            cache: NonSerdeDefault(0),
            custom: NonSerdeNoDefault(77),
        }
    );

    let e_t3 = EnumWithSkippedFields::Tuple3(10, NonSerdeDefault(5), 20);
    let e_t3_json = serde_json::to_string(&e_t3).expect("ser Tuple3");
    assert_eq!(e_t3_json, r#"{"version":1,"data":{"Tuple3":[10,20]}}"#);
    assert_eq!(
        serde_json::from_str::<EnumWithSkippedFields>(&e_t3_json).expect("de Tuple3"),
        EnumWithSkippedFields::Tuple3(10, NonSerdeDefault(0), 20)
    );

    let e_t2 = EnumWithSkippedFields::Tuple2(10, NonSerdeDefault(5));
    let e_t2_json = serde_json::to_string(&e_t2).expect("ser Tuple2");
    assert_eq!(e_t2_json, r#"{"version":1,"data":{"Tuple2":[10]}}"#);
    assert_eq!(
        serde_json::from_str::<EnumWithSkippedFields>(&e_t2_json).expect("de Tuple2"),
        EnumWithSkippedFields::Tuple2(10, NonSerdeDefault(0))
    );

    let e_single = EnumWithSkippedFields::SingleSkipped(NonSerdeNoDefault(5));
    let e_single_json = serde_json::to_string(&e_single).expect("ser SingleSkipped");
    assert_eq!(
        e_single_json, r#"{"version":1,"data":"SingleSkipped"}"#,
        "1-field tuple variant with skipped field must serialize as a unit variant"
    );
    assert_eq!(
        serde_json::from_str::<EnumWithSkippedFields>(&e_single_json).expect("de SingleSkipped"),
        EnumWithSkippedFields::SingleSkipped(NonSerdeNoDefault(77))
    );

    // 7. Generic named struct with orphaned type param handled by synthetic PhantomData
    let g: GenericWithOnlySkippedUse<NonSerdeNoDefault> = GenericWithOnlySkippedUse {
        id: 11,
        marker: core::marker::PhantomData,
    };
    let g_json = serde_json::to_string(&g).expect("ser GenericWithOnlySkippedUse");
    assert_eq!(g_json, r#"{"version":1,"id":11}"#);
    assert_eq!(
        serde_json::from_str::<GenericWithOnlySkippedUse<NonSerdeNoDefault>>(&g_json)
            .expect("de GenericWithOnlySkippedUse"),
        g
    );
}

//! Desktop & CLI application configuration evolving across 6 schemas (2 unversioned + 4 versioned).
//!
//! # Scenario
//! A developer tool originally shipped *two* different unversioned JSON config layouts before
//! adopting `backwards-compat`. Once versioned with `tag = "schema_version"`, the schema evolved
//! linearly from v1 -> v2 -> v3 -> v4 (current):
//! - Two unversioned (`_`) legacy formats probed in declaration order:
//!   1. `LegacyEditorConfig` (had `theme` + `tab_size`)
//!   2. `LegacyMinimalConfig` (only had `workspace_dir`)
//! - `1`: `AppConfigV1` (`#[cold]`) — first tagged schema, flat settings
//! - `2`: `AppConfigV2` (`#[cold]`) — grouped editor + telemetry flags
//! - `3`: `AppConfigV3` — added plugin list and update channel
//! - `4`: `AppConfig` (`#[current]`) — structured `EditorSettings` and `UpdateChannel`
//!
//! # Features Demonstrated
//! - Internal tagging (`tag = "schema_version"`) with integer version tags
//! - Multi-untagged (`_`) fallback probing in declaration order
//! - Sequential infallible `From` migration chain
//! - Per-version `#[cold]` outlining on ancient schemas to keep the v4 hot path compact
//! - First-class Serde attributes: container `#[serde(default)]`, field `#[serde(alias = ...)]`,
//!   `#[serde(skip_serializing_if = ...)]` (both std methods and generic predicates), and
//!   `#[serde(skip)]` (omitted completely from generated shadow wire types)
//! - `Migrated<AppConfig>` to detect whether a user's config file was upgraded on load
//! - `BackwardsCompat` metadata constants (`CURRENT_VERSION`, `SUPPORTED_VERSIONS`, `TAGGING`, etc.)
//! - Optional `schemars::JsonSchema` generation (`cargo run --example app_config --features schemars`)
//! - Multi-format compatibility: JSON, JSON5, TOML, and YAML

use core::hint::black_box;

use backwards_compat::{BackwardsCompat, Migrated, Tagging, backwards_compat};
use serde::{Deserialize, Serialize};

/// Unversioned legacy layout #1 (pre-1.0 editor-focused config).
///
/// Tried first when an incoming payload has no `schema_version` field.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
struct LegacyEditorConfig {
    workspace_dir: String,
    theme: String,
    tab_size: u8,
}

/// Unversioned legacy layout #2 (earliest minimal CLI config).
///
/// Tried second if `LegacyEditorConfig` fails to deserialize.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
struct LegacyMinimalConfig {
    workspace_dir: String,
}

/// Schema v1: first tagged version.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
struct AppConfigV1 {
    workspace_dir: String,
    theme: String,
    tab_size: u8,
    telemetry: bool,
}

/// Schema v2: introduced soft-wrap and line numbers.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
struct AppConfigV2 {
    workspace_dir: String,
    theme: String,
    tab_size: u8,
    soft_wrap: bool,
    telemetry: bool,
}

/// Schema v3: added plugin list and string update channel.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
struct AppConfigV3 {
    workspace_dir: String,
    theme: String,
    tab_size: u8,
    soft_wrap: bool,
    telemetry: bool,
    plugins: Vec<String>,
    update_channel: String,
}

/// Structured editor preferences introduced in v4.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct EditorSettings {
    theme: String,
    tab_size: u8,
    soft_wrap: bool,
    format_on_save: bool,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            theme: "solarized-dark".to_owned(),
            tab_size: 4,
            soft_wrap: true,
            format_on_save: true,
        }
    }
}

/// Release channel enum introduced in v4.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    #[default]
    Stable,
    Beta,
    Nightly,
}

/// Generic `skip_serializing_if` predicate that omits fields equal to their `Default` value.
fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// Runtime-only metadata that does not implement `Serialize`, `Deserialize`, or `JsonSchema`.
///
/// Because `AppConfig::runtime_cache` carries `#[serde(skip, default)]`, it is completely omitted
/// from the generated shadow wire types and initialized directly via `Default::default()`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct RuntimeCache {
    reload_count: u32,
}

/// Current (v4) application configuration.
///
/// Note for Python developers: `#[cfg_attr(feature = "schemars", derive(...))]` conditionally
/// adds the `JsonSchema` derive only when the Cargo `schemars` feature is enabled at compile time.
#[backwards_compat(
    tag = "schema_version",
    versions(
        #[cold] _: LegacyEditorConfig => 1,
        #[cold] _: LegacyMinimalConfig => 1,
        #[cold] 1: AppConfigV1,
        #[cold] 2: AppConfigV2,
        3: AppConfigV3,
        #[current] 4: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(default)]
pub struct AppConfig {
    #[serde(alias = "work_dir")]
    workspace_dir: String,
    editor: EditorSettings,
    #[serde(skip_serializing_if = "is_default")]
    telemetry: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    plugins: Vec<String>,
    channel: UpdateChannel,
    #[serde(skip, default)]
    runtime_cache: RuntimeCache,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            workspace_dir: ".".to_owned(),
            editor: EditorSettings::default(),
            telemetry: false,
            plugins: Vec::new(),
            channel: UpdateChannel::Stable,
            runtime_cache: RuntimeCache::default(),
        }
    }
}

// Rust's `From` trait defines infallible type conversions, chained automatically by the macro.
impl From<LegacyEditorConfig> for AppConfigV1 {
    fn from(old: LegacyEditorConfig) -> Self {
        Self {
            workspace_dir: old.workspace_dir,
            theme: old.theme,
            tab_size: old.tab_size,
            telemetry: false,
        }
    }
}

impl From<LegacyMinimalConfig> for AppConfigV1 {
    fn from(old: LegacyMinimalConfig) -> Self {
        Self {
            workspace_dir: old.workspace_dir,
            theme: "solarized-dark".to_owned(),
            tab_size: 4,
            telemetry: false,
        }
    }
}

impl From<AppConfigV1> for AppConfigV2 {
    fn from(v1: AppConfigV1) -> Self {
        Self {
            workspace_dir: v1.workspace_dir,
            theme: v1.theme,
            tab_size: v1.tab_size,
            soft_wrap: true,
            telemetry: v1.telemetry,
        }
    }
}

impl From<AppConfigV2> for AppConfigV3 {
    fn from(v2: AppConfigV2) -> Self {
        Self {
            workspace_dir: v2.workspace_dir,
            theme: v2.theme,
            tab_size: v2.tab_size,
            soft_wrap: v2.soft_wrap,
            telemetry: v2.telemetry,
            plugins: Vec::new(),
            update_channel: "stable".to_owned(),
        }
    }
}

impl From<AppConfigV3> for AppConfig {
    fn from(v3: AppConfigV3) -> Self {
        let channel = match v3.update_channel.as_str() {
            "beta" => UpdateChannel::Beta,
            "nightly" => UpdateChannel::Nightly,
            _ => UpdateChannel::Stable,
        };
        Self {
            workspace_dir: v3.workspace_dir,
            editor: EditorSettings {
                theme: v3.theme,
                tab_size: v3.tab_size,
                soft_wrap: v3.soft_wrap,
                format_on_save: true,
            },
            telemetry: v3.telemetry,
            plugins: v3.plugins,
            channel,
            runtime_cache: RuntimeCache::default(),
        }
    }
}

/// Construct a representative current (v4) `AppConfig` instance.
#[must_use]
pub fn sample_config() -> AppConfig {
    AppConfig {
        workspace_dir: "/home/dev/project".to_owned(),
        editor: EditorSettings {
            theme: "catppuccin".to_owned(),
            tab_size: 2,
            soft_wrap: false,
            format_on_save: true,
        },
        telemetry: false,
        plugins: vec!["lsp".to_owned(), "git".to_owned(), "fmt".to_owned()],
        channel: UpdateChannel::Stable,
        runtime_cache: RuntimeCache::default(),
    }
}

fn main() {
    // 1. Inspect compile-time metadata generated by `#[backwards_compat]`.
    assert_eq!(AppConfig::CURRENT_VERSION, 4, "current config schema must be v4");
    assert_eq!(
        AppConfig::SERIALIZE_VERSION,
        4,
        "serialized config schema must default to v4"
    );
    assert_eq!(
        AppConfig::SUPPORTED_VERSIONS,
        &[1, 2, 3, 4],
        "all 4 tagged versions must be registered"
    );
    const {
        assert!(
            AppConfig::ACCEPTS_UNTAGGED,
            "unversioned legacy configs must be accepted"
        );
    }
    assert_eq!(
        AppConfig::TAGGING,
        Tagging::Internal {
            tag: "schema_version"
        },
        "tagging metadata must match macro configuration"
    );

    // 2. Load both unversioned legacy formats via `Migrated<AppConfig>` to detect upgrades.
    let legacy_editor_json = r#"{"workspace_dir":"/srv/app","theme":"nord","tab_size":2}"#;
    let migrated_editor: Migrated<AppConfig> =
        serde_json::from_str(black_box(legacy_editor_json)).expect("decode legacy editor config");
    assert!(
        migrated_editor.was_migrated() && migrated_editor.is_untagged(),
        "legacy editor config must be reported as untagged migration"
    );
    assert_eq!(
        migrated_editor.editor.theme, "nord",
        "Deref allows direct field access on Migrated<T>"
    );

    let legacy_minimal_json = r#"{"workspace_dir":"/srv/minimal"}"#;
    let migrated_minimal: Migrated<AppConfig> =
        serde_json::from_str(black_box(legacy_minimal_json)).expect("decode legacy minimal config");
    assert!(
        migrated_minimal.is_untagged(),
        "minimal legacy config must also be untagged"
    );
    assert_eq!(
        migrated_minimal.into_inner().editor.tab_size,
        4,
        "minimal legacy config should default tab_size to 4"
    );

    // 3. Load historical tagged versions (v1, v2, v3) and current v4 (both tag-first and tag-last).
    let v1_json =
        r#"{"schema_version":1,"workspace_dir":"/home/dev","theme":"gruvbox","tab_size":4,"telemetry":true}"#;
    let from_v1: Migrated<AppConfig> = serde_json::from_str(black_box(v1_json)).expect("decode v1 config");
    assert_eq!(
        from_v1.source_version(),
        Some(1),
        "source version should be recorded as 1"
    );
    assert!(from_v1.was_migrated(), "v1 payload must report migration");

    let v3_json = r#"{"schema_version":3,"workspace_dir":"/home/dev","theme":"catppuccin","tab_size":2,"soft_wrap":false,"telemetry":false,"plugins":["lsp","git"],"update_channel":"nightly"}"#;
    let from_v3: Migrated<AppConfig> = serde_json::from_str(black_box(v3_json)).expect("decode v3 config");
    assert_eq!(
        from_v3.channel,
        UpdateChannel::Nightly,
        "v3 update_channel string must map to UpdateChannel::Nightly"
    );

    // 4. Round-trip current v4 across JSON, JSON5, TOML, and YAML.
    let current = sample_config();
    assert_eq!(
        from_v3.into_inner().channel,
        UpdateChannel::Nightly,
        "v3 update_channel string must map to UpdateChannel::Nightly"
    );
    let encoded_json = serde_json::to_string(black_box(&current)).expect("serialize v4 JSON");
    assert!(
        encoded_json.contains(r#""schema_version":4"#),
        "serialized JSON must carry schema_version 4"
    );
    let roundtrip_json: Migrated<AppConfig> =
        serde_json::from_str(black_box(&encoded_json)).expect("deserialize v4 JSON");
    assert!(
        !roundtrip_json.was_migrated(),
        "current v4 payload must not report migration"
    );
    assert_eq!(
        roundtrip_json.into_inner(),
        current,
        "JSON round-trip must preserve all fields"
    );

    // JSON5 with comments and trailing commas (common for hand-edited developer configs).
    let json5_payload = r#"{
        // User preferences
        schema_version: 2,
        workspace_dir: "/opt/project",
        theme: "dracula",
        tab_size: 2,
        soft_wrap: true,
        telemetry: false,
    }"#;
    let from_json5: AppConfig = json5::from_str(black_box(json5_payload)).expect("decode v2 JSON5 config");
    assert_eq!(
        from_json5.editor.theme, "dracula",
        "JSON5 v2 config must migrate cleanly"
    );

    // TOML round-trip.
    let encoded_toml = toml::to_string(black_box(&current)).expect("serialize v4 TOML");
    let decoded_toml: AppConfig = toml::from_str(black_box(&encoded_toml)).expect("deserialize v4 TOML");
    assert_eq!(decoded_toml, current, "TOML round-trip must preserve all fields");

    // YAML round-trip.
    let encoded_yaml = serde_yaml_ng::to_string(black_box(&current)).expect("serialize v4 YAML");
    let decoded_yaml: AppConfig =
        serde_yaml_ng::from_str(black_box(&encoded_yaml)).expect("deserialize v4 YAML");
    assert_eq!(decoded_yaml, current, "YAML round-trip must preserve all fields");

    // 5. Partial hand-edited v4 config exercising `#[serde(default)]`, `#[serde(alias = ...)]`,
    //    and `#[serde(skip_serializing_if = ...)]` across JSON, TOML, and YAML.
    let partial_v4_json = r#"{"schema_version":4,"work_dir":"/home/dev/minimal"}"#;
    let partial_cfg: AppConfig =
        serde_json::from_str(black_box(partial_v4_json)).expect("decode partial v4 config");
    assert_eq!(
        partial_cfg.workspace_dir, "/home/dev/minimal",
        "alias work_dir must populate workspace_dir"
    );
    assert_eq!(
        partial_cfg.editor,
        EditorSettings::default(),
        "omitted editor settings must use Default"
    );
    assert!(!partial_cfg.telemetry, "omitted telemetry must default to false");
    assert!(
        partial_cfg.plugins.is_empty(),
        "omitted plugins must default to empty"
    );
    assert_eq!(
        partial_cfg.channel,
        UpdateChannel::Stable,
        "omitted channel must default to Stable"
    );

    let mut with_runtime_cache = partial_cfg.clone();
    with_runtime_cache.runtime_cache.reload_count = 7;
    let compact_json =
        serde_json::to_string(black_box(&with_runtime_cache)).expect("serialize compact v4 JSON");
    assert!(
        !compact_json.contains("\"telemetry\"")
            && !compact_json.contains("\"plugins\"")
            && !compact_json.contains("\"runtime_cache\""),
        "default-valued telemetry, empty plugins, and skipped runtime_cache must be omitted: {compact_json}"
    );
    let roundtrip_compact =
        serde_json::from_str::<AppConfig>(black_box(&compact_json)).expect("round-trip compact JSON");
    assert_eq!(
        roundtrip_compact, partial_cfg,
        "compact v4 JSON must round-trip cleanly with runtime_cache reset to default"
    );
    assert_eq!(
        roundtrip_compact.runtime_cache.reload_count, 0,
        "skipped runtime_cache must initialize to Default on deserialize"
    );
    let compact_toml = toml::to_string(black_box(&partial_cfg)).expect("serialize compact v4 TOML");
    assert_eq!(
        toml::from_str::<AppConfig>(black_box(&compact_toml)).expect("round-trip compact TOML"),
        partial_cfg,
        "compact v4 TOML must round-trip cleanly"
    );
    let compact_yaml = serde_yaml_ng::to_string(black_box(&partial_cfg)).expect("serialize compact v4 YAML");
    assert_eq!(
        serde_yaml_ng::from_str::<AppConfig>(black_box(&compact_yaml)).expect("round-trip compact YAML"),
        partial_cfg,
        "compact v4 YAML must round-trip cleanly"
    );

    // 6. Optional JSON Schema generation when compiled with `--features schemars`.
    #[cfg(feature = "schemars")]
    {
        let schema = black_box(schemars::schema_for!(AppConfig));
        let schema_json = serde_json::to_string(black_box(&schema)).expect("serialize JSON Schema");
        assert!(
            schema_json.contains("oneOf")
                && schema_json.contains("schema_version")
                && !schema_json.contains("runtime_cache"),
            "generated JSON Schema must describe versioned oneOf union and omit skipped runtime_cache"
        );
    }
}

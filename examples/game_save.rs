//! Long-lived RPG save-file showcase combining complex DAGs, nested versioning, cross-play
//! downgrade, `Migrated<T>`, `schemars`, and multi-format persistence.
//!
//! # Scenario
//! An RPG has shipped 6 save-file schemas over a decade, starting from an unversioned alpha
//! prototype and two diverging early-edition branches that converged in v2.0:
//! ```text
//!   _ (AlphaSave) --------------------[From]-----------> "2.0" (SaveV2)
//!   "1.0" | "classic" (SaveV1) -------[with = ...]-----> "2.0" (SaveV2)
//!   "1.5" (SaveV1_5) -----------------[From]-----------> "2.0" (SaveV2)
//!   "2.0" (SaveV2) -------------------[From]-----------> "3.0" (SaveV3)
//!   "3.0" (SaveV3) -------------------[try_with = ...]---> "4.0" (SaveFile, current)
//!   "4.0" (SaveFile) ----[serializable(with = ...)]----> "3.0" (cross-play console export)
//! ```
//! Inside `SaveFile`, each `InventoryItem` in the player's inventory is itself an adjacent-tagged
//! versioned `enum`, and `HeroStats` uses field-level versioning — demonstrating how multiple
//! independently versioned schemas compose naturally in a real application.
//!
//! # Features Demonstrated
//! - Internal string tagging (`tag = "save_format"`) with aliases (`"1.0" | "classic"`)
//! - Untagged (`_`) alpha prototype fallback
//! - Branching & merging 6-schema DAG with `From`, `with`, and fallible `try_with`
//! - Per-version `#[cold]` outlining on pre-2.0 save formats
//! - Nested adjacent-tagged versioned `enum` (`InventoryItem`) + field-level versioned `HeroStats`
//! - Runtime `#[serializable(with = ...)]` downgrade to `"3.0"` for cross-play compatibility
//! - `Migrated<SaveFile>` to display a "Save upgraded from X to 4.0" banner on load
//! - Optional `schemars::JsonSchema` for community save-editor / modding tools
//! - Multi-format persistence: JSON, RON, `MessagePack` (`rmp_serde`), and CBOR (`ciborium`)

use core::hint::black_box;

use backwards_compat::{BackwardsCompatSerialize, Migrated, backwards_compat};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Error returned when a save file fails integrity checks during upgrade.
#[derive(Debug, Error)]
enum SaveMigrationError {
    #[error("corrupt save: character level {0} exceeds maximum cap (100)")]
    LevelOutOfBounds(u16),
}

// ---------------------------------------------------------------------------
// 1. Nested adjacent-tagged `InventoryItem` enum
// ---------------------------------------------------------------------------

/// v1 inventory item: simple name string.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
struct ItemV1 {
    name: String,
}

/// Current (v2) inventory item enum with adjacent tagging.
#[backwards_compat(
    tag = "item_v",
    content = "data",
    versions(1: ItemV1, #[current] 2: Self)
)]
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
enum InventoryItem {
    Consumable { name: String, charges: u8 },
    Equipment { name: String, durability: u16 },
    KeyItem(String),
}

impl From<ItemV1> for InventoryItem {
    fn from(v1: ItemV1) -> Self {
        Self::Equipment {
            name: v1.name,
            durability: 100,
        }
    }
}

// ---------------------------------------------------------------------------
// 2. Field-level versioned `HeroStats`
// ---------------------------------------------------------------------------

/// v1 hero stats: only tracked HP and level.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
struct HeroStatsV1 {
    level: u16,
    hp: u32,
}

/// Current (v2) hero stats: adds MP and stamina.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
struct HeroStats {
    level: u16,
    hp: u32,
    mp: u32,
    stamina: u32,
}

impl From<HeroStatsV1> for HeroStats {
    fn from(v1: HeroStatsV1) -> Self {
        Self {
            level: v1.level,
            hp: v1.hp,
            mp: u32::from(v1.level) * 10,
            stamina: 100,
        }
    }
}

// ---------------------------------------------------------------------------
// 3. Root `SaveFile` evolving across 6 schemas (alpha + 5 tagged versions)
// ---------------------------------------------------------------------------

/// Unversioned pre-release alpha save prototype.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
struct AlphaSave {
    hero: String,
    hp: u32,
}

/// Classic 1.0 release save format.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
struct SaveV1 {
    hero_name: String,
    level: u16,
    hp: u32,
    gold: u32,
}

/// 1.5 expansion save format (added zone name).
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
struct SaveV1_5 {
    hero_name: String,
    level: u16,
    hp: u32,
    gold: u64,
    zone: String,
}

/// 2.0 unified save format (convergence point for alpha, 1.0, and 1.5).
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
struct SaveV2 {
    hero_name: String,
    level: u16,
    hp: u32,
    gold: u64,
    zone: String,
    item_names: Vec<String>,
}

/// 3.0 save format (also serializable for cross-play export to consoles on patch 3.0).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
struct SaveV3 {
    hero_name: String,
    level: u16,
    hp: u32,
    mp: u32,
    gold: u64,
    zone: String,
    inventory: Vec<InventoryItem>,
}

/// Current (`"4.0"`) RPG save file.
#[backwards_compat(
    tag = "save_format",
    versions(
        #[cold] _: AlphaSave => "2.0",
        #[cold] #[migrate(with = upgrade_v1_classic)] "1.0" | "classic": SaveV1 => "2.0",
        #[cold] "1.5": SaveV1_5 => "2.0",
        "2.0": SaveV2 => "3.0",
        #[migrate(try_with = upgrade_v3_validated)]
        #[serializable(with = export_for_v3_crossplay)]
        "3.0": SaveV3 => Self,
        #[current]
        #[serializable]
        "4.0": Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct SaveFile {
    hero_name: String,
    #[backwards_compat(tag = "stats_v", versions(1: HeroStatsV1, #[current] 2: HeroStats))]
    stats: HeroStats,
    gold: u64,
    zone: String,
    inventory: Vec<InventoryItem>,
    hardcore_mode: bool,
    /// Runtime-only unsaved-changes flag (omitted completely from shadow wire types).
    #[serde(skip)]
    session_dirty: bool,
}

impl From<AlphaSave> for SaveV2 {
    fn from(alpha: AlphaSave) -> Self {
        Self {
            hero_name: alpha.hero,
            level: 1,
            hp: alpha.hp,
            gold: 0,
            zone: "starting_village".to_owned(),
            item_names: vec!["Rusty Sword".to_owned()],
        }
    }
}

fn upgrade_v1_classic(v1: SaveV1) -> SaveV2 {
    SaveV2 {
        hero_name: v1.hero_name,
        level: v1.level,
        hp: v1.hp,
        gold: u64::from(v1.gold),
        zone: "overworld".to_owned(),
        item_names: vec!["Classic Cape".to_owned()],
    }
}

impl From<SaveV1_5> for SaveV2 {
    fn from(v15: SaveV1_5) -> Self {
        Self {
            hero_name: v15.hero_name,
            level: v15.level,
            hp: v15.hp,
            gold: v15.gold,
            zone: v15.zone,
            item_names: Vec::new(),
        }
    }
}

impl From<SaveV2> for SaveV3 {
    fn from(v2: SaveV2) -> Self {
        Self {
            hero_name: v2.hero_name,
            level: v2.level,
            hp: v2.hp,
            mp: u32::from(v2.level) * 10,
            gold: v2.gold,
            zone: v2.zone,
            inventory: v2
                .item_names
                .into_iter()
                .map(|name| InventoryItem::Equipment {
                    name,
                    durability: 100,
                })
                .collect(),
        }
    }
}

fn upgrade_v3_validated(v3: SaveV3) -> Result<SaveFile, SaveMigrationError> {
    if v3.level > 100 {
        return Err(SaveMigrationError::LevelOutOfBounds(v3.level));
    }
    Ok(SaveFile {
        hero_name: v3.hero_name,
        stats: HeroStats {
            level: v3.level,
            hp: v3.hp,
            mp: v3.mp,
            stamina: 100,
        },
        gold: v3.gold,
        zone: v3.zone,
        inventory: v3.inventory,
        hardcore_mode: false,
        session_dirty: false,
    })
}

fn export_for_v3_crossplay(save: &SaveFile) -> SaveV3 {
    SaveV3 {
        hero_name: save.hero_name.clone(),
        level: save.stats.level,
        hp: save.stats.hp,
        mp: save.stats.mp,
        gold: save.gold,
        zone: save.zone.clone(),
        inventory: save.inventory.clone(),
    }
}

/// Construct a representative current (`"4.0"`) `SaveFile` instance.
#[must_use]
pub fn sample_save() -> SaveFile {
    SaveFile {
        hero_name: "Cora".to_owned(),
        stats: HeroStats {
            level: 42,
            hp: 1200,
            mp: 420,
            stamina: 100,
        },
        gold: 98_500,
        zone: "citadel".to_owned(),
        inventory: vec![
            InventoryItem::Equipment {
                name: "Crystal Blade".to_owned(),
                durability: 95,
            },
            InventoryItem::Consumable {
                name: "Elixir".to_owned(),
                charges: 3,
            },
            InventoryItem::KeyItem("Citadel Key".to_owned()),
        ],
        hardcore_mode: true,
        session_dirty: false,
    }
}

fn main() {
    // 1. Load an unversioned Alpha prototype save (travels `_ -> 2.0 -> 3.0 -> 4.0`).
    let alpha_json = r#"{"hero":"Aria","hp":85}"#;
    let from_alpha: Migrated<SaveFile> =
        serde_json::from_str(black_box(alpha_json)).expect("decode alpha save");
    assert!(
        from_alpha.is_untagged() && from_alpha.was_migrated(),
        "alpha save must report untagged migration"
    );
    assert_eq!(
        from_alpha.zone, "starting_village",
        "alpha save must initialize starting_village"
    );

    // 2. Load a `"classic"` alias save (travels `"classic" -> 2.0 -> 3.0 -> 4.0`).
    let classic_json = r#"{"save_format":"classic","hero_name":"Bram","level":12,"hp":240,"gold":500}"#;
    let from_classic: Migrated<SaveFile> =
        serde_json::from_str(black_box(classic_json)).expect("decode classic save");
    assert_eq!(
        from_classic.source_version(),
        Some("classic"),
        "source version must record the matched alias"
    );
    assert_eq!(
        from_classic.inventory.len(),
        1,
        "classic save must grant the Classic Cape item"
    );

    // 3. Load a 4.0 save containing *older* nested `stats` (v1) and `InventoryItem` (v1)!
    let mixed_nested_json = r#"{
        "save_format": "4.0",
        "hero_name": "Cora",
        "stats": {"stats_v": 1, "data": {"level": 25, "hp": 500}},
        "gold": 12000,
        "zone": "citadel",
        "inventory": [
            {"item_v": 1, "data": {"name": "Crystal Blade"}},
            {"item_v": 2, "data": {"Consumable": {"name": "Elixir", "charges": 3}}}
        ],
        "hardcore_mode": true
    }"#;
    let mixed: SaveFile =
        serde_json::from_str(black_box(mixed_nested_json)).expect("decode mixed nested v4 save");
    assert_eq!(
        mixed.stats.mp, 250,
        "nested field-versioned stats v1 must compute mp = level * 10"
    );
    assert_eq!(
        mixed.inventory.first(),
        Some(&InventoryItem::Equipment {
            name: "Crystal Blade".to_owned(),
            durability: 100,
        }),
        "nested InventoryItem v1 must upgrade to Equipment with 100 durability"
    );

    // 4. Reject corrupt v3 save with level > 100 via `try_with`.
    let corrupt_v3 = r#"{
        "save_format": "3.0",
        "hero_name": "Hacker",
        "level": 999,
        "hp": 9999,
        "mp": 9999,
        "gold": 0,
        "zone": "void",
        "inventory": []
    }"#;
    assert!(
        serde_json::from_str::<SaveFile>(black_box(corrupt_v3)).is_err(),
        "corrupt level > 100 must be rejected by try_with"
    );

    // 5. Cross-play export to `"3.0"` via `as_version("3.0")`.
    let crossplay_json =
        serde_json::to_string(black_box(&mixed.as_version("3.0"))).expect("serialize cross-play 3.0 save");
    assert!(
        crossplay_json.contains(r#""save_format":"3.0""#),
        "cross-play export must emit save_format 3.0"
    );
    let reimported: Migrated<SaveFile> =
        serde_json::from_str(black_box(&crossplay_json)).expect("re-import 3.0 save");
    assert_eq!(
        reimported.source_version(),
        Some("3.0"),
        "re-imported cross-play save must report source_version 3.0"
    );

    // 6. Multi-format persistence: JSON, RON, MessagePack, and CBOR.
    let sample = sample_save();
    let mut dirty_sample = sample.clone();
    dirty_sample.session_dirty = true;
    let json_out = serde_json::to_string(black_box(&dirty_sample)).expect("serialize JSON save");
    assert!(
        !json_out.contains("session_dirty"),
        "skipped session_dirty flag must not appear in serialized JSON: {json_out}"
    );
    let json_in: SaveFile = serde_json::from_str(black_box(&json_out)).expect("decode JSON save");
    assert_eq!(
        json_in, sample,
        "JSON save round-trip must match with session_dirty reset to false"
    );

    let ron_out = ron::to_string(black_box(&sample)).expect("serialize RON save");
    let ron_in: SaveFile = ron::from_str(black_box(&ron_out)).expect("decode RON save");
    assert_eq!(ron_in, sample, "RON save round-trip must match");

    let msgpack_out = rmp_serde::to_vec_named(black_box(&sample)).expect("serialize MessagePack");
    let msgpack_in: SaveFile = rmp_serde::from_slice(black_box(&msgpack_out)).expect("decode MessagePack");
    assert_eq!(msgpack_in, sample, "MessagePack save round-trip must match");

    let mut cbor_out = Vec::new();
    ciborium::into_writer(black_box(&sample), &mut cbor_out).expect("serialize CBOR save");
    let cbor_in: SaveFile = ciborium::from_reader(black_box(cbor_out.as_slice())).expect("decode CBOR save");
    assert_eq!(cbor_in, sample, "CBOR save round-trip must match");

    // 7. Optional JSON Schema generation for modding tools.
    #[cfg(feature = "schemars")]
    {
        let schema = black_box(schemars::schema_for!(SaveFile));
        let schema_json = serde_json::to_string(black_box(&schema)).expect("serialize schema");
        assert!(
            schema_json.contains("save_format")
                && schema_json.contains("item_v")
                && !schema_json.contains("session_dirty"),
            "generated schema must describe SaveFile and InventoryItem versions while omitting skipped session_dirty"
        );
    }
}

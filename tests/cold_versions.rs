use backwards_compat::{BackwardsCompatDeserialize, BackwardsCompatSerialize, backwards_compat};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ItemV0 {
    label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ItemV1 {
    name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ItemV2 {
    name: String,
    count: u32,
}

impl From<ItemV0> for ItemV1 {
    fn from(v: ItemV0) -> Self {
        Self { name: v.label }
    }
}

impl From<ItemV1> for ItemV2 {
    fn from(v: ItemV1) -> Self {
        Self {
            name: v.name,
            count: 1,
        }
    }
}

fn try_v2_to_item(v: ItemV2) -> Result<Item, &'static str> {
    if v.name.is_empty() {
        return Err("name must not be empty");
    }
    Ok(Item {
        name: v.name,
        count: v.count,
        active: true,
    })
}

fn item_to_v1(item: &Item) -> ItemV1 {
    ItemV1 {
        name: item.name.clone(),
    }
}

fn try_item_to_v2(item: &Item) -> Result<ItemV2, &'static str> {
    if item.name.is_empty() {
        return Err("name must not be empty");
    }
    Ok(ItemV2 {
        name: item.name.clone(),
        count: item.count,
    })
}

#[backwards_compat(
    tag = "version",
    versions(
        #[cold]
        _: ItemV0,
        #[cold]
        #[serializable(with = item_to_v1)]
        1 | 10: ItemV1,
        #[migrate(cold, try_with = try_v2_to_item)]
        #[serializable(try_with = try_item_to_v2, cold)]
        2: ItemV2,
        #[current]
        3: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct Item {
    name: String,
    count: u32,
    active: bool,
}

#[test]
fn test_entry_and_per_attr_cold_internal_and_as_version() {
    let cur = Item {
        name: "alpha".to_owned(),
        count: 7,
        active: false,
    };

    // Current version roundtrip
    let json_v3 = serde_json::to_string(&cur).unwrap();
    assert_eq!(serde_json::from_str::<Item>(&json_v3).unwrap(), cur);

    // Cold untagged fallback
    let from_untagged: Item = serde_json::from_str(r#"{"label":"legacy"}"#).unwrap();
    assert_eq!(
        from_untagged,
        Item {
            name: "legacy".to_owned(),
            count: 1,
            active: true,
        }
    );

    // Cold pipe-aliased v1 (tag 1 and 10)
    let m1 = Item::deserialize_migrated(&mut serde_json::Deserializer::from_str(
        r#"{"version":1,"name":"one"}"#,
    ))
    .unwrap();
    assert_eq!(m1.source_version, Some(1));
    assert_eq!(m1.value.name, "one");

    let m10 = Item::deserialize_migrated(&mut serde_json::Deserializer::from_str(
        r#"{"version":10,"name":"ten"}"#,
    ))
    .unwrap();
    assert_eq!(m10.source_version, Some(10));
    assert_eq!(m10.value.name, "ten");

    // Cold fallible migrate(cold, try_with = ...)
    let ok_v2: Item = serde_json::from_str(r#"{"version":2,"name":"two","count":4}"#).unwrap();
    assert_eq!(ok_v2.count, 4);
    let err_v2 = serde_json::from_str::<Item>(r#"{"version":2,"name":"","count":4}"#);
    let _ = err_v2.unwrap_err();

    // Cold as_version(1) and as_version(2)
    let v1_json = serde_json::to_string(&cur.as_version(1)).unwrap();
    assert!(v1_json.contains(r#""version":1"#));
    let v2_json = serde_json::to_string(&cur.as_version(2)).unwrap();
    assert!(v2_json.contains(r#""version":2"#));
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct PayloadV1(String);

impl From<PayloadV1> for Payload {
    fn from(v: PayloadV1) -> Self {
        Self(v.0, 0)
    }
}

#[backwards_compat(
    external,
    cold,
    versions(
        1: PayloadV1,
        #[current]
        2: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct Payload(String, u32);

#[test]
fn test_container_cold_external_postcard_and_json() {
    let p = Payload("hello".to_owned(), 42);

    // Binary postcard preserves declaration-order variant indices
    let bytes = postcard::to_allocvec(&p).unwrap();
    assert_eq!(postcard::from_bytes::<Payload>(&bytes).unwrap(), p);

    // JSON external tagging with cold v1
    let from_v1: Payload = serde_json::from_str(r#"{"1":"old"}"#).unwrap();
    assert_eq!(from_v1, Payload("old".to_owned(), 0));
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct AdjV1 {
    x: i32,
}

impl From<AdjV1> for AdjModel {
    fn from(v: AdjV1) -> Self {
        Self { x: v.x, y: 0 }
    }
}

impl From<&AdjModel> for AdjV1 {
    fn from(m: &AdjModel) -> Self {
        Self { x: m.x }
    }
}

#[backwards_compat(
    tag = "v",
    content = "data",
    versions(
        #[serialize(into, cold)]
        1: AdjV1,
        #[cold]
        #[current]
        2: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct AdjModel {
    x: i32,
    y: i32,
}

#[test]
fn test_cold_current_and_cold_serialize_adjacent() {
    let m = AdjModel { x: 5, y: 9 };
    let json = serde_json::to_string(&m).unwrap();
    assert!(json.contains(r#""v":1"#));
    let back: AdjModel = serde_json::from_str(&json).unwrap();
    assert_eq!(back, AdjModel { x: 5, y: 0 });

    let v2: AdjModel = serde_json::from_str(r#"{"v":2,"data":{"x":3,"y":4}}"#).unwrap();
    assert_eq!(v2, AdjModel { x: 3, y: 4 });
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct FieldV1 {
    raw: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct FieldV2 {
    parsed: u32,
}

impl From<FieldV1> for FieldV2 {
    fn from(v: FieldV1) -> Self {
        Self {
            parsed: v.raw.parse().unwrap_or(0),
        }
    }
}

#[backwards_compat]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct HostWithColdField {
    id: u64,
    #[backwards_compat(
        cold,
        tag = "v",
        versions(
            1: FieldV1,
            #[current]
            2: Self,
        )
    )]
    metric: FieldV2,
}

#[test]
fn test_field_level_container_cold() {
    let host = HostWithColdField {
        id: 1,
        metric: FieldV2 { parsed: 99 },
    };
    let json = serde_json::to_string(&host).unwrap();
    assert_eq!(serde_json::from_str::<HostWithColdField>(&json).unwrap(), host);

    let legacy: HostWithColdField =
        serde_json::from_str(r#"{"id":2,"metric":{"v":1,"data":{"raw":"123"}}}"#).unwrap();
    assert_eq!(
        legacy,
        HostWithColdField {
            id: 2,
            metric: FieldV2 { parsed: 123 },
        }
    );
}

fn upgrade_hot_v2(v: ItemV2) -> HotOverrideModel {
    HotOverrideModel {
        name: v.name,
        count: v.count,
        active: true,
    }
}

fn hot_model_to_v1(m: &HotOverrideModel) -> ItemV1 {
    ItemV1 { name: m.name.clone() }
}

fn hot_model_to_v2(m: &HotOverrideModel) -> ItemV2 {
    ItemV2 {
        name: m.name.clone(),
        count: m.count,
    }
}

#[backwards_compat(
    cold,
    tag = "version",
    versions(
        _: ItemV0,
        #[hot]
        #[serializable(with = hot_model_to_v1)]
        1: ItemV1,
        #[migrate(with = upgrade_hot_v2, hot)]
        #[serializable(with = hot_model_to_v2)]
        2: ItemV2,
        #[current]
        3: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct HotOverrideModel {
    name: String,
    count: u32,
    active: bool,
}

#[test]
fn test_hot_overrides_container_cold_roundtrip() {
    let cur = HotOverrideModel {
        name: "beta".to_owned(),
        count: 5,
        active: false,
    };

    // Current version roundtrip
    let v3_json = serde_json::to_string(&cur).unwrap();
    assert_eq!(serde_json::from_str::<HotOverrideModel>(&v3_json).unwrap(), cur);

    // Cold untagged fallback
    let from_v0: HotOverrideModel = serde_json::from_str(r#"{"label":"old"}"#).unwrap();
    assert_eq!(
        from_v0,
        HotOverrideModel {
            name: "old".to_owned(),
            count: 1,
            active: true,
        }
    );

    // Warm #[hot] v1 (de and as_version ser)
    let from_v1: HotOverrideModel = serde_json::from_str(r#"{"version":1,"name":"one"}"#).unwrap();
    assert_eq!(from_v1.name, "one");
    let v1_json = serde_json::to_string(&cur.as_version(1)).unwrap();
    assert!(v1_json.contains(r#""version":1"#));

    // Warm #[migrate(with = ..., hot)] v2 (de warm, as_version ser cold)
    let from_v2: HotOverrideModel = serde_json::from_str(r#"{"version":2,"name":"two","count":9}"#).unwrap();
    assert_eq!(from_v2.count, 9);
    let v2_json = serde_json::to_string(&cur.as_version(2)).unwrap();
    assert!(v2_json.contains(r#""version":2"#));
}

use backwards_compat::backwards_compat;
use serde::{Deserialize, Serialize};
use thiserror::Error;

// =========================================================================
// 1. DAG jumps (`=> tag` and `=> Self` bypassing explicit current wire)
// =========================================================================

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct DagV1 {
    pub score: i32,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct DagV2 {
    pub score: i32,
    pub label: String,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DagV3Wire {
    pub score: i32,
    pub label: String,
    pub tier: u8,
}

#[backwards_compat(
    versions(
        1: DagV1 => Self,
        2: DagV2 => 3,
        #[current]
        3: DagV3Wire,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DagTarget {
    pub score: i32,
    pub label: String,
    pub tier: u8,
}

// Tag 1 jumps directly to Self, bypassing DagV2 and DagV3Wire
impl From<DagV1> for DagTarget {
    fn from(v: DagV1) -> Self {
        Self {
            score: v.score,
            label: "direct".to_owned(),
            tier: 0,
        }
    }
}

impl From<DagV2> for DagV3Wire {
    fn from(v: DagV2) -> Self {
        Self {
            score: v.score,
            label: v.label,
            tier: 1,
        }
    }
}

impl From<DagV3Wire> for DagTarget {
    fn from(w: DagV3Wire) -> Self {
        Self {
            score: w.score,
            label: w.label,
            tier: w.tier,
        }
    }
}

impl From<DagTarget> for DagV3Wire {
    fn from(t: DagTarget) -> Self {
        Self {
            score: t.score,
            label: t.label,
            tier: t.tier,
        }
    }
}

#[test]
fn test_dag_jumps_and_self_shorthand() {
    let from_v1: DagTarget = serde_json::from_str(r#"{"version":1,"score":10}"#).unwrap();
    assert_eq!(
        from_v1,
        DagTarget {
            score: 10,
            label: "direct".to_owned(),
            tier: 0,
        }
    );

    let from_v2: DagTarget = serde_json::from_str(r#"{"version":2,"score":20,"label":"mid"}"#).unwrap();
    assert_eq!(
        from_v2,
        DagTarget {
            score: 20,
            label: "mid".to_owned(),
            tier: 1,
        }
    );
}

// =========================================================================
// 2. Fallible chains (custom and standard error types)
// =========================================================================

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ParseConfigError {
    #[error("invalid port: {0}")]
    InvalidPort(String),
    #[error("port must be non-zero")]
    ZeroPort,
}

#[derive(Debug, Deserialize)]
pub struct PortV1 {
    pub port_str: String,
}

#[derive(Debug, Deserialize)]
pub struct PortV2 {
    pub port: u16,
}

#[backwards_compat(
    versions(
        #[migrate(try_from)]
        1: PortV1 => 2,
        #[migrate(try_from)]
        2: PortV2 => 3,
        3: Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
pub struct PortConfig {
    pub port: u16,
}

impl TryFrom<PortV1> for PortV2 {
    type Error = ParseConfigError;

    fn try_from(v: PortV1) -> Result<Self, Self::Error> {
        let port = v
            .port_str
            .parse::<u16>()
            .map_err(|_| ParseConfigError::InvalidPort(v.port_str))?;
        Ok(Self { port })
    }
}

impl TryFrom<PortV2> for PortConfig {
    type Error = ParseConfigError;

    fn try_from(v: PortV2) -> Result<Self, Self::Error> {
        if v.port == 0 {
            return Err(ParseConfigError::ZeroPort);
        }
        Ok(Self { port: v.port })
    }
}

// Default boxed error
#[derive(Debug, Deserialize)]
pub struct BoxedV1 {
    pub num: String,
}

#[derive(Debug, Deserialize)]
pub struct BoxedV2 {
    pub num: u32,
}

#[backwards_compat(
    versions(
        #[migrate(try_from)]
        1: BoxedV1 => 2,
        2: BoxedV2 => 3,
        3: Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
pub struct BoxedTarget {
    pub num: u32,
}

impl TryFrom<BoxedV1> for BoxedV2 {
    type Error = core::num::ParseIntError;

    fn try_from(v: BoxedV1) -> Result<Self, Self::Error> {
        Ok(Self { num: v.num.parse()? })
    }
}

impl From<BoxedV2> for BoxedTarget {
    fn from(v: BoxedV2) -> Self {
        Self { num: v.num }
    }
}

#[test]
fn test_fallible_chains_custom_and_default_error() {
    let ok: PortConfig = serde_json::from_str(r#"{"version":1,"port_str":"8080"}"#).unwrap();
    assert_eq!(ok, PortConfig { port: 8080 });

    let de_err_parse = serde_json::from_str::<PortConfig>(r#"{"version":1,"port_str":"abc"}"#).unwrap_err();
    assert!(de_err_parse.to_string().contains("invalid port: abc"));

    let de_err = serde_json::from_str::<PortConfig>(r#"{"version":1,"port_str":"0"}"#).unwrap_err();
    assert!(de_err.to_string().contains("port must be non-zero"));

    // Standard error type in fallible chain
    let b_ok: BoxedTarget = serde_json::from_str(r#"{"version":1,"num":"42"}"#).unwrap();
    assert_eq!(b_ok, BoxedTarget { num: 42 });
    let _ = serde_json::from_str::<BoxedTarget>(r#"{"version":1,"num":"nope"}"#).unwrap_err();
}

// =========================================================================
// 3. `#[with(fn_path)]` — infallible, fallible, 1-step, multi-step,
//    and orphan-rule bypass with foreign std types!
// =========================================================================

mod converters {
    use super::{ForeignTarget, ParseConfigError};

    pub fn str_to_u32(s: String) -> Result<u32, ParseConfigError> {
        s.parse::<u32>().map_err(|_| ParseConfigError::InvalidPort(s))
    }

    pub const fn u32_to_target(n: u32) -> ForeignTarget {
        ForeignTarget { id: n }
    }
}

// Uses foreign `String` and `u32` directly as wire types without violating the orphan rule!
#[backwards_compat(
    content = "data",
    versions(
        #[migrate(try_with = converters::str_to_u32)]
        1: String => 2,
        #[migrate(with = converters::u32_to_target)]
        2: u32 => 3,
        3: Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
pub struct ForeignTarget {
    pub id: u32,
}

#[test]
fn test_with_fn_orphan_rule_bypass_one_step_and_multi_step() {
    // 2-step via String -> (str_to_u32) -> u32 -> (u32_to_target) -> ForeignTarget
    let from_v1: ForeignTarget = serde_json::from_str(r#"{"version":1,"data":"123"}"#).unwrap();
    assert_eq!(from_v1, ForeignTarget { id: 123 });

    let err_v1 = serde_json::from_str::<ForeignTarget>(r#"{"version":1,"data":"bad"}"#).unwrap_err();
    assert!(err_v1.to_string().contains("invalid port: bad"));

    // 1-step via u32 -> (u32_to_target) -> ForeignTarget directly in match arm
    let from_v2: ForeignTarget = serde_json::from_str(r#"{"version":2,"data":789}"#).unwrap();
    assert_eq!(from_v2, ForeignTarget { id: 789 });
}

// =========================================================================
// 4. Duplicate Rust types (sequential, alternating, fallible)
// =========================================================================

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct DupV1 {
    pub x: i32,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DupV2 {
    pub x: i32,
}

impl From<DupV1> for DupV2 {
    fn from(v: DupV1) -> Self {
        Self { x: v.x + 1 }
    }
}

#[backwards_compat(
    versions(
        1: DupV1,
        2: DupV1,
        3: DupV2,
    )
)]
#[allow(deprecated, reason = "tests identical separate rows")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SequentialDupTarget {
    pub x: i32,
}

impl From<DupV2> for SequentialDupTarget {
    fn from(v: DupV2) -> Self {
        Self { x: v.x }
    }
}

impl From<SequentialDupTarget> for DupV2 {
    fn from(t: SequentialDupTarget) -> Self {
        Self { x: t.x }
    }
}

// Alternating: V1 -> V2 -> V1
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AltA {
    pub x: i32,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct AltB {
    pub x: i32,
}

impl From<AltB> for AltA {
    fn from(v: AltB) -> Self {
        Self { x: v.x * 2 }
    }
}

#[backwards_compat(
    versions(
        1: AltA,
        2: AltB,
        3: AltA,
    )
)]
#[allow(deprecated, reason = "tests identical separate rows")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlternatingDupTarget {
    pub x: i32,
}

impl From<AltA> for AlternatingDupTarget {
    fn from(v: AltA) -> Self {
        Self { x: v.x }
    }
}

impl From<AlternatingDupTarget> for AltA {
    fn from(t: AlternatingDupTarget) -> Self {
        Self { x: t.x }
    }
}

#[test]
fn test_duplicate_types_sequential_and_alternating() {
    let s1: SequentialDupTarget = serde_json::from_str(r#"{"version":1,"x":5}"#).unwrap();
    let s2: SequentialDupTarget = serde_json::from_str(r#"{"version":2,"x":5}"#).unwrap();
    let s3: SequentialDupTarget = serde_json::from_str(r#"{"version":3,"x":6}"#).unwrap();
    assert_eq!(s1, SequentialDupTarget { x: 6 });
    assert_eq!(s2, SequentialDupTarget { x: 6 });
    assert_eq!(s3, SequentialDupTarget { x: 6 });

    let a1: AlternatingDupTarget = serde_json::from_str(r#"{"version":1,"x":5}"#).unwrap();
    let a2: AlternatingDupTarget = serde_json::from_str(r#"{"version":2,"x":5}"#).unwrap();
    let a3: AlternatingDupTarget = serde_json::from_str(r#"{"version":3,"x":10}"#).unwrap();
    assert_eq!(a1, AlternatingDupTarget { x: 5 });
    assert_eq!(a2, AlternatingDupTarget { x: 10 });
    assert_eq!(a3, AlternatingDupTarget { x: 10 });
}

// =========================================================================
// 5. Display-only, non-Error, non-Send/Sync heterogeneous errors across steps
// =========================================================================

pub struct DisplayOnlyErrA {
    msg: String,
    _not_send_sync: core::marker::PhantomData<*const ()>,
}

impl core::fmt::Display for DisplayOnlyErrA {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "step-a display error: {}", self.msg)
    }
}

pub struct DisplayOnlyErrB {
    code: u32,
    _not_send_sync: core::marker::PhantomData<*const ()>,
}

impl core::fmt::Display for DisplayOnlyErrB {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "step-b display error: code={}", self.code)
    }
}

#[derive(Debug, Deserialize)]
pub struct HeteroV1 {
    pub raw: String,
}

#[derive(Debug, Deserialize)]
pub struct HeteroV2 {
    pub val: u32,
}

#[backwards_compat(
    versions(
        #[migrate(try_from)]
        1: HeteroV1 => 2,
        #[migrate(try_from)]
        2: HeteroV2 => 3,
        3: Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
pub struct HeteroTarget {
    pub val: u32,
}

impl TryFrom<HeteroV1> for HeteroV2 {
    type Error = DisplayOnlyErrA;

    fn try_from(v: HeteroV1) -> Result<Self, Self::Error> {
        let val = v.raw.parse::<u32>().map_err(|_| DisplayOnlyErrA {
            msg: v.raw,
            _not_send_sync: core::marker::PhantomData,
        })?;
        Ok(Self { val })
    }
}

impl TryFrom<HeteroV2> for HeteroTarget {
    type Error = DisplayOnlyErrB;

    fn try_from(v: HeteroV2) -> Result<Self, Self::Error> {
        if v.val > 100 {
            return Err(DisplayOnlyErrB {
                code: v.val,
                _not_send_sync: core::marker::PhantomData,
            });
        }
        Ok(Self { val: v.val })
    }
}

#[test]
fn test_multistep_fallible_heterogeneous_display_only_errors() {
    // Happy path through both fallible steps
    let ok: HeteroTarget = serde_json::from_str(r#"{"version":1,"raw":"42"}"#).unwrap();
    assert_eq!(ok, HeteroTarget { val: 42 });

    // Failure in step 1 (DisplayOnlyErrA)
    let err_a = serde_json::from_str::<HeteroTarget>(r#"{"version":1,"raw":"not-a-num"}"#).unwrap_err();
    assert!(err_a.to_string().contains("step-a display error: not-a-num"));

    // Passes step 1, fails in step 2 (DisplayOnlyErrB)
    let err_b_from_v1 = serde_json::from_str::<HeteroTarget>(r#"{"version":1,"raw":"250"}"#).unwrap_err();
    assert!(
        err_b_from_v1
            .to_string()
            .contains("step-b display error: code=250")
    );

    // Direct v2 failure in step 2 (DisplayOnlyErrB)
    let err_b_from_v2 = serde_json::from_str::<HeteroTarget>(r#"{"version":2,"val":999}"#).unwrap_err();
    assert!(
        err_b_from_v2
            .to_string()
            .contains("step-b display error: code=999")
    );
}

// =========================================================================
// 6. Same wire type across two tags with distinct inlined migration paths
// =========================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct SharedWireV1 {
    pub value: i32,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct SharedWireV2 {
    pub value: i32,
}

impl From<SharedWireV1> for SharedWireV2 {
    fn from(v: SharedWireV1) -> Self {
        Self { value: v.value + 1 }
    }
}

impl From<SharedWireV2> for DivergentWireTarget {
    fn from(v: SharedWireV2) -> Self {
        Self {
            value: v.value,
            route: "via_v2".to_owned(),
        }
    }
}

fn special_v1_to_target(v: SharedWireV1) -> DivergentWireTarget {
    DivergentWireTarget {
        value: v.value * 10,
        route: "special".to_owned(),
    }
}

#[backwards_compat(
    versions(
        1: SharedWireV1 => 2,
        2: SharedWireV2 => 4,
        #[migrate(with = special_v1_to_target)]
        3: SharedWireV1 => Self,
        4: Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
pub struct DivergentWireTarget {
    pub value: i32,
    pub route: String,
}

#[test]
fn test_shared_wire_type_divergent_inlined_paths() {
    // Version 1 follows 1 (SharedWireV1) -> 2 (SharedWireV2) -> 4 (Self)
    let from_v1: DivergentWireTarget = serde_json::from_str(r#"{"version":1,"value":7}"#).unwrap();
    assert_eq!(
        from_v1,
        DivergentWireTarget {
            value: 8,
            route: "via_v2".to_owned(),
        }
    );

    // Version 2 follows 2 (SharedWireV2) -> 4 (Self)
    let from_v2: DivergentWireTarget = serde_json::from_str(r#"{"version":2,"value":7}"#).unwrap();
    assert_eq!(
        from_v2,
        DivergentWireTarget {
            value: 7,
            route: "via_v2".to_owned(),
        }
    );

    // Version 3 shares wire type SharedWireV1 but runs its own #[with(special_v1_to_target)] => Self arm
    let from_v3: DivergentWireTarget = serde_json::from_str(r#"{"version":3,"value":7}"#).unwrap();
    assert_eq!(
        from_v3,
        DivergentWireTarget {
            value: 70,
            route: "special".to_owned(),
        }
    );

    // Version 4 deserializes Self directly
    let from_v4: DivergentWireTarget =
        serde_json::from_str(r#"{"version":4,"value":7,"route":"direct"}"#).unwrap();
    assert_eq!(
        from_v4,
        DivergentWireTarget {
            value: 7,
            route: "direct".to_owned(),
        }
    );
}

// =========================================================================
// 5. Explicit `=> <Type>` chains, jumps, and domain target (`=> TargetStruct`)
// =========================================================================

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct TypeChainV0 {
    pub raw: i32,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct TypeChainV1 {
    pub step: i32,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct TypeChainV2 {
    pub step: i32,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct TypeChainV3 {
    pub step: i32,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypeChainV4 {
    pub step: i32,
    pub path: String,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct TypeChainDirect {
    pub direct: i32,
}

#[backwards_compat(
    versions(
        0: TypeChainV0 => TypeChainV3,
        1: TypeChainV1 => 2,
        2: TypeChainV2 => TypeChainV3,
        3: TypeChainV3 => TypeChainV4,
        #[current]
        4: TypeChainV4,
        5: TypeChainDirect => TypeChainTarget,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeChainTarget {
    pub step: i32,
    pub path: String,
}

impl From<TypeChainV0> for TypeChainV3 {
    fn from(v: TypeChainV0) -> Self {
        Self { step: v.raw + 30 }
    }
}

impl From<TypeChainV1> for TypeChainV2 {
    fn from(v: TypeChainV1) -> Self {
        Self { step: v.step + 1 }
    }
}

impl From<TypeChainV2> for TypeChainV3 {
    fn from(v: TypeChainV2) -> Self {
        Self { step: v.step + 10 }
    }
}

impl From<TypeChainV3> for TypeChainV4 {
    fn from(v: TypeChainV3) -> Self {
        Self {
            step: v.step + 100,
            path: "v4".to_owned(),
        }
    }
}

impl From<TypeChainV4> for TypeChainTarget {
    fn from(v: TypeChainV4) -> Self {
        Self {
            step: v.step,
            path: v.path,
        }
    }
}

impl From<TypeChainTarget> for TypeChainV4 {
    fn from(t: TypeChainTarget) -> Self {
        Self {
            step: t.step,
            path: t.path,
        }
    }
}

impl From<TypeChainDirect> for TypeChainTarget {
    fn from(v: TypeChainDirect) -> Self {
        Self {
            step: v.direct,
            path: "direct".to_owned(),
        }
    }
}

#[test]
fn test_explicit_type_targets_chains_jumps_and_domain_target() {
    // Jump: V0 => V3 => V4 => Target (+30 +100)
    let from_v0: TypeChainTarget = serde_json::from_str(r#"{"version":0,"raw":5}"#).unwrap();
    assert_eq!(
        from_v0,
        TypeChainTarget {
            step: 135,
            path: "v4".to_owned(),
        }
    );

    // Mixed chain: V1 => 2 (V2) => V3 => V4 => Target (+1 +10 +100)
    let from_v1: TypeChainTarget = serde_json::from_str(r#"{"version":1,"step":2}"#).unwrap();
    assert_eq!(
        from_v1,
        TypeChainTarget {
            step: 113,
            path: "v4".to_owned(),
        }
    );
    let from_v2: TypeChainTarget = serde_json::from_str(r#"{"version":2,"step":3}"#).unwrap();
    assert_eq!(from_v2, from_v1);

    // Direct domain target bypassing current wire TypeChainV4
    let from_direct: TypeChainTarget = serde_json::from_str(r#"{"version":5,"direct":77}"#).unwrap();
    assert_eq!(
        from_direct,
        TypeChainTarget {
            step: 77,
            path: "direct".to_owned(),
        }
    );
    assert_eq!(TypeChainTarget::from(TypeChainDirect { direct: 77 }), from_direct);

    // Serialization uses #[current] version 4
    let serialized = serde_json::to_string(&from_v0).unwrap();
    assert_eq!(serialized, r#"{"version":4,"step":135,"path":"v4"}"#);
}

// =========================================================================
// 6. Bidirectional duplicate-type `=>` inheritance (forward & reverse)
// =========================================================================

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct InheritV1 {
    pub v1_num: i32,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct InheritV2 {
    pub v2_name: String,
}

#[backwards_compat(
    versions(
        _: InheritV1,
        _: InheritV2,
        1: InheritV1 => Self,
        2: InheritV2 => Self,
        3: Self,
    )
)]
#[allow(deprecated, reason = "tests identical separate rows")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForwardInheritTarget {
    pub summary: String,
}

impl From<InheritV1> for ForwardInheritTarget {
    fn from(v: InheritV1) -> Self {
        Self {
            summary: format!("v1:{}", v.v1_num),
        }
    }
}

impl From<InheritV2> for ForwardInheritTarget {
    fn from(v: InheritV2) -> Self {
        Self {
            summary: format!("v2:{}", v.v2_name),
        }
    }
}

#[backwards_compat(
    versions(
        1: InheritV1 => Self,
        2: InheritV2 => Self,
        _: InheritV1,
        _: InheritV2,
        3: Self,
    )
)]
#[allow(deprecated, reason = "tests identical separate rows")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReverseInheritTarget {
    pub summary: String,
}

impl From<InheritV1> for ReverseInheritTarget {
    fn from(v: InheritV1) -> Self {
        Self {
            summary: format!("v1:{}", v.v1_num),
        }
    }
}

impl From<InheritV2> for ReverseInheritTarget {
    fn from(v: InheritV2) -> Self {
        Self {
            summary: format!("v2:{}", v.v2_name),
        }
    }
}

#[test]
fn test_duplicate_type_inheritance_forward_and_reverse() {
    // Forward order
    let fwd_untagged_v1: ForwardInheritTarget = serde_json::from_str(r#"{"v1_num":10}"#).unwrap();
    let fwd_untagged_v2: ForwardInheritTarget = serde_json::from_str(r#"{"v2_name":"alpha"}"#).unwrap();
    let fwd_tagged_v1: ForwardInheritTarget = serde_json::from_str(r#"{"version":1,"v1_num":10}"#).unwrap();
    let fwd_tagged_v2: ForwardInheritTarget =
        serde_json::from_str(r#"{"version":2,"v2_name":"alpha"}"#).unwrap();
    let fwd_current: ForwardInheritTarget =
        serde_json::from_str(r#"{"version":3,"summary":"current"}"#).unwrap();

    assert_eq!(
        fwd_untagged_v1,
        ForwardInheritTarget {
            summary: "v1:10".to_owned()
        }
    );
    assert_eq!(fwd_tagged_v1, fwd_untagged_v1);
    assert_eq!(
        fwd_untagged_v2,
        ForwardInheritTarget {
            summary: "v2:alpha".to_owned()
        }
    );
    assert_eq!(fwd_tagged_v2, fwd_untagged_v2);
    assert_eq!(
        fwd_current,
        ForwardInheritTarget {
            summary: "current".to_owned()
        }
    );
    assert_eq!(
        serde_json::to_string(&fwd_current).unwrap(),
        r#"{"version":3,"summary":"current"}"#
    );

    // Reverse order
    let rev_untagged_v1: ReverseInheritTarget = serde_json::from_str(r#"{"v1_num":20}"#).unwrap();
    let rev_untagged_v2: ReverseInheritTarget = serde_json::from_str(r#"{"v2_name":"beta"}"#).unwrap();
    let rev_tagged_v1: ReverseInheritTarget = serde_json::from_str(r#"{"version":1,"v1_num":20}"#).unwrap();
    let rev_tagged_v2: ReverseInheritTarget =
        serde_json::from_str(r#"{"version":2,"v2_name":"beta"}"#).unwrap();
    let rev_current: ReverseInheritTarget =
        serde_json::from_str(r#"{"version":3,"summary":"current"}"#).unwrap();

    assert_eq!(
        rev_untagged_v1,
        ReverseInheritTarget {
            summary: "v1:20".to_owned()
        }
    );
    assert_eq!(rev_tagged_v1, rev_untagged_v1);
    assert_eq!(
        rev_untagged_v2,
        ReverseInheritTarget {
            summary: "v2:beta".to_owned()
        }
    );
    assert_eq!(rev_tagged_v2, rev_untagged_v2);
    assert_eq!(
        rev_current,
        ReverseInheritTarget {
            summary: "current".to_owned()
        }
    );
    assert_eq!(
        serde_json::to_string(&rev_current).unwrap(),
        r#"{"version":3,"summary":"current"}"#
    );
}

// =========================================================================
// 7. Targeting a type shared across multiple rows and inline pipe aliases
// =========================================================================

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct SharedV1 {
    pub val: i32,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct SharedV2 {
    pub val: i32,
}

impl From<SharedV1> for SharedV2 {
    fn from(v: SharedV1) -> Self {
        Self { val: v.val * 2 }
    }
}

#[backwards_compat(
    versions(
        1: SharedV1 => 2,
        2: SharedV2,
        3: SharedV2,
        4: Self,
    )
)]
#[allow(deprecated, reason = "tests identical separate rows")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MultiRowTypeTarget {
    pub val: i32,
}

impl From<SharedV2> for MultiRowTypeTarget {
    fn from(v: SharedV2) -> Self {
        Self { val: v.val + 1 }
    }
}

#[backwards_compat(
    versions(
        1: SharedV1 => SharedV2,
        _ | 2 | 20: SharedV2,
        3: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipeAliasTypeTarget {
    pub val: i32,
}

impl From<SharedV2> for PipeAliasTypeTarget {
    fn from(v: SharedV2) -> Self {
        Self { val: v.val + 10 }
    }
}

#[test]
fn test_explicit_type_target_shared_rows_and_pipe_aliases() {
    let m1: MultiRowTypeTarget = serde_json::from_str(r#"{"version":1,"val":4}"#).unwrap();
    let m2: MultiRowTypeTarget = serde_json::from_str(r#"{"version":2,"val":8}"#).unwrap();
    let m3: MultiRowTypeTarget = serde_json::from_str(r#"{"version":3,"val":8}"#).unwrap();
    assert_eq!(m1, MultiRowTypeTarget { val: 9 });
    assert_eq!(m2, MultiRowTypeTarget { val: 9 });
    assert_eq!(m3, MultiRowTypeTarget { val: 9 });
    assert_eq!(serde_json::to_string(&m1).unwrap(), r#"{"version":4,"val":9}"#);

    let p1: PipeAliasTypeTarget = serde_json::from_str(r#"{"version":1,"val":4}"#).unwrap();
    let p_untagged: PipeAliasTypeTarget = serde_json::from_str(r#"{"val":8}"#).unwrap();
    let p_int: PipeAliasTypeTarget = serde_json::from_str(r#"{"version":2,"val":8}"#).unwrap();
    let p_str: PipeAliasTypeTarget = serde_json::from_str(r#"{"version":20,"val":8}"#).unwrap();
    assert_eq!(p1, PipeAliasTypeTarget { val: 18 });
    assert_eq!(p_untagged, p1);
    assert_eq!(p_int, p1);
    assert_eq!(p_str, p1);
    assert_eq!(serde_json::to_string(&p1).unwrap(), r#"{"version":3,"val":18}"#);
}

// =========================================================================
// 8. `=> <Type>` with `#[fallible]`, `#[with(...)]`, and generics/lifetimes
// =========================================================================

mod generic_converters {
    use super::{GenV1, GenV2, ParseConfigError};

    pub fn upgrade_v1<T>(v: GenV1<'_, T>) -> Result<GenV2<'_, T>, ParseConfigError> {
        let port = v
            .port_str
            .parse::<u16>()
            .map_err(|_| ParseConfigError::InvalidPort(v.port_str.to_owned()))?;
        Ok(GenV2 {
            port,
            tag: v.tag,
            payload: v.payload,
        })
    }
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct GenV1<'a, T> {
    pub port_str: &'a str,
    pub tag: &'a str,
    pub payload: T,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct GenV2<'a, T> {
    pub port: u16,
    pub tag: &'a str,
    pub payload: T,
}

#[backwards_compat(
    versions(
        #[migrate(try_with = generic_converters::upgrade_v1)]
        1: GenV1<'a, T> => GenV2<'a, T>,
        2: GenV2<'a, T> => GenTarget<'a, T>,
        3: Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
pub struct GenTarget<'a, T> {
    pub port: u16,
    pub tag: &'a str,
    pub payload: T,
}

impl<'a, T> From<GenV2<'a, T>> for GenTarget<'a, T> {
    fn from(v: GenV2<'a, T>) -> Self {
        Self {
            port: v.port,
            tag: v.tag,
            payload: v.payload,
        }
    }
}

#[test]
fn test_explicit_type_with_fallible_with_fn_and_generics() {
    let json_v1 = r#"{"version":1,"port_str":"9000","tag":"edge","payload":42}"#;
    let parsed: GenTarget<'_, i32> = serde_json::from_str(json_v1).unwrap();
    assert_eq!(
        parsed,
        GenTarget {
            port: 9000,
            tag: "edge",
            payload: 42,
        }
    );

    let de_err = serde_json::from_str::<GenTarget<'_, i32>>(
        r#"{"version":1,"port_str":"bad","tag":"edge","payload":1}"#,
    )
    .unwrap_err();
    assert!(de_err.to_string().contains("invalid port: bad"));

    // Serialization uses version 3
    let serialized = serde_json::to_string(&parsed).unwrap();
    assert_eq!(
        serialized,
        r#"{"version":3,"port":9000,"tag":"edge","payload":42}"#
    );
}

// =========================================================================
// 7. Explicit back-and-forth type migrations (zero deprecation warnings)
// =========================================================================

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BounceWireA {
    pub value: i32,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct BounceWireB {
    pub value: i32,
}

impl From<BounceWireA> for BounceWireB {
    fn from(a: BounceWireA) -> Self {
        Self { value: a.value + 10 }
    }
}

impl From<BounceWireB> for BounceWireA {
    fn from(b: BounceWireB) -> Self {
        Self { value: b.value * 2 }
    }
}

#[backwards_compat(
    versions(
        1: BounceWireA => 2,
        2: BounceWireB => 3,
        3: BounceWireA,
    )
)]
#[derive(Debug, PartialEq, Eq)]
pub struct BounceTarget {
    pub value: i32,
}

impl From<BounceWireA> for BounceTarget {
    fn from(a: BounceWireA) -> Self {
        Self { value: a.value + 1 }
    }
}

impl From<&BounceTarget> for BounceWireA {
    fn from(t: &BounceTarget) -> Self {
        Self { value: t.value }
    }
}

#[test]
fn test_explicit_back_and_forth_wire_type_migration() {
    use backwards_compat::Migrated;

    // v1: BounceWireA(5) -> BounceWireB(15) -> BounceWireA(30) -> BounceTarget(31)
    let from_v1: Migrated<BounceTarget> = serde_json::from_str(r#"{"version":1,"value":5}"#).unwrap();
    assert_eq!(from_v1.value, BounceTarget { value: 31 });
    assert_eq!(from_v1.source_version, Some(1));
    assert!(from_v1.was_migrated());

    // v2: BounceWireB(5) -> BounceWireA(10) -> BounceTarget(11)
    let from_v2: Migrated<BounceTarget> = serde_json::from_str(r#"{"version":2,"value":5}"#).unwrap();
    assert_eq!(from_v2.value, BounceTarget { value: 11 });
    assert_eq!(from_v2.source_version, Some(2));
    assert!(from_v2.was_migrated());

    // v3: BounceWireA(5) -> BounceTarget(6)
    let from_v3: Migrated<BounceTarget> = serde_json::from_str(r#"{"version":3,"value":5}"#).unwrap();
    assert_eq!(from_v3.value, BounceTarget { value: 6 });
    assert_eq!(from_v3.source_version, Some(3));
    assert!(!from_v3.was_migrated());
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct SelfBounceB {
    pub value: i32,
    pub trace: String,
}

#[backwards_compat(
    versions(
        1: Self => 2,
        2: SelfBounceB => 3,
        3: Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
pub struct SelfBounceTarget {
    pub value: i32,
    pub trace: String,
}

impl From<SelfBounceTarget> for SelfBounceB {
    fn from(t: SelfBounceTarget) -> Self {
        Self {
            value: t.value + 100,
            trace: format!("{}:to_b", t.trace),
        }
    }
}

impl From<SelfBounceB> for SelfBounceTarget {
    fn from(b: SelfBounceB) -> Self {
        Self {
            value: b.value + 1,
            trace: format!("{}:to_self", b.trace),
        }
    }
}

#[test]
fn test_explicit_back_and_forth_self_migration() {
    use backwards_compat::Migrated;

    // v1: shadow wire -> Self -> SelfBounceB -> Self
    let from_v1: Migrated<SelfBounceTarget> =
        serde_json::from_str(r#"{"version":1,"value":7,"trace":"v1"}"#).unwrap();
    assert_eq!(
        from_v1.value,
        SelfBounceTarget {
            value: 108,
            trace: "v1:to_b:to_self".to_owned(),
        }
    );
    assert_eq!(from_v1.source_version, Some(1));
    assert!(from_v1.was_migrated());

    // v2: SelfBounceB -> Self
    let from_v2: Migrated<SelfBounceTarget> =
        serde_json::from_str(r#"{"version":2,"value":7,"trace":"v2"}"#).unwrap();
    assert_eq!(
        from_v2.value,
        SelfBounceTarget {
            value: 8,
            trace: "v2:to_self".to_owned(),
        }
    );
    assert_eq!(from_v2.source_version, Some(2));
    assert!(from_v2.was_migrated());

    // v3: shadow wire -> Self (no migration steps)
    let from_v3: Migrated<SelfBounceTarget> =
        serde_json::from_str(r#"{"version":3,"value":7,"trace":"v3"}"#).unwrap();
    assert_eq!(
        from_v3.value,
        SelfBounceTarget {
            value: 7,
            trace: "v3".to_owned(),
        }
    );
    assert_eq!(from_v3.source_version, Some(3));
    assert!(!from_v3.was_migrated());
}

// =========================================================================
// 8. Merged match arms at runtime across internal, adjacent, and external
// =========================================================================

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct PreV6Wire {
    pub raw: i32,
}

#[backwards_compat(
    versions(
        "3" | "4" | "5": PreV6Wire => Self,
        "6": Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
pub struct MergedInternalStr {
    pub value: i32,
}

impl From<PreV6Wire> for MergedInternalStr {
    fn from(w: PreV6Wire) -> Self {
        Self { value: w.raw * 2 }
    }
}

#[backwards_compat(
    versions(
        1 | 2 | 3: PreV6Wire => Self,
        4: Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
pub struct MergedInternalInt {
    pub value: i32,
}

impl From<PreV6Wire> for MergedInternalInt {
    fn from(w: PreV6Wire) -> Self {
        Self { value: w.raw * 2 }
    }
}

#[backwards_compat(
    tag = "ver",
    content = "data",
    versions(
        "3" | "4" | "5": PreV6Wire => Self,
        "6": Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
pub struct MergedAdjacentStr {
    pub value: i32,
}

impl From<PreV6Wire> for MergedAdjacentStr {
    fn from(w: PreV6Wire) -> Self {
        Self { value: w.raw * 2 }
    }
}

#[backwards_compat(
    tag = "ver",
    content = "data",
    versions(
        1 | 2 | 3: PreV6Wire => Self,
        4: Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
pub struct MergedAdjacentInt {
    pub value: i32,
}

impl From<PreV6Wire> for MergedAdjacentInt {
    fn from(w: PreV6Wire) -> Self {
        Self { value: w.raw * 2 }
    }
}

#[backwards_compat(
    external,
    versions(
        "3" | "4" | "5": PreV6Wire => Self,
        "6": Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
pub struct MergedExternalStr {
    pub value: i32,
}

impl From<PreV6Wire> for MergedExternalStr {
    fn from(w: PreV6Wire) -> Self {
        Self { value: w.raw * 2 }
    }
}

#[backwards_compat(
    external,
    versions(
        1 | 2 | 3: PreV6Wire => Self,
        4: Self,
    )
)]
#[derive(Debug, PartialEq, Eq)]
pub struct MergedExternalInt {
    pub value: i32,
}

impl From<PreV6Wire> for MergedExternalInt {
    fn from(w: PreV6Wire) -> Self {
        Self { value: w.raw * 2 }
    }
}

#[test]
fn test_merged_arms_runtime_source_version_all_taggings() {
    use backwards_compat::Migrated;

    // Internal tagging: Str & Int
    for tag in ["3", "4", "5"] {
        let json = format!(r#"{{"version":"{tag}","raw":21}}"#);
        let m: Migrated<MergedInternalStr> = serde_json::from_str(&json).unwrap();
        assert_eq!(m.value, MergedInternalStr { value: 42 });
        assert_eq!(m.source_version, Some(tag));
        assert!(m.was_migrated());
    }
    let m_cur: Migrated<MergedInternalStr> = serde_json::from_str(r#"{"version":"6","value":99}"#).unwrap();
    assert_eq!(m_cur.value, MergedInternalStr { value: 99 });
    assert_eq!(m_cur.source_version, Some("6"));
    assert!(!m_cur.was_migrated());

    for tag in [1u64, 2, 3] {
        let json = format!(r#"{{"version":{tag},"raw":21}}"#);
        let m: Migrated<MergedInternalInt> = serde_json::from_str(&json).unwrap();
        assert_eq!(m.value, MergedInternalInt { value: 42 });
        assert_eq!(m.source_version, Some(tag));
        assert!(m.was_migrated());
    }
    let m_cur: Migrated<MergedInternalInt> = serde_json::from_str(r#"{"version":4,"value":99}"#).unwrap();
    assert_eq!(m_cur.value, MergedInternalInt { value: 99 });
    assert_eq!(m_cur.source_version, Some(4));
    assert!(!m_cur.was_migrated());

    // Adjacent tagging (map and positional seq): Str & Int
    for tag in ["3", "4", "5"] {
        let map_json = format!(r#"{{"ver":"{tag}","data":{{"raw":21}}}}"#);
        let m_map: Migrated<MergedAdjacentStr> = serde_json::from_str(&map_json).unwrap();
        assert_eq!(m_map.value, MergedAdjacentStr { value: 42 });
        assert_eq!(m_map.source_version, Some(tag));
        assert!(m_map.was_migrated());

        let seq_json = format!(r#"["{tag}",{{"raw":21}}]"#);
        let m_seq: Migrated<MergedAdjacentStr> = serde_json::from_str(&seq_json).unwrap();
        assert_eq!(m_seq.value, MergedAdjacentStr { value: 42 });
        assert_eq!(m_seq.source_version, Some(tag));
        assert!(m_seq.was_migrated());
    }
    let m_cur: Migrated<MergedAdjacentStr> =
        serde_json::from_str(r#"{"ver":"6","data":{"value":99}}"#).unwrap();
    assert_eq!(m_cur.source_version, Some("6"));
    assert!(!m_cur.was_migrated());

    for tag in [1u64, 2, 3] {
        let map_json = format!(r#"{{"ver":{tag},"data":{{"raw":21}}}}"#);
        let m_map: Migrated<MergedAdjacentInt> = serde_json::from_str(&map_json).unwrap();
        assert_eq!(m_map.value, MergedAdjacentInt { value: 42 });
        assert_eq!(m_map.source_version, Some(tag));
        assert!(m_map.was_migrated());

        let seq_json = format!(r#"[{tag},{{"raw":21}}]"#);
        let m_seq: Migrated<MergedAdjacentInt> = serde_json::from_str(&seq_json).unwrap();
        assert_eq!(m_seq.value, MergedAdjacentInt { value: 42 });
        assert_eq!(m_seq.source_version, Some(tag));
        assert!(m_seq.was_migrated());
    }
    let m_cur: Migrated<MergedAdjacentInt> =
        serde_json::from_str(r#"{"ver":4,"data":{"value":99}}"#).unwrap();
    assert_eq!(m_cur.source_version, Some(4));
    assert!(!m_cur.was_migrated());

    // External tagging: Str & Int
    for tag in ["3", "4", "5"] {
        let json = format!(r#"{{"{tag}":{{"raw":21}}}}"#);
        let m: Migrated<MergedExternalStr> = serde_json::from_str(&json).unwrap();
        assert_eq!(m.value, MergedExternalStr { value: 42 });
        assert_eq!(m.source_version, Some(tag));
        assert!(m.was_migrated());
    }
    let m_cur: Migrated<MergedExternalStr> = serde_json::from_str(r#"{"6":{"value":99}}"#).unwrap();
    assert_eq!(m_cur.value, MergedExternalStr { value: 99 });
    assert_eq!(m_cur.source_version, Some("6"));
    assert!(!m_cur.was_migrated());

    for tag in [1u64, 2, 3] {
        let json = format!(r#"{{"{tag}":{{"raw":21}}}}"#);
        let m: Migrated<MergedExternalInt> = serde_json::from_str(&json).unwrap();
        assert_eq!(m.value, MergedExternalInt { value: 42 });
        assert_eq!(m.source_version, Some(tag));
        assert!(m.was_migrated());
    }
    let m_cur: Migrated<MergedExternalInt> = serde_json::from_str(r#"{"4":{"value":99}}"#).unwrap();
    assert_eq!(m_cur.value, MergedExternalInt { value: 99 });
    assert_eq!(m_cur.source_version, Some(4));
    assert!(!m_cur.was_migrated());
}

// =========================================================================
// 10. Same-type #[migrate(with = ...)] / #[migrate(try_with = ...)] chains
// =========================================================================

#[derive(Debug, Error, PartialEq, Eq)]
#[error("invalid value {0}: must be in 1..=1000")]
pub struct SameTypeRangeError(i32);

const fn same_type_v1_to_v2(mut v: SameTypeSeqChain) -> SameTypeSeqChain {
    v.val *= 10;
    v
}

const fn same_type_v2_to_v3(mut v: SameTypeSeqChain) -> Result<SameTypeSeqChain, SameTypeRangeError> {
    if v.val <= 0 || v.val > 1000 {
        return Err(SameTypeRangeError(v.val));
    }
    v.val += 5;
    Ok(v)
}

#[backwards_compat(
    versions(
        #[migrate(with = same_type_v1_to_v2)]
        1: Self,
        #[migrate(try_with = same_type_v2_to_v3)]
        2: Self,
        #[current]
        3: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SameTypeSeqChain {
    pub val: i32,
}

#[test]
fn test_same_type_sequential_self_chain() {
    use backwards_compat::Migrated;

    // v1 runs step 1 (* 10) then step 2 (+ 5): (2 * 10) + 5 = 25
    let m1: Migrated<SameTypeSeqChain> = serde_json::from_str(r#"{"version":1,"val":2}"#).unwrap();
    assert_eq!(m1.value, SameTypeSeqChain { val: 25 });
    assert_eq!(m1.source_version, Some(1));
    assert!(m1.was_migrated());

    // v2 runs only step 2 (+ 5): 2 + 5 = 7
    let m2: Migrated<SameTypeSeqChain> = serde_json::from_str(r#"{"version":2,"val":2}"#).unwrap();
    assert_eq!(m2.value, SameTypeSeqChain { val: 7 });
    assert_eq!(m2.source_version, Some(2));
    assert!(m2.was_migrated());

    // v3 runs neither step (even out-of-range values pass untouched)
    let m3: Migrated<SameTypeSeqChain> = serde_json::from_str(r#"{"version":3,"val":5000}"#).unwrap();
    assert_eq!(m3.value, SameTypeSeqChain { val: 5000 });
    assert_eq!(m3.source_version, Some(3));
    assert!(!m3.was_migrated());

    // Serialization writes current version 3 without invoking migration steps
    assert_eq!(
        serde_json::to_string(&m1.value).unwrap(),
        r#"{"version":3,"val":25}"#
    );

    // Fallible step 2 error propagates for v1 (200 * 10 = 2000 > 1000)
    let err_v1 = serde_json::from_str::<SameTypeSeqChain>(r#"{"version":1,"val":200}"#).unwrap_err();
    assert!(err_v1.to_string().contains("invalid value 2000"));

    // Fallible step 2 error propagates for v2 (0 <= 0)
    let err_v2 = serde_json::from_str::<SameTypeSeqChain>(r#"{"version":2,"val":0}"#).unwrap_err();
    assert!(err_v2.to_string().contains("invalid value 0"));
}

fn dag_step_jump(mut v: SameTypeDag) -> SameTypeDag {
    v.trace.push("0->3".to_owned());
    v
}

fn dag_step_1(mut v: SameTypeDag) -> SameTypeDag {
    v.trace.push("1->2".to_owned());
    v
}

fn dag_step_2(mut v: SameTypeDag) -> SameTypeDag {
    v.trace.push("2->3".to_owned());
    v
}

fn dag_step_3(mut v: SameTypeDag) -> SameTypeDag {
    v.trace.push("3->Self".to_owned());
    v
}

#[backwards_compat(
    versions(
        #[migrate(with = dag_step_jump)]
        0: Self => 3,
        #[migrate(with = dag_step_1)]
        1: Self => 2,
        #[migrate(with = dag_step_2)]
        2: Self => 3,
        #[migrate(with = dag_step_3)]
        3: Self => Self,
        #[current]
        4: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SameTypeDag {
    pub trace: Vec<String>,
}

#[test]
fn test_same_type_explicit_tag_and_self_targets() {
    let from_v0: SameTypeDag = serde_json::from_str(r#"{"version":0,"trace":[]}"#).unwrap();
    assert_eq!(from_v0.trace, vec!["0->3", "3->Self"]);

    let from_v1: SameTypeDag = serde_json::from_str(r#"{"version":1,"trace":[]}"#).unwrap();
    assert_eq!(from_v1.trace, vec!["1->2", "2->3", "3->Self"]);

    let from_v2: SameTypeDag = serde_json::from_str(r#"{"version":2,"trace":[]}"#).unwrap();
    assert_eq!(from_v2.trace, vec!["2->3", "3->Self"]);

    let from_v3: SameTypeDag = serde_json::from_str(r#"{"version":3,"trace":[]}"#).unwrap();
    assert_eq!(from_v3.trace, vec!["3->Self"]);

    let from_v4: SameTypeDag = serde_json::from_str(r#"{"version":4,"trace":[]}"#).unwrap();
    assert_eq!(from_v4.trace, Vec::<String>::new());

    assert_eq!(
        serde_json::to_string(&from_v4).unwrap(),
        r#"{"version":4,"trace":[]}"#
    );
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct SameTypeWireV1 {
    pub raw: i32,
}

const fn fix_wire_v1(mut w: SameTypeWireV1) -> SameTypeWireV1 {
    w.raw *= 10;
    w
}

#[backwards_compat(
    versions(
        #[migrate(with = fix_wire_v1)]
        1: SameTypeWireV1 => 2,
        2: SameTypeWireV1 => Self,
        #[current]
        3: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SameTypeWireTarget {
    pub value: i32,
}

impl From<SameTypeWireV1> for SameTypeWireTarget {
    fn from(w: SameTypeWireV1) -> Self {
        Self { value: w.raw + 1 }
    }
}

#[test]
fn test_same_type_intermediate_wire_type() {
    // v1 runs fix_wire_v1 (3 * 10 = 30), then From<SameTypeWireV1> (30 + 1 = 31)
    let from_v1: SameTypeWireTarget = serde_json::from_str(r#"{"version":1,"raw":3}"#).unwrap();
    assert_eq!(from_v1, SameTypeWireTarget { value: 31 });

    // v2 skips fix_wire_v1, running only From<SameTypeWireV1> (3 + 1 = 4)
    let from_v2: SameTypeWireTarget = serde_json::from_str(r#"{"version":2,"raw":3}"#).unwrap();
    assert_eq!(from_v2, SameTypeWireTarget { value: 4 });

    // v3 deserializes directly as Self
    let from_v3: SameTypeWireTarget = serde_json::from_str(r#"{"version":3,"value":3}"#).unwrap();
    assert_eq!(from_v3, SameTypeWireTarget { value: 3 });
}

const fn bump_pipe_count(mut v: SameTypePipeAlias) -> SameTypePipeAlias {
    v.count += 1;
    v
}

#[backwards_compat(
    versions(
        #[migrate(with = bump_pipe_count)]
        1 | 2: Self,
        #[current]
        3: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SameTypePipeAlias {
    pub count: i32,
}

#[test]
fn test_same_type_pipe_alias_runs_once() {
    use backwards_compat::Migrated;

    let m1: Migrated<SameTypePipeAlias> = serde_json::from_str(r#"{"version":1,"count":10}"#).unwrap();
    assert_eq!(m1.value, SameTypePipeAlias { count: 11 });
    assert_eq!(m1.source_version, Some(1));
    assert!(m1.was_migrated());

    let m2: Migrated<SameTypePipeAlias> = serde_json::from_str(r#"{"version":2,"count":10}"#).unwrap();
    assert_eq!(m2.value, SameTypePipeAlias { count: 11 });
    assert_eq!(m2.source_version, Some(2));
    assert!(m2.was_migrated());

    let m3: Migrated<SameTypePipeAlias> = serde_json::from_str(r#"{"version":3,"count":10}"#).unwrap();
    assert_eq!(m3.value, SameTypePipeAlias { count: 10 });
    assert_eq!(m3.source_version, Some(3));
    assert!(!m3.was_migrated());
}

const fn bare_prefix_step_2(mut v: BareBeforeWith) -> BareBeforeWith {
    v.val += 100;
    v
}

#[backwards_compat(
    versions(
        1: Self,
        #[migrate(with = bare_prefix_step_2)]
        2: Self,
        #[current]
        3: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BareBeforeWith {
    pub val: i32,
}

#[test]
fn test_bare_same_type_row_before_with_row() {
    // v1 falls through to v2 and runs bare_prefix_step_2
    let from_v1: BareBeforeWith = serde_json::from_str(r#"{"version":1,"val":5}"#).unwrap();
    assert_eq!(from_v1, BareBeforeWith { val: 105 });

    // v2 runs bare_prefix_step_2
    let from_v2: BareBeforeWith = serde_json::from_str(r#"{"version":2,"val":5}"#).unwrap();
    assert_eq!(from_v2, BareBeforeWith { val: 105 });

    // v3 is current and skips bare_prefix_step_2
    let from_v3: BareBeforeWith = serde_json::from_str(r#"{"version":3,"val":5}"#).unwrap();
    assert_eq!(from_v3, BareBeforeWith { val: 5 });
}

// ============================================================================
// First-class separate-row duplicate-type inheritance with per-row attributes
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedRowWireA {
    pub raw: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedRowWireC {
    pub scaled: i32,
}

#[backwards_compat(
    versions(
        _: SharedRowWireA,
        #[serialize]
        1: SharedRowWireA => SharedRowWireC,
        #[cfg(all())]
        2: SharedRowWireA => SharedRowWireC,
        #[cfg(any())]
        99: SharedRowWireA => SharedRowWireC,
        #[current]
        3: SharedRowWireC,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeparateRowsPerAttrTarget {
    pub scaled: i32,
}

impl From<SharedRowWireA> for SharedRowWireC {
    fn from(a: SharedRowWireA) -> Self {
        Self { scaled: a.raw * 2 }
    }
}

impl From<SharedRowWireC> for SeparateRowsPerAttrTarget {
    fn from(c: SharedRowWireC) -> Self {
        Self { scaled: c.scaled }
    }
}

impl From<&SeparateRowsPerAttrTarget> for SharedRowWireA {
    fn from(target: &SeparateRowsPerAttrTarget) -> Self {
        Self {
            raw: target.scaled / 2,
        }
    }
}

#[test]
fn test_separate_rows_shared_type_with_untagged_serialize_and_cfg() {
    use backwards_compat::{BackwardsCompat, Migrated};

    assert_eq!(SeparateRowsPerAttrTarget::CURRENT_VERSION, 3);
    assert_eq!(SeparateRowsPerAttrTarget::SERIALIZE_VERSION, 1);

    // Unversioned `_` inherits `=> SharedRowWireC` from `1`.
    let from_untagged: Migrated<SeparateRowsPerAttrTarget> = serde_json::from_str(r#"{"raw":10}"#).unwrap();
    assert_eq!(from_untagged.value, SeparateRowsPerAttrTarget { scaled: 20 });
    assert_eq!(from_untagged.source_version, None);
    assert!(from_untagged.was_migrated());

    // Version 1 (`#[serialize]`) deserializes via `SharedRowWireA => SharedRowWireC`.
    let from_v1: Migrated<SeparateRowsPerAttrTarget> =
        serde_json::from_str(r#"{"version":1,"raw":10}"#).unwrap();
    assert_eq!(from_v1.value, SeparateRowsPerAttrTarget { scaled: 20 });
    assert_eq!(from_v1.source_version, Some(1));
    assert!(from_v1.was_migrated());

    // Active `#[cfg(all())]` version 2 also deserializes via `SharedRowWireA => SharedRowWireC`.
    let from_v2: Migrated<SeparateRowsPerAttrTarget> =
        serde_json::from_str(r#"{"version":2,"raw":10}"#).unwrap();
    assert_eq!(from_v2.value, SeparateRowsPerAttrTarget { scaled: 20 });
    assert_eq!(from_v2.source_version, Some(2));
    assert!(from_v2.was_migrated());

    // Disabled `#[cfg(any())]` version 99 is not compiled in.
    serde_json::from_str::<SeparateRowsPerAttrTarget>(r#"{"version":99,"raw":10}"#).unwrap_err();

    // Current version 3 deserializes directly from `SharedRowWireC`.
    let from_v3: Migrated<SeparateRowsPerAttrTarget> =
        serde_json::from_str(r#"{"version":3,"scaled":20}"#).unwrap();
    assert_eq!(from_v3.value, SeparateRowsPerAttrTarget { scaled: 20 });
    assert_eq!(from_v3.source_version, Some(3));
    assert!(!from_v3.was_migrated());

    // Default serialization emits version 1 (`#[serialize]`) using `SharedRowWireA`.
    let serialized = serde_json::to_string(&SeparateRowsPerAttrTarget { scaled: 20 }).unwrap();
    assert_eq!(serialized, r#"{"version":1,"raw":10}"#);
}

#[backwards_compat(
    versions(
        _: SharedRowWireA,
        #[serialize]
        2: SharedRowWireA => Self,
        3: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UntaggedAndSerializeSharedType {
    pub raw: i32,
}

impl From<SharedRowWireA> for UntaggedAndSerializeSharedType {
    fn from(a: SharedRowWireA) -> Self {
        Self { raw: a.raw }
    }
}

impl From<&UntaggedAndSerializeSharedType> for SharedRowWireA {
    fn from(t: &UntaggedAndSerializeSharedType) -> Self {
        Self { raw: t.raw }
    }
}

#[test]
fn test_untagged_and_serialize_separate_rows_to_self() {
    use backwards_compat::BackwardsCompat;

    assert_eq!(UntaggedAndSerializeSharedType::CURRENT_VERSION, 3);
    assert_eq!(UntaggedAndSerializeSharedType::SERIALIZE_VERSION, 2);

    let from_untagged: UntaggedAndSerializeSharedType = serde_json::from_str(r#"{"raw":7}"#).unwrap();
    assert_eq!(from_untagged, UntaggedAndSerializeSharedType { raw: 7 });

    let from_v2: UntaggedAndSerializeSharedType = serde_json::from_str(r#"{"version":2,"raw":7}"#).unwrap();
    assert_eq!(from_v2, UntaggedAndSerializeSharedType { raw: 7 });

    let from_v3: UntaggedAndSerializeSharedType = serde_json::from_str(r#"{"version":3,"raw":7}"#).unwrap();
    assert_eq!(from_v3, UntaggedAndSerializeSharedType { raw: 7 });

    let json = serde_json::to_string(&UntaggedAndSerializeSharedType { raw: 7 }).unwrap();
    assert_eq!(json, r#"{"version":2,"raw":7}"#);
}

#[backwards_compat(
    versions(
        #[serialize]
        1 | 2 | 3: SharedRowWireA => Self,
        #[current]
        4: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MultiTagSerializePipeTarget {
    pub raw: i32,
}

impl From<SharedRowWireA> for MultiTagSerializePipeTarget {
    fn from(a: SharedRowWireA) -> Self {
        Self { raw: a.raw }
    }
}

impl From<&MultiTagSerializePipeTarget> for SharedRowWireA {
    fn from(t: &MultiTagSerializePipeTarget) -> Self {
        Self { raw: t.raw }
    }
}

#[backwards_compat(
    external,
    versions(
        #[serializable]
        1 | 2 | 3: SharedRowWireA => Self,
        #[current]
        4: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MultiTagExternalSerializableTarget {
    pub raw: i32,
}

impl From<SharedRowWireA> for MultiTagExternalSerializableTarget {
    fn from(a: SharedRowWireA) -> Self {
        Self { raw: a.raw }
    }
}

impl From<&MultiTagExternalSerializableTarget> for SharedRowWireA {
    fn from(t: &MultiTagExternalSerializableTarget) -> Self {
        Self { raw: t.raw }
    }
}

#[test]
fn test_multi_tag_pipe_serialize_and_serializable() {
    use backwards_compat::{BackwardsCompat, BackwardsCompatSerialize};

    assert_eq!(MultiTagSerializePipeTarget::CURRENT_VERSION, 4);
    assert_eq!(MultiTagSerializePipeTarget::SERIALIZE_VERSION, 1);
    assert_eq!(MultiTagSerializePipeTarget::SERIALIZABLE_VERSIONS, &[1, 2, 3, 4]);

    let val = MultiTagSerializePipeTarget { raw: 42 };
    // Default Serialize uses the first tag on the #[serialize] row (`1`).
    assert_eq!(serde_json::to_string(&val).unwrap(), r#"{"version":1,"raw":42}"#);
    // All tags on the #[serialize] row are runtime-serializable via `as_version`.
    assert_eq!(
        serde_json::to_string(&val.as_version(1)).unwrap(),
        r#"{"version":1,"raw":42}"#
    );
    assert_eq!(
        serde_json::to_string(&val.as_version(2)).unwrap(),
        r#"{"version":2,"raw":42}"#
    );
    assert_eq!(
        serde_json::to_string(&val.as_version(3)).unwrap(),
        r#"{"version":3,"raw":42}"#
    );
    assert_eq!(
        serde_json::to_string(&val.as_version(4)).unwrap(),
        r#"{"version":4,"raw":42}"#
    );

    // External tagging with #[serializable] on `1 | 2 | 3` serializes all three tags cleanly.
    assert_eq!(
        MultiTagExternalSerializableTarget::SERIALIZABLE_VERSIONS,
        &[1, 2, 3, 4]
    );
    let ext_val = MultiTagExternalSerializableTarget { raw: 9 };
    for ver in [1u64, 2, 3, 4] {
        let json = serde_json::to_string(&ext_val.as_version(ver)).unwrap();
        assert_eq!(json, format!(r#"{{"{ver}":{{"raw":9}}}}"#));
        let round_trip: MultiTagExternalSerializableTarget = serde_json::from_str(&json).unwrap();
        assert_eq!(round_trip, ext_val);
    }
}

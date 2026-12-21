use super::*;
use crate::dag::resolve_dag;
use crate::parse::BackwardsCompatArgs;

fn parse_test_input(args_tokens: proc_macro2::TokenStream) -> BackwardsCompatInput {
    let args: BackwardsCompatArgs = syn::parse2(args_tokens).unwrap();
    let target_ty: syn::Type = syn::parse_quote!(TargetModel);
    let vis: syn::Visibility = syn::parse_quote!(pub);
    args.into_input(target_ty, vis, syn::Generics::default()).unwrap()
}

fn generate_for_test(
    input: &BackwardsCompatInput,
    wire_mode: SelfWireMode<'_>,
    extra_items: Option<TokenStream>,
) -> syn::Result<TokenStream> {
    let dag_plan = resolve_dag(input)?;
    generate_backwards_compat(input, &dag_plan, wire_mode, extra_items, false)
}

#[test]
fn test_generate_backwards_compat_streaming_match_arms_no_helpers() {
    let input = parse_test_input(quote! {
        versions = [
            1: ModelV1 => 2,
            #[fallible]
            2: ModelV2 => 3,
            3: ModelV3,
        ]
    });

    let generated = generate_for_test(&input, SelfWireMode::Disallowed, None).unwrap();
    let rendered = generated.to_string();

    // No __VersionHelper, __UntaggedHelper, or VariantContentDeserializer
    assert!(!rendered.contains("__VersionHelper"));
    assert!(!rendered.contains("__UntaggedHelper"));
    assert!(!rendered.contains("VariantContentDeserializer"));

    // Uses streaming Visitor + generalized visit_internal_map
    assert!(rendered.contains("__deserializer . deserialize_any (__visitor)"));
    assert!(rendered.contains(
        "visit_internal_map :: < :: backwards_compat :: __private :: IntTagMode , Self , __A > (self , __map , \"version\" ,)"
    ));
    assert!(!rendered.contains("RemainingMapDeserializer :: new (__map)"));

    // Direct deserialize + non-generic tail-chained migration helpers
    assert!(rendered.contains("< ModelV1 as :: serde :: Deserialize < '__de >> :: deserialize (__d) ?"));
    assert!(rendered.contains("fn __bc_migrate_0 (__val : ModelV3) -> TargetModel"));
    assert!(rendered.contains(
        "fn __bc_migrate_1 (__val : ModelV2) -> :: core :: result :: Result < TargetModel , :: backwards_compat :: __private :: String >"
    ));
    assert!(rendered.contains(
        "fn __bc_migrate_2 (__val : ModelV1) -> :: core :: result :: Result < TargetModel , :: backwards_compat :: __private :: String >"
    ));
    assert!(rendered.contains(
        "let __val : TargetModel = __bc_migrate_2 (__val) . map_err (:: serde :: de :: Error :: custom) ? ;"
    ));
    assert!(rendered.contains(
        "let __val : TargetModel = __bc_migrate_1 (__val) . map_err (:: serde :: de :: Error :: custom) ? ;"
    ));
    assert!(rendered.contains("let __val : TargetModel = __bc_migrate_0 (__val) ;"));
    assert!(rendered.contains("< ModelV2 as :: serde :: Deserialize < '__de >> :: deserialize (__d) ?"));
    assert!(rendered.contains("< ModelV3 as :: serde :: Deserialize < '__de >> :: deserialize (__d) ?"));
    assert!(!rendered.contains("impl :: core :: convert :: From <"));
    assert!(!rendered.contains("impl :: core :: convert :: TryFrom <"));

    syn::parse2::<syn::File>(generated).unwrap();
}

#[test]
fn test_serialize_helper_derives_and_no_version_helper() {
    let input = parse_test_input(quote! {
        versions = [
            1: ModelV1 => 2,
            2: ModelV2 => 3,
            3: ModelV3,
        ]
    });

    let generated = generate_for_test(&input, SelfWireMode::Disallowed, None).unwrap();
    let rendered = generated.to_string();

    assert!(!rendered.contains("# [derive (:: serde :: Deserialize)]"));
    assert!(!rendered.contains("# [derive (:: serde :: Serialize)]"));
    assert!(rendered.contains("serialize_internally_tagged"));
    assert!(!rendered.contains(":: std ::"));
}

#[test]
fn test_generate_backwards_compat_target_is_wire_with_shadow() {
    let input = parse_test_input(quote! {
        versions = [
            1: ModelV1 => 2,
            2: ModelV2 => 3,
            3: Self,
        ]
    });

    let owned_shadow = format_ident!("TargetModelWire");
    let borrowed_shadow = format_ident!("TargetModelBorrowedWire");
    let shadow_info = ShadowWireInfo {
        owned_ident: &owned_shadow,
        borrowed_ident: &borrowed_shadow,
        borrowed_ty_in_helper: quote!(TargetModelBorrowedWire<'__a>),
        construct_borrowed: quote!(TargetModelBorrowedWire {}),
        is_unit_struct: false,
        direct_internal_tag: false,
    };
    let generated = generate_for_test(&input, SelfWireMode::Shadow(&shadow_info), None).unwrap();
    let rendered = generated.to_string();

    assert!(
        rendered.contains("< TargetModelWire as :: serde :: Deserialize < '__de >> :: deserialize (__d) ?")
    );
    assert!(rendered.contains("let __val : TargetModel = :: core :: convert :: Into :: into (__val) ;"));
    assert!(rendered.contains("serialize_internally_tagged"));
    assert!(rendered.contains("for < '__a > TargetModelBorrowedWire < '__a > : :: serde :: Serialize"));
    syn::parse2::<syn::File>(generated).unwrap();
}

#[test]
fn test_generate_backwards_compat_target_is_wire_direct_mode() {
    let input = parse_test_input(quote! {
        versions = [
            1: ModelV1 => 2,
            2: Self,
        ]
    });
    let dag_plan = resolve_dag(&input).unwrap();

    let ser = generate_serialize_core(&input, &dag_plan, SelfWireMode::Direct, &quote!(__value)).unwrap();
    let h = &ser.helper_def;
    let b = &ser.body;
    let ser_str = quote!(#h fn f() { #b }).to_string();
    assert!(ser_str.contains("serialize_internally_tagged"));
    assert!(ser_str.contains("__value"));

    let de = generate_deserialize_core(&input, &dag_plan, SelfWireMode::Direct, false).unwrap();
    let de_str = de.base_body.to_string();
    assert!(de_str.contains("< TargetModel as :: serde :: Deserialize < '__de >> :: deserialize (__d) ?"));
    assert!(!de_str.contains("Migrated"));
}

#[test]
fn test_generate_backwards_compat_target_is_wire_without_shadow_errors() {
    let input = parse_test_input(quote! {
        versions = [
            1: ModelV1 => 2,
            2: ModelV2 => 3,
            3: Self,
        ]
    });

    let result = generate_for_test(&input, SelfWireMode::Disallowed, None);
    assert!(result.is_err());
    assert_eq!(
        result.unwrap_err().to_string(),
        "using the domain struct as the active wire format is only supported when using the #[backwards_compat] attribute macro"
    );
}

#[test]
fn test_generate_backwards_compat_generics_and_where_clause() {
    let args: BackwardsCompatArgs = syn::parse2(quote! {
        versions = [
            1: GenericModelV1<T> => 2,
            2: GenericModelV2<T>,
        ]
    })
    .unwrap();
    let target_ty: syn::Type = syn::parse_quote!(GenericModel<T>);
    let vis: syn::Visibility = syn::parse_quote!(pub);
    let mut generics: syn::Generics = syn::parse_quote!(<T: Clone + 'static>);
    generics.where_clause = syn::parse_quote!(where T: std::fmt::Debug);
    let input = args.into_input(target_ty, vis, generics).unwrap();

    let generated = generate_for_test(&input, SelfWireMode::Disallowed, None).unwrap();
    let rendered = generated.to_string();

    assert!(!rendered.contains("__VersionHelper"));
    assert!(rendered.contains(
        "impl < T : Clone + 'static > :: serde :: Serialize for GenericModel < T > where T : std :: fmt :: Debug , for < '__a > GenericModelV2 < T > : :: serde :: Serialize"
    ));
    assert!(rendered.contains(
        "impl < T : Clone + 'static > :: serde :: Serialize for GenericModel < T > where T : std :: fmt :: Debug"
    ));
    assert!(rendered.contains(
        "impl < '__de , T : Clone + 'static > :: serde :: Deserialize < '__de > for GenericModel < T > where T : std :: fmt :: Debug , GenericModelV1 < T > : :: serde :: Deserialize < '__de > , GenericModelV2 < T > : :: serde :: Deserialize < '__de >"
    ));
    syn::parse2::<syn::File>(generated).unwrap();
}

#[test]
fn test_generate_backwards_compat_generic_cfg_gated_arm_trait() {
    let args: BackwardsCompatArgs = syn::parse2(quote! {
        versions = [
            #[cfg(feature = "v1")]
            1: GenericModelV1<T> => 2,
            2: GenericModelV2<T>,
        ]
    })
    .unwrap();
    let target_ty: syn::Type = syn::parse_quote!(GenericModel<T>);
    let vis: syn::Visibility = syn::parse_quote!(pub);
    let generics: syn::Generics = syn::parse_quote!(<T>);
    let input = args.into_input(target_ty, vis, generics).unwrap();

    let generated = generate_for_test(&input, SelfWireMode::Disallowed, None).unwrap();
    let rendered = generated.to_string();

    assert!(rendered.contains("trait __BcArm_0 < '__de >"));
    assert!(rendered.contains(
        "# [cfg (feature = \"v1\")] impl < '__de , T > __BcArm_0 < '__de > for GenericModel < T > where GenericModelV1 < T > : :: serde :: Deserialize < '__de >"
    ));
    assert!(rendered.contains(
        "# [cfg (not (feature = \"v1\"))] impl < '__de , T > __BcArm_0 < '__de > for GenericModel < T > { }"
    ));
    assert!(rendered.contains("GenericModel < T > : __BcArm_0 < '__de >"));
    syn::parse2::<syn::File>(generated).unwrap();
}

#[test]
fn test_generate_backwards_compat_adjacent_tagging() {
    let args: BackwardsCompatArgs = syn::parse2(quote! {
        tag = "type",
        content = "data",
        versions = [
            1: ModelV1 => 2,
            2: ModelV2,
        ]
    })
    .unwrap();
    let target_ty: syn::Type = syn::parse_quote!(TargetModel);
    let vis: syn::Visibility = syn::parse_quote!(pub);
    let input = args.into_input(target_ty, vis, syn::Generics::default()).unwrap();

    let generated = generate_for_test(&input, SelfWireMode::Disallowed, None).unwrap();
    let rendered = generated.to_string();

    assert!(
        rendered.contains("__deserializer . deserialize_struct (\"\" , & [\"type\" , \"data\"] , __visitor)")
    );
    assert!(rendered.contains(
        "visit_adjacent_map :: < :: backwards_compat :: __private :: IntTagMode , Self , __A > (self , __map , \"type\" , \"data\" ,)"
    ));
    assert!(rendered.contains("seek_adjacent_content (__map , \"data\") ?"));
    assert!(rendered.contains(":: serde :: de :: MapAccess :: next_value :: < ModelV1 > (__map) ?"));
    assert!(rendered.contains("fn visit_seq < __A >"));
    assert!(rendered.contains("serialize_adjacently_tagged"));
    assert!(!rendered.contains("struct __SerializeHelper"));
    assert!(!rendered.contains("struct __BcAdjSerHelper"));
    syn::parse2::<syn::File>(generated).unwrap();
}

#[test]
fn test_generate_backwards_compat_explicit_wire_autoref() {
    let args: BackwardsCompatArgs = syn::parse2(quote! {
        versions = [
            1: ModelV1 => 2,
            2: ModelV2,
        ]
    })
    .unwrap();
    let target_ty: syn::Type = syn::parse_quote!(TargetModel);
    let vis: syn::Visibility = syn::parse_quote!(pub);
    let input = args.into_input(target_ty, vis, syn::Generics::default()).unwrap();

    let generated = generate_for_test(&input, SelfWireMode::Disallowed, None).unwrap();
    let rendered = generated.to_string();

    assert!(rendered.contains("use :: backwards_compat :: __private :: { BorrowedWireConvert as _ , FallbackWireConvert as _ , WireConvert as __WireConvert , } ;"));
    assert!(rendered.contains(
        "let latest : ModelV2 = __WireConvert :: < _ , ModelV2 > :: new (self) . convert_wire () ;"
    ));
}

#[test]
fn test_generate_backwards_compat_cfg_on_match_arms() {
    let input = parse_test_input(quote! {
        versions = [
            #[cfg(feature = "v1")]
            1: ModelV1 => 2,
            #[cfg(feature = "v2")]
            #[fallible]
            2: ModelV2 => 3,
            3: ModelV3,
        ]
    });

    let generated = generate_for_test(&input, SelfWireMode::Disallowed, None).unwrap();
    let rendered = generated.to_string();

    assert!(!rendered.contains("__VersionHelper"));
    assert!(rendered.contains("# [cfg (all (feature = \"v1\" , feature = \"v2\"))] 1u64 =>"));
    assert!(rendered.contains("# [cfg (feature = \"v2\")] 2u64 =>"));
    assert!(rendered.contains("3u64 =>"));

    syn::parse2::<syn::File>(generated).unwrap();
}

#[test]
fn test_generate_backwards_compat_gated_untagged_explicit_type() {
    let input = parse_test_input(quote! {
        versions = [
            #[cfg(test)]
            _: ModelV0 => 1,
            1: ModelV1,
        ]
    });

    let generated = generate_for_test(&input, SelfWireMode::Disallowed, None).unwrap();
    let rendered = generated.to_string();

    assert!(!rendered.contains("__UntaggedHelper"));
    assert!(!rendered.contains("__VersionHelper"));
    assert!(
        rendered
            .contains("# [cfg (test)] impl < '__de > :: serde :: Deserialize < '__de > for TargetModel {")
    );
    assert!(
        rendered.contains(
            "# [cfg (not (test))] impl < '__de > :: serde :: Deserialize < '__de > for TargetModel {"
        )
    );
    assert!(rendered.contains("# [cfg (test)] const ACCEPTS_UNTAGGED : bool = true ;"));
    assert!(rendered.contains("# [cfg (not (test))] const ACCEPTS_UNTAGGED : bool = false ;"));
    // Single cfg-gated untagged arm uses ContentRefDeserializer (never moves __content)
    assert!(rendered.contains(
        "ContentRefDeserializer :: < :: backwards_compat :: __private :: ContentError , > :: new (& __content)"
    ));

    syn::parse2::<syn::File>(generated).unwrap();
}

#[test]
fn test_generate_backwards_compat_gated_untagged_self_with_shadow() {
    let input = parse_test_input(quote! {
        versions = [
            #[cfg(test)]
            _: Self,
            1: ModelV1 => 2,
            2: Self,
        ]
    });

    let owned_shadow = format_ident!("TargetModelWire");
    let borrowed_shadow = format_ident!("TargetModelBorrowedWire");
    let shadow_info = ShadowWireInfo {
        owned_ident: &owned_shadow,
        borrowed_ident: &borrowed_shadow,
        borrowed_ty_in_helper: quote!(TargetModelBorrowedWire<'__a>),
        construct_borrowed: quote!(TargetModelBorrowedWire {}),
        is_unit_struct: false,
        direct_internal_tag: false,
    };

    let generated = generate_for_test(&input, SelfWireMode::Shadow(&shadow_info), None).unwrap();
    let rendered = generated.to_string();

    assert!(rendered.contains(
        "< TargetModelWire as :: serde :: Deserialize < '__de >> :: deserialize (:: backwards_compat :: __private :: ContentRefDeserializer :: < :: backwards_compat :: __private :: ContentError , > :: new (& __content) ,)"
    ));
    assert!(
        rendered
            .contains("# [cfg (test)] impl < '__de > :: serde :: Deserialize < '__de > for TargetModel {")
    );
    assert!(
        rendered.contains(
            "# [cfg (not (test))] impl < '__de > :: serde :: Deserialize < '__de > for TargetModel {"
        )
    );

    syn::parse2::<syn::File>(generated).unwrap();
}

#[test]
fn test_generate_backwards_compat_single_unconditional_untagged_zero_buffer() {
    let input = parse_test_input(quote! {
        versions = [
            _: LegacyV0 => 1,
            1: ModelV1,
        ]
    });

    let generated = generate_for_test(&input, SelfWireMode::Disallowed, None).unwrap();
    let rendered = generated.to_string();

    assert!(
        rendered.contains(
            "__deserializer . deserialize_any (:: backwards_compat :: __private :: UntaggedSingleVisitor (__visitor) ,)"
        )
    );
    assert!(rendered.contains("UntaggedSingleDispatch < '__de > for __BcVisitor"));
    assert!(rendered.contains("fn dispatch_de"));
    assert!(!rendered.contains("UntaggedMultiDispatch"));
    assert!(!rendered.contains("fn dispatch_content"));
    assert!(rendered.contains("visit_internal_map_untagged"));
    assert!(rendered.contains("IntTagMode"));
    assert!(!rendered.contains(":: std ::"));
    syn::parse2::<syn::File>(generated).unwrap();

    let str_untagged = parse_test_input(quote! {
        versions = [
            _: LegacyV0 => "v1",
            "v1": ModelV1,
        ]
    });
    let str_rendered = generate_for_test(&str_untagged, SelfWireMode::Disallowed, None)
        .unwrap()
        .to_string();
    assert!(str_rendered.contains("visit_internal_map_untagged"));
    assert!(str_rendered.contains("StrTagMode"));
}

#[test]
fn test_generate_backwards_compat_version_modes() {
    // All-int -> u64
    let int_input = parse_test_input(quote! {
        versions = [
            1: ModelV1 => 2,
            2: ModelV2,
        ]
    });
    let int_gen = generate_for_test(&int_input, SelfWireMode::Disallowed, None).unwrap();
    let int_rendered = int_gen.to_string();
    assert!(int_rendered.contains("type Version = u64 ;"));
    assert!(int_rendered.contains("const CURRENT_VERSION : Self :: Version = 2u64 ;"));
    assert!(int_rendered.contains("const SERIALIZE_VERSION : Self :: Version = 2u64 ;"));
    assert!(
        int_rendered.contains("const SUPPORTED_VERSIONS : & 'static [Self :: Version] = & [1u64 , 2u64 ,] ;")
    );
    syn::parse2::<syn::File>(int_gen).unwrap();

    // All-str -> &'static str
    let str_input = parse_test_input(quote! {
        versions = [
            "v1": ModelV1 => "v2",
            "v2": ModelV2,
        ]
    });
    let str_gen = generate_for_test(&str_input, SelfWireMode::Disallowed, None).unwrap();
    let str_rendered = str_gen.to_string();
    assert!(str_rendered.contains("type Version = & 'static str ;"));
    assert!(str_rendered.contains("const CURRENT_VERSION : Self :: Version = \"v2\" ;"));
    assert!(str_rendered.contains("const SERIALIZE_VERSION : Self :: Version = \"v2\" ;"));
    assert!(str_rendered.contains("StrTagMode"));
    syn::parse2::<syn::File>(str_gen).unwrap();
}

#[test]
fn test_generate_backwards_compat_serialize_helper_variants() {
    // Internal unit struct uses serialize_unit_tagged without generating __SerializeHelper
    let unit_input = parse_test_input(quote! {
        versions = [
            1: Self,
        ]
    });
    let owned_shadow = format_ident!("TargetModelWire");
    let borrowed_shadow = format_ident!("TargetModelBorrowedWire");
    let unit_shadow = ShadowWireInfo {
        owned_ident: &owned_shadow,
        borrowed_ident: &borrowed_shadow,
        borrowed_ty_in_helper: quote!(TargetModelBorrowedWire),
        construct_borrowed: quote!(TargetModelBorrowedWire),
        is_unit_struct: true,
        direct_internal_tag: false,
    };
    let unit_gen = generate_for_test(&unit_input, SelfWireMode::Shadow(&unit_shadow), None).unwrap();
    let unit_rendered = unit_gen.to_string();
    assert!(unit_rendered.contains("serialize_unit_tagged"));
    assert!(!unit_rendered.contains("struct __SerializeHelper"));
    assert!(!unit_rendered.contains("__content :"));
    syn::parse2::<syn::File>(unit_gen).unwrap();

    // Adjacent tagging uses serialize_adjacently_tagged without generating __SerializeHelper
    let adj_input = parse_test_input(quote! {
        tag = "ver",
        content = "data",
        versions = [
            1: ModelV1 => 2,
            2: ModelV2,
        ]
    });
    let adj_gen = generate_for_test(&adj_input, SelfWireMode::Disallowed, None).unwrap();
    let adj_rendered = adj_gen.to_string();
    assert!(adj_rendered.contains("serialize_adjacently_tagged"));
    assert!(adj_rendered.contains("\"data\""));
    assert!(!adj_rendered.contains("struct __SerializeHelper"));
    assert!(!adj_rendered.contains("struct __BcAdjSerHelper"));
    syn::parse2::<syn::File>(adj_gen).unwrap();

    // #[serialize] on older version
    let ser_old_input = parse_test_input(quote! {
        versions = [
            #[serialize]
            1: ModelV1 => 2,
            #[current]
            2: ModelV2,
        ]
    });
    let ser_old_gen = generate_for_test(&ser_old_input, SelfWireMode::Disallowed, None).unwrap();
    let ser_old_rendered = ser_old_gen.to_string();
    assert!(ser_old_rendered.contains("const CURRENT_VERSION : Self :: Version = 2u64 ;"));
    assert!(ser_old_rendered.contains("const SERIALIZE_VERSION : Self :: Version = 1u64 ;"));
    assert!(ser_old_rendered.contains("serialize_internally_tagged"));
    assert!(ser_old_rendered.contains("& 1u64"));
    syn::parse2::<syn::File>(ser_old_gen).unwrap();

    // #[serialize(with = to_v1)] on older version
    let ser_with_input = parse_test_input(quote! {
        versions = [
            #[serialize(with = to_v1)]
            1: ModelV1 => 2,
            #[current]
            2: ModelV2,
        ]
    });
    let ser_with_gen = generate_for_test(&ser_with_input, SelfWireMode::Disallowed, None).unwrap();
    let ser_with_rendered = ser_with_gen.to_string();
    assert!(ser_with_rendered.contains("let latest : ModelV1 = (to_v1) (self) ;"));
    syn::parse2::<syn::File>(ser_with_gen).unwrap();
}

#[test]
fn test_generate_backwards_compat_one_step_with_fn_in_match_arm() {
    let owned_shadow = format_ident!("TargetModelWire");
    let borrowed_shadow = format_ident!("TargetModelBorrowedWire");
    let shadow_info = ShadowWireInfo {
        owned_ident: &owned_shadow,
        borrowed_ident: &borrowed_shadow,
        borrowed_ty_in_helper: quote!(TargetModelBorrowedWire<'__a>),
        construct_borrowed: quote!(TargetModelBorrowedWire {}),
        is_unit_struct: false,
        direct_internal_tag: false,
    };

    // Infallible 1-step #[with(convert_v1)]
    let infallible_input = parse_test_input(quote! {
        versions = [
            #[with(convert_v1)]
            1: ModelV1 => 2,
            2: Self,
        ]
    });
    let gen1 = generate_for_test(&infallible_input, SelfWireMode::Shadow(&shadow_info), None).unwrap();
    let rendered1 = gen1.to_string();
    assert!(
        rendered1.contains("fn __bc_migrate_0 (__val : ModelV1) -> TargetModel { (convert_v1) (__val) }")
    );
    assert!(rendered1.contains("let __val : TargetModel = __bc_migrate_0 (__val) ;"));
    syn::parse2::<syn::File>(gen1).unwrap();

    // Fallible 1-step #[fallible] #[with(try_convert_v1)]
    let fallible_input = parse_test_input(quote! {
        versions = [
            #[fallible]
            #[with(try_convert_v1)]
            1: ModelV1 => 2,
            2: Self,
        ]
    });
    let gen2 = generate_for_test(&fallible_input, SelfWireMode::Shadow(&shadow_info), None).unwrap();
    let rendered2 = gen2.to_string();
    assert!(rendered2.contains(
        "fn __bc_migrate_0 (__val : ModelV1) -> :: core :: result :: Result < TargetModel , :: backwards_compat :: __private :: String >"
    ));
    assert!(rendered2.contains("(try_convert_v1) (__val) . map_err"));
    assert!(rendered2.contains(
        "let __val : TargetModel = __bc_migrate_0 (__val) . map_err (:: serde :: de :: Error :: custom) ? ;"
    ));
    syn::parse2::<syn::File>(gen2).unwrap();
}

#[test]
fn test_migration_helpers_tail_share_and_skip_unused_base_body() {
    let input = parse_test_input(quote! {
        versions = [
            _: ModelV1 => 1,
            1: ModelV1 => 3,
            2: ModelV2 => 3,
            3: ModelV3,
        ]
    });
    let dag_plan = resolve_dag(&input).unwrap();
    let de_core = generate_deserialize_core(&input, &dag_plan, SelfWireMode::Disallowed, true).unwrap();

    // Unconditional untagged skips building unused base_body.
    assert!(de_core.base_body.is_empty());
    assert!(de_core.untagged.is_some());

    // Tail-sharing: V1->V3->Target, V2->V3->Target, V3->Target, and untagged V1->V3->Target
    // emit exactly 3 helpers (__bc_migrate_0 for V3, __bc_migrate_1 for V1, __bc_migrate_2 for V2).
    let helpers_str = de_core.helper_defs.to_string();
    assert!(helpers_str.contains("fn __bc_migrate_0 (__val : ModelV3) -> TargetModel"));
    assert!(helpers_str.contains("fn __bc_migrate_1 (__val : ModelV1) -> TargetModel"));
    assert!(helpers_str.contains("fn __bc_migrate_2 (__val : ModelV2) -> TargetModel"));
    assert!(!helpers_str.contains("__bc_migrate_3"));
}

#[test]
fn test_generate_backwards_compat_multiple_untagged_entries() {
    // Mixed gated + unconditional -> all multi-untagged arms uniformly use ContentRefDeserializer
    let mixed_input = parse_test_input(quote! {
        versions = [
            #[cfg(test)]
            _: LegacyA => 1,
            _: LegacyB => 1,
            1: ModelV1,
        ]
    });
    let mixed_gen = generate_for_test(&mixed_input, SelfWireMode::Disallowed, None).unwrap();
    let mixed_rendered = mixed_gen.to_string();
    assert!(!mixed_rendered.contains("__UntaggedHelper"));
    assert!(mixed_rendered.contains(
        "# [cfg (test)] if let :: core :: result :: Result :: Ok (__val) = < LegacyA as :: serde :: Deserialize < '__de >> :: deserialize (:: backwards_compat :: __private :: ContentRefDeserializer :: < :: backwards_compat :: __private :: ContentError , > :: new (& __content) ,)"
    ));
    assert!(mixed_rendered.contains(
        "if let :: core :: result :: Result :: Ok (__val) = < LegacyB as :: serde :: Deserialize < '__de >> :: deserialize (:: backwards_compat :: __private :: ContentRefDeserializer :: < :: backwards_compat :: __private :: ContentError , > :: new (& __content) ,)"
    ));
    assert!(mixed_rendered.contains("const ACCEPTS_UNTAGGED : bool = true ;"));
    syn::parse2::<syn::File>(mixed_gen).unwrap();

    // Multiple gated with different predicates -> combined with any(p1, p2) and both use ContentRefDeserializer
    let gated_input = parse_test_input(quote! {
        versions = [
            #[cfg(feature = "a")]
            _: LegacyA => 1,
            #[cfg(feature = "b")]
            _: LegacyB => 1,
            1: ModelV1,
        ]
    });
    let gated_gen = generate_for_test(&gated_input, SelfWireMode::Disallowed, None).unwrap();
    let gated_rendered = gated_gen.to_string();
    assert!(gated_rendered.contains(
        "# [cfg (any (feature = \"a\" , feature = \"b\"))] impl < '__de > :: serde :: Deserialize < '__de > for TargetModel"
    ));
    assert!(gated_rendered.contains(
        "# [cfg (not (any (feature = \"a\" , feature = \"b\")))] impl < '__de > :: serde :: Deserialize < '__de > for TargetModel"
    ));
    assert!(gated_rendered.contains(
        "# [cfg (feature = \"b\")] if let :: core :: result :: Result :: Ok (__val) = < LegacyB as :: serde :: Deserialize < '__de >> :: deserialize (:: backwards_compat :: __private :: ContentRefDeserializer :: < :: backwards_compat :: __private :: ContentError , > :: new (& __content) ,)"
    ));
    syn::parse2::<syn::File>(gated_gen).unwrap();
}

#[test]
fn test_generate_backwards_compat_explicit_self_uses_shadow_without_duplicate() {
    let input = parse_test_input(quote! {
        versions = [
            1: ModelV1,
            2: Self,
        ]
    });

    let owned_shadow = format_ident!("TargetModelWire");
    let borrowed_shadow = format_ident!("TargetModelBorrowedWire");
    let shadow_info = ShadowWireInfo {
        owned_ident: &owned_shadow,
        borrowed_ident: &borrowed_shadow,
        borrowed_ty_in_helper: quote!(TargetModelBorrowedWire<'__a>),
        construct_borrowed: quote!(TargetModelBorrowedWire {}),
        is_unit_struct: false,
        direct_internal_tag: false,
    };

    let generated = generate_for_test(&input, SelfWireMode::Shadow(&shadow_info), None).unwrap();
    let rendered = generated.to_string();

    assert!(
        rendered.contains("< TargetModelWire as :: serde :: Deserialize < '__de >> :: deserialize (__d) ?")
    );
    assert!(!rendered.contains("< TargetModel as :: serde :: Deserialize"));
    syn::parse2::<syn::File>(generated).unwrap();
}

#[test]
fn test_generate_backwards_compat_dump_string_shadow_and_missing_shadow_guards() {
    // dump: true
    let dump_input = parse_test_input(quote! {
        dump,
        versions = [
            1: ModelV1,
            2: ModelV2,
        ]
    });
    let dump_gen = generate_for_test(&dump_input, SelfWireMode::Disallowed, None).unwrap();
    syn::parse2::<syn::File>(dump_gen).unwrap();

    // String current_version with shadow wire
    let str_shadow_input = parse_test_input(quote! {
        versions = [
            "1.0": ModelV1,
            "2.0": Self,
        ]
    });
    let owned_shadow = format_ident!("TargetModelWire");
    let borrowed_shadow = format_ident!("TargetModelBorrowedWire");
    let shadow_info = ShadowWireInfo {
        owned_ident: &owned_shadow,
        borrowed_ident: &borrowed_shadow,
        borrowed_ty_in_helper: quote!(TargetModelBorrowedWire<'__a>),
        construct_borrowed: quote!(TargetModelBorrowedWire {}),
        is_unit_struct: false,
        direct_internal_tag: false,
    };
    let str_gen = generate_for_test(&str_shadow_input, SelfWireMode::Shadow(&shadow_info), None).unwrap();
    let str_rendered = str_gen.to_string();
    assert!(str_rendered.contains("const CURRENT_VERSION : Self :: Version = \"2.0\" ;"));
    assert!(
        str_rendered
            .contains("< TargetModelWire as :: serde :: Deserialize < '__de >> :: deserialize (__d) ?")
    );
    syn::parse2::<syn::File>(str_gen).unwrap();

    // Untagged Self without shadow_info -> error
    let untagged_self_input = parse_test_input(quote! {
        versions = [
            _: Self,
            1: ModelV1,
        ]
    });
    let err_untagged = generate_for_test(&untagged_self_input, SelfWireMode::Disallowed, None).unwrap_err();
    assert!(
        err_untagged
            .to_string()
            .contains("using the domain struct as the unversioned wire format")
    );

    // serialize_with_fn + serialize_target_is_wire without shadow_info -> error
    let ser_with_self_input = parse_test_input(quote! {
        versions = [
            #[serialize(with = my_ser)] 1: Self,
            #[current] 2: ModelV2,
        ]
    });
    let err_ser_with = generate_for_test(&ser_with_self_input, SelfWireMode::Disallowed, None).unwrap_err();
    assert!(
        err_ser_with
            .to_string()
            .contains("using the domain struct as the active wire format")
    );

    // Direct serialize_with_fn + serialize_target_is_wire guard (when version arm is non-Self)
    let mut ser_with_guard_input = parse_test_input(quote! {
        versions = [
            1: ModelV1,
            2: ModelV2,
        ]
    });
    ser_with_guard_input.serialize_version = crate::parse::VersionTag::Int(99);
    ser_with_guard_input.serialize_mode = crate::parse::SerializeConvertMode::With(syn::parse_quote!(my_ser));
    let err_ser_with_guard =
        generate_for_test(&ser_with_guard_input, SelfWireMode::Disallowed, None).unwrap_err();
    assert!(
        err_ser_with_guard
            .to_string()
            .contains("using the domain struct as the active wire format")
    );

    // Direct serialize_target_is_wire (without serialize_with_fn) guard
    let mut ser_bare_guard_input = parse_test_input(quote! {
        versions = [
            1: ModelV1,
            2: ModelV2,
        ]
    });
    ser_bare_guard_input.serialize_version = crate::parse::VersionTag::Int(99);
    let err_ser_bare_guard =
        generate_for_test(&ser_bare_guard_input, SelfWireMode::Disallowed, None).unwrap_err();
    assert!(
        err_ser_bare_guard
            .to_string()
            .contains("using the domain struct as the active wire format")
    );
}

#[test]
fn test_generate_backwards_compat_tagging_consts_and_version_matching() {
    // Int internal mode
    let int_input = parse_test_input(quote! {
        tag = "v",
        versions = [1: V1, 2: V2]
    });
    let int_gen = generate_for_test(&int_input, SelfWireMode::Disallowed, None).unwrap();
    let int_str = int_gen.to_string();
    assert!(int_str.contains(
        "const TAGGING : :: backwards_compat :: Tagging = :: backwards_compat :: Tagging :: Internal { tag : \"v\" , } ;"
    ));
    assert!(int_str.contains(
        "visit_internal_map :: < :: backwards_compat :: __private :: IntTagMode , Self , __A > (self , __map , \"v\" ,)"
    ));
    assert!(int_str.contains("match __tag { 2u64 =>"));

    // Str mode with adjacent content
    let str_input = parse_test_input(quote! {
        tag = "ver",
        content = "payload",
        versions = ["a": V1, "b": V2]
    });
    let str_gen = generate_for_test(&str_input, SelfWireMode::Disallowed, None).unwrap();
    let str_str = str_gen.to_string();
    assert!(str_str.contains(
        "const TAGGING : :: backwards_compat :: Tagging = :: backwards_compat :: Tagging :: Adjacent { tag : \"ver\" , content : \"payload\" , } ;"
    ));
    assert!(str_str.contains(
        "visit_adjacent_map :: < :: backwards_compat :: __private :: StrTagMode , Self , __A > (self , __map , \"ver\" , \"payload\" ,)"
    ));
    assert!(
        str_str.contains(
            "__seq . next_element :: < :: backwards_compat :: __private :: StrTag < '__de > > () ?"
        )
    );
    assert!(str_str.contains("match __tag { \"b\" =>"));

    // External mode
    let ext_input = parse_test_input(quote! {
        external,
        versions = [
            #[serializable] 1 | 10: V1 => 3,
            #[cfg(feature = "v2")] #[serializable] 2: V2 => 3,
            #[current] 3: V3,
        ]
    });
    let ext_gen = generate_for_test(&ext_input, SelfWireMode::Disallowed, None).unwrap();
    let ext_str = ext_gen.to_string();
    assert!(ext_str.contains(
        "const TAGGING : :: backwards_compat :: Tagging = :: backwards_compat :: Tagging :: External ;"
    ));
    assert!(ext_str.contains("serialize_newtype_variant"));
    assert!(ext_str.contains("deserialize_enum"));
    assert!(ext_str.contains("ExtField for __BcExtField"));
    assert!(ext_str.contains("ExtFieldDeserialize"));
    assert!(!ext_str.contains("deserialize_any"));
    assert!(ext_str.contains("const __VARIANTS : & 'static [& 'static str] = & [\"1\" , # [cfg (feature = \"v2\")] \"2\" , \"3\" ,] ;"));
    syn::parse2::<syn::File>(ext_gen).unwrap();
}

#[test]
fn test_generate_backwards_compat_serialize_and_serializable_arms() {
    let owned_shadow = format_ident!("TargetModelWire");
    let borrowed_shadow = format_ident!("TargetModelBorrowedWire");
    let shadow_info = ShadowWireInfo {
        owned_ident: &owned_shadow,
        borrowed_ident: &borrowed_shadow,
        borrowed_ty_in_helper: quote!(TargetModelBorrowedWire<'__a>),
        construct_borrowed: quote!(TargetModelBorrowedWire {}),
        is_unit_struct: false,
        direct_internal_tag: false,
    };

    let input = parse_test_input(quote! {
        versions = [
            #[serializable] 1: ModelV1 => 2,
            #[serializable(with = to_v2)] 2: ModelV2 => 3,
            #[serializable(try_with = try_to_v3)] 3: ModelV3 => 4,
            #[current] 4: Self,
        ]
    });
    let generated = generate_for_test(&input, SelfWireMode::Shadow(&shadow_info), None).unwrap();
    let rendered = generated.to_string();

    assert!(rendered.contains("impl :: backwards_compat :: BackwardsCompatSerialize for TargetModel"));
    assert!(rendered.contains(
        "const SERIALIZABLE_VERSIONS : & 'static [Self :: Version] = & [1u64 , 2u64 , 3u64 , 4u64 ,] ;"
    ));
    assert!(rendered.contains(
        "let __wire_val : ModelV1 = __WireConvert :: < _ , ModelV1 > :: new (self) . convert_wire () ;"
    ));
    assert!(rendered.contains("let __wire_val : ModelV2 = (to_v2) (self) ;"));
    assert!(rendered.contains(
        "let __wire_val : ModelV3 = (try_to_v3) (self) . map_err (:: serde :: ser :: Error :: custom) ? ;"
    ));
    assert!(rendered.contains("< Self as :: serde :: Serialize > :: serialize (self , __serializer)"));
    assert!(rendered.contains("unsupported_serialize_version_error (__version)"));
    syn::parse2::<syn::File>(generated).unwrap();
}

#[test]
fn test_generate_backwards_compat_serialize_generic_cfg_arm_trait() {
    let args: BackwardsCompatArgs = syn::parse2(quote! {
        versions = [
            #[cfg(feature = "v1")]
            #[serializable]
            1: GenericV1<T> => 2,
            #[current]
            2: GenericV2<T>,
        ]
    })
    .unwrap();
    let target_ty: syn::Type = syn::parse_quote!(GenericModel<T>);
    let vis: syn::Visibility = syn::parse_quote!(pub);
    let generics: syn::Generics = syn::parse_quote!(<T>);
    let input = args.into_input(target_ty, vis, generics).unwrap();

    let generated = generate_for_test(&input, SelfWireMode::Disallowed, None).unwrap();
    let rendered = generated.to_string();

    assert!(rendered.contains("trait __BcSerArm_0"));
    assert!(rendered.contains("# [cfg (feature = \"v1\")] impl < T > __BcSerArm_0 for GenericModel < T >"));
    assert!(
        rendered
            .contains("# [cfg (not (feature = \"v1\"))] impl < T > __BcSerArm_0 for GenericModel < T > { }")
    );
    assert!(rendered.contains("GenericModel < T > : __BcSerArm_0"));
    syn::parse2::<syn::File>(generated).unwrap();
}

#[cfg(feature = "schemars")]
#[test]
fn test_generate_backwards_compat_schemars_internal_and_adjacent() {
    let internal = parse_test_input(quote! {
        versions = [
            _: LegacyV0 => 1,
            1: ModelV1 => 2,
            #[current] 2: Self,
        ]
    });
    let owned_shadow = format_ident!("TargetModelWire");
    let borrowed_shadow = format_ident!("TargetModelBorrowedWire");
    let shadow_info = ShadowWireInfo {
        owned_ident: &owned_shadow,
        borrowed_ident: &borrowed_shadow,
        borrowed_ty_in_helper: quote!(TargetModelBorrowedWire<'__a>),
        construct_borrowed: quote!(TargetModelBorrowedWire {}),
        is_unit_struct: false,
        direct_internal_tag: false,
    };
    let dag_plan = resolve_dag(&internal).unwrap();
    let generated = generate_backwards_compat(
        &internal,
        &dag_plan,
        SelfWireMode::Shadow(&shadow_info),
        None,
        true,
    )
    .unwrap();
    let rendered = generated.to_string();

    assert!(
        rendered.contains("impl :: backwards_compat :: __private :: schemars :: JsonSchema for TargetModel")
    );
    assert!(rendered.contains("schema_internally_tagged"));
    assert!(rendered.contains("TagSchemaValue :: Int (1u64)"));
    assert!(rendered.contains("TagSchemaValue :: Int (2u64)"));
    assert!(rendered.contains("schema_one_of"));
    syn::parse2::<syn::File>(generated).unwrap();

    let adj = parse_test_input(quote! {
        tag = "ver",
        content = "data",
        versions = [
            "v1": ModelV1,
            "v2": ModelV2,
        ]
    });
    let adj_plan = resolve_dag(&adj).unwrap();
    let adj_gen = generate_backwards_compat(&adj, &adj_plan, SelfWireMode::Disallowed, None, true).unwrap();
    let adj_rendered = adj_gen.to_string();
    assert!(adj_rendered.contains("schema_adjacently_tagged"));
    assert!(adj_rendered.contains("TagSchemaValue :: Str (\"v1\")"));
    syn::parse2::<syn::File>(adj_gen).unwrap();

    let ext = parse_test_input(quote! {
        external,
        versions = [
            1: ModelV1,
            2: ModelV2,
        ]
    });
    let ext_plan = resolve_dag(&ext).unwrap();
    let ext_gen = generate_backwards_compat(&ext, &ext_plan, SelfWireMode::Disallowed, None, true).unwrap();
    let ext_rendered = ext_gen.to_string();
    assert!(ext_rendered.contains("schema_externally_tagged"));
    assert!(ext_rendered.contains("\"1\""));
    assert!(ext_rendered.contains("\"2\""));
    syn::parse2::<syn::File>(ext_gen).unwrap();
}

#[test]
fn test_generate_backwards_compat_external_generic_cfg_arm_trait() {
    let args: BackwardsCompatArgs = syn::parse2(quote! {
        external,
        versions = [
            #[cfg(feature = "v1")]
            #[serializable]
            "v1": GenericV1<T> => "v2",
            #[current]
            "v2": GenericV2<T>,
        ]
    })
    .unwrap();
    let target_ty: syn::Type = syn::parse_quote!(GenericModel<T>);
    let vis: syn::Visibility = syn::parse_quote!(pub);
    let generics: syn::Generics = syn::parse_quote!(<T>);
    let input = args.into_input(target_ty, vis, generics).unwrap();

    let generated = generate_for_test(&input, SelfWireMode::Disallowed, None).unwrap();
    let rendered = generated.to_string();

    assert!(rendered.contains("fn __bc_de_variant"));
    assert!(rendered.contains("trait __BcSerArm_0"));
    assert!(!rendered.contains("deserialize_any"));
    syn::parse2::<syn::File>(generated).unwrap();
}

#[test]
fn test_generate_backwards_compat_serialize_false_all_taggings() {
    for tokens in [
        quote! {
            serialize = false,
            versions = [
                1: ModelV1 => 2,
                2: ModelV2,
            ]
        },
        quote! {
            serialize = false,
            tag = "ver",
            content = "data",
            versions = [
                1: ModelV1 => 2,
                2: ModelV2,
            ]
        },
        quote! {
            serialize = false,
            external,
            versions = [
                1: ModelV1 => 2,
                2: ModelV2,
            ]
        },
    ] {
        let input = parse_test_input(tokens);
        let generated = generate_for_test(&input, SelfWireMode::Disallowed, None).unwrap();
        let rendered = generated.to_string();

        assert!(!rendered.contains("impl :: serde :: Serialize"));
        assert!(!rendered.contains("BackwardsCompatSerialize"));
        assert!(rendered.contains("impl :: backwards_compat :: BackwardsCompat for TargetModel"));
        assert!(rendered.contains("impl < '__de > :: serde :: Deserialize < '__de > for TargetModel"));
        assert!(rendered.contains(
            "impl < '__de > :: backwards_compat :: BackwardsCompatDeserialize < '__de > for TargetModel"
        ));
        syn::parse2::<syn::File>(generated).unwrap();
    }
}

#[test]
fn test_generate_backwards_compat_deserialize_false_all_taggings() {
    for tokens in [
        quote! {
            deserialize = false,
            versions = [
                #[serializable] 1: ModelV1,
                2: ModelV2,
            ]
        },
        quote! {
            deserialize = false,
            tag = "ver",
            content = "data",
            versions = [
                #[serializable] 1: ModelV1,
                2: ModelV2,
            ]
        },
        quote! {
            deserialize = false,
            external,
            versions = [
                #[serializable] 1: ModelV1,
                2: ModelV2,
            ]
        },
    ] {
        let input = parse_test_input(tokens);
        let generated = generate_for_test(&input, SelfWireMode::Disallowed, None).unwrap();
        let rendered = generated.to_string();

        assert!(!rendered.contains("impl < '__de > :: serde :: Deserialize"));
        assert!(!rendered.contains("BackwardsCompatDeserialize"));
        assert!(!rendered.contains("__BcVisitor"));
        assert!(rendered.contains("const ACCEPTS_UNTAGGED : bool = false ;"));
        assert!(rendered.contains("impl :: backwards_compat :: BackwardsCompat for TargetModel"));
        assert!(rendered.contains("impl :: serde :: Serialize for TargetModel"));
        assert!(rendered.contains("impl :: backwards_compat :: BackwardsCompatSerialize for TargetModel"));
        syn::parse2::<syn::File>(generated).unwrap();
    }
}

#[cfg(feature = "schemars")]
#[test]
fn test_generate_backwards_compat_schemars_with_serialize_or_deserialize_false() {
    let owned_shadow = format_ident!("TargetModelWire");
    let borrowed_shadow = format_ident!("TargetModelBorrowedWire");
    let shadow_info = ShadowWireInfo {
        owned_ident: &owned_shadow,
        borrowed_ident: &borrowed_shadow,
        borrowed_ty_in_helper: quote!(TargetModelBorrowedWire<'__a>),
        construct_borrowed: quote!(TargetModelBorrowedWire {}),
        is_unit_struct: false,
        direct_internal_tag: false,
    };

    // serialize = false with JsonSchema
    let de_only = parse_test_input(quote! {
        serialize = false,
        versions = [
            1: ModelV1 => 2,
            2: Self,
        ]
    });
    let de_plan = resolve_dag(&de_only).unwrap();
    let de_gen =
        generate_backwards_compat(&de_only, &de_plan, SelfWireMode::Shadow(&shadow_info), None, true)
            .unwrap();
    let de_rendered = de_gen.to_string();
    assert!(
        de_rendered
            .contains("impl :: backwards_compat :: __private :: schemars :: JsonSchema for TargetModel")
    );
    assert!(!de_rendered.contains("impl :: serde :: Serialize"));
    assert!(de_rendered.contains("impl < '__de > :: serde :: Deserialize < '__de > for TargetModel"));
    syn::parse2::<syn::File>(de_gen).unwrap();

    // deserialize = false with JsonSchema
    let ser_only = parse_test_input(quote! {
        deserialize = false,
        versions = [
            #[serializable] 1: ModelV1,
            2: Self,
        ]
    });
    let ser_plan = resolve_dag(&ser_only).unwrap();
    let ser_gen = generate_backwards_compat(
        &ser_only,
        &ser_plan,
        SelfWireMode::Shadow(&shadow_info),
        None,
        true,
    )
    .unwrap();
    let ser_rendered = ser_gen.to_string();
    assert!(
        ser_rendered
            .contains("impl :: backwards_compat :: __private :: schemars :: JsonSchema for TargetModel")
    );
    assert!(ser_rendered.contains("impl :: serde :: Serialize for TargetModel"));
    assert!(!ser_rendered.contains("impl < '__de > :: serde :: Deserialize"));
    assert!(!ser_rendered.contains("__BcVisitor"));
    syn::parse2::<syn::File>(ser_gen).unwrap();
}

#[test]
fn test_generate_backwards_compat_deserialize_false_unconditional_before_cfg_not_gated() {
    let owned_shadow = format_ident!("TargetModelWire");
    let borrowed_shadow = format_ident!("TargetModelBorrowedWire");
    let shadow_info = ShadowWireInfo {
        owned_ident: &owned_shadow,
        borrowed_ident: &borrowed_shadow,
        borrowed_ty_in_helper: quote!(TargetModelBorrowedWire<'__a>),
        construct_borrowed: quote!(TargetModelBorrowedWire {}),
        is_unit_struct: false,
        direct_internal_tag: false,
    };

    // Internal tagging
    let internal = parse_test_input(quote! {
        deserialize = false,
        versions = [
            #[serializable] 1: ModelV1,
            #[cfg(feature = "v2")]
            #[serializable] 2: ModelV2,
            3: Self,
        ]
    });
    let internal_gen = generate_for_test(&internal, SelfWireMode::Shadow(&shadow_info), None).unwrap();
    let internal_rendered = internal_gen.to_string();
    assert!(
        internal_rendered.contains(
            "const SUPPORTED_VERSIONS : & 'static [Self :: Version] = & [1u64 , # [cfg (feature = \"v2\")] 2u64 , 3u64 ,] ;"
        ),
        "unexpected internal SUPPORTED_VERSIONS: {internal_rendered}"
    );
    assert!(!internal_rendered.contains("# [cfg (feature = \"v2\")] 1u64"));
    syn::parse2::<syn::File>(internal_gen).unwrap();

    // External tagging
    let external = parse_test_input(quote! {
        deserialize = false,
        external,
        versions = [
            #[serializable] 1: ModelV1,
            #[cfg(feature = "v2")]
            #[serializable] 2: ModelV2,
            3: Self,
        ]
    });
    let external_gen = generate_for_test(&external, SelfWireMode::Shadow(&shadow_info), None).unwrap();
    let external_rendered = external_gen.to_string();
    assert!(
        external_rendered.contains(
            "const SUPPORTED_VERSIONS : & 'static [Self :: Version] = & [1u64 , # [cfg (feature = \"v2\")] 2u64 , 3u64 ,] ;"
        ),
        "unexpected external SUPPORTED_VERSIONS: {external_rendered}"
    );
    assert!(!external_rendered.contains("# [cfg (feature = \"v2\")] 1u64"));
    assert!(external_rendered.contains("# [cfg (feature = \"v2\")] 2u64 =>"));
    syn::parse2::<syn::File>(external_gen).unwrap();
}

#[test]
fn test_generate_backwards_compat_serialize_modes_into_try_into_try_with() {
    // #[serialize(into)]
    let into_input = parse_test_input(quote! {
        versions = [
            #[serialize(into)] 1: ModelV1,
            #[current] 2: ModelV2,
        ]
    });
    let into_gen = generate_for_test(&into_input, SelfWireMode::Disallowed, None).unwrap();
    let into_rendered = into_gen.to_string();
    assert!(into_rendered.contains("WireConvert as __WireConvert"));
    assert!(into_rendered.contains(". convert_wire ()"));
    syn::parse2::<syn::File>(into_gen).unwrap();

    // #[serialize(try_into)] across internal, adjacent, and external tagging
    for tokens in [
        quote! {
            versions = [
                #[serialize(try_into)] 1: ModelV1,
                #[current] 2: ModelV2,
            ]
        },
        quote! {
            tag = "ver",
            content = "data",
            versions = [
                #[serialize(try_into)] 1: ModelV1,
                #[current] 2: ModelV2,
            ]
        },
        quote! {
            external,
            versions = [
                #[serialize(try_into)] 1: ModelV1,
                #[current] 2: ModelV2,
            ]
        },
    ] {
        let input = parse_test_input(tokens);
        let generated = generate_for_test(&input, SelfWireMode::Disallowed, None).unwrap();
        let rendered = generated.to_string();
        assert!(rendered.contains("TryWireConvert as __TryWireConvert"));
        assert!(rendered.contains(". try_convert_wire ()"));
        assert!(rendered.contains(". map_err (:: serde :: ser :: Error :: custom) ?"));
        syn::parse2::<syn::File>(generated).unwrap();
    }

    // #[serialize(try_with = ...)] across internal and adjacent tagging
    for tokens in [
        quote! {
            versions = [
                #[serialize(try_with = my_mod::try_to_v1)] 1: ModelV1,
                #[current] 2: ModelV2,
            ]
        },
        quote! {
            tag = "ver",
            content = "data",
            versions = [
                #[serialize(try_with = my_mod::try_to_v1)] 1: ModelV1,
                #[current] 2: ModelV2,
            ]
        },
    ] {
        let input = parse_test_input(tokens);
        let generated = generate_for_test(&input, SelfWireMode::Disallowed, None).unwrap();
        let rendered = generated.to_string();
        assert!(
            rendered
                .contains("(my_mod :: try_to_v1) (self) . map_err (:: serde :: ser :: Error :: custom) ?")
        );
        syn::parse2::<syn::File>(generated).unwrap();
    }
}

#[test]
fn test_generate_backwards_compat_serializable_into_and_try_into() {
    let input = parse_test_input(quote! {
        versions = [
            #[serializable(into)] 1: ModelV1,
            #[serializable(try_into)] 2: ModelV2,
            3: ModelV3,
        ]
    });
    let generated = generate_for_test(&input, SelfWireMode::Disallowed, None).unwrap();
    let rendered = generated.to_string();

    assert!(rendered.contains("impl :: backwards_compat :: BackwardsCompatSerialize for TargetModel"));
    assert!(rendered.contains("WireConvert as __WireConvert"));
    assert!(rendered.contains("TryWireConvert as __TryWireConvert"));
    assert!(rendered.contains(". try_convert_wire () . map_err (:: serde :: ser :: Error :: custom) ?"));
    syn::parse2::<syn::File>(generated).unwrap();
}

#[test]
fn test_emit_legacy_deprecation_warnings() {
    // Legacy #[fallible] and #[with(...)] emit #[deprecated] and forward #[allow(deprecated)]
    let mut legacy_input = parse_test_input(quote! {
        versions = [
            #[fallible] 1: ModelV1,
            #[with(up_v2)] 2: ModelV2,
            3: ModelV3,
        ]
    });
    legacy_input.allow_attrs = vec![syn::parse_quote!(#[allow(deprecated)])];
    let legacy_gen = generate_for_test(&legacy_input, SelfWireMode::Disallowed, None).unwrap();
    let legacy_rendered = legacy_gen.to_string();

    assert!(legacy_rendered.contains(
        "# [deprecated (note = \"deprecated: use `#[migrate(try_from)]` instead of `#[fallible]`\")]"
    ));
    assert!(legacy_rendered.contains("const fn __bc_deprecated_legacy_attr_0 ()"));
    assert!(legacy_rendered.contains(
        "# [deprecated (note = \"deprecated: use `#[migrate(with = fn_path)]` instead of `#[with(...)]`\")]"
    ));
    assert!(legacy_rendered.contains("const fn __bc_deprecated_legacy_attr_1 ()"));
    assert!(
        legacy_rendered.contains("# [allow (deprecated)] const _ : () = __bc_deprecated_legacy_attr_0 () ;")
    );
    assert!(
        legacy_rendered.contains("# [allow (deprecated)] const _ : () = __bc_deprecated_legacy_attr_1 () ;")
    );
    syn::parse2::<syn::File>(legacy_gen).unwrap();

    // Canonical #[migrate(...)] emits no deprecation warnings
    let canonical_input = parse_test_input(quote! {
        versions = [
            #[migrate(try_from)] 1: ModelV1,
            #[migrate(with = up_v2)] 2: ModelV2,
            3: ModelV3,
        ]
    });
    let canonical_gen = generate_for_test(&canonical_input, SelfWireMode::Disallowed, None).unwrap();
    let canonical_rendered = canonical_gen.to_string();
    assert!(!canonical_rendered.contains("__bc_deprecated_legacy_attr_"));
    assert!(!canonical_rendered.contains("deprecated"));
    syn::parse2::<syn::File>(canonical_gen).unwrap();
}

#[test]
fn test_merged_tagged_arms_internal_int_and_str() {
    // Int mode: pipe-combined + identical separate non-adjacent row
    let int_input = parse_test_input(quote! {
        versions = [
            1 | 10: ModelV1 => 3,
            2: ModelV2 => 3,
            20: ModelV1 => 3,
            3: ModelV3,
        ]
    });
    let int_dag = resolve_dag(&int_input).unwrap();

    // track_migrated = false
    let int_plain = generate_deserialize_core(&int_input, &int_dag, SelfWireMode::Disallowed, false).unwrap();
    let int_plain_str = int_plain.base_body.to_string();
    assert!(int_plain_str.contains("1u64 | 10u64 | 20u64 =>"));
    assert_eq!(
        int_plain_str
            .matches("< ModelV1 as :: serde :: Deserialize < '__de >> :: deserialize (__d) ?")
            .count(),
        1
    );
    assert!(int_plain_str.find("1u64 | 10u64 | 20u64 =>").unwrap() < int_plain_str.find("2u64 =>").unwrap());
    assert!(int_plain_str.contains(":: core :: result :: Result :: Ok (__val)"));
    assert!(!int_plain_str.contains("Migrated"));

    // track_migrated = true
    let int_mig = generate_deserialize_core(&int_input, &int_dag, SelfWireMode::Disallowed, true).unwrap();
    let int_mig_str = int_mig.base_body.to_string();
    assert!(int_mig_str.contains("1u64 | 10u64 | 20u64 =>"));
    assert_eq!(
        int_mig_str
            .matches("* __slot = :: core :: option :: Option :: Some (__tag) ;")
            .count(),
        1
    );
    assert_eq!(
        int_mig_str
            .matches("* __slot = :: core :: option :: Option :: Some (2u64) ;")
            .count(),
        1
    );
    assert_eq!(
        int_mig_str
            .matches("* __slot = :: core :: option :: Option :: Some (3u64) ;")
            .count(),
        1
    );
    // 1 in dispatch_tagged + 1 in validate_tag
    assert_eq!(int_mig_str.matches("match __tag").count(), 2);
    syn::parse2::<syn::File>(generate_for_test(&int_input, SelfWireMode::Disallowed, None).unwrap()).unwrap();

    // Str mode: pipe-combined + identical separate non-adjacent row
    let str_input = parse_test_input(quote! {
        versions = [
            "v1" | "1.0": ModelV1 => "v3",
            "v2": ModelV2 => "v3",
            "1.1": ModelV1 => "v3",
            "v3": ModelV3,
        ]
    });
    let str_dag = resolve_dag(&str_input).unwrap();

    // track_migrated = false
    let str_plain = generate_deserialize_core(&str_input, &str_dag, SelfWireMode::Disallowed, false).unwrap();
    let str_plain_str = str_plain.base_body.to_string();
    assert!(str_plain_str.contains("\"v1\" | \"1.0\" | \"1.1\" =>"));
    assert_eq!(
        str_plain_str
            .matches("< ModelV1 as :: serde :: Deserialize < '__de >> :: deserialize (__d) ?")
            .count(),
        1
    );
    assert!(
        str_plain_str.find("\"v1\" | \"1.0\" | \"1.1\" =>").unwrap()
            < str_plain_str.find("\"v2\" =>").unwrap()
    );
    assert!(!str_plain_str.contains("Migrated"));
    assert!(!str_plain_str.contains("__source_version"));

    // track_migrated = true
    let str_mig = generate_deserialize_core(&str_input, &str_dag, SelfWireMode::Disallowed, true).unwrap();
    let str_mig_str = str_mig.base_body.to_string();
    assert!(str_mig_str.contains(
        "let __source_version : & 'static str = match __tag { \"v1\" => \"v1\" , \"1.0\" => \"1.0\" , _ => \"1.1\" , } ;"
    ));
    assert_eq!(
        str_mig_str
            .matches("* __slot = :: core :: option :: Option :: Some (__source_version) ;")
            .count(),
        1
    );
    assert_eq!(
        str_mig_str
            .matches("* __slot = :: core :: option :: Option :: Some (\"v2\") ;")
            .count(),
        1
    );
    assert_eq!(
        str_mig_str
            .matches("* __slot = :: core :: option :: Option :: Some (\"v3\") ;")
            .count(),
        1
    );
    // 1 in dispatch_tagged + 1 in validate_tag + 1 inner match __tag for the merged arm; single-tag arms have no inner match
    assert_eq!(str_mig_str.matches("match __tag").count(), 3);
    syn::parse2::<syn::File>(generate_for_test(&str_input, SelfWireMode::Disallowed, None).unwrap()).unwrap();
}

#[test]
fn test_merged_tagged_arms_adjacent_map_and_seq_int_and_str() {
    // Int mode adjacent tagging
    let int_input = parse_test_input(quote! {
        tag = "ver",
        content = "data",
        versions = [
            1 | 10: ModelV1 => 3,
            2: ModelV2 => 3,
            20: ModelV1 => 3,
            3: ModelV3,
        ]
    });
    let int_dag = resolve_dag(&int_input).unwrap();

    let int_plain = generate_deserialize_core(&int_input, &int_dag, SelfWireMode::Disallowed, false).unwrap();
    let int_plain_str = int_plain.base_body.to_string();
    // Merged across dispatch_tagged, dispatch_adjacent_streaming, and visit_seq
    assert_eq!(int_plain_str.matches("1u64 | 10u64 | 20u64 =>").count(), 3);
    assert_eq!(
        int_plain_str
            .matches("< ModelV1 as :: serde :: Deserialize < '__de >> :: deserialize (__d) ?")
            .count(),
        1
    );
    assert_eq!(
        int_plain_str
            .matches(":: serde :: de :: MapAccess :: next_value :: < ModelV1 > (__map) ?")
            .count(),
        1
    );
    assert_eq!(
        int_plain_str
            .matches("__seq . next_element :: < ModelV1 > () ?")
            .count(),
        1
    );
    assert!(!int_plain_str.contains("Migrated"));

    let int_mig = generate_deserialize_core(&int_input, &int_dag, SelfWireMode::Disallowed, true).unwrap();
    let int_mig_str = int_mig.base_body.to_string();
    assert_eq!(int_mig_str.matches("1u64 | 10u64 | 20u64 =>").count(), 3);
    assert_eq!(
        int_mig_str
            .matches("* __slot = :: core :: option :: Option :: Some (__tag) ;")
            .count(),
        3
    );
    assert_eq!(
        int_mig_str
            .matches("* __slot = :: core :: option :: Option :: Some (2u64) ;")
            .count(),
        3
    );
    assert_eq!(
        int_mig_str
            .matches("* __slot = :: core :: option :: Option :: Some (3u64) ;")
            .count(),
        3
    );
    assert_eq!(int_mig_str.matches("match __tag").count(), 3);
    syn::parse2::<syn::File>(generate_for_test(&int_input, SelfWireMode::Disallowed, None).unwrap()).unwrap();

    // Str mode adjacent tagging
    let str_input = parse_test_input(quote! {
        tag = "ver",
        content = "data",
        versions = [
            "v1" | "1.0": ModelV1 => "v3",
            "v2": ModelV2 => "v3",
            "1.1": ModelV1 => "v3",
            "v3": ModelV3,
        ]
    });
    let str_dag = resolve_dag(&str_input).unwrap();

    let str_plain = generate_deserialize_core(&str_input, &str_dag, SelfWireMode::Disallowed, false).unwrap();
    let str_plain_str = str_plain.base_body.to_string();
    assert_eq!(str_plain_str.matches("\"v1\" | \"1.0\" | \"1.1\" =>").count(), 3);
    assert_eq!(
        str_plain_str
            .matches(":: serde :: de :: MapAccess :: next_value :: < ModelV1 > (__map) ?")
            .count(),
        1
    );
    assert_eq!(
        str_plain_str
            .matches("__seq . next_element :: < ModelV1 > () ?")
            .count(),
        1
    );
    assert!(!str_plain_str.contains("__source_version"));

    let str_mig = generate_deserialize_core(&str_input, &str_dag, SelfWireMode::Disallowed, true).unwrap();
    let str_mig_str = str_mig.base_body.to_string();
    assert_eq!(
        str_mig_str
            .matches(
                "let __source_version : & 'static str = match __tag { \"v1\" => \"v1\" , \"1.0\" => \"1.0\" , _ => \"1.1\" , } ;"
            )
            .count(),
        3
    );
    assert_eq!(
        str_mig_str
            .matches("* __slot = :: core :: option :: Option :: Some (\"v2\") ;")
            .count(),
        3
    );
    assert_eq!(
        str_mig_str
            .matches("* __slot = :: core :: option :: Option :: Some (\"v3\") ;")
            .count(),
        3
    );
    // 3 outer match __tag + 3 inner match __tag (1 per dispatch site); none for single-tag arms
    assert_eq!(str_mig_str.matches("match __tag").count(), 6);
    syn::parse2::<syn::File>(generate_for_test(&str_input, SelfWireMode::Disallowed, None).unwrap()).unwrap();
}

#[test]
fn test_merged_tagged_arms_external_int_and_str() {
    // Int mode external tagging
    let int_input = parse_test_input(quote! {
        external,
        versions = [
            1 | 10: ModelV1 => 3,
            2: ModelV2 => 3,
            20: ModelV1 => 3,
            3: ModelV3,
        ]
    });
    let int_dag = resolve_dag(&int_input).unwrap();

    let int_plain = generate_deserialize_core(&int_input, &int_dag, SelfWireMode::Disallowed, false).unwrap();
    let int_plain_str = int_plain.base_body.to_string();
    // Preserves __BcExtField variants, __VARIANTS (canonical only), idx_stmts, u64 & str arms
    assert!(
        int_plain_str.contains("enum __BcExtField { __Arm_0 , __Arm_1 , __Arm_2 , __Arm_3 , __Arm_4 , }")
    );
    assert!(
        int_plain_str.contains(
            "const __VARIANTS : & 'static [& 'static str] = & [\"1\" , \"2\" , \"20\" , \"3\" ,] ;"
        )
    );
    assert!(int_plain_str.contains("const __BC_EXT_DE_IDX_3 : u64 = __BC_EXT_DE_N_3 ;"));
    assert!(
        int_plain_str
            .contains("__BC_EXT_DE_IDX_2 => :: core :: option :: Option :: Some (__BcExtField :: __Arm_3)")
    );
    assert!(int_plain_str.contains("\"10\" => :: core :: result :: Result :: Ok (__BcExtField :: __Arm_1)"));
    // Merged visit_enum arm in declaration order of first appearance
    assert!(
        int_plain_str
            .contains("__BcExtField :: __Arm_0 | __BcExtField :: __Arm_1 | __BcExtField :: __Arm_3 =>")
    );
    assert!(
        int_plain_str
            .find("__BcExtField :: __Arm_0 | __BcExtField :: __Arm_1 | __BcExtField :: __Arm_3 =>")
            .unwrap()
            < int_plain_str.find("__BcExtField :: __Arm_2 =>").unwrap()
    );
    assert_eq!(
        int_plain_str
            .matches("newtype_variant :: < ModelV1 > (__variant) ?")
            .count(),
        1
    );
    assert!(!int_plain_str.contains("Migrated"));

    let int_mig = generate_deserialize_core(&int_input, &int_dag, SelfWireMode::Disallowed, true).unwrap();
    let int_mig_str = int_mig.base_body.to_string();
    assert!(int_mig_str.contains(
        "let __source_version = match __field { __BcExtField :: __Arm_0 => 1u64 , __BcExtField :: __Arm_1 => 10u64 , _ => 20u64 , } ;"
    ));
    assert_eq!(
        int_mig_str
            .matches("* __slot = :: core :: option :: Option :: Some (__source_version) ;")
            .count(),
        1
    );
    assert_eq!(
        int_mig_str
            .matches("* __slot = :: core :: option :: Option :: Some (2u64) ;")
            .count(),
        1
    );
    assert_eq!(
        int_mig_str
            .matches("* __slot = :: core :: option :: Option :: Some (3u64) ;")
            .count(),
        1
    );
    // 1 outer match __field + 1 inner match __field; single-tag arms have no inner match
    assert_eq!(int_mig_str.matches("match __field").count(), 2);
    syn::parse2::<syn::File>(generate_for_test(&int_input, SelfWireMode::Disallowed, None).unwrap()).unwrap();

    // Str mode external tagging
    let str_input = parse_test_input(quote! {
        external,
        versions = [
            "v1" | "1.0": ModelV1 => "v3",
            "v2": ModelV2 => "v3",
            "1.1": ModelV1 => "v3",
            "v3": ModelV3,
        ]
    });
    let str_dag = resolve_dag(&str_input).unwrap();

    let str_mig = generate_deserialize_core(&str_input, &str_dag, SelfWireMode::Disallowed, true).unwrap();
    let str_mig_str = str_mig.base_body.to_string();
    assert!(
        str_mig_str
            .contains("__BcExtField :: __Arm_0 | __BcExtField :: __Arm_1 | __BcExtField :: __Arm_3 =>")
    );
    assert!(str_mig_str.contains(
        "let __source_version = match __field { __BcExtField :: __Arm_0 => \"v1\" , __BcExtField :: __Arm_1 => \"1.0\" , _ => \"1.1\" , } ;"
    ));
    assert_eq!(
        str_mig_str
            .matches("* __slot = :: core :: option :: Option :: Some (\"v2\") ;")
            .count(),
        1
    );
    assert_eq!(
        str_mig_str
            .matches("* __slot = :: core :: option :: Option :: Some (\"v3\") ;")
            .count(),
        1
    );
    assert_eq!(str_mig_str.matches("match __field").count(), 2);
    syn::parse2::<syn::File>(generate_for_test(&str_input, SelfWireMode::Disallowed, None).unwrap()).unwrap();
}

#[test]
fn test_generic_cfg_arm_trait_deduplication_and_separation() {
    let make_generic_input = |args_tokens: proc_macro2::TokenStream| -> BackwardsCompatInput {
        let args: BackwardsCompatArgs = syn::parse2(args_tokens).unwrap();
        let target_ty: syn::Type = syn::parse_quote!(GenericModel<T>);
        let vis: syn::Visibility = syn::parse_quote!(pub);
        let generics: syn::Generics = syn::parse_quote!(<T>);
        args.into_input(target_ty, vis, generics).unwrap()
    };

    // Shared (cfg, de_ty, conv_stmts) across pipe-combined and separate rows -> single __BcArm_0
    let shared_internal = make_generic_input(quote! {
        versions = [
            #[cfg(feature = "v1")]
            1 | 10: GenericV1<T> => 3,
            #[cfg(feature = "v1")]
            20: GenericV1<T> => 3,
            3: GenericV3<T>,
        ]
    });
    let shared_plan = resolve_dag(&shared_internal).unwrap();
    let shared_de =
        generate_deserialize_core(&shared_internal, &shared_plan, SelfWireMode::Disallowed, false).unwrap();
    let shared_helpers = shared_de.helper_defs.to_string();
    let shared_wc = shared_de
        .base_where_clause
        .as_ref()
        .map(|wc| quote!(#wc).to_string())
        .unwrap_or_default();
    let shared_body = shared_de.base_body.to_string();
    assert_eq!(shared_helpers.matches("trait __BcArm_0 < '__de >").count(), 1);
    assert!(!shared_helpers.contains("__BcArm_1"));
    assert!(!shared_helpers.contains("__BcArm_2"));
    assert_eq!(
        shared_wc
            .matches("GenericModel < T > : __BcArm_0 < '__de >")
            .count(),
        1
    );
    assert!(shared_body.contains(
        "# [cfg (feature = \"v1\")] 1u64 | 10u64 | 20u64 => { let __val = < GenericModel < T > as __BcArm_0 < '__de >> :: __bc_de (__d) ? ;"
    ));
    syn::parse2::<syn::File>(generate_for_test(&shared_internal, SelfWireMode::Disallowed, None).unwrap())
        .unwrap();

    // Shared cfg-gated generic trait in adjacent tagging
    let shared_adj = make_generic_input(quote! {
        tag = "ver",
        content = "data",
        versions = [
            #[cfg(feature = "v1")]
            1 | 10: GenericV1<T> => 3,
            3: GenericV3<T>,
        ]
    });
    let shared_adj_plan = resolve_dag(&shared_adj).unwrap();
    let shared_adj_de =
        generate_deserialize_core(&shared_adj, &shared_adj_plan, SelfWireMode::Disallowed, false).unwrap();
    let adj_helpers = shared_adj_de.helper_defs.to_string();
    let adj_body = shared_adj_de.base_body.to_string();
    assert_eq!(adj_helpers.matches("trait __BcArm_0 < '__de >").count(), 1);
    assert!(!adj_helpers.contains("__BcArm_1"));
    assert!(adj_body.contains("__bc_de_adjacent"));
    assert!(adj_body.contains("__bc_de_seq"));
    assert_eq!(
        adj_body
            .matches("# [cfg (feature = \"v1\")] 1u64 | 10u64 =>")
            .count(),
        3
    );
    syn::parse2::<syn::File>(generate_for_test(&shared_adj, SelfWireMode::Disallowed, None).unwrap())
        .unwrap();

    // Shared cfg-gated generic trait in external tagging
    let shared_ext = make_generic_input(quote! {
        external,
        versions = [
            #[cfg(feature = "v1")]
            1 | 10: GenericV1<T> => 3,
            3: GenericV3<T>,
        ]
    });
    let shared_ext_plan = resolve_dag(&shared_ext).unwrap();
    let shared_ext_de =
        generate_deserialize_core(&shared_ext, &shared_ext_plan, SelfWireMode::Disallowed, false).unwrap();
    let ext_helpers = shared_ext_de.helper_defs.to_string();
    let ext_body = shared_ext_de.base_body.to_string();
    assert_eq!(ext_helpers.matches("trait __BcArm_0 < '__de >").count(), 1);
    assert!(!ext_helpers.contains("__BcArm_1"));
    assert!(ext_body.contains(
        "# [cfg (feature = \"v1\")] __BcExtField :: __Arm_0 | __BcExtField :: __Arm_1 => { let __val = < GenericModel < T > as __BcArm_0 < '__de >> :: __bc_de_variant (__variant) ? ;"
    ));
    syn::parse2::<syn::File>(generate_for_test(&shared_ext, SelfWireMode::Disallowed, None).unwrap())
        .unwrap();

    // Distinct cfg, distinct de_ty, and distinct conv_stmts -> separate traits and bounds
    let distinct_input = make_generic_input(quote! {
        versions = [
            #[cfg(feature = "a")]
            1: GenericV1<T> => 5,
            #[cfg(feature = "b")]
            2: GenericV1<T> => 5,
            #[cfg(feature = "a")]
            3: GenericV2<T> => 5,
            #[cfg(feature = "a")]
            #[migrate(with = custom_v1)]
            4: GenericV1<T> => 5,
            5: GenericV5<T>,
        ]
    });
    let distinct_plan = resolve_dag(&distinct_input).unwrap();
    let distinct_de =
        generate_deserialize_core(&distinct_input, &distinct_plan, SelfWireMode::Disallowed, false).unwrap();
    let distinct_helpers = distinct_de.helper_defs.to_string();
    let distinct_wc = distinct_de
        .base_where_clause
        .as_ref()
        .map(|wc| quote!(#wc).to_string())
        .unwrap_or_default();
    let distinct_body = distinct_de.base_body.to_string();
    for idx in 0..4 {
        let trait_decl = format!("trait __BcArm_{idx} < '__de >");
        let bound = format!("GenericModel < T > : __BcArm_{idx} < '__de >");
        assert_eq!(distinct_helpers.matches(&trait_decl).count(), 1);
        assert_eq!(distinct_wc.matches(&bound).count(), 1);
    }
    assert!(!distinct_helpers.contains("__BcArm_4"));
    assert!(distinct_body.contains("# [cfg (feature = \"a\")] 1u64 =>"));
    assert!(distinct_body.contains("# [cfg (feature = \"b\")] 2u64 =>"));
    assert!(distinct_body.contains("# [cfg (feature = \"a\")] 3u64 =>"));
    assert!(distinct_body.contains("# [cfg (feature = \"a\")] 4u64 =>"));
    syn::parse2::<syn::File>(generate_for_test(&distinct_input, SelfWireMode::Disallowed, None).unwrap())
        .unwrap();
}

#[test]
fn test_separate_row_duplicate_type_inheritance_emits_no_deprecation_warning() {
    // Separate-row duplicate-type inheritance with per-row attributes (`_`, `#[serialize]`,
    // `#[cfg(...)]`) emits NO deprecation item.
    let owned_shadow = format_ident!("TargetModelWire");
    let borrowed_shadow = format_ident!("TargetModelBorrowedWire");
    let shadow_info = ShadowWireInfo {
        owned_ident: &owned_shadow,
        borrowed_ident: &borrowed_shadow,
        borrowed_ty_in_helper: quote!(TargetModelBorrowedWire<'__a>),
        construct_borrowed: quote!(TargetModelBorrowedWire {}),
        is_unit_struct: false,
        direct_internal_tag: false,
    };
    let separate_rows_input = parse_test_input(quote! {
        versions(
            _: ModelV1,
            #[serialize]
            1: ModelV1 => Self,
            #[cfg(feature = "v2")]
            2: ModelV1 => Self,
            3: Self,
        )
    });
    let separate_rows_gen =
        generate_for_test(&separate_rows_input, SelfWireMode::Shadow(&shadow_info), None).unwrap();
    let separate_rows_rendered = separate_rows_gen.to_string();
    assert!(!separate_rows_rendered.contains("__bc_deprecated_legacy_attr_"));
    assert!(!separate_rows_rendered.contains("deprecated"));
    syn::parse2::<syn::File>(separate_rows_gen).unwrap();

    // Combining separate-row duplicate-type inheritance with legacy #[fallible] and #[with(...)]
    // emits deprecation items ONLY for #[fallible] and #[with(...)], not for separate rows.
    let mut combined_input = parse_test_input(quote! {
        versions = [
            1: ModelV1,
            #[fallible] 2: ModelV1,
            #[with(up_v2)] 3: ModelV2,
            4: ModelV3,
        ]
    });
    combined_input.allow_attrs = vec![syn::parse_quote!(#[allow(deprecated)])];
    let combined_gen = generate_for_test(&combined_input, SelfWireMode::Disallowed, None).unwrap();
    let combined_rendered = combined_gen.to_string();

    assert!(combined_rendered.contains(
        "# [deprecated (note = \"deprecated: use `#[migrate(try_from)]` instead of `#[fallible]`\")]"
    ));
    assert!(combined_rendered.contains(
        "# [deprecated (note = \"deprecated: use `#[migrate(with = fn_path)]` instead of `#[with(...)]`\")]"
    ));
    assert!(combined_rendered.contains(
        "# [deprecated (note = \"combine identical items in the same list (e.g. `1 | 2: Type`)\")]"
    ));
    assert_eq!(
        combined_rendered
            .matches("const fn __bc_deprecated_legacy_attr_0 ()")
            .count(),
        1
    );
    assert_eq!(
        combined_rendered
            .matches("const fn __bc_deprecated_legacy_attr_1 ()")
            .count(),
        1
    );
    assert_eq!(
        combined_rendered
            .matches("const fn __bc_deprecated_legacy_attr_2 ()")
            .count(),
        1
    );
    assert!(!combined_rendered.contains("__bc_deprecated_legacy_attr_3"));
    assert!(
        combined_rendered
            .contains("# [allow (deprecated)] const _ : () = __bc_deprecated_legacy_attr_2 () ;")
    );
    syn::parse2::<syn::File>(combined_gen).unwrap();
}

#[test]
fn test_codegen_reverse_dag_ordering_and_cold_outlining() {
    // Linear 4-version history: 1 & 2 cold, 3 warm, 4 current.
    // Match order must be: 4 -> 3 -> 2 -> 1.
    // Migration suffix v3 -> TargetModel is shared with warm v3 (NOT #[cold]),
    // while v2 -> v3 and v1 -> v2 are exclusive to cold versions (#[cold]).
    let input = parse_test_input(quote! {
        tag = "version",
        versions(
            #[cold] #[serializable] 1: V1,
            #[cold] 2: V2,
            #[serializable] 3: V3,
            #[current] 4: V4,
        )
    });
    let generated = generate_for_test(&input, SelfWireMode::Disallowed, None).unwrap();
    let rendered = generated.to_string();
    syn::parse2::<syn::File>(generated).unwrap();

    let match_start = rendered
        .find("fn dispatch_tagged")
        .expect("dispatch_tagged present");
    let dispatch_slice = &rendered[match_start..];
    let p4 = dispatch_slice
        .find("4u64 =>")
        .expect("4u64 arm in dispatch_tagged");
    let p3 = dispatch_slice
        .find("3u64 =>")
        .expect("3u64 arm in dispatch_tagged");
    let p_cold = dispatch_slice
        .find("self . __bc_de_cold")
        .expect("single cold fallback in dispatch_tagged");
    assert!(
        p4 < p3 && p3 < p_cold,
        "expected warm 4 -> 3 -> __bc_de_cold order"
    );

    // All cold arms live inside a single #[cold] #[inline(never)] fn __bc_de_cold on __BcVisitor
    let cold_de_start = rendered
        .find("# [cold] # [inline (never)] fn __bc_de_cold <")
        .expect("single __bc_de_cold present");
    let cold_de_slice = &rendered[cold_de_start..];
    let p2 = cold_de_slice.find("2u64 =>").expect("2u64 arm in __bc_de_cold");
    let p1 = cold_de_slice.find("1u64 =>").expect("1u64 arm in __bc_de_cold");
    assert!(
        p2 < p1,
        "expected cold reverse-DAG 2 -> 1 order inside __bc_de_cold"
    );
    assert!(
        !rendered.contains("__bc_de_cold_"),
        "should not emit per-arm cold helpers"
    );

    // Cold serializable arms live inside a single #[cold] #[inline(never)] fn __bc_ser_cold
    assert!(rendered.contains("trait __BcSerCold"));
    assert!(rendered.contains("# [cold] # [inline (never)] fn __bc_ser_cold <"));
    assert!(
        !rendered.contains("__bc_ser_cold_"),
        "should not emit per-arm cold ser helpers"
    );

    // Cold-only migration helpers are marked #[cold], shared warm suffix is NOT
    assert!(rendered.contains(
        "# [cold] # [allow (dead_code , reason = \"internal migration helper\")] fn __bc_migrate_"
    ));
    // At least one warm migration helper (v3 -> TargetModel) has no #[cold]
    assert!(rendered.contains("fn __bc_migrate_0"));
    assert!(!rendered.contains(
        "# [cold] # [allow (dead_code , reason = \"internal migration helper\")] fn __bc_migrate_0"
    ));
}

#[test]
fn test_codegen_external_cold_preserves_wire_indices_and_reorders_str() {
    let input = parse_test_input(quote! {
        external,
        cold,
        versions(
            1: V1,
            2: V2,
            #[current] 3: V3,
        )
    });
    let generated = generate_for_test(&input, SelfWireMode::Disallowed, None).unwrap();
    let rendered = generated.to_string();
    syn::parse2::<syn::File>(generated).unwrap();

    // Wire variant list MUST remain in declaration order ("1", "2", "3")
    assert!(
        rendered.contains("const __VARIANTS : & 'static [& 'static str] = & [\"1\" , \"2\" , \"3\" ,] ;")
    );
    // from_str checks "3" (current) first, then cold "2", then cold "1"
    let from_str_pos = rendered.find("fn from_str").expect("from_str present");
    let from_str_slice = &rendered[from_str_pos..];
    let s3 = from_str_slice.find("\"3\" =>").expect("\"3\" arm");
    let s2 = from_str_slice.find("\"2\" =>").expect("\"2\" arm");
    let s1 = from_str_slice.find("\"1\" =>").expect("\"1\" arm");
    assert!(s3 < s2 && s2 < s1, "expected external from_str order 3 -> 2 -> 1");
    assert!(rendered.contains("# [cold] # [inline (never)] fn __bc_de_ext_cold <"));
    assert!(
        !rendered.contains("__bc_de_ext_cold_"),
        "should not emit per-arm external cold helpers"
    );
}

#[test]
fn test_codegen_cold_on_current_marks_serialize_cold() {
    let input = parse_test_input(quote! {
        tag = "version",
        versions(
            1: V1,
            #[cold] #[current] 2: V2,
        )
    });
    let generated = generate_for_test(&input, SelfWireMode::Disallowed, None).unwrap();
    let rendered = generated.to_string();
    syn::parse2::<syn::File>(generated).unwrap();

    // Warm v1 is matched in dispatch_tagged, while cold #[current] v2 is delegated to __bc_de_cold
    let match_start = rendered
        .find("fn dispatch_tagged")
        .expect("dispatch_tagged present");
    let dispatch_slice = &rendered[match_start..];
    let p1 = dispatch_slice
        .find("1u64 =>")
        .expect("1u64 arm in dispatch_tagged");
    let p_cold = dispatch_slice
        .find("self . __bc_de_cold")
        .expect("__bc_de_cold fallback in dispatch_tagged");
    assert!(p1 < p_cold, "warm v1 should precede cold fallback");
    let cold_de_start = rendered
        .find("# [cold] # [inline (never)] fn __bc_de_cold <")
        .expect("__bc_de_cold present");
    assert!(rendered[cold_de_start..].contains("2u64 =>"));
    // Default Serialize::serialize gets #[cold]
    assert!(rendered.contains("# [cold] fn serialize < __S >"));
}

#[test]
fn test_codegen_hot_overrides_container_cold() {
    // Container-level `cold` marks v1 cold, while `#[hot]` keeps v2 warm for both de & ser,
    // and `#[migrate(with = up_v3, hot)]` keeps v3 warm for de only (its `#[serializable]`
    // arm stays cold).
    let input = parse_test_input(quote! {
        cold,
        tag = "version",
        versions(
            1: V1,
            #[hot] #[serializable] 2: V2,
            #[migrate(with = up_v3, hot)] #[serializable] 3: V3,
            #[current] 4: V4,
        )
    });
    let generated = generate_for_test(&input, SelfWireMode::Disallowed, None).unwrap();
    let rendered = generated.to_string();
    syn::parse2::<syn::File>(generated).unwrap();

    // Warm arms 4 -> 3 -> 2 precede __bc_de_cold in dispatch_tagged
    let match_start = rendered
        .find("fn dispatch_tagged")
        .expect("dispatch_tagged present");
    let dispatch_slice = &rendered[match_start..];
    let p4 = dispatch_slice.find("4u64 =>").expect("4u64 arm");
    let p3 = dispatch_slice.find("3u64 =>").expect("3u64 arm");
    let p2 = dispatch_slice.find("2u64 =>").expect("2u64 arm");
    let p_cold = dispatch_slice
        .find("self . __bc_de_cold")
        .expect("__bc_de_cold fallback");
    assert!(
        p4 < p3 && p3 < p2 && p2 < p_cold,
        "expected warm 4 -> 3 -> 2 -> __bc_de_cold order"
    );

    // Only v1 is inside __bc_de_cold
    let cold_de_marker = "# [cold] # [inline (never)] fn __bc_de_cold <";
    let cold_de_start = rendered.find(cold_de_marker).expect("__bc_de_cold present");
    let cold_de_body_start = cold_de_start + cold_de_marker.len();
    let cold_de_end = rendered[cold_de_body_start..]
        .find("fn ")
        .map_or(rendered.len(), |off| cold_de_body_start + off);
    let cold_de_slice = &rendered[cold_de_body_start..cold_de_end];
    assert!(cold_de_slice.contains("1u64 =>"));
    assert!(!cold_de_slice.contains("2u64 =>"));
    assert!(!cold_de_slice.contains("3u64 =>"));

    // For as_version serialization: v2 is warm, v3 stays inside __bc_ser_cold
    let cold_ser_marker = "# [cold] # [inline (never)] fn __bc_ser_cold <";
    let cold_ser_start = rendered.find(cold_ser_marker).expect("__bc_ser_cold present");
    let cold_ser_body_start = cold_ser_start + cold_ser_marker.len();
    let cold_ser_end = rendered[cold_ser_body_start..]
        .find("fn ")
        .map_or(rendered.len(), |off| cold_ser_body_start + off);
    let cold_ser_slice = &rendered[cold_ser_body_start..cold_ser_end];
    assert!(cold_ser_slice.contains("3u64 =>"));
    assert!(!cold_ser_slice.contains("2u64 =>"));
}

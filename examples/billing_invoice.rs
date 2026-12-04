//! Multi-region billing & invoice engine with a branching/merging DAG and field versioning.
//!
//! # Scenario
//! A billing platform evolved across regional acquisitions and regulatory changes:
//! ```text
//!   "2021-legacy" (Invoice2021) --[with = convert_legacy]--> "2023-unified" (InvoiceUnified)
//!   "2022-us" | "v2-us" (InvoiceUs) ----[try_from]---------> "2023-unified" (InvoiceUnified)
//!   "2022-eu" | "v2-eu" (InvoiceEu) --[try_with = ...]-----> "2024-v2" (Self)
//!   "2023-unified" (InvoiceUnified) ---[From]--------------> "2024-v2" (Self)
//!   "2024-v1" (Self) --------------[with = normalize]------> "2024-v2" (Self)
//! ```
//! In addition:
//! - `Invoice` embeds a `TaxProfile` field that versions *independently* via field-level
//!   `#[backwards_compat(...)]` (combined container + field-level versioning).
//! - `CustomerBillingPrefs` demonstrates *standalone* field-level versioning on a plain struct
//!   that does not carry a container-level version tag.
//!
//! # Features Demonstrated
//! - String version tags (`"2021-legacy"`, `"2024-v2"`, etc.) and inline `|` aliases
//! - Complex branching & merging DAG (`=> "2023-unified"`, `=> Self`)
//! - Fallible `#[migrate(try_from)]` and `#[migrate(try_with = ...)]` with `thiserror` errors
//! - Custom infallible `#[migrate(with = ...)]` and same-type `Self => Self` normalization
//! - Container-level `cold` outlining (every historical version outlined off the hot path)
//! - Combined container + field-level versioning AND standalone field-level versioning
//! - Multi-format round-trips: JSON, BSON, and `MessagePack` (`rmp_serde`)

use core::hint::black_box;

use backwards_compat::{Migrated, backwards_compat};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Domain error returned by fallible invoice migrations.
#[derive(Debug, Error)]
enum InvoiceMigrationError {
    #[error("invoice amount must be non-negative, got {0}")]
    NegativeAmount(i64),
    #[error("unsupported ISO-4217 currency code: {0}")]
    UnsupportedCurrency(String),
}

// ---------------------------------------------------------------------------
// Independently versioned sub-models (used for field-level versioning)
// ---------------------------------------------------------------------------

/// Legacy tax profile (v1): only stored a flat percentage.
#[derive(Debug, Clone, Deserialize)]
struct TaxProfileV1 {
    rate_percent: u8,
}

/// Current tax profile (v2): basis points (1% = 100 bps) + jurisdiction code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaxProfile {
    rate_bps: u16,
    jurisdiction: String,
    reverse_charge: bool,
}

impl From<TaxProfileV1> for TaxProfile {
    fn from(v1: TaxProfileV1) -> Self {
        Self {
            rate_bps: u16::from(v1.rate_percent) * 100,
            jurisdiction: "US-DEFAULT".to_owned(),
            reverse_charge: false,
        }
    }
}

/// Standalone struct without a container version tag, using field-level versioning on `tax`.
#[backwards_compat]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CustomerBillingPrefs {
    customer_id: String,
    auto_pay: bool,
    #[backwards_compat(tag = "v", versions(1: TaxProfileV1, #[current] 2: TaxProfile))]
    tax: TaxProfile,
}

// ---------------------------------------------------------------------------
// Historical Invoice schemas forming a branching/merging DAG
// ---------------------------------------------------------------------------

/// 2021 legacy invoice: USD-only whole-dollar amounts.
#[derive(Debug, Clone, Deserialize)]
struct Invoice2021 {
    id: String,
    dollars: u64,
}

/// 2022 US regional invoice: signed cents (validated non-negative via `TryFrom`).
#[derive(Debug, Clone, Deserialize)]
struct InvoiceUs {
    id: String,
    cents: i64,
    state_tax_percent: u8,
}

/// 2022 EU regional invoice: EUR cents + VAT ID (fast-tracked directly to `Invoice` via `try_with`).
#[derive(Debug, Clone, Deserialize)]
struct InvoiceEu {
    id: String,
    eur_cents: i64,
    vat_country: String,
    reverse_charge: bool,
}

/// 2023 unified multi-currency intermediate schema.
#[derive(Debug, Clone, Deserialize)]
struct InvoiceUnified {
    id: String,
    amount_minor: u64,
    currency: String,
    tax_bps: u16,
    jurisdiction: String,
}

/// Current (`"2024-v2"`) invoice model.
///
/// Container-level `cold` marks ancient pre-2023 schemas as cold-outlined while `#[hot]` and
/// `#[migrate(..., hot)]` keep the active `"2023-unified"` and `"2024-v1"` schemas warm on
/// the hot dispatch path.
#[backwards_compat(
    tag = "schema",
    cold,
    versions(
        #[migrate(with = convert_legacy_2021)]
        "2021-legacy": Invoice2021 => "2023-unified",

        #[migrate(try_from)]
        "2022-us" | "v2-us": InvoiceUs => "2023-unified",

        #[migrate(try_with = convert_eu_direct)]
        "2022-eu" | "v2-eu": InvoiceEu => Self,

        #[hot]
        "2023-unified": InvoiceUnified => Self,

        #[migrate(with = normalize_2024_v1, hot)]
        "2024-v1": Self => Self,

        #[current] "2024-v2": Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invoice {
    id: String,
    amount_minor: u64,
    currency: String,
    #[backwards_compat(tag = "v", versions(1: TaxProfileV1, #[current] 2: TaxProfile))]
    tax: TaxProfile,
    normalized: bool,
}

/// Custom infallible converter (`#[migrate(with = ...)]`) from 2021 whole dollars to 2023 unified.
fn convert_legacy_2021(old: Invoice2021) -> InvoiceUnified {
    InvoiceUnified {
        id: old.id,
        amount_minor: old.dollars.saturating_mul(100),
        currency: "USD".to_owned(),
        tax_bps: 0,
        jurisdiction: "US-LEGACY".to_owned(),
    }
}

/// Fallible `TryFrom` migration from 2022 US schema to 2023 unified schema.
impl TryFrom<InvoiceUs> for InvoiceUnified {
    type Error = InvoiceMigrationError;

    fn try_from(us: InvoiceUs) -> Result<Self, Self::Error> {
        let amount_minor =
            u64::try_from(us.cents).map_err(|_| InvoiceMigrationError::NegativeAmount(us.cents))?;
        Ok(Self {
            id: us.id,
            amount_minor,
            currency: "USD".to_owned(),
            tax_bps: u16::from(us.state_tax_percent) * 100,
            jurisdiction: "US".to_owned(),
        })
    }
}

/// Custom fallible converter (`#[migrate(try_with = ...)]`) directly from 2022 EU to current `Invoice`.
fn convert_eu_direct(eu: InvoiceEu) -> Result<Invoice, InvoiceMigrationError> {
    let amount_minor =
        u64::try_from(eu.eur_cents).map_err(|_| InvoiceMigrationError::NegativeAmount(eu.eur_cents))?;
    if eu.vat_country.len() != 2 {
        return Err(InvoiceMigrationError::UnsupportedCurrency(eu.vat_country));
    }
    Ok(Invoice {
        id: eu.id,
        amount_minor,
        currency: "EUR".to_owned(),
        tax: TaxProfile {
            rate_bps: if eu.reverse_charge { 0 } else { 2000 },
            jurisdiction: format!("EU-{}", eu.vat_country),
            reverse_charge: eu.reverse_charge,
        },
        normalized: true,
    })
}

impl From<InvoiceUnified> for Invoice {
    fn from(u: InvoiceUnified) -> Self {
        Self {
            id: u.id,
            amount_minor: u.amount_minor,
            currency: u.currency,
            tax: TaxProfile {
                rate_bps: u.tax_bps,
                jurisdiction: u.jurisdiction,
                reverse_charge: false,
            },
            normalized: true,
        }
    }
}

/// Same-type normalization (`"2024-v1": Self => Self`) uppercasing currency codes.
fn normalize_2024_v1(mut inv: Invoice) -> Invoice {
    inv.currency = inv.currency.to_ascii_uppercase();
    inv.normalized = true;
    inv
}

/// Construct a representative current (`"2024-v2"`) `Invoice` instance.
#[must_use]
pub fn sample_invoice() -> Invoice {
    Invoice {
        id: "INV-2024-00812".to_owned(),
        amount_minor: 14_995,
        currency: "USD".to_owned(),
        tax: TaxProfile {
            rate_bps: 825,
            jurisdiction: "US-NY".to_owned(),
            reverse_charge: false,
        },
        normalized: true,
    }
}

fn main() {
    // 1. Standalone field-level versioning (v1 TaxProfile inside unversioned CustomerBillingPrefs).
    let prefs_v1 = r#"{"customer_id":"cust-42","auto_pay":true,"tax":{"v":1,"data":{"rate_percent":8}}}"#;
    let prefs: CustomerBillingPrefs =
        serde_json::from_str(black_box(prefs_v1)).expect("decode standalone field-versioned prefs");
    assert_eq!(
        prefs.tax.rate_bps, 800,
        "v1 tax percentage (8%) must upgrade to 800 basis points"
    );

    // 2. Trace every branch of the Invoice DAG.
    let legacy_2021 = r#"{"schema":"2021-legacy","id":"INV-1","dollars":49}"#;
    let inv_2021: Migrated<Invoice> =
        serde_json::from_str(black_box(legacy_2021)).expect("decode 2021-legacy invoice");
    assert_eq!(inv_2021.amount_minor, 4900, "2021 dollars must convert to cents");
    assert_eq!(
        inv_2021.source_version(),
        Some("2021-legacy"),
        "source version must record string tag"
    );

    // US alias `"v2-us"` with valid positive cents.
    let us_alias = r#"{"schema":"v2-us","id":"INV-2","cents":1299,"state_tax_percent":7}"#;
    let inv_us: Invoice = serde_json::from_str(black_box(us_alias)).expect("decode v2-us invoice");
    assert_eq!(inv_us.tax.rate_bps, 700, "US 7% tax must become 700 bps");

    // US negative cents must fail via `TryFrom`.
    let bad_us = r#"{"schema":"2022-us","id":"INV-BAD","cents":-50,"state_tax_percent":7}"#;
    assert!(
        serde_json::from_str::<Invoice>(black_box(bad_us)).is_err(),
        "negative cents must be rejected by TryFrom"
    );

    // EU direct fast-track hop to `Self` via `try_with`.
    let eu_direct =
        r#"{"schema":"v2-eu","id":"INV-3","eur_cents":2500,"vat_country":"DE","reverse_charge":true}"#;
    let inv_eu: Invoice = serde_json::from_str(black_box(eu_direct)).expect("decode v2-eu invoice");
    assert_eq!(
        inv_eu.tax.jurisdiction, "EU-DE",
        "EU fast-track must set EU-DE jurisdiction"
    );

    // Same-type normalization (`"2024-v1": Self => Self`) combined with a v1 nested `tax` field!
    let v2024_v1 = r#"{"schema":"2024-v1","id":"INV-4","amount_minor":999,"currency":"gbp","tax":{"v":1,"data":{"rate_percent":20}},"normalized":false}"#;
    let inv_norm: Invoice = serde_json::from_str(black_box(v2024_v1)).expect("decode 2024-v1 invoice");
    assert_eq!(
        inv_norm.currency, "GBP",
        "same-type normalization must uppercase currency"
    );
    assert_eq!(
        inv_norm.tax.rate_bps, 2000,
        "combined container+field versioning must upgrade nested tax field"
    );
    assert!(inv_norm.normalized, "normalized flag must be set to true");

    // 3. Round-trip current `"2024-v2"` across JSON, MessagePack, and BSON.
    let sample = sample_invoice();
    let json_bytes = serde_json::to_string(black_box(&sample)).expect("serialize JSON");
    let from_json: Invoice = serde_json::from_str(black_box(&json_bytes)).expect("decode JSON");
    assert_eq!(from_json, sample, "JSON round-trip must match");

    let msgpack_bytes = rmp_serde::to_vec_named(black_box(&sample)).expect("serialize MessagePack");
    let from_msgpack: Invoice = rmp_serde::from_slice(black_box(&msgpack_bytes)).expect("decode MessagePack");
    assert_eq!(from_msgpack, sample, "MessagePack round-trip must match");

    let bson_doc = bson::serialize_to_document(black_box(&sample)).expect("serialize BSON");
    let decoded_bson: Invoice = bson::deserialize_from_document(black_box(bson_doc)).expect("decode BSON");
    assert_eq!(decoded_bson, sample, "BSON round-trip must match");
}

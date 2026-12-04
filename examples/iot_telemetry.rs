//! Embedded `IoT` telemetry protocol using external tagging and compact binary wire formats.
//!
//! # Scenario
//! Battery-powered environmental sensors transmit compact `TelemetryFrame` packets over
//! bandwidth-constrained LoRaWAN/MQTT links using non-self-describing binary formats
//! (`postcard` and `bitcode`).
//!
//! Because non-self-describing formats do not carry field names on the wire, internal tagging
//! (which requires scanning map keys for a version tag) cannot be used. **External tagging**
//! (`external`) encodes the version discriminant as a compact enum variant index directly at
//! the start of the frame — zero scanning, zero buffering, and minimal wire bytes!
//!
//! ```text
//!   1 (FirmwareV1: raw scalar) -------[From]--------> 3 (FirmwareV3: batched readings)
//!   2 (FirmwareV2: calibrated pair) --[From]--------> 3 (FirmwareV3: batched readings)
//!   3 (FirmwareV3: batched) ----------[try_from]----> 4 (TelemetryFrame, current)
//!   4 (TelemetryFrame) ---[serializable(with=...)]--> 3 (legacy gateway downgrade)
//! ```
//!
//! # Features Demonstrated
//! - External tagging (`external`) + `Tagging::External` metadata verification
//! - Non-self-describing binary formats: `postcard` and `bitcode`
//! - Shortcut DAG hop (`1: FirmwareV1 => 3`, `2: FirmwareV2 => 3`)
//! - Fallible `#[migrate(try_from)]` sensor range validation
//! - Per-version `#[cold]` outlining on retired firmware versions (v1, v2)
//! - Runtime `#[serializable(with = ...)]` downgrade to v3 for legacy field gateways
//! - `Migrated<TelemetryFrame>` for fleet firmware-version telemetry

use core::hint::black_box;

use backwards_compat::{BackwardsCompat, BackwardsCompatSerialize, Migrated, Tagging, backwards_compat};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Validation error when upgrading a sensor reading frame.
#[derive(Debug, Error)]
pub enum TelemetryError {
    #[error("telemetry frame must contain at least one sample")]
    EmptyBatch,
    #[error("temperature {0} deci-C is outside physical sensor range (-500..=1250)")]
    TemperatureOutOfRange(i16),
}

/// Firmware v1: single uncalibrated temperature reading in whole degrees Celsius.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FirmwareV1 {
    pub device_id: u32,
    pub temp_c: i8,
}

/// Firmware v2: calibrated temperature (deci-Celsius) + humidity percentage.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FirmwareV2 {
    device_id: u32,
    temp_deci_c: i16,
    humidity_pct: u8,
}

/// A single environmental sample introduced in v3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sample {
    temp_deci_c: i16,
    humidity_pct: u8,
}

/// Firmware v3: batched samples (also serializable for legacy field gateways).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirmwareV3 {
    device_id: u32,
    samples: Vec<Sample>,
}

/// Sensor health status enum introduced in v4.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum HealthStatus {
    Nominal,
    LowBattery(u8),
    SensorFault,
}

/// Current (v4) externally tagged telemetry frame.
#[backwards_compat(
    external,
    versions(
        #[cold] 1: FirmwareV1 => 3,
        #[cold] 2: FirmwareV2 => 3,
        #[migrate(try_from)]
        #[serializable(with = downgrade_to_v3)]
        3: FirmwareV3,
        #[current]
        #[serializable]
        4: Self,
    )
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelemetryFrame {
    device_id: u32,
    samples: Vec<Sample>,
    health: HealthStatus,
}

impl From<FirmwareV1> for FirmwareV3 {
    fn from(v1: FirmwareV1) -> Self {
        Self {
            device_id: v1.device_id,
            samples: vec![Sample {
                temp_deci_c: i16::from(v1.temp_c) * 10,
                humidity_pct: 50,
            }],
        }
    }
}

impl From<FirmwareV2> for FirmwareV3 {
    fn from(v2: FirmwareV2) -> Self {
        Self {
            device_id: v2.device_id,
            samples: vec![Sample {
                temp_deci_c: v2.temp_deci_c,
                humidity_pct: v2.humidity_pct,
            }],
        }
    }
}

impl TryFrom<FirmwareV3> for TelemetryFrame {
    type Error = TelemetryError;

    fn try_from(v3: FirmwareV3) -> Result<Self, Self::Error> {
        if v3.samples.is_empty() {
            return Err(TelemetryError::EmptyBatch);
        }
        for sample in &v3.samples {
            if !(-500..=1250).contains(&sample.temp_deci_c) {
                return Err(TelemetryError::TemperatureOutOfRange(sample.temp_deci_c));
            }
        }
        Ok(Self {
            device_id: v3.device_id,
            samples: v3.samples,
            health: HealthStatus::Nominal,
        })
    }
}

/// Custom infallible downgrade (`#[serializable(with = ...)]`) for legacy v3 gateways.
fn downgrade_to_v3(frame: &TelemetryFrame) -> FirmwareV3 {
    FirmwareV3 {
        device_id: frame.device_id,
        samples: frame.samples.clone(),
    }
}

/// Helper enum mirroring the external wire envelope to synthesize legacy binary packets.
#[derive(Serialize)]
pub enum LegacyWireFrame {
    #[serde(rename = "1")]
    V1(FirmwareV1),
    #[serde(rename = "2")]
    V2(FirmwareV2),
    #[serde(rename = "3")]
    V3(FirmwareV3),
}

/// Construct a representative current (v4) `TelemetryFrame` instance.
#[must_use]
pub fn sample_frame() -> TelemetryFrame {
    TelemetryFrame {
        device_id: 4042,
        samples: vec![
            Sample {
                temp_deci_c: 215,
                humidity_pct: 48,
            },
            Sample {
                temp_deci_c: 218,
                humidity_pct: 47,
            },
        ],
        health: HealthStatus::LowBattery(14),
    }
}

fn main() {
    assert_eq!(
        TelemetryFrame::TAGGING,
        Tagging::External,
        "TelemetryFrame must report External tagging"
    );
    assert_eq!(
        TelemetryFrame::SERIALIZABLE_VERSIONS,
        &[3, 4],
        "v3 and v4 must be serializable for gateway compatibility"
    );

    // 1. Decode a legacy v1 firmware packet over `postcard` and track its firmware version.
    let v1_bytes = postcard::to_allocvec(&LegacyWireFrame::V1(FirmwareV1 {
        device_id: 1001,
        temp_c: 23,
    }))
    .expect("encode v1 postcard packet");
    let decoded_v1: Migrated<TelemetryFrame> =
        postcard::from_bytes(black_box(&v1_bytes)).expect("decode v1 postcard packet");
    assert_eq!(
        decoded_v1.source_version(),
        Some(1),
        "Migrated must identify legacy firmware v1"
    );
    assert_eq!(
        decoded_v1.samples.first().copied(),
        Some(Sample {
            temp_deci_c: 230,
            humidity_pct: 50,
        }),
        "v1 whole degrees must upgrade to deci-Celsius via v1 -> v3 -> v4"
    );

    // 1b. Decode a legacy v2 calibrated firmware packet over `postcard`.
    let v2_bytes = postcard::to_allocvec(&LegacyWireFrame::V2(FirmwareV2 {
        device_id: 1001,
        temp_deci_c: 235,
        humidity_pct: 62,
    }))
    .expect("encode v2 postcard packet");
    let decoded_v2: Migrated<TelemetryFrame> =
        postcard::from_bytes(black_box(&v2_bytes)).expect("decode v2 postcard packet");
    assert_eq!(
        decoded_v2.source_version(),
        Some(2),
        "Migrated must identify legacy firmware v2"
    );

    // 2. Reject an out-of-range v3 reading via `TryFrom`.
    let bad_v3_bytes = postcard::to_allocvec(&LegacyWireFrame::V3(FirmwareV3 {
        device_id: 1002,
        samples: vec![Sample {
            temp_deci_c: 9999,
            humidity_pct: 40,
        }],
    }))
    .expect("encode invalid v3 postcard packet");
    assert!(
        postcard::from_bytes::<TelemetryFrame>(black_box(&bad_v3_bytes)).is_err(),
        "out-of-range temperature must be rejected by TryFrom"
    );

    // 3. Round-trip current v4 frame across `postcard` and `bitcode`.
    let current = sample_frame();

    let postcard_v4 = postcard::to_allocvec(black_box(&current)).expect("serialize v4 postcard");
    let from_postcard: TelemetryFrame =
        postcard::from_bytes(black_box(&postcard_v4)).expect("deserialize v4 postcard");
    assert_eq!(from_postcard, current, "postcard v4 round-trip must match");

    let bitcode_v4 = bitcode::serialize(black_box(&current)).expect("serialize v4 bitcode");
    let from_bitcode: TelemetryFrame =
        bitcode::deserialize(black_box(&bitcode_v4)).expect("deserialize v4 bitcode");
    assert_eq!(from_bitcode, current, "bitcode v4 round-trip must match");

    // 4. Downgrade v4 -> v3 for a legacy gateway over `postcard`, then decode it back.
    let postcard_v3 =
        postcard::to_allocvec(black_box(&current.as_version(3))).expect("serialize downgraded v3 postcard");
    let roundtrip_v3: Migrated<TelemetryFrame> =
        postcard::from_bytes(black_box(&postcard_v3)).expect("decode downgraded v3 postcard");
    assert_eq!(
        roundtrip_v3.source_version(),
        Some(3),
        "downgraded packet must be tagged as v3"
    );
    assert_eq!(
        roundtrip_v3.samples, current.samples,
        "downgraded v3 packet must preserve all sensor samples"
    );
}

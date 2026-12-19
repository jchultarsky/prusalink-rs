//! Typed representations of PrusaLink API responses.
//!
//! All structs are `#[non_exhaustive]`: PrusaLink adds fields over time, and new
//! fields can be added here without a breaking release. Enums carry an `Unknown`
//! variant so a firmware update that introduces a new state never breaks decoding.

mod camera;
mod files;
mod info;
mod job;
mod status;
mod storage;
mod transfer;
mod version;

pub use camera::{Camera, CameraDetails};
pub use files::{FileEntry, FileKind, FileMetadata, FileRefs, FileState};
pub use info::PrinterInfo;
pub use job::{Job, JobFile, JobState};
pub use status::{
    CameraStatus, JobStatus, PrinterState, PrinterStatus, Status, StatusFlag, StorageStatus,
    TransferStatus,
};
pub use storage::{Storage, StorageKind};
pub use transfer::{Transfer, TransferKind};
pub use version::{Capabilities, Version};

/// Deserializes an integer that some firmware versions send as a JSON string.
pub(crate) mod lenient_u64 {
    use serde::{Deserialize, Deserializer, de::Error};

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum NumOrString {
        Num(u64),
        Float(f64),
        Str(String),
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
        match Option::<NumOrString>::deserialize(d)? {
            None => Ok(None),
            Some(NumOrString::Num(n)) => Ok(Some(n)),
            Some(NumOrString::Float(f)) if f >= 0.0 => Ok(Some(f as u64)),
            Some(NumOrString::Float(f)) => Err(D::Error::custom(format!("negative size {f}"))),
            Some(NumOrString::Str(s)) if s.trim().is_empty() => Ok(None),
            Some(NumOrString::Str(s)) => s.trim().parse().map(Some).map_err(D::Error::custom),
        }
    }
}

pub(crate) use camera::CameraList;
pub(crate) use storage::StorageList;

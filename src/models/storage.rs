use serde::Deserialize;

/// One storage location (USB drive, SD card, or PrusaLink local storage),
/// as returned by `GET /api/v1/storage`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct Storage {
    /// Display name, localised by the printer.
    #[serde(default)]
    pub name: Option<String>,
    /// Kind of storage.
    #[serde(rename = "type")]
    pub kind: StorageKind,
    /// API path of the storage, e.g. `"/usb"` or `"/local"`. Pass it to the file methods.
    pub path: String,
    /// Whether the storage is currently usable.
    pub available: bool,
    /// Whether files can be written.
    #[serde(default)]
    pub read_only: Option<bool>,
    /// Free space in bytes.
    #[serde(default)]
    pub free_space: Option<u64>,
    /// Total capacity in bytes.
    #[serde(default)]
    pub total_space: Option<u64>,
    /// Bytes used by print files.
    #[serde(default)]
    pub print_files: Option<u64>,
    /// Bytes used by system files.
    #[serde(default)]
    pub system_files: Option<u64>,
}

/// Kind of a [`Storage`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
#[non_exhaustive]
pub enum StorageKind {
    /// PrusaLink's own storage on the Raspberry Pi.
    Local,
    /// SD card.
    Sdcard,
    /// USB flash drive.
    Usb,
    /// A storage type this version of the crate does not know about.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Deserialize)]
pub(crate) struct StorageList {
    #[serde(default)]
    pub(crate) storage_list: Vec<Storage>,
}

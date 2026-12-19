use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer};

/// A file or folder, as returned by `GET /api/v1/files/{storage}/{path}`.
///
/// Folders carry their direct [`children`](Self::children); print files carry
/// [`meta`](Self::meta) (on the detail endpoint) and [`refs`](Self::refs).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct FileEntry {
    /// Short (8.3) file name. Use this when building paths for API calls.
    pub name: String,
    /// Long file name, for display.
    #[serde(default)]
    pub display_name: Option<String>,
    /// What kind of entry this is.
    #[serde(rename = "type")]
    pub kind: FileKind,
    /// Whether the entry is read-only.
    ///
    /// The printer may send this as `read_only`, `ro` (Buddy firmware) or both.
    #[serde(flatten, deserialize_with = "read_only_flag")]
    pub read_only: bool,
    /// Size in bytes (files only). Buddy firmware leaves it out of folder listings;
    /// request the file itself to get it.
    #[serde(default)]
    pub size: Option<u64>,
    /// Modification time (Unix seconds).
    #[serde(default)]
    pub m_timestamp: Option<i64>,
    /// Links to download the file and its thumbnails.
    #[serde(default)]
    pub refs: Option<FileRefs>,
    /// Metadata parsed from the file.
    #[serde(default)]
    pub meta: Option<FileMetadata>,
    /// Direct children (folders only).
    #[serde(default)]
    pub children: Vec<FileEntry>,
}

fn read_only_flag<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    #[derive(Deserialize)]
    struct Flags {
        #[serde(default)]
        read_only: bool,
        #[serde(default)]
        ro: bool,
    }
    Flags::deserialize(d).map(|f| f.read_only || f.ro)
}

impl FileEntry {
    /// Long name if available, otherwise the short name.
    pub fn display_name(&self) -> &str {
        self.display_name.as_deref().unwrap_or(&self.name)
    }

    /// `true` for folders.
    pub fn is_folder(&self) -> bool {
        self.kind == FileKind::Folder
    }
}

/// Kind of a [`FileEntry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[non_exhaustive]
pub enum FileKind {
    /// Printable file (G-code, binary G-code, SL1).
    PrintFile,
    /// Firmware image.
    Firmware,
    /// Any other file.
    File,
    /// Folder.
    Folder,
    /// A kind this version of the crate does not know about.
    #[serde(other)]
    Unknown,
}

/// Relative links attached to a file. Fetch them with
/// [`PrusaLink::download_ref`](crate::PrusaLink::download_ref).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct FileRefs {
    /// Raw file download.
    #[serde(default)]
    pub download: Option<String>,
    /// Small icon thumbnail (PNG).
    #[serde(default)]
    pub icon: Option<String>,
    /// Full-size thumbnail (PNG).
    #[serde(default)]
    pub thumbnail: Option<String>,
}

/// Metadata the printer parsed from a print file.
///
/// The most useful slicer fields are typed. Everything else the printer sends is kept
/// in [`extra`](Self::extra), so nothing is lost when firmware adds new keys.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct FileMetadata {
    /// Estimated print time in seconds.
    #[serde(default)]
    pub estimated_print_time: Option<u64>,
    /// Filament type, e.g. `"PLA"`.
    #[serde(default)]
    pub filament_type: Option<String>,
    /// Layer height in mm.
    #[serde(default)]
    pub layer_height: Option<f64>,
    /// Nozzle diameter in mm.
    #[serde(default)]
    pub nozzle_diameter: Option<f64>,
    /// Nozzle temperature in °C.
    #[serde(default)]
    pub temperature: Option<f64>,
    /// Bed temperature in °C.
    #[serde(default)]
    pub bed_temperature: Option<f64>,
    /// Fill density, e.g. `"15%"`.
    #[serde(default)]
    pub fill_density: Option<String>,
    /// Printer model the file was sliced for, e.g. `"MK4S"`.
    #[serde(default)]
    pub printer_model: Option<String>,
    /// Filament used in grams.
    #[serde(rename = "filament used [g]", default)]
    pub filament_used_g: Option<f64>,
    /// Filament used in millimetres.
    #[serde(rename = "filament used [mm]", default)]
    pub filament_used_mm: Option<f64>,
    /// Firmware version (firmware files only).
    #[serde(default)]
    pub version: Option<String>,
    /// All other metadata keys, untouched.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

/// Result of a `HEAD` request on a file: it exists, plus two state flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct FileState {
    /// Whether the file or its storage is read-only.
    pub read_only: bool,
    /// Whether the file is being printed right now.
    pub currently_printed: bool,
}

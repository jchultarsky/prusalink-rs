use serde::Deserialize;

/// A file transfer in progress, as returned by `GET /api/v1/transfer`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct Transfer {
    /// Transfer id, used by [`PrusaLink::stop_transfer`](crate::PrusaLink::stop_transfer).
    #[serde(default)]
    pub id: Option<u64>,
    /// Where the transfer comes from or goes to.
    #[serde(rename = "type")]
    pub kind: TransferKind,
    /// Long file name.
    #[serde(default)]
    pub display_name: Option<String>,
    /// Destination path.
    #[serde(default)]
    pub path: Option<String>,
    /// Source URL, for downloads from the internet.
    #[serde(default)]
    pub url: Option<String>,
    /// Total size in bytes.
    #[serde(default, deserialize_with = "super::lenient_u64::deserialize")]
    pub size: Option<u64>,
    /// Progress in percent (0–100).
    #[serde(default)]
    pub progress: f64,
    /// Bytes transferred so far.
    #[serde(default)]
    pub transferred: u64,
    /// Estimated seconds remaining.
    #[serde(default)]
    pub time_remaining: Option<u64>,
    /// Seconds since the transfer started.
    #[serde(default)]
    pub time_transferring: u64,
    /// Whether the file will be printed once the transfer finishes.
    #[serde(default)]
    pub to_print: bool,
}

/// Direction and origin of a [`Transfer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[non_exhaustive]
pub enum TransferKind {
    /// No transfer running.
    NoTransfer,
    /// Upload from the PrusaLink web UI.
    FromWeb,
    /// Download triggered by Prusa Connect.
    FromConnect,
    /// Transfer initiated on the printer.
    FromPrinter,
    /// Upload from PrusaSlicer.
    FromSlicer,
    /// Upload from an API client such as this crate.
    FromClient,
    /// Upload to Prusa Connect.
    ToConnect,
    /// Download to an API client.
    ToClient,
    /// A transfer type this version of the crate does not know about.
    #[serde(other)]
    Unknown,
}

use std::fmt;

use serde::Deserialize;

use super::files::{FileMetadata, FileRefs};

/// The current print job, as returned by `GET /api/v1/job`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct Job {
    /// Job id; pass it to [`PrusaLink::pause_job`](crate::PrusaLink::pause_job) and friends.
    pub id: u64,
    /// Job state.
    pub state: JobState,
    /// Progress in percent (0–100).
    #[serde(default)]
    pub progress: f64,
    /// Estimated seconds remaining.
    #[serde(default)]
    pub time_remaining: Option<u64>,
    /// Seconds spent printing so far.
    #[serde(default)]
    pub time_printing: u64,
    /// `true` when the printer considers its time estimate unreliable.
    #[serde(default)]
    pub inaccurate_estimates: Option<bool>,
    /// The file being printed. Absent for serial (USB host) prints.
    #[serde(default)]
    pub file: Option<JobFile>,
    /// `true` when printing from the serial line instead of a file.
    #[serde(default)]
    pub serial_print: Option<bool>,
}

impl Job {
    /// Best human-readable name for the job: the long file name if known, else the short one.
    pub fn display_name(&self) -> Option<&str> {
        self.file
            .as_ref()
            .map(|f| f.display_name.as_deref().unwrap_or(&f.name))
    }
}

/// State of a [`Job`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
#[non_exhaustive]
pub enum JobState {
    /// Printing.
    Printing,
    /// Paused.
    Paused,
    /// Finished successfully.
    Finished,
    /// Stopped by the user.
    Stopped,
    /// Failed with an error.
    Error,
    /// A state this version of the crate does not know about.
    #[serde(other)]
    Unknown,
}

impl fmt::Display for JobState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            JobState::Printing => "Printing",
            JobState::Paused => "Paused",
            JobState::Finished => "Finished",
            JobState::Stopped => "Stopped",
            JobState::Error => "Error",
            JobState::Unknown => "Unknown",
        })
    }
}

/// The file printed by a [`Job`].
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct JobFile {
    /// Short (8.3) file name.
    pub name: String,
    /// Long file name.
    #[serde(default)]
    pub display_name: Option<String>,
    /// Directory path, e.g. `"/usb"`.
    pub path: String,
    /// Human-readable directory path.
    #[serde(default)]
    pub display_path: Option<String>,
    /// Size in bytes.
    #[serde(default)]
    pub size: Option<u64>,
    /// Modification time (Unix seconds).
    #[serde(default)]
    pub m_timestamp: Option<i64>,
    /// Metadata parsed from the G-code.
    #[serde(default)]
    pub meta: Option<FileMetadata>,
    /// Links to download the file and its thumbnails.
    #[serde(default)]
    pub refs: Option<FileRefs>,
}

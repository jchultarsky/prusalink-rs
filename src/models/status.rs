use std::fmt;

use serde::Deserialize;

/// Response of `GET /api/v1/status`: live telemetry.
///
/// Only [`printer`](Self::printer) is always present; the other sections appear
/// when there is a job, transfer, storage or camera to report on.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct Status {
    /// Printer state, temperatures and axis positions.
    pub printer: PrinterStatus,
    /// The current print job, if any.
    #[serde(default)]
    pub job: Option<JobStatus>,
    /// The current file transfer, if any.
    #[serde(default)]
    pub transfer: Option<TransferStatus>,
    /// The default storage.
    #[serde(default)]
    pub storage: Option<StorageStatus>,
    /// The default camera.
    #[serde(default)]
    pub camera: Option<CameraStatus>,
}

/// Printer telemetry inside [`Status`]. All values except `state` are optional.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct PrinterStatus {
    /// High-level printer state.
    pub state: PrinterState,
    /// Current nozzle temperature in °C.
    #[serde(default)]
    pub temp_nozzle: Option<f64>,
    /// Target nozzle temperature in °C.
    #[serde(default)]
    pub target_nozzle: Option<f64>,
    /// Current bed temperature in °C.
    #[serde(default)]
    pub temp_bed: Option<f64>,
    /// Target bed temperature in °C.
    #[serde(default)]
    pub target_bed: Option<f64>,
    /// X position in mm (only reported while the printer is not moving).
    #[serde(default)]
    pub axis_x: Option<f64>,
    /// Y position in mm (only reported while the printer is not moving).
    #[serde(default)]
    pub axis_y: Option<f64>,
    /// Z position in mm.
    #[serde(default)]
    pub axis_z: Option<f64>,
    /// Flow factor in percent.
    #[serde(default)]
    pub flow: Option<u32>,
    /// Speed factor in percent.
    #[serde(default)]
    pub speed: Option<u32>,
    /// Hotend fan speed in RPM.
    #[serde(default)]
    pub fan_hotend: Option<u32>,
    /// Print (part cooling) fan speed in RPM.
    #[serde(default)]
    pub fan_print: Option<u32>,
    /// Health of the printer connection.
    #[serde(default)]
    pub status_printer: Option<StatusFlag>,
    /// Health of the Prusa Connect connection.
    #[serde(default)]
    pub status_connect: Option<StatusFlag>,
}

/// An `ok` flag with a message, used for connection health in [`PrinterStatus`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct StatusFlag {
    /// Whether the component is healthy.
    pub ok: bool,
    /// Explanation, e.g. `"OK"`.
    #[serde(default)]
    pub message: Option<String>,
}

/// High-level state of the printer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
#[non_exhaustive]
pub enum PrinterState {
    /// Ready and doing nothing.
    Idle,
    /// Busy with something other than printing (homing, calibrating, ...).
    Busy,
    /// Printing.
    Printing,
    /// A print is paused.
    Paused,
    /// The last print finished.
    Finished,
    /// The last print was stopped.
    Stopped,
    /// The printer is in an error state.
    Error,
    /// The printer needs user attention (e.g. filament runout).
    Attention,
    /// Ready, waiting for a job (farm mode).
    Ready,
    /// A state this version of the crate does not know about.
    #[serde(other)]
    Unknown,
}

impl PrinterState {
    /// `true` while a job is active (printing or paused).
    pub fn has_active_job(self) -> bool {
        matches!(self, PrinterState::Printing | PrinterState::Paused)
    }

    /// `true` if the printer can accept a new print job right now.
    pub fn can_start_print(self) -> bool {
        matches!(
            self,
            PrinterState::Idle
                | PrinterState::Ready
                | PrinterState::Finished
                | PrinterState::Stopped
        )
    }
}

impl fmt::Display for PrinterState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PrinterState::Idle => "Idle",
            PrinterState::Busy => "Busy",
            PrinterState::Printing => "Printing",
            PrinterState::Paused => "Paused",
            PrinterState::Finished => "Finished",
            PrinterState::Stopped => "Stopped",
            PrinterState::Error => "Error",
            PrinterState::Attention => "Attention",
            PrinterState::Ready => "Ready",
            PrinterState::Unknown => "Unknown",
        })
    }
}

/// Job telemetry inside [`Status`].
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct JobStatus {
    /// Job id.
    #[serde(default)]
    pub id: Option<u64>,
    /// Progress in percent (0–100).
    #[serde(default)]
    pub progress: Option<f64>,
    /// Estimated seconds remaining.
    #[serde(default)]
    pub time_remaining: Option<u64>,
    /// Seconds spent printing so far.
    #[serde(default)]
    pub time_printing: Option<u64>,
}

/// Transfer telemetry inside [`Status`].
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct TransferStatus {
    /// Transfer id.
    pub id: u64,
    /// Seconds since the transfer started.
    #[serde(default)]
    pub time_transferring: u64,
    /// Progress in percent (0–100).
    #[serde(default)]
    pub progress: Option<f64>,
    /// Bytes transferred so far.
    #[serde(default)]
    pub data_transferred: Option<u64>,
}

/// Storage telemetry inside [`Status`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct StorageStatus {
    /// Storage name, e.g. `"usb"`.
    pub name: String,
    /// API path, e.g. `"/usb"`.
    pub path: String,
    /// Whether the storage is read-only.
    #[serde(default)]
    pub read_only: bool,
    /// Free space in bytes.
    #[serde(default)]
    pub free_space: Option<u64>,
}

/// Camera telemetry inside [`Status`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct CameraStatus {
    /// Id of the default camera.
    #[serde(default)]
    pub id: Option<String>,
}

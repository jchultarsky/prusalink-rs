use serde::Deserialize;

/// Response of `GET /api/v1/info`: static information about the printer.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct PrinterInfo {
    /// User-assigned printer name.
    #[serde(default)]
    pub name: Option<String>,
    /// User-assigned location.
    #[serde(default)]
    pub location: Option<String>,
    /// Network hostname, e.g. `"prusa-mk4"`.
    #[serde(default)]
    pub hostname: Option<String>,
    /// Printer serial number.
    #[serde(default)]
    pub serial: Option<String>,
    /// Installed nozzle diameter in millimetres.
    #[serde(default)]
    pub nozzle_diameter: Option<f64>,
    /// Minimum temperature (°C) at which the printer allows extrusion.
    #[serde(default)]
    pub min_extrusion_temp: Option<i32>,
    /// Whether a Multi Material Unit is attached.
    #[serde(default)]
    pub mmu: Option<bool>,
    /// Whether farm mode is enabled.
    #[serde(default)]
    pub farm_mode: Option<bool>,
    /// Whether the SD card / USB drive is ready.
    #[serde(default)]
    pub sd_ready: Option<bool>,
    /// Whether a camera is active.
    #[serde(default)]
    pub active_camera: Option<bool>,
    /// Serial port (Raspberry Pi PrusaLink only).
    #[serde(default)]
    pub port: Option<String>,
    /// Whether the printer beeps on network errors.
    #[serde(default)]
    pub network_error_chime: Option<bool>,
}

use serde::Deserialize;

/// A camera known to PrusaLink, as returned by `GET /api/v1/cameras`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[non_exhaustive]
#[allow(clippy::struct_excessive_bools)] // mirrors the API's flags
pub struct Camera {
    /// Camera id; pass it to [`PrusaLink::camera_snapshot`](crate::PrusaLink::camera_snapshot).
    pub camera_id: String,
    /// Camera configuration.
    #[serde(default)]
    pub config: Option<CameraDetails>,
    /// Whether the camera is connected to PrusaLink.
    #[serde(default)]
    pub connected: bool,
    /// Whether the camera was detected but not yet saved.
    #[serde(default)]
    pub detected: bool,
    /// Whether the camera configuration is saved.
    #[serde(default)]
    pub stored: bool,
    /// Whether the camera is linked to Prusa Connect.
    #[serde(default)]
    pub linked: bool,
}

/// Configuration details of a [`Camera`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct CameraDetails {
    /// Display name.
    #[serde(default)]
    pub name: Option<String>,
    /// Device path, e.g. `"/dev/video0"`.
    #[serde(default)]
    pub path: Option<String>,
    /// Driver name, e.g. `"V4L2"`.
    #[serde(default)]
    pub driver: Option<String>,
    /// Resolution as `"WIDTHxHEIGHT"`.
    #[serde(default)]
    pub resolution: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum CameraList {
    Bare(Vec<Camera>),
    Wrapped { camera_list: Vec<Camera> },
}

impl From<CameraList> for Vec<Camera> {
    fn from(list: CameraList) -> Self {
        match list {
            CameraList::Bare(v) | CameraList::Wrapped { camera_list: v } => v,
        }
    }
}

use serde::Deserialize;

/// Response of `GET /api/version`: firmware and API versions.
///
/// This is the cheapest endpoint and a good connectivity check.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct Version {
    /// API version, e.g. `"2.0.0"`.
    pub api: String,
    /// PrusaLink version, e.g. `"0.7.0"`.
    #[serde(default)]
    pub version: Option<String>,
    /// PrusaLink server version, e.g. `"2.1.2"`. Buddy firmware sends this instead of
    /// [`version`](Self::version).
    #[serde(default)]
    pub server: Option<String>,
    /// Printer hardware/model identifier, e.g. `"1.3.1"`.
    #[serde(default)]
    pub printer: Option<String>,
    /// Human-readable server string, e.g. `"PrusaLink"`.
    #[serde(default)]
    pub text: Option<String>,
    /// Printer firmware version, e.g. `"6.1.3+7898"`.
    #[serde(default)]
    pub firmware: Option<String>,
    /// PrusaLink SDK version.
    #[serde(default)]
    pub sdk: Option<String>,
    /// Optional capabilities advertised by the printer.
    #[serde(default)]
    pub capabilities: Capabilities,
}

/// Optional features a printer advertises in [`Version::capabilities`].
///
/// A missing capability means the printer does not support it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct Capabilities {
    /// The printer accepts uploads via `PUT /api/v1/files/{storage}/{path}`,
    /// which [`PrusaLink::upload`](crate::PrusaLink::upload) uses.
    #[serde(rename = "upload-by-put", default)]
    pub upload_by_put: bool,
}

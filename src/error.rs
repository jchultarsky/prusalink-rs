//! Error types returned by the client.

use serde::Deserialize;

/// A specialized [`Result`](std::result::Result) for PrusaLink operations.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Everything that can go wrong when talking to a printer.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The base URL given to the builder could not be parsed or cannot be used as a base.
    #[error("invalid printer URL: {0}")]
    InvalidUrl(String),

    /// The request could not be sent or the response could not be read
    /// (connection refused, DNS failure, timeout, TLS error, ...).
    ///
    /// The message adds a hint for the common cases; the underlying
    /// [`reqwest::Error`] is available via [`std::error::Error::source`].
    #[error("{}", transport_message(.0))]
    Transport(#[from] reqwest::Error),

    /// The printer rejected the credentials (HTTP 401).
    ///
    /// On MINI/MK4/XL/CORE One the user is `maker` and the current password is shown under
    /// *Settings → Network → PrusaLink*; pressing **Generate Password** there invalidates the
    /// old one. On a Raspberry Pi setup, use the credentials chosen in the PrusaLink wizard.
    #[error(
        "authentication failed: check the user name and password \
         (on the printer: Settings > Network > PrusaLink)"
    )]
    Unauthorized,

    /// The printer answered with a non-success HTTP status.
    #[error("printer returned HTTP {status}{}", message_suffix(.details.as_deref(), .message.as_deref()))]
    Api {
        /// HTTP status code, e.g. `404` or `409`.
        status: u16,
        /// Structured error body, when the printer sent one as JSON.
        details: Option<Box<ApiErrorBody>>,
        /// Raw text body, when the printer sent plain text instead of JSON.
        message: Option<String>,
    },

    /// The response body could not be decoded into the expected type.
    #[error("unexpected response from printer: {source}")]
    Decode {
        /// The underlying JSON error.
        #[source]
        source: serde_json::Error,
        /// The raw response body, useful for bug reports.
        body: String,
    },

    /// The printer sent a `WWW-Authenticate` digest challenge this client could not answer.
    #[error("could not answer digest auth challenge: {0}")]
    DigestAuth(String),
}

impl Error {
    /// The HTTP status code, if the error came from an HTTP response.
    pub fn status(&self) -> Option<u16> {
        match self {
            Error::Api { status, .. } => Some(*status),
            Error::Unauthorized => Some(401),
            Error::Transport(e) => e.status().map(|s| s.as_u16()),
            _ => None,
        }
    }

    /// `true` if the requested job, file, transfer or camera does not exist (HTTP 404).
    pub fn is_not_found(&self) -> bool {
        self.status() == Some(404)
    }

    /// `true` if the printer refused because of its current state (HTTP 409),
    /// for example pausing a job that is not running or uploading over an existing file.
    pub fn is_conflict(&self) -> bool {
        self.status() == Some(409)
    }
}

/// Structured error body sent by PrusaLink for 4xx/5xx responses.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct ApiErrorBody {
    /// Prusa error code, e.g. `"10108"`.
    pub code: Option<String>,
    /// Short error title.
    pub title: String,
    /// Human-readable explanation; may be empty. Buddy firmware sends this as `message`.
    #[serde(default, alias = "message")]
    pub text: String,
    /// Link to the matching help.prusa3d.com article.
    pub url: Option<String>,
}

fn transport_message(err: &reqwest::Error) -> String {
    let url = err.url().map_or_else(
        || "the printer".to_owned(),
        |u| format!("{}://{}", u.scheme(), u.authority()),
    );
    if err.is_timeout() {
        format!(
            "timed out talking to {url}: check the IP address and that this computer is on the \
             printer's network"
        )
    } else if err.is_connect() && is_macos_local_network_denied(err) {
        format!(
            "could not connect to {url}: macOS blocked the connection (\"No route to host\"). \
             Allow your terminal app under System Settings > Privacy & Security > Local Network, \
             then restart it"
        )
    } else if err.is_connect() {
        format!(
            "could not connect to {url}: check the IP address, that the printer is on, and that \
             PrusaLink is enabled (Settings > Network > PrusaLink)"
        )
    } else if err.is_decode() || err.is_body() {
        format!("failed to read the response from {url}: {err}")
    } else {
        format!("request to {url} failed: {err}")
    }
}

/// On macOS 15+, connections to the local network from apps without the Local Network
/// privacy permission fail with `EHOSTUNREACH` (os error 65), even when the host answers
/// `ping`. Binaries started from a terminal inherit the terminal app's permission.
fn is_macos_local_network_denied(err: &reqwest::Error) -> bool {
    const EHOSTUNREACH_MACOS: i32 = 65;
    cfg!(target_os = "macos") && io_error_code(err) == Some(EHOSTUNREACH_MACOS)
}

/// The raw OS error code of the first `std::io::Error` in the source chain.
fn io_error_code(err: &(dyn std::error::Error + 'static)) -> Option<i32> {
    let mut current = Some(err);
    while let Some(e) = current {
        if let Some(io) = e.downcast_ref::<std::io::Error>() {
            return io.raw_os_error();
        }
        current = e.source();
    }
    None
}

fn message_suffix(details: Option<&ApiErrorBody>, message: Option<&str>) -> String {
    match (details, message) {
        (Some(d), _) if d.text.is_empty() => format!(": {}", d.title),
        (Some(d), _) => format!(": {} ({})", d.title, d.text),
        (None, Some(m)) if !m.trim().is_empty() => format!(": {}", m.trim()),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_error_display_prefers_structured_body() {
        let err = Error::Api {
            status: 409,
            details: Some(Box::new(ApiErrorBody {
                code: Some("10108".into()),
                title: "RESIN TOO LOW".into(),
                text: "Refill the tank.".into(),
                url: None,
            })),
            message: Some("ignored".into()),
        };
        assert_eq!(
            err.to_string(),
            "printer returned HTTP 409: RESIN TOO LOW (Refill the tank.)"
        );
        assert!(err.is_conflict());
        assert!(!err.is_not_found());
    }

    #[test]
    fn finds_os_error_code_in_source_chain() {
        #[derive(Debug, thiserror::Error)]
        #[error("outer")]
        struct Outer(#[source] std::io::Error);

        let err = Outer(std::io::Error::from_raw_os_error(65));
        assert_eq!(io_error_code(&err), Some(65));
        let plain = std::fmt::Error;
        assert_eq!(io_error_code(&plain), None);
    }

    #[test]
    fn api_error_display_falls_back_to_text() {
        let err = Error::Api {
            status: 404,
            details: None,
            message: Some("Not Found\n".into()),
        };
        assert_eq!(err.to_string(), "printer returned HTTP 404: Not Found");
        assert!(err.is_not_found());
    }
}

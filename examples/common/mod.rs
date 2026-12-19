//! Shared helpers for the examples: build a client from environment variables.
//!
//! Variables are read from the process environment, or from a `.env` file in the
//! current directory or any parent (see `.env.example`). Real environment variables win
//! over `.env`. The `.env` file is git-ignored, so credentials never get committed.
//!
//! | Variable | Meaning |
//! |---|---|
//! | `PRUSALINK_URL` | Printer address, e.g. `http://192.168.1.50` (default `http://127.0.0.1:8088`, the `mock_printer` example) |
//! | `PRUSALINK_USER` | Digest user name (default `maker`) |
//! | `PRUSALINK_PASSWORD` | Digest password from the printer's network settings |
//! | `PRUSALINK_API_KEY` | API key, used instead of the password if set |

use prusalink::{Auth, PrusaLink};

pub(crate) fn client_from_env() -> prusalink::Result<PrusaLink> {
    // A missing .env file is fine: fall back to the real environment.
    let _ = dotenvy::dotenv();
    let url = std::env::var("PRUSALINK_URL").unwrap_or_else(|_| "http://127.0.0.1:8088".into());
    let auth = if let Ok(key) = std::env::var("PRUSALINK_API_KEY") {
        Auth::api_key(key)
    } else if let Ok(password) = std::env::var("PRUSALINK_PASSWORD") {
        let user = std::env::var("PRUSALINK_USER").unwrap_or_else(|_| "maker".into());
        Auth::digest(user, password)
    } else {
        Auth::None
    };
    PrusaLink::new(url, auth)
}

/// Format seconds as `1h 02m` / `5m 07s`.
#[allow(dead_code)]
pub(crate) fn fmt_duration(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, (secs % 3600) / 60, secs % 60);
    if h > 0 {
        format!("{h}h {m:02}m")
    } else {
        format!("{m}m {s:02}s")
    }
}

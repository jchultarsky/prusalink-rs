//! Authentication schemes supported by PrusaLink.

use std::fmt;
use std::sync::Mutex;

use digest_auth::{AuthContext, HttpMethod, WwwAuthenticateHeader};
use reqwest::Method;

use crate::error::{Error, Result};

/// How the client authenticates against the printer.
///
/// Which one you need depends on the printer:
///
/// | Printer | Credentials | Where to find them |
/// |---|---|---|
/// | MINI/MINI+, MK4/MK4S, MK3.9, MK3.5, XL, CORE One (Buddy firmware) | [`Auth::Digest`] with user `maker` | Printer display: *Settings → Network → PrusaLink* (**User** and **Password**) |
/// | MK3/MK3S/MK2.5 with PrusaLink on a Raspberry Pi | [`Auth::Digest`] | The user name and password you chose in the PrusaLink wizard |
///
/// On Buddy firmware the same password is also accepted as an API key, so
/// [`Auth::api_key`] with the password works too; digest is preferred because the
/// password never crosses the network in plain text.
///
/// Step-by-step setup for every model, including how to turn PrusaLink on and find the
/// printer's IP address, is in the
/// [printer setup guide](https://github.com/jchultarsky/prusalink-rs/blob/main/docs/printer-setup.md).
#[derive(Clone, Default)]
#[non_exhaustive]
pub enum Auth {
    /// No authentication. Only useful for test servers and reverse proxies that handle auth.
    #[default]
    None,
    /// HTTP Digest authentication (RFC 7616). This is PrusaLink's default.
    Digest {
        /// User name, usually `maker`.
        username: String,
        /// Password shown in the printer's network settings.
        password: String,
    },
    /// Static API key sent in the `X-Api-Key` header.
    ApiKey(String),
}

impl Auth {
    /// Convenience constructor for [`Auth::Digest`].
    pub fn digest(username: impl Into<String>, password: impl Into<String>) -> Self {
        Auth::Digest {
            username: username.into(),
            password: password.into(),
        }
    }

    /// Convenience constructor for [`Auth::ApiKey`].
    pub fn api_key(key: impl Into<String>) -> Self {
        Auth::ApiKey(key.into())
    }
}

// Never print secrets, not even in debug logs.
impl fmt::Debug for Auth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Auth::None => f.write_str("None"),
            Auth::Digest { username, .. } => f
                .debug_struct("Digest")
                .field("username", username)
                .field("password", &"<redacted>")
                .finish(),
            Auth::ApiKey(_) => f.debug_tuple("ApiKey").field(&"<redacted>").finish(),
        }
    }
}

/// Caches the most recent digest challenge so later requests can authenticate
/// pre-emptively instead of paying an extra 401 round trip each time.
#[derive(Debug, Default)]
pub(crate) struct DigestState {
    challenge: Mutex<Option<WwwAuthenticateHeader>>,
}

impl DigestState {
    /// Store a fresh challenge from a `WWW-Authenticate` header value.
    pub(crate) fn update(&self, header: &str) -> Result<()> {
        let parsed = digest_auth::parse(header).map_err(|e| Error::DigestAuth(e.to_string()))?;
        *self.lock() = Some(parsed);
        Ok(())
    }

    /// Forget the cached challenge (e.g. after it was rejected).
    pub(crate) fn clear(&self) {
        *self.lock() = None;
    }

    /// Build an `Authorization` header for the given request, if a challenge is cached.
    pub(crate) fn authorization(
        &self,
        username: &str,
        password: &str,
        method: &Method,
        uri: &str,
    ) -> Result<Option<String>> {
        let mut guard = self.lock();
        let Some(challenge) = guard.as_mut() else {
            return Ok(None);
        };
        let context = AuthContext::new_with_method(
            username,
            password,
            uri,
            Option::<&[u8]>::None,
            HttpMethod(method.as_str().to_owned().into()),
        );
        challenge
            .respond(&context)
            .map(|h| Some(h.to_header_string()))
            .map_err(|e| Error::DigestAuth(e.to_string()))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<WwwAuthenticateHeader>> {
        // A poisoned lock only means another request panicked mid-update; the cached
        // challenge is still a plain value, so keep using it.
        self.challenge
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_redacts_secrets() {
        let digest = format!("{:?}", Auth::digest("maker", "hunter2"));
        assert!(digest.contains("maker"));
        assert!(!digest.contains("hunter2"));

        let key = format!("{:?}", Auth::api_key("s3cret"));
        assert!(!key.contains("s3cret"));
    }

    #[test]
    fn digest_state_answers_cached_challenge() {
        let state = DigestState::default();
        assert!(
            state
                .authorization("maker", "pw", &Method::GET, "/api/v1/status")
                .unwrap()
                .is_none()
        );

        state
            .update(r#"Digest realm="Printer API", nonce="abc123", qop="auth""#)
            .unwrap();
        let header = state
            .authorization("maker", "pw", &Method::GET, "/api/v1/status")
            .unwrap()
            .unwrap();
        assert!(header.starts_with("Digest "));
        assert!(header.contains(r#"username="maker""#));
        assert!(header.contains(r#"uri="/api/v1/status""#));
        assert!(header.contains("nc=00000001"));

        state.clear();
        assert!(
            state
                .authorization("maker", "pw", &Method::GET, "/")
                .unwrap()
                .is_none()
        );
    }
}

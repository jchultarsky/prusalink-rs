//! Errors as the person at the terminal sees them: what failed, why, and what to try.

use prusalink::Error as ApiError;

pub(crate) type Result<T, E = CliError> = std::result::Result<T, E>;

/// An error ready to be shown.
#[derive(Debug)]
pub(crate) struct CliError {
    message: String,
    cause: Option<String>,
    hint: Option<String>,
    unauthorized: bool,
}

impl CliError {
    /// An error described by what failed, such as "Can't pause the print".
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            cause: None,
            hint: None,
            unauthorized: false,
        }
    }

    /// Add the underlying reason.
    pub(crate) fn cause(mut self, cause: &impl ToString) -> Self {
        self.cause = Some(cause.to_string());
        self
    }

    /// Set what the person can do about it, replacing any earlier hint.
    pub(crate) fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub(crate) fn is_unauthorized(&self) -> bool {
        self.unauthorized
    }

    /// Wrap a library error, adding a hint for the common cases.
    pub(crate) fn api(message: impl Into<String>, error: &ApiError) -> Self {
        let mut this = Self::new(message).cause(error);
        this.unauthorized = matches!(error, ApiError::Unauthorized);
        this.hint = hint_for(error).map(Into::into);
        if let ApiError::Decode { body, .. } = error {
            tracing::debug!(%body, "Response that couldn't be decoded");
        }
        this
    }

    /// Report the error through `tracing`.
    pub(crate) fn log(&self) {
        tracing::error!(
            cause = self.cause.as_deref(),
            hint = self.hint.as_deref(),
            "{}",
            self.message
        );
    }
}

fn hint_for(error: &ApiError) -> Option<&'static str> {
    Some(match error {
        ApiError::InvalidUrl(_) => {
            "Use an IP address or a host name, such as 192.168.1.50 or http://prusa-mk4.local."
        }
        ApiError::Transport(e) if e.is_timeout() => {
            "Check the address (--url, PRUSALINK_URL or `prusalink login`). If the printer is just slow, raise --timeout."
        }
        ApiError::Transport(_) => {
            "The address comes from --url, PRUSALINK_URL or `prusalink login`."
        }
        ApiError::Unauthorized => {
            "Run `prusalink login` to save the current password, or check PRUSALINK_PASSWORD if you \
             set it. Generating a new password on the printer makes the old one stop working."
        }
        ApiError::Decode { .. } => {
            "The address may belong to another device. If it is your printer, please report this \
             at https://github.com/jchultarsky/prusalink-rs/issues with the output of \
             RUST_LOG=debug (remove serial numbers first)."
        }
        ApiError::Api { status: 403, .. } => "The printer doesn't allow this for your user.",
        ApiError::Api { status: 503, .. } => {
            "The printer is busy or still starting up. Try again in a minute."
        }
        ApiError::Api { status: 507, .. } => {
            "The storage is full. Delete some files with `prusalink delete`."
        }
        _ => return None,
    })
}

/// Turns library errors into [`CliError`]s.
pub(crate) trait Context<T> {
    /// Describe what failed.
    fn context(self, message: impl Into<String>) -> Result<T>;
}

impl<T> Context<T> for prusalink::Result<T> {
    fn context(self, message: impl Into<String>) -> Result<T> {
        self.map_err(|e| CliError::api(message, &e))
    }
}

//! Failures that are shown to the user.

use std::fmt;

/// Why an operation did not work, ready to be displayed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Failure {
    /// Stable identifier such as `COOKIE_INVALID`.
    pub code: String,
    pub title: String,
    pub message: String,
    /// Technical information for the details box and the log.
    pub detail: String,
    /// Trying again can help.
    pub retryable: bool,
}

pub type Outcome<T = ()> = Result<T, Failure>;

impl Failure {
    pub fn new(code: &str, title: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            title: title.into(),
            message: message.into(),
            detail: String::new(),
            retryable: false,
        }
    }

    pub fn detail(mut self, detail: impl fmt::Display) -> Self {
        self.detail = detail.to_string();
        self
    }

    pub fn retryable(mut self) -> Self {
        self.retryable = true;
        self
    }

    /// Something that should not happen. The technical part goes to the log.
    pub fn unexpected(context: &str, error: impl fmt::Display) -> Self {
        Self::new(
            "UNEXPECTED_ERROR",
            "Unexpected Error",
            "An unexpected error occurred. Check the Console tab or session log for details.",
        )
        .detail(format!("{context}\n\n{error}"))
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Failure {}

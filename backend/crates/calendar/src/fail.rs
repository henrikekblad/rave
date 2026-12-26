//! Why a fetch failed ([`FetchFail`]) and why a change to an account's
//! calendar or address book was not made ([`EditError`]). Plain values: the
//! fetching itself (the guarded HTTP client, CalDAV, CardDAV, Google) is the
//! server's (`crate::calendar::http`, `crate::calendar::caldav_accounts::edit`).

use crate::codes;

/// Why a fetch failed: a code the page puts in words, and a detail (an HTTP
/// status, a limit). Never the URL.
#[derive(Debug, Clone, PartialEq)]
pub struct FetchFail {
    pub code: &'static str,
    pub detail: Option<String>,
    /// Seconds the server asked to wait (429/503 `Retry-After`).
    pub retry_after: Option<u64>,
}

impl FetchFail {
    pub fn new(code: &'static str) -> Self {
        FetchFail { code, detail: None, retry_after: None }
    }

    pub fn detail(mut self, d: impl Into<String>) -> Self {
        self.detail = Some(d.into());
        self
    }

    /// Errors that the same URL will give again (no point retrying soon).
    pub fn is_permanent(&self) -> bool {
        matches!(
            self.code,
            codes::BAD_URL
                | codes::REFUSED
                | codes::HTTP_NOT_ALLOWED
                | codes::NOT_FOUND
                | codes::DENIED
                | codes::NOT_CALENDAR
                | codes::AUTH
                | codes::NO_CALDAV
                | codes::NO_CARDDAV
                | codes::CROSS_ORIGIN
        )
    }
}

impl std::fmt::Display for FetchFail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.detail {
            Some(d) => write!(f, "{} ({d})", self.code),
            None => write!(f, "{}", self.code),
        }
    }
}

/// Why a change was not made.
#[derive(Debug, Clone, PartialEq)]
pub enum EditError {
    NotFound,
    /// A subscription, a calendar the server does not let the user write to.
    ReadOnly,
    /// A meeting someone else organizes.
    NotOrganizer,
    /// Changed on the server meanwhile (the fresh copy is stored).
    Conflict,
    /// Not something Rave can write (a series without a rule, no UID).
    Invalid(String),
    /// The server failed or refused.
    Server(FetchFail),
    Internal(String),
}

impl From<FetchFail> for EditError {
    fn from(f: FetchFail) -> Self {
        EditError::Server(f)
    }
}

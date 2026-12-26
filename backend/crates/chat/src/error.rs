//! Errors of chat's operations for the server's routes and agents' tools:
//! the same shapes as the server's `AppError`, which each converts to one to
//! one (`From<ChatError> for AppError` below, rave-core's), so a chat request
//! answers as before; its text (`Display`, `error_code`) is the same too.

use http::StatusCode;
use rave_core::error::AppError;

#[derive(Debug, Clone, PartialEq)]
pub enum ChatError {
    /// Internal server error (500).
    InternalError(String),
    /// Resource not found (404).
    NotFound(String),
    /// Unauthorized access (401).
    Unauthorized(String),
    /// Bad request (400).
    BadRequest(String),
    /// Service unavailable (503).
    ServiceUnavailable(String),
    /// Any other status, with its own code (413, 415, 422, 502, 504, ...).
    Status { status: StatusCode, code: &'static str, message: String },
    /// `inner` with a specific code in place of its generic one, and
    /// optionally a detail for the translated text (as `AppError::Coded`).
    Coded { code: &'static str, detail: Option<String>, inner: Box<ChatError> },
}

impl ChatError {
    /// This error with a specific code, keeping its status and message.
    pub fn with_code(self, code: &'static str) -> Self {
        match self {
            ChatError::Coded { detail, inner, .. } => ChatError::Coded { code, detail, inner },
            other => ChatError::Coded { code, detail: None, inner: Box::new(other) },
        }
    }

    /// This error with a detail for the translated text. Only sent with a
    /// specific code, so call after `with_code`.
    pub fn with_detail(self, detail: impl Into<String>) -> Self {
        match self {
            ChatError::Coded { code, inner, .. } => ChatError::Coded { code, detail: Some(detail.into()), inner },
            other => other,
        }
    }

    /// The error without its specific code.
    pub fn base(&self) -> &ChatError {
        match self {
            ChatError::Coded { inner, .. } => inner.base(),
            other => other,
        }
    }

    /// Its code as the server sends it (`AppError::error_code`).
    pub fn error_code(&self) -> &'static str {
        match self {
            ChatError::Coded { code, .. } => code,
            ChatError::InternalError(_) => "INTERNAL_ERROR",
            ChatError::NotFound(_) => "NOT_FOUND",
            ChatError::Unauthorized(_) => "UNAUTHORIZED",
            ChatError::BadRequest(_) => "BAD_REQUEST",
            ChatError::ServiceUnavailable(_) => "SERVICE_UNAVAILABLE",
            ChatError::Status { code, .. } => code,
        }
    }

    /// Its message (the inner one for a coded error).
    pub fn message(&self) -> &str {
        match self {
            ChatError::Coded { inner, .. } => inner.message(),
            ChatError::InternalError(m)
            | ChatError::NotFound(m)
            | ChatError::Unauthorized(m)
            | ChatError::BadRequest(m)
            | ChatError::ServiceUnavailable(m)
            | ChatError::Status { message: m, .. } => m,
        }
    }

    /// The HTTP status it answers with.
    pub fn status_code(&self) -> StatusCode {
        match self {
            ChatError::Coded { inner, .. } => inner.status_code(),
            ChatError::InternalError(_) => StatusCode::INTERNAL_SERVER_ERROR,
            ChatError::NotFound(_) => StatusCode::NOT_FOUND,
            ChatError::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            ChatError::BadRequest(_) => StatusCode::BAD_REQUEST,
            ChatError::ServiceUnavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
            ChatError::Status { status, .. } => *status,
        }
    }
}

impl std::fmt::Display for ChatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {}", self.error_code(), self.message())
    }
}

/// A server error (the board routes' for chat's join) as the same chat error.
impl From<AppError> for ChatError {
    fn from(e: AppError) -> Self {
        match e {
            AppError::InternalError(m) => ChatError::InternalError(m),
            AppError::NotFound(m) => ChatError::NotFound(m),
            AppError::Unauthorized(m) => ChatError::Unauthorized(m),
            AppError::BadRequest(m) => ChatError::BadRequest(m),
            AppError::ServiceUnavailable(m) => ChatError::ServiceUnavailable(m),
            AppError::Status { status, code, message } => ChatError::Status { status, code, message },
            AppError::Coded { code, detail, inner } => ChatError::Coded { code, detail, inner: Box::new(ChatError::from(*inner)) },
        }
    }
}

/// A chat error answers as the same `AppError`.
impl From<ChatError> for AppError {
    fn from(e: ChatError) -> Self {
        match e {
            ChatError::InternalError(m) => AppError::InternalError(m),
            ChatError::NotFound(m) => AppError::NotFound(m),
            ChatError::Unauthorized(m) => AppError::Unauthorized(m),
            ChatError::BadRequest(m) => AppError::BadRequest(m),
            ChatError::ServiceUnavailable(m) => AppError::ServiceUnavailable(m),
            ChatError::Status { status, code, message } => AppError::Status { status, code, message },
            ChatError::Coded { code, detail, inner } => AppError::Coded { code, detail, inner: Box::new(AppError::from(*inner)) },
        }
    }
}

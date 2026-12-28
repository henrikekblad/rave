//! A calendar account's refusals as API errors: a read-only calendar, and a
//! write to a CalDAV account's (or Microsoft's) calendar that did not happen.
//! The same for the web's routes and the features they share with AI agents;
//! the server re-exports them at `crate::calendar::errors`, next to its own.

use std::sync::Arc;

use crate::error::AppError;

/// A read-only calendar's refusal as an API error.
pub fn read_only() -> AppError {
    AppError::Status {
        status: axum::http::StatusCode::FORBIDDEN,
        code: crate::calendar::subscriptions::api_codes::READ_ONLY,
        message: "This calendar is read-only".to_string(),
    }
}

/// CalDAV accounts (not in demo mode, where every `cal:` event is read-only).
pub fn caldav_service() -> Result<&'static Arc<crate::calendar::caldav_accounts::CalDavAccounts>, AppError> {
    crate::calendar::caldav_accounts::global().ok_or_else(read_only)
}

/// A CalDAV write that did not happen, as an API error.
pub fn caldav_refusal(e: crate::calendar::caldav_accounts::edit::EditError) -> AppError {
    use crate::calendar::caldav_accounts::edit::EditError;
    use crate::error::codes;
    match e {
        EditError::NotFound => AppError::NotFound("Event not found".to_string()),
        EditError::ReadOnly => read_only(),
        EditError::NotOrganizer => AppError::Status {
            status: axum::http::StatusCode::FORBIDDEN,
            code: codes::CALENDAR_NOT_ORGANIZER,
            message: "Only the organizer can change this event".to_string(),
        },
        EditError::Conflict => AppError::Status {
            status: axum::http::StatusCode::CONFLICT,
            code: codes::CALENDAR_CONFLICT,
            message: "The event was changed elsewhere and has been reloaded".to_string(),
        },
        EditError::Invalid(m) => AppError::BadRequest(m),
        EditError::Server(f) => {
            tracing::warn!(error = %f, "CalDAV write failed");
            AppError::Status { status: axum::http::StatusCode::BAD_GATEWAY, code: codes::CALENDAR_SERVER_FAILED, message: format!("The calendar server refused the change ({f})") }
                .with_code(codes::CALENDAR_SERVER_FAILED)
                .with_detail(f.code)
        }
        EditError::Internal(m) => AppError::InternalError(m),
    }
}

//! Why a webhook was turned off (`disabled_reason`): the server's webhooks
//! set them, and a push tells the user ([`crate::push_text::Notice::WebhookOff`]).

/// The receiver answered 410 Gone.
pub const GONE: &str = "gone";
/// No success for a day and repeated failures.
pub const FAILING: &str = "failing";
/// The user changed their password.
pub const PASSWORD_CHANGED: &str = "password_changed";
/// The agent token it belongs to was revoked or narrowed.
pub const TOKEN_REVOKED: &str = "token_revoked";
/// The agent token it belongs to reached its end date or went unused too long.
pub const TOKEN_EXPIRED: &str = "token_expired";
/// An administrator disabled or reset the account.
pub const ACCOUNT_RESET: &str = "account_reset";
/// Turned off by the user.
pub const USER: &str = "user";

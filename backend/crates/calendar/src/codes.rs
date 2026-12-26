//! Error codes of calendar fetches (subscriptions, CalDAV, CardDAV, Google,
//! Microsoft) and of reading what they return, as the app shows them.

/// Not a URL Rave fetches (scheme, credentials in it, no host, too long).
pub const BAD_URL: &str = "bad_url";
/// The host is private (not listed) or a refused address.
pub const REFUSED: &str = "refused";
/// Plain http to a host that is not listed as private.
pub const HTTP_NOT_ALLOWED: &str = "http_not_allowed";
pub const NOT_FOUND: &str = "not_found";
pub const DENIED: &str = "denied";
pub const RATE_LIMITED: &str = "rate_limited";
pub const HTTP_STATUS: &str = "http_status";
pub const TOO_LARGE: &str = "too_large";
pub const TIMEOUT: &str = "timeout";
pub const CONNECT: &str = "connect";
pub const REDIRECTS: &str = "redirects";
/// The body is not iCalendar (a login or error page).
pub const NOT_CALENDAR: &str = "not_calendar";
pub const TOO_MANY_EVENTS: &str = "too_many_events";
/// Tasks: a list gone from the server could not be kept as a list of
/// Rave's own (too many of those); it stays on the account, switched off.
pub const TOO_MANY_LISTS: &str = "too_many_lists";
/// CalDAV: the server refused the user name and password (401).
pub const AUTH: &str = "auth";
/// CalDAV: no calendar service found at the address.
pub const NO_CALDAV: &str = "no_caldav";
/// CardDAV: the account's server has no address books.
pub const NO_CARDDAV: &str = "no_carddav";
/// The account has no task lists (no calendar collection that holds VTODOs).
pub const NO_TASKS: &str = "no_tasks";
/// CalDAV: the server pointed at another host than the account's.
pub const CROSS_ORIGIN: &str = "cross_origin";
/// CalDAV: an answer that is not the XML it should be.
pub const BAD_RESPONSE: &str = "bad_response";

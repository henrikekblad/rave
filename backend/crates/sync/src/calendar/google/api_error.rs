//! Google's error answers (`{"error": {"code", "status", "message",
//! "details": [...]}}`), read for what Rave can tell the user: an API that is
//! not enabled in the OAuth client's Cloud project (`SERVICE_DISABLED`, with
//! the console page that enables it), a grant that lacks a scope, or
//! anything else.
//!
//! Only Google's status, reason and service are logged; never the request,
//! its headers or the token.

use serde_json::Value;

/// The Google Tasks API.
pub const TASKS_SERVICE: &str = "tasks.googleapis.com";
/// The Google Calendar API.
pub const CALENDAR_SERVICE: &str = "calendar-json.googleapis.com";
/// The People API (Google Contacts).
pub const PEOPLE_SERVICE: &str = "people.googleapis.com";

/// Hosts an activation URL from Google's answer may point to.
const CONSOLE_HOSTS: [&str; 2] = ["console.developers.google.com", "console.cloud.google.com"];

/// What a refusal from Google means for Rave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The API is not enabled in the Cloud project; `url` enables it (a
    /// Google Cloud console page, checked or built from the project number).
    ApiDisabled { url: String },
    /// The grant lacks a scope the call needs.
    NeedsScope,
    /// Anything else (Google's status and reason, when it gave them).
    Other,
}

/// Google's error answer, as far as it is read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApiError {
    /// `error.status`, e.g. `PERMISSION_DENIED`.
    pub status: String,
    /// The `ErrorInfo` reason, e.g. `SERVICE_DISABLED`, or the first
    /// `errors[].reason` of the older format.
    pub reason: String,
    pub message: String,
    activation_url: Option<String>,
    project: Option<String>,
    service: Option<String>,
}

/// Read Google's error body (anything unreadable is an empty [`ApiError`]).
pub fn parse(body: &str) -> ApiError {
    let Ok(v) = serde_json::from_str::<Value>(body) else { return ApiError::default() };
    let Some(e) = v.get("error") else { return ApiError::default() };
    let text = |p: &str| e.pointer(p).and_then(Value::as_str).map(|s| s.chars().take(2000).collect::<String>());
    let mut out = ApiError { status: text("/status").unwrap_or_default(), message: text("/message").unwrap_or_default(), ..ApiError::default() };
    let details = e.get("details").and_then(Value::as_array).cloned().unwrap_or_default();
    for d in details.iter().take(20) {
        let kind = d.get("@type").and_then(Value::as_str).unwrap_or("");
        if kind.ends_with("google.rpc.ErrorInfo") {
            if out.reason.is_empty() {
                out.reason = d.get("reason").and_then(Value::as_str).unwrap_or("").chars().take(100).collect();
            }
            let meta = |k: &str| d.pointer(&format!("/metadata/{k}")).and_then(Value::as_str).map(str::to_string);
            out.activation_url = out.activation_url.or_else(|| meta("activationUrl"));
            out.service = out.service.or_else(|| meta("service"));
            out.project = out.project.or_else(|| meta("consumer").and_then(|c| c.strip_prefix("projects/").map(str::to_string))).or_else(|| meta("containerInfo"));
        } else if kind.ends_with("google.rpc.Help") && out.activation_url.is_none() {
            out.activation_url =
                d.get("links").and_then(Value::as_array).and_then(|l| l.iter().find_map(|x| x.get("url").and_then(Value::as_str))).map(str::to_string);
        }
    }
    if out.reason.is_empty() {
        out.reason = text("/errors/0/reason").unwrap_or_default().chars().take(100).collect();
    }
    if out.activation_url.is_none() {
        out.activation_url = url_in(&out.message);
    }
    if out.project.is_none() {
        out.project = project_in(&out.message);
    }
    out.status = clean(&out.status);
    out.reason = clean(&out.reason);
    out
}

/// Only letters, digits and `_` of Google's codes (they go into logs).
fn clean(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(100).collect()
}

fn url_in(message: &str) -> Option<String> {
    message.split_whitespace().find(|w| w.starts_with("https://")).map(|w| w.trim_end_matches(['.', ',', ')', ';']).to_string())
}

/// The project number of "… in project 123456 before …".
fn project_in(message: &str) -> Option<String> {
    let mut words = message.split_whitespace();
    while let Some(w) = words.next() {
        if w == "project" {
            let n = words.next()?.trim_end_matches(['.', ',']);
            return digits(n).then(|| n.to_string());
        }
    }
    None
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.len() <= 30 && s.bytes().all(|b| b.is_ascii_digit())
}

/// An activation URL Rave links to: https, a Google Cloud console host, no
/// credentials or port.
pub fn safe_console_url(s: &str) -> Option<String> {
    if s.len() > 500 {
        return None;
    }
    let u = url::Url::parse(s).ok()?;
    let ok = u.scheme() == "https"
        && u.username().is_empty()
        && u.password().is_none()
        && u.port().is_none()
        && u.host_str().is_some_and(|h| CONSOLE_HOSTS.contains(&h));
    ok.then(|| u.to_string())
}

impl ApiError {
    /// What the refusal means (`service`: the API that was called, for the
    /// console URL built when Google's own URL is missing or not on a
    /// console host).
    pub fn refusal(&self, service: &str) -> Refusal {
        if self.reason == "SERVICE_DISABLED" {
            let built = || {
                let project = self.project.as_deref().filter(|p| digits(p))?;
                let svc = self.service.as_deref().filter(|s| [TASKS_SERVICE, CALENDAR_SERVICE, PEOPLE_SERVICE].contains(s)).unwrap_or(service);
                Some(format!("https://console.developers.google.com/apis/api/{svc}/overview?project={project}"))
            };
            if let Some(url) = self.activation_url.as_deref().and_then(safe_console_url).or_else(built) {
                return Refusal::ApiDisabled { url };
            }
            return Refusal::Other;
        }
        let scope = matches!(self.reason.as_str(), "ACCESS_TOKEN_SCOPE_INSUFFICIENT" | "insufficientPermissions")
            || self.message.contains("insufficient authentication scopes");
        if scope {
            Refusal::NeedsScope
        } else {
            Refusal::Other
        }
    }

    /// Log Google's status and reason (warn).
    pub fn log(&self, http: u16, what: &str) {
        tracing::warn!(http, status = %self.status, reason = %self.reason, what, "Google refused");
    }
}

/// The stored and logged words for an API that is not enabled (English;
/// the UI shows its own, translated, from the URL).
pub fn disabled_message(api: &str, url: &str) -> String {
    format!("{api} is not enabled in the Google Cloud project; enable it at {url}")
}

/// The URL of a message made by [`disabled_message`], checked again.
pub fn disabled_url(message: &str) -> Option<String> {
    let (_, url) = message.split_once(" is not enabled in the Google Cloud project; enable it at ")?;
    safe_console_url(url.trim())
}

#[cfg(any(test, feature = "test-support"))]
/// Google's answer when the Tasks API is off in the client's project.
pub const DISABLED_ANSWER: &str = r#"{"error":{"code":403,"message":"Google Tasks API has not been used in project 123456789012 before or it is disabled. Enable it by visiting https://console.developers.google.com/apis/api/tasks.googleapis.com/overview?project=123456789012 then retry. If you enabled this API recently, wait a few minutes for the action to propagate to our systems and retry.","status":"PERMISSION_DENIED","details":[{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":"SERVICE_DISABLED","domain":"googleapis.com","metadata":{"service":"tasks.googleapis.com","activationUrl":"https://console.developers.google.com/apis/api/tasks.googleapis.com/overview?project=123456789012","consumer":"projects/123456789012","serviceTitle":"Google Tasks API","containerInfo":"123456789012"}},{"@type":"type.googleapis.com/google.rpc.LocalizedMessage","locale":"en-US","message":"Google Tasks API has not been used in project 123456789012 before or it is disabled."},{"@type":"type.googleapis.com/google.rpc.Help","links":[{"description":"Google developers console API activation","url":"https://console.developers.google.com/apis/api/tasks.googleapis.com/overview?project=123456789012"}]}]}}"#;

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://console.developers.google.com/apis/api/tasks.googleapis.com/overview?project=123456789012";

    #[test]
    fn a_disabled_api_gives_its_activation_url() {
        let e = parse(DISABLED_ANSWER);
        assert_eq!((e.status.as_str(), e.reason.as_str()), ("PERMISSION_DENIED", "SERVICE_DISABLED"));
        assert_eq!(e.refusal(TASKS_SERVICE), Refusal::ApiDisabled { url: URL.into() });
    }

    #[test]
    fn an_activation_url_elsewhere_is_built_from_the_project_number() {
        let evil = DISABLED_ANSWER.replace("https://console.developers.google.com/apis", "https://evil.example/apis");
        assert_eq!(parse(&evil).refusal(TASKS_SERVICE), Refusal::ApiDisabled { url: URL.into() });
        let http = DISABLED_ANSWER.replace("https://console.developers", "http://console.developers");
        assert_eq!(parse(&http).refusal(TASKS_SERVICE), Refusal::ApiDisabled { url: URL.into() });
        let userinfo = DISABLED_ANSWER.replace("https://console.developers.google.com", "https://console.developers.google.com@evil.example");
        assert_eq!(parse(&userinfo).refusal(TASKS_SERVICE), Refusal::ApiDisabled { url: URL.into() });
        // The project number only from the message.
        let bare = r#"{"error":{"code":403,"status":"PERMISSION_DENIED","message":"Google Calendar API has not been used in project 42 before or it is disabled.","details":[{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":"SERVICE_DISABLED"}]}}"#;
        assert_eq!(
            parse(bare).refusal(CALENDAR_SERVICE),
            Refusal::ApiDisabled { url: "https://console.developers.google.com/apis/api/calendar-json.googleapis.com/overview?project=42".into() }
        );
        // Nothing to link to.
        let none = r#"{"error":{"status":"PERMISSION_DENIED","message":"disabled in project x","details":[{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":"SERVICE_DISABLED","metadata":{"consumer":"projects/1;rm"}}]}}"#;
        assert_eq!(parse(none).refusal(TASKS_SERVICE), Refusal::Other);
        assert!(safe_console_url("https://console.cloud.google.com/apis/library/tasks.googleapis.com?project=1").is_some());
    }

    #[test]
    fn missing_scopes_and_other_refusals() {
        let scope = r#"{"error":{"code":403,"message":"Request had insufficient authentication scopes.","status":"PERMISSION_DENIED","details":[{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":"ACCESS_TOKEN_SCOPE_INSUFFICIENT","domain":"googleapis.com","metadata":{"service":"tasks.googleapis.com","method":"x"}}]}}"#;
        assert_eq!(parse(scope).refusal(TASKS_SERVICE), Refusal::NeedsScope);
        let legacy = r#"{"error":{"code":403,"message":"Insufficient Permission","errors":[{"reason":"insufficientPermissions"}]}}"#;
        assert_eq!(parse(legacy).refusal(TASKS_SERVICE), Refusal::NeedsScope);
        let quota = r#"{"error":{"code":403,"status":"PERMISSION_DENIED","message":"no","details":[{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":"RATE_LIMIT_EXCEEDED"}]}}"#;
        assert_eq!(parse(quota).refusal(TASKS_SERVICE), Refusal::Other);
        assert_eq!(parse("<html>").refusal(TASKS_SERVICE), Refusal::Other);
        assert_eq!(parse(r#"{"error":{"status":"PERMISSION\nDENIED x"}}"#).status, "PERMISSIONDENIEDx");
    }

    #[test]
    fn the_stored_message_gives_back_its_url() {
        let m = disabled_message("Google Tasks API", URL);
        assert!(m.starts_with("Google Tasks API is not enabled in the Google Cloud project"));
        assert_eq!(disabled_url(&m).as_deref(), Some(URL));
        assert_eq!(disabled_url("Google task lists: refused (403)"), None);
        assert_eq!(disabled_url("x is not enabled in the Google Cloud project; enable it at https://evil.example/"), None);
    }
}

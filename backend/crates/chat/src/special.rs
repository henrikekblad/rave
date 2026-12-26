//! Bridge special messages: what mautrix bridges (bridgev2) mark on a
//! message, or only say in its text, that a client shows other than as text.
//! See docs/design/matrix-chat.md §17.15.
//!
//! Content markers come first:
//!
//! - `com.beeper.per_message_profile {id, displayname, avatar_url,
//!   has_fallback}`: a Slack bot or webhook, WhatsApp's Meta AI: shown as the
//!   sender; with `has_fallback` the bridge's "Name: " before the text (and
//!   `<strong data-mx-profile-fallback>` in the HTML) goes.
//! - `com.beeper.action_message {type, call_type?}`: `call` (a call on the
//!   network), else a system line (`disappearing_timer`,
//!   `message_history_notice`, `call_scheduled`, anything newer).
//! - `com.beeper.dont_render_edited`: no "(edited)".
//! - `com.beeper.disappearing_timer` on a message in a disappearing chat.
//! - `fi.mau.whatsapp.undecryptable`: WhatsApp's "waiting for this message"
//!   (or a view-once message, a restricted chat).
//! - `fi.mau.unsupported`, `com.beeper.view_limited`, `fi.mau.signal.payment`,
//!   `fi.mau.signal.gift_badge`, `fi.mau.signal.contact`.
//! - `org.matrix.msc3381.poll.start` in an `m.room.message` (bridges without
//!   extensible-event polls keep it next to the text fallback).
//!
//! Text only where the bridges set no marker (exact sentences from their
//! source, [`bridged_notice`]): Signal's "Call ended" and Telegram's call
//! notices, disappearing-timer notices, pins, payments (WhatsApp), safety
//! number / security code changes; and the WhatsApp texts for unsupported and
//! view-once messages and its "↷ Forwarded" line.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Value};

/// A message's own sender profile (`com.beeper.per_message_profile`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Profile {
    pub id: String,
    pub name: Option<String>,
    /// `mxc://` URI.
    pub avatar: Option<String>,
}

/// Longest profile name or id kept, in bytes.
const MAX_PROFILE: usize = 256;

/// The message's per-message profile, if it has one with an id or a name.
pub fn profile(content: &Value) -> Option<Profile> {
    let p = &content["com.beeper.per_message_profile"];
    if !p.is_object() {
        return None;
    }
    let text = |v: &Value| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| crate::rooms::cap(s, MAX_PROFILE));
    let name = text(&p["displayname"]);
    let id = text(&p["id"]).or_else(|| name.clone())?;
    let avatar = p["avatar_url"].as_str().filter(|u| u.starts_with("mxc://")).map(str::to_string);
    Some(Profile { id, name, avatar })
}

impl Profile {
    pub fn to_json(&self) -> Value {
        json!({ "id": self.id, "name": self.name })
    }
}

/// The bridge's profile fallback (mautrix-go `HTMLProfileFallbackRegex`; the
/// SDK may have dropped the attribute while sanitizing).
static PROFILE_FALLBACK_HTML: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^\s*<strong(?:\s+data-mx-profile-fallback(?:="[^"]*")?)?\s*>([^<]+): </strong\s*>"#).expect("valid regex"));

/// Takes the "Name: " the bridge put before the text off `body` and the
/// `<strong data-mx-profile-fallback>Name: </strong>` off `formatted`.
pub fn strip_profile_fallback(name: &str, body: &mut Option<String>, formatted: &mut Option<String>) {
    let prefix = format!("{name}: ");
    if let Some(b) = body.as_mut()
        && let Some(rest) = b.strip_prefix(&prefix)
    {
        *b = rest.to_string();
    }
    if let Some(f) = formatted.as_mut()
        && let Some(m) = PROFILE_FALLBACK_HTML.captures(f)
        && html_unescape(&m[1]) == name
    {
        *f = f[m[0].len()..].to_string();
    }
}

fn html_unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&#x27;", "'").replace("&amp;", "&")
}

/// WhatsApp's forwarded line (mautrix-whatsapp `from-whatsapp.go`).
const FORWARDED_TEXT: &str = "↷ Forwarded";
static FORWARDED_HTML: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*<p(?:\s+data-mx-forwarded-notice(?:=\x22[^\x22]*\x22)?)?\s*>\s*<em>↷ Forwarded</em>\s*</p>").expect("valid regex"));

/// Takes WhatsApp's "↷ Forwarded" line off the text; whether there was one.
pub fn strip_forwarded(body: &mut Option<String>, formatted: &mut Option<String>) -> bool {
    let Some(b) = body.as_mut() else { return false };
    let rest = if b == FORWARDED_TEXT {
        String::new()
    } else if let Some(rest) = b.strip_prefix(FORWARDED_TEXT).and_then(|r| r.strip_prefix("\n\n")) {
        rest.to_string()
    } else {
        return false;
    };
    *b = rest;
    if let Some(f) = formatted.as_mut()
        && let Some(m) = FORWARDED_HTML.find(f)
    {
        *f = f[m.end()..].to_string();
    }
    if formatted.as_deref().is_some_and(|f| f.trim().is_empty()) {
        *formatted = None;
    }
    true
}

/// The icon of a system line for a `com.beeper.action_message` type other
/// than `call`: `timer`, `history`, `calendar` or `info` (an unknown type).
pub fn action_icon(action: &str) -> &'static str {
    match action {
        "disappearing_timer" => "timer",
        "message_history_notice" => "history",
        "call_scheduled" => "calendar",
        _ => "info",
    }
}

/// Whether a call notice says the call was missed (missed, unanswered,
/// rejected, declined).
pub fn call_missed(body: Option<&str>) -> bool {
    static MISSED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(missed|unanswered|rejected|declined|no answer)\b").expect("valid regex"));
    body.is_some_and(|b| MISSED.is_match(b))
}

/// Whether a message shows as a bridge's notice of a call that was not
/// missed (an incoming call, one that ended): it stays in the timeline but
/// does not make the chat unread or notify, since the bridges send nothing
/// when the call is answered on the phone. A missed or rejected call
/// ([`call_missed`]) still does. For messages only: Matrix's own call events
/// are left to the push rules.
pub fn quiet_call(shown: &crate::rooms::Shown) -> bool {
    shown.kind == "call" && !shown.call_missed
}

/// What a WhatsApp undecryptable notice (`fi.mau.whatsapp.undecryptable`)
/// is: `waiting` (decryption failed, the phone will send it again),
/// `view_once`, or `unsupported` (a restricted chat, a Meta AI message:
/// only on the phone).
pub fn undecryptable_kind(body: Option<&str>) -> &'static str {
    let b = body.unwrap_or_default();
    if b.starts_with("Decrypting message from WhatsApp failed") || b.is_empty() {
        "waiting"
    } else if view_once_text(b) {
        "view_once"
    } else {
        "unsupported"
    }
}

/// The bridges' texts for a message type they do not carry.
pub fn unsupported_text(body: &str) -> bool {
    matches!(body, "Unknown message type, please view it on the WhatsApp app" | "The bridge does not support this message type yet.")
}

/// The bridges' texts for a view-once message.
pub fn view_once_text(body: &str) -> bool {
    matches!(
        body,
        "You received a view once message. For added privacy, you can only open it on the WhatsApp app."
            | "You sent a view once message from another device."
            | "This is a view-once message. It will disappear in 5 minutes."
    )
}

/// Longest poll question or option, in bytes; most options kept.
const MAX_POLL_TEXT: usize = 1024;
const MAX_POLL_OPTIONS: usize = 50;

/// A poll's question and options from its `org.matrix.msc3381.poll.start`
/// content: `{question, options: [{id, text}], max_selections, disclosed}`.
pub fn poll(content: &Value) -> Option<Value> {
    let p = &content["org.matrix.msc3381.poll.start"];
    if !p.is_object() {
        return None;
    }
    let text = |v: &Value| -> Option<String> {
        let t = v["org.matrix.msc1767.text"].as_str().or_else(|| v["body"].as_str()).or_else(|| {
            v["org.matrix.msc1767.text"]
                .as_array()
                .and_then(|a| a.iter().find(|x| x["mimetype"].as_str().is_none_or(|m| m == "text/plain")))
                .and_then(|x| x["body"].as_str())
        })?;
        let t = t.trim();
        (!t.is_empty()).then(|| crate::rooms::cap(t, MAX_POLL_TEXT))
    };
    let question = text(&p["question"]);
    let options: Vec<Value> = p["answers"]
        .as_array()
        .map(|a| {
            a.iter()
                .take(MAX_POLL_OPTIONS)
                .filter_map(|o| Some(json!({ "id": o["id"].as_str().unwrap_or_default(), "text": text(o)? })))
                .collect()
        })
        .unwrap_or_default();
    if question.is_none() && options.is_empty() {
        return None;
    }
    let max = p["max_selections"].as_u64().filter(|n| *n > 0).unwrap_or(1);
    Some(json!({
        "question": question,
        "options": options,
        "max_selections": max,
        "disclosed": p["kind"].as_str() != Some("org.matrix.msc3381.poll.undisclosed"),
    }))
}

/// Whether a file message is a contact card (a vCard): Signal's
/// `fi.mau.signal.contact`, or by its type or name (WhatsApp).
pub fn is_contact(content: &Value, filename: Option<&str>) -> bool {
    if content["msgtype"] != "m.file" {
        return false;
    }
    if content["fi.mau.signal.contact"].is_object() {
        return true;
    }
    let mime = content["info"]["mimetype"].as_str().unwrap_or_default().to_ascii_lowercase();
    if matches!(mime.split(';').next().unwrap_or_default().trim(), "text/vcard" | "text/x-vcard" | "text/vcf" | "text/directory") {
        return true;
    }
    filename.is_some_and(|f| f.to_ascii_lowercase().ends_with(".vcf"))
}

/// Telegram's call notices (mautrix-telegram `tomatrix.go`).
static TELEGRAM_CALL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(Video call|Call) (missed|disconnected|ended|rejected)(?: \([^)]*\))?$").expect("valid regex"));
static SECURITY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(Your safety number with .+ has changed\.|Your security code with .+ changed\.)$").expect("valid regex")
});

/// What a bridge's notice is when only its text says so: `Some(("call",
/// call_type, missed))` or `Some(("system", icon, false))`, else `None`.
/// Only for an `m.notice` (WhatsApp payments: `m.text` with its exact
/// sentence) in a room bridged to a network.
pub fn notice_kind(msgtype: &str, body: &str) -> Option<(&'static str, Option<&'static str>, bool)> {
    if msgtype == "m.text" {
        const PAYMENTS: [&str; 5] =
            ["Sent a payment", "Requested a payment", "Declined a payment request", "Cancelled a payment request", "Invited you to set up WhatsApp payments"];
        let first = body.split("\n\n").next().unwrap_or_default();
        if first.ends_with(". Open WhatsApp to see the details.") && PAYMENTS.iter().any(|p| first.starts_with(p)) {
            return Some(("system", Some("payment"), false));
        }
        return None;
    }
    if msgtype != "m.notice" {
        return None;
    }
    match body {
        "Incoming call" | "Call ended" => return Some(("call", None, false)),
        "Pinned a message" | "Unpinned a message" | "Kept a message" | "Unkept a message" => return Some(("system", Some("pin"), false)),
        "Turned off disappearing messages" => return Some(("system", Some("timer"), false)),
        _ => {}
    }
    if let Some(c) = TELEGRAM_CALL.captures(body) {
        let video = (&c[1] == "Video call").then_some("video");
        return Some(("call", video, matches!(&c[2], "missed" | "rejected")));
    }
    if body.starts_with("Set the disappearing message timer to ")
        || body.starts_with("Automatically turned off disappearing messages")
        || body.starts_with("Automatically enabled disappearing message timer")
    {
        return Some(("system", Some("timer"), false));
    }
    if SECURITY.is_match(body) {
        return Some(("system", Some("security"), false));
    }
    None
}

/// A shown message in a room bridged to a network, with what only its text
/// says (see [`notice_kind`]). A call only when `from_bridge`: the sender is
/// the bridge's bot or one of its ghosts
/// ([`crate::rooms::RoomMeta::bridge_voice`]); a call notice neither
/// notifies nor counts as unread, so a Matrix user in the room cannot make
/// their message one by its text.
pub fn bridged_notice(mut shown: crate::rooms::Shown, from_bridge: bool) -> crate::rooms::Shown {
    if shown.kind != "message" {
        return shown;
    }
    let (Some(msgtype), Some(body)) = (shown.msgtype.as_deref(), shown.body.as_deref()) else { return shown };
    match notice_kind(msgtype, body) {
        Some(("call", ..)) if !from_bridge => {}
        Some(("call", call_type, missed)) => {
            shown.kind = "call";
            shown.call_type = call_type.map(str::to_string);
            shown.call_missed = missed;
            shown.formatted = None;
        }
        Some((kind, icon, _)) => {
            shown.kind = kind;
            shown.system = icon;
            shown.formatted = None;
        }
        None => {}
    }
    shown
}

/// Removes attachment keys from an event's JSON (`file.key`,
/// `info.thumbnail_file.key`, ...): the event's source is shown without them.
pub fn without_keys(v: &mut Value) {
    match v {
        Value::Object(map) => {
            for (k, child) in map.iter_mut() {
                if k == "key" && child.get("k").is_some() {
                    child["k"] = json!("…");
                } else {
                    without_keys(child);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(without_keys),
        _ => {}
    }
}

/// Whether a content key is a bridge marker (`com.beeper.*`, `fi.mau.*`).
pub fn is_marker(key: &str) -> bool {
    key.starts_with("com.beeper.") || key.starts_with("fi.mau.")
}

/// Takes the bridge markers off `content` (and its edit's `m.new_content`):
/// for messages whose sender is no bridge, which must not pass for a call,
/// a system line or someone else's name and picture.
pub fn strip_markers(content: &mut Value) {
    if let Some(c) = content.as_object_mut() {
        c.retain(|k, _| !is_marker(k));
        if let Some(new) = c.get_mut("m.new_content").and_then(Value::as_object_mut) {
            new.retain(|k, _| !is_marker(k));
        }
    }
}

/// Adds the raw content's fields the SDK's message type does not keep
/// (bridge markers) to `content`; not the text (the SDK's is without the
/// reply fallback), relations, edits or mentions.
pub fn add_raw_fields(content: &mut Value, raw: &Value) {
    let (Some(c), Some(r)) = (content.as_object_mut(), raw.as_object()) else { return };
    for (k, v) in r {
        if matches!(k.as_str(), "body" | "format" | "formatted_body" | "m.relates_to" | "m.new_content" | "m.mentions") || c.contains_key(k) {
            continue;
        }
        c.insert(k.clone(), v.clone());
    }
}

/// The content whose markers count for a timeline message: the latest edit's
/// `m.new_content` when it has been edited (the waiting notice WhatsApp
/// replaces keeps nothing of its marker), with the original's profile and
/// timer; else the original content.
pub fn marker_content(original: &Value, latest: &Value) -> Value {
    let new = &latest["content"]["m.new_content"];
    if latest["content"]["m.relates_to"]["rel_type"] != "m.replace" || !new.is_object() {
        return original["content"].clone();
    }
    let mut c = new.clone();
    for k in ["com.beeper.per_message_profile", "com.beeper.disappearing_timer"] {
        if c.get(k).is_none() && original["content"].get(k).is_some() {
            c[k] = original["content"][k].clone();
        }
    }
    c
}

/// Whether the latest edit says not to show "(edited)".
pub fn hide_edited(latest: &Value) -> bool {
    let c = &latest["content"];
    c["m.relates_to"]["rel_type"] == "m.replace" && (c["com.beeper.dont_render_edited"] == true || c["m.new_content"]["com.beeper.dont_render_edited"] == true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_and_its_fallback() {
        let c = json!({"com.beeper.per_message_profile": {"id": "B01", "displayname": "Deploy bot", "avatar_url": "mxc://example.com/abc", "has_fallback": true}});
        let mut stripped = json!({"msgtype": "m.text", "body": "hi", "com.beeper.per_message_profile": {"id": "x"}, "fi.mau.whatsapp.undecryptable": true,
            "com.beeper.action_message": {"type": "call"}, "m.new_content": {"body": "hi", "com.beeper.per_message_profile": {"id": "x"}}});
        strip_markers(&mut stripped);
        assert_eq!(stripped, json!({"msgtype": "m.text", "body": "hi", "m.new_content": {"body": "hi"}}));
        let p = profile(&c).unwrap();
        assert_eq!((p.id.as_str(), p.name.as_deref(), p.avatar.as_deref()), ("B01", Some("Deploy bot"), Some("mxc://example.com/abc")));
        let mut body = Some("Deploy bot: build 12 passed".to_string());
        let mut html = Some("<strong data-mx-profile-fallback>Deploy bot: </strong>build <b>12</b> passed".to_string());
        strip_profile_fallback("Deploy bot", &mut body, &mut html);
        assert_eq!(body.as_deref(), Some("build 12 passed"));
        assert_eq!(html.as_deref(), Some("build <b>12</b> passed"));
        // The SDK's sanitizer may drop the attribute.
        let mut html = Some("<strong>A &amp; B: </strong>hi".to_string());
        strip_profile_fallback("A & B", &mut None, &mut html);
        assert_eq!(html.as_deref(), Some("hi"));
        // Someone else's name in bold stays.
        let mut html = Some("<strong>Other: </strong>hi".to_string());
        strip_profile_fallback("Deploy bot", &mut None, &mut html);
        assert_eq!(html.as_deref(), Some("<strong>Other: </strong>hi"));
        assert_eq!(profile(&json!({"com.beeper.per_message_profile": {"avatar_url": "x"}})), None);
        assert_eq!(profile(&json!({"com.beeper.per_message_profile": {"id": "x", "avatar_url": "https://example.com/a.png"}})).unwrap().avatar, None);
    }

    #[test]
    fn forwarded_line() {
        let mut body = Some("↷ Forwarded\n\nhello".to_string());
        let mut html = Some("<p data-mx-forwarded-notice><em>↷ Forwarded</em></p>hello <b>you</b>".to_string());
        assert!(strip_forwarded(&mut body, &mut html));
        assert_eq!((body.as_deref(), html.as_deref()), (Some("hello"), Some("hello <b>you</b>")));
        let mut body = Some("↷ Forwarded".to_string());
        let mut html = Some("<p><em>↷ Forwarded</em></p>".to_string());
        assert!(strip_forwarded(&mut body, &mut html));
        assert_eq!((body.as_deref(), html), (Some(""), None));
        let mut body = Some("↷ Forwarded is a word".to_string());
        assert!(!strip_forwarded(&mut body, &mut None));
    }

    #[test]
    fn polls_from_msc3381() {
        let c = json!({"org.matrix.msc3381.poll.start": {
            "kind": "org.matrix.msc3381.poll.disclosed", "max_selections": 2,
            "question": {"org.matrix.msc1767.text": "Lunch?"},
            "answers": [{"id": "a", "org.matrix.msc1767.text": "Pizza"}, {"id": "b", "org.matrix.msc1767.text": [{"mimetype": "text/plain", "body": "Soup"}]}, {"id": "c"}]
        }});
        let p = poll(&c).unwrap();
        assert_eq!(p["question"], "Lunch?");
        assert_eq!(p["options"], json!([{"id": "a", "text": "Pizza"}, {"id": "b", "text": "Soup"}]));
        assert_eq!((p["max_selections"].as_u64(), p["disclosed"].as_bool()), (Some(2), Some(true)));
        assert_eq!(poll(&json!({"body": "x"})), None);
    }

    #[test]
    fn notices_only_their_text_marks() {
        assert_eq!(notice_kind("m.notice", "Call ended"), Some(("call", None, false)));
        assert_eq!(notice_kind("m.notice", "Incoming call"), Some(("call", None, false)));
        assert_eq!(notice_kind("m.notice", "Call missed"), Some(("call", None, true)));
        assert_eq!(notice_kind("m.notice", "Video call rejected"), Some(("call", Some("video"), true)));
        assert_eq!(notice_kind("m.notice", "Call ended (2 minutes 3 seconds)"), Some(("call", None, false)));
        assert_eq!(notice_kind("m.text", "Call ended"), None, "someone writing it");
        assert_eq!(notice_kind("m.notice", "Call ended, see you"), None);
        assert_eq!(notice_kind("m.notice", "Set the disappearing message timer to 1 week"), Some(("system", Some("timer"), false)));
        assert_eq!(notice_kind("m.notice", "Turned off disappearing messages"), Some(("system", Some("timer"), false)));
        assert_eq!(notice_kind("m.notice", "Pinned a message"), Some(("system", Some("pin"), false)));
        assert_eq!(notice_kind("m.notice", "Your safety number with Anna has changed."), Some(("system", Some("security"), false)));
        assert_eq!(notice_kind("m.notice", "Your security code with Bob (device #2) changed."), Some(("system", Some("security"), false)));
        assert_eq!(
            notice_kind("m.text", "Requested a payment of 10 EUR. Open WhatsApp to see the details.\n\nfor lunch"),
            Some(("system", Some("payment"), false))
        );
        assert_eq!(notice_kind("m.text", "Sent a payment"), None);
    }

    #[test]
    fn call_missed_words() {
        assert!(call_missed(Some("Missed voice call")));
        assert!(call_missed(Some("Call rejected")));
        assert!(!call_missed(Some("Incoming video call. Use the WhatsApp app to answer.")));
        assert!(!call_missed(None));
    }

    #[test]
    fn calls_not_missed_are_quiet() {
        let shown = |c: Value| crate::rooms::message_shown(&c).unwrap();
        let incoming = shown(json!({"msgtype": "m.text", "body": "Incoming call. Use the WhatsApp app to answer.", "com.beeper.action_message": {"type": "call"}}));
        assert!(quiet_call(&incoming), "no push, not unread");
        let missed = shown(json!({"msgtype": "m.notice", "body": "Missed video call", "com.beeper.action_message": {"type": "call", "call_type": "video"}}));
        assert!(!quiet_call(&missed), "a missed call notifies");
        assert!(!quiet_call(&bridged_notice(shown(json!({"msgtype": "m.notice", "body": "Call rejected"})), true)));
        assert!(quiet_call(&bridged_notice(shown(json!({"msgtype": "m.notice", "body": "Call ended (2 minutes 3 seconds)"})), true)));
        // The same text from someone who is not the bridge is the message it says.
        for body in ["Incoming call", "Call ended", "Call ended (2 minutes 3 seconds)"] {
            let from_other = bridged_notice(shown(json!({"msgtype": "m.notice", "body": body})), false);
            assert_eq!(from_other.kind, "message", "{body}");
            assert!(!quiet_call(&from_other), "{body}");
        }
        // What is no call still shows from anyone (it does not hold a push back).
        assert_eq!(bridged_notice(shown(json!({"msgtype": "m.notice", "body": "Pinned a message"})), false).kind, "system");
        assert!(!quiet_call(&shown(json!({"msgtype": "m.text", "body": "Incoming call"}))), "a message");
    }

    #[test]
    fn undecryptable_and_unsupported() {
        assert_eq!(undecryptable_kind(Some("Decrypting message from WhatsApp failed, waiting for sender to re-send... (x)")), "waiting");
        assert_eq!(undecryptable_kind(Some("You sent a view once message from another device.")), "view_once");
        assert_eq!(undecryptable_kind(Some("This Meta AI message can only be viewed in WhatsApp on your phone.")), "unsupported");
        assert!(unsupported_text("Unknown message type, please view it on the WhatsApp app"));
        assert!(!unsupported_text("Unknown message type"));
    }

    #[test]
    fn contacts_by_marker_type_or_name() {
        assert!(is_contact(&json!({"msgtype": "m.file", "info": {"mimetype": "text/vcard"}}), Some("Anna.vcf")));
        assert!(is_contact(&json!({"msgtype": "m.file", "fi.mau.signal.contact": {}}), Some("contact")));
        assert!(is_contact(&json!({"msgtype": "m.file"}), Some("Bob.VCF")));
        assert!(!is_contact(&json!({"msgtype": "m.file", "info": {"mimetype": "application/pdf"}}), Some("a.pdf")));
        assert!(!is_contact(&json!({"msgtype": "m.image", "info": {"mimetype": "text/vcard"}}), None));
    }

    #[test]
    fn edits_bring_their_own_markers() {
        let original = json!({"content": {"body": "waiting", "fi.mau.whatsapp.undecryptable": true, "com.beeper.per_message_profile": {"id": "p"}}});
        let edit = json!({"content": {"m.relates_to": {"rel_type": "m.replace", "event_id": "$a"}, "com.beeper.dont_render_edited": true, "m.new_content": {"msgtype": "m.text", "body": "hello"}}});
        let c = marker_content(&original, &edit);
        assert_eq!(c["fi.mau.whatsapp.undecryptable"], Value::Null);
        assert_eq!(c["com.beeper.per_message_profile"]["id"], "p");
        assert!(hide_edited(&edit));
        assert!(!hide_edited(&original));
        assert_eq!(marker_content(&original, &original)["fi.mau.whatsapp.undecryptable"], true);
    }

    #[test]
    fn source_without_attachment_keys() {
        let mut v = json!({"content": {"file": {"url": "mxc://a/b", "key": {"k": "secret", "alg": "A256CTR"}}, "info": {"thumbnail_file": {"key": {"k": "s2"}}}}});
        without_keys(&mut v);
        assert_eq!(v["content"]["file"]["key"]["k"], "…");
        assert_eq!(v["content"]["file"]["key"]["alg"], "A256CTR");
        assert_eq!(v["content"]["info"]["thumbnail_file"]["key"]["k"], "…");
    }
}

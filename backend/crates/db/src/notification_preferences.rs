use std::fmt;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::DbError;

/// Why reading or changing the notification settings failed.
#[derive(Debug)]
pub enum NotifyPrefsError {
    /// A value that is not allowed: the field (for the translated message) and what was wrong.
    Invalid { field: &'static str, message: String },
    /// Reading or writing the database failed.
    Db(DbError),
}

impl NotifyPrefsError {
    fn invalid(field: &'static str, value: impl fmt::Display) -> Self {
        NotifyPrefsError::Invalid { field, message: format!("Invalid {field}: {value}") }
    }
}

impl fmt::Display for NotifyPrefsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NotifyPrefsError::Invalid { message, .. } => f.write_str(message),
            NotifyPrefsError::Db(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for NotifyPrefsError {}

impl From<rusqlite::Error> for NotifyPrefsError {
    fn from(e: rusqlite::Error) -> Self {
        NotifyPrefsError::Db(DbError::from(e).context("Notification settings"))
    }
}

impl From<DbError> for NotifyPrefsError {
    fn from(e: DbError) -> Self {
        NotifyPrefsError::Db(e)
    }
}

/// For callers whose own errors are text.
impl From<NotifyPrefsError> for String {
    fn from(e: NotifyPrefsError) -> Self {
        e.to_string()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct NotificationPreferences {
    pub enabled: bool,
    pub sound: bool,
    pub folders: Vec<String>,
    pub updated_at: String,
    /// Chat messages notify (Settings → Chat; `enabled` is mail's). In `user_meta`.
    pub chat_enabled: bool,
    /// Networks whose chats do not notify (`whatsapp`, `signal`, `matrix`
    /// for rooms not bridged). In `user_meta`.
    pub chat_muted_networks: Vec<String>,
    /// Network logins whose chats do not notify (two Slack workspaces, two
    /// WhatsApp numbers): `<network>:<login id>`, lower case. In `user_meta`.
    pub chat_muted_logins: Vec<String>,
    /// Pictures in notifications: the sender's avatar and a chat picture's
    /// thumbnail (`crate::push_images`). On unless turned off. In `user_meta`.
    pub pictures: bool,
    /// The phone app shows mail from a contact with a photo as a
    /// conversation (the sender's photo, like a chat). On unless turned off;
    /// needs `pictures`. In `user_meta`.
    pub mail_conversations: bool,
    /// Calendar and task reminders notify (`notify.reminders`). Until the
    /// user sets it, as mail's `enabled`, which used to gate them.
    pub reminders_enabled: bool,
    /// Shared boards notify (`notify.boards`; each board's level apart).
    /// Until set, as `enabled`.
    pub boards_enabled: bool,
    /// Notices about the account (new access, a token ending, a webhook
    /// turned off) notify (`notify.notices`). Until set, as `enabled`. The
    /// Activity entry is written either way.
    pub notices_enabled: bool,
    /// Do not disturb (`notify.dnd`): off until set.
    pub dnd: Dnd,
    /// Do not disturb was ever saved here (a browser brings its old local
    /// quiet hours over only when not).
    pub dnd_saved: bool,
}

impl Default for NotificationPreferences {
    /// A user who never changed anything: everything on, with sound, the inbox.
    fn default() -> Self {
        NotificationPreferences {
            enabled: true,
            sound: true,
            folders: vec!["INBOX".to_string()],
            updated_at: String::new(),
            chat_enabled: true,
            chat_muted_networks: Vec::new(),
            chat_muted_logins: Vec::new(),
            pictures: true,
            mail_conversations: true,
            reminders_enabled: true,
            boards_enabled: true,
            notices_enabled: true,
            dnd: Dnd::default(),
            dnd_saved: false,
        }
    }
}

/// What a push is about, for its switch ([`NotificationPreferences::kind_on`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// New mail, snoozed mail back, follow-up reminders.
    Mail,
    /// Chat messages (feature `matrix`).
    #[cfg_attr(not(feature = "matrix"), allow(dead_code))]
    Chat,
    /// Calendar and task reminders, also chat's "Remind me about this".
    Reminder,
    Board,
    /// About the account: new access, a token ending, a webhook turned off.
    Notice,
}

/// Do not disturb: no notifications on any device between `start` and `end`
/// (local "HH:MM"; overnight when `start` is later than `end`), in the
/// calendar's time zone, else `tz` (the browser's when it was saved), else
/// UTC; and, whether that is on or not, until `until` ("Mute everything for
/// a while").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dnd {
    pub on: bool,
    pub start: String,
    pub end: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tz: Option<String>,
    /// Quiet until then (Unix ms), on top of the window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
}

impl Default for Dnd {
    fn default() -> Self {
        Dnd { on: false, start: "22:00".to_string(), end: "08:00".to_string(), tz: None, until: None }
    }
}

/// The furthest ahead "Mute everything for a while" may reach.
const MAX_UNTIL_MS: i64 = 8 * 24 * 3_600_000;

/// "HH:MM" (24 h) as minutes after midnight.
fn minutes(hhmm: &str) -> Option<u32> {
    let (h, m) = hhmm.split_once(':')?;
    if h.len() != 2 || m.len() != 2 {
        return None;
    }
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

impl Dnd {
    /// Whether `minute` (after local midnight) is in the window. A window
    /// that starts where it ends is empty.
    pub fn covers(&self, minute: u32) -> bool {
        let (Some(start), Some(end)) = (minutes(&self.start), minutes(&self.end)) else { return false };
        if !self.on || start == end {
            return false;
        }
        if start > end { minute >= start || minute < end } else { minute >= start && minute < end }
    }

    /// Whether it is quiet at `now`, read in `calendar_tz` (the calendar's
    /// saved zone) when known, else in the zone saved with the window, else UTC.
    pub fn quiet_at(&self, calendar_tz: Option<&str>, now: chrono::DateTime<chrono::Utc>) -> bool {
        use chrono::Timelike;
        if self.until.is_some_and(|u| now.timestamp_millis() < u) {
            return true;
        }
        if !self.on {
            return false;
        }
        let tz = calendar_tz.or(self.tz.as_deref()).and_then(|z| z.parse::<chrono_tz::Tz>().ok());
        let local = match tz {
            Some(tz) => now.with_timezone(&tz).time(),
            None => now.time(),
        };
        self.covers(local.hour() * 60 + local.minute())
    }
}

/// A change to Do not disturb: only the parts given change.
#[derive(Debug, Default, Clone, Deserialize)]
pub struct DndChange {
    pub on: Option<bool>,
    pub start: Option<String>,
    pub end: Option<String>,
    /// The browser's time zone (`Intl…timeZone`); one that is not known is left out.
    pub tz: Option<String>,
    /// Mute everything until then (Unix ms, at most 8 days ahead); 0 or a
    /// time gone by ends it.
    pub until: Option<i64>,
}

#[derive(Debug, Default, Deserialize)]
pub struct UpdateNotificationPreferences {
    pub enabled: Option<bool>,
    pub sound: Option<bool>,
    pub folders: Option<Vec<String>>,
    #[serde(default)]
    pub chat_enabled: Option<bool>,
    #[serde(default)]
    pub chat_muted_networks: Option<Vec<String>>,
    #[serde(default)]
    pub chat_muted_logins: Option<Vec<String>>,
    #[serde(default)]
    pub pictures: Option<bool>,
    #[serde(default)]
    pub mail_conversations: Option<bool>,
    #[serde(default)]
    pub reminders_enabled: Option<bool>,
    #[serde(default)]
    pub boards_enabled: Option<bool>,
    #[serde(default)]
    pub notices_enabled: Option<bool>,
    #[serde(default)]
    pub dnd: Option<DndChange>,
}

const META_CHAT_ENABLED: &str = "notify.chat";
const META_CHAT_MUTED_NETWORKS: &str = "notify.chat_muted_networks";
/// Most networks in `chat_muted_networks`, and longest name.
const MAX_MUTED_NETWORKS: usize = 32;
const MAX_NETWORK_LEN: usize = 64;
const META_CHAT_MUTED_LOGINS: &str = "notify.chat_muted_logins";
const META_PICTURES: &str = "notify.pictures";
const META_MAIL_CONVERSATIONS: &str = "notify.mail_conversations";
const META_REMINDERS: &str = "notify.reminders";
const META_BOARDS: &str = "notify.boards";
const META_NOTICES: &str = "notify.notices";
const META_DND: &str = "notify.dnd";
/// Most logins in `chat_muted_logins`, and longest key.
const MAX_MUTED_LOGINS: usize = 64;
const MAX_LOGIN_LEN: usize = 200;

fn meta_get(conn: &Connection, key: &str) -> Result<Option<String>, NotifyPrefsError> {
    match conn.query_row("SELECT value FROM user_meta WHERE key = ?1", [key], |r| r.get::<_, String>(0)) {
        Ok(v) => Ok(Some(v)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn meta_set(conn: &Connection, key: &str, value: &str) -> Result<(), NotifyPrefsError> {
    conn.execute("INSERT OR REPLACE INTO user_meta (key, value) VALUES (?1, ?2)", [key, value])?;
    Ok(())
}

/// The settings kept in `user_meta`: chat on unless turned off, no network
/// muted; reminders, boards and notices as mail's `enabled` until set; Do not
/// disturb off.
fn meta_prefs(conn: &Connection, prefs: &mut NotificationPreferences) -> Result<(), NotifyPrefsError> {
    prefs.chat_enabled = meta_get(conn, META_CHAT_ENABLED)?.is_none_or(|v| v != "0");
    prefs.chat_muted_networks = meta_get(conn, META_CHAT_MUTED_NETWORKS)?
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default();
    prefs.chat_muted_logins = meta_get(conn, META_CHAT_MUTED_LOGINS)?
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default();
    prefs.pictures = meta_get(conn, META_PICTURES)?.is_none_or(|v| v != "0");
    prefs.mail_conversations = meta_get(conn, META_MAIL_CONVERSATIONS)?.is_none_or(|v| v != "0");
    // Mail's switch used to gate these: until one is set, it follows that.
    let switch = |key: &str| -> Result<bool, NotifyPrefsError> { Ok(meta_get(conn, key)?.map_or(prefs.enabled, |v| v != "0")) };
    prefs.reminders_enabled = switch(META_REMINDERS)?;
    prefs.boards_enabled = switch(META_BOARDS)?;
    prefs.notices_enabled = switch(META_NOTICES)?;
    let dnd = meta_get(conn, META_DND)?;
    prefs.dnd_saved = dnd.is_some();
    prefs.dnd = dnd.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    Ok(())
}

/// Do not disturb with `change` applied: times checked, an unknown zone left out.
fn changed_dnd(mut dnd: Dnd, change: &DndChange) -> Result<Dnd, NotifyPrefsError> {
    if let Some(on) = change.on {
        dnd.on = on;
    }
    for (field, value, into) in [("dnd.start", &change.start, &mut dnd.start), ("dnd.end", &change.end, &mut dnd.end)] {
        if let Some(v) = value {
            let v = v.trim();
            if minutes(v).is_none() {
                return Err(NotifyPrefsError::invalid(field, v));
            }
            *into = v.to_string();
        }
    }
    if let Some(tz) = valid_time_zone(change.tz.as_deref()) {
        dnd.tz = Some(tz);
    }
    if let Some(until) = change.until {
        let now = chrono::Utc::now().timestamp_millis();
        if until > now + MAX_UNTIL_MS {
            return Err(NotifyPrefsError::invalid("dnd.until", until));
        }
        dnd.until = (until > now).then_some(until);
    }
    Ok(dnd)
}

/// Login keys (`whatsapp:46700000000`): a network id, `:`, the bridge's
/// login id; lower case, de-duplicated, sorted.
fn clean_logins(logins: &[String]) -> Result<Vec<String>, NotifyPrefsError> {
    let mut out: Vec<String> = Vec::new();
    for l in logins {
        let l = l.trim().to_lowercase();
        let ok = l.len() <= MAX_LOGIN_LEN
            && l.split_once(':').is_some_and(|(net, id)| {
                !net.is_empty() && !id.is_empty() && net.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            })
            && l.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':' | '+' | '@' | '='));
        if !ok {
            return Err(NotifyPrefsError::invalid("chat_muted_logins", l));
        }
        if !out.contains(&l) {
            out.push(l);
        }
    }
    if out.len() > MAX_MUTED_LOGINS {
        return Err(NotifyPrefsError::invalid("chat_muted_logins", "too many"));
    }
    out.sort();
    Ok(out)
}

/// Network ids as the bridges give them: lower case, de-duplicated, sorted.
fn clean_networks(networks: &[String]) -> Result<Vec<String>, NotifyPrefsError> {
    let mut out: Vec<String> = Vec::new();
    for n in networks {
        let n = n.trim().to_lowercase();
        if n.is_empty() || n.len() > MAX_NETWORK_LEN || !n.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) {
            return Err(NotifyPrefsError::invalid("chat_muted_networks", n));
        }
        if !out.contains(&n) {
            out.push(n);
        }
    }
    if out.len() > MAX_MUTED_NETWORKS {
        return Err(NotifyPrefsError::invalid("chat_muted_networks", "too many"));
    }
    out.sort();
    Ok(out)
}

impl NotificationPreferences {
    /// Whether pushes of `kind` are on (chat's networks and logins, and
    /// mail's folders, are checked apart).
    pub fn kind_on(&self, kind: Kind) -> bool {
        match kind {
            Kind::Mail => self.enabled,
            Kind::Chat => self.chat_enabled,
            Kind::Reminder => self.reminders_enabled,
            Kind::Board => self.boards_enabled,
            Kind::Notice => self.notices_enabled,
        }
    }

    /// Whether a new chat message on `network` (None: a Matrix room not
    /// bridged), in a room of the network logins `logins` (see
    /// [`crate::unread_badge::chat_source_muted`]), may notify. Apart from mail's `enabled` and `folders`.
    #[cfg_attr(not(feature = "matrix"), allow(dead_code))]
    pub fn chat_notifies(&self, network: Option<&str>, logins: &[String]) -> bool {
        self.chat_enabled && !chat_source_muted(network, logins, &self.chat_muted_networks, &self.chat_muted_logins)
    }
}

/// Retrieve the singleton notification preferences row.
/// Returns sensible defaults if the row does not yet exist.
pub fn get_preferences(conn: &Connection) -> Result<NotificationPreferences, NotifyPrefsError> {
    let result = conn.query_row(
        "SELECT enabled, sound, folders, updated_at FROM notification_preferences WHERE id = 1",
        [],
        |row| {
            let enabled_int: i32 = row.get(0)?;
            let sound_int: i32 = row.get(1)?;
            let folders_json: String = row.get(2)?;
            let updated_at: String = row.get(3)?;
            Ok((enabled_int, sound_int, folders_json, updated_at))
        },
    );

    let mut prefs = match result {
        Ok((enabled_int, sound_int, folders_json, updated_at)) => {
            let folders: Vec<String> = serde_json::from_str(&folders_json)
                .map_err(|e| NotifyPrefsError::Db(DbError::from(e).context("Failed to parse folders JSON")))?;
            NotificationPreferences { enabled: enabled_int != 0, sound: sound_int != 0, folders, updated_at, ..Default::default() }
        }
        Err(rusqlite::Error::QueryReturnedNoRows) => NotificationPreferences::default(),
        Err(e) => return Err(e.into()),
    };
    meta_prefs(conn, &mut prefs)?;
    Ok(prefs)
}

/// Update the singleton notification preferences row.
/// Only provided fields are changed. Returns the updated preferences.
pub fn update_preferences(
    conn: &Connection,
    data: &UpdateNotificationPreferences,
) -> Result<NotificationPreferences, NotifyPrefsError> {
    // Chat settings live in user_meta; checked before anything is written.
    let muted = data.chat_muted_networks.as_deref().map(clean_networks).transpose()?;
    let muted_logins = data.chat_muted_logins.as_deref().map(clean_logins).transpose()?;
    let dnd = match &data.dnd {
        Some(change) => {
            let now = meta_get(conn, META_DND)?.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
            Some(changed_dnd(now, change)?)
        }
        None => None,
    };
    // Mail's switch is mail's alone from now on: the others not set yet keep
    // what it gave them (turning mail off does not turn reminders off).
    let before = if data.enabled.is_some() { Some(get_preferences(conn)?) } else { None };
    for (key, on, was) in [
        (META_REMINDERS, data.reminders_enabled, before.as_ref().map(|p| p.reminders_enabled)),
        (META_BOARDS, data.boards_enabled, before.as_ref().map(|p| p.boards_enabled)),
        (META_NOTICES, data.notices_enabled, before.as_ref().map(|p| p.notices_enabled)),
    ] {
        let on = match (on, was) {
            (Some(on), _) => on,
            (None, Some(was)) if meta_get(conn, key)?.is_none() => was,
            _ => continue,
        };
        meta_set(conn, key, if on { "1" } else { "0" })?;
    }
    if let Some(dnd) = dnd {
        let json = serde_json::to_string(&dnd).map_err(|e| NotifyPrefsError::Db(e.into()))?;
        meta_set(conn, META_DND, &json)?;
    }
    if let Some(on) = data.chat_enabled {
        meta_set(conn, META_CHAT_ENABLED, if on { "1" } else { "0" })?;
    }
    if let Some(on) = data.pictures {
        meta_set(conn, META_PICTURES, if on { "1" } else { "0" })?;
    }
    if let Some(on) = data.mail_conversations {
        meta_set(conn, META_MAIL_CONVERSATIONS, if on { "1" } else { "0" })?;
    }
    if let Some(muted) = muted {
        let json = serde_json::to_string(&muted).map_err(|e| NotifyPrefsError::Db(e.into()))?;
        meta_set(conn, META_CHAT_MUTED_NETWORKS, &json)?;
    }
    if let Some(logins) = muted_logins {
        let json = serde_json::to_string(&logins).map_err(|e| NotifyPrefsError::Db(e.into()))?;
        meta_set(conn, META_CHAT_MUTED_LOGINS, &json)?;
    }

    // Ensure the row exists.
    conn.execute(
        "INSERT OR IGNORE INTO notification_preferences (id, sound) VALUES (1, 1)",
        [],
    )?;

    let mut sets = Vec::new();
    let mut values: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
    let mut idx = 1;

    if let Some(enabled) = data.enabled {
        sets.push(format!("enabled = ?{idx}"));
        values.push(Box::new(enabled as i32));
        idx += 1;
    }
    if let Some(sound) = data.sound {
        sets.push(format!("sound = ?{idx}"));
        values.push(Box::new(sound as i32));
        idx += 1;
    }
    if let Some(ref folders) = data.folders {
        let folders_json =
            serde_json::to_string(folders).map_err(|e| NotifyPrefsError::Db(DbError::from(e).context("Failed to serialize folders")))?;
        sets.push(format!("folders = ?{idx}"));
        values.push(Box::new(folders_json));
        idx += 1;
    }

    if sets.is_empty() {
        return get_preferences(conn);
    }

    sets.push("updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')".to_string());
    let set_clause = sets.join(", ");
    let sql = format!("UPDATE notification_preferences SET {set_clause} WHERE id = ?{idx}");
    values.push(Box::new(1_i32));

    let params_refs: Vec<&dyn rusqlite::types::ToSql> =
        values.iter().map(|v| v.as_ref()).collect();

    conn.execute(&sql, params_refs.as_slice())?;

    get_preferences(conn)
}

/// `tz` when it is an IANA zone name chrono-tz knows.
pub fn valid_time_zone(tz: Option<&str>) -> Option<String> {
    let tz = tz?.trim();
    (tz.len() <= 64 && tz.parse::<chrono_tz::Tz>().is_ok()).then(|| tz.to_string())
}

/// Whether a chat room's network or network logins have their
/// notifications off (Settings → Chat): its network (`None` is a Matrix room
/// not bridged, `matrix`) is in `muted_networks`, or it is in at least one of
/// the user's network logins (`whatsapp:46700000000`) and all of them are in
/// `muted_logins` (a group both WhatsApp numbers are in still notifies when
/// only one is muted).
#[cfg_attr(not(feature = "matrix"), allow(dead_code))]
pub fn chat_source_muted(network: Option<&str>, logins: &[String], muted_networks: &[String], muted_logins: &[String]) -> bool {
    let network = network.unwrap_or("matrix").to_lowercase();
    muted_networks.contains(&network) || (!logins.is_empty() && logins.iter().all(|l| muted_logins.contains(&l.to_lowercase())))
}

/// The zone last remembered by `remember_time_zone`.
pub fn saved_time_zone(conn: &Connection) -> Option<String> {
    let tz: Option<String> = conn.query_row("SELECT time_zone FROM calendar_settings WHERE id = 1", [], |r| r.get(0)).ok().flatten();
    valid_time_zone(tz.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pool::open_test_db;

    #[test]
    fn test_get_default_preferences() {
        let conn = open_test_db();
        let prefs = get_preferences(&conn).unwrap();

        assert!(prefs.enabled);
        assert!(prefs.sound, "notifications are audible unless the user turns sound off");
        assert_eq!(prefs.folders, vec!["INBOX".to_string()]);
    }

    #[test]
    fn pictures_default_on_and_can_be_turned_off() {
        let conn = open_test_db();
        assert!(get_preferences(&conn).unwrap().pictures);
        let p = update_preferences(&conn, &UpdateNotificationPreferences { pictures: Some(false), ..Default::default() }).unwrap();
        assert!(!p.pictures);
        let p = update_preferences(&conn, &UpdateNotificationPreferences { sound: Some(false), ..Default::default() }).unwrap();
        assert!(!p.pictures, "kept when other settings change");
        assert!(update_preferences(&conn, &UpdateNotificationPreferences { pictures: Some(true), ..Default::default() }).unwrap().pictures);
    }

    #[test]
    fn mail_conversations_default_on_and_can_be_turned_off() {
        let conn = open_test_db();
        assert!(get_preferences(&conn).unwrap().mail_conversations);
        let p = update_preferences(&conn, &UpdateNotificationPreferences { mail_conversations: Some(false), ..Default::default() }).unwrap();
        assert!(!p.mail_conversations);
        assert!(p.pictures, "pictures stay as they were");
        let p = update_preferences(&conn, &UpdateNotificationPreferences { pictures: Some(false), ..Default::default() }).unwrap();
        assert!(!p.mail_conversations, "kept when other settings change");
        assert!(update_preferences(&conn, &UpdateNotificationPreferences { mail_conversations: Some(true), ..Default::default() }).unwrap().mail_conversations);
    }

    #[test]
    fn chat_settings_default_on_and_are_kept_in_user_meta() {
        let conn = open_test_db();
        let prefs = get_preferences(&conn).unwrap();
        assert!(prefs.chat_enabled);
        assert!(prefs.chat_muted_networks.is_empty());
        assert!(prefs.chat_notifies(Some("whatsapp"), &[]) && prefs.chat_notifies(None, &[]));

        let set = |d: UpdateNotificationPreferences| update_preferences(&conn, &d);
        let p = set(UpdateNotificationPreferences { chat_muted_networks: Some(vec!["Signal".into(), "matrix".into(), "signal".into()]), ..Default::default() }).unwrap();
        assert_eq!(p.chat_muted_networks, vec!["matrix".to_string(), "signal".to_string()]);
        assert!(p.chat_notifies(Some("whatsapp"), &[]));
        assert!(!p.chat_notifies(Some("signal"), &[]));
        assert!(!p.chat_notifies(None, &[]), "rooms not bridged count as matrix");

        let p = set(UpdateNotificationPreferences { chat_enabled: Some(false), ..Default::default() }).unwrap();
        assert!(!p.chat_enabled && !p.chat_notifies(Some("whatsapp"), &[]));
        assert_eq!(get_preferences(&conn).unwrap().chat_muted_networks.len(), 2, "kept");

        // Mail notifications are apart.
        let p = set(UpdateNotificationPreferences { chat_enabled: Some(true), enabled: Some(false), ..Default::default() }).unwrap();
        assert!(!p.enabled && p.chat_notifies(Some("whatsapp"), &[]));

        assert!(set(UpdateNotificationPreferences { chat_muted_networks: Some(vec!["a b".into()]), chat_enabled: Some(false), ..Default::default() }).is_err());
        assert!(get_preferences(&conn).unwrap().chat_enabled, "a rejected update changes nothing");
    }

    #[test]
    fn chat_logins_mute_rooms_only_of_those_logins() {
        let conn = open_test_db();
        let set = |d: UpdateNotificationPreferences| update_preferences(&conn, &d);
        let p = set(UpdateNotificationPreferences {
            chat_muted_logins: Some(vec!["slack:T1-U1".into(), "whatsapp:46700000001".into(), "slack:t1-u1".into()]),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(p.chat_muted_logins, vec!["slack:t1-u1".to_string(), "whatsapp:46700000001".to_string()]);
        let logins = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(!p.chat_notifies(Some("slack"), &logins(&["slack:t1-u1"])));
        assert!(p.chat_notifies(Some("slack"), &logins(&["slack:t2-u2"])), "the other workspace");
        assert!(p.chat_notifies(Some("slack"), &logins(&["slack:t1-u1", "slack:t2-u2"])), "a room in both: one still notifies");
        assert!(p.chat_notifies(Some("slack"), &[]), "a room whose login is not known");
        assert_eq!(get_preferences(&conn).unwrap().chat_muted_logins.len(), 2, "kept");
        for bad in ["whatsapp", ":1", "what sapp:1", "whatsapp:", "whatsapp:a b"] {
            assert!(set(UpdateNotificationPreferences { chat_muted_logins: Some(vec![bad.into()]), ..Default::default() }).is_err(), "{bad}");
        }
    }

    #[test]
    fn reminders_boards_and_notices_follow_mail_until_set() {
        let conn = open_test_db();
        let set = |d: UpdateNotificationPreferences| update_preferences(&conn, &d).unwrap();
        let p = get_preferences(&conn).unwrap();
        assert!(p.reminders_enabled && p.boards_enabled && p.notices_enabled, "on, as mail");
        // Someone who turned mail off before these switches came: all off, as before.
        conn.execute("INSERT OR REPLACE INTO notification_preferences (id, enabled, sound) VALUES (1, 0, 1)", []).unwrap();
        let p = get_preferences(&conn).unwrap();
        assert!(!p.reminders_enabled && !p.boards_enabled && !p.notices_enabled);
        for k in [Kind::Mail, Kind::Reminder, Kind::Board, Kind::Notice] {
            assert!(!p.kind_on(k), "{k:?}");
        }
        assert!(p.kind_on(Kind::Chat), "chat has had its own switch");
        // One turned on: the others still follow mail.
        let p = set(UpdateNotificationPreferences { reminders_enabled: Some(true), ..Default::default() });
        assert!(p.reminders_enabled && !p.boards_enabled && !p.notices_enabled && !p.enabled);
        // Mail turned on: the ones not set yet keep what they had (off).
        let p = set(UpdateNotificationPreferences { enabled: Some(true), ..Default::default() });
        assert!(p.enabled && p.reminders_enabled && !p.boards_enabled && !p.notices_enabled);
        // And mail off again leaves them alone.
        let p = set(UpdateNotificationPreferences { enabled: Some(false), ..Default::default() });
        assert!(!p.enabled && p.reminders_enabled && !p.boards_enabled && !p.notices_enabled);
        let p = set(UpdateNotificationPreferences { boards_enabled: Some(true), notices_enabled: Some(true), ..Default::default() });
        assert!(p.boards_enabled && p.notices_enabled && !p.enabled);
    }

    #[test]
    fn turning_mail_off_keeps_reminders_on() {
        let conn = open_test_db();
        let p = update_preferences(&conn, &UpdateNotificationPreferences { enabled: Some(false), ..Default::default() }).unwrap();
        assert!(!p.enabled);
        assert!(p.reminders_enabled && p.boards_enabled && p.notices_enabled, "mail is mail's alone now");
    }

    #[test]
    fn do_not_disturb_is_off_until_set_and_checks_its_times() {
        let conn = open_test_db();
        assert_eq!(get_preferences(&conn).unwrap().dnd, Dnd::default());
        assert!(!Dnd::default().on && !get_preferences(&conn).unwrap().dnd_saved);
        let change = |c: DndChange| update_preferences(&conn, &UpdateNotificationPreferences { dnd: Some(c), ..Default::default() });
        let p = change(DndChange { on: Some(true), start: Some("23:30".into()), tz: Some("Europe/Stockholm".into()), ..Default::default() }).unwrap();
        assert_eq!(p.dnd, Dnd { on: true, start: "23:30".into(), end: "08:00".into(), tz: Some("Europe/Stockholm".into()), until: None });
        assert!(p.dnd_saved);
        let p = change(DndChange { end: Some("07:15".into()), tz: Some("Not/AZone".into()), ..Default::default() }).unwrap();
        assert_eq!((p.dnd.on, p.dnd.end.as_str(), p.dnd.tz.as_deref()), (true, "07:15", Some("Europe/Stockholm")), "an unknown zone is left out");
        for bad in ["24:00", "7:15", "07:60", "", "07-15"] {
            let e = change(DndChange { start: Some(bad.into()), on: Some(false), ..Default::default() }).unwrap_err();
            assert!(matches!(e, NotifyPrefsError::Invalid { field: "dnd.start", .. }), "{bad}");
        }
        assert!(get_preferences(&conn).unwrap().dnd.on, "a refused change changes nothing");
    }

    #[test]
    fn do_not_disturb_covers_overnight_and_same_day_windows_in_the_users_zone() {
        let at = |h: u32, m: u32| h * 60 + m;
        let night = Dnd { on: true, start: "22:00".into(), end: "07:00".into(), tz: None, until: None };
        assert!(night.covers(at(22, 0)) && night.covers(at(23, 59)) && night.covers(at(0, 0)) && night.covers(at(6, 59)));
        assert!(!night.covers(at(7, 0)) && !night.covers(at(21, 59)) && !night.covers(at(12, 0)));
        let day = Dnd { on: true, start: "09:00".into(), end: "17:00".into(), tz: None, until: None };
        assert!(day.covers(at(9, 0)) && day.covers(at(16, 59)));
        assert!(!day.covers(at(17, 0)) && !day.covers(at(8, 59)) && !day.covers(at(23, 0)));
        assert!(!Dnd { start: "08:00".into(), end: "08:00".into(), ..night.clone() }.covers(at(8, 0)), "empty");
        assert!(!Dnd { on: false, ..night.clone() }.covers(at(23, 0)), "off");

        // 21:30 UTC in December is 22:30 in Stockholm.
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-22T21:30:00Z").unwrap().with_timezone(&chrono::Utc);
        assert!(!night.quiet_at(None, now), "UTC: 21:30");
        assert!(night.quiet_at(Some("Europe/Stockholm"), now), "the calendar's zone");
        let saved = Dnd { tz: Some("Europe/Stockholm".into()), ..night.clone() };
        assert!(saved.quiet_at(None, now), "the zone saved with it");
        assert!(!saved.quiet_at(Some("UTC"), now), "the calendar's zone first");
        assert!(!saved.quiet_at(Some("America/New_York"), now), "16:30 there");

        // Muted for a while: quiet until then, also with the window off.
        let ms = now.timestamp_millis();
        let a_while = Dnd { on: false, until: Some(ms + 60_000), ..night.clone() };
        assert!(a_while.quiet_at(None, now));
        assert!(!Dnd { until: Some(ms), ..a_while.clone() }.quiet_at(None, now), "ended");
    }

    #[test]
    fn mute_everything_for_a_while_is_saved_ended_and_kept_within_a_week() {
        let conn = open_test_db();
        let change = |until: i64| update_preferences(&conn, &UpdateNotificationPreferences { dnd: Some(DndChange { until: Some(until), ..Default::default() }), ..Default::default() });
        let now = chrono::Utc::now().timestamp_millis();
        let p = change(now + 3_600_000).unwrap();
        assert_eq!(p.dnd.until, Some(now + 3_600_000));
        assert!(!p.dnd.on, "the window stays as it was");
        assert!(p.dnd.quiet_at(None, chrono::Utc::now()));
        assert_eq!(change(0).unwrap().dnd.until, None, "Unmute now");
        let e = change(now + 30 * 24 * 3_600_000).unwrap_err();
        assert!(matches!(e, NotifyPrefsError::Invalid { field: "dnd.until", .. }));
        assert_eq!(change(now - 1).unwrap().dnd.until, None, "a time gone by ends it");
    }

    #[test]
    fn test_update_enabled() {
        let conn = open_test_db();

        let prefs = update_preferences(
            &conn,
            &UpdateNotificationPreferences {
                enabled: Some(false),
                sound: None,
                folders: None,
                ..Default::default()
            },
        )
        .unwrap();

        assert!(!prefs.enabled);
        assert!(prefs.sound, "a new row keeps sound on");
        assert_eq!(prefs.folders, vec!["INBOX".to_string()]);
    }

    #[test]
    fn test_update_folders() {
        let conn = open_test_db();

        let prefs = update_preferences(
            &conn,
            &UpdateNotificationPreferences {
                enabled: None,
                sound: None,
                folders: Some(vec!["INBOX".to_string(), "Sent".to_string()]),
                ..Default::default()
            },
        )
        .unwrap();

        assert!(prefs.enabled);
        assert_eq!(
            prefs.folders,
            vec!["INBOX".to_string(), "Sent".to_string()]
        );
    }

    #[test]
    fn test_update_all_fields() {
        let conn = open_test_db();

        let prefs = update_preferences(
            &conn,
            &UpdateNotificationPreferences {
                enabled: Some(false),
                sound: Some(true),
                folders: Some(vec!["Drafts".to_string()]),
                ..Default::default()
            },
        )
        .unwrap();

        assert!(!prefs.enabled);
        assert!(prefs.sound);
        assert_eq!(prefs.folders, vec!["Drafts".to_string()]);
    }
}

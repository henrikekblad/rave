//! The server around chat ([`rave_chat::host::ChatHost`]): rave-chat's
//! events go to the event bus as the `MailEvent`s of the same names, its
//! pushes to Web Push, its webhook calls to the webhooks, its index writes
//! to the user's chat index (`search::chat`) and its file reads to the
//! search readers; secrets are sealed with [`SecretBox`], external
//! homeservers checked against `MATRIX_ALLOWED_PRIVATE_HOSTS`.

use std::net::IpAddr;
use std::sync::Arc;

use futures::future::BoxFuture;
use rave_chat::handle::ClientHandle;
use rave_chat::host::{AddressGuard, ChatEvent, ChatHost, ChatSearch, ExtractFailure, FileReaders, Sealer};
use rave_chat::search_doc::{ChatDoc, Removal};
use rave_chat::web::{ChatConfig, ChatSession};
use rave_chat::{Account, ChatBadgeRoom, ChatError, ChatMeta, ChatPush, ChatSource};

use crate::auth::session::SessionState;
use crate::calendar::http::PrivateHosts;
use crate::db::pool::DbPoolManager;
use crate::error::AppError;
use crate::realtime::events::{EventBus, MailEvent};
use crate::search::engine::SearchEngine;
use crate::search::extract::{ExtractError, Extractor};
use crate::secret_box::SecretBox;

/// What the host needs of the server.
pub struct ServerHost {
    bus: Arc<EventBus>,
    db: Arc<DbPoolManager>,
    search: ServerSearch,
}

/// The chat search index of [`SearchEngine`].
struct ServerSearch {
    engine: Arc<SearchEngine>,
}

/// Install the server's host (once, at startup, before any client starts).
pub fn install(bus: Arc<EventBus>, db: Arc<DbPoolManager>, engine: Arc<SearchEngine>) {
    rave_chat::host::install(Arc::new(ServerHost { bus, db, search: ServerSearch { engine } }));
}

/// The secret box for `purpose` from the server key `file_key`.
pub fn sealer(file_key: &[u8], purpose: &str) -> Arc<dyn Sealer> {
    Arc::new(Sealed(SecretBox::derive(file_key, purpose, false)))
}

struct Sealed(SecretBox);

impl Sealer for Sealed {
    fn seal(&self, aad: &str, plain: &[u8]) -> Vec<u8> {
        self.0.seal(aad, plain)
    }
    fn open(&self, aad: &str, sealed: &[u8]) -> Option<(Vec<u8>, bool)> {
        self.0.open(aad, sealed)
    }
}

/// `MATRIX_ALLOWED_PRIVATE_HOSTS`: private hosts external accounts may
/// reach (a homeserver on the LAN).
pub fn external_guard() -> Result<Arc<dyn AddressGuard>, String> {
    guard(&std::env::var("MATRIX_ALLOWED_PRIVATE_HOSTS").unwrap_or_default())
}

fn guard(raw: &str) -> Result<Arc<dyn AddressGuard>, String> {
    let hosts = PrivateHosts::parse(raw).map_err(|e| e.replace("CALENDAR_ALLOWED_PRIVATE_HOSTS", "MATRIX_ALLOWED_PRIVATE_HOSTS"))?;
    Ok(Arc::new(Guard(hosts)))
}

struct Guard(PrivateHosts);

impl AddressGuard for Guard {
    fn name_listed(&self, host: &str) -> bool {
        self.0.name_listed(host)
    }
    fn ip_allowed(&self, ip: IpAddr, listed_name: bool) -> bool {
        self.0.ip_allowed(ip, listed_name)
    }
    fn is_non_public(&self, ip: IpAddr) -> bool {
        crate::net_guard::is_non_public_ip(ip)
    }
}

impl From<ChatEvent> for MailEvent {
    fn from(e: ChatEvent) -> Self {
        match e {
            ChatEvent::Message(m) => {
                let m = *m;
                MailEvent::ChatMessage {
                    room: m.room,
                    room_name: m.room_name,
                    sender: m.sender,
                    sender_name: m.sender_name,
                    own: m.own,
                    network: m.network,
                    body: m.body,
                    formatted: m.formatted,
                    msgtype: m.msgtype,
                    kind: m.kind,
                    filename: m.filename,
                    event_id: m.event_id,
                    ts: m.ts,
                    bridge_room: m.bridge_room,
                }
            }
            ChatEvent::RoomUpdate { room } => MailEvent::ChatRoomUpdate { room },
            ChatEvent::TimelineChange { room, kind } => MailEvent::ChatTimelineChange { room, kind },
            ChatEvent::TimelineFresh { room, back, base, messages, utd, prev_available } => {
                MailEvent::ChatTimelineFresh { room, back, base, messages, utd, prev_available }
            }
            ChatEvent::Typing { room, users } => MailEvent::ChatTyping { room, users },
            ChatEvent::RoomGone { room } => MailEvent::ChatRoomGone { room },
            ChatEvent::BridgeLogin { bridge, login_id, step } => MailEvent::ChatBridgeLogin { bridge, login_id, step },
            ChatEvent::BoardUpdate(b) => {
                let b = *b;
                MailEvent::BoardUpdate { list_id: b.list_id, kind: b.kind, cards: b.cards, by: b.by, column: b.column, title: b.title, joined: b.joined }
            }
            ChatEvent::TaskNotify(t) => {
                let t = *t;
                MailEvent::TaskNotify { list_id: t.list_id, task_id: t.task_id, reason: t.reason, by: t.by, title: t.title, preview: t.preview, summary: t.summary }
            }
        }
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

impl ChatHost for ServerHost {
    fn publish<'a>(&'a self, user: &'a str, event: ChatEvent) -> BoxFuture<'a, ()> {
        Box::pin(self.bus.publish(user, event.into()))
    }

    fn push_available(&self) -> bool {
        crate::web_push::global().is_some()
    }

    fn push_chat<'a>(&'a self, user: &'a str, msg: &'a ChatPush<'a>, source: ChatSource<'a>) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            match crate::web_push::global() {
                Some(push) => push.push_chat(user, msg, source).await,
                None => Ok(()),
            }
        })
    }

    fn wants_chat_webhook<'a>(&'a self, user: &'a str) -> BoxFuture<'a, bool> {
        Box::pin(async move {
            match crate::webhooks::global() {
                Some(hooks) => hooks.wants_chat(user).await,
                None => false,
            }
        })
    }

    fn chat_webhook<'a>(&'a self, user: &'a str, meta: ChatMeta) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(hooks) = crate::webhooks::global() else { return };
            let login = crate::realtime::background::global().and_then(|w| w.creds(user)).map(|c| c.email).unwrap_or_default();
            hooks.chat_received(user, &login, meta).await;
        })
    }

    fn chat_room_badge(&self, room: &ChatBadgeRoom<'_>, muted_networks: &[String], muted_logins: &[String]) -> u64 {
        crate::unread_badge::chat_room_badge(room, muted_networks, muted_logins)
    }

    fn chat_room_unread(&self, unread: u64, notifications: u64) -> u64 {
        crate::unread_badge::chat_room_unread(unread, notifications)
    }

    fn is_heic(&self, mime: &str, name: &str) -> bool {
        crate::files::kinds::is_heic(mime, name)
    }

    fn search(&self) -> Option<&dyn ChatSearch> {
        Some(&self.search)
    }

    fn spawn_boards(&self, client: ClientHandle, user: &str, account: Account) -> Vec<tokio::task::JoinHandle<()>> {
        super::boards::spawn(client, self.db.clone(), self.bus.clone(), user, account)
    }

    fn boards_rooms_changed(&self, user: &str) {
        super::boards::rooms_changed(user);
    }

    fn remove_task(&self, conn: &rusqlite::Connection, id: &str) -> Result<(), String> {
        crate::tasks::store::remove_task(conn, id).map(drop).map_err(String::from)
    }

    fn board_lists<'a>(&'a self, user: &'a str, account: &'a str, room: &'a str) -> BoxFuture<'a, Result<(Option<i64>, i64), String>> {
        let (account, room) = (account.to_string(), room.to_string());
        Box::pin(crate::db::pool::with_user_db(&self.db, user, move |conn| {
            use crate::tasks::shared;
            Ok((shared::list_for_room(conn, &account, &room)?, shared::count(conn)?))
        }))
    }

    fn open_board<'a>(&'a self, user: &'a str, c: &'a rave_chat::UserClient, room: rave_chat::handle::RoomHandle, join: bool) -> BoxFuture<'a, Result<serde_json::Value, ChatError>> {
        Box::pin(async move { crate::routes::boards::open_board(&self.db, user, c, room, join).await.map_err(ChatError::from) })
    }
}

/// The chat routes' HTTP side: the session, the configuration and errors
/// as the server's own routes have them.
struct ServerWeb;

/// Install the chat routes' HTTP side (with the router: also in tests).
pub fn install_web() {
    rave_chat::web::install(Arc::new(ServerWeb));
}

impl rave_chat::web::WebHost for ServerWeb {
    fn session(&self, extensions: &axum::http::Extensions) -> Option<ChatSession> {
        extensions.get::<SessionState>().map(|s| ChatSession { user_hash: s.user_hash.clone(), email: s.email.clone() })
    }

    fn missing(&self) -> axum::response::Response {
        use axum::response::IntoResponse;
        AppError::InternalError("Missing request extension".to_string()).into_response()
    }

    fn config(&self, extensions: &axum::http::Extensions) -> Option<ChatConfig> {
        let c = extensions.get::<Arc<crate::config::AppConfig>>()?;
        Some(ChatConfig { base_path: c.base_path.clone(), webauthn_rp_origin: c.webauthn_rp_origin.clone() })
    }

    fn secure_cookies(&self, parts: &axum::http::request::Parts) -> bool {
        crate::client_ip::secure_cookies_of(parts)
    }

    fn error_response(&self, e: ChatError) -> axum::response::Response {
        use axum::response::IntoResponse;
        AppError::from(e).into_response()
    }
}

impl ChatSearch for ServerSearch {
    fn epoch(&self, user: &str) -> u64 {
        self.engine.chat_epoch(user)
    }
    fn open(&self, user: &str) -> Result<(), String> {
        self.engine.open_chat_index(user).map(|_| ())
    }
    fn exists(&self, user: &str) -> bool {
        self.engine.has_chat_index(user)
    }
    fn remove(&self, user: &str) -> Result<(), String> {
        self.engine.remove_chat_index(user)
    }
    fn apply_if(&self, user: &str, upserts: Vec<ChatDoc>, removals: &[Removal], current: &dyn Fn() -> bool) -> Result<Option<Vec<String>>, String> {
        self.engine.open_chat_index(user)?.apply_if(upserts, removals, current)
    }
    fn get(&self, user: &str, account: &str, event_id: &str) -> Option<ChatDoc> {
        self.engine.open_chat_index(user).ok().and_then(|ix| ix.get(account, event_id))
    }
    fn delete_room(&self, user: &str, account: &str, room: &str) -> Result<(), String> {
        self.engine.open_chat_index(user)?.delete_room(account, room)
    }
    fn delete_account(&self, user: &str, account: &str) -> Result<(), String> {
        self.engine.open_chat_index(user)?.delete_account(account)
    }
    fn heic_files(&self, user: &str, account: &str) -> Result<Vec<(String, String, i64)>, String> {
        self.engine.open_chat_index(user)?.heic_files(account)
    }
    fn remove_in_room(&self, user: &str, account: &str, room: &str, ids: &[String]) -> Result<(), String> {
        let ix = self.engine.open_chat_index(user)?;
        let removals: Vec<_> = ids
            .iter()
            .filter(|id| ix.get(account, id).is_some_and(|doc| doc.room == room))
            .map(|id| Removal { account: account.into(), room: room.into(), event_id: id.clone() })
            .collect();
        ix.apply_if(Vec::new(), &removals, &|| true).map(|_| ())
    }
    fn set_file_text_if(&self, user: &str, account: &str, event_id: &str, text: String, current: &dyn Fn() -> bool) -> Result<bool, String> {
        self.engine.open_chat_index(user)?.set_file_text_if(account, event_id, text, current)
    }
    fn readers(&self) -> Option<Arc<dyn FileReaders>> {
        crate::search::extract::global().cloned().map(|x| Arc::new(Readers(x)) as Arc<dyn FileReaders>)
    }
    fn effective_type(&self, content_type: &str, filename: Option<&str>) -> String {
        crate::search::mime::effective_type(content_type, filename)
    }
    fn ocr_available(&self) -> bool {
        crate::ocr::render::available()
    }
}

/// The search readers, for files posted in chats.
struct Readers(Arc<Extractor>);

impl FileReaders for Readers {
    fn allows(&self, content_type: &str, size: u64) -> bool {
        self.0.allows(content_type, size)
    }
    fn extract<'a>(&'a self, data: &'a [u8], content_type: &'a str) -> BoxFuture<'a, Result<String, ExtractFailure>> {
        Box::pin(async move {
            self.0.extract(data, content_type, crate::search::attachments::MAX_TEXT_PER_MESSAGE).await.map_err(|e| match e {
                ExtractError::Busy => ExtractFailure::Busy,
                ExtractError::Unreadable(_) => ExtractFailure::Unreadable,
                e => ExtractFailure::Failed(e.to_string()),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rave_chat::external::Net;
    use url::Url;

    /// The guard of external accounts with this server's list of private hosts.
    #[test]
    fn the_guard_refuses_private_and_plain_http() {
        let net = |raw: &str| guard(raw).map(Net::new);
        let none = net("").unwrap();
        let u = |s: &str| Url::parse(s).unwrap();
        assert!(none.check(&u("https://matrix.example.org")).is_ok());
        assert!(none.check(&u("http://matrix.example.org")).is_err());
        assert!(none.check(&u("https://127.0.0.1:8008")).is_err());
        assert!(none.check(&u("https://[::1]/")).is_err());
        assert!(none.check(&u("https://169.254.169.254/")).is_err());
        assert!(none.check(&u("https://user:pw@matrix.example.org")).is_err());
        assert!(none.check(&u("ftp://matrix.example.org")).is_err());
        let lan = net("hs.internal, 192.168.1.0/24").unwrap();
        assert!(lan.check(&u("http://hs.internal:8008")).is_ok());
        assert!(lan.check(&u("http://192.168.1.20:8008")).is_ok());
        assert!(lan.check(&u("http://192.168.2.20:8008")).is_err());
        // Metadata addresses stay refused even when a range covers them.
        let all = net("169.254.0.0/16").unwrap();
        assert!(all.check(&u("http://169.254.169.254/")).is_err());
        assert!(net("not a host!").is_err());
        // A well-known pointing at a private address is refused before any request.
        assert!(none.check(&u("http://10.0.0.5:8080")).is_err());
        assert!(none.check(&u("https://10.0.0.5")).is_err());
    }

    /// rave-chat's events go out as the `MailEvent`s of the same names.
    #[test]
    fn chat_events_are_the_mail_events_of_their_names() {
        let fresh = ChatEvent::TimelineFresh { room: "!r:example.com".into(), back: 50, base: 7, messages: vec![serde_json::json!("$b")], utd: 1, prev_available: true };
        let v = serde_json::to_value(MailEvent::from(fresh)).unwrap();
        assert_eq!(v["type"], "ChatTimelineFresh");
        assert_eq!(v["data"]["base"], 7);
        assert_eq!(v["data"]["back"], 50);
        assert_eq!(v["data"]["messages"][0], "$b");
        let v = serde_json::to_value(MailEvent::from(ChatEvent::RoomGone { room: "!r:example.com".into() })).unwrap();
        assert_eq!(v, serde_json::json!({ "type": "ChatRoomGone", "data": { "room": "!r:example.com" } }));
    }

    #[test]
    fn chat_errors_answer_as_the_same_app_errors() {
        let e: AppError = ChatError::Status { status: axum::http::StatusCode::BAD_GATEWAY, code: "CHAT_X", message: "m".into() }
            .with_code("CHAT_Y")
            .with_detail("d")
            .into();
        assert_eq!(e.status_code(), axum::http::StatusCode::BAD_GATEWAY);
        assert_eq!(e.error_code(), "CHAT_Y");
        let c = ChatError::NotFound("No such chat".into());
        assert_eq!(c.to_string(), AppError::from(c.clone()).to_string());
    }
}

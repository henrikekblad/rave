//! Matrix chat routes (feature `matrix`, spike): `/api/chat/*`. See
//! [`crate::matrix`].
//!
//! Contract (the web app codes against it):
//!
//! - `GET /state` → `{mode: "internal"|"external", server_name, connected,
//!   user_id, bridges_available, external_available, external,
//!   server_chat_off}`; `server_chat_off`: this server's own chat was turned
//!   off (no `MATRIX_MODE=internal`) while the user had it on, their account
//!   kept for when it is on again (also with `mode: null`); `external`
//!   (the user's own account on another homeserver, next to the internal
//!   one) is null or `{user_id, device_id, homeserver, server_name, auth
//!   ("password"|"oauth"), token_rejected}`.
//! - External account (`crate::matrix::external`): `POST /connect/discover
//!   {server}` (a Matrix ID, server name or URL) → `{homeserver,
//!   server_name, oauth: null|{issuer, device_code, registration}, password,
//!   sliding_sync, oauth_redirect (whether browser sign-in can come back
//!   here)}`; `POST /connect/password {homeserver, user, password}` →
//!   `{user_id}`; `POST /connect/oauth/start {server}` → `{url}` (open it;
//!   the homeserver sends the browser back to `GET /connect/oauth/callback`,
//!   which redirects to `/mail?chat_connect=connected|cancelled|expired|
//!   failed#/settings/chat`); `POST /connect/device-code {server}` and `GET`
//!   → `{status: "pending", user_code, verification_uri,
//!   verification_uri_complete, expires_at} | {status: "connected",
//!   user_id} | {status: "denied"|"expired"} | {status: "failed", error}`,
//!   `DELETE` cancels; `DELETE /connect/external` disconnects (signs the
//!   device out).
//! - Encryption, per account (`?account=main|external`, body `account` for
//!   POSTs; default main): `GET /crypto/state`, `POST /crypto/recover
//!   {recovery_key}`, `GET /crypto/verify` → the verification flow
//!   (`matrix::verify::Verifier::state`), `POST /crypto/verify {action:
//!   start|accept|confirm|mismatch|cancel}`.
//! - Invites: `GET /rooms` lists them in `invite_list` (`{id, name, inviter,
//!   inviter_name, direct, account, homeserver, network}`); `POST
//!   /rooms/{id}/join` accepts, `POST /rooms/{id}/leave` declines (or leaves
//!   a joined room).
//! - `GET /rooms` → `{rooms: [Room], invites, bridge_rooms: [Room]}`,
//!   newest first; `bridge_rooms` are the bridges' management rooms (the
//!   bot's notices, `bridge_room` the bridge's id), kept out of `rooms`.
//!   `Room` =
//!   `{id, name, encrypted, direct, is_group, network (null for the internal
//!   account's plain Matrix rooms, `matrix` for an external account's),
//!   account ("main"|"external"), homeserver (the external account's server
//!   name, else null), unread, notifications, notify ("all"|"mentions"|
//!   "off": the notification level, `off` while snoozed), notify_custom (the
//!   user's own level for the room, not the default), snoozed_until (ms or
//!   null), muted (`notify` is off), logins (the user's network logins the
//!   room is in, `whatsapp:46700000000`; see [`super::chat_notify`] and
//!   [`crate::matrix::mute`]), low_priority, ts, last,
//!   avatar (the room's picture, else in a chat with one person theirs: a
//!   path under `/api`, `/chat/avatar?account=…&mxc=…`, to which the web app
//!   adds `&size=48|96`; or null),
//!   features (the bridge's `com.beeper.room_features` content or null),
//!   members (`{joined, invited}`: people in the room besides the bridge
//!   bots, and invited, as the client's store counts them)}`;
//!   `last` = `{sender, sender_name, own, kind, body, formatted, msgtype,
//!   filename, type}` for the newest event with something to show (kinds as
//!   in the timeline: `message`, `media`, `sticker`, `poll`, `call`, `utd`;
//!   not reactions, state or redactions), or null. `is_group`: the
//!   bridge's room type, else not when direct, else more than two joined
//!   members besides bridge bots. `bridge_room`: the bridge id of a
//!   management room, else null.
//! - `GET /rooms/{id}/timeline?back=N` (older events loaded until there
//!   are at least N messages or the room's start; a total, not a step) →
//!   `{messages: [{event_id, sender, sender_name, sender_avatar, own, ts,
//!   body, formatted, msgtype, filename, kind}], utd, prev_available, stale,
//!   as_of}`, oldest first. `stale`: answered from Rave's copy of the room's
//!   newest page because the homeserver was slow (`as_of` when it was
//!   rendered, ms; else null); the fresh page follows as `ChatTimelineFresh`,
//!   see [`crate::matrix::chat::timeline`]. Outgoing messages can include `delivery_status` with
//!   state, delivered and read counts, and total (null when unknown).
//!   `sender_avatar` as `avatar` below, or null. `kind`:
//!   `message` (`body` the text), `media` (`msgtype` m.image/m.file/m.video/
//!   m.audio, `filename`, `body` the caption or null), `sticker`, `poll`
//!   (`body` the question or null), `call`, `redacted`, `other` (not shown
//!   yet) or `utd:…` (could not be decrypted; the only kind that means so).
//!   `formatted` HTML (`org.matrix.custom.html`, unsanitized: the browser
//!   sanitizes) or null; `body` and `formatted` capped at 64 KiB. `media`
//!   for media and stickers (else null): `{msgtype (m.image/m.video/m.audio/
//!   m.file/m.sticker), mimetype, size, width, height, duration (ms), mxc,
//!   encrypted, thumbnail: {mimetype, width, height} | null}`; the bytes come
//!   from `GET /rooms/{id}/media/{event_id}` (`?thumbnail=1`, `?download=1`),
//!   never the file's key; an HTML file's to show as an email from `GET
//!   /rooms/{id}/media/{event_id}/email` (`{html, remote_images,
//!   email_theme}`, see [`super::chat_media::email`]). `in_reply_to`: the answered message `{event_id,
//!   sender, sender_name, own, kind, body (300 bytes), msgtype, filename}`
//!   (sender null while it could not be loaded) or null; `thread_root`: the
//!   thread's root event ID for a message in a thread; `thread_replies`: on
//!   a root, how many answers the server counts (else null).
//!   `reactions`: `[{key, count, own, senders: [{user_id, name, own}], image,
//!   shortcode}]` (see [`crate::matrix::chat::render::reactions_json`]); `edited`:
//!   the text was corrected (`body`/`formatted` are the latest);
//!   `editable` / `redactable`: the user may edit / delete it (their own;
//!   the room's features may still say no, see [`super::chat_actions`]).
//!   `link_previews`: the bridge's previews of links in the message
//!   (`com.beeper.linkpreviews`) as `[{index, url, title, description, site,
//!   image: {width, height, mimetype} | null}]`; the picture from `GET
//!   /rooms/{id}/media/{previews_event}?preview=<index>` (`previews_event`:
//!   the message or its edit that carries them; null without previews).
//!   Bridge special messages ([`crate::matrix::special`]): more kinds
//!   `system` (`system` the icon: timer, history, calendar, pin, payment,
//!   security, info), `waiting`, `unsupported`, `view_once`; `call_type`,
//!   `call_missed`; `poll` `{question, options: [{id, text}],
//!   max_selections, disclosed}` or null; `contact` (a vCard file);
//!   `forwarded`; `disappearing`; `profile_id` (a bot's own profile, whose
//!   name and picture are `sender_name` / `sender_avatar`) or null.
//! - `GET /rooms/{id}/events/{event}/source` → the event's JSON, see
//!   [`super::chat_source`].
//! - `POST /rooms/{id}/attachments` (multipart: `file`, optional `caption`,
//!   `width`, `height`, `duration` (ms), `thumbnail` + `thumbnail_width` +
//!   `thumbnail_height`, `voice=1` + `waveform`, `reply_to`, `thread`) →
//!   `{status: "sent"}` once uploaded and sent; 413
//!   `CHAT_FILE_TOO_LARGE` / 415 `CHAT_FILE_NOT_ALLOWED` when the room's
//!   network (`features.file`) or the homeserver does not take it.
//!   `sender_name` falls back to the Matrix ID. `own`: sent by the user, here
//!   or from their phone through a bridge (double puppeting, else the ghost
//!   of their own network account).
//! - `POST /rooms/{id}/messages` `{body, formatted?, plain?, mentions?,
//!   room_mention?, reply_to?, thread?, also_in_room?}` → `{status:
//!   "queued"}`; see [`super::chat_compose`].
//! - `GET /rooms/{id}/members` → `{members: [{user_id, name, avatar}]}`
//!   (for mentions; `avatar` as in `Room`).
//! - `GET /rooms/{id}/members/{user}` → one person's profile (name, picture,
//!   network, bridge identifiers); see [`super::chat_profile`].
//! - `GET /rooms/{id}/roster`, `POST /rooms/{id}/invites`, `DELETE
//!   /rooms/{id}/invites/{user}`: the members panel (who is in the room and
//!   invited, inviting and taking invites back); see [`super::chat_members`].
//! - `GET /avatar?account=main|external&mxc=mxc://…&size=48|96` → a square
//!   thumbnail (PNG/JPEG/WebP/GIF only) of an avatar, fetched by that
//!   account's client; see [`super::chat_media::avatar`].
//! - `POST /rooms/{id}/read` `{event_id}` → `{status: "ok"}`: read receipt
//!   and read marker up to that event.
//! - `POST /read-all` → `{rooms, failed}`: the same for every joined room
//!   with unread messages (all accounts), up to its newest event.
//! - `POST /viewing` `{room, open}` → `{status: "ok"}`: a window shows the
//!   room in front (repeated at least every minute) or stopped; no push for
//!   its messages while it does.
//! - Unknown or not joined room → 404 `NOT_FOUND`; a malformed room ID → 400.
//! - `GET /bridges/{id}/login` → while running `{login_id, step}`; for 10
//!   minutes after it ended `{login_id, finished: {result: "complete" |
//!   "error" | "cancelled", step (the last step, or `{type: "error",
//!   errcode, error}`), at (ms)}}`; 404 when there was none.
//! - WebSocket: `ChatMessage {room, room_name, sender, sender_name, own,
//!   network, body, formatted, msgtype, kind, filename, event_id, ts,
//!   bridge_room?}` for new messages (`bridge_room` in a management room) (`kind`: `message`, `media`, `edit` or `other`);
//!   `ChatRoomUpdate {room: Room}` when what the list shows of a room changed
//!   (at most one per room and second); `ChatBridgeLogin {bridge, login_id,
//!   step}`; `ChatTimelineChange {room, kind}` when a reaction came or went
//!   (`reaction`) or a message was deleted (`redaction`); `ChatTyping {room,
//!   users}` (see [`super::chat_typing`]); `ChatTimelineFresh {room, back,
//!   base, messages, utd, prev_available}` after a `stale` timeline (see
//!   [`crate::matrix::chat::timeline`]).
//! - `PUT /rooms/{id}/typing` `{typing}`: see [`super::chat_typing`].
//! - Reactions, edits, deletions, forwarding, marked unread and saved
//!   messages: see [`super::chat_actions`].
//! - `POST /direct {user_id, room}` → `{room, created, joined}`: the
//!   one-to-one chat with someone mentioned in `room`, found or opened; see
//!   [`super::chat_direct`].

use rave_chat::routes::chat::*;
pub(crate) use rave_chat::routes::chat::{account_client, chat_available};

/// This module's routes (`routes::registry`): signed in, with CSRF; slow ones
/// logged (`matrix::timing`). The OAuth callback without either.
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::{Demo, Routes};
    use axum::http::Method;
    use axum::routing::{get, post, delete};

    // The homeserver's redirect back from an external account's sign-in: no
    // session (SameSite=Strict) and no CSRF header; the state and the nonce
    // cookie find and check the sign-in.
    let oauth_return = Routes::new().route("/chat/connect/oauth/callback", get(connect_oauth_callback)).demo_hidden();

    Routes::new()
        .route("/chat/connect/password", post(connect_password))
        .demo_hidden()
        // The demo turns chat on for its login on its own homeserver: the seed
        // does it once; later it is a no-op.
        .route("/chat/connect/internal", post(connect_internal))
        .demo(Method::POST, Demo::Write)
        .demo_hidden()
        .route("/chat/state", get(state))
        .route("/chat/bridges", get(bridges))
        .demo_hidden()
        .route("/chat/bridges/{id}/login", post(bridge_login_start).get(bridge_login_current))
        .demo_hidden()
        .route("/chat/bridges/{id}/login/{login_id}", delete(bridge_login_cancel))
        .demo_hidden()
        .route("/chat/bridges/{id}/login/{login_id}/input", post(bridge_login_input))
        .demo_hidden()
        .route("/chat/bridges/{id}/logins/{user_login_id}", delete(bridge_logout))
        .demo_hidden()
        .route("/chat/connect", delete(disconnect))
        .demo_hidden()
        .route("/chat/crypto/recover", post(recover))
        .route("/chat/crypto/state", get(crypto_state))
        .route("/chat/rooms", get(rooms))
        .route("/chat/rooms/{id}/timeline", get(timeline))
        .route("/chat/rooms/{id}/messages", post(send))
        .demo(Method::POST, Demo::Chat)
        .route("/chat/rooms/{id}/read", post(read))
        .demo(Method::POST, Demo::Write)
        .route("/chat/viewing", post(viewing))
        .demo(Method::POST, Demo::Write)
        .route("/chat/read-all", post(read_all))
        .demo(Method::POST, Demo::Write)
        .route("/chat/connect/discover", post(connect_discover))
        .demo_hidden()
        .route("/chat/connect/oauth/start", post(connect_oauth_start))
        .demo_hidden()
        .route(
            "/chat/connect/device-code",
            post(connect_device_code_start).get(connect_device_code_status).delete(connect_device_code_cancel),
        )
        .demo_hidden()
        .route("/chat/connect/external", delete(disconnect_external))
        .demo_hidden()
        .route("/chat/crypto/verify", get(verify_state).post(verify_action))
        .route("/chat/rooms/{id}/join", post(join))
        .route("/chat/rooms/{id}/leave", post(leave))
        // Slow requests opening a room, with where the time went (#101).
        .layer(axum::middleware::from_fn(crate::matrix::timing::slow_requests))
        .authed()
        .merge(oauth_return)
}

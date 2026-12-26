//! What can be done to a message in a chat (feature `matrix`): reactions,
//! edits, deletions, forwarding, following a thread; and per room "mark
//! unread"; and the user's saved messages.
//!
//! What a bridged network takes comes from the room's
//! `com.beeper.room_features` (mautrix bridgev2). As for replies and
//! threads, a room without features takes everything (a plain Matrix room),
//! one with features only what they name: `reaction`, `edit`, `delete`
//! (support level above 0), `reaction_count` (reactions per person and
//! message: the oldest own one makes way), `allowed_reactions` (the only
//! keys), `custom_emoji_reactions` (`mxc://` keys), `edit_max_count`,
//! `edit_max_age` and `delete_max_age` (seconds).
//!
//! - `POST /rooms/{id}/events/{event}/reactions {key}` → `{status: "ok"}`
//!   (already there: nothing sent); `DELETE …/reactions?key=` removes the
//!   user's own. 403 `CHAT_NOT_SUPPORTED`, 400 `CHAT_REACTION_NOT_ALLOWED`.
//! - `PUT /rooms/{id}/events/{event}` `{body, formatted?, plain?, mentions?}`
//!   (as a new message, [`super::chat_compose`]) → `{status: "queued"}`: an
//!   edit of the user's own text message. 403 `CHAT_NOT_OWN`,
//!   `CHAT_NOT_SUPPORTED`, `CHAT_TOO_OLD`, `CHAT_EDIT_LIMIT`.
//! - `DELETE /rooms/{id}/events/{event}` → `{status: "queued"}`: deletes
//!   (redacts) the user's own message for everyone. 403 as for edits.
//! - `POST /rooms/{id}/events/{event}/forward {room}` → `{status: "sent"}`:
//!   the message (its latest edit) as a new message in another chat; a file
//!   only to a chat of the same account (400 `CHAT_FORWARD_OTHER_ACCOUNT`).
//! - `POST /rooms/{id}/events/{event}/follow` → `{status: "ok"}`: notify
//!   about new answers in this thread (MSC4306); 501 `CHAT_NOT_SUPPORTED`
//!   when the homeserver does not have thread subscriptions.
//! - `POST /rooms/{id}/unread {unread}` → `{status: "ok"}`: the room's
//!   marked-unread flag (`m.marked_unread`); reading the room clears it.
//! - `GET /saved` → `{saved: [{room, event_id, saved_at, room_name, network,
//!   sender, sender_name, own, ts, kind, body, msgtype, filename}]}` newest
//!   saved first (a message no longer found: `kind` `missing`);
//!   `?ids_only=true` → `{saved: [{room, event_id, saved_at}]}`. `PUT
//!   /saved {room, event_id}` saves, `DELETE /saved?room=&event_id=`
//!   forgets. Only the IDs are stored (in `user_meta`), never the text.

use rave_chat::routes::actions::*;

/// This module's routes (`routes::registry`): signed in, with CSRF; slow ones logged (`matrix::timing`).
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::{Demo, Routes};
    use axum::http::Method;
    use axum::routing::{get, post, put};

    Routes::new()
        .route("/chat/rooms/{id}/events/{event_id}", put(edit).delete(redact))
        .demo(Method::PUT, Demo::Chat)
        .demo(Method::DELETE, Demo::Write)
        .route("/chat/rooms/{id}/events/{event_id}/reactions", post(react).delete(unreact))
        .demo(Method::POST, Demo::Write)
        .demo(Method::DELETE, Demo::Write)
        .route("/chat/rooms/{id}/events/{event_id}/forward", post(forward))
        .demo(Method::POST, Demo::Chat)
        .route("/chat/rooms/{id}/events/{event_id}/follow", post(follow))
        .demo(Method::POST, Demo::Write)
        .route("/chat/rooms/{id}/unread", post(unread))
        .demo(Method::POST, Demo::Write)
        .route("/chat/messages/remove", post(remove_messages))
        .route("/chat/saved", get(saved).put(save).delete(unsave))
        .demo(Method::PUT, Demo::Write)
        .demo(Method::DELETE, Demo::Write)
        // Slow requests opening a room, with where the time went (#101).
        .layer(axum::middleware::from_fn(crate::matrix::timing::slow_requests))
        .authed()
}

/// The parts of removing chat messages that need the server's task store.
#[cfg(test)]
mod tests {
    use rave_chat::routes::actions::{clear_room_history_by, linked_tasks, read_saved, remove_with_tasks_by, write_saved, RemoveMessages, Saved};

    #[test]
    fn removing_linked_tasks_notes_them_for_task_webhooks() {
        let conn = crate::db::pool::open_test_db();
        conn.execute_batch("INSERT INTO task_lists(id,kind,name) VALUES(100,'local','Tasks');
            INSERT INTO tasks(id,list_id,uid,raw,title,notes) VALUES
            ('rem',100,'rem','','Reminder','https://mail.example.com/mail#/chat/!r%3Aexample.com/%24e'),
            ('pick',100,'pick','','Chosen','https://mail.example.com/mail#/chat/!r%3Aexample.com/%24e'),
            ('keep',100,'keep','','Kept','https://mail.example.com/mail#/chat/!r%3Aexample.com/%24e');
            INSERT INTO chat_reminders VALUES('rem');
            INSERT INTO webhooks(id,name,url_sealed,url_display,secret_sealed,scopes,events,created_at,updated_at)
            VALUES('wh_1','w',x'01','https://hooks.example.com',x'02','tasks.read','task.deleted',1,1);").unwrap();
        let b = RemoveMessages { room: "!r:example.com".into(), event_ids: vec!["$e".into()], preview: false, tasks: vec!["pick".into()] };
        let tasks = linked_tasks(&conn, &b).unwrap();
        remove_with_tasks_by(&conn, "@alice:example.com", "main", &b, &tasks, &|c, id| crate::tasks::store::remove_task(c, id).map(drop).map_err(String::from)).unwrap();
        let left: Vec<String> = conn.prepare("SELECT id FROM tasks ORDER BY id").unwrap()
            .query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        assert_eq!(left, ["keep"]);
        let noted: Vec<String> = conn.prepare("SELECT task_id FROM task_hook_changes ORDER BY task_id").unwrap()
            .query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        assert_eq!(noted, ["pick", "rem"]);
    }

    #[test]
    fn clear_room_history_removes_only_saved_messages_and_private_reminders_in_that_room() {
        let conn = crate::db::pool::open_test_db();
        conn.execute_batch("INSERT INTO task_lists(id,kind,name) VALUES(100,'local','Tasks'),(101,'matrix','Shared');
            INSERT INTO tasks(id,list_id,uid,raw,title,notes) VALUES
            ('private',100,'private','','Reminder','https://mail.example.com/mail#/chat/!r%3Aexample.com/%24a'),
            ('other',100,'other','','Reminder','https://mail.example.com/mail#/chat/!s%3Aexample.com/%24b'),
            ('shared',101,'shared','','Shared','https://mail.example.com/mail#/chat/!r%3Aexample.com/%24a');
            INSERT INTO chat_reminders VALUES('private'),('other');").unwrap();
        write_saved(&conn, &[
            Saved { room: "!r:example.com".into(), event_id: "$a".into(), saved_at: 1 },
            Saved { room: "!s:example.com".into(), event_id: "$b".into(), saved_at: 2 },
        ]).unwrap();

        clear_room_history_by(&conn, "!r:example.com", &|c, id| crate::tasks::store::remove_task(c, id).map(drop).map_err(String::from)).unwrap();

        let tasks: Vec<String> = conn.prepare("SELECT id FROM tasks ORDER BY id").unwrap()
            .query_map([], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        assert_eq!(tasks, ["other", "shared"]);
        assert_eq!(read_saved(&conn).unwrap()[0].event_id, "$b");
        assert_eq!(read_saved(&conn).unwrap().len(), 1);
    }
}

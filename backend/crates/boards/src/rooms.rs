//! Shared boards' rooms (feature `matrix`; #241, from the server's
//! `matrix::boards`, which keeps the board worker and re-exports these at
//! its old path): waking a user's board workers when a change is queued,
//! the room's power levels as the board uses them, creating a board room,
//! reading its whole state into its list, and who a card is assigned to on
//! the homeserver.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex, OnceLock, Weak};

use rave_chat::handle::{ClientHandle, HsError, NewRoom, RoomHandle};
use serde_json::{json, Value};
use tokio::sync::Notify;

use crate::db;
use crate::matrix::Account;
use crate::tasks::shared::{self, StateEvent};

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

// ---------------------------------------------------------------------------
// Waking a user's workers when they queue a change
// ---------------------------------------------------------------------------

/// A worker's wake-up: a change queued, or (`sweep`) the user's rooms
/// changed in a way no live event tells.
#[derive(Default)]
pub struct Wake {
    pub notify: Notify,
    pub sweep: AtomicBool,
}

type Wakers = StdMutex<HashMap<String, Vec<Weak<Wake>>>>;
static WAKERS: OnceLock<Wakers> = OnceLock::new();

fn wakers() -> &'static Wakers {
    WAKERS.get_or_init(|| {
        shared::set_waker(Box::new(wake));
        StdMutex::new(HashMap::new())
    })
}

/// The board worker's wake-up for the user (`matrix::boards::spawn` in the server).
pub fn register(user: &str, n: &Arc<Wake>) {
    let mut w = wakers().lock().unwrap();
    let list = w.entry(user.to_string()).or_default();
    list.retain(|x| x.strong_count() > 0);
    list.push(Arc::downgrade(n));
}

/// Wake the user's board workers (a change was queued).
pub fn wake(user: &str) {
    let Some(w) = WAKERS.get() else { return };
    for n in w.lock().unwrap().get(user).into_iter().flatten().filter_map(Weak::upgrade) {
        n.notify.notify_one();
    }
}

/// Have the user's board workers look over the rooms now (a room settled
/// as joined without a membership event in the sync).
pub fn rooms_changed(user: &str) {
    let Some(w) = WAKERS.get() else { return };
    for n in w.lock().unwrap().get(user).into_iter().flatten().filter_map(Weak::upgrade) {
        n.sweep.store(true, Ordering::Relaxed);
        n.notify.notify_one();
    }
}

// ---------------------------------------------------------------------------
// Power levels
// ---------------------------------------------------------------------------

/// A member's power level in a board room (0 when it cannot be read; a
/// room creator in room version 12: `i64::MAX`).
pub async fn member_level(room: &RoomHandle, who: &str) -> i64 {
    room.member_level(who).await
}

/// The room's power levels as the board uses them, and its joined members.
pub async fn levels(room: &RoomHandle) -> Option<(shared::Levels, i64)> {
    let pl = room.power().await?;
    let roles = pl.event("m.room.power_levels");
    let l = shared::Levels {
        me: pl.me,
        card: pl.event(shared::CARD_EVENT).max(pl.event(shared::PLACE_EVENT)),
        manage: pl.event(shared::BOARD_EVENT),
        invite: pl.invite,
        kick: pl.kick,
        roles,
        users_default: pl.users_default,
    };
    Some((l, room.joined_members_count() as i64))
}

/// The room's power levels content as the homeserver has it (to change
/// one user's role without losing anything else).
pub async fn power_levels_content(client: &ClientHandle, room: &RoomHandle) -> Result<Value, String> {
    client.state_event(&room.id(), "m.room.power_levels", "").await.map_err(|e| e.to_string())
}

/// Who a card is assigned to by the state the user's homeserver holds now
/// (`GET /rooms/{id}/state/{type}/{card}`), read after a claim's echo: a
/// claim through another homeserver that reached the user's first shows
/// here. `None`: not read (no client, the request failed, not a card).
pub async fn assignees_on_server(user: &str, account: &str, room_id: &str, card: &str) -> Option<Vec<String>> {
    let account = if account == Account::External.as_str() { Account::External } else { Account::Main };
    let c = crate::matrix::global()?.get_account(user, account).await?;
    let content = match c.handle().state_event(room_id, shared::CARD_EVENT, card).await {
        Ok(v) => v,
        Err(e) => {
            tracing::info!(error = %e, "Boards: a claimed card's state not read");
            return None;
        }
    };
    match shared::read_card(&content) {
        shared::CardRead::Card(f) => Some(f.assignees),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Creating a board
// ---------------------------------------------------------------------------

/// A new board room: the type, encryption (comments and notices), shared
/// history, the board event, the board's power levels, the people invited.
pub async fn create_room(client: &ClientHandle, title: &str, board: Value, invite: Vec<String>) -> Result<RoomHandle, HsError> {
    client
        .create_room(NewRoom {
            name: title.to_string(),
            topic: Some("Shared task board (Rave). Open it in Rave to move cards; changes are posted here.".to_string()),
            creation: json!({ "type": shared::ROOM_TYPE }),
            initial_state: vec![
                json!({ "type": "m.room.encryption", "state_key": "", "content": { "algorithm": "m.megolm.v1.aes-sha2" } }),
                json!({ "type": "m.room.history_visibility", "state_key": "", "content": { "history_visibility": "shared" } }),
                json!({ "type": shared::BOARD_EVENT, "state_key": "", "content": board }),
            ],
            power_levels: shared::initial_power_levels(),
            invite,
        })
        .await
}

/// [`read_state`]'s error when the user is on [`shared::MAX_SHARED_BOARDS`] already.
pub const OVER_LIMIT: &str = "too many shared boards";

/// Read a board room's whole state into its list (made when missing).
pub async fn read_state(client: &ClientHandle, room: &RoomHandle, pool: &db::pool::DbPoolManager, user: &str, account: Account) -> Result<i64, String> {
    let state: Vec<Value> = client.state_events(&room.id()).await.map_err(|e| e.to_string())?;
    let events: Vec<StateEvent> = state.iter().filter_map(StateEvent::parse).collect();
    let (acc, rid, own) = (account.as_str(), room.id(), client.user_id().unwrap_or_default());
    let name = room.name().unwrap_or_else(|| "Board".to_string());
    // From the state just read: the client's copy of a room it made or
    // joined a moment ago has no power levels or members yet.
    let levels = match shared::levels_from_state(&state, &own) {
        Some(l) => Some(l),
        None => levels(room).await,
    };
    let now = now_ms();
    db::pool::with_user_db(pool, user, move |c| {
        let Some(list) = shared::create_list(c, acc, &rid, &own, &name)? else { return Err(OVER_LIMIT.to_string()) };
        if let Some((l, members)) = levels {
            shared::set_levels(c, list, &l, Some(members))?;
        }
        shared::apply_full(c, list, &events, now)?;
        Ok(list)
    })
    .await
}

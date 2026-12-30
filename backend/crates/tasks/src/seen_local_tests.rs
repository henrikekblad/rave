//! What an MCP agent changed on a list of the user's own (not shared), end
//! to end through the task operations, as the agent's tools and the web
//! call them.

use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::board::{move_card, Spot};
use crate::vtodo::Patch;
use crate::store::Detach;
use crate::{comments, create_with, db, delete_with, store, update_with, Backends};

const USER: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn pool() -> (tempfile::TempDir, Arc<db::pool::DbPoolManager>) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_string_lossy().to_string();
    crate::db::user_data::provision_user_data(&dir, USER).unwrap();
    let pool = Arc::new(db::pool::DbPoolManager::new(dir, 2, Duration::from_secs(600), 10));
    (tmp, pool)
}

fn none() -> Backends<'static> {
    Backends { caldav: None, google: None }
}

fn titled(t: &str) -> Patch {
    Patch { title: Some(t.into()), ..Patch::default() }
}

/// Alice's Rave with her default list.
struct Alice {
    _tmp: tempfile::TempDir,
    pool: Arc<db::pool::DbPoolManager>,
    list: i64,
}

impl Alice {
    async fn new() -> Alice {
        let (_tmp, pool) = pool();
        let list = db::pool::with_user_db(&pool, USER, store::ensure_default_list).await.unwrap();
        Alice { _tmp, pool, list }
    }

    async fn db<T: Send + 'static>(&self, f: impl FnOnce(&rusqlite::Connection) -> Result<T, crate::db::DbError> + Send + 'static) -> T {
        db::pool::with_user_db(&self.pool, USER, f).await.unwrap()
    }

    /// Alice herself makes a task in the app.
    async fn create(&self, title: &str) -> String {
        create_with(&none(), &self.pool, USER, self.list, &titled(title)).await.unwrap().id
    }

    async fn change(&self, id: &str) -> Option<CardChange> {
        let id = id.to_string();
        self.db(move |c| store::task(c, &id)).await.unwrap().change
    }

    /// The list's count, as the list sidebar and the Tasks icon show it.
    async fn count(&self) -> i64 {
        let list = self.list;
        let n = self.db(move |c| changed_count(c, list)).await;
        let shown = self.db(store::lists).await.into_iter().find(|l| l.id == list).unwrap().changed;
        assert_eq!(n, shown);
        n
    }

    async fn see(&self, id: &str) -> Option<i64> {
        let id = id.to_string();
        self.db(move |c| card_seen(c, &id)).await
    }
}

#[tokio::test]
async fn an_agents_changes_on_a_list_of_ones_own_are_noted_until_seen() {
    let a = Alice::new().await;
    let b = none();
    // Alice's own task: no news.
    let own = a.create("Plan").await;
    assert_eq!(a.change(&own).await, None);
    assert_eq!(a.count().await, 0);

    // The agent makes one, changes Alice's and moves it on the board.
    let made = db::pool::as_agent(async {
        let made = create_with(&b, &a.pool, USER, a.list, &titled("Agent's")).await.unwrap().id;
        update_with(&b, &a.pool, USER, &own, &Patch { notes: Some("More".into()), ..Patch::default() }).await.unwrap();
        move_card(&b, &a.pool, USER, &own, "doing", Spot::default()).await.unwrap();
        made
    })
    .await;
    let c = a.change(&made).await.unwrap();
    assert!(c.new && c.agent && c.by.is_empty() && c.at > 0, "{c:?}");
    let c = a.change(&own).await.unwrap();
    assert!(c.edited && !c.new && c.moved_from.as_deref() == Some("todo"), "{c:?}");
    assert_eq!(a.count().await, 2);

    // Opening a card sees it; Mark all as seen the rest.
    assert_eq!(a.see(&own).await, Some(a.list));
    assert_eq!(a.see(&own).await, None, "nothing left to see");
    assert_eq!(a.change(&own).await, None);
    assert_eq!(a.count().await, 1);
    let list = a.list;
    assert!(a.db(move |c| board_seen(c, list)).await);
    assert_eq!((a.change(&made).await, a.count().await), (None, 0));
}

#[tokio::test]
async fn the_users_own_change_after_an_agents_is_not_noted() {
    let a = Alice::new().await;
    let b = none();
    let id = a.create("Plan").await;
    db::pool::as_agent(update_with(&b, &a.pool, USER, &id, &titled("Plan by agent"))).await.unwrap();
    // Alice moves it before she looked: the agent's edit stays, her move is not news.
    move_card(&b, &a.pool, USER, &id, "doing", Spot::default()).await.unwrap();
    let c = a.change(&id).await.unwrap();
    assert!(c.edited && c.moved_from.is_none(), "{c:?}");
    a.see(&id).await;
    update_with(&b, &a.pool, USER, &id, &titled("Plan by Alice")).await.unwrap();
    assert_eq!(a.change(&id).await, None);
    assert_eq!(a.count().await, 0);
}

#[tokio::test]
async fn assigned_moved_back_comments_and_deleted() {
    let a = Alice::new().await;
    let b = none();
    let id = a.create("Plan").await;

    // Assigned to Alice; moved away and back: no move.
    db::pool::as_agent(async {
        crate::assign(&a.pool, USER, &id, &["me".to_string()]).await.unwrap();
        move_card(&b, &a.pool, USER, &id, "doing", Spot::default()).await.unwrap();
    })
    .await;
    // Compared in between (as when Alice's Rave shows it).
    let c = a.change(&id).await.unwrap();
    assert!(c.assigned && c.moved_from.as_deref() == Some("todo"), "{c:?}");
    // Alice's own change settles what the agent did so far.
    update_with(&b, &a.pool, USER, &id, &Patch { priority: Some(1), ..Patch::default() }).await.unwrap();
    db::pool::as_agent(move_card(&b, &a.pool, USER, &id, "todo", Spot::default())).await.unwrap();
    let c = a.change(&id).await.unwrap();
    assert!(c.assigned && !c.edited && c.moved_from.is_none(), "{c:?}");
    a.see(&id).await;

    // The agent's comments count, Alice's do not; a deleted one no more.
    let tid = id.clone();
    let (agents, _) = a
        .db(move |c| {
            let agents = comments::add_local(c, &tid, "From the agent", Some("agent"))?.unwrap();
            let own = comments::add_local(c, &tid, "From Alice", None)?.unwrap();
            Ok((agents, own))
        })
        .await;
    assert_eq!(a.change(&id).await.unwrap().comments, 1);
    let tid = id.clone();
    a.db(move |c| comments::delete_local(c, &tid, &agents.id)).await;
    assert_eq!(a.change(&id).await, None);

    // Deleted: nothing left to count.
    db::pool::as_agent(update_with(&b, &a.pool, USER, &id, &titled("Gone soon"))).await.unwrap();
    assert_eq!(a.count().await, 1);
    db::pool::as_agent(delete_with(&b, &a.pool, USER, &id)).await.unwrap();
    assert_eq!(a.count().await, 0);
    let rows: i64 = a.db(|c| Ok(c.query_row("SELECT (SELECT COUNT(*) FROM task_changes) + (SELECT COUNT(*) FROM task_change_before)", [], |r| r.get(0))?)).await;
    assert_eq!(rows, 0);
}

#[tokio::test]
async fn moved_away_and_back_by_the_agent_shows_nothing() {
    let a = Alice::new().await;
    let b = none();
    let id = a.create("Plan").await;
    db::pool::as_agent(move_card(&b, &a.pool, USER, &id, "doing", Spot::default())).await.unwrap();
    // Alice's change settles the move; the agent then moves it back.
    update_with(&b, &a.pool, USER, &id, &Patch { priority: Some(1), ..Patch::default() }).await.unwrap();
    db::pool::as_agent(move_card(&b, &a.pool, USER, &id, "todo", Spot::default())).await.unwrap();
    assert_eq!((a.change(&id).await, a.count().await), (None, 0));
}

#[tokio::test]
async fn mark_all_as_seen_follows_tasks_moved_to_another_list() {
    let a = Alice::new().await;
    let b = none();
    let id = a.create("Plan").await;
    // In a column of this list's own, which the other list has not.
    let list = a.list;
    a.db(move |c| {
        let mut layout = crate::board::Board::default();
        layout.columns.insert(2, crate::board::Column { id: "review".into(), name: "Review".into(), role: None, extra: serde_json::Map::new() });
        crate::board::save_layout(c, list, &layout)
    })
    .await;
    move_card(&b, &a.pool, USER, &id, "review", Spot::default()).await.unwrap();
    db::pool::as_agent(update_with(&b, &a.pool, USER, &id, &titled("Plan by agent"))).await.unwrap();
    // Rave moves the tasks to a list of their own (as when a synced list is kept).
    let Detach::Into(into) = a.db(move |c| store::detach_list(c, list, "Office")).await else { panic!("not moved") };
    let c = a.change(&id).await.unwrap();
    assert!(c.edited && c.moved_from.is_none(), "another list's columns are no move: {c:?}");
    assert!(a.db(move |c| board_seen(c, into)).await);
    assert_eq!(a.change(&id).await, None);
    let rows: i64 = a.db(|c| Ok(c.query_row("SELECT (SELECT COUNT(*) FROM task_changes) + (SELECT COUNT(*) FROM task_change_before)", [], |r| r.get(0))?)).await;
    assert_eq!(rows, 0);
}

#[tokio::test]
async fn label_definitions_changed_by_the_user_are_not_the_agents_change() {
    let a = Alice::new().await;
    let b = none();
    let id = a.create("Plan").await;
    let input = vec![crate::marks::LabelInput { id: None, name: "Bug".into(), color: Some("red".into()) }];
    let view = crate::marks::set_labels(&b, &a.pool, USER, a.list, input).await.unwrap();
    let bug = view.marks.labels[0].id.clone();
    crate::marks::set(&b, &a.pool, USER, &id, Some(std::slice::from_ref(&bug)), None).await.unwrap();
    db::pool::as_agent(move_card(&b, &a.pool, USER, &id, "doing", Spot::default())).await.unwrap();
    // Alice removes the label: the task loses it, not by the agent.
    crate::marks::set_labels(&b, &a.pool, USER, a.list, Vec::new()).await.unwrap();
    let c = a.change(&id).await.unwrap();
    assert!(c.moved_from.as_deref() == Some("todo") && !c.edited, "{c:?}");

    // The agent removing it is the agent's.
    a.see(&id).await;
    let input = vec![crate::marks::LabelInput { id: None, name: "Docs".into(), color: Some("blue".into()) }];
    let view = crate::marks::set_labels(&b, &a.pool, USER, a.list, input).await.unwrap();
    let docs = view.marks.labels[0].id.clone();
    crate::marks::set(&b, &a.pool, USER, &id, Some(std::slice::from_ref(&docs)), None).await.unwrap();
    db::pool::as_agent(crate::marks::set_labels(&b, &a.pool, USER, a.list, Vec::new())).await.unwrap();
    assert!(a.change(&id).await.unwrap().edited);
}

#[tokio::test]
async fn a_sync_write_over_an_agents_change_is_not_the_agents() {
    let a = Alice::new().await;
    let b = none();
    let id = a.create("Plan").await;
    db::pool::as_agent(move_card(&b, &a.pool, USER, &id, "doing", Spot::default())).await.unwrap();
    // Another app's change comes in through the sync.
    let (tid, list) = (id.clone(), a.list);
    a.db(move |c| {
        let _sync = crate::hooks::acting(crate::hooks::Actor::Sync);
        let now = store::stored(c, &tid)?.unwrap();
        let raw = crate::vtodo::apply(&now.raw, &Patch { notes: Some("From the phone".into()), ..Patch::default() }, chrono::Utc::now()).unwrap();
        let todo = crate::vtodo::parse(&raw, chrono_tz::UTC).unwrap();
        store::put_task(c, &tid, list, &store::RemoteRef::default(), &raw, &todo, "")
    })
    .await;
    let c = a.change(&id).await.unwrap();
    assert!(c.moved_from.as_deref() == Some("todo") && !c.edited, "{c:?}");
}

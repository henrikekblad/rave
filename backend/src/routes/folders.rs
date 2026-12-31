use std::sync::Arc;

use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Serialize;

use crate::auth::session::SessionState;
use crate::db;
use crate::error::AppError;
use crate::folder_cipher::FolderId;
use crate::imap::client::{ImapClient, Namespaces};
use crate::routes::messages::types::MessageSummary;

/// How many recent messages to embed per folder in the list response.
const FOLDER_PREVIEW_LIMIT: u32 = 20;

/// Response envelope for `GET /api/folders`.
#[derive(Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
struct FoldersResponse {
    folders: Vec<FolderEntry>,
}

/// A single folder in the response, including a preview of its most recent messages.
#[derive(Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
struct FolderEntry {
    /// Opaque encrypted folder ID for use in subsequent API requests.
    id: FolderId,
    name: String,
    delimiter: Option<String>,
    attributes: Vec<String>,
    is_subscribed: bool,
    total_count: u32,
    unread_count: u32,
    /// Top N most recent messages, ready to seed the client cache.
    recent_messages: Vec<MessageSummary>,
    /// With the previews: the folder's conversations, counted as its list
    /// counts them (`total_count` counts messages), for the seeded list.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    thread_total: Option<u32>,
    /// In a shared mailbox (Administration → Shared mailboxes): which one,
    /// the folder's place in it and what this member may do there.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    shared: Option<SharedFolder>,
    /// In a tree of folders the mail server shares with the user (another
    /// user's or a group's, a public namespace: its NAMESPACE, see
    /// `imap::namespace`), when not a Rave shared mailbox's: which tree and
    /// the folder's place in it. Delete and Spam keep its mail in the tree.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    server_shared: Option<ServerSharedFolder>,
    /// `archive`, `trash` or `spam`: the user's own folder Archive, Delete
    /// and Spam move mail to, as the server finds it (special-use flags,
    /// common names such as `INBOX.Trash`, Gmail's All Mail), so the web app
    /// never decides by a list of its own. None for any other folder and
    /// for a shared mailbox's (see `shared.kind`).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional, type = "\"archive\" | \"trash\" | \"spam\""))]
    role: Option<&'static str>,
}

/// A shared mailbox folder's extras in `GET /api/folders`.
#[derive(Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
struct SharedFolder {
    mailbox_id: i64,
    mailbox_name: String,
    /// `inbox`, `sent`, `drafts`, `junk`, `trash` or `archive`; none for
    /// the mailbox's other folders.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    kind: Option<&'static str>,
    /// `read` or `send` (the member's role).
    rights: &'static str,
}

/// A folder in a tree the mail server shares, in `GET /api/folders`.
#[derive(Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
struct ServerSharedFolder {
    /// The tree's top (`Shared Folders/<group>`), the same for all its folders.
    root: String,
    /// `inbox`, `sent`, `drafts`, `junk`, `trash` or `archive` (by
    /// special-use flag, else by name); none for the tree's other folders.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    kind: Option<&'static str>,
}

/// The user's own archive, trash and spam folder (`role` in the response):
/// the same ones the server's Archive, Delete and Spam use.
struct Roles {
    archive: Option<String>,
    trash: Option<String>,
    spam: Option<String>,
}

impl Roles {
    fn of(folders: &[db::folders::CachedFolder], all_mail: bool, ns: &Namespaces) -> Self {
        use db::folders::{SpecialFolder, special_folder_in};
        // Not a folder the server shares: another user's flagged Trash is not the user's.
        let own: Vec<db::folders::CachedFolder> = folders.iter().filter(|f| !crate::shared_mailbox::is_shared(&f.name) && ns.personal(&f.name)).cloned().collect();
        let flags: Vec<(String, String)> = own.iter().map(|f| (f.name.clone(), f.flags.clone())).collect();
        Roles {
            archive: crate::tag_jobs::find_archive(&own, all_mail),
            trash: special_folder_in(&flags, SpecialFolder::Trash),
            spam: special_folder_in(&flags, SpecialFolder::Spam),
        }
    }

    fn role_of(&self, name: &str) -> Option<&'static str> {
        let is = |f: &Option<String>| f.as_deref() == Some(name);
        if is(&self.archive) {
            Some("archive")
        } else if is(&self.trash) {
            Some("trash")
        } else if is(&self.spam) {
            Some("spam")
        } else {
            None
        }
    }
}

/// How many seconds the folder list cache is considered fresh.
const FOLDER_LIST_TTL_SECS: u32 = 30;

/// `GET /api/folders`
///
/// Lists all IMAP folders for the authenticated user, syncing the result
/// into the per-user SQLite cache.  If the cache was refreshed within
/// `FOLDER_LIST_TTL_SECS` seconds, IMAP is skipped entirely.
/// Query for `GET /api/folders`.
#[derive(serde::Deserialize)]
pub struct ListFoldersQuery {
    /// Include each folder's newest threads (`recent_messages`). They seed the
    /// client's lists on first load and are costly on a large cache (a window
    /// query over every folder), so later refreshes leave them out.
    #[serde(default = "default_true")]
    previews: bool,
}

fn default_true() -> bool {
    true
}

pub async fn list_folders(
    Extension(session): Extension<SessionState>,
    Extension(imap_client): Extension<Arc<dyn ImapClient>>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Extension(server_db): Extension<Arc<db::server::ServerDb>>,
    axum::extract::Query(query): axum::extract::Query<ListFoldersQuery>,
) -> Result<Response, AppError> {
    let want_previews = query.previews;
    // If the folder cache was updated recently, skip the IMAP round-trip.
    let cache_fresh = db::pool::with_user_db(&db_pool_manager, &session.user_hash, |conn| {
        db::folders::is_folder_cache_fresh(conn, FOLDER_LIST_TTL_SECS)
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;

    if !cache_fresh {
        let creds = session.imap_creds();

        // Fetch folders from IMAP server. A shared mailbox's folders only
        // for its members (Rave's check, not only Dovecot's: a member being
        // removed is refused before the mail server caught up).
        let mut imap_folders = imap_client
            .list_folders(&creds)
            .await
            .map_err(|e| AppError::ServiceUnavailable(format!("IMAP error: {e}")))?;
        imap_folders.retain(|f| crate::shared_mailbox::guard(&session.email, &f.name).is_ok());

        let flags: Vec<(String, String)> =
            imap_folders.iter().map(|f| (f.name.clone(), f.attributes.join(","))).collect();
        crate::folder_kind::remember_flags(&session.user_hash, flags.iter().map(|(n, f)| (n.as_str(), f.as_str())));
        // Whether the folder flagged \All can be the archive: on Gmail only
        // (a move there drops the Inbox label); Dovecot's virtual \All
        // refuses mail. Asked only when there is such a folder.
        let all_mail = if imap_folders.iter().any(|f| f.attributes.iter().any(|a| a.eq_ignore_ascii_case("\\All"))) {
            match imap_client.capabilities(&creds).await {
                Ok(caps) => Some(caps.iter().any(|c| c.eq_ignore_ascii_case("X-GM-EXT-1"))),
                Err(e) => {
                    tracing::warn!(error = %e, "CAPABILITY failed, keeping what was known of All Mail");
                    None
                }
            }
        } else {
            Some(false)
        };

        // Which folders are the user's own and which the server shares
        // (asked once per login; kept with the folder list for the requests
        // that do not ask the server). Not answered now: what was known stays.
        let namespaces = match imap_client.namespaces(&creds).await {
            Ok(ns) => Some(ns.map(|n| n.to_stored())),
            Err(e) => {
                tracing::warn!(error = %e, "NAMESPACE failed, keeping what was known of the namespaces");
                None
            }
        };

        db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
            // Sync each folder into SQLite cache.
            // Use INSERT OR IGNORE to create new folders without triggering CASCADE on
            // existing ones, then UPDATE the metadata fields separately.
            for folder in &imap_folders {
                let flags_csv = folder.attributes.join(",");
                db::folders::insert_folder_if_new(
                    conn,
                    &folder.name,
                    folder.delimiter.as_deref(),
                    &flags_csv,
                )?;
            }

            // Remove stale folders that no longer exist on the server.
            let current_names: Vec<String> = imap_folders.iter().map(|f| f.name.clone()).collect();
            db::folders::remove_stale_folders(conn, &current_names)?;

            // Touch updated_at on all folders so the cache TTL resets.
            db::folders::touch_all_folders(conn)?;
            if let Some(takes) = all_mail {
                db::folders::set_all_mail_takes_moves(conn, takes)?;
            }
            if let Some(ns) = &namespaces {
                db::folders::set_namespaces_json(conn, ns.as_deref())?;
            }

            Ok(())
        })
        .await
        .map_err(|e: crate::db::DbError| AppError::InternalError(format!("Database error: {e}")))?;
    }

    struct FoldersPage {
        cached: Vec<db::folders::CachedFolder>,
        folder_previews: Vec<(Vec<db::messages::ThreadedMessage>, Option<u32>)>,
        tags_map: std::collections::HashMap<(u32, String), Vec<db::tags::MessageTag>>,
        roles: Roles,
        namespaces: Namespaces,
    }

    let FoldersPage { cached, folder_previews, tags_map, roles, namespaces } = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
        // Refresh unread counts from cached messages (as the badge API does).
        db::folders::refresh_unread_counts(conn)?;

        // Read back from cache to get the refreshed counts.
        let cached = db::folders::get_all_folders(conn)?;
        let namespaces = Namespaces::from_stored(db::folders::namespaces_json(conn).as_deref());
        let roles = Roles::of(&cached, db::folders::all_mail_takes_moves(conn), &namespaces);

        // Fetch threaded message previews for every folder, then batch-fetch their tags.
        let mut folder_previews: Vec<(Vec<db::messages::ThreadedMessage>, Option<u32>)> = Vec::new();
        for f in &cached {
            let previews = if want_previews {
                let previews = db::messages::get_threaded_messages(conn, &f.name, 0, FOLDER_PREVIEW_LIMIT)?;
                (previews, Some(db::messages::count_threads(conn, &f.name)?))
            } else {
                (Vec::new(), None)
            };
            folder_previews.push(previews);
        }

        // One tags lookup covering all preview messages across all folders.
        let all_refs: Vec<(u32, &str, &str)> = folder_previews
            .iter()
            .flat_map(|(msgs, _)| msgs.iter().map(|t| (t.msg.uid, t.msg.folder.as_str(), t.msg.flags.as_str())))
            .collect();
        let tags_map = db::tags::get_tags_for_messages(conn, &all_refs).unwrap_or_default();

        Ok(FoldersPage { cached, folder_previews, tags_map, roles, namespaces })
    })
    .await
    .map_err(|e: crate::db::DbError| AppError::InternalError(format!("Database error: {e}")))?;

    let cipher = crate::folder_cipher::FolderCipher::new(&session.folder_key);
    let memberships = if cached.iter().any(|f| crate::shared_mailbox::is_shared(&f.name)) {
        crate::shared_mailbox::memberships(&server_db, &session.email).await.map_err(AppError::InternalError)?
    } else {
        Vec::new()
    };
    let shared_of = |name: &str| {
        let root = crate::shared_mailbox::root_of(name)?;
        let role = memberships.iter().find(|(r, _)| r.owner == root.owner).map(|(_, role)| *role)?;
        Some(SharedFolder {
            mailbox_id: root.mailbox_id,
            kind: root.kind_of(name).map(|k| k.as_str()),
            mailbox_name: root.name,
            rights: role.as_str(),
        })
    };

    let names_and_flags: Vec<(String, String)> = cached.iter().map(|f| (f.name.clone(), f.flags.clone())).collect();
    let server_shared_of = |name: &str| {
        if crate::shared_mailbox::root_of(name).is_some() {
            return None;
        }
        Some(ServerSharedFolder {
            root: namespaces.tree_of(name)?,
            kind: namespaces.tree_kind_of(&names_and_flags, name).map(|k| k.as_str()),
        })
    };

    let folders: Vec<FolderEntry> = cached
        .into_iter()
        .zip(folder_previews)
        .filter(|(f, _)| !crate::shared_mailbox::is_shared(&f.name) || shared_of(&f.name).is_some())
        .map(|(f, (previews, thread_total))| {
            let attributes: Vec<String> = if f.flags.is_empty() {
                vec![]
            } else {
                f.flags.split(',').map(|s| s.to_string()).collect()
            };
            let recent_messages: Vec<MessageSummary> = previews
                .into_iter()
                .map(|t| {
                    let msg_tags = tags_map
                        .get(&(t.msg.uid, t.msg.folder.clone()))
                        .cloned()
                        .unwrap_or_default();
                    MessageSummary {
                        uid: t.msg.uid,
                        folder_id: cipher.encrypt(&t.msg.folder),
                        folder_name: t.msg.folder.clone(),
                        thread_key: Some(db::messages::thread_key(&t.msg)),
                        subject: t.msg.subject,
                        from_address: t.msg.from_address,
                        from_name: t.msg.from_name,
                        to_addresses: t.msg.to_addresses,
                        date: t.msg.date,
                        flags: t.msg.flags,
                        size: t.msg.size,
                        has_attachments: t.msg.has_attachments,
                        snippet: t.msg.snippet,
                        reaction: t.msg.reaction,
                        tags: msg_tags,
                        thread_count: t.thread_count,
                        unread_count: t.unread_count,
                        fetched_from: t.msg.fetched_from,
                    }
                })
                .collect();
            FolderEntry {
                role: roles.role_of(&f.name),
                shared: shared_of(&f.name),
                server_shared: server_shared_of(&f.name),
                id: cipher.encrypt(&f.name),
                name: f.name,
                delimiter: f.delimiter,
                attributes,
                is_subscribed: f.is_subscribed,
                total_count: f.total_count,
                unread_count: f.unread_count,
                recent_messages,
                thread_total,
            }
        })
        .collect();

    Ok(Json(FoldersResponse { folders }).into_response())
}

/// This module's routes (`routes::registry`): signed in, with CSRF.
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::{Demo, Routes};
    use axum::http::Method;
    use axum::routing::{get, patch};

    Routes::new()
        .route(
            "/folders",
            get(list_folders).post(super::folder_mgmt::create_folder),
        )
        .demo_capped(Method::POST, Demo::Write, "folders", 60)
        .route(
            "/folders/{name}",
            patch(super::folder_mgmt::rename_folder).delete(super::folder_mgmt::delete_folder),
        )
        .demo(Method::PATCH, Demo::Write)
        .demo(Method::DELETE, Demo::Write)
        .route(
            "/folders/{name}/subscribe",
            patch(super::folder_mgmt::subscribe_folder),
        )
        .demo(Method::PATCH, Demo::Write)
        .authed()
}

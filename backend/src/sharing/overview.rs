//! Settings → Sharing (`GET /api/sharing`): everything shared with the user
//! and everything they share, across kinds, in the common levels.
//!
//! Nothing new is stored or checked here: each kind's own reads are asked
//! (`calendar::sharing`, `files::share_views`, `shared_mailbox`, the board
//! projection in `tasks`), so what the overview shows is what each kind's
//! own dialogs and lists show. Changes go through each kind's routes.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use super::{Kind, Level};
use crate::auth::session::SessionState;
use crate::calendar::sharing as calendar;
use crate::db;
use crate::error::AppError;
use crate::files::share_views::{self as files, LinkEntry};
use crate::app::AppServices;

/// Someone with access to an item the user shares.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ItemPerson {
    /// The share's id where the kind has one (calendar, Files).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub who: String,
    pub level: Option<Level>,
    pub raw_level: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_access_at: Option<i64>,
}

/// One shared thing.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Item {
    pub kind: Kind,
    /// What the kind's routes take: the share id (a calendar or file shared
    /// with the user), the calendar's id (one they share), the board's list
    /// id, the shared mailbox's id, the shared file's id.
    pub id: String,
    /// '' for an owner's unnamed default calendar (the app names it).
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// The user's level (shared with them), else none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<Level>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw_level: Option<String>,
    /// Who has access (what the user shares).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<ItemPerson>,
    pub people_count: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<i64>,
    /// False while its owner is disabled or being deleted.
    pub available: bool,
    /// A shared mailbox's folder (`shared/<login>`); a Files item's kind
    /// (`file` or `folder`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
}

impl Item {
    fn new(kind: Kind, id: String, name: String) -> Item {
        Item { kind, id, name, owner: None, level: None, raw_level: None, people: Vec::new(), people_count: 0, created_at: None, available: true, place: None }
    }

    fn with_level(mut self, raw: &str) -> Item {
        self.level = Level::from_kind(self.kind, raw);
        self.raw_level = Some(raw.to_string());
        self
    }
}

/// The overview.
#[derive(Debug, Clone, Serialize)]
pub struct Overview {
    pub with_me: Vec<Item>,
    pub by_me: Vec<Item>,
    /// The user's public links to Files items (live and expired, until revoked).
    pub links: Vec<LinkEntry>,
    /// Files shares between users are on (`FILES_SHARING`).
    pub files_sharing: bool,
    /// Public links are on (`FILES_PUBLIC_LINKS`).
    pub public_links: bool,
    /// The user's mail is on another server: they cannot share calendars or Files.
    pub custom_server: bool,
}

fn internal(e: impl std::fmt::Display) -> AppError {
    AppError::InternalError(format!("Database error: {e}"))
}

/// Everything shared with the user and by them.
pub async fn overview(services: &AppServices, session: &SessionState) -> Result<Overview, AppError> {
    let mut out = Overview {
        with_me: Vec::new(),
        by_me: Vec::new(),
        links: Vec::new(),
        files_sharing: services.config.files_sharing_on(),
        public_links: services.config.files_public_links_on(),
        custom_server: false,
    };
    let me = session.user_hash.clone();
    out.custom_server = files::server(&services.base(), move |c| crate::files::sharing::on_custom_server(c, &me)).await?;

    calendars(services, session, &mut out).await?;
    boards(services, session, &mut out).await?;
    mailboxes(services, session, &mut out).await?;
    if services.config.files_enabled {
        file_items(services, session, &mut out).await?;
    }
    Ok(out)
}

/// Calendars shared with the user (by their owners), and the user's own
/// calendars with members.
async fn calendars(services: &AppServices, session: &SessionState, out: &mut Overview) -> Result<(), AppError> {
    let env = calendar::Env::of(&services.base());
    for c in calendar::shared_with_me(&env, &session.user_hash).await.map_err(|e| internal(format!("{e:?}")))? {
        let mut item = Item::new(Kind::Calendar, c.share, c.name).with_level(c.role.as_str());
        item.owner = Some(if c.owner_name.is_empty() { c.owner_login } else { c.owner_name });
        item.available = c.available;
        out.with_me.push(item);
    }
    let owner = session.user_hash.clone();
    let shares = db::server::with_server_db(&services.server_db, move |c| calendar::shares_of_owner(c, &owner)).await.map_err(internal)?;
    if shares.is_empty() {
        return Ok(());
    }
    let own = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, |c| db::calendars::list(c).map_err(|e| e.to_string()))
        .await
        .map_err(internal)?;
    let by_uid: HashMap<&str, &db::calendars::Calendar> = own.iter().map(|c| (c.uid.as_str(), c)).collect();
    // One item per calendar, in the calendars' order; members oldest first.
    let mut items: BTreeMap<i64, Item> = BTreeMap::new();
    for s in shares {
        let Some(cal) = by_uid.get(s.calendar_uid.as_str()) else { continue };
        let item = items.entry(cal.position * 1_000_000 + cal.id).or_insert_with(|| Item::new(Kind::Calendar, cal.id.to_string(), cal.name.clone()));
        item.people.push(ItemPerson {
            id: Some(s.id.clone()),
            who: s.member_login.clone(),
            level: Level::from_kind(Kind::Calendar, s.role.as_str()),
            raw_level: s.role.as_str().to_string(),
            last_access_at: s.last_access_at,
        });
        item.people_count += 1;
    }
    out.by_me.extend(items.into_values());
    Ok(())
}

/// Shared boards: owners and managers share them ("What I share"), members
/// and viewers have them shared with them. Each board once.
async fn boards(services: &AppServices, session: &SessionState, out: &mut Overview) -> Result<(), AppError> {
    let lists = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, crate::tasks::store::lists).await.map_err(internal)?;
    for l in lists {
        let Some(shared) = l.shared.filter(|_| l.kind == "matrix") else { continue };
        let mut item = Item::new(Kind::Board, l.id.to_string(), l.name).with_level(&shared.role);
        item.people_count = shared.members;
        if matches!(item.level, Some(Level::Owner | Level::Manage)) {
            out.by_me.push(item);
        } else {
            out.with_me.push(item);
        }
    }
    Ok(())
}

/// Shared mailboxes the user is a member of (an administrator gives and
/// takes membership: no leaving here).
async fn mailboxes(services: &AppServices, session: &SessionState, out: &mut Overview) -> Result<(), AppError> {
    for (root, role) in crate::shared_mailbox::memberships(&services.server_db, &session.email).await.map_err(internal)? {
        let mut item = Item::new(Kind::Mailbox, root.mailbox_id.to_string(), root.name.clone()).with_level(role.as_str());
        item.owner = Some(root.owner.clone());
        item.place = Some(root.prefix());
        out.with_me.push(item);
    }
    Ok(())
}

/// Files shared with the user, the user's shares by item, and their links.
async fn file_items(services: &AppServices, session: &SessionState, out: &mut Overview) -> Result<(), AppError> {
    if out.files_sharing {
        for s in files::shared_with_me(&services.base(), &session.user_hash).await? {
            let mut item = Item::new(Kind::Files, s.id, s.item.name).with_level("read");
            item.owner = Some(s.owner);
            item.created_at = Some(s.created_at);
            item.place = Some(s.item.kind);
            out.with_me.push(item);
        }
    }
    let (links, shares) = files::shared_by_me(&services.base(), session).await?;
    if out.files_sharing {
        let mut items: BTreeMap<i64, Item> = BTreeMap::new();
        for s in shares {
            // An item gone or in the trash is no longer shared to anyone's eyes.
            let Some(entry) = s.item.as_ref() else { continue };
            let item = items.entry(s.file_id).or_insert_with(|| {
                let mut i = Item::new(Kind::Files, s.file_id.to_string(), entry.name.clone());
                i.place = Some(entry.kind.clone());
                i
            });
            item.people.push(ItemPerson { id: Some(s.id.clone()), who: s.login.clone(), level: Some(Level::View), raw_level: "read".to_string(), last_access_at: s.last_access_at });
            item.people_count += 1;
            item.created_at = Some(item.created_at.map_or(s.created_at, |c| c.min(s.created_at)));
        }
        out.by_me.extend(items.into_values());
    }
    if out.public_links {
        out.links = links;
    }
    Ok(())
}

//! The address books of a CalDAV account (its Contacts switch), two-way:
//! `card_books` / `card_objects` (V095) and the contacts made from them.
//!
//! - **Turning Contacts on** finds the account's address-book home with its
//!   credentials ([`carddav::discover_home`]; iCloud's and Fastmail's contacts
//!   hosts join the account's origins) and its books; nothing is saved when
//!   that fails. Turning it off forgets the books: contacts that came from
//!   them are removed, contacts that were Rave's own before go back to being
//!   Rave's own. Nothing changes on the server.
//! - **Sync** runs with the account's calendars, per book as calendars do
//!   (sync-collection or ctag and etags, `addressbook-multiget`). Objects and
//!   the contacts made from them are stored in one transaction with the token.
//!   A refused password stops the whole account; other failures are kept as
//!   the contacts' status and the calendars sync on.
//! - **Contacts from vCards**: what is kept of the cards and the contacts
//!   made from them is `rave_contacts::address_books`, re-exported here.
//! - **Writes** from the contact form: a new contact `PUT <book>/<uuid>.vcf`
//!   with `If-None-Match: *`, a change [`vcard::edit`] (only what changed)
//!   with `If-Match`, a deletion `DELETE` with `If-Match`. A 412 fetches the
//!   card, applies the change to it and tries once more; a second one is a
//!   conflict (the server's copy is stored). Only books the server lets the
//!   user write to (`can_write`).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rusqlite::{params, Connection, OptionalExtension};

use super::carddav::{self, RemoteBook};
use super::vcard::{self, Fields};
use crate::dav::collection::{self as caldav, Fetched, Member, Precondition, Written};
use crate::calendar::caldav_accounts::edit::{internal, EditError};
use crate::calendar::caldav_accounts::*;
use crate::dav::{self, AuthState, DavSession};
use crate::calendar::http::{codes, FetchFail};
use crate::calendar::subscriptions::now;
use crate::db;
use crate::db::contacts::Contact;

/// The books and the contacts made from their cards (`rave-contacts`).
pub use rave_contacts::address_books::*;


/// Contacts on: where the books live, the origins (with the contacts host),
/// and the books found.
pub(crate) fn enable(conn: &Connection, source: i64, home: &str, origins: &[String], books: &[RemoteBook]) -> Result<(), String> {
    let tx = crate::db::write_tx(conn).map_err(|e| e.to_string())?;
    tx.execute(
        "UPDATE cal_sources SET contacts = 1, card_home_url = ?2, origins = ?3, card_status = 'pending', card_error = NULL,
                card_error_detail = NULL, next_sync_at = CASE WHEN status = 'needs_auth' THEN next_sync_at ELSE 0 END
         WHERE id = ?1",
        params![source, home, serde_json::to_string(origins).unwrap_or_else(|_| "[]".into())],
    )
    .map_err(|e| e.to_string())?;
    apply_books(&tx, source, books)?;
    tx.commit().map_err(|e| e.to_string())
}

#[derive(Debug, Clone)]
struct BookRow {
    id: i64,
    enabled: bool,
    url: String,
    sync_token: Option<String>,
    ctag: Option<String>,
}

fn book_rows(conn: &Connection, source: i64) -> Result<Vec<BookRow>, String> {
    let mut st = conn.prepare("SELECT id, remote_id, sync_token, ctag, enabled FROM card_books WHERE source_id = ?1 ORDER BY id").map_err(|e| e.to_string())?;
    st.query_map([source], |r| Ok(BookRow { id: r.get(0)?, url: r.get(1)?, sync_token: r.get(2)?, ctag: r.get(3)?, enabled: r.get::<_, i64>(4)? != 0 }))
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())
}

/// Follow the server's list of books: new ones added, gone ones forgotten.
fn apply_books(conn: &Connection, source: i64, listed: &[RemoteBook]) -> Result<(), String> {
    let stored = book_rows(conn, source)?;
    let listed_keys: HashMap<String, &RemoteBook> = listed.iter().map(|b| (calendar_key(b.url.as_str()), b)).collect();
    let mut have = HashSet::new();
    for row in &stored {
        let key = calendar_key(&row.url);
        match listed_keys.get(&key) {
            Some(b) => {
                have.insert(key);
                conn.execute("UPDATE card_books SET name = ?2, can_write = ?3 WHERE id = ?1", params![row.id, b.name, b.can_write as i64])
                    .map_err(|e| e.to_string())?;
            }
            None => remove_book(conn, row.id)?,
        }
    }
    for b in listed.iter().filter(|b| !have.contains(&calendar_key(b.url.as_str()))) {
        conn.execute(
            "INSERT OR IGNORE INTO card_books (source_id, remote_id, name, can_write) VALUES (?1, ?2, ?3, ?4)",
            params![source, b.url.as_str(), b.name, b.can_write as i64],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn stored_card_etags(conn: &Connection, book: i64) -> Result<HashMap<String, Option<String>>, String> {
    let mut st = conn.prepare("SELECT href, etag FROM card_objects WHERE book_id = ?1").map_err(|e| e.to_string())?;
    st.query_map([book], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)))
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())
}

/// What one book's sync brings, stored at once.
#[derive(Debug, Default)]
struct BookBatch {
    /// (href key, path as written, etag, raw)
    upserts: Vec<(String, String, Option<String>, String)>,
    deletes: Vec<String>,
    keep_only: Option<HashSet<String>>,
    sync_token: Option<String>,
    ctag: Option<String>,
}

fn store_book_batch(conn: &Connection, source: i64, book: i64, b: &BookBatch) -> Result<(), String> {
    let tx = crate::db::write_tx(conn).map_err(|e| e.to_string())?;
    // Switched off (or gone) while it was fetched: what came is not kept.
    let on = tx
        .query_row("SELECT enabled FROM card_books WHERE id = ?1 AND source_id = ?2", [book, source], |r| r.get::<_, i64>(0))
        .optional()
        .map_err(|e| e.to_string())?;
    if on != Some(1) {
        return Ok(());
    }
    if let Some(keep) = &b.keep_only {
        for href in stored_card_etags(&tx, book)?.into_keys().filter(|h| !keep.contains(h)) {
            remove_card(&tx, book, &href)?;
        }
    }
    for href in &b.deletes {
        remove_card(&tx, book, href)?;
    }
    for (href, path, etag, raw) in &b.upserts {
        put_card(&tx, book, href, path, etag.as_deref(), raw)?;
    }
    let cards: i64 = tx.query_row("SELECT COUNT(*) FROM card_objects WHERE book_id = ?1", [book], |r| r.get(0)).map_err(|e| e.to_string())?;
    if cards > MAX_CARDS_PER_BOOK {
        return Err(codes::TOO_MANY_EVENTS.to_string());
    }
    let bytes: i64 = tx
        .query_row(
            "SELECT COALESCE(SUM(length(raw)), 0) FROM card_objects WHERE book_id IN (SELECT id FROM card_books WHERE source_id = ?1)",
            [source],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if bytes > MAX_CARD_BYTES {
        return Err(codes::TOO_LARGE.to_string());
    }
    tx.execute("UPDATE card_books SET sync_token = ?2, ctag = ?3 WHERE id = ?1", params![book, b.sync_token, b.ctag]).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

fn record_contacts(conn: &Connection, source: i64, now: i64, fail: Option<&FetchFail>) -> Result<(), String> {
    match fail {
        None => conn.execute(
            "UPDATE cal_sources SET card_status = 'ok', card_error = NULL, card_error_detail = NULL, card_last_ok_at = ?2 WHERE id = ?1",
            params![source, now],
        ),
        Some(f) => conn.execute(
            "UPDATE cal_sources SET card_status = 'error', card_error = ?2, card_error_detail = ?3 WHERE id = ?1",
            params![source, f.code, f.detail],
        ),
    }
    .map_err(|e| e.to_string())?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Service
// ---------------------------------------------------------------------------

/// Why Contacts could not be turned on.
#[derive(Debug, PartialEq)]
pub enum EnableError {
    NotFound,
    /// The account's password is refused: enter a new one first.
    NeedsAuth,
    Discovery(FetchFail),
    /// It is the account's last part on: calendars or contacts stay on (to
    /// stop both, the account is removed).
    LastService,
    Internal(String),
}

/// A vCard on the server and where Rave keeps it.
struct CardTarget {
    book: i64,
    source: i64,
    href: String,
    url: url::Url,
}

/// `<book>/<name>` (the book URL ends in a slash or gets one).
fn card_url(book: &url::Url, name: &str) -> Result<url::Url, EditError> {
    let mut base = book.clone();
    if !base.path().ends_with('/') {
        let p = format!("{}/", base.path());
        base.set_path(&p);
    }
    base.join(name).map_err(|_| EditError::Invalid("Bad address book URL".into()))
}

/// What a write needs of a contact's vCard: its book, the stored copy, and
/// whether the server lets the user write to the book.
struct Located {
    target: CardTarget,
    raw: String,
    etag: Option<String>,
    can_write: bool,
}

fn locate_card(conn: &Connection, contact_id: &str) -> Result<Option<Located>, String> {
    conn.query_row(
        "SELECT b.id, b.source_id, b.remote_id, b.can_write, o.href, o.url_path, o.etag, o.raw
         FROM contacts c JOIN card_books b ON b.id = c.book_id JOIN card_objects o ON o.book_id = b.id AND o.href = c.card_href
         WHERE c.id = ?1",
        [contact_id],
        |r| {
            let remote: String = r.get(2)?;
            let path: String = r.get(5)?;
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, remote, r.get::<_, i64>(3)? != 0, r.get::<_, String>(4)?, path, r.get::<_, Option<String>>(6)?, r.get::<_, String>(7)?))
        },
    )
    .optional()
    .map_err(|e| e.to_string())
    .map(|o| {
        o.and_then(|(book, source, remote, can_write, href, path, etag, raw)| {
            let mut url = url::Url::parse(&remote).ok()?;
            url.set_path(&path);
            url.set_query(None);
            Some(Located { target: CardTarget { book, source, href, url }, raw, etag, can_write })
        })
    })
}

impl CalDavAccounts {
    /// The account's password and URL, opened.
    pub(crate) async fn credentials(&self, user: &str, id: i64, row: &Row) -> Result<(String, url::Url), EnableError> {
        let status: String = db::pool::with_user_db(&self.pool, user, move |c| {
            c.query_row("SELECT status FROM cal_sources WHERE id = ?1", [id], |r| r.get(0)).map_err(|e| e.to_string())
        })
        .await
        .map_err(EnableError::Internal)?;
        if status == "needs_auth" {
            return Err(EnableError::NeedsAuth);
        }
        let password = row.secret_enc.as_deref().and_then(|s| self.secrets.open(&password_aad(user, id), s)).map(|(p, _)| String::from_utf8_lossy(&p).into_owned());
        let account_url = self.secrets.open(&url_aad(user, id), &row.url_enc).and_then(|(u, _)| url::Url::parse(&String::from_utf8_lossy(&u)).ok());
        match (password, account_url) {
            (Some(p), Some(u)) => Ok((p, u)),
            _ => Err(EnableError::Discovery(FetchFail::new(codes::AUTH).detail("unreadable"))),
        }
    }

    /// The address-book home and books of an account (none found: `no_carddav`).
    pub(crate) async fn find_books(&self, session: &DavSession<'_>, account_url: &url::Url, preset: Option<&str>) -> Result<(url::Url, Vec<RemoteBook>), FetchFail> {
        let candidates = carddav::candidates(account_url, preset);
        let home = carddav::discover_home(session, &candidates).await?;
        let books = carddav::list_books(session, &home).await?;
        if books.is_empty() {
            return Err(FetchFail::new(codes::NO_CARDDAV));
        }
        Ok((home, books))
    }

    /// Turn an account's Contacts on (its address books found first; nothing
    /// saved when that fails) or off. The caller then syncs ([`Self::user_changed`]).
    pub async fn set_contacts(self: &Arc<Self>, user: &str, id: i64, on: bool) -> Result<(), EnableError> {
        let row = db::pool::with_user_db(&self.pool, user, move |c| load(c, id)).await.map_err(EnableError::Internal)?.ok_or(EnableError::NotFound)?;
        if !on {
            if !row.calendars && !row.tasks {
                return Err(EnableError::LastService);
            }
            let found = db::pool::with_user_db(&self.pool, user, move |c| disable(c, id)).await.map_err(|e| EnableError::Internal(e.to_string()))?;
            return if found { Ok(()) } else { Err(EnableError::NotFound) };
        }
        let (password, account_url) = self.credentials(user, id, &row).await?;
        let session = DavSession::new(&self.http, &row.login, &password, row.origins.clone(), AuthState::from_stored(row.auth.as_deref()));
        let (home, books) = match self.find_books(&session, &account_url, row.preset.as_deref()).await {
            Ok(f) => f,
            Err(f) => {
                if f.code == codes::AUTH {
                    self.failed(user, id, &row, &f).await;
                }
                return Err(EnableError::Discovery(f));
            }
        };
        let origins = session.origins();
        let home = home.to_string();
        db::pool::with_user_db(&self.pool, user, move |c| enable(c, id, &home, &origins, &books)).await.map_err(EnableError::Internal)
    }

    /// Sync the account's address books (in an account's sync). A refused
    /// password is the account's failure; anything else is recorded as the
    /// contacts' status and the account's sync goes on.
    pub(crate) async fn sync_contacts(&self, user: &str, id: i64, row: &Row, session: &DavSession<'_>) -> Result<(), FetchFail> {
        let _ = db::pool::with_user_db(&self.pool, user, move |c| reread_cards(c, id)).await;
        let result = self.sync_books(user, id, row, session).await;
        let now = now();
        let fail = result.as_ref().err().cloned();
        let _ = db::pool::with_user_db(&self.pool, user, move |c| record_contacts(c, id, now, fail.as_ref())).await;
        match result {
            // Contacts alone: their failure is the account's.
            Err(f) if f.code == codes::AUTH || (!row.calendars && !row.tasks) => Err(f),
            _ => Ok(()),
        }
    }

    async fn sync_books(&self, user: &str, id: i64, row: &Row, session: &DavSession<'_>) -> Result<(), FetchFail> {
        let internal_fail = |e: String| FetchFail::new(codes::HTTP_STATUS).detail(e);
        let home = row.card_home.as_deref().and_then(|h| url::Url::parse(h).ok()).ok_or_else(|| FetchFail::new(codes::NO_CARDDAV))?;
        let listed = carddav::list_books(session, &home).await?;
        let by_key: HashMap<String, RemoteBook> = listed.iter().map(|b| (calendar_key(b.url.as_str()), b.clone())).collect();
        db::pool::with_user_db(&self.pool, user, move |c| apply_books(c, id, &listed)).await.map_err(internal_fail)?;
        let books = db::pool::with_user_db(&self.pool, user, move |c| book_rows(c, id)).await.map_err(internal_fail)?;
        for book in books.into_iter().filter(|b| b.enabled) {
            let Some(remote) = by_key.get(&calendar_key(&book.url)) else { continue };
            let batch = self.sync_book(user, session, &book, remote).await?;
            let book_id = book.id;
            db::pool::with_user_db(&self.pool, user, move |c| store_book_batch(c, id, book_id, &batch)).await.map_err(|e| match e.as_str() {
                codes::TOO_MANY_EVENTS => FetchFail::new(codes::TOO_MANY_EVENTS),
                codes::TOO_LARGE => FetchFail::new(codes::TOO_LARGE).detail("account"),
                _ => internal_fail(e),
            })?;
        }
        Ok(())
    }

    /// What changed in one book, fetched (not stored yet).
    async fn sync_book(&self, user: &str, session: &DavSession<'_>, book: &BookRow, remote: &RemoteBook) -> Result<BookBatch, FetchFail> {
        let book_id = book.id;
        let known = db::pool::with_user_db(&self.pool, user, move |c| stored_card_etags(c, book_id))
            .await
            .map_err(|e| FetchFail::new(codes::HTTP_STATUS).detail(e))?;
        let mut batch = BookBatch { sync_token: book.sync_token.clone(), ctag: remote.ctag.clone(), ..BookBatch::default() };
        let changed = |m: &Member| m.etag.is_none() || known.get(&m.key) != Some(&m.etag);
        let mut synced = None;
        if remote.sync_supported || book.sync_token.is_some() {
            match caldav::sync_collection(session, &remote.url, book.sync_token.as_deref()).await {
                Ok(c) => synced = Some(c),
                Err(f) if book.sync_token.is_none() && matches!(f.code, codes::HTTP_STATUS | codes::DENIED | codes::NOT_FOUND | codes::BAD_RESPONSE) => {}
                Err(f) => return Err(f),
            }
        }
        let wanted: Vec<Member> = if let Some(changes) = synced {
            batch.sync_token = changes.token.clone();
            batch.deletes = changes.deleted;
            if changes.full {
                batch.keep_only = Some(changes.changed.iter().map(|m| m.key.clone()).collect());
            }
            changes.changed.into_iter().filter(changed).collect()
        } else if remote.ctag.is_some() && remote.ctag == book.ctag {
            Vec::new()
        } else {
            let members = caldav::list_etags(session, &remote.url).await?;
            batch.keep_only = Some(members.iter().map(|m| m.key.clone()).collect());
            members.into_iter().filter(changed).collect()
        };
        if wanted.len() as i64 > MAX_CARDS_PER_BOOK {
            return Err(FetchFail::new(codes::TOO_MANY_EVENTS));
        }
        let fetched = if wanted.is_empty() { Vec::new() } else { carddav::multiget(session, &remote.url, &wanted, crate::dav::collection::fetch_budget(MAX_CARD_BYTES)).await? };
        let paths: HashMap<&str, String> = wanted.iter().map(|m| (m.key.as_str(), m.url.path().to_string())).collect();
        for (key, got) in fetched {
            match got {
                Fetched::Object { etag, data } => {
                    let path = paths.get(key.as_str()).cloned().unwrap_or_default();
                    batch.upserts.push((key, path, etag, data));
                }
                Fetched::Gone => batch.deletes.push(key),
                Fetched::Skipped => {}
            }
        }
        Ok(batch)
    }

    // -----------------------------------------------------------------------
    // Writes
    // -----------------------------------------------------------------------

    async fn store_card(&self, user: &str, t: &CardTarget, etag: Option<&str>, raw: &str) -> Result<(), EditError> {
        let (book, href, path, etag, raw) = (t.book, t.href.clone(), t.url.path().to_string(), etag.map(str::to_string), raw.to_string());
        let source = t.source;
        db::pool::with_user_db(&self.pool, user, move |c| {
            let tx = crate::db::write_tx(c).map_err(|e| e.to_string())?;
            // Switched off (or gone) meanwhile: not kept, as in a sync.
            let on = tx
                .query_row("SELECT enabled FROM card_books WHERE id = ?1 AND source_id = ?2", [book, source], |r| r.get::<_, i64>(0))
                .optional()
                .map_err(|e| e.to_string())?;
            if on != Some(1) {
                return Ok(false);
            }
            put_card(&tx, book, &href, &path, etag.as_deref(), &raw)?;
            tx.commit().map_err(|e| e.to_string())?;
            Ok(true)
        })
        .await
        .map_err(internal)?
        .then_some(())
        .ok_or(EditError::NotFound)
    }

    async fn forget_card(&self, user: &str, t: &CardTarget) -> Result<(), EditError> {
        let (book, href) = (t.book, t.href.clone());
        db::pool::with_user_db(&self.pool, user, move |c| remove_card(c, book, &href)).await.map_err(|e| internal(e.to_string()))
    }

    /// The server's copy of a card, stored. `None`: it is gone (forgotten here too).
    async fn refetch_card(&self, user: &str, session: &DavSession<'_>, t: &CardTarget) -> Result<Option<(String, Option<String>)>, EditError> {
        match carddav::get(session, &t.url).await? {
            Fetched::Object { etag, data } => {
                self.store_card(user, t, etag.as_deref(), &data).await?;
                Ok(Some((data, etag)))
            }
            Fetched::Gone => {
                self.forget_card(user, t).await?;
                Ok(None)
            }
            Fetched::Skipped => Err(EditError::Server(FetchFail::new(codes::TOO_LARGE))),
        }
    }

    /// Store what was written: the body sent when the server gave an etag for it, else its copy.
    async fn after_card_put(&self, user: &str, session: &DavSession<'_>, t: &CardTarget, etag: Option<String>, body: &str) -> Result<(), EditError> {
        match etag {
            Some(e) => self.store_card(user, t, Some(&e), body).await,
            None => self.refetch_card(user, session, t).await.map(|_| ()),
        }
    }

    async fn contact_after(&self, user: &str, t: &CardTarget) -> Result<Contact, EditError> {
        let (book, href) = (t.book, t.href.clone());
        db::pool::with_user_db(&self.pool, user, move |c| contact_of_card(c, book, &href))
            .await
            .map_err(|e| internal(e.to_string()))?
            .ok_or_else(|| EditError::Invalid("Another contact already has this address".into()))
    }

    fn session_for<'a>(&'a self, row: &Row, password: &str) -> DavSession<'a> {
        DavSession::new(&self.http, &row.login, password, row.origins.clone(), AuthState::from_stored(row.auth.as_deref()))
    }

    /// Create a contact in an address book. Returns the contact made from it.
    pub async fn create_contact(&self, user: &str, book: i64, fields: &Fields) -> Result<Contact, EditError> {
        let fields = fields.clone().cleaned();
        if fields.is_blank() {
            return Err(EditError::Invalid("A contact needs a name, an address, a phone number or a company".into()));
        }
        let (source, remote, can_write) = db::pool::with_user_db(&self.pool, user, move |c| {
            c.query_row(
                "SELECT b.source_id, b.remote_id, b.can_write FROM card_books b JOIN cal_sources s ON s.id = b.source_id
                 WHERE b.id = ?1 AND s.contacts = 1 AND b.enabled = 1",
                [book],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)? != 0)),
            )
            .optional()
            .map_err(|e| e.to_string())
        })
        .await
        .map_err(internal)?
        .ok_or(EditError::NotFound)?;
        if !can_write {
            return Err(EditError::ReadOnly);
        }
        // Refused before anything is written: a card left on the server
        // would come back as a second one when the user tries again.
        let check = fields.clone();
        if !db::pool::with_user_db(&self.pool, user, move |c| would_get_contact(c, book, &check)).await.map_err(|e| internal(e.to_string()))? {
            return Err(EditError::Invalid("Another contact already has this address".into()));
        }
        let (row, password) = self.edit_session(user, source).await?;
        let session = self.session_for(&row, &password);
        let uid = uuid::Uuid::new_v4().to_string();
        let body = vcard::new_card(&uid, &fields, chrono::Utc::now());
        let book_url = url::Url::parse(&remote).map_err(|_| EditError::NotFound)?;
        let url = card_url(&book_url, &format!("{uid}.vcf"))?;
        let t = CardTarget { book, source, href: dav::path_key(url.path()), url };
        let r = async {
            match carddav::put(&session, &t.url, &body, Precondition::Create).await? {
                Written::Done { etag } => self.after_card_put(user, &session, &t, etag, &body).await,
                Written::Conflict | Written::Gone => Err(EditError::Conflict),
            }
        }
        .await;
        if let Err(e) = &r {
            self.note_failure(user, source, &row, e).await;
        }
        r?;
        self.contact_after(user, &t).await
    }

    async fn locate_contact(&self, user: &str, contact_id: &str) -> Result<Located, EditError> {
        let id = contact_id.to_string();
        let found = db::pool::with_user_db(&self.pool, user, move |c| locate_card(c, &id)).await.map_err(internal)?.ok_or(EditError::NotFound)?;
        if !found.can_write {
            return Err(EditError::ReadOnly);
        }
        Ok(found)
    }

    /// Change a contact that comes from a vCard: the card changed where it
    /// differs, written back. Returns the contact as stored after.
    pub async fn update_contact(&self, user: &str, contact_id: &str, fields: &Fields) -> Result<Contact, EditError> {
        let fields = fields.clone().cleaned();
        if fields.is_blank() {
            return Err(EditError::Invalid("A contact needs a name, an address, a phone number or a company".into()));
        }
        let Located { target: t, raw, etag, .. } = self.locate_contact(user, contact_id).await?;
        let (row, password) = self.edit_session(user, t.source).await?;
        let session = self.session_for(&row, &password);
        // What the user changed is what differs from the card as stored
        // (what they saw); on a card changed elsewhere meanwhile only that is
        // written, the rest stays as the server has it now.
        let had = vcard::parse(&raw).map(|c| c.fields.cleaned());
        let fields = match &had {
            Some(h) => fields.spelled_as(h),
            None => fields,
        };
        let r = self
            .write_card(user, &session, &t, raw, etag, |raw| {
                let target = match (&had, vcard::parse(raw)) {
                    (Some(had), Some(now)) => fields.changes_onto(had, &now.fields.cleaned()),
                    _ => fields.clone(),
                };
                Ok(vcard::edit(raw, &target, chrono::Utc::now()))
            })
            .await;
        if let Err(e) = &r {
            self.note_failure(user, t.source, &row, e).await;
        }
        r?;
        if let Some(had) = had {
            let (id, wanted) = (contact_id.to_string(), fields.clone());
            db::pool::with_user_db(&self.pool, user, move |c| keep_edit(c, &id, &had, &wanted)).await.map_err(|e| internal(e.to_string()))?;
        }
        self.contact_after(user, &t).await
    }

    /// Delete a contact that comes from a vCard, on the server too.
    pub async fn delete_contact(&self, user: &str, contact_id: &str) -> Result<(), EditError> {
        let Located { target: t, etag, .. } = self.locate_contact(user, contact_id).await?;
        let (row, password) = self.edit_session(user, t.source).await?;
        let session = self.session_for(&row, &password);
        let mut current = etag;
        let r = async {
            for attempt in 0..2 {
                if current.is_none() {
                    match self.refetch_card(user, &session, &t).await? {
                        Some((_, e)) => current = e,
                        None => return Ok(()),
                    }
                }
                let Some(e) = current.clone() else { return Err(EditError::Server(FetchFail::new(codes::BAD_RESPONSE).detail("no etag"))) };
                match caldav::delete(&session, &t.url, &e).await? {
                    Written::Done { .. } | Written::Gone => {
                        self.forget_card(user, &t).await?;
                        // A contact that was Rave's own before goes too: the user deleted it.
                        let id = contact_id.to_string();
                        db::pool::with_user_db(&self.pool, user, move |c| crate::db::contacts::delete_contact(c, &id).map(|_| ()))
                            .await
                            .map_err(|e| internal(e.to_string()))?;
                        return Ok(());
                    }
                    Written::Conflict if attempt == 0 => current = None,
                    Written::Conflict => return Err(EditError::Conflict),
                }
            }
            Err(EditError::Conflict)
        }
        .await;
        if let Err(e) = &r {
            self.note_failure(user, t.source, &row, e).await;
        }
        r
    }

    /// Before a move or a merge deletes contact `from`'s card: what Rave
    /// does not read of it ([`vcard::unread_lines`]: a URL, a nickname,
    /// categories...) that contact `into`'s card lacks. Reads only: the plan
    /// is kept before [`Self::add_lines`] writes it.
    pub async fn plan_lines(&self, user: &str, from: &str, into: &str) -> Result<Vec<Vec<String>>, EditError> {
        let Located { raw: from_raw, .. } = self.locate_contact(user, from).await?;
        let items = vcard::unread_lines(&from_raw);
        if items.is_empty() {
            return Ok(Vec::new());
        }
        let Located { raw, .. } = self.locate_contact(user, into).await?;
        Ok(vcard::lacking_lines(&raw, &items))
    }

    /// Add to contact `into`'s card those of `items` it lacks (a PUT with
    /// `If-Match`; nothing when it has them all).
    pub async fn add_lines(&self, user: &str, into: &str, items: &[Vec<String>]) -> Result<(), EditError> {
        self.change_card(user, into, |raw| Ok(vcard::with_lines(raw, items))).await
    }

    /// Take `items` ([`Self::add_lines`]) out of contact `into`'s card again
    /// (those still there, by what they hold).
    pub async fn drop_lines(&self, user: &str, into: &str, items: &[Vec<String>]) -> Result<(), EditError> {
        self.change_card(user, into, |raw| Ok(vcard::without_lines(raw, items))).await
    }

    /// Write contact `id`'s card as `plan` changes it (see [`Self::write_card`]).
    async fn change_card(&self, user: &str, id: &str, plan: impl Fn(&str) -> Result<Option<String>, EditError>) -> Result<(), EditError> {
        let Located { target: t, raw, etag, .. } = self.locate_contact(user, id).await?;
        let (row, password) = self.edit_session(user, t.source).await?;
        let session = self.session_for(&row, &password);
        let r = self.write_card(user, &session, &t, raw, etag, plan).await;
        if let Err(e) = &r {
            self.note_failure(user, t.source, &row, e).await;
        }
        r
    }

    /// Delete a contact's card only as it was read: `If-Match` with `etag`
    /// (none known: the card is fetched and must still be `raw`), and a
    /// newer copy at the server (412) is not deleted but refused
    /// ([`EditError::Conflict`]), never tried again with the newer etag. For
    /// the deletes of a move or a merge, whose values were taken from the
    /// card as it was read.
    pub async fn delete_contact_exact(&self, user: &str, contact_id: &str, etag: Option<&str>, raw: &str) -> Result<(), EditError> {
        let Located { target: t, .. } = self.locate_contact(user, contact_id).await?;
        let (row, password) = self.edit_session(user, t.source).await?;
        let session = self.session_for(&row, &password);
        let r = async {
            let e = match etag {
                Some(e) => e.to_string(),
                None => match self.refetch_card(user, &session, &t).await? {
                    Some((now, Some(e))) if now == raw => e,
                    Some(_) => return Err(EditError::Conflict),
                    None => return Ok(()),
                },
            };
            match caldav::delete(&session, &t.url, &e).await? {
                Written::Done { .. } | Written::Gone => {
                    self.forget_card(user, &t).await?;
                    let id = contact_id.to_string();
                    db::pool::with_user_db(&self.pool, user, move |c| crate::db::contacts::delete_contact(c, &id).map(|_| ()))
                        .await
                        .map_err(|e| internal(e.to_string()))
                }
                Written::Conflict => Err(EditError::Conflict),
            }
        }
        .await;
        if let Err(e) = &r {
            self.note_failure(user, t.source, &row, e).await;
        }
        r
    }

    /// Read a contact's card from its server again and store it (a read-only
    /// book's too). `false`: the card is gone there (forgotten here too).
    pub async fn reread_contact(&self, user: &str, contact_id: &str) -> Result<bool, EditError> {
        let id = contact_id.to_string();
        let found = db::pool::with_user_db(&self.pool, user, move |c| locate_card(c, &id)).await.map_err(internal)?.ok_or(EditError::NotFound)?;
        let (row, password) = self.edit_session(user, found.target.source).await?;
        let session = self.session_for(&row, &password);
        let r = self.refetch_card(user, &session, &found.target).await;
        if let Err(e) = &r {
            self.note_failure(user, found.target.source, &row, e).await;
        }
        Ok(r?.is_some())
    }

    /// Put a deleted card back in `book` at its old path, as it was (`raw`),
    /// with `If-None-Match: *`: a card there already with the same values
    /// (put back by an earlier try) is kept as the server has it; another
    /// card at the path is a conflict. Returns its href.
    pub async fn restore_card(&self, user: &str, book: i64, path: &str, raw: &str) -> Result<String, EditError> {
        let (source, remote, can_write) = db::pool::with_user_db(&self.pool, user, move |c| {
            c.query_row(
                "SELECT b.source_id, b.remote_id, b.can_write FROM card_books b JOIN cal_sources s ON s.id = b.source_id
                 WHERE b.id = ?1 AND s.contacts = 1 AND b.enabled = 1",
                [book],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)? != 0)),
            )
            .optional()
            .map_err(|e| e.to_string())
        })
        .await
        .map_err(internal)?
        .ok_or(EditError::NotFound)?;
        if !can_write {
            return Err(EditError::ReadOnly);
        }
        let mut url = url::Url::parse(&remote).map_err(|_| EditError::NotFound)?;
        url.set_path(path);
        url.set_query(None);
        let t = CardTarget { book, source, href: dav::path_key(url.path()), url };
        let (row, password) = self.edit_session(user, source).await?;
        let session = self.session_for(&row, &password);
        let r = async {
            match carddav::put(&session, &t.url, raw, Precondition::Create).await? {
                Written::Done { etag } => self.after_card_put(user, &session, &t, etag, raw).await,
                // A card there already: put back by an earlier try only if
                // it is this one (another card at the path is not taken for it).
                Written::Conflict => match self.refetch_card(user, &session, &t).await? {
                    Some((now, _)) if now == raw || vcard::parse(&now).map(|c| c.fields.cleaned()) == vcard::parse(raw).map(|c| c.fields.cleaned()) => Ok(()),
                    _ => Err(EditError::Conflict),
                },
                Written::Gone => Err(EditError::Conflict),
            }
        }
        .await;
        if let Err(e) = &r {
            self.note_failure(user, source, &row, e).await;
        }
        r?;
        Ok(t.href)
    }

    /// Write a card changed by `plan` with its etag; a 412 fetches the card,
    /// plans again on it and tries once more. `plan` giving `None`: nothing to write.
    async fn write_card(
        &self,
        user: &str,
        session: &DavSession<'_>,
        t: &CardTarget,
        mut raw: String,
        mut etag: Option<String>,
        plan: impl Fn(&str) -> Result<Option<String>, EditError>,
    ) -> Result<(), EditError> {
        for attempt in 0..2 {
            if etag.is_none() {
                match self.refetch_card(user, session, t).await? {
                    Some((r, e)) => {
                        raw = r;
                        etag = e;
                    }
                    None => return Err(EditError::Conflict),
                }
            }
            let Some(current) = etag.clone() else { return Err(EditError::Server(FetchFail::new(codes::BAD_RESPONSE).detail("no etag"))) };
            let Some(body) = plan(&raw)? else { return Ok(()) };
            match carddav::put(session, &t.url, &body, Precondition::Match(&current)).await? {
                Written::Done { etag } => return self.after_card_put(user, session, t, etag, &body).await,
                Written::Gone => {
                    self.forget_card(user, t).await?;
                    return Err(EditError::Conflict);
                }
                Written::Conflict => match self.refetch_card(user, session, t).await? {
                    Some((r, e)) if attempt == 0 => {
                        raw = r;
                        etag = e;
                    }
                    _ => return Err(EditError::Conflict),
                },
            }
        }
        Err(EditError::Conflict)
    }
}

#[cfg(test)]
#[path = "address_books_tests.rs"]
pub(crate) mod tests;

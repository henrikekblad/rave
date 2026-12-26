//! Saving and deleting a contact, for the web's contact form
//! (`routes::contacts`) and AI agents (`crate::mcp`): a contact of an address
//! book (CardDAV, Google) is written to its server first, and a clash with a
//! change made there is a conflict.

use std::sync::Arc;

use serde::Deserialize;
use uuid::Uuid;

use crate::contacts::address_books::BookOwner;
use crate::contacts::vcard::Fields;
use crate::db;
use crate::db::contacts::{Contact, Entry, Kind};
use crate::error::AppError;

/// JSON body for `POST /api/contacts`.
///
/// With the `id` of an existing contact this is a full replace, not a patch:
/// a field left out is its default (empty), so leaving out `phones`,
/// `emails`, `addresses`, `birthday`, `company` or `notes` clears them on the
/// contact (and on its card in an address book). Send the whole contact as
/// `GET /api/contacts/{id}` returns it, changed where wanted; the web
/// interface always does.
///
/// `email` may be empty (or left out): a contact needs a name, an address, a
/// phone number or a company.
#[derive(Deserialize)]
pub struct ContactInput {
    pub id: Option<String>,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub company: String,
    #[serde(default)]
    pub notes: String,
    /// The star; left out: unchanged (a new contact: none). An edit that does
    /// not send it must not unstar the contact (at Google too).
    #[serde(default)]
    pub is_favorite: Option<bool>,
    pub last_contacted: Option<String>,
    #[serde(default)]
    pub contact_count: i64,
    #[serde(default = "default_source")]
    pub source: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    /// What kind of address `email` is.
    #[serde(default)]
    pub email_kind: Kind,
    /// `YYYY-MM-DD`, or `--MM-DD` without the year; anything else is none.
    #[serde(default)]
    pub birthday: String,
    /// Postal addresses, with their kinds.
    #[serde(default)]
    pub addresses: Vec<crate::db::contacts::PostalAddress>,
    /// Phones, and the addresses after `email`, with their kinds (plain
    /// strings are read as entries without one).
    #[serde(default)]
    pub phones: Vec<Entry>,
    #[serde(default)]
    pub emails: Vec<Entry>,
    /// A new contact: the address book (of a calendar & contacts account) to
    /// create it in; none keeps it in Rave only.
    pub book_id: Option<i64>,
}

fn default_source() -> String {
    "manual".to_string()
}


/// Whether a save may remove another contact that has its main address.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Replacing {
    /// The contact form: the user typed the address, so another of Rave's
    /// own contacts with it gives way; one of an address book never does.
    Form,
    /// An AI agent: never; the save is refused.
    Never,
}

/// The refusal when another contact has the address.
fn address_taken() -> AppError {
    AppError::Status {
        status: axum::http::StatusCode::CONFLICT,
        code: crate::error::codes::CONTACT_ADDRESS_TAKEN,
        message: "A contact with that address exists; update that one".to_string(),
    }
}

/// `had` and `wanted` (a book contact before and after an edit) without
/// the entries only Rave keeps (`extra`, what merges brought): what is
/// compared and written to the card. One the stored `card` has as well is
/// the card's and stays.
fn without_rave_only(extra: &db::contacts::LocalExtra, card: Option<&Fields>, had: &mut Fields, wanted: &mut Fields) {
    let only = match card {
        Some(card) => extra.beyond(&card.emails, &card.phones, &card.addresses),
        None => extra.clone(),
    };
    only.strip(&mut had.emails, &mut had.phones, &mut had.addresses);
    only.strip(&mut wanted.emails, &mut wanted.phones, &mut wanted.addresses);
}

/// The entries of the card an address book's contact was made from, as its
/// server keeps it (`None`: no card stored).
async fn stored_card(db_pool_manager: &Arc<db::pool::DbPoolManager>, user: &str, c: &Contact) -> Result<Option<Fields>, AppError> {
    let (Some(book), Some(href)) = (c.book_id, c.card_href.clone()) else { return Ok(None) };
    let raw = db::pool::with_user_db(db_pool_manager, user, move |conn| {
        use rusqlite::OptionalExtension;
        conn.query_row("SELECT raw FROM card_objects WHERE book_id = ?1 AND href = ?2", rusqlite::params![book, href], |r| r.get::<_, String>(0))
            .optional()
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;
    Ok(raw.as_deref().and_then(crate::contacts::vcard::parse).map(|card| card.fields.cleaned()))
}

/// Create or replace a contact (the contact form's `POST /api/contacts`, an
/// agent's create_contact and update_contact), with the choice of [`Replacing`]:
/// a contact of an address book is written to its server first.
pub async fn save_contact(
    user: &str,
    db_pool_manager: &Arc<db::pool::DbPoolManager>,
    body: ContactInput,
    replacing: Replacing,
) -> Result<Contact, AppError> {
    let db_pool_manager = Arc::clone(db_pool_manager);
    let existing = match body.id.clone() {
        Some(id) => db::pool::with_user_db(&db_pool_manager, user, move |conn| db::contacts::get_contact(conn, &id))
            .await
            .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?,
        None => None,
    };
    let is_favorite = body.is_favorite.unwrap_or_else(|| existing.as_ref().is_some_and(|c| c.is_favorite));
    let mut wanted = Fields {
        name: body.name.clone(),
        emails: std::iter::once(Entry { value: body.email.clone(), kind: body.email_kind.clone() }).chain(body.emails.iter().cloned()).collect(),
        phones: body.phones.clone(),
        company: body.company.clone(),
        notes: body.notes.clone(),
        birthday: body.birthday.clone(),
        addresses: body.addresses.clone(),
    }
    .cleaned();
    if wanted.is_blank() {
        return Err(AppError::BadRequest("A contact needs a name, an address, a phone number or a company".to_string())
            .with_code(crate::error::codes::CONTACT_EMPTY));
    }
    // A new address: no line breaks or other control characters in any (they
    // would end a vCard line), and the ones after the first plausible. One the
    // contact already has stays as it is.
    let had: std::collections::HashSet<String> = existing
        .iter()
        .flat_map(|c| std::iter::once(c.email.to_lowercase()).chain(c.emails.iter().map(|e| e.value.to_lowercase())))
        .collect();
    for (i, e) in wanted.emails.iter().enumerate() {
        if had.contains(&e.value.to_lowercase()) {
            continue;
        }
        if e.value.chars().any(char::is_control) || (i > 0 && !db::contacts::is_plausible_address(&e.value)) {
            return Err(AppError::BadRequest(format!("Not an email address: {}", e.value.escape_debug())));
        }
    }

    // Another contact with the main address (exactly, as the unique index
    // and the replacing upsert compare it): only one of Rave's own gives way,
    // and only to the contact form.
    if let Some(main) = wanted.emails.first().map(|e| e.value.clone()).filter(|v| !v.is_empty()) {
        let me = body.id.clone().unwrap_or_default();
        let holder = db::pool::with_user_db(&db_pool_manager, user, move |conn| db::contacts::address_holder(conn, &main, &me))
            .await
            .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;
        if let Some(in_book) = holder
            && (replacing == Replacing::Never || in_book)
        {
            return Err(address_taken());
        }
    }

    // A contact of an address book: the change goes to the server first.
    let linked = existing.as_ref().filter(|c| c.book_id.is_some());
    if let Some(have) = linked {
        let had = Fields {
            name: have.name.clone(),
            emails: std::iter::once(Entry { value: have.email.clone(), kind: have.email_kind.clone() }).chain(have.emails.iter().cloned()).collect(),
            phones: have.phones.clone(),
            company: have.company.clone(),
            notes: have.notes.clone(),
            birthday: have.birthday.clone(),
            addresses: have.addresses.clone(),
        }
        .cleaned();
        // What contacts merged into it brought is kept in Rave only, never
        // written to the card: those of its entries still in the form stay
        // so, those taken out go. An entry the card has as well is the
        // card's: it stays in what is written, or the server would lose it.
        let (mut had, mut wanted, mut kept) = (had, wanted, None);
        if let Some(x) = &have.local_extra {
            kept = Some(x.kept_in(&wanted.emails, &wanted.phones, &wanted.addresses)).filter(|k| k != x);
            let card = stored_card(&db_pool_manager, user, have).await?;
            without_rave_only(x, card.as_ref(), &mut had, &mut wanted);
        }
        let google = matches!(owner_of(&db_pool_manager, user, have.book_id).await?, Some(BookOwner::Google(_)));
        let mut contact = if had == wanted {
            have.clone()
        } else {
            crate::contacts::books::global(&db_pool_manager).update(user, &have.id, &wanted).await.map_err(contact_refusal)?
        };
        if let Some(kept) = kept {
            let id = contact.id.clone();
            contact = db::pool::with_user_db(&db_pool_manager, user, move |conn| {
                crate::contacts::address_books::set_local_extra(conn, &id, Some(&kept))?;
                db::contacts::get_contact(conn, &id)?.ok_or_else(|| "The contact went".to_string())
            })
            .await
            .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;
        }
        // The star: Google's starred group for Google's contacts; in Rave
        // only for any other book's (CardDAV has no favourite of its own,
        // and a read-only book's contacts can still be starred).
        if google && is_favorite != have.is_favorite {
            google_contacts()?.set_starred(&db_pool_manager, user, &have.id, is_favorite).await.map_err(contact_refusal)?;
        }
        contact.is_favorite = is_favorite;
        return save_local(&db_pool_manager, user, contact).await;
    }
    if let (None, Some(book)) = (&existing, body.book_id) {
        let mut contact = crate::contacts::books::global(&db_pool_manager).create(user, book, &wanted).await.map_err(contact_refusal)?;
        if is_favorite && matches!(owner_of(&db_pool_manager, user, Some(book)).await?, Some(BookOwner::Google(_))) {
            google_contacts()?.set_starred(&db_pool_manager, user, &contact.id, true).await.map_err(contact_refusal)?;
        }
        contact.is_favorite = is_favorite;
        return save_local(&db_pool_manager, user, contact).await;
    }

    // Without an address: `email` empty.
    let first = if wanted.emails.is_empty() { Entry::default() } else { wanted.emails.remove(0) };
    let contact = db::pool::with_user_db(&db_pool_manager, user, move |conn| {
        let now: String = conn
            .query_row("SELECT datetime('now')", [], |row| row.get(0))
            .map_err(|e| format!("Database error: {e}"))?;
        let id = body.id.unwrap_or_else(|| Uuid::new_v4().to_string());

        let contact = Contact {
            id,
            email: first.value,
            email_kind: first.kind,
            name: wanted.name,
            company: wanted.company,
            notes: wanted.notes,
            is_favorite,
            last_contacted: body.last_contacted,
            contact_count: body.contact_count,
            source: body.source,
            created_at: if body.created_at.is_empty() {
                now.clone()
            } else {
                body.created_at
            },
            updated_at: if body.updated_at.is_empty() {
                now
            } else {
                body.updated_at
            },
            book_id: None,
            card_href: None,
            phones: wanted.phones,
            emails: wanted.emails,
            // A photo of its own (kept from a Google book) stays.
            photo: existing.as_ref().filter(|c| c.book_id.is_none()).map(|c| c.photo.clone()).unwrap_or_default(),
            birthday: wanted.birthday,
            addresses: wanted.addresses,
            local_extra: None,
            person: None,
        };

        // The user saved this address: another contact with it gives way
        // (never one without an address).
        db::contacts::upsert_contact_replacing(conn, &contact)?;

        Ok(contact)
    })
    .await
    .map_err(|e: String| AppError::InternalError(format!("Database error: {e}")))?;

    Ok(contact)
}

/// Who keeps the address book `book`.
pub(crate) async fn owner_of(pool: &db::pool::DbPoolManager, user: &str, book: Option<i64>) -> Result<Option<BookOwner>, AppError> {
    let Some(book) = book else { return Ok(None) };
    db::pool::with_user_db(pool, user, move |c| crate::contacts::address_books::book_owner(c, book))
        .await
        .map_err(|e| AppError::InternalError(format!("Database error: {e}")))
}

pub(crate) fn google_contacts() -> Result<crate::contacts::google::GoogleContacts<'static>, AppError> {
    crate::calendar::google::global()
        .map(|g| crate::contacts::google::GoogleContacts::new(g))
        .ok_or_else(|| AppError::ServiceUnavailable("Google is not set up on this server".to_string()))
}

/// Store what stays in Rave only (the favourite mark) of a contact the
/// address book's server has written.
pub(crate) async fn save_local(pool: &db::pool::DbPoolManager, user: &str, contact: Contact) -> Result<Contact, AppError> {
    let contact = db::pool::with_user_db(pool, user, move |conn| {
        conn.execute("UPDATE contacts SET is_favorite = ?2 WHERE id = ?1", rusqlite::params![contact.id, contact.is_favorite])
            .map_err(|e| e.to_string())?;
        Ok(contact)
    })
    .await
    .map_err(|e: String| AppError::InternalError(format!("Database error: {e}")))?;
    Ok(contact)
}

/// A write to an address book that did not happen, as an API error.
pub(crate) fn contact_refusal(e: crate::calendar::caldav_accounts::edit::EditError) -> AppError {
    use crate::calendar::caldav_accounts::edit::EditError;
    match e {
        EditError::NotFound => AppError::NotFound("Contact or address book not found".to_string()),
        EditError::Conflict => AppError::Status {
            status: axum::http::StatusCode::CONFLICT,
            code: crate::error::codes::CONTACT_CONFLICT,
            message: "The contact was changed elsewhere and has been reloaded".to_string(),
        },
        other => crate::calendar::errors::caldav_refusal(other),
    }
}

/// Delete a contact (`DELETE /api/contacts/{id}`, an agent's delete_contact):
/// one of an address book on its server first. Not found when there is none.
pub async fn delete_contact(db_pool_manager: &db::pool::DbPoolManager, user: &str, id: &str) -> Result<(), AppError> {
    let linked = db::pool::with_user_db(db_pool_manager, user, {
        let id = id.to_string();
        move |conn| db::contacts::get_contact(conn, &id)
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?
    .and_then(|c| c.book_id);
    if linked.is_some() {
        crate::contacts::books::global(db_pool_manager).delete(user, id).await.map_err(contact_refusal)?;
        return Ok(());
    }
    let deleted = db::pool::with_user_db(db_pool_manager, user, {
        let id = id.to_string();
        move |conn| db::contacts::delete_contact(conn, &id)
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;

    if deleted { Ok(()) } else { Err(AppError::NotFound(format!("Contact '{id}' not found"))) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(emails: &[&str], phones: &[&str]) -> Fields {
        Fields { name: "Bob Example".into(), emails: emails.iter().map(|e| (*e).into()).collect(), phones: phones.iter().map(|p| (*p).into()).collect(), ..Default::default() }
    }

    #[test]
    fn an_entry_the_card_has_too_stays_on_the_card() {
        // A merge brought bob@example.com, which the card has as well, and a
        // work address it lacks; the phone changes the number.
        let extra = db::contacts::LocalExtra { emails: vec!["Bob@Example.com".into(), "bob@work.example.org".into()], ..Default::default() };
        let card = fields(&["bob@example.com"], &["+1 555 0100"]);
        let mut had = fields(&["bob@example.com", "bob@work.example.org"], &["+1 555 0100"]);
        let mut wanted = fields(&["bob@example.com", "bob@work.example.org"], &["+1 555 0101"]);
        without_rave_only(&extra, Some(&card), &mut had, &mut wanted);
        let emails = |f: &Fields| f.emails.iter().map(|e| e.value.clone()).collect::<Vec<_>>();
        assert_eq!(emails(&wanted), ["bob@example.com"], "written to the server: the card's own address kept");
        assert_eq!(emails(&had), ["bob@example.com"]);
        // Without a stored card all of them are Rave's.
        let (mut had, mut wanted) = (fields(&["bob@example.com"], &[]), fields(&["bob@example.com"], &[]));
        without_rave_only(&extra, None, &mut had, &mut wanted);
        assert!(wanted.emails.is_empty() && had.emails.is_empty());
    }
}

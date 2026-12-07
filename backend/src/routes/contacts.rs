use std::sync::Arc;

use axum::extract::{Multipart, Path, Query};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::session::SessionState;
use crate::db;
use crate::contacts::vcard::Fields;
use crate::db::contacts::{Entry, Kind};
use crate::db::contacts::Contact;
use crate::error::AppError;

// ---------------------------------------------------------------------------
// Query / request types
// ---------------------------------------------------------------------------

/// Query parameters for `GET /api/contacts`.
#[derive(Deserialize)]
pub struct ListContactsParams {
    /// Optional search query to filter by name or email.
    pub q: Option<String>,
    /// Maximum number of results (default 50).
    #[serde(default = "default_limit")]
    pub limit: u32,
    /// Offset for pagination (default 0).
    #[serde(default)]
    pub offset: u32,
}

/// Query parameters for `GET /api/contacts/autocomplete`.
#[derive(Deserialize)]
pub struct AutocompleteParams {
    /// Search query (required for autocomplete).
    pub q: Option<String>,
    /// Maximum number of suggestions (default 10).
    #[serde(default = "default_autocomplete_limit")]
    pub limit: u32,
}

/// JSON body for `POST /api/contacts`.
#[derive(Deserialize)]
pub struct CreateContactBody {
    pub id: Option<String>,
    pub email: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub company: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub is_favorite: bool,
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

fn default_limit() -> u32 {
    50
}

fn default_autocomplete_limit() -> u32 {
    10
}

fn default_source() -> String {
    "manual".to_string()
}

// ---------------------------------------------------------------------------
// Response types
// ---------------------------------------------------------------------------

/// Response envelope for `GET /api/contacts`.
#[derive(Serialize)]
pub struct ListContactsResponse {
    pub contacts: Vec<Contact>,
    pub total_count: usize,
}

/// A single autocomplete suggestion.
#[derive(Serialize)]
pub struct AutocompleteSuggestion {
    pub email: String,
    pub name: String,
    pub source: Option<String>,
    /// Unix time the user last sent mail to this address (0 = never).
    #[serde(default)]
    pub last_sent: i64,
    /// Unix time mail from this address last arrived (0 = never).
    #[serde(default)]
    pub last_received: i64,
}

/// Response envelope for `GET /api/contacts/autocomplete`.
#[derive(Serialize)]
pub struct AutocompleteResponse {
    pub suggestions: Vec<AutocompleteSuggestion>,
}

// ---------------------------------------------------------------------------
// Handlers
// ---------------------------------------------------------------------------

/// `GET /api/contacts?q=&limit=50&offset=0`
///
/// Lists contacts with optional search and LIMIT/OFFSET pagination.
pub async fn list_contacts_handler(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Query(params): Query<ListContactsParams>,
) -> Result<Response, AppError> {
    struct ContactsPage {
        contacts: Vec<Contact>,
        total_count: usize,
    }

    let ContactsPage { contacts, total_count } = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
        let query = params.q.as_deref().map(|s| s.trim()).filter(|s| !s.is_empty());
        let limit = params.limit.min(200);

        let contacts = db::contacts::list_contacts(conn, query, limit, params.offset)?;
        let total_count = db::contacts::count_contacts(conn, query)?;

        Ok(ContactsPage { contacts, total_count })
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;

    Ok(Json(ListContactsResponse {
        contacts,
        total_count,
    })
    .into_response())
}

/// `POST /api/contacts`
///
/// Creates or updates a contact. Generates a UUID for `id` if not provided.
pub async fn create_contact_handler(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Json(body): Json<CreateContactBody>,
) -> Result<Response, AppError> {
    if body.email.trim().is_empty() {
        return Err(AppError::BadRequest("Email is required".to_string()).with_code(crate::error::codes::EMAIL_REQUIRED));
    }

    let existing = match body.id.clone() {
        Some(id) => db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| db::contacts::get_contact(conn, &id))
            .await
            .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?,
        None => None,
    };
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
        let mut contact = if had == wanted {
            have.clone()
        } else {
            let service = crate::routes::calendar::caldav_service()?;
            service.update_contact(&session.user_hash, &have.id, &wanted).await.map_err(contact_refusal)?
        };
        contact.is_favorite = body.is_favorite;
        return save_local(&db_pool_manager, &session.user_hash, contact).await;
    }
    if let (None, Some(book)) = (&existing, body.book_id) {
        let service = crate::routes::calendar::caldav_service()?;
        let mut contact = service.create_contact(&session.user_hash, book, &wanted).await.map_err(contact_refusal)?;
        contact.is_favorite = body.is_favorite;
        return save_local(&db_pool_manager, &session.user_hash, contact).await;
    }

    let first = wanted.emails.remove(0);
    let contact = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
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
            is_favorite: body.is_favorite,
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
            photo: String::new(),
            birthday: wanted.birthday,
            addresses: wanted.addresses,
        };

        db::contacts::upsert_contact(conn, &contact)?;

        Ok(contact)
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;

    Ok(Json(contact).into_response())
}

/// Store what stays in Rave only (the favourite mark) of a contact the
/// address book's server has written.
async fn save_local(pool: &db::pool::DbPoolManager, user: &str, contact: Contact) -> Result<Response, AppError> {
    let contact = db::pool::with_user_db(pool, user, move |conn| {
        conn.execute("UPDATE contacts SET is_favorite = ?2 WHERE id = ?1", rusqlite::params![contact.id, contact.is_favorite])
            .map_err(|e| e.to_string())?;
        Ok(contact)
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;
    Ok(Json(contact).into_response())
}

/// A write to an address book that did not happen, as an API error.
fn contact_refusal(e: crate::calendar::caldav_accounts::edit::EditError) -> AppError {
    use crate::calendar::caldav_accounts::edit::EditError;
    match e {
        EditError::NotFound => AppError::NotFound("Contact or address book not found".to_string()),
        EditError::Conflict => AppError::Status {
            status: axum::http::StatusCode::CONFLICT,
            code: crate::error::codes::CONTACT_CONFLICT,
            message: "The contact was changed elsewhere and has been reloaded".to_string(),
        },
        other => crate::routes::calendar::caldav_refusal(other),
    }
}

/// `GET /api/contacts/books`: the address books contacts come from (those
/// with `can_write` take new contacts).
pub async fn books_handler(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
) -> Result<Response, AppError> {
    let books = db::pool::with_user_db(&db_pool_manager, &session.user_hash, crate::calendar::caldav_accounts::contacts::contact_books)
        .await
        .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;
    Ok(Json(serde_json::json!({ "books": books })).into_response())
}

/// `GET /api/contacts/autocomplete?q=al&limit=10`
///
/// Fast autocomplete endpoint. Returns matching contacts as lightweight
/// suggestions with only email, name, and source.
pub async fn autocomplete_handler(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Query(params): Query<AutocompleteParams>,
) -> Result<Response, AppError> {
    let query = params
        .q
        .as_deref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());

    let Some(query) = query else {
        return Ok(Json(AutocompleteResponse {
            suggestions: vec![],
        })
        .into_response());
    };

    let suggestions = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
        // Search contacts first
        let contacts = db::contacts::search_contacts(conn, &query, params.limit)?;
        let recency = db::contacts::address_recency(conn)?;
        let when = |email: &str| recency.get(&email.to_lowercase()).copied().unwrap_or((0, 0));

        // Build suggestions from contacts with deduplication by email (lowercase)
        let mut seen_emails = std::collections::HashSet::new();
        let mut suggestions: Vec<AutocompleteSuggestion> = Vec::new();

        for c in contacts {
            if !db::contacts::is_plausible_address(&c.email) {
                continue;
            }
            let email_lower = c.email.to_lowercase();
            if seen_emails.insert(email_lower) {
                let (last_sent, last_received) = when(&c.email);
                suggestions.push(AutocompleteSuggestion {
                    email: c.email,
                    name: c.name,
                    source: Some("contact".to_string()),
                    last_sent,
                    last_received,
                });
            }
        }

        // If we haven't hit the limit, also search known addresses
        if suggestions.len() < params.limit as usize {
            let remaining = params.limit as usize - suggestions.len();
            let known = db::contacts::search_known_addresses(conn, &query, remaining as u32)?;

            for k in known {
                if !db::contacts::is_plausible_address(&k.email) {
                    continue;
                }
                if !db::contacts::is_plausible_address(&k.email) {
                continue;
            }
            let email_lower = k.email.to_lowercase();
                if seen_emails.insert(email_lower) {
                    let (last_sent, last_received) = when(&k.email);
                    suggestions.push(AutocompleteSuggestion {
                        email: k.email,
                        name: k.name,
                        source: Some("known".to_string()),
                        last_sent,
                        last_received,
                    });
                }
            }
        }

        // Truncate to limit in case we went over
        suggestions.truncate(params.limit as usize);

        Ok(suggestions)
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;

    Ok(Json(AutocompleteResponse { suggestions }).into_response())
}

/// `GET /api/contacts/autocomplete/all`
///
/// Returns all contacts and known addresses for client-side autocomplete.
/// Used for prefetching to enable instant fuzzy search without network latency.
pub async fn autocomplete_all_handler(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
) -> Result<Response, AppError> {
    let suggestions = db::pool::with_user_db(&db_pool_manager, &session.user_hash, |conn| {
        let contacts = db::contacts::list_contacts(conn, None, 50000, 0)?;
        let known = db::contacts::search_known_addresses(conn, "", 50000)?;
        let recency = db::contacts::address_recency(conn)?;
        let when = |email: &str| recency.get(&email.to_lowercase()).copied().unwrap_or((0, 0));

        let mut seen_emails = std::collections::HashSet::new();
        let mut suggestions: Vec<AutocompleteSuggestion> = Vec::new();

        for c in contacts {
            if !db::contacts::is_plausible_address(&c.email) {
                continue;
            }
            let email_lower = c.email.to_lowercase();
            if seen_emails.insert(email_lower) {
                let (last_sent, last_received) = when(&c.email);
                suggestions.push(AutocompleteSuggestion {
                    email: c.email,
                    name: c.name,
                    source: Some("contact".to_string()),
                    last_sent,
                    last_received,
                });
            }
        }

        for k in known {
            if !db::contacts::is_plausible_address(&k.email) {
                continue;
            }
            let email_lower = k.email.to_lowercase();
            if seen_emails.insert(email_lower) {
                let (last_sent, last_received) = when(&k.email);
                suggestions.push(AutocompleteSuggestion {
                    email: k.email,
                    name: k.name,
                    source: Some("known".to_string()),
                    last_sent,
                    last_received,
                });
            }
        }

        Ok(suggestions)
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;

    Ok(Json(AutocompleteResponse { suggestions }).into_response())
}

/// `GET /api/contacts/:id`
///
/// Returns a single contact by id. Returns 404 if not found.
pub async fn get_contact_handler(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    let contact = db::pool::with_user_db(&db_pool_manager, &session.user_hash, {
        let id = id.clone();
        move |conn| db::contacts::get_contact(conn, &id)
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;

    match contact {
        Some(c) => Ok(Json(c).into_response()),
        None => Err(AppError::NotFound(format!("Contact '{id}' not found"))),
    }
}

/// `GET /api/contacts/photos`: the photo of each address that has one
/// (senders' photos), `{"photos": {"<address, lower-case>": {"id", "v"}}}`;
/// an address two contacts share has the first one's.
pub async fn photos_handler(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
) -> Result<Response, AppError> {
    let rows = db::pool::with_user_db(&db_pool_manager, &session.user_hash, db::contacts::photos_by_address)
        .await
        .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;
    let mut photos = serde_json::Map::new();
    for (address, id, v) in rows {
        photos.entry(address).or_insert_with(|| serde_json::json!({ "id": id, "v": v }));
    }
    Ok(Json(serde_json::json!({ "photos": photos })).into_response())
}

/// `GET /api/contacts/:id/photo?v=`: the contact's photo from its vCard
/// (JPEG, PNG, GIF or WebP, never SVG). The version in the URL changes with
/// the photo, so the browser keeps it.
pub async fn photo_handler(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    use axum::http::{header, HeaderValue};
    let photo = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| crate::contacts::address_books::contact_photo(conn, &id))
        .await
        .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?
        .ok_or_else(|| AppError::NotFound("No photo".to_string()))?;
    let mut res = Response::new(axum::body::Body::from(photo.data));
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(photo.mime));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=31536000, immutable"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox"));
    Ok(res)
}

/// `DELETE /api/contacts/:id`
///
/// Deletes a contact by id. Returns 404 if the contact does not exist.
pub async fn delete_contact_handler(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    let linked = db::pool::with_user_db(&db_pool_manager, &session.user_hash, {
        let id = id.clone();
        move |conn| db::contacts::get_contact(conn, &id)
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?
    .is_some_and(|c| c.book_id.is_some());
    if linked {
        let service = crate::routes::calendar::caldav_service()?;
        service.delete_contact(&session.user_hash, &id).await.map_err(contact_refusal)?;
        return Ok(Json(serde_json::json!({ "status": "deleted" })).into_response());
    }
    let deleted = db::pool::with_user_db(&db_pool_manager, &session.user_hash, {
        let id = id.clone();
        move |conn| db::contacts::delete_contact(conn, &id)
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;

    if deleted {
        Ok(Json(serde_json::json!({ "status": "deleted" })).into_response())
    } else {
        Err(AppError::NotFound(format!("Contact '{id}' not found")))
    }
}

// ---------------------------------------------------------------------------
// vCard import/export
// ---------------------------------------------------------------------------

/// Escape special characters in a vCard field value.
fn vcard_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace(',', "\\,")
        .replace(';', "\\;")
        .replace('\n', "\\n")
}

/// Serialize a Contact to vCard 3.0 format.
fn contact_to_vcard(c: &Contact) -> String {
    let mut lines = Vec::new();
    lines.push("BEGIN:VCARD".to_string());
    lines.push("VERSION:3.0".to_string());

    let name = if c.name.is_empty() { &c.email } else { &c.name };
    lines.push(format!("FN:{}", vcard_escape(name)));
    lines.push(format!("N:{};;;;", vcard_escape(name)));
    lines.push(format!("EMAIL:{}", c.email));

    if !c.company.is_empty() {
        lines.push(format!("ORG:{}", vcard_escape(&c.company)));
    }
    if !c.notes.is_empty() {
        lines.push(format!("NOTE:{}", vcard_escape(&c.notes)));
    }
    if let Some(md) = c.birthday.strip_prefix("--") {
        lines.push(format!("BDAY;X-APPLE-OMIT-YEAR=1604:1604-{md}"));
    } else if !c.birthday.is_empty() {
        lines.push(format!("BDAY:{}", c.birthday));
    }

    lines.push("END:VCARD".to_string());
    lines.join("\r\n")
}

/// A parsed vCard entry with optional fields.
struct ParsedVCard {
    name: String,
    email: String,
    company: String,
    notes: String,
}

/// Parse vCard data (potentially multiple entries) from a string.
fn parse_vcards(data: &str) -> Vec<ParsedVCard> {
    let mut results = Vec::new();

    // Unfold continuation lines (lines starting with space or tab are continuations).
    let unfolded = data
        .replace("\r\n ", "")
        .replace("\r\n\t", "")
        .replace("\n ", "")
        .replace("\n\t", "");

    let mut in_vcard = false;
    let mut name = String::new();
    let mut email = String::new();
    let mut company = String::new();
    let mut notes = String::new();

    for line in unfolded.lines() {
        let line = line.trim();

        if line.eq_ignore_ascii_case("BEGIN:VCARD") {
            in_vcard = true;
            name.clear();
            email.clear();
            company.clear();
            notes.clear();
            continue;
        }

        if line.eq_ignore_ascii_case("END:VCARD") {
            if in_vcard && !email.is_empty() {
                results.push(ParsedVCard {
                    name: name.clone(),
                    email: email.clone(),
                    company: company.clone(),
                    notes: notes.clone(),
                });
            }
            in_vcard = false;
            continue;
        }

        if !in_vcard {
            continue;
        }

        // Extract field name and value (handle parameters like EMAIL;TYPE=WORK:...)
        let (field_name, value) = if let Some(colon_pos) = line.find(':') {
            let raw_key = &line[..colon_pos];
            let value = &line[colon_pos + 1..];
            // Strip parameters (e.g., EMAIL;TYPE=WORK -> EMAIL)
            let field = if let Some(semi_pos) = raw_key.find(';') {
                &raw_key[..semi_pos]
            } else {
                raw_key
            };
            // Strip a property group (RFC 6350 §3.3), e.g. ITEM1.EMAIL -> EMAIL,
            // as written by Thunderbird and Apple Contacts.
            let field = field.rsplit('.').next().unwrap_or(field);
            (field.to_uppercase(), value.to_string())
        } else {
            continue;
        };

        // Unescape vCard values
        let value = value
            .replace("\\n", "\n")
            .replace("\\,", ",")
            .replace("\\;", ";")
            .replace("\\\\", "\\");

        match field_name.as_str() {
            "FN"
                if name.is_empty() => {
                    name = value;
                }
            "N"
                // N:Last;First;Middle;Prefix;Suffix — use FN if available, else reconstruct
                if name.is_empty() => {
                    let parts: Vec<&str> = value.splitn(5, ';').collect();
                    let last = parts.first().unwrap_or(&"").trim();
                    let first = parts.get(1).unwrap_or(&"").trim();
                    let combined = format!("{first} {last}").trim().to_string();
                    if !combined.is_empty() {
                        name = combined;
                    }
                }
            "EMAIL"
                if email.is_empty() => {
                    email = value;
                }
            "ORG"
                if company.is_empty() => {
                    company = value;
                }
            "NOTE"
                if notes.is_empty() => {
                    notes = value;
                }
            _ => {}
        }
    }

    results
}

/// `GET /api/contacts/export`
///
/// Export all contacts as a .vcf file download.
pub async fn export_contacts_handler(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
) -> Result<Response, AppError> {
    let contacts = db::pool::with_user_db(&db_pool_manager, &session.user_hash, |conn| {
        db::contacts::list_contacts(conn, None, 10000, 0)
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;

    let vcf: String = contacts
        .iter()
        .map(contact_to_vcard)
        .collect::<Vec<_>>()
        .join("\r\n");

    Ok(Response::builder()
        .header("content-type", "text/vcard; charset=utf-8")
        .header(
            "content-disposition",
            "attachment; filename=\"contacts.vcf\"",
        )
        .body(axum::body::Body::from(vcf))
        .unwrap())
}

/// `GET /api/contacts/{id}/export`
///
/// Export a single contact as a .vcf file download.
pub async fn export_single_contact_handler(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    let contact = db::pool::with_user_db(&db_pool_manager, &session.user_hash, {
        let id = id.clone();
        move |conn| db::contacts::get_contact(conn, &id)
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;

    match contact {
        Some(c) => {
            let vcf = contact_to_vcard(&c);
            // Strip ASCII control characters (U+0000-U+001F and U+007F) from
            // the contact name before using it in the Content-Disposition
            // filename. HeaderValue::from_str routes through is_valid
            // (accepts 0x09, 0x20-0x7E, 0x80-0xFF; rejects 0x00-0x08,
            // 0x0A-0x1F, 0x7F), so non-ASCII UTF-8 bytes are fine.
            let safe_name: String = c.name.chars().filter(|c| !c.is_ascii_control()).collect();
            let filename = if safe_name.is_empty() {
                "contact.vcf".to_string()
            } else {
                format!("{}.vcf", safe_name.replace(' ', "_"))
            };

            Ok(Response::builder()
                .header("content-type", "text/vcard; charset=utf-8")
                .header(
                    "content-disposition",
                    format!("attachment; filename=\"{filename}\""),
                )
                .body(axum::body::Body::from(vcf))
                .map_err(|e| AppError::InternalError(format!("Failed to build response: {e}")))?)
        }
        None => Err(AppError::NotFound(format!("Contact '{id}' not found"))),
    }
}

/// Import response with counts.
#[derive(Serialize)]
pub struct ImportResponse {
    pub created: usize,
    pub updated: usize,
    pub skipped: usize,
}

/// `POST /api/contacts/import`
///
/// Import contacts from an uploaded .vcf file (multipart form data).
pub async fn import_contacts_handler(
    Extension(session): Extension<SessionState>,
    Extension(db_pool_manager): Extension<Arc<db::pool::DbPoolManager>>,
    mut multipart: Multipart,
) -> Result<Response, AppError> {
    // Read the uploaded file content
    let mut vcf_content = String::new();
    if let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::BadRequest(format!("Invalid multipart data: {e}")))?
    {
        let data = field
            .bytes()
            .await
            .map_err(|e| AppError::BadRequest(format!("Failed to read field: {e}")))?;
        vcf_content =
            String::from_utf8(data.to_vec()).map_err(|_| AppError::BadRequest("Invalid UTF-8 in vCard file".to_string()).with_code(crate::error::codes::CONTACTS_IMPORT_INVALID))?;
    }

    if vcf_content.is_empty() {
        return Err(AppError::BadRequest("No file uploaded".to_string()).with_code(crate::error::codes::CONTACTS_IMPORT_INVALID));
    }

    struct ImportCounts {
        created: usize,
        updated: usize,
        skipped: usize,
    }

    let ImportCounts { created, updated, skipped } = db::pool::with_user_db(&db_pool_manager, &session.user_hash, move |conn| {
        let now: String = conn
            .query_row("SELECT datetime('now')", [], |row| row.get(0))
            .map_err(|e| format!("Database error: {e}"))?;

        let parsed = parse_vcards(&vcf_content);

        let mut created = 0usize;
        let mut updated = 0usize;
        let mut skipped = 0usize;

        for entry in &parsed {
            if entry.email.is_empty() {
                skipped += 1;
                continue;
            }

            let existing = db::contacts::get_contact_by_email(conn, &entry.email)?;

            match existing {
                Some(mut c) => {
                    // Merge only empty fields (don't overwrite manual edits).
                    let mut changed = false;
                    if c.name.is_empty() && !entry.name.is_empty() {
                        c.name = entry.name.clone();
                        changed = true;
                    }
                    if c.company.is_empty() && !entry.company.is_empty() {
                        c.company = entry.company.clone();
                        changed = true;
                    }
                    if c.notes.is_empty() && !entry.notes.is_empty() {
                        c.notes = entry.notes.clone();
                        changed = true;
                    }
                    if changed {
                        c.updated_at = now.clone();
                        db::contacts::upsert_contact(conn, &c)?;
                        updated += 1;
                    } else {
                        skipped += 1;
                    }
                }
                None => {
                    let contact = Contact {
                        id: Uuid::new_v4().to_string(),
                        email: entry.email.clone(),
                        name: entry.name.clone(),
                        company: entry.company.clone(),
                        notes: entry.notes.clone(),
                        is_favorite: false,
                        last_contacted: None,
                        contact_count: 0,
                        source: "imported".to_string(),
                        created_at: now.clone(),
                        updated_at: now.clone(),
                        ..Contact::default()
                    };
                    db::contacts::upsert_contact(conn, &contact)?;
                    created += 1;
                }
            }
        }

        Ok(ImportCounts { created, updated, skipped })
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Database error: {e}")))?;

    Ok(Json(ImportResponse {
        created,
        updated,
        skipped,
    })
    .into_response())
}

#[cfg(test)]
mod vcard_tests {
    use super::parse_vcards;

    #[test]
    fn reads_grouped_properties_as_written_by_thunderbird() {
        let vcf = "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:3382 Danske Bocenter\r\nN:Bocenter;3382;Danske;;\r\nITEM1.EMAIL;TYPE=INTERNET:danske.bocenter@danskebank.se\r\nITEM1.X-ABLABEL:\r\nEND:VCARD\r\n\
                   BEGIN:VCARD\r\nVERSION:3.0\r\nITEM1.EMAIL;TYPE=INTERNET:1228358372@qq.com\r\nEND:VCARD\r\n\
                   BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Plain\r\nEMAIL:plain@example.com\r\nEND:VCARD\r\n";
        let cards = parse_vcards(vcf);
        assert_eq!(cards.len(), 3);
        assert_eq!(cards[0].name, "3382 Danske Bocenter");
        assert_eq!(cards[0].email, "danske.bocenter@danskebank.se");
        assert_eq!(cards[1].email, "1228358372@qq.com");
        assert_eq!(cards[1].name, "");
        assert_eq!(cards[2].email, "plain@example.com");
    }
}

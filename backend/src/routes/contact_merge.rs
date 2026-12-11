//! Duplicate contacts and merging them (Contacts → Duplicates;
//! [`crate::contacts::duplicates`], [`crate::contacts::merge`]):
//!
//! - `GET /api/contacts/duplicates` → `{groups, dismissed, phone_country}`;
//!   `?count=1` → `{likely, possible}` (the Duplicates button's badge).
//! - `POST /api/contacts/duplicates/dismiss` `{members: [id, ...]}`: not
//!   duplicates (every pair remembered); `DELETE` with the same body undoes it.
//! - `POST /api/contacts/merge` `{members, survivor, token, fields?}` →
//!   `{id, survivor, removed}`. 409 `CONTACT_MERGE_STALE` when a member
//!   changed since the preview (`token`), `CONTACT_MERGE_NOT_OWN` for a
//!   contact of an address book (not merged in Rave yet),
//!   `CONTACT_ADDRESS_TAKEN` when another contact has the main address.
//! - `POST /api/contacts/merge/all` `{groups: [{members, token}]}`: *Merge
//!   all likely*, one group after the other, each with the suggested fields
//!   and logged on its own (one `batch` id for the run); a group whose members
//!   disagree on a field is left for review. → `{batch, results: [{members,
//!   id?, survivor?, error?}]}`.
//! - `GET /api/contacts/merges` → `{merges}`: the last 30 days.
//! - `POST /api/contacts/merges/{id}/undo` `{mode?: "keep" | "restore"}`:
//!   without a mode, 409 `CONTACT_MERGE_CHANGED` when the contact that stayed
//!   was changed after the merge (the user chooses); `CONTACT_MERGE_LATER`
//!   when it was merged again (that merge is undone first).
//! - `GET /api/contacts/settings` → `{phone_country: {chosen, guessed}}`;
//!   `PUT` `{phone_country: "46" | null}`: the default country calling code
//!   for numbers written without one (null: guessed from the contacts).

use std::sync::Arc;

use axum::extract::{Path, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::json;

use crate::auth::session::SessionState;
use crate::contacts::duplicates;
use crate::contacts::merge::{self, MergeError, MergeInput, UndoError, UndoMode};
use crate::db;
use crate::error::{codes, AppError};

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn internal(e: String) -> AppError {
    AppError::InternalError(format!("Database error: {e}"))
}

fn conflict(code: &'static str, message: &str) -> AppError {
    AppError::Status { status: StatusCode::CONFLICT, code, message: message.to_string() }
}

fn merge_refusal(e: MergeError) -> AppError {
    match e {
        MergeError::Stale => conflict(codes::CONTACT_MERGE_STALE, "These contacts changed since they were shown; review them again"),
        MergeError::NotOwn => conflict(codes::CONTACT_MERGE_NOT_OWN, "Contacts of an address book cannot be merged in Rave yet"),
        MergeError::Conflict => conflict(codes::CONTACT_MERGE_CONFLICT, "These contacts disagree on a field; review them"),
        MergeError::AddressTaken => conflict(codes::CONTACT_ADDRESS_TAKEN, "Another contact has that address"),
        MergeError::Invalid(m) => AppError::BadRequest(m),
        MergeError::Db(e) => internal(e),
    }
}

fn error_code(e: &MergeError) -> &'static str {
    match e {
        MergeError::Stale => codes::CONTACT_MERGE_STALE,
        MergeError::NotOwn => codes::CONTACT_MERGE_NOT_OWN,
        MergeError::Conflict => codes::CONTACT_MERGE_CONFLICT,
        MergeError::AddressTaken => codes::CONTACT_ADDRESS_TAKEN,
        MergeError::Invalid(_) => "BAD_REQUEST",
        MergeError::Db(_) => "INTERNAL_ERROR",
    }
}

#[derive(Deserialize)]
pub struct DuplicatesParams {
    #[serde(default)]
    pub count: Option<u8>,
}

/// `GET /api/contacts/duplicates[?count=1]`.
pub async fn duplicates_handler(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Query(params): Query<DuplicatesParams>,
) -> Result<Response, AppError> {
    let view = db::pool::with_user_db(&pool, &session.user_hash, duplicates::view).await.map_err(internal)?;
    if params.count.unwrap_or(0) != 0 {
        let likely = view.groups.iter().filter(|g| g.likely).count();
        return Ok(Json(json!({ "likely": likely, "possible": view.groups.len() - likely })).into_response());
    }
    Ok(Json(view).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MembersBody {
    pub members: Vec<String>,
}

fn checked_members(members: &[String]) -> Result<(), AppError> {
    if members.len() < 2 || members.len() > merge::MAX_MEMBERS || members.iter().any(|m| m.is_empty() || m.len() > 100) {
        return Err(AppError::BadRequest(format!("Give 2 to {} contacts", merge::MAX_MEMBERS)));
    }
    Ok(())
}

async fn set_dismissed(session: &SessionState, pool: &Arc<db::pool::DbPoolManager>, members: Vec<String>, on: bool) -> Result<Response, AppError> {
    checked_members(&members)?;
    db::pool::with_user_db(pool, &session.user_hash, move |c| duplicates::set_dismissed(c, &members, on, now())).await.map_err(internal)?;
    Ok(Json(json!({ "ok": true })).into_response())
}

/// `POST /api/contacts/duplicates/dismiss`.
pub async fn dismiss_handler(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Json(body): Json<MembersBody>,
) -> Result<Response, AppError> {
    set_dismissed(&session, &pool, body.members, true).await
}

/// `DELETE /api/contacts/duplicates/dismiss`.
pub async fn undismiss_handler(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Json(body): Json<MembersBody>,
) -> Result<Response, AppError> {
    set_dismissed(&session, &pool, body.members, false).await
}

/// `POST /api/contacts/merge`.
pub async fn merge_handler(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Json(body): Json<MergeInput>,
) -> Result<Response, AppError> {
    checked_members(&body.members)?;
    let done = db::pool::with_user_db(&pool, &session.user_hash, move |c| Ok(merge::merge(c, &body, None, now(), false)))
        .await
        .map_err(internal)?
        .map_err(merge_refusal)?;
    Ok(Json(done).into_response())
}

#[derive(Deserialize)]
pub struct BulkGroup {
    pub members: Vec<String>,
    pub token: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BulkBody {
    pub groups: Vec<BulkGroup>,
}

/// Most groups in one *Merge all likely* run.
const MAX_BULK: usize = 500;

/// `POST /api/contacts/merge/all`: sequentially, each group in a
/// transaction of its own (and a log row of its own).
pub async fn merge_all_handler(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Json(body): Json<BulkBody>,
) -> Result<Response, AppError> {
    if body.groups.len() > MAX_BULK {
        return Err(AppError::BadRequest(format!("At most {MAX_BULK} groups at a time")));
    }
    for g in &body.groups {
        checked_members(&g.members)?;
    }
    let batch = uuid::Uuid::new_v4().to_string();
    let mut results = Vec::new();
    for g in body.groups {
        let (members, token, run) = (g.members.clone(), g.token, batch.clone());
        let outcome = db::pool::with_user_db(&pool, &session.user_hash, move |c| {
            let mut loaded = Vec::new();
            for id in &members {
                match db::contacts::get_contact(c, id)? {
                    Some(contact) => loaded.push(contact),
                    None => return Ok(Err(MergeError::Stale)),
                }
            }
            let input = MergeInput { survivor: duplicates::default_survivor(&loaded), members, token, fields: None };
            Ok(merge::merge(c, &input, Some(&run), now(), true))
        })
        .await
        .map_err(internal)?;
        results.push(match outcome {
            Ok(done) => json!({ "members": g.members, "id": done.id, "survivor": done.survivor }),
            Err(e) => json!({ "members": g.members, "error": error_code(&e) }),
        });
    }
    Ok(Json(json!({ "batch": batch, "results": results })).into_response())
}

/// `GET /api/contacts/merges`.
pub async fn merges_handler(Extension(session): Extension<SessionState>, Extension(pool): Extension<Arc<db::pool::DbPoolManager>>) -> Result<Response, AppError> {
    let merges = db::pool::with_user_db(&pool, &session.user_hash, |c| merge::recent(c, now())).await.map_err(internal)?;
    Ok(Json(json!({ "merges": merges })).into_response())
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct UndoBody {
    #[serde(default)]
    pub mode: UndoMode,
}

/// `POST /api/contacts/merges/{id}/undo`.
pub async fn undo_handler(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Path(id): Path<i64>,
    body: axum::body::Bytes,
) -> Result<Response, AppError> {
    // The body is optional (no mode: ask).
    let mode = if body.iter().all(u8::is_ascii_whitespace) {
        UndoMode::Ask
    } else {
        serde_json::from_slice::<UndoBody>(&body).map_err(|e| AppError::BadRequest(format!("Invalid body: {e}")))?.mode
    };
    let done = db::pool::with_user_db(&pool, &session.user_hash, move |c| Ok(merge::undo(c, id, mode, now()))).await.map_err(internal)?;
    match done {
        Ok(undone) => Ok(Json(undone).into_response()),
        Err(UndoError::NotFound) => Err(AppError::NotFound("No such merge".to_string())),
        Err(UndoError::Gone) => Err(conflict(codes::CONTACT_MERGE_GONE, "This merge was undone already or is too old to undo")),
        Err(UndoError::Changed) => Err(conflict(codes::CONTACT_MERGE_CHANGED, "The contact was changed after the merge")),
        Err(UndoError::SurvivorGone(into)) => Err(conflict(codes::CONTACT_MERGE_LATER, "The contact was merged again or deleted; undo that first")
            .with_code(codes::CONTACT_MERGE_LATER)
            .with_detail(into.unwrap_or_default())),
        Err(UndoError::AddressTaken) => Err(conflict(codes::CONTACT_ADDRESS_TAKEN, "Another contact has the address of a contact to restore")),
        Err(UndoError::Db(e)) => Err(internal(e)),
    }
}

/// `GET /api/contacts/settings`.
pub async fn settings_handler(Extension(session): Extension<SessionState>, Extension(pool): Extension<Arc<db::pool::DbPoolManager>>) -> Result<Response, AppError> {
    let country = db::pool::with_user_db(&pool, &session.user_hash, |c| duplicates::phone_country(c, &duplicates::all_contacts(c)?)).await.map_err(internal)?;
    Ok(Json(json!({ "phone_country": country })).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsBody {
    pub phone_country: Option<String>,
}

/// `PUT /api/contacts/settings`.
pub async fn put_settings_handler(
    Extension(session): Extension<SessionState>,
    Extension(pool): Extension<Arc<db::pool::DbPoolManager>>,
    Json(body): Json<SettingsBody>,
) -> Result<Response, AppError> {
    let code = body.phone_country.map(|c| c.trim().trim_start_matches('+').to_string()).filter(|c| !c.is_empty());
    if code.as_deref().is_some_and(|c| !duplicates::valid_country(c)) {
        return Err(AppError::BadRequest("A country calling code is 1 to 3 digits, such as 46".to_string()).with_code(codes::INVALID_SETTING));
    }
    db::pool::with_user_db(&pool, &session.user_hash, move |c| duplicates::set_phone_country(c, code.as_deref())).await.map_err(internal)?;
    settings_handler(Extension(session), Extension(pool)).await
}

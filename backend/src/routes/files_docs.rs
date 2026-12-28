//! Document fields of Files (`crate::files::docs`, design "documents" part
//! 5): the user's document types, correspondents and custom fields
//! (`/api/files/document-fields`), each file's date, correspondent, type,
//! ASN, custom field values and notes (`/api/files/{id}/document`), setting
//! a type or correspondent on many files at once, and the document rules
//! (`/api/files/document-rules`), and reading a file's date or payment
//! details from it again. 404 `FILES_DISABLED` unless FILES_ENABLED.

use axum::extract::Path;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::AppServices;
use crate::auth::session::SessionState;
use crate::error::AppError;
use crate::files::db as fdb;
use crate::files::docs::rules::{self, DocRule, DocRuleBody};
use crate::files::docs::store::{self as ds, DocChange, DocError, DocLists, FileDocument, List, RegexWhy};
use crate::files::ops::{self, publish};
use crate::routes::files::parse_id;

pub mod codes {
    pub const NOT_FOUND: &str = "DOC_NOT_FOUND";
    pub const NAME_TAKEN: &str = "DOC_NAME_TAKEN";
    pub const ASN_TAKEN: &str = "DOC_ASN_TAKEN";
    pub const INVALID: &str = "DOC_INVALID";
    pub const NO_DATE: &str = "DOC_NO_DATE";
    pub const NO_PAYMENT: &str = "DOC_NO_PAYMENT";
    pub const REGEX_INVALID: &str = "DOC_REGEX_INVALID";
    pub const REGEX_GROUP: &str = "DOC_REGEX_GROUP";
}

pub(crate) fn doc_error(e: DocError) -> AppError {
    match e {
        DocError::NotFound => ops::status(StatusCode::NOT_FOUND, codes::NOT_FOUND, "Not found"),
        DocError::Taken(name) => ops::status(StatusCode::CONFLICT, codes::NAME_TAKEN, "That name is already used").with_detail(name),
        DocError::AsnTaken(name) => ops::status(StatusCode::CONFLICT, codes::ASN_TAKEN, "Another file has that ASN").with_detail(name),
        DocError::Invalid(why) => ops::status(StatusCode::BAD_REQUEST, codes::INVALID, why),
        DocError::Regex(RegexWhy::Invalid) => ops::status(StatusCode::BAD_REQUEST, codes::REGEX_INVALID, "The regular expression cannot be used"),
        DocError::Regex(RegexWhy::NoGroup) => {
            ops::status(StatusCode::BAD_REQUEST, codes::REGEX_GROUP, "The regular expression needs a capture group, (...), around the value")
        }
        DocError::Db(e) => AppError::InternalError(format!("Document fields: {e}")),
    }
}

/// Run `f` on the user's database, in one transaction.
pub(crate) async fn drun<T: Send + 'static>(
    services: &AppServices,
    session: &SessionState,
    f: impl FnOnce(&Connection) -> ds::R<T> + Send + 'static,
) -> Result<T, AppError> {
    crate::db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |c| {
        let tx = match c.unchecked_transaction() {
            Ok(tx) => tx,
            Err(e) => return Ok(Err(DocError::from(e))),
        };
        let out = f(&tx);
        if out.is_ok()
            && let Err(e) = tx.commit()
        {
            return Ok(Err(DocError::from(e)));
        }
        Ok(out)
    })
    .await
    .map_err(AppError::InternalError)?
    .map_err(doc_error)
}

// ---------------------------------------------------------------------------
// Lists
// ---------------------------------------------------------------------------

/// `GET /api/files/document-fields`
pub async fn lists(Extension(session): Extension<SessionState>, services: AppServices) -> Result<Response, AppError> {
    Ok(Json(drun(&services, &session, ds::lists).await?).into_response())
}

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct DocNameBody {
    pub name: String,
}

fn list_of(kind: &str) -> Result<List, AppError> {
    match kind {
        "types" => Ok(List::Types),
        "correspondents" => Ok(List::Correspondents),
        _ => Err(doc_error(DocError::NotFound)),
    }
}

async fn changed_lists(services: &AppServices, session: &SessionState) -> Result<Response, AppError> {
    let l: DocLists = drun(services, session, ds::lists).await?;
    // Lists show names: a rename or delete changes what the files show.
    publish(&services.base(), session, Vec::new(), Vec::new()).await;
    Ok(Json(l).into_response())
}

/// `POST /api/files/document-fields/{types|correspondents}`
pub async fn add_named(Extension(session): Extension<SessionState>, services: AppServices, Path(kind): Path<String>, Json(body): Json<DocNameBody>) -> Result<Response, AppError> {
    let list = list_of(&kind)?;
    let now = crate::files::now();
    drun(&services, &session, move |c| ds::add_named(c, list, &body.name, now)).await?;
    changed_lists(&services, &session).await
}

/// `PATCH /api/files/document-fields/{types|correspondents}/{id}`: rename.
pub async fn rename_named(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path((kind, id)): Path<(String, String)>,
    Json(body): Json<DocNameBody>,
) -> Result<Response, AppError> {
    let (list, id) = (list_of(&kind)?, parse_id(&id)?);
    drun(&services, &session, move |c| ds::rename_named(c, list, id, &body.name)).await?;
    changed_lists(&services, &session).await
}

/// `DELETE /api/files/document-fields/{types|correspondents}/{id}`
pub async fn delete_named(Extension(session): Extension<SessionState>, services: AppServices, Path((kind, id)): Path<(String, String)>) -> Result<Response, AppError> {
    let (list, id) = (list_of(&kind)?, parse_id(&id)?);
    drun(&services, &session, move |c| ds::delete_named(c, list, id)).await?;
    changed_lists(&services, &session).await
}

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct DocFieldBody {
    pub name: String,
    /// `string`, `number`, `monetary`, `date`, `boolean`, `url`, `select`.
    pub kind: String,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub currency: String,
}

/// `POST /api/files/document-fields/fields`
pub async fn add_field(Extension(session): Extension<SessionState>, services: AppServices, Json(body): Json<DocFieldBody>) -> Result<Response, AppError> {
    let now = crate::files::now();
    drun(&services, &session, move |c| ds::add_field(c, &body.name, &body.kind, &body.options, &body.currency, now)).await?;
    changed_lists(&services, &session).await
}

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct DocFieldPatch {
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub name: Option<String>,
    /// `select`: the options (one taken away is taken from the files).
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub options: Option<Vec<String>>,
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub currency: Option<String>,
}

/// `PATCH /api/files/document-fields/fields/{id}` (the kind stays).
pub async fn update_field(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>, Json(body): Json<DocFieldPatch>) -> Result<Response, AppError> {
    let id = parse_id(&id)?;
    drun(&services, &session, move |c| ds::update_field(c, id, body.name.as_deref(), body.options.as_deref(), body.currency.as_deref())).await?;
    changed_lists(&services, &session).await
}

/// `DELETE /api/files/document-fields/fields/{id}`: with its values.
pub async fn delete_field(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let id = parse_id(&id)?;
    drun(&services, &session, move |c| ds::delete_field(c, id)).await?;
    changed_lists(&services, &session).await
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct NextAsnResponse {
    pub asn: i64,
}

/// `GET /api/files/document-fields/next-asn`: one more than the highest.
pub async fn next_asn(Extension(session): Extension<SessionState>, services: AppServices) -> Result<Response, AppError> {
    let asn = drun(&services, &session, ds::next_asn).await?;
    Ok(Json(NextAsnResponse { asn }).into_response())
}

// ---------------------------------------------------------------------------
// A file's document
// ---------------------------------------------------------------------------

async fn publish_file(services: &AppServices, session: &SessionState, id: i64) {
    let parent = ops::run(&services.base(), session, move |c| fdb::get(c, id).map(|f| f.parent_id.unwrap_or(0))).await.unwrap_or(0);
    publish(&services.base(), session, vec![parent], vec![id]).await;
}

/// `GET /api/files/{id}/document`
pub async fn document(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let id = parse_id(&id)?;
    Ok(Json(drun(&services, &session, move |c| ds::document(c, id)).await?).into_response())
}

/// `PATCH /api/files/{id}/document`: date, correspondent, type, ASN, custom fields.
pub async fn patch_document(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>, Json(body): Json<DocChange>) -> Result<Response, AppError> {
    let id = parse_id(&id)?;
    let now = crate::files::now();
    let doc: FileDocument = drun(&services, &session, move |c| {
        ds::apply(c, id, &body, now)?;
        ds::document(c, id)
    })
    .await?;
    publish_file(&services, &session, id).await;
    Ok(Json(doc).into_response())
}

/// The file's text as the Files search read it (empty: none, or not yet).
async fn file_text(services: &AppServices, session: &SessionState, id: i64) -> String {
    let user = session.user_hash.clone();
    let engine = services.search_engine.clone();
    if !engine.has_files_index(&user) {
        return String::new();
    }
    tokio::task::spawn_blocking(move || engine.open_files_index(&user).ok().and_then(|ix| ix.get(id)).map(|d| d.text)).await.ok().flatten().unwrap_or_default()
}

/// `POST /api/files/{id}/document/read-date`: the date read from the
/// file's text again (replacing one set before). 422 `DOC_NO_DATE` when
/// the text has none (or is not read yet).
pub async fn read_date(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let id = parse_id(&id)?;
    let text = file_text(&services, &session, id).await;
    let Some(date) = crate::files::docs::date::extract_iso(&text) else {
        return Err(ops::status(StatusCode::UNPROCESSABLE_ENTITY, codes::NO_DATE, "No date found in the file's text"));
    };
    let now = crate::files::now();
    let doc = drun(&services, &session, move |c| {
        ds::replace_auto_date(c, id, &date, now)?;
        ds::document(c, id)
    })
    .await?;
    publish_file(&services, &session, id).await;
    Ok(Json(doc).into_response())
}

#[derive(Debug, Default, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct ReadPaymentBody {
    /// The interface language shown (`sv`): new fields are named in it.
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub lang: Option<String>,
}

/// `POST /api/files/{id}/document/read-payment`: the payment details read
/// from the file's QR codes and text again (`files::docs::payment`), into
/// the fields made for them (again, when deleted). Values set by hand stay.
/// 422 `DOC_NO_PAYMENT` when nothing is found.
pub async fn read_payment(
    Extension(session): Extension<SessionState>,
    services: AppServices,
    Path(id): Path<String>,
    Json(body): Json<ReadPaymentBody>,
) -> Result<Response, AppError> {
    use crate::files::docs::payment;
    let id = parse_id(&id)?;
    // A folder or a file gone: as the document's own answer.
    drun(&services, &session, move |c| ds::document(c, id)).await?;
    let text = file_text(&services, &session, id).await;
    let today = chrono::Utc::now().date_naive();
    let codes = payment::found::payment_codes(payment::run::qr_codes(&services.config, &services.db_pool_manager, &session.user_hash, id).await, today);
    let receipt = drun(&services, &session, move |c| payment::found::receipt_typed(c, id)).await?;
    let found = payment::read_as(&text, &codes, today, receipt);
    // Kept for the details' Payment section too.
    let (f2, t2, c2) = (found.clone(), text.clone(), codes.clone());
    drun(&services, &session, move |c| {
        if let Some(sha) = payment::found::current_sha(c, id)? {
            payment::found::store(c, id, &sha, &t2, Some(c2), &f2)?;
        }
        Ok(())
    })
    .await?;
    let d = found.details;
    if d.is_empty() {
        return Err(ops::status(StatusCode::UNPROCESSABLE_ENTITY, codes::NO_PAYMENT, "No payment details found in the file"));
    }
    let lang = match body.lang.as_deref().and_then(crate::push_text::supported) {
        Some(l) => l,
        None => crate::push_text::lang_for(&services.db_pool_manager, Some(&services.server_db), &session.user_hash).await,
    };
    let now = crate::files::now();
    let doc = drun(&services, &session, move |c| {
        payment::apply::apply(c, id, &d, lang, true, now)?;
        ds::document(c, id)
    })
    .await?;
    publish_file(&services, &session, id).await;
    Ok(Json(doc).into_response())
}

/// `GET /api/files/{id}/document/payment`: the payment details found in
/// the file (`files::docs::payment::found`), for the *Payment* section of
/// its details: kept from when its text was read, or read now (its QR codes
/// too, once per content) and kept. Nothing is written to its fields; an
/// empty list when nothing is found.
pub async fn payment_details(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    use crate::files::docs::payment;
    let id = parse_id(&id)?;
    // A folder or a file gone: as the document's own answer.
    drun(&services, &session, move |c| ds::document(c, id)).await?;
    let text = file_text(&services, &session, id).await;
    let found = payment::run::details(&services.config, &services.db_pool_manager, &session.user_hash, id, text).await.map_err(doc_error)?;
    let found = found.unwrap_or_else(|| payment::found::PaymentDetails::none(id));
    Ok(Json(found).into_response())
}

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct DocNoteBody {
    pub body: String,
}

/// `POST /api/files/{id}/notes`
pub async fn add_note(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>, Json(body): Json<DocNoteBody>) -> Result<Response, AppError> {
    let id = parse_id(&id)?;
    let (author, now) = (session.email.clone(), crate::files::now());
    let doc = drun(&services, &session, move |c| {
        ds::add_note(c, id, &body.body, &author, now)?;
        ds::document(c, id)
    })
    .await?;
    publish_file(&services, &session, id).await;
    Ok(Json(doc).into_response())
}

/// `DELETE /api/files/{id}/notes/{note}`
pub async fn delete_note(Extension(session): Extension<SessionState>, services: AppServices, Path((id, note)): Path<(String, String)>) -> Result<Response, AppError> {
    let (id, note) = (parse_id(&id)?, parse_id(&note)?);
    let doc = drun(&services, &session, move |c| {
        ds::delete_note(c, id, note)?;
        ds::document(c, id)
    })
    .await?;
    publish_file(&services, &session, id).await;
    Ok(Json(doc).into_response())
}

/// Most files one bulk change takes.
pub const MAX_BULK: usize = 1000;

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct DocBulkBody {
    pub ids: Vec<i64>,
    /// What to set on each (folders and files in the trash are left out).
    #[serde(flatten)]
    #[cfg_attr(feature = "ts-export", ts(flatten))]
    pub change: DocChange,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct DocBulkResponse {
    /// Files changed.
    pub updated: usize,
}

/// `POST /api/files/documents/bulk`: a type, correspondent or date on many
/// files at once (the ASN, unique, is not set this way).
pub async fn bulk(Extension(session): Extension<SessionState>, services: AppServices, Json(body): Json<DocBulkBody>) -> Result<Response, AppError> {
    if body.ids.is_empty() || body.ids.len() > MAX_BULK {
        return Err(doc_error(DocError::Invalid(format!("Give 1 to {MAX_BULK} files"))));
    }
    if body.change.asn.is_some() {
        return Err(doc_error(DocError::Invalid("An ASN is set on one file at a time".into())));
    }
    let now = crate::files::now();
    let (ids, change) = (body.ids, body.change);
    let (updated, folders) = drun(&services, &session, move |c| {
        let mut updated = Vec::new();
        let mut folders = Vec::new();
        for id in ids {
            let Ok(f) = fdb::get_live(c, id) else { continue };
            if f.is_folder() {
                continue;
            }
            ds::apply(c, id, &change, now)?;
            updated.push(id);
            folders.push(f.parent_id.unwrap_or(0));
        }
        Ok((updated, folders))
    })
    .await?;
    let n = updated.len();
    if n > 0 {
        publish(&services.base(), &session, folders, updated).await;
    }
    Ok(Json(DocBulkResponse { updated: n }).into_response())
}

// ---------------------------------------------------------------------------
// Rules
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct DocRulesResponse {
    pub rules: Vec<DocRule>,
}

/// `GET /api/files/document-rules`
pub async fn list_rules(Extension(session): Extension<SessionState>, services: AppServices) -> Result<Response, AppError> {
    let rules = drun(&services, &session, rules::list).await?;
    Ok(Json(DocRulesResponse { rules }).into_response())
}

/// `POST /api/files/document-rules`
pub async fn create_rule(Extension(session): Extension<SessionState>, services: AppServices, Json(body): Json<DocRuleBody>) -> Result<Response, AppError> {
    let now = crate::files::now();
    Ok(Json(drun(&services, &session, move |c| rules::create(c, &body, now)).await?).into_response())
}

/// `PUT /api/files/document-rules/{id}`
pub async fn update_rule(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>, Json(body): Json<DocRuleBody>) -> Result<Response, AppError> {
    let (id, now) = (parse_id(&id)?, crate::files::now());
    Ok(Json(drun(&services, &session, move |c| rules::update(c, id, &body, now)).await?).into_response())
}

/// `DELETE /api/files/document-rules/{id}`
pub async fn delete_rule(Extension(session): Extension<SessionState>, services: AppServices, Path(id): Path<String>) -> Result<Response, AppError> {
    let id = parse_id(&id)?;
    drun(&services, &session, move |c| rules::delete(c, id)).await?;
    list_rules(Extension(session), services).await
}

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct DocRulesOrder {
    pub ids: Vec<i64>,
}

/// `PUT /api/files/document-rules/order`
pub async fn reorder_rules(Extension(session): Extension<SessionState>, services: AppServices, Json(body): Json<DocRulesOrder>) -> Result<Response, AppError> {
    drun(&services, &session, move |c| rules::reorder(c, &body.ids)).await?;
    list_rules(Extension(session), services).await
}

/// This module's routes (`routes::registry`): signed in, with CSRF, and 404
/// FILES_DISABLED unless FILES_ENABLED (`files::guard`).
pub(crate) fn routes() -> crate::routes::Routes {
    use crate::routes::Routes;
    use axum::routing::{get, post, put};

    Routes::new()
        .route("/files/document-fields", get(lists))
        .route("/files/document-fields/next-asn", get(next_asn))
        .route("/files/document-fields/fields", post(add_field))
        .route("/files/document-fields/fields/{id}", axum::routing::patch(update_field).delete(delete_field))
        .route("/files/document-fields/{kind}", post(add_named))
        .route("/files/document-fields/{kind}/{id}", axum::routing::patch(rename_named).delete(delete_named))
        .route("/files/documents/bulk", post(bulk))
        .route("/files/document-rules", get(list_rules).post(create_rule))
        .route("/files/document-rules/order", put(reorder_rules))
        .route("/files/document-rules/{id}", put(update_rule).delete(delete_rule))
        .route("/files/{id}/document", get(document).patch(patch_document))
        .route("/files/{id}/document/read-date", post(read_date))
        .route("/files/{id}/document/payment", get(payment_details))
        .route("/files/{id}/document/read-payment", post(read_payment))
        .route("/files/{id}/notes", post(add_note))
        .route("/files/{id}/notes/{note}", axum::routing::delete(delete_note))
        .layer(axum::middleware::from_fn(crate::routes::files::guard))
        .authed()
}

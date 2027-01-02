//! Meeting polls (#328, `crate::polls`):
//!
//! - the organiser's side under `/api/calendar/polls` (session, CSRF): their
//!   polls, the people invited, picking the time, reopening, closing,
//!   comments;
//! - the signed-in participant's under `/api/my-polls/{slug}`: the poll with
//!   their own busy times, answering as themselves, commenting;
//! - the public side, `/api/public/poll/{slug}`, with no session: what the
//!   page at `/p/<slug>` shows, answering, the address confirmation and
//!   comments (personal links and edit tokens come from the page's fragment
//!   or its storage in the POST body, never in a URL).
//!
//! Public answers are `no-store`, `no-referrer` and `noindex` (the server
//! layers its public links' headers over them); every unusable poll
//! answers the same 404. Never in the demo.

use axum::extract::Path;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::json;

use crate::auth::session::SessionState;
use crate::booking::limits;
use crate::db;
use crate::error::AppError;
use crate::polls::flow::{self, AnswerInput, InviteInput, PollError, PollInput, Reached, Vote, Who};
use crate::polls::{codes, split_ref};
use rave_app::Services;
use rave_core::client_ip::ClientIp;
use rave_core::error::status;

fn poll_error(e: PollError) -> AppError {
    let (st, msg) = match &e {
        PollError::NotFound => (StatusCode::NOT_FOUND, "This poll is not available"),
        PollError::BadToken => (StatusCode::NOT_FOUND, "This link is not valid any more"),
        PollError::Closed => (StatusCode::CONFLICT, "Voting in this poll is over"),
        PollError::Busy => (StatusCode::TOO_MANY_REQUESTS, "Too many requests at the moment; try again later"),
        PollError::NotInvited => (StatusCode::FORBIDDEN, "Only the people invited take part in this poll"),
        PollError::PublicOff => (StatusCode::FORBIDDEN, "Taking part without signing in is off on this server"),
        PollError::Invalid(_) => (StatusCode::BAD_REQUEST, "Some fields are not valid"),
        PollError::TooMany => (StatusCode::CONFLICT, "This poll has reached a limit"),
        PollError::Db(err) => {
            tracing::warn!(error = %err, "Poll: database error");
            return AppError::InternalError("Database error".into());
        }
    };
    let err = status(st, e.code(), msg);
    match e {
        PollError::Invalid(field) => err.with_detail(field),
        _ => err,
    }
}

fn off(services: &Services) -> bool {
    services.config.demo.mode
}

fn not_found() -> AppError {
    poll_error(PollError::NotFound)
}

/// Accounts on another mail server, agents and people outside Rave have no
/// polls (as they have no booking pages).
async fn check_owner(services: &Services, session: &SessionState) -> Result<(), AppError> {
    if off(services) {
        return Err(not_found());
    }
    let hash = session.user_hash.clone();
    let custom = db::server::with_server_db(&services.server_db, move |c| rave_db::sharing::on_custom_server(c, &hash)).await.map_err(AppError::from)?;
    if custom || session.is_agent() || session.is_external() {
        return Err(status(StatusCode::FORBIDDEN, codes::CUSTOM_SERVER, "Meeting polls are not available for this account"));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// The organiser's side
// ---------------------------------------------------------------------------

/// `GET /api/calendar/polls`: the user's polls, and what the server allows
/// (`public`: people outside take part; `base`: the public address links are under).
pub async fn list_polls(Extension(session): Extension<SessionState>, services: Services) -> Result<Response, AppError> {
    check_owner(&services, &session).await?;
    let polls = flow::list(&services, &session.user_hash).await.map_err(poll_error)?;
    Ok(Json(json!({ "polls": polls, "public": flow::public_on(&services), "base": services.config.public_url() })).into_response())
}

/// `POST /api/calendar/polls`: a new poll in one of the user's calendars.
pub async fn create_poll(Extension(session): Extension<SessionState>, services: Services, Json(body): Json<PollInput>) -> Result<Response, AppError> {
    check_owner(&services, &session).await?;
    let poll = flow::create(&services, &session, body).await.map_err(|e| match e {
        PollError::TooMany => status(StatusCode::CONFLICT, codes::TOO_MANY, format!("At most {} polls", crate::polls::MAX_POLLS)),
        e => poll_error(e),
    })?;
    Ok((StatusCode::CREATED, Json(poll)).into_response())
}

/// `GET /api/calendar/polls/{id}`: the poll with everyone's answers.
pub async fn get_poll(Extension(session): Extension<SessionState>, services: Services, Path(id): Path<i64>) -> Result<Response, AppError> {
    check_owner(&services, &session).await?;
    Ok(Json(flow::owner_view(&services, &session, id).await.map_err(poll_error)?).into_response())
}

/// `PUT /api/calendar/polls/{id}`: change the poll (all of it, as the form has it).
pub async fn update_poll(Extension(session): Extension<SessionState>, services: Services, Path(id): Path<i64>, Json(body): Json<PollInput>) -> Result<Response, AppError> {
    check_owner(&services, &session).await?;
    Ok(Json(flow::update(&services, &session, id, body).await.map_err(poll_error)?).into_response())
}

/// `DELETE /api/calendar/polls/{id}`: the poll and its address go (the
/// event of a picked time stays).
pub async fn delete_poll(Extension(session): Extension<SessionState>, services: Services, Path(id): Path<i64>) -> Result<Response, AppError> {
    flow::delete(&services, &session, id).await.map_err(poll_error)?;
    Ok(Json(json!({ "status": "deleted" })).into_response())
}

/// `POST /api/calendar/polls/{id}/participants`: invite someone by address;
/// they get a personal link by mail.
pub async fn invite(Extension(session): Extension<SessionState>, services: Services, Path(id): Path<i64>, Json(body): Json<InviteInput>) -> Result<Response, AppError> {
    check_owner(&services, &session).await?;
    let p = flow::invite(&services, &session, id, body).await.map_err(poll_error)?;
    Ok((StatusCode::CREATED, Json(p)).into_response())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequiredBody {
    pub required: bool,
}

/// `PUT /api/calendar/polls/{id}/participants/{pid}`: whether they count
/// for picking the time by itself.
pub async fn set_required(Extension(session): Extension<SessionState>, services: Services, Path((id, pid)): Path<(i64, i64)>, Json(body): Json<RequiredBody>) -> Result<Response, AppError> {
    check_owner(&services, &session).await?;
    Ok(Json(flow::set_required(&services, &session, id, pid, body.required).await.map_err(poll_error)?).into_response())
}

/// `DELETE /api/calendar/polls/{id}/participants/{pid}`: remove them and their answers.
pub async fn remove_participant(Extension(session): Extension<SessionState>, services: Services, Path((id, pid)): Path<(i64, i64)>) -> Result<Response, AppError> {
    flow::remove_participant(&services, &session, id, pid).await.map_err(poll_error)?;
    Ok(Json(json!({ "status": "deleted" })).into_response())
}

/// `POST /api/calendar/polls/{id}/participants/{pid}/resend`: mail their
/// personal link again (a new one; the old one stops).
pub async fn resend(Extension(session): Extension<SessionState>, services: Services, Path((id, pid)): Path<(i64, i64)>) -> Result<Response, AppError> {
    check_owner(&services, &session).await?;
    flow::resend(&services, &session, id, pid).await.map_err(poll_error)?;
    Ok(Json(json!({ "status": "sent" })).into_response())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PickBody {
    pub option: i64,
}

/// `POST /api/calendar/polls/{id}/pick`: the time becomes an event with
/// every participant invited.
pub async fn pick(Extension(session): Extension<SessionState>, services: Services, Path(id): Path<i64>, Json(body): Json<PickBody>) -> Result<Response, AppError> {
    check_owner(&services, &session).await?;
    Ok(Json(flow::pick(&services, &session, id, body.option).await.map_err(poll_error)?).into_response())
}

/// `POST /api/calendar/polls/{id}/reopen`: voting again, answers kept (the
/// picked time's event is cancelled).
pub async fn reopen(Extension(session): Extension<SessionState>, services: Services, Path(id): Path<i64>) -> Result<Response, AppError> {
    check_owner(&services, &session).await?;
    Ok(Json(flow::reopen(&services, &session, id).await.map_err(poll_error)?).into_response())
}

/// `POST /api/calendar/polls/{id}/close`: voting ends.
pub async fn close(Extension(session): Extension<SessionState>, services: Services, Path(id): Path<i64>) -> Result<Response, AppError> {
    check_owner(&services, &session).await?;
    Ok(Json(flow::close(&services, &session, id).await.map_err(poll_error)?).into_response())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommentBody {
    pub body: String,
    #[serde(default, rename = "ref")]
    pub reference: Option<String>,
}

/// `POST /api/calendar/polls/{id}/comments`: the organiser comments.
pub async fn owner_comment(Extension(session): Extension<SessionState>, services: Services, Path(id): Path<i64>, Json(body): Json<CommentBody>) -> Result<Response, AppError> {
    check_owner(&services, &session).await?;
    Ok(Json(flow::owner_comment(&services, &session, id, &body.body).await.map_err(poll_error)?).into_response())
}

/// `DELETE /api/calendar/polls/{id}/comments/{comment}`: remove a comment.
pub async fn delete_comment(Extension(session): Extension<SessionState>, services: Services, Path((id, comment)): Path<(i64, i64)>) -> Result<Response, AppError> {
    flow::delete_comment(&services, &session, id, comment).await.map_err(poll_error)?;
    Ok(Json(json!({ "status": "deleted" })).into_response())
}

// ---------------------------------------------------------------------------
// Participants
// ---------------------------------------------------------------------------

/// A participant's request: their reference (personal link or edit token)
/// and, for an answer, their name, address and answers.
#[derive(Debug, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct VoteBody {
    #[serde(default, rename = "ref")]
    pub reference: Option<String>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub answers: Vec<AnswerInput>,
    #[serde(default)]
    pub hold: Option<bool>,
    /// The page's interface language: the participant's mails are in it
    /// (one Rave has, else the organiser's language).
    #[serde(default)]
    pub language: Option<String>,
}

fn who_of_ref(reference: Option<&str>) -> Result<Who, AppError> {
    match reference.map(str::trim).filter(|r| !r.is_empty()) {
        None => Ok(Who::Link(None)),
        Some(r) => split_ref(r).map(|(id, t)| Who::Link(Some((id, t.to_string())))).ok_or_else(|| poll_error(PollError::BadToken)),
    }
}

/// The poll for a public request, limited per client and poll.
async fn public_poll(services: &Services, slug: &str, client: &str, kind: limits::Kind) -> Result<Reached, AppError> {
    let reached = flow::resolve(services, slug).await.map_err(poll_error)?;
    if !limits::take(slug, client, kind) {
        return Err(poll_error(PollError::Busy));
    }
    Ok(reached)
}

/// `GET /api/public/poll/{slug}`: a poll for anyone with the link, as
/// someone who has not answered sees it.
pub async fn public_view(ClientIp(ip): ClientIp, services: Services, Path(slug): Path<String>) -> Result<Response, AppError> {
    let reached = public_poll(&services, &slug, &limits::client_of_ip(ip), limits::Kind::View).await?;
    Ok(Json(flow::view(&services, &reached, &Who::Link(None)).await.map_err(poll_error)?).into_response())
}

/// `POST /api/public/poll/{slug}/me`: the poll as the participant of a
/// personal link or edit token sees it.
pub async fn public_me(ClientIp(ip): ClientIp, services: Services, Path(slug): Path<String>, Json(body): Json<VoteBody>) -> Result<Response, AppError> {
    let reached = public_poll(&services, &slug, &limits::client_of_ip(ip), limits::Kind::View).await?;
    let who = who_of_ref(body.reference.as_deref())?;
    Ok(Json(flow::view(&services, &reached, &who).await.map_err(poll_error)?).into_response())
}

/// `POST /api/public/poll/{slug}/vote`: answer (someone new with the link
/// gets their reference back).
pub async fn public_vote(ClientIp(ip): ClientIp, services: Services, Path(slug): Path<String>, Json(body): Json<VoteBody>) -> Result<Response, AppError> {
    let client = limits::client_of_ip(ip);
    let reached = public_poll(&services, &slug, &client, limits::Kind::Book).await?;
    let who = who_of_ref(body.reference.as_deref())?;
    let vote = Vote { name: body.name, email: body.email, answers: body.answers, hold: None, language: body.language, client };
    Ok(Json(flow::vote(&services, &reached, &who, vote).await.map_err(poll_error)?).into_response())
}

/// `POST /api/public/poll/{slug}/verify`: an address's confirmation link was opened.
pub async fn public_verify(ClientIp(ip): ClientIp, services: Services, Path(slug): Path<String>, Json(body): Json<VoteBody>) -> Result<Response, AppError> {
    let reached = public_poll(&services, &slug, &limits::client_of_ip(ip), limits::Kind::Link).await?;
    let Some((id, token)) = body.reference.as_deref().and_then(split_ref) else { return Err(poll_error(PollError::BadToken)) };
    flow::verify(&services, &reached, id, token).await.map_err(poll_error)?;
    Ok(Json(json!({ "status": "confirmed" })).into_response())
}

/// `POST /api/public/poll/{slug}/comments`: a participant comments.
pub async fn public_comment(ClientIp(ip): ClientIp, services: Services, Path(slug): Path<String>, Json(body): Json<CommentBody>) -> Result<Response, AppError> {
    let reached = public_poll(&services, &slug, &limits::client_of_ip(ip), limits::Kind::Book).await?;
    let who = who_of_ref(body.reference.as_deref())?;
    Ok(Json(flow::comment(&services, &reached, &who, &body.body).await.map_err(poll_error)?).into_response())
}

/// The signed-in user as a participant: never an agent or an outside
/// person's session; an account on a mail server of its own takes part as
/// someone with the link does (anyone can sign in as any address there),
/// so the page uses the public side for it (401).
async fn signed_in(services: &Services, session: &SessionState) -> Result<Who, AppError> {
    if off(services) || session.is_agent() || session.is_external() {
        return Err(not_found());
    }
    let hash = session.user_hash.clone();
    let custom = db::server::with_server_db(&services.server_db, move |c| rave_db::sharing::on_custom_server(c, &hash)).await.map_err(AppError::from)?;
    if custom {
        return Err(status(StatusCode::UNAUTHORIZED, codes::CUSTOM_SERVER, "Take part with the link"));
    }
    let login = session.email.to_lowercase();
    let l = login.clone();
    let name = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |c| {
        Ok(db::identities::get_default_identity(c)?.map(|i| i.display_name).filter(|n| !n.trim().is_empty()).unwrap_or(l))
    })
    .await
    .unwrap_or_else(|_: db::DbError| login.clone());
    Ok(Who::User { hash: session.user_hash.clone(), login, name })
}

/// `GET /api/my-polls/{slug}`: the poll as the signed-in user sees it, with
/// which times overlap their own busy times.
pub async fn my_view(Extension(session): Extension<SessionState>, services: Services, Path(slug): Path<String>) -> Result<Response, AppError> {
    let who = signed_in(&services, &session).await?;
    let reached = public_poll(&services, &slug, &limits::client_of_user(&session.user_hash), limits::Kind::View).await?;
    Ok(Json(flow::view(&services, &reached, &who).await.map_err(poll_error)?).into_response())
}

/// `POST /api/my-polls/{slug}/vote`: answer as the signed-in user (and hold
/// the Yes times as tentative, or not).
pub async fn my_vote(Extension(session): Extension<SessionState>, services: Services, Path(slug): Path<String>, Json(body): Json<VoteBody>) -> Result<Response, AppError> {
    let who = signed_in(&services, &session).await?;
    let client = limits::client_of_user(&session.user_hash);
    let reached = public_poll(&services, &slug, &client, limits::Kind::Book).await?;
    let vote = Vote { name: body.name, email: String::new(), answers: body.answers, hold: body.hold, language: body.language, client };
    Ok(Json(flow::vote(&services, &reached, &who, vote).await.map_err(poll_error)?).into_response())
}

/// `POST /api/my-polls/{slug}/comments`: comment as the signed-in user.
pub async fn my_comment(Extension(session): Extension<SessionState>, services: Services, Path(slug): Path<String>, Json(body): Json<CommentBody>) -> Result<Response, AppError> {
    let who = signed_in(&services, &session).await?;
    let reached = public_poll(&services, &slug, &limits::client_of_user(&session.user_hash), limits::Kind::Book).await?;
    Ok(Json(flow::comment(&services, &reached, &who, &body.body).await.map_err(poll_error)?).into_response())
}

// ---------------------------------------------------------------------------
// Routes
// ---------------------------------------------------------------------------

/// The organiser's and the signed-in participant's routes: session and
/// CSRF; never in the demo.
pub fn routes(limits: &rave_core::rate_limits::RateLimits) -> crate::routes::Routes {
    use std::time::Duration as D;

    use axum::routing::{delete, get, post, put};
    use tower_governor::GovernorLayer;

    use crate::routes::Routes;

    Routes::new()
        .route("/calendar/polls", get(list_polls).post(create_poll))
        .demo_hidden()
        .route("/calendar/polls/{id}", get(get_poll).put(update_poll).delete(delete_poll))
        .demo_hidden()
        .route("/calendar/polls/{id}/participants", post(invite))
        .route("/calendar/polls/{id}/participants/{pid}", put(set_required).delete(remove_participant))
        .route("/calendar/polls/{id}/participants/{pid}/resend", post(resend))
        .route("/calendar/polls/{id}/pick", post(pick))
        .route("/calendar/polls/{id}/reopen", post(reopen))
        .route("/calendar/polls/{id}/close", post(close))
        .route("/calendar/polls/{id}/comments", post(owner_comment))
        .route("/calendar/polls/{id}/comments/{comment}", delete(delete_comment))
        .merge(
            Routes::new()
                .route("/my-polls/{slug}", get(my_view))
                .demo_hidden()
                .route("/my-polls/{slug}/vote", post(my_vote))
                .route("/my-polls/{slug}/comments", post(my_comment))
                .layer(GovernorLayer::new(limits.config(D::from_millis(500), 60))),
        )
        .authed()
}

/// The public side (no session), as booking pages': limited per address,
/// the POSTs more (and with the CSRF header). The server layers its public
/// links' headers over these (`files_share::public_layer`, in `app_routes`).
pub fn public_routes(limits: &rave_core::rate_limits::RateLimits) -> crate::routes::Routes {
    use std::time::Duration as D;

    use axum::middleware;
    use axum::routing::{get, post};
    use tower_governor::GovernorLayer;

    use crate::routes::Routes;
    use rave_core::csrf::csrf_protection;

    Routes::new()
        .route("/public/poll/{slug}", get(public_view))
        .layer(GovernorLayer::new(limits.config(D::from_millis(500), 60)))
        .merge(
            Routes::new()
                .route("/public/poll/{slug}/me", post(public_me))
                .route("/public/poll/{slug}/vote", post(public_vote))
                .route("/public/poll/{slug}/verify", post(public_verify))
                .route("/public/poll/{slug}/comments", post(public_comment))
                .layer(middleware::from_fn(csrf_protection))
                .layer(GovernorLayer::new(limits.config(D::from_secs(6), 10))),
        )
}

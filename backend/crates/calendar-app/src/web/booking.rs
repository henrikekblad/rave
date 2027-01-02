//! Booking pages and calendar share links (#263, `crate::booking`):
//!
//! - the owner's side under `/api/calendar/booking-pages` and
//!   `/api/calendar/links` (session, CSRF): pages per calendar, their
//!   bookings (approve, decline, cancel), share links;
//! - the signed-in booker's under `/api/my-bookings`: a page as they see it,
//!   booking without the mail step, My bookings (cancel, move);
//! - a team page's hosts (#331): the owner invites and removes them under
//!   `/api/calendar/booking-pages/{id}/team`, an invited user accepts,
//!   changes their calendar or leaves under `/api/booking-teams`;
//! - the public side, `/api/public/booking/{slug}` and
//!   `/api/public/calendar/{token}`, with no session: what the pages at
//!   `/b/<slug>` and `/c/<token>` show, the booking form, the confirmation
//!   and manage links (their tokens come from the page's fragment in the
//!   POST body, never in a URL).
//!
//! Public answers are `no-store`, `no-referrer` and `noindex`; every
//! unusable page or link answers the same 404. Never in the demo.

use axum::extract::{Path, Query};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;
use serde_json::json;

use rave_app::Services;
use crate::auth::session::SessionState;
use crate::booking::flow::{self, Actor, Booker, FlowError, Visit};
use crate::booking::mail::Sending;
use crate::booking::store::{self, PageFields};
use crate::booking::team::{self, Invited, Member};
use crate::booking::{self as bk, Audience, Mode, Rules, codes, limits};
use rave_core::client_ip::ClientIp;
use rave_core::error::status;
use crate::db;
use crate::error::AppError;

fn flow_error(e: FlowError) -> AppError {
    let (st, msg) = match &e {
        FlowError::NotFound => (StatusCode::NOT_FOUND, "This booking page is not available"),
        FlowError::SlotTaken => (StatusCode::CONFLICT, "This time is no longer free"),
        FlowError::Limit => (StatusCode::CONFLICT, "You have booked as much as this page allows"),
        FlowError::Busy => (StatusCode::TOO_MANY_REQUESTS, "Too many bookings at the moment; try again later"),
        FlowError::SignIn => (StatusCode::FORBIDDEN, "Sign in to book here"),
        FlowError::NotAllowed => (StatusCode::FORBIDDEN, "You cannot book on this page"),
        FlowError::BadToken => (StatusCode::NOT_FOUND, "This link is not valid any more"),
        FlowError::Closed => (StatusCode::CONFLICT, "This booking can no longer be changed"),
        FlowError::PublicOff => (StatusCode::FORBIDDEN, "Booking without signing in is off on this server"),
        FlowError::Invalid(_) => (StatusCode::BAD_REQUEST, "Some settings are not valid"),
        FlowError::Db(err) => {
            tracing::warn!(error = %err, "Booking: database error");
            return AppError::InternalError("Database error".into());
        }
    };
    let err = status(st, e.code(), msg);
    match e {
        FlowError::Invalid(field) => err.with_detail(field),
        _ => err,
    }
}

fn db_err(e: impl std::fmt::Display) -> AppError {
    AppError::InternalError(format!("Database error: {e}"))
}

fn not_found() -> AppError {
    flow_error(FlowError::NotFound)
}

fn off(services: &Services) -> bool {
    services.config.demo.mode
}

// ---------------------------------------------------------------------------
// The owner's side
// ---------------------------------------------------------------------------

/// A page as its owner sees it, with its address (path below the app).
#[derive(serde::Serialize)]
struct OwnerPage {
    #[serde(flatten)]
    page: store::Page,
    path: String,
}

fn owner_page(page: store::Page) -> OwnerPage {
    let path = format!("/b/{}", page.slug);
    OwnerPage { page, path }
}

/// A page in the owner's list: also its bookings still to come (approved or
/// waiting for approval) and how many of those wait for approval.
#[derive(serde::Serialize)]
struct ListedPage {
    #[serde(flatten)]
    page: OwnerPage,
    coming: i64,
    pending: i64,
}

#[derive(serde::Serialize)]
struct OwnerLink {
    #[serde(flatten)]
    link: store::CalendarLink,
    path: String,
    feed: String,
}

fn owner_link(link: store::CalendarLink) -> OwnerLink {
    let (path, feed) = (format!("/c/{}", link.token), format!("/api/public/calendar/{}/calendar.ics", link.token));
    OwnerLink { link, path, feed }
}

/// `GET /api/calendar/booking-pages`: the user's pages and share links, and
/// what the server allows (`public`: people with a link may book and links
/// answer; `base`: the public address the links are under).
pub async fn list_pages(Extension(session): Extension<SessionState>, services: Services) -> Result<Response, AppError> {
    if off(&services) {
        return Err(not_found());
    }
    let now = Utc::now().timestamp();
    let (pages, links, counts) = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |c| {
        Ok::<_, db::DbError>((store::pages(c)?, store::links(c)?, store::coming_counts(c, now)?))
    })
    .await
    .map_err(db_err)?;
    let listed = |page: store::Page| {
        let (coming, pending) = counts.get(&page.id).copied().unwrap_or_default();
        ListedPage { page: owner_page(page), coming, pending }
    };
    Ok(Json(json!({
        "pages": pages.into_iter().map(listed).collect::<Vec<_>>(),
        "links": links.into_iter().map(owner_link).collect::<Vec<_>>(),
        "public": flow::public_on(&services),
        "links_on": services.config.calendar_public_pages_on(),
        "base": services.config.public_url(),
    }))
    .into_response())
}

/// A page as the form sends it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageBody {
    pub calendar_id: i64,
    pub mode: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub audience: Option<String>,
    #[serde(default)]
    pub allowed: Vec<String>,
    #[serde(default)]
    pub rules: Option<Rules>,
}

fn yes() -> bool {
    true
}

/// The fields of a page from the form, checked; `zone`: the owner's, for
/// rules not given.
fn fields_of(body: PageBody, zone: &str) -> Result<PageFields, FlowError> {
    let mode = Mode::parse(&body.mode).ok_or(FlowError::Invalid("mode"))?;
    let title = body.title.trim().to_string();
    if title.is_empty() || title.chars().count() > 100 || title.chars().any(char::is_control) {
        return Err(FlowError::Invalid("title"));
    }
    let description = body.description.trim().to_string();
    if description.chars().count() > 2000 {
        return Err(FlowError::Invalid("description"));
    }
    let audience = match body.audience.as_deref() {
        None => Audience::Both,
        Some(a) => Audience::parse(a).ok_or(FlowError::Invalid("audience"))?,
    };
    let mut allowed: Vec<String> = Vec::new();
    for a in body.allowed {
        let a = a.trim().to_lowercase();
        if !crate::calendar::scheduling::plain_address(&a) {
            return Err(FlowError::Invalid("allowed"));
        }
        if !allowed.contains(&a) {
            allowed.push(a);
        }
    }
    if allowed.len() > 200 {
        return Err(FlowError::Invalid("allowed"));
    }
    let rules = body.rules.unwrap_or_else(|| Rules::defaults(mode, zone));
    rules.validate(mode).map_err(FlowError::Invalid)?;
    Ok(PageFields { calendar_id: body.calendar_id, mode, title, description, enabled: body.enabled, audience, allowed, rules })
}

/// Accounts on another mail server have no booking pages (as they share no calendars).
async fn check_owner(services: &Services, session: &SessionState) -> Result<(), AppError> {
    let hash = session.user_hash.clone();
    let custom = db::server::with_server_db(&services.server_db, move |c| rave_db::sharing::on_custom_server(c, &hash)).await.map_err(AppError::from)?;
    if custom || session.is_agent() || session.is_external() {
        return Err(status(StatusCode::FORBIDDEN, codes::CUSTOM_SERVER, "Booking pages are not available for this account"));
    }
    Ok(())
}

/// `POST /api/calendar/booking-pages`: a new page for one of the user's calendars.
pub async fn create_page(Extension(session): Extension<SessionState>, services: Services, Json(body): Json<PageBody>) -> Result<Response, AppError> {
    if off(&services) {
        return Err(not_found());
    }
    check_owner(&services, &session).await?;
    let slug = bk::token(16);
    let (s, login, hash) = (slug.clone(), session.email.clone(), session.user_hash.clone());
    let page = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |c| {
        let zone = crate::calendar::freebusy::owner_zone(c).name().to_string();
        let f = match fields_of(body, &zone) {
            Ok(f) => f,
            Err(e) => return Ok::<_, db::DbError>(Err(e)),
        };
        if !store::own_calendar(c, f.calendar_id)? {
            return Ok(Err(FlowError::Invalid("calendar_id")));
        }
        if store::count_pages(c)? >= bk::MAX_PAGES {
            return Ok(Err(FlowError::Invalid("too_many")));
        }
        Ok(Ok(store::insert_page(c, &s, &f, Utc::now().timestamp())?))
    })
    .await
    .map_err(db_err)?
    .map_err(|e| match e {
        FlowError::Invalid("too_many") => status(StatusCode::CONFLICT, codes::TOO_MANY, "Too many booking pages"),
        e => flow_error(e),
    })?;
    let now = Utc::now().timestamp();
    let written = db::server::with_server_db(&services.server_db, move |c| store::add_address(c, &slug, "page", &hash, &login, now)).await;
    if let Err(e) = written {
        let id = page.id;
        let _ = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |c| store::delete_page(c, id)).await;
        return Err(db_err(e));
    }
    Ok((StatusCode::CREATED, Json(owner_page(page))).into_response())
}

/// `PUT /api/calendar/booking-pages/{id}`: change a page (all of it, as the form has it).
pub async fn update_page(Extension(session): Extension<SessionState>, services: Services, Path(id): Path<i64>, Json(body): Json<PageBody>) -> Result<Response, AppError> {
    if off(&services) {
        return Err(not_found());
    }
    check_owner(&services, &session).await?;
    let page = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |c| {
        let zone = crate::calendar::freebusy::owner_zone(c).name().to_string();
        let f = match fields_of(body, &zone) {
            Ok(f) => f,
            Err(e) => return Ok::<_, db::DbError>(Err(e)),
        };
        if !store::own_calendar(c, f.calendar_id)? {
            return Ok(Err(FlowError::Invalid("calendar_id")));
        }
        Ok(store::update_page(c, id, &f, Utc::now().timestamp())?.ok_or(FlowError::NotFound))
    })
    .await
    .map_err(db_err)?
    .map_err(flow_error)?;
    let (slug, hash, title) = (page.slug.clone(), session.user_hash.clone(), page.title.clone());
    db::server::with_server_db(&services.server_db, move |c| team::retitle(c, &slug, &hash, &title)).await.map_err(db_err)?;
    Ok(Json(owner_page(page)).into_response())
}

/// `DELETE /api/calendar/booking-pages/{id}`: the page and its address go
/// (its bookings' events stay in the calendar).
pub async fn delete_page(Extension(session): Extension<SessionState>, services: Services, Path(id): Path<i64>) -> Result<Response, AppError> {
    let slug = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |c| store::delete_page(c, id)).await.map_err(db_err)?;
    let Some(slug) = slug else { return Err(not_found()) };
    let hash = session.user_hash.clone();
    db::server::with_server_db(&services.server_db, move |c| {
        store::remove_address(c, &slug, &hash)?;
        team::remove_page(c, &slug, &hash)
    })
    .await
    .map_err(db_err)?;
    Ok(Json(json!({ "status": "deleted" })).into_response())
}

/// The owner's page `id` as a visit (enabled or not).
async fn own_visit(services: &Services, session: &SessionState, id: i64) -> Result<Visit, AppError> {
    let page = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |c| store::page(c, id)).await.map_err(db_err)?;
    let page = page.ok_or_else(not_found)?;
    Ok(Visit { owner_hash: session.user_hash.clone(), owner_login: session.email.clone(), page })
}

/// `GET /api/calendar/booking-pages/{id}/bookings`: the page's bookings from yesterday on.
pub async fn page_bookings(Extension(session): Extension<SessionState>, services: Services, Path(id): Path<i64>) -> Result<Response, AppError> {
    if off(&services) {
        return Err(not_found());
    }
    let list = flow::owner_bookings(&services, &session.user_hash, id).await.map_err(flow_error)?;
    Ok(Json(json!({ "bookings": list })).into_response())
}

/// `POST /api/calendar/booking-pages/{id}/bookings/{booking}/{action}`:
/// `approve`, `decline` or `cancel` (the booker is told by mail).
pub async fn booking_action(
    Extension(session): Extension<SessionState>,
    services: Services,
    Path((id, booking, action)): Path<(i64, String, String)>,
) -> Result<Response, AppError> {
    if off(&services) || !bk::booking_id_ok(&booking) {
        return Err(not_found());
    }
    let visit = own_visit(&services, &session, id).await?;
    let out = match action.as_str() {
        "approve" => flow::approve(&services, &session, &visit, &booking).await,
        "decline" => flow::decline(&services, &session, &visit, &booking).await,
        "cancel" => flow::cancel(&services, &visit, &booking, Actor::Owner, Some(Sending { session: session.clone(), now: true })).await,
        _ => return Err(not_found()),
    }
    .map_err(flow_error)?;
    Ok(Json(out).into_response())
}

// ---------------------------------------------------------------------------
// Teams (#331)
// ---------------------------------------------------------------------------

/// A host as the page's owner sees them: their login and whether they
/// accepted, never the calendar they chose.
#[derive(serde::Serialize)]
struct TeamMember {
    login: String,
    status: String,
    invited_at: i64,
    accepted_at: Option<i64>,
}

fn team_member(m: &Member) -> TeamMember {
    TeamMember { login: m.member_login.clone(), status: m.status.clone(), invited_at: m.invited_at, accepted_at: m.accepted_at }
}

/// `GET /api/calendar/booking-pages/{id}/team`: who was invited to host the page.
pub async fn page_team(Extension(session): Extension<SessionState>, services: Services, Path(id): Path<i64>) -> Result<Response, AppError> {
    if off(&services) {
        return Err(not_found());
    }
    let visit = own_visit(&services, &session, id).await?;
    let (slug, hash) = (visit.page.slug.clone(), session.user_hash.clone());
    let members = db::server::with_server_db(&services.server_db, move |c| team::members_of_page(c, &slug, &hash)).await.map_err(db_err)?;
    Ok(Json(json!({ "members": members.iter().map(team_member).collect::<Vec<_>>() })).into_response())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InviteBody {
    pub login: String,
}

fn host_not_found() -> AppError {
    status(StatusCode::NOT_FOUND, codes::HOST_NOT_FOUND, "You cannot invite that address on this server")
}

/// `POST /api/calendar/booking-pages/{id}/team`: invite a user of this
/// server to host the page. They are a host once they accept in their own
/// settings. A login that cannot host (unknown, disabled, an account on a
/// mail server of its own) answers as one that does not exist, and such
/// misses are limited, as calendar sharing's are.
pub async fn invite_host(Extension(session): Extension<SessionState>, services: Services, Path(id): Path<i64>, Json(body): Json<InviteBody>) -> Result<Response, AppError> {
    use rave_core::lookup_misses;
    if off(&services) {
        return Err(not_found());
    }
    check_owner(&services, &session).await?;
    let visit = own_visit(&services, &session, id).await?;
    if visit.page.mode != Mode::Free {
        return Err(flow_error(FlowError::Invalid("team")));
    }
    if !lookup_misses::allowed(&session.user_hash) {
        return Err(status(StatusCode::TOO_MANY_REQUESTS, codes::HOST_LOOKUP_LIMIT, "Too many addresses that could not be invited; wait a few minutes"));
    }
    let login = body.login.trim().to_string();
    if login.is_empty() || login.len() > 320 {
        lookup_misses::note(&session.user_hash);
        return Err(host_not_found());
    }
    let found = db::server::with_server_db(&services.server_db, move |c| {
        let Some((hash, login)) = crate::calendar::sharing::member_candidate(c, &login)? else { return Ok::<_, db::DbError>(None) };
        if rave_db::sharing::on_custom_server(c, &hash)? {
            return Ok(None);
        }
        Ok(Some((hash, login)))
    })
    .await
    .map_err(db_err)?;
    let Some((member_hash, member_login)) = found else {
        lookup_misses::note(&session.user_hash);
        return Err(host_not_found());
    };
    if member_hash == session.user_hash {
        return Err(flow_error(FlowError::Invalid("login")));
    }
    let m = Member {
        page_slug: visit.page.slug.clone(),
        owner_hash: session.user_hash.clone(),
        owner_login: session.email.to_lowercase(),
        page_title: visit.page.title.clone(),
        member_hash,
        member_login: member_login.to_lowercase(),
        status: "invited".into(),
        calendar_id: None,
        busy_all: true,
        invited_at: Utc::now().timestamp(),
        accepted_at: None,
    };
    let made = db::server::with_server_db(&services.server_db, move |c| team::invite(c, &m)).await.map_err(db_err)?;
    let m = match made {
        Invited::New(m) | Invited::Exists(m) => m,
        Invited::TooMany => return Err(status(StatusCode::CONFLICT, codes::TOO_MANY, format!("At most {} hosts per page", team::MAX_HOSTS))),
        Invited::MemberLimit => return Err(status(StatusCode::CONFLICT, codes::TOO_MANY, format!("They are already on {} team pages", team::MAX_TEAMS_PER_MEMBER))),
    };
    Ok((StatusCode::CREATED, Json(team_member(&m))).into_response())
}

/// `DELETE /api/calendar/booking-pages/{id}/team/{login}`: the host (or
/// the invitation) goes. Their bookings so far stay, in both calendars.
pub async fn remove_host(Extension(session): Extension<SessionState>, services: Services, Path((id, login)): Path<(i64, String)>) -> Result<Response, AppError> {
    let visit = own_visit(&services, &session, id).await?;
    let (slug, hash) = (visit.page.slug.clone(), session.user_hash.clone());
    let gone = db::server::with_server_db(&services.server_db, move |c| team::remove(c, &slug, &hash, &login)).await.map_err(db_err)?;
    if !gone {
        return Err(not_found());
    }
    Ok(Json(json!({ "status": "deleted" })).into_response())
}

/// `GET /api/booking-teams`: the team pages the user was invited to host.
pub async fn my_teams(Extension(session): Extension<SessionState>, services: Services) -> Result<Response, AppError> {
    if off(&services) {
        return Err(not_found());
    }
    let hash = session.user_hash.clone();
    let teams = db::server::with_server_db(&services.server_db, move |c| team::teams_of_member(c, &hash)).await.map_err(db_err)?;
    Ok(Json(json!({ "teams": teams })).into_response())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcceptBody {
    pub calendar_id: i64,
    #[serde(default = "yes")]
    pub busy_all: bool,
}

/// `PUT /api/booking-teams/{slug}`: accept an invitation to host, or change
/// the calendar bookings go into (one of the user's own) and whether their
/// other calendars block times. Only the invited user, signed in
/// themselves: never an agent or an outside person's session.
pub async fn accept_team(Extension(session): Extension<SessionState>, services: Services, Path(slug): Path<String>, Json(body): Json<AcceptBody>) -> Result<Response, AppError> {
    if off(&services) || !bk::token_shape_ok(&slug, bk::SLUG_LEN) {
        return Err(not_found());
    }
    check_owner(&services, &session).await?;
    let cal = body.calendar_id;
    let own = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |c| store::own_calendar(c, cal)).await.map_err(db_err)?;
    if !own {
        return Err(flow_error(FlowError::Invalid("calendar_id")));
    }
    let (hash, now) = (session.user_hash.clone(), Utc::now().timestamp());
    let m = db::server::with_server_db(&services.server_db, move |c| team::accept(c, &slug, &hash, cal, body.busy_all, now)).await.map_err(db_err)?;
    let m = m.ok_or_else(not_found)?;
    Ok(Json(m).into_response())
}

/// `DELETE /api/booking-teams/{slug}`: decline the invitation, or stop
/// hosting. Bookings so far stay in the user's calendar.
pub async fn leave_team(Extension(session): Extension<SessionState>, services: Services, Path(slug): Path<String>) -> Result<Response, AppError> {
    if !bk::token_shape_ok(&slug, bk::SLUG_LEN) {
        return Err(not_found());
    }
    let hash = session.user_hash.clone();
    let gone = db::server::with_server_db(&services.server_db, move |c| team::leave(c, &slug, &hash)).await.map_err(db_err)?;
    if !gone {
        return Err(not_found());
    }
    Ok(Json(json!({ "status": "deleted" })).into_response())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewLink {
    pub level: String,
}

/// `POST /api/calendar/calendars/{id}/links`: a share link to the calendar.
pub async fn create_link(Extension(session): Extension<SessionState>, services: Services, Path(calendar): Path<i64>, Json(body): Json<NewLink>) -> Result<Response, AppError> {
    if !services.config.calendar_public_pages_on() {
        return Err(status(StatusCode::FORBIDDEN, codes::PUBLIC_OFF, "Public calendar links are off on this server"));
    }
    if !crate::booking::links::LEVELS.contains(&body.level.as_str()) {
        return Err(flow_error(FlowError::Invalid("level")));
    }
    check_owner(&services, &session).await?;
    let token = bk::token(24);
    let t = token.clone();
    let link = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |c| {
        if !store::own_calendar(c, calendar)? {
            return Ok::<_, db::DbError>(Err(not_found()));
        }
        if store::count_links(c, calendar)? >= bk::MAX_LINKS_PER_CALENDAR {
            return Ok(Err(status(StatusCode::CONFLICT, codes::TOO_MANY, "Too many links to this calendar")));
        }
        Ok(Ok(store::insert_link(c, &t, calendar, &body.level, Utc::now().timestamp())?))
    })
    .await
    .map_err(db_err)??;
    let (hash, login, now) = (session.user_hash.clone(), session.email.clone(), Utc::now().timestamp());
    if let Err(e) = db::server::with_server_db(&services.server_db, move |c| store::add_address(c, &token, "calendar", &hash, &login, now)).await {
        let id = link.id;
        let _ = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |c| store::delete_link(c, id)).await;
        return Err(db_err(e));
    }
    Ok((StatusCode::CREATED, Json(owner_link(link))).into_response())
}

/// `DELETE /api/calendar/links/{id}`: the link stops answering at once.
pub async fn delete_link(Extension(session): Extension<SessionState>, services: Services, Path(id): Path<i64>) -> Result<Response, AppError> {
    let token = db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |c| store::delete_link(c, id)).await.map_err(db_err)?;
    let Some(token) = token else { return Err(not_found()) };
    let hash = session.user_hash.clone();
    db::server::with_server_db(&services.server_db, move |c| store::remove_address(c, &token, &hash)).await.map_err(db_err)?;
    Ok(Json(json!({ "status": "deleted" })).into_response())
}

// ---------------------------------------------------------------------------
// Visitors and bookers
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, Default)]
pub struct RangeQuery {
    pub from: Option<String>,
    pub to: Option<String>,
    pub duration: Option<u32>,
}

fn instant(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s.trim()).ok().map(|t| t.with_timezone(&Utc))
}

fn range(q: &RangeQuery) -> (DateTime<Utc>, DateTime<Utc>) {
    let from = q.from.as_deref().and_then(instant).unwrap_or_else(Utc::now);
    let to = q.to.as_deref().and_then(instant).filter(|t| *t > from).unwrap_or(from + Duration::days(7));
    (from, to.min(from + Duration::days(bk::MAX_RANGE_DAYS)))
}

/// The page for a public request, limited per client and page (`limits`).
async fn public_visit(services: &Services, slug: &str, client: &str, kind: limits::Kind) -> Result<Visit, AppError> {
    let visit = flow::resolve(services, slug).await.map_err(flow_error)?;
    if !limits::take(slug, client, kind) {
        return Err(flow_error(FlowError::Busy));
    }
    Ok(visit)
}

/// `GET /api/public/booking/{slug}?from=&to=&duration=`: the page and its
/// free slots in the range (none when the page is for signed-in users).
pub async fn public_page(ClientIp(ip): ClientIp, services: Services, Path(slug): Path<String>, Query(q): Query<RangeQuery>) -> Result<Response, AppError> {
    let visit = public_visit(&services, &slug, &limits::client_of_ip(ip), limits::Kind::View).await?;
    let (from, to) = range(&q);
    let view = flow::view(&services, &visit, None, q.duration, from, to).await.map_err(flow_error)?;
    Ok(Json(view).into_response())
}

/// The booking form.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BookBody {
    pub start: String,
    #[serde(default)]
    pub duration: Option<u32>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub time_zone: Option<String>,
    /// The answers to the page's questions, by question id (#330).
    #[serde(default)]
    pub answers: std::collections::HashMap<String, String>,
    /// Addresses to invite too (at most the page's `max_guests`).
    #[serde(default)]
    pub guests: Vec<String>,
    /// The page's policy was ticked.
    #[serde(default)]
    pub consent: bool,
    /// The page's interface language: the booker's mails are in it (one
    /// Rave has, else the owner's language).
    #[serde(default)]
    pub language: Option<String>,
}

/// `POST /api/public/booking/{slug}`: book as someone with the link; the
/// booking holds its place until the address is confirmed.
pub async fn public_book(ClientIp(ip): ClientIp, services: Services, Path(slug): Path<String>, Json(body): Json<BookBody>) -> Result<Response, AppError> {
    let client = limits::client_of_ip(ip);
    let visit = public_visit(&services, &slug, &client, limits::Kind::Book).await?;
    let start = instant(&body.start).ok_or_else(|| flow_error(FlowError::Invalid("start")))?;
    let req = flow::Request {
        start,
        duration: body.duration,
        name: body.name,
        email: body.email,
        note: body.note,
        time_zone: body.time_zone,
        answers: body.answers,
        guests: body.guests,
        consent: body.consent,
        language: body.language,
        client,
    };
    let booked = flow::book(&services, &visit, &Booker::Anonymous, req).await.map_err(flow_error)?;
    Ok((StatusCode::CREATED, Json(booked)).into_response())
}

/// A link's `booking.token` (from the page's fragment).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefBody {
    #[serde(rename = "ref")]
    pub reference: String,
    #[serde(default)]
    pub start: Option<String>,
    #[serde(default)]
    pub duration: Option<u32>,
}

fn split(body: &RefBody) -> Result<(String, String), AppError> {
    flow::split_ref(&body.reference).map(|(a, b)| (a.to_string(), b.to_string())).ok_or_else(|| flow_error(FlowError::BadToken))
}

/// `POST /api/public/booking/{slug}/verify`: the address confirmation link was opened.
pub async fn public_verify(ClientIp(ip): ClientIp, services: Services, Path(slug): Path<String>, Json(body): Json<RefBody>) -> Result<Response, AppError> {
    let visit = public_visit(&services, &slug, &limits::client_of_ip(ip), limits::Kind::Link).await?;
    let (id, token) = split(&body)?;
    let booked = flow::verify(&services, &visit, &id, &token).await.map_err(flow_error)?;
    Ok(Json(booked).into_response())
}

/// `POST /api/public/booking/{slug}/manage`: the booking a manage link is for.
pub async fn public_manage(ClientIp(ip): ClientIp, services: Services, Path(slug): Path<String>, Json(body): Json<RefBody>) -> Result<Response, AppError> {
    let visit = public_visit(&services, &slug, &limits::client_of_ip(ip), limits::Kind::Link).await?;
    let (id, token) = split(&body)?;
    Ok(Json(flow::managed(&services, &visit, &id, &token).await.map_err(flow_error)?).into_response())
}

/// `POST /api/public/booking/{slug}/cancel`: cancel with the manage link.
pub async fn public_cancel(ClientIp(ip): ClientIp, services: Services, Path(slug): Path<String>, Json(body): Json<RefBody>) -> Result<Response, AppError> {
    let visit = public_visit(&services, &slug, &limits::client_of_ip(ip), limits::Kind::Link).await?;
    let (id, token) = split(&body)?;
    Ok(Json(flow::cancel(&services, &visit, &id, Actor::Token(token), None).await.map_err(flow_error)?).into_response())
}

/// `POST /api/public/booking/{slug}/move`: move with the manage link.
pub async fn public_move(ClientIp(ip): ClientIp, services: Services, Path(slug): Path<String>, Json(body): Json<RefBody>) -> Result<Response, AppError> {
    let visit = public_visit(&services, &slug, &limits::client_of_ip(ip), limits::Kind::Link).await?;
    let (id, token) = split(&body)?;
    let start = body.start.as_deref().and_then(instant).ok_or_else(|| flow_error(FlowError::Invalid("start")))?;
    Ok(Json(flow::move_booking(&services, &visit, &id, Actor::Token(token), start, body.duration).await.map_err(flow_error)?).into_response())
}

/// `GET /api/my-bookings/pages/{slug}`: the page as the signed-in user sees
/// it (an account on a mail server of its own sees it as anyone with the
/// link does: `Booker::signed_in`).
pub async fn signed_in_page(Extension(session): Extension<SessionState>, services: Services, Path(slug): Path<String>, Query(q): Query<RangeQuery>) -> Result<Response, AppError> {
    let booker = Booker::signed_in(&services, &session).await.map_err(flow_error)?;
    let visit = public_visit(&services, &slug, &limits::client_of_user(&session.user_hash), limits::Kind::View).await?;
    let (from, to) = range(&q);
    let view = flow::view(&services, &visit, booker.as_ref(), q.duration, from, to).await.map_err(flow_error)?;
    Ok(Json(view).into_response())
}

/// The signed-in user's name for a booking: their default identity's, else the login.
async fn my_name(services: &Services, session: &SessionState) -> String {
    let login = session.email.clone();
    db::pool::with_user_db(&services.db_pool_manager, &session.user_hash, move |c| {
        Ok(db::identities::get_default_identity(c)?.map(|i| i.display_name).filter(|n| !n.trim().is_empty()).unwrap_or(login))
    })
    .await
    .unwrap_or_else(|_: String| session.email.clone())
}

/// `POST /api/my-bookings/pages/{slug}`: book as the signed-in user (no mail step).
pub async fn signed_in_book(Extension(session): Extension<SessionState>, services: Services, Path(slug): Path<String>, Json(body): Json<BookBody>) -> Result<Response, AppError> {
    // An account on a mail server of its own books with the link, as anyone.
    let Some(booker) = Booker::signed_in(&services, &session).await.map_err(flow_error)? else { return Err(flow_error(FlowError::NotAllowed)) };
    let client = limits::client_of_user(&session.user_hash);
    let visit = public_visit(&services, &slug, &client, limits::Kind::Book).await?;
    let start = instant(&body.start).ok_or_else(|| flow_error(FlowError::Invalid("start")))?;
    let name = if body.name.trim().is_empty() { my_name(&services, &session).await } else { body.name };
    let req = flow::Request {
        start,
        duration: body.duration,
        name,
        email: session.email.clone(),
        note: body.note,
        time_zone: body.time_zone,
        answers: body.answers,
        guests: body.guests,
        consent: body.consent,
        language: body.language,
        client,
    };
    let booked = flow::book(&services, &visit, &booker, req).await.map_err(flow_error)?;
    Ok((StatusCode::CREATED, Json(booked)).into_response())
}

/// `GET /api/my-bookings`: My bookings.
pub async fn my_bookings(Extension(session): Extension<SessionState>, services: Services) -> Result<Response, AppError> {
    if off(&services) {
        return Err(not_found());
    }
    let list = flow::my_bookings(&services, &session.user_hash).await.map_err(flow_error)?;
    Ok(Json(json!({ "bookings": list })).into_response())
}

/// `DELETE /api/my-bookings/{id}`: cancel one of My bookings.
pub async fn cancel_mine(Extension(session): Extension<SessionState>, services: Services, Path(id): Path<String>) -> Result<Response, AppError> {
    let visit = flow::visit_of_mine(&services, &session.user_hash, &id).await.map_err(flow_error)?;
    Ok(Json(flow::cancel(&services, &visit, &id, Actor::Booker(session.user_hash.clone()), None).await.map_err(flow_error)?).into_response())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoveBody {
    pub start: String,
    #[serde(default)]
    pub duration: Option<u32>,
}

/// `POST /api/my-bookings/{id}/move`: move one of My bookings.
pub async fn move_mine(Extension(session): Extension<SessionState>, services: Services, Path(id): Path<String>, Json(body): Json<MoveBody>) -> Result<Response, AppError> {
    let visit = flow::visit_of_mine(&services, &session.user_hash, &id).await.map_err(flow_error)?;
    let start = instant(&body.start).ok_or_else(|| flow_error(FlowError::Invalid("start")))?;
    Ok(Json(flow::move_booking(&services, &visit, &id, Actor::Booker(session.user_hash.clone()), start, body.duration).await.map_err(flow_error)?).into_response())
}

// ---------------------------------------------------------------------------
// Share links (public)
// ---------------------------------------------------------------------------

fn link_not_found() -> AppError {
    status(StatusCode::NOT_FOUND, codes::NOT_FOUND, "This link is not available")
}

/// `GET /api/public/calendar/{token}?from=&to=`: what the link shows in the range.
pub async fn public_calendar(ClientIp(ip): ClientIp, services: Services, Path(token): Path<String>, Query(q): Query<RangeQuery>) -> Result<Response, AppError> {
    let Some(r) = crate::booking::links::resolve(&services, &token).await else { return Err(link_not_found()) };
    if !limits::take(&token, &limits::client_of_ip(ip), limits::Kind::View) {
        return Err(flow_error(FlowError::Busy));
    }
    // What the feed covers (30 days back, a year ahead), no further.
    let now = Utc::now();
    let (lo, hi) = (now - Duration::days(30), now + Duration::days(365));
    let (from, to) = range(&q);
    let from = from.clamp(lo, hi);
    let to = to.clamp(from, hi);
    let link = r.link.clone();
    let shown = db::pool::with_user_db(&services.db_pool_manager, &r.owner_hash, move |c| crate::booking::links::shown(c, &link, from, to)).await.map_err(db_err)?;
    Ok(Json(json!({ "name": r.name, "level": r.link.level, "time_zone": r.time_zone, "from": bk::iso(&from), "to": bk::iso(&to), "events": shown })).into_response())
}

/// `GET /api/public/calendar/{token}/calendar.ics`: the link as a feed.
pub async fn public_feed(ClientIp(ip): ClientIp, services: Services, Path(token): Path<String>) -> Result<Response, AppError> {
    let Some(r) = crate::booking::links::resolve(&services, &token).await else { return Err(link_not_found()) };
    if !limits::take(&token, &limits::client_of_ip(ip), limits::Kind::Feed) {
        return Err(flow_error(FlowError::Busy));
    }
    let now = Utc::now();
    let link = r.link.clone();
    let shown = db::pool::with_user_db(&services.db_pool_manager, &r.owner_hash, move |c| {
        crate::booking::links::shown(c, &link, now - Duration::days(30), now + Duration::days(365))
    })
    .await
    .map_err(db_err)?;
    let name = if r.name.trim().is_empty() { "Calendar".to_string() } else { r.name.clone() };
    let body = crate::booking::links::ics(&name, &shown, now);
    let mut res = body.into_response();
    res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("text/calendar; charset=utf-8"));
    res.headers_mut().insert(header::CONTENT_DISPOSITION, HeaderValue::from_static("inline; filename=\"calendar.ics\""));
    Ok(res)
}

// ---------------------------------------------------------------------------
// Routes
// ---------------------------------------------------------------------------

/// The owner's and the signed-in booker's routes: session and CSRF; never in the demo.
pub fn routes(limits: &rave_core::rate_limits::RateLimits) -> crate::routes::Routes {
    use std::time::Duration as D;

    use axum::routing::{delete, get, post, put};
    use tower_governor::GovernorLayer;

    use crate::routes::Routes;

    Routes::new()
        .route("/calendar/booking-pages", get(list_pages).post(create_page))
        .demo_hidden()
        .route("/calendar/booking-pages/{id}", put(update_page).delete(delete_page))
        .route("/calendar/booking-pages/{id}/bookings", get(page_bookings))
        .demo_hidden()
        .route("/calendar/booking-pages/{id}/bookings/{booking}/{action}", post(booking_action))
        .route("/calendar/booking-pages/{id}/team", get(page_team).post(invite_host))
        .demo_hidden()
        .route("/calendar/booking-pages/{id}/team/{login}", delete(remove_host))
        .route("/booking-teams", get(my_teams))
        .demo_hidden()
        .route("/booking-teams/{slug}", put(accept_team).delete(leave_team))
        .route("/calendar/calendars/{id}/links", post(create_link))
        .route("/calendar/links/{id}", delete(delete_link))
        .route("/my-bookings", get(my_bookings))
        .demo_hidden()
        .route("/my-bookings/{id}", delete(cancel_mine))
        .route("/my-bookings/{id}/move", post(move_mine))
        .merge(
            Routes::new()
                .route("/my-bookings/pages/{slug}", get(signed_in_page).post(signed_in_book))
                .demo_hidden()
                .layer(GovernorLayer::new(limits.config(D::from_millis(500), 60))),
        )
        .authed()
}

/// The public side (no session): limited per address, the POSTs more (and
/// with the CSRF header). Every answer is no-store, no-referrer and noindex:
/// the server layers its public links' headers over these
/// (`files_share::public_layer`, in `app_routes`).
pub fn public_routes(limits: &rave_core::rate_limits::RateLimits) -> crate::routes::Routes {
    use std::time::Duration as D;

    use axum::middleware;
    use axum::routing::{get, post};
    use tower_governor::GovernorLayer;

    use rave_core::csrf::csrf_protection;
    use crate::routes::Routes;

    Routes::new()
        .route("/public/booking/{slug}", get(public_page))
        .route("/public/calendar/{token}", get(public_calendar))
        .route("/public/calendar/{token}/calendar.ics", get(public_feed))
        .layer(GovernorLayer::new(limits.config(D::from_millis(500), 60)))
        .merge(
            Routes::new()
                .route("/public/booking/{slug}/book", post(public_book))
                .route("/public/booking/{slug}/verify", post(public_verify))
                .route("/public/booking/{slug}/manage", post(public_manage))
                .route("/public/booking/{slug}/cancel", post(public_cancel))
                .route("/public/booking/{slug}/move", post(public_move))
                .layer(middleware::from_fn(csrf_protection))
                .layer(GovernorLayer::new(limits.config(D::from_secs(6), 10))),
        )
}

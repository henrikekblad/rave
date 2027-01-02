pub mod admin;
pub mod app_tokens;
pub mod asset_links;
pub mod attachments;
pub mod badge;
#[cfg(feature = "matrix")]
pub mod chat;
#[cfg(feature = "matrix")]
pub mod chat_actions;
#[cfg(feature = "matrix")]
pub mod chat_history;
#[cfg(feature = "matrix")]
pub mod chat_compose;
#[cfg(feature = "matrix")]
pub mod chat_direct;
#[cfg(feature = "matrix")]
pub mod chat_links;
#[cfg(feature = "matrix")]
pub mod chat_media;
#[cfg(feature = "matrix")]
pub mod chat_new;
#[cfg(feature = "matrix")]
pub mod chat_search;
#[cfg(feature = "matrix")]
pub mod chat_source;
#[cfg(feature = "matrix")]
pub mod chat_notify;
#[cfg(feature = "matrix")]
pub mod chat_profile;
#[cfg(feature = "matrix")]
pub mod chat_members;
#[cfg(feature = "matrix")]
pub mod chat_typing;
#[cfg(feature = "matrix")]
pub mod chat_kept;
pub mod auth;
pub mod oidc;
pub mod avatars;
// Shared boards' routes (rave-boards), at their old path.
#[cfg(feature = "matrix")]
pub use rave_boards::web::boards;
pub mod mfa;
pub use rave_calendar_app::web::booking;
// Meeting polls (rave-calendar-app, #328).
pub use rave_calendar_app::web::polls;
// The calendar's routes (rave-calendar-app), at their old path.
pub use rave_calendar_app::web::calendar;
// Calendar subscriptions, CalDAV accounts and Microsoft calendars (rave-sync), at their old paths.
pub use rave_sync::web::{calendar_caldav, calendar_graph, calendar_subscriptions};
// A user's settings and saved things (rave-prefs), at their old paths.
pub use rave_prefs::{notification_preferences, pdf_signatures, recent_searches, relay_senders, saved_searches, templates, vacation};
#[cfg(feature = "stickers")]
pub use rave_prefs::stickers;
// The contact groups' routes (rave-contacts), at their old path.
pub use rave_contacts::contact_groups;
pub mod contact_merge;
pub mod contacts;
pub mod activity_log;
pub mod display_preferences;
pub mod drafts;
pub mod export_notice;
pub mod fetch_accounts;
/// Files' routes (rave-files-app), at their old paths.
pub use rave_files_app::web::{files, files_chat, files_docs, files_immich, files_import, files_retention, files_searchable, files_share, files_text};
/// Saving from mail to Files (the mail core's side).
pub mod files_save;
/// The administrators' side of Files' retention locks.
pub mod files_retention_admin;
pub mod files_external;
pub mod files_guest;
pub mod files_external_digest;
pub mod external_listener;
pub mod filter_suggestions;
pub mod filters;
pub mod folder_mgmt;
pub mod folders;
pub mod health;
// The sender identities' routes (rave-identities), at their old path.
pub use rave_identities::identities;
pub mod identity_smtp;
pub mod image_proxy;
pub mod link_proxy;
pub mod mail_import;
pub mod messages;
pub mod oauth_bounce;
pub mod outbox;
#[cfg(test)]
pub(crate) use crate::test_support::probe;
pub mod follow_up;
pub mod bookings;
pub mod mute;
pub mod inbox_tabs;
pub mod quota;
mod registry;
pub mod remote_images;
pub mod search;
/// Notes' routes (rave-notebook), at their old paths.
pub use rave_notebook::web::{notebook, notebook_capture};
pub mod search_all;
// PGP's routes (rave-pgp), at their old path.
pub use rave_pgp::pgp;
pub mod smime;
pub mod push;
pub mod push_actions;
pub mod google_calendar;
// The tasks' routes (rave-boards), at their old paths.
pub use rave_boards::web::{task_comments, task_marks, task_seen, tasks};
pub mod video_preview;
pub mod send;
pub mod shared_mailboxes;
pub mod shared_conversations;
pub mod sharing;
pub mod share_target;
pub mod sessions;
pub mod setup;
pub mod status;
pub mod snooze;
pub mod spam;
pub mod bulk_jobs;
pub mod tag_admin;
pub mod tags;
/// Translating a message in the reading pane (`crate::translate`).
pub mod translate;
/// Responses that carry files someone else made (rave-files), at its old path.
pub(crate) use rave_files::untrusted;
pub mod auto_empty;
pub mod webhooks;

use std::path::Path;
use std::sync::Arc;

#[cfg(test)]
use axum::http::HeaderMap;
use axum::http::header;
use axum::routing::get;
use axum::{Extension, Router, middleware};
use tower_http::CompressionLevel;
use tower_http::compression::CompressionLayer;
use tower_http::compression::predicate::{DefaultPredicate, NotForContentType, Predicate};
use tower_http::cors::CorsLayer;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;

#[cfg(test)]
use crate::auth::session::ServerEndpoint;
#[cfg(test)]
use crate::auth::session::SessionStore;
use crate::config::AppConfig;
#[cfg(test)]
use crate::imap::client::ImapClient;
#[cfg(test)]
use crate::smtp::client::SmtpClient;
pub(crate) use registry::{Demo, RateLimits, Routes};

pub(crate) use crate::client_ip::{ClientIp, ClientIpRule, RealIpKeyExtractor, SecureCookies};
pub use crate::client_ip::log_cookie_mode;

pub use crate::app::AppServices;

/// Every route of the app with what the demo allows on it: the API below
/// `/api` and the pages around it (the fallback, the web app's files, and
/// the outer layers are `create_router`'s).
fn app_routes(config: &AppConfig) -> Routes {
    // The crates' hosts (`Routes::authed`'s session check among them), as
    // `main` installs them: route tests never run `main`, and both
    // listeners are built here (a second call changes nothing).
    crate::hosts::install_all();
    let limits = RateLimits::new(RealIpKeyExtractor { rule: ClientIpRule::from_config(config) });

    let api_router = Routes::new()
        // Without a session.
        .merge(health::routes())
        .merge(setup::routes(&limits))
        .merge(files_share::public_routes(&limits))
        // The public headers over the booking routes, as over Files' public links.
        .merge(booking::public_routes(&limits).layer(middleware::from_fn(files_share::public_layer)))
        .merge(polls::public_routes(&limits).layer(middleware::from_fn(files_share::public_layer)))
        .merge(files_external::public_routes(&limits))
        .merge(files_external_digest::public_routes(&limits))
        .merge(image_proxy::routes())
        .merge(link_proxy::routes())
        .merge(oidc::public_routes(&limits))
        .merge(badge::routes())
        .merge(crate::mcp::public_routes(&limits))
        .nest("/auth", auth::routes(&limits))
        .nest("/admin", admin::routes(&limits))
        // WebSocket route — auth is handled inside the handler via cookie,
        // so it bypasses CSRF and auth_guard middleware.
        .route("/ws", get(crate::realtime::ws::ws_handler))
        // Signed in (session and CSRF), and in Settings → Security
        // re-authentication and rate limits for changes to signing in.
        .merge(mfa::routes(&limits))
        .merge(files_save::routes())
        .merge(folders::routes())
        .merge(messages::routes())
        .merge(spam::routes())
        .merge(snooze::routes())
        .merge(mute::routes())
        .merge(inbox_tabs::routes())
        .merge(follow_up::routes())
        .merge(bookings::routes())
        .merge(send::routes())
        .merge(outbox::routes())
        .merge(drafts::routes())
        .merge(attachments::routes())
        .merge(search::routes())
        .merge(search_all::routes())
        .merge(recent_searches::routes())
        .merge(saved_searches::routes())
        .merge(pdf_signatures::routes())
        .merge(templates::routes())
        .merge(tags::routes())
        .merge(tag_admin::routes())
        .merge(bulk_jobs::routes())
        .merge(identities::routes())
        .merge(identity_smtp::routes())
        .merge(avatars::routes())
        .merge(relay_senders::routes())
        .merge(display_preferences::routes())
        .merge(translate::routes())
        .merge(remote_images::routes())
        .merge(notification_preferences::routes())
        .merge(filters::routes())
        .merge(filter_suggestions::routes())
        .merge(push::routes())
        .merge(push_actions::routes())
        .merge(status::routes())
        .merge(vacation::routes())
        .merge(auto_empty::routes())
        .merge(activity_log::routes())
        .merge(fetch_accounts::routes())
        .merge(mail_import::routes())
        .merge(quota::routes())
        .merge(export_notice::routes())
        .merge(pgp::routes())
        .merge(smime::routes())
        .merge(app_tokens::routes())
        .merge(crate::mcp::routes())
        .merge(webhooks::routes())
        .merge(contact_groups::routes())
        .merge(contacts::routes())
        .merge(contact_merge::routes())
        .merge(calendar::routes())
        .merge(google_calendar::routes())
        .merge(calendar_subscriptions::routes())
        .merge(booking::routes(&limits))
        .merge(polls::routes(&limits))
        .merge(calendar_caldav::routes())
        .merge(tasks::routes())
        .merge(task_marks::routes())
        .merge(task_comments::routes())
        .merge(task_seen::routes())
        .merge(calendar_graph::routes())
        .merge(files::routes())
        .merge(files_chat::routes())
        .merge(files_docs::routes())
        .merge(files_immich::routes())
        .merge(files_import::routes())
        .merge(files_retention::routes())
        .merge(files_searchable::routes())
        .merge(files_share::routes())
        .merge(files_text::routes())
        .merge(files_external::routes(&limits))
        .merge(files_guest::routes())
        .merge(files_external_digest::routes())
        .merge(sharing::routes())
        .merge(shared_conversations::routes())
        .merge(notebook::routes())
        .merge(notebook_capture::routes());

    #[cfg(feature = "stickers")]
    let api_router = api_router.merge(stickers::routes());

    // Matrix chat.
    #[cfg(feature = "matrix")]
    let api_router = api_router
        .merge(chat::routes())
        .merge(chat_history::routes())
        .merge(chat_typing::routes())
        .merge(chat_compose::routes())
        .merge(chat_profile::routes())
        .merge(chat_members::routes())
        .merge(chat_media::routes())
        .merge(chat_actions::routes())
        .merge(chat_source::routes())
        .merge(chat_search::routes())
        .merge(chat_kept::routes())
        .merge(chat_notify::routes())
        .merge(chat_direct::routes())
        .merge(chat_links::routes())
        .merge(chat_new::routes())
        .merge(boards::routes());

    // Outermost, after every merge (stickers and chat too): bring back
    // persisted sessions before any route looks them up. Merged after this
    // layer, the chat routes answered "session expired" to the first request
    // after a restart, and the web app then signed the account out.
    let api_router = api_router.layer(middleware::from_fn(crate::auth::middleware::restore_sessions));

    // The mail app is exported as mail.html next to a mail/ directory, so ServeDir would
    // redirect /mail to /mail/ and then fall back to the start page, which redirects to
    // /mail again on the client; serve the page itself so a reload keeps the URL (and the
    // view in its hash) as it is.
    let mail_page = Path::new(&config.static_dir).join("mail.html");
    // The SSO invitation onboarding page: reads the token from the address.
    // no-store, no-referrer, noindex so a shared link is not cached or leaked.
    let onboarding_page = Path::new(&config.static_dir).join("onboarding.html");
    let onboarding_routes = Routes::new()
        .route_service("/onboarding", ServeFile::new(&onboarding_page))
        .route_service("/onboarding/", ServeFile::new(&onboarding_page))
        .layer(middleware::from_fn(files_share::public_layer));
    // The page of people outside Rave (`files::external`): sign-in, the
    // onboarding link (its token in the fragment) and their shared files.
    let guest_page = Path::new(&config.static_dir).join("guest.html");
    let guest_routes = Routes::new()
        .route_service("/guest", ServeFile::new(&guest_page))
        .route_service("/guest/", ServeFile::new(&guest_page))
        .layer(middleware::from_fn(files_share::public_layer));
    // A public link's page (#118): the web app's share page, which reads the
    // token from the address. no-store, no-referrer, noindex.
    let share_page = Path::new(&config.static_dir).join("share.html");
    let share_routes = Routes::new()
        .route_service("/s/{token}", ServeFile::new(&share_page))
        .layer(middleware::from_fn(files_share::public_layer));
    // A booking page (#263), a calendar's share link and a meeting poll: the web app's pages,
    // which read the slug or token from the address. no-store, no-referrer,
    // noindex.
    let book_page = Path::new(&config.static_dir).join("book.html");
    let cal_page = Path::new(&config.static_dir).join("cal.html");
    // A meeting poll (#328): the web app's poll page, which reads the slug
    // (and a personal link from the fragment).
    let poll_page = Path::new(&config.static_dir).join("poll.html");
    let booking_routes = Routes::new()
        .route_service("/b/{slug}", ServeFile::new(&book_page))
        .route_service("/c/{token}", ServeFile::new(&cal_page))
        .route_service("/p/{slug}", ServeFile::new(&poll_page))
        .layer(middleware::from_fn(files_share::public_layer));
    Routes::new()
        .nest("/api", api_router)
        .route_service("/mail", ServeFile::new(&mail_page))
        .route_service("/mail/", ServeFile::new(&mail_page))
        .merge(onboarding_routes)
        .merge(guest_routes)
        .merge(share_routes)
        .merge(booking_routes)
        // Android share sheet; normally answered by the service worker (sw.js).
        .route("/share-target", get(share_target::share_get).post(share_target::share_post))
        // OAuth discovery for MCP clients (crate::mcp::oauth; 404 when off).
        .route("/.well-known/oauth-protected-resource", get(crate::mcp::oauth::protected_resource))
        .route("/.well-known/oauth-protected-resource/api/mcp", get(crate::mcp::oauth::protected_resource))
        .route("/.well-known/oauth-authorization-server", get(crate::mcp::oauth::authorization_server))
        .route("/.well-known/openid-configuration", get(crate::mcp::oauth::authorization_server))
        // Files over WebDAV (crate::webdav): app passwords (Basic), no
        // cookies, so no CSRF; bodies stream to the store (no body limit).
        .route("/dav", axum::routing::any(crate::webdav::handle))
        .route("/dav/", axum::routing::any(crate::webdav::handle))
        .route("/dav/{*rest}", axum::routing::any(crate::webdav::handle).layer(axum::extract::DefaultBodyLimit::disable()))
        // Calendar apps' discovery of the CalDAV server (crate::caldav_server; 404 when off).
        .route("/.well-known/caldav", axum::routing::any(crate::caldav_server::well_known))
        // Address books' discovery of the CardDAV server (crate::carddav_server; 404 when off).
        .route("/.well-known/carddav", axum::routing::any(crate::carddav_server::well_known))
        // Passkeys in the Android app (asset_links; 404 when passkeys are off).
        .route("/.well-known/assetlinks.json", get(asset_links::asset_links))
}

/// The routes' demo declarations (tests: the route table).
#[cfg(test)]
pub(crate) fn route_rules(config: &AppConfig) -> Vec<crate::demo::RouteRule> {
    app_routes(config).into_parts().1
}

pub fn create_router(svc: AppServices) -> Router {
    build_router(svc, false)
}

/// The listener of people outside Rave (`FILES_EXTERNAL_BIND`): the same
/// application behind [`external_listener::gate`], with cookies of its own.
pub fn create_external_router(svc: AppServices) -> Router {
    build_router(svc, true)
}

fn build_router(svc: AppServices, external: bool) -> Router {
    let logins = svc.logins();
    let AppServices {
        config,
        transport,
        store,
        imap_client,
        smtp_client,
        http_client,
        search_engine,
        event_bus,
        idle_manager,
        sync_worker_manager,
        outbox_worker_manager,
        mfa_crypto,
        passkey_service,
        link_proxy_secret,
        draft_locks,
        db_pool_manager,
        server_db,
        fetch,
        admin,
        office_preview,
        mcp,
    } = svc;
    let (app, rules) = app_routes(&config).into_parts();

    let index_path = Path::new(&config.static_dir).join("index.html");
    // The start page for a path that is no file of the web app (a page route
    // the app handles itself), but a plain 404 for build files and other
    // assets. A tab still running the previous build asks for chunks this
    // build no longer has: answered with the HTML page (200), the browser got
    // a script that does not parse (or a worker's importScripts failed)
    // instead of a load error the app can see, and the answer was even kept as
    // an immutable build file.
    let index_page = ServeFile::new(index_path);
    let app_page_fallback = tower::service_fn(move |req: axum::extract::Request| {
        use axum::response::IntoResponse;
        use tower::ServiceExt;
        let index_page = index_page.clone();
        async move {
            if is_asset_path(req.uri().path()) {
                return Ok::<_, std::convert::Infallible>(axum::http::StatusCode::NOT_FOUND.into_response());
            }
            Ok(index_page.oneshot(req).await?.into_response())
        }
    });
    let static_service = ServeDir::new(&config.static_dir).fallback(app_page_fallback);

    let demo_state = crate::demo::DemoState::new(&config, crate::demo::Policy::new(rules));
    let mut inner = app
        .fallback_service(static_service)
        .layer(middleware::from_fn(static_cache_headers))
        .layer(middleware::from_fn({
            // Only the demo may be framed: its CSP says by whom (itself, and
            // the sites DEMO_FRAME_ANCESTORS names).
            let framing_allowed = demo_state.is_some();
            let csp_enabled = config.csp_enabled;
            move |req, next| deny_framing(framing_allowed, csp_enabled, req, next)
        }))
        .layer(middleware::from_fn({
            let csp = crate::csp::AppCsp::load(&config)
                .map(|c| {
                    let editor = config.office_editor();
                    Arc::new(
                        c.with_frame_ancestors(demo_state.as_ref().and_then(|d| d.frame_ancestors_directive()))
                            .with_frame_src(editor.as_ref().map(|e| e.origin.as_str())),
                    )
                });
            move |req, next| crate::csp::apply(csp.clone(), req, next)
        }));
    // DEMO_MODE: /demo opens the app (the start page signs in by itself), and
    // every request passes the demo's guard (outermost, before the CSP).
    if let Some(state) = demo_state {
        let base = config.base_path.clone().unwrap_or_default();
        inner = inner
            .route("/demo", get(move || async move { axum::response::Redirect::to(&format!("{base}/")) }))
            .layer(middleware::from_fn(move |req, next| crate::demo::guard(state.clone(), req, next)));
    }

    // If BASE_PATH is set (e.g. "/rav"), nest the entire app under that prefix.
    // OAuth discovery by path insertion (RFC 8414 §3.1, RFC 9728 §3.1) is
    // at the host's root, `/.well-known/<kind>/<base>`: routed here too, for
    // a proxy that sends those paths to Rave. So is assetlinks.json, which
    // Android looks for only at the root of the passkeys' domain, and
    // /.well-known/caldav and /.well-known/carddav, which calendar and
    // contacts apps look for there.
    let router = match config.base_path.as_deref().map(|bp| bp.trim_end_matches('/')) {
        Some(bp) if !bp.is_empty() => {
            // `{bp}/` is the app's start as `{bp}` is: nest() routes `{bp}`
            // and `{bp}/<something>`, never the bare slash. It is what the
            // proxy examples forward, the service worker's scope and where
            // /demo and sign-ins send people, so it is answered by the same
            // app (as `/`), not by a redirect away from the worker's scope.
            let start = inner.clone();
            let start_path = format!("{bp}/");
            let start_page = tower::service_fn(move |req: axum::extract::Request| {
                let start = start.clone();
                let is_start = req.uri().path() == start_path;
                async move {
                    use axum::response::IntoResponse;
                    use tower::ServiceExt;
                    match is_start.then(|| at_the_start(req)).flatten() {
                        Some(req) => start.oneshot(req).await,
                        None => Ok(axum::http::StatusCode::NOT_FOUND.into_response()),
                    }
                }
            });
            Router::new()
            .route("/.well-known/assetlinks.json", get(asset_links::asset_links))
            // Calendar apps look at the host's root (RFC 6764), not below BASE_PATH.
            .route("/.well-known/caldav", axum::routing::any(crate::caldav_server::well_known))
            .route("/.well-known/carddav", axum::routing::any(crate::carddav_server::well_known))
            .route(&format!("/.well-known/oauth-authorization-server{bp}"), get(crate::mcp::oauth::authorization_server))
            .route(&format!("/.well-known/openid-configuration{bp}"), get(crate::mcp::oauth::authorization_server))
            .route(&format!("/.well-known/oauth-protected-resource{bp}/api/mcp"), get(crate::mcp::oauth::protected_resource))
            .nest(bp, inner)
            .fallback_service(start_page)
        }
        _ => inner,
    };

    // Their listener: every route it does not list is absent (404) before
    // any of the route's own middleware runs.
    let router = if external {
        let base = config.base_path.as_deref().map(|bp| bp.trim_end_matches('/')).unwrap_or("").to_string();
        router.layer(middleware::from_fn(move |req, next| external_listener::gate(base.clone(), req, next)))
    } else {
        router
    };

    let mut router = router
        .layer(Extension(idle_manager))
        .layer(Extension(sync_worker_manager))
        .layer(Extension(outbox_worker_manager.clone() as Arc<dyn rave_app::OutboxBell>))
        .layer(Extension(logins))
        .layer(Extension(outbox_worker_manager))
        .layer(Extension(event_bus))
        .layer(Extension(smtp_client))
        .layer(Extension(http_client))
        .layer(Extension(search_engine))
        .layer(Extension(imap_client))
        .layer(Extension(store))
        .layer(Extension(transport))
        .layer(Extension(mfa_crypto))
        .layer(Extension(passkey_service))
        .layer(Extension(draft_locks))
        .layer(Extension(db_pool_manager))
        .layer(Extension(server_db))
        .layer(Extension(fetch))
        .layer(Extension(admin))
        .layer(Extension(office_preview))
        .layer(Extension(mcp))
        .layer(Extension(Arc::new(crate::auth::app_tokens::AppTokenState::default())))
        .layer(Extension(config.clone()))
        .layer(compression_layer())
        .layer(TraceLayer::new_for_http());

    if let Some(secret) = link_proxy_secret {
        router = router.layer(Extension(secret));
    }

    if external {
        // Outermost: the routes (and session restore) see only its cookies.
        return router
            .layer(Extension(crate::auth::external_scope::ExternalListener))
            .layer(middleware::from_fn(external_listener::cookies));
    }
    if config.environment == "development" {
        router.layer(CorsLayer::permissive())
    } else {
        router
    }
}

#[cfg(test)]
mod tests;

/// gzip or Brotli for API JSON and the web app's files (a message list or a JS
/// chunk shrinks to a fifth or less), chosen by the browser's Accept-Encoding.
/// Not for the WebSocket handshake, images (incl. the image proxy), media,
/// fonts or archives, which are already compressed, nor bodies under 32 bytes.
/// Level 4: Brotli's default (11) costs far too much CPU per request.
fn compression_layer() -> CompressionLayer<impl Predicate> {
    let predicate = DefaultPredicate::new()
        .and(NotForContentType::const_new("video/"))
        .and(NotForContentType::const_new("audio/"))
        .and(NotForContentType::const_new("font/woff"))
        .and(NotForContentType::const_new("application/zip"))
        .and(NotForContentType::const_new("application/gzip"))
        .and(NotForContentType::const_new("application/x-gzip"))
        .and(
            |status: axum::http::StatusCode,
             _: axum::http::Version,
             _: &axum::http::HeaderMap,
             _: &axum::http::Extensions| status != axum::http::StatusCode::SWITCHING_PROTOCOLS,
        );
    CompressionLayer::new()
        .quality(CompressionLevel::Precise(4))
        .compress_when(predicate)
}

/// No page of the web app may be framed by another site: `X-Frame-Options:
/// DENY` on every answer outside the API, on top of the CSP's
/// `frame-ancestors`. With `CSP_ENABLED=false` (which operators use to show
/// Rave in a frame of their own, e.g. a Home Assistant panel) only a page
/// opened with an app's OAuth request (`authorize` in the query, any path
/// or spelling, see `crate::mcp::oauth`) gets it: a site could otherwise lay
/// the consent dialog under its own page and get the user to click Allow.
/// The demo (DEMO_MODE, framed where its CSP says) goes without. A page
/// opened with an authorization request never sends it on as a Referer.
async fn deny_framing(framing_allowed: bool, csp_enabled: bool, req: axum::extract::Request, next: middleware::Next) -> axum::response::Response {
    let consent = req
        .uri()
        .query()
        .is_some_and(|q| url::form_urlencoded::parse(q.as_bytes()).any(|(k, _)| k == "authorize"));
    // Everything but the API, as the CSP (crate::csp::apply): the pages,
    // whatever their content type is said to be.
    let page = !req.uri().path().contains("/api/");
    let mut resp = next.run(req).await;
    // With CSP_ENABLED=false the operator may frame Rave on purpose (a Home
    // Assistant iframe panel): then only the consent page is refused.
    if page && !framing_allowed && (csp_enabled || consent) {
        resp.headers_mut().insert(header::X_FRAME_OPTIONS, axum::http::HeaderValue::from_static("DENY"));
    }
    if consent {
        resp.headers_mut().insert(header::REFERRER_POLICY, axum::http::HeaderValue::from_static("no-referrer"));
    }
    resp
}

/// The request with its path set to `/` (the query kept), as nest() hands
/// `{BASE_PATH}` to the app.
fn at_the_start(mut req: axum::extract::Request) -> Option<axum::extract::Request> {
    let path_and_query = match req.uri().query() {
        Some(q) => format!("/?{q}"),
        None => "/".to_string(),
    };
    let mut parts = req.uri().clone().into_parts();
    parts.path_and_query = Some(path_and_query.parse().ok()?);
    *req.uri_mut() = axum::http::Uri::from_parts(parts).ok()?;
    Some(req)
}

/// Whether a path (below BASE_PATH) names a build file or another asset rather
/// than a page: anything under `/_next/`, and files with an asset extension.
fn is_asset_path(path: &str) -> bool {
    if path.starts_with("/_next/") || path.contains("/_next/static/") {
        return true;
    }
    let last = path.rsplit('/').next().unwrap_or("");
    let Some((_, ext)) = last.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "js" | "mjs" | "css" | "map" | "json" | "txt" | "wasm" | "woff" | "woff2" | "ttf" | "otf" | "png" | "jpg" | "jpeg"
            | "gif" | "webp" | "avif" | "svg" | "ico" | "webmanifest"
    )
}

/// Cache rules for the web app's files. Hashed build output under `/_next/static/`
/// never changes, so browsers may keep it for good; everything else (the pages,
/// sw.js, the manifest, icons) must be revalidated, or a browser guesses a cache
/// lifetime from Last-Modified and keeps running an old version after a deploy.
async fn static_cache_headers(req: axum::extract::Request, next: middleware::Next) -> axum::response::Response {
    let path = req.uri().path().to_string();
    let mut resp = next.run(req).await;
    if path.contains("/api/") || resp.headers().contains_key(axum::http::header::CACHE_CONTROL) {
        return resp;
    }
    // Only a build file that was found may be kept for good: a 404 for one an
    // older build asked for must not stick.
    let found = resp.status().is_success() || resp.status() == axum::http::StatusCode::NOT_MODIFIED;
    let value = if path.contains("/_next/static/") && found {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    resp.headers_mut()
        .insert(axum::http::header::CACHE_CONTROL, axum::http::HeaderValue::from_static(value));
    resp
}

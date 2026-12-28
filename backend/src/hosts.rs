//! Every host the crates call back into the server through, installed in
//! one place (#241). A crate below the server defines a host trait, keeps
//! the server's implementation in a `OnceLock` and falls back to a
//! `NoServer` of its own while none is installed; this file installs the
//! server's.
//!
//! [`install_all`] is called by `main` first (after the configuration and
//! the log, before any `init` or spawn) and again by `routes::app_routes`,
//! so the route tests, which never run `main`, and both listeners have
//! them too. Installing is idempotent (a second call is ignored). `main`
//! refuses to start when [`missing`] names one: that can only be a build
//! mistake, better found at start than as a host that silently does
//! nothing.
//!
//! Hosts that need handles made at start stay where those are made:
//! - `rave_chat::host::ChatHost`: `matrix::init` (the event bus, the
//!   pools, the search engine)
//! - `rave_mail::oauth::MailOAuth`: `auth::oidc::init` / `init_runtime`
//!   (the server database and the user flags)
//!
//! The server's version (`rave_core::version`) is installed here too, and
//! checked in [`missing`]: it is a plain value, not a host trait.
//!
//! A new host: its install here, its `installed()` in [`missing`], and its
//! file in `INSTALLED_HERE` or `INSTALLED_AT_START` (the test
//! `every_host_is_listed` finds them by their `OnceLock`). Its `NoServer`
//! refuses whatever decides access (AGENTS.md, "Host traits").

use std::sync::Arc;

/// Install every host that needs nothing made at start. A second call
/// changes nothing.
pub fn install_all() {
    // What the crates send under Rave's name (User-Agent) carries the server's version.
    rave_core::version::install(env!("CARGO_PKG_VERSION"));
    // `Routes::authed` (rave-core) checks the session with the server's guard.
    rave_core::routes::install_auth_guard(|req, next| Box::pin(crate::auth::middleware::auth_guard(req, next)));
    // The identities' routes (rave-identities) reach the outgoing servers and the inbox's classification here.
    rave_identities::host::install(Arc::new(crate::routes::identity_smtp::IdentitiesHost));
    // The tasks' and boards' code (rave-boards) reaches mail folders, Google and the event bus here.
    rave_boards::host::install(Arc::new(crate::tasks::BoardsHost));
    // Fetching (rave-fetch) reaches the background watch's logins and the user's sync here.
    crate::fetch::install_host();
    // Synced task lists (rave-tasks) are written through the server's CalDAV accounts and Google.
    crate::tasks::install_backends();
    // MCP (rave-mcp) keeps the agents' mail logins alive, checks consent
    // re-authentication and tells of new connections here, and runs the server's tools.
    crate::mcp::install_host();
    // Pushes (rave-push) count the badge and find senders' contact photos here.
    rave_push::host::install(Arc::new(crate::unread_badge::PushHost));
    // The calendar (rave-calendar-app) mails an invitation's answer through the server's send path here.
    rave_calendar_app::host::install(Arc::new(crate::calendar::host::CalendarHost));
    // Files' routes (rave-files-app) check mail folders' access, a recent
    // re-authentication and read chat files here.
    rave_files_app::host::install(Arc::new(crate::files::FilesHost));
    // The chat routes' handlers (rave-chat) read the session and answer
    // errors as the routes here do.
    #[cfg(feature = "matrix")]
    crate::matrix::host::install_web();
}

/// A host's name and whether it is installed.
type Check = (&'static str, fn() -> bool);

/// The hosts [`install_all`] installs that are not installed.
pub fn missing() -> Vec<&'static str> {
    let checks: &[Check] = &[
        ("rave-core auth guard", rave_core::routes::auth_guard_installed),
        ("rave-core server version", rave_core::version::installed),
        ("rave-identities IdentitiesHost", rave_identities::host::installed),
        ("rave-boards BoardsHost", rave_boards::host::installed),
        ("rave-fetch FetchHost", rave_fetch::host::installed),
        ("rave-tasks backends", rave_tasks::backends_installed),
        ("rave-mcp McpHost and the server's tools", rave_mcp::host::installed),
        ("rave-push PushHost", rave_push::host::installed),
        ("rave-calendar-app CalendarHost", rave_calendar_app::host::installed),
        ("rave-files-app FilesHost", rave_files_app::host::installed),
        #[cfg(feature = "matrix")]
        ("rave-chat WebHost", rave_chat::web::installed),
    ];
    checks.iter().filter(|(_, installed)| !installed()).map(|(name, _)| *name).collect()
}

#[cfg(test)]
mod tests {
    /// The crates' files that keep a host installed by [`super::install_all`].
    const INSTALLED_HERE: &[&str] = &[
        "crates/core/src/routes.rs",
        "crates/identities/src/host.rs",
        "crates/boards/src/host.rs",
        "crates/fetch/src/host.rs",
        "crates/tasks/src/lib.rs",
        "crates/mcp/src/host.rs",
        "crates/chat/src/web.rs",
        "crates/push/src/host.rs",
        "crates/calendar-app/src/host.rs",
        "crates/files-app/src/host.rs",
    ];

    /// The crates' files that keep a host installed where its handles are
    /// made (see the module's documentation).
    const INSTALLED_AT_START: &[&str] = &["crates/chat/src/host.rs", "crates/mail/src/oauth.rs"];

    /// What a host's `OnceLock` looks like.
    const PATTERNS: &[&str] = &["OnceLock<Arc<dyn ", "OnceLock<fn(", "OnceLock<fn ", "OnceLock<AuthGuard>"];

    fn rust_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                rust_files(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }

    /// Every host in a crate is installed by the server: a crate's file
    /// with a host's `OnceLock` is listed above (and so in `install_all`
    /// and `missing`, or where its handles are made).
    #[test]
    fn every_host_is_listed() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = Vec::new();
        rust_files(&root.join("crates"), &mut files);
        let mut found: Vec<String> = files
            .iter()
            .filter(|f| {
                let text = std::fs::read_to_string(f).unwrap();
                text.lines().any(|l| l.trim_start().starts_with("static ") && PATTERNS.iter().any(|p| l.contains(p)))
            })
            .map(|f| f.strip_prefix(root).unwrap().to_string_lossy().into_owned())
            .collect();
        found.sort();
        let mut listed: Vec<String> = INSTALLED_HERE.iter().chain(INSTALLED_AT_START).map(|s| s.to_string()).collect();
        listed.sort();
        assert_eq!(found, listed, "a host's OnceLock in a crate: install it in hosts::install_all (and check it in missing) or list where it is installed");
    }
}

//! `rav-email-server agent-token <command>`: an agent (MCP) token made from
//! the command line, for a program beside Rave that connects an MCP client
//! by itself. The Home Assistant app (deploy/homeassistant, rave-ha) makes
//! one at start and hands it to Home Assistant's MCP integration through the
//! Supervisor's discovery (docs/homeassistant.md). It runs as Rave's user
//! while Rave runs: the server database is SQLite in WAL mode, and a request
//! with the token reads the row from it, so the running server needs no word
//! of it.
//!
//! - `create [--login <login>] --name <name> --scopes <a,b,...> [--replace <id>]`:
//!   a token for `login` (absent: the administrator, the first one named in
//!   RAVE_ADMINS or else the one the first-run page made) with those MCP
//!   scopes and no end date, as Settings → Apps & access makes one (logged
//!   in the user's Activity log as a new AI agent token; no Web Push, which
//!   only the server can send). One JSON line on stdout: `id`, `login`,
//!   `scope`, `token`. The token is in that line only, never in a log.
//!   `--replace` revokes that token (whoever's it is) once the new one is made.
//! - `usable <id>`: exit 0 when the token is there and works, 4 when it is
//!   there but expired (past its end date or unused for 90 days), 1 when it
//!   is gone (revoked in Settings, by a password change or an administrator).
//! - `revoke <id>`: remove it (0 also when it was already gone).
//!
//! Exit codes: 0 done, 1 refused or failed (on stderr), 2 usage, 3 not yet:
//! there is no administrator yet, or the user has not signed in to Rave once
//! (an agent token needs the user's data; `mcp::post` refuses it otherwise),
//! so the caller may try again later.

use std::path::Path;

use crate::auth::app_tokens;
use crate::config::AppConfig;
use crate::db::app_tokens as store;
use crate::db::server::{ServerDb, with_server_db};

const USAGE: &str = "usage: rav-email-server agent-token create [--login <login>] --name <name> --scopes <a,b,...> [--replace <id>] \
                     | usable <id> | revoke <id>";

/// A refusal: its exit code and what stderr says.
#[derive(Debug, PartialEq, Eq)]
pub struct Refusal(pub i32, pub String);

fn refused(msg: impl Into<String>) -> Refusal {
    Refusal(1, msg.into())
}

fn not_yet(msg: impl Into<String>) -> Refusal {
    Refusal(3, msg.into())
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct CreateArgs {
    pub login: Option<String>,
    pub name: String,
    pub scopes: Vec<String>,
    pub replace: Option<String>,
}

fn parse_create(args: &[String]) -> Option<CreateArgs> {
    let mut out = CreateArgs::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let v = it.next()?.trim().to_string();
        match a.as_str() {
            "--login" if !v.is_empty() => out.login = Some(v),
            "--name" => out.name = v,
            "--scopes" => out.scopes = v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
            "--replace" if !v.is_empty() => out.replace = Some(v),
            _ => return None,
        }
    }
    Some(out)
}

/// The administrator a token is made for when no login is given: the first
/// one RAVE_ADMINS names, else the one the first-run page made.
fn administrator(config: &AppConfig) -> Option<String> {
    if config.has_rave_admins() {
        return config.rave_admins.split(',').map(|a| a.trim().to_lowercase()).find(|a| !a.is_empty());
    }
    crate::routes::setup::load(config);
    config.first_admin.get()
}

/// What `create` printed: the new token and whose it is.
#[derive(Debug)]
pub struct Created {
    pub id: String,
    pub login: String,
    pub scope: String,
    pub token: String,
}

pub async fn create(config: &AppConfig, server_db: &ServerDb, a: CreateArgs) -> Result<Created, Refusal> {
    if config.demo.mode {
        return Err(refused("agent tokens are not offered in the demo"));
    }
    if !config.mcp_enabled {
        return Err(refused("AI agents (MCP) are turned off on this server (MCP_ENABLED)"));
    }
    let name = a.name.trim().to_string();
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return Err(refused("--name: 1 to 64 characters"));
    }
    let scope = app_tokens::mcp_scope_list(&a.scopes).map_err(|e| refused(format!("--scopes: {e}")))?;
    if !config.files_enabled && scope.split(' ').any(|s| s.starts_with("files.")) {
        return Err(refused("--scopes: Files are not enabled on this server"));
    }
    if !config.notebook_on() && scope.split(' ').any(|s| s.starts_with("notes.")) {
        return Err(refused("--scopes: Notes are not enabled on this server"));
    }
    let login = match a.login {
        Some(l) => config.login_key(&l),
        None => administrator(config).ok_or_else(|| not_yet("no administrator yet (the first-run page makes one)"))?,
    };
    let resolved = crate::users::login_case::resolve(config, server_db, &login, crate::users::login_case::Scope::Configured)
        .await
        .map_err(|e| refused(format!("{login}: {e}")))?;
    if !resolved.exists || !Path::new(&config.data_dir).join(&resolved.hash).join("db.sqlite").is_file() {
        return Err(not_yet(format!("{login} has not signed in to Rave yet")));
    }
    let user_hash = resolved.hash;
    let minted = app_tokens::mint();
    let now = chrono::Utc::now().timestamp();
    let (id, uh, lg, n, s, hash) =
        (minted.id.clone(), user_hash.clone(), login.clone(), name.clone(), scope.clone(), minted.secret_sha256.clone());
    let made = with_server_db(server_db, move |c| {
        let row = store::NewToken { id: &id, user_hash: &uh, login: &lg, name: &n, scope: &s, secret_sha256: &hash, created_at: now, expires_at: None };
        store::create(c, &row, app_tokens::MAX_PER_USER)
    })
    .await
    .map_err(|e| refused(format!("server database: {e}")))?;
    if !made {
        return Err(refused(format!("{login} has {} app tokens already; revoke one in Settings → Apps & access", app_tokens::MAX_PER_USER)));
    }
    if let Some(old) = a.replace.filter(|old| *old != minted.id) {
        revoke(server_db, &old).await?;
    }
    log_new_token(&config.data_dir, &user_hash, &minted.id, &name, &scope, now);
    Ok(Created { id: minted.id, login, scope, token: minted.token })
}

/// The Activity log entry Settings' own tokens get (`auth::new_access`). A
/// failure costs only the entry: the token is made.
fn log_new_token(data_dir: &str, user_hash: &str, id: &str, name: &str, scope: &str, now: i64) {
    let entry = crate::auth::new_access::entry(&crate::auth::new_access::Made { id, name, kind: app_tokens::kind(scope, false), scope });
    let written = rusqlite::Connection::open(Path::new(data_dir).join(user_hash).join("db.sqlite"))
        .map_err(|e| e.to_string())
        .and_then(|c| {
            c.busy_timeout(std::time::Duration::from_secs(5)).map_err(|e| e.to_string())?;
            crate::db::activity_log::insert(&c, &entry, now).map_err(|e| e.to_string())
        });
    if let Err(e) = written {
        eprintln!("agent-token: the token is made, but the Activity log entry failed: {e}");
    }
}

/// Whether the token is there and works: `Ok(true)`, there but expired
/// `Ok(false)`, gone `Err` (exit 1).
pub async fn usable(server_db: &ServerDb, id: &str) -> Result<bool, Refusal> {
    let id_ = id.to_string();
    let found = with_server_db(server_db, move |c| store::find(c, &id_)).await.map_err(|e| refused(format!("server database: {e}")))?;
    let Some(t) = found.filter(|t| t.oauth_client_id.is_none() && app_tokens::is_mcp(&t.scope)) else {
        return Err(refused(format!("no agent token {id}")));
    };
    let now = chrono::Utc::now().timestamp();
    Ok(!app_tokens::past_expiry(t.expires_at, now) && !app_tokens::idle_expired(&t.scope, t.created_at, t.last_used_at, now))
}

pub async fn revoke(server_db: &ServerDb, id: &str) -> Result<(), Refusal> {
    let id_ = id.to_string();
    with_server_db(server_db, move |c| match store::find(c, &id_)? {
        Some(t) => store::revoke(c, &t.user_hash, &id_).map(|_| ()),
        None => Ok(()),
    })
    .await
    .map_err(|e| refused(format!("server database: {e}")))
}

/// `rav-email-server agent-token ...`; returns the exit code.
pub async fn cli(config: &AppConfig, args: &[String]) -> i32 {
    let usage = || {
        eprintln!("{USAGE}");
        2
    };
    let server_db = || ServerDb::open(&config.data_dir).map_err(|e| Refusal(1, format!("server database: {e}")));
    let outcome = match (args.first().map(String::as_str), args.get(1), args.len()) {
        (Some("create"), _, _) => {
            let Some(a) = parse_create(&args[1..]) else { return usage() };
            match server_db() {
                Ok(db) => create(config, &db, a).await.map(|c| {
                    println!("{}", serde_json::json!({ "id": c.id, "login": c.login, "scope": c.scope, "token": c.token }));
                    0
                }),
                Err(r) => Err(r),
            }
        }
        (Some("usable"), Some(id), 2) => match server_db() {
            Ok(db) => usable(&db, id).await.map(|ok| if ok { 0 } else { 4 }),
            Err(r) => Err(r),
        },
        (Some("revoke"), Some(id), 2) => match server_db() {
            Ok(db) => revoke(&db, id).await.map(|()| 0),
            Err(r) => Err(r),
        },
        _ => return usage(),
    };
    match outcome {
        Ok(code) => code,
        Err(Refusal(code, msg)) => {
            eprintln!("agent-token: {msg}");
            code
        }
    }
}

#[cfg(test)]
#[path = "agent_token_cli_tests.rs"]
mod tests;

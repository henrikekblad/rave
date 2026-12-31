//! `rav-email-server remove-passkeys <login>` and `remove-2fa <login>`: the
//! command line's side of *Reset two-step*, for a server without a user
//! directory (no Administration) and for an administrator who is locked out
//! themselves (the web refuses administrators, `routes::admin::check_target`).
//!
//! They work while Rave runs: the databases are SQLite in WAL mode, and Rave
//! reads the factors from them at every sign-in. Sessions and app tokens
//! stay: sessions are in the running server's memory, out of reach here.
//!
//! Exit codes: 0 done (also when there was nothing to remove), 1 refused or
//! failed (on stderr), 2 usage.

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, TransactionBehavior};

use crate::config::AppConfig;
use crate::db::mfa::{self, TwoStepReset};
use crate::db::server::{self, ServerDb};
use crate::db::{DbContext, DbResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Remove {
    /// Both kinds of passkey and passkey-only sign-in.
    Passkeys,
    /// Those and the authenticator app.
    AllFactors,
}

impl Remove {
    pub fn from_command(command: &str) -> Option<Self> {
        match command {
            "remove-passkeys" => Some(Self::Passkeys),
            "remove-2fa" => Some(Self::AllFactors),
            _ => None,
        }
    }

    fn command(self) -> &'static str {
        match self {
            Self::Passkeys => "remove-passkeys",
            Self::AllFactors => "remove-2fa",
        }
    }
}

/// Remove the factors from one data directory's database, all or nothing.
/// Whether an authenticator app is still enrolled comes second.
fn remove_from(db: &Path, what: Remove) -> DbResult<(TwoStepReset, bool)> {
    let mut conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    // The running server may be writing (a sync in progress).
    conn.busy_timeout(Duration::from_secs(10))?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let removed = match what {
        Remove::Passkeys => mfa::remove_passkeys(&tx)?,
        Remove::AllFactors => mfa::reset_two_step(&tx)?,
    };
    let totp_left = mfa::is_totp_enrolled(&tx)?;
    tx.commit()?;
    Ok((removed, totp_left))
}

pub async fn cli(config: &AppConfig, what: Remove, args: &[String]) -> i32 {
    let name = what.command();
    let login = match args {
        [l] if !l.starts_with('-') => crate::users::accounts::clean_login(l),
        _ => None,
    };
    let Some(login) = login else {
        eprintln!("usage: rav-email-server {name} <login>");
        return 2;
    };
    match run(config, what, &login).await {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{name}: {e}");
            1
        }
    }
}

async fn run(config: &AppConfig, what: Remove, login: &str) -> Result<(), String> {
    // Run by hand outside the service, DATA_DIR is easily missing: opening
    // the server database would then make an empty one somewhere else.
    if !Path::new(&config.data_dir).join("server.sqlite").is_file() {
        return Err(format!("no Rave data in {} (is DATA_DIR set as for the server?)", config.data_dir));
    }
    let server_db = ServerDb::open(&config.data_dir)?;
    // Deleted in the web and waiting for the purge: *Reset two-step* leaves
    // these alone too.
    let l = login.to_string();
    if server::with_server_db(&server_db, move |c| server::deletion_pending(c, &l)).await?.is_some() {
        return Err(format!("{login} is deleted and waits to be purged; restore the user first"));
    }
    // Every spelling's directory, as *Reset two-step* does: sign-in refuses
    // one without a factor beside another that has one (`users::login_case`).
    let hashes = crate::users::login_case::existing_dirs(config, &server_db, login).await?;
    let mut total = TwoStepReset::default();
    let (mut found, mut totp_left) = (false, false);
    for hash in hashes {
        let db = Path::new(&config.data_dir).join(&hash).join("db.sqlite");
        if !db.is_file() {
            continue;
        }
        found = true;
        let (removed, left) = tokio::task::spawn_blocking(move || remove_from(&db, what).with_context(|| hash))
            .await
            .map_err(|e| e.to_string())??;
        total.totp |= removed.totp;
        total.second_factor_keys += removed.second_factor_keys;
        total.passkeys += removed.passkeys;
        totp_left |= left;
    }
    if !found {
        return Err(format!("no Rave data for {login} (never signed in, or another login?)"));
    }

    println!(
        "{login}: removed {} passkey(s) for signing in, {} passkey(s) for two-step verification{}.",
        total.passkeys,
        total.second_factor_keys,
        match what {
            Remove::Passkeys => "",
            Remove::AllFactors if total.totp => " and the authenticator app",
            Remove::AllFactors => "; there was no authenticator app",
        }
    );
    if totp_left {
        println!("The authenticator app is still asked for at sign-in.");
    } else {
        println!("The password alone signs in now, until two-step verification is set up again.");
    }
    println!("Open sessions and app tokens were not ended.");

    let (target, now) = (login.to_string(), chrono::Utc::now().timestamp());
    let detail = format!(
        "{} totp={} second_factor_passkeys={} passkeys={} signed_out=false",
        what.command(),
        total.totp,
        total.second_factor_keys,
        total.passkeys
    );
    server::with_server_db(&server_db, move |c| {
        server::log_admin_action(c, now, "(command line)", "reset_two_step", Some(&target), Some(&detail))
    })
    .await
    .map(|_| ())
    .map_err(|e: crate::db::DbError| format!("done, but not written to the administrators' log: {e}"))
}

#[cfg(test)]
#[path = "two_step_cli_tests.rs"]
mod tests;

use rave_mail::managesieve as client;
// The script parser and generator are in the rave-sieve crate (crates/sieve).
use rave_sieve::generator;
pub use rave_sieve::script;

pub use generator::is_sieve_capable;

use std::sync::Arc;

use crate::auth::session::ServerEndpoint;
use crate::config::AppConfig;
use crate::db::filters::FilterRule;

use client::{SieveConn, SieveTarget};
use script::Script;

fn target(config: &AppConfig) -> Option<SieveTarget> {
    Some(SieveTarget {
        host: config.sieve_host.clone()?,
        port: config.sieve_port,
        ca_cert_path: config.tls_ca_cert_path.clone(),
        require_tls: config.tls_enabled,
    })
}

/// The ManageSieve server for a login to `imap`: SIEVE_HOST belongs to the
/// configured mail server, so a login for another server (ALLOW_CUSTOM_MAIL_SERVERS)
/// gets none and its password is never sent there.
fn target_for(config: &AppConfig, imap: &ServerEndpoint) -> Option<SieveTarget> {
    target(config).filter(|_| crate::mail_transport::is_configured_imap(config, imap))
}

/// Whether filters live in a server-side Sieve script (SIEVE_HOST + SIEVE_SCRIPT)
/// instead of Rav's database.
pub fn server_mode(config: &AppConfig) -> bool {
    config.sieve_host.is_some() && config.sieve_script.is_some()
}

/// Whether the filters of this login are its server-side script
/// ([`server_mode`] and a login to the configured mail server), which Rave
/// can read ([`script_rules`]).
pub fn edits_script(config: &AppConfig, imap: &ServerEndpoint) -> bool {
    server_mode(config) && target_for(config, imap).is_some()
}

/// Whether Rave's own rules (database mode) are handed to the mail server as a
/// Sieve script for this login: rules Sieve can hold then run there, the
/// others ([`is_sieve_capable`]) only in Rave while it is connected.
pub fn pushes_filters(config: &AppConfig, imap: &ServerEndpoint) -> bool {
    !server_mode(config) && target_for(config, imap).is_some()
}

/// Per login: the pushes in the order they were asked for, so an older rule
/// set never overwrites a newer one (each push runs detached), and a hash of
/// the script the server last accepted, so new mail knows whether the server
/// runs the rules Sieve can hold ([`pushed`]).
static PUSH_ORDER: std::sync::LazyLock<dashmap::DashMap<String, Arc<tokio::sync::Mutex<u64>>>> =
    std::sync::LazyLock::new(dashmap::DashMap::new);
static PUSH_TICKETS: std::sync::LazyLock<dashmap::DashMap<String, u64>> = std::sync::LazyLock::new(dashmap::DashMap::new);
static ACCEPTED: std::sync::LazyLock<dashmap::DashMap<String, u64>> = std::sync::LazyLock::new(dashmap::DashMap::new);

fn script_hash(script: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    script.hash(&mut h);
    h.finish()
}

/// A place in line for a push of `email`'s rules taken now: a push with an
/// older ticket that runs after a newer one is skipped.
pub fn push_ticket(email: &str) -> u64 {
    let mut n = PUSH_TICKETS.entry(email.to_lowercase()).or_insert(0);
    *n += 1;
    *n
}

/// Push all rules to ManageSieve if sieve_host is configured (database mode
/// only; in server mode the script itself is edited). `trash` is the
/// account's trash folder (Delete files there). With a `ticket` (see
/// [`push_ticket`]) the push is skipped when a newer one has run. A failure is
/// logged and returned; until a push succeeds, new mail is filtered by Rave
/// with every rule (see [`pushed`]).
pub async fn push_filters(
    config: &AppConfig,
    imap: &ServerEndpoint,
    email: &str,
    password: &str,
    rules: &[FilterRule],
    trash: &str,
    ticket: Option<u64>,
) -> Result<(), String> {
    if server_mode(config) {
        return Ok(());
    }
    let Some(target) = target_for(config, imap) else { return Ok(()) };
    let key = email.to_lowercase();
    let order = PUSH_ORDER.entry(key.clone()).or_default().clone();
    let mut last = order.lock().await;
    if let Some(t) = ticket {
        if t <= *last {
            return Ok(());
        }
        *last = t;
    }
    let script = generator::generate_sieve_script(rules, trash);
    match client::push_script(&target, email, password, "rav-filters", &script).await {
        Ok(()) => {
            ACCEPTED.insert(key, script_hash(&script));
            Ok(())
        }
        Err(e) => {
            ACCEPTED.remove(&key);
            tracing::warn!(error = %e, "ManageSieve push failed - Rave filters new mail with every rule until a push succeeds");
            Err(e)
        }
    }
}

/// Whether the mail server runs these rules for `email`: the script Rave last
/// pushed (and the server accepted) is the one they make now. When not, Rave
/// must run the rules Sieve could hold itself.
pub fn pushed(email: &str, rules: &[FilterRule], trash: &str) -> bool {
    ACCEPTED
        .get(&email.to_lowercase())
        .is_some_and(|h| *h == script_hash(&generator::generate_sieve_script(rules, trash)))
}

#[cfg(test)]
pub(crate) fn note_accepted(email: &str, rules: &[FilterRule], trash: &str) {
    ACCEPTED.insert(email.to_lowercase(), script_hash(&generator::generate_sieve_script(rules, trash)));
}

/// One edit of a user's script at a time. Each edit reads the script,
/// changes it and writes it back; two at once (a filter saved while Mark as
/// Junk adds a sender) would otherwise lose one of the changes.
static EDIT_LOCKS: std::sync::LazyLock<dashmap::DashMap<String, Arc<tokio::sync::Mutex<()>>>> =
    std::sync::LazyLock::new(dashmap::DashMap::new);

/// An open server-side script: edit it with `script`, then `save`. The user's
/// edit lock is held until it is saved, closed or dropped.
pub struct ServerScript {
    _editing: tokio::sync::OwnedMutexGuard<()>,
    conn: SieveConn,
    name: String,
    email: String,
    /// The script did not exist (or none was active): create and activate it on save.
    activate: bool,
    pub script: Script,
}

impl ServerScript {
    /// Read the configured script. SIEVE_SCRIPT is a script name, or "active" for
    /// whichever script is active (falling back to "rav-filters" when none is).
    pub async fn open(config: &AppConfig, imap: &ServerEndpoint, email: &str, password: &str) -> Result<Self, String> {
        target(config).ok_or("ManageSieve is not configured")?;
        let target = target_for(config, imap).ok_or("ManageSieve is only available for the configured mail server")?;
        let wanted = config.sieve_script.clone().ok_or("SIEVE_SCRIPT is not set")?;
        let lock = EDIT_LOCKS.entry(email.to_lowercase()).or_default().clone();
        let editing = lock.lock_owned().await;
        let mut conn = SieveConn::connect(&target, email, password).await?;
        let scripts = conn.list_scripts().await?;
        let follow_active = wanted.eq_ignore_ascii_case("active");
        let name = script_name(&wanted, &scripts);
        let exists = scripts.iter().any(|(n, _)| *n == name);
        let text = if exists { conn.get_script(&name).await? } else { String::new() };
        // Activate only a script Rav creates. A named existing script is left as it
        // is: it may be run another way (e.g. sieve-filter on a file) on purpose.
        let activate = !exists && (follow_active || !scripts.iter().any(|(_, active)| *active));
        Ok(Self { _editing: editing, conn, name, email: email.to_string(), activate, script: Script::parse(&text) })
    }

    /// Write the script back. The server validates it; a rejection is returned as-is.
    pub async fn save(mut self) -> Result<(), String> {
        let text = self.script.to_text();
        self.conn.put_script(&self.name, &text).await?;
        // What new mail is matched against for Rave's own actions changes now.
        forget_script_rules(&self.email);
        if self.activate {
            self.conn.set_active(&self.name).await?;
        }
        self.conn.logout().await;
        Ok(())
    }

    pub async fn close(self) {
        self.conn.logout().await;
    }
}

/// The script SIEVE_SCRIPT names: a script's name, or for "active" the active
/// one ("rav-filters" when none is).
fn script_name(wanted: &str, scripts: &[(String, bool)]) -> String {
    if wanted.eq_ignore_ascii_case("active") {
        scripts.iter().find(|(_, active)| *active).map(|(n, _)| n.clone()).unwrap_or_else(|| "rav-filters".to_string())
    } else {
        wanted.to_string()
    }
}

// ---------------------------------------------------------------------------
// The script's rules for new mail
// ---------------------------------------------------------------------------

/// How long new mail uses the script's rules as read before it reads them
/// again: a change made with another Sieve editor counts after this. A
/// change saved through Rave counts at once ([`forget_script_rules`]).
const SCRIPT_RULES_TTL: std::time::Duration = std::time::Duration::from_secs(5 * 60);
/// After the script could not be read, new mail does not ask again for this long.
const SCRIPT_RULES_RETRY: std::time::Duration = std::time::Duration::from_secs(60);

struct CachedRules {
    at: std::time::Instant,
    /// None: the script could not be read.
    rules: Option<Arc<Vec<FilterRule>>>,
}

static SCRIPT_RULES: std::sync::LazyLock<dashmap::DashMap<String, CachedRules>> = std::sync::LazyLock::new(dashmap::DashMap::new);
/// Per login, how often Rave saved the script (a read that a save overtook is not cached).
static SCRIPT_SAVES: std::sync::LazyLock<dashmap::DashMap<String, u64>> = std::sync::LazyLock::new(dashmap::DashMap::new);
/// Per login, when Rave first read each of the script's rules that save to
/// Files or notify a webhook (by [`crate::files::filter_save::seen_key`]),
/// Unix time; 0 for the rules there at the first read since Rave started.
static FIRST_SEEN: std::sync::LazyLock<dashmap::DashMap<String, std::collections::HashMap<String, i64>>> =
    std::sync::LazyLock::new(dashmap::DashMap::new);

/// The rules of a login's server-side script that Rave matches new mail
/// against for its own actions (*Save attachments to Files* and *Notify a
/// webhook*, which Sieve cannot do): the enabled rules the editor can show (raw Sieve is not
/// evaluated), in the script's order. Read over ManageSieve at most every
/// [`SCRIPT_RULES_TTL`] and again after Rave saved the script. A rule's
/// `updated_at` is when Rave first read it (empty for the rules there when
/// Rave started), as the database's rules have when they were last changed.
/// None when the script cannot be read (logged; not asked again for
/// [`SCRIPT_RULES_RETRY`]) or this login has no script ([`edits_script`]).
pub async fn script_rules(config: &AppConfig, imap: &ServerEndpoint, email: &str, password: &str) -> Option<Arc<Vec<FilterRule>>> {
    if !edits_script(config, imap) || password.is_empty() {
        return None;
    }
    let key = email.to_lowercase();
    if let Some(c) = SCRIPT_RULES.get(&key) {
        let ttl = if c.rules.is_some() { SCRIPT_RULES_TTL } else { SCRIPT_RULES_RETRY };
        if c.at.elapsed() < ttl {
            return c.rules.clone();
        }
    }
    let generation = SCRIPT_SAVES.get(&key).map_or(0, |g| *g);
    let rules = match read_script(config, imap, email, password).await {
        Ok(text) => Some(Arc::new(stamp_first_seen(&key, rules_for_new_mail(&text), chrono::Utc::now().timestamp()))),
        Err(e) => {
            tracing::warn!(error = %e, "Sieve script: could not read the filters for new mail");
            None
        }
    };
    // Not kept when Rave saved the script while it was being read.
    if SCRIPT_SAVES.get(&key).map_or(0, |g| *g) == generation {
        SCRIPT_RULES.insert(key, CachedRules { at: std::time::Instant::now(), rules: rules.clone() });
    }
    rules
}

/// Read the script again for new mail: Rave changed it.
pub fn forget_script_rules(email: &str) {
    let key = email.to_lowercase();
    *SCRIPT_SAVES.entry(key.clone()).or_insert(0) += 1;
    SCRIPT_RULES.remove(&key);
}

/// The text of the configured script, read without the edit lock ("" when it
/// does not exist yet).
async fn read_script(config: &AppConfig, imap: &ServerEndpoint, email: &str, password: &str) -> Result<String, String> {
    let target = target_for(config, imap).ok_or("ManageSieve is only available for the configured mail server")?;
    let wanted = config.sieve_script.clone().ok_or("SIEVE_SCRIPT is not set")?;
    let mut conn = SieveConn::connect(&target, email, password).await?;
    let scripts = conn.list_scripts().await?;
    let name = script_name(&wanted, &scripts);
    let text = if scripts.iter().any(|(n, _)| *n == name) { conn.get_script(&name).await } else { Ok(String::new()) };
    conn.logout().await;
    text
}

/// The enabled rules of `text` Rave replays on new mail, in order. Rave
/// never matches a raw rule (Sieve the editor cannot show), so it cannot
/// tell whether one stopped the script: the rules below a raw rule that has
/// `stop` (or `return`) in it are left out, since saving attachments the
/// server never got to is worse than not saving them.
fn rules_for_new_mail(text: &str) -> Vec<FilterRule> {
    let mut rules = Vec::new();
    for r in Script::parse(text).rules() {
        match r.raw.as_deref() {
            Some(raw) if may_stop(raw) => break,
            Some(_) => {}
            None if r.enabled => rules.push(r),
            None => {}
        }
    }
    rules
}

/// Whether Sieve text has a `stop;` or `return;` command (case and spaces
/// aside; also one in a string or comment, which only leaves more out).
fn may_stop(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    ["stop", "return"].iter().any(|word| {
        lower.match_indices(word).any(|(at, _)| {
            let before = lower[..at].chars().next_back();
            let after = lower[at + word.len()..].trim_start();
            !before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == ':') && after.starts_with(';')
        })
    })
}

/// Give the rules that save to Files or notify a webhook the time Rave first
/// read them as their `updated_at` (see [`script_rules`]), and remember it.
fn stamp_first_seen(email: &str, mut rules: Vec<FilterRule>, now: i64) -> Vec<FilterRule> {
    // None: the first read since Rave started, when every rule counts as old.
    let before = FIRST_SEEN.get(email).map(|m| m.clone());
    let mut seen = std::collections::HashMap::new();
    for r in rules.iter_mut().filter(|r| crate::files::filter_save::saves(r) || crate::webhooks::filtered::notifies(r)) {
        let key = crate::files::filter_save::seen_key(r);
        let at = before.as_ref().map_or(0, |m| m.get(&key).copied().unwrap_or(now));
        if at > 0 {
            r.updated_at = chrono::DateTime::from_timestamp(at, 0).map(|t| t.format("%Y-%m-%d %H:%M:%S").to_string()).unwrap_or_default();
        }
        seen.insert(key, at);
    }
    FIRST_SEEN.insert(email.to_string(), seen);
    rules
}

/// Tests: the script's rules as if read from the server now.
#[cfg(test)]
pub(crate) fn seed_script_rules(email: &str, text: &str, now: i64) {
    let key = email.to_lowercase();
    let rules = stamp_first_seen(&key, rules_for_new_mail(text), now);
    SCRIPT_RULES.insert(key, CachedRules { at: std::time::Instant::now(), rules: Some(Arc::new(rules)) });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn managesieve_is_only_for_logins_to_the_configured_server() {
        let config: AppConfig = figment::Figment::new()
            .merge(("imap_host", "imap.example.com"))
            .merge(("sieve_host", "imap.example.com"))
            .extract()
            .unwrap();
        let ep = |host: &str, port: u16| ServerEndpoint { host: host.into(), port, tls: true };
        assert!(target_for(&config, &ep("imap.example.com", 993)).is_some());
        assert!(target_for(&config, &ep("imap.own.example", 993)).is_none());
        assert!(target_for(&config, &ep("imap.example.com", 143)).is_none());
    }

    const SCRIPT: &str = "require [\"fileinto\"];\n\n# rule:[Invoices]\nif address :is \"from\" \"billing@example.com\"\n{\n    # rave:save_files {\"kinds\":\"pdf\"}\n    fileinto \"Bills\";\n}\n\n# rule:[Off]\nif false # header :contains \"subject\" \"x\"\n{\n    # rave:save_files\n}\n\n# rule:[Away]\nif true {\n    vacation \"Away\";\n}\n";

    /// New mail is matched against the enabled rules the editor can show,
    /// with Rave's own action read from its comment.
    #[test]
    fn the_scripts_rules_for_new_mail() {
        let rules = rules_for_new_mail(SCRIPT);
        assert_eq!(rules.len(), 1, "not the disabled one, nor raw Sieve");
        assert_eq!(rules[0].name, "Invoices");
        assert!(crate::files::filter_save::saves(&rules[0]));
        assert_eq!(rules[0].actions[1].action_value.as_deref(), Some("Bills"));
    }

    /// A raw rule that may stop the script hides the rules below it: Rave
    /// cannot tell whether the server reached them.
    #[test]
    fn rules_below_a_raw_rule_that_may_stop_are_not_replayed() {
        let raw_stop = "# rule:[Raw]\nif header :contains \"list-id\" \"example\" {\n    if size :over 1K {\n        fileinto \"Lists\";\n    }\n    STOP ;\n}\n";
        let rules = rules_for_new_mail(&format!("require [\"fileinto\"];\n\n{raw_stop}\n{}", &SCRIPT[SCRIPT.find("# rule:[Invoices]").unwrap()..]));
        assert!(Script::parse(raw_stop).rules()[0].raw.is_some(), "the test rule is raw Sieve");
        assert!(rules.is_empty(), "{rules:?}");
        // A raw rule without stop leaves them, and one below them changes nothing.
        let raw_keep = raw_stop.replace("STOP ;", "");
        let rules = rules_for_new_mail(&format!("require [\"fileinto\"];\n\n{raw_keep}\n{}", &SCRIPT[SCRIPT.find("# rule:[Invoices]").unwrap()..]));
        assert_eq!(rules.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Invoices"]);
        let rules = rules_for_new_mail(&format!("{SCRIPT}\n{raw_stop}"));
        assert_eq!(rules.len(), 1);
        assert!(may_stop("if true { return; }") && may_stop("stop;") && !may_stop("fileinto \"stopped\";") && !may_stop("# nonstop"));
    }

    /// A rule there when Rave first reads the script counts as old (it may
    /// have saved before a restart); one that appears later counts from then,
    /// and keeps that time while it is only moved or renamed.
    #[test]
    fn rules_count_from_when_rave_first_read_them() {
        let email = "first-seen@example.com";
        let first = stamp_first_seen(email, rules_for_new_mail(SCRIPT), 1_000);
        assert_eq!(first[0].updated_at, "");

        let added = format!("{SCRIPT}\n# rule:[Receipts]\nif header :contains \"subject\" \"Receipt\"\n{{\n    # rave:save_files {{\"kinds\":\"all\"}}\n}}\n");
        let later = stamp_first_seen(email, rules_for_new_mail(&added), 2_000);
        assert_eq!(later[0].updated_at, "", "still the old rule");
        assert_eq!(later[1].updated_at, "1970-01-01 00:33:20");

        let renamed = added.replace("# rule:[Receipts]", "# rule:[Kvitton]").replace("# rule:[Invoices]", "# rule:[Bills]");
        let again = stamp_first_seen(email, rules_for_new_mail(&renamed), 3_000);
        assert_eq!(again[0].updated_at, "");
        assert_eq!(again[1].updated_at, "1970-01-01 00:33:20");
    }

    #[test]
    fn rave_saving_the_script_reads_it_again() {
        let config: AppConfig = figment::Figment::new()
            .merge(("imap_host", "imap.example.com"))
            .merge(("sieve_host", "imap.example.com"))
            .merge(("sieve_script", "active"))
            .extract()
            .unwrap();
        let ep = ServerEndpoint { host: "imap.example.com".into(), port: 993, tls: true };
        let email = "forget@example.com";
        seed_script_rules(email, SCRIPT, 1_000);
        assert!(SCRIPT_RULES.contains_key(email));
        forget_script_rules("Forget@Example.com");
        assert!(!SCRIPT_RULES.contains_key(email));
        // Another server's login has no script to read.
        let other = ServerEndpoint { host: "imap.own.example".into(), port: 993, tls: true };
        assert!(edits_script(&config, &ep));
        assert!(!edits_script(&config, &other));
    }
}

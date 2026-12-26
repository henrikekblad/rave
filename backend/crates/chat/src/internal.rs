//! Internal mode (`MATRIX_MODE=internal`, docs/design/matrix-chat.md §17.1):
//! Rave runs against its own non-federated homeserver, creates each user's
//! Matrix account there itself, and drives the bridges listed in
//! `CHAT_SECRETS_DIR/bridges.json`.
//!
//! Secrets (`registration_token`, the bridges' shared secrets) are read once
//! here at start and kept in memory only.

use std::sync::Arc;

use tokio::sync::mpsc;

use crate::bridges::{parse_bridges, BridgeConfig, BridgeLogins, LoginUpdate};

const DEFAULT_SECRETS_DIR: &str = "/chat-secrets";
/// Longest local part Rave makes (Matrix allows a whole ID of 255 bytes).
const MAX_LOCALPART: usize = 48;
/// Local parts the chat server keeps for itself (its admin bot, the stack's
/// own users), besides the bridges' namespaces.
const RESERVED_LOCALPARTS: [&str; 3] = ["_rave_admin", "conduit", "admin"];

pub struct InternalConfig {
    pub homeserver: String,
    pub server_name: String,
    registration_token: String,
    admin_password: Option<String>,
    pub bridges: Arc<BridgeLogins>,
}

impl InternalConfig {
    /// Read the environment and the secrets directory. `Ok(None)` outside
    /// internal mode.
    pub fn from_env() -> Result<Option<(Self, mpsc::UnboundedReceiver<LoginUpdate>)>, String> {
        let mode = std::env::var("MATRIX_MODE").unwrap_or_default();
        match mode.trim() {
            "" | "external" => return Ok(None),
            "internal" => {}
            other => return Err(format!("MATRIX_MODE {other:?} is not internal or external")),
        }
        let env = |k: &str| std::env::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        let homeserver = env("MATRIX_HOMESERVER_URL").ok_or("MATRIX_MODE=internal needs MATRIX_HOMESERVER_URL")?;
        let server_name = env("MATRIX_SERVER_NAME").ok_or("MATRIX_MODE=internal needs MATRIX_SERVER_NAME")?;
        let dir = std::path::PathBuf::from(env("CHAT_SECRETS_DIR").unwrap_or_else(|| DEFAULT_SECRETS_DIR.to_string()));
        let registration_token = std::fs::read_to_string(dir.join("registration_token"))
            .map_err(|e| format!("{}/registration_token: {e}", dir.display()))?
            .trim()
            .to_string();
        if registration_token.is_empty() {
            return Err(format!("{}/registration_token is empty", dir.display()));
        }
        let bridges = match std::fs::read_to_string(dir.join("bridges.json")) {
            Ok(text) => parse_bridges(&text)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                tracing::warn!("Matrix: no bridges.json, so no bridges");
                Vec::new()
            }
            Err(e) => return Err(format!("{}/bridges.json: {e}", dir.display())),
        };
        let ids: Vec<&str> = bridges.iter().map(|b| b.id.as_str()).collect();
        tracing::info!(homeserver, server_name, bridges = ?ids, "Matrix: internal mode");
        let (bridges, updates) = BridgeLogins::new(bridges)?;
        // The homeserver's admin password, for deleting files sent not to
        // keep (matrix::unkept); an older chat set-up has none.
        let admin_password = std::fs::read_to_string(dir.join("admin_password")).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        Ok(Some((Self { homeserver, server_name, registration_token, admin_password, bridges }, updates)))
    }

    /// Internal mode against a test homeserver and test bridges (also for the
    /// server's tests, feature `test-support`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_tests(homeserver: &str, server_name: &str, bridges: Arc<BridgeLogins>) -> Self {
        Self {
            homeserver: homeserver.to_string(),
            server_name: server_name.to_string(),
            registration_token: "test-token".to_string(),
            admin_password: None,
            bridges,
        }
    }

    /// The homeserver admin's password (`CHAT_SECRETS_DIR/admin_password`).
    pub fn admin_password(&self) -> Option<String> {
        self.admin_password.clone()
    }

    pub fn registration_token(&self) -> &str {
        &self.registration_token
    }

    /// The local parts to try for a Rave login, best first, none of them in
    /// a bridge's namespace.
    pub fn localparts(&self, login: &str, user_hash: &str) -> Vec<String> {
        let configs: Vec<&BridgeConfig> = self.bridges.configs().collect();
        let mut out: Vec<String> = localpart_candidates(login, user_hash)
            .into_iter()
            .filter(|l| !RESERVED_LOCALPARTS.contains(&l.as_str()) && !configs.iter().any(|b| b.reserves_localpart(l)))
            .collect();
        // A login that looks like a bridge's own users: a neutral name.
        if out.is_empty() {
            let neutral = localpart_candidates("user", user_hash);
            out.extend(neutral.into_iter().skip(1));
        }
        out
    }
}

/// A Matrix local part from a Rave login (usually a mail address): its local
/// part, lower case, common accented letters folded to ASCII, anything else
/// outside `a-z 0-9 . _ = -` turned into `_`, runs of separators collapsed and
/// trimmed from the ends. Never empty.
pub fn sanitize_localpart(login: &str) -> String {
    let local = login.rsplit_once('@').map(|(l, _)| l).unwrap_or(login);
    let mut out = String::new();
    for ch in local.chars().flat_map(char::to_lowercase) {
        let folded: &str = match ch {
            'a'..='z' | '0'..='9' | '.' | '_' | '-' | '=' => {
                out.push(ch);
                continue;
            }
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => "a",
            'æ' => "ae",
            'ç' | 'č' | 'ć' => "c",
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ę' => "e",
            'ì' | 'í' | 'î' | 'ï' => "i",
            'ł' => "l",
            'ñ' | 'ń' => "n",
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => "o",
            'œ' => "oe",
            'ś' | 'š' => "s",
            'ß' => "ss",
            'ù' | 'ú' | 'û' | 'ü' => "u",
            'ý' | 'ÿ' => "y",
            'ź' | 'ż' | 'ž' => "z",
            'þ' => "th",
            _ => "_",
        };
        out.push_str(folded);
    }
    // Collapse runs of separators to their first, then trim the ends.
    let mut collapsed = String::with_capacity(out.len());
    let is_sep = |c: char| matches!(c, '.' | '_' | '-' | '=');
    for c in out.chars() {
        if is_sep(c) && collapsed.ends_with(is_sep) {
            continue;
        }
        collapsed.push(c);
    }
    let mut s = collapsed.trim_matches(is_sep).to_string();
    if s.len() > MAX_LOCALPART {
        s.truncate(MAX_LOCALPART);
        s = s.trim_end_matches(is_sep).to_string();
    }
    if s.is_empty() { "user".to_string() } else { s }
}

/// The local parts to try in turn: the plain one, then with a short and a
/// longer piece of the user's data hash (stable for the user, so a retry
/// lands on the same name).
pub fn localpart_candidates(login: &str, user_hash: &str) -> Vec<String> {
    let base = sanitize_localpart(login);
    let hash: String = user_hash
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    let mut out = vec![base.clone()];
    for n in [6, 16] {
        if hash.len() >= n {
            out.push(format!("{base}-{}", &hash[..n]));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn localpart_from_login() {
        assert_eq!(sanitize_localpart("alice@example.com"), "alice");
        assert_eq!(sanitize_localpart("Alice.Smith@example.com"), "alice.smith");
        assert_eq!(sanitize_localpart("alice"), "alice");
        assert_eq!(sanitize_localpart("åsa.öberg@example.com"), "asa.oberg");
        assert_eq!(sanitize_localpart("Jürgen Groß@example.com"), "jurgen_gross");
        assert_eq!(sanitize_localpart("alice+news@example.com"), "alice_news");
        assert_eq!(sanitize_localpart("__alice..b__@example.com"), "alice.b");
        assert_eq!(sanitize_localpart("_whatsapp_1@example.com"), "whatsapp_1");
        assert_eq!(sanitize_localpart("@example.com"), "user");
        assert_eq!(sanitize_localpart("李@example.com"), "user");
        assert_eq!(sanitize_localpart("\"a@b\"@example.com"), "a_b");
        let long = format!("{}@example.com", "a".repeat(100));
        assert_eq!(sanitize_localpart(&long).len(), MAX_LOCALPART);
        // Every result only uses what Matrix allows in a local part.
        for login in ["Ünïcödé@example.com", "a/b\\c@example.com", "x y z", "ÆØÅ"] {
            let l = sanitize_localpart(login);
            assert!(!l.is_empty());
            assert!(l.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._=-".contains(c)), "{l}");
        }
    }

    #[test]
    fn candidates_are_stable_and_distinct() {
        let c = localpart_candidates("alice@example.com", "0A1B2C3D4E5F60718293a4b5c6d7e8f9");
        assert_eq!(c, vec!["alice", "alice-0a1b2c", "alice-0a1b2c3d4e5f6071"]);
        assert_eq!(c, localpart_candidates("alice@example.com", "0A1B2C3D4E5F60718293a4b5c6d7e8f9"));
        assert_eq!(localpart_candidates("alice@example.com", "abc"), vec!["alice"]);
    }

    #[test]
    fn bridge_namespaces_are_skipped() {
        let json = serde_json::json!([{
            "id": "whatsapp", "name": "WhatsApp", "provisioning_url": "http://whatsapp:29318", "shared_secret": "s",
            "bot_mxid": "@whatsappbot:chat.example.com", "ghost_prefix": "@whatsapp_",
        }]);
        let (bridges, _rx) = BridgeLogins::new(parse_bridges(&json.to_string()).unwrap()).unwrap();
        let cfg = InternalConfig {
            homeserver: "http://matrix:8008".into(),
            server_name: "chat.example.com".into(),
            registration_token: "t".into(),
            admin_password: None,
            bridges,
        };
        assert_eq!(cfg.localparts("whatsapp_1@example.com", "abcdef0123456789"), vec!["user-abcdef", "user-abcdef0123456789"]);
        assert_eq!(cfg.localparts("whatsappbot@example.com", "abcdef0123456789").len(), 2);
        assert_eq!(cfg.localparts("alice@example.com", "abcdef0123456789")[0], "alice");
        assert_eq!(cfg.localparts("conduit@example.com", "abcdef0123456789")[0], "conduit-abcdef");
        assert_eq!(cfg.localparts("_rave_admin@example.com", "abcdef0123456789")[0], "rave_admin");
    }
}

//! The demo's settings checked at start (DEMO_MODE, `crate::config`):
//! the frame ancestors, the chat settings it cannot run with, the example
//! connected accounts. The demo itself (its guard, limits and sink) is the
//! server's `demo` module, which re-exports these.

/// DEMO_FRAME_ANCESTORS as CSP sources: `https://host[:port]` (or
/// `http://localhost[:port]`, for trying it), separated by spaces or commas.
pub fn frame_ancestors(raw: &str) -> Result<Vec<String>, String> {
    raw.split([' ', ',']).filter(|s| !s.is_empty()).map(|origin| {
        let bad = || format!("DEMO_FRAME_ANCESTORS: `{origin}` is not an origin like https://docs.example.com");
        let (scheme, rest) = origin.split_once("://").ok_or_else(bad)?;
        let (host, port) = match rest.rsplit_once(':') {
            Some((h, p)) if !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit()) => (h, Some(p)),
            _ => (rest, None),
        };
        let host_ok = !host.is_empty()
            && host.len() <= 253
            && host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
            && !host.starts_with(['.', '-']);
        let local = matches!(host, "localhost" | "127.0.0.1");
        if !host_ok || !(scheme == "https" || (scheme == "http" && local)) {
            return Err(bad());
        }
        Ok(match port {
            Some(p) => format!("{scheme}://{host}:{p}"),
            None => format!("{scheme}://{host}"),
        })
    }).collect()
}

/// Chat settings that DEMO_MODE cannot run with: an external Matrix account
/// (`MATRIX_EXTERNAL`) signs in to other homeservers, and
/// `MATRIX_ALLOWED_PRIVATE_HOSTS` opens addresses for it. `env` looks up a
/// variable. `Some(message)`: the server must not start.
pub fn chat_env_problem(env: impl Fn(&str) -> Option<String>) -> Option<String> {
    let set = |k: &str| env(k).map(|v| v.trim().to_ascii_lowercase()).filter(|v| !v.is_empty());
    if set("MATRIX_EXTERNAL").is_some_and(|v| matches!(v.as_str(), "on" | "true" | "yes" | "1")) {
        return Some("DEMO_MODE cannot run with MATRIX_EXTERNAL on (external Matrix accounts reach other servers)".into());
    }
    if set("MATRIX_ALLOWED_PRIVATE_HOSTS").is_some() {
        return Some("DEMO_MODE cannot run with MATRIX_ALLOWED_PRIVATE_HOSTS".into());
    }
    if let Some(mode) = set("MATRIX_MODE")
        && mode != "internal"
    {
        return Some(format!("DEMO_MODE runs chat only with MATRIX_MODE=internal, not `{mode}`"));
    }
    None
}

/// The error code of everything the demo refuses.
pub const DEMO_MODE: &str = "DEMO_MODE";

/// An example connected account of the demo login (`DEMO_ACCOUNTS`): its
/// mail is in the seed mailbox, addressed to it, so the inbox shows it as
/// its own entry. It is stored switched off with no password and is never
/// fetched (other accounts are off in DEMO_MODE, see
/// [`AppConfig::apply_demo_mode`](crate::config::AppConfig::apply_demo_mode)).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DemoAccount {
    pub name: String,
    pub address: String,
    /// "password", "google" or "microsoft" (the icon it is shown with).
    pub auth: String,
    pub host: String,
}

impl DemoAccount {
    /// `name|address|auth|host` entries separated by `;` (blank: none).
    pub fn parse_list(raw: &str) -> Result<Vec<DemoAccount>, String> {
        raw.split(';')
            .map(str::trim)
            .filter(|e| !e.is_empty())
            .map(|entry| {
                let fields: Vec<&str> = entry.split('|').map(str::trim).collect();
                let [name, address, auth, host] = fields[..] else {
                    return Err(format!("DEMO_ACCOUNTS: `{entry}` is not name|address|auth|host"));
                };
                let plain = |s: &str| !s.is_empty() && s.len() <= 200 && !s.chars().any(|c| c.is_control());
                if !plain(name) || !plain(host) || address.parse::<lettre::Address>().is_err() {
                    return Err(format!("DEMO_ACCOUNTS: `{entry}` needs a name, an address and a host"));
                }
                if !matches!(auth, "password" | "google" | "microsoft") {
                    return Err(format!("DEMO_ACCOUNTS: auth must be password, google or microsoft, not `{auth}`"));
                }
                Ok(DemoAccount { name: name.into(), address: address.into(), auth: auth.into(), host: host.into() })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_accounts_are_parsed_strictly() {
        let list = DemoAccount::parse_list(" Gmail|a.b@gmail.example|google|imap.gmail.example ;Lumen & Pine | a@lumenpine.example | password | imap.lumenpine.example;").unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[1], DemoAccount { name: "Lumen & Pine".into(), address: "a@lumenpine.example".into(), auth: "password".into(), host: "imap.lumenpine.example".into() });
        assert!(DemoAccount::parse_list("").unwrap().is_empty());
        for bad in ["Gmail|a@b.example|google", "Gmail|not-an-address|google|h.example", "Gmail|a@b.example|oauth|h.example", "|a@b.example|password|h.example"] {
            assert!(DemoAccount::parse_list(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn chat_settings_that_reach_outside_stop_the_start() {
        let env = |pairs: &'static [(&'static str, &'static str)]| move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
        assert_eq!(chat_env_problem(env(&[])), None);
        assert_eq!(chat_env_problem(env(&[("MATRIX_MODE", "internal"), ("MATRIX_EXTERNAL", "off")])), None);
        assert!(chat_env_problem(env(&[("MATRIX_MODE", "internal"), ("MATRIX_EXTERNAL", "on")])).is_some());
        assert!(chat_env_problem(env(&[("MATRIX_EXTERNAL", " True ")])).is_some());
        assert!(chat_env_problem(env(&[("MATRIX_ALLOWED_PRIVATE_HOSTS", "10.0.0.0/8")])).is_some());
        assert!(chat_env_problem(env(&[("MATRIX_MODE", "external")])).is_some());
    }

    #[test]
    fn frame_ancestors_are_plain_origins() {
        assert_eq!(frame_ancestors("https://docs.example.com, http://localhost:8099").unwrap(), vec!["https://docs.example.com", "http://localhost:8099"]);
        assert!(frame_ancestors("").unwrap().is_empty());
        for bad in ["*", "https://*.example.com", "http://docs.example.com", "https://a.example;script-src", "javascript:alert(1)", "https://"] {
            assert!(frame_ancestors(bad).is_err(), "{bad}");
        }
    }
}

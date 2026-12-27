//! The texts of pushes in the user's language: one catalog per interface
//! language (`push_text/<lang>.json`, flat keys, `{name}` placeholders,
//! plurals as `key.one` / `key.few` / `key.many` / `key.other`), built into the
//! binary (the server image has no frontend files).
//!
//! The language is the one the user picked under Settings → Appearance, else on
//! "auto" the browser language last seen ([`crate::ocr::langs`]), else
//! English; it is cached per user and forgotten when either changes. A key a
//! catalog lacks comes from English.

use std::collections::HashMap;
use std::sync::LazyLock;

use dashmap::DashMap;

use crate::db;

/// The catalogs, by interface language code.
const CATALOGS: [(&str, &str); 13] = [
    ("en", include_str!("en.json")),
    ("sv", include_str!("sv.json")),
    ("da", include_str!("da.json")),
    ("de", include_str!("de.json")),
    ("es", include_str!("es.json")),
    ("fi", include_str!("fi.json")),
    ("fr", include_str!("fr.json")),
    ("it", include_str!("it.json")),
    ("nb", include_str!("nb.json")),
    ("nl", include_str!("nl.json")),
    ("pt", include_str!("pt.json")),
    ("ru", include_str!("ru.json")),
    ("zh-Hans", include_str!("zh-Hans.json")),
];

type Catalog = HashMap<String, String>;

static PARSED: LazyLock<HashMap<&'static str, Catalog>> = LazyLock::new(|| {
    CATALOGS
        .iter()
        .map(|(lang, json)| {
            // The catalogs are checked by the tests: a broken one is a build that never ships.
            let map: Catalog = serde_json::from_str(json).unwrap_or_default();
            (*lang, map)
        })
        .collect()
});

/// The language code a catalog exists for, if any.
pub fn supported(lang: &str) -> Option<&'static str> {
    CATALOGS.iter().map(|(l, _)| *l).find(|l| *l == lang)
}

/// The CLDR plural category of `n` in `lang` (whole numbers): Russian has
/// one/few/many, Chinese a single form, French counts 0 as one, the others
/// only 1.
pub fn plural_category(lang: &str, n: u64) -> &'static str {
    match lang {
        "ru" => {
            let (m10, m100) = (n % 10, n % 100);
            if m10 == 1 && m100 != 11 {
                "one"
            } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
                "few"
            } else {
                "many"
            }
        }
        "zh-Hans" => "other",
        "fr" => {
            if n <= 1 {
                "one"
            } else {
                "other"
            }
        }
        _ => {
            if n == 1 {
                "one"
            } else {
                "other"
            }
        }
    }
}

/// The categories a language's plurals have (the keys its catalog carries).
pub fn categories(lang: &str) -> &'static [&'static str] {
    match lang {
        "ru" => &["one", "few", "many", "other"],
        "zh-Hans" => &["other"],
        _ => &["one", "other"],
    }
}

/// One user's push texts.
#[derive(Clone, Copy)]
pub struct Texts {
    lang: &'static str,
}

/// A shared board's changes told in these words (`tasks::digest::Bundle::text`).
impl rave_tasks::digest::Words for Texts {
    fn get(&self, key: &str, args: &[(&str, &str)]) -> String {
        Texts::get(self, key, args)
    }

    fn raw(&self, key: &str) -> &str {
        Texts::raw(self, key)
    }

    fn plural(&self, key: &str, n: u64, args: &[(&str, &str)]) -> String {
        Texts::plural(self, key, n, args)
    }
}

impl Texts {
    /// English, the fallback.
    #[cfg_attr(not(feature = "matrix"), allow(dead_code))]
    pub const EN: Texts = Texts { lang: "en" };

    pub fn new(lang: &str) -> Self {
        Texts { lang: supported(lang).unwrap_or("en") }
    }

    pub fn lang(&self) -> &'static str {
        self.lang
    }

    /// The raw text of `key`, from English when this catalog lacks it (and
    /// the key itself when English does too).
    pub fn raw(&self, key: &str) -> &'static str {
        PARSED.get(self.lang).and_then(|c| c.get(key)).or_else(|| PARSED.get("en").and_then(|c| c.get(key))).map(String::as_str).unwrap_or("")
    }

    /// `key` with its placeholders filled in.
    pub fn get(&self, key: &str, args: &[(&str, &str)]) -> String {
        fill(self.raw(key), args)
    }

    /// The plural of `key` for `n`, with `{count}` and the other placeholders
    /// filled in.
    pub fn plural(&self, key: &str, n: u64, args: &[(&str, &str)]) -> String {
        let cat = plural_category(self.lang, n);
        let own = PARSED.get(self.lang).and_then(|c| c.get(&format!("{key}.{cat}")).or_else(|| c.get(&format!("{key}.other"))));
        let template = match own {
            Some(t) => t.as_str(),
            None => {
                let en = PARSED.get("en");
                let en_cat = plural_category("en", n);
                en.and_then(|c| c.get(&format!("{key}.{en_cat}")).or_else(|| c.get(&format!("{key}.other")))).map(String::as_str).unwrap_or("")
            }
        };
        let count = n.to_string();
        let mut all = vec![("count", count.as_str())];
        all.extend_from_slice(args);
        fill(template, &all)
    }

    /// Every plural form of `key` (`{count}` left in) as `{one, few?, many?,
    /// other}`: for the service worker, which picks one with
    /// `Intl.PluralRules` for a count it works out itself.
    pub fn plural_forms(&self, key: &str, args: &[(&str, &str)]) -> serde_json::Value {
        let mut out = serde_json::Map::new();
        let lang = if PARSED.get(self.lang).is_some_and(|c| c.contains_key(&format!("{key}.other"))) { self.lang } else { "en" };
        for cat in categories(lang) {
            if let Some(t) = PARSED.get(lang).and_then(|c| c.get(&format!("{key}.{cat}"))) {
                out.insert((*cat).to_string(), serde_json::Value::String(fill(t, args)));
            }
        }
        serde_json::Value::Object(out)
    }

    /// A folder as the folder list names it: the special ones in this
    /// language, the others by their (decoded) name.
    pub fn folder(&self, name: &str) -> String {
        let key = match name.to_lowercase().as_str() {
            "inbox" => Some("folder.inbox"),
            "sent" | "[gmail]/sent mail" => Some("folder.sent"),
            "drafts" | "[gmail]/drafts" => Some("folder.drafts"),
            "archive" | "[gmail]/all mail" => Some("folder.archive"),
            _ => None,
        };
        match key {
            Some(k) => self.raw(k).to_string(),
            None => crate::imap_utf7::decode(name),
        }
    }
}

/// Put `args` into `template`'s `{name}` placeholders.
fn fill(template: &str, args: &[(&str, &str)]) -> String {
    let mut out = template.to_string();
    for (name, value) in args {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

/// What the language was worked out to, per user.
static CACHE: LazyLock<DashMap<String, &'static str>> = LazyLock::new(DashMap::new);

/// The language of a user's pushes: their chosen interface language, else
/// (on "auto") the browser language last seen, else English.
pub async fn lang_for(pool: &db::pool::DbPoolManager, server_db: Option<&db::server::ServerDb>, user_hash: &str) -> &'static str {
    if let Some(l) = CACHE.get(user_hash) {
        return *l;
    }
    let chosen: Result<_, String> = db::pool::with_user_db(pool, user_hash, |c| Ok(db::display_preferences::get_preferences(c)?.language)).await;
    let Ok(chosen) = chosen else { return "en" };
    let lang = match supported(&chosen) {
        Some(l) => l,
        None => match server_db {
            Some(sdb) => {
                let key = crate::ocr::langs::meta_key(user_hash);
                match db::server::with_server_db(sdb, move |c| db::server::meta(c, &key)).await {
                    Ok(seen) => seen.as_deref().and_then(supported).unwrap_or("en"),
                    Err(_) => return "en",
                }
            }
            None => "en",
        },
    };
    CACHE.insert(user_hash.to_string(), lang);
    lang
}

/// The user's language may have changed (the setting, or the browser's).
pub fn forget(user_hash: &str) {
    CACHE.remove(user_hash);
}

/// A notice about the user's account ([`crate::web_push::WebPush::push_notice`]).
pub enum Notice<'a> {
    /// A token, connection or app password was made (`kind`:
    /// `crate::auth::app_tokens::kind`).
    NewAccess { name: &'a str, kind: &'a str },
    /// One ends on `day` (a date in the user's zone).
    AccessEnds { name: &'a str, kind: &'a str, day: &'a str },
    /// A webhook was turned off (`reason`: `crate::webhooks::reasons`).
    WebhookOff { name: &'a str, reason: &'a str },
}

/// The catalog's word for an access kind.
fn kind_key(kind: &str) -> &'static str {
    match kind {
        "agent" => "agent",
        "connection" => "connection",
        "caldav" => "caldav",
        "webdav" => "webdav",
        _ => "badge",
    }
}

impl Notice<'_> {
    /// Whether it comes during Do not disturb: a new access to the account
    /// is a security notice (who made it should hear at once).
    pub fn through_dnd(&self) -> bool {
        matches!(self, Notice::NewAccess { .. })
    }

    /// Title and body.
    pub fn text(&self, tx: &Texts) -> (String, String) {
        match self {
            Notice::NewAccess { name, kind } => (tx.get("access.newTitle", &[("name", name)]), tx.get(&format!("access.newBody.{}", kind_key(kind)), &[])),
            Notice::AccessEnds { name, kind, day } => {
                (tx.get("access.endsTitle", &[("name", name), ("day", day)]), tx.get(&format!("access.endsBody.{}", kind_key(kind)), &[]))
            }
            Notice::WebhookOff { name, reason } => {
                let key = match *reason {
                    crate::webhooks::reasons::GONE => "webhook.gone",
                    crate::webhooks::reasons::TOKEN_REVOKED => "webhook.tokenRevoked",
                    crate::webhooks::reasons::TOKEN_EXPIRED => "webhook.tokenExpired",
                    _ => "webhook.failing",
                };
                (tx.get("webhook.offTitle", &[("name", name)]), tx.get(key, &[]))
            }
        }
    }
}

/// Something on a shared board ([`crate::web_push::WebPush::push_task`];
/// boards need feature `matrix`).
#[cfg_attr(not(feature = "matrix"), allow(dead_code))]
pub enum BoardNotice<'a> {
    Assigned { by: &'a str, card: &'a str },
    Commented { by: &'a str, card: &'a str, preview: &'a str },
    Mentioned { by: &'a str, card: &'a str, preview: &'a str },
    /// A bundle of changes on the board.
    Changes { board: &'a str, bundle: &'a crate::tasks::digest::Bundle },
}

impl BoardNotice<'_> {
    /// Title and body.
    pub fn text(&self, tx: &Texts) -> (String, String) {
        match self {
            BoardNotice::Assigned { by, card } => (tx.get("board.assigned", &[("name", by)]), card.to_string()),
            BoardNotice::Commented { by, card, preview } => (tx.get("board.commented", &[("name", by), ("card", card)]), preview.to_string()),
            BoardNotice::Mentioned { by, card, preview } => (tx.get("board.mentioned", &[("name", by), ("card", card)]), preview.to_string()),
            BoardNotice::Changes { board, bundle } => (tx.get("board.changes", &[("board", board)]), bundle.text(tx)),
        }
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

//! The language of a user's texts outside the browser (pushes, documents'
//! names): the interface language they picked under Settings → Appearance,
//! else on "auto" the browser language last seen (stored by the server's
//! `ocr::langs` under [`meta_key`]), else English. Cached per user and
//! forgotten when either changes. The catalogs themselves are the server's
//! (`push_text`).

use std::sync::LazyLock;

use dashmap::DashMap;

/// The interface languages there are push catalogs for (the server's
/// `push_text` checks its catalogs against this list).
pub const LANGS: [&str; 13] = ["en", "sv", "da", "de", "es", "fi", "fr", "it", "nb", "nl", "pt", "ru", "zh-Hans"];

/// The language code a catalog exists for, if any.
pub fn supported(lang: &str) -> Option<&'static str> {
    LANGS.iter().copied().find(|l| *l == lang)
}

/// The server database's key for the browser language a user on "auto"
/// last opened Rave with.
pub fn meta_key(user_hash: &str) -> String {
    format!("ui_language:{user_hash}")
}

/// What the language was worked out to, per user.
static CACHE: LazyLock<DashMap<String, &'static str>> = LazyLock::new(DashMap::new);

/// The language of a user's pushes: their chosen interface language, else
/// (on "auto") the browser language last seen, else English.
pub async fn lang_for(pool: &rave_db::pool::DbPoolManager, server_db: Option<&rave_db::server::ServerDb>, user_hash: &str) -> &'static str {
    if let Some(l) = CACHE.get(user_hash) {
        return *l;
    }
    let chosen: Result<_, String> = rave_db::pool::with_user_db(pool, user_hash, |c| Ok(rave_db::display_preferences::get_preferences(c)?.language)).await;
    let Ok(chosen) = chosen else { return "en" };
    let lang = match supported(&chosen) {
        Some(l) => l,
        None => match server_db {
            Some(sdb) => {
                let key = meta_key(user_hash);
                match rave_db::server::with_server_db(sdb, move |c| rave_db::server::meta(c, &key)).await {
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

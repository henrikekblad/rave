use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::db;

const PLURALS: [&str; 4] = ["one", "few", "many", "other"];

/// A key split into its base and plural category, if it is one.
fn split(key: &str) -> (&str, Option<&str>) {
    match key.rsplit_once('.') {
        Some((base, cat)) if PLURALS.contains(&cat) => (base, Some(cat)),
        _ => (key, None),
    }
}

fn placeholders(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut rest = text;
    while let Some(i) = rest.find('{') {
        let Some(j) = rest[i..].find('}') else { break };
        out.insert(rest[i + 1..i + j].to_string());
        rest = &rest[i + j + 1..];
    }
    out
}

/// Per base key: whether it is a plural, and its placeholders (every form's).
fn shape(lang: &str) -> BTreeMap<String, (bool, BTreeSet<String>)> {
    let mut out: BTreeMap<String, (bool, BTreeSet<String>)> = BTreeMap::new();
    for (key, text) in &PARSED[lang] {
        let (base, cat) = split(key);
        let entry = out.entry(base.to_string()).or_default();
        entry.0 |= cat.is_some();
        entry.1.extend(placeholders(text));
    }
    out
}

#[test]
fn every_catalog_has_every_key_of_english_with_the_same_placeholders() {
    let en = shape("en");
    assert!(en.len() > 40, "the English catalog parsed");
    for (lang, json) in CATALOGS {
        let parsed: HashMap<String, String> = serde_json::from_str(json).unwrap_or_else(|e| panic!("{lang}.json: {e}"));
        assert!(parsed.values().all(|v| !v.trim().is_empty()), "{lang}: an empty text");
        assert_eq!(shape(lang), en, "{lang}: keys, plurals or placeholders differ from English");
        // Each plural has every form the language's rule can pick.
        for (base, (plural, _)) in &en {
            if *plural {
                for cat in categories(lang) {
                    assert!(parsed.contains_key(&format!("{base}.{cat}")), "{lang}: {base}.{cat} missing");
                }
            }
        }
    }
}

/// rave-core's `lang` knows the languages by these catalogs' codes.
#[test]
fn the_catalogs_are_the_languages_rave_core_knows() {
    let codes: Vec<&str> = CATALOGS.iter().map(|(l, _)| *l).collect();
    assert_eq!(codes, rave_core::lang::LANGS);
}

#[test]
fn plural_rules_follow_cldr() {
    let ru: Vec<&str> = [1, 2, 4, 5, 11, 12, 14, 21, 22, 25, 101, 111, 0].iter().map(|n| plural_category("ru", *n)).collect();
    assert_eq!(ru, ["one", "few", "few", "many", "many", "many", "many", "one", "few", "many", "one", "many", "many"]);
    assert_eq!([0, 1, 2].map(|n| plural_category("fr", n)), ["one", "one", "other"]);
    assert_eq!([0, 1, 2].map(|n| plural_category("zh-Hans", n)), ["other"; 3]);
    for lang in ["en", "sv", "da", "de", "es", "fi", "it", "nb", "nl", "pt"] {
        assert_eq!([0, 1, 2].map(|n| plural_category(lang, n)), ["other", "one", "other"], "{lang}");
    }
}

#[test]
fn counts_read_right_in_russian_swedish_and_english() {
    let ru = Texts::new("ru");
    let words: Vec<String> = [1, 2, 5, 21, 11].iter().map(|n| ru.plural("mail.new", *n, &[])).collect();
    assert_eq!(words, ["1 новое письмо", "2 новых письма", "5 новых писем", "21 новое письмо", "11 новых писем"]);
    assert_eq!(Texts::new("sv").plural("mail.newIn", 3, &[("folder", "Inkorg")]), "3 nya mejl i Inkorg");
    assert_eq!(Texts::EN.plural("mail.newIn", 1, &[("folder", "Inbox")]), "1 new email in Inbox");
    assert_eq!(Texts::new("fr").plural("reminder.more", 0, &[]), "Et 0 autre rappel");
}

#[test]
fn an_unknown_language_or_key_falls_back_to_english() {
    assert_eq!(Texts::new("xx").lang(), "en");
    assert_eq!(Texts::new("auto").lang(), "en");
    assert_eq!(Texts::new("sv").get("no.such.key", &[]), "");
    assert_eq!(Texts::new("sv").folder("INBOX"), "Inkorg");
    assert_eq!(Texts::new("de").folder("[Gmail]/Sent Mail"), "Gesendet");
    assert_eq!(Texts::new("sv").folder("K&APY-p"), "Köp", "other folders by their name");
}

#[test]
fn the_service_worker_gets_every_form_of_the_count_title() {
    let forms = Texts::new("ru").plural_forms("mail.new", &[]);
    assert_eq!(forms["one"], "{count} новое письмо");
    assert_eq!(forms["few"], "{count} новых письма");
    assert_eq!(forms["many"], "{count} новых писем");
    assert!(forms.get("other").is_some());
    let en = Texts::EN.plural_forms("mail.new", &[]);
    assert_eq!(en, serde_json::json!({ "one": "{count} new email", "other": "{count} new emails" }));
}

#[test]
fn notices_and_board_texts_in_the_users_language() {
    let sv = Texts::new("sv");
    let (title, body) = Notice::NewAccess { name: "Laptop", kind: "webdav" }.text(&sv);
    assert_eq!(title, "Ny åtkomst till din Rave: Laptop");
    assert!(body.starts_with("Ett nytt applösenord för Filer har skapats."), "{body}");
    assert!(body.contains("Inställningar → Appar och åtkomst"));
    let (title, body) = Notice::WebhookOff { name: "CI", reason: crate::reasons::GONE }.text(&Texts::EN);
    assert_eq!((title.as_str(), body.as_str()), ("Webhook CI was turned off", "The receiver said it is gone (410)."));
    let (title, body) = Notice::AccessEnds { name: "Bot", kind: "agent", day: "2027-01-05" }.text(&Texts::EN);
    assert_eq!(title, "Bot stops working on 2027-01-05");
    assert_eq!(body, "The AI agent token ends then. Give it a later date under Settings → Apps & access, or make a new one.");
    // English reads as it did before the catalog.
    let (_, body) = Notice::NewAccess { name: "x", kind: "connection" }.text(&Texts::EN);
    assert_eq!(body, "A new app connected with sign-in was made. Not you? Revoke it under Settings → Apps & access.");

    let (title, body) = BoardNotice::Commented { by: "Alice", card: "Plan", preview: "OK" }.text(&sv);
    assert_eq!((title.as_str(), body.as_str()), ("Alice kommenterade \u{201d}Plan\u{201d}", "OK"));
    let (title, _) = BoardNotice::Assigned { by: "Alice", card: "#4" }.text(&Texts::EN);
    assert_eq!(title, "Alice assigned you a card");
}

#[tokio::test]
async fn the_language_is_the_chosen_one_else_the_browsers_else_english() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_str().unwrap().to_string();
    // Its own user: the cache is per process.
    let user = "c0ffee12";
    rave_db::user_data::provision_user_data(&dir, user).unwrap();
    let pool = Arc::new(db::pool::DbPoolManager::new(dir.clone(), 2, Duration::from_secs(600), 50));
    let server_db = db::server::ServerDb::open(&dir).unwrap();

    // "auto" and no browser seen: English.
    assert_eq!(lang_for(&pool, Some(&server_db), user).await, "en");
    // The browser's language, once it is noted (which forgets the cached
    // one), as rave-search's `ocr::langs::note_browser_language` notes it.
    let key = rave_core::lang::meta_key(user);
    let noted: Result<(), String> = db::server::with_server_db(&server_db, move |c| Ok(db::server::set_meta(c, &key, "sv")?)).await;
    noted.unwrap();
    forget(user);
    assert_eq!(lang_for(&pool, Some(&server_db), user).await, "sv");
    // A chosen language wins; changing it forgets the cached one.
    let change = db::display_preferences::UpdateDisplayPreferences { language: Some("de".into()), ..Default::default() };
    db::pool::with_user_db(&pool, user, move |c| Ok::<_, String>(db::display_preferences::update_preferences(c, &change)?)).await.unwrap();
    assert_eq!(lang_for(&pool, Some(&server_db), user).await, "sv", "cached until told");
    forget(user);
    assert_eq!(lang_for(&pool, Some(&server_db), user).await, "de");
    // Without the server database (tests), "auto" is English.
    forget(user);
    let auto = db::display_preferences::UpdateDisplayPreferences { language: Some("auto".into()), ..Default::default() };
    db::pool::with_user_db(&pool, user, move |c| Ok::<_, String>(db::display_preferences::update_preferences(c, &auto)?)).await.unwrap();
    assert_eq!(lang_for(&pool, None, user).await, "en");
    forget(user);
}

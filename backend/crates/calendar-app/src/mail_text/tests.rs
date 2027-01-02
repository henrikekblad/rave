use std::collections::{BTreeMap, BTreeSet};

use super::*;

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

/// Per key, its placeholders.
fn shape(catalog: &HashMap<String, String>) -> BTreeMap<String, BTreeSet<String>> {
    catalog.iter().map(|(k, v)| (k.clone(), placeholders(v))).collect()
}

#[test]
fn every_catalog_has_every_key_of_english_with_the_same_placeholders() {
    let en = shape(&PARSED["en"]);
    assert!(en.len() > 60, "the English catalog parsed");
    for (lang, json) in CATALOGS {
        let parsed: HashMap<String, String> = serde_json::from_str(json).unwrap_or_else(|e| panic!("{lang}.json: {e}"));
        assert!(parsed.values().all(|v| !v.trim().is_empty()), "{lang}: an empty text");
        assert_eq!(shape(&parsed), en, "{lang}: keys or placeholders differ from English");
    }
}

/// rave-core's `lang` knows the languages by these catalogs' codes.
#[test]
fn the_catalogs_are_the_languages_rave_core_knows() {
    let codes: Vec<&str> = CATALOGS.iter().map(|(l, _)| *l).collect();
    assert_eq!(codes, rave_core::lang::LANGS);
}

#[test]
fn a_language_rave_lacks_is_none_and_english_at_the_last() {
    assert_eq!(given(Some("de")), Some("de"));
    assert_eq!(given(Some(" zh-Hans ")), Some("zh-Hans"));
    for other in ["xx", "auto", "de-DE", "", "<script>"] {
        assert_eq!(given(Some(other)), None, "{other}");
    }
    assert_eq!(given(None), None);
    assert_eq!(Texts::kept_or(Some("xx"), "sv").lang(), "sv", "the owner's language");
    assert_eq!(Texts::kept_or(None, "fr").lang(), "fr");
    assert_eq!(Texts::kept_or(Some("de"), "fr").lang(), "de");
    assert_eq!(Texts::new("xx").lang(), "en");
    assert_eq!(Texts::new("sv").get("no.such.key", &[]), "");
}

fn at(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

#[test]
fn times_read_in_the_readers_language_and_zone() {
    let (s, e) = (at("2027-03-01T08:00:00Z"), at("2027-03-01T08:45:00Z"));
    let stockholm = chrono_tz::Europe::Stockholm;
    assert_eq!(Texts::EN.when(s, e, stockholm), "Monday 1 March 2027, 09:00–09:45 (Europe/Stockholm)");
    assert_eq!(Texts::EN.when(s, e, chrono_tz::America::New_York), "Monday 1 March 2027, 03:00–03:45 (America/New_York)");
    assert_eq!(Texts::new("de").when(s, e, stockholm), "Montag, 1. März 2027, 09:00–09:45 (Europe/Stockholm)");
    assert_eq!(Texts::new("sv").when(s, e, stockholm), "måndag 1 mars 2027, 09:00–09:45 (Europe/Stockholm)");
    assert_eq!(Texts::new("ru").when(s, e, stockholm), "понедельник, 1 марта 2027 г., 09:00–09:45 (Europe/Stockholm)");
    assert_eq!(Texts::new("zh-Hans").when(s, e, stockholm), "2027年3月1日星期一 09:00–09:45（Europe/Stockholm）");
    // Over midnight: the end's day too.
    assert_eq!(Texts::EN.when(at("2027-03-01T22:00:00Z"), at("2027-03-02T00:30:00Z"), stockholm), "Monday 1 March 2027, 23:00–Tuesday 2 March 2027, 01:30 (Europe/Stockholm)");
    assert_eq!(Texts::new("fr").at(at("2027-01-05T16:00:00Z"), chrono_tz::Europe::Paris), "mardi 5 janvier 2027, 17:00 (CET)");
    assert_eq!(capitalized("måndag 1 mars"), "Måndag 1 mars");
}

#[test]
fn values_are_put_in_once() {
    let de = Texts::new("de");
    assert_eq!(de.titled("booking.subject.confirmed", "Beratung"), "Buchung bestätigt: Beratung");
    // A title that looks like a placeholder stays as it is.
    assert_eq!(Texts::EN.get("poll.invite", &[("organizer", "{title}"), ("title", "{organizer}")]), "{title} asks when you can meet for \"{organizer}\". Choose the times that suit you here:");
    assert_eq!(Texts::EN.hello(Some("Dana")), "Hello Dana,");
    assert_eq!(de.hello(None), "Hallo,");
}

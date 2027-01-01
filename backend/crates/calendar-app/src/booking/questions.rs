//! What a booking page asks besides the name, the address and the message
//! (#330): the page's own questions, guests the booker invites too, and a
//! policy the booker must accept. The owner sets them in the page's rules
//! ([`super::Rules`]); the answers are kept with the booking (V184) and go
//! into its event's notes, which its hosts' copies repeat.
//!
//! **Questions**: short text (one line), long text, or a choice of one of a
//! list of options; each required or not, in the owner's order. On a page
//! for free times one choice may be the page's **service**: each of its
//! options has a length of its own (a colouring takes longer than a cut),
//! which replaces the page's lengths. The booker picks it before the time,
//! and the server takes the booking's length from the option chosen, never
//! from the request.
//!
//! **Guests** (`max_guests`, 0 = off): addresses the booker adds, invited to
//! the booked event with the booker once the booking counts: never while
//! the booker's own address waits for its confirmation, nor while the owner
//! has not approved it. Each guest counts against the booker's hourly mail
//! budget (`limits::CLIENT_CONFIRMATION_MAILS_PER_HOUR`, with the
//! confirmation mail), the page's guests an hour
//! ([`super::MAX_GUESTS_PER_HOUR`]) and the owner's invitations an hour and
//! a day, as any invitation does. What the guests get carries none of the
//! booker's own words (`mail::object_of`): a booking page cannot be used to
//! mail someone else's text to strangers.
//!
//! **Consent**: a link text and an `https` address; the box must be ticked
//! to book, and when it was is kept with the booking.
//!
//! Answers are plain text everywhere (the web shows them as text, the
//! calendar escapes them); they are never logged.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Questions a page may have, options a choice may have, and their lengths.
pub const MAX_QUESTIONS: usize = 10;
pub const MAX_OPTIONS: usize = 20;
pub const MAX_LABEL: usize = 200;
pub const MAX_OPTION: usize = 100;
pub const MAX_SHORT: usize = 200;
pub const MAX_LONG: usize = 2000;
/// Guests a page may let a booker add.
pub const MAX_GUESTS: u32 = 5;
pub const MAX_CONSENT_TEXT: usize = 200;
pub const MAX_CONSENT_URL: usize = 500;

/// What kind of answer a question takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// One line.
    Short,
    /// Several lines.
    Long,
    /// One of the options.
    Choice,
}

/// One of the page's questions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    /// The form's key for the answer (letters, digits, `-` and `_`).
    pub id: String,
    pub label: String,
    pub kind: Kind,
    #[serde(default)]
    pub required: bool,
    /// A choice's options.
    #[serde(default)]
    pub options: Vec<String>,
    /// A choice that is the page's service: each option's length (minutes),
    /// in the options' order. Empty for any other question.
    #[serde(default)]
    pub lengths: Vec<u32>,
}

impl Question {
    pub fn is_service(&self) -> bool {
        !self.lengths.is_empty()
    }
}

/// The policy a booker must accept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Consent {
    /// The link's text ("I accept the privacy policy").
    pub text: String,
    /// `https://…`
    pub url: String,
}

/// An answer as the booking keeps it: the question's label then (the page's
/// questions may change later) and the answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    pub question: String,
    pub answer: String,
    /// The answer to the page's service question.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub service: bool,
    /// The answer to a choice (the service among them): one of the owner's
    /// own options, never the booker's words, so it may go in a mail to an
    /// address nobody confirmed (`flow::booker_details`). Answers kept
    /// before this was recorded read as free text, and stay out of those.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub choice: bool,
}

fn one_line(s: &str) -> bool {
    !s.chars().any(char::is_control)
}

fn id_ok(id: &str) -> bool {
    (1..=32).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// An `https` address without a user or password in it, one line.
pub fn https_ok(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    url.len() <= MAX_CONSENT_URL
        && !host.is_empty()
        && !host.contains('@')
        && url.chars().all(|c| !c.is_whitespace() && !c.is_control() && c != '<' && c != '>' && c != '"')
}

/// The questions as they may be stored on a page (`free`: a page for free
/// times, the only one that may have a service), or which field is wrong.
pub fn validate(questions: &[Question], free: bool, max_guests: u32, consent: Option<&Consent>) -> Result<(), &'static str> {
    if questions.len() > MAX_QUESTIONS {
        return Err("questions");
    }
    let mut ids: Vec<&str> = Vec::new();
    for q in questions {
        let label = q.label.trim();
        if !id_ok(&q.id) || ids.contains(&q.id.as_str()) || label.is_empty() || label.chars().count() > MAX_LABEL || !one_line(label) {
            return Err("questions");
        }
        ids.push(&q.id);
        match q.kind {
            Kind::Choice => {
                if q.options.is_empty() || q.options.len() > MAX_OPTIONS {
                    return Err("questions");
                }
                let mut seen: Vec<&str> = Vec::new();
                for o in &q.options {
                    let o = o.trim();
                    if o.is_empty() || o.chars().count() > MAX_OPTION || !one_line(o) || seen.contains(&o) {
                        return Err("questions");
                    }
                    seen.push(o);
                }
            }
            Kind::Short | Kind::Long => {
                if !q.options.is_empty() {
                    return Err("questions");
                }
            }
        }
        if q.is_service() {
            // A required choice, a length per option, on a page for free
            // times (a fixed slot's length is the slot's).
            if !free || q.kind != Kind::Choice || !q.required || q.lengths.len() != q.options.len() || q.lengths.iter().any(|d| !(5..=720).contains(d)) {
                return Err("service");
            }
        }
    }
    if questions.iter().filter(|q| q.is_service()).count() > 1 {
        return Err("service");
    }
    if max_guests > MAX_GUESTS {
        return Err("max_guests");
    }
    if let Some(c) = consent {
        let text = c.text.trim();
        if text.is_empty() || text.chars().count() > MAX_CONSENT_TEXT || !one_line(text) || !https_ok(c.url.trim()) {
            return Err("consent");
        }
    }
    Ok(())
}

/// The page's service question, if it has one.
pub fn service(questions: &[Question]) -> Option<&Question> {
    questions.iter().find(|q| q.is_service())
}

/// The lengths a service offers, shortest first, each once.
pub fn service_lengths(q: &Question) -> Vec<u32> {
    let mut v = q.lengths.clone();
    v.sort_unstable();
    v.dedup();
    v
}

/// One line, white space run together, at most `max` characters.
fn short_text(s: &str, max: usize) -> String {
    let one: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    one.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect::<String>().trim().to_string()
}

/// Several lines: control characters but new lines dropped, at most `max`
/// characters, at most two new lines in a row.
fn long_text(s: &str, max: usize) -> String {
    let s = s.replace("\r\n", "\n").replace('\r', "\n");
    let kept: String = s.chars().filter(|c| !c.is_control() || *c == '\n').take(max).collect();
    let mut out = String::with_capacity(kept.len());
    let mut breaks = 0;
    for c in kept.chars() {
        if c == '\n' {
            breaks += 1;
            if breaks > 2 {
                continue;
            }
        } else {
            breaks = 0;
        }
        out.push(c);
    }
    out.trim().to_string()
}

/// The answers to keep for the form's `given` (question id → answer), in
/// the page's order, with the length a service asks for; `Err` names what
/// is wrong (a required answer missing, a choice not among the options).
pub fn answers_of(questions: &[Question], given: &HashMap<String, String>) -> Result<(Vec<Answer>, Option<u32>), &'static str> {
    if given.keys().any(|k| !questions.iter().any(|q| &q.id == k)) {
        return Err("answers");
    }
    let mut out = Vec::new();
    let mut length = None;
    for q in questions {
        let raw = given.get(&q.id).map(String::as_str).unwrap_or("");
        let answer = match q.kind {
            Kind::Short => short_text(raw, MAX_SHORT),
            Kind::Long => long_text(raw, MAX_LONG),
            Kind::Choice => {
                let raw = raw.trim();
                if raw.is_empty() {
                    String::new()
                } else {
                    let Some(i) = q.options.iter().position(|o| o.trim() == raw) else { return Err("answers") };
                    if q.is_service() {
                        length = q.lengths.get(i).copied();
                    }
                    q.options[i].trim().to_string()
                }
            }
        };
        if answer.is_empty() {
            if q.required {
                return Err("answers");
            }
            continue;
        }
        out.push(Answer { question: q.label.trim().to_string(), answer, service: q.is_service(), choice: q.kind == Kind::Choice });
    }
    Ok((out, length))
}

/// The answers as the event's notes show them: `Question: answer` a line
/// each, a long answer on the lines below its question.
pub fn render(answers: &[Answer]) -> String {
    let mut out = String::new();
    for a in answers {
        if !out.is_empty() {
            out.push('\n');
        }
        if a.answer.contains('\n') {
            out.push_str(&format!("{}:\n{}", a.question, a.answer));
        } else {
            out.push_str(&format!("{}: {}", a.question, a.answer));
        }
    }
    out
}

/// The guests the booker asked for: plain addresses, lower case, each
/// mailbox once, never the booker's own or one of the organizer's; at most
/// `max`. `Err` names what is wrong.
pub fn guests_of(given: &[String], max: u32, booker: &str, organizer: &[String]) -> Result<Vec<String>, &'static str> {
    let mut out: Vec<String> = Vec::new();
    let mut keys = vec![super::address_key(booker).0];
    keys.extend(organizer.iter().map(|o| super::address_key(o).0));
    for g in given {
        let g = g.trim().to_lowercase();
        if g.is_empty() {
            continue;
        }
        if !crate::calendar::scheduling::plain_address(&g) {
            return Err("guests");
        }
        let key = super::address_key(&g).0;
        if keys.contains(&key) {
            continue;
        }
        keys.push(key);
        out.push(g);
    }
    if out.len() > max as usize {
        return Err("guests");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(id: &str, kind: Kind, required: bool, options: &[&str]) -> Question {
        Question { id: id.into(), label: format!("Question {id}"), kind, required, options: options.iter().map(|s| s.to_string()).collect(), lengths: Vec::new() }
    }

    fn consent(url: &str) -> Consent {
        Consent { text: "I accept the privacy policy".into(), url: url.into() }
    }

    #[test]
    fn questions_validate() {
        let ok = [q("company", Kind::Short, true, &[]), q("topic", Kind::Choice, false, &["Sales", "Support"]), q("more", Kind::Long, false, &[])];
        assert_eq!(validate(&ok, true, 0, None), Ok(()));
        let many: Vec<Question> = (0..11).map(|i| q(&format!("q{i}"), Kind::Short, false, &[])).collect();
        assert_eq!(validate(&many, true, 0, None), Err("questions"));
        assert_eq!(validate(&[q("a", Kind::Short, false, &[]), q("a", Kind::Long, false, &[])], true, 0, None), Err("questions"), "ids are one each");
        assert_eq!(validate(&[q("a b", Kind::Short, false, &[])], true, 0, None), Err("questions"));
        assert_eq!(validate(&[q("a", Kind::Choice, false, &[])], true, 0, None), Err("questions"), "a choice has options");
        assert_eq!(validate(&[q("a", Kind::Choice, false, &["x", "x"])], true, 0, None), Err("questions"));
        let options: Vec<String> = (0..21).map(|i| format!("o{i}")).collect();
        let refs: Vec<&str> = options.iter().map(String::as_str).collect();
        assert_eq!(validate(&[q("a", Kind::Choice, false, &refs)], true, 0, None), Err("questions"));
        let mut long = q("a", Kind::Short, false, &[]);
        long.label = "x".repeat(201);
        assert_eq!(validate(&[long], true, 0, None), Err("questions"));
        let mut lines = q("a", Kind::Short, false, &[]);
        lines.label = "Name\r\nBcc: x@example.com".into();
        assert_eq!(validate(&[lines], true, 0, None), Err("questions"));
        assert_eq!(validate(&[], true, 6, None), Err("max_guests"));
        assert_eq!(validate(&[], true, 5, None), Ok(()));
    }

    #[test]
    fn a_service_is_one_required_choice_with_a_length_per_option_on_free_times() {
        let mut s = q("service", Kind::Choice, true, &["Cut", "Colouring"]);
        s.lengths = vec![30, 90];
        assert_eq!(validate(std::slice::from_ref(&s), true, 0, None), Ok(()));
        assert_eq!(validate(std::slice::from_ref(&s), false, 0, None), Err("service"), "fixed slots have their own length");
        let mut two = s.clone();
        two.id = "other".into();
        assert_eq!(validate(&[s.clone(), two], true, 0, None), Err("service"));
        let mut short = s.clone();
        short.lengths = vec![30];
        assert_eq!(validate(&[short], true, 0, None), Err("service"));
        let mut tiny = s.clone();
        tiny.lengths = vec![30, 1];
        assert_eq!(validate(&[tiny], true, 0, None), Err("service"));
        let mut optional = s.clone();
        optional.required = false;
        assert_eq!(validate(&[optional], true, 0, None), Err("service"));
        assert_eq!(service_lengths(&Question { lengths: vec![90, 30, 30], ..s }), vec![30, 90]);
    }

    #[test]
    fn consent_needs_a_text_and_an_https_address() {
        assert_eq!(validate(&[], true, 0, Some(&consent("https://example.com/privacy"))), Ok(()));
        for bad in ["http://example.com/privacy", "https://", "https://user:pw@example.com/", "javascript:alert(1)", "https://example.com/a b"] {
            assert_eq!(validate(&[], true, 0, Some(&consent(bad))), Err("consent"), "{bad}");
        }
        assert_eq!(validate(&[], true, 0, Some(&Consent { text: " ".into(), url: "https://example.com".into() })), Err("consent"));
    }

    #[test]
    fn answers_are_checked_and_cleaned() {
        let mut s = q("service", Kind::Choice, true, &["Cut", "Colouring"]);
        s.lengths = vec![30, 90];
        let qs = [q("company", Kind::Short, true, &[]), s, q("more", Kind::Long, false, &[])];
        let given = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<HashMap<_, _>>();
        let (answers, length) = answers_of(&qs, &given(&[("company", " Example\r\nLtd "), ("service", "Colouring"), ("more", "a\r\n\r\n\r\n\r\nb\u{7}")])).unwrap();
        assert_eq!(length, Some(90));
        assert_eq!(answers[0].answer, "Example Ltd", "one line");
        assert!(answers[1].service);
        assert_eq!(answers[2].answer, "a\n\nb", "at most one blank line, no bells");
        assert_eq!(answers_of(&qs, &given(&[("service", "Cut")])), Err("answers"), "company is required");
        assert_eq!(answers_of(&qs, &given(&[("company", "x"), ("service", "Perm")])), Err("answers"), "not an option");
        assert_eq!(answers_of(&qs, &given(&[("company", "x"), ("service", "Cut"), ("other", "y")])), Err("answers"), "no such question");
        let (answers, length) = answers_of(&qs, &given(&[("company", "x"), ("service", "Cut")])).unwrap();
        assert_eq!((answers.len(), length), (2, Some(30)), "an empty optional answer is left out");
        let long = "y".repeat(500);
        assert_eq!(answers_of(&qs, &given(&[("company", long.as_str()), ("service", "Cut")])).unwrap().0[0].answer.len(), MAX_SHORT);
        assert_eq!(render(&answers), "Question company: x\nQuestion service: Cut");
        let lines = [Answer { question: "More".into(), answer: "a\nb".into(), service: false, choice: false }];
        assert_eq!(render(&lines), "More:\na\nb");
    }

    #[test]
    fn guests_are_plain_addresses_once_each_within_the_limit() {
        let org = ["alice@example.com".to_string()];
        let g = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(guests_of(&g(&["Bob@Example.org", "b.ob+x@example.org", "dana@example.org", ""]), 3, "dana@example.org", &org), Ok(vec!["bob@example.org".to_string()]));
        assert_eq!(guests_of(&g(&["alice@example.com"]), 3, "dana@example.org", &org), Ok(vec![]), "not the organizer");
        assert_eq!(guests_of(&g(&["a@example.org", "b@example.org"]), 1, "dana@example.org", &org), Err("guests"));
        assert_eq!(guests_of(&g(&["x@example.org"]), 0, "dana@example.org", &org), Err("guests"), "off");
        assert_eq!(guests_of(&g(&["bob@example.org\r\nBcc: eve@example.org"]), 3, "dana@example.org", &org), Err("guests"));
        assert_eq!(guests_of(&g(&["<bob@example.org>"]), 3, "dana@example.org", &org), Err("guests"));
    }
}

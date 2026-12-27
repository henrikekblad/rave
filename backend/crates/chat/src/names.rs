//! Names for people a network only knows by number. A bridge names its ghost
//! (and so a DM portal) after what the network gives: WhatsApp's push name,
//! else the phone number, until the person writes. The name the user saved in
//! their phone stays on the phone (the bridge could use it, but ghosts are
//! shared by every user of the server). So a name that is a phone number is
//! looked up in the user's own Rave contacts, which no one else sees.
//!
//! A person the user linked to a contact (`db::chat_links`, a chat's or a
//! sender's menu → Link to contact…) shows as that contact whatever the
//! network calls them: the user's own statement, so no display name can
//! fake it, and it works for people a network shows without a number
//! (WhatsApp's hidden numbers, Signal, Telegram, Slack, Matrix).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::Mutex;

use rave_db as db;

/// The contacts are read again after this long.
const REFRESH: Duration = Duration::from_secs(300);
/// Fewest digits for a number to be matched by its end alone (a national
/// number against an international one).
const MIN_SUFFIX: usize = 7;

/// A phone number as digits; `intl` when written with `+` or `00`.
#[derive(Debug, Clone, PartialEq)]
struct Number {
    digits: String,
    intl: bool,
}

/// The number a name or a contact's phone is, or `None` when it is not one
/// (anything but digits, `+`, spaces and `-./()`, or fewer than seven digits).
fn number(s: &str) -> Option<Number> {
    let s = s.trim();
    if !s.chars().all(|c| c.is_ascii_digit() || c.is_whitespace() || matches!(c, '+' | '-' | '.' | '/' | '(' | ')')) {
        return None;
    }
    let digits: String = s.chars().filter(char::is_ascii_digit).collect();
    let (digits, intl) = match digits.strip_prefix("00") {
        Some(rest) if !s.starts_with('+') => (rest.to_string(), true),
        _ => (digits, s.starts_with('+')),
    };
    (digits.len() >= MIN_SUFFIX).then_some(Number { digits, intl })
}

/// Whether two numbers are the same: equal when both are international,
/// else the national one (trunk `0` dropped) ends the other.
fn same(a: &Number, b: &Number) -> bool {
    if a.intl && b.intl {
        return a.digits == b.digits;
    }
    let (x, y) = (a.digits.trim_start_matches('0'), b.digits.trim_start_matches('0'));
    let (short, long) = if x.len() <= y.len() { (x, y) } else { (y, x) };
    short.len() >= MIN_SUFFIX && long.ends_with(short)
}

/// The phone number a bridge ghost is named after (`@whatsapp_46701234567:…`,
/// international without `+`), if its ID's local part is one.
fn ghost_number(id: &str) -> Option<Number> {
    let local = id.strip_prefix('@')?.split(':').next()?;
    let digits = local.rsplit('_').next()?;
    (digits.len() >= MIN_SUFFIX && digits.chars().all(|c| c.is_ascii_digit())).then(|| Number { digits: digits.to_string(), intl: true })
}

/// The contact name for `name` when it is a phone number one of `contacts`
/// has; the first such contact (they come sorted by name).
fn lookup(contacts: &[(Number, String)], name: &str) -> Option<String> {
    let n = number(name)?;
    contacts.iter().find(|(c, _)| same(c, &n)).map(|(_, name)| name.clone())
}

/// The user's contacts as names are looked up: numbers with the contact's
/// name, and the people linked to a contact (Matrix ID → name to show).
#[derive(Default)]
struct Book {
    numbers: Vec<(Number, String)>,
    links: HashMap<String, String>,
}

/// One user's contacts by number and their links, read lazily and kept for
/// [`REFRESH`] (or until [`ContactNames::forget`]).
pub struct ContactNames {
    user: String,
    db: Arc<db::pool::DbPoolManager>,
    /// Phone-number names are looked up (the main account, where the
    /// bridges are); links count for every account.
    numbers: bool,
    cache: Mutex<Option<(Instant, Arc<Book>)>>,
}

impl ContactNames {
    pub fn new(user: &str, db: Arc<db::pool::DbPoolManager>, numbers: bool) -> Self {
        Self { user: user.to_string(), db, numbers, cache: Mutex::new(None) }
    }

    /// Read the contacts again at the next name (a link was made or removed).
    pub async fn forget(&self) {
        *self.cache.lock().await = None;
    }

    async fn book(&self) -> Arc<Book> {
        let mut cache = self.cache.lock().await;
        if let Some((at, c)) = cache.as_ref()
            && at.elapsed() < REFRESH
        {
            return c.clone();
        }
        let numbers = if self.numbers {
            match db::pool::with_user_db(&self.db, &self.user, db::contacts::names_with_phones).await {
                Ok(rows) => rows
                    .into_iter()
                    .flat_map(|(name, phones)| phones.into_iter().filter_map(|p| number(&p)).map(move |n| (n, name.clone())))
                    .collect(),
                Err(e) => {
                    tracing::debug!(error = %e, "Matrix: contacts for names");
                    Vec::new()
                }
            }
        } else {
            Vec::new()
        };
        let links = match db::pool::with_user_db(&self.db, &self.user, db::chat_links::list).await {
            Ok(rows) => rows.into_iter().map(|l| (l.user_id, l.name)).collect(),
            Err(e) => {
                tracing::debug!(error = %e, "Matrix: contact links for names");
                HashMap::new()
            }
        };
        let book = Arc::new(Book { numbers, links });
        *cache = Some((Instant::now(), book.clone()));
        book
    }

    /// The name of the contact `who` is linked to, if any.
    pub async fn linked(&self, who: &str) -> Option<String> {
        self.book().await.links.get(who).cloned()
    }

    /// Everyone linked to a contact: (Matrix ID, the contact's name).
    pub async fn links(&self) -> Vec<(String, String)> {
        self.book().await.links.iter().map(|(id, name)| (id.clone(), name.clone())).collect()
    }

    /// `name`, or the user's contact name for it when it is a phone number.
    /// `who` is the Matrix ID the name belongs to. Only a bridge ghost named
    /// after that same number (`@whatsapp_46701234567:…` called
    /// "+46 70 123 45 67") gets a contact name: a display name is the
    /// sender's own choice, so a stranger (or a WhatsApp LID, Signal UUID,
    /// Telegram or Slack ghost) naming themselves after a contact's number
    /// must not show as that contact. Without `who` the name is kept. A
    /// person linked to a contact gets that contact's name, always.
    pub async fn resolve(&self, name: String, who: Option<&str>) -> String {
        pick(&*self.book().await, self.numbers, name, who)
    }
}

/// [`ContactNames::resolve`] over a read [`Book`].
fn pick(book: &Book, numbers: bool, name: String, who: Option<&str>) -> String {
    if let Some(linked) = who.and_then(|w| book.links.get(w)) {
        return linked.clone();
    }
    if !numbers {
        return name;
    }
    let Some(n) = number(&name) else { return name };
    if !carries(who, &n) {
        return name;
    }
    lookup(&book.numbers, &name).unwrap_or(name)
}

/// Whether `who` is a ghost whose ID carries the number `n`.
fn carries(who: Option<&str>, n: &Number) -> bool {
    who.and_then(ghost_number).is_some_and(|id| same(&id, n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_counts_as_a_number() {
        assert_eq!(number("+46 70 000 00 01"), Some(Number { digits: "46700000001".into(), intl: true }));
        assert_eq!(number("0046-70-000 00 01"), Some(Number { digits: "46700000001".into(), intl: true }));
        assert_eq!(number("070-000 00 01"), Some(Number { digits: "0700000001".into(), intl: false }));
        assert_eq!(number("Anna"), None);
        assert_eq!(number("+46 70∙∙∙∙∙01"), None, "a redacted number");
        assert_eq!(number("112"), None);
        assert_eq!(number("Anna 0700000001"), None);
    }

    #[test]
    fn numbers_match_however_written() {
        let contacts = vec![
            (number("070-000 00 01").unwrap(), "Anna".to_string()),
            (number("+1 555 010 0002").unwrap(), "Bob".to_string()),
        ];
        assert_eq!(lookup(&contacts, "+46 70 000 00 01").as_deref(), Some("Anna"));
        assert_eq!(lookup(&contacts, "+46700000001").as_deref(), Some("Anna"));
        assert_eq!(lookup(&contacts, "+15550100002").as_deref(), Some("Bob"));
        // Another country's number with the same ending is not Bob when both are international.
        assert_eq!(lookup(&contacts, "+44 555 010 0002"), None);
        assert_eq!(lookup(&contacts, "+46 70 000 00 09"), None);
        assert_eq!(lookup(&contacts, "Anna"), None);
    }

    #[test]
    fn a_ghost_named_after_a_number_must_carry_that_number() {
        let id = ghost_number("@whatsapp_46700000001:chat.example.com").unwrap();
        assert!(same(&id, &number("+46 70 000 00 01").unwrap()));
        // A stranger whose own name is someone else's number.
        assert!(!same(&ghost_number("@whatsapp_46700000009:chat.example.com").unwrap(), &number("+46 70 000 00 01").unwrap()));
        // Not named after a number: no check possible.
        assert!(ghost_number("@whatsapp_lid-123456789012:chat.example.com").is_none());
        assert!(ghost_number("@signal_0f0e7a3c-1b2d-4e5f-8a9b-0c1d2e3f4a5b:chat.example.com").is_none());
        assert!(ghost_number("@anna:example.com").is_none());
    }

    #[test]
    fn only_a_ghost_carrying_the_number_gets_a_contact_name() {
        let n = number("+46 70 000 00 01").unwrap();
        assert!(carries(Some("@whatsapp_46700000001:chat.example.com"), &n));
        assert!(!carries(Some("@whatsapp_46700000009:chat.example.com"), &n));
        // Not named after a number: a self-chosen name, never resolved.
        assert!(!carries(Some("@whatsapp_lid-123456789012:chat.example.com"), &n));
        assert!(!carries(Some("@signal_0f0e7a3c-1b2d-4e5f-8a9b-0c1d2e3f4a5b:chat.example.com"), &n));
        assert!(!carries(Some("@slack_t0000-u0000:chat.example.com"), &n));
        // Unknown owner (a room name): never resolved.
        assert!(!carries(None, &n));
    }

    #[test]
    fn a_link_wins_over_the_network_name() {
        let anna = Number { digits: "46700000001".into(), intl: true };
        let book = Book {
            numbers: vec![(anna, "Anna".to_string())],
            links: HashMap::from([("@whatsapp_lid-77:chat.example.com".to_string(), "Anna Lind".to_string())]),
        };
        let lid = Some("@whatsapp_lid-77:chat.example.com");
        // A hidden-number ghost: the user's link names them, whatever they call themselves.
        assert_eq!(pick(&book, true, "+46 70 000 00 01".into(), lid), "Anna Lind");
        assert_eq!(pick(&book, true, "Someone".into(), lid), "Anna Lind");
        // Also where numbers are not looked up (an external account).
        assert_eq!(pick(&book, false, "Someone".into(), lid), "Anna Lind");
        // Not linked: a number names only the ghost that carries it.
        assert_eq!(pick(&book, true, "+46 70 000 00 01".into(), Some("@whatsapp_lid-78:chat.example.com")), "+46 70 000 00 01");
        assert_eq!(pick(&book, true, "+46 70 000 00 01".into(), Some("@whatsapp_46700000001:chat.example.com")), "Anna");
        assert_eq!(pick(&book, false, "+46 70 000 00 01".into(), Some("@whatsapp_46700000001:chat.example.com")), "+46 70 000 00 01");
        // Without who: kept.
        assert_eq!(pick(&book, true, "+46 70 000 00 01".into(), None), "+46 70 000 00 01");
    }
}

//! CardDAV, the protocol side (RFC 6352, 6578, 6764): finding a CalDAV
//! account's address books, reading and writing their vCards. Storage and
//! the contacts made from them are in [`super::address_books`].
//!
//! - **Discovery** with the account's credentials and origins: the
//!   provider's contacts server (iCloud, Fastmail), the URL the account was
//!   added with, `/.well-known/carddav` on its host; `current-user-principal`
//!   → `addressbook-home-set` → the home's address books (`PROPFIND Depth: 1`)
//!   with name, ctag, sync token and privileges. Another host may join the
//!   account's origins only as in CalDAV discovery (https, the same
//!   registrable domain: `contacts.icloud.com` for `caldav.icloud.com`).
//! - **Changes, bodies and writes** as every WebDAV collection's
//!   ([`crate::dav::collection`]), bodies by `addressbook-multiget`, writes
//!   with `text/vcard`.

use std::collections::HashSet;

use crate::dav::collection::{self as caldav, Fetched, Member, Precondition, Written};
use crate::dav::{self, bodies, DavSession, Item, Req, NS_CARDDAV, NS_CS, NS_DAV};
use crate::calendar::http::{codes, status_fail_of, FetchFail};

/// Address books kept per account.
pub const MAX_BOOKS: usize = 50;
const MAX_NAME_CHARS: usize = 200;

/// An address book on the server.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteBook {
    pub url: url::Url,
    pub name: String,
    pub ctag: Option<String>,
    pub sync_supported: bool,
    pub can_write: bool,
}

fn first_207(answer: &crate::calendar::http::Answer) -> Result<dav::Multistatus, FetchFail> {
    if answer.status != 207 {
        return Err(status_fail_of(answer.status, &answer.headers));
    }
    dav::parse_multistatus(&answer.body)
}

/// Where the address books of an account may be found: the provider's
/// contacts server, then the account's URL, then `/.well-known/carddav`.
pub fn candidates(account_url: &url::Url, preset: Option<&str>) -> Vec<url::Url> {
    let host = account_url.host_str().unwrap_or_default().to_ascii_lowercase();
    let mut out = Vec::new();
    let provider = if preset == Some("icloud") || host == "icloud.com" || host.ends_with(".icloud.com") {
        Some("https://contacts.icloud.com/")
    } else if preset == Some("fastmail") || host.ends_with(".fastmail.com") {
        Some("https://carddav.fastmail.com/dav/")
    } else {
        None
    };
    if let Some(p) = provider.and_then(|p| url::Url::parse(p).ok()) {
        out.push(p);
    }
    out.push(account_url.clone());
    if let Ok(w) = account_url.join("/.well-known/carddav") {
        out.push(w);
    }
    let mut seen = HashSet::new();
    out.retain(|u| seen.insert(u.to_string()));
    out
}

/// The address-book home of an account, found from `candidates` with the
/// account's session (which may gain an origin of the same provider).
pub async fn discover_home(session: &DavSession<'_>, candidates: &[url::Url]) -> Result<url::Url, FetchFail> {
    let mut last_fail = FetchFail::new(codes::NO_CARDDAV);
    for candidate in candidates {
        if session.admit(candidate).is_err() {
            continue;
        }
        let req = Req { method: "PROPFIND", url: candidate.clone(), depth: Some("0"), body: Some(bodies::CARD_PRINCIPAL), max: dav::MAX_DISCOVERY_BYTES };
        let (answer, at) = match session.send_following(req).await {
            Ok(r) => r,
            Err(f) if f.code == codes::AUTH => return Err(f),
            Err(f) => {
                if f.code != codes::CROSS_ORIGIN && f.code != codes::NOT_FOUND {
                    last_fail = f;
                }
                continue;
            }
        };
        let Ok(ms) = first_207(&answer) else { continue };
        let Some(item) = ms.items.first() else { continue };
        // An address book URL given directly: that book alone.
        if item.prop(NS_DAV, "resourcetype").is_some_and(|r| r.has(NS_CARDDAV, "addressbook")) {
            return Ok(at);
        }
        if let Some(h) = item.prop(NS_CARDDAV, "addressbook-home-set").and_then(|p| p.hrefs.first()).and_then(|h| dav::resolve(&at, h)) {
            session.admit(&h)?;
            return Ok(h);
        }
        let Some(principal) = item.prop(NS_DAV, "current-user-principal").and_then(|p| p.hrefs.first()).and_then(|h| dav::resolve(&at, h)) else {
            continue;
        };
        if session.admit(&principal).is_err() {
            continue;
        }
        let req = Req { method: "PROPFIND", url: principal, depth: Some("0"), body: Some(bodies::CARD_HOME_SET), max: dav::MAX_DISCOVERY_BYTES };
        let Ok((answer, at)) = session.send_following(req).await else { continue };
        let Ok(ms) = first_207(&answer) else { continue };
        if let Some(h) = ms
            .items
            .first()
            .and_then(|i| i.prop(NS_CARDDAV, "addressbook-home-set"))
            .and_then(|p| p.hrefs.first())
            .and_then(|h| dav::resolve(&at, h))
        {
            session.admit(&h)?;
            return Ok(h);
        }
    }
    Err(last_fail)
}

/// The address books under a home set (or the book itself, when the home is one).
pub async fn list_books(session: &DavSession<'_>, home: &url::Url) -> Result<Vec<RemoteBook>, FetchFail> {
    let req = Req { method: "PROPFIND", url: home.clone(), depth: Some("1"), body: Some(bodies::BOOKS), max: dav::MAX_LISTING_BYTES };
    let ms = first_207(&session.send(&req).await?)?;
    let origin = dav::origin_of(home);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in &ms.items {
        let Some(url) = dav::resolve(home, &item.href) else { continue };
        if dav::origin_of(&url) != origin || !seen.insert(dav::path_key(url.path())) {
            continue;
        }
        if let Some(book) = book_of(item, url) {
            out.push(book);
        }
        if out.len() >= MAX_BOOKS {
            break;
        }
    }
    Ok(out)
}

fn book_of(item: &Item, url: url::Url) -> Option<RemoteBook> {
    if !item.prop(NS_DAV, "resourcetype")?.has(NS_CARDDAV, "addressbook") {
        return None;
    }
    let fallback = url.path_segments().and_then(|mut s| s.rfind(|p| !p.is_empty()).map(|p| p.to_string())).unwrap_or_default();
    let name = item.text(NS_DAV, "displayname").map(str::to_string).unwrap_or_else(|| dav::path_key(&fallback));
    let name = crate::calendar::ics::clip_chars(name.trim(), MAX_NAME_CHARS);
    let can_write = item
        .prop(NS_DAV, "current-user-privilege-set")
        .is_some_and(|p| p.has(NS_DAV, "write") || p.has(NS_DAV, "write-content") || p.has(NS_DAV, "all"));
    Some(RemoteBook {
        url,
        name: if name.is_empty() { "Contacts".into() } else { name },
        ctag: item.text(NS_CS, "getctag").map(str::to_string),
        sync_supported: item.text(NS_DAV, "sync-token").is_some(),
        can_write,
    })
}

/// The vCards of `wanted` members (`addressbook-multiget`), keyed like them,
/// at most `budget` bytes of them.
pub async fn multiget(session: &DavSession<'_>, book: &url::Url, wanted: &[Member], budget: usize) -> Result<Vec<(String, Fetched)>, FetchFail> {
    caldav::multiget_data(session, book, wanted, bodies::card_multiget, (NS_CARDDAV, "address-data"), budget).await
}

/// `PUT` a vCard.
pub async fn put(session: &DavSession<'_>, url: &url::Url, body: &str, pre: Precondition<'_>) -> Result<Written, FetchFail> {
    caldav::put_as(session, url, body, pre, "text/vcard; charset=utf-8").await
}

/// `GET` one vCard as the server has it now.
pub async fn get(session: &DavSession<'_>, url: &url::Url) -> Result<Fetched, FetchFail> {
    caldav::get_as(session, url, "text/vcard", super::vcard::looks_like_vcard).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_books_and_their_rights() {
        let base = url::Url::parse("https://dav.example.com/card/alex/").unwrap();
        let ms = dav::parse_multistatus(
            br#"<d:multistatus xmlns:d="DAV:" xmlns:r="urn:ietf:params:xml:ns:carddav" xmlns:cs="http://calendarserver.org/ns/">
<d:response><d:href>/card/alex/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop></d:propstat></d:response>
<d:response><d:href>/card/alex/contacts/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><r:addressbook/></d:resourcetype>
  <d:displayname>Contacts</d:displayname><cs:getctag>c1</cs:getctag><d:sync-token>s1</d:sync-token>
  <d:current-user-privilege-set><d:privilege><d:read/></d:privilege><d:privilege><d:write-content/></d:privilege></d:current-user-privilege-set>
</d:prop></d:propstat></d:response>
<d:response><d:href>/card/alex/shared/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><r:addressbook/></d:resourcetype></d:prop></d:propstat></d:response>
</d:multistatus>"#,
        )
        .unwrap();
        let books: Vec<RemoteBook> = ms.items.iter().filter_map(|i| book_of(i, dav::resolve(&base, &i.href).unwrap())).collect();
        assert_eq!(books.len(), 2);
        assert_eq!((books[0].name.as_str(), books[0].ctag.as_deref(), books[0].sync_supported, books[0].can_write), ("Contacts", Some("c1"), true, true));
        assert_eq!((books[1].name.as_str(), books[1].can_write), ("shared", false));
    }

    #[test]
    fn providers_have_their_contacts_servers_first() {
        let icloud = url::Url::parse("https://caldav.icloud.com/").unwrap();
        let c = candidates(&icloud, Some("icloud"));
        assert_eq!(c[0].as_str(), "https://contacts.icloud.com/");
        assert_eq!(c[1].as_str(), "https://caldav.icloud.com/");
        assert_eq!(c[2].as_str(), "https://caldav.icloud.com/.well-known/carddav");
        let nc = url::Url::parse("https://cloud.example.org/remote.php/dav").unwrap();
        let c = candidates(&nc, Some("nextcloud"));
        assert_eq!(c.iter().map(|u| u.as_str()).collect::<Vec<_>>(), ["https://cloud.example.org/remote.php/dav", "https://cloud.example.org/.well-known/carddav"]);
    }
}

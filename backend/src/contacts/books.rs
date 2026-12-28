//! Writes to the address book a contact is kept in (`rave-contacts`), with
//! the server's clients: Google's People API ([`GoogleContacts`]) behind
//! `rave_contacts::books::GoogleBooks`, and CardDAV (`CalDavAccounts`,
//! rave-sync, which implements `DavBooks` there).

use serde_json::{Map, Value};

use super::google::GoogleContacts;
use super::vcard::Fields;
use crate::db::contacts::Contact;
use crate::db::pool::DbPoolManager;

pub use rave_contacts::books::*;

/// With the server's services (those that are set up).
pub fn global(pool: &DbPoolManager) -> Books<'_> {
    let google = crate::calendar::google::global().map(|g| Box::new(GoogleContacts::new(g)) as Box<dyn GoogleBooks>);
    let dav = crate::calendar::caldav_accounts::global().map(|s| &**s as &dyn DavBooks);
    Books::new(pool, google, dav)
}

impl GoogleBooks for GoogleContacts<'_> {
    fn create_contact<'a>(&'a self, pool: &'a DbPoolManager, user: &'a str, book: i64, fields: &'a Fields) -> Write<'a, Contact> {
        Box::pin(GoogleContacts::create_contact(self, pool, user, book, fields))
    }
    fn update_contact<'a>(&'a self, pool: &'a DbPoolManager, user: &'a str, contact: &'a str, fields: &'a Fields) -> Write<'a, Contact> {
        Box::pin(GoogleContacts::update_contact(self, pool, user, contact, fields))
    }
    fn delete_contact<'a>(&'a self, pool: &'a DbPoolManager, user: &'a str, contact: &'a str) -> Write<'a, ()> {
        Box::pin(GoogleContacts::delete_contact(self, pool, user, contact))
    }
    fn delete_contact_exact<'a>(&'a self, pool: &'a DbPoolManager, user: &'a str, contact: &'a str, etag: &'a str) -> Write<'a, ()> {
        Box::pin(GoogleContacts::delete_contact_exact(self, pool, user, contact, etag))
    }
    fn reread_contact<'a>(&'a self, pool: &'a DbPoolManager, user: &'a str, contact: &'a str) -> Write<'a, bool> {
        Box::pin(GoogleContacts::reread_contact(self, pool, user, contact))
    }
    fn make_again<'a>(&'a self, pool: &'a DbPoolManager, user: &'a str, book: i64, fields: &'a Fields, kept: (Option<&'a Value>, &'a str), any_address: bool) -> Write<'a, String> {
        Box::pin(GoogleContacts::make_again(self, pool, user, book, fields, kept, any_address))
    }
    fn find_made<'a>(&'a self, pool: &'a DbPoolManager, user: &'a str, book: i64, marker: &'a str) -> Write<'a, Option<String>> {
        Box::pin(GoogleContacts::find_made(self, pool, user, book, marker))
    }
    fn plan_extras<'a>(&'a self, pool: &'a DbPoolManager, user: &'a str, from: &'a str, into: Option<&'a str>) -> Write<'a, (Value, Map<String, Value>, Vec<String>)> {
        Box::pin(GoogleContacts::plan_extras(self, pool, user, from, into))
    }
    fn apply_extras<'a>(&'a self, pool: &'a DbPoolManager, user: &'a str, into: &'a str, fields: &'a Map<String, Value>, labels: &'a [String]) -> Write<'a, ()> {
        Box::pin(GoogleContacts::apply_extras(self, pool, user, into, fields, labels))
    }
    fn drop_extras<'a>(&'a self, pool: &'a DbPoolManager, user: &'a str, into: &'a str, fields: &'a Map<String, Value>, labels: &'a [String]) -> Write<'a, ()> {
        Box::pin(GoogleContacts::drop_extras(self, pool, user, into, fields, labels))
    }
    fn set_starred<'a>(&'a self, pool: &'a DbPoolManager, user: &'a str, contact: &'a str, on: bool) -> Write<'a, ()> {
        Box::pin(GoogleContacts::set_starred(self, pool, user, contact, on))
    }
}

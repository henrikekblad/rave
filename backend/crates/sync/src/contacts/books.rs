//! CardDAV behind `rave_contacts::books::DavBooks`: the writes to a
//! contact's book when it is a CalDAV account's address book (the server's
//! `contacts::books::global` hands it in).

use rave_contacts::books::{DavBooks, Write};

use crate::calendar::caldav_accounts::CalDavAccounts;
use crate::contacts::vcard::Fields;
use crate::db::contacts::Contact;

impl DavBooks for CalDavAccounts {
    fn create_contact<'a>(&'a self, user: &'a str, book: i64, fields: &'a Fields) -> Write<'a, Contact> {
        Box::pin(CalDavAccounts::create_contact(self, user, book, fields))
    }
    fn update_contact<'a>(&'a self, user: &'a str, contact: &'a str, fields: &'a Fields) -> Write<'a, Contact> {
        Box::pin(CalDavAccounts::update_contact(self, user, contact, fields))
    }
    fn delete_contact<'a>(&'a self, user: &'a str, contact: &'a str) -> Write<'a, ()> {
        Box::pin(CalDavAccounts::delete_contact(self, user, contact))
    }
    fn delete_contact_exact<'a>(&'a self, user: &'a str, contact: &'a str, etag: Option<&'a str>, raw: &'a str) -> Write<'a, ()> {
        Box::pin(CalDavAccounts::delete_contact_exact(self, user, contact, etag, raw))
    }
    fn reread_contact<'a>(&'a self, user: &'a str, contact: &'a str) -> Write<'a, bool> {
        Box::pin(CalDavAccounts::reread_contact(self, user, contact))
    }
    fn restore_card<'a>(&'a self, user: &'a str, book: i64, path: &'a str, raw: &'a str) -> Write<'a, String> {
        Box::pin(CalDavAccounts::restore_card(self, user, book, path, raw))
    }
    fn plan_lines<'a>(&'a self, user: &'a str, from: &'a str, into: &'a str) -> Write<'a, Vec<Vec<String>>> {
        Box::pin(CalDavAccounts::plan_lines(self, user, from, into))
    }
    fn add_lines<'a>(&'a self, user: &'a str, into: &'a str, items: &'a [Vec<String>]) -> Write<'a, ()> {
        Box::pin(CalDavAccounts::add_lines(self, user, into, items))
    }
    fn drop_lines<'a>(&'a self, user: &'a str, into: &'a str, items: &'a [Vec<String>]) -> Write<'a, ()> {
        Box::pin(CalDavAccounts::drop_lines(self, user, into, items))
    }
}

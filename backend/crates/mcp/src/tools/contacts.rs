//! Contact tools (`contacts.read`, `contacts.write`): they save through
//! rave-sync's `contacts::write`, as the web's contact form does, so a contact of an address book (CardDAV, Google) is written to
//! its server first and a clash with a change made there is a conflict, as
//! in the web's contact form. Contact details come from other people's
//! cards and address books: results are wrapped as untrusted data.

use serde::Deserialize;
use serde_json::{Value, json};

use super::{ToolCtx, ToolDef, ToolError, ToolOutput, cut, outcome, untrusted, user_db, MAX_CONTACTS};
use crate::auth::app_tokens::{SCOPE_CONTACTS_READ, SCOPE_CONTACTS_WRITE};
use crate::contacts::address_books::ContactBook;
use crate::contacts::write::{self, ContactInput, Replacing};
use crate::contacts::vcard::Fields;
use crate::db;
use crate::db::contacts::{Contact, Entry, PostalAddress};

pub(super) const SEARCH_CONTACTS: ToolDef = ToolDef {
    name: "search_contacts",
    title: "Search contacts",
    scope: SCOPE_CONTACTS_READ,
    needs_login: false,
    read_only: true,
    description: "Search the user's contacts (Rave's own and those of connected address books) by name, email \
address, company, postal address or phone number. A phone number matches by its digits, however it is written \
(\"070-483\" finds \"+46 70 483 12 34\"). Contacts with only a phone number are included. Returns compact rows (id, \
name, emails, phones, company); get_contact gives the rest.",
    schema: || {
        json!({ "type": "object", "properties": {
            "query": { "type": "string" },
            "limit": { "type": "integer", "minimum": 1, "maximum": MAX_CONTACTS, "default": 20 }
        }, "required": ["query"] })
    },
    run: run!(search_contacts),
};

pub(super) const GET_CONTACT: ToolDef = ToolDef {
    name: "get_contact",
    title: "Read a contact",
    scope: SCOPE_CONTACTS_READ,
    needs_login: false,
    read_only: true,
    description: "One contact's full details, by contact_id (from search_contacts) or by email (any of its \
addresses): name, email addresses and phone numbers with their kinds (home, work, cell, ...), company, notes, \
birthday, postal addresses, groups, the address book it is in (read_only when it cannot be changed) and whether it is \
a favourite.",
    schema: || {
        json!({ "type": "object", "properties": {
            "contact_id": { "type": "string" },
            "email": { "type": "string" }
        } })
    },
    run: run!(get_contact),
};

pub(super) const CREATE_CONTACT: ToolDef = ToolDef {
    name: "create_contact",
    title: "Create a contact",
    scope: SCOPE_CONTACTS_WRITE,
    needs_login: false,
    read_only: false,
    description: "Add a contact, in Rave or in one of the user's address books (address_book_id; the writable ones \
are listed in the error when the id is wrong), where it is synced to the server. It needs a name, an email address, a \
phone number or a company. emails and phones are lists of { value, types, label } (types from home, work, cell, main, \
fax, pager), or plain strings; the first email is the main address. birthday: YYYY-MM-DD or --MM-DD.",
    schema: || {
        json!({ "type": "object", "properties": contact_props(true) })
    },
    run: run!(create_contact),
};

pub(super) const UPDATE_CONTACT: ToolDef = ToolDef {
    name: "update_contact",
    title: "Change a contact",
    scope: SCOPE_CONTACTS_WRITE,
    needs_login: false,
    read_only: false,
    description: "Change the fields given of a contact (contact_id from search_contacts or get_contact); the others \
stay as they are. A list given (emails, phones, addresses) replaces the whole list: read the contact with get_contact \
first and send the list with your change. An empty string clears a text field. Contacts of address books are changed \
on their server too; a contact in a read-only address book is refused, and a clash with a change made elsewhere is \
refused as a conflict.",
    schema: || {
        let mut p = contact_props(false);
        p["contact_id"] = json!({ "type": "string" });
        json!({ "type": "object", "properties": p, "required": ["contact_id"] })
    },
    run: run!(update_contact),
};

pub(super) const DELETE_CONTACT: ToolDef = ToolDef {
    name: "delete_contact",
    title: "Delete a contact",
    scope: SCOPE_CONTACTS_WRITE,
    needs_login: false,
    read_only: false,
    description: "Delete a contact, also from its address book's server. A contact in a read-only address book is \
refused. Only when the user has asked for it.",
    schema: || json!({ "type": "object", "properties": { "contact_id": { "type": "string" } }, "required": ["contact_id"] }),
    run: run!(delete_contact),
};

/// The address book a contact is in, as agents see it.
fn book_view(book: Option<i64>, books: &[ContactBook]) -> Value {
    let Some(id) = book else { return Value::Null };
    match books.iter().find(|b| b.id == id) {
        Some(b) => json!({ "id": b.id, "name": b.name, "account": b.account, "kind": b.kind, "read_only": !b.can_write }),
        // A book whose account has contacts off (or is gone): not written to.
        None => json!({ "id": id, "read_only": true }),
    }
}

fn entries(list: &[Entry]) -> Vec<Value> {
    list.iter().map(|e| json!({ "value": e.value, "types": e.kind.types, "label": e.kind.label })).collect()
}

/// All of a contact's addresses, the main one first.
fn all_emails(c: &Contact) -> Vec<Entry> {
    let main = (!c.email.is_empty()).then(|| Entry { value: c.email.clone(), kind: c.email_kind.clone() });
    main.into_iter().chain(c.emails.iter().cloned()).collect()
}

fn contact_view(c: &Contact, groups: Vec<String>, books: &[ContactBook]) -> Value {
    json!({
        "id": c.id,
        "name": c.name,
        "emails": entries(&all_emails(c)),
        "phones": entries(&c.phones),
        "company": c.company,
        "notes": cut(&c.notes, 5000).0,
        "birthday": c.birthday,
        "addresses": c.addresses,
        "groups": groups,
        "address_book": book_view(c.book_id, books),
        "favorite": c.is_favorite,
    })
}

#[derive(Deserialize)]
pub(super) struct SearchArgs {
    query: String,
    limit: Option<u32>,
}

pub(super) async fn search_contacts(ctx: &ToolCtx, a: SearchArgs) -> Result<ToolOutput, ToolError> {
    if a.query.trim().is_empty() {
        return Err("Give a name, address, company or phone number".into());
    }
    let limit = a.limit.unwrap_or(20).clamp(1, MAX_CONTACTS as u32);
    let found = user_db(ctx, move |c| db::contacts::find_contacts(c, &a.query, limit).map_err(String::from)).await?;
    let rows: Vec<Value> = found
        .iter()
        .map(|c| {
            json!({
                "id": c.id,
                "name": c.name,
                "emails": all_emails(c).into_iter().map(|e| e.value).collect::<Vec<_>>(),
                "phones": c.phones.iter().map(|p| p.value.as_str()).collect::<Vec<_>>(),
                "company": c.company,
            })
        })
        .collect();
    let count = rows.len();
    Ok(ToolOutput { text: untrusted(&format!("{count} contacts."), &json!({ "contacts": rows })), count: Some(count as i64), detail: None })
}

#[derive(Deserialize)]
pub(super) struct GetArgs {
    contact_id: Option<String>,
    email: Option<String>,
}

/// A contact by id, or by any of its addresses (any case).
async fn find(ctx: &ToolCtx, id: Option<String>, email: Option<String>) -> Result<Contact, ToolError> {
    let id = id.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let email = email.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let asked = id.clone();
    let found = match (id, email) {
        (Some(id), None) => user_db(ctx, move |c| db::contacts::get_contact(c, &id).map_err(String::from)).await?,
        (None, Some(email)) => user_db(ctx, move |c| {
            let hits = db::contacts::find_contacts(c, &email, 200)?;
            Ok(hits.into_iter().find(|h| all_emails(h).iter().any(|e| e.value.trim().eq_ignore_ascii_case(&email))))
        })
        .await?,
        _ => return Err("Give either contact_id or email".into()),
    };
    if found.is_none()
        && let Some(id) = asked
        && let Some(into) = user_db(ctx, move |c| crate::contacts::merge::merged_into(c, &id).map_err(String::from)).await?
    {
        // Merged into another contact (Contacts → Duplicates): that one has it all now.
        return Err(ToolError::from(format!("No such contact: it was merged into contact_id {into}")));
    }
    found.ok_or_else(|| ToolError::from("No such contact (search_contacts finds contacts)"))
}

async fn books(ctx: &ToolCtx) -> Result<Vec<ContactBook>, ToolError> {
    user_db(ctx, |c| crate::contacts::address_books::contact_books(c).map_err(String::from)).await
}

pub(super) async fn get_contact(ctx: &ToolCtx, a: GetArgs) -> Result<ToolOutput, ToolError> {
    let contact = find(ctx, a.contact_id, a.email).await?;
    let id = contact.id.clone();
    let (groups, books) = user_db(ctx, move |c| {
        let groups = db::contact_groups::list_contact_groups(c, &id)?.into_iter().map(|g| g.name).collect::<Vec<_>>();
        Ok((groups, crate::contacts::address_books::contact_books(c)?))
    })
    .await?;
    Ok(ToolOutput { text: untrusted("The contact:", &contact_view(&contact, groups, &books)), count: Some(1), detail: None })
}

/// Refuse a change to a contact of an address book the user cannot write
/// to (a read-only book, or one whose account has contacts off).
fn writable(contact: &Contact, books: &[ContactBook]) -> Result<(), ToolError> {
    let Some(id) = contact.book_id else { return Ok(()) };
    match books.iter().find(|b| b.id == id) {
        Some(b) if b.can_write => Ok(()),
        _ => Err("This contact is in a read-only address book: it cannot be changed or deleted from Rave.".into()),
    }
}

#[derive(Deserialize, Default)]
pub(super) struct ContactArgs {
    contact_id: Option<String>,
    name: Option<String>,
    emails: Option<Vec<Entry>>,
    phones: Option<Vec<Entry>>,
    company: Option<String>,
    notes: Option<String>,
    birthday: Option<String>,
    addresses: Option<Vec<PostalAddress>>,
    favorite: Option<bool>,
    address_book_id: Option<i64>,
}

/// Longest text field an agent may write.
const MAX_FIELD: usize = 10_000;
/// Most entries of one list (emails, phones, addresses).
const MAX_ENTRIES: usize = 20;
/// Longest label (and type) of an entry: as Rave keeps labels.
const MAX_LABEL: usize = 60;
/// Most types of an entry.
const MAX_TYPES: usize = 10;

fn check(a: &ContactArgs) -> Result<(), ToolError> {
    for text in [&a.name, &a.company, &a.notes, &a.birthday].into_iter().flatten() {
        if text.chars().count() > MAX_FIELD {
            return Err(format!("Text fields may be at most {MAX_FIELD} characters").into());
        }
    }
    let lens = [a.emails.as_ref().map(Vec::len), a.phones.as_ref().map(Vec::len), a.addresses.as_ref().map(Vec::len)];
    if lens.into_iter().flatten().any(|n| n > MAX_ENTRIES) {
        return Err(format!("At most {MAX_ENTRIES} emails, phones or addresses").into());
    }
    use crate::contacts::vcard::{MAX_ADDRESS_PART_CHARS, MAX_EMAIL_CHARS, MAX_PHONE_CHARS};
    let long = |v: &str, max: usize| v.chars().count() > max;
    let kind_ok = |k: &db::contacts::Kind| k.types.len() <= MAX_TYPES && !k.types.iter().any(|t| long(t, MAX_LABEL)) && !long(&k.label, MAX_LABEL);
    for e in a.emails.iter().flatten() {
        if long(&e.value, MAX_EMAIL_CHARS) || !kind_ok(&e.kind) {
            return Err(format!("An email address may be at most {MAX_EMAIL_CHARS} characters, its label at most {MAX_LABEL} and its types at most {MAX_TYPES}").into());
        }
        if !db::contacts::is_plausible_address(e.value.trim()) {
            return Err(ToolError::quoting("Not an email address:", json!({ "email": e.value })));
        }
    }
    for p in a.phones.iter().flatten() {
        if long(&p.value, MAX_PHONE_CHARS) || !kind_ok(&p.kind) {
            return Err(format!("A phone number may be at most {MAX_PHONE_CHARS} characters, its label at most {MAX_LABEL} and its types at most {MAX_TYPES}").into());
        }
    }
    for p in a.addresses.iter().flatten() {
        let parts = [&p.street, &p.city, &p.region, &p.postal_code, &p.country];
        if parts.iter().any(|v| long(v, MAX_ADDRESS_PART_CHARS)) || !kind_ok(&p.kind) {
            return Err(format!(
                "Each part of a postal address may be at most {MAX_ADDRESS_PART_CHARS} characters, its label at most {MAX_LABEL} and its types at most {MAX_TYPES}"
            )
            .into());
        }
    }
    Ok(())
}

/// Save as the contact form does (`POST /api/contacts`): the whole contact.
async fn save(ctx: &ToolCtx, input: ContactInput) -> Result<Contact, ToolError> {
    // Never removes another contact that has the address: refused instead.
    outcome(write::save_contact(&ctx.session.user_hash, &ctx.services.db_pool_manager, input, Replacing::Never).await).await
}

/// The whole contact to save: the main address apart from the others.
fn input_of(c: &Contact, emails: Vec<Entry>) -> ContactInput {
    let mut emails = emails.into_iter();
    let main = emails.next().unwrap_or_default();
    ContactInput {
        id: Some(c.id.clone()),
        email: main.value.trim().to_string(),
        email_kind: main.kind,
        emails: emails.collect(),
        name: c.name.clone(),
        company: c.company.clone(),
        notes: c.notes.clone(),
        birthday: c.birthday.clone(),
        addresses: c.addresses.clone(),
        phones: c.phones.clone(),
        is_favorite: Some(c.is_favorite),
        last_contacted: c.last_contacted.clone(),
        contact_count: c.contact_count,
        source: c.source.clone(),
        created_at: c.created_at.clone(),
        updated_at: String::new(),
        book_id: None,
    }
}

fn saved_output(what: &str, c: &Contact) -> ToolOutput {
    let data = json!({ "id": c.id, "name": c.name, "email": c.email, "address_book_id": c.book_id });
    ToolOutput { text: untrusted(what, &data), count: Some(1), detail: Some(json!({ "contact_id": c.id })) }
}

pub(super) async fn create_contact(ctx: &ToolCtx, a: ContactArgs) -> Result<ToolOutput, ToolError> {
    if a.contact_id.is_some() {
        return Err("create_contact makes a new contact; use update_contact to change one".into());
    }
    check(&a)?;
    if let Some(book) = a.address_book_id {
        let books = books(ctx).await?;
        if !books.iter().any(|b| b.id == book && b.can_write) {
            let writable: Vec<Value> = books.iter().filter(|b| b.can_write).map(|b| json!({ "id": b.id, "name": b.name, "account": b.account })).collect();
            return Err(ToolError::quoting("No address book with that id takes new contacts. The ones that do:", json!({ "address_books": writable })));
        }
    }
    let contact = Contact {
        name: a.name.unwrap_or_default(),
        company: a.company.unwrap_or_default(),
        notes: a.notes.unwrap_or_default(),
        birthday: a.birthday.unwrap_or_default(),
        addresses: a.addresses.unwrap_or_default(),
        phones: a.phones.unwrap_or_default(),
        is_favorite: a.favorite.unwrap_or(false),
        source: "manual".into(),
        ..Default::default()
    };
    let input = ContactInput { id: None, book_id: a.address_book_id, ..input_of(&contact, a.emails.unwrap_or_default()) };
    let c = save(ctx, input).await?;
    Ok(saved_output("Contact created.", &c))
}

pub(super) async fn update_contact(ctx: &ToolCtx, a: ContactArgs) -> Result<ToolOutput, ToolError> {
    if a.address_book_id.is_some() {
        return Err("A contact cannot be moved to another address book; leave address_book_id out".into());
    }
    check(&a)?;
    let mut c = find(ctx, a.contact_id.clone(), None).await?;
    writable(&c, &books(ctx).await?)?;
    // The route replaces the whole contact: start from it as it is, then
    // apply only what was given.
    let emails = a.emails.unwrap_or_else(|| all_emails(&c));
    if let Some(v) = a.name {
        c.name = v;
    }
    if let Some(v) = a.company {
        c.company = v;
    }
    if let Some(v) = a.notes {
        c.notes = v;
    }
    if let Some(v) = a.birthday {
        c.birthday = v;
    }
    if let Some(v) = a.phones {
        c.phones = v;
    }
    if let Some(v) = a.addresses {
        c.addresses = v;
    }
    if let Some(v) = a.favorite {
        c.is_favorite = v;
    }
    let c = save(ctx, input_of(&c, emails)).await?;
    Ok(saved_output("Contact changed.", &c))
}

#[derive(Deserialize)]
pub(super) struct DeleteArgs {
    contact_id: String,
}

pub(super) async fn delete_contact(ctx: &ToolCtx, a: DeleteArgs) -> Result<ToolOutput, ToolError> {
    let c = find(ctx, Some(a.contact_id.clone()), None).await?;
    writable(&c, &books(ctx).await?)?;
    outcome(write::delete_contact(&ctx.services.db_pool_manager, &ctx.session.user_hash, &c.id).await).await?;
    // The audit log names who was deleted (shortened), besides the id.
    let name = Fields { name: c.name.clone(), emails: all_emails(&c), phones: c.phones.clone(), company: c.company.clone(), ..Fields::default() }.shown_name();
    let detail = json!({ "contact_id": c.id, "name": cut(&name, super::AUDIT_NAME_CHARS).0 });
    Ok(ToolOutput { text: json!({ "status": "deleted", "contact_id": c.id }).to_string(), count: Some(1), detail: Some(detail) })
}

/// The fields of a contact an agent may give (create_contact, update_contact).
fn contact_props(create: bool) -> Value {
    let entry = json!({
        "anyOf": [
            { "type": "string" },
            { "type": "object", "properties": {
                "value": { "type": "string" },
                "types": { "type": "array", "items": { "type": "string", "enum": crate::db::contacts::KINDS } },
                "label": { "type": "string", "description": "A label of the user's own, shown instead of the types" }
            }, "required": ["value"] }
        ]
    });
    let mut p = json!({
        "name": { "type": "string" },
        "emails": { "type": "array", "items": entry.clone(), "description": "The first is the main address" },
        "phones": { "type": "array", "items": entry },
        "company": { "type": "string" },
        "notes": { "type": "string" },
        "birthday": { "type": "string", "description": "YYYY-MM-DD, or --MM-DD without the year; empty for none" },
        "addresses": { "type": "array", "items": { "type": "object", "properties": {
            "street": { "type": "string" },
            "city": { "type": "string" },
            "region": { "type": "string" },
            "postal_code": { "type": "string" },
            "country": { "type": "string" },
            "types": { "type": "array", "items": { "type": "string" } },
            "label": { "type": "string" }
        } } },
        "favorite": { "type": "boolean" }
    });
    if create {
        p["address_book_id"] = json!({ "type": "integer", "description": "Create it in this address book (get_contact shows a contact's); default: Rave only" });
    }
    p
}

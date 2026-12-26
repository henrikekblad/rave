//! Writing payment details to a file's document fields.
//!
//! - **The fields** are ordinary custom fields, made the first time they
//!   are needed with a name in the user's language (`vocab::Role::name`),
//!   or an existing field of that name and kind taken over. Their ids are
//!   kept (`user_meta` [`FIELDS_KEY`]), so a field the user renames goes on
//!   being used. One the user deletes stays deleted for the automatic
//!   reading; *Save to fields* in the file's *Payment* section and the rule
//!   action make it again (`recreate`).
//! - **Never over the user's values**: what was written is remembered per
//!   file (`user_meta` [`AUTO_PREFIX`]`<file id>`: field id → value). A field
//!   is written when it is empty or still holds what Rave wrote there;
//!   anything else is the user's (or a rule's) and stays.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};

use super::Details;
use super::vocab::Role;
use crate::docs::store::{self, DocChange, DocError, DocFieldChange, DocFieldValue, R};

/// `user_meta` key of the fields' ids (JSON: role → field id).
pub const FIELDS_KEY: &str = "files.payment_fields";
/// `user_meta` key prefix of what was written to a file (JSON: field id → value).
pub const AUTO_PREFIX: &str = "files.payment_auto.";

fn meta(conn: &Connection, key: &str) -> R<Option<String>> {
    Ok(conn.query_row("SELECT value FROM user_meta WHERE key = ?1", [key], |r| r.get(0)).optional()?)
}

fn set_meta(conn: &Connection, key: &str, value: &str) -> R<()> {
    conn.execute("INSERT OR REPLACE INTO user_meta (key, value) VALUES (?1, ?2)", params![key, value])?;
    Ok(())
}

fn field_ids(conn: &Connection) -> R<HashMap<String, i64>> {
    Ok(meta(conn, FIELDS_KEY)?.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default())
}

fn auto_values(conn: &Connection, file_id: i64) -> R<HashMap<String, String>> {
    Ok(meta(conn, &format!("{AUTO_PREFIX}{file_id}"))?.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default())
}

/// The field `role` is written to: the one made or taken over before (if
/// it still exists and is of its kind), else (the first time, or with
/// `recreate`) one made now. `None`: none (deleted by the user and not
/// `recreate`, or no room for another field).
fn field_for(conn: &Connection, role: Role, lang: &str, recreate: bool, ids: &mut HashMap<String, i64>, now: i64) -> R<Option<i64>> {
    let defs = store::field_defs(conn)?;
    if let Some(id) = ids.get(role.key()) {
        if defs.iter().any(|d| d.id == *id && d.kind == role.kind()) {
            return Ok(Some(*id));
        }
        if !recreate {
            return Ok(None);
        }
    }
    let claimed: Vec<i64> = ids.iter().filter(|(k, _)| *k != role.key()).map(|(_, v)| *v).collect();
    let base = role.name(lang);
    for n in 1..=5 {
        let name = if n == 1 { base.to_string() } else { format!("{base} ({n})") };
        match defs.iter().find(|d| d.name.to_lowercase() == name.to_lowercase()) {
            // The user's field of that name and kind (one made before, or
            // brought from Paperless): taken over.
            Some(d) if d.kind == role.kind() && !claimed.contains(&d.id) => {
                ids.insert(role.key().into(), d.id);
                return Ok(Some(d.id));
            }
            Some(_) => continue,
            None => {
                return match store::add_field(conn, &name, role.kind(), &[], "", now) {
                    Ok(id) => {
                        ids.insert(role.key().into(), id);
                        Ok(Some(id))
                    }
                    // At the most fields: nothing written to this one.
                    Err(DocError::Invalid(_)) => Ok(None),
                    Err(e) => Err(e),
                };
            }
        }
    }
    Ok(None)
}

/// Each found value as written: (role, text, currency).
fn values_of(d: &Details) -> Vec<(Role, String, Option<String>)> {
    let mut out = Vec::new();
    if let Some(date) = d.due_date {
        out.push((Role::Due, date.format("%Y-%m-%d").to_string(), None));
    }
    if let Some(a) = &d.amount {
        out.push((Role::Amount, format!("{:.2}", a.value), Some(a.currency.clone()).filter(|c| !c.is_empty())));
    }
    if let Some(a) = &d.account {
        out.push((Role::Account, a.display(), None));
    }
    if let Some(r) = &d.reference {
        out.push((Role::Reference, r.display(), None));
    }
    if let Some(p) = &d.payee {
        out.push((Role::Payee, p.chars().take(store::MAX_TEXT).collect(), None));
    }
    out
}

/// Write `d` to file `file_id`'s payment fields (made in `lang` when new):
/// each field that is empty or holds what was read before. The fields set.
pub fn apply(conn: &Connection, file_id: i64, d: &Details, lang: &str, recreate: bool, now: i64) -> R<usize> {
    let found = values_of(d);
    if found.is_empty() {
        return Ok(0);
    }
    let mut ids = field_ids(conn)?;
    let before = ids.clone();
    let mut auto = auto_values(conn, file_id)?;
    let current = store::values(conn, file_id)?;
    let mut set = 0;
    for (role, text, currency) in found {
        let Some(fid) = field_for(conn, role, lang, recreate, &mut ids, now)? else { continue };
        let def = store::field_def(conn, fid)?;
        // A value that does not fit (an over-long text) is left out.
        let Ok((value, _, cur)) = store::clean_value(&def, &text, currency.as_deref()) else { continue };
        let key = fid.to_string();
        let ours = match current.iter().find(|v| v.field_id == fid) {
            None => true,
            Some(v) if v.value == value && v.currency == cur => {
                // Already so; it stays Rave's when Rave wrote it.
                continue;
            }
            Some(v) => auto.get(&key) == Some(&v.value),
        };
        if !ours {
            continue;
        }
        store::apply(conn, file_id, &DocChange { fields: Some(vec![DocFieldChange { field_id: fid, value: Some(value.clone()), currency: Some(cur) }]), ..Default::default() }, now)?;
        auto.insert(key, value);
        set += 1;
    }
    if ids != before {
        set_meta(conn, FIELDS_KEY, &serde_json::to_string(&ids).unwrap_or_default())?;
    }
    if set > 0 {
        set_meta(conn, &format!("{AUTO_PREFIX}{file_id}"), &serde_json::to_string(&auto).unwrap_or_default())?;
        forget_gone(conn)?;
    }
    Ok(set)
}

/// Take back what Rave wrote to file `file_id`'s payment fields that a
/// document of `kind` does not report (a receipt: all of it; paid by
/// direct debit: the account, the reference and the payee): each field
/// that still holds what was written is emptied. A value the user set
/// stays. The fields emptied.
pub fn clear_unreported(conn: &Connection, file_id: i64, kind: super::Kind, now: i64) -> R<usize> {
    let roles: &[Role] = match kind {
        super::Kind::Invoice => return Ok(0),
        super::Kind::Receipt => &[Role::Due, Role::Amount, Role::Account, Role::Reference, Role::Payee],
        super::Kind::DirectDebit => &[Role::Account, Role::Reference, Role::Payee],
    };
    let mut auto = auto_values(conn, file_id)?;
    if auto.is_empty() {
        return Ok(0);
    }
    let ids = field_ids(conn)?;
    let current = store::values(conn, file_id)?;
    let before = auto.len();
    let mut cleared = 0;
    for role in roles {
        let Some(fid) = ids.get(role.key()) else { continue };
        let key = fid.to_string();
        let Some(wrote) = auto.get(&key) else { continue };
        match current.iter().find(|v| v.field_id == *fid) {
            Some(v) if v.value == *wrote => {
                store::apply(conn, file_id, &DocChange { fields: Some(vec![DocFieldChange { field_id: *fid, value: None, currency: None }]), ..Default::default() }, now)?;
                cleared += 1;
            }
            // The user's value now: theirs, and stays.
            Some(_) => continue,
            None => {}
        }
        auto.remove(&key);
    }
    if auto.len() != before {
        let key = format!("{AUTO_PREFIX}{file_id}");
        if auto.is_empty() {
            conn.execute("DELETE FROM user_meta WHERE key = ?1", [key])?;
        } else {
            set_meta(conn, &key, &serde_json::to_string(&auto).unwrap_or_default())?;
        }
    }
    Ok(cleared)
}

/// The fields of `values` (a file's) that hold what was read from it.
pub fn auto_fields(conn: &Connection, file_id: i64, values: &[DocFieldValue]) -> Vec<i64> {
    let Ok(auto) = auto_values(conn, file_id) else { return Vec::new() };
    values.iter().filter(|v| auto.get(&v.field_id.to_string()) == Some(&v.value)).map(|v| v.field_id).collect()
}

/// How a found value stands to its field on the file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Held {
    /// The field holds it.
    pub saved: bool,
    /// The field holds another value that is the user's (or a rule's):
    /// saving leaves it.
    pub other: Option<String>,
}

/// Per role of `items` (found in file `file_id`), how it stands to its field.
pub fn held(conn: &Connection, file_id: i64, items: &[super::found::PaymentItem]) -> R<HashMap<String, Held>> {
    let ids = field_ids(conn)?;
    let defs = store::field_defs(conn)?;
    let auto = auto_values(conn, file_id)?;
    let current = store::values(conn, file_id)?;
    let mut out = HashMap::new();
    for it in items {
        let Some(fid) = ids.get(&it.role) else { continue };
        let Some(def) = defs.iter().find(|d| d.id == *fid) else { continue };
        let Ok((value, _, cur)) = store::clean_value(def, &it.value, it.currency.as_deref()) else { continue };
        let Some(v) = current.iter().find(|v| v.field_id == *fid) else { continue };
        let h = if v.value == value && v.currency == cur {
            Held { saved: true, other: None }
        } else if auto.get(&fid.to_string()) == Some(&v.value) {
            Held::default()
        } else {
            Held { saved: false, other: Some(if v.currency.is_empty() { v.value.clone() } else { format!("{} {}", v.value, v.currency) }) }
        };
        out.insert(it.role.clone(), h);
    }
    Ok(out)
}

/// Forget what was written to and found in files that are gone (deleted
/// for good).
pub fn forget_gone(conn: &Connection) -> R<usize> {
    let mut n = 0;
    for prefix in [AUTO_PREFIX, super::found::FOUND_PREFIX] {
        let like = format!("{}%", prefix.replace('_', "\\_"));
        n += conn.execute(
            "DELETE FROM user_meta WHERE key LIKE ?1 ESCAPE '\\'
             AND CAST(substr(key, length(?2) + 1) AS INTEGER) NOT IN (SELECT id FROM files)",
            params![like, prefix],
        )?;
    }
    Ok(n)
}

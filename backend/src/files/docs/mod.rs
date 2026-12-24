//! Document fields (design "documents", part 5): what Paperless-ngx keeps
//! per document, on Files' files. The routes are `crate::routes::files_docs`,
//! the agents' tools `crate::mcp::tools::files_docs`.
//!
//! - [`store`]: the rows (migration V158): the user's document types,
//!   correspondents and custom field definitions; each file's document
//!   date, correspondent, type, ASN, custom field values and notes.
//! - [`date`]: the document date read from a file's text.
//! - [`payment`]: the payment details read from invoices (QR codes, the
//!   payment slip's line, the text) into fields of their own.
//! - [`rules`]: rules that set fields, tag or move a file when it is added.
//! - [`auto`]: the date and the rules, once per new file, after its text is read.
//! - [`Doc`]: what the Files search (`crate::files::query`) matches.

pub mod auto;
// The readers of dates and payment details are in the rave-doc-fields crate
// (crates/doc-fields); `payment` adds the server's side to them.
pub use rave_doc_fields::date;
pub mod payment;
pub mod rules;
pub mod store;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use rusqlite::Connection;

pub use store::{DocError, DocSummary};

/// A file's document fields as the search matches them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Doc {
    /// The document date, 00:00 UTC.
    pub date: Option<i64>,
    /// Lower case.
    pub correspondent: Option<String>,
    pub doc_type: Option<String>,
    pub asn: Option<i64>,
    /// (field name lower case, kind, value lower case, number).
    pub fields: Vec<(String, String, String, Option<f64>)>,
}

/// Every file's [`Doc`] (those with any field).
pub fn all_docs(conn: &Connection) -> store::R<HashMap<i64, Doc>> {
    Ok(docs_from(store::all_summaries(conn)?, store::all_values(conn)?))
}

/// The [`Doc`] of each of `ids` that has any field (a share's search: not
/// every file of the owner's).
pub fn docs_of(conn: &Connection, ids: &[i64]) -> store::R<HashMap<i64, Doc>> {
    Ok(docs_from(store::summaries_in(conn, ids)?, store::values_in(conn, ids)?))
}

fn docs_from(summaries: HashMap<i64, DocSummary>, values: HashMap<i64, Vec<store::DocFieldValue>>) -> HashMap<i64, Doc> {
    let mut out: HashMap<i64, Doc> = summaries
        .into_iter()
        .map(|(id, s)| {
            let d = Doc {
                date: s.date.as_deref().and_then(store::date_epoch),
                correspondent: s.correspondent.map(|c| c.to_lowercase()),
                doc_type: s.doc_type.map(|t| t.to_lowercase()),
                asn: s.asn,
                fields: Vec::new(),
            };
            (id, d)
        })
        .collect();
    for (id, values) in values {
        let d = out.entry(id).or_default();
        for v in values {
            let num = match v.kind.as_str() {
                "number" | "monetary" => v.value.parse::<f64>().ok(),
                _ => None,
            };
            d.fields.push((v.name.to_lowercase(), v.kind, v.value.to_lowercase(), num));
        }
    }
    out
}

/// The document fields part of a user export (`crate::files::export_manifest`):
/// the lists (with the ids the rules use), the rules, and each file's
/// fields and notes by file id. `None` without
/// the tables (an older database) or without anything set.
pub fn export(conn: &Connection) -> Option<serde_json::Value> {
    let lists = store::lists(conn).ok()?;
    let rules = rules::list(conn).ok()?;
    let summaries = store::all_summaries(conn).ok()?;
    let values = store::all_values(conn).ok()?;
    let mut st = conn.prepare("SELECT DISTINCT file_id FROM file_notes").ok()?;
    let noted: Vec<i64> = st.query_map([], |r| r.get(0)).ok()?.filter_map(Result::ok).collect();
    let mut ids: Vec<i64> = summaries.keys().chain(values.keys()).copied().chain(noted).collect();
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() && lists.types.is_empty() && lists.correspondents.is_empty() && lists.fields.is_empty() && rules.is_empty() {
        return None;
    }
    let files: serde_json::Map<String, serde_json::Value> = ids
        .iter()
        .map(|id| {
            let s = summaries.get(id).cloned().unwrap_or_default();
            let notes = store::notes(conn, *id).unwrap_or_default();
            let v = serde_json::json!({
                "date": s.date, "dateAuto": s.date_auto, "correspondent": s.correspondent, "documentType": s.doc_type, "asn": s.asn,
                "fields": values.get(id).map(|vs| vs.iter().map(|v| serde_json::json!({ "name": v.name, "kind": v.kind, "value": v.value, "currency": v.currency })).collect::<Vec<_>>()).unwrap_or_default(),
                "notes": notes.iter().map(|n| serde_json::json!({ "body": n.body, "author": n.author, "createdAt": n.created_at })).collect::<Vec<_>>(),
            });
            (id.to_string(), v)
        })
        .collect();
    Some(serde_json::json!({
        // With their ids: the rules name types, correspondents and fields by id.
        "types": lists.types.iter().map(|t| serde_json::json!({ "id": t.id, "name": t.name })).collect::<Vec<_>>(),
        "correspondents": lists.correspondents.iter().map(|c| serde_json::json!({ "id": c.id, "name": c.name })).collect::<Vec<_>>(),
        "fields": lists.fields.iter().map(|f| serde_json::json!({ "id": f.id, "name": f.name, "kind": f.kind, "options": f.options, "currency": f.currency })).collect::<Vec<_>>(),
        "rules": rules,
        "files": files,
    }))
}

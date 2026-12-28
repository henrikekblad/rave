//! Document fields tools (`crate::files::docs`): agents read a file's
//! document date, correspondent, document type, ASN, custom fields and notes
//! and the user's lists (`files.read`), and set them (`files.write`: also
//! adds a note; nothing is deleted but the values it is asked to clear).
//! Correspondents are free names (a new one is added to the list); document
//! types and custom fields must exist, as tags must. Agents never rename or
//! delete list items, and never make types, fields or rules.

use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{ToolCtx, ToolDef, ToolError, ToolOutput, outcome, untrusted};
use crate::auth::app_tokens::{SCOPE_FILES_READ, SCOPE_FILES_WRITE};
use crate::files::docs::store::{self as ds, DocChange, DocFieldChange, FileDocument, List};
use crate::routes::files_docs::drun;

pub(super) const GET: ToolDef = ToolDef {
    name: "get_document_fields",
    title: "Read document fields",
    scope: SCOPE_FILES_READ,
    needs_login: false,
    read_only: true,
    description: "Document fields of the user's Files (as Paperless keeps them). With file_id: that file's document \
date (YYYY-MM-DD; date_auto when Rave read it from the text), correspondent, document type, ASN (archive serial number), \
custom fields (name, kind, value, currency) and notes. Without: the user's document types, correspondents and custom \
field definitions (name, kind: string, number, monetary, date, boolean, url, select with its options), each with how many \
files use it. search_files finds files by them: correspondent:, type:, asn:, field:<name>:<value>, amount>100, date:.",
    schema: || json!({ "type": "object", "properties": { "file_id": { "type": "integer", "minimum": 1 } } }),
    run: run!(get_fields),
};

pub(super) const SET: ToolDef = ToolDef {
    name: "set_document_fields",
    title: "Set document fields",
    scope: SCOPE_FILES_WRITE,
    needs_login: false,
    read_only: false,
    description: "Set a file's document fields: date (YYYY-MM-DD), correspondent (a name; a new one is added to the \
user's list), document_type (an existing type's name), asn (a number no other file has), fields (an object of custom \
field name to value: numbers as 1250.50, amounts as 1250.50 or SEK 1250.50, dates YYYY-MM-DD, booleans true/false, a \
select's option; the fields must exist), note (a note added to the file). null clears date, correspondent, \
document_type, asn or a field. Leave out what should stay. Types and fields are the user's to make: an unknown one is \
refused. Only when the user has asked for it.",
    schema: || {
        json!({ "type": "object", "properties": {
            "file_id": { "type": "integer", "minimum": 1 },
            "date": { "type": ["string", "null"], "description": "YYYY-MM-DD" },
            "correspondent": { "type": ["string", "null"], "maxLength": 128 },
            "document_type": { "type": ["string", "null"], "maxLength": 128 },
            "asn": { "type": ["integer", "null"], "minimum": 1 },
            "fields": { "type": "object", "additionalProperties": { "type": ["string", "number", "boolean", "null"] } },
            "note": { "type": "string", "maxLength": 10000 }
        }, "required": ["file_id"] })
    },
    run: run!(set_fields),
};

fn document_view(d: &FileDocument) -> Value {
    json!({
        "file_id": d.file_id,
        "date": d.summary.date,
        "date_auto": d.summary.date_auto,
        "correspondent": d.summary.correspondent,
        "document_type": d.summary.doc_type,
        "asn": d.summary.asn,
        "fields": d.fields.iter().map(|f| json!({ "name": f.name, "kind": f.kind, "value": f.value, "currency": f.currency })).collect::<Vec<_>>(),
        "notes": d.notes.iter().map(|n| json!({ "body": n.body, "by": if n.author.starts_with("mcp:") { "agent" } else { "user" }, "created": n.created_at })).collect::<Vec<_>>(),
    })
}

#[derive(Deserialize)]
pub(super) struct GetArgs {
    file_id: Option<i64>,
}

pub(super) async fn get_fields(ctx: &ToolCtx, a: GetArgs) -> Result<ToolOutput, ToolError> {
    match a.file_id {
        Some(id) => {
            let d = outcome(drun(&ctx.services.base(), &ctx.session, move |c| ds::document(c, id)).await).await?;
            Ok(ToolOutput { text: untrusted("The file's document fields:", &document_view(&d)), count: Some(1), detail: Some(json!({ "file_id": id })) })
        }
        None => {
            let l = outcome(drun(&ctx.services.base(), &ctx.session, ds::lists).await).await?;
            // With how many files (not in the trash) use each.
            let data = json!({
                "document_types": l.types.iter().map(|t| json!({ "name": t.name, "files": t.count })).collect::<Vec<_>>(),
                "correspondents": l.correspondents.iter().map(|c| json!({ "name": c.name, "files": c.count })).collect::<Vec<_>>(),
                "fields": l.fields.iter().map(|f| json!({ "name": f.name, "kind": f.kind, "options": f.options, "currency": f.currency, "files": f.count })).collect::<Vec<_>>(),
            });
            let n = (l.types.len() + l.correspondents.len() + l.fields.len()) as i64;
            Ok(ToolOutput { text: untrusted("The user's document types, correspondents and custom fields:", &data), count: Some(n), detail: None })
        }
    }
}

/// A JSON field that may be absent (`None`), null (`Some(None)`) or set.
fn some<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

#[derive(Deserialize)]
pub(super) struct SetArgs {
    file_id: i64,
    #[serde(default, deserialize_with = "some")]
    date: Option<Option<String>>,
    #[serde(default, deserialize_with = "some")]
    correspondent: Option<Option<String>>,
    #[serde(default, deserialize_with = "some")]
    document_type: Option<Option<String>>,
    #[serde(default, deserialize_with = "some")]
    asn: Option<Option<i64>>,
    #[serde(default)]
    fields: Option<Map<String, Value>>,
    note: Option<String>,
}

fn value_text(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

pub(super) async fn set_fields(ctx: &ToolCtx, a: SetArgs) -> Result<ToolOutput, ToolError> {
    let nothing = a.date.is_none() && a.correspondent.is_none() && a.document_type.is_none() && a.asn.is_none() && a.fields.is_none() && a.note.is_none();
    if nothing {
        return Err("Give at least one of date, correspondent, document_type, asn, fields or note".into());
    }
    let id = a.file_id;
    let by = format!("mcp:{}", ctx.token.id);
    let now = crate::files::now();
    let done = drun(&ctx.services.base(), &ctx.session, move |c| {
        let type_id = match a.document_type {
            None => None,
            Some(None) => Some(None),
            Some(Some(name)) => match ds::find_named(c, List::Types, &name)? {
                Some(t) => Some(Some(t)),
                None => {
                    let names: Vec<String> = ds::types(c)?.into_iter().map(|t| t.name).collect();
                    return Ok(Err(ToolError::quoting(
                        "No document type of that name; agents use the user's existing types (listed below). The user adds new ones in Rave.",
                        json!({ "unknown": name, "document_types": names }),
                    )));
                }
            },
        };
        let fields = match a.fields {
            None => None,
            Some(map) => {
                let mut out = Vec::new();
                for (name, v) in map {
                    let Some(def) = ds::field_by_name(c, &name)? else {
                        let names: Vec<String> = ds::field_defs(c)?.into_iter().map(|f| f.name).collect();
                        return Ok(Err(ToolError::quoting("No custom field of that name (the user's fields are listed below)", json!({ "unknown": name, "fields": names }))));
                    };
                    out.push(DocFieldChange { field_id: def.id, value: value_text(&v), currency: None });
                }
                Some(out)
            }
        };
        let change = DocChange { date: a.date, correspondent: a.correspondent, type_id, asn: a.asn, fields, ..Default::default() };
        ds::apply(c, id, &change, now)?;
        if let Some(note) = a.note.as_deref().filter(|n| !n.trim().is_empty()) {
            ds::add_note(c, id, note, &by, now)?;
        }
        Ok(Ok(ds::document(c, id)?))
    })
    .await;
    let doc = match done {
        Ok(Ok(d)) => d,
        Ok(Err(e)) => return Err(e),
        Err(e) => return Err(outcome::<FileDocument>(Err(e)).await.err().unwrap_or_else(|| ToolError::from("Rave could not do this"))),
    };
    let parent = crate::files::ops::run(&ctx.services.base(), &ctx.session, move |c| crate::files::db::get(c, id).map(|f| f.parent_id.unwrap_or(0))).await.unwrap_or(0);
    crate::files::ops::publish(&ctx.services.base(), &ctx.session, vec![parent], vec![id]).await;
    Ok(ToolOutput { text: untrusted("Document fields set:", &document_view(&doc)), count: Some(1), detail: Some(json!({ "file_id": id })) })
}

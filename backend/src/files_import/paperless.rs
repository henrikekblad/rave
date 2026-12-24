//! A Paperless-ngx server's documents into Files, through its REST API
//! ([`super::paperless_api`]), for users moving off Paperless.
//!
//! - **What comes**: each document's original as the file's first version
//!   and, when Paperless has an archive (searchable PDF) copy and the user
//!   keeps the default, that copy as the current version (the original
//!   pinned before it; a picture's name ends in `.pdf` then), the same model
//!   as *Make scans searchable* (`crate::files::searchable`). The title
//!   becomes the name (with the original's extension; a taken name gets the
//!   document date, then a number; or as [`NameScheme`] chooses), `created`
//!   the document date (as set by hand, so date reading
//!   does not change it), and the correspondent, document type, tags, ASN,
//!   custom fields and notes their Files counterparts (`crate::files::docs`).
//!   Paperless' text is recorded as the file's text, so search works at once
//!   and nothing is read with OCR again. Imported files count as processed:
//!   Rave's document rules do not run on them (Paperless did that).
//! - **Lists**: tags (made when missing, matched whatever the case, with
//!   their colour), correspondents, document types and custom fields (by
//!   Paperless' type: integer and float are numbers, monetary keeps its
//!   currency, select its options; document links and unknown types are
//!   left out and listed).
//! - **Matching rules** of tags, correspondents and types become document
//!   rules, turned **off** for the user to review: *Any* (any word),
//!   *All* (every word), *Literal* and *Regular expression*. *Fuzzy* and
//!   *Auto* (Paperless' learning) have no counterpart and are listed.
//! - **Saved views** whose filters Files' search can say (title, text,
//!   tags, correspondent, type, ASN, created before/after) become Files
//!   saved views; the others are listed. Storage paths are ignored (listed).
//! - **Folders**: everything into the folder the user chose; with *a folder
//!   per document type*, into a folder of the type's name in it (documents
//!   without a type stay at the top). Files' own rules hold: the quota, the
//!   upload limit, a retention lock on the folder.
//! - **Once**: the ledger (`files_import_items`, `doc:<id>`) remembers each
//!   document brought from this server; running the import again brings
//!   only the others, and names the files it brought again by the chosen
//!   [`NameScheme`] unless the user renamed them. A document whose original
//!   is already a live file in the target folder (any of its versions) is
//!   skipped as a duplicate, what that file lacks filled in; one whose
//!   original is a file only elsewhere comes as a file of its own on the
//!   same stored bytes (Files' blobs are per content, so no more space), the
//!   file elsewhere left be. Stop and Resume as every Files import.
//! - **Dry run**: reads everything and reports what would come (documents,
//!   bytes, what would be made, conflicts, what is left out), writing
//!   nothing into Files.
//! - **Reported**: ASNs another file has (the first keeps it), values that
//!   do not fit their field, rules and views not made, storage paths, lists
//!   the token may not read.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::AtomicBool;

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::db::{self, Listed, Settle, item, phase};
use super::drive::{still_running, stopped};
use super::paperless_api::{self as api, ApiError, Conn, codes as pcodes};
use super::{Env, Fail, Outcome, RunState, Sink, Wrote, codes, dbq};
use crate::files::db::{self as fdb, FilesError, OnExisting};
use crate::files::docs::rules::{self, DocRuleAction, DocRuleBody, DocRuleCondition};
use crate::files::docs::store::{self as ds, DocChange, DocError, DocFieldChange, List};

/// Documents brought per database round of the ledger.
const BATCH: u32 = 50;
/// A document tried this many times (at the next runs) is recorded as failed.
const MAX_TRIES: i64 = 5;
/// Entries of each list in the report at most.
const REPORT_MAX: usize = 200;
/// Texts recorded together (one reconcile of the user's index).
const TEXT_BATCH: usize = 20;
/// The ledger's mark of a document whose original is in, its archive copy not yet.
const ORIGINAL_ONLY: &str = "original";

// ---------------------------------------------------------------------------
// Choices and report
// ---------------------------------------------------------------------------

/// What the user chose for a Paperless import.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct PaperlessOptions {
    /// Paperless' archive (searchable PDF) copy as the current version, the
    /// original before it; off: the originals only.
    #[serde(default = "yes")]
    pub archive_current: bool,
    /// A folder per document type in the target folder.
    #[serde(default)]
    pub per_type: bool,
    /// How the files are named.
    #[serde(default)]
    pub names: NameScheme,
}

fn yes() -> bool {
    true
}

impl Default for PaperlessOptions {
    fn default() -> Self {
        PaperlessOptions { archive_current: true, per_type: false, names: NameScheme::Title }
    }
}

/// Names of one list: how many Paperless has and those made here (a dry
/// run: those that would be).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export, rename = "PaperlessNamed"))]
pub struct Named {
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub total: u64,
    pub new: Vec<String>,
}

/// Something left out, and why (a code the browser translates).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export, rename = "PaperlessLeftOut"))]
pub struct LeftOut {
    pub name: String,
    /// documentlink | unsupported_type | kind_conflict | no_options | fuzzy | auto |
    /// too_many_words | regex_unsupported | limit | unsupported_filter | exists | invalid |
    /// deleted (made by an earlier run, deleted here since)
    pub reason: String,
    /// More about it (Paperless' type, the filter, the value).
    #[serde(default)]
    pub detail: String,
}

/// An ASN another file has here: the first keeps it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct PaperlessAsnConflict {
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub asn: i64,
    /// The Paperless document's title.
    pub title: String,
    /// The file that has the ASN here.
    pub other: String,
}

/// A value of a document not set here.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct PaperlessSkippedValue {
    pub title: String,
    pub field: String,
    pub why: String,
}

/// A matching rule of Paperless as a document rule here (`created`: made,
/// turned off) or left out (`reason`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct PaperlessRule {
    pub name: String,
    pub created: bool,
    #[serde(default)]
    pub reason: Option<String>,
}

/// A saved view as a Files saved view (`query`) or left out (`reason`:
/// unsupported_filter | same_search | search_exists, `detail` the saved
/// view here | name_exists | deleted | limit).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct PaperlessView {
    pub name: String,
    pub created: bool,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub detail: String,
}

/// What a dry run found, or what an import made and left out.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct PaperlessReport {
    /// The documents the token sees.
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub documents: u64,
    /// Dry run: documents looked at so far.
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub listed: u64,
    /// Dry run: those already brought by an import of this server.
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub already_imported: u64,
    /// Dry run: those with an archive copy.
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub with_archive: u64,
    /// Dry run: bytes that would come (originals, and archive copies when chosen).
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub bytes: u64,
    /// Notes (dry run: on the documents to bring; import: brought).
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub notes: u64,
    #[serde(default)]
    pub tags: Named,
    #[serde(default)]
    pub correspondents: Named,
    #[serde(default)]
    pub types: Named,
    #[serde(default)]
    pub fields: Named,
    /// Custom fields left out (unsupported types, a field of the name but another kind).
    #[serde(default)]
    pub fields_left_out: Vec<LeftOut>,
    #[serde(default)]
    pub asn_conflicts: Vec<PaperlessAsnConflict>,
    #[serde(default)]
    pub values_skipped: Vec<PaperlessSkippedValue>,
    /// Documents whose archive copy did not come (too large): titles.
    #[serde(default)]
    pub archive_skipped: Vec<String>,
    #[serde(default)]
    pub rules: Vec<PaperlessRule>,
    #[serde(default)]
    pub saved_views: Vec<PaperlessView>,
    /// Storage paths (ignored).
    #[serde(default)]
    pub storage_paths: Vec<String>,
    /// Lists the token may not read (`tags`, `saved_views`, ...).
    #[serde(default)]
    pub not_readable: Vec<String>,
    /// Tags whose name has a `/`: nested tags here (`A/B` below `A`).
    #[serde(default)]
    pub nested_tags: Vec<String>,
    /// Import: documents whose original was a file in the target folder
    /// already; what that file had no value for was filled in from Paperless.
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub matched_existing: u64,
    /// Import: documents whose original was a file elsewhere in Files (not
    /// in the target folder): made in the target too, sharing the stored
    /// bytes (no more space used); the files elsewhere are left as they are.
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub also_elsewhere: u64,
    /// Those documents and where their content was already.
    #[serde(default)]
    pub elsewhere: Vec<PaperlessElsewhere>,
    /// Import run again: files earlier runs brought, named again by the
    /// chosen way (those the user renamed are left as they are).
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub renamed: u64,
    /// Dry run: how the files would be named, the first documents' names
    /// as examples, and how many documents share their title-based name
    /// with another (they get the date, then a number).
    #[serde(default)]
    pub names: NameScheme,
    #[serde(default)]
    pub name_examples: Vec<String>,
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub name_collisions: u64,
}

/// A document added to the target folder whose content was a file
/// elsewhere in Files already.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct PaperlessElsewhere {
    /// The Paperless document's title.
    pub title: String,
    /// The file made in the target folder.
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub file_id: i64,
    /// The file that had the content already, its name and folder.
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub other_id: i64,
    pub other_name: String,
    #[cfg_attr(feature = "ts-export", ts(type = "number | null"))]
    pub other_folder_id: Option<i64>,
    /// That folder's path from the top (`A/B`; empty: My files itself).
    pub other_folder: String,
}

fn push_capped<T>(v: &mut Vec<T>, x: T) {
    if v.len() < REPORT_MAX {
        v.push(x);
    }
}

pub fn parse_report(raw: Option<&str>) -> Option<PaperlessReport> {
    raw.and_then(|r| serde_json::from_str(r).ok())
}

pub fn parse_options(raw: &str) -> PaperlessOptions {
    serde_json::from_str(raw).unwrap_or_default()
}

/// The rules and saved views (lower-case names) an import of a server made
/// in its runs: one deleted here since is not made again. Kept in the job's
/// options JSON (`made`), carried over when the import is started again.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Made {
    #[serde(default)]
    pub rules: std::collections::BTreeSet<String>,
    #[serde(default)]
    pub views: std::collections::BTreeSet<String>,
}

/// The `made` of a job's options JSON.
pub fn made_of(options: &str) -> Made {
    serde_json::from_str::<Value>(options).ok().and_then(|v| serde_json::from_value(v["made"].clone()).ok()).unwrap_or_default()
}

/// Options JSON `options` with `made` in it.
pub fn with_made(options: &str, made: &Made) -> String {
    let mut v: Value = serde_json::from_str(options).unwrap_or_else(|_| serde_json::json!({}));
    if !v.is_object() {
        v = serde_json::json!({});
    }
    v["made"] = serde_json::to_value(made).unwrap_or_default();
    v.to_string()
}

/// Change the job's report in place (in the caller's transaction).
fn update_report(c: &Connection, job: i64, f: impl FnOnce(&mut PaperlessReport)) -> Result<(), String> {
    let raw: Option<String> = c.query_row("SELECT report FROM files_import_jobs WHERE id = ?1", [job], |r| r.get(0)).map_err(|e| e.to_string())?;
    let mut r = parse_report(raw.as_deref()).unwrap_or_default();
    f(&mut r);
    db::set_report(c, job, &serde_json::to_string(&r).unwrap_or_default())
}

// ---------------------------------------------------------------------------
// Paperless' lists
// ---------------------------------------------------------------------------

/// A matching rule (`match`, `matching_algorithm`, `is_insensitive`).
#[derive(Debug, Clone, PartialEq)]
pub struct Matching {
    pub text: String,
    pub algorithm: i64,
    pub insensitive: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PNamed {
    pub name: String,
    /// Tags: `#rrggbb`.
    pub color: Option<String>,
    pub matching: Option<Matching>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PField {
    pub name: String,
    pub data_type: String,
    /// Select: (option id or index, label).
    pub options: Vec<(String, String)>,
    pub currency: String,
}

/// Paperless' lists, read at the start of each run.
#[derive(Debug, Clone, Default)]
pub struct Lists {
    pub tags: BTreeMap<i64, PNamed>,
    pub correspondents: BTreeMap<i64, PNamed>,
    pub types: BTreeMap<i64, PNamed>,
    pub fields: BTreeMap<i64, PField>,
    pub storage_paths: Vec<String>,
    pub views: Vec<Value>,
    pub not_readable: Vec<String>,
}

fn id_of(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

fn text_of(v: &Value) -> String {
    v.as_str().map(|s| s.trim().to_string()).unwrap_or_default()
}

fn matching_of(v: &Value) -> Option<Matching> {
    let algorithm = v["matching_algorithm"].as_i64()?;
    Some(Matching { text: text_of(&v["match"]), algorithm, insensitive: v["is_insensitive"].as_bool().unwrap_or(true) })
}

fn hex_color(v: &Value) -> Option<String> {
    let c = v.as_str()?.trim().to_ascii_lowercase();
    (c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|ch| ch.is_ascii_hexdigit())).then_some(c)
}

pub fn named_of(v: &Value) -> Option<(i64, PNamed)> {
    let id = id_of(&v["id"])?;
    let name = text_of(&v["name"]);
    (!name.is_empty()).then(|| (id, PNamed { name, color: hex_color(&v["color"]), matching: matching_of(v) }))
}

pub fn field_of(v: &Value) -> Option<(i64, PField)> {
    let id = id_of(&v["id"])?;
    let name = text_of(&v["name"]);
    if name.is_empty() {
        return None;
    }
    let extra = &v["extra_data"];
    let options = extra["select_options"]
        .as_array()
        .map(|a| {
            a.iter()
                .enumerate()
                .filter_map(|(i, o)| match o {
                    // API 7 and later: {id, label}; before: labels, the value an index.
                    Value::Object(_) => Some((o["id"].as_str().map(str::to_string).unwrap_or_else(|| i.to_string()), text_of(&o["label"]))),
                    Value::String(s) => Some((i.to_string(), s.trim().to_string())),
                    _ => None,
                })
                .filter(|(_, l)| !l.is_empty())
                .collect()
        })
        .unwrap_or_default();
    Some((id, PField { name, data_type: text_of(&v["data_type"]), options, currency: text_of(&extra["default_currency"]) }))
}

async fn read_list(pl: &api::Paperless, conn: &Conn, path: &str, what: &str, lists: &mut Lists) -> Result<Vec<Value>, Fail> {
    match pl.list_all(conn, path).await {
        Ok(v) => Ok(v),
        // The token may not read this list: the documents still come.
        Err(ApiError::Forbidden | ApiError::NotFound) => {
            lists.not_readable.push(what.to_string());
            Ok(Vec::new())
        }
        Err(e) => Err(e.fail()),
    }
}

pub async fn read_lists(pl: &api::Paperless, conn: &Conn) -> Result<Lists, Fail> {
    let mut l = Lists::default();
    l.tags = read_list(pl, conn, "/tags/", "tags", &mut l).await?.iter().filter_map(named_of).collect();
    l.correspondents = read_list(pl, conn, "/correspondents/", "correspondents", &mut l).await?.iter().filter_map(named_of).collect();
    l.types = read_list(pl, conn, "/document_types/", "document_types", &mut l).await?.iter().filter_map(named_of).collect();
    l.fields = read_list(pl, conn, "/custom_fields/", "custom_fields", &mut l).await?.iter().filter_map(field_of).collect();
    l.storage_paths = read_list(pl, conn, "/storage_paths/", "storage_paths", &mut l).await?.iter().map(|v| text_of(&v["name"])).filter(|n| !n.is_empty()).collect();
    l.views = read_list(pl, conn, "/saved_views/", "saved_views", &mut l).await?;
    Ok(l)
}

// ---------------------------------------------------------------------------
// Mapping
// ---------------------------------------------------------------------------

/// Files' kind of a Paperless custom field type, or why it is left out.
pub fn field_kind(data_type: &str) -> Result<&'static str, &'static str> {
    match data_type {
        "string" | "longtext" => Ok("string"),
        "url" => Ok("url"),
        "date" => Ok("date"),
        "boolean" => Ok("boolean"),
        "integer" | "float" => Ok("number"),
        "monetary" => Ok("monetary"),
        "select" => Ok("select"),
        "documentlink" => Err("documentlink"),
        _ => Err("unsupported_type"),
    }
}

/// A custom field's value as Files takes it (`None`: no value).
pub fn field_value(f: &PField, v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::Bool(b) => Some(b.to_string()),
        Value::Number(n) if f.data_type == "select" => {
            let i = n.as_u64()? as usize;
            f.options.iter().find(|(id, _)| *id == i.to_string()).or_else(|| f.options.get(i)).map(|(_, l)| l.clone())
        }
        Value::Number(n) => Some(n.to_string()),
        Value::String(s) if f.data_type == "select" => Some(f.options.iter().find(|(id, _)| id == s).map(|(_, l)| l.clone()).unwrap_or_else(|| s.clone())),
        Value::String(s) if s.trim().is_empty() => None,
        Value::String(s) => Some(s.clone()),
        _ => None,
    }
}

/// The document date of Paperless' `created` (a date, or a time in its zone).
pub fn created_date(v: &Value) -> Option<String> {
    let s = v.as_str()?.trim();
    let day = s.get(..10)?;
    ds::clean_date(day).ok()
}

/// A Paperless time (`2026-01-02T03:04:05.123456+01:00`) as Unix seconds.
fn epoch(v: &Value) -> Option<i64> {
    let s = v.as_str()?;
    chrono::DateTime::parse_from_rfc3339(s).ok().map(|d| d.timestamp())
}

/// The words of a matching text: blanks split, `"…"` keeps a phrase.
pub fn match_words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for ch in text.chars() {
        match ch {
            '"' => {
                if quoted && !cur.trim().is_empty() {
                    out.push(cur.trim().to_string());
                    cur.clear();
                }
                quoted = !quoted;
            }
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// What a matching rule becomes: conditions and whether all must hold, or
/// why not (`None`: no rule).
pub fn rule_conditions(m: &Matching) -> Option<Result<(Vec<DocRuleCondition>, bool), &'static str>> {
    let cond = |kind: &str, value: String| DocRuleCondition { kind: kind.to_string(), value, folder_id: None };
    match m.algorithm {
        1..=4 if m.text.trim().is_empty() => None,
        1 | 2 => {
            let words = match_words(&m.text);
            if words.is_empty() {
                return None;
            }
            if words.len() > 20 {
                return Some(Err("too_many_words"));
            }
            Some(Ok((words.into_iter().map(|w| cond("text", w)).collect(), m.algorithm == 2)))
        }
        3 => Some(Ok((vec![cond("text", m.text.trim().to_string())], true))),
        4 => Some(Ok((vec![cond("regex", m.text.trim().to_string())], true))),
        5 => Some(Err("fuzzy")),
        6 => Some(Err("auto")),
        _ => None,
    }
}

/// A quoted search value (`None`: it has a quote of its own).
fn quoted(v: &str) -> Option<String> {
    let v = v.trim();
    (!v.is_empty() && !v.contains('"')).then(|| if v.contains(char::is_whitespace) { format!("\"{v}\"") } else { v.to_string() })
}

/// Free text of a saved view as Files search words (`None`: a word the
/// search would read as an operator, `tag:x`, `in:trash`, `amount>5`:
/// quotes do not keep it text there).
fn free_text(v: &str) -> Option<String> {
    let words: Vec<&str> = v.split_whitespace().collect();
    let plain = |w: &&str| {
        let q = crate::files::query::parse(w);
        q.words == [w.to_lowercase()] && q == crate::files::query::FileQuery { words: q.words.clone(), ..Default::default() }
    };
    (!words.is_empty() && words.iter().all(plain)).then(|| words.join(" "))
}

/// Paperless's relative dates in a full-text query (comma-separated
/// arguments: `created:[-1 week to now]`, `added:"previous month"`) as Files
/// search operators (which read them the same), and the other arguments,
/// commas kept. `None`: a `created:` or `added:` the Files search cannot
/// read (it would search for its words instead).
fn split_date_args(v: &str) -> Option<(Vec<String>, String)> {
    let mut dates = Vec::new();
    let mut rest = Vec::new();
    for arg in v.split(',') {
        let a = arg.trim();
        let lower = a.to_lowercase();
        if lower.starts_with("created:") || lower.starts_with("added:") {
            let q = crate::files::query::parse(a);
            let read = (q.date.is_some() || q.added.is_some()) && q == crate::files::query::FileQuery { date: q.date, added: q.added, ..Default::default() };
            if !read {
                return None;
            }
            dates.push(a.to_string());
        } else {
            rest.push(arg);
        }
    }
    Some((dates, rest.join(",")))
}

/// A Paperless date rule as a Files date range: `op:[from to to]`, the
/// day before or after for the exclusive `before`/`after`.
fn date_rule(op: &str, raw: &str, shift: i64, open_start: bool) -> Option<String> {
    let d = chrono::NaiveDate::parse_from_str(&created_date(&Value::String(raw.to_string()))?, "%Y-%m-%d").ok()?;
    let d = d.checked_add_signed(chrono::Duration::days(shift))?.format("%Y-%m-%d");
    Some(if open_start { format!("{op}:[* to {d}]") } else { format!("{op}:[{d} to *]") })
}

/// A saved view's filters as a Files search, or the filter that cannot be said.
pub fn view_query(view: &Value, lists: &Lists) -> Result<String, String> {
    let rules = view["filter_rules"].as_array().cloned().unwrap_or_default();
    let mut parts: Vec<String> = Vec::new();
    let count = |t: i64| rules.iter().filter(|r| r["rule_type"].as_i64() == Some(t)).count();
    for r in &rules {
        let t = r["rule_type"].as_i64().unwrap_or(-1);
        let raw = match &r["value"] {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => String::new(),
        };
        let bad = || format!("rule {t}");
        let name_in = |m: &BTreeMap<i64, PNamed>| raw.trim().parse::<i64>().ok().and_then(|id| m.get(&id)).and_then(|n| quoted(&n.name));
        let part = match t {
            0 => quoted(&raw).map(|v| format!("name:{v}")),
            1 => quoted(&raw).map(|v| format!("content:{v}")),
            19 => free_text(&raw),
            20 => match split_date_args(&raw) {
                None => None,
                Some((dates, rest)) if rest.trim().is_empty() && !dates.is_empty() => Some(dates.join(" ")),
                Some((dates, rest)) => free_text(&rest).map(|t| dates.into_iter().chain([t]).collect::<Vec<_>>().join(" ")),
            },
            2 => raw.trim().parse::<i64>().ok().map(|n| format!("asn:{n}")),
            3 => name_in(&lists.correspondents).map(|v| format!("correspondent:{v}")),
            26 if count(26) == 1 => name_in(&lists.correspondents).map(|v| format!("correspondent:{v}")),
            4 => name_in(&lists.types).map(|v| format!("doctype:{v}")),
            28 if count(28) == 1 => name_in(&lists.types).map(|v| format!("doctype:{v}")),
            6 => name_in(&lists.tags).map(|v| format!("tag:{v}")),
            22 if count(22) == 1 => name_in(&lists.tags).map(|v| format!("tag:{v}")),
            17 => name_in(&lists.tags).map(|v| format!("-tag:{v}")),
            8 => created_date(&Value::String(raw.clone())).map(|d| format!("before:{d}")),
            9 => created_date(&Value::String(raw.clone())).map(|d| format!("after:{d}")),
            // Before and after leave the day out; to and from keep it.
            13 => date_rule("added", &raw, -1, true),
            14 => date_rule("added", &raw, 1, false),
            15 => date_rule("modified", &raw, -1, true),
            16 => date_rule("modified", &raw, 1, false),
            43 => date_rule("created", &raw, 0, true),
            44 => date_rule("created", &raw, 0, false),
            45 => date_rule("added", &raw, 0, true),
            46 => date_rule("added", &raw, 0, false),
            _ => None,
        };
        parts.push(part.ok_or_else(bad)?);
    }
    if parts.is_empty() {
        return Err("no filters".into());
    }
    let q = parts.join(" ");
    if q.chars().count() > 500 { Err("too long".into()) } else { Ok(q) }
}

/// The file name of a document: its title (Files' name rules) with the
/// original's extension (the first of [`DocName::candidates`] of a title).
#[cfg(test)]
pub fn file_name(title: &str, original_name: &str, mime: &str) -> String {
    let (stem, ext) = name_parts(title, original_name, mime);
    with_ext(&stem, ext.as_deref())
}

/// A document's name stem (its title, or the original's name without the
/// extension) and the extension it keeps (the original's, else of its type).
pub fn name_parts(title: &str, original_name: &str, mime: &str) -> (String, Option<String>) {
    let ext = original_name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).filter(|e| !e.is_empty() && e.len() <= 8 && e.chars().all(|c| c.is_ascii_alphanumeric()));
    let ext = ext.or_else(|| {
        match mime {
            "application/pdf" => Some("pdf"),
            "image/jpeg" => Some("jpg"),
            "image/png" => Some("png"),
            "image/tiff" => Some("tiff"),
            "text/plain" => Some("txt"),
            _ => None,
        }
        .map(str::to_string)
        .or_else(|| mime_guess::get_mime_extensions_str(mime).and_then(|e| e.last()).map(|e| e.to_string()))
    });
    let stem = if title.trim().is_empty() { original_name.rsplit_once('.').map_or(original_name, |(s, _)| s) } else { title };
    let stem = crate::files::names::sanitize(stem, "document");
    // A title that ends in the extension already ("Report.pdf"): the stem without it.
    let stem = match &ext {
        Some(e) => {
            let tail = format!(".{e}");
            match stem.len().checked_sub(tail.len()) {
                Some(cut) if cut > 0 && stem.is_char_boundary(cut) && stem[cut..].eq_ignore_ascii_case(&tail) => stem[..cut].to_string(),
                _ => stem,
            }
        }
        None => stem,
    };
    (stem, ext)
}

fn with_ext(stem: &str, ext: Option<&str>) -> String {
    match ext {
        Some(e) => crate::files::names::sanitize(&format!("{stem}.{e}"), "document"),
        None => crate::files::names::sanitize(stem, "document"),
    }
}

/// How the imported documents are named.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export, rename = "PaperlessNames"))]
pub enum NameScheme {
    /// The title; the document date added when another file in the folder
    /// has that name (`Broadband 2026-03-10.pdf`), a number only after that.
    #[default]
    Title,
    /// The title and the date, always.
    TitleDate,
    /// Date - correspondent - title, as Paperless names its files (the
    /// parts a document has no value for left out).
    DateCorrespondentTitle,
}

/// A title longer than this (characters) is cut, so the name stays readable
/// and a date or number still fits.
const MAX_TITLE_CHARS: usize = 150;

/// What a document's name is made of.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DocName {
    pub stem: String,
    pub ext: Option<String>,
    /// The document date (`YYYY-MM-DD`).
    pub date: Option<String>,
    pub correspondent: Option<String>,
}

impl DocName {
    pub fn of(doc: &Value, lists: &Lists, mime: &str) -> DocName {
        let (stem, ext) = name_parts(&text_of(&doc["title"]), &text_of(&doc["original_file_name"]), mime);
        DocName {
            stem,
            ext,
            date: created_date(&doc["created"]),
            correspondent: id_of(&doc["correspondent"]).and_then(|i| lists.correspondents.get(&i)).map(|n| n.name.clone()),
        }
    }

    /// The names to try in turn; when all are taken, the last one numbered.
    pub fn candidates(&self, scheme: NameScheme) -> Vec<String> {
        let title: String = self.stem.chars().take(MAX_TITLE_CHARS).collect();
        let title = title.trim_end().to_string();
        let dated = match &self.date {
            Some(d) => format!("{title} {d}"),
            None => title.clone(),
        };
        let stems = match scheme {
            NameScheme::Title => vec![title.clone(), dated],
            NameScheme::TitleDate => vec![dated],
            NameScheme::DateCorrespondentTitle => {
                let corr = self.correspondent.as_deref().map(|c| c.chars().take(80).collect::<String>());
                let parts: Vec<String> = [self.date.clone(), corr, Some(title.clone())].into_iter().flatten().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
                vec![parts.join(" - ")]
            }
        };
        let mut out: Vec<String> = Vec::new();
        for s in stems {
            let n = with_ext(&s, self.ext.as_deref());
            if !out.iter().any(|o| crate::files::names::name_key(o) == crate::files::names::name_key(&n)) {
                out.push(n);
            }
        }
        out
    }

    /// Whether `name` is one this scheme gives (any candidate, or the last
    /// one numbered): a file named so is not renamed by a later run.
    pub fn fits(&self, scheme: NameScheme, name: &str) -> bool {
        let key = crate::files::names::name_key(name);
        let cands = self.candidates(scheme);
        cands.iter().any(|c| crate::files::names::name_key(c) == key) || cands.last().is_some_and(|last| crate::files::names::name_key(&unnumbered(name)) == crate::files::names::name_key(last))
    }
}

/// `name` without a ` (n)` before its extension.
fn unnumbered(name: &str) -> String {
    let (stem, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 => (&name[..dot], &name[dot..]),
        _ => (name, ""),
    };
    if let Some(open) = stem.rfind(" (")
        && stem.ends_with(')')
        && stem[open + 2..stem.len() - 1].chars().all(|c| c.is_ascii_digit())
        && stem.len() > open + 3
    {
        return format!("{}{ext}", &stem[..open]);
    }
    name.to_string()
}

/// The first of `candidates` free in `parent` (the file `me` taking it
/// counts as free), else the last one numbered.
fn pick_name(c: &Connection, parent: Option<i64>, candidates: &[String], me: Option<i64>) -> Result<String, FilesError> {
    let free = |n: &str| -> Result<bool, FilesError> { Ok(fdb::child_named(c, parent, n)?.is_none_or(|f| Some(f.id) == me)) };
    for n in candidates {
        if free(n)? {
            return Ok(n.clone());
        }
    }
    let last = candidates.last().cloned().unwrap_or_else(|| "document".into());
    for i in 2..10_000 {
        let Some(n) = crate::files::names::numbered_within(&last, i, crate::files::names::MAX_NAME_BYTES) else { break };
        if free(&n)? {
            return Ok(n);
        }
    }
    Err(FilesError::Exists(last))
}

// ---------------------------------------------------------------------------
// The run
// ---------------------------------------------------------------------------

fn token_needed() -> Fail {
    Fail::fatal(pcodes::TOKEN_NEEDED, "The import needs the API token again")
}

/// Open the job's connection: its address still allowed, its token, the
/// server taking it.
async fn connect(user: &str, job: &db::Job) -> Result<(&'static api::Paperless, Conn, u64), Fail> {
    let pl: &'static api::Paperless = api::global().map(|a| a.as_ref()).ok_or_else(|| Fail::fatal(pcodes::UNAVAILABLE, "Paperless-ngx import is not offered here"))?;
    let sealed = job.token_enc.clone().ok_or_else(token_needed)?;
    let token = pl.open(user, &job.source, &sealed).ok_or_else(token_needed)?;
    let base = pl.check_url(job.source_url.as_deref().unwrap_or_default()).map_err(|e| e.fail())?;
    match pl.connect(base, &token).await {
        Ok((c, n)) => Ok((pl, c, n)),
        // A refused token is forgotten ([`run`]).
        Err(ApiError::NotFound) => Err(ApiError::NotPaperless.fail()),
        Err(e) => Err(e.fail()),
    }
}

pub async fn run(env: &Env, user: &str, job: &db::Job, rs: &mut RunState, stop: &AtomicBool) -> Result<Outcome, Fail> {
    let r = run_connected(env, user, job, rs, stop).await;
    // Refused, also while it ran (the token deleted in Paperless), or no
    // longer to be opened (the key file replaced): forgotten, so that the
    // import asks for it rather than offering Resume.
    if let Err(f) = &r
        && (f.code == pcodes::BAD_TOKEN || f.code == pcodes::TOKEN_NEEDED)
    {
        let id = job.id;
        dbq(env, user, move |c| db::clear_token(c, id)).await?;
    }
    r
}

async fn run_connected(env: &Env, user: &str, job: &db::Job, rs: &mut RunState, stop: &AtomicBool) -> Result<Outcome, Fail> {
    let (pl, conn, total) = connect(user, job).await?;
    let id = job.id;
    let now = super::now();
    dbq(env, user, move |c| db::set_wait(c, id, None, None, now)).await?;
    let lists = read_lists(pl, &conn).await?;
    let options = parse_options(&job.options);
    if job.dry_run {
        return dry_run(env, user, job, &Source { pl, conn: &conn, lists: &lists, options: &options }, total, stop).await;
    }
    if job.phase == phase::LIST {
        let (l2, o2) = (lists.clone(), options.clone());
        dbq(env, user, move |c| {
            crate::db::write_atomic(c, |c| {
                let mut report = PaperlessReport { documents: total, ..PaperlessReport::default() };
                let raw = db::job(c, id)?.map(|j| j.options).unwrap_or_default();
                let mut made = made_of(&raw);
                setup(c, &l2, &o2, &mut made, &mut report, false, super::now()).map_err(|e| format!("{e:?}"))?;
                db::set_options(c, id, &with_made(&raw, &made))?;
                db::set_report(c, id, &serde_json::to_string(&report).unwrap_or_default())
            })
        })
        .await?;
        if let Some(o) = list_documents(env, user, job, &Source { pl, conn: &conn, lists: &lists, options: &options }, rs, stop).await? {
            return Ok(o);
        }
    }
    let job = dbq(env, user, move |c| db::job(c, id)).await?.ok_or_else(|| Fail::transient("the job is gone"))?;
    bring(env, user, &job, &Source { pl, conn: &conn, lists: &lists, options: &options }, rs, stop).await
}

/// The last page of documents worth asking for (a page has one document
/// at least, whatever page size the server keeps to): a server that keeps
/// saying there is a next page (empty, or the same again) does not keep
/// the listing going for ever.
fn last_page(count: u64) -> u32 {
    u32::try_from(count.saturating_add(10)).unwrap_or(u32::MAX)
}

/// The extension of a file name (none for `.bashrc` or a name without one).
fn ext_of(name: &str) -> Option<String> {
    name.rsplit_once('.').filter(|(stem, e)| !stem.is_empty() && !e.is_empty()).map(|(_, e)| e.to_string())
}

/// Whether file name `name` is still the one an import gave document `dn`:
/// the name the ledger kept, or (a file brought before it was kept) the
/// title as the name, numbered or not.
fn still_given(given: Option<&str>, dn: &DocName, name: &str) -> bool {
    use crate::files::names::name_key;
    match given.filter(|g| !g.is_empty()) {
        Some(g) => name_key(g) == name_key(name),
        None => name_key(&unnumbered(name)) == name_key(&with_ext(&dn.stem, ext_of(name).as_deref())),
    }
}

/// The files earlier runs brought for these documents, named by the chosen
/// way when their name is still the one the import gave them (one the user
/// renamed is left as it is), in the folder they are in now and keeping
/// their extension. Returns the renamed files (folder, id).
fn rename_given(c: &Connection, job: i64, docs: &[(String, DocName)], scheme: NameScheme, now: i64) -> Result<Vec<(Option<i64>, i64)>, FilesError> {
    let mut out = Vec::new();
    for (iid, dn) in docs {
        let row: Option<(Option<i64>, Option<String>)> = c
            .query_row(
                "SELECT local_id, imported_md5 FROM files_import_items WHERE job_id = ?1 AND item_id = ?2 AND state = 'done'",
                rusqlite::params![job, iid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((Some(fid), given)) = row else { continue };
        let f = match fdb::get_live(c, fid) {
            Ok(f) if !f.is_folder() => f,
            Ok(_) => continue,
            Err(FilesError::Db(e)) => return Err(FilesError::Db(e)),
            Err(_) => continue,
        };
        if !still_given(given.as_deref(), dn, &f.name) {
            continue;
        }
        let dn = DocName { ext: ext_of(&f.name), ..dn.clone() };
        if dn.fits(scheme, &f.name) {
            continue;
        }
        let name = pick_name(c, f.parent_id, &dn.candidates(scheme), Some(f.id))?;
        if name == f.name {
            continue;
        }
        match fdb::rename_move(c, f.id, Some(&name), None, now) {
            Ok(_) => {}
            Err(FilesError::Db(e)) => return Err(FilesError::Db(e)),
            // Refused (a rule of the folder): it keeps its name.
            Err(_) => continue,
        }
        // A rename by the import is not a change of the document.
        super::keep_modified(c, f.id, Some(f.modified_at))?;
        c.execute("UPDATE files_import_items SET imported_md5 = ?3 WHERE job_id = ?1 AND item_id = ?2", rusqlite::params![job, iid, name])?;
        out.push((f.parent_id, f.id));
    }
    Ok(out)
}

/// Read the documents' pages into the ledger (from where the listing stood).
/// Files earlier runs brought are named again by the chosen way ([`rename_given`]).
async fn list_documents(env: &Env, user: &str, job: &db::Job, src: &Source<'_>, rs: &mut RunState, stop: &AtomicBool) -> Result<Option<Outcome>, Fail> {
    let Source { pl, conn, lists, options } = *src;
    let scheme = options.names;
    let (id, run) = (job.id, job.run);
    let mut page: u32 = job.page_token.as_deref().and_then(|p| p.parse().ok()).unwrap_or(1).max(1);
    loop {
        if stopped(env, user, stop) || still_running(env, user, id).await? != Some(true) {
            return Ok(Some(Outcome::Stopped));
        }
        let (docs, more, count) = pl.documents_page(conn, page).await.map_err(|e| e.fail())?;
        rs.failures = 0;
        rs.throttles = 0;
        let items: Vec<Listed> = docs
            .iter()
            .filter_map(|d| {
                let doc = id_of(&d["id"])?;
                Some(Listed {
                    item_id: format!("doc:{doc}"),
                    kind: db::FILE,
                    name: crate::files::names::sanitize(&text_of(&d["title"]), "document"),
                    mime: String::new(),
                    ..Listed::default()
                })
            })
            .collect();
        let names: Vec<(String, DocName)> = docs.iter().filter_map(|d| Some((format!("doc:{}", id_of(&d["id"])?), DocName::of(d, lists, "")))).collect();
        let next = (more && !docs.is_empty() && page < last_page(count)).then(|| (page + 1).to_string());
        let (n2, now) = (next.clone(), super::now());
        let renamed = dbq(env, user, move |c| {
            db::upsert_listed(c, id, run, &items, now)?;
            let renamed = crate::db::write_atomic(c, |c| {
                let r = rename_given(c, id, &names, scheme, now).map_err(|e| format!("{e:?}"))?;
                if !r.is_empty() {
                    update_report(c, id, |rep| rep.renamed += r.len() as u64)?;
                }
                Ok(r)
            })?;
            db::set_listing(c, id, n2.as_deref(), None, now)?;
            Ok(renamed)
        })
        .await?;
        if !renamed.is_empty() {
            let (folders, ids) = renamed.into_iter().map(|(f, i)| (f.unwrap_or(0), i)).unzip();
            super::publish(env, user, folders, ids).await;
        }
        match next {
            Some(_) => page += 1,
            None => break,
        }
    }
    let now = super::now();
    dbq(env, user, move |c| db::set_phase(c, id, phase::FILES, now)).await?;
    Ok(None)
}

/// The tags, types, correspondents, fields, rules and saved views (made
/// here unless `dry`), recorded in `report`. Every step is idempotent: a
/// run again finds what the last one made.
pub fn setup(c: &Connection, lists: &Lists, _options: &PaperlessOptions, made: &mut Made, report: &mut PaperlessReport, dry: bool, now: i64) -> Result<(), DocError> {
    report.not_readable = lists.not_readable.clone();
    report.storage_paths = lists.storage_paths.iter().take(REPORT_MAX).cloned().collect();
    // Tags.
    report.tags.total = lists.tags.len() as u64;
    for t in lists.tags.values().filter(|t| t.name.contains('/')) {
        push_capped(&mut report.nested_tags, t.name.clone());
    }
    for t in lists.tags.values() {
        if crate::db::tags::tag_named(c, &t.name, None).map_err(DocError::Db)?.is_some() {
            continue;
        }
        if !dry {
            crate::db::tags::ensure_tag_named(c, &t.name, t.color.as_deref().unwrap_or(crate::tag_keywords::DEFAULT_TAG_COLOR)).map_err(DocError::Db)?;
        }
        push_capped(&mut report.tags.new, t.name.clone());
    }
    // Correspondents and types.
    for (list, src, out) in [(List::Correspondents, &lists.correspondents, &mut report.correspondents), (List::Types, &lists.types, &mut report.types)] {
        out.total = src.len() as u64;
        for n in src.values() {
            let Ok(name) = ds::clean_name(&n.name) else { continue };
            if ds::find_named(c, list, &name)?.is_some() {
                continue;
            }
            if !dry {
                match ds::add_named(c, list, &name, now) {
                    Ok(_) | Err(DocError::Taken(_)) => {}
                    Err(DocError::Invalid(_)) => continue,
                    Err(e) => return Err(e),
                }
            }
            push_capped(&mut out.new, name);
        }
    }
    // Custom fields.
    report.fields.total = lists.fields.len() as u64;
    for f in lists.fields.values() {
        let kind = match field_kind(&f.data_type) {
            Ok(k) => k,
            Err(why) => {
                push_capped(&mut report.fields_left_out, LeftOut { name: f.name.clone(), reason: why.into(), detail: f.data_type.clone() });
                continue;
            }
        };
        let labels: Vec<String> = f.options.iter().map(|(_, l)| l.clone()).collect();
        match ds::field_by_name(c, &f.name)? {
            Some(def) if def.kind != kind => {
                push_capped(&mut report.fields_left_out, LeftOut { name: f.name.clone(), reason: "kind_conflict".into(), detail: format!("{} / {}", f.data_type, def.kind) });
            }
            Some(def) => {
                if kind == "select" && !dry {
                    let mut all = def.options.clone();
                    for l in &labels {
                        if !all.iter().any(|o| o.to_lowercase() == l.to_lowercase()) {
                            all.push(l.clone());
                        }
                    }
                    if all.len() != def.options.len() {
                        let _ = ds::update_field(c, def.id, None, Some(&all), None);
                    }
                }
            }
            None => {
                let currency = ds::clean_currency(&f.currency).unwrap_or_default();
                if kind == "select" && labels.is_empty() {
                    push_capped(&mut report.fields_left_out, LeftOut { name: f.name.clone(), reason: "no_options".into(), detail: String::new() });
                    continue;
                }
                if !dry {
                    match ds::add_field(c, &f.name, kind, &labels, &currency, now) {
                        Ok(_) | Err(DocError::Taken(_)) => {}
                        Err(DocError::Invalid(why)) => {
                            push_capped(&mut report.fields_left_out, LeftOut { name: f.name.clone(), reason: "limit".into(), detail: why });
                            continue;
                        }
                        Err(e) => return Err(e),
                    }
                }
                push_capped(&mut report.fields.new, f.name.clone());
            }
        }
    }
    // Matching rules: made turned off, for the user to review.
    let existing: HashSet<String> = rules::list(c)?.into_iter().map(|r| r.name.to_lowercase()).collect();
    let mut names_this_run: HashSet<String> = HashSet::new();
    let mut sources: Vec<(&str, &PNamed)> = Vec::new();
    sources.extend(lists.tags.values().map(|n| ("tag", n)));
    sources.extend(lists.correspondents.values().map(|n| ("correspondent", n)));
    sources.extend(lists.types.values().map(|n| ("type", n)));
    for (what, n) in sources {
        let Some(m) = &n.matching else { continue };
        let Some(conds) = rule_conditions(m) else { continue };
        let label = match what {
            "tag" => "tag",
            "correspondent" => "correspondent",
            _ => "document type",
        };
        let name: String = format!("Paperless {label}: {}", n.name).chars().take(ds::MAX_NAME).collect();
        let (conditions, match_all) = match conds {
            Ok(c) => c,
            Err(why) => {
                push_capped(&mut report.rules, PaperlessRule { name, created: false, reason: Some(why.into()) });
                continue;
            }
        };
        // There already, or a list's second of the name (Paperless keeps
        // names per owner) in this run.
        if existing.contains(&name.to_lowercase()) || !names_this_run.insert(name.to_lowercase()) {
            push_capped(&mut report.rules, PaperlessRule { name, created: false, reason: Some("exists".into()) });
            continue;
        }
        // Made by an earlier run and deleted here since: not made again.
        if made.rules.contains(&name.to_lowercase()) {
            push_capped(&mut report.rules, PaperlessRule { name, created: false, reason: Some("deleted".into()) });
            continue;
        }
        let note = (!m.insensitive).then(|| "case_insensitive_here".to_string());
        let action = match what {
            "tag" => crate::db::tags::tag_named(c, &n.name, None).map_err(DocError::Db)?.map(|t| DocRuleAction { kind: "tag".into(), id: None, tag_id: Some(t.id), value: None }),
            "correspondent" => ds::find_named(c, List::Correspondents, &n.name)?.map(|id| DocRuleAction { kind: "correspondent".into(), id: Some(id), tag_id: None, value: None }),
            _ => ds::find_named(c, List::Types, &n.name)?.map(|id| DocRuleAction { kind: "type".into(), id: Some(id), tag_id: None, value: None }),
        };
        if dry {
            // Its regular expression must be one Rave can run.
            let regex_ok = conditions.iter().all(|c| c.kind != "regex" || regex::RegexBuilder::new(&c.value).size_limit(256 * 1024).build().is_ok());
            if !regex_ok {
                push_capped(&mut report.rules, PaperlessRule { name, created: false, reason: Some("regex_unsupported".into()) });
            } else {
                push_capped(&mut report.rules, PaperlessRule { name, created: false, reason: note });
            }
            continue;
        }
        let Some(action) = action else {
            push_capped(&mut report.rules, PaperlessRule { name, created: false, reason: Some("invalid".into()) });
            continue;
        };
        let body = DocRuleBody { name: name.clone(), enabled: false, match_all, stop: false, conditions, actions: vec![action] };
        match rules::create(c, &body, now) {
            Ok(_) => {
                made.rules.insert(name.to_lowercase());
                push_capped(&mut report.rules, PaperlessRule { name, created: true, reason: note });
            }
            Err(DocError::Invalid(why)) => {
                let reason = if why.contains("regular expression") { "regex_unsupported" } else if why.contains("At most") { "limit" } else { "invalid" };
                push_capped(&mut report.rules, PaperlessRule { name, created: false, reason: Some(reason.into()) });
            }
            Err(e) => return Err(e),
        }
    }
    // Saved views. Paperless lets several views have one name (two
    // users', or one user's twice): within a run each gets a name of its
    // own (`Name (2)`), so that the second is not taken for the first,
    // made by an earlier run and deleted since.
    let mut names_here: HashSet<String> = HashSet::new();
    let mut searches_here: HashSet<String> = HashSet::new();
    for v in &lists.views {
        let first: String = text_of(&v["name"]).chars().take(100).collect();
        if first.is_empty() {
            continue;
        }
        let mut name = first.clone();
        for n in 2.. {
            if !names_here.contains(&name.to_lowercase()) {
                break;
            }
            name = format!("{} ({n})", first.chars().take(94).collect::<String>());
        }
        names_here.insert(name.to_lowercase());
        let q = match view_query(v, lists) {
            Ok(q) => q,
            Err(detail) => {
                push_capped(&mut report.saved_views, PaperlessView { name, created: false, query: None, reason: Some("unsupported_filter".into()), detail });
                continue;
            }
        };
        let left_out = |name: String, why: &str, detail: String| PaperlessView { name, created: false, query: Some(q.clone()), reason: Some(why.into()), detail };
        // Another view of this run says the same.
        if !searches_here.insert(q.clone()) {
            push_capped(&mut report.saved_views, left_out(name, "same_search", String::new()));
            continue;
        }
        let db = |e: rusqlite::Error| DocError::Db(e.to_string());
        let search_here: Option<String> =
            c.query_row("SELECT name FROM saved_searches WHERE kind = 'files' AND query = ?1 LIMIT 1", [&q], |r| r.get(0)).optional().map_err(db)?;
        if let Some(other) = search_here {
            // Made by an earlier run (or by the user): there already.
            push_capped(&mut report.saved_views, left_out(name, "search_exists", other));
            continue;
        }
        let name_here: bool =
            c.query_row("SELECT EXISTS(SELECT 1 FROM saved_searches WHERE kind = 'files' AND lower(name) = lower(?1))", [&name], |r| r.get(0)).map_err(db)?;
        if name_here {
            // A view of this name with another search: the user's, or this
            // import's from before the view changed in Paperless.
            push_capped(&mut report.saved_views, left_out(name, "name_exists", String::new()));
            continue;
        }
        if made.views.contains(&name.to_lowercase()) {
            push_capped(&mut report.saved_views, left_out(name, "deleted", String::new()));
            continue;
        }
        if !dry && let Err(e) = crate::routes::saved_searches::insert(c, &name, &q, "files") {
            push_capped(&mut report.saved_views, left_out(name, "limit", e));
            continue;
        }
        if !dry {
            made.views.insert(name.to_lowercase());
        }
        push_capped(&mut report.saved_views, PaperlessView { name, created: !dry, query: Some(q), reason: None, detail: String::new() });
    }
    Ok(())
}

/// A dry run: everything read, what would come counted, nothing written
/// but the report.
async fn dry_run(env: &Env, user: &str, job: &db::Job, src: &Source<'_>, total: u64, stop: &AtomicBool) -> Result<Outcome, Fail> {
    let Source { pl, conn, lists, options } = *src;
    let id = job.id;
    let source = job.source.clone();
    let (l2, o2) = (lists.clone(), options.clone());
    // What an import of this server brought already, and the ASNs here that are not its.
    let (mut report, done, asns) = dbq(env, user, move |c| {
        let mut report = PaperlessReport { documents: total, ..PaperlessReport::default() };
        let real = db::paperless_job(c, &source)?;
        let mut made = real.as_ref().map(|j| made_of(&j.options)).unwrap_or_default();
        setup(c, &l2, &o2, &mut made, &mut report, true, super::now()).map_err(|e| format!("{e:?}"))?;
        let done: HashSet<String> = match real {
            Some(j) => {
                let mut st = c.prepare("SELECT item_id FROM files_import_items WHERE job_id = ?1 AND state = 'done'").map_err(|e| e.to_string())?;
                st.query_map([j.id], |r| r.get(0)).map_err(|e| e.to_string())?.collect::<rusqlite::Result<_>>().map_err(|e| e.to_string())?
            }
            None => HashSet::new(),
        };
        let mut st = c
            .prepare("SELECT d.asn, f.name FROM file_documents d JOIN files f ON f.id = d.file_id WHERE d.asn IS NOT NULL AND f.trashed_at IS NULL")
            .map_err(|e| e.to_string())?;
        let asns: HashMap<i64, String> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?.collect::<rusqlite::Result<_>>().map_err(|e| e.to_string())?;
        Ok((report, done, asns))
    })
    .await?;
    report.names = options.names;
    // The names the documents would get among themselves (the folder's
    // files are seen only by the import): (folder, name) taken.
    let mut taken: HashSet<(String, String)> = HashSet::new();
    let mut page = 1u32;
    loop {
        if stopped(env, user, stop) || still_running(env, user, id).await? != Some(true) {
            return Ok(Outcome::Stopped);
        }
        let (docs, more, count) = pl.documents_page(conn, page).await.map_err(|e| e.fail())?;
        for d in &docs {
            let Some(doc) = id_of(&d["id"]) else { continue };
            report.listed += 1;
            if done.contains(&format!("doc:{doc}")) {
                report.already_imported += 1;
                continue;
            }
            if let Some(asn) = d["archive_serial_number"].as_i64()
                && let Some(other) = asns.get(&asn)
            {
                push_capped(&mut report.asn_conflicts, PaperlessAsnConflict { asn, title: text_of(&d["title"]), other: other.clone() });
            }
            let mut dn = DocName::of(d, lists, "");
            match pl.metadata(conn, doc).await {
                Ok(m) => {
                    report.bytes += m["original_size"].as_u64().unwrap_or(0);
                    if dn.ext.is_none() {
                        dn = DocName::of(d, lists, m["original_mime_type"].as_str().unwrap_or_default());
                    }
                    if options.archive_current && m["has_archive_version"].as_bool() == Some(true) {
                        dn.ext = Some("pdf".into());
                    }
                    if m["has_archive_version"].as_bool() == Some(true) {
                        report.with_archive += 1;
                        if options.archive_current {
                            report.bytes += m["archive_size"].as_u64().unwrap_or(0);
                        }
                    }
                }
                Err(ApiError::NotFound) => {}
                Err(e) => return Err(e.fail()),
            }
            let folder = id_of(&d["document_type"]).and_then(|i| lists.types.get(&i)).filter(|_| options.per_type).map(|t| t.name.to_lowercase()).unwrap_or_default();
            let cands = dn.candidates(options.names);
            let mut name = cands.iter().find(|n| !taken.contains(&(folder.clone(), crate::files::names::name_key(n)))).cloned();
            if name.is_none() {
                let last = cands.last().cloned().unwrap_or_default();
                name = (2..10_000)
                    .filter_map(|i| crate::files::names::numbered_within(&last, i, crate::files::names::MAX_NAME_BYTES))
                    .find(|n| !taken.contains(&(folder.clone(), crate::files::names::name_key(n))));
            }
            if let Some(name) = name {
                let collided = cands.first() != Some(&name);
                if collided {
                    report.name_collisions += 1;
                }
                taken.insert((folder, crate::files::names::name_key(&name)));
                // A few names, and those that met another (the point of the choice).
                if report.name_examples.len() < if collided { 10 } else { 5 } {
                    report.name_examples.push(name);
                }
            }
            report.notes += match &d["notes"] {
                Value::Array(a) => a.len() as u64,
                Value::Number(n) => n.as_u64().unwrap_or(0),
                _ => 0,
            };
        }
        let r = serde_json::to_string(&report).unwrap_or_default();
        dbq(env, user, move |c| db::set_report(c, id, &r)).await?;
        if !more || docs.is_empty() || page >= last_page(count) {
            break;
        }
        page += 1;
    }
    let now = super::now();
    dbq(env, user, move |c| db::set_state(c, id, db::state::DONE, now)).await?;
    tracing::info!(job = id, documents = report.listed, "Files import: Paperless-ngx dry run done");
    Ok(Outcome::Done)
}

/// Bring the pending documents.
async fn bring(env: &Env, user: &str, job: &db::Job, src: &Source<'_>, rs: &mut RunState, stop: &AtomicBool) -> Result<Outcome, Fail> {
    let Source { pl, conn, lists, options } = *src;
    let id = job.id;
    let (j, now) = (job.clone(), super::now());
    let root = dbq(env, user, move |c| fdb::tx(c, |c| super::ensure_roots(c, &j, false, now).map(|r| r.0)).map_err(|e| format!("{e:?}"))).await?;
    // Documents an earlier version skipped for content outside the folder come now.
    let back = dbq(env, user, move |c| fdb::tx(c, |c| requeue_elsewhere(c, id, root, now)).map_err(|e| format!("{e:?}"))).await?;
    if back > 0 {
        tracing::info!(job = id, documents = back, "Files import: Paperless-ngx documents skipped for content elsewhere come into the folder now");
    }
    let mut sink = Sink::open(env, user).await?;
    let mut texts: Vec<(String, String)> = Vec::new();
    let ctx = Ctx { pl, conn, lists, options, job: id, root };
    loop {
        let batch = dbq(env, user, move |c| db::pending_files(c, id, BATCH)).await?;
        if batch.is_empty() {
            break;
        }
        for it in batch {
            if stopped(env, user, stop) || still_running(env, user, id).await? != Some(true) {
                sink.flush().await;
                crate::files::text::known_texts(user, std::mem::take(&mut texts)).await;
                return Ok(Outcome::Stopped);
            }
            match one(env, user, &mut sink, &ctx, &it).await {
                Ok(Some(t)) => texts.push(t),
                Ok(None) => {}
                Err(f) => {
                    sink.flush().await;
                    crate::files::text::known_texts(user, std::mem::take(&mut texts)).await;
                    return Err(f);
                }
            }
            if texts.len() >= TEXT_BATCH {
                sink.flush().await;
                crate::files::text::known_texts(user, std::mem::take(&mut texts)).await;
            }
            rs.throttles = 0;
            rs.failures = 0;
        }
    }
    sink.flush().await;
    crate::files::text::known_texts(user, texts).await;
    let now = super::now();
    dbq(env, user, move |c| db::set_state(c, id, db::state::DONE, now)).await?;
    let counts = dbq(env, user, move |c| db::counts(c, id)).await?;
    tracing::info!(job = id, imported = counts.done, skipped = counts.skipped, failed = counts.failed, "Files import: Paperless-ngx done");
    Ok(Outcome::Done)
}

/// The server, its lists and the user's choices, for one run.
#[derive(Clone, Copy)]
struct Source<'a> {
    pl: &'a api::Paperless,
    conn: &'a Conn,
    lists: &'a Lists,
    options: &'a PaperlessOptions,
}

struct Ctx<'a> {
    pl: &'a api::Paperless,
    conn: &'a Conn,
    lists: &'a Lists,
    options: &'a PaperlessOptions,
    job: i64,
    root: i64,
}

fn skipped(reason: &str) -> Settle {
    Settle { state: item::SKIPPED, reason: Some(reason.to_string()), ..Settle::default() }
}

async fn settle(env: &Env, user: &str, job: i64, item_id: &str, s: Settle) -> Result<(), Fail> {
    let (item_id, now) = (item_id.to_string(), super::now());
    dbq(env, user, move |c| settle_tx(c, job, &item_id, &s, now)).await
}

/// Settle an item; one brought (done) also keeps the name its file has
/// now, the name the import gave it. Paperless items have no checksum of
/// their own, so the ledger's `imported_md5` holds that name (empty for
/// files brought before it was kept; see [`still_given`]).
fn settle_tx(c: &Connection, job: i64, item_id: &str, s: &Settle, now: i64) -> Result<(), String> {
    db::settle(c, job, item_id, s, now)?;
    if s.state == item::DONE {
        c.execute(
            "UPDATE files_import_items SET imported_md5 = (SELECT name FROM files WHERE id = local_id) WHERE job_id = ?1 AND item_id = ?2 AND local_id IS NOT NULL",
            rusqlite::params![job, item_id],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}


/// The live files that have these bytes in any of their versions (an
/// earlier import's original under its archive copy counts too), by where
/// they are: one inside the target folder `root` (its folders included),
/// and else one elsewhere in Files.
#[derive(Debug, Default, PartialEq)]
struct Twins {
    inside: Option<i64>,
    elsewhere: Option<i64>,
}

fn twins(c: &Connection, sha: &str, root: i64) -> Result<Twins, FilesError> {
    let mut st = c.prepare(
        "SELECT DISTINCT f.id FROM file_versions v JOIN files f ON f.id = v.file_id
         WHERE v.sha256 = ?1 AND f.kind = 'file' AND f.trashed_at IS NULL ORDER BY f.id LIMIT 100",
    )?;
    let ids: Vec<i64> = st.query_map([sha], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let mut out = Twins::default();
    for id in ids {
        if fdb::path_of(c, id)?.iter().any(|f| f.id == root) {
            out.inside = Some(id);
            return Ok(out);
        }
        out.elsewhere = out.elsewhere.or(Some(id));
    }
    Ok(out)
}

/// The ledger's mark of a document skipped because its content was a file
/// in the target folder already (filled in from it). A skip without it
/// is an earlier version's, which also skipped content found elsewhere.
const FILLED: &str = "filled";

/// Documents an earlier run skipped as duplicates of a file outside the
/// target folder `root` (or of one gone since), back to pending: they now
/// come into the target as files of their own. Those skipped for a file in
/// the target ([`FILLED`]) stay as they are.
fn requeue_elsewhere(c: &Connection, job: i64, root: i64, now: i64) -> Result<usize, FilesError> {
    let mut st = c.prepare(
        "SELECT item_id, local_id FROM files_import_items
         WHERE job_id = ?1 AND kind = 'file' AND state = 'skipped' AND reason = ?2 AND imported_modified IS NULL",
    )?;
    let old: Vec<(String, Option<i64>)> = st.query_map(rusqlite::params![job, super::DUPLICATE], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut n = 0;
    for (item_id, local) in old {
        let inside = match local {
            Some(id) => match fdb::get_live(c, id) {
                Ok(_) => fdb::path_of(c, id)?.iter().any(|f| f.id == root),
                Err(FilesError::Db(e)) => return Err(FilesError::Db(e)),
                Err(_) => false,
            },
            None => false,
        };
        if inside {
            continue;
        }
        n += c.execute(
            "UPDATE files_import_items SET state = 'pending', reason = NULL, local_id = NULL, tries = 0, updated_at = ?3 WHERE job_id = ?1 AND item_id = ?2",
            rusqlite::params![job, item_id, now],
        )?;
    }
    Ok(n)
}

/// A failed try at a document: tried again at the next runs, then failed.
async fn failed_try(env: &Env, user: &str, job: i64, item_id: &str, f: Fail) -> Result<(), Fail> {
    let iid = item_id.to_string();
    let tries = dbq(env, user, move |c| db::add_try(c, job, &iid)).await?;
    if tries >= MAX_TRIES {
        return settle(env, user, job, item_id, Settle { state: item::FAILED, reason: Some(super::short(&f.message)), ..Settle::default() }).await;
    }
    Err(f)
}

/// What a document's metadata did here: (report additions).
#[derive(Default)]
struct Applied {
    asn_conflict: Option<PaperlessAsnConflict>,
    skipped: Vec<PaperlessSkippedValue>,
    notes: u64,
}

/// Set a document's fields, tags and notes on file `fid` (in the write's transaction).
fn apply_doc(c: &Connection, fid: i64, doc: &Value, notes: &[Value], lists: &Lists, mark: bool, now: i64) -> Result<Applied, FilesError> {
    let title = text_of(&doc["title"]);
    let mut out = Applied::default();
    let mut skipped_values: Vec<PaperlessSkippedValue> = Vec::new();
    let mut skip = |field: &str, why: String| skipped_values.push(PaperlessSkippedValue { title: title.clone(), field: field.to_string(), why });
    let db_err = |e: DocError| match e {
        DocError::Db(e) => Err(FilesError::Db(e)),
        other => Ok(other),
    };
    // Date, correspondent, type.
    let mut change = DocChange { date: created_date(&doc["created"]).map(Some), ..DocChange::default() };
    if let Some(name) = id_of(&doc["correspondent"]).and_then(|i| lists.correspondents.get(&i)).map(|n| n.name.clone()) {
        match ds::find_or_add(c, List::Correspondents, &name, now) {
            Ok(id) => change.correspondent_id = Some(Some(id)),
            Err(e) => skip("correspondent", format!("{:?}", db_err(e)?)),
        }
    }
    if let Some(name) = id_of(&doc["document_type"]).and_then(|i| lists.types.get(&i)).map(|n| n.name.clone()) {
        match ds::find_or_add(c, List::Types, &name, now) {
            Ok(id) => change.type_id = Some(Some(id)),
            Err(e) => skip("document_type", format!("{:?}", db_err(e)?)),
        }
    }
    if let Err(e) = ds::apply(c, fid, &change, now) {
        skip("document", format!("{:?}", db_err(e)?));
    }
    // ASN: the first to have it keeps it.
    if let Some(asn) = doc["archive_serial_number"].as_i64() {
        match ds::apply(c, fid, &DocChange { asn: Some(Some(asn)), ..DocChange::default() }, now) {
            Ok(()) => {}
            Err(DocError::AsnTaken(other)) => out.asn_conflict = Some(PaperlessAsnConflict { asn, title: title.clone(), other }),
            Err(e) => skip("asn", format!("{:?}", db_err(e)?)),
        }
    }
    // Custom fields.
    for cf in doc["custom_fields"].as_array().into_iter().flatten() {
        let Some(f) = id_of(&cf["field"]).and_then(|i| lists.fields.get(&i)) else { continue };
        let Ok(kind) = field_kind(&f.data_type) else { continue };
        let Some(value) = field_value(f, &cf["value"]) else { continue };
        let def = match ds::field_by_name(c, &f.name) {
            Ok(Some(d)) if d.kind == kind => d,
            Ok(_) => continue,
            Err(e) => {
                db_err(e)?;
                continue;
            }
        };
        // Text longer than a field takes: a note instead.
        if kind == "string" && value.chars().count() > ds::MAX_TEXT {
            let body: String = format!("{}:\n{value}", f.name).chars().take(ds::MAX_NOTE).collect();
            if let Err(e) = ds::add_note(c, fid, &body, "import", now) {
                skip(&f.name, format!("{:?}", db_err(e)?));
            }
            continue;
        }
        let change = DocChange { fields: Some(vec![DocFieldChange { field_id: def.id, value: Some(value.clone()), currency: None }]), ..DocChange::default() };
        if let Err(e) = ds::apply(c, fid, &change, now) {
            let why = match db_err(e)? {
                DocError::Invalid(w) => w,
                other => format!("{other:?}"),
            };
            skip(&f.name, why);
        }
    }
    // Tags (made when missing, as at the start).
    for t in doc["tags"].as_array().into_iter().flatten() {
        let Some(tag) = id_of(t).and_then(|i| lists.tags.get(&i)) else { continue };
        let made = crate::db::tags::ensure_tag_named(c, &tag.name, tag.color.as_deref().unwrap_or(crate::tag_keywords::DEFAULT_TAG_COLOR)).map_err(FilesError::Db)?;
        fdb::set_tag(c, fid, &made.0.id, true)?;
    }
    // Notes: who wrote them and when, in the text (Paperless' users are not Rave's).
    for n in notes {
        let body = text_of(&n["note"]);
        if body.is_empty() {
            continue;
        }
        let user = &n["user"];
        let who = match user {
            Value::Object(_) => {
                let full = format!("{} {}", text_of(&user["first_name"]), text_of(&user["last_name"])).trim().to_string();
                if full.is_empty() { text_of(&user["username"]) } else { full }
            }
            _ => String::new(),
        };
        let at = epoch(&n["created"]);
        let when = at.and_then(|t| chrono::DateTime::from_timestamp(t, 0)).map(|d| d.format("%Y-%m-%d %H:%M UTC").to_string()).unwrap_or_default();
        let sig = match (who.is_empty(), when.is_empty()) {
            (false, false) => format!("{who}, {when}"),
            (false, true) => who,
            (true, false) => when,
            (true, true) => String::new(),
        };
        let text = if sig.is_empty() { format!("{body}\n\n(Paperless-ngx)") } else { format!("{body}\n\n({sig}, Paperless-ngx)") };
        let text: String = text.chars().take(ds::MAX_NOTE).collect();
        match ds::add_note(c, fid, &text, "import", at.unwrap_or(now)) {
            Ok(_) => out.notes += 1,
            Err(e) => skip("note", format!("{:?}", db_err(e)?)),
        }
    }
    // Paperless classified it: with its text, Rave's date reading and rules
    // leave it be; without (nothing read there), they run once when Rave
    // reads text from it (OCR), as for any file processed without text.
    if mark {
        let has_text = doc["content"].as_str().is_some_and(|t| !t.trim().is_empty());
        let marked = if has_text { ds::mark_processed(c, fid, now) } else { ds::mark_processed_without_text(c, fid, now) };
        if let Err(e) = marked {
            db_err(e)?;
        }
    }
    out.skipped = skipped_values;
    Ok(out)
}

/// A document's fields on a file that was here already (its content is the
/// document's original): only what the file has no value for is set (date,
/// correspondent, type, ASN, each custom field, notes when it has none);
/// tags are added. Whether Rave's rules ran on it stays as it was.
fn fill_doc(c: &Connection, fid: i64, doc: &Value, notes: &[Value], lists: &Lists, now: i64) -> Result<Applied, FilesError> {
    let have = match ds::document(c, fid) {
        Ok(d) => d,
        Err(DocError::Db(e)) => return Err(FilesError::Db(e)),
        Err(_) => return Ok(Applied::default()),
    };
    let mut doc = doc.clone();
    let s = &have.summary;
    if s.date.is_some() {
        doc["created"] = Value::Null;
    }
    if s.correspondent.is_some() {
        doc["correspondent"] = Value::Null;
    }
    if s.doc_type.is_some() {
        doc["document_type"] = Value::Null;
    }
    if s.asn.is_some() {
        doc["archive_serial_number"] = Value::Null;
    }
    let set: HashSet<String> = have.fields.iter().filter(|f| !f.value.trim().is_empty()).map(|f| f.name.to_lowercase()).collect();
    if let Some(cfs) = doc["custom_fields"].as_array().cloned() {
        let keep: Vec<Value> =
            cfs.into_iter().filter(|cf| id_of(&cf["field"]).and_then(|i| lists.fields.get(&i)).is_none_or(|f| !set.contains(&f.name.to_lowercase()))).collect();
        doc["custom_fields"] = Value::Array(keep);
    }
    let notes: &[Value] = if have.notes.is_empty() { notes } else { &[] };
    apply_doc(c, fid, &doc, notes, lists, false, now)
}

fn note_applied(c: &Connection, job: i64, a: Applied) -> Result<(), FilesError> {
    if a.asn_conflict.is_none() && a.skipped.is_empty() && a.notes == 0 {
        return Ok(());
    }
    update_report(c, job, |r| {
        if let Some(x) = a.asn_conflict {
            push_capped(&mut r.asn_conflicts, x);
        }
        for s in a.skipped {
            push_capped(&mut r.values_skipped, s);
        }
        r.notes += a.notes;
    })
    .map_err(FilesError::Db)
}

/// One document: its original (and archive copy), its fields. Returns the
/// text to record for the file's current content.
async fn one(env: &Env, user: &str, sink: &mut Sink<'_>, ctx: &Ctx<'_>, it: &db::Item) -> Result<Option<(String, String)>, Fail> {
    let job = ctx.job;
    let Some(doc_id) = it.item_id.strip_prefix("doc:").and_then(|s| s.parse::<i64>().ok()) else {
        settle(env, user, job, &it.item_id, skipped("unsupported")).await?;
        return Ok(None);
    };
    // The original came in an earlier run, its archive copy did not.
    let resumed = it.imported_modified.as_deref() == Some(ORIGINAL_ONLY) && it.local_id.is_some();
    let doc = match ctx.pl.document(ctx.conn, doc_id).await {
        Ok(d) => d,
        // Gone at Paperless: an original brought already stays brought.
        Err(ApiError::NotFound) if resumed => {
            let s = Settle { state: item::DONE, reason: None, local_id: None, local_version_id: None, imported: Some((None, None)), bytes: 0 };
            settle(env, user, job, &it.item_id, s).await?;
            return Ok(None);
        }
        Err(ApiError::NotFound) => {
            settle(env, user, job, &it.item_id, skipped("gone")).await?;
            return Ok(None);
        }
        Err(e) => {
            let f = e.fail();
            return if f.kind == super::FailKind::Transient { failed_try(env, user, job, &it.item_id, f).await.map(|_| None) } else { Err(f) };
        }
    };
    let title = text_of(&doc["title"]);
    let content = doc["content"].as_str().unwrap_or_default().to_string();
    let has_archive = match doc.get("archived_file_name") {
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => false,
        None => ctx.pl.metadata(ctx.conn, doc_id).await.ok().and_then(|m| m["has_archive_version"].as_bool()).unwrap_or(false),
    };
    let want_archive = ctx.options.archive_current && has_archive;
    let modified_at = epoch(&doc["modified"]);

    // The file, the original's version and its bytes' sha.
    let (fid, version, original_sha) = if resumed {
        let (lid, lver) = (it.local_id.unwrap_or_default(), it.local_version_id);
        let live = dbq(env, user, move |c| {
            let Ok(f) = fdb::get_live(c, lid) else { return Ok(None) };
            let sha: Option<String> =
                c.query_row("SELECT sha256 FROM file_versions WHERE id = ?1", [f.current_version_id], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
            Ok(Some((f, sha.unwrap_or_default())))
        })
        .await?;
        match live {
            Some((f, sha)) if lver.is_none() || f.current_version_id == lver => (f.id, f.current_version_id.unwrap_or_default(), sha),
            // Changed here since: kept as it is, without the archive copy.
            Some((f, _)) => {
                let s = Settle { state: item::DONE, reason: None, local_id: Some(f.id), local_version_id: None, imported: Some((None, None)), bytes: 0 };
                settle(env, user, job, &it.item_id, s).await?;
                return Ok(None);
            }
            None => {
                settle(env, user, job, &it.item_id, skipped("removed_here")).await?;
                return Ok(None);
            }
        }
    } else {
        // Notes: with the document (newer servers), else asked for.
        let notes: Vec<Value> = match doc.get("notes") {
            Some(Value::Array(a)) if a.iter().all(|n| n.is_object()) => a.clone(),
            _ => match ctx.pl.notes(ctx.conn, doc_id).await {
                Ok(n) => n,
                Err(ApiError::NotFound | ApiError::Forbidden) => Vec::new(),
                Err(e) => return Err(e.fail()),
            },
        };
        let resp = match ctx.pl.download(ctx.conn, doc_id, true).await {
            Ok(r) => r,
            Err(ApiError::NotFound) => {
                settle(env, user, job, &it.item_id, skipped("cannot_download")).await?;
                return Ok(None);
            }
            Err(e) => {
                let f = e.fail();
                return if f.kind == super::FailKind::Transient { failed_try(env, user, job, &it.item_id, f).await.map(|_| None) } else { Err(f) };
            }
        };
        let sent = api::content_type(&resp).unwrap_or_default();
        let dn = DocName::of(&doc, ctx.lists, &sent);
        let mime = crate::files::kinds::mime_for(&dn.candidates(NameScheme::Title)[0], Some(&sent));
        let scheme = ctx.options.names;
        let type_name = id_of(&doc["document_type"]).and_then(|i| ctx.lists.types.get(&i)).map(|t| t.name.clone()).filter(|_| ctx.options.per_type);
        let (lists, root, quota, iid) = (ctx.lists.clone(), ctx.root, sink.quota, it.item_id.clone());
        let doc2 = doc.clone();
        let written = sink
            .write(api::body_stream(resp, api::DOWNLOAD_TIMEOUT), mime, format!("paperless:{doc_id}"), move |c, content| {
                let now = super::now();
                let found = twins(c, &content.sha256, root)?;
                if let Some(existing) = found.inside {
                    // Already in the target folder: what it lacks of the document's fields is filled in.
                    let applied = fill_doc(c, existing, &doc2, &notes, &lists, now)?;
                    note_applied(c, job, applied)?;
                    update_report(c, job, |r| r.matched_existing += 1).map_err(FilesError::Db)?;
                    let s = Settle { local_id: Some(existing), imported: Some((Some(FILLED.into()), None)), ..skipped(super::DUPLICATE) };
                    db::settle(c, job, &iid, &s, now).map_err(FilesError::Db)?;
                    return Ok(None);
                }
                let parent = match &type_name {
                    Some(t) => super::folder_at(c, Some(root), t, now)?,
                    None => root,
                };
                // Content elsewhere in Files: a file of its own here all the
                // same, on the same stored bytes (no more space: the blob is
                // known, so it is counted once); the file elsewhere is left be.
                let name = pick_name(c, Some(parent), &dn.candidates(scheme), None)?;
                let (f, _) = fdb::add_file(c, Some(parent), &name, content, OnExisting::Rename, quota, now)?;
                let applied = apply_doc(c, f.id, &doc2, &notes, &lists, true, now)?;
                note_applied(c, job, applied)?;
                super::keep_modified(c, f.id, modified_at)?;
                let bytes = if let Some(other) = found.elsewhere {
                    let o = fdb::get(c, other)?;
                    let folder = match o.parent_id {
                        Some(p) => fdb::path_of(c, p)?.iter().map(|x| x.name.as_str()).collect::<Vec<_>>().join("/"),
                        None => String::new(),
                    };
                    let entry = PaperlessElsewhere { title: text_of(&doc2["title"]), file_id: f.id, other_id: o.id, other_name: o.name, other_folder_id: o.parent_id, other_folder: folder };
                    update_report(c, job, |r| {
                        r.also_elsewhere += 1;
                        push_capped(&mut r.elsewhere, entry);
                    })
                    .map_err(FilesError::Db)?;
                    0
                } else {
                    content.size
                };
                let v = f.current_version_id;
                let s = if want_archive {
                    // The archive copy next; the ledger knows the original is in.
                    Settle { state: item::PENDING, reason: None, local_id: Some(f.id), local_version_id: v, imported: Some((Some(ORIGINAL_ONLY.into()), None)), bytes }
                } else {
                    Settle { state: item::DONE, reason: None, local_id: Some(f.id), local_version_id: v, imported: Some((None, None)), bytes }
                };
                settle_tx(c, job, &iid, &s, now).map_err(FilesError::Db)?;
                Ok(Some((f.parent_id, f.id, v.unwrap_or_default(), content.sha256.clone())))
            })
            .await;
        match written {
            Ok(Wrote::Ok(Some((parent, fid, v, sha)))) => {
                sink.touched(parent, fid).await;
                if !want_archive {
                    return Ok(index_text(sha, &content));
                }
                (fid, v, sha)
            }
            Ok(Wrote::Ok(None)) => return Ok(None),
            Ok(Wrote::TooLarge) => {
                settle(env, user, job, &it.item_id, skipped("too_large")).await?;
                return Ok(None);
            }
            Ok(Wrote::Refused(e)) => {
                settle(env, user, job, &it.item_id, Settle { state: item::FAILED, reason: Some(super::short(&format!("{e:?}"))), ..Settle::default() }).await?;
                return Ok(None);
            }
            Err(f) if f.kind == super::FailKind::Transient && f.code == codes::FAILED => return failed_try(env, user, job, &it.item_id, f).await.map(|_| None),
            Err(f) => return Err(f),
        }
    };

    // The archive copy as the current version, the original pinned before it.
    let done = move |bytes: u64, v: Option<i64>| Settle { state: item::DONE, reason: None, local_id: Some(fid), local_version_id: v, imported: Some((None, None)), bytes };
    // Without it, Paperless' text is the original's.
    if !want_archive {
        settle(env, user, job, &it.item_id, done(0, None)).await?;
        return Ok(index_text(original_sha, &content));
    }
    let resp = match ctx.pl.download(ctx.conn, doc_id, false).await {
        Ok(r) => r,
        Err(ApiError::NotFound) => {
            settle(env, user, job, &it.item_id, done(0, None)).await?;
            return Ok(index_text(original_sha, &content));
        }
        Err(e) => {
            let f = e.fail();
            return if f.kind == super::FailKind::Transient { failed_try(env, user, job, &it.item_id, f).await.map(|_| None) } else { Err(f) };
        }
    };
    let (quota, iid) = (sink.quota, it.item_id.clone());
    let name_now = dbq(env, user, move |c| fdb::get(c, fid).map(|f| f.name).map_err(|e| format!("{e:?}"))).await?;
    // A picture's name ends in .pdf with the searchable copy: named by the
    // chosen way again rather than numbered when that name is taken.
    let pdf_name = DocName { ext: Some("pdf".into()), ..DocName::of(&doc, ctx.lists, "") };
    let scheme = ctx.options.names;
    let written = sink
        .write(api::body_stream(resp, api::DOWNLOAD_TIMEOUT), "application/pdf".into(), String::new(), move |c, content| {
            let now = super::now();
            let cand = crate::files::searchable::Candidate { id: fid, name: name_now.clone(), version };
            let f = crate::files::searchable::record(c, &cand, &content.sha256, content.size, quota, now)?;
            let v = match &f {
                Some(f) => {
                    if f.name != name_now && !pdf_name.fits(scheme, &f.name) {
                        let better = pick_name(c, f.parent_id, &pdf_name.candidates(scheme), Some(f.id))?;
                        if better != f.name {
                            fdb::rename_move(c, f.id, Some(&better), None, now)?;
                        }
                    }
                    // Paperless' time of change, not the import's.
                    super::keep_modified(c, f.id, modified_at)?;
                    f.current_version_id
                }
                None => None,
            };
            let s = Settle { state: item::DONE, reason: None, local_id: Some(fid), local_version_id: v, imported: Some((None, None)), bytes: if f.is_some() { content.size } else { 0 } };
            settle_tx(c, job, &iid, &s, now).map_err(FilesError::Db)?;
            Ok(f.map(|f| (f.parent_id, content.sha256.clone())))
        })
        .await;
    match written {
        Ok(Wrote::Ok(Some((parent, sha)))) => {
            sink.touched(parent, fid).await;
            Ok(index_text(sha, &content))
        }
        Ok(Wrote::Ok(None)) => Ok(None),
        Ok(Wrote::TooLarge) => {
            let (t2, now) = (title.clone(), super::now());
            dbq(env, user, move |c| {
                update_report(c, job, |r| push_capped(&mut r.archive_skipped, t2))?;
                settle_tx(c, job, &it_id(doc_id), &done(0, None), now)
            })
            .await?;
            Ok(index_text(original_sha, &content))
        }
        Ok(Wrote::Refused(e)) => {
            settle(env, user, job, &it.item_id, Settle { state: item::FAILED, reason: Some(super::short(&format!("{e:?}"))), ..Settle::default() }).await?;
            Ok(None)
        }
        Err(f) if f.kind == super::FailKind::Transient && f.code == codes::FAILED => failed_try(env, user, job, &it.item_id, f).await.map(|_| None),
        Err(f) => Err(f),
    }
}

/// Paperless' text for the Files index of the content `sha` (`None`: it
/// has none), cut to what the index keeps so that a batch of them does
/// not hold whole books.
pub fn index_text(sha: String, content: &str) -> Option<(String, String)> {
    (!content.trim().is_empty()).then(|| (sha, crate::search::mime::truncate_text(content, crate::search::files::MAX_TEXT)))
}

fn it_id(doc: i64) -> String {
    format!("doc:{doc}")
}

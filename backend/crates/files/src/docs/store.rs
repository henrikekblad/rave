//! The document fields' rows (migration V158): the user's lists of
//! document types, correspondents and custom field definitions, and each
//! file's date, correspondent, type, ASN, custom field values and notes.
//! Every change is checked here (names, values by their field's kind), so
//! the web, agents and rules get the same answers.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::db::FilesError;

#[derive(Debug, PartialEq)]
pub enum DocError {
    NotFound,
    /// A name already used: the name.
    Taken(String),
    /// The ASN is another file's: its name.
    AsnTaken(String),
    /// A value that cannot be used: why.
    Invalid(String),
    /// A rule's regular expression cannot be used: [`RegexWhy`].
    Regex(RegexWhy),
    /// The database failed (or its data does not read).
    Db(rave_db::DbError),
}

/// Why a rule's regular expression cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegexWhy {
    /// Not a regular expression Rave reads, or too large.
    Invalid,
    /// *Set field from text*: it has no capture group (`(...)`) for the value.
    NoGroup,
}

impl From<rusqlite::Error> for DocError {
    fn from(e: rusqlite::Error) -> Self {
        DocError::Db(e.into())
    }
}

impl From<rave_db::DbError> for DocError {
    fn from(e: rave_db::DbError) -> Self {
        DocError::Db(e)
    }
}

impl From<FilesError> for DocError {
    fn from(e: FilesError) -> Self {
        match e {
            FilesError::NotFound | FilesError::Trashed => DocError::NotFound,
            FilesError::Db(e) => DocError::Db(e),
            other => DocError::Invalid(format!("{other:?}")),
        }
    }
}

pub type R<T> = Result<T, DocError>;

/// Longest name of a type, correspondent or field.
pub const MAX_NAME: usize = 128;
/// Longest text value, and note.
pub const MAX_TEXT: usize = 2000;
pub const MAX_NOTE: usize = 10_000;
/// Most of each list per user.
pub const MAX_TYPES: i64 = 500;
pub const MAX_CORRESPONDENTS: i64 = 5000;
pub const MAX_FIELDS: i64 = 100;
pub const MAX_OPTIONS: usize = 100;
pub const MAX_NOTES: i64 = 500;

pub const KINDS: &[&str] = &["string", "number", "monetary", "date", "boolean", "url", "select"];

/// A document type.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct DocType {
    pub id: i64,
    pub name: String,
    /// Files that have it.
    pub count: i64,
}

/// A correspondent.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct DocCorrespondent {
    pub id: i64,
    pub name: String,
    pub count: i64,
}

/// A custom field's definition.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct DocFieldDef {
    pub id: i64,
    pub name: String,
    /// `string`, `number`, `monetary`, `date`, `boolean`, `url`, `select`.
    pub kind: String,
    /// `select`: the options.
    pub options: Vec<String>,
    /// `monetary`: the currency of new values (e.g. `SEK`); may be empty.
    pub currency: String,
    pub count: i64,
}

/// The user's lists (Settings → Files → Document fields).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct DocLists {
    pub types: Vec<DocType>,
    pub correspondents: Vec<DocCorrespondent>,
    pub fields: Vec<DocFieldDef>,
}

/// A file's document fields as lists show them (`FileEntry.document`).
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct DocSummary {
    /// The document date, `YYYY-MM-DD`.
    pub date: Option<String>,
    /// The date was read from the text (not set by hand).
    pub date_auto: bool,
    pub correspondent_id: Option<i64>,
    pub correspondent: Option<String>,
    pub type_id: Option<i64>,
    pub doc_type: Option<String>,
    /// Archive serial number.
    pub asn: Option<i64>,
}

impl DocSummary {
    pub fn is_empty(&self) -> bool {
        self.date.is_none() && self.correspondent_id.is_none() && self.type_id.is_none() && self.asn.is_none()
    }
}

/// A custom field's value on a file.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct DocFieldValue {
    pub field_id: i64,
    pub name: String,
    pub kind: String,
    /// As text: decimals for number and monetary (`1250.50`), `YYYY-MM-DD`,
    /// `true`/`false`, the option of a select.
    pub value: String,
    /// `monetary`: its currency (may be empty).
    pub currency: String,
}

/// A note on a file.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct DocNote {
    pub id: i64,
    pub body: String,
    /// The user's address, `mcp:<token>` or `import`.
    pub author: String,
    pub created_at: i64,
}

/// Everything of a file's document fields (`GET /api/files/{id}/document`).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct FileDocument {
    pub file_id: i64,
    #[serde(flatten)]
    #[cfg_attr(feature = "ts-export", ts(flatten))]
    pub summary: DocSummary,
    pub fields: Vec<DocFieldValue>,
    pub notes: Vec<DocNote>,
    /// Fields that hold what was read from the file (its payment details),
    /// not set by hand: *Read payment details* may replace them.
    pub payment_auto: Vec<i64>,
}

// ---------------------------------------------------------------------------
// Names
// ---------------------------------------------------------------------------

/// A name as kept (trimmed, inner runs of spaces one), or why not.
pub fn clean_name(name: &str) -> R<String> {
    let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err(DocError::Invalid("Give a name".into()));
    }
    if name.chars().count() > MAX_NAME {
        return Err(DocError::Invalid(format!("At most {MAX_NAME} characters")));
    }
    if name.chars().any(char::is_control) {
        return Err(DocError::Invalid("No control characters".into()));
    }
    Ok(name)
}

pub fn name_key(name: &str) -> String {
    name.to_lowercase()
}

fn is_unique_violation(e: &rusqlite::Error) -> bool {
    matches!(e, rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::ConstraintViolation)
}

/// The tables a list lives in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum List {
    Types,
    Correspondents,
}

impl List {
    fn table(self) -> &'static str {
        match self {
            List::Types => "doc_types",
            List::Correspondents => "doc_correspondents",
        }
    }

    fn column(self) -> &'static str {
        match self {
            List::Types => "type_id",
            List::Correspondents => "correspondent_id",
        }
    }

    fn max(self) -> i64 {
        match self {
            List::Types => MAX_TYPES,
            List::Correspondents => MAX_CORRESPONDENTS,
        }
    }
}

// ---------------------------------------------------------------------------
// Lists
// ---------------------------------------------------------------------------

fn named(conn: &Connection, list: List) -> R<Vec<(i64, String, i64)>> {
    let sql = format!(
        "SELECT t.id, t.name, (SELECT COUNT(*) FROM file_documents d JOIN files f ON f.id = d.file_id WHERE d.{} = t.id AND f.trashed_at IS NULL)
         FROM {} t ORDER BY t.name_key",
        list.column(),
        list.table()
    );
    let mut st = conn.prepare(&sql)?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn types(conn: &Connection) -> R<Vec<DocType>> {
    Ok(named(conn, List::Types)?.into_iter().map(|(id, name, count)| DocType { id, name, count }).collect())
}

pub fn correspondents(conn: &Connection) -> R<Vec<DocCorrespondent>> {
    Ok(named(conn, List::Correspondents)?.into_iter().map(|(id, name, count)| DocCorrespondent { id, name, count }).collect())
}

pub fn lists(conn: &Connection) -> R<DocLists> {
    Ok(DocLists { types: types(conn)?, correspondents: correspondents(conn)?, fields: field_defs(conn)? })
}

/// A new type or correspondent; `Taken` when the name is used.
pub fn add_named(conn: &Connection, list: List, name: &str, now: i64) -> R<i64> {
    let name = clean_name(name)?;
    let n: i64 = conn.query_row(&format!("SELECT COUNT(*) FROM {}", list.table()), [], |r| r.get(0))?;
    if n >= list.max() {
        return Err(DocError::Invalid(format!("At most {} of these", list.max())));
    }
    let sql = format!("INSERT INTO {} (name, name_key, created_at) VALUES (?1, ?2, ?3)", list.table());
    match conn.execute(&sql, params![name, name_key(&name), now]) {
        Ok(_) => Ok(conn.last_insert_rowid()),
        Err(e) if is_unique_violation(&e) => Err(DocError::Taken(name)),
        Err(e) => Err(e.into()),
    }
}

/// The id of the type or correspondent called `name` (any case), made when
/// there is none.
pub fn find_or_add(conn: &Connection, list: List, name: &str, now: i64) -> R<i64> {
    let name = clean_name(name)?;
    let found: Option<i64> =
        conn.query_row(&format!("SELECT id FROM {} WHERE name_key = ?1", list.table()), [name_key(&name)], |r| r.get(0)).optional()?;
    match found {
        Some(id) => Ok(id),
        None => add_named(conn, list, &name, now),
    }
}

/// The id of the type or correspondent called `name` (any case), if any.
pub fn find_named(conn: &Connection, list: List, name: &str) -> R<Option<i64>> {
    Ok(conn.query_row(&format!("SELECT id FROM {} WHERE name_key = ?1", list.table()), [name_key(name.trim())], |r| r.get(0)).optional()?)
}

pub fn exists(conn: &Connection, list: List, id: i64) -> R<bool> {
    Ok(conn.query_row(&format!("SELECT EXISTS (SELECT 1 FROM {} WHERE id = ?1)", list.table()), [id], |r| r.get(0))?)
}

pub fn rename_named(conn: &Connection, list: List, id: i64, name: &str) -> R<()> {
    let name = clean_name(name)?;
    match conn.execute(&format!("UPDATE {} SET name = ?2, name_key = ?3 WHERE id = ?1", list.table()), params![id, name, name_key(&name)]) {
        Ok(0) => Err(DocError::NotFound),
        Ok(_) => Ok(()),
        Err(e) if is_unique_violation(&e) => Err(DocError::Taken(name)),
        Err(e) => Err(e.into()),
    }
}

/// Delete a type or correspondent; the files that had it keep the rest.
pub fn delete_named(conn: &Connection, list: List, id: i64) -> R<()> {
    // Not through the foreign key: older SQLite builds leave it to us.
    conn.execute(&format!("UPDATE file_documents SET {} = NULL WHERE {} = ?1", list.column(), list.column()), [id])?;
    match conn.execute(&format!("DELETE FROM {} WHERE id = ?1", list.table()), [id])? {
        0 => Err(DocError::NotFound),
        _ => Ok(()),
    }
}

// ---------------------------------------------------------------------------
// Custom field definitions
// ---------------------------------------------------------------------------

pub fn field_defs(conn: &Connection) -> R<Vec<DocFieldDef>> {
    let mut st = conn.prepare(
        "SELECT d.id, d.name, d.kind, d.options, d.currency,
                (SELECT COUNT(*) FROM file_field_values v JOIN files f ON f.id = v.file_id WHERE v.field_id = d.id AND f.trashed_at IS NULL)
         FROM doc_field_defs d ORDER BY d.position, d.name_key",
    )?;
    let rows = st
        .query_map([], |r| {
            let options: String = r.get(3)?;
            Ok(DocFieldDef {
                id: r.get(0)?,
                name: r.get(1)?,
                kind: r.get(2)?,
                options: serde_json::from_str(&options).unwrap_or_default(),
                currency: r.get(4)?,
                count: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn field_def(conn: &Connection, id: i64) -> R<DocFieldDef> {
    field_defs(conn)?.into_iter().find(|d| d.id == id).ok_or(DocError::NotFound)
}

/// The field called `name` (any case), if any.
pub fn field_by_name(conn: &Connection, name: &str) -> R<Option<DocFieldDef>> {
    let key = name_key(name.trim());
    Ok(field_defs(conn)?.into_iter().find(|d| name_key(&d.name) == key))
}

fn clean_options(kind: &str, options: &[String]) -> R<Vec<String>> {
    if kind != "select" {
        return Ok(Vec::new());
    }
    let mut out: Vec<String> = Vec::new();
    for o in options {
        let o = clean_name(o).map_err(|_| DocError::Invalid("An option is empty or too long".into()))?;
        if !out.iter().any(|x| x.to_lowercase() == o.to_lowercase()) {
            out.push(o);
        }
    }
    if out.is_empty() {
        return Err(DocError::Invalid("A select field needs options".into()));
    }
    if out.len() > MAX_OPTIONS {
        return Err(DocError::Invalid(format!("At most {MAX_OPTIONS} options")));
    }
    Ok(out)
}

pub fn clean_currency(c: &str) -> R<String> {
    let c = c.trim().to_uppercase();
    if c.is_empty() || (c.len() == 3 && c.chars().all(|ch| ch.is_ascii_uppercase())) {
        Ok(c)
    } else {
        Err(DocError::Invalid("A currency is three letters (SEK, EUR, USD)".into()))
    }
}

/// A new custom field.
pub fn add_field(conn: &Connection, name: &str, kind: &str, options: &[String], currency: &str, now: i64) -> R<i64> {
    let name = clean_name(name)?;
    if !KINDS.contains(&kind) {
        return Err(DocError::Invalid(format!("The kind is one of {}", KINDS.join(", "))));
    }
    let options = clean_options(kind, options)?;
    let currency = if kind == "monetary" { clean_currency(currency)? } else { String::new() };
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM doc_field_defs", [], |r| r.get(0))?;
    if n >= MAX_FIELDS {
        return Err(DocError::Invalid(format!("At most {MAX_FIELDS} fields")));
    }
    let position: i64 = conn.query_row("SELECT COALESCE(MAX(position), 0) + 1 FROM doc_field_defs", [], |r| r.get(0))?;
    let options_json = serde_json::to_string(&options).unwrap_or_else(|_| "[]".into());
    match conn.execute(
        "INSERT INTO doc_field_defs (name, name_key, kind, options, currency, position, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![name, name_key(&name), kind, options_json, currency, position, now],
    ) {
        Ok(_) => Ok(conn.last_insert_rowid()),
        Err(e) if is_unique_violation(&e) => Err(DocError::Taken(name)),
        Err(e) => Err(e.into()),
    }
}

/// Change a field's name, options or currency (its kind stays). An option
/// taken away is taken from the files that had it.
pub fn update_field(conn: &Connection, id: i64, name: Option<&str>, options: Option<&[String]>, currency: Option<&str>) -> R<()> {
    let def = field_def(conn, id)?;
    if let Some(name) = name {
        let name = clean_name(name)?;
        match conn.execute("UPDATE doc_field_defs SET name = ?2, name_key = ?3 WHERE id = ?1", params![id, name, name_key(&name)]) {
            Err(e) if is_unique_violation(&e) => return Err(DocError::Taken(name)),
            other => {
                other?;
            }
        }
    }
    if let Some(options) = options
        && def.kind == "select"
    {
        let options = clean_options("select", options)?;
        conn.execute("UPDATE doc_field_defs SET options = ?2 WHERE id = ?1", params![id, serde_json::to_string(&options).unwrap_or_default()])?;
        let mut st = conn.prepare("SELECT file_id, value FROM file_field_values WHERE field_id = ?1")?;
        let values: Vec<(i64, String)> = st.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        for (file, v) in values {
            match options.iter().find(|o| o.to_lowercase() == v.to_lowercase()) {
                None => {
                    conn.execute("DELETE FROM file_field_values WHERE file_id = ?1 AND field_id = ?2", params![file, id])?;
                }
                // An option written otherwise now (open → Open): the files follow,
                // or they would show none of the options.
                Some(o) if *o != v => {
                    conn.execute("UPDATE file_field_values SET value = ?3 WHERE file_id = ?1 AND field_id = ?2", params![file, id, o])?;
                }
                Some(_) => {}
            }
        }
    }
    if let Some(c) = currency
        && def.kind == "monetary"
    {
        conn.execute("UPDATE doc_field_defs SET currency = ?2 WHERE id = ?1", params![id, clean_currency(c)?])?;
    }
    Ok(())
}

/// Delete a field and its values.
pub fn delete_field(conn: &Connection, id: i64) -> R<()> {
    conn.execute("DELETE FROM file_field_values WHERE field_id = ?1", [id])?;
    match conn.execute("DELETE FROM doc_field_defs WHERE id = ?1", [id])? {
        0 => Err(DocError::NotFound),
        _ => Ok(()),
    }
}

// ---------------------------------------------------------------------------
// Values
// ---------------------------------------------------------------------------

/// A date as `YYYY-MM-DD`, or why not.
pub fn clean_date(s: &str) -> R<String> {
    chrono::NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d")
        .map(|d| d.format("%Y-%m-%d").to_string())
        .map_err(|_| DocError::Invalid("A date is YYYY-MM-DD".into()))
}

// A decimal number as written in Swedish or English (crates/doc-fields).
pub use rave_doc_fields::number::parse_decimal;

fn decimal_text(v: f64, monetary: bool) -> String {
    if monetary {
        format!("{v:.2}")
    } else {
        let s = format!("{v}");
        if s.contains('e') { format!("{v:.6}") } else { s }
    }
}

/// A monetary value: `1250.50`, `SEK 1250.50`, `1 250,50 kr`, `EUR12.50`
/// (Paperless' form): (amount, currency or empty).
pub fn parse_money(s: &str) -> Option<(f64, String)> {
    let s = s.trim();
    let mut currency = String::new();
    let letters: String = s.chars().filter(|c| c.is_alphabetic()).collect();
    let digits: String = s.chars().filter(|c| !c.is_alphabetic()).collect();
    match letters.to_uppercase().as_str() {
        "" => {}
        "KR" | "SEK" => currency = "SEK".into(),
        l if l.len() == 3 => currency = l.into(),
        _ => return None,
    }
    let digits = digits.trim().trim_start_matches(['$', '€', '£']).trim_end_matches(['$', '€', '£', ':', '-']).trim();
    if s.contains('€') {
        currency = "EUR".into();
    } else if s.contains('$') {
        currency = "USD".into();
    } else if s.contains('£') {
        currency = "GBP".into();
    }
    Some((parse_decimal(digits)?, currency))
}

/// A value checked against its field's kind: (text, number, currency).
pub fn clean_value(def: &DocFieldDef, value: &str, currency: Option<&str>) -> R<(String, Option<f64>, String)> {
    let v = value.trim();
    let bad = |why: &str| DocError::Invalid(format!("{}: {why}", def.name));
    match def.kind.as_str() {
        "string" => {
            if v.chars().count() > MAX_TEXT {
                return Err(bad(&format!("at most {MAX_TEXT} characters")));
            }
            Ok((v.to_string(), None, String::new()))
        }
        "number" => {
            let n = parse_decimal(v).ok_or_else(|| bad("not a number"))?;
            Ok((decimal_text(n, false), Some(n), String::new()))
        }
        "monetary" => {
            let (n, found) = parse_money(v).ok_or_else(|| bad("not an amount"))?;
            let c = match currency.map(clean_currency).transpose()? {
                Some(c) if !c.is_empty() => c,
                _ if !found.is_empty() => found,
                _ => def.currency.clone(),
            };
            Ok((decimal_text(n, true), Some(n), c))
        }
        "date" => Ok((clean_date(v).map_err(|_| bad("a date is YYYY-MM-DD"))?, None, String::new())),
        "boolean" => match v.to_lowercase().as_str() {
            "true" | "yes" | "ja" | "1" | "on" => Ok(("true".into(), None, String::new())),
            "false" | "no" | "nej" | "0" | "off" => Ok(("false".into(), None, String::new())),
            _ => Err(bad("true or false")),
        },
        "url" => {
            let ok = url::Url::parse(v).is_ok_and(|u| matches!(u.scheme(), "http" | "https" | "mailto" | "ftp")) && v.len() <= MAX_TEXT;
            if ok { Ok((v.to_string(), None, String::new())) } else { Err(bad("not a web address")) }
        }
        "select" => def
            .options
            .iter()
            .find(|o| o.to_lowercase() == v.to_lowercase())
            .map(|o| (o.clone(), None, String::new()))
            .ok_or_else(|| bad(&format!("one of {}", def.options.join(", ")))),
        _ => Err(bad("unknown kind")),
    }
}

// ---------------------------------------------------------------------------
// A file's fields
// ---------------------------------------------------------------------------

/// The summaries of these files (those with any field set).
pub fn summaries(conn: &Connection, ids: &[i64]) -> R<HashMap<i64, DocSummary>> {
    let mut out = HashMap::new();
    if ids.is_empty() {
        return Ok(out);
    }
    let mut st = conn.prepare_cached(
        "SELECT d.doc_date, d.date_auto, d.correspondent_id, c.name, d.type_id, t.name, d.asn FROM file_documents d
         LEFT JOIN doc_correspondents c ON c.id = d.correspondent_id LEFT JOIN doc_types t ON t.id = d.type_id
         WHERE d.file_id = ?1",
    )?;
    for id in ids {
        let s = st
            .query_row([id], |r| {
                Ok(DocSummary {
                    date: r.get(0)?,
                    date_auto: r.get(1)?,
                    correspondent_id: r.get(2)?,
                    correspondent: r.get(3)?,
                    type_id: r.get(4)?,
                    doc_type: r.get(5)?,
                    asn: r.get(6)?,
                })
            })
            .optional()?;
        if let Some(s) = s.filter(|s| !s.is_empty()) {
            out.insert(*id, s);
        }
    }
    Ok(out)
}

/// Every file's summary (search).
pub fn all_summaries(conn: &Connection) -> R<HashMap<i64, DocSummary>> {
    summaries_where(conn, None)
}

/// The summaries of `ids` (those with any field set), in one query: the
/// search of a share ([`summaries`] asks per file).
pub fn summaries_in(conn: &Connection, ids: &[i64]) -> R<HashMap<i64, DocSummary>> {
    summaries_where(conn, Some(ids))
}

/// Ids as a JSON array, for `IN (SELECT value FROM json_each(?))`.
fn id_list(ids: &[i64]) -> String {
    serde_json::to_string(ids).unwrap_or_else(|_| "[]".into())
}

fn summaries_where(conn: &Connection, ids: Option<&[i64]>) -> R<HashMap<i64, DocSummary>> {
    let filter = if ids.is_some() { " WHERE d.file_id IN (SELECT value FROM json_each(?1))" } else { "" };
    let mut st = conn.prepare(&format!(
        "SELECT d.file_id, d.doc_date, d.date_auto, d.correspondent_id, c.name, d.type_id, t.name, d.asn FROM file_documents d
         LEFT JOIN doc_correspondents c ON c.id = d.correspondent_id LEFT JOIN doc_types t ON t.id = d.type_id{filter}",
    ))?;
    let row = |r: &rusqlite::Row<'_>| {
        Ok((
            r.get::<_, i64>(0)?,
            DocSummary {
                date: r.get(1)?,
                date_auto: r.get(2)?,
                correspondent_id: r.get(3)?,
                correspondent: r.get(4)?,
                type_id: r.get(5)?,
                doc_type: r.get(6)?,
                asn: r.get(7)?,
            },
        ))
    };
    let rows = match ids {
        Some(ids) => st.query_map([id_list(ids)], row)?.collect::<rusqlite::Result<Vec<_>>>()?,
        None => st.query_map([], row)?.collect::<rusqlite::Result<Vec<_>>>()?,
    };
    Ok(rows.into_iter().filter(|(_, s)| !s.is_empty()).collect())
}

/// Every value of every file (search), by file.
pub fn all_values(conn: &Connection) -> R<HashMap<i64, Vec<DocFieldValue>>> {
    values_where(conn, None)
}

/// The values of `ids`, by file, in one query.
pub fn values_in(conn: &Connection, ids: &[i64]) -> R<HashMap<i64, Vec<DocFieldValue>>> {
    values_where(conn, Some(ids))
}

fn values_where(conn: &Connection, ids: Option<&[i64]>) -> R<HashMap<i64, Vec<DocFieldValue>>> {
    let filter = if ids.is_some() { " WHERE v.file_id IN (SELECT value FROM json_each(?1))" } else { "" };
    let mut st = conn.prepare(&format!(
        "SELECT v.file_id, v.field_id, d.name, d.kind, v.value, v.currency FROM file_field_values v JOIN doc_field_defs d ON d.id = v.field_id{filter}",
    ))?;
    let row = |r: &rusqlite::Row<'_>| {
        Ok((r.get::<_, i64>(0)?, DocFieldValue { field_id: r.get(1)?, name: r.get(2)?, kind: r.get(3)?, value: r.get(4)?, currency: r.get(5)? }))
    };
    let rows = match ids {
        Some(ids) => st.query_map([id_list(ids)], row)?.collect::<rusqlite::Result<Vec<_>>>()?,
        None => st.query_map([], row)?.collect::<rusqlite::Result<Vec<_>>>()?,
    };
    let mut out: HashMap<i64, Vec<DocFieldValue>> = HashMap::new();
    for (id, v) in rows {
        out.entry(id).or_default().push(v);
    }
    Ok(out)
}

pub fn values(conn: &Connection, file_id: i64) -> R<Vec<DocFieldValue>> {
    let mut st = conn.prepare(
        "SELECT v.field_id, d.name, d.kind, v.value, v.currency FROM file_field_values v JOIN doc_field_defs d ON d.id = v.field_id
         WHERE v.file_id = ?1 ORDER BY d.position, d.name_key",
    )?;
    let rows = st
        .query_map([file_id], |r| Ok(DocFieldValue { field_id: r.get(0)?, name: r.get(1)?, kind: r.get(2)?, value: r.get(3)?, currency: r.get(4)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn notes(conn: &Connection, file_id: i64) -> R<Vec<DocNote>> {
    let mut st = conn.prepare("SELECT id, body, author, created_at FROM file_notes WHERE file_id = ?1 ORDER BY created_at, id")?;
    let rows = st
        .query_map([file_id], |r| Ok(DocNote { id: r.get(0)?, body: r.get(1)?, author: r.get(2)?, created_at: r.get(3)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// A file's document fields (also for one without any).
pub fn document(conn: &Connection, file_id: i64) -> R<FileDocument> {
    let f = crate::db::get(conn, file_id)?;
    if f.is_folder() {
        return Err(DocError::Invalid("Folders have no document fields".into()));
    }
    let summary = summaries(conn, &[file_id])?.remove(&file_id).unwrap_or_default();
    let fields = values(conn, file_id)?;
    let payment_auto = super::payment::apply::auto_fields(conn, file_id, &fields);
    Ok(FileDocument { file_id, summary, fields, notes: notes(conn, file_id)?, payment_auto })
}

/// A live file (not a folder, not in the trash).
fn live_file(conn: &Connection, file_id: i64) -> R<()> {
    let f = crate::db::get_live(conn, file_id)?;
    if f.is_folder() {
        return Err(DocError::Invalid("Folders have no document fields".into()));
    }
    Ok(())
}

fn ensure_row(conn: &Connection, file_id: i64, now: i64) -> R<()> {
    conn.execute("INSERT OR IGNORE INTO file_documents (file_id, updated_at) VALUES (?1, ?2)", params![file_id, now])?;
    Ok(())
}

/// A change to a file's fields: each `Some` is set, `Some(None)` cleared.
#[derive(Debug, Default, Clone, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct DocChange {
    /// `YYYY-MM-DD`; null clears it.
    #[serde(default, deserialize_with = "double")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub date: Option<Option<String>>,
    /// A correspondent's name (made when new); null clears it.
    #[serde(default, deserialize_with = "double")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub correspondent: Option<Option<String>>,
    /// A correspondent's id; null clears it.
    #[serde(default, deserialize_with = "double")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub correspondent_id: Option<Option<i64>>,
    /// A document type's id; null clears it.
    #[serde(default, deserialize_with = "double")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub type_id: Option<Option<i64>>,
    /// The ASN; null clears it.
    #[serde(default, deserialize_with = "double")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub asn: Option<Option<i64>>,
    /// Custom field values to set (a null value clears that field).
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub fields: Option<Vec<DocFieldChange>>,
}

#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct DocFieldChange {
    pub field_id: i64,
    pub value: Option<String>,
    /// `monetary`: the currency (else the one in the value, or the field's).
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub currency: Option<String>,
}

fn double<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

/// Apply `change` to the file (in one transaction with the caller's).
pub fn apply(conn: &Connection, file_id: i64, change: &DocChange, now: i64) -> R<()> {
    live_file(conn, file_id)?;
    ensure_row(conn, file_id, now)?;
    if let Some(date) = &change.date {
        let date = date.as_deref().filter(|d| !d.trim().is_empty()).map(clean_date).transpose()?;
        conn.execute("UPDATE file_documents SET doc_date = ?2, date_auto = 0 WHERE file_id = ?1", params![file_id, date])?;
    }
    let correspondent = match (&change.correspondent, &change.correspondent_id) {
        (Some(Some(name)), _) if !name.trim().is_empty() => Some(Some(find_or_add(conn, List::Correspondents, name, now)?)),
        (Some(_), _) => Some(None),
        (None, Some(Some(id))) => {
            if !exists(conn, List::Correspondents, *id)? {
                return Err(DocError::Invalid("No such correspondent".into()));
            }
            Some(Some(*id))
        }
        (None, Some(None)) => Some(None),
        (None, None) => None,
    };
    if let Some(c) = correspondent {
        conn.execute("UPDATE file_documents SET correspondent_id = ?2 WHERE file_id = ?1", params![file_id, c])?;
    }
    if let Some(t) = change.type_id {
        if let Some(id) = t
            && !exists(conn, List::Types, id)?
        {
            return Err(DocError::Invalid("No such document type".into()));
        }
        conn.execute("UPDATE file_documents SET type_id = ?2 WHERE file_id = ?1", params![file_id, t])?;
    }
    if let Some(asn) = change.asn {
        if asn.is_some_and(|a| a < 1) {
            return Err(DocError::Invalid("The ASN is a number from 1".into()));
        }
        match conn.execute("UPDATE file_documents SET asn = ?2 WHERE file_id = ?1", params![file_id, asn]) {
            Err(e) if is_unique_violation(&e) => {
                let other: Option<String> = conn
                    .query_row("SELECT f.name FROM file_documents d JOIN files f ON f.id = d.file_id WHERE d.asn = ?1", [asn], |r| r.get(0))
                    .optional()?;
                return Err(DocError::AsnTaken(other.unwrap_or_default()));
            }
            other => {
                other?;
            }
        }
    }
    if let Some(fields) = &change.fields {
        let defs = field_defs(conn)?;
        for f in fields {
            let def = defs.iter().find(|d| d.id == f.field_id).ok_or_else(|| DocError::Invalid("No such field".into()))?;
            match f.value.as_deref() {
                None => {
                    conn.execute("DELETE FROM file_field_values WHERE file_id = ?1 AND field_id = ?2", params![file_id, def.id])?;
                }
                // An empty text clears a field (but a text field may be empty on purpose? no: cleared).
                Some(v) if v.trim().is_empty() => {
                    conn.execute("DELETE FROM file_field_values WHERE file_id = ?1 AND field_id = ?2", params![file_id, def.id])?;
                }
                Some(v) => {
                    let (value, num, currency) = clean_value(def, v, f.currency.as_deref())?;
                    conn.execute(
                        "INSERT INTO file_field_values (file_id, field_id, value, num, currency) VALUES (?1, ?2, ?3, ?4, ?5)
                         ON CONFLICT (file_id, field_id) DO UPDATE SET value = excluded.value, num = excluded.num, currency = excluded.currency",
                        params![file_id, def.id, value, num, currency],
                    )?;
                }
            }
        }
    }
    conn.execute("UPDATE file_documents SET updated_at = ?2 WHERE file_id = ?1", params![file_id, now])?;
    Ok(())
}

/// The date read from the text, unless one is set (by hand or before).
pub fn set_auto_date(conn: &Connection, file_id: i64, date: &str, now: i64) -> R<bool> {
    ensure_row(conn, file_id, now)?;
    let n = conn.execute(
        "UPDATE file_documents SET doc_date = ?2, date_auto = 1, updated_at = ?3 WHERE file_id = ?1 AND doc_date IS NULL",
        params![file_id, date, now],
    )?;
    Ok(n > 0)
}

/// The date read from the text again (the user asked): replaces one read
/// before, never one set by hand unless `force`.
pub fn replace_auto_date(conn: &Connection, file_id: i64, date: &str, now: i64) -> R<()> {
    live_file(conn, file_id)?;
    ensure_row(conn, file_id, now)?;
    conn.execute("UPDATE file_documents SET doc_date = ?2, date_auto = 1, updated_at = ?3 WHERE file_id = ?1", params![file_id, date, now])?;
    Ok(())
}

/// The next free ASN: one more than the highest.
pub fn next_asn(conn: &Connection) -> R<i64> {
    Ok(conn.query_row("SELECT COALESCE(MAX(asn), 0) + 1 FROM file_documents", [], |r| r.get(0))?)
}

pub fn add_note(conn: &Connection, file_id: i64, body: &str, author: &str, now: i64) -> R<DocNote> {
    live_file(conn, file_id)?;
    let body = body.trim();
    if body.is_empty() {
        return Err(DocError::Invalid("The note is empty".into()));
    }
    if body.chars().count() > MAX_NOTE {
        return Err(DocError::Invalid(format!("A note is at most {MAX_NOTE} characters")));
    }
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM file_notes WHERE file_id = ?1", [file_id], |r| r.get(0))?;
    if n >= MAX_NOTES {
        return Err(DocError::Invalid(format!("At most {MAX_NOTES} notes on a file")));
    }
    conn.execute("INSERT INTO file_notes (file_id, body, author, created_at) VALUES (?1, ?2, ?3, ?4)", params![file_id, body, author, now])?;
    Ok(DocNote { id: conn.last_insert_rowid(), body: body.to_string(), author: author.to_string(), created_at: now })
}

pub fn delete_note(conn: &Connection, file_id: i64, note_id: i64) -> R<()> {
    match conn.execute("DELETE FROM file_notes WHERE id = ?1 AND file_id = ?2", params![note_id, file_id])? {
        0 => Err(DocError::NotFound),
        _ => Ok(()),
    }
}

/// Files waiting for their date and rules: added since the document fields
/// came (`doc_fields_since`), live, not processed yet; oldest first, those
/// after file `after` (0: from the first).
pub fn unprocessed(conn: &Connection, after: i64, limit: usize) -> R<Vec<i64>> {
    let since: Option<String> = conn.query_row("SELECT value FROM user_meta WHERE key = 'doc_fields_since'", [], |r| r.get(0)).optional()?;
    let Some(since) = since.and_then(|s| s.parse::<i64>().ok()) else { return Ok(Vec::new()) };
    let mut st = conn.prepare(
        "SELECT f.id FROM files f LEFT JOIN file_documents d ON d.file_id = f.id
         WHERE f.kind = 'file' AND f.trashed_at IS NULL AND f.created_at >= ?1 AND d.processed_at IS NULL AND f.id > ?3
         ORDER BY f.id LIMIT ?2",
    )?;
    let rows = st.query_map(params![since, limit as i64, after], |r| r.get(0))?.collect::<rusqlite::Result<Vec<i64>>>()?;
    Ok(rows)
}

/// Whether the file's date was read and the rules ran on it (also when it
/// had no text then).
pub fn is_processed(conn: &Connection, file_id: i64) -> R<bool> {
    Ok(conn
        .query_row("SELECT processed_at IS NOT NULL FROM file_documents WHERE file_id = ?1", [file_id], |r| r.get(0))
        .optional()?
        .unwrap_or(false))
}

/// Done: the date was read and the rules ran, with the file's text.
pub fn mark_processed(conn: &Connection, file_id: i64, now: i64) -> R<()> {
    ensure_row(conn, file_id, now)?;
    conn.execute("UPDATE file_documents SET processed_at = ?2 WHERE file_id = ?1", params![file_id, now.max(1)])?;
    Ok(())
}

/// Processed without any text (none read yet, or none to read): kept as
/// a negative `processed_at` (its time), so that once text comes (OCR
/// turned on later, the file made a searchable PDF) the date and the rules
/// that need the text run once more ([`awaiting_text`]).
pub fn mark_processed_without_text(conn: &Connection, file_id: i64, now: i64) -> R<()> {
    ensure_row(conn, file_id, now)?;
    conn.execute("UPDATE file_documents SET processed_at = ?2 WHERE file_id = ?1", params![file_id, -now.max(1)])?;
    Ok(())
}

/// Whether the file was processed without text and has not been since.
pub fn is_awaiting_text(conn: &Connection, file_id: i64) -> R<bool> {
    Ok(conn
        .query_row("SELECT processed_at < 0 FROM file_documents WHERE file_id = ?1", [file_id], |r| r.get::<_, Option<bool>>(0))
        .optional()?
        .flatten()
        .unwrap_or(false))
}

/// Live files processed without text, those whose current content is
/// `sha` (any: `None`), oldest first.
pub fn awaiting_text(conn: &Connection, sha: Option<&str>) -> R<Vec<i64>> {
    let mut st = conn.prepare(
        "SELECT f.id FROM file_documents d JOIN files f ON f.id = d.file_id JOIN file_versions v ON v.id = f.current_version_id
         WHERE d.processed_at < 0 AND f.kind = 'file' AND f.trashed_at IS NULL AND (?1 IS NULL OR v.sha256 = ?1)
         ORDER BY f.id",
    )?;
    let rows = st.query_map([sha], |r| r.get(0))?.collect::<rusqlite::Result<Vec<i64>>>()?;
    Ok(rows)
}

/// Seconds at 00:00 UTC of a `YYYY-MM-DD` (as the search's dates).
pub fn date_epoch(date: &str) -> Option<i64> {
    let d = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
    Some(d.and_hms_opt(0, 0, 0)?.and_utc().timestamp())
}

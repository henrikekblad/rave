//! What was found per file, for the *Payment* section of its details
//! (`GET /api/files/{id}/document/payment`): kept in `user_meta`
//! ([`FOUND_PREFIX`]`<file id>`) with the content (sha-256) and the text it
//! was read from, and the payment QR codes the file has once they are read
//! (`None` until then), so opening the details reads nothing again until
//! the content, its text or its being a receipt by type changes. Nothing is
//! written to the fields here, but what Rave wrote there itself is taken
//! back when the file turns out a receipt or paid by direct debit
//! (`apply::clear_unreported`).

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::{Found, Source, apply, qr};
use crate::files::docs::store::R;

/// `user_meta` key prefix of what was found in a file (JSON [`Cached`]).
pub const FOUND_PREFIX: &str = "files.payment_found.";

/// One value found.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct PaymentItem {
    /// `due`, `amount`, `account`, `reference` or `payee`; a receipt's
    /// `paid` (the amount paid, VAT included) and `vat`.
    pub role: String,
    /// As its field gets it: `2026-12-28`, `1250.00`, `Bankgiro 5050-5056`,
    /// `IBAN SE45 5000 … (BIC ESSESESS)`, `1234567890128`, a name.
    pub value: String,
    /// What to paste in a bank's app: the account's number alone (an IBAN
    /// without spaces), the reference, the date, the amount, the name.
    pub copy: String,
    /// The account's kind (`bankgiro`, `plusgiro`, `iban`, `no_account`,
    /// `dk_account`, `fik`, `dk_giro`) or the reference's (`ocr`, `rf`,
    /// `kid`, `fi_reference`, `qr_reference`, `fik`, `other`).
    pub kind: Option<String>,
    /// The amount's currency (ISO 4217), when given.
    pub currency: Option<String>,
    /// An IBAN's BIC, when given.
    pub bic: Option<String>,
    /// Where it was found: `qr`, `slip` (a machine line: the payment slip's,
    /// the Finnish virtual bar code, the Danish FI line) or `text`.
    pub source: String,
    /// The file's payment field holds this value.
    #[serde(default)]
    pub saved: bool,
    /// The file's payment field holds another value, set by hand (or by a
    /// rule): saving leaves it.
    #[serde(default)]
    pub other: Option<String>,
}

/// What was found in a file (`GET /api/files/{id}/document/payment`).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct PaymentDetails {
    pub file_id: i64,
    /// Due date, amount, account, reference, payee: those found, in that order.
    pub items: Vec<PaymentItem>,
    /// Strong enough to be written to the fields by itself (`Found::strong`).
    pub strong: bool,
    /// `receipt` (already paid: `paid` and `vat` only) or `direct_debit`
    /// (paid by autogiro and the like: due date and amount only); none for
    /// an invoice to pay (`super::Kind`).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub kind: Option<String>,
}

impl PaymentDetails {
    /// Nothing found in file `file_id`.
    pub fn none(file_id: i64) -> Self {
        PaymentDetails { file_id, items: Vec::new(), strong: false, kind: None }
    }
}

/// What is kept per file.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Cached {
    /// The content it was read from.
    pub sha: String,
    /// The text it was read from ([`text_key`]).
    pub text: String,
    /// The file's payment QR codes; `None`: not read yet.
    pub qr: Option<Vec<String>>,
    pub items: Vec<PaymentItem>,
    pub strong: bool,
    /// `Kind::key`.
    #[serde(default)]
    pub kind: Option<String>,
}

/// The readers' version, part of [`text_key`]: raised when they read
/// differently, so what was kept is read again on the next look.
const READERS: u32 = 5;

/// A short key of a text (64-bit FNV-1a and its length), the readers'
/// version and whether the file is a receipt by its document type: enough
/// to tell that a file's text, or how it is read, changed.
pub fn text_key(text: &str, receipt_type: bool) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    let typed = if receipt_type { "-receipt" } else { "" };
    format!("r{READERS}-{:x}-{h:016x}{typed}", text.len())
}

/// Whether file `file_id`'s document type is a receipt's.
pub fn receipt_typed(conn: &Connection, file_id: i64) -> R<bool> {
    let s = crate::files::docs::store::summaries(conn, &[file_id])?;
    Ok(s.get(&file_id).and_then(|s| s.doc_type.as_deref()).is_some_and(super::vocab::is_receipt_type))
}

/// Of the QR codes read, the payment ones (what is kept).
pub fn payment_codes(codes: Vec<String>, today: chrono::NaiveDate) -> Vec<String> {
    codes.into_iter().filter(|c| qr::read(c, today).is_some()).collect()
}

/// The values of `f`, in the order shown.
pub fn items_of(f: &Found) -> Vec<PaymentItem> {
    let d = &f.details;
    let s = &f.sources;
    let src = |x: Option<Source>| x.unwrap_or(Source::Text).key().to_string();
    let item = |role: &str, value: String, copy: String, source: Option<Source>| PaymentItem {
        role: role.into(),
        value,
        copy,
        kind: None,
        currency: None,
        bic: None,
        source: src(source),
        saved: false,
        other: None,
    };
    let mut out = Vec::new();
    if let Some(date) = d.due_date {
        let v = date.format("%Y-%m-%d").to_string();
        out.push(item("due", v.clone(), v, s.due_date));
    }
    if let Some(a) = &d.amount {
        let v = format!("{:.2}", a.value);
        out.push(PaymentItem { currency: Some(a.currency.clone()).filter(|c| !c.is_empty()), ..item("amount", v.clone(), v, s.amount) });
    }
    if let Some(a) = &d.account {
        out.push(PaymentItem { kind: Some(a.kind_key().into()), bic: a.bic.clone(), ..item("account", a.display(), a.copy(), s.account) });
    }
    if let Some(r) = &d.reference {
        out.push(PaymentItem { kind: Some(r.kind_key().into()), ..item("reference", r.display(), r.value.clone(), s.reference) });
    }
    if let Some(p) = &d.payee {
        out.push(item("payee", p.clone(), p.clone(), s.payee));
    }
    let money = |role: &str, a: &super::Amount, source: Option<Source>| {
        let v = format!("{:.2}", a.value);
        PaymentItem { currency: Some(a.currency.clone()).filter(|c| !c.is_empty()), ..item(role, v.clone(), v, source) }
    };
    if let Some(a) = &f.paid {
        out.push(money("paid", a, s.amount));
    }
    if let Some(a) = &f.vat {
        out.push(money("vat", a, Some(Source::Text)));
    }
    out
}

fn key(file_id: i64) -> String {
    format!("{FOUND_PREFIX}{file_id}")
}

/// The content (sha-256) of file `file_id` now; `None` for a folder or an
/// empty file.
pub fn current_sha(conn: &Connection, file_id: i64) -> R<Option<String>> {
    let f = crate::files::db::get_live(conn, file_id)?;
    let Some(vid) = f.current_version_id.filter(|_| !f.is_folder()) else { return Ok(None) };
    Ok(Some(crate::files::db::version(conn, file_id, vid)?.sha256))
}

/// What is kept for file `file_id`, if anything.
pub fn cached(conn: &Connection, file_id: i64) -> R<Option<Cached>> {
    let v: Option<String> = conn.query_row("SELECT value FROM user_meta WHERE key = ?1", [key(file_id)], |r| r.get(0)).optional()?;
    Ok(v.and_then(|v| serde_json::from_str(&v).ok()))
}

/// The payment QR codes kept for file `file_id` when they were read from
/// content `sha`.
pub fn known_codes(conn: &Connection, file_id: i64, sha: &str) -> R<Option<Vec<String>>> {
    Ok(cached(conn, file_id)?.filter(|c| c.sha == sha).and_then(|c| c.qr))
}

/// Keep what was found in file `file_id` (content `sha`, text `text`, its
/// payment QR codes `qr` when read), and take back from its fields what
/// Rave wrote there itself that `found` no longer reports (a receipt's
/// all, an invoice paid by direct debit's account, reference and payee).
pub fn store(conn: &Connection, file_id: i64, sha: &str, text: &str, qr: Option<Vec<String>>, found: &Found) -> R<Cached> {
    let c = Cached {
        sha: sha.to_string(),
        text: text_key(text, found.by_type),
        qr,
        items: items_of(found),
        strong: found.strong(),
        kind: found.kind.key().map(str::to_string),
    };
    conn.execute(
        "INSERT OR REPLACE INTO user_meta (key, value) VALUES (?1, ?2)",
        params![key(file_id), serde_json::to_string(&c).unwrap_or_default()],
    )?;
    apply::clear_unreported(conn, file_id, found.kind, crate::files::now())?;
    Ok(c)
}

/// `items` of file `file_id` as shown: each marked when the file's payment
/// field holds it, or another value set by hand.
pub fn view(conn: &Connection, file_id: i64, mut items: Vec<PaymentItem>, strong: bool, kind: Option<String>) -> R<PaymentDetails> {
    let held = apply::held(conn, file_id, &items)?;
    for it in &mut items {
        let h = held.get(&it.role).cloned().unwrap_or_default();
        (it.saved, it.other) = (h.saved, h.other);
    }
    Ok(PaymentDetails { file_id, items, strong, kind })
}

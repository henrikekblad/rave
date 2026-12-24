//! Payment QR codes on invoices, from what the OCR worker decoded
//! (`crate::ocr::qr`):
//!
//! - **EPC QR** (GiroCode, EPC069-12, the SEPA credit transfer QR): lines
//!   `BCD`, version `001`/`002`, character set, `SCT`, BIC, name, IBAN,
//!   amount (`EUR12.50`), purpose, structured reference (RF), text.
//! - **The Swedish invoice QR** (UsingQR, the JSON Swedish banks' apps
//!   read): `{"uqr":1,"tp":1,"nme":"Example AB","cid":"…","iref":"…",
//!   "idt":"20261201","ddt":"20261231","due":1250.5,"cur":"SEK","pt":"BG",
//!   "acc":"5050-5056"}`. Read leniently: keys in any case, numbers as
//!   numbers or text, dates with or without dashes, `pt` `BG`, `PG`, `IBAN`.
//! - **The Swiss QR-bill** (Swiss Payments Code, SIX's implementation
//!   guidelines): lines `SPC`, version `02xx`, coding `1`, the IBAN or
//!   QR-IBAN, the creditor (address type, name, five address lines,
//!   country), the ultimate creditor (seven lines, empty), amount,
//!   currency (`CHF`/`EUR`), the debtor (seven), the reference type (`QRR`
//!   a QR reference, only with a QR-IBAN; `SCOR` an RF reference; `NON`),
//!   the reference, a message, `EPD`, and the billing information, whose
//!   `/11/` invoice date and `/40/` terms (`0:30`) give the due date.
//!
//! Each value is checked as the text's are (IBAN mod 97, Bankgiro and
//! PlusGiro Luhn, RF mod 97); one that fails is left out, the rest kept.

use chrono::NaiveDate;
use serde_json::Value;

use super::checks;
use super::{Account, AccountKind, Amount, Details, Reference, ReferenceKind};

/// The details in one QR code's text, if it is a payment QR.
pub fn read(payload: &str, today: NaiveDate) -> Option<Details> {
    let p = payload.trim_start_matches('\u{feff}').trim();
    if p.starts_with("BCD") {
        return epc(p);
    }
    if p.starts_with('{') {
        return uqr(p, today);
    }
    if p.starts_with("SPC") {
        return spc(p, today);
    }
    None
}

fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_uppercase()
}

/// A reference as given: RF when it is one, an OCR number when its digits
/// carry a Luhn digit, else as it is.
fn reference(value: &str) -> Option<Reference> {
    let v = value.trim();
    if v.is_empty() || v.chars().count() > 140 {
        return None;
    }
    let compact = clean(v);
    if checks::rf(&compact) {
        return Some(Reference { kind: ReferenceKind::Rf, value: compact });
    }
    if compact.chars().all(|c| c.is_ascii_digit()) && (2..=25).contains(&compact.len()) && checks::luhn(&compact) {
        return Some(Reference { kind: ReferenceKind::Ocr, value: compact });
    }
    Some(Reference { kind: ReferenceKind::Other, value: v.to_string() })
}

fn epc(p: &str) -> Option<Details> {
    let lines: Vec<&str> = p.split('\n').map(|l| l.trim_end_matches('\r')).collect();
    if lines.len() < 7 || lines[0] != "BCD" || !matches!(lines[1], "001" | "002") || !matches!(lines[3], "SCT" | "INST") {
        return None;
    }
    let line = |i: usize| lines.get(i).map(|l| l.trim()).unwrap_or_default();
    let iban = clean(line(6));
    let bic = Some(clean(line(4))).filter(|b| (8..=11).contains(&b.len()));
    let account = checks::iban(&iban).then_some(Account { kind: AccountKind::Iban, number: iban, bic });
    let amount = {
        let a = line(7);
        let (cur, num) = if a.len() > 3 && a[..3].chars().all(|c| c.is_ascii_uppercase()) { a.split_at(3) } else { ("EUR", a) };
        qr_amount(num).map(|value| Amount { value, currency: cur.to_string() })
    };
    let reference = reference(line(9)).or_else(|| reference(line(10)));
    let payee = Some(line(5).to_string()).filter(|n| !n.is_empty());
    Some(Details { due_date: None, amount, account, reference, payee })
}

fn uqr(p: &str, today: NaiveDate) -> Option<Details> {
    let v: Value = serde_json::from_str(p).ok()?;
    let obj = v.as_object()?;
    let get = |key: &str| obj.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v);
    get("uqr")?;
    let text = |key: &str| -> Option<String> {
        match get(key)? {
            Value::String(s) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        }
    };
    let due_date = text("ddt").and_then(|d| {
        let digits: String = d.chars().filter(char::is_ascii_digit).collect();
        NaiveDate::parse_from_str(&digits, "%Y%m%d").ok()
    });
    let due_date = due_date.filter(|d| super::plausible_due(*d, today));
    let amount = text("due")
        .and_then(|a| crate::number::parse_decimal(&a))
        .filter(|v| *v > 0.0)
        .map(|value| Amount { value, currency: text("cur").map(|c| c.to_uppercase()).filter(|c| c.len() == 3).unwrap_or_else(|| "SEK".into()) });
    let account = match (text("pt").map(|t| t.to_uppercase()), text("acc")) {
        (Some(pt), Some(acc)) => {
            let digits: String = acc.chars().filter(char::is_ascii_digit).collect();
            match pt.as_str() {
                "BG" if checks::bankgiro(&digits) => Some(Account { kind: AccountKind::Bankgiro, number: digits, bic: None }),
                "PG" if checks::plusgiro(&digits) => Some(Account { kind: AccountKind::Plusgiro, number: digits, bic: None }),
                "IBAN" if checks::iban(&clean(&acc)) => {
                    let bic = text("bc").map(|b| clean(&b)).filter(|b| (8..=11).contains(&b.len()));
                    Some(Account { kind: AccountKind::Iban, number: clean(&acc), bic })
                }
                _ => None,
            }
        }
        _ => None,
    };
    let reference = text("iref").and_then(|r| reference(&r));
    let payee = text("nme");
    Some(Details { due_date, amount, account, reference, payee })
}

/// The Swiss QR-bill's lines: (line, what it holds).
mod spc_line {
    pub const VERSION: usize = 1;
    pub const CODING: usize = 2;
    pub const IBAN: usize = 3;
    pub const NAME: usize = 5;
    pub const AMOUNT: usize = 18;
    pub const CURRENCY: usize = 19;
    pub const REF_TYPE: usize = 27;
    pub const REFERENCE: usize = 28;
    pub const TRAILER: usize = 30;
    pub const BILLING: usize = 31;
}

fn spc(p: &str, today: NaiveDate) -> Option<Details> {
    let lines: Vec<&str> = p.split('\n').map(|l| l.trim_end_matches('\r')).collect();
    let line = |i: usize| lines.get(i).map(|l| l.trim()).unwrap_or_default();
    if lines.len() <= spc_line::REFERENCE || line(0) != "SPC" || !line(spc_line::VERSION).starts_with("02") || line(spc_line::CODING) != "1" {
        return None;
    }
    if lines.len() > spc_line::TRAILER && line(spc_line::TRAILER) != "EPD" {
        return None;
    }
    let iban = clean(line(spc_line::IBAN));
    let qr_iban = checks::qr_iban(&iban);
    let account = ((iban.starts_with("CH") || iban.starts_with("LI")) && checks::iban(&iban)).then_some(Account { kind: AccountKind::Iban, number: iban, bic: None });
    let currency = Some(line(spc_line::CURRENCY)).filter(|c| matches!(*c, "CHF" | "EUR")).unwrap_or("CHF");
    let amount = qr_amount(line(spc_line::AMOUNT)).map(|value| Amount { value, currency: currency.into() });
    let r = clean(line(spc_line::REFERENCE));
    let reference = match line(spc_line::REF_TYPE) {
        // A QR reference goes only with a QR-IBAN.
        "QRR" if qr_iban && checks::qr_reference(&r) => Some(Reference { kind: ReferenceKind::QrReference, value: r }),
        "SCOR" if !qr_iban && checks::rf(&r) => Some(Reference { kind: ReferenceKind::Rf, value: r }),
        _ => None,
    };
    let payee = Some(line(spc_line::NAME).to_string()).filter(|n| !n.is_empty());
    let due_date = swico_due(line(spc_line::BILLING)).filter(|d| super::plausible_due(*d, today));
    Some(Details { due_date, amount, account, reference, payee })
}

/// The due date in the QR-bill's billing information (Swico S1 syntax):
/// the `/11/` invoice date (`YYMMDD`) and the days of the `/40/` term
/// without a discount (`0:30`; `2:10;0:30` is 2 % off within 10 days, net
/// in 30).
fn swico_due(billing: &str) -> Option<NaiveDate> {
    // `/tag/value` pairs; a `\/` inside a value is a slash, not a break.
    let body = billing.strip_prefix("//S1")?.replace("\\/", "\u{1}");
    let mut tags: Vec<(&str, &str)> = Vec::new();
    let parts: Vec<&str> = body.split('/').collect();
    let mut i = 1;
    while i + 1 < parts.len() {
        tags.push((parts[i], parts[i + 1]));
        i += 2;
    }
    let get = |t: &str| tags.iter().find(|(k, _)| *k == t).map(|(_, v)| *v);
    let date = get("11")?;
    let date = NaiveDate::parse_from_str(&format!("20{}", date.get(..6)?), "%Y%m%d").ok()?;
    let days: i64 = get("40")?.split(';').find_map(|term| {
        let (pct, days) = term.split_once(':')?;
        (pct.trim().parse::<f64>().ok()? == 0.0).then(|| days.trim().parse().ok()).flatten()
    })?;
    // A term past ten years is no due date (and a huge one would overflow).
    let days = chrono::Duration::try_days(days).filter(|_| (0..=MAX_TERM_DAYS).contains(&days))?;
    date.checked_add_signed(days)
}

/// The longest payment term a QR-bill's `/40/` is read with.
const MAX_TERM_DAYS: i64 = 3650;

/// The most a QR code's amount is: the Swiss QR-bill's own limit
/// (999 999 999.99), well above the EPC code's.
const MAX_AMOUNT: f64 = 999_999_999.99;

/// A QR code's amount (`12.50`): a finite number above zero and at most
/// [`MAX_AMOUNT`], never `inf`, `NaN` or `1e300`.
fn qr_amount(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0 && *v <= MAX_AMOUNT)
}

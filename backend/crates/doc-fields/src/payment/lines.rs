//! Machine lines of the Nordic neighbours, printed on the invoice for the
//! payer to key in or a reader to scan:
//!
//! - **The Finnish virtual bar code** (virtuaaliviivakoodi, Finance
//!   Finland's bank bar code guide): 54 digits, version `4` (national
//!   reference) or `5` (RF reference): the version, the IBAN's 16 digits
//!   after `FI`, euros (6) and cents (2), then `000` and the reference (20,
//!   zeros before it) or the RF reference's check digits and digits (23,
//!   zeros after the check digits), then the due date `YYMMDD` (`000000`:
//!   none). Checked: the IBAN's mod 97, the reference's 7-3-1 or RF's mod
//!   97; a line that fails either is not taken.
//! - **The Danish FI payment line** (indbetalingskort, Nets/Mastercard
//!   Payment Services): `+71<000000001234567+12345678<`, the card type,
//!   the payment ID and the creditor. Types 71 (a 15-digit ID) and 75 (16)
//!   carry a Luhn check digit, 73 and the giro type 01 no ID; the giro types
//!   04 and 15 a 16-digit ID (Luhn, or mod 11 for 04) and a giro account.

use std::sync::LazyLock;

use chrono::NaiveDate;
use regex::Regex;

use super::checks;
use super::{Account, AccountKind, Amount, Details, Reference, ReferenceKind};

/// 54 digits that start with 4 or 5, single spaces allowed between them.
static BARCODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|[^\d])([45](?:[ \u{a0}]?\d){53})(?:$|[^\d])").expect("regex"));

/// The details of the first Finnish virtual bar code in `text` whose IBAN
/// and reference check.
pub fn fi_barcode(text: &str, today: NaiveDate) -> Details {
    BARCODE.captures_iter(text).find_map(|c| barcode(&c[1], today)).unwrap_or_default()
}

/// One virtual bar code (spaces allowed).
pub fn barcode(code: &str, today: NaiveDate) -> Option<Details> {
    let d: String = code.chars().filter(char::is_ascii_digit).collect();
    if d.len() != 54 {
        return None;
    }
    let iban = format!("FI{}", &d[1..17]);
    if !checks::iban(&iban) {
        return None;
    }
    let reference = match &d[..1] {
        "4" => {
            if &d[25..28] != "000" {
                return None;
            }
            let r = d[28..48].trim_start_matches('0');
            if !checks::fi_reference(r) {
                return None;
            }
            Reference { kind: ReferenceKind::FiReference, value: r.to_string() }
        }
        "5" => {
            let rf = format!("RF{}{}", &d[25..27], d[27..48].trim_start_matches('0'));
            if !checks::rf(&rf) {
                return None;
            }
            Reference { kind: ReferenceKind::Rf, value: rf }
        }
        _ => return None,
    };
    let cents: u64 = d[17..25].parse().ok()?;
    let amount = (cents > 0).then(|| Amount { value: cents as f64 / 100.0, currency: "EUR".into() });
    let due_date = match &d[48..] {
        "000000" => None,
        ymd => NaiveDate::parse_from_str(&format!("20{ymd}"), "%Y%m%d").ok().filter(|x| super::plausible_due(*x, today)),
    };
    Some(Details { due_date, amount, account: Some(Account { kind: AccountKind::Iban, number: iban, bic: None }), reference: Some(reference), payee: None })
}

/// `+71<` payment ID `+` creditor `<`, spaces allowed around each part.
static FIK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\+\s?(01|04|15|71|73|75)\s?<\s*(\d[\d ]{0,20}\d)?\s*\+\s?(\d{7,8})\s?<").expect("regex"));

/// The details of the first Danish FI payment line in `text` that checks.
pub fn fik(text: &str) -> Details {
    FIK.captures_iter(text).find_map(|c| fik_line(&c[1], c.get(2).map_or("", |m| m.as_str()), &c[3])).unwrap_or_default()
}

fn fik_line(card: &str, id: &str, creditor: &str) -> Option<Details> {
    let card: u8 = card.parse().ok()?;
    let mut id: String = id.chars().filter(char::is_ascii_digit).collect();
    // The ID's field has room for 16 digits: a 15-digit ID may come with a
    // zero before it.
    let id15 = |id: &str| if id.len() == 16 && id.starts_with('0') { id[1..].to_string() } else { id.to_string() };
    let valid = match card {
        71 => {
            id = id15(&id);
            id.len() == 15 && checks::luhn(&id)
        }
        75 => id.len() == 16 && checks::luhn(&id),
        4 => (2..=16).contains(&id.len()) && (checks::luhn(&id) || checks::mod11(&id)),
        15 => (2..=16).contains(&id.len()) && checks::luhn(&id),
        // No payment ID on these.
        _ => id.is_empty(),
    };
    if !valid {
        return None;
    }
    if matches!(card, 71 | 73 | 75) && creditor.len() != 8 {
        return None;
    }
    Some(Details {
        account: Some(Account { kind: AccountKind::Fik(card), number: creditor.to_string(), bic: None }),
        reference: (!id.is_empty()).then_some(Reference { kind: ReferenceKind::Fik, value: id }),
        ..Default::default()
    })
}

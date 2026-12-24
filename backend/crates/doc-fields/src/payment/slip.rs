//! The machine-readable line of a Swedish payment slip (inbetalningskort,
//! Bankgirot's "OCR-rad"), printed in OCR-B at the slip's foot:
//!
//! ```text
//! # 1234567890128 #   1250 00   0 >   50505056 #41#
//!   reference         kronor öre ^check  account  ^type
//! ```
//!
//! The reference may be empty; the amount and its check digit may be left
//! out (the payer fills it in). The type says what the account is: `41` or
//! `42` a Bankgiro number, `14` a PlusGiro number. Checked: the account's
//! Luhn digit (always), the amount's check digit (Luhn over kronor and öre),
//! and the reference's Luhn digit (a reference without one is passed over:
//! the labelled text may still give it).

use std::sync::LazyLock;

use regex::Regex;

use super::checks;
use super::{Account, AccountKind, Amount, Details, Reference, ReferenceKind};

static LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"#\s*([\d ]{0,40}?)\s*#\s*(?:(\d{1,9})\s+(\d{2})\s+(\d)\s*)?[>›]\s*([\d ]{2,14}?)\s*#\s*(\d{2})\s*#").expect("regex")
});

/// The details of the first payment slip line in `text` whose account checks.
pub fn read(text: &str) -> Details {
    for c in LINE.captures_iter(text) {
        let account: String = c[5].chars().filter(char::is_ascii_digit).collect();
        let kind = match &c[6] {
            "41" | "42" => AccountKind::Bankgiro,
            "14" => AccountKind::Plusgiro,
            _ => continue,
        };
        let valid = match kind {
            AccountKind::Bankgiro => checks::bankgiro(&account),
            _ => checks::plusgiro(&account),
        };
        if !valid {
            continue;
        }
        let amount = match (c.get(2), c.get(3), c.get(4)) {
            (Some(kr), Some(ore), Some(check)) => {
                let digits = format!("{}{}{}", kr.as_str(), ore.as_str(), check.as_str());
                if !checks::luhn(&digits) {
                    // Misread: the rest of the line is not trusted either.
                    continue;
                }
                let value = format!("{}.{}", kr.as_str(), ore.as_str()).parse::<f64>().ok().filter(|v| *v > 0.0);
                value.map(|value| Amount { value, currency: "SEK".into() })
            }
            _ => None,
        };
        let reference: String = c[1].chars().filter(char::is_ascii_digit).collect();
        let reference = (reference.len() >= 2 && reference.len() <= 25 && checks::luhn(&reference)).then_some(Reference { kind: ReferenceKind::Ocr, value: reference });
        return Details { amount, account: Some(Account { kind, number: account, bic: None }), reference, ..Default::default() };
    }
    Details::default()
}

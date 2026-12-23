//! Payment details read from invoices (docs/files.md, "Payment details"):
//! the due date, the amount to pay, the account to pay to, the payment
//! reference and the payee, written to document fields of their own.
//!
//! Detectors each give what they find ([`Details`]); per field the first
//! answer that passed its checks wins, in this order: QR codes ([`qr`]:
//! EPC/GiroCode, the Swedish invoice QR, the Swiss QR-bill), the machine
//! lines (the Swedish payment slip's, [`slip`]; the Finnish virtual bar
//! code and the Danish FI payment line, [`lines`]), then the text
//! ([`text`]): Bankgiro/PlusGiro, Norwegian and Danish account numbers
//! after their labels, IBAN and RF anywhere, and the values after their
//! labels in [`vocab`] (KID, the Finnish and Swiss references among them).
//! No country setting: what an invoice carries decides.
//!
//! What is reported depends on the document's [`Kind`]: a receipt (by
//! its document type, or by its words with nothing of an invoice to pay)
//! gives only what was paid and its VAT; an invoice paid by direct debit
//! (autogiro, SEPA Direct Debit, Lastschrift) only its due date and
//! amount. Neither is ever strong.
//!
//! [`apply`] writes them, never over a value the user set; [`found`] keeps
//! what was found per file for its details' *Payment* section.

pub mod apply;
pub mod checks;
pub mod found;
pub mod lines;
pub mod qr;
pub mod run;
pub mod slip;
pub mod text;
pub mod vocab;
#[cfg(test)]
mod tests;

use chrono::{Datelike, NaiveDate};

/// Text read at most: invoices are short; the slip is at the foot.
const MAX_TEXT: usize = 200_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountKind {
    Bankgiro,
    Plusgiro,
    Iban,
    /// A Norwegian account number (11 digits, mod 11).
    NoAccount,
    /// A Danish registration and account number (`number`: the 4-digit
    /// reg. nr., a space, the account number); no common check digit, so
    /// never strong by itself.
    DkAccount,
    /// A Danish FI payment line's creditor (card type 71, 73, 75: the
    /// 8-digit FI creditor number) or giro account (01, 04, 15).
    Fik(u8),
}

/// An account to pay to.
#[derive(Debug, Clone, PartialEq)]
pub struct Account {
    pub kind: AccountKind,
    /// Digits (Bankgiro, PlusGiro) or the IBAN, upper case, no spaces.
    pub number: String,
    /// IBAN: the bank's BIC, when given.
    pub bic: Option<String>,
}

impl Account {
    /// As written in the field: `Bankgiro 5050-5056`, `PlusGiro 123 45 67-4`,
    /// `IBAN SE45 5000 0000 0583 9825 7466 (BIC ESSESESS)`, `Kontonummer
    /// 1234.56.78903`, `Reg.nr. 1234 Kontonr. 0001234567`, `FIK +71 12345678`.
    pub fn display(&self) -> String {
        match self.kind {
            AccountKind::NoAccount => format!("Kontonummer {}", checks::format_no_account(&self.number)),
            AccountKind::DkAccount => {
                let (reg, account) = self.number.split_once(' ').unwrap_or(("", &self.number));
                format!("Reg.nr. {reg} Kontonr. {account}")
            }
            AccountKind::Fik(card @ (71 | 73 | 75)) => format!("FIK +{card} {}", self.number),
            AccountKind::Fik(card) => format!("Giro +{card:02} {}", self.number),
            AccountKind::Bankgiro => format!("Bankgiro {}", checks::format_bankgiro(&self.number)),
            AccountKind::Plusgiro => format!("PlusGiro {}", checks::format_plusgiro(&self.number)),
            AccountKind::Iban => match &self.bic {
                Some(bic) => format!("IBAN {} (BIC {bic})", checks::in_fours(&self.number)),
                None => format!("IBAN {}", checks::in_fours(&self.number)),
            },
        }
    }

    /// Its check digits say it is the account (every kind but a Danish
    /// account number, which has none in common).
    pub fn checked(&self) -> bool {
        self.kind != AccountKind::DkAccount
    }

    /// What to paste in a bank's app: the number alone.
    pub fn copy(&self) -> String {
        match self.kind {
            AccountKind::Bankgiro => checks::format_bankgiro(&self.number),
            AccountKind::Plusgiro => checks::format_plusgiro(&self.number),
            _ => self.number.clone(),
        }
    }

    /// Its kind as the *Payment* section gets it.
    pub fn kind_key(&self) -> &'static str {
        match self.kind {
            AccountKind::Bankgiro => "bankgiro",
            AccountKind::Plusgiro => "plusgiro",
            AccountKind::Iban => "iban",
            AccountKind::NoAccount => "no_account",
            AccountKind::DkAccount => "dk_account",
            AccountKind::Fik(71 | 73 | 75) => "fik",
            AccountKind::Fik(_) => "dk_giro",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceKind {
    /// A Swedish OCR number (digits with a Luhn check digit).
    Ocr,
    /// An RF creditor reference (ISO 11649).
    Rf,
    /// A Norwegian KID number (Luhn or mod 11).
    Kid,
    /// A Finnish national reference (viitenumero, 7-3-1).
    FiReference,
    /// A Swiss QR reference (27 digits, mod 10 recursive).
    QrReference,
    /// A Danish FI payment line's payment ID (betalings-ID).
    Fik,
    /// Any other reference (as printed).
    Other,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reference {
    pub kind: ReferenceKind,
    pub value: String,
}

impl Reference {
    /// As written in the field: the OCR number's digits, an RF reference in
    /// groups of four, a Finnish reference in fives from the right, a QR
    /// reference as the QR-bill prints it, another as it is.
    pub fn display(&self) -> String {
        match self.kind {
            ReferenceKind::Rf => checks::in_fours(&self.value),
            ReferenceKind::FiReference => checks::format_fi_reference(&self.value),
            ReferenceKind::QrReference => checks::format_qr_reference(&self.value),
            _ => self.value.clone(),
        }
    }

    /// Its kind as the *Payment* section gets it.
    pub fn kind_key(&self) -> &'static str {
        match self.kind {
            ReferenceKind::Ocr => "ocr",
            ReferenceKind::Rf => "rf",
            ReferenceKind::Kid => "kid",
            ReferenceKind::FiReference => "fi_reference",
            ReferenceKind::QrReference => "qr_reference",
            ReferenceKind::Fik => "fik",
            ReferenceKind::Other => "other",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Amount {
    pub value: f64,
    /// ISO 4217, or empty (the field's currency).
    pub currency: String,
}

/// What one detector (or all, merged) found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Details {
    pub due_date: Option<NaiveDate>,
    pub amount: Option<Amount>,
    pub account: Option<Account>,
    pub reference: Option<Reference>,
    pub payee: Option<String>,
}

impl Details {
    pub fn is_empty(&self) -> bool {
        self.due_date.is_none() && self.amount.is_none() && self.account.is_none() && self.reference.is_none() && self.payee.is_none()
    }
}

/// A due date not years from `today`.
pub(crate) fn plausible_due(d: NaiveDate, today: NaiveDate) -> bool {
    d.year() >= today.year() - 5 && d.year() <= today.year() + 3
}

fn date_at_start(s: &str, today: NaiveDate) -> Option<NaiveDate> {
    super::date::at_start(s, today)
}

/// Where a value was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A QR code (EPC/GiroCode, the Swedish invoice QR, the Swiss QR-bill).
    Qr,
    /// A machine line: the Swedish payment slip's, the Finnish virtual bar
    /// code, the Danish FI payment line.
    Slip,
    /// The text (after a label, or an IBAN/RF found anywhere).
    Text,
}

impl Source {
    pub fn key(self) -> &'static str {
        match self {
            Source::Qr => "qr",
            Source::Slip => "slip",
            Source::Text => "text",
        }
    }
}

/// Per field, where its value was found.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Sources {
    pub due_date: Option<Source>,
    pub amount: Option<Source>,
    pub account: Option<Source>,
    pub reference: Option<Source>,
    pub payee: Option<Source>,
}

/// What kind of document the details were read from: what of them is
/// reported, and whether they may be written to the fields by themselves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Kind {
    /// To be paid: all that was found.
    #[default]
    Invoice,
    /// Already paid (a card or Swish purchase): only what was paid and its
    /// VAT ([`Found::paid`], [`Found::vat`]), never in the fields.
    Receipt,
    /// Paid by direct debit (autogiro, SEPA Direct Debit, Lastschrift):
    /// the due date and the amount only; an account and a reference would
    /// invite paying it twice.
    DirectDebit,
}

impl Kind {
    /// As the *Payment* section gets it; `None` for an invoice.
    pub fn key(self) -> Option<&'static str> {
        match self {
            Kind::Invoice => None,
            Kind::Receipt => Some("receipt"),
            Kind::DirectDebit => Some("direct_debit"),
        }
    }
}

/// The details found and where each came from.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    /// What is to pay (none for a receipt).
    pub details: Details,
    /// Where each came from; a receipt's paid amount's in `amount`.
    pub sources: Sources,
    pub kind: Kind,
    /// A receipt's amount paid (its total, VAT included).
    pub paid: Option<Amount>,
    /// A receipt's VAT, when labelled.
    pub vat: Option<Amount>,
    /// A receipt by its document type (not by its text): part of what
    /// tells that what was kept is still what the file gives.
    pub by_type: bool,
}

impl Found {
    /// Per field, the first part that has it.
    fn merge(parts: Vec<(Source, Details)>) -> Found {
        let mut out = Found::default();
        for (src, p) in parts {
            macro_rules! take {
                ($f:ident) => {
                    if out.details.$f.is_none() && p.$f.is_some() {
                        out.details.$f = p.$f;
                        out.sources.$f = Some(src);
                    }
                };
            }
            take!(due_date);
            take!(amount);
            take!(account);
            take!(reference);
            take!(payee);
        }
        out
    }

    /// Strong enough to be written to the fields without asking, whatever
    /// the document's type: an invoice's account checked by its check
    /// digits (every kind but a Danish account number) or a value from a QR
    /// code or a machine line, and an amount or a due date with it. A
    /// receipt or an invoice paid by direct debit never is.
    pub fn strong(&self) -> bool {
        if self.kind != Kind::Invoice {
            return false;
        }
        let s = &self.sources;
        let machine = [s.due_date, s.amount, s.account, s.reference, s.payee].iter().any(|x| matches!(x, Some(Source::Qr | Source::Slip)));
        (self.details.account.as_ref().is_some_and(Account::checked) || machine) && (self.details.amount.is_some() || self.details.due_date.is_some())
    }
}

/// The payment details of an invoice whose text is `text` and whose QR
/// codes say `qr_codes` (their decoded texts), each field from the first
/// detector that has it.
#[cfg(test)]
pub fn read(text: &str, qr_codes: &[String], today: NaiveDate) -> Details {
    read_found(text, qr_codes, today).details
}

/// [`read`], with where each value came from.
#[cfg(test)]
pub fn read_found(text: &str, qr_codes: &[String], today: NaiveDate) -> Found {
    read_as(text, qr_codes, today, false)
}

/// [`read_found`] of a file whose document type is a receipt's
/// (`receipt_type`) or not: an invoice's details, a receipt's what was
/// paid and its VAT, or an invoice paid by direct debit's due date and
/// amount ([`Kind`]).
pub fn read_as(text: &str, qr_codes: &[String], today: NaiveDate, receipt_type: bool) -> Found {
    let text = match text.char_indices().nth(MAX_TEXT) {
        Some((i, _)) => &text[..i],
        None => text,
    };
    let mut found = read_all(text, qr_codes, today);
    found.by_type = receipt_type;
    found.kind = kind_of(text, &found, receipt_type);
    match found.kind {
        Kind::Invoice => {}
        Kind::Receipt => {
            let paid = found.details.amount.take();
            let vat = paid.as_ref().and_then(|p| {
                let v = text::vat(text)?;
                // The VAT is part of what was paid.
                (v.value < p.value && (v.currency.is_empty() || p.currency.is_empty() || v.currency == p.currency))
                    .then(|| Amount { currency: if v.currency.is_empty() { p.currency.clone() } else { v.currency }, value: v.value })
            });
            found.sources = Sources { amount: found.sources.amount.filter(|_| paid.is_some()), ..Sources::default() };
            found.details = Details::default();
            (found.paid, found.vat) = (paid, vat);
        }
        Kind::DirectDebit => {
            let d = &mut found.details;
            (d.account, d.reference, d.payee) = (None, None, None);
            let s = &mut found.sources;
            (s.account, s.reference, s.payee) = (None, None, None);
        }
    }
    found
}

/// What kind of document it is: a receipt by its type; else paid by
/// direct debit when its text says so; else a receipt when its text has a
/// receipt's words and nothing of an invoice to pay (no due date, no
/// payment reference, no QR code or payment slip line); else an invoice.
fn kind_of(text: &str, found: &Found, receipt_type: bool) -> Kind {
    if receipt_type {
        return Kind::Receipt;
    }
    if text::direct_debit(text) {
        return Kind::DirectDebit;
    }
    let d = &found.details;
    let s = &found.sources;
    let machine = [s.due_date, s.amount, s.account, s.reference, s.payee].iter().any(|x| matches!(x, Some(Source::Qr | Source::Slip)));
    if d.due_date.is_none() && d.reference.is_none() && !machine && text::receipt_words(text) {
        return Kind::Receipt;
    }
    Kind::Invoice
}

/// Every detector's details, merged.
fn read_all(text: &str, qr_codes: &[String], today: NaiveDate) -> Found {
    let mut parts: Vec<(Source, Details)> = qr_codes.iter().filter_map(|p| qr::read(p, today)).map(|d| (Source::Qr, d)).collect();
    if !text.trim().is_empty() {
        parts.push((Source::Slip, slip::read(text)));
        parts.push((Source::Slip, lines::fi_barcode(text, today)));
        parts.push((Source::Slip, lines::fik(text)));
        parts.push((Source::Text, text::giro(text)));
        parts.push((Source::Text, text::iban_rf(text)));
        parts.push((Source::Text, text::labelled(text, today)));
    }
    Found::merge(parts)
}

//! The words the payment details are found by, and the names of the fields
//! they are written to, in Rave's interface languages (and a few more that
//! invoices come in). Data, not code: a word missing for a language is a
//! line here. Lower case; a label matches as a whole word (or the start of
//! one when it is longer than four letters), case ignored.
//!
//! Kept here rather than in the frontend's translations: the server reads
//! the invoices (also with no browser open), and the words are what
//! invoices print, not what Rave shows.

/// Labels before the due date.
pub const DUE: &[&str] = &[
    // Swedish
    "förfallodatum", "förfallodag", "förfallodagar", "förfaller", "betala senast", "betalas senast", "sista betalningsdag", "sista betalningsdatum",
    "oss tillhanda senast", "tillhanda senast", "oss tillhanda", "tillhanda", "betalningsvillkor förfallodatum",
    // English
    "due date", "payment due date", "payment due", "date due", "due by", "pay by", "please pay by", "payable by",
    // German
    "fälligkeitsdatum", "fällig am", "fällig bis", "fällig", "zahlbar bis", "zahlungsziel", "zahlbar am",
    // Finnish (Finnish forms often give the Swedish label after a slash)
    "eräpäivä", "erääntymispäivä", "maksettava viimeistään", "erääntyy", "eräpäivä / förfallodag", "eräpäivä/förfallodag",
    "eräpäivä / förfallodatum", "eräpäivä/förfallodatum",
    // Danish
    "forfaldsdato", "sidste rettidige betalingsdag", "sidste rettidige betalingsdato", "betales senest", "betalingsfrist", "betalingsdato",
    // Norwegian
    "forfallsdato", "forfallsdag", "forfall", "betalingsfrist",
    // Dutch
    "vervaldatum", "uiterste betaaldatum", "te betalen vóór", "te betalen voor",
    // French
    "date d'échéance", "date d’échéance", "échéance", "à payer avant le", "payable avant le", "date limite de paiement", "payable jusqu'au",
    "payable jusqu’au", "à payer jusqu'au", "à payer jusqu’au",
    // Italian
    "data di scadenza", "scadenza", "da pagare entro", "pagabile entro", "pagabile fino al",
    // Spanish
    "fecha de vencimiento", "vencimiento", "fecha límite de pago", "pagar antes de",
    // Portuguese
    "data de vencimento", "data limite de pagamento", "pagar até",
    // Russian
    "срок оплаты", "оплатить до", "оплата до", "дата оплаты",
];

/// Labels of the amount to pay, strongest first: one of these wins over any
/// of [`AMOUNT_WEAK`], whichever comes first in the text.
pub const AMOUNT: &[&str] = &[
    // Swedish
    "att betala", "belopp att betala", "summa att betala", "totalt att betala", "att betala totalt", "betalningsbelopp",
    // English
    "amount due", "total due", "balance due", "amount payable", "total amount due", "total payable", "amount to pay", "please pay",
    // German
    "zu zahlen", "zahlbetrag", "zu zahlender betrag", "rechnungsbetrag", "gesamtbetrag",
    // Finnish
    "maksettava yhteensä", "maksettava summa", "maksettava", "yhteensä maksettava",
    // Danish
    "at betale", "beløb at betale", "i alt at betale", "total at betale",
    // Norwegian
    "å betale", "beløp å betale", "totalt å betale", "sum å betale",
    // Dutch
    "te betalen", "totaal te betalen", "te betalen bedrag",
    // French
    "montant à payer", "net à payer", "total à payer", "montant dû",
    // Italian
    "totale da pagare", "importo da pagare", "netto a pagare",
    // Spanish
    "importe a pagar", "total a pagar", "importe total",
    // Portuguese
    "valor a pagar", "total a pagar", "valor total",
    // Russian
    "итого к оплате", "сумма к оплате", "к оплате", "всего к оплате",
];

/// Labels of a total that say what it is (with VAT, the whole, what was
/// paid): the last one counts, before any of [`AMOUNT_WEAK`].
pub const AMOUNT_TOTAL: &[&str] = &[
    // Swedish
    "totalt belopp", "total belopp", "totalbelopp", "slutsumma", "betalt belopp", "kvittosumma", "totalt inkl. moms", "total inkl. moms",
    "summa inkl. moms", "totalt inkl moms", "total inkl moms", "summa inkl moms",
    // English
    "total amount", "invoice total", "grand total", "amount paid", "total paid", "total incl. vat", "total including vat",
    // German
    "gesamtsumme", "endbetrag", "bruttobetrag",
    // Finnish, Danish, Norwegian, Dutch
    "loppusumma", "totalbeløb", "totalbeløp", "totaalbedrag",
    // French, Italian
    "montant total", "totale fattura",
];

/// Weaker labels of the amount (a total): the last one in the text counts,
/// and only with the amount right after it.
pub const AMOUNT_WEAK: &[&str] = &[
    "totalt", "summa", "total", "gesamt", "summe", "yhteensä", "i alt", "totaal", "totale", "итого", "всего",
    // The amount's box on a payment form: Finnish (Euro), Danish, Norwegian,
    // the Swiss QR-bill's (German, French, Italian).
    "euro", "beløb", "beløp", "betrag", "montant", "importo",
];

/// Words right after an amount's label that make it some other sum: one
/// without VAT, or the VAT itself (`Totalt exkl. moms`, `Total ex. moms`,
/// `Summa moms`, `Total net`, `Gesamt netto`, `Total HT`).
pub const NOT_TO_PAY: &[&str] = &[
    // Swedish
    "ex", "ex.", "exkl", "exkl.", "exklusive", "utan", "före", "moms", "momsen", "momsbelopp", "netto",
    // English
    "excl", "excl.", "exc.", "excluding", "exclusive", "net", "vat", "tax", "taxes",
    // German
    "ohne", "mwst", "mwst.", "ust", "ust.",
    // Finnish
    "alv", "veroton",
    // Danish, Norwegian
    "ekskl", "ekskl.", "eks", "eks.", "mva",
    // Dutch
    "btw",
    // French, Italian, Spanish, Portuguese
    "hors", "ht", "h.t.", "tva", "sans", "senza", "iva", "imponibile", "sin", "sem",
    // Russian
    "без", "ндс",
];

/// Labels of an OCR number (a Swedish payment reference with a check digit).
pub const OCR: &[&str] = &[
    "ocr-nummer", "ocr-nr", "ocrnummer", "ocr nummer", "ocr-referens", "ocr", "ocr/fakturanummer", "ocr/fakturanr", "ocr/referensnummer",
    "ocr/referensnr", "ocr betalningsref",
];

/// Labels of a Norwegian KID number (Luhn or mod 11 check digit).
pub const KID: &[&str] = &["kid", "kid-nummer", "kidnummer", "kid nr", "kid nr.", "kid-nr", "kid-nr."];

/// Labels of a Finnish reference (viitenumero, a 7-3-1 check digit; an RF
/// reference too); a number without a right check digit is still a
/// reference of another kind. Finnish forms often give the Swedish label
/// after a slash.
pub const FI_REFERENCE: &[&str] = &[
    "viitenumero", "viite", "viitenro", "viitenumero / referensnummer", "viitenumero/referensnummer", "viitenumero / referens",
    "viitenumero/referens", "viite / ref.nr", "viite/ref.nr", "viite / referens", "viite/referens", "viite / ref. nr", "viite/ref. nr",
];

/// Labels that give a reference only when its check digits say it is a
/// Finnish reference or an RF reference (Swedish labels of Finnish
/// invoices: `Referens` is a person's on a Swedish invoice).
pub const FI_REFERENCE_CHECKED: &[&str] = &["referens", "ref.nr", "ref.nr.", "ref. nr", "ref. nr."];

/// Labels that give a reference only when it is a Swiss QR reference or an
/// RF reference (the QR-bill's, German, French, Italian).
pub const CH_REFERENCE_CHECKED: &[&str] = &["referenz", "référence", "riferimento", "referenznummer", "numéro de référence", "numero di riferimento"];

/// Words right before a reference's label that make it someone's, not a
/// payment's (`Er referens`, `Ihre Referenz`, `Notre référence`).
pub const NOT_PAYMENT_REFERENCE: &[&str] = &[
    "er", "ert", "vår", "vårt", "your", "our", "customer", "kundens", "ihre", "unsere", "kunden", "votre", "notre", "vostra", "vostro", "nostra",
    "nostro", "teidän", "meidän",
];

/// Labels of a payment reference of other kinds.
pub const REFERENCE: &[&str] = &[
    "betalningsreferens", "betalningsref", "referensnummer", "payment reference", "reference number", "verwendungszweck", "zahlungsreferenz",
    "betalingsreference", "betalingsreferanse", "betalingskenmerk", "betaalkenmerk",
    "référence de paiement", "référence du paiement", "riferimento di pagamento", "referencia de pago", "referência de pagamento",
    "платёжная ссылка", "номер для оплаты",
];

/// Labels of the payee.
pub const PAYEE: &[&str] = &[
    "betalningsmottagare", "payee", "beneficiary", "zahlungsempfänger", "maksunsaaja", "saaja", "betalingsmodtager",
    "betalingsmottaker", "begunstigde", "bénéficiaire", "beneficiario", "beneficiário", "получатель платежа", "получатель",
    // Finnish forms with the Swedish label; Norwegian giro
    "saaja / mottagare", "saaja/mottagare", "mottaker", "betalt til",
    // The Swiss QR-bill (its IBAN is on the line under it, then the name)
    "zahlbar an", "konto / zahlbar an", "payable à", "compte / payable à", "pagabile a", "conto / pagabile a",
];

/// Labels of a Bankgiro number.
pub const BANKGIRO: &[&str] = &["bankgironummer", "bankgironr", "bankgiro nr", "bankgirokonto", "bankgiro", "bankgirot", "bg-nr", "bg nr", "bg"];

/// Labels of a PlusGiro number.
pub const PLUSGIRO: &[&str] = &[
    "plusgironummer", "plusgiro nr", "plusgirokonto", "plusgiro", "postgironummer", "postgirokonto", "postgiro", "pg-nr", "pg nr", "pg",
];

/// Labels of a Norwegian account number (11 digits, mod 11).
pub const NO_ACCOUNT: &[&str] = &[
    "kontonummer", "kontonr", "kontonr.", "konto nr", "konto nr.", "til konto", "betal til konto", "mottakers kontonummer",
    "kontonummer for betaling", "bankkonto",
];

/// Labels of a Danish registration number (the bank's 4 digits, before
/// the account number).
pub const DK_REG: &[&str] = &["reg.nr.", "reg.nr", "reg. nr.", "reg. nr", "regnr.", "regnr", "reg nr", "reg nr.", "registreringsnummer"];

/// Labels of a Danish account number, after its registration number's.
pub const DK_ACCOUNT: &[&str] = &["kontonr.", "kontonr", "kontonummer", "konto nr.", "konto nr"];

/// Labels of a Danish registration and account number together
/// (`Reg.nr./Kontonr. 1234-0001234567`).
pub const DK_REG_ACCOUNT: &[&str] = &[
    "reg.nr./kontonr.", "reg.nr. / kontonr.", "reg.nr. og kontonr.", "reg./kontonr.", "reg. og kontonr.", "regnr./kontonr.", "reg.nr./konto nr.",
    "reg.nr. og kontonummer", "registreringsnummer og kontonummer",
];

/// Labels of a BIC (SWIFT code).
pub const BIC: &[&str] = &["bic/swift", "swift/bic", "bic", "swift", "swift-kod", "swift code"];

/// Words between a label and its value that are passed over (`OCR-nummer:`,
/// `Bankgiro nr`, `Due date (dd.mm.yyyy)` is not, its value is not after it).
pub const FILLER: &[&str] = &[
    "nr", "nr.", "no", "no.", "number", "nummer", "nro", "n°", "№", "(sek)", "(eur)",
    // Including VAT, also as OCR reads it (`ink. moms`).
    "inkl. moms", "inkl moms", "ink. moms", "ink moms", "incl. vat", "incl vat", "including vat", "inkl. mva", "inkl. mwst.", "inkl. mwst",
];

/// Document type names that make a file an invoice (lower case): its
/// payment details are read when its text is.
pub const INVOICE_TYPES: &[&str] = &[
    "invoice", "invoices", "bill", "bills", "faktura", "fakturor", "fakturaer", "rechnung", "rechnungen", "lasku", "laskut", "factuur",
    "facturen", "facture", "factures", "fattura", "fatture", "factura", "facturas", "fatura", "faturas", "счёт", "счет", "счета",
];

/// Document type names that make a file a receipt (lower case): something
/// already paid, so only what was paid and its VAT are read.
pub const RECEIPT_TYPES: &[&str] = &[
    "receipt", "receipts", "kvitto", "kvitton", "kvittering", "kvitteringer", "quittung", "quittungen", "kassenbon", "kassenbons", "kuitti",
    "kuitit", "kassabon", "reçu", "reçus", "ticket de caisse", "ricevuta", "ricevute", "scontrino", "scontrini", "recibo", "recibos",
    "чек", "чеки",
];

/// Words that say a document is a receipt (a whole word, case ignored):
/// what it says was paid, by card or Swish. Only counted with no due date,
/// no payment reference and no payment QR code or slip line (`Found::kind`).
pub const RECEIPT: &[&str] = &[
    // Swedish
    "kvitto", "kvittonummer", "kvittonr", "kassakvitto", "betalt", "betalat", "betalt belopp", "kortbetalning", "kortköp",
    // English
    "receipt", "receipt number", "amount paid", "total paid", "paid with", "paid by card", "payment received",
    // German
    "quittung", "kassenbon", "kassenbeleg", "bezahlt", "gezahlt",
    // Finnish
    "kuitti", "maksettu",
    // Danish, Norwegian
    "kvittering", "betalt med",
    // Dutch, French, Italian, Spanish, Portuguese
    "kassabon", "betaald", "ticket de caisse", "payé", "ricevuta", "scontrino", "pagato", "recibo", "pagado",
    // Russian
    "кассовый чек", "оплачено",
];

/// Phrases that say an invoice is paid by direct debit (autogiro, SEPA
/// Direct Debit, Lastschrift, …): case ignored, spaces as one. Its account
/// and reference would only invite paying it twice.
pub const DIRECT_DEBIT: &[&str] = &[
    // Swedish
    "betalas via autogiro", "betalas med autogiro", "betalas genom autogiro", "betalar via autogiro", "betalar med autogiro",
    "betalning via autogiro", "betalning med autogiro", "betalning sker via autogiro", "betalning sker med autogiro", "dras via autogiro",
    "dras med autogiro", "dras genom autogiro", "dras från ditt konto", "dras automatiskt", "debiteras via autogiro", "betalsätt: autogiro",
    "betalsätt autogiro", "betalningssätt: autogiro", "betalningssätt autogiro", "betalningsform: autogiro", "betalningsform autogiro",
    "direktdebitering",
    // English
    "sepa direct debit", "paid by direct debit", "will be paid by direct debit", "collected by direct debit", "taken by direct debit",
    "debited from your account", "payment method: direct debit", "payment method direct debit",
    // German
    "sepa-lastschrift", "sepa lastschrift", "per lastschrift eingezogen", "per lastschrift abgebucht", "lastschrift eingezogen",
    "lastschriftverfahren", "wird von ihrem konto abgebucht", "zahlungsart: lastschrift", "zahlungsart lastschrift",
    // Finnish
    "suoraveloitus", "maksetaan suoramaksuna", "suoramaksulla",
    // Danish (an FI card also offers to sign up: "Tilmelding til
    // Betalingsservice" is not one)
    "betales via betalingsservice", "betales med betalingsservice", "betales over betalingsservice", "betalt via betalingsservice",
    "trækkes via betalingsservice", "trækkes automatisk via betalingsservice", "betaling via betalingsservice", "tilmeldt betalingsservice",
    "betalingsmåde: betalingsservice", "betalingsform: betalingsservice", "opkræves via betalingsservice",
    // Norwegian (a giro may offer AvtaleGiro too)
    "betales med avtalegiro", "betales via avtalegiro", "betalt med avtalegiro", "trekkes via avtalegiro", "trekkes med avtalegiro",
    "belastes via avtalegiro", "belastes med avtalegiro", "betaling via avtalegiro", "betalingsmåte: avtalegiro", "trekkes fra din konto",
    // Dutch, French
    "automatische incasso", "prélèvement automatique", "prélèvement sepa",
];

/// A line that says only this names how an invoice is paid: by direct debit.
pub const DIRECT_DEBIT_LINE: &[&str] = &["autogiro", "direct debit", "lastschrift"];

/// Words of VAT that start a line giving a receipt's VAT (`Moms 25%
/// 39,80`, `VAT: 2.00`, `MwSt. 19% 3,19`).
pub const VAT: &[&str] = &[
    "moms", "momsbelopp", "mervärdesskatt", "vat", "vat amount", "mwst", "mwst.", "mehrwertsteuer", "ust", "ust.", "umsatzsteuer", "alv",
    "arvonlisävero", "mva", "merverdiavgift", "btw", "tva", "iva", "ндс",
];

/// Words before the VAT's word that say it is the VAT included (`Varav
/// moms`, `inkl. MwSt.`).
pub const VAT_INCLUDED: &[&str] = &[
    "varav", "därav", "inkl.", "inkl", "ink.", "incl.", "incl", "including", "includes", "enthaltene", "darin enthaltene", "enth.", "sis.",
    "sisältää", "heraf", "herav", "waarvan", "dont", "di cui", "в т.ч.", "в том числе",
];

/// Words before or after the VAT's word that make it the VAT of all rates
/// (`Summa moms`, `Moms totalt`, `Total VAT`).
pub const VAT_TOTAL: &[&str] = &["summa", "total", "totalt", "sum", "gesamt", "yhteensä", "i alt", "totaal", "totale"];

/// The fields the payment details are written to, by role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    Due,
    Amount,
    Account,
    Reference,
    Payee,
}

impl Role {

    /// Its key where the field ids are kept.
    pub fn key(self) -> &'static str {
        match self {
            Role::Due => "due",
            Role::Amount => "amount",
            Role::Account => "account",
            Role::Reference => "reference",
            Role::Payee => "payee",
        }
    }

    /// The kind of field it is.
    pub fn kind(self) -> &'static str {
        match self {
            Role::Due => "date",
            Role::Amount => "monetary",
            _ => "string",
        }
    }

    /// The name a new field gets, in the user's language (English when Rave
    /// has no such language).
    pub fn name(self, lang: &str) -> &'static str {
        let names = FIELD_NAMES.iter().find(|(l, _)| *l == lang).unwrap_or(&FIELD_NAMES[0]).1;
        names[self as usize]
    }
}

/// Field names by interface language: due date, amount to pay, payment
/// account, payment reference, payee.
const FIELD_NAMES: &[(&str, [&str; 5])] = &[
    ("en", ["Due date", "Amount to pay", "Payment account", "Payment reference", "Payee"]),
    ("sv", ["Förfallodatum", "Att betala", "Betalkonto", "Betalningsreferens", "Betalningsmottagare"]),
    ("da", ["Forfaldsdato", "Beløb at betale", "Betalingskonto", "Betalingsreference", "Betalingsmodtager"]),
    ("de", ["Fälligkeitsdatum", "Zu zahlender Betrag", "Zahlungskonto", "Zahlungsreferenz", "Zahlungsempfänger"]),
    ("es", ["Fecha de vencimiento", "Importe a pagar", "Cuenta de pago", "Referencia de pago", "Beneficiario"]),
    ("fi", ["Eräpäivä", "Maksettava summa", "Maksutili", "Maksuviite", "Maksunsaaja"]),
    ("fr", ["Date d'échéance", "Montant à payer", "Compte de paiement", "Référence de paiement", "Bénéficiaire"]),
    ("it", ["Data di scadenza", "Importo da pagare", "Conto di pagamento", "Riferimento di pagamento", "Beneficiario"]),
    ("nb", ["Forfallsdato", "Beløp å betale", "Betalingskonto", "Betalingsreferanse", "Betalingsmottaker"]),
    ("nl", ["Vervaldatum", "Te betalen bedrag", "Betaalrekening", "Betalingskenmerk", "Begunstigde"]),
    ("pt", ["Data de vencimento", "Valor a pagar", "Conta de pagamento", "Referência de pagamento", "Beneficiário"]),
    ("ru", ["Срок оплаты", "Сумма к оплате", "Счёт для оплаты", "Платёжная ссылка", "Получатель платежа"]),
    ("zh-Hans", ["付款截止日期", "应付金额", "收款账户", "付款参考号", "收款人"]),
];

/// Whether a document type of this name is a receipt.
pub fn is_receipt_type(name: &str) -> bool {
    let n = name.trim().to_lowercase();
    RECEIPT_TYPES.contains(&n.as_str())
}

/// Whether a document type of this name is an invoice.
pub fn is_invoice_type(name: &str) -> bool {
    let n = name.trim().to_lowercase();
    INVOICE_TYPES.contains(&n.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_in_every_language() {
        assert_eq!(FIELD_NAMES.len(), 13);
        for (lang, names) in FIELD_NAMES {
            assert!(names.iter().all(|n| !n.is_empty() && n.chars().count() <= 128), "{lang}");
        }
        assert_eq!(Role::Due.name("sv"), "Förfallodatum");
        assert_eq!(Role::Payee.name("xx"), "Payee");
        assert!(is_invoice_type(" Faktura ") && is_invoice_type("INVOICE") && is_invoice_type("Rechnung") && !is_invoice_type("Receipt"));
        assert!(is_receipt_type(" Kvitto ") && is_receipt_type("RECEIPT") && !is_receipt_type("Faktura"));
    }

    #[test]
    fn labels_are_lower_case() {
        for list in [DUE, AMOUNT, AMOUNT_TOTAL, AMOUNT_WEAK, NOT_TO_PAY, OCR, KID, FI_REFERENCE, FI_REFERENCE_CHECKED, CH_REFERENCE_CHECKED, NOT_PAYMENT_REFERENCE, REFERENCE, PAYEE, NO_ACCOUNT, DK_REG, DK_ACCOUNT, DK_REG_ACCOUNT, BANKGIRO, PLUSGIRO, BIC, INVOICE_TYPES, RECEIPT_TYPES, RECEIPT, DIRECT_DEBIT, DIRECT_DEBIT_LINE, VAT, VAT_INCLUDED, VAT_TOTAL] {
            for w in list {
                assert_eq!(*w, w.to_lowercase(), "{w}");
            }
        }
    }
}

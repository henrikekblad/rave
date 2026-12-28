//! The payment details: each detector with right and wrong check digits,
//! the order they win in, and writing them (never over the user's values).
//! Generic numbers only: their check digits are made to fit.

use chrono::NaiveDate;

use super::*;
use crate::files::docs::store::{self as ds, DocChange, DocFieldChange};
use crate::files::db::{self as fdb, NewContent, OnExisting};

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 22).unwrap()
}

fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

fn bg(n: &str) -> Account {
    Account { kind: AccountKind::Bankgiro, number: n.into(), bic: None }
}

fn ocr(v: &str) -> Reference {
    Reference { kind: ReferenceKind::Ocr, value: v.into() }
}

fn sek(v: f64) -> Amount {
    Amount { value: v, currency: "SEK".into() }
}

// --- The payment slip line -------------------------------------------------

#[test]
fn slip_line_bankgiro_and_plusgiro() {
    let got = slip::read("Inbetalning/Girering AVI\n# 1234567890128 #   1250 00   0 >   50505056 #41#\n");
    assert_eq!(got.account, Some(bg("50505056")));
    assert_eq!(got.amount, Some(sek(1250.0)));
    assert_eq!(got.reference, Some(ocr("1234567890128")));
    assert_eq!(got.account.unwrap().display(), "Bankgiro 5050-5056");

    let pg = slip::read("# 1234567890128 #   429 00   1 >   12345674 #14#");
    assert_eq!(pg.account.as_ref().map(|a| (a.kind, a.display())), Some((AccountKind::Plusgiro, "PlusGiro 123 45 67-4".to_string())));
    assert_eq!(pg.amount, Some(sek(429.0)));
    // OCR'd with spaces inside the numbers.
    let spaced = slip::read("#  1234 5678 90128 #  1250 00  0 >  5050505 6 #41#");
    assert_eq!(spaced.account, Some(bg("50505056")));
}

#[test]
fn slip_line_checks() {
    // The amount's check digit is wrong: the line is not trusted.
    assert_eq!(slip::read("# 1234567890128 #   1250 00   1 >   50505056 #41#"), Details::default());
    // The account's Luhn digit is wrong.
    assert_eq!(slip::read("# 1234567890128 #   1250 00   0 >   50505057 #41#"), Details::default());
    // An unknown type.
    assert_eq!(slip::read("# 1234567890128 #   1250 00   0 >   50505056 #99#"), Details::default());
    // The reference without a right check digit is left out; the rest stays.
    let r = slip::read("# 1234567890127 #   1250 00   0 >   50505056 #41#");
    assert_eq!((r.reference, r.account.is_some()), (None, true));
    // No amount printed (the payer writes it), no reference.
    let open = slip::read("#   #            >   50505056 #41#");
    assert_eq!((open.amount, open.reference, open.account), (None, None, Some(bg("50505056"))));
}

// --- QR codes ------------------------------------------------------------

const EPC: &str = "BCD\n002\n1\nSCT\nCOBADEFFXXX\nExample GmbH\nDE89 3704 0044 0532 0130 00\nEUR12.50\n\nRF18 5390 0754 7034\n";

#[test]
fn epc_qr() {
    let got = qr::read(EPC, today()).unwrap();
    assert_eq!(got.payee.as_deref(), Some("Example GmbH"));
    assert_eq!(got.amount, Some(Amount { value: 12.5, currency: "EUR".into() }));
    let account = got.account.unwrap();
    assert_eq!(account.display(), "IBAN DE89 3704 0044 0532 0130 00 (BIC COBADEFFXXX)");
    assert_eq!(got.reference.map(|r| r.display()), Some("RF18 5390 0754 7034".to_string()));
    // CRLF lines, no BIC (version 002), the text as the reference.
    let crlf = "BCD\r\n002\r\n1\r\nSCT\r\n\r\nExample\r\nDE89370400440532013000\r\n\r\n\r\n\r\nInvoice 1001";
    let got = qr::read(crlf, today()).unwrap();
    assert_eq!(got.account.unwrap().bic, None);
    assert_eq!(got.reference.map(|r| (r.kind, r.value)), Some((ReferenceKind::Other, "Invoice 1001".into())));
    // A wrong IBAN is left out, the rest kept.
    let bad = qr::read(&EPC.replace("DE89", "DE88"), today()).unwrap();
    assert!(bad.account.is_none() && bad.payee.is_some());
    // Not EPC: another version, another service.
    assert!(qr::read(&EPC.replace("\n002\n", "\n003\n"), today()).is_none());
    assert!(qr::read("https://example.com/pay", today()).is_none());
}

#[test]
fn swedish_invoice_qr() {
    let json = r#"{"uqr":1,"tp":1,"nme":"Example Energi AB","cc":"SE","cid":"556000-0000","iref":"1234567890128","idt":"20261201","ddt":"20261231","due":1250.5,"pt":"BG","acc":"5050-5056"}"#;
    let got = qr::read(json, today()).unwrap();
    assert_eq!(got.payee.as_deref(), Some("Example Energi AB"));
    assert_eq!(got.due_date, Some(d(2026, 12, 31)));
    assert_eq!(got.amount, Some(sek(1250.5)));
    assert_eq!(got.account, Some(bg("50505056")));
    assert_eq!(got.reference, Some(ocr("1234567890128")));
    // Leniently: keys in another case, the amount as text with a comma,
    // dashes in the date, PlusGiro, another currency.
    let loose = r#"{"UQR":"1","NME":"Example","DDT":"2026-12-31","DUE":"99,50","CUR":"eur","PT":"pg","ACC":"1234567-4"}"#;
    let got = qr::read(loose, today()).unwrap();
    assert_eq!(got.due_date, Some(d(2026, 12, 31)));
    assert_eq!(got.amount, Some(Amount { value: 99.5, currency: "EUR".into() }));
    assert_eq!(got.account.map(|a| a.kind), Some(AccountKind::Plusgiro));
    // IBAN with its bank code.
    let iban = r#"{"uqr":1,"pt":"IBAN","acc":"SE45 5000 0000 0583 9825 7466","bc":"ESSESESS"}"#;
    assert_eq!(qr::read(iban, today()).unwrap().account.map(|a| a.display()), Some("IBAN SE45 5000 0000 0583 9825 7466 (BIC ESSESESS)".into()));
    // Wrong check digits leave the account out.
    assert!(qr::read(r#"{"uqr":1,"pt":"BG","acc":"5050-5057","nme":"X"}"#, today()).unwrap().account.is_none());
    // Not this format: no `uqr`, or not JSON.
    assert!(qr::read(r#"{"nme":"X"}"#, today()).is_none());
    assert!(qr::read("{nope", today()).is_none());
}

// --- The text -----------------------------------------------------------

#[test]
fn iban_and_rf_anywhere() {
    let got = text::iban_rf("Betala till IBAN: SE45 5000 0000 0583 9825 7466 BIC: ESSESESS\nReferens RF18 5390 0754 7034 tack");
    assert_eq!(got.account.unwrap().display(), "IBAN SE45 5000 0000 0583 9825 7466 (BIC ESSESESS)");
    assert_eq!(got.reference.unwrap().value, "RF18539007547034");
    // Run into the next word, and a wrong one before a right one.
    let got = text::iban_rf("IBAN GB82 WEST 1234 5698 7654 32GBP\nalso FI2112345600000786 FI2112345600000785");
    assert_eq!(got.account.unwrap().number, "GB82WEST12345698765432");
    assert_eq!(text::iban_rf("Kontonummer SE45 5000 0000 0583 9825 7467").account, None);
    assert_eq!(text::iban_rf("RF19 5390 0754 7034").reference, None);
}

#[test]
fn giro_numbers_after_their_labels() {
    assert_eq!(text::giro("Bankgiro: 5050-5056").account, Some(bg("50505056")));
    assert_eq!(text::giro("BG 123-4566").account, Some(bg("1234566")));
    assert_eq!(text::giro("Bankgironummer 50505056\n").account, Some(bg("50505056")));
    assert_eq!(text::giro("Bankgiro 5050-5057").account, None, "Luhn");
    assert_eq!(text::giro("Telefon 5050-5056").account, None, "no label");
    let pg = text::giro("Plusgiro: 123 45 67-4").account.unwrap();
    assert_eq!((pg.kind, pg.number.as_str()), (AccountKind::Plusgiro, "12345674"));
    assert_eq!(text::giro("Postgiro 1234567-4").account.map(|a| a.number), Some("12345674".into()));
    assert_eq!(text::giro("PG 1234567-5").account, None);
    // A Bankgiro before a PlusGiro, whichever comes first.
    assert_eq!(text::giro("Plusgiro 123 45 67-4  Bankgiro 5050-5056").account.map(|a| a.kind), Some(AccountKind::Bankgiro));
    // In a table: the number under its header.
    assert_eq!(text::giro("Bankgiro      OCR\n5050-5056     1234567890128").account, Some(bg("50505056")));
}

/// A text and the due date, amount and reference read from it.
type Case<'a> = (&'a str, Option<NaiveDate>, Option<f64>, Option<&'a str>);

#[test]
fn labelled_values_in_several_languages() {
    let cases: &[Case] = &[
        ("Faktura\nFakturadatum 2026-11-28\nFörfallodatum 2026-12-28\nOCR-nummer: 1234567890128\nAtt betala 1 250,00 kr", Some(d(2026, 12, 28)), Some(1250.0), Some("1234567890128")),
        ("Fakturadatum 1/12/2026 Förfallodatum 31/12/2026", Some(d(2026, 12, 31)), None, None),
        ("Fakturadatum      Förfallodatum      OCR               Att betala\n2026-11-28        2026-12-28         1234567890128     1 250,00\n", Some(d(2026, 12, 28)), Some(1250.0), Some("1234567890128")),
        ("INVOICE\nInvoice date: 03/11/2026\nDue date: 03/12/2026\nAmount due: EUR 99.00", Some(d(2026, 12, 3)), Some(99.0), None),
        ("Rechnung\nFällig am 15.01.2027\nZu zahlen: 1.234,50 €\nVerwendungszweck: RE-2026-1001", Some(d(2027, 1, 15)), Some(1234.5), Some("RE-2026-1001")),
        ("Lasku\nEräpäivä 31.12.2026\nMaksettava yhteensä 45,90 EUR\nViitenumero 12345 67890", Some(d(2026, 12, 31)), Some(45.9), Some("1234567890")),
        ("Faktura\nForfaldsdato: 31-12-2026\nAt betale: 500,00 DKK", Some(d(2026, 12, 31)), Some(500.0), None),
        ("Forfallsdato 31.12.2026\nÅ betale 1 000,00\nKID: 1234567890128", Some(d(2026, 12, 31)), Some(1000.0), Some("1234567890128")),
        ("Factuur\nVervaldatum: 31-12-2026\nTe betalen: € 75,00\nBetalingskenmerk 1234 5678 9012 3456", Some(d(2026, 12, 31)), Some(75.0), Some("1234567890123456")),
        ("Facture\nDate d'échéance : 31/12/2026\nNet à payer : 120,00 €", Some(d(2026, 12, 31)), Some(120.0), None),
        ("Fattura\nScadenza 31/12/2026\nTotale da pagare € 80,00", Some(d(2026, 12, 31)), Some(80.0), None),
        ("Factura\nFecha de vencimiento: 31/12/2026\nTotal a pagar: 60,00 €", Some(d(2026, 12, 31)), Some(60.0), None),
        ("Fatura\nData de vencimento 31/12/2026\nValor a pagar 70,00 €", Some(d(2026, 12, 31)), Some(70.0), None),
        ("Счёт\nСрок оплаты: 31.12.2026\nИтого к оплате: 1 500,00 руб.", Some(d(2026, 12, 31)), Some(1500.0), None),
    ];
    for (text, due, amount, reference) in cases {
        let got = text::labelled(text, today());
        assert_eq!(got.due_date, *due, "due in {text}");
        assert_eq!(got.amount.as_ref().map(|a| a.value), *amount, "amount in {text}");
        assert_eq!(got.reference.as_ref().map(|r| r.value.as_str()), *reference, "reference in {text}");
    }
}

#[test]
fn labelled_details() {
    // Currencies.
    let a = |t: &str| text::labelled(t, today()).amount;
    assert_eq!(a("Att betala: 1 250,00 kr"), Some(sek(1250.0)));
    assert_eq!(a("Att betala SEK 1250.00"), Some(sek(1250.0)));
    assert_eq!(a("Amount due $1,250.50"), Some(Amount { value: 1250.5, currency: "USD".into() }));
    assert_eq!(a("Att betala 300:-"), Some(sek(300.0)));
    // The strong label wins over a total, wherever it is; a total alone: the last one.
    assert_eq!(a("Totalt 1 000,00\nAtt betala 1 250,00").map(|a| a.value), Some(1250.0));
    assert_eq!(a("Summa 100,00\nMoms 25,00\nTotalt 125,00").map(|a| a.value), Some(125.0));
    // A label with something else after it is not the amount.
    assert_eq!(a("Att betala senast 2026-12-31"), None);
    assert_eq!(a("Totalt exkl. moms 1 000,00"), None);
    // A due date years away (a typo, a contract's end) is not taken.
    assert_eq!(text::labelled("Förfallodatum 2036-12-31", today()).due_date, None);
    // An OCR number without a right check digit is still a reference.
    let r = text::labelled("OCR 1234567890127", today()).reference.unwrap();
    assert_eq!((r.kind, r.value.as_str()), (ReferenceKind::Other, "1234567890127"));
    // OCR digits run into an amount: the Luhn-valid part.
    assert_eq!(text::labelled("OCR 1234567890128 1 250,00", today()).reference, Some(ocr("1234567890128")));
    // A person's reference is not a payment reference.
    assert_eq!(text::labelled("Er referens: Alice Example", today()).reference, None);
    // The payee.
    assert_eq!(text::labelled("Betalningsmottagare: Example Energi AB   Org.nr 556000-0000", today()).payee.as_deref(), Some("Example Energi AB"));
    // In a table: the name under its header, not the next header.
    assert_eq!(text::labelled("Payee  Due date\nExample Ltd  2026-12-31", today()).payee.as_deref(), Some("Example Ltd"));
}

// --- Priority ------------------------------------------------------------

#[test]
fn qr_then_slip_then_text() {
    let text = "Förfallodatum 2026-12-30\nAtt betala 1 000,00 kr\nBankgiro 123-4566\nOCR 1234567890128\n\
                # 9876543210 #   1250 00   0 >   50505056 #41#\n";
    let only_text = read(text, &[], today());
    // The slip line beats the labelled text for the account and amount;
    // its reference 9876543210 has no right check digit, so the label's wins.
    assert_eq!(only_text.account, Some(bg("50505056")));
    assert_eq!(only_text.amount, Some(sek(1250.0)));
    assert_eq!(only_text.reference, Some(ocr("1234567890128")));
    assert_eq!(only_text.due_date, Some(d(2026, 12, 30)));
    // A QR code beats both; what it lacks comes from the text.
    let qr = r#"{"uqr":1,"ddt":"20261231","due":1300,"pt":"BG","acc":"123-4566"}"#.to_string();
    let with_qr = read(text, &[qr, "not a payment code".into()], today());
    assert_eq!(with_qr.due_date, Some(d(2026, 12, 31)));
    assert_eq!(with_qr.amount, Some(sek(1300.0)));
    assert_eq!(with_qr.account, Some(bg("1234566")));
    assert_eq!(with_qr.reference, Some(ocr("1234567890128")));
    // Nothing at all.
    assert!(read("Hello, world", &[], today()).is_empty());
    assert!(read("", &[], today()).is_empty());
}

// --- Writing -------------------------------------------------------------

fn conn() -> rusqlite::Connection {
    crate::db::pool::open_test_db()
}

fn file(c: &rusqlite::Connection, name: &str) -> i64 {
    let content = NewContent { sha256: "ab".repeat(32), size: 3, mime: "application/pdf".into(), created_by: "web".into(), note: None, source: "upload".into() };
    fdb::add_file(c, None, name, &content, OnExisting::Rename, None, crate::files::now()).unwrap().0.id
}

fn invoice() -> Details {
    Details {
        due_date: Some(d(2026, 12, 31)),
        amount: Some(sek(1250.5)),
        account: Some(bg("50505056")),
        reference: Some(ocr("1234567890128")),
        payee: Some("Example Energi AB".into()),
    }
}

fn value(c: &rusqlite::Connection, f: i64, name: &str) -> Option<(String, String)> {
    ds::values(c, f).unwrap().into_iter().find(|v| v.name == name).map(|v| (v.value, v.currency))
}

#[test]
fn fields_are_made_in_the_language_and_kept_by_id() {
    let c = conn();
    let f = file(&c, "bill.pdf");
    assert_eq!(apply::apply(&c, f, &invoice(), "sv", false, 1).unwrap(), 5);
    let defs = ds::field_defs(&c).unwrap();
    let kinds: Vec<(&str, &str)> = defs.iter().map(|d| (d.name.as_str(), d.kind.as_str())).collect();
    assert_eq!(
        kinds,
        [("Förfallodatum", "date"), ("Att betala", "monetary"), ("Betalkonto", "string"), ("Betalningsreferens", "string"), ("Betalningsmottagare", "string")]
    );
    assert_eq!(value(&c, f, "Att betala"), Some(("1250.50".into(), "SEK".into())));
    assert_eq!(value(&c, f, "Betalkonto").unwrap().0, "Bankgiro 5050-5056");
    // Renamed by the user: still used, no new field.
    let due = defs[0].id;
    ds::update_field(&c, due, Some("Pay by"), None, None).unwrap();
    let g = file(&c, "bill2.pdf");
    apply::apply(&c, g, &invoice(), "en", false, 2).unwrap();
    assert_eq!(ds::field_defs(&c).unwrap().len(), 5);
    assert_eq!(value(&c, g, "Pay by").unwrap().0, "2026-12-31");
    // Deleted by the user: the automatic reading leaves it out; the button
    // (recreate) makes it again, in the language given.
    ds::delete_field(&c, due).unwrap();
    let h = file(&c, "bill3.pdf");
    apply::apply(&c, h, &invoice(), "en", false, 3).unwrap();
    assert_eq!(ds::field_defs(&c).unwrap().len(), 4);
    apply::apply(&c, h, &invoice(), "en", true, 4).unwrap();
    assert_eq!(value(&c, h, "Due date").unwrap().0, "2026-12-31");
}

#[test]
fn an_existing_field_of_the_name_is_taken_over_and_another_kind_is_not() {
    let c = conn();
    let mine = ds::add_field(&c, "Due date", "date", &[], "", 1).unwrap();
    ds::add_field(&c, "Payee", "number", &[], "", 1).unwrap();
    let f = file(&c, "bill.pdf");
    apply::apply(&c, f, &invoice(), "en", false, 1).unwrap();
    assert_eq!(ds::values(&c, f).unwrap().iter().find(|v| v.field_id == mine).unwrap().value, "2026-12-31");
    assert_eq!(value(&c, f, "Payee (2)").unwrap().0, "Example Energi AB");
}

#[test]
fn values_the_user_set_are_never_replaced() {
    let c = conn();
    let f = file(&c, "bill.pdf");
    apply::apply(&c, f, &Details { due_date: Some(d(2026, 12, 30)), amount: Some(sek(10.0)), ..Default::default() }, "en", false, 1).unwrap();
    let doc = ds::document(&c, f).unwrap();
    assert_eq!(doc.payment_auto.len(), 2, "both read");
    // The user changes the amount.
    let amount = ds::field_by_name(&c, "Amount to pay").unwrap().unwrap().id;
    ds::apply(&c, f, &DocChange { fields: Some(vec![DocFieldChange { field_id: amount, value: Some("12".into()), currency: None }]), ..Default::default() }, 2).unwrap();
    assert_eq!(ds::document(&c, f).unwrap().payment_auto.len(), 1);
    // Read again (the QR code, the button): the date read before is
    // replaced, the user's amount is not; an empty field is filled.
    let n = apply::apply(&c, f, &invoice(), "en", true, 3).unwrap();
    assert_eq!(n, 4);
    assert_eq!(value(&c, f, "Due date").unwrap().0, "2026-12-31");
    assert_eq!(value(&c, f, "Amount to pay").unwrap().0, "12.00");
    // The correspondent is not touched.
    assert_eq!(ds::document(&c, f).unwrap().summary.correspondent, None);
    // Nothing found: nothing written, no field made.
    let g = file(&c, "empty.pdf");
    assert_eq!(apply::apply(&c, g, &Details::default(), "en", true, 4).unwrap(), 0);
    // A file deleted for good takes what was remembered with it.
    fdb::purge(&c, &[f]).unwrap();
    apply::apply(&c, g, &invoice(), "en", true, 5).unwrap();
    let left: i64 = c.query_row("SELECT COUNT(*) FROM user_meta WHERE key LIKE 'files.payment_auto.%'", [], |r| r.get(0)).unwrap();
    assert_eq!(left, 1);
}

// --- Rules and new files -------------------------------------------------

use crate::files::docs::rules::{self, DocRuleAction, DocRuleBody, DocRuleCondition, Facts};
use crate::files::docs::store::{DocError, List, RegexWhy};

fn rule(actions: Vec<DocRuleAction>) -> DocRuleBody {
    DocRuleBody {
        name: "Bills".into(),
        enabled: true,
        match_all: true,
        stop: false,
        conditions: vec![DocRuleCondition { kind: "text".into(), value: "faktura".into(), folder_id: None }],
        actions,
    }
}

fn from_text(field: i64, re: &str) -> DocRuleAction {
    DocRuleAction { kind: "field_text".into(), id: Some(field), tag_id: None, value: Some(re.into()) }
}

#[test]
fn set_field_from_text_is_checked_and_converts_to_the_fields_kind() {
    let c = conn();
    let customer = ds::add_field(&c, "Customer no", "string", &[], "", 1).unwrap();
    let delivered = ds::add_field(&c, "Delivered", "date", &[], "", 1).unwrap();
    let freight = ds::add_field(&c, "Freight", "monetary", &[], "", 1).unwrap();
    assert_eq!(rules::create(&c, &rule(vec![from_text(customer, r"Kundnummer\s*\d+")]), 1), Err(DocError::Regex(RegexWhy::NoGroup)));
    assert_eq!(rules::create(&c, &rule(vec![from_text(customer, r"Kundnummer\s*(\d+")]), 1), Err(DocError::Regex(RegexWhy::Invalid)));
    assert_eq!(rules::create(&c, &rule(vec![from_text(customer, "")]), 1), Err(DocError::Regex(RegexWhy::Invalid)));
    assert!(matches!(rules::create(&c, &rule(vec![from_text(999, r"(\d+)")]), 1), Err(DocError::Invalid(_))));
    let pay = DocRuleAction { kind: "payment".into(), id: None, tag_id: None, value: None };
    rules::create(
        &c,
        &rule(vec![from_text(customer, r"Kundnummer:?\s*(\d+)"), from_text(delivered, r"Levererad\s+(.+)"), from_text(freight, r"Frakt\s+(.+)"), pay]),
        1,
    )
    .unwrap();
    let f = file(&c, "bill.pdf");
    let text = "Faktura\nKundnummer: 445566\nLevererad 14 mars 2026\nFrakt 49,00 kr\n";
    let applied = rules::run(&c, f, &Facts { name: "bill.pdf", folders: &[], text, sender: None }, 2).unwrap();
    assert!(applied.payment && applied.skipped.is_empty());
    assert_eq!(value(&c, f, "Customer no").unwrap().0, "445566");
    assert_eq!(value(&c, f, "Delivered").unwrap().0, "2026-03-14");
    assert_eq!(value(&c, f, "Freight"), Some(("49.00".into(), "SEK".into())));
    // Nothing found: nothing set, no Activity log line.
    let g = file(&c, "other.pdf");
    let applied = rules::run(&c, g, &Facts { name: "other.pdf", folders: &[], text: "Faktura utan nummer", sender: None }, 3).unwrap();
    assert!(applied.skipped.is_empty() && ds::values(&c, g).unwrap().is_empty());
}

#[test]
fn invoices_get_their_payment_details_once_their_text_is_read() {
    let c = conn();
    let t = ds::add_named(&c, List::Types, "Faktura", 1).unwrap();
    rules::create(&c, &rule(vec![DocRuleAction { kind: "type".into(), id: Some(t), tag_id: None, value: None }]), 1).unwrap();
    let f = file(&c, "bill.pdf");
    let today = chrono::Utc::now().date_naive();
    let due = (today + chrono::Days::new(30)).format("%Y-%m-%d").to_string();
    crate::files::docs::auto::process_one(&c, f, &format!("Faktura\nFörfallodatum {due}\nAtt betala 100,00 kr"), today, 5).unwrap();
    assert_eq!(value(&c, f, "Due date").unwrap().0, due);
    assert_eq!(value(&c, f, "Amount to pay").unwrap().0, "100.00");
    // Not an invoice (no rule made it one): nothing read.
    let g = file(&c, "receipt.pdf");
    crate::files::docs::auto::process_one(&c, g, "Kvitto\nAtt betala 100,00 kr", today, 6).unwrap();
    assert!(ds::values(&c, g).unwrap().is_empty());
}

// --- Found: sources, strength, kept for the details ------------------------

#[test]
fn each_value_says_where_it_came_from_and_strength_needs_an_anchor_and_a_sum_or_date() {
    let text = "Förfallodatum 2026-12-30\nOCR 1234567890128\n# 9876543210 #   1250 00   0 >   50505056 #41#\n";
    let f = read_found(text, &[], today());
    assert_eq!(f.sources.account, Some(Source::Slip));
    assert_eq!(f.sources.amount, Some(Source::Slip));
    assert_eq!(f.sources.reference, Some(Source::Text));
    assert_eq!(f.sources.due_date, Some(Source::Text));
    assert!(f.strong());
    let qr = r#"{"uqr":1,"ddt":"20261231","due":1300,"pt":"BG","acc":"123-4566"}"#.to_string();
    let f = read_found("", &[qr], today());
    assert_eq!((f.sources.account, f.sources.due_date), (Some(Source::Qr), Some(Source::Qr)));
    assert!(f.strong());
    // A checked account in the text with an amount: strong.
    assert!(read_found("Bankgiro 5050-5056\nAtt betala 99,00 kr", &[], today()).strong());
    // An amount alone, or a reference from the text with it: weak.
    assert!(!read_found("Att betala 99,00 kr", &[], today()).strong());
    assert!(!read_found("OCR 1234567890128\nAtt betala 99,00 kr", &[], today()).strong());
    // An account without an amount or a due date: weak.
    assert!(!read_found("Bankgiro 5050-5056", &[], today()).strong());
}

#[test]
fn items_are_what_the_fields_get_and_what_to_paste() {
    let f = Found {
        details: Details {
            account: Some(Account { kind: AccountKind::Iban, number: "SE4550000000058398257466".into(), bic: Some("ESSESESS".into()) }),
            reference: Some(Reference { kind: ReferenceKind::Rf, value: "RF18539007547034".into() }),
            ..invoice()
        },
        sources: Sources { account: Some(Source::Qr), ..Default::default() },
        ..Default::default()
    };
    let items = found::items_of(&f);
    let roles: Vec<&str> = items.iter().map(|i| i.role.as_str()).collect();
    assert_eq!(roles, ["due", "amount", "account", "reference", "payee"]);
    assert_eq!((items[1].value.as_str(), items[1].currency.as_deref()), ("1250.50", Some("SEK")));
    let acc = &items[2];
    assert_eq!(acc.value, "IBAN SE45 5000 0000 0583 9825 7466 (BIC ESSESESS)");
    assert_eq!((acc.copy.as_str(), acc.kind.as_deref(), acc.bic.as_deref(), acc.source.as_str()), ("SE4550000000058398257466", Some("iban"), Some("ESSESESS"), "qr"));
    assert_eq!((items[3].value.as_str(), items[3].copy.as_str()), ("RF18 5390 0754 7034", "RF18539007547034"));
    let bg = found::items_of(&Found { details: invoice(), ..Default::default() });
    assert_eq!((bg[2].copy.as_str(), bg[2].source.as_str()), ("5050-5056", "text"));
}

#[test]
fn strong_details_are_written_for_any_file_and_weak_ones_only_kept() {
    let c = conn();
    let today = chrono::Utc::now().date_naive();
    let f = file(&c, "statement.pdf");
    crate::files::docs::auto::process_one(&c, f, "Bankgiro 5050-5056\nAtt betala 250,00 kr", today, 5).unwrap();
    assert_eq!(value(&c, f, "Payment account").unwrap().0, "Bankgiro 5050-5056");
    assert_eq!(value(&c, f, "Amount to pay").unwrap().0, "250.00");
    let kept = found::cached(&c, f).unwrap().unwrap();
    assert!(kept.strong && kept.qr.is_none());
    let v = found::view(&c, f, kept.items, kept.strong, None).unwrap();
    assert!(v.items.iter().all(|i| i.saved && i.other.is_none()));

    // Weak: kept for the details, not written.
    let g = file(&c, "letter.pdf");
    crate::files::docs::auto::process_one(&c, g, "Hej!\nAtt betala 99,00 kr", today, 6).unwrap();
    assert!(ds::values(&c, g).unwrap().is_empty());
    let kept = found::cached(&c, g).unwrap().unwrap();
    assert!(!kept.strong);
    assert_eq!(kept.items.len(), 1);
    assert!(!found::view(&c, g, kept.items.clone(), false, None).unwrap().items[0].saved);
    // A value the user set is shown as theirs.
    let amount = ds::field_by_name(&c, "Amount to pay").unwrap().unwrap().id;
    ds::apply(&c, g, &DocChange { fields: Some(vec![DocFieldChange { field_id: amount, value: Some("90".into()), currency: None }]), ..Default::default() }, 7).unwrap();
    let item = &found::view(&c, g, kept.items, false, None).unwrap().items[0];
    assert_eq!((item.saved, item.other.as_deref()), (false, Some("90.00")));

    // Deleted for good: what was kept goes too.
    fdb::purge(&c, &[f, g]).unwrap();
    apply::forget_gone(&c).unwrap();
    let left: i64 = c.query_row("SELECT COUNT(*) FROM user_meta WHERE key LIKE 'files.payment_found.%'", [], |r| r.get(0)).unwrap();
    assert_eq!(left, 0);
}

#[test]
fn a_header_rows_values_shifted_by_a_word_before_them() {
    // OCR'd text (single spaces, as Paperless-ngx keeps it): the value line
    // starts with a word the header row doesn't have, so every value stands
    // right of its label. Each label reaches to the next label on its row.
    let text = "OCR/Fakturanummer Förfallodag Belopp att betala\nFaktura 1234567890128 2026-12-31 136,00 SEK\n";
    let got = text::labelled(text, today());
    assert_eq!(got.reference, Some(ocr("1234567890128")));
    assert_eq!(got.due_date, NaiveDate::from_ymd_opt(2026, 12, 31));
    assert_eq!(got.amount, Some(sek(136.0)));
    // A label alone on its row keeps to its own column.
    let alone = text::labelled("Förfallodatum\nFaktura 2026-12-31\n", today());
    assert_eq!(alone.due_date, NaiveDate::from_ymd_opt(2026, 12, 31), "within the column reach");
}

// --- Layouts seen in OCR'd bookkeeping documents ----------------------------
// Synthetic text in the layouts found; made-up names and numbers.

#[test]
fn a_reference_is_not_a_date_nor_a_name_after_it() {
    // A receipt's table: the period's dates under the first header, the
    // reference under the second, further right.
    let text = "Gäller perioden Betalningsreferens\n2026-11-01 - 2026-12-01 4f2a9c81d3e5b706\n";
    assert_eq!(text::labelled(text, today()).reference.map(|r| r.value), Some("4f2a9c81d3e5b706".into()));
    let letters = "Gäller perioden Betalningsreferens\n2026-11-01 - 2026-12-01 QWERTYUIOPASDFGHJKLZXCVBNM\n";
    assert_eq!(text::labelled(letters, today()).reference, None, "a date is no reference");
    // The payer's name after the number on the line under the label.
    assert_eq!(text::labelled("Referensnummer 1234567890128 EXAMPLE AB", today()).reference.map(|r| r.value), Some("1234567890128".into()));
    assert_eq!(text::labelled("Betalningsreferens RF18 5390 0754 7034", today()).reference.map(|r| r.value), Some("RF18539007547034".into()));
    assert_eq!(text::labelled("Viitenumero 12345 67890 Example Oy", today()).reference.map(|r| r.value), Some("1234567890".into()));
}

#[test]
fn an_ocr_number_under_its_label_is_not_a_house_number_beside_it() {
    // The OCR number is printed under its label, right of the address.
    let text = "Fakturamottagare Fakturanummer\nExample AB INV-1001\nAlex Example OCR-nummer\nExamplevägen 59 D 1234567890128\n";
    assert_eq!(text::labelled(text, today()).reference, Some(ocr("1234567890128")));
    assert_eq!(text::labelled("OCR 59", today()).reference, None, "too short");
}

#[test]
fn a_payee_ends_at_the_next_label_and_skips_hints() {
    let p = |t: &str| text::labelled(t, today()).payee;
    assert_eq!(p("Betalningsmottagare Example Bank AB Bankgiro 5050-5056").as_deref(), Some("Example Bank AB"));
    // A slip's box: the hint after the label, the name further down.
    assert_eq!(p("Betalningsmottagare (endast namn)\n\nExample tillhanda senast: 2026-12-30 Example").as_deref(), Some("Example"));
    // Under its header, after the account: the whole name, not its end
    // nearer the label's column.
    assert_eq!(p("Till bankgironr Betalningsmottagare\n5050-5056 Example Finans AB\n").as_deref(), Some("Example Finans AB"));
}

#[test]
fn a_total_without_vat_or_the_vat_is_not_the_amount() {
    let a = |t: &str| text::labelled(t, today()).amount.map(|a| a.value);
    // OCR'd receipt: the ex-VAT total's line below holds the VAT rate.
    assert_eq!(a("Total ex. moms 1 000,00\nMoms 25,00 % 1 250,00 250,00\nTotal ink. moms 1 250,00"), Some(1250.0));
    assert_eq!(a("SUMMA EXKL MOMS 1000.00\nMOMS 25.00% PÅ 1000.00 250.00"), None);
    assert_eq!(a("Totalt 1 250,00\nTotal (exkl. moms)\n1 000,00"), Some(1250.0));
    assert_eq!(a("Summa moms\n250,00"), None);
}

#[test]
fn a_named_total_wins_over_a_bare_total() {
    let a = |t: &str| text::labelled(t, today()).amount;
    assert_eq!(a("Momsgrundande belopp 1 000,00\nMomsbelopp (25%) 250,00\nTotalt belopp (SEK) 1 250,00").map(|a| a.value), Some(1250.0));
    // A card receipt: the total on its own line, a cost split further down.
    let receipt = "Totalbelopp\n1 250,00 SEK\n(Moms 250,00 SEK)\nSpecifikation\nTotal 900,00 100,00 1 000,00\n";
    assert_eq!(a(receipt), Some(sek(1250.0)));
    // In a currency named before it; a page number is no amount.
    assert_eq!(a("Totalt i USD 12,50 US$\nSida 2 av 2"), Some(Amount { value: 12.5, currency: "USD".into() }));
    assert_eq!(a("Totalt i SEK 118,40 kr"), Some(sek(118.4)));
    assert_eq!(a("Summa\nSida 2 av 2"), None);
    assert_eq!(a("Summa 3 st"), None);
    // Under a header in a payment history: a date's day is no amount.
    assert_eq!(a("Amount paid €12.00\nPayment method Date Amount paid Receipt number\nCard - 1234 May 4, 2026 €12.00 1234-5678"), Some(Amount { value: 12.0, currency: "EUR".into() }));
}

#[test]
fn the_amount_after_the_due_date_on_its_line() {
    let got = text::labelled("OSS TILLHANDA (SEK) 2026-12-30 1250.00", today());
    assert_eq!((got.due_date, got.amount), (Some(d(2026, 12, 30)), Some(Amount { value: 1250.0, currency: String::new() })));
    let terms = text::labelled("Förfallodatum 2026-12-30 30 dagar netto", today());
    assert_eq!((terms.due_date, terms.amount), (Some(d(2026, 12, 30)), None));
    // A schedule of instalments: the first row.
    let plan = text::labelled("Förfallodagar Belopp att betala\n17 januari 2027 1 250\n17 februari 2027 1 250\n", today());
    assert_eq!((plan.due_date, plan.amount.map(|a| a.value)), (Some(d(2027, 1, 17)), Some(1250.0)));
}

#[test]
fn label_variants_of_slips_and_footers() {
    // Under its label, a group nearer the label's column is inside it.
    let pg = text::giro("Till PlusGirokonto Avgift\n123 45 67-4\n").account.unwrap();
    assert_eq!((pg.kind, pg.number.as_str()), (AccountKind::Plusgiro, "12345674"));
    assert_eq!(text::giro("BETALNING TILL BANKGIRONR 5050-5056").account, Some(bg("50505056")));
    assert_eq!(text::labelled("OCR/Fakturanummer: 1234567890128", today()).reference, Some(ocr("1234567890128")));
    assert_eq!(text::labelled("OCR Betalningsref. 1234567890128", today()).reference, Some(ocr("1234567890128")));
}

// --- Receipts and direct debit ---------------------------------------------
// Made-up shops and numbers; the account's and the OCR number's check digits
// fit.

fn usd(v: f64) -> Amount {
    Amount { value: v, currency: "USD".into() }
}

#[test]
fn a_receipt_reports_what_was_paid_and_its_vat_only() {
    let text = "Example AB\nKvitto\nKvittonummer 4711\nBankgiro 5050-5056\nBetalningsmottagare Example AB\nTotalt 199,00 kr\nVarav moms 25% 39,80\nBetalt med kort\n";
    let f = read_found(text, &[], today());
    assert_eq!(f.kind, Kind::Receipt);
    assert_eq!(f.details, Details::default(), "nothing to pay");
    assert_eq!((f.paid.clone(), f.vat.clone()), (Some(sek(199.0)), Some(sek(39.8))));
    assert!(!f.strong(), "a checked account and an amount: still not written");
    let items = found::items_of(&f);
    let got: Vec<(&str, &str)> = items.iter().map(|i| (i.role.as_str(), i.value.as_str())).collect();
    assert_eq!(got, [("paid", "199.00"), ("vat", "39.80")]);
    assert_eq!((items[1].currency.as_deref(), items[1].source.as_str()), (Some("SEK"), "text"));
    // In English and German.
    let en = read_found("Receipt from Example Ltd\nAmount paid $12.00\nVAT (20%) $2.00\n", &[], today());
    assert_eq!((en.kind, en.paid, en.vat), (Kind::Receipt, Some(usd(12.0)), Some(usd(2.0))));
    let de = read_found("Quittung\nGesamtbetrag 11,90 EUR\nMwSt. 19% 1,90 EUR\n", &[], today());
    assert_eq!(de.vat.map(|v| (v.value, v.currency)), Some((1.9, "EUR".to_string())));
    // No VAT printed: what was paid alone.
    let plain = read_found("KVITTO\nSumma 85,00\n", &[], today());
    assert_eq!((plain.kind, plain.paid.map(|p| p.value), plain.vat), (Kind::Receipt, Some(85.0), None));
}

#[test]
fn a_receipts_vat_of_several_rates_is_added_up() {
    let v = |t: &str| text::vat(t).map(|a| a.value);
    assert_eq!(v("Moms 25% 20,00\nMoms 12% 5,36\n"), Some(25.36));
    // The same rate again (a copy at the foot): once.
    assert_eq!(v("Moms 25% 20,00\nMoms 12% 5,36\nMoms 25% 20,00\n"), Some(25.36));
    // A line of all rates wins.
    assert_eq!(v("Moms 25% 20,00\nMoms 12% 5,00\nSumma moms 25,36\n"), Some(25.36));
    assert_eq!(v("MOMS 12,00 % 5,36\nMoms totalt: 5,36\n"), Some(5.36));
    // A VAT table's row (net, VAT, gross) is no VAT line; nor a sum without VAT.
    assert_eq!(v("Moms 25,00 % 1 000,00 250,00 1 250,00\n"), None);
    assert_eq!(v("Totalt exkl. moms 1 000,00\nNetto 1 000,00\n"), None);
    assert_eq!(v("Moms 25%\n"), None);
    // The VAT is less than what was paid, or it is not kept.
    let f = read_found("Kvitto\nTotalt 10,00\nMoms 40,00\n", &[], today());
    assert_eq!((f.paid.map(|p| p.value), f.vat), (Some(10.0), None));
}

#[test]
fn a_receipt_by_its_document_type_or_only_by_words_without_anything_to_pay() {
    // Typed a receipt: one whatever the text says.
    let text = "Förfallodatum 2026-12-30\nOCR 1234567890128\nBankgiro 5050-5056\nAtt betala 99,00 kr\n";
    let typed = read_as(text, &[], today(), true);
    assert!(!typed.strong());
    assert_eq!((typed.kind, typed.by_type, typed.paid.map(|p| p.value)), (Kind::Receipt, true, Some(99.0)));
    // An invoice naming a receipt, with a due date and an OCR number: an invoice.
    let invoice = format!("Faktura\n{text}Spara ditt kvitto.\nBetalt belopp 0,00\n");
    let f = read_found(&invoice, &[], today());
    assert_eq!(f.kind, Kind::Invoice);
    assert!(f.strong());
    // A slip line: an invoice too.
    let slip = "Kvitto\n# 1234567890128 #   1250 00   0 >   50505056 #41#\n";
    assert_eq!(read_found(slip, &[], today()).kind, Kind::Invoice);
    // No receipt words: an invoice.
    assert_eq!(read_found("Bankgiro 5050-5056\nAtt betala 99,00 kr", &[], today()).kind, Kind::Invoice);
    // A word inside another is none (`kvittot`, `unpaid`).
    assert_eq!(read_found("Spara kvittot\nTotal unpaid 99,00", &[], today()).kind, Kind::Invoice);
}

#[test]
fn an_invoice_paid_by_direct_debit_reports_its_due_date_and_amount_only() {
    let body = "Faktura\nFörfallodatum 2026-12-30\nAtt betala 499,00 kr\nBankgiro 5050-5056\nOCR 1234567890128\nBetalningsmottagare Example AB\n";
    for says in [
        "Beloppet dras via autogiro på förfallodagen.",
        "TACK för att du betalar via\nautogiro!",
        "Betalningssätt\nAutogiro",
        "Betalas via Autogiro",
        "Payment method: Direct Debit",
        "Der Betrag wird per SEPA-Lastschrift eingezogen.",
    ] {
        let f = read_found(&format!("{body}{says}\n"), &[], today());
        assert_eq!(f.kind, Kind::DirectDebit, "{says}");
        let got = &f.details;
        assert_eq!((got.due_date, got.amount.clone()), (Some(d(2026, 12, 30)), Some(sek(499.0))), "{says}");
        assert_eq!((got.account.is_none(), got.reference.is_none(), got.payee.is_none()), (true, true, true), "{says}");
        assert!(!f.strong(), "{says}");
        assert_eq!(f.kind.key(), Some("direct_debit"));
        let roles: Vec<String> = found::items_of(&f).into_iter().map(|i| i.role).collect();
        assert_eq!(roles, ["due", "amount"]);
    }
    // An offer to sign up is not paying by it.
    for offer in ["Anslut till autogiro och slipp pappersfakturor!", "Vill du betala via autogiro? Ansök på example.com.", "Autogiro: ansök i din internetbank"] {
        let f = read_found(&format!("{body}{offer}\n"), &[], today());
        assert_eq!(f.kind, Kind::Invoice, "{offer}");
        assert!(f.strong());
    }
    // A QR code does not make it strong either.
    let qr = r#"{"uqr":1,"ddt":"20261231","due":1300,"pt":"BG","acc":"123-4566"}"#.to_string();
    let f = read_found("Betalas via autogiro", &[qr], today());
    assert_eq!((f.kind, f.details.account.is_none(), f.strong()), (Kind::DirectDebit, true, false));
}

#[test]
fn what_rave_wrote_for_a_receipt_or_direct_debit_is_taken_back_and_the_users_stays() {
    let c = conn();
    let f = file(&c, "receipt.pdf");
    apply::apply(&c, f, &invoice(), "en", false, 1).unwrap();
    // The user sets the payee by hand.
    let payee = ds::field_by_name(&c, "Payee").unwrap().unwrap().id;
    ds::apply(&c, f, &DocChange { fields: Some(vec![DocFieldChange { field_id: payee, value: Some("Example Shop".into()), currency: None }]), ..Default::default() }, 2).unwrap();
    // Read again (the readers changed): a receipt.
    let receipt = read_found("Kvitto\nBankgiro 5050-5056\nTotalt 1 250,50 kr\nMoms 250,10\n", &[], today());
    assert_eq!(receipt.kind, Kind::Receipt);
    found::store(&c, f, &"ab".repeat(32), "", None, &receipt).unwrap();
    let left: Vec<(String, String)> = ds::values(&c, f).unwrap().into_iter().map(|v| (v.name, v.value)).collect();
    assert_eq!(left, [("Payee".to_string(), "Example Shop".to_string())]);
    assert!(ds::document(&c, f).unwrap().payment_auto.is_empty());
    let kept = found::cached(&c, f).unwrap().unwrap();
    assert_eq!((kept.kind.as_deref(), kept.strong), (Some("receipt"), false));
    let v = found::view(&c, f, kept.items, kept.strong, kept.kind).unwrap();
    assert_eq!(v.kind.as_deref(), Some("receipt"));
    assert!(v.items.iter().all(|i| !i.saved && i.other.is_none()), "no field for what was paid");

    // Paid by direct debit: the account, reference and payee go; the due
    // date and amount stay.
    let g = file(&c, "autogiro.pdf");
    apply::apply(&c, g, &invoice(), "en", false, 3).unwrap();
    let dd = read_found("Förfallodatum 2026-12-31\nAtt betala 1 250,50 kr\nBetalas via autogiro\n", &[], today());
    found::store(&c, g, &"ab".repeat(32), "", None, &dd).unwrap();
    let mut names: Vec<String> = ds::values(&c, g).unwrap().into_iter().map(|v| v.name).collect();
    names.sort();
    assert_eq!(names, ["Amount to pay", "Due date"]);
    assert_eq!(ds::document(&c, g).unwrap().payment_auto.len(), 2);
}

#[test]
fn a_receipt_is_never_written_to_the_fields_when_its_text_is_read() {
    let c = conn();
    let today = chrono::Utc::now().date_naive();
    let f = file(&c, "receipt.pdf");
    // Strong as an invoice would be (a checked account and an amount).
    crate::files::docs::auto::process_one(&c, f, "Kvitto\nBankgiro 5050-5056\nTotalt 250,00 kr\nVarav moms 50,00\n", today, 5).unwrap();
    assert!(ds::values(&c, f).unwrap().is_empty());
    let kept = found::cached(&c, f).unwrap().unwrap();
    assert_eq!(kept.kind.as_deref(), Some("receipt"));
    assert_eq!(kept.items.iter().map(|i| i.role.as_str()).collect::<Vec<_>>(), ["paid", "vat"]);
    // Kept apart from the same text read as an invoice.
    assert_ne!(found::text_key("x", true), found::text_key("x", false));
}

// --- Norway, Finland, Denmark, Switzerland (board card #237) ----------------
//
// Check digits from the published examples (Finance Finland's bank bar code
// guide, Nets' FI card specifications, SIX's QR-bill guidelines); names,
// addresses and the other numbers made up.

fn eur(v: f64) -> Amount {
    Amount { value: v, currency: "EUR".into() }
}

/// Finance Finland's test invoices 1 and 8 (version 4) and 2 (version 5).
const FI_V4_1: &str = "479440520200360820048831500000000868516259619897100612";
const FI_V4_8: &str = "439363630020924920000010300000000000000590738390230311";
const FI_V5_2: &str = "558101710000001220004829906000000559582243294671100131";

#[test]
fn finnish_virtual_bar_code() {
    let v4 = lines::barcode(FI_V4_1, today()).unwrap();
    assert_eq!(v4.account.unwrap().display(), "IBAN FI79 4405 2020 0360 82");
    assert_eq!(v4.amount, Some(eur(4883.15)));
    let r = v4.reference.unwrap();
    assert_eq!((r.kind, r.display()), (ReferenceKind::FiReference, "86851 62596 19897".to_string()));
    // Its due date (2010) is years away; invoice 8's (2023) is not.
    assert_eq!(v4.due_date, None);
    assert_eq!(lines::barcode(FI_V4_8, today()).unwrap().due_date, Some(d(2023, 3, 11)));

    let v5 = lines::barcode(FI_V5_2, today()).unwrap();
    assert_eq!(v5.account.unwrap().number, "FI5810171000000122");
    assert_eq!(v5.amount, Some(eur(482.99)));
    assert_eq!(v5.reference.map(|r| r.display()), Some("RF06 5595 8224 3294 671".to_string()));

    // In the text, spaced as printed under "Virtuaaliviivakoodi", with a due
    // date next year and nothing to pay given (the payer fills it in).
    let code = format!("{}00000000{}261231", &FI_V4_1[..17], &FI_V4_1[25..48]);
    let spaced: String = code.as_bytes().chunks(6).map(|c| std::str::from_utf8(c).unwrap()).collect::<Vec<_>>().join(" ");
    let got = read_found(&format!("Lasku\nExample Oy\nVirtuaaliviivakoodi / Virtuell streckkod\n{spaced}\n"), &[], today());
    assert_eq!(got.details.due_date, Some(d(2026, 12, 31)));
    assert_eq!(got.details.amount, None);
    assert_eq!(got.sources.account, Some(Source::Slip));
    assert!(got.strong());

    // A misread digit in the IBAN or the reference: not taken.
    let bad_iban = format!("{}{}{}", &FI_V4_1[..5], "9", &FI_V4_1[6..]);
    assert!(lines::barcode(&bad_iban, today()).is_none());
    let bad_ref = format!("{}8", &FI_V4_1[..47]);
    assert!(lines::barcode(&format!("{bad_ref}{}", &FI_V4_1[48..]), today()).is_none());
    // Not version 4 or 5, or the reserve not zeros.
    assert!(lines::barcode(&format!("2{}", &FI_V4_1[1..]), today()).is_none());
    assert!(lines::fi_barcode(&format!("{}1{}", &FI_V4_1[..25], &FI_V4_1[26..]), today()).is_empty());
    // 54 digits inside a longer number are not one.
    assert!(lines::fi_barcode(&format!("1{FI_V4_1}"), today()).is_empty());
}

#[test]
fn finnish_invoice_text() {
    let text = "LASKU\nExample Oy\nSaajan tilinumero / Mottagarens kontonummer  FI58 1017 1000 0001 22\n\
                Saaja / Mottagare  Example Oy\nViitenumero / Referensnummer  55958 22432 94671\n\
                Eräpäivä / Förfallodag  31.12.2026\nEuro  482,99\n";
    let got = read_found(text, &[], today());
    let d0 = &got.details;
    assert_eq!(d0.account.as_ref().map(|a| a.number.as_str()), Some("FI5810171000000122"));
    assert_eq!(d0.reference.as_ref().map(|r| (r.kind, r.value.as_str())), Some((ReferenceKind::FiReference, "559582243294671")));
    assert_eq!(d0.due_date, Some(d(2026, 12, 31)));
    assert_eq!(d0.amount.as_ref().map(|a| a.value), Some(482.99));
    assert_eq!(d0.payee.as_deref(), Some("Example Oy"));
    assert!(got.strong());

    // A Finnish invoice in Swedish: `Referens` gives a checked reference.
    let sv = text::labelled("Faktura\nFörfallodag 31.12.2026\nReferens 55958 22432 94671\n", today());
    assert_eq!(sv.reference.map(|r| r.kind), Some(ReferenceKind::FiReference));
    // A person's reference, or digits without the check digit: none.
    assert_eq!(text::labelled("Vår referens 55958 22432 94671", today()).reference, None);
    assert_eq!(text::labelled("Referens 55958 22432 94672", today()).reference, None);
    assert_eq!(text::labelled("Referens: Alice Example", today()).reference, None);
}

#[test]
fn norwegian_kid_and_account() {
    let text = "FAKTURA\nExample AS\nKontonummer  1234.56.78903\nKID  1234567890128\nForfallsdato  31.12.2026\nÅ betale  1 250,00 NOK\n";
    let got = read_found(text, &[], today());
    let d0 = &got.details;
    let a = d0.account.as_ref().unwrap();
    assert_eq!((a.kind, a.display()), (AccountKind::NoAccount, "Kontonummer 1234.56.78903".to_string()));
    assert_eq!(d0.reference, Some(Reference { kind: ReferenceKind::Kid, value: "1234567890128".into() }));
    assert_eq!(d0.amount, Some(Amount { value: 1250.0, currency: "NOK".into() }));
    assert_eq!(d0.due_date, Some(d(2026, 12, 31)));
    assert!(got.strong());
    let items = found::items_of(&got);
    let acc = items.iter().find(|i| i.role == "account").unwrap();
    assert_eq!((acc.kind.as_deref(), acc.copy.as_str()), (Some("no_account"), "12345678903"));

    // MOD11 KID, spaced account, a giro's table.
    assert_eq!(text::labelled("KID-nummer: 12345678903", today()).reference.map(|r| r.kind), Some(ReferenceKind::Kid));
    assert_eq!(text::giro("Til konto 1234 56 78903").account.map(|a| a.number), Some("12345678903".into()));
    let giro = "Beløp            Til konto\n1 250,00         1234.56.78903\n";
    assert_eq!(text::giro(giro).account.map(|a| a.number), Some("12345678903".into()));
    // A wrong check digit: no account, and a KID without one is a plain reference.
    assert_eq!(text::giro("Kontonummer 1234.56.78904").account, None);
    assert_eq!(text::labelled("KID 1234567890127", today()).reference.map(|r| r.kind), Some(ReferenceKind::Other));
    // A KID is the whole run of digits, and at least five long: not the
    // first groups whose check digit happens to pass, nor a short number.
    assert_eq!(
        text::labelled("KID 1234567890128 5555", today()).reference.map(|r| (r.kind, r.value)),
        Some((ReferenceKind::Other, "1234567890128".into()))
    );
    assert_ne!(text::labelled("KID 18", today()).reference.map(|r| r.kind), Some(ReferenceKind::Kid));
    assert_ne!(text::labelled("KID 300-", today()).reference.map(|r| r.kind), Some(ReferenceKind::Kid));
    // A Swedish account number is not read as a Norwegian one.
    assert_eq!(text::giro("Kontonummer 8327-9 123 456 789-0").account, None);
}

#[test]
fn danish_fi_payment_line() {
    // Nets' +71 example payment ID (its Luhn digit 8).
    let line = "Indbetalingskort\n+71< 026840149965328 +12345678<\n";
    let got = read_found(&format!("Faktura\nExample ApS\nBetalingsdato 31.12.2026\nBeløb 1.250,00 DKK\n{line}"), &[], today());
    let d0 = &got.details;
    let a = d0.account.as_ref().unwrap();
    assert_eq!((a.kind, a.display(), a.copy()), (AccountKind::Fik(71), "FIK +71 12345678".to_string(), "12345678".to_string()));
    assert_eq!(d0.reference, Some(Reference { kind: ReferenceKind::Fik, value: "026840149965328".into() }));
    assert_eq!(d0.due_date, Some(d(2026, 12, 31)));
    assert_eq!(d0.amount, Some(Amount { value: 1250.0, currency: "DKK".into() }));
    assert_eq!((got.sources.account, got.sources.reference), (Some(Source::Slip), Some(Source::Slip)));
    assert!(got.strong());

    // The ID's 16th position as a zero, no spaces.
    assert_eq!(lines::fik("+71<0026840149965328+12345678<").reference.map(|r| r.value), Some("026840149965328".into()));
    // +75: 16 digits (Nets' example ID); +73 and +01: none.
    assert_eq!(lines::fik("+75<0000010400012505+12345678<").reference.map(|r| r.value), Some("0000010400012505".into()));
    let t73 = lines::fik("+73< +12345678<");
    assert_eq!((t73.account.map(|a| a.display()), t73.reference), (Some("FIK +73 12345678".into()), None));
    assert_eq!(lines::fik("+01<+1234567<").account.map(|a| (a.kind_key(), a.display())), Some(("dk_giro", "Giro +01 1234567".into())));
    // Giro +04 and +15 with a 16-digit ID.
    assert!(lines::fik("+04<1234567890123452+1234567<").account.is_some());
    assert!(lines::fik("+15<1234567890123452+1234567<").account.is_some());
    // A wrong check digit, an ID where none belongs, a short creditor.
    assert!(lines::fik("+71<026840149965327+12345678<").is_empty());
    assert!(lines::fik("+73<026840149965328+12345678<").is_empty());
    assert!(lines::fik("+71<026840149965328+1234567<").is_empty());

    // The Danish account by its registration number, never by itself.
    let a = text::giro("Reg.nr. 1234 Kontonr. 0001234567").account.unwrap();
    assert_eq!((a.kind, a.display()), (AccountKind::DkAccount, "Reg.nr. 1234 Kontonr. 0001234567".to_string()));
    assert_eq!(text::giro("Reg.nr./Kontonr. 1234-0001234567").account.map(|a| a.number), Some("1234 0001234567".into()));
    assert_eq!(text::giro("Kontonr. 0001234567").account, None);
    // Not strong by itself: no check digit.
    let weak = read_found("Faktura\nReg.nr. 1234 Kontonr. 0001234567\nAt betale 500,00 DKK\n", &[], today());
    assert!(weak.details.account.is_some() && !weak.strong());
    // An FI card offers Betalingsservice: not paid by direct debit.
    assert_eq!(read_found(&format!("Tilmelding til Betalingsservice\n{line}"), &[], today()).kind, Kind::Invoice);
    assert_eq!(read_found("Beløbet trækkes via Betalingsservice.\nAt betale 500,00 DKK", &[], today()).kind, Kind::DirectDebit);
}

/// A QR-bill's payload (SIX's example numbers): `iban`, the reference type
/// and reference, the billing information.
fn spc(iban: &str, ref_type: &str, reference: &str, billing: &str) -> String {
    let creditor = ["S", "Example AG", "Examplestrasse", "1", "8000", "Zürich", "CH"].join("\n");
    let debtor = ["S", "Alice Example", "Examplegasse", "2", "3000", "Bern", "CH"].join("\n");
    format!("SPC\r\n0200\r\n1\r\n{iban}\r\n{}\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n1949.75\r\nCHF\r\n{}\r\n{ref_type}\r\n{reference}\r\nOrder of 15 December 2026\r\nEPD\r\n{billing}", creditor.replace('\n', "\r\n"), debtor.replace('\n', "\r\n"))
}

#[test]
fn swiss_qr_bill() {
    let qrr = spc("CH4431999123000889012", "QRR", "210000000003139471430009017", "//S1/10/10201409/11/261215/40/0:30");
    let got = qr::read(&qrr, today()).unwrap();
    assert_eq!(got.account.as_ref().map(|a| a.display()), Some("IBAN CH44 3199 9123 0008 8901 2".to_string()));
    assert_eq!(got.amount, Some(Amount { value: 1949.75, currency: "CHF".into() }));
    let r = got.reference.unwrap();
    assert_eq!((r.kind, r.display(), r.value.as_str()), (ReferenceKind::QrReference, "21 00000 00003 13947 14300 09017".to_string(), "210000000003139471430009017"));
    assert_eq!(got.payee.as_deref(), Some("Example AG"));
    // Invoice date 2026-12-15, net in 30 days.
    assert_eq!(got.due_date, Some(d(2027, 1, 14)));
    // Kept as a payment code.
    assert_eq!(found::payment_codes(vec![qrr.clone(), "https://example.com".into()], today()).len(), 1);

    // An IBAN with an RF reference (SCOR), no billing information, LF lines.
    let scor = spc("CH5800791123000889012", "SCOR", "RF18539007547034", "").replace("\r\n", "\n");
    let got = qr::read(&scor, today()).unwrap();
    assert_eq!(got.reference.map(|r| (r.kind, r.value)), Some((ReferenceKind::Rf, "RF18539007547034".into())));
    assert_eq!(got.due_date, None);

    // A QR reference needs a QR-IBAN, and its check digit.
    assert_eq!(qr::read(&spc("CH5800791123000889012", "QRR", "210000000003139471430009017", ""), today()).unwrap().reference, None);
    assert_eq!(qr::read(&spc("CH4431999123000889012", "QRR", "210000000003139471430009018", ""), today()).unwrap().reference, None);
    // A wrong IBAN is left out, the rest kept; not a QR-bill: none.
    assert_eq!(qr::read(&spc("CH4431999123000889013", "NON", "", ""), today()).unwrap().account, None);
    assert!(qr::read("SPC\n0100\n1\nCH4431999123000889012", today()).is_none());

    // Read with the text: the QR code wins, and it is strong.
    let all = read_found("Rechnung\nExample AG\n", &[qrr], today());
    assert_eq!(all.sources.reference, Some(Source::Qr));
    assert!(all.strong());
}

#[test]
fn swiss_qr_bill_with_a_huge_payment_term_has_no_due_date() {
    // A term past i64 seconds would overflow chrono's Duration; past ten
    // years it is no due date either. The rest of the bill is kept.
    for term in ["0:9223372036854775807", "0:-9223372036854775808", "0:3651", "0:-1"] {
        let got = qr::read(&spc("CH4431999123000889012", "NON", "", &format!("//S1/11/261215/40/{term}")), today()).unwrap();
        assert_eq!(got.due_date, None, "{term}");
        assert!(got.account.is_some(), "{term}");
    }
    let got = qr::read(&spc("CH4431999123000889012", "NON", "", "//S1/11/261215/40/0:10"), today()).unwrap();
    assert_eq!(got.due_date, Some(d(2026, 12, 25)));
}

#[test]
fn qr_amounts_are_finite_and_at_most_999_999_999_99() {
    for bad in ["inf", "-inf", "NaN", "1e300", "1000000000.00", "0", "-5"] {
        let swiss = spc("CH4431999123000889012", "NON", "", "").replace("1949.75", bad);
        let got = qr::read(&swiss, today()).unwrap();
        assert_eq!(got.amount, None, "QR-bill {bad}");
        assert!(got.account.is_some(), "the rest kept: {bad}");
        let got = qr::read(&EPC.replace("EUR12.50", &format!("EUR{bad}")), today()).unwrap();
        assert_eq!(got.amount, None, "EPC {bad}");
    }
    let swiss = spc("CH4431999123000889012", "NON", "", "").replace("1949.75", "999999999.99");
    assert_eq!(qr::read(&swiss, today()).unwrap().amount, Some(Amount { value: 999_999_999.99, currency: "CHF".into() }));
}

#[test]
fn swiss_payment_part_text() {
    let text = "Zahlteil\nKonto / Zahlbar an\nCH44 3199 9123 0008 8901 2\nExample AG\nExamplestrasse 1\n8000 Zürich\n\
                Referenz\n21 00000 00003 13947 14300 09017\nWährung  Betrag\nCHF      1 949.75\n";
    let d0 = text::labelled(text, today());
    assert_eq!(d0.reference.map(|r| r.kind), Some(ReferenceKind::QrReference));
    assert_eq!(d0.amount.map(|a| a.value), Some(1949.75));
    // Not the IBAN as the payee.
    assert!(d0.payee.as_deref().is_none_or(|p| !p.starts_with("CH44")));
    // Someone's reference is not one.
    assert_eq!(text::labelled("Ihre Referenz 210000000003139471430009017", today()).reference, None);
    // French and Italian.
    assert_eq!(text::labelled("Référence\nRF18 5390 0754 7034", today()).reference.map(|r| r.kind), Some(ReferenceKind::Rf));
    assert_eq!(text::labelled("Riferimento 21 00000 00003 13947 14300 09017\nImporto CHF 50.00", today()).amount.map(|a| a.value), Some(50.0));
}

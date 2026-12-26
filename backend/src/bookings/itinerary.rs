//! Bookings from mail without schema.org data (#272, `rave_itinerary`):
//! Wallet passes and the barcodes of boarding passes and tickets in the
//! attachments, and the per-sender rules over the mail's text. What they
//! find goes into the same store as the schema.org reader's, merged with
//! it when it is the same booking (same reference and flight).
//!
//! Untrusted input stays where the other attachment readers have it:
//! pictures and PDFs are decoded only in the OCR worker process (`ocr-worker
//! --kind barcodes`, `crate::ocr::render::barcodes_in`, its limits and the
//! user's slot); a `.pkpass` is a small zip read in the server with limits
//! of its own (size, entries, what `pass.json` inflates to), as the
//! attachment text readers read Office and OpenDocument zips. The text of a
//! PDF, for the rules that read it, comes from the search's attachment text
//! reader, which parses PDFs only in its own worker process.

use chrono::NaiveDate;

use super::normalize::BookingStatus;
use super::{Booking, BookingKind, BookingPlace};
use crate::imap::types::ImapAttachment;

/// Pictures and PDFs looked at per message, at most.
pub const MAX_BARCODE_FILES: usize = 3;
/// Wallet passes read per message, at most (a family's boarding passes
/// for one flight; more is not a booking mail).
pub const MAX_PASSES: usize = 6;
/// Largest picture or PDF looked at for barcodes (bytes): a boarding pass
/// or ticket is far smaller.
pub const MAX_BARCODE_BYTES: usize = 10 << 20;
/// Smallest picture looked at (a logo or a tracking pixel is smaller).
const MIN_PICTURE_BYTES: usize = 2 << 10;
/// PDFs whose text the sender's rules read, per message, at most.
pub const MAX_PDF_TEXTS: usize = 3;
/// Attachments are read for barcodes in mail at most this old when read
/// (a boarding pass in older mail is for a trip long past).
pub const MAX_AGE_DAYS: i64 = 60;

fn kind(k: rave_itinerary::Kind) -> BookingKind {
    use rave_itinerary::Kind as K;
    match k {
        K::Flight => BookingKind::Flight,
        K::Train => BookingKind::Train,
        K::Bus => BookingKind::Bus,
        K::Lodging => BookingKind::Lodging,
        K::Restaurant => BookingKind::Restaurant,
        K::Event => BookingKind::Event,
        K::RentalCar => BookingKind::RentalCar,
    }
}

fn kind_back(k: BookingKind) -> rave_itinerary::Kind {
    use rave_itinerary::Kind as K;
    match k {
        BookingKind::Flight => K::Flight,
        BookingKind::Train => K::Train,
        BookingKind::Bus => K::Bus,
        BookingKind::Lodging => K::Lodging,
        BookingKind::Restaurant => K::Restaurant,
        BookingKind::Event => K::Event,
        BookingKind::RentalCar => K::RentalCar,
    }
}

fn place(p: rave_itinerary::Place) -> BookingPlace {
    BookingPlace { name: p.name, code: p.code, address: p.address }
}

fn place_back(p: BookingPlace) -> rave_itinerary::Place {
    rave_itinerary::Place { name: p.name, code: p.code, address: p.address }
}

/// A booking of `rave_itinerary` as the server's (the same fields).
pub fn from_itinerary(b: rave_itinerary::Booking) -> Booking {
    use rave_itinerary::Status as S;
    Booking {
        kind: kind(b.kind),
        status: match b.status {
            S::Confirmed => BookingStatus::Confirmed,
            S::Pending => BookingStatus::Pending,
            S::Cancelled => BookingStatus::Cancelled,
        },
        name: b.name,
        number: b.number,
        from: b.from.map(place),
        to: b.to.map(place),
        place: b.place.map(place),
        start: b.start,
        start_offset: b.start_offset,
        end: b.end,
        end_offset: b.end_offset,
        reference: b.reference,
        seat: b.seat,
        gate: b.gate,
        party_size: b.party_size,
        people: b.people,
        url: b.url.and_then(|u| crate::calendar::safe_link(&u, false)),
    }
}

/// The server's booking as one of `rave_itinerary` (to merge).
pub fn to_itinerary(b: Booking) -> rave_itinerary::Booking {
    use rave_itinerary::Status as S;
    rave_itinerary::Booking {
        kind: kind_back(b.kind),
        status: match b.status {
            BookingStatus::Confirmed => S::Confirmed,
            BookingStatus::Pending => S::Pending,
            BookingStatus::Cancelled => S::Cancelled,
        },
        name: b.name,
        number: b.number,
        from: b.from.map(place_back),
        to: b.to.map(place_back),
        place: b.place.map(place_back),
        start: b.start,
        start_offset: b.start_offset,
        end: b.end,
        end_offset: b.end_offset,
        reference: b.reference,
        seat: b.seat,
        gate: b.gate,
        party_size: b.party_size,
        people: b.people,
        url: b.url,
    }
}

/// `more` merged into `found` (the same booking once, its fields filled in).
pub fn merge(found: Vec<Booking>, more: Vec<rave_itinerary::Booking>) -> Vec<Booking> {
    if more.is_empty() {
        return found;
    }
    let mut list: Vec<rave_itinerary::Booking> = found.into_iter().map(to_itinerary).collect();
    rave_itinerary::merge::add_all(&mut list, more);
    list.into_iter().map(from_itinerary).collect()
}

/// The mail's facts the readers need.
pub struct MailFacts {
    /// The sender's address; empty when the per-sender rules may not read
    /// the mail (its domain not authenticated, `super::scan`).
    pub from: String,
    pub subject: String,
    pub date: NaiveDate,
}

/// The bookings of a mail's HTML and text, through `rave_itinerary`'s one
/// entry point: `schema` (the schema.org reader's, which runs here until it
/// moves into the crate) merged with what the sender's rules read in the
/// HTML made plain (else the plain text).
pub fn from_text(rules: &rave_itinerary::rules::Rules, mail: &MailFacts, html: Option<&str>, text: Option<&str>, schema: Vec<Booking>) -> Vec<Booking> {
    let body = if rules.any_for(&mail.from) {
        let b = crate::snippet::body_text(None, html).trim().to_string();
        if b.is_empty() { text.unwrap_or_default().to_string() } else { b }
    } else {
        String::new()
    };
    let sources = rave_itinerary::Sources {
        mail: rave_itinerary::Mail { from: &mail.from, subject: &mail.subject, date: mail.date },
        body: &body,
        schema: schema.into_iter().map(to_itinerary).collect(),
        passes: &[],
        codes: &[],
        pdf_texts: &[],
    };
    rave_itinerary::bookings(&sources, rules).into_iter().map(from_itinerary).collect()
}

/// What an attachment is to the readers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Pass,
    Pdf,
    Picture,
}

/// Whether the attachment is read for bookings, and how.
pub fn input_of(content_type: &str, filename: Option<&str>, size: usize, inline: bool) -> Option<Input> {
    if rave_itinerary::pkpass::is_pass(content_type, filename) {
        return (size <= rave_itinerary::pkpass::MAX_PASS_BYTES).then_some(Input::Pass);
    }
    if size > MAX_BARCODE_BYTES {
        return None;
    }
    let ct = crate::search::mime::effective_type(content_type, filename);
    match crate::files::docs::payment::run::qr_input(&ct)? {
        true => Some(Input::Pdf),
        // Pictures in the HTML (logos) are not boarding passes; a picture
        // sent as a file is looked at when it is not tiny.
        false => (!inline && size >= MIN_PICTURE_BYTES).then_some(Input::Picture),
    }
}

/// Whether the message has attachments the readers would look at (by its
/// cached list of attachments: type, name, size; inline pictures have a
/// Content-ID).
pub fn has_inputs(attachments: &[(String, Option<String>, usize, bool)]) -> bool {
    attachments.iter().any(|(ct, name, size, inline)| input_of(ct, name.as_deref(), *size, *inline).is_some())
}

fn is_input(a: &ImapAttachment) -> bool {
    let inline = a.content_id.is_some() && a.content_type.to_ascii_lowercase().starts_with("image/");
    !a.data.is_empty() && input_of(&a.content_type, a.filename.as_deref(), a.data.len(), inline).is_some()
}

/// The attachments the readers look at, copied out of a message's (with their data).
pub fn inputs(attachments: &[ImapAttachment]) -> Vec<ImapAttachment> {
    attachments.iter().filter(|a| is_input(a)).cloned().collect()
}

/// The attachments the readers look at, the others dropped (nothing copied).
pub fn into_inputs(mut attachments: Vec<ImapAttachment>) -> Vec<ImapAttachment> {
    attachments.retain(is_input);
    attachments
}

/// The bookings in a message's attachments: its Wallet passes, the
/// barcodes in its PDFs and pictures (in the OCR worker, the user's slot),
/// and the text of its PDFs for the sender's rules with `source = "pdf"`
/// (in the attachment text reader's worker process, under its limits).
/// `mail.date` gives a boarding pass's barcode its year; the sender's rules
/// (`mail.from`, when authenticated) read the rail tickets' layouts and the
/// PDFs' text.
pub async fn from_attachments(user: &str, attachments: &[ImapAttachment], mail: &MailFacts) -> Vec<rave_itinerary::Booking> {
    let mut passes: Vec<Vec<u8>> = Vec::new();
    let mut codes: Vec<Vec<u8>> = Vec::new();
    let mut files = 0usize;
    let mut slot = None;
    for a in attachments {
        let inline = a.content_id.is_some() && a.content_type.to_ascii_lowercase().starts_with("image/");
        let Some(input) = input_of(&a.content_type, a.filename.as_deref(), a.data.len(), inline) else { continue };
        match input {
            Input::Pass => {
                if passes.len() < MAX_PASSES {
                    passes.push(a.data.clone());
                }
            }
            Input::Pdf | Input::Picture => {
                if files >= MAX_BARCODE_FILES {
                    continue;
                }
                files += 1;
                if slot.is_none() {
                    match crate::ocr::render::slot(user).await {
                        Ok(s) => slot = Some(s),
                        Err(e) => {
                            tracing::debug!(error = %e, "Bookings: no OCR worker for the barcodes");
                            files = MAX_BARCODE_FILES;
                            continue;
                        }
                    }
                }
                let Some(s) = slot.as_ref() else { continue };
                match crate::ocr::render::barcodes_in(s, &a.data, input == Input::Pdf).await {
                    Ok(c) => codes.extend(c),
                    Err(e) => tracing::debug!(error = %e, "Bookings: the barcodes of an attachment could not be read"),
                }
            }
        }
    }
    drop(slot);
    let rules = super::rules();
    let reader = crate::search::extract::global().and_then(|x| x.builtin.clone());
    let pdf_texts = pdf_texts(attachments, &mail.from, rules, reader.as_deref()).await;
    // Inflating the passes and reading the codes is CPU work: off the
    // async runtime.
    let (from, subject, date) = (mail.from.clone(), mail.subject.clone(), mail.date);
    tokio::task::spawn_blocking(move || {
        let sources = rave_itinerary::Sources {
            mail: rave_itinerary::Mail { from: &from, subject: &subject, date },
            body: "",
            schema: Vec::new(),
            passes: &passes,
            codes: &codes,
            pdf_texts: &pdf_texts,
        };
        rave_itinerary::bookings(&sources, rules)
    })
    .await
    .unwrap_or_else(|e| {
        tracing::warn!(error = %e, "Bookings: reading the attachments' passes and barcodes failed");
        Vec::new()
    })
}

/// The text of a message's PDFs for the sender's rules, at most
/// [`MAX_PDF_TEXTS`] of them: only for a sender whose rules read PDFs
/// (`source = "pdf"`), and `from` is empty unless the sender is
/// authenticated (`super::scan`), so an unauthenticated sender's PDFs are
/// not read at all. `reader`: the search's attachment text reader (`None`:
/// no text).
pub(crate) async fn pdf_texts(attachments: &[ImapAttachment], from: &str, rules: &rave_itinerary::rules::Rules, reader: Option<&crate::search::builtin::Builtin>) -> Vec<String> {
    let mut out = Vec::new();
    if !rules.reads_pdfs_for(from) {
        return out;
    }
    let pdfs = attachments.iter().filter(|a| {
        let inline = a.content_id.is_some() && a.content_type.to_ascii_lowercase().starts_with("image/");
        input_of(&a.content_type, a.filename.as_deref(), a.data.len(), inline) == Some(Input::Pdf)
    });
    for a in pdfs.take(MAX_PDF_TEXTS) {
        if let Some(text) = pdf_text(reader, &a.data).await {
            out.push(text);
        }
    }
    out
}

/// The text layer of the PDF `data` for the rules, at most the rules'
/// [`MAX_TEXT`](rave_itinerary::rules::MAX_TEXT): read by the search's
/// attachment text reader (`crate::search::builtin`), which parses PDFs only
/// in its worker process under its memory and time limits and slots, never
/// here. `None` when there is no reader, the file is larger than it reads
/// (`EXTRACT_MAX_BYTES`), or it gives no text.
async fn pdf_text(reader: Option<&crate::search::builtin::Builtin>, data: &[u8]) -> Option<String> {
    const PDF: &str = "application/pdf";
    let reader = reader.filter(|r| r.allows(PDF, data.len() as u64))?;
    let deadline = std::time::Instant::now() + reader.timeout;
    match reader.extract(data, PDF, rave_itinerary::rules::MAX_TEXT, Some(deadline)).await {
        Ok(text) if !text.trim().is_empty() => Some(text),
        Ok(_) => None,
        Err(e) => {
            tracing::debug!(error = ?e, "Bookings: the text of a PDF could not be read");
            None
        }
    }
}

/// Whether mail of `date_epoch` is recent enough to read its attachments
/// for barcodes now.
pub fn recent(date_epoch: i64, now: i64) -> bool {
    now - date_epoch <= MAX_AGE_DAYS * 86_400
}

/// The day a mail was sent, for a barcode's year (today when unknown).
pub fn mail_day(date_epoch: i64) -> NaiveDate {
    chrono::DateTime::from_timestamp(date_epoch, 0).filter(|_| date_epoch > 0).unwrap_or_else(chrono::Utc::now).date_naive()
}

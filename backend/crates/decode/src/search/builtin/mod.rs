//! Attachment text read by Rave itself: PDF text layers, OOXML (docx,
//! xlsx, pptx), Excel binary workbooks (xlsb), OpenDocument, RTF, the legacy
//! binary Office files (doc, xls, ppt, best effort), plain text, CSV, HTML
//! and attached messages. See `search::extract` for who reads what, and
//! docs/search.md.
//!
//! Every file is untrusted. The limits:
//! - size: `EXTRACT_MAX_BYTES` (default 20 MB);
//! - time: `EXTRACT_TIMEOUT_SECS` (default 30 s), checked as the parsers go,
//!   and the caller stops waiting then whatever the parser does;
//! - output: the caller's limit (`MAX_TEXT_PER_MESSAGE`); parsers stop once
//!   they have enough;
//! - zip: at most `zipxml::MAX_ENTRIES` entries, and a cap on the bytes
//!   inflated per entry and in all (zip bombs); the xlsb reader gets the same
//!   caps (`craft::xlsb`);
//! - XML: streamed (quick-xml), no DTDs, no entity expansion beyond the five
//!   predefined ones and character references, no recursion;
//! - at most `SLOTS` files at a time, each in a blocking thread; a panic in
//!   a parser is caught and the file counted as unreadable;
//! - the worker process, `ocr-worker --kind pdf-text|pdf-pages|doc-text|ppt-text`
//!   ([`Worker`]), with the OCR worker's limits (`OCR_MEMORY_MB` of address
//!   space, CPU time, no files written), killed when its time is up: PDFs
//!   (hayro, the PDF interpreter, has no limit of its own on the bytes it
//!   inflates or the operators a page runs), and the Word and PowerPoint
//!   files Rave's own doc/ppt readers give up on, read again with
//!   craft-libs (`craft::doc`, `craft::ppt`: Word 6/95 among them), which
//!   cannot be told about a deadline. None of these run in the server.
//!   Without the worker (no `/proc/self/exe`) Rave reads no PDF text layers
//!   (the built-in OCR still reads scanned pages) and has no second try at
//!   doc/ppt. Inside attached e-mails, PDFs are not read and doc/ppt get no
//!   second try.

pub mod craft;
pub mod ole;
pub mod pdf;
pub mod probe;
pub mod rtf;
pub mod text;
pub mod zipxml;

use std::time::Instant;

/// Bump when the extractors read more than before: attachments that gave no
/// text are then read again (see `Extractor::extractor_key`). 2: xlsb, Word
/// 6/95 and the doc/ppt files Rave's readers gave up on (craft-libs).
pub const VERSION: u32 = 2;

/// Attached messages inside attached messages are read this deep.
pub const MAX_DEPTH: u8 = 2;

/// What a file is, for the built-in extractors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Pdf,
    Docx,
    Xlsx,
    /// Excel binary workbook.
    Xlsb,
    Pptx,
    /// Any OpenDocument file (odt, ods, odp, odg and their templates).
    Odf,
    Rtf,
    Doc,
    Xls,
    Ppt,
    Text,
    Html,
    /// An attached e-mail (.eml).
    Message,
}

/// The kind of a file of this (effective) content type, when Rave reads it.
pub fn kind_of(content_type: &str) -> Option<Kind> {
    let ct = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let kind = match ct.as_str() {
        "application/pdf" | "application/x-pdf" => Kind::Pdf,
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
        | "application/vnd.openxmlformats-officedocument.wordprocessingml.template"
        | "application/vnd.ms-word.document.macroenabled.12"
        | "application/vnd.ms-word.template.macroenabled.12" => Kind::Docx,
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
        | "application/vnd.openxmlformats-officedocument.spreadsheetml.template"
        | "application/vnd.ms-excel.sheet.macroenabled.12"
        | "application/vnd.ms-excel.template.macroenabled.12" => Kind::Xlsx,
        "application/vnd.openxmlformats-officedocument.presentationml.presentation"
        | "application/vnd.openxmlformats-officedocument.presentationml.slideshow"
        | "application/vnd.openxmlformats-officedocument.presentationml.template"
        | "application/vnd.ms-powerpoint.presentation.macroenabled.12"
        | "application/vnd.ms-powerpoint.slideshow.macroenabled.12"
        | "application/vnd.ms-powerpoint.template.macroenabled.12" => Kind::Pptx,
        "application/vnd.ms-excel.sheet.binary.macroenabled.12" => Kind::Xlsb,
        "application/rtf" | "text/rtf" | "application/x-rtf" | "text/richtext" => Kind::Rtf,
        "application/msword" => Kind::Doc,
        "application/vnd.ms-excel" | "application/msexcel" | "application/x-msexcel" => Kind::Xls,
        "application/vnd.ms-powerpoint" | "application/mspowerpoint" => Kind::Ppt,
        "text/plain" | "text/csv" | "text/tab-separated-values" | "text/calendar" | "text/vcard" | "text/x-vcard" | "text/markdown" => {
            Kind::Text
        }
        "text/html" | "application/xhtml+xml" => Kind::Html,
        "message/rfc822" => Kind::Message,
        _ if ct.starts_with("application/vnd.oasis.opendocument.") && !ct.ends_with("-flat-xml") => Kind::Odf,
        _ => return None,
    };
    Some(kind)
}

/// Why the built-in extractors gave no text.
#[derive(Debug, PartialEq, Eq)]
pub enum Fail {
    /// The file cannot be read (damaged, encrypted, not what its type says,
    /// over a limit): trying again will not help.
    Unreadable(String),
    /// Out of time.
    Timeout,
}

impl Fail {
    pub fn bad(why: impl Into<String>) -> Self {
        Fail::Unreadable(why.into())
    }
}

/// Where the text goes: up to a cap of raw bytes (whitespace is squeezed and
/// the text cut to the caller's limit afterwards), and the deadline.
pub struct Out {
    buf: String,
    cap: usize,
    deadline: Instant,
    ticks: u32,
}

impl Out {
    pub fn new(limit: usize, deadline: Instant) -> Self {
        // Room for the whitespace `truncate_text` squeezes out later.
        let cap = limit.saturating_mul(2).saturating_add(1024);
        Self { buf: String::with_capacity(limit.min(64 * 1024)), cap, deadline, ticks: 0 }
    }

    /// Enough text: the parsers stop.
    pub fn full(&self) -> bool {
        self.buf.len() >= self.cap
    }

    pub fn push(&mut self, s: &str) {
        let room = self.cap.saturating_sub(self.buf.len());
        if s.len() <= room {
            self.buf.push_str(s);
        } else {
            let mut cut = room;
            while cut > 0 && !s.is_char_boundary(cut) {
                cut -= 1;
            }
            self.buf.push_str(&s[..cut]);
            // Mark it full even when the cut left a byte or two.
            self.cap = self.buf.len();
        }
    }

    pub fn ch(&mut self, c: char) {
        if !self.full() {
            // Control characters other than layout ones are dropped.
            if c.is_control() && !matches!(c, '\n' | '\t') {
                self.buf.push(' ');
            } else {
                self.buf.push(c);
            }
        }
    }

    /// A line break, unless the text already ends with one.
    pub fn newline(&mut self) {
        if !self.buf.is_empty() && !self.buf.ends_with('\n') {
            self.ch('\n');
        }
    }

    /// A separator between two parts of the file.
    pub fn blank_line(&mut self) {
        if !self.buf.is_empty() && !self.buf.ends_with("\n\n") {
            self.newline();
            self.ch('\n');
        }
    }

    /// Time left? Cheap enough to call per element or per glyph.
    pub fn check(&mut self) -> Result<(), Fail> {
        self.ticks = self.ticks.wrapping_add(1);
        if self.ticks & 255 == 1 && Instant::now() >= self.deadline {
            return Err(Fail::Timeout);
        }
        Ok(())
    }

    pub fn deadline(&self) -> Instant {
        self.deadline
    }

    pub fn is_empty(&self) -> bool {
        self.buf.trim().is_empty()
    }

    pub fn text(&self) -> &str {
        &self.buf
    }

    fn into_text(self) -> String {
        self.buf
    }
}

/// What the worker process reads (`ocr-worker --kind <arg>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerKind {
    /// A PDF's text layer.
    Pdf,
    /// A PDF's page count (`pdf-pages`).
    PdfPages,
    /// A Word document through craft-doc-binary.
    Doc,
    /// A PowerPoint file through craft-ppt-binary.
    Ppt,
}

impl WorkerKind {
    pub fn arg(self) -> &'static str {
        match self {
            WorkerKind::Pdf => "pdf-text",
            WorkerKind::PdfPages => "pdf-pages",
            WorkerKind::Doc => "doc-text",
            WorkerKind::Ppt => "ppt-text",
        }
    }

    pub fn from_arg(arg: &str) -> Option<Self> {
        [WorkerKind::Pdf, WorkerKind::PdfPages, WorkerKind::Doc, WorkerKind::Ppt].into_iter().find(|k| k.arg() == arg)
    }
}

/// The page count a Word, PowerPoint or OpenDocument file of this
/// (effective) type keeps of itself (`zipxml::office_pages`); read in the
/// server, only its small metadata part inflated.
pub fn office_pages(data: &[u8], content_type: &str) -> Option<u32> {
    kind_of(content_type).and_then(|k| zipxml::office_pages(data, k))
}

/// Read one file in this thread: the text, whitespace squeezed, at most
/// `limit` bytes. `depth`: how deep inside attached messages.
/// PDFs are not read here, only in the worker process (`worker_text`): one
/// attached to an attached e-mail gives no text.
pub fn read(kind: Kind, data: &[u8], limit: usize, deadline: Instant, depth: u8) -> Result<String, Fail> {
    let mut out = Out::new(limit, deadline);
    let result = match kind {
        Kind::Pdf => Err(Fail::bad("PDFs are read in the worker process")),
        Kind::Docx => zipxml::docx(data, &mut out),
        Kind::Xlsx => zipxml::xlsx(data, &mut out),
        Kind::Xlsb => craft::xlsb(data, &mut out),
        Kind::Pptx => zipxml::pptx(data, &mut out),
        Kind::Odf => zipxml::odf(data, &mut out),
        Kind::Rtf => rtf::read(data, &mut out),
        Kind::Doc => ole::doc(data, &mut out),
        Kind::Xls => ole::xls(data, &mut out),
        Kind::Ppt => ole::ppt(data, &mut out),
        Kind::Text => text::plain(data, &mut out),
        Kind::Html => text::html(data, &mut out),
        Kind::Message => text::message(data, &mut out, depth),
    };
    finish(out, result, limit)
}

/// What the worker process (`ocr-worker --kind pdf-text|doc-text|ppt-text`)
/// reads, at most `limit` bytes; only the worker, the probe command and
/// tests call it. The PDF interpreter is stopped at `deadline` (a panic,
/// caught here, like any other panic of the readers); craft's doc and ppt
/// readers cannot be stopped, the worker is killed instead.
pub fn worker_text(kind: WorkerKind, data: &[u8], limit: usize, deadline: Instant) -> Result<String, Fail> {
    let mut out = Out::new(limit, deadline);
    let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match kind {
        WorkerKind::Pdf => pdf::read(data, &mut out),
        WorkerKind::PdfPages => pdf::pages(data, &mut out),
        WorkerKind::Doc => craft::doc(data, &mut out),
        WorkerKind::Ppt => craft::ppt(data, &mut out),
    })) {
        Ok(r) => r,
        Err(p) if p.is::<pdf::DeadlinePassed>() => Err(Fail::Timeout),
        Err(_) => Err(Fail::bad("the reader failed on this file")),
    };
    finish(out, result, limit)
}

/// The text layer of a PDF (`worker_text` for a PDF).
pub fn pdf_text(data: &[u8], limit: usize, deadline: Instant) -> Result<String, Fail> {
    worker_text(WorkerKind::Pdf, data, limit, deadline)
}

/// Whether `payload` is the PDF reader stopping at its deadline (the
/// worker's panic hook keeps quiet about those).
pub fn is_deadline_panic(payload: &(dyn std::any::Any + Send)) -> bool {
    payload.is::<pdf::DeadlinePassed>()
}

pub use probe::run as probe;

fn finish(out: Out, result: Result<(), Fail>, limit: usize) -> Result<String, Fail> {
    match result {
        Ok(()) => {}
        // Ran out of time with text in hand: keep it (the rest of a long
        // file is lost).
        Err(Fail::Timeout) if !out.is_empty() => {}
        // A damaged end after real text: keep what was read.
        Err(Fail::Unreadable(_)) if out.text().trim().len() >= 64 => {}
        Err(e) => return Err(e),
    }
    Ok(crate::search::mime::truncate_text(&out.into_text(), limit))
}


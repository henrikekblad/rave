//! Attachments often used in attacks (#268): programs and scripts, disk
//! images, Office files with macros, names that hide what a file is
//! (`invoice.pdf.exe`, a right-to-left override), data that is not what its
//! name or type says, and archives with any of these inside. The reading pane
//! shows a warning on the attachment and asks before it is opened,
//! downloaded or saved to Files; nothing is blocked. AI agents see the same
//! reasons (`get_message`). The whole rule list is here; it is documented in
//! docs/privacy-security.md ("Risky attachments").
//!
//! Worked out when a body is fetched (`prepare_body_for_cache`), where the
//! data is at hand, and kept with the attachment list. For a list cached
//! before (no `risk` in it) only the name is checked as the message is
//! opened: the data is not there.

use serde::{Deserialize, Serialize};

/// Programs: opening one runs it.
/// Control panel items (`.cpl`) and Excel add-ins (`.xll`) are programs
/// too; app packages and installers (`.msix`, `.appx`, `.pkg`) install one;
/// shortcuts (`.lnk`, `.url`) start one.
const PROGRAMS: &[&str] = &["exe", "scr", "com", "pif", "msi", "jar", "apk", "lnk", "cpl", "xll", "msix", "appx", "pkg", "url"];
/// Scripts and other files Windows runs or applies when opened: also
/// OneNote files (`.one`, which open files embedded in them), compiled help
/// (`.chm`, which runs scripts), library descriptions (`.library-ms`, which
/// point Explorer at a remote share) and shell scripts.
const SCRIPTS: &[&str] = &["bat", "cmd", "js", "jse", "vbs", "vbe", "wsf", "ps1", "hta", "reg", "one", "chm", "library-ms", "sh"];
/// Disk images: opened, they mount as a drive and their files skip the
/// "downloaded from the internet" mark.
const DISK_IMAGES: &[&str] = &["iso", "img", "vhd", "vhdx", "dmg"];
/// Web pages and SVG pictures: opened from the disk they run in the
/// browser, where a copy of a sign-in page asks for a password.
const WEB_PAGES: &[&str] = &["html", "htm", "shtml", "xhtml", "svg"];
/// Office files that may carry macros.
const OFFICE_MACROS: &[&str] = &["docm", "dotm", "xlsm", "xltm", "xlam", "pptm", "potm", "ppsm"];
/// Archives Rave can list (zip).
const ZIP: &[&str] = &["zip"];
/// Archives Rave does not look into: said to be archives, never called safe.
const OTHER_ARCHIVES: &[&str] = &["7z", "rar", "tar", "tgz", "tbz", "tbz2", "txz", "gz", "bz2", "xz", "zst", "cab", "arj", "lzh", "ace"];
/// Extensions a double extension pretends to be (`invoice.pdf.exe`).
const DECOYS: &[&str] = &[
    "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "rtf", "txt", "csv", "jpg", "jpeg", "png", "gif",
    "bmp", "tif", "tiff", "mp3", "mp4", "mov", "avi", "wav", "zip", "htm", "html", "eml",
];
/// Archive entries looked at: a bigger listing is said not to be checked.
const MAX_ENTRIES: usize = 10_000;

/// Characters that change the order a name reads in without showing:
/// bidirectional overrides, embeddings, isolates and marks
/// (`invoice\u{202E}fdp.exe` shows as `invoiceexe.pdf`). File names have no
/// use for them; the name is checked without them, as the system reads it.
fn hidden_char(c: char) -> bool {
    matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Why an attachment may be dangerous.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub enum AttachmentRiskKind {
    /// A program (`detail`: its extension).
    Program,
    /// A script or registry file (`detail`: its extension).
    Script,
    /// A disk image (`detail`: its extension).
    DiskImage,
    /// An Office file with macros (`detail`: its extension, or `doc` / `xls`
    /// for an old binary Office file found to carry them).
    OfficeMacros,
    /// A web page or SVG picture, by its name or its data (`detail`: the
    /// extension, or `html` / `svg` for what the data is).
    WebPage,
    /// A harmless-looking extension before the real one (`detail`: both,
    /// `pdf.exe`).
    DoubleExtension,
    /// The name holds characters that change how it reads (`detail`: the
    /// name without them).
    HiddenCharacters,
    /// The data is a program (or a Windows shortcut), whatever the name says.
    DisguisedProgram,
    /// The data is another kind of file than its name or type says
    /// (`detail`: what it is, `ZIP`, `HTML`...).
    TypeMismatch,
    /// A zip archive with one of the above inside (`detail`: that entry's
    /// name).
    ArchiveContains,
    /// A password-protected zip archive: its files cannot be checked.
    ArchiveEncrypted,
    /// An archive Rave cannot look into (7z, rar, tar...): not checked, not
    /// safe either.
    ArchiveUnchecked,
}

impl AttachmentRiskKind {
    /// A note only (an archive not looked into): no question before opening.
    pub fn level(self) -> AttachmentRiskLevel {
        match self {
            Self::ArchiveEncrypted | Self::ArchiveUnchecked => AttachmentRiskLevel::Notice,
            _ => AttachmentRiskLevel::Warning,
        }
    }
}

/// How the reading pane treats a reason: a warning asks before the file is
/// opened, a notice is only shown.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub enum AttachmentRiskLevel {
    Warning,
    Notice,
}

/// One reason an attachment may be dangerous.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct AttachmentRisk {
    pub kind: AttachmentRiskKind,
    pub level: AttachmentRiskLevel,
    /// What it is about (see the kinds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub detail: Option<String>,
}

impl AttachmentRisk {
    fn new(kind: AttachmentRiskKind, detail: Option<String>) -> Self {
        Self { kind, level: kind.level(), detail }
    }
}

/// The reasons an attachment named `filename`, sent as `content_type`, may be
/// dangerous, most important first; empty when none. `data` (the decoded
/// part) adds what only the data can tell: its real type and a zip's files.
pub fn assess(filename: Option<&str>, content_type: &str, data: Option<&[u8]>) -> Vec<AttachmentRisk> {
    let name = Name::of(filename.unwrap_or(""));
    let mut out = name_risks(&name);
    let ct = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let zip_named = name.ext_in(ZIP) || (name.ext.is_empty() && matches!(ct.as_str(), "application/zip" | "application/x-zip-compressed"));
    let sniffed = data.and_then(sniff);

    if let Some(found) = sniffed {
        if matches!(found, Sniffed::Program | Sniffed::Shortcut) {
            if !name.ext_in(PROGRAMS) {
                out.push(AttachmentRisk::new(AttachmentRiskKind::DisguisedProgram, None));
            }
        } else if matches!(found, Sniffed::Html | Sniffed::Svg) {
            // A web page whatever the name says (a "PDF", a "text file").
            if !name.ext_in(WEB_PAGES) {
                out.push(AttachmentRisk::new(AttachmentRiskKind::WebPage, Some(found.label().to_ascii_lowercase())));
            }
        } else if let Some(declared) = declared_family(&name, &ct)
            && found.family() != Some(declared)
        {
            out.push(AttachmentRisk::new(AttachmentRiskKind::TypeMismatch, Some(found.label().to_string())));
        }
        if found == Sniffed::Ole
            && !name.ext_in(OFFICE_MACROS)
            && let Some(kind) = data.and_then(ole_macros)
        {
            out.push(AttachmentRisk::new(AttachmentRiskKind::OfficeMacros, Some(kind.to_string())));
        }
    }

    if zip_named {
        match data.filter(|_| sniffed == Some(Sniffed::Zip)).map(zip_risks) {
            Some(Some(found)) => out.extend(found),
            _ => out.push(AttachmentRisk::new(AttachmentRiskKind::ArchiveUnchecked, None)),
        }
    } else if name.ext_in(OTHER_ARCHIVES) || matches!(sniffed, Some(Sniffed::Rar | Sniffed::SevenZip)) {
        out.push(AttachmentRisk::new(AttachmentRiskKind::ArchiveUnchecked, None));
    }
    out
}

/// The reasons stored for an attachment (`stored`, from when it was
/// cached), with what its name gives now added: mail cached before a kind
/// was checked (web pages, `.one`, `.url`...) gets its warning on reading.
/// Only the name is read again, so what needs the data (an old Office
/// file's macros, a zip's files) is known only for mail cached since.
pub fn with_name_risks(filename: Option<&str>, stored: Vec<AttachmentRisk>) -> Vec<AttachmentRisk> {
    let name = Name::of(filename.unwrap_or(""));
    let mut out = name_risks(&name);
    if name.ext_in(OTHER_ARCHIVES) {
        out.push(AttachmentRisk::new(AttachmentRiskKind::ArchiveUnchecked, None));
    }
    if out.is_empty() {
        return stored;
    }
    // In `assess`'s order: the name's reasons, then the data's.
    for risk in stored {
        if !out.iter().any(|r| r.kind == risk.kind) {
            out.push(risk);
        }
    }
    out
}

/// A name as Windows would run it: without hidden characters, trailing dots
/// and spaces, and the path a sender may give.
struct Name {
    /// The name without the hidden characters (`None`: there were none).
    cleaned: Option<String>,
    /// The last extension, lower case (`""`: none).
    ext: String,
    /// The one before it, lower case and trimmed (`""`: none).
    prev: String,
}

impl Name {
    fn of(raw: &str) -> Self {
        let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
        let hidden = base.chars().any(hidden_char);
        let clean: String = base.chars().filter(|c| !hidden_char(*c)).collect();
        let trimmed = clean.trim_end_matches(|c: char| c == '.' || c.is_whitespace());
        let mut parts = trimmed.rsplit('.');
        let last = parts.next().unwrap_or("");
        let (ext, prev) = match (parts.next(), parts.next()) {
            // "name.pdf.exe": prev "pdf"; "name.exe": no prev; ".exe": no name, no prev.
            (Some(p), Some(_)) => (last, p),
            (Some(_), None) => (last, ""),
            (None, _) => ("", ""),
        };
        Self {
            cleaned: hidden.then(|| clean.trim().to_string()),
            ext: ext.trim().to_lowercase(),
            prev: prev.trim().to_lowercase(),
        }
    }

    fn ext_in(&self, list: &[&str]) -> bool {
        !self.ext.is_empty() && list.contains(&self.ext.as_str())
    }
}

/// The reasons the name alone gives.
fn name_risks(name: &Name) -> Vec<AttachmentRisk> {
    use AttachmentRiskKind as K;
    let mut out = Vec::new();
    let ext = || Some(name.ext.clone());
    let runs = if name.ext_in(PROGRAMS) {
        out.push(AttachmentRisk::new(K::Program, ext()));
        true
    } else if name.ext_in(SCRIPTS) {
        out.push(AttachmentRisk::new(K::Script, ext()));
        true
    } else if name.ext_in(DISK_IMAGES) {
        out.push(AttachmentRisk::new(K::DiskImage, ext()));
        true
    } else if name.ext_in(WEB_PAGES) {
        out.push(AttachmentRisk::new(K::WebPage, ext()));
        // "page.htm.html" is one web page, not a decoy.
        !WEB_PAGES.contains(&name.prev.as_str())
    } else {
        if name.ext_in(OFFICE_MACROS) {
            out.push(AttachmentRisk::new(K::OfficeMacros, ext()));
        }
        false
    };
    if runs && DECOYS.contains(&name.prev.as_str()) {
        out.push(AttachmentRisk::new(K::DoubleExtension, Some(format!("{}.{}", name.prev, name.ext))));
    }
    if let Some(cleaned) = &name.cleaned {
        out.push(AttachmentRisk::new(K::HiddenCharacters, Some(cleaned.clone())));
    }
    out
}

/// The files of a zip archive in `data` that the name rules flag (the first
/// one is named), and whether it is password-protected; `None` when the
/// listing cannot be read (or is too long). Only the central directory is
/// read: nothing is unpacked.
fn zip_risks(data: &[u8]) -> Option<Vec<AttachmentRisk>> {
    let archive = zip::ZipArchive::new(std::io::Cursor::new(data)).ok()?;
    if archive.len() > MAX_ENTRIES {
        return None;
    }
    let mut out = Vec::new();
    let mut encrypted = false;
    let mut flagged = false;
    for i in 0..archive.len() {
        let entry = archive.by_index_data(i).ok()?;
        encrypted |= entry.encrypted();
        if flagged {
            continue;
        }
        let entry_name = entry.name().ok()?;
        let name = Name::of(&entry_name);
        if !name_risks(&name).is_empty() {
            let shown = entry_name.rsplit(['/', '\\']).next().unwrap_or(&entry_name);
            let shown: String = shown.chars().filter(|c| !hidden_char(*c)).collect();
            out.push(AttachmentRisk::new(AttachmentRiskKind::ArchiveContains, Some(shown)));
            flagged = true;
        }
    }
    if encrypted {
        out.push(AttachmentRisk::new(AttachmentRiskKind::ArchiveEncrypted, None));
    }
    Some(out)
}

/// What the data of a file is, from its first bytes; only the kinds that can
/// be told for certain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sniffed {
    /// A Windows (PE), Linux (ELF) or macOS (Mach-O) program, or Java class.
    Program,
    /// A Windows shortcut (.lnk).
    Shortcut,
    Pdf,
    Zip,
    /// An OLE compound file: old Office documents, .msi, .msg.
    Ole,
    Rar,
    SevenZip,
    Gzip,
    Png,
    Jpeg,
    Gif,
    Webp,
    DiskImage,
    Html,
    Svg,
}

/// What a name or type says a file is, where the data can contradict it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    Image,
    Pdf,
    Text,
}

impl Sniffed {
    fn family(self) -> Option<Family> {
        match self {
            Self::Png | Self::Jpeg | Self::Gif | Self::Webp => Some(Family::Image),
            Self::Pdf => Some(Family::Pdf),
            _ => None,
        }
    }

    /// The name shown for it (`TypeMismatch`'s detail).
    fn label(self) -> &'static str {
        match self {
            Self::Program => "program",
            Self::Shortcut => "LNK",
            Self::Pdf => "PDF",
            Self::Zip => "ZIP",
            Self::Ole => "OLE",
            Self::Rar => "RAR",
            Self::SevenZip => "7Z",
            Self::Gzip => "GZIP",
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::Gif => "GIF",
            Self::Webp => "WEBP",
            Self::DiskImage => "ISO",
            Self::Html => "HTML",
            Self::Svg => "SVG",
        }
    }
}

/// What the name (its extension) or, without a known extension, the type
/// says the file is; `None` for kinds the data is not checked against.
fn declared_family(name: &Name, content_type: &str) -> Option<Family> {
    let by_ext = match name.ext.as_str() {
        "jpg" | "jpeg" | "jpe" | "png" | "gif" | "webp" | "bmp" | "tif" | "tiff" => Some(Family::Image),
        "pdf" => Some(Family::Pdf),
        "txt" | "csv" | "log" => Some(Family::Text),
        "" => None,
        // Another known extension: the type is not looked at.
        _ => return None,
    };
    by_ext.or(match content_type {
        "image/jpeg" | "image/png" | "image/gif" | "image/webp" | "image/bmp" | "image/tiff" => Some(Family::Image),
        "application/pdf" => Some(Family::Pdf),
        "text/plain" | "text/csv" => Some(Family::Text),
        _ => None,
    })
}

/// The kind of file `data` is, when its first bytes say so for certain.
fn sniff(data: &[u8]) -> Option<Sniffed> {
    let starts = |sig: &[u8]| data.starts_with(sig);
    if starts(b"MZ") {
        // A PE program: "PE\0\0" where the DOS header points.
        let at = data.get(0x3C..0x40).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)?;
        return (data.get(at..at.checked_add(4)?) == Some(b"PE\0\0")).then_some(Sniffed::Program);
    }
    if starts(b"\x7fELF")
        || starts(&[0xFE, 0xED, 0xFA, 0xCE])
        || starts(&[0xFE, 0xED, 0xFA, 0xCF])
        || starts(&[0xCE, 0xFA, 0xED, 0xFE])
        || starts(&[0xCF, 0xFA, 0xED, 0xFE])
        || starts(&[0xCA, 0xFE, 0xBA, 0xBE])
    {
        return Some(Sniffed::Program);
    }
    if starts(&[0x4C, 0, 0, 0, 0x01, 0x14, 0x02, 0]) {
        return Some(Sniffed::Shortcut);
    }
    let found = if starts(b"%PDF-") {
        Sniffed::Pdf
    } else if starts(b"PK\x03\x04") || starts(b"PK\x05\x06") {
        Sniffed::Zip
    } else if starts(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        Sniffed::Ole
    } else if starts(b"Rar!\x1a\x07") {
        Sniffed::Rar
    } else if starts(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C]) {
        Sniffed::SevenZip
    } else if starts(&[0x1F, 0x8B]) {
        Sniffed::Gzip
    } else if starts(b"\x89PNG\r\n\x1a\n") {
        Sniffed::Png
    } else if starts(&[0xFF, 0xD8, 0xFF]) {
        Sniffed::Jpeg
    } else if starts(b"GIF87a") || starts(b"GIF89a") {
        Sniffed::Gif
    } else if starts(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        Sniffed::Webp
    } else if data.get(..1024).unwrap_or(data).windows(5).any(|w| w == b"%PDF-") {
        // Readers accept a PDF with other bytes before its header.
        Sniffed::Pdf
    } else if data.get(0x8001..0x8006) == Some(b"CD001") {
        Sniffed::DiskImage
    } else {
        web_page(data)?
    };
    Some(found)
}

/// Whether the data starts (after a byte-order mark and white space) as a
/// web page or an SVG picture would (an SVG also after an XML declaration,
/// comments and a doctype in its first kilobyte).
fn web_page(data: &[u8]) -> Option<Sniffed> {
    let head = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data);
    let head = &head[head.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(head.len())..];
    let start = head.get(..16).unwrap_or(head).to_ascii_lowercase();
    let html: [&[u8]; 4] = [b"<!doctype html", b"<html", b"<script", b"<body"];
    if html.iter().any(|p| start.starts_with(p)) {
        return Some(Sniffed::Html);
    }
    if start.starts_with(b"<svg") {
        return Some(Sniffed::Svg);
    }
    if start.starts_with(b"<?xml") || start.starts_with(b"<!doctype svg") {
        let kb = head.get(..1024).unwrap_or(head).to_ascii_lowercase();
        if kb.windows(4).any(|w| w == b"<svg") {
            return Some(Sniffed::Svg);
        }
        if kb.windows(5).any(|w| w == b"<html") {
            return Some(Sniffed::Html);
        }
    }
    None
}

/// Whether an OLE compound file (an old binary Word or Excel file) carries
/// VBA macros: Word keeps them in a `Macros` storage, Excel in
/// `_VBA_PROJECT_CUR`, both with a `VBA` storage inside. Returns `doc` or
/// `xls`. Only the directory is read. PowerPoint keeps its macros inside
/// its document stream, which is not looked into.
fn ole_macros(data: &[u8]) -> Option<&'static str> {
    // The data is the sender's: a panic in the parser is no macro found,
    // not a message that fails to show.
    std::panic::catch_unwind(|| ole_macros_in(data)).ok().flatten()
}

fn ole_macros_in(data: &[u8]) -> Option<&'static str> {
    let file = cfb::CompoundFile::open(std::io::Cursor::new(data)).ok()?;
    let mut found = None;
    for entry in file.walk().take(MAX_ENTRIES) {
        let path = entry.path().to_string_lossy().to_ascii_lowercase();
        if entry.is_storage() && entry.name().eq_ignore_ascii_case("vba") {
            found = Some(if path.contains("_vba_project_cur") { "xls" } else { "doc" });
            break;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::AttachmentRiskKind as K;
    use super::*;

    fn kinds(name: &str, ct: &str, data: Option<&[u8]>) -> Vec<K> {
        assess(Some(name), ct, data).into_iter().map(|r| r.kind).collect()
    }

    /// A minimal PE program: "MZ", the offset of "PE\0\0" at 0x3C.
    fn pe() -> Vec<u8> {
        let mut d = vec![0u8; 0x80];
        d[..2].copy_from_slice(b"MZ");
        d[0x3C] = 0x40;
        d[0x40..0x44].copy_from_slice(b"PE\0\0");
        d
    }

    fn zip_of(entries: &[(&str, bool)]) -> Vec<u8> {
        use std::io::Write;
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, _) in entries {
            w.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(b"hello").unwrap();
        }
        let mut bytes = w.finish().unwrap().into_inner();
        // Mark entries as encrypted (general purpose flag bit 0) in the
        // central directory, as a password-protected zip has them.
        if entries.iter().any(|(_, enc)| *enc) {
            let mut i = 0;
            while i + 4 <= bytes.len() {
                if bytes[i..i + 4] == *b"PK\x01\x02" {
                    bytes[i + 8] |= 1;
                }
                i += 1;
            }
        }
        bytes
    }

    #[test]
    fn programs_scripts_images_and_macros() {
        for (name, kind) in [
            ("setup.exe", K::Program),
            ("SCREEN.SCR", K::Program),
            ("app.apk", K::Program),
            ("Shortcut.lnk", K::Program),
            ("run.bat", K::Script),
            ("invoice.js", K::Script),
            ("update.ps1", K::Script),
            ("tweak.reg", K::Script),
            ("page.hta", K::Script),
            ("disk.iso", K::DiskImage),
            ("disk.img", K::DiskImage),
            ("report.docm", K::OfficeMacros),
            ("Budget.XLSM", K::OfficeMacros),
            ("addin.xlam", K::OfficeMacros),
            ("panel.cpl", K::Program),
            ("addin.xll", K::Program),
            ("App.msix", K::Program),
            ("app.appx", K::Program),
            ("Installer.pkg", K::Program),
            ("Open me.url", K::Program),
            ("Notes.one", K::Script),
            ("help.chm", K::Script),
            ("Documents.library-ms", K::Script),
            ("install.sh", K::Script),
            ("disk.dmg", K::DiskImage),
            ("login.html", K::WebPage),
            ("login.HTM", K::WebPage),
            ("page.shtml", K::WebPage),
            ("page.xhtml", K::WebPage),
            ("logo.svg", K::WebPage),
        ] {
            assert_eq!(kinds(name, "application/octet-stream", None), vec![kind], "{name}");
        }
        assert_eq!(assess(Some("setup.exe"), "", None)[0].detail.as_deref(), Some("exe"));
        for name in ["report.pdf", "photo.jpg", "notes.docx", "sheet.xlsx", "mail.eml", "readme", ""] {
            assert!(kinds(name, "application/octet-stream", None).is_empty(), "{name}");
        }
        assert!(assess(None, "application/octet-stream", None).is_empty());
    }

    #[test]
    fn double_extensions_spaces_and_trailing_dots() {
        let r = assess(Some("invoice.pdf.exe"), "application/pdf", None);
        assert_eq!(r.iter().map(|r| r.kind).collect::<Vec<_>>(), vec![K::Program, K::DoubleExtension]);
        assert_eq!(r[1].detail.as_deref(), Some("pdf.exe"));
        assert_eq!(kinds("invoice.pdf                         .exe", "", None), vec![K::Program, K::DoubleExtension]);
        assert_eq!(kinds("Photo.JPG.scr", "", None), vec![K::Program, K::DoubleExtension]);
        // Windows drops trailing dots and spaces: it runs as .exe.
        assert_eq!(kinds("setup.exe. ", "", None), vec![K::Program]);
        // A web page behind a document's extension, but not behind another web page's.
        assert_eq!(kinds("invoice.pdf.html", "", None), vec![K::WebPage, K::DoubleExtension]);
        assert_eq!(kinds("page.htm.html", "", None), vec![K::WebPage]);
        // A version number is no decoy.
        assert_eq!(kinds("tool-1.2.exe", "", None), vec![K::Program]);
        // A harmless file with two extensions is fine.
        assert!(kinds("backup.tar.pdf", "", None).is_empty());
    }

    #[test]
    fn right_to_left_override_in_the_name() {
        // Shows as "invoiceexe.pdf", is "invoicefdp.exe".
        let r = assess(Some("invoice\u{202E}fdp.exe"), "application/pdf", None);
        assert_eq!(r.iter().map(|r| r.kind).collect::<Vec<_>>(), vec![K::Program, K::HiddenCharacters]);
        assert_eq!(r[1].detail.as_deref(), Some("invoicefdp.exe"));
        // Both tricks at once.
        let r = kinds("report.pdf\u{202E}.exe", "", None);
        assert_eq!(r, vec![K::Program, K::DoubleExtension, K::HiddenCharacters]);
        // An isolate or a mark in a harmless name is still noted.
        assert_eq!(kinds("re\u{2067}port.pdf", "", None), vec![K::HiddenCharacters]);
        // A zero-width space is no bidirectional control: "e\u{200B}xe" is not
        // the extension .exe, for the system either.
        assert!(kinds("setup.e\u{200B}xe", "", None).is_empty());
    }

    #[test]
    fn data_that_contradicts_the_name_or_type() {
        // A program named as a picture or a PDF.
        assert_eq!(kinds("photo.jpg", "image/jpeg", Some(&pe())), vec![K::DisguisedProgram]);
        assert_eq!(kinds("scan", "application/pdf", Some(b"\x7fELF\x02\x01")), vec![K::DisguisedProgram]);
        // A program named as one is no disguise.
        assert_eq!(kinds("setup.exe", "application/octet-stream", Some(&pe())), vec![K::Program]);
        // A "PDF" that is a web page or a zip.
        let r = assess(Some("invoice.pdf"), "application/pdf", Some(b"  <!DOCTYPE html><html>"));
        assert_eq!((r[0].kind, r[0].detail.as_deref()), (K::WebPage, Some("html")));
        assert_eq!(kinds("invoice.pdf", "application/pdf", Some(b"PK\x03\x04rest")), vec![K::TypeMismatch]);
        // Without an extension the declared type counts.
        assert_eq!(kinds("scan", "image/png", Some(b"%PDF-1.7")), vec![K::TypeMismatch]);
        // One picture format for another, a real PDF, MZ text: fine.
        assert!(kinds("photo.png", "image/png", Some(&[0xFF, 0xD8, 0xFF, 0xE0])).is_empty());
        assert!(kinds("report.pdf", "application/pdf", Some(b"%PDF-1.7\n")).is_empty());
        assert!(kinds("notes.txt", "text/plain", Some(b"MZ is where it starts")).is_empty());
        // A web page or an SVG whatever the name says, a text file too.
        assert_eq!(kinds("page.txt", "text/plain", Some(b"<html>")), vec![K::WebPage]);
        let r = assess(Some("scan"), "application/octet-stream", Some(b"<?xml version=\"1.0\"?>\n<!-- x -->\n<svg xmlns=\"http://www.w3.org/2000/svg\">"));
        assert_eq!((r[0].kind, r[0].detail.as_deref()), (K::WebPage, Some("svg")));
        // Named as one: said once. Other XML is no web page.
        assert_eq!(kinds("logo.svg", "image/svg+xml", Some(b"<svg>")), vec![K::WebPage]);
        assert!(kinds("data.xml", "application/xml", Some(b"<?xml version=\"1.0\"?><feed/>")).is_empty());
        // Other kinds (a docx is a zip) are not checked.
        assert!(kinds("letter.docx", "application/octet-stream", Some(b"PK\x03\x04")).is_empty());
    }

    #[test]
    fn zip_with_a_program_inside() {
        let data = zip_of(&[("docs/readme.txt", false), ("docs/Invoice.pdf.exe", false)]);
        let r = assess(Some("invoice.zip"), "application/zip", Some(&data));
        assert_eq!(r, vec![AttachmentRisk::new(K::ArchiveContains, Some("Invoice.pdf.exe".into()))]);
        assert_eq!(r[0].level, AttachmentRiskLevel::Warning);
        let data = zip_of(&[("a/macro.xlsm", false)]);
        assert_eq!(kinds("files.zip", "application/zip", Some(&data)), vec![K::ArchiveContains]);
        // Found by the type when the name has no extension.
        assert_eq!(kinds("attachment", "application/x-zip-compressed", Some(&data)), vec![K::ArchiveContains]);
    }

    #[test]
    fn harmless_encrypted_and_unreadable_archives() {
        let data = zip_of(&[("photo.jpg", false), ("notes.txt", false)]);
        assert!(kinds("photos.zip", "application/zip", Some(&data)).is_empty());
        let data = zip_of(&[("photo.jpg", true)]);
        let r = assess(Some("secret.zip"), "application/zip", Some(&data));
        assert_eq!((r[0].kind, r[0].level), (K::ArchiveEncrypted, AttachmentRiskLevel::Notice));
        // Broken, not checked yet (no data) or another format: an archive, not safe.
        assert_eq!(kinds("broken.zip", "application/zip", Some(b"PK\x03\x04junk")), vec![K::ArchiveUnchecked]);
        assert_eq!(kinds("photos.zip", "application/zip", None), vec![K::ArchiveUnchecked]);
        for name in ["files.7z", "files.rar", "files.tar", "files.tar.gz", "files.tgz", "files.tar.xz"] {
            let r = assess(Some(name), "application/octet-stream", None);
            assert_eq!(r.iter().map(|r| (r.kind, r.level)).collect::<Vec<_>>(), vec![(K::ArchiveUnchecked, AttachmentRiskLevel::Notice)], "{name}");
        }
        // A RAR under another name says what it is too.
        assert_eq!(kinds("photo.jpg", "image/jpeg", Some(b"Rar!\x1a\x07\x00")), vec![K::TypeMismatch, K::ArchiveUnchecked]);
    }

    /// An OLE compound file with these storages (`a/b` nests).
    fn ole_with(storages: &[&str]) -> Vec<u8> {
        let mut f = cfb::CompoundFile::create(std::io::Cursor::new(Vec::new())).unwrap();
        for s in storages {
            f.create_storage_all(format!("/{s}")).unwrap();
        }
        f.create_stream("/WordDocument").unwrap();
        f.flush().unwrap();
        f.into_inner().into_inner()
    }

    #[test]
    fn old_office_files_with_macros() {
        let doc = ole_with(&["Macros/VBA"]);
        let r = assess(Some("letter.doc"), "application/msword", Some(&doc));
        assert_eq!((r[0].kind, r[0].detail.as_deref()), (K::OfficeMacros, Some("doc")));
        let xls = ole_with(&["_VBA_PROJECT_CUR/VBA"]);
        assert_eq!(assess(Some("budget.xls"), "application/vnd.ms-excel", Some(&xls))[0].detail.as_deref(), Some("xls"));
        // Renamed, it is still found by its data.
        assert_eq!(kinds("report.dat", "application/octet-stream", Some(&doc)), vec![K::OfficeMacros]);
        // Without macros: nothing.
        assert!(kinds("letter.doc", "application/msword", Some(&ole_with(&["ObjectPool"]))).is_empty());
    }

    #[test]
    fn sniffing() {
        assert_eq!(sniff(&pe()), Some(Sniffed::Program));
        // "MZ" without a PE header is no program.
        assert_eq!(sniff(b"MZ hello"), None);
        assert_eq!(sniff(&[0x4C, 0, 0, 0, 0x01, 0x14, 0x02, 0, 0]), Some(Sniffed::Shortcut));
        let mut iso = vec![0u8; 0x8010];
        iso[0x8001..0x8006].copy_from_slice(b"CD001");
        assert_eq!(sniff(&iso), Some(Sniffed::DiskImage));
        assert_eq!(sniff(b"\xEF\xBB\xBF\n <svg xmlns="), Some(Sniffed::Svg));
        assert_eq!(sniff(b"<BODY onload=x>"), Some(Sniffed::Html));
        assert_eq!(sniff(b"plain text"), None);
        assert_eq!(sniff(b""), None);
    }

    #[test]
    fn stored_checks_get_the_name_rules_of_now() {
        // Cached before web pages were checked: an empty list.
        let found: Vec<K> = with_name_risks(Some("invoice.html"), Vec::new()).into_iter().map(|r| r.kind).collect();
        assert_eq!(found, [K::WebPage]);
        // What the data told is kept, after the name's reasons, once.
        let macros = AttachmentRisk::new(K::OfficeMacros, Some("doc".into()));
        let found = with_name_risks(Some("notes.pdf.html"), vec![macros.clone(), AttachmentRisk::new(K::WebPage, Some("html".into()))]);
        let kinds: Vec<K> = found.iter().map(|r| r.kind).collect();
        assert_eq!(kinds, [K::WebPage, K::DoubleExtension, K::OfficeMacros]);
        // A zip checked when cached is not marked unchecked again.
        assert!(with_name_risks(Some("photos.zip"), Vec::new()).is_empty());
        assert_eq!(with_name_risks(Some("photos.7z"), Vec::new())[0].kind, K::ArchiveUnchecked);
        assert_eq!(with_name_risks(Some("report.pdf"), vec![macros.clone()]), vec![macros]);
    }
}

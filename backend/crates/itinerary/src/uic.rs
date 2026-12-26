//! Rail tickets in the UIC 918.3 container, as printed in an Aztec code on
//! European rail tickets, written from the public layout:
//!
//! - a header: `#UT`, the version (`01` or `02`), the signing company's
//!   RICS code (4 digits), the key id (5), the signature (50 bytes in
//!   version 1, 64 in version 2), the length of what follows (4 digits);
//! - zlib-compressed records, each a 12-byte header (id, 6 characters;
//!   version, 2; length with the header, 4) and its content:
//!   - `U_HEAD`: the issuing company (RICS), the ticket's key (20), when it
//!     was issued (`DDMMYYYYHHMM`), flags, languages;
//!   - `U_TLAY`: the ticket's printed layout (`RCT2` or `PLAI`): fields at a
//!     line and column with their text;
//!   - `U_FLEX`: the ticket's data in the UIC's Flexible Content Barcode
//!     (FCB), ASN.1 in unaligned PER;
//!   - records of single companies (`0080BL` and the like), not read.
//!
//! The signature is not checked (it needs the issuer's public key, and says
//! nothing the mail's own sender does not). What is read: the header, the
//! layout, whose text the per-sender rules can read (`crate::rules`, source
//! `ticket`), and the FCB data (versions 1.3, 2 and 3, `crate::fcb`), whose
//! reservations and one-day tickets are bookings ([`Ticket::bookings`]).
//! The newer UIC 918.9 (DOSIPAS) barcodes and static single-company formats
//! are not this container and are left alone.

use std::io::Read;

/// Largest compressed part read (bytes) and the most it may inflate to.
const MAX_COMPRESSED: usize = 8 << 10;
const MAX_INFLATED: u64 = 64 << 10;
/// Most records and layout fields read.
const MAX_RECORDS: usize = 32;
const MAX_FIELDS: usize = 200;
/// The largest layout rendered (RCT2 is 15 lines of 72 columns).
const MAX_LINES: usize = 40;
const MAX_COLUMNS: usize = 120;

/// One record in the container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub id: String,
    pub version: String,
    pub data: Vec<u8>,
}

/// `U_HEAD`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Head {
    pub issuer: String,
    pub key: String,
    /// When it was issued (`DDMMYYYYHHMM` as written).
    pub issued: Option<chrono::NaiveDateTime>,
}

/// A field of the printed layout (`U_TLAY`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutField {
    pub line: usize,
    pub column: usize,
    pub height: usize,
    pub width: usize,
    pub text: String,
}

/// A UIC 918.3 ticket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticket {
    pub version: u8,
    /// The RICS code of the company that signed it.
    pub signer: String,
    pub records: Vec<Record>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    NotUic,
    Damaged(&'static str),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NotUic => f.write_str("not a UIC 918.3 ticket"),
            Error::Damaged(what) => write!(f, "damaged UIC 918.3 ticket: {what}"),
        }
    }
}

impl std::error::Error for Error {}

pub fn looks_like(data: &[u8]) -> bool {
    data.starts_with(b"#UT01") || data.starts_with(b"#UT02")
}

fn digits(b: &[u8]) -> Option<usize> {
    std::str::from_utf8(b).ok()?.trim().parse().ok()
}

/// Parses the container and its records.
pub fn parse(data: &[u8]) -> Result<Ticket, Error> {
    if !looks_like(data) {
        return Err(Error::NotUic);
    }
    let version = data[4] - b'0';
    let sig_len = if version == 1 { 50 } else { 64 };
    let signer = String::from_utf8_lossy(data.get(5..9).ok_or(Error::Damaged("header"))?).trim().to_string();
    let len_at = 14 + sig_len;
    let len = digits(data.get(len_at..len_at + 4).ok_or(Error::Damaged("header"))?).ok_or(Error::Damaged("length"))?;
    if len > MAX_COMPRESSED {
        return Err(Error::Damaged("too long"));
    }
    let compressed = data.get(len_at + 4..len_at + 4 + len).ok_or(Error::Damaged("cut short"))?;
    let mut inflated = Vec::new();
    flate2::read::ZlibDecoder::new(compressed).take(MAX_INFLATED + 1).read_to_end(&mut inflated).map_err(|_| Error::Damaged("compressed records"))?;
    if inflated.len() as u64 > MAX_INFLATED {
        return Err(Error::Damaged("records too long"));
    }
    let mut records = Vec::new();
    let mut pos = 0;
    while pos + 12 <= inflated.len() && records.len() < MAX_RECORDS {
        let h = &inflated[pos..pos + 12];
        let id = String::from_utf8_lossy(&h[..6]).to_string();
        let rec_version = String::from_utf8_lossy(&h[6..8]).to_string();
        let rec_len = digits(&h[8..12]).ok_or(Error::Damaged("record length"))?;
        if rec_len < 12 {
            return Err(Error::Damaged("record length"));
        }
        let body = inflated.get(pos + 12..pos + rec_len).ok_or(Error::Damaged("record cut short"))?;
        records.push(Record { id, version: rec_version, data: body.to_vec() });
        pos += rec_len;
    }
    Ok(Ticket { version, signer, records })
}

impl Ticket {
    pub fn record(&self, id: &str) -> Option<&Record> {
        self.records.iter().find(|r| r.id == id)
    }

    /// `U_HEAD`, when there.
    pub fn head(&self) -> Option<Head> {
        let d = &self.record("U_HEAD")?.data;
        let text = |r: std::ops::Range<usize>| d.get(r).map(|b| String::from_utf8_lossy(b).trim().to_string());
        let issued = text(24..36).and_then(|s| chrono::NaiveDateTime::parse_from_str(&s, "%d%m%Y%H%M").ok());
        Some(Head { issuer: text(0..4)?, key: text(4..24)?, issued })
    }

    /// The printed layout's standard (`RCT2`, `PLAI`) and fields.
    pub fn layout(&self) -> Option<(String, Vec<LayoutField>)> {
        let d = &self.record("U_TLAY")?.data;
        let standard = String::from_utf8_lossy(d.get(0..4)?).to_string();
        let count = digits(d.get(4..8)?)?.min(MAX_FIELDS);
        let mut fields = Vec::with_capacity(count);
        let mut pos = 8;
        for _ in 0..count {
            let h = d.get(pos..pos + 13)?;
            let (line, column, height, width) = (digits(&h[0..2])?, digits(&h[2..4])?, digits(&h[4..6])?, digits(&h[6..8])?);
            let len = digits(&h[9..13])?;
            let text = d.get(pos + 13..pos + 13 + len)?;
            pos += 13 + len;
            fields.push(LayoutField { line, column, height, width, text: String::from_utf8_lossy(text).to_string() });
        }
        Some((standard, fields))
    }

    /// The layout as text: each field at its line and column, lines as
    /// printed (for the rules; `None` without a layout).
    pub fn layout_text(&self) -> Option<String> {
        let (_, fields) = self.layout()?;
        let mut grid: Vec<Vec<char>> = Vec::new();
        for f in &fields {
            for (i, row) in f.text.split('\n').enumerate().take(f.height.max(1)) {
                let line = f.line + i;
                if line >= MAX_LINES {
                    break;
                }
                if grid.len() <= line {
                    grid.resize(line + 1, Vec::new());
                }
                let g = &mut grid[line];
                for (j, c) in row.chars().enumerate().take(f.width.max(1)) {
                    let col = f.column + j;
                    if col >= MAX_COLUMNS {
                        break;
                    }
                    if g.len() <= col {
                        g.resize(col + 1, ' ');
                    }
                    g[col] = c;
                }
            }
        }
        let text: Vec<String> = grid.into_iter().map(|l| l.into_iter().collect::<String>().trim_end().to_string()).collect();
        Some(text.join("\n").trim_matches('\n').to_string())
    }

    /// Whether the ticket carries FCB data (`U_FLEX`).
    pub fn has_flex(&self) -> bool {
        self.record("U_FLEX").is_some()
    }

    /// The bookings in its FCB data (`U_FLEX`, in a version Rave reads);
    /// none without.
    pub fn bookings(&self) -> Vec<crate::Booking> {
        let Some(r) = self.record("U_FLEX") else { return Vec::new() };
        crate::fcb::Version::of_record(&r.version).map(|v| crate::fcb::bookings(v, &r.data)).unwrap_or_default()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Write;

    fn record(id: &str, body: &[u8]) -> Vec<u8> {
        versioned(id, "01", body)
    }

    fn versioned(id: &str, version: &str, body: &[u8]) -> Vec<u8> {
        let mut r = format!("{id}{version}{:04}", body.len() + 12).into_bytes();
        r.extend_from_slice(body);
        r
    }

    /// A version-1 ticket (made-up company 9999, a zeroed signature) with a
    /// head, a plain layout of `fields` and a FCB record Rave does not read.
    pub fn ticket(fields: &[(usize, usize, &str)]) -> Vec<u8> {
        container(fields, &versioned("U_FLEX", "01", &[0x7f, 0x00]))
    }

    /// A ticket with the FCB 1.3 data of `crate::fcb::tests::sample`.
    pub fn ticket_with_fcb() -> Vec<u8> {
        let fcb = crate::fcb::tests::encode(crate::fcb::Version::V1, &crate::fcb::tests::sample());
        container(&[(0, 0, "EXAMPLE RAIL")], &versioned("U_FLEX", "13", &fcb))
    }

    fn container(fields: &[(usize, usize, &str)], flex: &[u8]) -> Vec<u8> {
        let mut layout = format!("PLAI{:04}", fields.len()).into_bytes();
        for (line, col, text) in fields {
            layout.extend(format!("{line:02}{col:02}01{:02}0{:04}", text.chars().count(), text.len()).bytes());
            layout.extend(text.bytes());
        }
        let head = format!("9999{:<20}{}0DE  ", "EXAMPLE0000000000123", "010320270815");
        let mut records = record("U_HEAD", head.as_bytes());
        records.extend(record("U_TLAY", &layout));
        records.extend_from_slice(flex);
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(&records).unwrap();
        let compressed = z.finish().unwrap();
        let mut out = b"#UT01999900001".to_vec();
        out.extend([0u8; 50]);
        out.extend(format!("{:04}", compressed.len()).bytes());
        out.extend(compressed);
        out
    }

    #[test]
    fn a_ticket_with_its_records() {
        let t = parse(&ticket(&[(1, 0, "EXAMPLE RAIL"), (3, 2, "Example Central"), (3, 30, "Sampleton"), (5, 0, "01.03.27 08:15")])).unwrap();
        assert_eq!((t.version, t.signer.as_str()), (1, "9999"));
        assert_eq!(t.records.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["U_HEAD", "U_TLAY", "U_FLEX"]);
        let h = t.head().unwrap();
        assert_eq!((h.issuer.as_str(), h.key.as_str()), ("9999", "EXAMPLE0000000000123"));
        assert_eq!(h.issued.unwrap().format("%Y-%m-%d %H:%M").to_string(), "2027-03-01 08:15");
        let (standard, fields) = t.layout().unwrap();
        assert_eq!((standard.as_str(), fields.len()), ("PLAI", 4));
        assert_eq!(t.layout_text().unwrap(), "EXAMPLE RAIL\n\n  Example Central             Sampleton\n\n01.03.27 08:15");
        assert!(t.has_flex());
        assert!(t.bookings().is_empty(), "FCB in a version Rave does not read");
        let t = parse(&ticket_with_fcb()).unwrap();
        let got = t.bookings();
        assert_eq!(got.iter().map(|b| b.number.as_deref()).collect::<Vec<_>>(), [Some("EX 421"), Some("EX 422"), None]);
    }

    #[test]
    fn not_a_ticket_or_damaged() {
        assert_eq!(parse(b"M1EXAMPLE"), Err(Error::NotUic));
        let good = ticket(&[]);
        assert!(parse(&good[..good.len() - 3]).is_err(), "cut short");
        let mut bad = good.clone();
        let at = 14 + 50 + 4;
        bad[at] ^= 0xff;
        assert!(parse(&bad).is_err(), "damaged compressed records");
        let mut long = good[..14 + 50].to_vec();
        long.extend(b"9999");
        assert_eq!(parse(&long), Err(Error::Damaged("too long")));
    }
}

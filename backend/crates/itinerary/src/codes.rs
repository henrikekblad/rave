//! What a decoded barcode is (its bytes as the barcode reader gave them)
//! and the bookings it holds.

use chrono::NaiveDate;

use crate::Booking;

/// What a barcode holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Code {
    BoardingPass(crate::bcbp::BoardingPass),
    RailTicket(crate::uic::Ticket),
    /// Something else (a link, a ticket number, a signed format Rave cannot read).
    Other,
}

/// Reads a barcode's content.
pub fn classify(bytes: &[u8]) -> Code {
    if crate::uic::looks_like(bytes) {
        return crate::uic::parse(bytes).map_or(Code::Other, Code::RailTicket);
    }
    match std::str::from_utf8(bytes) {
        Ok(text) if crate::bcbp::looks_like(text.trim_start()) => crate::bcbp::parse(text.trim_start()).map_or(Code::Other, Code::BoardingPass),
        _ => Code::Other,
    }
}

/// The bookings in the barcodes of a mail's attachments (boarding passes,
/// and rail tickets with FCB data), the same booking found twice (a pass
/// printed with two codes, a PDF and its picture) once.
pub fn bookings(codes: &[Vec<u8>], mail_date: NaiveDate) -> Vec<Booking> {
    let mut out = Vec::new();
    for c in codes {
        match classify(c) {
            Code::BoardingPass(bp) => crate::merge::add_all(&mut out, bp.bookings(mail_date)),
            Code::RailTicket(t) => crate::merge::add_all(&mut out, t.bookings()),
            Code::Other => {}
        }
    }
    out
}

/// The printed layouts of the rail tickets among `codes`, as text for the
/// rules (`crate::rules`, source `ticket`).
pub fn ticket_texts(codes: &[Vec<u8>]) -> Vec<String> {
    codes
        .iter()
        .filter_map(|c| match classify(c) {
            Code::RailTicket(t) => t.layout_text(),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_told_apart() {
        let bp = crate::bcbp::tests::one_leg();
        assert!(matches!(classify(bp.as_bytes()), Code::BoardingPass(_)));
        assert!(matches!(classify(&crate::uic::tests::ticket(&[])), Code::RailTicket(_)));
        assert_eq!(classify(b"https://example.com/t/1"), Code::Other);
        assert_eq!(classify(b"M1 too short"), Code::Other);
        assert_eq!(classify(&[0xff, 0x00, 0x12]), Code::Other);
        // The same pass twice: one booking.
        let d = NaiveDate::from_ymd_opt(2027, 2, 10).unwrap();
        let found = bookings(&[bp.clone().into_bytes(), bp.into_bytes(), b"other".to_vec()], d);
        assert_eq!(found.len(), 1);
        let ticket = crate::uic::tests::ticket(&[(0, 0, "Example Rail")]);
        assert_eq!(ticket_texts(&[ticket.clone(), b"x".to_vec()]), ["Example Rail"]);
        assert!(bookings(&[ticket], d).is_empty(), "no FCB data Rave reads");
        // A ticket with FCB data, twice (two codes on one ticket): its bookings once.
        let fcb = crate::uic::tests::ticket_with_fcb();
        assert_eq!(bookings(&[fcb.clone(), fcb], d).len(), 3);
    }
}

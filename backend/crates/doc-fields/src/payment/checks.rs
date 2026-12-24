//! Check digits of payment numbers: mod 10 (Luhn) for Swedish OCR numbers,
//! Bankgiro and PlusGiro numbers and the amount on a payment slip; mod 97
//! (ISO 7064) for IBANs and RF creditor references (ISO 11649). For the
//! Nordic neighbours and Switzerland: Norwegian KID numbers (Luhn or mod 11)
//! and account numbers (mod 11), the Finnish reference (weights 7-3-1), the
//! Danish FI payment ID (Luhn) and the Swiss QR reference (mod 10
//! recursive).

/// Whether the digits `s` end in a right Luhn (mod 10) check digit.
pub fn luhn(s: &str) -> bool {
    if s.len() < 2 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let sum: u32 = s
        .bytes()
        .rev()
        .enumerate()
        .map(|(i, b)| {
            let d = u32::from(b - b'0');
            if i % 2 == 1 {
                let d2 = d * 2;
                if d2 > 9 { d2 - 9 } else { d2 }
            } else {
                d
            }
        })
        .sum();
    sum.is_multiple_of(10)
}

/// The Luhn check digit for the digits `s`.
#[cfg(test)]
pub fn luhn_digit(s: &str) -> char {
    (b'0'..=b'9').map(char::from).find(|d| luhn(&format!("{s}{d}"))).unwrap_or('0')
}

/// Letters and digits as ISO 7064 mod 97 counts them (A = 10 … Z = 35), the
/// rest of `s` taken mod 97; `None` for other characters.
fn mod97(s: &str) -> Option<u32> {
    let mut rest: u32 = 0;
    for c in s.chars() {
        let v = c.to_digit(36)?;
        rest = if v >= 10 { (rest * 100 + v) % 97 } else { (rest * 10 + v) % 97 };
    }
    Some(rest)
}

/// IBAN lengths by country (the SEPA countries and their neighbours; a
/// country not listed may be 15 to 34 long).
const IBAN_LENGTHS: &[(&str, usize)] = &[
    ("AD", 24), ("AT", 20), ("BE", 16), ("BG", 22), ("CH", 21), ("CY", 28), ("CZ", 24), ("DE", 22), ("DK", 18), ("EE", 20),
    ("ES", 24), ("FI", 18), ("FO", 18), ("FR", 27), ("GB", 22), ("GI", 23), ("GL", 18), ("GR", 27), ("HR", 21), ("HU", 28),
    ("IE", 22), ("IS", 26), ("IT", 27), ("LI", 21), ("LT", 20), ("LU", 20), ("LV", 21), ("MC", 27), ("MT", 31), ("NL", 18),
    ("NO", 15), ("PL", 28), ("PT", 25), ("RO", 24), ("SE", 24), ("SI", 19), ("SK", 24), ("SM", 27), ("VA", 22), ("UA", 29),
];

/// The length of an IBAN of `country`, if known.
pub fn iban_length(country: &str) -> Option<usize> {
    IBAN_LENGTHS.iter().find(|(c, _)| *c == country).map(|(_, n)| *n)
}

/// Whether `s` (upper case, no spaces) is an IBAN: two letters, two check
/// digits, its country's length, mod 97 is 1.
pub fn iban(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() < 15 || b.len() > 34 || !b[..2].iter().all(u8::is_ascii_uppercase) || !b[2..4].iter().all(u8::is_ascii_digit) {
        return false;
    }
    if !b.iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) {
        return false;
    }
    if iban_length(&s[..2]).is_some_and(|n| n != b.len()) {
        return false;
    }
    mod97(&format!("{}{}", &s[4..], &s[..4])) == Some(1)
}

/// Whether `s` (upper case, no spaces) is an RF creditor reference:
/// `RF`, two check digits, 1 to 21 letters or digits, mod 97 is 1.
pub fn rf(s: &str) -> bool {
    let b = s.as_bytes();
    if !(5..=25).contains(&b.len()) || !s.starts_with("RF") || !b[2..4].iter().all(u8::is_ascii_digit) {
        return false;
    }
    if !b[4..].iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) {
        return false;
    }
    mod97(&format!("{}{}", &s[4..], &s[..4])) == Some(1)
}

/// Whether `digits` is a Bankgiro number: 7 or 8 digits, Luhn.
pub fn bankgiro(digits: &str) -> bool {
    (7..=8).contains(&digits.len()) && luhn(digits)
}

/// Whether `digits` is a PlusGiro number: 2 to 8 digits, Luhn.
pub fn plusgiro(digits: &str) -> bool {
    (2..=8).contains(&digits.len()) && luhn(digits)
}

/// A Bankgiro number as written: `NNN-NNNN` or `NNNN-NNNN`.
pub fn format_bankgiro(digits: &str) -> String {
    let (a, b) = digits.split_at(digits.len() - 4);
    format!("{a}-{b}")
}

/// A PlusGiro number as written: pairs from the right, the check digit after
/// a dash (`12 34 56-7`; a lone first digit joins the next pair: `477 92 02-3`).
pub fn format_plusgiro(digits: &str) -> String {
    let (body, check) = digits.split_at(digits.len() - 1);
    let mut groups: Vec<&str> = Vec::new();
    let mut end = body.len();
    while end > 0 {
        let start = end.saturating_sub(2);
        groups.push(&body[start..end]);
        end = start;
    }
    groups.reverse();
    if groups.len() > 1 && groups[0].len() == 1 {
        let first = format!("{}{}", groups[0], groups[1]);
        let rest = groups[2..].join(" ");
        return if rest.is_empty() { format!("{first}-{check}") } else { format!("{first} {rest}-{check}") };
    }
    format!("{}-{check}", groups.join(" "))
}

/// Mod 11 with weights 2, 3, 4, 5, 6, 7, 2, 3… from the right over `body`:
/// the check digit, or `None` when it would be 10 (no such number).
fn mod11_digit(body: &str) -> Option<u32> {
    let sum: u32 = body.bytes().rev().enumerate().map(|(i, b)| u32::from(b - b'0') * (2 + (i as u32 % 6))).sum();
    match 11 - sum % 11 {
        11 => Some(0),
        10 => None,
        d => Some(d),
    }
}

/// Whether the digits `s` end in a right mod 11 check digit (weights 2–7
/// from the right; a remainder that gives 10 has no number).
pub fn mod11(s: &str) -> bool {
    if s.len() < 2 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let (body, check) = s.split_at(s.len() - 1);
    mod11_digit(body).is_some_and(|d| u32::from(check.as_bytes()[0] - b'0') == d)
}

/// Whether `s` is a Norwegian KID number (Mastercard Payment Services,
/// formerly Nets/BBS): 2 to 25 digits ending in a Luhn (MOD10) or a mod 11
/// (MOD11) check digit; MOD11's 10 is written `-`.
pub fn kid(s: &str) -> bool {
    if !(2..=25).contains(&s.len()) {
        return false;
    }
    match s.strip_suffix('-') {
        Some(body) => body.bytes().all(|b| b.is_ascii_digit()) && !body.is_empty() && {
            let sum: u32 = body.bytes().rev().enumerate().map(|(i, b)| u32::from(b - b'0') * (2 + (i as u32 % 6))).sum();
            sum % 11 == 1
        },
        None => luhn(s) || mod11(s),
    }
}

/// Whether `digits` is a Norwegian account number (Bits' standard): 11
/// digits, the last a mod 11 check digit with weights 5, 4, 3, 2, 7, 6, 5,
/// 4, 3, 2.
pub fn no_account(digits: &str) -> bool {
    digits.len() == 11 && digits.bytes().all(|b| b.is_ascii_digit()) && mod11(digits)
}

/// A Norwegian account number as written: `1234.56.78903`.
pub fn format_no_account(digits: &str) -> String {
    format!("{}.{}.{}", &digits[..4], &digits[4..6], &digits[6..])
}

/// Whether `digits` is a Finnish national reference (viitenumero, Finance
/// Finland): 4 to 20 digits, the last a check digit over the others with
/// weights 7, 3, 1 from the right (ten minus the sum's last digit).
pub fn fi_reference(digits: &str) -> bool {
    if !(4..=20).contains(&digits.len()) || !digits.bytes().all(|b| b.is_ascii_digit()) || digits.starts_with('0') {
        return false;
    }
    let (body, check) = digits.split_at(digits.len() - 1);
    let sum: u32 = body.bytes().rev().enumerate().map(|(i, b)| u32::from(b - b'0') * [7, 3, 1][i % 3]).sum();
    (10 - sum % 10) % 10 == u32::from(check.as_bytes()[0] - b'0')
}

/// A Finnish reference as written: groups of five from the right
/// (`86851 62596 19897`).
pub fn format_fi_reference(digits: &str) -> String {
    let first = digits.len() % 5;
    let mut groups: Vec<&str> = Vec::new();
    if first > 0 {
        groups.push(&digits[..first]);
    }
    groups.extend(digits.as_bytes()[first..].chunks(5).map(|c| std::str::from_utf8(c).unwrap_or_default()));
    groups.join(" ")
}

/// Mod 10 recursive (the Swiss QR reference's, SIX): the check digit for
/// the digits `body`.
fn mod10_recursive(body: &str) -> u32 {
    const TABLE: [u32; 10] = [0, 9, 4, 6, 8, 2, 7, 1, 3, 5];
    let carry = body.bytes().fold(0, |carry, b| TABLE[((carry + u32::from(b - b'0')) % 10) as usize]);
    (10 - carry) % 10
}

/// Whether `digits` is a Swiss QR reference: 27 digits, the last a mod 10
/// recursive check digit, not all zeros.
pub fn qr_reference(digits: &str) -> bool {
    if digits.len() != 27 || !digits.bytes().all(|b| b.is_ascii_digit()) || digits.bytes().all(|b| b == b'0') {
        return false;
    }
    let (body, check) = digits.split_at(26);
    mod10_recursive(body) == u32::from(check.as_bytes()[0] - b'0')
}

/// A QR reference as written: two digits, then groups of five
/// (`21 00000 00003 13947 14300 09017`).
pub fn format_qr_reference(digits: &str) -> String {
    let (head, rest) = digits.split_at(2);
    let groups: Vec<&str> = rest.as_bytes().chunks(5).map(|c| std::str::from_utf8(c).unwrap_or_default()).collect();
    format!("{head} {}", groups.join(" "))
}

/// Whether `s` (an IBAN, upper case, no spaces) is a Swiss or
/// Liechtenstein QR-IBAN: its bank's id (IID, the 5th to 9th digits)
/// within 30000–31999, as only a QR reference may go with.
pub fn qr_iban(s: &str) -> bool {
    (s.starts_with("CH") || s.starts_with("LI")) && iban(s) && s[4..9].parse::<u32>().is_ok_and(|iid| (30000..=31999).contains(&iid))
}

/// An IBAN or RF reference in groups of four (`SE45 5000 0000 …`).
pub fn in_fours(s: &str) -> String {
    s.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luhn_numbers() {
        assert!(luhn("50505056") && luhn("1234567897") && luhn("18"));
        assert!(!luhn("50505057") && !luhn("1234567890") && !luhn("") && !luhn("5") && !luhn("12a4"));
        assert_eq!(luhn_digit("123456789"), '7');
    }

    #[test]
    fn ibans() {
        // The example IBANs of the registry (generic, not real accounts).
        assert!(iban("SE4550000000058398257466"));
        assert!(iban("DE89370400440532013000"));
        assert!(iban("GB82WEST12345698765432"));
        assert!(iban("FI2112345600000785"));
        assert!(!iban("SE4550000000058398257467"), "check digits");
        assert!(!iban("SE455000000005839825746"), "Sweden's length");
        assert!(!iban("se4550000000058398257466"), "upper case only");
        assert!(!iban("SE45"));
    }

    #[test]
    fn rf_references() {
        assert!(rf("RF18539007547034"));
        assert!(rf("RF712348231"));
        assert!(!rf("RF19539007547034"));
        assert!(!rf("RF18"));
        assert!(!rf("XX18539007547034"));
    }

    #[test]
    fn kid_numbers() {
        // MOD10 (Luhn) and MOD11, as Mastercard Payment Services publishes them.
        assert!(kid("1234567890128") && kid("12345678903"));
        assert!(!kid("1234567890127") && !kid("1") && !kid("12a"));
        // MOD11 whose remainder gives 10 is written with `-`.
        let dash = (100..999).map(|n| n.to_string()).find(|b| mod11_digit(b).is_none()).unwrap();
        assert!(kid(&format!("{dash}-")) && !mod11(&format!("{dash}0")));
    }

    #[test]
    fn norwegian_accounts() {
        // Made up, with the right check digit.
        assert!(no_account("12345678903"));
        assert!(!no_account("12345678904") && !no_account("1234567890") && !no_account("1234567890a"));
        assert_eq!(format_no_account("12345678903"), "1234.56.78903");
    }

    #[test]
    fn finnish_references() {
        // Finance Finland's bar code guide, test invoices 1–9.
        for r in ["868516259619897", "559582243294671", "69875672083435364", "7758474790647489", "78777679656628687", "868624", "92125374252539897737", "590738390", "1357914"] {
            assert!(fi_reference(r), "{r}");
        }
        assert!(!fi_reference("868516259619898") && !fi_reference("123") && !fi_reference("0123456"));
        assert_eq!(format_fi_reference("868516259619897"), "86851 62596 19897");
        assert_eq!(format_fi_reference("69875672083435364"), "69 87567 20834 35364");
    }

    #[test]
    fn swiss_qr_references() {
        // SIX's QR-bill implementation guidelines' example.
        assert!(qr_reference("210000000003139471430009017"));
        assert!(!qr_reference("210000000003139471430009018") && !qr_reference("21000000000313947143000901"));
        assert!(!qr_reference("000000000000000000000000000"));
        assert_eq!(format_qr_reference("210000000003139471430009017"), "21 00000 00003 13947 14300 09017");
        assert!(qr_iban("CH4431999123000889012"));
        assert!(!qr_iban("CH5800791123000889012") && iban("CH5800791123000889012"));
    }

    #[test]
    fn giro_numbers() {
        assert!(bankgiro("50505056") && bankgiro("1234566"));
        assert!(!bankgiro("50505057") && !bankgiro("123456789"));
        assert!(plusgiro("12345674") && plusgiro("18"));
        assert!(!plusgiro("12345675"));
        assert_eq!(format_bankgiro("50505056"), "5050-5056");
        assert_eq!(format_bankgiro("1234566"), "123-4566");
        assert_eq!(format_plusgiro("12345674"), "123 45 67-4");
        assert_eq!(format_plusgiro("1234566"), "12 34 56-6");
        assert_eq!(format_plusgiro("18"), "1-8");
        assert_eq!(in_fours("SE4550000000058398257466"), "SE45 5000 0000 0583 9825 7466");
    }
}

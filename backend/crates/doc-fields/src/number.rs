//! Numbers as people write them on documents.

/// A decimal number as written in Swedish or English (`1 250,50`,
/// `1,250.50`, `1250.5`).
pub fn parse_decimal(s: &str) -> Option<f64> {
    let s: String = s.trim().chars().filter(|c| !c.is_whitespace() && *c != '\u{a0}' && *c != '\'').collect();
    let (neg, s) = match s.strip_prefix('-') {
        Some(rest) => (true, rest.to_string()),
        None => (false, s),
    };
    if s.is_empty() || !s.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',') {
        return None;
    }
    let last_sep = s.rfind(['.', ',']);
    let normal = match last_sep {
        // The last separator is the decimal point when two or fewer
        // digits follow it (1,250.50; 1.250,5); else it groups thousands
        // (1,250 is 1250).
        Some(i) if s.len() - i - 1 <= 2 => {
            let (int, frac) = s.split_at(i);
            format!("{}.{}", int.replace(['.', ','], ""), &frac[1..])
        }
        Some(_) => s.replace(['.', ','], ""),
        None => s,
    };
    let v: f64 = normal.parse().ok()?;
    v.is_finite().then_some(if neg { -v } else { v })
}

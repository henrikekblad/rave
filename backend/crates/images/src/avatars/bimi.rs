//! BIMI (Brand Indicators for Message Identification): a domain publishes its
//! logo at `default._bimi.<domain>` as `v=BIMI1; l=<https URL of an SVG>`.
//! It is only honoured for domains whose DMARC policy is enforcing
//! (`p=quarantine` or `p=reject` at 100 %), as the BIMI draft requires: mail
//! claiming such a domain that fails DMARC is rejected or put in spam by the
//! receiving server, so the logo is not shown for forgeries that reach the
//! inbox only when that server checks DMARC (see docs/features.md).

/// Longest TXT record considered.
pub const MAX_RECORD_LEN: usize = 2048;
/// Longest logo URL accepted.
const MAX_URL_LEN: usize = 1024;

/// The tags of a `tag=value; ...` record (DMARC, BIMI), the first being `v`.
fn tags(record: &str) -> Option<Vec<(String, String)>> {
    if record.len() > MAX_RECORD_LEN {
        return None;
    }
    let mut out = Vec::new();
    for part in record.split(';') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let (k, v) = part.split_once('=')?;
        out.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
    }
    Some(out)
}

fn tag<'a>(tags: &'a [(String, String)], name: &str) -> Option<&'a str> {
    tags.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

/// A DMARC record's policy for the domain itself (`p`) and its subdomains (`sp`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dmarc {
    pub p: String,
    pub sp: Option<String>,
    pub pct: u32,
}

/// Parse a DMARC record; None when it is not one (or is malformed).
pub fn parse_dmarc(record: &str) -> Option<Dmarc> {
    let tags = tags(record)?;
    let (first, version) = tags.first()?;
    if first != "v" || version != "DMARC1" {
        return None;
    }
    let p = tag(&tags, "p")?.to_ascii_lowercase();
    let sp = tag(&tags, "sp").map(str::to_ascii_lowercase);
    let pct = match tag(&tags, "pct") {
        Some(v) => v.parse().ok().filter(|n| *n <= 100)?,
        None => 100,
    };
    Some(Dmarc { p, sp, pct })
}

impl Dmarc {
    /// Whether mail failing DMARC is quarantined or rejected, all of it.
    /// `subdomain`: the record was found at the organisational domain for a
    /// subdomain, whose policy is `sp` (falling back to `p`).
    pub fn enforcing(&self, subdomain: bool) -> bool {
        let policy = if subdomain { self.sp.as_deref().unwrap_or(&self.p) } else { &self.p };
        matches!(policy, "quarantine" | "reject") && self.pct == 100
    }
}

/// The one DMARC record among a name's TXT records (none or several: no policy).
pub fn dmarc_of(records: &[String]) -> Option<Dmarc> {
    let mut found = records.iter().filter(|r| r.trim_start().starts_with("v=DMARC1"));
    let first = found.next()?;
    if found.next().is_some() {
        return None;
    }
    parse_dmarc(first)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Bimi {
    /// The logo's URL.
    Logo(String),
    /// A valid record that declines to show a logo (`l=` empty).
    Declined,
}

/// Parse a BIMI record. None when it is not a valid one: no `v=BIMI1` first,
/// no `l=` tag, a logo that is not https, or too long.
pub fn parse_bimi(record: &str) -> Option<Bimi> {
    let tags = tags(record)?;
    let (first, version) = tags.first()?;
    if first != "v" || !version.eq_ignore_ascii_case("BIMI1") {
        return None;
    }
    let l = tag(&tags, "l")?;
    // Several URLs may be listed; the first is used.
    let url = l.split(',').next().unwrap_or("").trim();
    if url.is_empty() {
        return Some(Bimi::Declined);
    }
    if url.len() > MAX_URL_LEN {
        return None;
    }
    let parsed = url::Url::parse(url).ok()?;
    if parsed.scheme() != "https" || parsed.host_str().is_none() {
        return None;
    }
    Some(Bimi::Logo(parsed.to_string()))
}

/// The one BIMI record among a name's TXT records.
pub fn bimi_of(records: &[String]) -> Option<Bimi> {
    let mut found = records.iter().filter(|r| r.trim_start().to_ascii_lowercase().starts_with("v=bimi1"));
    let first = found.next()?;
    if found.next().is_some() {
        return None;
    }
    parse_bimi(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bimi_records() {
        assert_eq!(
            parse_bimi("v=BIMI1; l=https://example.com/logo.svg; a=https://example.com/vmc.pem"),
            Some(Bimi::Logo("https://example.com/logo.svg".into()))
        );
        assert_eq!(parse_bimi("v=BIMI1;l=https://a.example/x.svg,https://b.example/y.svg"), Some(Bimi::Logo("https://a.example/x.svg".into())));
        assert_eq!(parse_bimi("v=BIMI1; l=; a=;"), Some(Bimi::Declined));
        assert_eq!(parse_bimi("v=BIMI1; a=https://example.com/vmc.pem"), None, "l= missing");
        assert_eq!(parse_bimi("v=BIMI1; l=http://example.com/logo.svg"), None, "not https");
        assert_eq!(parse_bimi("v=BIMI1; l=javascript:alert(1)"), None);
        assert_eq!(parse_bimi("l=https://example.com/logo.svg; v=BIMI1"), None, "v= must come first");
        assert_eq!(parse_bimi("v=BIMI2; l=https://example.com/logo.svg"), None);
        assert_eq!(parse_bimi("v=BIMI1; garbage"), None, "malformed");
        assert_eq!(parse_bimi(""), None);
        let long = format!("v=BIMI1; l=https://example.com/{}.svg", "a".repeat(MAX_RECORD_LEN));
        assert_eq!(parse_bimi(&long), None, "too large");
        let long_url = format!("v=BIMI1; l=https://example.com/{}.svg", "a".repeat(1100));
        assert_eq!(parse_bimi(&long_url), None, "URL too long");
        // Several records: none is used.
        let two = vec!["v=BIMI1; l=https://a.example/x.svg".to_string(), "v=BIMI1; l=https://b.example/y.svg".to_string()];
        assert_eq!(bimi_of(&two), None);
        assert_eq!(bimi_of(&["other".to_string(), two[0].clone()]), Some(Bimi::Logo("https://a.example/x.svg".into())));
    }

    #[test]
    fn dmarc_policy() {
        let enforcing = |r: &str, sub: bool| parse_dmarc(r).is_some_and(|d| d.enforcing(sub));
        assert!(enforcing("v=DMARC1; p=reject", false));
        assert!(enforcing("v=DMARC1; p=quarantine; pct=100; rua=mailto:d@example.com", false));
        assert!(enforcing("v=DMARC1;p=REJECT", false));
        assert!(!enforcing("v=DMARC1; p=none", false));
        assert!(!enforcing("v=DMARC1; p=reject; pct=50", false), "not all of it");
        assert!(!enforcing("v=DMARC1; p=reject; pct=x", false), "malformed pct");
        assert!(!enforcing("v=DMARC1; p=reject; pct=200", false));
        assert!(!enforcing("p=reject; v=DMARC1", false), "v= first");
        assert!(!enforcing("v=DMARC1", false), "no policy");
        // Subdomains follow sp=, else p=.
        assert!(!enforcing("v=DMARC1; p=reject; sp=none", true));
        assert!(enforcing("v=DMARC1; p=none; sp=reject", true));
        assert!(enforcing("v=DMARC1; p=reject", true));
        // Exactly one record.
        let r = |s: &str| s.to_string();
        assert!(dmarc_of(&[r("v=spf1 -all"), r("v=DMARC1; p=reject")]).is_some());
        assert!(dmarc_of(&[r("v=DMARC1; p=reject"), r("v=DMARC1; p=none")]).is_none());
        assert!(dmarc_of(&[]).is_none());
    }
}

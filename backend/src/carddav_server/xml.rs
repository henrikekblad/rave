//! The XML of CardDAV requests (RFC 6352 REPORTs, RFC 6578 sync-collection),
//! read with the WebDAV server's `roxmltree` rules (no DTDs, bodies capped
//! before parsing, namespaces matched by URI), and addressbook-query filters.

use std::collections::HashMap;

use crate::webdav::xml::{self as wx, MAX_PROPS, Name, Propfind};

pub const CARDDAV: &str = "urn:ietf:params:xml:ns:carddav";
pub const CS: &str = "http://calendarserver.org/ns/";

/// The start of a multistatus answer with the CardDAV namespaces bound.
pub const MULTISTATUS_OPEN: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<D:multistatus xmlns:D=\"DAV:\" xmlns:C=\"urn:ietf:params:xml:ns:carddav\" xmlns:CS=\"http://calendarserver.org/ns/\">";

/// Most hrefs in one addressbook-multiget.
pub const MAX_HREFS: usize = 1000;
/// Most prop-filters and text-matches in one addressbook-query.
const MAX_FILTERS: usize = 50;

pub fn name(ns: &str, local: &str) -> Name {
    Name { ns: ns.into(), local: local.into() }
}

fn el_is(n: &roxmltree::Node, ns: &str, local: &str) -> bool {
    n.is_element() && n.tag_name().name() == local && n.tag_name().namespace() == Some(ns)
}

fn children<'a, 'i>(n: roxmltree::Node<'a, 'i>) -> impl Iterator<Item = roxmltree::Node<'a, 'i>> {
    n.children().filter(|c| c.is_element())
}

/// Why a request body is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadXml {
    /// Not what the method takes (400).
    Invalid,
    /// A filter Rave does not evaluate (403 `CARDDAV:supported-filter`).
    UnsupportedFilter,
    /// A collation Rave does not have (403 `CARDDAV:supported-collation`).
    UnsupportedCollation,
}

/// The properties a REPORT asks for (`prop`, `allprop`, `propname`; none: the ETag).
fn props_of(root: roxmltree::Node) -> Result<Propfind, BadXml> {
    for c in children(root) {
        if wx::is(&c, "allprop") {
            return Ok(Propfind::All(Vec::new()));
        }
        if wx::is(&c, "propname") {
            return Ok(Propfind::Names);
        }
        if wx::is(&c, "prop") {
            let list: Vec<Name> = children(c).map(wx::name_of).collect();
            if list.len() > MAX_PROPS {
                return Err(BadXml::Invalid);
            }
            return Ok(Propfind::Props(list));
        }
    }
    Ok(Propfind::Props(vec![Name::dav("getetag")]))
}

/// How a text-match compares (RFC 6352 §10.5.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchType {
    Equals,
    Contains,
    StartsWith,
    EndsWith,
}

/// A `text-match`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextMatch {
    pub text: String,
    pub kind: MatchType,
    pub negate: bool,
    /// `i;unicode-casemap` (the default) or `i;ascii-casemap` rather than `i;octet`.
    pub caseless: bool,
}

impl TextMatch {
    pub fn matches(&self, value: &str) -> bool {
        let (v, t) = if self.caseless { (value.to_lowercase(), self.text.to_lowercase()) } else { (value.to_string(), self.text.clone()) };
        let hit = match self.kind {
            MatchType::Equals => v == t,
            MatchType::Contains => v.contains(&t),
            MatchType::StartsWith => v.starts_with(&t),
            MatchType::EndsWith => v.ends_with(&t),
        };
        hit != self.negate
    }
}

/// A `prop-filter`: a property defined, not defined, or with values that match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropFilter {
    /// Upper case.
    pub name: String,
    /// `allof` rather than `anyof` over its text-matches.
    pub all: bool,
    pub not_defined: bool,
    pub matches: Vec<TextMatch>,
}

impl PropFilter {
    fn test(&self, props: &HashMap<String, Vec<String>>) -> bool {
        let values = props.get(&self.name).map(Vec::as_slice).unwrap_or_default();
        if self.not_defined {
            return values.is_empty();
        }
        if values.is_empty() {
            return false;
        }
        if self.matches.is_empty() {
            return true;
        }
        let one = |m: &TextMatch| values.iter().any(|v| m.matches(v));
        if self.all { self.matches.iter().all(one) } else { self.matches.iter().any(one) }
    }
}

/// An addressbook-query filter; no prop-filter: every card.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Filter {
    /// `allof` rather than `anyof` over its prop-filters.
    pub all: bool,
    pub props: Vec<PropFilter>,
}

impl Filter {
    /// Whether a card (its properties' values, by upper-case name) matches.
    pub fn test(&self, props: &HashMap<String, Vec<String>>) -> bool {
        if self.props.is_empty() {
            return true;
        }
        if self.all { self.props.iter().all(|p| p.test(props)) } else { self.props.iter().any(|p| p.test(props)) }
    }
}

/// A REPORT body.
#[derive(Debug, Clone, PartialEq)]
pub enum Report {
    Multiget { props: Propfind, hrefs: Vec<String> },
    Query { props: Propfind, filter: Filter, limit: Option<usize> },
    Sync { props: Propfind, token: String, limit: Option<usize> },
    /// Another report (expand-property...): 403 `DAV:supported-report`.
    Other,
}

fn all_of(n: &roxmltree::Node) -> Result<bool, BadXml> {
    match n.attribute("test").unwrap_or("anyof") {
        "anyof" => Ok(false),
        "allof" => Ok(true),
        _ => Err(BadXml::Invalid),
    }
}

fn text_match(n: roxmltree::Node) -> Result<TextMatch, BadXml> {
    let caseless = match n.attribute("collation").unwrap_or("i;unicode-casemap") {
        "i;unicode-casemap" | "i;ascii-casemap" => true,
        "i;octet" => false,
        _ => return Err(BadXml::UnsupportedCollation),
    };
    let kind = match n.attribute("match-type").unwrap_or("contains") {
        "equals" => MatchType::Equals,
        "contains" => MatchType::Contains,
        "starts-with" => MatchType::StartsWith,
        "ends-with" => MatchType::EndsWith,
        _ => return Err(BadXml::Invalid),
    };
    let negate = n.attribute("negate-condition").is_some_and(|v| v == "yes");
    Ok(TextMatch { text: n.text().unwrap_or_default().to_string(), kind, negate, caseless })
}

fn filter(n: roxmltree::Node) -> Result<Filter, BadXml> {
    let mut out = Filter { all: all_of(&n)?, props: Vec::new() };
    let mut count = 0;
    for p in children(n) {
        if !el_is(&p, CARDDAV, "prop-filter") {
            return Err(BadXml::Invalid);
        }
        let name = p.attribute("name").map(|v| v.trim().to_ascii_uppercase()).filter(|v| !v.is_empty()).ok_or(BadXml::Invalid)?;
        let mut pf = PropFilter { name, all: all_of(&p)?, not_defined: false, matches: Vec::new() };
        for c in children(p) {
            count += 1;
            if count > MAX_FILTERS {
                return Err(BadXml::Invalid);
            }
            if el_is(&c, CARDDAV, "is-not-defined") {
                pf.not_defined = true;
            } else if el_is(&c, CARDDAV, "text-match") {
                pf.matches.push(text_match(c)?);
            } else {
                // param-filter: parameters are not evaluated.
                return Err(BadXml::UnsupportedFilter);
            }
        }
        out.props.push(pf);
    }
    Ok(out)
}

fn limit(root: roxmltree::Node, ns: &str) -> Result<Option<usize>, BadXml> {
    children(root)
        .find(|c| el_is(c, ns, "limit"))
        .and_then(|l| children(l).find(|c| el_is(c, ns, "nresults")))
        .map(|n| n.text().unwrap_or_default().trim().parse::<usize>().map_err(|_| BadXml::Invalid))
        .transpose()
}

/// A REPORT body.
pub fn report(body: &[u8]) -> Result<Report, BadXml> {
    let doc = wx::parse(body).map_err(|_| BadXml::Invalid)?;
    let root = doc.root_element();
    if el_is(&root, CARDDAV, "addressbook-multiget") {
        let hrefs: Vec<String> = children(root).filter(|c| wx::is(c, "href")).map(|c| c.text().unwrap_or_default().trim().to_string()).collect();
        if hrefs.len() > MAX_HREFS {
            return Err(BadXml::Invalid);
        }
        return Ok(Report::Multiget { props: props_of(root)?, hrefs });
    }
    if el_is(&root, CARDDAV, "addressbook-query") {
        let filter = match children(root).find(|c| el_is(c, CARDDAV, "filter")) {
            Some(f) => filter(f)?,
            None => Filter::default(),
        };
        return Ok(Report::Query { props: props_of(root)?, filter, limit: limit(root, CARDDAV)? });
    }
    if wx::is(&root, "sync-collection") {
        let token = children(root).find(|c| wx::is(c, "sync-token")).and_then(|c| c.text()).unwrap_or_default().trim().to_string();
        if let Some(level) = children(root).find(|c| wx::is(c, "sync-level"))
            && level.text().unwrap_or_default().trim() != "1"
        {
            return Err(BadXml::Invalid);
        }
        return Ok(Report::Sync { props: props_of(root)?, token, limit: limit(root, wx::NS)? });
    }
    Ok(Report::Other)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(pairs: &[(&str, &str)]) -> HashMap<String, Vec<String>> {
        let mut m: HashMap<String, Vec<String>> = HashMap::new();
        for (k, v) in pairs {
            m.entry(k.to_string()).or_default().push(v.to_string());
        }
        m
    }

    #[test]
    fn reports_are_read() {
        let r = report(br#"<C:addressbook-multiget xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:carddav"><D:prop><D:getetag/><C:address-data/></D:prop><D:href>/dav/addressbooks/a/contacts/x.vcf</D:href></C:addressbook-multiget>"#).unwrap();
        let Report::Multiget { props: Propfind::Props(p), hrefs } = r else { panic!() };
        assert_eq!(p, vec![Name::dav("getetag"), name(CARDDAV, "address-data")]);
        assert_eq!(hrefs, vec!["/dav/addressbooks/a/contacts/x.vcf".to_string()]);
        let s = report(br#"<d:sync-collection xmlns:d="DAV:"><d:sync-token/><d:sync-level>1</d:sync-level><d:limit><d:nresults>5</d:nresults></d:limit><d:prop><d:getetag/></d:prop></d:sync-collection>"#).unwrap();
        assert_eq!(s, Report::Sync { props: Propfind::Props(vec![Name::dav("getetag")]), token: String::new(), limit: Some(5) });
        assert_eq!(report(br#"<d:expand-property xmlns:d="DAV:"/>"#), Ok(Report::Other));
        assert_eq!(report(b"<!DOCTYPE x [<!ENTITY a \"b\">]><x>&a;</x>"), Err(BadXml::Invalid));
        let many = format!(r#"<C:addressbook-multiget xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:carddav">{}</C:addressbook-multiget>"#, "<D:href>/x</D:href>".repeat(MAX_HREFS + 1));
        assert_eq!(report(many.as_bytes()), Err(BadXml::Invalid));
    }

    #[test]
    fn query_filters() {
        let q = report(br#"<C:addressbook-query xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:carddav"><D:prop><D:getetag/></D:prop><C:filter test="anyof"><C:prop-filter name="EMAIL"><C:text-match collation="i;unicode-casemap" match-type="ends-with">@EXAMPLE.com</C:text-match></C:prop-filter><C:prop-filter name="nickname"><C:is-not-defined/></C:prop-filter></C:filter><C:limit><C:nresults>10</C:nresults></C:limit></C:addressbook-query>"#).unwrap();
        let Report::Query { filter, limit, .. } = q else { panic!() };
        assert_eq!(limit, Some(10));
        assert_eq!(filter.props[1].name, "NICKNAME");
        assert!(filter.test(&card(&[("EMAIL", "alice@example.com"), ("NICKNAME", "Al")])));
        assert!(filter.test(&card(&[("FN", "Bob")])), "no nickname");
        assert!(!filter.test(&card(&[("EMAIL", "bob@example.org"), ("NICKNAME", "B")])));
        let all = Filter { all: true, ..filter };
        assert!(!all.test(&card(&[("EMAIL", "alice@example.com"), ("NICKNAME", "Al")])));
        let neg = TextMatch { text: "ali".into(), kind: MatchType::StartsWith, negate: true, caseless: false };
        assert!(neg.matches("Alice") && !neg.matches("alice"));
        assert!(Filter::default().test(&card(&[])));
        let param = report(br#"<C:addressbook-query xmlns:C="urn:ietf:params:xml:ns:carddav"><C:filter><C:prop-filter name="TEL"><C:param-filter name="TYPE"/></C:prop-filter></C:filter></C:addressbook-query>"#);
        assert_eq!(param, Err(BadXml::UnsupportedFilter));
        let coll = report(br#"<C:addressbook-query xmlns:C="urn:ietf:params:xml:ns:carddav"><C:filter><C:prop-filter name="FN"><C:text-match collation="x-weird">a</C:text-match></C:prop-filter></C:filter></C:addressbook-query>"#);
        assert_eq!(coll, Err(BadXml::UnsupportedCollation));
        assert!(matches!(report(br#"<C:addressbook-query xmlns:C="urn:ietf:params:xml:ns:carddav"/>"#), Ok(Report::Query { .. })), "no filter: every card");
    }
}

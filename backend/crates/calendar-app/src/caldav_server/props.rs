//! The properties served (PROPFIND, and the REPORTs' `prop`): of the principal,
//! the calendar home, the collections, the scheduling boxes and the objects.

use super::*;
use crate::webdav::xml::{Name, Propfind};
use super::collections::hex_color;
use super::xml::{APPLE, CS};

/// The scheduling inbox or outbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SchedBox {
    Inbox,
    Outbox,
}

/// What a property is asked of.
pub(super) enum Kind<'a> {
    Principal,
    Home,
    Coll(&'a Coll),
    /// A task list (`super::tasks`).
    Tasks(&'a super::tasks::TaskColl),
    Box(SchedBox),
    Resource { etag: &'a str, data: Option<&'a str> },
}

const PRIV_READ: &str = "<D:privilege><D:read/></D:privilege><D:privilege><D:read-current-user-privilege-set/></D:privilege>";
/// RFC 4791 §6.1.1: busy times may be asked of every calendar one may read.
const PRIV_FREEBUSY: &str = "<D:privilege><C:read-free-busy/></D:privilege>";
const PRIV_WRITE: &str = "<D:privilege><D:write/></D:privilege><D:privilege><D:write-content/></D:privilege><D:privilege><D:write-properties/></D:privilege><D:privilege><D:bind/></D:privilege><D:privilege><D:unbind/></D:privilege>";

impl Ctx {
    fn live(kind: &Kind) -> Vec<Name> {
        let d = |l: &str| Name::dav(l);
        let c = |l: &str| xml::name(CALDAV, l);
        match kind {
            Kind::Principal => vec![
                d("resourcetype"),
                d("displayname"),
                d("current-user-principal"),
                d("principal-URL"),
                d("owner"),
                c("calendar-home-set"),
                c("calendar-user-address-set"),
                c("calendar-user-type"),
                c("schedule-inbox-URL"),
                c("schedule-outbox-URL"),
            ],
            Kind::Box(SchedBox::Inbox) => vec![d("resourcetype"), d("owner"), d("current-user-principal"), d("current-user-privilege-set"), d("sync-token"), xml::name(CS, "getctag")],
            Kind::Box(SchedBox::Outbox) => vec![d("resourcetype"), d("owner"), d("current-user-principal"), d("current-user-privilege-set")],
            Kind::Home => vec![d("resourcetype"), d("displayname"), d("owner"), d("current-user-principal"), d("current-user-privilege-set")],
            Kind::Coll(_) | Kind::Tasks(_) => vec![
                d("resourcetype"),
                d("displayname"),
                d("owner"),
                d("current-user-principal"),
                d("current-user-privilege-set"),
                d("supported-report-set"),
                d("sync-token"),
                xml::name(CS, "getctag"),
                c("supported-calendar-component-set"),
                c("supported-calendar-data"),
                c("max-resource-size"),
                xml::name(APPLE, "calendar-color"),
                xml::name(APPLE, "calendar-order"),
            ],
            Kind::Resource { .. } => vec![d("resourcetype"), d("getetag"), d("getcontenttype")],
        }
    }

    fn href_el(h: &str) -> String {
        format!("<D:href>{}</D:href>", escape(h))
    }

    /// One property's XML, `None`: not there.
    fn prop(&self, kind: &Kind, n: &Name) -> Option<String> {
        let me = self.principal();
        let p = |inner: String, tag: &str| Some(format!("<{tag}>{inner}</{tag}>"));
        match (n.ns.as_str(), n.local.as_str(), kind) {
            ("DAV:", "current-user-principal", _) => p(Self::href_el(&me), "D:current-user-principal"),
            ("DAV:", "resourcetype", Kind::Principal) => Some("<D:resourcetype><D:collection/><D:principal/></D:resourcetype>".into()),
            ("DAV:", "resourcetype", Kind::Home) => Some("<D:resourcetype><D:collection/></D:resourcetype>".into()),
            ("DAV:", "resourcetype", Kind::Coll(_) | Kind::Tasks(_)) => Some("<D:resourcetype><D:collection/><C:calendar/></D:resourcetype>".into()),
            ("DAV:", "resourcetype", Kind::Resource { .. }) => Some("<D:resourcetype/>".into()),
            ("DAV:", "resourcetype", Kind::Box(SchedBox::Inbox)) => Some("<D:resourcetype><D:collection/><C:schedule-inbox/></D:resourcetype>".into()),
            ("DAV:", "resourcetype", Kind::Box(SchedBox::Outbox)) => Some("<D:resourcetype><D:collection/><C:schedule-outbox/></D:resourcetype>".into()),
            ("DAV:", "owner", Kind::Box(_)) => p(Self::href_el(&me), "D:owner"),
            ("DAV:", "current-user-privilege-set", Kind::Box(SchedBox::Inbox)) => {
                p(format!("{PRIV_READ}<D:privilege><C:schedule-deliver/></D:privilege>"), "D:current-user-privilege-set")
            }
            ("DAV:", "current-user-privilege-set", Kind::Box(SchedBox::Outbox)) => {
                p(format!("{PRIV_READ}<D:privilege><C:schedule-send/></D:privilege>"), "D:current-user-privilege-set")
            }
            ("DAV:", "sync-token", Kind::Box(SchedBox::Inbox)) => p(escape(&format!("{TOKEN_PREFIX}{INBOX}/0")), "D:sync-token"),
            (CS, "getctag", Kind::Box(SchedBox::Inbox)) => p("0".into(), "CS:getctag"),
            (CALDAV, "schedule-inbox-URL", Kind::Principal) => p(Self::href_el(&self.box_href(SchedBox::Inbox)), "C:schedule-inbox-URL"),
            (CALDAV, "schedule-outbox-URL", Kind::Principal) => p(Self::href_el(&self.box_href(SchedBox::Outbox)), "C:schedule-outbox-URL"),
            ("DAV:", "displayname", Kind::Principal | Kind::Home) => p(escape(&self.login), "D:displayname"),
            ("DAV:", "displayname", Kind::Coll(c)) => p(escape(&ical_map::xml_clean(&c.display)), "D:displayname"),
            ("DAV:", "displayname", Kind::Tasks(t)) => p(escape(&ical_map::xml_clean(&t.list.name)), "D:displayname"),
            ("DAV:", "principal-URL", Kind::Principal) => p(Self::href_el(&me), "D:principal-URL"),
            ("DAV:", "owner", Kind::Principal | Kind::Home | Kind::Tasks(_)) => p(Self::href_el(&me), "D:owner"),
            ("DAV:", "owner", Kind::Coll(c)) => p(Self::href_el(&principal_href(&self.base, &c.owner_login)), "D:owner"),
            ("DAV:", "current-user-privilege-set", Kind::Home) => {
                p(format!("{PRIV_READ}<D:privilege><D:bind/></D:privilege>"), "D:current-user-privilege-set")
            }
            ("DAV:", "current-user-privilege-set", Kind::Coll(c)) => {
                p(if c.writable() { format!("{PRIV_READ}{PRIV_FREEBUSY}{PRIV_WRITE}") } else { format!("{PRIV_READ}{PRIV_FREEBUSY}") }, "D:current-user-privilege-set")
            }
            ("DAV:", "current-user-privilege-set", Kind::Tasks(t)) => {
                p(if t.list.can_write { format!("{PRIV_READ}{PRIV_WRITE}") } else { PRIV_READ.to_string() }, "D:current-user-privilege-set")
            }
            ("DAV:", "supported-report-set", Kind::Tasks(_)) => p(
                ["<C:calendar-multiget/>", "<C:calendar-query/>", "<D:sync-collection/>"]
                    .iter()
                    .map(|r| format!("<D:supported-report><D:report>{r}</D:report></D:supported-report>"))
                    .collect(),
                "D:supported-report-set",
            ),
            ("DAV:", "supported-report-set", Kind::Coll(_)) => p(
                ["<C:calendar-multiget/>", "<C:calendar-query/>", "<C:free-busy-query/>", "<D:sync-collection/>"]
                    .iter()
                    .map(|r| format!("<D:supported-report><D:report>{r}</D:report></D:supported-report>"))
                    .collect(),
                "D:supported-report-set",
            ),
            ("DAV:", "sync-token", Kind::Coll(c)) => p(escape(&c.sync_token()), "D:sync-token"),
            ("DAV:", "sync-token", Kind::Tasks(t)) => p(escape(&t.sync_token()), "D:sync-token"),
            ("DAV:", "getetag", Kind::Resource { etag, .. }) => p(format!("\"{}\"", escape(etag)), "D:getetag"),
            ("DAV:", "getcontenttype", Kind::Resource { .. }) => p(ical_map::CONTENT_TYPE.into(), "D:getcontenttype"),
            (CALDAV, "calendar-home-set", Kind::Principal) => p(Self::href_el(&self.home()), "C:calendar-home-set"),
            (crate::dav::NS_CARDDAV, "addressbook-home-set", Kind::Principal) => {
                self.contacts_home.as_ref().map(|h| format!("<CR:addressbook-home-set xmlns:CR=\"{}\">{}</CR:addressbook-home-set>", crate::dav::NS_CARDDAV, Self::href_el(h)))
            }
            (CALDAV, "calendar-user-address-set", Kind::Principal) => {
                p(Self::href_el(&format!("mailto:{}", self.login)), "C:calendar-user-address-set")
            }
            (CALDAV, "calendar-user-type", Kind::Principal) => p("INDIVIDUAL".into(), "C:calendar-user-type"),
            (CALDAV, "supported-calendar-component-set", Kind::Coll(_)) => p("<C:comp name=\"VEVENT\"/>".into(), "C:supported-calendar-component-set"),
            (CALDAV, "supported-calendar-component-set", Kind::Tasks(_)) => p("<C:comp name=\"VTODO\"/>".into(), "C:supported-calendar-component-set"),
            (CALDAV, "supported-calendar-data", Kind::Coll(_) | Kind::Tasks(_)) => {
                p("<C:calendar-data content-type=\"text/calendar\" version=\"2.0\"/>".into(), "C:supported-calendar-data")
            }
            (CALDAV, "max-resource-size", Kind::Coll(_) | Kind::Tasks(_)) => p(ical_map::MAX_OBJECT_BYTES.to_string(), "C:max-resource-size"),
            // Objects stored before control characters were kept out, and text from the web, as XML allows.
            (CALDAV, "calendar-data", Kind::Resource { data: Some(d), .. }) => p(escape(&ical_map::xml_clean(d)), "C:calendar-data"),
            (CS, "getctag", Kind::Coll(c)) => p(c.ctag.max(c.pruned).to_string(), "CS:getctag"),
            (CS, "getctag", Kind::Tasks(t)) => p(t.top().to_string(), "CS:getctag"),
            (APPLE, "calendar-color", Kind::Coll(c)) => p(hex_color(&c.color), "A:calendar-color"),
            (APPLE, "calendar-order", Kind::Coll(c)) => p(c.order.to_string(), "A:calendar-order"),
            (APPLE, "calendar-color", Kind::Tasks(t)) => p(hex_color(&t.list.color), "A:calendar-color"),
            (APPLE, "calendar-order", Kind::Tasks(t)) => p(t.order.to_string(), "A:calendar-order"),
            _ => None,
        }
    }

    pub(super) fn response(&self, href: String, kind: &Kind, wanted: &Propfind) -> wx::Response {
        let mut r = wx::Response { href, found: Vec::new(), missing: Vec::new(), other: Vec::new() };
        match wanted {
            Propfind::Names => r.found = Self::live(kind).iter().map(Name::empty).collect(),
            Propfind::All(include) => {
                for n in Self::live(kind).iter().chain(include.iter()) {
                    match self.prop(kind, n) {
                        Some(x) if !r.found.contains(&x) => r.found.push(x),
                        Some(_) => {}
                        None => r.missing.push(n.clone()),
                    }
                }
            }
            Propfind::Props(names) => {
                for n in names {
                    match self.prop(kind, n) {
                        Some(x) => r.found.push(x),
                        None => r.missing.push(n.clone()),
                    }
                }
            }
        }
        r
    }
}

pub(super) fn wants_data(p: &Propfind) -> bool {
    matches!(p, Propfind::Props(n) | Propfind::All(n) if n.iter().any(|n| n.ns == CALDAV && n.local == "calendar-data"))
}

pub(super) fn write_all(responses: &[wx::Response], extra: &str) -> String {
    let mut out = String::from(xml::MULTISTATUS_OPEN);
    for r in responses {
        wx::write_response(&mut out, r);
    }
    out.push_str(extra);
    out.push_str(wx::MULTISTATUS_CLOSE);
    out
}

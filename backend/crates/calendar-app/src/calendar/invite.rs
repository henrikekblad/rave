//! Meeting invitations sent by mail (iMIP, RFC 6047) and replies to them.
//!
//! An invitation carries an iCalendar object with `METHOD:REQUEST`. Answering
//! it means mailing the organizer an object with `METHOD:REPLY` that repeats
//! the event's identity (UID, SEQUENCE, RECURRENCE-ID and times) and lists the
//! answering attendee with their `PARTSTAT`. That is what Google Calendar,
//! Outlook and Apple Calendar read to record the answer.

use ical::parser::ical::component::{IcalCalendar, IcalEvent};
use ical::property::Property;
use ical::IcalParser;
use serde::Serialize;

use crate::db::{DbError, DbResult};

/// An attendee's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartStat {
    Accepted,
    Tentative,
    Declined,
}

impl PartStat {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_uppercase().as_str() {
            "ACCEPTED" => Some(Self::Accepted),
            "TENTATIVE" => Some(Self::Tentative),
            "DECLINED" => Some(Self::Declined),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "ACCEPTED",
            Self::Tentative => "TENTATIVE",
            Self::Declined => "DECLINED",
        }
    }

    /// Subject prefix of the reply mail, as calendar programs write it.
    pub fn subject_prefix(self) -> &'static str {
        match self {
            Self::Accepted => "Accepted",
            Self::Tentative => "Tentatively accepted",
            Self::Declined => "Declined",
        }
    }

    pub fn verb(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Tentative => "tentatively accepted",
            Self::Declined => "declined",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct InviteAttendee {
    pub email: String,
    pub name: Option<String>,
    /// NEEDS-ACTION, ACCEPTED, TENTATIVE, DECLINED, ...
    pub partstat: String,
}

/// What the reading pane shows about an invitation.
#[derive(Debug, Clone, Serialize)]
pub struct Invite {
    /// REQUEST (an invitation), CANCEL, REPLY, PUBLISH, ...
    pub method: String,
    pub uid: String,
    pub summary: String,
    pub location: Option<String>,
    pub description: Option<String>,
    /// iCalendar date or date-time as written (e.g. 20261203T093000 or 20261203T083000Z).
    pub start: String,
    pub end: Option<String>,
    /// Time zone of start/end when they are local times (e.g. Europe/Stockholm).
    pub tzid: Option<String>,
    pub all_day: bool,
    pub organizer_email: Option<String>,
    pub organizer_name: Option<String>,
    pub attendees: Vec<InviteAttendee>,
    /// Whether the event repeats (RRULE).
    pub recurring: bool,
}

fn param<'a>(prop: &'a Property, name: &str) -> Option<&'a str> {
    prop.params.as_ref()?.iter().find(|(k, _)| k.eq_ignore_ascii_case(name))?.1.first().map(String::as_str)
}

fn mail_address(value: &str) -> String {
    let v = value.trim();
    let v = v.strip_prefix("mailto:").or_else(|| v.strip_prefix("MAILTO:")).unwrap_or(v);
    v.to_string()
}

fn parse(ics: &str) -> Option<(IcalCalendar, IcalEvent)> {
    let mut parser = IcalParser::new(std::io::BufReader::new(ics.as_bytes()));
    let cal = parser.next()?.ok()?;
    let event = cal.events.first()?.clone();
    Some((cal, event))
}

fn prop<'a>(event: &'a IcalEvent, name: &str) -> Option<&'a Property> {
    event.properties.iter().find(|p| p.name.eq_ignore_ascii_case(name))
}

fn value(event: &IcalEvent, name: &str) -> Option<String> {
    prop(event, name).and_then(|p| p.value.clone()).filter(|v| !v.is_empty())
}

/// Undo iCalendar text escaping (`\n`, `\,`, `\;`, `\\`).
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') | Some('N') => out.push('\n'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The iCalendar text of a message: its `text/calendar` part or `.ics` attachment.
pub fn calendar_text(body: &rave_mail::imap::types::ImapMessageBody) -> Option<String> {
    let part = body.attachments.iter().find(|a| {
        let ct = a.content_type.to_ascii_lowercase();
        ct.starts_with("text/calendar")
            || ct.starts_with("application/ics")
            || a.filename.as_deref().is_some_and(|f| f.to_ascii_lowercase().ends_with(".ics"))
    })?;
    String::from_utf8(part.data.clone()).ok()
}

/// The event UID of the invitation a message carries, if any.
pub fn invite_uid(body: &rave_mail::imap::types::ImapMessageBody) -> Option<String> {
    parse_invite(&calendar_text(body)?).map(|i| i.uid)
}

/// Remember that a cached message carries the invitation `ical_uid`.
pub fn record_invite_message(conn: &rusqlite::Connection, folder: &str, uid: u32, ical_uid: &str) -> DbResult<()> {
    conn.execute(
        "INSERT OR IGNORE INTO invite_messages (ical_uid, message_id)
         SELECT ?1, message_id FROM messages WHERE folder = ?2 AND uid = ?3 AND message_id IS NOT NULL",
        rusqlite::params![ical_uid, folder, uid],
    )?;
    conn.execute(
        "UPDATE messages SET is_invite = 1 WHERE folder = ?1 AND uid = ?2",
        rusqlite::params![folder, uid],
    )?;
    Ok(())
}

/// Where the newest mail with this invitation is now (folder, UID), trash and spam left out.
pub fn find_invite_message(conn: &rusqlite::Connection, ical_uid: &str) -> DbResult<Option<(String, u32)>> {
    use rusqlite::OptionalExtension;
    conn.query_row(
        &format!(
            "SELECT m.folder, m.uid FROM invite_messages i JOIN messages m ON m.message_id = i.message_id
             WHERE i.ical_uid = ?1 AND {}
             ORDER BY m.date_epoch DESC LIMIT 1",
            crate::db::folder_kind::sql_not_excluded(conn, "m.folder")
        ),
        [ical_uid],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
    .map_err(DbError::from)
}

/// Remove Google Calendar's own Yes/No/Maybe buttons (and their "Reply for
/// <address>" label) from an invitation mail's HTML. They only link to Google;
/// Rav's invitation card above the message answers directly instead.
pub fn strip_google_rsvp(html: &str) -> String {
    let Some(first) = html.find("schema.org/RsvpAction") else { return html.to_string() };
    let last = html.rfind("schema.org/RsvpAction").unwrap_or(first);
    // The innermost table holding all the buttons.
    let mut start = html[..first].rfind("<table").unwrap_or(first);
    let end = loop {
        let Some(end) = closing_table(html, start) else { return html.to_string() };
        if end >= last {
            break end;
        }
        match html[..start].rfind("<table") {
            Some(outer) => start = outer,
            None => return html.to_string(),
        }
    };
    let mut out = String::with_capacity(html.len());
    out.push_str(&html[..start]);
    out.push_str(&html[end..]);
    static LABEL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)>(\s|&nbsp;)*Reply for(\s|&nbsp;)*(<[^>]*>(\s|&nbsp;)*)*[^<\s]+@[^<\s]+").expect("valid regex")
    });
    LABEL.replace(&out, ">").into_owned()
}

/// Index just past the `</table>` closing the table that opens at `start`.
fn closing_table(html: &str, start: usize) -> Option<usize> {
    let lower = html.to_ascii_lowercase();
    let mut depth = 0usize;
    let mut i = start;
    loop {
        let open = lower[i..].find("<table").map(|p| p + i);
        let close = lower[i..].find("</table").map(|p| p + i)?;
        match open {
            Some(o) if o < close => {
                depth += 1;
                i = o + 6;
            }
            _ => {
                depth = depth.checked_sub(1)?;
                let end = lower[close..].find('>')? + close + 1;
                if depth == 0 {
                    return Some(end);
                }
                i = end;
            }
        }
    }
}

/// Read the invitation in an iCalendar text, if it holds an event.
pub fn parse_invite(ics: &str) -> Option<Invite> {
    let (cal, event) = parse(ics)?;
    let method = cal
        .properties
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case("METHOD"))
        .and_then(|p| p.value.clone())
        .unwrap_or_else(|| "PUBLISH".to_string())
        .to_ascii_uppercase();
    let dtstart = prop(&event, "DTSTART")?;
    let start = dtstart.value.clone()?;
    let all_day = param(dtstart, "VALUE").is_some_and(|v| v.eq_ignore_ascii_case("DATE")) || start.len() == 8;
    let organizer = prop(&event, "ORGANIZER");
    Some(Invite {
        method,
        uid: value(&event, "UID")?,
        summary: value(&event, "SUMMARY").map(|s| unescape(&s)).unwrap_or_else(|| "(No title)".to_string()),
        location: value(&event, "LOCATION").map(|s| unescape(&s)),
        description: value(&event, "DESCRIPTION").map(|s| unescape(&s)),
        tzid: param(dtstart, "TZID").map(str::to_string),
        start,
        end: value(&event, "DTEND"),
        all_day,
        organizer_email: organizer.and_then(|p| p.value.as_deref()).map(mail_address),
        organizer_name: organizer.and_then(|p| param(p, "CN")).map(str::to_string),
        attendees: event
            .properties
            .iter()
            .filter(|p| p.name.eq_ignore_ascii_case("ATTENDEE"))
            .filter_map(|p| {
                Some(InviteAttendee {
                    email: mail_address(p.value.as_deref()?),
                    name: param(p, "CN").map(str::to_string),
                    partstat: param(p, "PARTSTAT").unwrap_or("NEEDS-ACTION").to_ascii_uppercase(),
                })
            })
            .collect(),
        recurring: prop(&event, "RRULE").is_some(),
    })
}

/// A parameter value, quoted when it holds characters that need it.
fn param_value(v: &str) -> String {
    if v.contains([',', ';', ':']) || v.contains(' ') {
        format!("\"{}\"", v.replace('"', ""))
    } else {
        v.to_string()
    }
}

fn write_prop(out: &mut String, p: &Property) {
    let mut line = p.name.clone();
    for (k, vs) in p.params.iter().flatten() {
        line.push(';');
        line.push_str(k);
        line.push('=');
        line.push_str(&vs.iter().map(|v| param_value(v)).collect::<Vec<_>>().join(","));
    }
    line.push(':');
    line.push_str(p.value.as_deref().unwrap_or(""));
    fold(out, &line);
}

/// Content lines are folded at 75 octets (RFC 5545 3.1), on UTF-8 boundaries.
fn fold(out: &mut String, line: &str) {
    let mut width = 0;
    for c in line.chars() {
        let len = c.len_utf8();
        if width + len > 75 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(c);
        width += len;
    }
    out.push_str("\r\n");
}

/// The iCalendar `METHOD:REPLY` object answering `ics` for one attendee.
/// `now` is the reply's DTSTAMP (UTC, `YYYYMMDDTHHMMSSZ`).
pub fn build_reply(ics: &str, attendee_email: &str, attendee_name: Option<&str>, answer: PartStat, now: &str) -> Result<String, String> {
    let (_, event) = parse(ics).ok_or("The invitation could not be read")?;
    let mut out = String::new();
    out.push_str("BEGIN:VCALENDAR\r\nPRODID:-//Rav//Webmail//EN\r\nVERSION:2.0\r\nCALSCALE:GREGORIAN\r\nMETHOD:REPLY\r\nBEGIN:VEVENT\r\n");
    // The event's identity and times, as the organizer sent them.
    for name in ["UID", "SEQUENCE", "RECURRENCE-ID", "DTSTART", "DTEND", "DURATION", "SUMMARY", "ORGANIZER"] {
        if let Some(p) = prop(&event, name) {
            write_prop(&mut out, p);
        }
    }
    if prop(&event, "UID").is_none() {
        return Err("The invitation has no UID".to_string());
    }
    fold(&mut out, &format!("DTSTAMP:{now}"));
    let mut attendee = format!("ATTENDEE;PARTSTAT={}", answer.as_str());
    if let Some(name) = attendee_name.filter(|n| !n.is_empty()) {
        attendee.push_str(";CN=");
        attendee.push_str(&param_value(name));
    }
    attendee.push_str(":mailto:");
    attendee.push_str(attendee_email);
    fold(&mut out, &attendee);
    out.push_str("END:VEVENT\r\nEND:VCALENDAR\r\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOGLE_INVITE: &str = "BEGIN:VCALENDAR\r\nPRODID:-//Google Inc//Google Calendar 70.9054//EN\r\nVERSION:2.0\r\nCALSCALE:GREGORIAN\r\nMETHOD:REQUEST\r\nBEGIN:VTIMEZONE\r\nTZID:Europe/Stockholm\r\nEND:VTIMEZONE\r\nBEGIN:VEVENT\r\nDTSTART;TZID=Europe/Stockholm:20261203T093000\r\nDTEND;TZID=Europe/Stockholm:20261203T103000\r\nDTSTAMP:20261202T120000Z\r\nORGANIZER;CN=Olle Organisatör:mailto:olle@example.se\r\nUID:abc123@google.com\r\nATTENDEE;CUTYPE=INDIVIDUAL;ROLE=REQ-PARTICIPANT;PARTSTAT=NEEDS-ACTION;RSVP=TRUE;CN=henrik@example.se;X-NUM-GUESTS=0:mailto:henrik@example.se\r\nATTENDEE;CUTYPE=INDIVIDUAL;ROLE=REQ-PARTICIPANT;PARTSTAT=ACCEPTED;RSVP=TRUE;CN=Olle Organisatör;X-NUM-GUESTS=0:mailto:olle@example.se\r\nSEQUENCE:0\r\nSUMMARY:Planeringsmöte\\, vecka 49\r\nLOCATION:Kontoret\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn strips_googles_reply_buttons() {
        let html = r#"<p>When: Thu</p><div>Reply for <span>henrik@example.se</span></div><table><tr><td><span itemprop="potentialaction" itemscope itemtype="http://schema.org/RsvpAction"><a href="https://calendar.google.com/x?action=RESPOND&rst=1"><table><tr><td>Yes</td></tr></table></a></span></td><td><span itemtype="http://schema.org/RsvpAction"><a href="y"><table><tr><td>No</td></tr></table></a></span></td></tr></table><p>Invitation from Google Calendar</p>"#;
        let out = strip_google_rsvp(html);
        assert!(!out.contains("RESPOND"), "{out}");
        assert!(!out.contains(">Yes<") && !out.contains(">No<"));
        assert!(!out.contains("Reply for"));
        assert!(out.contains("When: Thu") && out.contains("Invitation from Google Calendar"));
        assert_eq!(strip_google_rsvp("<p>plain</p>"), "<p>plain</p>");
    }

    #[test]
    fn reads_an_invitation() {
        let i = parse_invite(GOOGLE_INVITE).unwrap();
        assert_eq!(i.method, "REQUEST");
        assert_eq!(i.uid, "abc123@google.com");
        assert_eq!(i.summary, "Planeringsmöte, vecka 49");
        assert_eq!(i.tzid.as_deref(), Some("Europe/Stockholm"));
        assert_eq!(i.start, "20261203T093000");
        assert!(!i.all_day);
        assert_eq!(i.organizer_email.as_deref(), Some("olle@example.se"));
        assert_eq!(i.attendees.len(), 2);
        assert_eq!(i.attendees[0].partstat, "NEEDS-ACTION");
    }

    #[test]
    fn builds_a_reply_for_one_attendee() {
        let r = build_reply(GOOGLE_INVITE, "anna@example.se", Some("Anna Berg"), PartStat::Accepted, "20261202T213000Z").unwrap();
        assert!(r.contains("METHOD:REPLY\r\n"));
        assert!(r.contains("UID:abc123@google.com\r\n"));
        assert!(r.contains("SEQUENCE:0\r\n"));
        assert!(r.contains("DTSTART;TZID=Europe/Stockholm:20261203T093000\r\n"));
        assert!(r.contains("ORGANIZER;CN=\"Olle Organisatör\":mailto:olle@example.se\r\n"));
        assert!(r.contains("ATTENDEE;PARTSTAT=ACCEPTED;CN=\"Anna Berg\":mailto:anna@example.se\r\n"));
        assert!(!r.contains("olle@example.se;X-NUM"), "only the answering attendee is listed");
        assert!(r.lines().all(|l| l.len() <= 75));
    }
}

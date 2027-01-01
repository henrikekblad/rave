//! Meeting polls (#328): picking a time together.
//!
//! The organiser proposes times (options, each a start and an end) in one of
//! their own calendars and shares the poll's link, or invites people by mail
//! with a personal link each. Every participant answers Yes, If need be or
//! No per option and sees the counts (and, when the poll shows them, the
//! others' names and answers). The organiser picks a time, or Rave does
//! ([`auto_choice`]); it becomes an event in the poll's calendar with every
//! participant who has an address as a guest, invited by iTIP from the
//! organiser's outbox as a booking is (`booking::mail`).
//!
//! **Who takes part** ([`Audience`]): anyone with the link (a name, the
//! answers and optionally an address, which counts once confirmed by a
//! mailed link: nobody gets Rave to mail invitations to addresses that are
//! not theirs), or only the people invited. A personal link, and the edit
//! token a voter with the link gets back (kept by their browser), are 32
//! random bytes of which only the hash is stored ([`flow`]). Users signed
//! in to this server take part as themselves, see which options overlap
//! their own busy times (read in their own database, only the options'
//! ids leave it) and may hold their Yes times as tentative events.
//!
//! **Where things live**: the poll and its votes are in the organiser's
//! database (V183), next to the event it becomes; the server database maps
//! the poll's slug to its organiser and keeps when the sweep looks at it
//! next (`poll_links`, server V031: reminders, the deadline, removal 90
//! days after its last time, [`sweep`]).
//!
//! **Security**: the public routes are the booking pages' (no session,
//! `public_layer`, limited per address by the governor and per client and
//! poll by `booking::limits`; POSTs carry the CSRF header; every unusable
//! poll answers the same 404). Names and comments are the participants'
//! own text: kept short, one line for names, shown as text. Participants
//! never see each other's addresses. Off in the demo, and the public side
//! is off with `CALENDAR_PUBLIC_PAGES=false` (then only users of this
//! server take part).

pub mod flow;
pub mod store;
pub mod sweep;

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Polls one user may have.
pub const MAX_POLLS: i64 = 50;
/// Times one poll proposes.
pub const MAX_OPTIONS: usize = 100;
/// People in one poll: no more than an event may have guests
/// (`calendar::scheduling::MAX_GUESTS`), so the picked time reaches all.
pub const MAX_PARTICIPANTS: i64 = 100;
/// Comments on one poll.
pub const MAX_COMMENTS: i64 = 300;
/// The longest comment (characters).
pub const MAX_COMMENT: usize = 1000;
/// New participants with the link on one poll in an hour.
pub const MAX_NEW_PER_HOUR: i64 = 60;
/// ... from one client address.
pub const CLIENT_NEW_PER_HOUR: usize = 5;
/// Confirmation mails to addresses typed with the link that wait for their
/// confirmation on one poll (those sent in the last day), and per mailbox.
pub const MAX_UNCONFIRMED: usize = 20;
pub const MAX_UNCONFIRMED_PER_EMAIL: usize = 2;
/// Invited participants who have not answered hear again this long before
/// the deadline (seconds), when the poll was made well before it.
pub const REMIND_BEFORE: i64 = 24 * 3600;
/// A poll goes this many days after its last time.
pub const KEEP_DAYS: i64 = 90;
/// The longest option (minutes) and how far ahead options may be (days).
pub const MAX_OPTION_MINUTES: i64 = 7 * 24 * 60;
pub const MAX_AHEAD_DAYS: i64 = 366;

/// Error codes of the poll routes (the app translates them).
pub mod codes {
    /// Unknown, or its organiser unavailable: the one 404.
    pub const NOT_FOUND: &str = "POLL_NOT_FOUND";
    /// A wrong personal link, edit token or confirmation link.
    pub const BAD_TOKEN: &str = "POLL_BAD_TOKEN";
    /// Voting is over (closed, decided, or past its deadline).
    pub const CLOSED: &str = "POLL_CLOSED";
    /// Too many requests, new participants or unconfirmed addresses.
    pub const BUSY: &str = "POLL_BUSY";
    /// Only the people invited take part.
    pub const NOT_INVITED: &str = "POLL_NOT_INVITED";
    /// Taking part without signing in is off on this server.
    pub const PUBLIC_OFF: &str = "POLL_PUBLIC_OFF";
    /// A field does not validate (detail: which).
    pub const INVALID: &str = "POLL_INVALID";
    /// Too many polls, options, participants or comments.
    pub const TOO_MANY: &str = "POLL_TOO_MANY";
    /// Accounts on another mail server cannot have polls.
    pub const CUSTOM_SERVER: &str = "POLL_CUSTOM_SERVER";
}

/// Who takes part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Audience {
    /// Anyone with the link.
    Link,
    /// Only the people invited (a personal link each, or signed in).
    Invited,
}

impl Audience {
    pub fn as_str(self) -> &'static str {
        match self {
            Audience::Link => "link",
            Audience::Invited => "invited",
        }
    }

    pub fn parse(s: &str) -> Option<Audience> {
        match s {
            "link" => Some(Audience::Link),
            "invited" => Some(Audience::Invited),
            _ => None,
        }
    }
}

/// An answer to one option.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Answer {
    Yes,
    /// If need be.
    Maybe,
    No,
}

impl Answer {
    pub fn as_str(self) -> &'static str {
        match self {
            Answer::Yes => "yes",
            Answer::Maybe => "maybe",
            Answer::No => "no",
        }
    }

    pub fn parse(s: &str) -> Option<Answer> {
        match s {
            "yes" => Some(Answer::Yes),
            "maybe" => Some(Answer::Maybe),
            "no" => Some(Answer::No),
            _ => None,
        }
    }
}

/// One participant as [`auto_choice`] counts them.
#[derive(Debug, Clone)]
pub struct Voter {
    pub required: bool,
    pub answered: bool,
    pub answers: HashMap<i64, Answer>,
}

/// The option a poll that picks its time by itself picks, if any: the
/// earliest option still ahead (`start > now`) that every required
/// participant said Yes to (If need be is not enough), once they have all
/// answered. At the deadline (`deadline_passed`) a required participant
/// who never answered said Yes to nothing, so nothing is picked; a poll
/// without required participants then counts everyone who answered (at
/// least one). `options`: (id, start).
pub fn auto_choice(options: &[(i64, i64)], voters: &[Voter], now: i64, deadline_passed: bool) -> Option<i64> {
    let required: Vec<&Voter> = voters.iter().filter(|v| v.required).collect();
    let counted: Vec<&Voter> = if !required.is_empty() {
        if !deadline_passed && required.iter().any(|v| !v.answered) {
            return None;
        }
        required
    } else if deadline_passed {
        voters.iter().filter(|v| v.answered).collect()
    } else {
        return None;
    };
    if counted.is_empty() {
        return None;
    }
    let mut ahead: Vec<&(i64, i64)> = options.iter().filter(|(_, start)| *start > now).collect();
    ahead.sort_by_key(|(id, start)| (*start, *id));
    ahead.into_iter().find(|(id, _)| counted.iter().all(|v| v.answers.get(id) == Some(&Answer::Yes))).map(|(id, _)| *id)
}

/// When the sweep looks at a poll next: the reminder a day before the
/// deadline (only for a poll made more than two days before it, and once),
/// the deadline, and its removal [`KEEP_DAYS`] after its last time (or its
/// making, without times).
pub fn next_due(open: bool, deadline: Option<i64>, reminded: bool, created_at: i64, last_end: Option<i64>) -> i64 {
    let remove_at = last_end.unwrap_or(created_at).max(created_at) + KEEP_DAYS * 86_400;
    let mut due = remove_at;
    if open && let Some(d) = deadline {
        due = due.min(d);
        if !reminded && d - created_at > 2 * REMIND_BEFORE {
            due = due.min(d - REMIND_BEFORE);
        }
    }
    due
}

/// A personal link's or edit token's reference, `<participant>.<token>`.
pub fn split_ref(r: &str) -> Option<(i64, &str)> {
    let (id, token) = r.split_once('.')?;
    if id.is_empty() || id.len() > 18 || !id.bytes().all(|b| b.is_ascii_digit()) || !crate::booking::token_shape_ok(token, 43) {
        return None;
    }
    Some((id.parse().ok()?, token))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voter(required: bool, answers: &[(i64, Answer)]) -> Voter {
        Voter { required, answered: !answers.is_empty(), answers: answers.iter().copied().collect() }
    }

    #[test]
    fn auto_choice_waits_for_every_required_participant() {
        let options = [(1, 100), (2, 200), (3, 300)];
        let alice = voter(true, &[(1, Answer::No), (2, Answer::Yes), (3, Answer::Yes)]);
        let bob = voter(true, &[]);
        assert_eq!(auto_choice(&options, &[alice.clone(), bob], 0, false), None, "bob has not answered");
        let bob = voter(true, &[(1, Answer::Yes), (2, Answer::Maybe), (3, Answer::Yes)]);
        assert_eq!(auto_choice(&options, &[alice.clone(), bob.clone()], 0, false), Some(3), "If need be is not Yes");
        // Someone not required does not hold it back, nor count.
        let carol = voter(false, &[(3, Answer::No)]);
        assert_eq!(auto_choice(&options, &[alice.clone(), bob.clone(), carol], 0, false), Some(3));
        // Only times still ahead.
        assert_eq!(auto_choice(&options, &[alice, bob], 300, false), None);
    }

    #[test]
    fn auto_choice_at_the_deadline() {
        let options = [(1, 100), (2, 200)];
        // A required participant who never answered: nothing.
        let silent = voter(true, &[]);
        let alice = voter(true, &[(1, Answer::Yes), (2, Answer::Yes)]);
        assert_eq!(auto_choice(&options, &[alice, silent], 0, true), None);
        // Nobody required: everyone who answered, and not before the deadline.
        let dana = voter(false, &[(1, Answer::No), (2, Answer::Yes)]);
        let eve = voter(false, &[(2, Answer::Yes)]);
        assert_eq!(auto_choice(&options, &[dana.clone(), eve.clone()], 0, false), None);
        assert_eq!(auto_choice(&options, &[dana, eve], 0, true), Some(2));
        assert_eq!(auto_choice(&options, &[], 0, true), None, "nobody answered");
    }

    #[test]
    fn the_sweep_comes_back_for_the_reminder_the_deadline_and_the_removal() {
        let day = 86_400;
        let created = 1_000_000;
        // A deadline a week ahead: the reminder a day before it first.
        assert_eq!(next_due(true, Some(created + 7 * day), false, created, Some(created + 8 * day)), created + 6 * day);
        assert_eq!(next_due(true, Some(created + 7 * day), true, created, Some(created + 8 * day)), created + 7 * day);
        // A deadline tomorrow: no reminder.
        assert_eq!(next_due(true, Some(created + day), false, created, Some(created + 8 * day)), created + day);
        // Closed: its removal, 90 days after its last time.
        assert_eq!(next_due(false, Some(created + day), false, created, Some(created + 8 * day)), created + 98 * day);
        assert_eq!(next_due(true, None, false, created, None), created + 90 * day);
    }

    #[test]
    fn references() {
        let t = crate::booking::token(32);
        assert_eq!(split_ref(&format!("12.{t}")), Some((12, t.as_str())));
        for bad in ["12", ".x", "a.b", "12.short", &format!("-1.{t}"), &format!("1x.{t}")] {
            assert_eq!(split_ref(bad), None, "{bad}");
        }
    }
}

//! How an event looks to whoever sees it: the guests of a meeting the user
//! organizes (`calendar::scheduling::own` in the server) and what a member of
//! a shared calendar may see and do (`calendar::sharing`).

use serde::{Deserialize, Serialize};

/// A guest of a meeting the user organizes, as the event shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct GuestView {
    pub email: String,
    /// NEEDS-ACTION, ACCEPTED, TENTATIVE, DECLINED, DELEGATED.
    pub partstat: String,
}

/// What a member may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Busy times only (#20): when, never what (`calendar::freebusy`).
    Freebusy,
    Read,
    /// Make, change and delete events (not members, the name, or the calendar).
    Write,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Freebusy => "freebusy",
            Role::Read => "read",
            Role::Write => "write",
        }
    }

    pub fn parse(s: &str) -> Option<Role> {
        match s {
            "freebusy" => Some(Role::Freebusy),
            "read" => Some(Role::Read),
            "write" => Some(Role::Write),
            _ => None,
        }
    }

    /// The roles an owner can give.
    pub fn offered(self) -> bool {
        matches!(self, Role::Freebusy | Role::Read | Role::Write)
    }

    /// Titles, places and notes may be seen (not free/busy).
    pub fn sees_details(self) -> bool {
        matches!(self, Role::Read | Role::Write)
    }
}

/// How an event of a shared calendar looks to a member (`CalendarEvent.shared`).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SharedInfo {
    pub share: String,
    /// The owner's login and display name.
    pub owner: String,
    pub owner_name: String,
    pub role: Role,
    /// The member may change it.
    pub can_edit: bool,
    /// Times, guests and deleting are its organizer's (an event with guests
    /// someone else made): only the title, place and notes can change.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub times_locked: bool,
    /// Who organizes it (a login), for an event with guests.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub organizer: Option<String>,
    /// The member made it, so organizes it once it has guests: Rave mails
    /// them from the member's own account (`calendar::scheduling::shared`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub mails_guests: bool,
}

//! Sharing across kinds: one vocabulary for what someone may do with
//! a shared calendar, board, Files item or shared mailbox, and the overview
//! in Settings → Sharing.
//!
//! Each kind keeps its stored values and its own checks (`calendar::sharing`,
//! `tasks::shared`, `files::sharing`, `shared_mailbox`); this module only
//! maps them to the common levels, so the web app names them alike
//! everywhere, and reads what each kind already lists. Nothing is stored here
//! and no migration rewrites a row.

use serde::Serialize;

/// Lookups that could not be shared with, per user (rave-core), at its old path.
pub use rave_core::lookup_misses;
pub mod overview;
pub mod people;

/// The kinds of sharing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Calendar,
    Board,
    Files,
    Mailbox,
}

/// What someone may do, the same words for every kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Busy times only (calendars): when, never what.
    Busy,
    /// See it; nothing changes.
    View,
    /// Change the content (a mailbox: also file and send as it).
    Edit,
    /// Edit, and who has access and the settings (boards).
    Manage,
    /// Holds it (boards: can be given; the last one hands it over).
    Owner,
}

impl Level {
    /// The common level of a kind's stored value; `None` for a value the
    /// kind does not have.
    pub fn from_kind(kind: Kind, raw: &str) -> Option<Level> {
        levels(kind).iter().find(|(_, r)| *r == raw).map(|(l, _)| *l)
    }

    /// The kind's stored value for this level; `None` where the kind has no
    /// such level.
    #[cfg(test)]
    pub fn raw(self, kind: Kind) -> Option<&'static str> {
        levels(kind).iter().find(|(l, _)| *l == self).map(|(_, r)| *r)
    }
}

/// The levels a kind has, lowest first, with their stored values: calendar
/// roles (server V022), board roles (Matrix power levels), Files shares
/// (read-only, one level) and shared-mailbox roles (V019; sending is part of
/// Edit, which also flags, files and deletes).
pub fn levels(kind: Kind) -> &'static [(Level, &'static str)] {
    match kind {
        Kind::Calendar => &[(Level::Busy, "freebusy"), (Level::View, "read"), (Level::Edit, "write")],
        Kind::Board => &[(Level::View, "viewer"), (Level::Edit, "member"), (Level::Manage, "manager"), (Level::Owner, "owner")],
        Kind::Files => &[(Level::View, "read")],
        Kind::Mailbox => &[(Level::View, "read"), (Level::Edit, "send")],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [Kind; 4] = [Kind::Calendar, Kind::Board, Kind::Files, Kind::Mailbox];

    #[test]
    fn every_stored_value_maps_to_a_level_and_back() {
        for kind in KINDS {
            for (level, raw) in levels(kind) {
                assert_eq!(Level::from_kind(kind, raw), Some(*level), "{kind:?} {raw}");
                assert_eq!(level.raw(kind), Some(*raw), "{kind:?} {level:?}");
            }
        }
    }

    #[test]
    fn the_stored_values_each_kind_has_today() {
        // Calendar roles (server V022), board roles (power levels), mailbox roles (V019).
        for raw in ["freebusy", "read", "write"] {
            assert!(Level::from_kind(Kind::Calendar, raw).is_some(), "{raw}");
        }
        for raw in ["viewer", "member", "manager", "owner"] {
            assert!(Level::from_kind(Kind::Board, raw).is_some(), "{raw}");
        }
        assert_eq!(Level::from_kind(Kind::Mailbox, "send"), Some(Level::Edit));
        assert_eq!(Level::from_kind(Kind::Mailbox, "manage"), None);
    }

    #[test]
    fn levels_a_kind_lacks_have_no_stored_value() {
        assert_eq!(Level::Manage.raw(Kind::Calendar), None);
        assert_eq!(Level::Manage.raw(Kind::Files), None);
        assert_eq!(Level::Edit.raw(Kind::Files), None);
        assert_eq!(Level::Busy.raw(Kind::Mailbox), None);
        assert_eq!(Level::Owner.raw(Kind::Mailbox), None);
        assert_eq!(Level::from_kind(Kind::Calendar, "viewer"), None);
    }

    #[test]
    fn levels_are_lowest_first() {
        for kind in KINDS {
            let ls: Vec<Level> = levels(kind).iter().map(|(l, _)| *l).collect();
            let mut sorted = ls.clone();
            sorted.sort();
            assert_eq!(ls, sorted, "{kind:?}");
        }
        assert_eq!(serde_json::to_value(Level::Busy).unwrap(), "busy");
    }
}

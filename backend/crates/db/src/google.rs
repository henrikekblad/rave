//! What the queries need to know of Google accounts (`google_accounts`):
//! the scopes a grant may hold and how a refused sign-in is marked, what a
//! grant holds and a connect asks for ([`Features`], [`Extra`]) and a
//! grant's tokens ([`Grant`]). The
//! server's `calendar::google` (connecting, refreshing, syncing) re-exports
//! them.

/// The calendar scope alone, added to a mail sign-in that also turns the
/// calendar on (one Google sign-in for both, see `adopt`).
pub const CALENDAR_SCOPE: &str = "https://www.googleapis.com/auth/calendar";

/// Google Tasks (`crate::tasks::google`), asked for incrementally when the
/// user turns Tasks on for an account (`include_granted_scopes`: the new
/// grant holds the calendar too, so existing tokens keep working).
pub const TASKS_SCOPE: &str = "https://www.googleapis.com/auth/tasks";

/// Google Contacts (`crate::contacts::google`), asked for incrementally as
/// Tasks is, when the user turns Contacts on for an account.
pub const CONTACTS_SCOPE: &str = "https://www.googleapis.com/auth/contacts";

/// Google Drive, read only (`crate::files_import::drive`), asked for
/// incrementally when the user imports the account's Drive into Files.
pub const DRIVE_SCOPE: &str = "https://www.googleapis.com/auth/drive.readonly";

/// Gmail over IMAP and SMTP, the scope of a mail sign-in (`fetch::oauth`).
/// A grant that holds it also serves the connected account's mail: one
/// sign-in, one refresh token, kept in step in both places (`store_grant`,
/// `FetchService::google_signed_in`).
pub const MAIL_SCOPE: &str = "https://mail.google.com/";

/// `access_expires` of an account whose refresh token Google refused
/// (`invalid_grant`: access removed, or the Google password changed). All
/// of its parts have stopped until the user signs in again, which writes a
/// real expiry. No column of its own: the access token is useless then.
pub const REFUSED: i64 = -1;

/// Whether a Google sync's error says the sign-in was refused (the refresh
/// token revoked or expired, `invalid_grant`), or the account is marked so
/// (`access_expires`, [`REFUSED`]): only signing in again fixes it. Other
/// refusals of the token endpoint (`invalid_client` after the client secret
/// changed, 429) are not the user's to fix by signing in.
pub fn is_sign_in_error(error: Option<&str>, access_expires: i64) -> bool {
    access_expires == REFUSED || error.is_some_and(|e| e.contains("invalid_grant"))
}

/// Whether a grant holds the calendar (`None`: not known, an account
/// connected before scopes were kept, always for the calendar).
pub fn has_calendar_scope(scopes: Option<&str>) -> bool {
    scopes.is_none_or(|s| s.split_whitespace().any(|x| x == CALENDAR_SCOPE))
}

/// Scopes asked for on top of the calendar's (an added grant).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Extra {
    pub tasks: bool,
    pub contacts: bool,
    pub drive: bool,
    /// The user left Calendars unticked (Settings → Accounts, choosing what
    /// the account is used for): the calendar's scope is not asked for.
    pub no_calendar: bool,
    /// Scopes the account already holds, asked for again so the new token
    /// keeps serving them (signing in again), without turning anything on.
    pub held: Features,
    /// The account's mail is signed in with Google too: its scope is asked
    /// for again, so the new token also serves the mail (`Connected::grant`).
    pub mail: bool,
}

impl Extra {
    /// Whether a connect asking for these also asks for the calendar: always,
    /// unless the user left it unticked, or for Google Drive alone (Files →
    /// Import), which must not turn the calendar on for an account that did
    /// not have it.
    pub fn asks_calendar(self) -> bool {
        !self.no_calendar && !(self.drive && !self.tasks && !self.contacts)
    }
}

/// What a Google grant holds (or what a connect asked for): the parts of
/// Google that Rave uses.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Features {
    pub calendar: bool,
    pub tasks: bool,
    pub contacts: bool,
    pub drive: bool,
}

impl Features {
    /// The features of a space-separated scope list.
    pub fn of_scopes(scopes: &str) -> Self {
        let has = |x: &str| scopes.split_whitespace().any(|s| s == x);
        Features { calendar: has(CALENDAR_SCOPE), tasks: has(TASKS_SCOPE), contacts: has(CONTACTS_SCOPE), drive: has(DRIVE_SCOPE) }
    }

    /// What an account's stored scopes hold (`None`: connected before
    /// scopes were kept, for the calendar).
    pub fn held(scopes: Option<&str>) -> Self {
        scopes.map_or(Features { calendar: true, ..Default::default() }, Features::of_scopes)
    }

    /// The scopes of these parts.
    pub fn scopes(self) -> Vec<&'static str> {
        [(self.calendar, CALENDAR_SCOPE), (self.tasks, TASKS_SCOPE), (self.contacts, CONTACTS_SCOPE), (self.drive, DRIVE_SCOPE)]
            .into_iter()
            .filter_map(|(on, s)| on.then_some(s))
            .collect()
    }

    /// What a connect asks for.
    pub fn asked(extra: Extra) -> Self {
        Features { calendar: extra.asks_calendar(), tasks: extra.tasks, contacts: extra.contacts, drive: extra.drive }
    }

    fn and(self, o: Self) -> Self {
        Features { calendar: self.calendar && o.calendar, tasks: self.tasks && o.tasks, contacts: self.contacts && o.contacts, drive: self.drive && o.drive }
    }

    fn minus(self, o: Self) -> Self {
        Features { calendar: self.calendar && !o.calendar, tasks: self.tasks && !o.tasks, contacts: self.contacts && !o.contacts, drive: self.drive && !o.drive }
    }

    pub fn is_empty(self) -> bool {
        self == Features::default()
    }

    /// Whether these parts include all of `o`.
    pub fn covers(self, o: Self) -> bool {
        o.minus(self).is_empty()
    }

    /// As the callback's query names them: `calendar,tasks,contacts,drive`.
    pub fn names(self) -> String {
        [(self.calendar, "calendar"), (self.tasks, "tasks"), (self.contacts, "contacts"), (self.drive, "drive")]
            .iter()
            .filter(|(on, _)| *on)
            .map(|(_, n)| *n)
            .collect::<Vec<_>>()
            .join(",")
    }

    /// What a connect turned on: what was asked for and granted that the
    /// account did not hold before (`before`: `None` for a new account), or,
    /// when it held it all already (a reconnect), what was asked and granted.
    pub fn connected(asked: Self, granted: Self, before: Option<Self>) -> Self {
        let got = asked.and(granted);
        let new = before.map_or(got, |b| got.minus(b));
        if new.is_empty() { got } else { new }
    }
}

/// A Google grant's tokens, handed from the calendar's sign-in to the mail's.
#[derive(Clone, PartialEq, Eq)]
pub struct Grant {
    pub refresh: String,
    pub access: String,
    pub expires_in: i64,
}

impl std::fmt::Debug for Grant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Grant(..)")
    }
}

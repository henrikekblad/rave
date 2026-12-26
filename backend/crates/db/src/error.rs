//! The error of database code: [`DbError`], what a query function returns in
//! place of a bare `String` (#273).
//!
//! A SQLite error becomes one with `?` ([`From<rusqlite::Error>`]); what was
//! being done goes on with [`DbContext::context`], so the log says as much
//! as the old `format!("Failed to ...: {e}")` did. The server turns it into
//! its HTTP answer (`From<DbError> for AppError`): the answers a function
//! gives on purpose ([`DbError::NotFound`], [`DbError::Conflict`],
//! [`DbError::Invalid`]) carry a message for the user; everything else is a
//! 500 whose text stays in the log.

use std::borrow::Cow;
use std::fmt;

/// What went wrong in database code.
#[derive(Debug, PartialEq)]
pub enum DbError {
    /// No such row, as the function's answer (not a `query_row` that found
    /// nothing, which is [`DbError::Sql`]): the message is for the user.
    NotFound(Cow<'static, str>),
    /// Refused because of what is stored already (a duplicate, a limit, a
    /// row changed meanwhile): the message is for the user. Callers that
    /// answer two refusals differently compare it with the function's named
    /// constant.
    Conflict(Cow<'static, str>),
    /// The caller's input refused (validation): the message is for the user.
    Invalid(Cow<'static, str>),
    /// The database could not be reached or written: the pool, a user whose
    /// data is being removed, busy or locked, disk I/O, a full disk.
    Unavailable(String),
    /// Stored data that cannot be read as what it should be (a column of
    /// the wrong type, JSON that does not parse, a damaged file).
    Corrupt(String),
    /// Any other SQLite error (a constraint, a query that found no row, a
    /// statement that failed), with what was being done.
    Sql { context: Cow<'static, str>, source: rusqlite::Error },
}

/// `Result` with a [`DbError`].
pub type DbResult<T> = Result<T, DbError>;

impl DbError {
    /// A refusal for the user: no such thing.
    pub fn not_found(message: impl Into<Cow<'static, str>>) -> Self {
        DbError::NotFound(message.into())
    }

    /// A refusal for the user: in the way of what is stored.
    pub fn conflict(message: impl Into<Cow<'static, str>>) -> Self {
        DbError::Conflict(message.into())
    }

    /// A refusal for the user: the input is not accepted.
    pub fn invalid(message: impl Into<Cow<'static, str>>) -> Self {
        DbError::Invalid(message.into())
    }

    /// Stored data that does not read.
    pub fn corrupt(message: impl Into<String>) -> Self {
        DbError::Corrupt(message.into())
    }

    /// The database could not be reached.
    pub fn unavailable(message: impl Into<String>) -> Self {
        DbError::Unavailable(message.into())
    }

    /// A row that should be there and is not (read back after a write): a
    /// [`DbError::Sql`] of [`rusqlite::Error::QueryReturnedNoRows`], a 500.
    pub fn no_row(what: &'static str) -> Self {
        DbError::Sql { context: Cow::Borrowed(what), source: rusqlite::Error::QueryReturnedNoRows }
    }

    /// This error with what was being done in front (`"{what}: {error}"`,
    /// as the old strings read). The refusals for the user keep their message.
    pub fn context(self, what: impl Into<Cow<'static, str>>) -> Self {
        let what = what.into();
        match self {
            DbError::Sql { context, source } => {
                let context = if context.is_empty() { what } else { Cow::Owned(format!("{what}: {context}")) };
                DbError::Sql { context, source }
            }
            DbError::Unavailable(m) => DbError::Unavailable(format!("{what}: {m}")),
            DbError::Corrupt(m) => DbError::Corrupt(format!("{what}: {m}")),
            refusal => refusal,
        }
    }

    /// A refusal meant for the user (not found, conflict, invalid input),
    /// as opposed to a failure.
    pub fn is_refusal(&self) -> bool {
        matches!(self, DbError::NotFound(_) | DbError::Conflict(_) | DbError::Invalid(_))
    }

    /// The SQLite error underneath, when there is one.
    pub fn sqlite(&self) -> Option<&rusqlite::Error> {
        match self {
            DbError::Sql { source, .. } => Some(source),
            _ => None,
        }
    }

    /// A SQLite constraint failed (UNIQUE, FOREIGN KEY, CHECK, NOT NULL).
    pub fn is_constraint(&self) -> bool {
        self.sqlite().and_then(rusqlite::Error::sqlite_error_code) == Some(rusqlite::ErrorCode::ConstraintViolation)
    }

    /// A UNIQUE (or primary key) constraint failed: a duplicate, the
    /// "UNIQUE constraint failed" of SQLite's message.
    pub fn is_unique(&self) -> bool {
        matches!(self.sqlite(), Some(rusqlite::Error::SqliteFailure(f, _))
            if f.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE || f.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY)
    }

    /// A `query_row` that found no row.
    pub fn is_no_rows(&self) -> bool {
        matches!(self.sqlite(), Some(rusqlite::Error::QueryReturnedNoRows))
    }

    /// The statement names a table that is not there (a database from
    /// before the migration that made it).
    pub fn is_missing_table(&self) -> bool {
        matches!(self.sqlite(), Some(rusqlite::Error::SqliteFailure(_, Some(m))) if m.starts_with("no such table"))
    }
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DbError::NotFound(m) | DbError::Conflict(m) | DbError::Invalid(m) => f.write_str(m),
            DbError::Unavailable(m) | DbError::Corrupt(m) => f.write_str(m),
            DbError::Sql { context, source } if context.is_empty() => write!(f, "{source}"),
            DbError::Sql { context, source } => write!(f, "{context}: {source}"),
        }
    }
}

impl std::error::Error for DbError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            DbError::Sql { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for DbError {
    fn from(e: rusqlite::Error) -> Self {
        use rusqlite::ErrorCode as C;
        use rusqlite::Error as E;
        match &e {
            E::SqliteFailure(f, _) => match f.code {
                C::DatabaseBusy
                | C::DatabaseLocked
                | C::SystemIoFailure
                | C::CannotOpen
                | C::DiskFull
                | C::OutOfMemory
                | C::ReadOnly
                | C::FileLockingProtocolFailed
                | C::PermissionDenied => DbError::Unavailable(e.to_string()),
                C::DatabaseCorrupt | C::NotADatabase => DbError::Corrupt(e.to_string()),
                _ => DbError::Sql { context: Cow::Borrowed(""), source: e },
            },
            E::FromSqlConversionFailure(..) | E::InvalidColumnType(..) | E::IntegralValueOutOfRange(..) | E::Utf8Error(..) => {
                DbError::Corrupt(e.to_string())
            }
            _ => DbError::Sql { context: Cow::Borrowed(""), source: e },
        }
    }
}

impl From<r2d2::Error> for DbError {
    fn from(e: r2d2::Error) -> Self {
        DbError::Unavailable(format!("Failed to get pooled connection: {e}"))
    }
}

/// JSON kept in a column that does not parse (or a value that does not
/// serialize, which is as much a bug in what was stored).
impl From<serde_json::Error> for DbError {
    fn from(e: serde_json::Error) -> Self {
        DbError::Corrupt(e.to_string())
    }
}

/// The migrations did not run: the database is not used until they do.
impl From<refinery::Error> for DbError {
    fn from(e: refinery::Error) -> Self {
        DbError::Unavailable(e.to_string())
    }
}

/// A file next to the database (its directory, a blob) that could not be
/// read or written.
impl From<std::io::Error> for DbError {
    fn from(e: std::io::Error) -> Self {
        DbError::Unavailable(e.to_string())
    }
}

/// The text callers that still work with `String` errors log (the same as
/// [`fmt::Display`]).
impl From<DbError> for String {
    fn from(e: DbError) -> Self {
        e.to_string()
    }
}

/// What was being done, on any error that becomes a [`DbError`].
pub trait DbContext<T> {
    /// `"{what}: {error}"` (see [`DbError::context`]).
    fn context(self, what: &'static str) -> DbResult<T>;
    /// As [`DbContext::context`], with a message made only on failure.
    fn with_context<C: Into<Cow<'static, str>>>(self, what: impl FnOnce() -> C) -> DbResult<T>;
}

impl<T, E: Into<DbError>> DbContext<T> for Result<T, E> {
    fn context(self, what: &'static str) -> DbResult<T> {
        self.map_err(|e| e.into().context(what))
    }

    fn with_context<C: Into<Cow<'static, str>>>(self, what: impl FnOnce() -> C) -> DbResult<T> {
        self.map_err(|e| e.into().context(what()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn() -> rusqlite::Connection {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE, n INTEGER)").unwrap();
        c
    }

    #[test]
    fn context_reads_as_the_old_strings() {
        let c = conn();
        let e: DbError = c.execute("INSERT INTO nope VALUES (1)", []).context("Failed to insert").unwrap_err();
        assert_eq!(e.to_string(), "Failed to insert: no such table: nope");
        assert!(e.is_missing_table());
        let e = e.context("Saving");
        assert_eq!(e.to_string(), "Saving: Failed to insert: no such table: nope");
        let plain: DbError = c.execute("INSERT INTO nope VALUES (1)", []).unwrap_err().into();
        assert_eq!(plain.to_string(), "no such table: nope");
        assert_eq!(String::from(plain), "no such table: nope");
    }

    #[test]
    fn sqlite_errors_are_told_apart() {
        let c = conn();
        c.execute("INSERT INTO t (name, n) VALUES ('a', 1)", []).unwrap();
        let dup: DbError = c.execute("INSERT INTO t (name) VALUES ('a')", []).unwrap_err().into();
        assert!(matches!(dup, DbError::Sql { .. }) && dup.is_constraint() && dup.is_unique(), "{dup:?}");
        let null: DbError = c.execute("INSERT INTO t (n) VALUES (2)", []).unwrap_err().into();
        assert!(null.is_constraint() && !null.is_unique(), "{null:?}");
        let none: DbError = c.query_row("SELECT n FROM t WHERE name = 'b'", [], |r| r.get::<_, i64>(0)).unwrap_err().into();
        assert!(none.is_no_rows() && !none.is_refusal());
        let bad: DbError = c.query_row("SELECT name FROM t", [], |r| r.get::<_, i64>(0)).unwrap_err().into();
        assert!(matches!(bad, DbError::Corrupt(_)), "{bad:?}");
        let json: DbError = serde_json::from_str::<Vec<i64>>("{").unwrap_err().into();
        assert!(matches!(json, DbError::Corrupt(_)));
    }

    #[test]
    fn busy_is_unavailable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db.sqlite");
        let a = rusqlite::Connection::open(&path).unwrap();
        a.execute_batch("CREATE TABLE t (n INTEGER); BEGIN IMMEDIATE; INSERT INTO t VALUES (1);").unwrap();
        let b = rusqlite::Connection::open(&path).unwrap();
        b.busy_timeout(std::time::Duration::from_millis(1)).unwrap();
        let e: DbError = b.execute("INSERT INTO t VALUES (2)", []).context("Failed to add").unwrap_err();
        assert!(matches!(e, DbError::Unavailable(ref m) if m.starts_with("Failed to add: database is locked")), "{e:?}");
    }

    #[test]
    fn refusals_keep_their_message() {
        let e = DbError::not_found("No such webhook").context("Failed to load");
        assert_eq!(e.to_string(), "No such webhook");
        assert!(e.is_refusal());
    }
}

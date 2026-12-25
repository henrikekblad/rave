//! Signatures kept for signing PDFs (#265, table `pdf_signatures`): the PNG
//! of a drawn or typed signature or of initials, per user, for the web app
//! to stamp onto a PDF again. The stamping is done in the browser; this only
//! stores the pictures.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

/// Most signatures a user keeps (signatures and initials together).
pub const MAX_SIGNATURES: i64 = 20;

/// A kept signature, without its picture (`image` has that).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct PdfSignature {
    pub id: i64,
    /// `signature` or `initials`.
    pub kind: String,
    /// `drawn` or `typed`.
    pub source: String,
    /// The PNG's size in pixels.
    pub width: u32,
    pub height: u32,
    /// Unix seconds.
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub created_at: i64,
}

/// Why a signature was not stored.
#[derive(Debug)]
pub enum PdfSignatureError {
    Sql(rusqlite::Error),
    /// The user keeps [`MAX_SIGNATURES`] already.
    Limit,
}

impl std::fmt::Display for PdfSignatureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PdfSignatureError::Sql(e) => write!(f, "pdf signatures: {e}"),
            PdfSignatureError::Limit => write!(f, "at most {MAX_SIGNATURES} signatures are kept"),
        }
    }
}

impl From<rusqlite::Error> for PdfSignatureError {
    fn from(e: rusqlite::Error) -> Self {
        PdfSignatureError::Sql(e)
    }
}

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<PdfSignature> {
    Ok(PdfSignature { id: r.get(0)?, kind: r.get(1)?, source: r.get(2)?, width: r.get(3)?, height: r.get(4)?, created_at: r.get(5)? })
}

const COLUMNS: &str = "id, kind, source, width, height, created_at";

/// The user's signatures, the newest first.
pub fn list(conn: &Connection) -> rusqlite::Result<Vec<PdfSignature>> {
    let mut stmt = conn.prepare(&format!("SELECT {COLUMNS} FROM pdf_signatures ORDER BY created_at DESC, id DESC"))?;
    stmt.query_map([], row)?.collect()
}

/// A signature's PNG, None when there is no such signature.
pub fn image(conn: &Connection, id: i64) -> rusqlite::Result<Option<Vec<u8>>> {
    conn.query_row("SELECT data FROM pdf_signatures WHERE id = ?1", [id], |r| r.get(0)).optional()
}

/// Keeps a signature (`kind` and `source` as the table allows them, checked
/// by the caller), unless the user has [`MAX_SIGNATURES`] already.
pub fn insert(conn: &Connection, kind: &str, source: &str, png: &[u8], width: u32, height: u32) -> Result<PdfSignature, PdfSignatureError> {
    let tx = conn.unchecked_transaction()?;
    let count: i64 = tx.query_row("SELECT count(*) FROM pdf_signatures", [], |r| r.get(0))?;
    if count >= MAX_SIGNATURES {
        return Err(PdfSignatureError::Limit);
    }
    tx.execute(
        "INSERT INTO pdf_signatures (kind, source, data, width, height) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![kind, source, png, width, height],
    )?;
    let id = tx.last_insert_rowid();
    let saved = tx.query_row(&format!("SELECT {COLUMNS} FROM pdf_signatures WHERE id = ?1"), [id], row)?;
    tx.commit()?;
    Ok(saved)
}

/// Removes a signature; false when there was none.
pub fn delete(conn: &Connection, id: i64) -> rusqlite::Result<bool> {
    Ok(conn.execute("DELETE FROM pdf_signatures WHERE id = ?1", [id])? > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_lists_and_removes() {
        let conn = crate::pool::open_test_db();
        let a = insert(&conn, "signature", "drawn", b"png-a", 300, 100).unwrap();
        let b = insert(&conn, "initials", "typed", b"png-b", 120, 80).unwrap();
        assert_eq!((a.kind.as_str(), a.source.as_str(), a.width, a.height), ("signature", "drawn", 300, 100));
        assert_eq!(list(&conn).unwrap().iter().map(|s| s.id).collect::<Vec<_>>(), [b.id, a.id], "newest first");
        assert_eq!(image(&conn, a.id).unwrap().as_deref(), Some(&b"png-a"[..]));
        assert!(delete(&conn, a.id).unwrap());
        assert!(!delete(&conn, a.id).unwrap());
        assert_eq!(image(&conn, a.id).unwrap(), None);
        assert_eq!(list(&conn).unwrap(), [b]);
    }

    #[test]
    fn at_most_max_signatures() {
        let conn = crate::pool::open_test_db();
        for _ in 0..MAX_SIGNATURES {
            insert(&conn, "signature", "drawn", b"png", 10, 10).unwrap();
        }
        assert!(matches!(insert(&conn, "initials", "typed", b"png", 10, 10), Err(PdfSignatureError::Limit)));
        assert_eq!(list(&conn).unwrap().len() as i64, MAX_SIGNATURES);
    }

    #[test]
    fn the_table_refuses_other_kinds() {
        let conn = crate::pool::open_test_db();
        assert!(insert(&conn, "stamp", "drawn", b"png", 10, 10).is_err());
        assert!(insert(&conn, "signature", "scanned", b"png", 10, 10).is_err());
    }
}

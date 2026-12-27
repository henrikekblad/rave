//! Zip archives read safely (Files' Google Takeout import, the mail import
//! from files): the limits that keep a zip bomb out, and the end of the
//! central directory read before a zip reader allocates anything for it.

use std::io::{Read, Seek, SeekFrom};

/// Entries in one archive at most.
pub const MAX_ENTRIES: u64 = 100_000;
/// Bytes of the central directory at most.
pub const MAX_DIRECTORY: u64 = 64 * 1024 * 1024;
/// The entries' declared sizes together at most.
pub const MAX_TOTAL: u64 = 1024 * 1024 * 1024 * 1024;
/// ... and at most this many times the archive.
pub const MAX_TOTAL_RATIO: u64 = 50;
/// An entry over 1 MB at most this many times its compressed size.
pub const MAX_ENTRY_RATIO: u64 = 1000;

/// What the end of the central directory says: entries and its size.
pub fn directory_of<R: Read + Seek>(r: &mut R) -> std::io::Result<(u64, u64)> {
    let bad = |m: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, m.to_string());
    let len = r.seek(SeekFrom::End(0))?;
    let tail = len.min(22 + 65_535);
    r.seek(SeekFrom::Start(len - tail))?;
    let mut buf = vec![0u8; tail as usize];
    r.read_exact(&mut buf)?;
    let at = (0..buf.len().saturating_sub(21)).rev().find(|&i| buf[i..i + 4] == [0x50, 0x4b, 0x05, 0x06]).ok_or_else(|| bad("not a zip archive"))?;
    let u16_at = |o: usize| u16::from_le_bytes([buf[at + o], buf[at + o + 1]]) as u64;
    let u32_at = |o: usize| u32::from_le_bytes([buf[at + o], buf[at + o + 1], buf[at + o + 2], buf[at + o + 3]]) as u64;
    let (entries, size) = (u16_at(10), u32_at(12));
    if entries != 0xFFFF && size != 0xFFFF_FFFF && u32_at(16) != 0xFFFF_FFFF {
        return Ok((entries, size));
    }
    // Zip64: the locator right before, then the record it points to.
    if at < 20 || buf[at - 20..at - 16] != [0x50, 0x4b, 0x06, 0x07] {
        return Ok((entries, size));
    }
    let off = u64::from_le_bytes(buf[at - 12..at - 4].try_into().map_err(|_| bad("zip64 locator"))?);
    if off >= len {
        return Err(bad("zip64 record out of the file"));
    }
    r.seek(SeekFrom::Start(off))?;
    let mut rec = [0u8; 56];
    r.read_exact(&mut rec)?;
    if rec[..4] != [0x50, 0x4b, 0x06, 0x06] {
        return Err(bad("zip64 record"));
    }
    let n = u64::from_le_bytes(rec[32..40].try_into().map_err(|_| bad("zip64 record"))?);
    let s = u64::from_le_bytes(rec[40..48].try_into().map_err(|_| bad("zip64 record"))?);
    Ok((n, s))
}

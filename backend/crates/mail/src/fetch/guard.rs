//! A guard on the bytes an other account's IMAP server sends, before
//! async-imap parses them.
//!
//! async-imap sizes its buffer from the length a literal announces: on
//! `* 1 FETCH (BODY[] {536000000}` + CRLF it reserves (and zero-fills) half a
//! gigabyte, then waits for the bytes. A hostile server could hold that much
//! memory per connection for the whole command timeout, so:
//!
//! - every line is watched for a literal announcement (`{N}`, `{N+}`, `~{N}`)
//!   at its end; a literal longer than the limit fails the connection before
//!   the CRLF that completes it is passed on, so async-imap never learns N;
//! - the bytes inside a literal are skipped over (not scanned), so a message
//!   body that happens to contain `{123}` is not mistaken for one;
//! - each command gets a byte budget (`Budget::reset` before it is sent), so
//!   endless untagged lines without literals cannot grow the buffer either.

use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// The bytes the server may still send for the current command.
#[derive(Debug, Clone, Default)]
pub struct Budget(Arc<AtomicU64>);

impl Budget {
    pub fn reset(&self, bytes: u64) {
        self.0.store(bytes, Ordering::Relaxed);
    }
}

/// Where the scanner is in a possible literal announcement `{digits[+]}` CR LF.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Lit {
    /// Not in one.
    Out,
    /// After `{`; the value so far (saturating, so leading zeros and any
    /// number of digits are counted right) and whether a digit was seen.
    Digits(u64, bool),
    /// After `+`.
    Plus(u64),
    /// After `}`.
    Close(u64),
    /// After `}` CR.
    Cr(u64),
}

#[derive(Debug)]
pub struct Guarded<S> {
    pub inner: S,
    /// Largest literal accepted.
    max_literal: u64,
    budget: Budget,
    /// Bytes of a literal still to come (passed on unscanned).
    in_literal: u64,
    state: Lit,
}

impl<S> Guarded<S> {
    pub fn new(inner: S, max_literal: u64, budget: Budget) -> Self {
        Guarded { inner, max_literal, budget, in_literal: 0, state: Lit::Out }
    }

    pub fn into_inner(self) -> S {
        self.inner
    }

    /// The next state after byte `b`; `Some(n)` when it completes an
    /// announcement of an `n`-byte literal.
    fn step(state: Lit, b: u8) -> (Lit, Option<u64>) {
        let digit = |v: u64| v.saturating_mul(10).saturating_add((b - b'0') as u64);
        match (state, b) {
            (Lit::Digits(v, _), b'0'..=b'9') => (Lit::Digits(digit(v), true), None),
            (Lit::Digits(v, true), b'+') => (Lit::Plus(v), None),
            (Lit::Digits(v, true), b'}') | (Lit::Plus(v), b'}') => (Lit::Close(v), None),
            (Lit::Close(v), b'\r') => (Lit::Cr(v), None),
            (Lit::Cr(v), b'\n') => (Lit::Out, Some(v)),
            (_, b'{') => (Lit::Digits(0, false), None),
            _ => (Lit::Out, None),
        }
    }

    /// The literal a line end announces (for tests).
    #[cfg(test)]
    fn announced(line: &[u8]) -> Option<u64> {
        let mut state = Lit::Out;
        let mut found = None;
        for &b in line.iter().chain(b"\n") {
            let (next, n) = Self::step(state, b);
            state = next;
            found = n;
        }
        found
    }

    /// Scan bytes just read: fails when a literal is too long.
    fn scan(&mut self, data: &[u8]) -> std::io::Result<()> {
        let mut i = 0;
        while i < data.len() {
            if self.in_literal > 0 {
                let skip = (self.in_literal.min((data.len() - i) as u64)) as usize;
                self.in_literal -= skip as u64;
                i += skip;
                continue;
            }
            let (next, announced) = Self::step(self.state, data[i]);
            self.state = next;
            i += 1;
            if let Some(n) = announced {
                if n > self.max_literal {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("server announced a {n}-byte literal, over the {} limit", self.max_literal),
                    ));
                }
                self.in_literal = n;
            }
        }
        Ok(())
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Guarded<S> {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let before = buf.filled().len();
        match Pin::new(&mut this.inner).poll_read(cx, buf) {
            Poll::Ready(Ok(())) => {
                let n = (buf.filled().len() - before) as u64;
                // One reader per connection: load and store need no lock.
                let left = this.budget.0.load(Ordering::Relaxed);
                if n > left {
                    buf.set_filled(before);
                    return Poll::Ready(Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "the server sent more than this command may answer",
                    )));
                }
                this.budget.0.store(left - n, Ordering::Relaxed);
                // Checked before async-imap sees the bytes; on a refusal it sees none of them.
                if let Err(e) = this.scan(&buf.filled()[before..]) {
                    buf.set_filled(before);
                    return Poll::Ready(Err(e));
                }
                Poll::Ready(Ok(()))
            }
            other => other,
        }
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Guarded<S> {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.get_mut().inner).poll_write(cx, buf)
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn read_all(server_sends: Vec<Vec<u8>>, max: u64, budget: u64) -> std::io::Result<Vec<u8>> {
        let (client, mut server) = tokio::io::duplex(64);
        tokio::spawn(async move {
            for chunk in server_sends {
                if server.write_all(&chunk).await.is_err() {
                    return;
                }
            }
        });
        let b = Budget::default();
        b.reset(budget);
        let mut g = Guarded::new(client, max, b);
        let mut out = Vec::new();
        g.read_to_end(&mut out).await.map(|_| out)
    }

    #[test]
    fn literal_announcements() {
        assert_eq!(Guarded::<()>::announced(b"* 1 FETCH (BODY[] {536000000}\r"), Some(536000000));
        assert_eq!(Guarded::<()>::announced(b"A1 APPEND x {12+}\r"), Some(12));
        assert_eq!(Guarded::<()>::announced(b"* 1 FETCH (BINARY[] ~{7}\r"), Some(7));
        assert_eq!(Guarded::<()>::announced(b"* OK {not}\r"), None);
        assert_eq!(Guarded::<()>::announced(b"* OK done\r"), None);
        // Leading zeros and any number of digits.
        assert_eq!(Guarded::<()>::announced(b"* 1 FETCH (BODY[] {0000000000000000000000000536000000}\r"), Some(536000000));
        assert_eq!(Guarded::<()>::announced(b"{99999999999999999999999999999}\r"), Some(u64::MAX));
        assert_eq!(Guarded::<()>::announced(b"{}\r"), None);
        assert_eq!(Guarded::<()>::announced(b"{+}\r"), None);
    }

    #[tokio::test]
    async fn an_oversized_literal_fails_before_it_is_passed_on() {
        // Split across reads: the announcement and its CRLF arrive separately.
        let r = read_all(vec![b"* 1 FETCH (UID 5 BODY[] {5360".to_vec(), b"00000}\r\n".to_vec()], 1000, 1 << 20).await;
        assert_eq!(r.unwrap_err().kind(), std::io::ErrorKind::InvalidData);
    }

    #[tokio::test]
    async fn literal_contents_are_not_scanned_and_small_ones_pass() {
        let body = b"text with {99999999}\r\n inside\r\n";
        let mut wire = format!("* 1 FETCH (UID 5 BODY[] {{{}}}\r\n", body.len()).into_bytes();
        wire.extend_from_slice(body);
        wire.extend_from_slice(b")\r\nA1 OK done\r\n");
        let out = read_all(vec![wire.clone()], 100, 1 << 20).await.unwrap();
        assert_eq!(out, wire);
    }

    #[tokio::test]
    async fn the_command_budget_is_enforced() {
        let lines: Vec<Vec<u8>> = (0..100).map(|_| b"* 1 EXISTS\r\n".to_vec()).collect();
        let r = read_all(lines, 1000, 500).await;
        assert_eq!(r.unwrap_err().kind(), std::io::ErrorKind::InvalidData);
    }
}

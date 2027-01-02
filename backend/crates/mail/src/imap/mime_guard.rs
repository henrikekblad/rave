//! Reading a fetched message's MIME structure without letting one message
//! take down the worker that reads it.
//!
//! mail-parser says it never panics, but 0.11.3 did (#207): a message in a
//! user's Sent folder whose message/rfc822 part was declared 8bit but held
//! base64 became a nested message with no parts, and asking that part for
//! its contents indexed `parts[0]`. The background index fetched it again
//! every cycle and panicked each time. 0.11.5 fixed that case; a panic in
//! another corner of the parser would loop the same way, so the body of
//! every fetched message is read through [`guarded`].

/// Runs `read` (parsing and walking the message `uid` of `folder`) and
/// returns `None`, logged with only the folder and UID, when it panics.
/// What the message says never reaches the log.
pub fn guarded<T>(folder: &str, uid: u32, read: impl FnOnce() -> T) -> Option<T> {
    // AssertUnwindSafe: `read` only borrows the fetched bytes, which a panic
    // leaves as they were; nothing half-changed outlives it.
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(read)) {
        Ok(v) => Some(v),
        Err(_) => {
            tracing::warn!(folder = %folder, uid, "A message could not be parsed: the MIME parser failed on it");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::guarded;

    #[test]
    fn a_panic_while_reading_is_caught() {
        let parts: Vec<u8> = Vec::new();
        let got = guarded("Sent", 7, || parts[0]);
        assert_eq!(got, None);
    }

    #[test]
    fn a_message_that_parses_comes_back() {
        assert_eq!(guarded("INBOX", 1, || 42), Some(42));
    }
}

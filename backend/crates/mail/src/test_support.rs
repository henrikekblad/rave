//! Shared test helpers (feature `test-support`, which the server's tests turn on).
//!
//! Centralizing these gives CodeQL's hardcoded-credential queries (CWE-259/321/798/1204)
//! one definition site to flag instead of one per test file.

/// Fake password used across mock IMAP/SMTP credentials and login test fixtures.
/// Not a real secret - never used outside test code.
pub const FAKE_PASSWORD: &str = "hunter2";

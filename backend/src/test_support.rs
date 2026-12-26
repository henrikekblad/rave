//! Shared test helpers: fake credentials, and the route-table probes ([`probe`]).
//!
//! Centralizing these gives CodeQL's hardcoded-credential queries (CWE-259/321/798/1204)
//! one definition site to flag instead of one per test file.

/// The route-table probes (rave-core's `test-support`).
pub(crate) use rave_core::probe;

/// Fake password used across mock IMAP/SMTP credentials and login test
/// fixtures: rave-mail's, which its mock servers use too.
pub(crate) use rave_mail::test_support::FAKE_PASSWORD;

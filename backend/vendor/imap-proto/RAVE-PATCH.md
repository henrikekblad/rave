# imap-proto 0.16.7, patched for Rave

This is [imap-proto](https://github.com/djc/tokio-imap) 0.16.7 as published on crates.io (MIT or
Apache-2.0, see `LICENSE-MIT` and `LICENSE-APACHE`, taken from the upstream repository at the
commit the crate was published from), the IMAP parser async-imap uses. It is used through
`[patch.crates-io]` in `backend/Cargo.toml`. Only these changes were made, marked "Rave patch":

- `src/parser/core.rs`: `quoted` accepts 8-bit bytes (0x80-0xFF) in a quoted string, through the
  new `is_quoted_char`. Upstream follows RFC 3501, where a quoted string holds 7-bit characters
  only, and fails the whole response at the first other byte. RFC 6855 (UTF8=ACCEPT) allows raw
  UTF-8 there, and some servers send it without that extension: Proton Mail Bridge writes
  display names such as `"Müller Zürich"` or ones with an emoji raw into ENVELOPE, so a UID FETCH
  over such a message failed and the folder did not load
  ([#159](https://github.com/henrikekblad/rave/issues/159)). The bytes are returned as they are;
  Rave decodes envelope text as UTF-8 with invalid bytes replaced. CR, LF and NUL are still
  refused. A unit test (`test_quoted_8bit`) covers it.

- `src/parser/rfc2342.rs` (new), `src/parser/mod.rs`, `src/parser/rfc3501/mod.rs`,
  `src/types.rs`: the NAMESPACE response (RFC 2342) as `Response::Namespace(Namespaces)`, each
  list a `Vec<NamespaceDescriptor>` (prefix and delimiter; extensions are read and dropped).
  Upstream has no parser for it, and an untagged response it cannot parse fails the whole
  connection, so Rave could not send NAMESPACE (to tell the user's own folders from the ones the
  server shares, such as Stalwart's `Shared Folders/<group>`). Tests in the new module.

Atoms, `text` (the human-readable part of status responses) and literals are unchanged: literals
already take any byte, and the others did not show up in reports. Fields parsed with
`quoted_utf8`/`string_utf8` still need valid UTF-8, as upstream.

When upgrading imap-proto, re-apply the patches or drop them if upstream accepts 8-bit quoted
strings or parses NAMESPACE.

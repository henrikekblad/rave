//! The mail server's namespaces (NAMESPACE, RFC 2342): rave-db's
//! [`rave_db::namespaces`] (where the rules are, so database code can tell
//! the user's own folders too), and the parser's answer turned into them.
//! [`super::client::RealImapClient`] asks once per server and login.

pub use rave_db::namespaces::*;

/// From the parser's NAMESPACE response.
pub fn from_response(n: &async_imap::imap_proto::types::Namespaces<'_>) -> Namespaces {
    let list = |v: &[async_imap::imap_proto::types::NamespaceDescriptor<'_>]| {
        v.iter().map(|d| Namespace::new(&d.prefix, d.delimiter.as_deref())).collect()
    };
    Namespaces { personal: list(&n.personal), other_users: list(&n.other_users), shared: list(&n.shared) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dovecot() -> Namespaces {
        Namespaces { personal: vec![Namespace::new("", Some("/"))], other_users: vec![Namespace::new("shared/", Some("/"))], shared: Vec::new() }
    }

    fn stalwart() -> Namespaces {
        Namespaces { personal: vec![Namespace::new("", Some("/"))], other_users: vec![Namespace::new("Shared Folders", Some("/"))], shared: Vec::new() }
    }

    fn answer(line: &[u8]) -> Namespaces {
        match async_imap::imap_proto::parser::parse_response(line) {
            Ok((_, async_imap::imap_proto::Response::Namespace(n))) => from_response(&n),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn the_servers_answers() {
        // Dovecot 2.4 with Rave's shared namespace, Stalwart 1.3 and 1.4 (as they answer).
        assert_eq!(answer(b"* NAMESPACE ((\"\" \"/\")) ((\"shared/\" \"/\")) NIL\r\n"), dovecot());
        assert_eq!(answer(b"* NAMESPACE ((\"\" \"/\")) ((\"Shared Folders\" \"/\")) NIL\r\n"), stalwart());
        // Nothing shared (Gmail-like), and a public namespace.
        let plain = answer(b"* NAMESPACE ((\"\" \"/\")) NIL NIL\r\n");
        assert_eq!((plain.other_users.len(), plain.shared.len()), (0, 0));
        assert!(plain.personal("Shared Folders/family@example.com/INBOX"), "no guessing when the server answered");
        let public = answer(b"* NAMESPACE ((\"INBOX.\" \".\")) NIL ((\"#public.\" \".\"))\r\n");
        assert_eq!(public.shared, vec![Namespace::new("#public.", Some("."))]);
        assert!(!public.personal("#public.Sales"));
    }
}

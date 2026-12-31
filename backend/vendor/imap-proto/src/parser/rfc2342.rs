//!
//! https://tools.ietf.org/html/rfc2342
//!
//! IMAP4 Namespace
//!
//! Rave patch: this module is not upstream (see RAVE-PATCH.md).
//!

use std::borrow::Cow;

use nom::{
    branch::alt,
    bytes::streaming::tag_no_case,
    character::streaming::{char, space0, space1},
    combinator::map,
    multi::{many0, many1},
    sequence::{delimited, preceded, tuple},
    IResult,
};

use crate::parser::core::{nil, nstring_utf8, string_utf8};
use crate::types::*;

/// ```ignore
/// Namespace_Response_Extension ::= SP string SP "(" string *(SP string) ")"
/// ```
/// Read and dropped: no extension is used.
fn extension(i: &[u8]) -> IResult<&[u8], ()> {
    map(
        tuple((
            space1,
            string_utf8,
            space1,
            char('('),
            string_utf8,
            many0(preceded(space1, string_utf8)),
            char(')'),
        )),
        |_| (),
    )(i)
}

/// ```ignore
/// "(" string SP (<"> QUOTED_CHAR <"> / nil) *(Namespace_Response_Extension) ")"
/// ```
/// A space before the `)` is taken too, as `parenthesized_nonempty_list`
/// does for servers that write one.
fn descriptor(i: &[u8]) -> IResult<&[u8], NamespaceDescriptor<'_>> {
    map(
        tuple((char('('), string_utf8, space1, nstring_utf8, many0(extension), space0, char(')'))),
        |(_, prefix, _, delimiter, _, _, _)| NamespaceDescriptor {
            prefix: Cow::Borrowed(prefix),
            delimiter: delimiter.map(Cow::Borrowed),
        },
    )(i)
}

/// ```ignore
/// Namespace ::= nil / "(" 1*( descriptor ) ")"
/// ```
/// Spaces between descriptors are taken too (the grammar has none, some
/// servers write them).
fn namespace(i: &[u8]) -> IResult<&[u8], Vec<NamespaceDescriptor<'_>>> {
    alt((
        map(nil, |_| Vec::new()),
        delimited(char('('), many1(preceded(space0, descriptor)), preceded(space0, char(')'))),
    ))(i)
}

/// ```ignore
/// Namespace_Response ::= "NAMESPACE" SP Namespace SP Namespace SP Namespace
/// ```
pub(crate) fn resp_namespace(i: &[u8]) -> IResult<&[u8], Response<'_>> {
    map(
        tuple((tag_no_case("NAMESPACE"), space1, namespace, space1, namespace, space1, namespace)),
        |(_, _, personal, _, other_users, _, shared)| {
            Response::Namespace(Namespaces { personal, other_users, shared })
        },
    )(i)
}

#[cfg(test)]
mod tests {
    use crate::parser::parse_response;
    use crate::types::*;
    use std::borrow::Cow;

    fn ns(prefix: &str, delimiter: Option<&str>) -> NamespaceDescriptor<'static> {
        NamespaceDescriptor {
            prefix: Cow::Owned(prefix.to_string()),
            delimiter: delimiter.map(|d| Cow::Owned(d.to_string())),
        }
    }

    fn parsed(line: &[u8]) -> Namespaces<'static> {
        match parse_response(line) {
            Ok((rest, Response::Namespace(n))) => {
                assert!(rest.is_empty(), "left over: {rest:?}");
                Namespaces {
                    personal: n.personal.into_iter().map(NamespaceDescriptor::into_owned).collect(),
                    other_users: n.other_users.into_iter().map(NamespaceDescriptor::into_owned).collect(),
                    shared: n.shared.into_iter().map(NamespaceDescriptor::into_owned).collect(),
                }
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn dovecot_and_stalwart() {
        let dovecot = parsed(b"* NAMESPACE ((\"\" \"/\")) ((\"shared/\" \"/\")) NIL\r\n");
        assert_eq!(dovecot.personal, vec![ns("", Some("/"))]);
        assert_eq!(dovecot.other_users, vec![ns("shared/", Some("/"))]);
        assert!(dovecot.shared.is_empty());
        let stalwart = parsed(b"* NAMESPACE ((\"\" \"/\")) ((\"Shared Folders\" \"/\")) NIL\r\n");
        assert_eq!(stalwart.other_users, vec![ns("Shared Folders", Some("/"))]);
    }

    #[test]
    fn several_nil_delimiters_extensions_and_literals() {
        let n = parsed(b"* NAMESPACE ((\"INBOX.\" \".\")(\"\" NIL)) NIL ((\"Public Folders/\" \"/\" \"X-PARAM\" (\"a\" \"b\")) (\"#news.\" \".\"))\r\n");
        assert_eq!(n.personal, vec![ns("INBOX.", Some(".")), ns("", None)]);
        assert!(n.other_users.is_empty());
        assert_eq!(n.shared, vec![ns("Public Folders/", Some("/")), ns("#news.", Some("."))]);
        let lit = parsed(b"* NAMESPACE NIL (({5}\r\nUsers \"/\" )) NIL\r\n");
        assert_eq!(lit.other_users, vec![ns("Users", Some("/"))]);
    }

    #[test]
    fn incomplete_waits_for_more() {
        assert!(matches!(parse_response(b"* NAMESPACE ((\"\" \"/\")) ((\"sha"), Err(nom::Err::Incomplete(_))));
    }
}

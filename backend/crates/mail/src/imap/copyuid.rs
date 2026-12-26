//! UIDPLUS (RFC 4315): after `UID MOVE` or `UID COPY` the server says which
//! UIDs the messages got in the destination, in a `COPYUID` response code:
//! `[COPYUID <uidvalidity> <source uids> <destination uids>]`. For MOVE it
//! comes in an untagged OK (RFC 6851), for COPY in the tagged OK.

use async_imap::imap_proto::types::{ResponseCode, Status, UidSetMember};
use async_imap::imap_proto::Response;

/// More UIDs than this in one response is not believed (a range like
/// `1:4294967295` from a broken server would otherwise be expanded).
const MAX_UIDS: usize = 100_000;

/// The UIDs of a uid-set, in the order given (ranges ascending).
fn expand(set: &[UidSetMember]) -> Option<Vec<u32>> {
    let mut out = Vec::new();
    for member in set {
        match member {
            UidSetMember::Uid(uid) => out.push(*uid),
            UidSetMember::UidRange(range) => {
                let len = (*range.end() as usize).checked_sub(*range.start() as usize)? + 1;
                if out.len() + len > MAX_UIDS {
                    return None;
                }
                out.extend(range.clone());
            }
        }
        if out.len() > MAX_UIDS {
            return None;
        }
    }
    Some(out)
}

/// Source → destination UID pairs of one COPYUID: the n-th source UID went to
/// the n-th destination UID. `None` when the two sets differ in size (the
/// response cannot be trusted; the caller falls back to searching).
pub fn pair(src: &[UidSetMember], dst: &[UidSetMember]) -> Option<Vec<(u32, u32)>> {
    let src = expand(src)?;
    let dst = expand(dst)?;
    if src.len() != dst.len() {
        return None;
    }
    Some(src.into_iter().zip(dst).collect())
}

/// The UID pairs of a response carrying an OK `COPYUID` code, tagged or not.
/// `Some(None)` is a COPYUID whose sets do not match up.
pub fn of_response(resp: &Response<'_>) -> Option<Option<Vec<(u32, u32)>>> {
    let (Response::Data { status: Status::Ok, code: Some(ResponseCode::CopyUid(_, src, dst)), .. }
    | Response::Done { status: Status::Ok, code: Some(ResponseCode::CopyUid(_, src, dst)), .. }) = resp
    else {
        return None;
    };
    Some(pair(src, dst))
}

/// The new UID of `uid` among the pairs.
pub fn lookup(pairs: &[(u32, u32)], uid: u32) -> Option<u32> {
    pairs.iter().find(|(s, _)| *s == uid).map(|(_, d)| *d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_imap::imap_proto::parser::parse_response;

    fn parse(line: &str) -> Option<Option<Vec<(u32, u32)>>> {
        let (rest, resp) = parse_response(line.as_bytes()).expect("parses");
        assert!(rest.is_empty());
        of_response(&resp)
    }

    #[test]
    fn single_uid() {
        assert_eq!(parse("* OK [COPYUID 38505 42 3956] Moved\r\n"), Some(Some(vec![(42, 3956)])));
    }

    #[test]
    fn ranges_and_lists_pair_in_order() {
        // RFC 4315's example.
        assert_eq!(
            parse("A003 OK [COPYUID 38505 304,319:320 3956:3958] Done\r\n"),
            Some(Some(vec![(304, 3956), (319, 3957), (320, 3958)]))
        );
        assert_eq!(
            parse("* OK [COPYUID 1 3:5,9 20,30:32] Moved\r\n"),
            Some(Some(vec![(3, 20), (4, 30), (5, 31), (9, 32)]))
        );
        // A range written high to low is the same set.
        assert_eq!(parse("* OK [COPYUID 1 7:5 10:12] x\r\n"), Some(Some(vec![(5, 10), (6, 11), (7, 12)])));
    }

    #[test]
    fn mismatched_lengths_are_not_trusted() {
        assert_eq!(parse("* OK [COPYUID 1 1:3 10:11] x\r\n"), Some(None));
        assert_eq!(parse("* OK [COPYUID 1 1,2 10] x\r\n"), Some(None));
    }

    #[test]
    fn huge_ranges_are_not_trusted() {
        assert_eq!(parse("* OK [COPYUID 1 1:4294967295 1:4294967295] x\r\n"), Some(None));
    }

    #[test]
    fn other_responses_carry_none() {
        assert_eq!(parse("* 3 EXPUNGE\r\n"), None);
        assert_eq!(parse("A1 OK Done\r\n"), None);
        assert_eq!(parse("* OK [UIDNEXT 5] x\r\n"), None);
        assert_eq!(parse("A1 NO [COPYUID 1 1 2] x\r\n"), None);
    }

    #[test]
    fn lookup_finds_the_new_uid() {
        let pairs = vec![(304, 3956), (319, 3957)];
        assert_eq!(lookup(&pairs, 319), Some(3957));
        assert_eq!(lookup(&pairs, 1), None);
    }
}

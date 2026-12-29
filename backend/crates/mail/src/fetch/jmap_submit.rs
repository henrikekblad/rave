//! Sending as a JMAP account (RFC 8621 7, #259): the message Rave built is
//! uploaded, imported into the account's Drafts and handed to
//! EmailSubmission/set, which on success files it in the account's Sent and
//! drops `$draft` (`onSuccessUpdateEmail`). So the account's Sent gets the
//! one copy the server filed, as Gmail's and Outlook's do when Rave sends
//! through their SMTP; nothing more is appended there.
//!
//! The envelope is given explicitly (the From address, and every recipient
//! with Bcc, which is not in the message's headers), and the server's
//! identity for the From address is looked up with Identity/get: a server
//! refuses a submission with an identity that may not send as it.

use serde_json::{json, Value};

use super::jmap::{call_all_using, expand, parse_session, MethodError, Session, Transport, CORE, MAIL, SUBMISSION};
use super::{codes, FetchError};

/// What is sent: the envelope and the message as it goes out.
#[derive(Debug, Clone)]
pub struct Outgoing<'a> {
    /// The envelope's sender (MAIL FROM), the From address.
    pub from: &'a str,
    /// The envelope's recipients (RCPT TO): To, Cc and Bcc.
    pub to: Vec<String>,
    /// The message (RFC 5322), without a Bcc header.
    pub raw: &'a [u8],
}

/// A message the server accepted for sending.
#[derive(Debug, Clone, PartialEq)]
pub struct Submitted {
    pub email_id: String,
    pub submission_id: String,
    /// Filed in the account's Sent by the server; `false`: it has no Sent
    /// mailbox and the copy was removed after sending.
    pub filed_in_sent: bool,
}

/// The server offers no sending (no submission capability in its session).
pub fn not_offered() -> FetchError {
    FetchError::new(codes::NO_SUBMISSION, "This account's server does not offer sending over JMAP")
}

/// The session, when it offers sending; else [`not_offered`].
///
/// Sending only from the mail account: the message is imported there, and
/// an EmailSubmission's `emailId` is an Email of the submission's own account
/// (ids are per account, RFC 8620 1.6.2; `onSuccessUpdateEmail` changes Emails
/// of that account, RFC 8621 7.5). A server whose sending account is another
/// one is refused as one that does not send, rather than submitting an id
/// that account does not have.
pub async fn ready(t: &dyn Transport) -> Result<(Session, String), FetchError> {
    let (at, v) = t.session().await?;
    let s = parse_session(&at, &v)?;
    match s.submission_account.clone() {
        Some(account) if s.upload_url.is_some() && account == s.account_id => Ok((s, account)),
        Some(account) if account != s.account_id => Err(not_offered().with_detail("the server sends from another account than the mail account")),
        _ => Err(not_offered()),
    }
}

/// A refusal of the message or its addresses: sending it again cannot help.
fn refused(what: &str, kind: &str, description: Option<&str>) -> FetchError {
    let detail = match description {
        Some(d) => format!("{kind}: {}", d.chars().take(200).collect::<String>()),
        None => kind.to_string(),
    };
    FetchError::new(codes::REFUSED, what).with_detail(detail)
}

/// The server's identity that sends as `from`: the one with that address,
/// else one for its whole domain (`*@example.com`, as Fastmail has).
pub fn identity_for<'a>(identities: &'a [Value], from: &str) -> Option<&'a str> {
    let from = from.trim().to_ascii_lowercase();
    let domain = from.rsplit_once('@').map(|(_, d)| format!("*@{d}"));
    let email = |i: &Value| i.get("email").and_then(Value::as_str).map(str::to_ascii_lowercase);
    let id = |i: &'a Value| i.get("id").and_then(Value::as_str);
    identities
        .iter()
        .find(|i| email(i).as_deref() == Some(from.as_str()))
        .or_else(|| identities.iter().find(|i| domain.is_some() && email(i) == domain))
        .and_then(id)
}

/// The request that imports and submits the message failed after it was
/// sent: a read timeout, a dropped connection, a proxy's 5xx, a call left
/// unanswered. The server may have sent the message all the same, and
/// sending it again would reach the recipients twice, so this is not
/// retried: the user is told to look in the account's Sent first. (Looking
/// for the submission before a retry would not settle it: the server that
/// just failed to answer may fail that check too, and each attempt builds
/// the message with a new Message-ID.)
fn unconfirmed(e: FetchError) -> FetchError {
    let detail = match e.detail {
        Some(d) => format!("{}: {d}", e.message),
        None => e.message,
    };
    FetchError::new(codes::SEND_UNCONFIRMED, "The account's server may have sent the message, but its answer did not come back").with_detail(detail)
}

fn answer(r: Option<Result<Value, MethodError>>) -> Result<Value, FetchError> {
    r.ok_or_else(|| FetchError::new(codes::PROTOCOL, "The other server left a call unanswered"))?.map_err(MethodError::into_fetch)
}

/// Send `mail` as the account `t` signs in to.
pub async fn submit(t: &dyn Transport, mail: &Outgoing<'_>) -> Result<Submitted, FetchError> {
    if mail.to.is_empty() {
        return Err(refused("The message has no recipients", "noRecipients", None));
    }
    let (s, sub_account) = ready(t).await?;
    let using = [CORE, MAIL, SUBMISSION];

    // The identity for the From address, and the Drafts and Sent mailboxes.
    let mut r = call_all_using(
        t,
        &s.api_url,
        &using,
        &[
            ("Identity/get", json!({ "accountId": sub_account, "ids": null })),
            ("Mailbox/get", json!({ "accountId": s.account_id, "ids": null, "properties": ["id", "role"] })),
        ],
    )
    .await?
    .into_iter();
    let identities = answer(r.next())?;
    let identities = identities.get("list").and_then(Value::as_array).cloned().unwrap_or_default();
    let identity = identity_for(&identities, mail.from)
        .ok_or_else(|| refused("The account's server has no identity that sends as this address", "forbiddenFrom", Some(mail.from)))?
        .to_string();
    let boxes = answer(r.next())?;
    let boxes = boxes.get("list").and_then(Value::as_array).cloned().unwrap_or_default();
    let role = |want: &str| {
        boxes
            .iter()
            .find(|b| b.get("role").and_then(Value::as_str).is_some_and(|r| r.eq_ignore_ascii_case(want)))
            .and_then(|b| b.get("id").and_then(Value::as_str))
            .map(str::to_string)
    };
    let (drafts, sent) = (role("drafts"), role("sent"));
    // The message waits in Drafts while it is sent (RFC 8621 7.5's own
    // example); without one, in Sent.
    let Some(waits_in) = drafts.clone().or_else(|| sent.clone()) else {
        return Err(FetchError::new(codes::PROTOCOL, "The account has neither a Drafts nor a Sent mailbox to send from"));
    };

    let upload = expand(s.upload_url.as_deref().unwrap_or_default(), &[("accountId", &s.account_id)]);
    let blob = t.upload(&upload, "message/rfc822", mail.raw).await?;
    let blob_id = blob
        .get("blobId")
        .and_then(Value::as_str)
        .ok_or_else(|| FetchError::new(codes::PROTOCOL, "The other server's answer to the upload has no blobId"))?
        .to_string();

    let mut on_success = serde_json::Map::new();
    let mut destroy = Vec::new();
    match &sent {
        Some(sent) => {
            let mut patch = json!({ "keywords/$draft": null });
            if *sent != waits_in {
                patch[format!("mailboxIds/{waits_in}")] = Value::Null;
                patch[format!("mailboxIds/{sent}")] = json!(true);
            }
            on_success.insert("#s".into(), patch);
        }
        // Nowhere to file it: removed once sent, as after an SMTP send.
        None => destroy.push(json!("#s")),
    }
    let mut submission = json!({
        "accountId": sub_account,
        "create": { "s": {
            "identityId": identity,
            "emailId": "#m",
            "envelope": {
                "mailFrom": { "email": mail.from, "parameters": null },
                "rcptTo": mail.to.iter().map(|a| json!({ "email": a, "parameters": null })).collect::<Vec<_>>(),
            },
        } },
    });
    if !on_success.is_empty() {
        submission["onSuccessUpdateEmail"] = Value::Object(on_success);
    }
    if !destroy.is_empty() {
        submission["onSuccessDestroyEmail"] = json!(destroy);
    }
    let import = json!({
        "accountId": s.account_id,
        "emails": { "m": {
            "blobId": blob_id,
            "mailboxIds": { waits_in.clone(): true },
            "keywords": { "$seen": true, "$draft": true },
        } },
    });
    // A refused login (401, 403) or an address the policy refuses never
    // reached the methods: nothing was sent, as before any other failure.
    let mut r = call_all_using(t, &s.api_url, &using, &[("Email/import", import), ("EmailSubmission/set", submission)])
        .await
        .map_err(|e| match e.code {
            codes::AUTH_FAILED | codes::HOST_NOT_ALLOWED => e,
            _ => unconfirmed(e),
        })?
        .into_iter();
    let imported = answer(r.next())?;
    let email_id = match imported.pointer("/created/m/id").and_then(Value::as_str) {
        Some(id) => id.to_string(),
        None => {
            let e = imported.pointer("/notCreated/m");
            let kind = e.and_then(|e| e.get("type")).and_then(Value::as_str).unwrap_or("serverFail");
            let description = e.and_then(|e| e.get("description")).and_then(Value::as_str);
            return Err(match kind {
                "overQuota" | "tooLarge" | "invalidEmail" | "invalidProperties" => refused("The account's server did not take the message", kind, description),
                _ => FetchError::new(codes::PROTOCOL, "The account's server did not take the message").with_detail(kind.to_string()),
            });
        }
    };
    let submitted = r.next();
    let submission_id = match submitted.clone().and_then(Result::ok).as_ref().and_then(|v| v.pointer("/created/s/id")).and_then(Value::as_str) {
        Some(id) => id.to_string(),
        None => {
            // Not sent: the copy waiting in Drafts goes, so a retry does not
            // leave one more there.
            let _ = call_all_using(t, &s.api_url, &using, &[("Email/set", json!({ "accountId": s.account_id, "destroy": [email_id] }))]).await;
            let refusal = match submitted {
                Some(Ok(v)) => v.pointer("/notCreated/s").cloned(),
                Some(Err(e)) => return Err(e.into_fetch()),
                None => None,
            };
            let kind = refusal.as_ref().and_then(|e| e.get("type")).and_then(Value::as_str).unwrap_or("serverFail").to_string();
            let description = refusal.as_ref().and_then(|e| e.get("description")).and_then(Value::as_str).map(str::to_string);
            return Err(match kind.as_str() {
                // RFC 8621 7.5's refusals of this message or its addresses.
                "forbiddenMailFrom" | "forbiddenFrom" | "forbiddenToSend" | "invalidEmail" | "tooManyRecipients" | "noRecipients"
                | "invalidRecipients" | "tooLarge" | "invalidProperties" => refused("The account's server refused to send the message", &kind, description.as_deref()),
                _ => FetchError::new(codes::PROTOCOL, "The account's server did not send the message").with_detail(kind),
            });
        }
    };
    Ok(Submitted { email_id, submission_id, filed_in_sent: sent.is_some() })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct SessionOnly(Value);

    #[async_trait::async_trait]
    impl Transport for SessionOnly {
        async fn session(&self) -> Result<(String, Value), FetchError> {
            Ok(("https://jmap.example.com/session".into(), self.0.clone()))
        }
        async fn api(&self, _url: &str, _request: &Value) -> Result<Value, FetchError> {
            unreachable!("only the session is read")
        }
        async fn download(&self, _url: &str, _max: u64) -> Result<Option<Vec<u8>>, FetchError> {
            unreachable!("only the session is read")
        }
    }

    /// A submission names an Email of its own account: sending from another
    /// account than the mail account is refused, not attempted.
    #[tokio::test]
    async fn sending_from_another_account_than_the_mail_account_is_refused() {
        let mut v = json!({
            "capabilities": { CORE: {}, MAIL: {}, SUBMISSION: {} },
            "primaryAccounts": { MAIL: "a1", SUBMISSION: "a2" },
            "apiUrl": "/api", "downloadUrl": "/d/{accountId}/{blobId}", "uploadUrl": "/u/{accountId}",
        });
        let e = ready(&SessionOnly(v.clone())).await.unwrap_err();
        assert_eq!(e.code, codes::NO_SUBMISSION);
        v["primaryAccounts"][SUBMISSION] = json!("a1");
        assert_eq!(ready(&SessionOnly(v)).await.unwrap().1, "a1");
    }

    #[test]
    fn the_identity_is_the_from_address_or_its_domain() {
        let ids = vec![
            json!({ "id": "i1", "email": "alice@example.com" }),
            json!({ "id": "i2", "email": "*@example.org" }),
        ];
        assert_eq!(identity_for(&ids, "Alice@Example.com"), Some("i1"));
        assert_eq!(identity_for(&ids, "bob@example.org"), Some("i2"), "a domain's identity");
        assert_eq!(identity_for(&ids, "bob@example.net"), None);
    }
}

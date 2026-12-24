//! The category rules: a pure function of a message's header facts and what
//! the user's data says about its sender. First match wins:
//!
//! 1. The user's choice for this one message (`messages.category_manual`;
//!    kept by the callers, which never classify such a row again).
//! 2. A sender rule ("Move to tab" taught it the sender's address).
//! 3. A reply to the user (In-Reply-To or References names mail they sent
//!    to this sender, `super::reply_to_user`): Primary.
//! 4. A known person (a contact, someone written to, an own address) without
//!    list headers: Primary. A known person posting to a list goes with the
//!    list (5–8).
//! 5. Gmail's category, for mail fetched from a connected account, and only
//!    away from Primary (Promotions, Social, Updates, Forums): Gmail's
//!    Primary decides nothing. Rave does not write the header yet, and any
//!    copy a fetched message brings is removed on delivery, so a copy in
//!    older mail is the sender's; one that could only demote does no harm.
//! 6. A social network's address ([`SOCIAL_DOMAINS`]): Social.
//! 7. `Auto-Submitted: auto-generated`: Updates.
//! 8. List headers: a discussion list (List-Post, `Precedence: list`) is
//!    Forums; from a no-reply sender ([`is_no_reply`]) Updates (GitHub-style
//!    notifications); else Promotions.
//! 9. A bulk-mail service's marker without list headers (transactional mail):
//!    Updates.
//! 10. A no-reply sender: Updates.
//! 11. Everything else: Primary.
//!
//! No header puts mail into Primary over the user's own data.

use std::collections::{HashMap, HashSet};

use super::Category;
use super::signals;

/// Social networks' sending domains (and their subdomains). Compiled in: no
/// DNS lookups, no lists fetched.
pub const SOCIAL_DOMAINS: &[&str] = &[
    "facebookmail.com",
    "facebook.com",
    "instagram.com",
    "linkedin.com",
    "x.com",
    "twitter.com",
    "pinterest.com",
    "reddit.com",
    "redditmail.com",
    "tiktok.com",
    "snapchat.com",
    "quora.com",
    "tumblr.com",
    "threads.net",
    "meetup.com",
    "nextdoor.com",
    "strava.com",
    "goodreads.com",
    "youtube.com",
    "xing.com",
    "vk.com",
    "discord.com",
    "flickr.com",
];

/// Local parts (before `@`, without a `+suffix`) of senders nobody answers.
const NO_REPLY_CONTAINS: &[&str] = &["noreply", "no-reply", "no_reply", "donotreply", "do-not-reply", "do_not_reply"];
const NO_REPLY_STARTS: &[&str] = &[
    "notification",
    "notify",
    "alert",
    "mailer-daemon",
    "postmaster",
    "bounce",
    "automated",
    "receipts",
    "billing",
    "invoice",
    "orders",
];

/// What a message says about itself, for [`classify`].
#[derive(Debug, Clone, Copy, Default)]
pub struct MessageFacts<'a> {
    pub from_address: &'a str,
    /// `signals` bits (0 when the headers were not read).
    pub signals: i64,
    /// Fetched from a connected account (its `fetched_from` is not empty):
    /// only then does Gmail's category count.
    pub fetched: bool,
    /// In-Reply-To or References names mail the user sent to this sender.
    pub reply_to_user: bool,
}

/// What the user's data says about senders.
#[derive(Debug, Clone, Default)]
pub struct SenderFacts {
    /// Addresses of contacts, of people written to and the user's own, lower case.
    pub known: std::sync::Arc<HashSet<String>>,
    /// Sender rules: lower-case address → category.
    pub rules: HashMap<String, Category>,
}

/// The category of a message (rules 2–11 above).
pub fn classify(m: &MessageFacts<'_>, s: &SenderFacts) -> Category {
    let from = m.from_address.trim().trim_matches(['<', '>']).to_ascii_lowercase();
    let bits = m.signals;
    if let Some(c) = s.rules.get(&from) {
        return *c;
    }
    if m.reply_to_user {
        return Category::Primary;
    }
    let list = bits & signals::LIST_ANY != 0;
    if !list && !from.is_empty() && s.known.contains(&from) {
        return Category::Primary;
    }
    if m.fetched
        && let Some(c) = signals::gmail(bits).filter(|c| *c != Category::Primary)
    {
        return c;
    }
    if is_social(&from) {
        return Category::Social;
    }
    if bits & signals::AUTO_GENERATED != 0 {
        return Category::Updates;
    }
    let no_reply = is_no_reply(&from);
    if list {
        let discussion = bits & (signals::LIST_POST | signals::PRECEDENCE_LIST) != 0;
        return if no_reply {
            Category::Updates
        } else if discussion {
            Category::Forums
        } else {
            Category::Promotions
        };
    }
    if bits & signals::ESP != 0 || no_reply {
        return Category::Updates;
    }
    Category::Primary
}

/// Whether `address` is a social network's ([`SOCIAL_DOMAINS`]).
pub fn is_social(address: &str) -> bool {
    let Some((_, domain)) = address.rsplit_once('@') else { return false };
    let domain = domain.trim_end_matches('.').to_ascii_lowercase();
    SOCIAL_DOMAINS.iter().any(|d| domain == *d || domain.strip_suffix(d).is_some_and(|rest| rest.ends_with('.')))
}

/// Whether `address` is one nobody answers (`noreply@`, `notifications@`, …).
pub fn is_no_reply(address: &str) -> bool {
    let Some((local, _)) = address.rsplit_once('@') else { return false };
    let local = local.split('+').next().unwrap_or("").to_ascii_lowercase();
    NO_REPLY_CONTAINS.iter().any(|w| local.contains(w)) || NO_REPLY_STARTS.iter().any(|w| local.starts_with(w))
}

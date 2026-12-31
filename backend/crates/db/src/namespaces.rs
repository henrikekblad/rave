//! The mail server's namespaces (NAMESPACE, RFC 2342): which folders are the
//! user's own, which are other users' and which are shared, as the server
//! says, instead of guessing from a folder's name.
//!
//! - Asked by rave-mail's IMAP client once per server and login, only from
//!   a server that advertises NAMESPACE after login (Stalwart lists it only
//!   then), and stored with the folder list ([`crate::folders::namespaces_json`]).
//! - Dovecot answers `(("" "/")) (("shared/" "/")) NIL` with a shared
//!   namespace (Rave's stack: its shared mailboxes and other ACL shares);
//!   Stalwart `(("" "/")) (("Shared Folders" "/")) NIL` (1.3 and 1.4: other
//!   accounts' and groups' folders, `Shared Folders/<group>/INBOX`).
//! - A server without NAMESPACE (RFC 2342 is optional) gets [`Namespaces::guessed`]:
//!   the two servers' prefixes, as Rave went by before it asked.
//! - Folders in another user's or a shared namespace form a tree each
//!   ([`Namespaces::tree_of`]: `Shared Folders/<group>`), with its own Trash
//!   and Junk ([`Namespaces::tree_special`]): Delete and Spam keep the mail
//!   in that tree, so it does not leave the group for everyone (board #327),
//!   as a Rave shared mailbox's mail stays in it.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::folders::SpecialFolder;
pub use crate::shared_mailbox_names::Kind;

/// One namespace: its prefix and hierarchy delimiter as the server wrote
/// them (None: a flat namespace).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Namespace {
    pub prefix: String,
    pub delimiter: Option<String>,
}

impl Namespace {
    pub fn new(prefix: &str, delimiter: Option<&str>) -> Self {
        Namespace { prefix: prefix.to_string(), delimiter: delimiter.map(str::to_string) }
    }

    fn delimiter(&self) -> &str {
        self.delimiter.as_deref().unwrap_or("")
    }

    /// The prefix without its trailing delimiter (`shared/` → `shared`):
    /// Dovecot writes the delimiter, Stalwart does not (`Shared Folders`).
    fn bare(&self) -> &str {
        let d = self.delimiter();
        if d.is_empty() { self.prefix.as_str() } else { self.prefix.strip_suffix(d).unwrap_or(self.prefix.as_str()) }
    }

    /// Whether `folder` is in this namespace: its top (`Shared Folders`) or below it.
    fn holds(&self, folder: &str) -> bool {
        if self.prefix.is_empty() {
            return true;
        }
        let d = self.delimiter();
        let bare = self.bare();
        if d.is_empty() {
            return folder.starts_with(&self.prefix);
        }
        folder == bare || folder.strip_prefix(bare).is_some_and(|rest| rest.starts_with(d))
    }
}

/// Which namespace a folder is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamespaceKind {
    Personal,
    OtherUsers,
    Shared,
}

/// A server's three namespace lists (each empty for NIL).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Namespaces {
    pub personal: Vec<Namespace>,
    pub other_users: Vec<Namespace>,
    pub shared: Vec<Namespace>,
}

impl Namespaces {
    /// For a server without NAMESPACE: Dovecot's (`shared/`, Rave's stack)
    /// and Stalwart's (`Shared Folders`) prefixes as other users', what Rave
    /// went by before it asked. Both servers have NAMESPACE; the guess
    /// keeps that behaviour for one that does not, and before the answer is
    /// stored (a folder list after an update that was still fresh).
    pub fn guessed() -> Self {
        Namespaces {
            personal: vec![Namespace::new("", Some("/"))],
            other_users: vec![Namespace::new("shared/", Some("/")), Namespace::new("Shared Folders", Some("/"))],
            shared: Vec::new(),
        }
    }

    /// The server's answer, or [`Self::guessed`] for a server without one.
    pub fn or_guessed(ns: Option<Namespaces>) -> Self {
        ns.unwrap_or_else(Self::guessed)
    }

    /// The namespace `folder` is in: the one with the longest prefix that
    /// holds it (the personal namespace's prefix is usually empty and holds
    /// everything). A folder in none (INBOX beside a personal `INBOX.`) is
    /// personal.
    fn find(&self, folder: &str) -> Option<(NamespaceKind, &Namespace)> {
        let mut best: Option<(NamespaceKind, &Namespace)> = None;
        let lists = [(NamespaceKind::Personal, &self.personal), (NamespaceKind::OtherUsers, &self.other_users), (NamespaceKind::Shared, &self.shared)];
        for (kind, list) in lists {
            for ns in list.iter().filter(|ns| ns.holds(folder)) {
                if best.is_none_or(|(_, b)| ns.prefix.len() > b.prefix.len()) {
                    best = Some((kind, ns));
                }
            }
        }
        best
    }

    pub fn kind_of(&self, folder: &str) -> NamespaceKind {
        self.find(folder).map_or(NamespaceKind::Personal, |(k, _)| k)
    }

    /// Whether `folder` is one of the user's own.
    pub fn personal(&self, folder: &str) -> bool {
        self.kind_of(folder) == NamespaceKind::Personal
    }

    /// The top of the tree a folder outside the personal namespace is in:
    /// in other users' namespace the owner's (`Shared Folders/<group>`,
    /// `shared/<user>`), in a shared namespace the namespace's top (one tree
    /// for all of it, as Dovecot's public folders are). None for a personal
    /// folder and the namespace's top itself.
    pub fn tree_of(&self, folder: &str) -> Option<String> {
        let (kind, ns) = self.find(folder)?;
        let bare = ns.bare();
        match kind {
            NamespaceKind::Personal => None,
            NamespaceKind::Shared => (!bare.is_empty() && folder != bare).then(|| bare.to_string()),
            NamespaceKind::OtherUsers => {
                let d = ns.delimiter();
                let rest = if d.is_empty() { folder.strip_prefix(&ns.prefix)? } else { folder.strip_prefix(bare)?.strip_prefix(d)? };
                let owner = if d.is_empty() { rest } else { rest.split(d).next().unwrap_or("") };
                (!owner.is_empty()).then(|| format!("{bare}{d}{owner}"))
            }
        }
    }

    /// A tree's folder of a kind (see [`Trees::special`]); for one lookup,
    /// a list of many folders goes through [`Self::trees`] once.
    pub fn tree_special(&self, folders: &[(String, String)], folder: &str, kind: Kind) -> Option<String> {
        self.trees(folders).special(folder, kind).map(str::to_string)
    }

    /// The kind of a folder in such a tree (see [`Trees::kind_of`]).
    pub fn tree_kind_of(&self, folders: &[(String, String)], folder: &str) -> Option<Kind> {
        self.trees(folders).kind_of(folder)
    }

    /// The trees of `folders` (name and flags, the cached list) with each
    /// tree's special folders, found once: a server with thousands of shared
    /// or public folders is not searched again for each of them.
    pub fn trees(&self, folders: &[(String, String)]) -> Trees {
        // Per tree: whether its top is listed, and the folders right below
        // the top (name, flags, lower-case leaf).
        #[derive(Default)]
        struct Tree<'a> {
            top: bool,
            children: Vec<(&'a str, &'a str, String)>,
        }
        let mut by_root: HashMap<String, Tree<'_>> = HashMap::new();
        for (name, flags) in folders {
            let Some((_, ns)) = self.find(name) else { continue };
            let Some(root) = self.tree_of(name) else { continue };
            let d = ns.delimiter.as_deref().unwrap_or("/");
            let leaf = name.strip_prefix(root.as_str()).map(|rest| rest.strip_prefix(d).unwrap_or(rest));
            let tree = by_root.entry(root).or_default();
            match leaf {
                Some("") => tree.top = true,
                Some(leaf) if !leaf.contains(d) => tree.children.push((name.as_str(), flags.as_str(), leaf.to_lowercase())),
                _ => {}
            }
        }
        let specials = by_root
            .into_iter()
            .map(|(root, tree)| {
                let find = |kind: Kind| -> Option<String> {
                    let (flag, names) = kind_names(kind);
                    if kind == Kind::Inbox {
                        let named = tree.children.iter().find(|(_, _, leaf)| leaf == "inbox").map(|(n, _, _)| n.to_string());
                        return named.or_else(|| tree.top.then(|| root.clone()));
                    }
                    let flagged = tree.children.iter().find(|(_, flags, _)| flags.split([',', ' ']).any(|f| f.eq_ignore_ascii_case(flag)));
                    flagged.or_else(|| names.iter().find_map(|want| tree.children.iter().find(|(_, _, leaf)| leaf == want))).map(|(n, _, _)| n.to_string())
                };
                let found = Trees::KINDS.map(find);
                (root, found)
            })
            .collect();
        Trees { ns: self.clone(), specials }
    }
}

/// The trees of a folder list (see [`Namespaces::trees`]).
pub struct Trees {
    ns: Namespaces,
    /// Tree top → its folder of each of [`Self::KINDS`].
    specials: HashMap<String, [Option<String>; 6]>,
}

impl Trees {
    const KINDS: [Kind; 6] = [Kind::Inbox, Kind::Drafts, Kind::Sent, Kind::Junk, Kind::Trash, Kind::Archive];

    /// The top of the tree `folder` is in ([`Namespaces::tree_of`]).
    pub fn root_of(&self, folder: &str) -> Option<String> {
        self.ns.tree_of(folder)
    }

    /// The folder of a kind in the tree `folder` is in: its INBOX
    /// (`<tree>/INBOX`, Stalwart; else the tree's top, which Dovecot lists
    /// as the owner's INBOX), else among the folders right below the top,
    /// the one flagged for the kind (RFC 6154), else the first by name
    /// ([`kind_names`]: Stalwart's group folders carry no flags). None
    /// outside such a tree and when the tree has none.
    pub fn special(&self, folder: &str, kind: Kind) -> Option<&str> {
        let i = Self::KINDS.iter().position(|&k| k == kind)?;
        self.specials.get(&self.ns.tree_of(folder)?)?[i].as_deref()
    }

    /// The kind of a folder in such a tree, when it is one of the tree's special folders.
    pub fn kind_of(&self, folder: &str) -> Option<Kind> {
        let found = self.specials.get(&self.ns.tree_of(folder)?)?;
        Self::KINDS.into_iter().zip(found).find(|(_, f)| f.as_deref() == Some(folder)).map(|(k, _)| k)
    }
}

/// The special-use flag of a kind and the names (lower case, in order) its
/// folder goes by without the flag: the account's own names
/// ([`SpecialFolder`]: "Deleted Items", "Junk Mail", "Sent Items").
fn kind_names(kind: Kind) -> (&'static str, &'static [&'static str]) {
    match kind {
        Kind::Inbox => ("", &["inbox"]),
        Kind::Sent => ("\\Sent", SpecialFolder::Sent.whole_names()),
        Kind::Drafts => ("\\Drafts", SpecialFolder::Drafts.whole_names()),
        Kind::Junk => ("\\Junk", SpecialFolder::Spam.whole_names()),
        Kind::Trash => ("\\Trash", SpecialFolder::Trash.whole_names()),
        Kind::Archive => ("\\Archive", &["archive"]),
    }
}

impl Namespaces {
    /// What is stored with the folder list ([`crate::folders::namespaces_json`]):
    /// the server's namespaces, or the guess when none are (not read yet, or
    /// the server has no NAMESPACE).
    pub fn from_stored(json: Option<&str>) -> Self {
        Self::or_guessed(json.and_then(|v| serde_json::from_str(v).ok()))
    }

    /// The namespaces stored for this user, or the guess.
    pub fn stored(conn: &rusqlite::Connection) -> Self {
        Self::from_stored(crate::folders::namespaces_json(conn).as_deref())
    }

    /// For [`crate::folders::set_namespaces_json`].
    pub fn to_stored(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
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

    fn list(items: &[(&str, &str)]) -> Vec<(String, String)> {
        items.iter().map(|(n, f)| (n.to_string(), f.to_string())).collect()
    }

    #[test]
    fn personal_by_the_servers_namespaces() {
        let d = dovecot();
        for f in ["INBOX", "Sent", "Shared Folders/family@example.com/INBOX", "sharedstuff", "Projects/shared"] {
            assert!(d.personal(f), "{f}");
        }
        for f in ["shared/bob@example.com", "shared/bob@example.com/Sent", "shared"] {
            assert!(!d.personal(f), "{f}");
        }
        let s = stalwart();
        assert!(s.personal("shared/bob@example.com"), "Stalwart has no shared/ namespace");
        assert!(s.personal("Shared Folders2/x"));
        for f in ["Shared Folders", "Shared Folders/family@example.com/INBOX"] {
            assert!(!s.personal(f), "{f}");
        }
    }

    #[test]
    fn a_public_namespace_under_any_prefix() {
        let ns = Namespaces {
            personal: vec![Namespace::new("INBOX.", Some("."))],
            other_users: vec![Namespace::new("user.", Some("."))],
            shared: vec![Namespace::new("Public Folders/", Some("/"))],
        };
        assert!(ns.personal("INBOX"), "INBOX beside its INBOX. namespace");
        assert!(ns.personal("INBOX.Sent"));
        assert_eq!(ns.kind_of("user.bob.Sent"), NamespaceKind::OtherUsers);
        assert_eq!(ns.kind_of("Public Folders/Sales"), NamespaceKind::Shared);
        assert_eq!(ns.tree_of("Public Folders/Sales/2026").as_deref(), Some("Public Folders"));
        assert_eq!(ns.tree_of("user.bob.Sent").as_deref(), Some("user.bob"));
        assert_eq!(ns.tree_of("INBOX.Sent"), None);
    }

    #[test]
    fn the_guess_is_the_old_prefixes() {
        let g = Namespaces::or_guessed(None);
        assert!(g.personal("INBOX"));
        assert!(!g.personal("shared/team@example.com/Sent"));
        assert!(!g.personal("Shared Folders/family@example.com/INBOX"));
    }

    #[test]
    fn stored_and_read_back() {
        let s = stalwart();
        assert_eq!(Namespaces::from_stored(Some(&s.to_stored())), s);
        assert_eq!(Namespaces::from_stored(None), Namespaces::guessed());
        assert_eq!(Namespaces::from_stored(Some("garbage")), Namespaces::guessed());
    }

    #[test]
    fn trees_of_other_users() {
        let s = stalwart();
        assert_eq!(s.tree_of("Shared Folders/family@example.com/INBOX/Sub").as_deref(), Some("Shared Folders/family@example.com"));
        assert_eq!(s.tree_of("Shared Folders"), None);
        assert_eq!(s.tree_of("INBOX"), None);
        let d = dovecot();
        assert_eq!(d.tree_of("shared/bob@example.com").as_deref(), Some("shared/bob@example.com"));
        assert_eq!(d.tree_of("shared/bob@example.com/Work").as_deref(), Some("shared/bob@example.com"));
    }

    #[test]
    fn delete_and_junk_stay_in_a_stalwart_group() {
        let s = stalwart();
        let folders = list(&[
            ("INBOX", ""),
            ("Deleted Items", "\\Trash"),
            ("Junk Mail", "\\Junk"),
            ("Shared Folders/family@example.com/Deleted Items", ""),
            ("Shared Folders/family@example.com/Drafts", ""),
            ("Shared Folders/family@example.com/INBOX", ""),
            ("Shared Folders/family@example.com/INBOX/Bills", ""),
            ("Shared Folders/family@example.com/Junk Mail", ""),
            ("Shared Folders/family@example.com/Sent Items", ""),
            ("Shared Folders/sales@example.com/INBOX", ""),
        ]);
        let inbox = "Shared Folders/family@example.com/INBOX";
        assert_eq!(s.tree_special(&folders, inbox, Kind::Trash).as_deref(), Some("Shared Folders/family@example.com/Deleted Items"));
        assert_eq!(s.tree_special(&folders, "Shared Folders/family@example.com/INBOX/Bills", Kind::Junk).as_deref(), Some("Shared Folders/family@example.com/Junk Mail"));
        assert_eq!(s.tree_special(&folders, inbox, Kind::Archive), None);
        assert_eq!(s.tree_special(&folders, "Shared Folders/sales@example.com/INBOX", Kind::Trash), None, "a group without one");
        assert_eq!(s.tree_special(&folders, "INBOX", Kind::Trash), None, "the user's own: not a tree");
        let kinds: Vec<_> = folders.iter().map(|(n, _)| s.tree_kind_of(&folders, n).map(Kind::as_str)).collect();
        assert_eq!(kinds, [None, None, None, Some("trash"), Some("drafts"), Some("inbox"), None, Some("junk"), Some("sent"), Some("inbox")]);
    }

    #[test]
    fn a_flag_wins_and_the_top_is_dovecots_inbox() {
        let d = dovecot();
        let folders = list(&[("shared/bob@example.com", ""), ("shared/bob@example.com/Trash", ""), ("shared/bob@example.com/Bin", "\\HasNoChildren,\\Trash"), ("shared/bob@example.com/Work/Trash", "")]);
        assert_eq!(d.tree_special(&folders, "shared/bob@example.com/Work", Kind::Trash).as_deref(), Some("shared/bob@example.com/Bin"));
        assert_eq!(d.tree_special(&folders, "shared/bob@example.com/Bin", Kind::Inbox).as_deref(), Some("shared/bob@example.com"));
    }
}

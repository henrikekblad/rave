//! Media in chat: rave-chat's `media` (what a media message carries, where
//! its bytes come from, the media cache), and here what needs the running
//! clients.

pub use rave_chat::media::*;

/// The user changed "Keep media": apply it now if their chat runs.
pub async fn retention_changed(user: &str) {
    let Some(c) = super::global() else { return };
    for c in c.all(user).await {
        apply(&c.client, user).await;
    }
}

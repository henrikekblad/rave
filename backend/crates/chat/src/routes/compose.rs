//! The handlers of the server's `routes::chat_compose` (sending messages and the members to mention): it registers
//! them and has their contract.

use axum::extract::Path;
use axum::response::{IntoResponse, Response};
use axum::Json;
use matrix_sdk::RoomMemberships;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::web::ChatUser;
use crate::ChatError;

use crate::chat::joined;

/// Most members listed for the mention picker.
const MAX_MEMBERS: usize = 2000;
/// Members without a name or picture in the room whose global profile is
/// asked for one, per members request, and how many at once.
const MAX_PROFILE_LOOKUPS: usize = 300;
const PROFILE_PARALLEL: usize = 8;
#[derive(Deserialize, Default)]
pub struct MembersQuery {
    /// Only members whose name or Matrix ID part matches (see [`fold`]).
    #[serde(default)]
    q: Option<String>,
}

/// Text folded for matching: lower case, common Latin diacritics dropped
/// (`Ålbin` matches `albin`) and a few look-alike letters as the letter
/// (`ɹ` → `r`), so the picker finds names however typed or styled.
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'ď' | 'đ' => 'd',
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ę' | 'ě' => 'e',
            'ì' | 'í' | 'î' | 'ï' | 'ī' => 'i',
            'ł' | 'ľ' => 'l',
            'ñ' | 'ń' | 'ň' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => 'o',
            'ř' => 'r',
            'ś' | 'š' | 'ş' => 's',
            'ť' | 'ţ' => 't',
            'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => 'u',
            'ý' | 'ÿ' | 'ʎ' => 'y',
            'ź' | 'ż' | 'ž' => 'z',
            // Look-alikes ("upside-down" nicknames).
            'ɐ' | 'ɑ' => 'a',
            'ɔ' => 'c',
            'ǝ' | 'ə' | 'ɛ' => 'e',
            'ɟ' => 'f',
            'ƃ' | 'ɡ' => 'g',
            'ɥ' => 'h',
            'ı' => 'i',
            'ɾ' => 'j',
            'ʞ' => 'k',
            'ɯ' => 'm',
            'ɹ' => 'r',
            'ʇ' => 't',
            'ʌ' => 'v',
            'ʍ' => 'w',
            c => c,
        })
        .collect()
}

/// Whether a member's name or Matrix ID local part contains the folded
/// query.
fn member_matches(q: &str, name: &str, user_id: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    let name = fold(name);
    let local = fold(user_id.trim_start_matches('@').split(':').next().unwrap_or(""));
    name.contains(q) || local.contains(q)
}

/// `GET /api/chat/rooms/{id}/members` (`?q=`): who can be mentioned. The
/// joined members come from the homeserver when the store has not loaded
/// them all (lazy loading), and again every few minutes
/// ([`crate::rooms::RoomMeta::refresh_members`]). A member whose membership has no name or picture
/// (a bridge ghost that joined before the bridge named it) is named and
/// pictured from their global profile, else named by their Matrix ID's
/// local part. `truncated`: more members matched than are listed.
pub async fn members(
    ChatUser(session): ChatUser,
    Path(id): Path<String>,
    axum::extract::Query(mq): axum::extract::Query<MembersQuery>,
) -> Result<Response, ChatError> {
    use futures::StreamExt;
    let (c, room) = joined(&session.user_hash, &id).await?;
    c.meta.refresh_members(&room);
    let list = crate::timing::homeserver("members", room.members(RoomMemberships::JOIN)).await.map_err(|e| ChatError::InternalError(format!("members: {e}")))?;
    let bots = c.meta.bots_of(&room).await;
    let q = fold(mq.q.as_deref().unwrap_or("").trim().trim_start_matches('@'));
    let candidates: Vec<_> = list.iter().filter(|m| {
        let uid = m.user_id().as_str();
        !c.meta.is_own(uid) && !bots.iter().any(|b| b == uid)
    }).collect();
    // Members without a name or picture in the room: their global profiles,
    // a few at a time and at most so many per request (remembered).
    let lacking: Vec<_> = candidates
        .iter()
        .filter(|m| m.display_name().is_none_or(|n| n.trim().is_empty()) || m.avatar_url().is_none())
        .take(MAX_PROFILE_LOOKUPS)
        .map(|m| m.user_id().to_owned())
        .collect();
    let profiles: std::collections::HashMap<_, _> = crate::timing::phase("profiles", futures::stream::iter(lacking)
        .map(|uid| {
            let c = c.clone();
            async move {
                let p = c.meta.global_profile(&uid).await;
                (uid, p)
            }
        })
        .buffer_unordered(PROFILE_PARALLEL)
        .collect::<std::collections::HashMap<_, _>>())
        .await;
    let mut out = Vec::new();
    let mut truncated = false;
    for m in candidates {
        let uid = m.user_id().as_str();
        let profile = profiles.get(m.user_id()).cloned().flatten();
        let name = match m.display_name().filter(|n| !n.trim().is_empty()) {
            Some(n) => c.meta.contact_name(n.to_string(), Some(uid)).await,
            None => match profile.as_ref().and_then(|p| p.0.clone()) {
                Some(n) => c.meta.contact_name(n, Some(uid)).await,
                None => m.user_id().localpart().to_string(),
            },
        };
        if !member_matches(&q, &name, uid) {
            continue;
        }
        if out.len() >= MAX_MEMBERS {
            truncated = true;
            break;
        }
        let avatar = match m.avatar_url() {
            Some(u) => c.meta.avatar_url(u.as_str()),
            None => profile.and_then(|p| p.1).and_then(|u| c.meta.avatar_url(&u)),
        };
        out.push((name, uid.to_string(), avatar));
    }
    out.sort_by_key(|(n, _, _)| fold(n));
    let members: Vec<Value> = out.into_iter().map(|(name, user_id, avatar)| json!({ "user_id": user_id, "name": name, "avatar": avatar })).collect();
    Ok(Json(json!({ "members": members, "truncated": truncated })).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn member_search_folds() {
        assert_eq!(fold("Ålbin Øster"), "albin oster");
        assert_eq!(fold("ɹomes [-]"), "romes [-]");
        assert!(member_matches("albin", "Älbin Svensson", "@slack_u1:example.com"));
        assert!(member_matches("svens", "Albin Svensson", "@x:example.com"));
        assert!(member_matches("u1", "Albin", "@slack_u1:example.com"));
        assert!(!member_matches("anna", "Albin", "@slack_u1:example.com"));
        assert!(!member_matches("example", "Albin", "@slack_u1:example.com"));
        assert!(member_matches("", "Albin", "@a:example.com"));
    }
}

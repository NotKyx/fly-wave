//! What Spotify tells the listener: somebody joined their Blend, or followed
//! them. The same list as in its own app.
use crate::{
    catalog::{ImageSet, ImageSource},
    friends::unix_ms,
    ApiClient, SpotifyError,
};
use serde_json::{json, Value};

const BASE: &str = "https://spclient.wg.spotify.com/gander/v2";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notice {
    pub id: String,
    pub title: String,
    /// Not seen yet, here or in another app.
    pub new: bool,
    pub at_ms: Option<u64>,
    /// What it is about.
    pub uri: Option<String>,
    /// A cover, and whoever did something.
    pub cover: Option<String>,
    pub face: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Notices {
    pub all: Vec<Notice>,
    /// Tells Spotify up to where they were seen.
    pub cursor: Option<String>,
}

pub fn picture(url: &str) -> ImageSet {
    ImageSet { sources: vec![ImageSource { url: url.into(), width: None, height: None }] }
}

/// `None` when the reply is something else, which is not the same as no notices.
fn parse(v: &Value) -> Option<Notices> {
    let text = |v: &Value| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
    let image = |v: &Value| text(&v["imageUrl"]).filter(|u| u.starts_with("https://"));
    let list = match v.get("notifications") {
        Some(list) => list.as_array()?.as_slice(),
        // An empty list is left out.
        None if v.is_object() && v.get("error").is_none() => &[],
        None => return None,
    };
    let one = |n: &Value| {
        let both = &n["userAndEntityImage"];
        Some(Notice {
            id: text(&n["id"])?,
            title: text(&n["title"])?,
            new: n["isNew"] == true,
            at_ms: n["createdTimestamp"].as_str().and_then(unix_ms),
            uri: text(&n["action"]["uri"]).map(|u| u.replace(":internal:podcast:", ":")),
            cover: image(&n["entityImage"]).or_else(|| image(&both["entityImage"])),
            face: image(&both["userImage"]).or_else(|| image(&n["multiUserImage"]["userImages"][0])),
        })
    };
    Some(Notices { all: list.iter().filter_map(one).collect(), cursor: text(&v["latestCursor"]) })
}

pub async fn load_notices(api: &ApiClient) -> Result<Notices, SpotifyError> {
    let locale = crate::client::language();
    let v = api.get_json(&format!("{BASE}/GetNotifications?locale={locale}&limit=20")).await?;
    parse(&v).ok_or_else(|| SpotifyError::Status { status: 200, body: "no notices in the reply".into() })
}

/// They were seen, also for Spotify's own apps.
pub async fn seen(api: &ApiClient, cursor: &str) -> Result<(), SpotifyError> {
    let body = serde_json::to_vec(&json!({ "cursor": cursor }))?;
    let headers = [("Content-Type", "application/json"), ("Accept", "application/json")];
    api.post_bytes_with_headers(&format!("{BASE}/ResetLatestCursor"), body, &headers).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notice_says_who_and_what() {
        let v = json!({ "latestCursor": "c", "notifications": [
            { "id": "1", "title": " Ana joined ", "isNew": true, "createdTimestamp": "2026-12-30T20:15:00.123Z",
              "action": { "uri": "spotify:playlist:p" },
              "userAndEntityImage": { "entityImage": { "imageUrl": "https://i/p" }, "userImage": { "imageUrl": "https://i/ana", "userDisplayName": "Ana" } } },
            { "id": "2", "title": "Beto follows you", "multiUserImage": { "userImages": [{ "imageUrl": "https://i/b" }] } },
            { "id": "3", "title": "" }
        ] });
        let n = parse(&v).unwrap();
        assert_eq!((n.all.len(), n.cursor.as_deref()), (2, Some("c")));
        let first = &n.all[0];
        assert_eq!((first.title.as_str(), first.new, first.uri.as_deref()), ("Ana joined", true, Some("spotify:playlist:p")));
        assert_eq!((first.cover.as_deref(), first.face.as_deref()), (Some("https://i/p"), Some("https://i/ana")));
        assert_eq!(first.at_ms, unix_ms("2026-12-30T20:15:00.123Z"));
        assert!(!n.all[1].new && n.all[1].at_ms.is_none() && n.all[1].face.as_deref() == Some("https://i/b"));
        assert!(parse(&json!({})).unwrap().all.is_empty());
        assert!(parse(&json!({ "error": {} })).is_none() && parse(&json!(null)).is_none());
    }
}

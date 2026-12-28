//! Smart Shuffle: the songs Spotify would add to a playlist. Only read here;
//! the app puts them between the songs that come next.
use crate::client::ApiClient;
use crate::error::SpotifyError;
use flywave_proto::endpoints::{PATH_PLAYLIST_V2, SPCLIENT_BASE};
use serde_json::Value;

/// What Spotify calls them, in the list and in what a player says of a song.
pub const RECOMMENDED: &str = "enhanced_recommendation";

/// None when Spotify has nothing to add, as with its own playlists.
pub async fn load_smart(api: &ApiClient, playlist: &str) -> Result<Vec<String>, SpotifyError> {
    let id = playlist.strip_prefix("spotify:playlist:").unwrap_or(playlist);
    let url = format!("{SPCLIENT_BASE}{PATH_PLAYLIST_V2}{id}?format=json");
    let headers = [("Accept", "application/json"), ("spotify-apply-lenses", "enhance")];
    Ok(recommended(&serde_json::from_slice(&api.get_with_headers(&url, &headers).await?)?))
}

fn recommended(list: &Value) -> Vec<String> {
    let items = list["contents"]["items"].as_array().into_iter().flatten();
    items
        .filter(|item| {
            let marks = item["attributes"]["formatAttributes"].as_array();
            marks.into_iter().flatten().any(|a| a["key"] == "provider" && a["value"] == RECOMMENDED)
        })
        .filter_map(|item| item["uri"].as_str())
        .filter(|uri| uri.starts_with("spotify:track:"))
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_what_spotify_adds_is_taken() {
        let item = |uri: &str, provider: &str| {
            json!({"uri": uri, "attributes": {"formatAttributes": [
                {"key": "decision_id", "value": "x"}, {"key": "provider", "value": provider}]}})
        };
        let list = json!({"contents": {"items": [
            {"uri": "spotify:track:own"}, item("spotify:track:other", "context"),
            item("spotify:track:new", RECOMMENDED), item("spotify:episode:new", RECOMMENDED),
        ]}});
        assert_eq!(recommended(&list), ["spotify:track:new"]);
        assert!(recommended(&json!({})).is_empty());
    }
}

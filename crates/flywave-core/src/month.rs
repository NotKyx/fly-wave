//! What the listener played most lately, as Spotify itself counts it.
use crate::{
    catalog::{parse_card, parse_track, Card, Track},
    Pathfinder, SpotifyError,
};
use serde_json::Value;

/// As many as make a list worth playing.
const MOST: u64 = 50;

/// The first of each is the one that was played most.
#[derive(Clone, Debug, Default)]
pub struct Month {
    pub artists: Vec<Card>,
    pub songs: Vec<Track>,
}

/// `None` when the reply has no such lists, which is not the same as empty ones.
fn parse_month(v: &Value) -> Option<Month> {
    let me = v.pointer("/data/me/profile").filter(|p| p.is_object())?;
    let items = |list: &str| {
        let all = me.get(list)?.get("items")?.as_array()?;
        Some(all.iter().filter_map(|i| i.get("data")).collect::<Vec<_>>())
    };
    let (artists, songs) = (items("topArtists"), items("topTracks"));
    if artists.is_none() && songs.is_none() {
        return None;
    }
    let is = |v: &Value, name: &str| v.get("__typename").and_then(Value::as_str) == Some(name);
    Some(Month {
        artists: artists
            .into_iter()
            .flatten()
            .filter(|a| is(a, "Artist"))
            .filter_map(parse_card)
            .collect(),
        songs: songs
            .into_iter()
            .flatten()
            .filter(|t| is(t, "Track"))
            .map(|t| parse_track(t, ""))
            .filter(|t| t.uri.starts_with("spotify:track:"))
            .collect(),
    })
}

pub async fn load_month(pf: &Pathfinder) -> Result<Month, SpotifyError> {
    parse_month(&pf.top_content(MOST).await?).ok_or_else(|| SpotifyError::Status {
        status: 0,
        body: "no top content in the reply".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_month_keeps_its_order() {
        let artist = |n: &str| {
            json!({"data": {
                "__typename": "Artist", "uri": format!("spotify:artist:{n}"), "profile": {"name": n},
                "visuals": {"avatarImage": {"sources": [{"url": format!("https://i/{n}")}]}}
            }})
        };
        let song = |n: &str| {
            json!({"data": {
                "__typename": "Track", "uri": format!("spotify:track:{n}"), "name": n,
                "duration": {"totalMilliseconds": 1000},
                "artists": {"items": [{"uri": "spotify:artist:a", "profile": {"name": "a"}}]},
                "albumOfTrack": {"uri": "spotify:album:x", "name": "x", "coverArt": {"sources": [{"url": "https://i/x"}]}}
            }})
        };
        let gone = json!({"data": {"__typename": "NotFound"}});
        let reply = |artists: Value, songs: Value| json!({"data": {"me": {"profile": {"topArtists": artists, "topTracks": songs}}}});
        let month = parse_month(&reply(
            json!({"items": [artist("a"), gone, artist("b")]}),
            json!({"items": [song("s"), gone, song("t")]}),
        ))
        .unwrap();
        let names: Vec<_> = month.artists.iter().map(|a| a.title.as_str()).collect();
        assert_eq!(names, ["a", "b"]);
        assert!(month.artists[0].round && month.artists[0].art.sources[0].url == "https://i/a");
        let songs: Vec<_> = month.songs.iter().map(|t| (t.uri.as_str(), t.artist_names.as_str())).collect();
        assert_eq!(songs, [("spotify:track:s", "a"), ("spotify:track:t", "a")]);
        assert_eq!(month.songs[0].art.sources[0].url, "https://i/x");
        // One of them may be missing, and a month may be empty.
        let half = parse_month(&reply(json!({"items": []}), Value::Null)).unwrap();
        assert!(half.artists.is_empty() && half.songs.is_empty());
        assert!(parse_month(&reply(Value::Null, Value::Null)).is_none());
        assert!(parse_month(&json!({"data": {"me": null}})).is_none());
    }
}

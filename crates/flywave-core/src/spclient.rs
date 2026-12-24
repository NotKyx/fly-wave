use crate::client::ApiClient;
use crate::error::SpotifyError;
use crate::proto::{field_bytes, field_string, field_varint, first_bytes, parse_fields};
use serde_json::Value;
use flywave_proto::endpoints::*;
use flywave_proto::DESKTOP_VERSION;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const CLIENT_ID: &str = "65b708073fc0480ea92a077233ca87bd";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum AudioQuality {
    #[default]
    Auto = 0,
    High = 1,
    Normal = 2,
    Low = 3,
}

impl AudioQuality {
    pub const ALL: [Self; 4] = [Self::Auto, Self::High, Self::Normal, Self::Low];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or(Self::Auto)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::High => "High 320 kbps",
            Self::Normal => "Normal 160 kbps",
            Self::Low => "Low 96 kbps",
        }
    }
}

static AUDIO_QUALITY: AtomicU8 = AtomicU8::new(AudioQuality::Auto as u8);

pub fn audio_quality() -> AudioQuality {
    AudioQuality::from_index(AUDIO_QUALITY.load(Ordering::Relaxed) as usize)
}

pub fn set_audio_quality(quality: AudioQuality) {
    AUDIO_QUALITY.store(quality as u8, Ordering::Relaxed);
}

/// Resolved autoplay continuation for a playback context.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AutoplayContext {
    /// Context URI returned by context-resolve (playlist or station, may have query).
    pub uri: String,
    pub title: String,
    pub tracks: Vec<String>,
}

#[derive(Clone)]
pub struct SpClient {
    api: ApiClient,
}


// These caches are process-wide so the playback engine and background
// prefetch/autoplay workers share learned format hints, Client-Tokens,
// rate-limit cooldowns and pre-fetched audio even though each worker owns its
// own reqwest pool and tokio runtime.
fn shared_client_token() -> &'static Mutex<Option<(String, Instant)>> {
    static CACHE: OnceLock<Mutex<Option<(String, Instant)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

impl SpClient {
    pub fn new(api: ApiClient) -> Self {
        Self { api }
    }

    pub fn api(&self) -> &ApiClient {
        &self.api
    }

    /// `[verified]` GET /playlist/v2/playlist/{id}?format=json
    pub async fn playlist_v2_json(&self, playlist_id: &str) -> Result<Value, SpotifyError> {
        let id = playlist_id
            .strip_prefix("spotify:playlist:")
            .unwrap_or(playlist_id);
        let url = format!("{SPCLIENT_BASE}{PATH_PLAYLIST_V2}{id}?format=json");
        self.api.get_json(&url).await
    }

    /// `[verified]` GET /playlist/v2/user/{username}/rootlist?format=json
    pub async fn rootlist_v2_json(&self, username: &str) -> Result<Value, SpotifyError> {
        let encoded = encode_segment(username);
        let url = format!("{SPCLIENT_BASE}{PATH_ROOTLIST_V2}{encoded}/rootlist?format=json");
        self.api.get_json(&url).await
    }

    /// `[verified]` POST /playlist/v2/user/{username}/rootlist/changes
    pub async fn rootlist_changes_json(
        &self,
        username: &str,
        body: &Value,
    ) -> Result<Value, SpotifyError> {
        let encoded = encode_segment(username);
        let url =
            format!("{SPCLIENT_BASE}{PATH_ROOTLIST_V2}{encoded}{PATH_ROOTLIST_CHANGES}");
        self.api.post_json(&url, body).await
    }

    /// `[verified]` POST /playlist/v2/playlist -> `{uri, revision}`.
    pub async fn create_playlist_json(&self, body: &Value) -> Result<Value, SpotifyError> {
        let url = format!("{SPCLIENT_BASE}{PATH_PLAYLIST_CREATE}");
        self.api.post_json(&url, body).await
    }

    /// `[verified]` POST /playlist/v2/playlist/{id}/changes.
    pub async fn playlist_changes_json(
        &self,
        playlist_uri: &str,
        body: &Value,
    ) -> Result<Value, SpotifyError> {
        let id = playlist_uri
            .strip_prefix("spotify:playlist:")
            .unwrap_or(playlist_uri);
        let url = format!("{SPCLIENT_BASE}{PATH_PLAYLIST_V2}{}{PATH_PLAYLIST_CHANGES}", encode_segment(id));
        self.api.post_json(&url, body).await
    }

    /// `[verified]` POST /context-resolve/v1/autoplay with protobuf
    /// `AutoplayContextRequest{context_uri=1, recent_track_uri=2}` -> JSON.
    pub async fn autoplay_context(
        &self,
        context_uri: &str,
        recent_track_uri: &str,
    ) -> Result<AutoplayContext, SpotifyError> {
        let mut body = Vec::new();
        field_string(&mut body, 1, context_uri);
        field_string(&mut body, 2, recent_track_uri);
        let url = format!("{SPCLIENT_BASE}{PATH_CONTEXT_RESOLVE_AUTOPLAY}");
        let raw = self
            .api
            .post_bytes_with_headers(
                &url,
                body,
                &[
                    ("Content-Type", "application/x-protobuf"),
                    ("Accept", "application/json"),
                    ("App-Platform", "Win32"),
                ],
            )
            .await?;
        parse_autoplay_context(&raw)
    }

    /// `[verified]` GET /identity/v3/user/username/{username} -> protobuf bytes.
    pub async fn user_profile_proto(&self, username: &str) -> Result<Vec<u8>, SpotifyError> {
        let url = format!("{SPCLIENT_BASE}{PATH_IDENTITY_USER_USERNAME}{username}");
        self.api
            .get_bytes(&url, "application/protobuf")
            .await
    }

    /// `[verified]` GET /user-profile-view/v3/profile/{username}?playlist_limit=...
    /// -> protobuf profile (name, avatar, counts, follow state, playlists).
    pub async fn profile_view_proto(
        &self,
        username: &str,
        playlists: u32,
        artists: u32,
        episodes: u32,
    ) -> Result<Vec<u8>, SpotifyError> {
        let url = format!(
            "{SPCLIENT_BASE}{PATH_USER_PROFILE_V3}{}?playlist_limit={playlists}&artist_limit={artists}&episode_limit={episodes}",
            encode_segment(username)
        );
        self.api
            .get_bytes(&url, "application/x-protobuf")
            .await
    }

    /// `[verified]` GET /user-profile-view/v3/profile/{username}/followers -> protobuf people list.
    pub async fn profile_followers_proto(&self, username: &str) -> Result<Vec<u8>, SpotifyError> {
        let url = format!(
            "{SPCLIENT_BASE}{PATH_USER_PROFILE_V3}{}/followers",
            encode_segment(username)
        );
        self.api
            .get_bytes(&url, "application/x-protobuf")
            .await
    }

    /// `[verified]` GET /user-profile-view/v3/profile/{username}/following -> protobuf list (artists/users).
    pub async fn profile_following_proto(&self, username: &str) -> Result<Vec<u8>, SpotifyError> {
        let url = format!(
            "{SPCLIENT_BASE}{PATH_USER_PROFILE_V3}{}/following",
            encode_segment(username)
        );
        self.api
            .get_bytes(&url, "application/x-protobuf")
            .await
    }

    /// Request a spclient Client-Token from clienttoken.spotify.com.
    pub async fn fetch_client_token(&self) -> Result<String, SpotifyError> {
        let device_id = crate::user_data::stable_device_id();

        let mut win = Vec::new();
        field_varint(&mut win, 1, 10);
        field_varint(&mut win, 3, 22631);
        field_varint(&mut win, 4, 2);
        field_varint(&mut win, 6, 9);
        field_varint(&mut win, 7, 34404);
        field_varint(&mut win, 8, 34404);
        field_varint(&mut win, 10, 1);

        let mut inner = Vec::new();
        field_bytes(&mut inner, 4, &win);
        let mut conn = Vec::new();
        field_bytes(&mut conn, 1, &inner);
        field_string(&mut conn, 2, &device_id);

        let mut client_data = Vec::new();
        field_string(&mut client_data, 1, DESKTOP_VERSION);
        field_string(&mut client_data, 2, CLIENT_ID);
        field_bytes(&mut client_data, 3, &conn);

        let mut req = Vec::new();
        field_varint(&mut req, 1, 1);
        field_bytes(&mut req, 2, &client_data);

        let url = "https://clienttoken.spotify.com/v1/clienttoken";
        let resp = self
            .api
            .post_bytes_with_headers(
                url,
                req,
                &[
                    ("Content-Type", "application/x-protobuf"),
                    ("Accept", "application/x-protobuf"),
                ],
            )
            .await?;
        let outer = parse_fields(&resp)?;
        let granted = first_bytes(&outer, 2).ok_or_else(|| SpotifyError::Status {
            status: 200,
            body: "clienttoken: no granted field".into(),
        })?;
        let fields = parse_fields(granted)?;
        let token = first_bytes(&fields, 1)
            .ok_or_else(|| SpotifyError::Status {
                status: 200,
                body: "clienttoken: no token field".into(),
            })
            .and_then(|b| {
                String::from_utf8(b.to_vec()).map_err(|_| SpotifyError::Status {
                    status: 200,
                    body: "clienttoken: token not utf8".into(),
                })
            })?;
        if token.is_empty() {
            return Err(SpotifyError::Status {
                status: 200,
                body: "clienttoken: empty token".into(),
            });
        }
        Ok(token)
    }

    /// Cached Client-Token lookup (valid for hours; refreshed on 401).
    pub async fn client_token_cached(&self) -> Result<String, SpotifyError> {
        if let Ok(guard) = shared_client_token().lock() {
            if let Some((token, at)) = guard.as_ref() {
                if at.elapsed() < Duration::from_secs(6 * 3600) {
                    return Ok(token.clone());
                }
            }
        }
        let token = self.fetch_client_token().await?;
        if let Ok(mut guard) = shared_client_token().lock() {
            *guard = Some((token.clone(), Instant::now()));
        }
        Ok(token)
    }

    /// Official track relinking. Returns the playable audio track URI when
    /// Spotify maps a track to another edition (e.g. explicit -> clean), or
    /// provides a separate video version alongside the audio track.
    pub async fn resolved_track_uri(&self, uri: &str) -> Option<String> {
        if !uri.starts_with("spotify:track:") {
            return None;
        }
        let url = format!(
            "{SPCLIENT_BASE}{PATH_TRACK_PLAYBACK_MEDIA}{}?manifestFileFormat=file_ids_mp3",
            encode_segment(uri)
        );
        let v = self.api.get_json(&url).await.ok()?;
        playback_audio_uri(&v, uri)
    }
}

/// Picks the audio track from a track-playback media response. Video versions
/// (music videos) sit next to the audio track with `track_type: "VIDEO"` and
/// must never be selected for playback; their audio can have extra intro/outro.
fn playback_audio_uri(v: &Value, uri: &str) -> Option<String> {
    let media = v.get("media")?.as_object()?;
    // Not every video says that it is one, but the song it belongs to does.
    let videos: Vec<&str> = media
        .values()
        .filter_map(|entry| entry.get("video_version_uri")?.as_str())
        .collect();
    let mut audio = None;
    let mut fallback = None;
    for (key, entry) in media {
        let item = entry.get("item").unwrap_or(entry);
        let kind = item.get("track_type").and_then(Value::as_str).unwrap_or("");
        if kind == "VIDEO" {
            continue;
        }
        let resolved = item
            .pointer("/metadata/uri")
            .and_then(Value::as_str)
            .filter(|u| !u.is_empty())
            .unwrap_or(key.as_str());
        if videos.contains(&key.as_str()) || videos.contains(&resolved) {
            continue;
        }
        if kind == "AUDIO" {
            if resolved == uri {
                return None;
            }
            audio.get_or_insert(resolved);
        } else if fallback.is_none() || resolved == uri {
            fallback = Some(resolved);
        }
    }
    audio.or(fallback).filter(|r| *r != uri).map(str::to_string)
}

/// Parses the JSON returned by `/context-resolve/v1/autoplay`.
pub fn parse_autoplay_context(raw: &[u8]) -> Result<AutoplayContext, SpotifyError> {
    let v: Value = serde_json::from_slice(raw)?;
    let uri = v
        .get("uri")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let title = v
        .pointer("/metadata/context_description")
        .and_then(Value::as_str)
        .or_else(|| {
            v.pointer("/metadata/context_long_description")
                .and_then(Value::as_str)
        })
        .unwrap_or("")
        .to_string();
    let mut tracks = Vec::new();
    if let Some(pages) = v.get("pages").and_then(Value::as_array) {
        for page in pages {
            let Some(items) = page.get("tracks").and_then(Value::as_array) else {
                continue;
            };
            for item in items {
                let Some(t) = item.get("uri").and_then(Value::as_str) else {
                    continue;
                };
                if t.starts_with("spotify:track:") && !tracks.iter().any(|u| u == t) {
                    tracks.push(t.to_string());
                }
            }
        }
    }
    if tracks.is_empty() {
        return Err(SpotifyError::Status {
            status: 200,
            body: "autoplay context returned no tracks".into(),
        });
    }
    Ok(AutoplayContext { uri, title, tracks })
}

fn encode_segment(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_autoplay_context_tracks_in_order() {
        let raw = br#"{
            "uri": "spotify:playlist:pl?prev_uris=t0&autoplay=true",
            "metadata": {"context_description": "Autoplay Mix"},
            "pages": [
                {"tracks": [
                    {"uri": "spotify:track:t1"},
                    {"uri": "spotify:episode:e1"},
                    {"uri": "spotify:track:t2"},
                    {"uri": "spotify:track:t1"}
                ]},
                {"tracks": [{"uri": "spotify:track:t3"}]}
            ]
        }"#;
        let ctx = parse_autoplay_context(raw).expect("autoplay");
        assert_eq!(ctx.uri, "spotify:playlist:pl?prev_uris=t0&autoplay=true");
        assert_eq!(ctx.title, "Autoplay Mix");
        assert_eq!(
            ctx.tracks,
            vec!["spotify:track:t1", "spotify:track:t2", "spotify:track:t3"]
        );
    }

    #[test]
    fn a_music_video_without_a_type_is_not_played() {
        // Known by its key in one entry and by its own address in another.
        let v = serde_json::json!({
            "media": {
                "spotify:track:a": {"item": {"metadata": {"uri": "spotify:track:clip"}}},
                "spotify:track:b": {"item": {"metadata": {"uri": "spotify:track:a"}}},
                "spotify:track:song": {"video_version_uri": "spotify:track:a"}
            }
        });
        assert_eq!(
            playback_audio_uri(&v, "spotify:track:asked").as_deref(),
            Some("spotify:track:song")
        );
    }

    #[test]
    fn the_song_asked_for_is_kept_when_it_can_play() {
        let audio = |uri: &str| serde_json::json!({"item": {"track_type": "AUDIO", "metadata": {"uri": uri}}});
        let v = serde_json::json!({
            "media": {
                "spotify:track:other": audio("spotify:track:other"),
                "spotify:track:song": audio("spotify:track:song")
            }
        });
        assert_eq!(playback_audio_uri(&v, "spotify:track:song"), None);
        assert_eq!(playback_audio_uri(&v, "spotify:track:other"), None);
        // Another edition only when this one is not there.
        assert_eq!(
            playback_audio_uri(&v, "spotify:track:gone").as_deref(),
            Some("spotify:track:other")
        );
    }

    #[test]
    fn rejects_empty_autoplay_context() {
        let raw = br#"{"uri": "spotify:station:track:x", "pages": [{"tracks": []}]}"#;
        assert!(parse_autoplay_context(raw).is_err());
    }

    #[test]
    fn playback_media_prefers_audio_over_video_version() {
        let v = serde_json::json!({
            "media": {
                "spotify:track:video": {
                    "item": {
                        "track_type": "VIDEO",
                        "metadata": {"uri": "spotify:track:video"}
                    },
                    "video_version_uri": null
                },
                "spotify:track:audio": {
                    "item": {
                        "track_type": "AUDIO",
                        "metadata": {"uri": "spotify:track:audio"}
                    },
                    "video_version_uri": "spotify:track:video"
                }
            }
        });
        assert_eq!(playback_audio_uri(&v, "spotify:track:audio"), None);
        assert_eq!(
            playback_audio_uri(&v, "spotify:track:relinked"),
            Some("spotify:track:audio".into())
        );
        let video_only = serde_json::json!({
            "media": {
                "spotify:track:video": {
                    "item": {
                        "track_type": "VIDEO",
                        "metadata": {"uri": "spotify:track:video"}
                    }
                }
            }
        });
        assert_eq!(playback_audio_uri(&video_only, "spotify:track:video"), None);
    }

}

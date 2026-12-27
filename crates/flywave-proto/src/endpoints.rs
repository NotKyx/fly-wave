//! Endpoint inventory extracted from Spotify.dll strings / xpui JS.
//! Verified live on 2026-12-19 where marked `[verified]`.

pub const SPCLIENT_BASE: &str = "https://spclient.wg.spotify.com";
pub const API_PARTNER_BASE: &str = "https://api-partner.spotify.com";

/// `[verified]` GET with Bearer token -> JSON playlist metadata + item URIs.
pub const PATH_PLAYLIST_V2: &str = "/playlist/v2/playlist/";
/// `[verified]` GET with Bearer token -> JSON rootlist (user's saved playlists/folders).
pub const PATH_ROOTLIST_V2: &str = "/playlist/v2/user/";
/// `[verified]` POST ListChanges JSON -> creates a playlist, returns `{uri, revision}`.
pub const PATH_PLAYLIST_CREATE: &str = "/playlist/v2/playlist";
/// `[verified]` POST ListChanges JSON -> rootlist add/remove/move/update.
pub const PATH_ROOTLIST_CHANGES: &str = "/rootlist/changes";
/// `[verified]` POST ListChanges JSON -> playlist metadata/attribute changes.
pub const PATH_PLAYLIST_CHANGES: &str = "/changes";
/// `[verified]` spclient `/user-profile-view/v3` profile/followers/following.
pub const PATH_USER_PROFILE_V3: &str = "/user-profile-view/v3/profile/";
/// `[verified]` POST persisted GraphQL query with Bearer token.
pub const PATH_PATHFINDER_V2_QUERY: &str = "/pathfinder/v2/query";
/// `[verified]` POST protobuf `AutoplayContextRequest{context_uri,recent_track_uri}`
/// -> JSON autoplay context (`uri`, `metadata`, `pages[].tracks[].uri`).
pub const PATH_CONTEXT_RESOLVE_AUTOPLAY: &str = "/context-resolve/v1/autoplay";

/// POST protobuf or JSON, followed by the method: `GetSettings`,
/// `WriteUserSettingValue` or `WriteDeviceValue`. Read from Soloist's own `playback-settings.proto`.
pub const PATH_PLAYBACK_SETTINGS: &str =
    "/playback-settings/spotify.playbacksettings.PlaybackSettingsService/";

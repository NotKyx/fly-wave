//! Server-side account actions: library/likes, follows, playlists and rootlist.
//!
//! Uses web-player persisted GraphQL mutations (`addToLibrary`,
//! `removeFromLibrary`, `addToPlaylist`, `removeFromPlaylist`,
//! `moveItemsInPlaylist`, `followUsers`, ...) and the spclient
//! `playlist/v2` ListChanges JSON endpoints (create playlist, rootlist
//! add/remove/move, playlist metadata updates). All functions work with the
//! normal desktop or device bearer token; no Partner API / official app is
//! involved.

use crate::catalog::{image_set_from_sources, ImageSet};
use crate::client::ApiClient;
use crate::error::SpotifyError;
use crate::pathfinder::Pathfinder;
use crate::spclient::SpClient;
use serde_json::{json, Map, Value};
use std::time::{SystemTime, UNIX_EPOCH};

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

async fn web(api: &ApiClient, operation: &str, variables: Value) -> Result<Value, SpotifyError> {
    Pathfinder::new(api.clone())
        .web(operation, variables)
        .await
}

// ---------------------------------------------------------------------------
// Profile

#[derive(Clone, Debug, Default)]
pub struct UserProfile {
    pub uri: String,
    pub username: String,
    pub display_name: String,
    pub account_id: Option<String>,
    pub avatar: ImageSet,
    pub avatar_color: Option<u32>,
}

/// Plan and market, without persisting or returning unrelated account fields.
pub async fn account_summary(api: &ApiClient) -> Result<(String, String), SpotifyError> {
    let response = web(api, "accountAttributes", json!({})).await?;
    let account = &response["data"]["me"]["account"];
    Ok((
        account["product"].as_str().unwrap_or_default().into(),
        account["country"].as_str().unwrap_or_default().into(),
    ))
}

pub async fn load_profile(api: &ApiClient) -> Result<UserProfile, SpotifyError> {
    let v = web(api, "profileAttributes", json!({})).await?;
    let p = v
        .pointer("/data/me/profile")
        .filter(|p| !p.is_null())
        .ok_or_else(|| SpotifyError::Status {
            status: 200,
            body: "profileAttributes returned no profile".into(),
        })?;
    let mut profile = UserProfile {
        uri: p.get("uri").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        username: p
            .get("username")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        display_name: p.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        account_id: p
            .get("accountId")
            .and_then(|x| x.as_str())
            .map(|s| s.to_string()),
        ..Default::default()
    };
    if let Some(avatar) = p.get("avatar") {
        profile.avatar = image_set_from_sources(avatar);
    }
    profile.avatar_color = p
        .get("avatarBackgroundColor")
        .and_then(|x| x.as_u64())
        .map(|x| x as u32);
    Ok(profile)
}

// ---------------------------------------------------------------------------
// Library items (tracks, albums, artists, shows, episodes, ...)

/// Checks `areEntitiesInLibrary` for every URI. Returns `(uri, saved)` in the
/// same order as the input.
pub async fn are_in_library(
    api: &ApiClient,
    uris: &[String],
) -> Result<Vec<(String, bool)>, SpotifyError> {
    if uris.is_empty() {
        return Ok(Vec::new());
    }
    let v = web(api, "areEntitiesInLibrary", json!({ "uris": uris })).await?;
    let lookups = v
        .pointer("/data/lookup")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::with_capacity(uris.len());
    for (i, uri) in uris.iter().enumerate() {
        let saved = lookups
            .get(i)
            .and_then(|l| l.pointer("/data/saved"))
            .and_then(|s| s.as_bool())
            .unwrap_or(false);
        out.push((uri.clone(), saved));
    }
    Ok(out)
}

/// Adds tracks/albums/artists/shows/episodes to the account library
/// (`addToLibrary`). For tracks this is the real server-side Like.
pub async fn add_to_library(
    api: &ApiClient,
    uris: &[String],
    interaction_id: Option<&str>,
) -> Result<(), SpotifyError> {
    if uris.is_empty() {
        return Ok(());
    }
    let interaction = match interaction_id {
        Some(id) => json!(id),
        None => Value::Null,
    };
    web(
        api,
        "addToLibrary",
        json!({ "libraryItemUris": uris, "interactionId": interaction }),
    )
    .await?;
    Ok(())
}

/// Removes tracks/albums/artists/shows/episodes from the account library
/// (`removeFromLibrary`). For tracks this is the real server-side Unlike.
pub async fn remove_from_library(
    api: &ApiClient,
    uris: &[String],
) -> Result<(), SpotifyError> {
    if uris.is_empty() {
        return Ok(());
    }
    web(
        api,
        "removeFromLibrary",
        json!({ "libraryItemUris": uris }),
    )
    .await?;
    Ok(())
}

pub async fn like_tracks(api: &ApiClient, uris: &[String]) -> Result<(), SpotifyError> {
    add_to_library(api, uris, None).await
}

pub async fn unlike_tracks(api: &ApiClient, uris: &[String]) -> Result<(), SpotifyError> {
    remove_from_library(api, uris).await
}

pub async fn pin_library_item(api: &ApiClient, uri: &str) -> Result<(), SpotifyError> {
    web(api, "pinLibraryItem", json!({ "pinnableItemUri": uri })).await?;
    Ok(())
}

pub async fn unpin_library_item(api: &ApiClient, uri: &str) -> Result<(), SpotifyError> {
    web(api, "unpinLibraryItem", json!({ "pinnableItemUri": uri })).await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Following users

fn normalize_username(s: &str) -> &str {
    s.strip_prefix("spotify:user:").unwrap_or(s)
}

pub async fn is_following_users(
    api: &ApiClient,
    uris: &[String],
) -> Result<Vec<(String, bool)>, SpotifyError> {
    if uris.is_empty() {
        return Ok(Vec::new());
    }
    let v = web(api, "isFollowingUsers", json!({ "uris": uris })).await?;
    let users = v
        .pointer("/data/users")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::with_capacity(users.len());
    for u in users {
        let uri = u.get("uri").and_then(|x| x.as_str()).unwrap_or("").to_string();
        let following = u.get("following").and_then(|x| x.as_bool()).unwrap_or(false);
        if !uri.is_empty() {
            out.push((uri, following));
        }
    }
    Ok(out)
}

pub async fn follow_users(
    api: &ApiClient,
    usernames: &[String],
) -> Result<(), SpotifyError> {
    if usernames.is_empty() {
        return Ok(());
    }
    let names: Vec<&str> = usernames.iter().map(|u| normalize_username(u)).collect();
    web(api, "followUsers", json!({ "usernames": names })).await?;
    Ok(())
}

pub async fn unfollow_users(
    api: &ApiClient,
    usernames: &[String],
) -> Result<(), SpotifyError> {
    if usernames.is_empty() {
        return Ok(());
    }
    let names: Vec<&str> = usernames.iter().map(|u| normalize_username(u)).collect();
    web(api, "unfollowUsers", json!({ "usernames": names })).await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Playlist contents (GraphQL mutations, uid based)

#[derive(Clone, Debug)]
pub enum PlaylistPosition {
    Top,
    Bottom,
    BeforeUid(String),
    AfterUid(String),
}

impl PlaylistPosition {
    fn to_graphql_value(&self) -> Value {
        match self {
            PlaylistPosition::Top => json!({ "moveType": "TOP_OF_PLAYLIST", "fromUid": null }),
            PlaylistPosition::Bottom => {
                json!({ "moveType": "BOTTOM_OF_PLAYLIST", "fromUid": null })
            }
            PlaylistPosition::BeforeUid(uid) => {
                json!({ "moveType": "BEFORE_UID", "fromUid": uid })
            }
            PlaylistPosition::AfterUid(uid) => {
                json!({ "moveType": "AFTER_UID", "fromUid": uid })
            }
        }
    }
}

/// Whether a playlist has a song. `None` when the answer left some songs out
/// and it was not among the others.
pub async fn playlist_has(api: &ApiClient, playlist_uri: &str, uris: &[String]) -> Result<Vec<String>, SpotifyError> {
    let list = SpClient::new(api.clone()).playlist_v2_json(playlist_uri).await?;
    Ok(uris.iter().filter(|uri| list_has(&list, uri) == Some(true)).cloned().collect())
}

fn list_has(list: &Value, uri: &str) -> Option<bool> {
    let contents = list.get("contents")?;
    let items = contents["items"].as_array().map_or(&[][..], Vec::as_slice);
    if items.iter().any(|item| item["uri"] == uri) {
        return Some(true);
    }
    (contents["truncated"] != true).then_some(false)
}

pub async fn add_to_playlist(
    api: &ApiClient,
    playlist_uri: &str,
    item_uris: &[String],
    position: PlaylistPosition,
    interaction_id: Option<&str>,
) -> Result<(), SpotifyError> {
    if item_uris.is_empty() {
        return Ok(());
    }
    let interaction = match interaction_id {
        Some(id) => json!(id),
        None => Value::Null,
    };
    web(
        api,
        "addToPlaylist",
        json!({
            "playlistUri": playlist_uri,
            "playlistItemUris": item_uris,
            "newPosition": position.to_graphql_value(),
            "interactionId": interaction
        }),
    )
    .await?;
    Ok(())
}

pub async fn remove_from_playlist(
    api: &ApiClient,
    playlist_uri: &str,
    uids: &[String],
) -> Result<(), SpotifyError> {
    if uids.is_empty() {
        return Ok(());
    }
    web(
        api,
        "removeFromPlaylist",
        json!({ "playlistUri": playlist_uri, "uids": uids }),
    )
    .await?;
    Ok(())
}

pub async fn move_playlist_items(
    api: &ApiClient,
    playlist_uri: &str,
    uids: &[String],
    position: PlaylistPosition,
) -> Result<(), SpotifyError> {
    if uids.is_empty() {
        return Ok(());
    }
    web(
        api,
        "moveItemsInPlaylist",
        json!({
            "playlistUri": playlist_uri,
            "uids": uids,
            "newPosition": position.to_graphql_value()
        }),
    )
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Rootlist + playlist metadata (ListChanges JSON on spclient playlist/v2)

#[derive(Clone, Debug)]
pub enum RootlistPosition {
    Top,
    Bottom,
    BeforeUri(String),
    AfterUri(String),
}

fn list_changes(ops: Vec<Value>) -> Value {
    json!({
        "deltas": [{
            "ops": ops,
            "info": { "source": { "client": "WEBPLAYER" } }
        }],
        "wantResultingRevisions": false,
        "wantSyncResult": false,
        "nonces": []
    })
}

fn rootlist_ref_uri(uri: &str) -> String {
    if let Some((_, hash)) = uri.rsplit_once(":folder:") {
        format!("spotify:start-group:{hash}")
    } else {
        uri.to_string()
    }
}

fn apply_rootlist_position(pos: &RootlistPosition, obj: &mut Map<String, Value>) {
    match pos {
        RootlistPosition::Top => {
            obj.insert("addFirst".into(), json!(true));
        }
        RootlistPosition::Bottom => {
            obj.insert("addLast".into(), json!(true));
        }
        RootlistPosition::BeforeUri(uri) => {
            obj.insert(
                "addBeforeItem".into(),
                json!({ "uri": rootlist_ref_uri(uri), "attributes": {} }),
            );
        }
        RootlistPosition::AfterUri(uri) => {
            obj.insert(
                "addAfterItem".into(),
                json!({ "uri": rootlist_ref_uri(uri), "attributes": {} }),
            );
        }
    }
}

fn folder_hash(folder_uri: &str) -> Result<&str, SpotifyError> {
    folder_uri
        .rsplit_once(":folder:")
        .map(|(_, hash)| hash)
        .filter(|hash| !hash.is_empty())
        .ok_or_else(|| SpotifyError::Status {
            status: 0,
            body: format!("not a folder uri: {folder_uri}"),
        })
}

fn random_hex_8() -> String {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut bytes = [0u8; 8];
    let _ = SystemRandom::new().fill(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// JS `encodeURIComponent(name with whitespace collapsed)`, spaces become `+`.
fn encode_folder_name(name: &str) -> String {
    let clean = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    for b in clean.bytes() {
        if b.is_ascii_alphanumeric()
            || matches!(b, b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')')
        {
            out.push(b as char);
        } else if b == b' ' {
            out.push('+');
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn folder_markers(hash: &str, name: &str) -> (String, String) {
    (
        format!("spotify:start-group:{hash}:{}", encode_folder_name(name)),
        format!("spotify:end-group:{hash}"),
    )
}

/// Creates an empty folder at `position` in the rootlist. Returns its
/// `spotify:user:<username>:folder:<hash>` URI.
pub async fn create_folder(
    api: &ApiClient,
    username: &str,
    name: &str,
    position: RootlistPosition,
) -> Result<String, SpotifyError> {
    if name.trim().is_empty() {
        return Err(SpotifyError::Status {
            status: 0,
            body: "folder name cannot be empty".into(),
        });
    }
    let hash = random_hex_8();
    let folder_uri = format!("spotify:user:{username}:folder:{hash}");
    let (start, end) = folder_markers(&hash, name);
    let ts = now_ms().to_string();
    let mut add = Map::new();
    apply_rootlist_position(&position, &mut add);
    add.insert(
        "items".into(),
        json!([
            { "uri": start, "attributes": { "timestamp": ts } },
            { "uri": end, "attributes": { "timestamp": ts } }
        ]),
    );
    let ops = vec![json!({ "kind": "ADD", "add": Value::Object(add) })];
    SpClient::new(api.clone())
        .rootlist_changes_json(username, &list_changes(ops))
        .await?;
    Ok(folder_uri)
}

/// Renames a folder using the same temporary marker swap as the web player.
pub async fn rename_folder(
    api: &ApiClient,
    username: &str,
    folder_uri: &str,
    new_name: &str,
) -> Result<(), SpotifyError> {
    if new_name.trim().is_empty() {
        return Err(SpotifyError::Status {
            status: 0,
            body: "folder name cannot be empty".into(),
        });
    }
    let hash = folder_hash(folder_uri)?;
    let baseline = format!("spotify:start-group:{hash}");
    let (new_start, _) = folder_markers(hash, new_name);
    let temp_hash = random_hex_8();
    let temp_start = format!(
        "spotify:start-group:{temp_hash}:{}",
        encode_folder_name(new_name)
    );
    let ts = now_ms().to_string();
    let add_item = |uri: &str| json!([{ "uri": uri, "attributes": { "timestamp": ts } }]);
    let ops = vec![
        json!({
            "kind": "ADD",
            "add": {
                "addBeforeItem": { "uri": baseline, "attributes": {} },
                "items": add_item(&temp_start)
            }
        }),
        json!({
            "kind": "REM",
            "rem": { "itemsAsKey": true, "items": [{ "uri": baseline }] }
        }),
        json!({
            "kind": "ADD",
            "add": {
                "addBeforeItem": { "uri": temp_start, "attributes": {} },
                "items": add_item(&new_start)
            }
        }),
        json!({
            "kind": "REM",
            "rem": { "itemsAsKey": true, "items": [{ "uri": temp_start }] }
        }),
    ];
    SpClient::new(api.clone())
        .rootlist_changes_json(username, &list_changes(ops))
        .await?;
    Ok(())
}

/// Deletes a folder and everything inside it (range remove anchored to the
/// rootlist revision, same as the web player's `removeFolder`).
pub async fn delete_folder(
    api: &ApiClient,
    username: &str,
    folder_uri: &str,
) -> Result<(), SpotifyError> {
    let hash = folder_hash(folder_uri)?.to_string();
    let sp = SpClient::new(api.clone());
    let root = sp.rootlist_v2_json(username).await?;
    let items = root
        .pointer("/contents/items")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let start_prefix = format!("spotify:start-group:{hash}");
    let start_idx = items
        .iter()
        .position(|it| {
            it.get("uri")
                .and_then(|u| u.as_str())
                .map(|u| u == start_prefix || u.starts_with(&format!("{start_prefix}:")))
                .unwrap_or(false)
        })
        .ok_or_else(|| SpotifyError::Status {
            status: 0,
            body: format!("folder start marker not found in rootlist: {folder_uri}"),
        })?;
    let end_uri = format!("spotify:end-group:{hash}");
    let end_idx = items[start_idx..]
        .iter()
        .position(|it| it.get("uri").and_then(|u| u.as_str()) == Some(end_uri.as_str()))
        .map(|offset| start_idx + offset)
        .ok_or_else(|| SpotifyError::Status {
            status: 0,
            body: format!("folder end marker not found in rootlist: {folder_uri}"),
        })?;
    let length = end_idx - start_idx + 1;
    let revision = root
        .get("revision")
        .and_then(|r| r.as_str())
        .ok_or_else(|| SpotifyError::Status {
            status: 200,
            body: "rootlist response has no revision".into(),
        })?;
    let body = json!({
        "baseRevision": revision,
        "deltas": [{
            "ops": [{
                "kind": "REM",
                "rem": { "fromIndex": start_idx, "length": length }
            }],
            "info": { "source": { "client": "WEBPLAYER" } }
        }],
        "wantResultingRevisions": false,
        "wantSyncResult": false,
        "nonces": []
    });
    sp.rootlist_changes_json(username, &body).await?;
    Ok(())
}

/// Adds playlists/folders to the account rootlist (`ADD` ListChanges op).
pub async fn add_to_rootlist(
    api: &ApiClient,
    username: &str,
    uris: &[String],
    position: RootlistPosition,
) -> Result<(), SpotifyError> {
    if uris.is_empty() {
        return Ok(());
    }
    let ts = now_ms().to_string();
    let mut add = Map::new();
    apply_rootlist_position(&position, &mut add);
    let items: Vec<Value> = uris
        .iter()
        .map(|uri| json!({ "uri": uri, "attributes": { "timestamp": ts } }))
        .collect();
    add.insert("items".into(), Value::Array(items));
    let ops = vec![json!({ "kind": "ADD", "add": Value::Object(add) })];
    SpClient::new(api.clone())
        .rootlist_changes_json(username, &list_changes(ops))
        .await?;
    Ok(())
}

/// Removes playlists/folders from the account rootlist (`REM` ListChanges op).
/// Removing an owned playlist deletes it.
pub async fn remove_from_rootlist(
    api: &ApiClient,
    username: &str,
    uris: &[String],
) -> Result<(), SpotifyError> {
    if uris.is_empty() {
        return Ok(());
    }
    let items: Vec<Value> = uris.iter().map(|uri| json!({ "uri": uri })).collect();
    let ops = vec![json!({
        "kind": "REM",
        "rem": { "itemsAsKey": true, "items": items }
    })];
    SpClient::new(api.clone())
        .rootlist_changes_json(username, &list_changes(ops))
        .await?;
    Ok(())
}

/// Moves rootlist entries (playlists/folders) relative to other URIs.
pub async fn move_in_rootlist(
    api: &ApiClient,
    username: &str,
    uris: &[String],
    position: RootlistPosition,
) -> Result<(), SpotifyError> {
    if uris.is_empty() {
        return Ok(());
    }
    let items: Vec<Value> = uris
        .iter()
        .map(|uri| json!({ "uri": uri, "attributes": {} }))
        .collect();
    let mut mov = Map::new();
    mov.insert("items".into(), Value::Array(items));
    apply_rootlist_position(&position, &mut mov);
    let ops = vec![json!({ "kind": "MOV", "mov": Value::Object(mov) })];
    SpClient::new(api.clone())
        .rootlist_changes_json(username, &list_changes(ops))
        .await?;
    Ok(())
}

/// Creates a playlist (`POST /playlist/v2/playlist`) and adds it to the
/// user's rootlist at `position`. Returns the new `spotify:playlist:` URI.
pub async fn create_playlist(
    api: &ApiClient,
    username: &str,
    name: &str,
    position: RootlistPosition,
) -> Result<String, SpotifyError> {
    if name.trim().is_empty() {
        return Err(SpotifyError::Status {
            status: 0,
            body: "playlist name cannot be empty".into(),
        });
    }
    let body = json!({
        "ops": [{
            "kind": "UPDATE_LIST_ATTRIBUTES",
            "updateListAttributes": {
                "newAttributes": { "values": { "name": name } }
            }
        }]
    });
    let sp = SpClient::new(api.clone());
    let resp = sp.create_playlist_json(&body).await?;
    let uri = resp
        .get("uri")
        .and_then(|u| u.as_str())
        .ok_or_else(|| SpotifyError::Status {
            status: 200,
            body: "create playlist response has no uri".into(),
        })?
        .to_string();
    add_to_rootlist(api, username, std::slice::from_ref(&uri), position).await?;
    Ok(uri)
}

/// Deletes an owned playlist (removes it from the rootlist; the server deletes
/// it if no other followers remain; use only for playlists owned by `username`).
pub async fn delete_playlist(
    api: &ApiClient,
    username: &str,
    playlist_uri: &str,
) -> Result<(), SpotifyError> {
    remove_from_rootlist(api, username, &[playlist_uri.to_string()]).await
}

#[derive(Clone, Debug, Default)]
pub struct PlaylistMetadataUpdate<'a> {
    pub name: Option<&'a str>,
    pub description: Option<&'a str>,
    /// Emits `noValue: ["LIST_DESCRIPTION"]` to clear the description.
    pub clear_description: bool,
}

/// Updates playlist name/description via `POST /playlist/v2/playlist/{id}/changes`.
pub async fn update_playlist_metadata(
    api: &ApiClient,
    playlist_uri: &str,
    update: PlaylistMetadataUpdate<'_>,
) -> Result<(), SpotifyError> {
    let mut values = Map::new();
    if let Some(name) = update.name {
        if name.trim().is_empty() {
            return Err(SpotifyError::Status {
                status: 0,
                body: "playlist name cannot be empty".into(),
            });
        }
        values.insert("name".into(), json!(name));
    }
    if let Some(desc) = update.description {
        values.insert("description".into(), json!(desc));
    }
    let mut no_value = Vec::new();
    if update.clear_description {
        no_value.push("LIST_DESCRIPTION");
    }
    if values.is_empty() && no_value.is_empty() {
        return Ok(());
    }
    let mut attrs = Map::new();
    if !values.is_empty() {
        attrs.insert("values".into(), Value::Object(values));
    }
    if !no_value.is_empty() {
        attrs.insert("noValue".into(), json!(no_value));
    }
    let ops = vec![json!({
        "kind": "UPDATE_LIST_ATTRIBUTES",
        "updateListAttributes": { "newAttributes": Value::Object(attrs) }
    })];
    SpClient::new(api.clone())
        .playlist_changes_json(playlist_uri, &list_changes(ops))
        .await?;
    Ok(())
}

/// Sets the public/private flag of a playlist via rootlist item attributes.
pub async fn set_playlist_public(
    api: &ApiClient,
    username: &str,
    playlist_uri: &str,
    public: bool,
) -> Result<(), SpotifyError> {
    let ops = vec![json!({
        "kind": "UPDATE_ITEM_ATTRIBUTES",
        "updateItemAttributes": {
            "newAttributes": { "values": { "public": public } },
            "item": { "uri": playlist_uri }
        }
    })];
    SpClient::new(api.clone())
        .rootlist_changes_json(username, &list_changes(ops))
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_playlist_says_whether_it_has_a_song() {
        let list = |cut: bool| {
            json!({ "contents": { "truncated": cut, "items": [{ "uri": "spotify:track:a" }, { "uri": "spotify:track:b" }] } })
        };
        assert_eq!(list_has(&list(false), "spotify:track:b"), Some(true));
        assert_eq!(list_has(&list(false), "spotify:track:c"), Some(false));
        assert_eq!(list_has(&list(true), "spotify:track:b"), Some(true));
        assert_eq!(list_has(&list(true), "spotify:track:c"), None, "it may be in the rest");
        assert_eq!(list_has(&json!({ "contents": { "pos": 0 } }), "spotify:track:a"), Some(false), "an empty one");
        assert_eq!(list_has(&json!({}), "spotify:track:a"), None);
    }

    #[test]
    fn list_changes_json_shape() {
        let body = list_changes(vec![json!({
            "kind": "REM",
            "rem": { "itemsAsKey": true, "items": [{ "uri": "spotify:playlist:p" }] }
        })]);
        assert_eq!(body["deltas"][0]["info"]["source"]["client"], "WEBPLAYER");
        assert_eq!(body["deltas"][0]["ops"][0]["kind"], "REM");
        assert_eq!(body["wantResultingRevisions"], false);
        assert_eq!(body["wantSyncResult"], false);
        assert_eq!(body["nonces"], json!([]));
    }

    #[test]
    fn folder_uri_markers_and_positions() {
        assert_eq!(
            rootlist_ref_uri("spotify:user:u:folder:abcd"),
            "spotify:start-group:abcd"
        );
        assert_eq!(
            rootlist_ref_uri("spotify:playlist:p"),
            "spotify:playlist:p"
        );
        assert_eq!(
            folder_hash("spotify:user:u:folder:abcd").unwrap(),
            "abcd"
        );
        assert!(folder_hash("spotify:playlist:p").is_err());
        let (start, end) = folder_markers("abcd", "My  Folder  № 1");
        assert_eq!(
            start,
            "spotify:start-group:abcd:My+Folder+%E2%84%96+1"
        );
        assert_eq!(end, "spotify:end-group:abcd");
        let mut obj = Map::new();
        apply_rootlist_position(
            &RootlistPosition::AfterUri("spotify:user:u:folder:abcd".into()),
            &mut obj,
        );
        assert_eq!(obj["addAfterItem"]["uri"], "spotify:start-group:abcd");
        let json = Value::Object(obj);
        assert_eq!(json["addAfterItem"]["attributes"], json!({}));
    }

    /// Keeps the order of one playlist as Spotify does, and refuses to move what
    /// it does not have.
    fn list_keeper(rows: &[&str]) -> ApiClient {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let mut rows: Vec<String> = rows.iter().map(|r| r.to_string()).collect();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = BufReader::new(stream.unwrap());
                let (mut line, mut size) = (String::new(), 0);
                while stream.read_line(&mut line).unwrap_or(0) > 2 {
                    if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        size = n.trim().parse().unwrap();
                    }
                    line.clear();
                }
                let mut body = vec![0; size];
                stream.read_exact(&mut body).unwrap();
                let asked: Value = serde_json::from_slice(&body).unwrap_or_default();
                let v = &asked["variables"];
                let answer = if asked["operationName"] == "moveItemsInPlaylist" {
                    assert_eq!(v["playlistUri"], "spotify:playlist:p");
                    let uids: Vec<String> = serde_json::from_value(v["uids"].clone()).unwrap();
                    let mut rest = rows.clone();
                    rest.retain(|r| !uids.contains(r));
                    let to = &v["newPosition"];
                    let near = || rest.iter().position(|r| to["fromUid"] == r.as_str());
                    let place = match to["moveType"].as_str().unwrap() {
                        "TOP_OF_PLAYLIST" => Some(0),
                        "BOTTOM_OF_PLAYLIST" => Some(rest.len()),
                        "BEFORE_UID" => near(),
                        "AFTER_UID" => near().map(|i| i + 1),
                        other => panic!("{other}"),
                    };
                    match place.filter(|_| rest.len() + uids.len() == rows.len()) {
                        Some(place) => {
                            rest.splice(place..place, uids);
                            rows = rest;
                            json!({ "data": {} })
                        }
                        None => json!({ "errors": [{ "message": "not there" }] }),
                    }
                } else {
                    let items: Vec<_> = rows
                        .iter()
                        .map(|r| json!({ "uid": r, "itemV2": { "data": {
                            "__typename": "Track", "uri": format!("spotify:track:{r}"), "name": r,
                        }}}))
                        .collect();
                    json!({ "data": { "playlistV2": { "__typename": "Playlist", "name": "Mine",
                        "content": { "totalCount": items.len(), "items": items } } } })
                }
                .to_string();
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", answer.len());
                let _ = stream.get_mut().write_all((head + &answer).as_bytes());
            }
        });
        ApiClient::for_host(host)
    }

    #[tokio::test]
    async fn a_new_order_is_there_when_the_list_is_opened_again() {
        use PlaylistPosition::*;
        let (api, list) = (list_keeper(&["a", "b", "c", "d", "e"]), "spotify:playlist:p");
        let load = || async {
            let sp = crate::SpClient::new(api.clone());
            let page = crate::catalog::load_playlist_for(&sp, &api, list, None).await.unwrap();
            assert!(page.tracks.iter().zip(&page.uids).all(|(t, uid)| t.title == *uid), "a song lost its row");
            page.uids.concat()
        };
        assert_eq!(load().await, "abcde");
        for (uids, to, order) in [
            (vec!["d"], BeforeUid("b".into()), "adbce"),
            (vec!["a", "c"], BeforeUid("e".into()), "dbace"),
            (vec!["d", "a"], Bottom, "bceda"),
            (vec!["e"], Top, "ebcda"),
            (vec!["b"], AfterUid("d".into()), "ecdba"),
        ] {
            let uids: Vec<String> = uids.into_iter().map(String::from).collect();
            move_playlist_items(&api, list, &uids, to).await.unwrap();
            assert_eq!(load().await, order);
        }
        // A refusal is told, although the answer itself is fine, and nothing moves.
        assert!(move_playlist_items(&api, list, &["x".into()], Top).await.is_err());
        assert!(move_playlist_items(&api, list, &["a".into()], BeforeUid("x".into())).await.is_err());
        assert_eq!(load().await, "ecdba");
    }

    #[test]
    fn playlist_position_enum_values() {
        assert_eq!(
            PlaylistPosition::Top.to_graphql_value()["moveType"],
            "TOP_OF_PLAYLIST"
        );
        assert_eq!(
            PlaylistPosition::Bottom.to_graphql_value()["moveType"],
            "BOTTOM_OF_PLAYLIST"
        );
        let p = PlaylistPosition::BeforeUid("u".into()).to_graphql_value();
        assert_eq!(p["moveType"], "BEFORE_UID");
        assert_eq!(p["fromUid"], "u");
        let p = PlaylistPosition::AfterUid("u".into()).to_graphql_value();
        assert_eq!(p["moveType"], "AFTER_UID");
    }
}

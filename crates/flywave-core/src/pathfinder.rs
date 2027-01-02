use crate::client::ApiClient;
use crate::error::SpotifyError;
use crate::renew;
use serde_json::{json, Value};
use flywave_proto::endpoints::*;
use flywave_proto::graphql;

#[derive(Clone)]
pub struct Pathfinder {
    api: ApiClient,
}

impl Pathfinder {
    pub fn new(api: ApiClient) -> Self {
        Self { api }
    }

    /// POST /pathfinder/v2/query with a persisted query definition. If Spotify
    /// no longer knows its code, asks once more with the current one. A refused
    /// query did nothing, so this is safe for changes too.
    pub async fn query(
        &self,
        operation_name: &str,
        sha256_hash: &str,
        variables: Value,
    ) -> Result<Value, SpotifyError> {
        let code = renew::current(sha256_hash);
        let answer = self.send(operation_name, &code, &variables).await;
        if !renew::is_refused(&answer) {
            return answer;
        }
        let Some(new) = renew::find(&self.api, operation_name, &code).await else {
            return answer;
        };
        let answer = self.send(operation_name, &new, &variables).await;
        if answer.is_ok() && !renew::is_refused(&answer) {
            renew::keep(sha256_hash, new).await;
        }
        answer
    }

    async fn send(&self, operation_name: &str, code: &str, variables: &Value) -> Result<Value, SpotifyError> {
        let url = format!("{API_PARTNER_BASE}{PATH_PATHFINDER_V2_QUERY}");
        let body = json!({
            "variables": variables,
            "operationName": operation_name,
            "extensions": {
                "persistedQuery": { "version": 1, "sha256Hash": code }
            }
        });
        self.api.post_json(&url, &body).await
    }

    /// Runs a persisted operation from the extracted web-player definitions.
    /// Returns an error if the response contains a GraphQL `errors` array.
    pub async fn web(&self, name: &str, variables: Value) -> Result<Value, SpotifyError> {
        let def = flywave_proto::web_graphql::find(name).ok_or_else(|| SpotifyError::Status {
            status: 0,
            body: format!("unknown web GraphQL operation: {name}"),
        })?;
        let v = self.query(def.name, def.hash, variables).await?;
        ensure_no_errors(&v)?;
        Ok(v)
    }

    async fn persisted(&self, name: &str, variables: Value) -> Result<Value, SpotifyError> {
        let def = graphql::find(name).ok_or_else(|| SpotifyError::Status {
            status: 0,
            body: format!("unknown GraphQL query: {name}"),
        })?;
        let v = self.query(def.name, def.hash, variables).await?;
        // An error for one field can come next to good data.
        if !v["data"].as_object().is_some_and(|d| d.values().any(|part| !part.is_null())) {
            ensure_no_errors(&v)?;
        }
        Ok(v)
    }

    /// `[verified]` getTrack query: variables `{ "uri": "spotify:track:<id>" }`.
    pub async fn get_track(&self, uri: &str) -> Result<Value, SpotifyError> {
        self.persisted("getTrack", json!({ "uri": uri })).await
    }

    /// `[verified]` home query with desktop variables.
    pub async fn home(&self, facet: &str, time_zone: &str) -> Result<Value, SpotifyError> {
        self.persisted(
            "home",
            json!({
                "includeHomeChapterVideoCards": false,
                "homeEndUserIntegration": "INTEGRATION_DESKTOP",
                "timeZone": time_zone,
                "sp_t": "",
                "facet": facet,
                "sectionItemsLimit": 10,
                "includeEpisodeContentRatingsV2": false
            }),
        )
        .await
    }

    /// `[verified]` browseAll query for browse category tiles.
    pub async fn browse_all(&self) -> Result<Value, SpotifyError> {
        self.persisted(
            "browseAll",
            json!({
                "pagePagination": { "offset": 0, "limit": 10 },
                "sectionPagination": { "offset": 0, "limit": 99 },
                "browseEndUserIntegration": "INTEGRATION_DESKTOP"
            }),
        )
        .await
    }

    /// `[verified]` searchDesktop query.
    pub async fn search_desktop(&self, search_term: &str) -> Result<Value, SpotifyError> {
        self.persisted(
            "searchDesktop",
            json!({
                "searchTerm": search_term,
                "offset": 0,
                "limit": 30,
                "numberOfTopResults": 5,
                "includeAudiobooks": true,
                "includeArtistHasConcertsField": false,
                "includePreReleases": true,
                "includeAlbumPreReleases": false,
                "includeAuthors": true,
                "includeEpisodeContentRatingsV2": false,
                "isPrefix": null,
                "sectionFilters": ["GENERIC"],
                "clientFeatures": []
            }),
        )
        .await
    }

    /// `[verified]` one page of a single result group, e.g. `searchPlaylists`.
    /// The server rejects `offset + limit` above 1000.
    pub async fn search_group(
        &self,
        operation: &str,
        search_term: &str,
        offset: u64,
        limit: u64,
    ) -> Result<Value, SpotifyError> {
        let v = self
            .persisted(
                operation,
                json!({
                    "searchTerm": search_term,
                    "offset": offset,
                    "limit": limit,
                    "numberOfTopResults": 5,
                    "includeAudiobooks": true,
                    "includeArtistHasConcertsField": false,
                    "includePreReleases": true,
                    "includeAlbumPreReleases": false,
                    "includeAuthors": true,
                    "includeEpisodeContentRatingsV2": false
                }),
            )
            .await?;
        ensure_no_errors(&v)?;
        Ok(v)
    }

    /// Tracks of an album from `offset` on, at most [`ALBUM_PAGE`] of them.
    pub async fn get_album_page(&self, uri: &str, offset: usize) -> Result<Value, SpotifyError> {
        self.persisted(
            "getAlbum",
            json!({ "uri": uri, "locale": "", "offset": offset, "limit": ALBUM_PAGE }),
        )
        .await
    }

    /// `[verified]` queryArtistDiscographyAll (used to find the earliest release).
    pub async fn artist_discography_all(
        &self,
        uri: &str,
        offset: u64,
        limit: u64,
    ) -> Result<Value, SpotifyError> {
        self.persisted(
            "queryArtistDiscographyAll",
            json!({ "uri": uri, "offset": offset, "limit": limit }),
        )
        .await
    }

    /// The latest music of the artists the listener follows. Only reads: what
    /// is new stays new in Spotify's own apps.
    pub async fn whats_new(&self) -> Result<Value, SpotifyError> {
        self.web(
            "queryWhatsNewFeed",
            json!({
                "offset": 0,
                "limit": 50,
                "onlyUnPlayedItems": false,
                "includedContentTypes": ["ALBUM"],
                "includeEpisodeContentRatingsV2": false
            }),
        )
        .await
    }

    /// What the listener played most in the last weeks, artists and songs.
    pub async fn top_content(&self, limit: u64) -> Result<Value, SpotifyError> {
        let page = json!({ "offset": 0, "limit": limit, "sortBy": "AFFINITY", "timeRange": "SHORT_TERM" });
        let v = self
            .persisted(
                "userTopContent",
                json!({
                    "includeTopArtists": true,
                    "topArtistsInput": page,
                    "includeTopTracks": true,
                    "topTracksInput": page
                }),
            )
            .await?;
        ensure_no_errors(&v)?;
        Ok(v)
    }

    /// `[verified]` queryArtistOverview query.
    pub async fn artist_overview(&self, uri: &str) -> Result<Value, SpotifyError> {
        self.persisted(
            "queryArtistOverview",
            json!({
                "uri": uri,
                "locale": "",
                "preReleaseV2": false,
                "includeMusicVideoPreviews": false
            }),
        )
        .await
    }
}

/// Most tracks the server returns for one album request.
pub const ALBUM_PAGE: usize = 50;

/// Converts a GraphQL response with non-empty `errors` into a `SpotifyError`.
pub fn ensure_no_errors(v: &Value) -> Result<(), SpotifyError> {
    let Some(errors) = v.get("errors").and_then(|e| e.as_array()) else {
        return Ok(());
    };
    if errors.is_empty() {
        return Ok(());
    }
    let message = errors
        .iter()
        .filter_map(|e| e.get("message").and_then(|m| m.as_str()))
        .collect::<Vec<_>>()
        .join("; ");
    Err(SpotifyError::Status {
        status: 200,
        body: if message.is_empty() {
            format!("GraphQL errors: {errors:?}")
        } else {
            format!("GraphQL errors: {message}")
        },
    })
}

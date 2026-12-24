use std::fmt;

#[derive(Debug)]
pub enum SpotifyError {
    MissingToken,
    Http(reqwest::Error),
    Status { status: u16, body: String },
    Json(serde_json::Error),
    Io(std::io::Error),
    UnknownQuery(&'static str),
}

impl SpotifyError {
    /// Whether the same request can work a little later: no network, too many
    /// requests, or a fault on Spotify's side.
    pub fn is_temporary(&self) -> bool {
        match self {
            SpotifyError::Http(_) => true,
            SpotifyError::Status { status, .. } => matches!(status, 401 | 408 | 429 | 500..),
            _ => false,
        }
    }
}

impl fmt::Display for SpotifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SpotifyError::MissingToken => write!(
                f,
                "no access token: set SPOTIFY_ACCESS_TOKEN or SPOTIFY_TOKEN_FILE"
            ),
            SpotifyError::Http(e) => write!(f, "http error: {e}"),
            SpotifyError::Status { status, body } => {
                write!(f, "http status {status}: {}", body.chars().take(300).collect::<String>())
            }
            SpotifyError::Json(e) => write!(f, "json error: {e}"),
            SpotifyError::Io(e) => write!(f, "io error: {e}"),
            SpotifyError::UnknownQuery(name) => write!(f, "unknown GraphQL query: {name}"),
        }
    }
}

impl std::error::Error for SpotifyError {}

impl From<reqwest::Error> for SpotifyError {
    fn from(e: reqwest::Error) -> Self {
        SpotifyError::Http(e)
    }
}

impl From<serde_json::Error> for SpotifyError {
    fn from(e: serde_json::Error) -> Self {
        SpotifyError::Json(e)
    }
}

impl From<std::io::Error> for SpotifyError {
    fn from(e: std::io::Error) -> Self {
        SpotifyError::Io(e)
    }
}

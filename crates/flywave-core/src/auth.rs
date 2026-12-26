use crate::error::SpotifyError;
use crate::login::{load_stored_session, rotate_session, session_path};
use serde_json::json;
use std::env;
use std::fmt;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const CLIENT_ID: &str = "65b708073fc0480ea92a077233ca87bd";
const TOKEN_URL: &str = "https://accounts.spotify.com/api/token";

/// Opaque Spotify access token (`BQ...`), kept out of logs/debug output.
#[derive(Clone)]
pub struct AccessToken(pub String);

impl AccessToken {

    /// Load from `SPOTIFY_ACCESS_TOKEN`, or the longest `Bearer BQ...` token in
    /// `SPOTIFY_TOKEN_FILE`. Kept for probe/debug workflows.
    pub fn from_env() -> Result<Self, SpotifyError> {
        if let Ok(t) = env::var("SPOTIFY_ACCESS_TOKEN") {
            let t = t.trim().to_string();
            if !t.is_empty() {
                return Ok(Self(t));
            }
        }
        if let Ok(path) = env::var("SPOTIFY_TOKEN_FILE") {
            let text = fs::read_to_string(path)?;
            let mut best: Option<String> = None;
            for line in text.lines() {
                let candidate = if let Some(pos) = line.find("Bearer ") {
                    Some(line[pos + 7..].trim())
                } else {
                    let trimmed = line.trim();
                    if trimmed.starts_with("BQ") {
                        Some(trimmed)
                    } else {
                        None
                    }
                };
                if let Some(t) = candidate {
                    if best.as_ref().map(|b| t.len() > b.len()).unwrap_or(true) {
                        best = Some(t.to_string());
                    }
                }
            }
            if let Some(t) = best {
                return Ok(Self(t));
            }
        }
        Err(SpotifyError::MissingToken)
    }

}

impl fmt::Debug for AccessToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AccessToken(<redacted, len={}>)", self.0.len())
    }
}

/// Result of a refresh. `Debug` redacts the tokens.
pub struct RefreshedToken {
    pub access_token: String,
    pub expires_in: u64,
    pub new_refresh_token: Option<String>,
}

impl fmt::Debug for RefreshedToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "RefreshedToken(<redacted len={} expires_in={}>)",
            self.access_token.len(),
            self.expires_in
        )
    }
}

/// Refreshes a standard (non-DPoP) OAuth refresh token, e.g. one obtained via
/// the device authorization flow.
pub async fn refresh_plain(refresh_token: &str) -> Result<RefreshedToken, SpotifyError> {
    let client = reqwest::Client::builder()
        .user_agent(crate::client::SPOTIFY_USER_AGENT)
        .build()?;
    let body = format!(
        "grant_type=refresh_token&refresh_token={}&client_id={}",
        form_encode(refresh_token),
        CLIENT_ID
    );
    let resp = client
        .post(TOKEN_URL)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await?;
    let status = resp.status().as_u16();
    let bytes = resp.bytes().await?;
    let json = serde_json::from_slice(&bytes).unwrap_or_else(|_| {
        json!({ "raw": String::from_utf8_lossy(&bytes).to_string() })
    });
    if status != 200 {
        let msg = json
            .get("error_description")
            .or_else(|| json.get("error"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| String::from_utf8_lossy(&bytes).to_string());
        return Err(SpotifyError::Status {
            status,
            body: format!("token refresh failed: {msg}"),
        });
    }
    let access_token = json
        .get("access_token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| SpotifyError::Status {
            status,
            body: "missing access_token".into(),
        })?
        .to_string();
    Ok(RefreshedToken {
        access_token,
        expires_in: json.get("expires_in").and_then(|v| v.as_u64()).unwrap_or(0),
        new_refresh_token: json
            .get("refresh_token")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
    })
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

struct SessionState {
    access_token: String,
    /// Unix milliseconds when the current token expires. `u64::MAX` means no
    /// known expiry (env-provided token).
    expires_at_ms: u64,
    /// Standard OAuth refresh token from the device login flow, when present.
    refresh_token: String,
    /// The refresh token in the file, which stays behind if writing failed.
    saved: String,
    /// When to write again after that, in Unix milliseconds.
    save_at: Option<u64>,
}

impl SessionState {
    fn new(access_token: String, expires_at_ms: u64, refresh_token: String) -> Self {
        let saved = refresh_token.clone();
        Self { access_token, expires_at_ms, refresh_token, saved, save_at: None }
    }
    /// Without this the next start would use a token that is no longer good.
    fn save(&mut self, path: &Path, now: u64) {
        let (refresh, access) = (&self.refresh_token, &self.access_token);
        match rotate_session(path, &self.saved, refresh, access, self.expires_at_ms) {
            Ok(()) => {
                self.saved = self.refresh_token.clone();
                self.save_at = None;
            }
            Err(_) => self.save_at = Some(now.saturating_add(SAVE_AGAIN_MS)),
        }
    }
}
/// Another program, such as an antivirus, can hold the file for a moment.
const SAVE_AGAIN_MS: u64 = 5_000;

struct SessionInner {
    username: std::sync::Mutex<Option<String>>,
    persist_standard: bool,
    state: tokio::sync::Mutex<SessionState>,
}

/// Shared, auto-refreshing Spotify access token source.
///
/// Uses the refresh token obtained through the OAuth device login flow
/// (`%LOCALAPPDATA%\flywave\session.json`). Every `ApiClient` that holds
/// one session shares the same token state, so loader, image and audio workers
/// all benefit from a single refresh and retry transparently (both before
/// expiry and on an unexpected HTTP 401).
#[derive(Clone)]
pub struct AuthSession {
    inner: Arc<SessionInner>,
}

impl fmt::Debug for AuthSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AuthSession(<redacted>)")
    }
}

impl AuthSession {
    /// Builds a session from `SPOTIFY_ACCESS_TOKEN`, `SPOTIFY_TOKEN_FILE` or the
    /// persisted device-login session, in that order.
    pub async fn from_default() -> Result<Self, SpotifyError> {
        let stored = load_stored_session();
        let username = stored.as_ref().and_then(|s| s.username.clone());
        if let Ok(token) = AccessToken::from_env() {
            return Ok(Self {
                inner: Arc::new(SessionInner {
                    username: std::sync::Mutex::new(username),
                    persist_standard: stored.is_some(),
                    state: tokio::sync::Mutex::new(SessionState::new(
                        token.0,
                        u64::MAX,
                        stored.map(|s| s.refresh_token).unwrap_or_default(),
                    )),
                }),
            });
        }
        let stored = stored.ok_or(SpotifyError::MissingToken)?;
        let session = Self {
            inner: Arc::new(SessionInner {
                username: std::sync::Mutex::new(username),
                persist_standard: true,
                state: tokio::sync::Mutex::new(SessionState::new(
                    stored.access_token,
                    stored.expires_at_ms,
                    stored.refresh_token,
                )),
            }),
        };
        let token = session.token().await?;
        if session.username().is_none() {
            if let Some(username) = crate::login::fetch_current_username(&token).await {
                if let Ok(mut g) = session.inner.username.lock() {
                    *g = Some(username.clone());
                }
                if let Some(mut persisted) = load_stored_session() {
                    if persisted.username.is_none() {
                        persisted.username = Some(username);
                        let _ = crate::login::save_stored_session(&persisted);
                    }
                }
            }
        }
        Ok(session)
    }

    pub fn username(&self) -> Option<String> {
        self.inner
            .username
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    async fn refresh_locked(&self, state: &mut SessionState) -> Result<String, SpotifyError> {
        if !state.refresh_token.is_empty() {
            let previous = state.refresh_token.clone();
            let refreshed = refresh_plain(&previous).await?;
            if let Some(new_refresh) = refreshed.new_refresh_token {
                if !new_refresh.is_empty() {
                    state.refresh_token = new_refresh;
                }
            }
            let lifetime_ms = refreshed.expires_in.saturating_mul(1000);
            state.expires_at_ms = now_ms().saturating_add(lifetime_ms.max(60_000));
            state.access_token = refreshed.access_token;
            if self.inner.persist_standard {
                state.save(&session_path(), now_ms());
                for _ in 0..3 {
                    if state.save_at.is_none() {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(60)).await;
                    state.save(&session_path(), now_ms());
                }
            }
            return Ok(state.access_token.clone());
        }
        Ok(state.access_token.clone())
    }

    /// Returns a valid access token, refreshing shortly before expiry.
    pub async fn token(&self) -> Result<String, SpotifyError> {
        let mut state = self.inner.state.lock().await;
        let now = now_ms();
        if state.save_at.is_some_and(|at| now >= at) {
            state.save(&session_path(), now);
        }
        if !state.access_token.is_empty()
            && (state.expires_at_ms == u64::MAX
                || state.expires_at_ms.saturating_sub(now) > 60_000)
        {
            return Ok(state.access_token.clone());
        }
        if !state.refresh_token.is_empty() {
            return self.refresh_locked(&mut state).await;
        }
        if state.access_token.is_empty() {
            return Err(SpotifyError::MissingToken);
        }
        Ok(state.access_token.clone())
    }

    /// Called after an HTTP 401. Refreshes only if another task has not already
    /// replaced `failed_token`.
    pub async fn refresh_after_unauthorized(&self, failed_token: &str) -> Result<String, SpotifyError> {
        let mut state = self.inner.state.lock().await;
        if state.access_token != failed_token && !state.access_token.is_empty() {
            return Ok(state.access_token.clone());
        }
        if !state.refresh_token.is_empty() {
            return self.refresh_locked(&mut state).await;
        }
        Ok(state.access_token.clone())
    }
}

fn form_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{:02X}", b),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::login::{read_session, write_session, StoredSession};

    #[test]
    fn a_session_that_could_not_be_written_is_written_later() {
        let dir = std::env::temp_dir().join(format!("flywave-rotation-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (path, blocked) = (dir.join("session.json"), dir.join("session.json.tmp"));
        let on_disk = || read_session(&path).map(|s| s.refresh_token);
        let stored = StoredSession { refresh_token: "one".into(), username: Some("me".into()), ..Default::default() };
        write_session(&path, &stored).unwrap();
        let mut state = SessionState::new("a".into(), 1, "one".into());

        // Two renewals while the file cannot be written.
        fs::create_dir(&blocked).unwrap();
        for next in ["two", "three"] {
            state.refresh_token = next.into();
            state.save(&path, 100);
            assert_eq!(state.save_at, Some(100 + SAVE_AGAIN_MS));
        }
        assert_eq!(on_disk().as_deref(), Some("one"));
        fs::remove_dir(&blocked).unwrap();
        state.save(&path, 9_000);
        assert_eq!((on_disk().as_deref(), state.save_at), (Some("three"), None));
        assert_eq!(read_session(&path).unwrap().username.as_deref(), Some("me"));

        // A file that cannot be read now is not a session that was closed.
        fs::rename(&path, dir.join("away")).unwrap();
        fs::create_dir(&path).unwrap();
        state.refresh_token = "four".into();
        state.save(&path, 0);
        assert!(state.save_at.is_some());
        fs::remove_dir(&path).unwrap();
        fs::rename(dir.join("away"), &path).unwrap();
        state.save(&path, 0);
        assert_eq!(on_disk().as_deref(), Some("four"));

        // Another account signed in, or nobody: it stays so.
        write_session(&path, &StoredSession { refresh_token: "other".into(), ..stored }).unwrap();
        state.refresh_token = "five".into();
        state.save(&path, 0);
        assert_eq!((on_disk().as_deref(), state.save_at), (Some("other"), None));
        fs::remove_file(&path).unwrap();
        state.save(&path, 0);
        assert!(!path.exists() && state.save_at.is_none());
        let _ = fs::remove_dir_all(&dir);
    }
}

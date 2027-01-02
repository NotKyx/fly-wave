use crate::auth::AuthSession;
use crate::error::SpotifyError;
use reqwest::header::{ACCEPT, ACCEPT_LANGUAGE, AUTHORIZATION, CONTENT_TYPE, USER_AGENT};
use reqwest::Method;
use serde_json::Value;
use flywave_proto::USER_AGENT as SPOTIFY_UA;
use std::sync::atomic::{AtomicU8, Ordering};

pub const SPOTIFY_DESKTOP_VERSION: &str = flywave_proto::DESKTOP_VERSION;
pub const SPOTIFY_USER_AGENT: &str = SPOTIFY_UA;

static LANGUAGE: AtomicU8 = AtomicU8::new(0);
const LANGUAGES: [&str; 5] = ["en", "ru", "pl", "de", "es-419"];

/// The language Spotify writes its own titles in, such as `en` or `es-ES`.
/// Every request that follows asks for it.
pub fn set_language(tag: &str) {
    let base = |t: &str| t.split('-').next().unwrap_or_default().to_owned();
    let i = LANGUAGES.iter().position(|l| base(l) == base(tag));
    LANGUAGE.store(i.unwrap_or(0) as u8, Ordering::Relaxed);
}
pub fn language() -> &'static str {
    LANGUAGES[LANGUAGE.load(Ordering::Relaxed) as usize]
}

/// Thin authenticated HTTP client for Spotify spclient / api-partner.
///
/// Can be built either from a static token (`ApiClient::new`) or from a shared
/// auto-refreshing [`AuthSession`] (`ApiClient::from_session`). With a session,
/// requests refresh near expiry and transparently retry once on HTTP 401.
#[derive(Clone)]
pub struct ApiClient {
    http: reqwest::Client,
    token: String,
    session: Option<AuthSession>,
    /// Stands in for every Spotify host.
    #[cfg(test)]
    host: Option<String>,
}

impl ApiClient {
    pub fn new(token: &str) -> Self {
        Self {
            http: build_http(),
            token: token.to_string(),
            session: None,
            #[cfg(test)]
            host: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn for_host(host: String) -> Self {
        Self { host: Some(host), ..Self::new("test") }
    }

    #[cfg(test)]
    fn local(&self, url: &str) -> String {
        match (&self.host, url.splitn(4, '/').nth(3)) {
            (Some(host), Some(path)) => format!("{host}/{path}"),
            _ => url.to_owned(),
        }
    }

    pub fn from_session(session: &AuthSession) -> Self {
        Self {
            http: build_http(),
            token: String::new(),
            session: Some(session.clone()),
            #[cfg(test)]
            host: None,
        }
    }

    async fn bearer(&self) -> Result<String, SpotifyError> {
        if let Some(session) = &self.session {
            return session.token().await;
        }
        if self.token.is_empty() {
            return Err(SpotifyError::MissingToken);
        }
        Ok(self.token.clone())
    }

    async fn send_auth<F>(&self, build: F) -> Result<reqwest::Response, SpotifyError>
    where
        F: Fn(&str) -> reqwest::RequestBuilder,
    {
        let token = self.bearer().await?;
        let resp = build(&token).send().await?;
        if resp.status().as_u16() == 401 {
            if let Some(session) = &self.session {
                if let Ok(new_token) = session.refresh_after_unauthorized(&token).await {
                    if new_token != token {
                        return Ok(build(&new_token).send().await?);
                    }
                }
            }
        }
        Ok(resp)
    }

    pub async fn get_json(&self, url: &str) -> Result<Value, SpotifyError> {
        #[cfg(test)]
        let url = &self.local(url);
        let resp = self
            .send_auth(|token| {
                self.http
                    .get(url)
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .header(ACCEPT, "application/json")
                    .header(USER_AGENT, SPOTIFY_UA)
                    .header(ACCEPT_LANGUAGE, language())
                    .header("App-Platform", "Win32")
                    .header("Spotify-App-Version", SPOTIFY_DESKTOP_VERSION)
            })
            .await?;
        decode_json(resp).await
    }

    pub async fn get_bytes(&self, url: &str, accept: &str) -> Result<Vec<u8>, SpotifyError> {
        self.get_with_headers(url, &[("Accept", accept)]).await
    }

    pub async fn get_with_headers(&self, url: &str, headers: &[(&str, &str)]) -> Result<Vec<u8>, SpotifyError> {
        #[cfg(test)]
        let url = &self.local(url);
        let resp = self
            .send_auth(|token| {
                let mut req = self.http
                    .get(url)
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .header(USER_AGENT, SPOTIFY_UA)
                    .header(ACCEPT_LANGUAGE, language())
                    .header("App-Platform", "Win32")
                    .header("Spotify-App-Version", SPOTIFY_DESKTOP_VERSION);
                for (key, value) in headers {
                    req = req.header(*key, *value);
                }
                req
            })
            .await?;
        decode_bytes(resp).await
    }

    pub async fn post_json(&self, url: &str, body: &Value) -> Result<Value, SpotifyError> {
        #[cfg(test)]
        let url = &self.local(url);
        let resp = self
            .send_auth(|token| {
                self.http
                    .request(Method::POST, url)
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .header(ACCEPT, "application/json")
                    .header(CONTENT_TYPE, "application/json")
                    .header(USER_AGENT, SPOTIFY_UA)
                    .header(ACCEPT_LANGUAGE, language())
                    .header("App-Platform", "Win32")
                    .header("Spotify-App-Version", SPOTIFY_DESKTOP_VERSION)
                    .json(body)
            })
            .await?;
        decode_json(resp).await
    }

    /// Authenticated POST with raw bytes and caller-provided headers. A
    /// `User-Agent` in `headers` overrides the default desktop UA.
    pub async fn post_bytes_with_headers(
        &self,
        url: &str,
        body: Vec<u8>,
        headers: &[(&str, &str)],
    ) -> Result<Vec<u8>, SpotifyError> {
        let has_ua = headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("user-agent"));
        let body = std::sync::Arc::new(body);
        #[cfg(test)]
        let url = &self.local(url);
        let resp = self
            .send_auth(|token| {
                let mut req = self
                    .http
                    .request(Method::POST, url)
                    .header(AUTHORIZATION, format!("Bearer {token}"));
                for (k, v) in headers {
                    req = req.header(*k, *v);
                }
                if !has_ua {
                    req = req.header(USER_AGENT, SPOTIFY_UA);
                }
                req.body((*body).clone())
            })
            .await?;
        decode_bytes(resp).await
    }

    /// Authenticated PUT without a body.
    pub async fn put_empty(&self, url: &str) -> Result<Value, SpotifyError> {
        #[cfg(test)]
        let url = &self.local(url);
        let resp = self
            .send_auth(|token| {
                self.http
                    .request(Method::PUT, url)
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .header(ACCEPT, "application/json")
                    .header(USER_AGENT, SPOTIFY_UA)
                    .header(ACCEPT_LANGUAGE, language())
                    // Spotify asks for it, and it is not sent by itself.
                    .header(reqwest::header::CONTENT_LENGTH, 0)
                    .body(Vec::new())
            })
            .await?;
        decode_json(resp).await
    }

    /// Unauthenticated GET with caller-provided headers (e.g. CDN audio).
    pub async fn get_public_bytes(
        &self,
        url: &str,
        headers: &[(&str, &str)],
    ) -> Result<Vec<u8>, SpotifyError> {
        let has_ua = headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("user-agent"));
        #[cfg(test)]
        let url = &self.local(url);
        let mut req = self.http.request(Method::GET, url);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        if !has_ua {
            req = req.header(USER_AGENT, SPOTIFY_UA);
        }
        let resp = req.send().await?;
        decode_bytes(resp).await
    }
}

fn build_http() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(SPOTIFY_UA)
        .build()
        .expect("build reqwest client")
}

async fn decode_json(resp: reqwest::Response) -> Result<Value, SpotifyError> {
    let bytes = decode_bytes(resp).await?;
    Ok(serde_json::from_slice(&bytes)?)
}

async fn decode_bytes(resp: reqwest::Response) -> Result<Vec<u8>, SpotifyError> {
    let status = resp.status().as_u16();
    let bytes = resp.bytes().await?;
    if !(200..300).contains(&status) {
        let body = String::from_utf8_lossy(&bytes).to_string();
        return Err(SpotifyError::Status { status, body });
    }
    Ok(bytes.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn answers_come_compressed() {
        use std::io::{Read, Write};
        // {"ok":true}
        const ZIPPED: &[u8] = &[31, 139, 8, 0, 0, 0, 0, 0, 0, 255, 171, 86, 202, 207, 86, 178, 42, 41, 42, 77, 173, 5, 0, 144, 95, 212, 167, 11, 0, 0, 0];
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("http://{}", server.local_addr().unwrap());
        let asked = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let mut buf = [0; 4096];
            let n = stream.read(&mut buf).unwrap();
            let head = format!("HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", ZIPPED.len());
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(ZIPPED).unwrap();
            String::from_utf8_lossy(&buf[..n]).to_lowercase()
        });
        let v = ApiClient::for_host(host).get_json("https://spotify.test/a").await.unwrap();
        assert_eq!(v["ok"], true);
        assert!(asked.join().unwrap().contains("accept-encoding: gzip"));
    }

    #[tokio::test]
    #[ignore = "uses the current Spotify session"]
    async fn live_home_language() {
        let session = AuthSession::from_default().await.expect("session");
        let api = ApiClient::from_session(&session);
        for tag in ["en-US", "es-ES", "de", "pl", "ru"] {
            set_language(tag);
            let v = crate::pathfinder::Pathfinder::new(api.clone()).home("", "America/Santiago").await.unwrap();
            let h = crate::catalog::parse_home(&v);
            eprintln!("{tag} ({}): {} | {:?}", language(), h.greeting, h.sections.iter().take(9).map(|s| s.title.as_str()).collect::<Vec<_>>());
        }
        set_language("en");
    }
}

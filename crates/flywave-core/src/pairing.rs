//! Signs a waiting Soloist in to the account of this app. Choosing it once from
//! a Spotify app does the same: the player says what it needs, Spotify gives a
//! code that only that player can use, and the player takes it.
use crate::client::SPOTIFY_USER_AGENT;
use crate::proto::{field_bytes, field_string, first_bytes, parse_fields};
use base64::{prelude::BASE64_STANDARD as B64, Engine};
use serde_json::Value;
use std::time::Duration;

const CLIENT_ID: &str = "65b708073fc0480ea92a077233ca87bd";
const TOKEN_URL: &str = "https://accounts.spotify.com/api/token";
/// Of the protocol that Spotify's apps speak to devices.
const VERSION: &str = "2.10.0";
/// What a device answers when all is well.
const FINE: i64 = 101;

#[derive(Debug)]
pub enum PairError {
    /// The player could not be asked, or not understood.
    Player,
    /// Spotify gave no code. The word is Spotify's own name for the reason.
    Spotify(u16, String),
    /// The player did not take the code.
    Refused(i64),
    Network,
}

impl PairError {
    /// Whether the same can work a little later.
    pub fn is_temporary(&self) -> bool {
        matches!(self, Self::Network | Self::Spotify(401 | 408 | 429 | 500.., _))
    }
}

/// What a player asks for.
#[derive(Debug, PartialEq)]
struct Wanted {
    id: String,
    client: String,
    key: String,
    challenge: String,
}

/// `token` is the access token of this app and `port` where the player waits.
pub async fn pair(token: &str, username: &str, port: u16) -> Result<(), PairError> {
    pair_at(TOKEN_URL, token, username, port).await
}

async fn pair_at(accounts: &str, token: &str, username: &str, port: u16) -> Result<(), PairError> {
    let client = || reqwest::Client::builder().timeout(Duration::from_secs(15));
    // The player is on this computer, whatever proxy there is.
    let near = client().no_proxy().build().map_err(|_| PairError::Player)?;
    let device = format!("http://127.0.0.1:{port}/zc");
    let info = near.get(&device).query(&[("action", "getInfo"), ("version", VERSION)]).send();
    let info: Value = info.await.map_err(|_| PairError::Player)?.json().await.map_err(|_| PairError::Player)?;
    let wanted = read_wanted(info["authInfo"].as_str().unwrap_or_default()).ok_or(PairError::Player)?;

    let far = client().user_agent(SPOTIFY_USER_AGENT).build().map_err(|_| PairError::Network)?;
    let reply = far
        .post(accounts)
        .form(&[
            ("grant_type", "urn:ietf:params:oauth:grant-type:token-exchange"),
            ("client_id", CLIENT_ID),
            ("subject_token", token),
            ("subject_token_type", "urn:ietf:params:oauth:token-type:access_token"),
            ("requested_token_type", "urn:spotify:params:oauth:authorization_code"),
            ("resource", "urn:spotify:resources:connect"),
            ("scope", "streaming"),
            ("audience", &wanted.client),
            ("code_challenge", &wanted.challenge),
            ("code_challenge_method", "S256"),
            ("dpop_jkt", &wanted.key),
        ])
        .send()
        .await
        .map_err(|_| PairError::Network)?;
    let status = reply.status().as_u16();
    let reply: Value = reply.json().await.unwrap_or_default();
    let code = reply["access_token"].as_str().filter(|c| status == 200 && !c.is_empty());
    let code = code.ok_or_else(|| PairError::Spotify(status, reason(&reply)))?;

    let blob = B64.encode(answer(&wanted.id, code));
    let taken = near
        .post(&device)
        .form(&[
            ("action", "addUser"),
            ("userName", username),
            ("blob", &blob),
            ("tokenType", "auth_token"),
            ("version", VERSION),
        ])
        .send();
    let taken: Value = taken.await.map_err(|_| PairError::Player)?.json().await.map_err(|_| PairError::Player)?;
    match taken["status"].as_i64() {
        Some(FINE) => Ok(()),
        other => Err(PairError::Refused(other.unwrap_or_default())),
    }
}

/// Only a short word such as `invalid_grant`: anything else could hold secrets.
fn reason(reply: &Value) -> String {
    let word = reply["error"].as_str().unwrap_or_default();
    let plain = word.len() <= 40 && word.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
    if plain { word.to_owned() } else { String::new() }
}

fn read_wanted(text: &str) -> Option<Wanted> {
    let bytes = B64.decode(text).ok()?;
    let fields = parse_fields(&bytes).ok()?;
    let kind = parse_fields(first_bytes(&fields, 3)?).ok()?;
    let bound = parse_fields(first_bytes(&kind, 1)?).ok()?;
    let text = |b: Option<&[u8]>| String::from_utf8(b?.to_vec()).ok().filter(|t| !t.is_empty());
    Some(Wanted {
        id: text(first_bytes(&fields, 1))?,
        client: text(first_bytes(&fields, 2))?,
        key: text(first_bytes(&bound, 1))?,
        challenge: text(first_bytes(&bound, 2))?,
    })
}

fn answer(id: &str, code: &str) -> Vec<u8> {
    let (mut inner, mut out) = (Vec::new(), Vec::new());
    field_string(&mut inner, 1, code);
    field_string(&mut out, 1, id);
    field_bytes(&mut out, 10, &inner);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::sync::{Arc, Mutex};

    fn asks() -> String {
        let (mut bound, mut kind, mut out) = (Vec::new(), Vec::new(), Vec::new());
        field_string(&mut bound, 1, "thumb");
        field_string(&mut bound, 2, "challenge");
        field_bytes(&mut kind, 1, &bound);
        field_string(&mut out, 1, "request-1");
        field_string(&mut out, 2, "player");
        field_bytes(&mut out, 3, &kind);
        B64.encode(out)
    }

    /// Answers each request with the next of `replies` and keeps what was asked.
    fn server(replies: Vec<(u16, String)>) -> (u16, Arc<Mutex<Vec<String>>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        std::thread::spawn(move || {
            for (status, body) in replies {
                let Ok((mut stream, _)) = listener.accept() else { return };
                let mut got = String::new();
                let mut part = [0; 4096];
                loop {
                    let n = stream.read(&mut part).unwrap_or(0);
                    got += &String::from_utf8_lossy(&part[..n]);
                    let whole = got.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                        let head = head.to_lowercase();
                        let len = head.split("content-length: ").nth(1).and_then(|l| l.lines().next()?.parse().ok());
                        body.len() >= len.unwrap_or(0)
                    });
                    if n == 0 || whole {
                        break;
                    }
                }
                log.lock().unwrap().push(got);
                let _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        (port, asked)
    }

    #[tokio::test]
    async fn a_code_for_that_player_is_handed_to_it() {
        let info = format!(r#"{{"status":101,"authInfo":"{}"}}"#, asks());
        let (port, device) = server(vec![(200, info), (200, r#"{"status":101}"#.into())]);
        let (far, spotify) = server(vec![(200, r#"{"access_token":"the-code"}"#.into())]);
        pair_at(&format!("http://127.0.0.1:{far}/"), "my-token", "me", port).await.unwrap();
        let spotify = spotify.lock().unwrap()[0].clone();
        for part in ["audience=player", "code_challenge=challenge", "dpop_jkt=thumb", "subject_token=my-token"] {
            assert!(spotify.contains(part), "{part}");
        }
        let device = device.lock().unwrap().clone();
        assert!(device[0].starts_with("GET /zc?action=getInfo"));
        let blob = device[1].split("blob=").nth(1).unwrap().split('&').next().unwrap();
        let blob = B64.decode(blob.replace("%2B", "+").replace("%2F", "/").replace("%3D", "=")).unwrap();
        let fields = parse_fields(&blob).unwrap();
        assert_eq!(first_bytes(&fields, 1), Some(&b"request-1"[..]));
        let code = parse_fields(first_bytes(&fields, 10).unwrap()).unwrap();
        assert_eq!(first_bytes(&code, 1), Some(&b"the-code"[..]));
        assert!(device[1].contains("userName=me") && !device[1].contains("my-token"), "the token stays here");
    }

    #[tokio::test]
    async fn a_refusal_says_whose_it_is() {
        let info = format!(r#"{{"authInfo":"{}"}}"#, asks());
        let (port, device) = server(vec![(200, info.clone())]);
        let (far, _) = server(vec![(400, r#"{"error":"invalid_grant","access_token":"x"}"#.into())]);
        let said = pair_at(&format!("http://127.0.0.1:{far}/"), "t", "me", port).await;
        assert!(matches!(said, Err(PairError::Spotify(400, why)) if why == "invalid_grant"));
        assert_eq!(device.lock().unwrap().len(), 1, "the player is left as it was");

        let (port, _) = server(vec![(200, info), (200, r#"{"status":203}"#.into())]);
        let (far, _) = server(vec![(200, r#"{"access_token":"c"}"#.into())]);
        let said = pair_at(&format!("http://127.0.0.1:{far}/"), "t", "me", port).await;
        assert!(matches!(said, Err(PairError::Refused(203))));

        // An older player, which only takes the way of the phone.
        let (port, _) = server(vec![(200, r#"{"status":101}"#.into())]);
        assert!(matches!(pair_at("http://127.0.0.1:1/", "t", "me", port).await, Err(PairError::Player)));
    }

    #[test]
    fn odd_requests_and_reasons_are_left_out() {
        assert_eq!(read_wanted(&asks()).unwrap().client, "player");
        for bad in ["", "%%%", "CgE=", &B64.encode([0xff, 0xff])] {
            assert_eq!(read_wanted(bad), None);
        }
        assert_eq!(reason(&serde_json::json!({"error": "BQsecret token"})), "");
    }
}

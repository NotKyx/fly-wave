//! Crossfade, which Spotify keeps in the account: every Spotify app and
//! Soloist follow the same value, and are told when it changes.

use crate::client::ApiClient;
use crate::error::SpotifyError;
use crate::proto::{field_bytes, field_varint, first_bytes, first_varint, parse_fields};
use flywave_proto::endpoints::{PATH_PLAYBACK_SETTINGS, SPCLIENT_BASE};

/// The longest that Spotify offers, in seconds.
pub const MAX_SECONDS: u8 = 12;

// `FieldId` in Spotify's playback-settings.proto.
const ON: u32 = 10;
const DURATION_MS: u32 = 11;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crossfade {
    pub on: bool,
    pub seconds: u8,
}

impl Default for Crossfade {
    /// What an account has before it is ever changed.
    fn default() -> Self {
        Self { on: false, seconds: 5 }
    }
}

pub async fn load(api: &ApiClient) -> Result<Crossfade, SpotifyError> {
    let mut body = Vec::new();
    field_bytes(&mut body, 4, &[ON as u8, DURATION_MS as u8]);
    parse(&post(api, "GetSettings", body).await?)
}

pub async fn save(api: &ApiClient, value: Crossfade) -> Result<(), SpotifyError> {
    post(api, "WriteUserSettingValue", write(value)).await.map(drop)
}

async fn post(api: &ApiClient, method: &str, body: Vec<u8>) -> Result<Vec<u8>, SpotifyError> {
    const PROTOBUF: &str = "application/x-protobuf";
    api.post_bytes_with_headers(
        &format!("{SPCLIENT_BASE}{PATH_PLAYBACK_SETTINGS}{method}"),
        body,
        &[("Content-Type", PROTOBUF), ("Accept", PROTOBUF), ("App-Platform", "Win32")],
    )
    .await
}

/// `GetSettingsResponse`: the account's own settings are its third field.
fn parse(raw: &[u8]) -> Result<Crossfade, SpotifyError> {
    let mut out = Crossfade::default();
    for field in parse_fields(raw)?.iter().filter(|f| f.num == 3 && f.wire == 2) {
        let field = parse_fields(field.bytes)?;
        if first_varint(&field, 4).is_some_and(|cleared| cleared != 0) {
            continue;
        }
        let value = parse_fields(first_bytes(&field, 2).unwrap_or_default())?;
        match first_varint(&field, 1).map(|id| id as u32) {
            Some(ON) => out.on = first_varint(&value, 2).is_some_and(|on| on != 0),
            Some(DURATION_MS) => {
                if let Some(ms) = first_varint(&value, 3) {
                    out.seconds = (ms.min(60_000) as f32 / 1000.).round() as u8;
                }
            }
            _ => {}
        }
    }
    out.seconds = out.seconds.clamp(1, MAX_SECONDS);
    Ok(out)
}

/// `WriteUserSettingValueRequest`. The seconds stay as they are when it is
/// turned off, as in Spotify.
fn write(value: Crossfade) -> Vec<u8> {
    let mut body = Vec::new();
    let mut put = |id: u32, kind: u32, value: u64| {
        let (mut inner, mut field) = (Vec::new(), Vec::new());
        field_varint(&mut inner, kind, value);
        field_varint(&mut field, 1, id.into());
        field_bytes(&mut field, 2, &inner);
        field_bytes(&mut body, 1, &field);
    };
    put(ON, 2, value.on.into());
    if value.on {
        put(DURATION_MS, 3, u64::from(value.seconds.clamp(1, MAX_SECONDS)) * 1000);
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The answer to `GetSettings` with the fields of a write in it.
    fn answer(written: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for field in parse_fields(written).unwrap() {
            field_bytes(&mut out, 3, field.bytes);
        }
        out
    }

    #[test]
    fn what_is_written_is_what_is_read() {
        for seconds in [1, 7, 12] {
            let value = Crossfade { on: true, seconds };
            assert_eq!(parse(&answer(&write(value))).unwrap(), value);
        }
        // Field{id: 10, value{bool: true}}, Field{id: 11, value{int: 12000}}.
        let on = write(Crossfade { on: true, seconds: 12 });
        assert_eq!(on, [10, 6, 8, 10, 18, 2, 16, 1, 10, 7, 8, 11, 18, 3, 24, 224, 93]);
        // Off has to be said, and says nothing about the seconds.
        let off = write(Crossfade { on: false, seconds: 7 });
        assert_eq!(off, [10, 6, 8, 10, 18, 2, 16, 0]);
    }

    #[test]
    fn an_account_that_never_changed_it_has_it_off() {
        assert_eq!(parse(&[]).unwrap(), Crossfade::default());
        // A value that was cleared does not count.
        let cleared = [26, 8, 8, 10, 18, 2, 16, 1, 32, 1];
        assert!(!parse(&cleared).unwrap().on);
        assert!(parse(&[26, 9, 8]).is_err());
    }

    /// Only reads, and never renews the session, which the open app uses.
    #[tokio::test]
    #[ignore = "reads the account's crossfade from Spotify"]
    async fn the_account_says_its_crossfade() {
        let session = crate::load_stored_session().expect("no session");
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
        let left = session.expires_at_ms.saturating_sub(now.as_millis() as u64) / 1000;
        assert!(left > 60, "the token is old: open Fly Wave for a moment");
        match load(&ApiClient::new(&session.access_token)).await {
            Ok(value) => println!("crossfade on: {}, seconds: {}", value.on, value.seconds),
            Err(SpotifyError::Status { status, .. }) => panic!("Spotify answered {status}"),
            Err(_) => panic!("no answer that can be read"),
        }
    }
}

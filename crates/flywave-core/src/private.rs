//! The private session, which Spotify keeps in the account: what is played
//! meanwhile stays out of the profile. It ends by itself after some hours.

use crate::client::ApiClient;
use crate::error::SpotifyError;
use crate::proto::{field_bytes, field_string};
use flywave_proto::endpoints::SPCLIENT_BASE;

/// How long it lasts when nobody ends it, in seconds, as in Spotify's own apps.
pub const LASTS: u64 = 6 * 60 * 60;

pub async fn set(api: &ApiClient, on: bool) -> Result<(), SpotifyError> {
    const PROTOBUF: &str = "application/x-protobuf";
    api.put_bytes_with_headers(
        &format!("{SPCLIENT_BASE}/clientsettings/api/v1/"),
        request(on),
        &[("Content-Type", PROTOBUF), ("Accept", PROTOBUF), ("App-Platform", "Win32")],
    )
    .await
    .map(drop)
}

/// The setting's name, and the seconds it lasts as text. None of them ends it.
fn request(on: bool) -> Vec<u8> {
    let (mut value, mut body) = (Vec::new(), Vec::new());
    field_string(&mut value, 4, &if on { LASTS } else { 0 }.to_string());
    field_string(&mut body, 1, "private-session-duration");
    field_bytes(&mut body, 2, &value);
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_asked_for_as_spotify_does() {
        assert_eq!(request(true), b"\x0a\x18private-session-duration\x12\x07\x22\x0521600");
        assert_eq!(request(false), b"\x0a\x18private-session-duration\x12\x03\x22\x010");
    }
}

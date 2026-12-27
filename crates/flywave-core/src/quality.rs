//! The sound quality that Spotify keeps for each device. Soloist follows it, and
//! not its own settings file, in the accounts that Spotify has moved over.

use crate::client::ApiClient;
use crate::error::SpotifyError;
use flywave_proto::endpoints::{PATH_PLAYBACK_SETTINGS, SPCLIENT_BASE};
use serde_json::json;

/// `level` as Spotify counts them: 0 leaves the choice to it, 2 is 96 kbps, 3 is
/// 160, 4 is 320 and 6 is lossless, which is 5 in Soloist's file.
pub async fn save(api: &ApiClient, device: &str, level: u8) -> Result<(), SpotifyError> {
    let body = json!({
        "device_descriptor": {"device_id": device},
        "field": [{"id": "AUDIO_QUALITY", "value": {"int_value": level}}],
    });
    api.post_bytes_with_headers(
        &format!("{SPCLIENT_BASE}{PATH_PLAYBACK_SETTINGS}WriteDeviceValue"),
        body.to_string().into_bytes(),
        &[("Content-Type", "application/json"), ("Accept", "application/json"), ("App-Platform", "Win32")],
    )
    .await
    .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[tokio::test]
    async fn the_quality_goes_to_the_device_it_is_for() {
        for (answer, taken) in [("200 OK", true), ("404 Not Found", false)] {
            let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let host = format!("http://{}", server.local_addr().unwrap());
            let asked = std::thread::spawn(move || {
                let (mut stream, _) = server.accept().unwrap();
                let (mut got, mut buf) = (Vec::new(), [0; 4096]);
                while !got.ends_with(b"}") {
                    let n = stream.read(&mut buf).unwrap();
                    assert!(n > 0, "it ended early");
                    got.extend_from_slice(&buf[..n]);
                }
                let head = format!("HTTP/1.1 {answer}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                stream.write_all(head.as_bytes()).unwrap();
                String::from_utf8(got).unwrap()
            });
            assert_eq!(save(&ApiClient::for_host(host), "own", 6).await.is_ok(), taken);
            let asked = asked.join().unwrap();
            let (head, body) = asked.split_once("\r\n\r\n").unwrap();
            assert!(head.starts_with("POST /playback-settings/") && head.contains("Service/WriteDeviceValue HTTP"));
            assert!(head.to_lowercase().contains("content-type: application/json"));
            let body: serde_json::Value = serde_json::from_str(body).unwrap();
            assert_eq!(body["device_descriptor"]["device_id"], "own");
            assert_eq!(body["field"], json!([{"id": "AUDIO_QUALITY", "value": {"int_value": 6}}]));
        }
    }
}

//! Mixed playlists: whether Spotify plays the songs of one into each other, and
//! what its own apps show then: how fast and in which key each song is, and how
//! it goes over to the next one. Only read here; Soloist does the mixing.
use crate::client::ApiClient;
use crate::error::SpotifyError;
use crate::proto::{field_bytes, field_string, field_varint, first_bytes, first_varint, parse_fields};
use base64::{prelude::BASE64_STANDARD as B64, Engine};
use flywave_proto::endpoints::{PATH_PLAYLIST_V2, SPCLIENT_BASE};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const EXTENSIONS: &str = "/extended-metadata/v0/extended-metadata";
/// Kinds of extended metadata.
const MIX_STATE: u64 = 225;
const AUDIO_ATTRIBUTES: u64 = 222;
const MIXABILITY: u64 = 219;
/// Songs asked about at once.
const AT_ONCE: usize = 300;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tone {
    pub bpm: f32,
    /// As DJs name it, such as `9B`.
    pub key: String,
    /// The color Spotify gives that key, as `0xrrggbb`.
    pub color: u32,
}

/// How a song goes over to the next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seam {
    /// Nobody chose it: the player does.
    Auto,
    Custom,
    /// They follow each other as in any list.
    Cut,
}

#[derive(Clone, Debug, Default)]
pub struct Mix {
    pub tones: HashMap<String, Tone>,
    /// By both songs: when another one came between them it no longer counts.
    pub seams: HashMap<(String, String), Seam>,
    /// Songs that Spotify never mixes.
    pub fixed: HashSet<String>,
}

impl Mix {
    pub fn tone(&self, uri: &str) -> Option<&Tone> {
        self.tones.get(uri)
    }
    pub fn seam(&self, from: &str, to: &str) -> Seam {
        let both = (from.to_owned(), to.to_owned());
        let fixed = self.fixed.contains(from) || self.fixed.contains(to);
        let usual = if fixed { Seam::Cut } else { Seam::Auto };
        self.seams.get(&both).copied().unwrap_or(usual)
    }
}

/// `None` for a list that is not mixed, which takes one short answer to know.
pub async fn load_mix(api: &ApiClient, playlist: &str) -> Result<Option<Mix>, SpotifyError> {
    let state = extensions(api, MIX_STATE, &[playlist.to_owned()]).await?;
    let on = |b: &[u8]| parse_fields(b).is_ok_and(|f| first_varint(&f, 1) == Some(1));
    if !state.iter().any(|(uri, b)| uri == playlist && on(b)) {
        return Ok(None);
    }
    let id = playlist.strip_prefix("spotify:playlist:").unwrap_or(playlist);
    let url = format!("{SPCLIENT_BASE}{PATH_PLAYLIST_V2}{id}?format=json");
    let headers = [("Accept", "application/json"), ("spotify-apply-lenses", "auto")];
    let list: Value = serde_json::from_slice(&api.get_with_headers(&url, &headers).await?)?;
    let (songs, seams) = read_list(&list);
    let mut tones = HashMap::new();
    for some in songs.chunks(AT_ONCE) {
        // The transitions are worth showing without them.
        let Ok(found) = extensions(api, AUDIO_ATTRIBUTES, some).await else {
            break;
        };
        tones.extend(found.into_iter().filter_map(|(uri, b)| Some((uri, read_tone(&b)?))));
    }
    let mut fixed = HashSet::new();
    let mut can = false;
    for some in songs.chunks(AT_ONCE) {
        let Ok(found) = extensions(api, MIXABILITY, some).await else {
            break;
        };
        for (uri, b) in found {
            if on(&b) {
                can = true;
            } else {
                fixed.insert(uri);
            }
        }
    }
    // A mixed list has songs to mix, so without one the answer means something else.
    if !can {
        fixed.clear();
    }
    Ok(Some(Mix { tones, seams, fixed }))
}

fn read_list(list: &Value) -> (Vec<String>, HashMap<(String, String), Seam>) {
    let mut songs = Vec::new();
    let mut seams = HashMap::new();
    for item in list["contents"]["items"].as_array().into_iter().flatten() {
        let uri = item["uri"].as_str().unwrap_or_default();
        if uri.starts_with("spotify:track:") {
            songs.push(uri.to_owned());
        }
        let attributes = item["attributes"]["formatAttributes"].as_array();
        let recipe = attributes
            .into_iter()
            .flatten()
            .find(|a| a["key"] == "automix.auto_transition_recipe")
            .and_then(|a| read_recipe(a["value"].as_str()?));
        if let Some((from, to, seam)) = recipe {
            seams.insert((from, to), seam);
        }
    }
    songs.sort_unstable();
    songs.dedup();
    (songs, seams)
}

/// The two songs of a transition that somebody saved, and what became of it.
fn read_recipe(text: &str) -> Option<(String, String, Seam)> {
    let bytes = B64.decode(text).ok()?;
    let recipe = parse_fields(&bytes).ok()?;
    let overlap = parse_fields(first_bytes(&recipe, 1)?).ok()?;
    let song = |field| String::from_utf8(first_bytes(&overlap, field)?.to_vec()).ok();
    let style = first_bytes(&recipe, 2).and_then(|b| first_varint(&parse_fields(b).ok()?, 1));
    let seam = if style.is_some_and(|id| id != 0) { Seam::Custom } else { Seam::Cut };
    Some((song(10)?, song(11)?, seam))
}

fn read_tone(bytes: &[u8]) -> Option<Tone> {
    let fields = parse_fields(bytes).ok()?;
    let bpm = fields.iter().find(|f| f.num == 1 && f.wire == 1)?;
    let bpm = f64::from_le_bytes(bpm.bytes.try_into().ok()?) as f32;
    let name = |b| {
        let key = parse_fields(first_bytes(&parse_fields(b).ok()?, 3)?).ok()?;
        let text = |field| std::str::from_utf8(first_bytes(&key, field)?).ok();
        let color = u32::from_str_radix(text(2)?.strip_prefix('#')?, 16).ok()?;
        Some((text(1)?.to_owned(), color & 0xff_ffff))
    };
    let (key, color) = first_bytes(&fields, 2).and_then(name).unwrap_or_default();
    (bpm.is_finite() && bpm > 0.).then_some(Tone { bpm, key, color })
}

/// What Spotify knows of one kind about each of these. Leaves out the ones that
/// it knows nothing of.
async fn extensions(api: &ApiClient, kind: u64, uris: &[String]) -> Result<Vec<(String, Vec<u8>)>, SpotifyError> {
    let mut query = Vec::new();
    field_varint(&mut query, 1, kind);
    let mut body = Vec::new();
    field_bytes(&mut body, 1, &[]);
    for uri in uris {
        let mut entity = Vec::new();
        field_string(&mut entity, 1, uri);
        field_bytes(&mut entity, 2, &query);
        field_bytes(&mut body, 2, &entity);
    }
    let headers = [
        ("Content-Type", "application/protobuf"),
        ("Accept", "application/protobuf"),
        ("App-Platform", "Win32"),
    ];
    let reply = api.post_bytes_with_headers(&format!("{SPCLIENT_BASE}{EXTENSIONS}"), body, &headers).await?;
    let mut found = Vec::new();
    for group in parse_fields(&reply)?.iter().filter(|f| f.num == 2 && f.wire == 2) {
        for one in parse_fields(group.bytes)?.iter().filter(|f| f.num == 3 && f.wire == 2) {
            let one = parse_fields(one.bytes)?;
            let uri = first_bytes(&one, 2).map(|b| String::from_utf8_lossy(b).into_owned());
            let Some((uri, any)) = uri.zip(first_bytes(&one, 3)) else {
                continue;
            };
            let value = first_bytes(&parse_fields(any)?, 2).unwrap_or_default().to_vec();
            found.push((uri, value));
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    fn text(field: u32, value: &str) -> Vec<u8> {
        let mut out = Vec::new();
        field_string(&mut out, field, value);
        out
    }
    fn inside(field: u32, parts: &[Vec<u8>]) -> Vec<u8> {
        let mut out = Vec::new();
        field_bytes(&mut out, field, &parts.concat());
        out
    }
    fn number(field: u32, value: u64) -> Vec<u8> {
        let mut out = Vec::new();
        field_varint(&mut out, field, value);
        out
    }
    fn tone(bpm: f64, key: &str, color: &str) -> Vec<u8> {
        let mut out = vec![1 << 3 | 1];
        out.extend(bpm.to_le_bytes());
        out.extend(inside(2, &[text(1, "G"), number(2, 2), inside(3, &[text(1, key), text(2, color)])]));
        out
    }
    fn reply(uri: &str, value: Vec<u8>) -> Vec<u8> {
        let any = inside(3, &[text(1, "type.googleapis.com/x"), inside(2, &[value])]);
        inside(2, &[number(2, 1), inside(3, &[inside(1, &[number(1, 200)]), text(2, uri), any])])
    }
    fn recipe(from: &str, to: &str, style: Option<u64>) -> String {
        let overlap = inside(1, &[number(3, 254_836), text(10, from), text(11, to)]);
        let preset = inside(2, &[style.map(|id| number(1, id)).unwrap_or_default()]);
        B64.encode([overlap, preset, number(3, 1)].concat())
    }

    #[test]
    fn speed_and_key_are_read() {
        let t = read_tone(&tone(185.82, "9B", "#cb90ff")).unwrap();
        assert_eq!((t.bpm.round(), t.key.as_str(), t.color), (186., "9B", 0xcb90ff));
        // Spotify may know only one of them, or send something else.
        let mut only = vec![1 << 3 | 1];
        only.extend(128f64.to_le_bytes());
        assert_eq!(read_tone(&only), Some(Tone { bpm: 128., ..Default::default() }));
        assert_eq!(read_tone(&tone(128., "9B", "purple")).unwrap().key, "");
        for bad in [vec![], vec![0xff], tone(0., "9B", "#cb90ff"), tone(f64::NAN, "9B", "#cb90ff")] {
            assert_eq!(read_tone(&bad), None);
        }
    }

    #[test]
    fn a_saved_transition_belongs_to_its_two_songs() {
        let (a, b, c) = ("spotify:track:a", "spotify:track:b", "spotify:track:c");
        let item = |uri: &str, recipe: Option<String>| {
            let saved = recipe.map(|r| json!({"key": "automix.auto_transition_recipe", "value": r}));
            json!({"uri": uri, "attributes": {"formatAttributes": saved.into_iter().collect::<Vec<_>>()}})
        };
        let list = json!({"contents": {"items": [
            item(a, Some(recipe(a, b, Some(1)))), item(b, Some(recipe(b, c, None))), item(c, None),
            item(a, Some("no recipe".into())), item("spotify:local:x", None),
        ]}});
        let (songs, seams) = read_list(&list);
        assert_eq!(songs, [a, b, c]);
        let mix = Mix { seams, ..Default::default() };
        assert_eq!((mix.seam(a, b), mix.seam(b, c)), (Seam::Custom, Seam::Cut));
        assert_eq!(mix.seam(c, a), Seam::Auto);
        assert_eq!(mix.seam(a, c), Seam::Auto, "another song follows now");
        let mix = Mix { fixed: [c.to_owned()].into(), ..mix };
        assert_eq!((mix.seam(a, c), mix.seam(c, a)), (Seam::Cut, Seam::Cut), "it is never mixed");
        assert_eq!((mix.seam(a, b), mix.seam(b, a)), (Seam::Custom, Seam::Auto));
        assert!(read_list(&json!({})).0.is_empty());
    }

    /// Every playlist that opens asks this, so an ordinary one asks no more.
    #[tokio::test]
    async fn an_ordinary_list_takes_one_question() {
        use std::io::{Read, Write};
        let (list, song, other) = ("spotify:playlist:a", "spotify:track:a", "spotify:track:b");
        for (mixed, mixes) in [(false, false), (true, false), (true, true)] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let host = format!("http://{}", listener.local_addr().unwrap());
            let asked = Arc::new(Mutex::new(Vec::new()));
            let log = asked.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { return };
                    let mut got = vec![0; 8192];
                    let n = stream.read(&mut got).unwrap_or(0);
                    let line = String::from_utf8_lossy(&got[..n]).lines().next().unwrap_or_default().to_owned();
                    let answer = match log.lock().unwrap().len() {
                        0 => reply(list, if mixed { number(1, 1) } else { vec![] }),
                        1 => json!({"contents": {"items": [{"uri": song}, {"uri": other}]}}).to_string().into_bytes(),
                        2 => reply(song, tone(128., "10A", "#beceff")),
                        _ => [
                            reply(song, vec![]),
                            reply(other, if mixes { number(1, 1) } else { vec![] }),
                        ].concat(),
                    };
                    log.lock().unwrap().push(line);
                    let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", answer.len());
                    let _ = stream.write_all(&[head.into_bytes(), answer].concat());
                }
            });
            let mix = load_mix(&ApiClient::for_host(host), list).await.unwrap();
            let asked = asked.lock().unwrap();
            assert_eq!(asked.len(), if mixed { 4 } else { 1 }, "{asked:?}");
            assert_eq!(mix.as_ref().and_then(|m| m.tone(song)).map(|t| t.key.as_str()), mixed.then_some("10A"));
            let seam = mix.as_ref().map(|m| m.seam(song, other));
            // When no song can be mixed the answer is not to be trusted.
            assert_eq!(seam, mixed.then_some(if mixes { Seam::Cut } else { Seam::Auto }));
        }
    }
}

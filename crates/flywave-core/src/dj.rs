//! Spotify DJ: Lexicon pages for radio, playlist signals for typed requests.
use crate::{
    catalog::{load_tracks, ImageSource, Track},
    proto::*,
    ApiClient, SpClient, SpotifyError,
};
use base64::{prelude::BASE64_STANDARD as B64, Engine};
use flywave_proto::endpoints::SPCLIENT_BASE;
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::Duration,
};

pub const URI: &str = "spotify:playlist:37i9dQZF1EYkqdzj48dyYq";
pub const UNAVAILABLE: &str = "DJ is unavailable for this account or region.";
const SESSION: &str = "lexicon-session-provider/context-resolve/v2/session";
const NEXT: &str = "list-next-page";
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone)]
pub struct Clip {
    audio: Arc<Vec<u8>>,
    pub text: Arc<str>,
}
impl std::fmt::Debug for Clip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DJ audio")
    }
}
impl Clip {
    pub fn from_mp3(bytes: Vec<u8>, text: String) -> Self {
        Self {
            audio: Arc::new(bytes),
            text: text.into(),
        }
    }

    pub fn decode(&self) -> std::result::Result<flywave_audio::DecodedAudio, String> {
        let mut audio = flywave_audio::decode((*self.audio).clone(), "mp3")?;
        level_voice(&mut audio.samples, audio.sample_rate as usize * audio.channels as usize);
        Ok(audio)
    }
}

/// Brings the voice up to the level songs have. Spotify sends it some 10 dB
/// quieter; it is only raised as far as its loudest moment allows.
fn level_voice(samples: &mut [f32], per_second: usize) {
    const TARGET_DB: f32 = -16.;
    let blocks: Vec<f32> = samples
        .chunks((per_second * 2 / 5).max(1))
        .map(|b| b.iter().map(|x| x * x).sum::<f32>() / b.len() as f32)
        .filter(|power| *power > 1e-5) // not the pauses
        .collect();
    let peak = samples.iter().fold(0f32, |m, x| m.max(x.abs()));
    if blocks.is_empty() || peak <= 0. {
        return;
    }
    let mean = 10. * (blocks.iter().sum::<f32>() / blocks.len() as f32).log10();
    let gain = 10f32.powf((TARGET_DB - mean) / 20.).min(0.89 / peak);
    if gain > 1. {
        samples.iter_mut().for_each(|x| *x *= gain);
    }
}

pub struct Page {
    pub tracks: Vec<Track>,
    pub next: Option<Cursor>,
    pub missed_voice: bool,
    /// What the DJ says instead of its introduction when the listener asked
    /// for something else.
    pub jump: Option<Track>,
}

#[derive(Clone)]
pub struct Cursor(Source);
#[derive(Clone)]
enum Source {
    Radio(String),
    Request {
        revision: Value,
        action: Value,
        ids: Vec<String>,
        market: String,
    },
}

#[derive(Default)]
struct Line {
    ssml: String,
    provider: String,
    voice: String,
    image: String,
    /// The DJ's name, which depends on the account.
    artist: String,
}

fn nested(buf: &[u8], tag: u32) -> Option<&[u8]> {
    first_bytes(&parse_fields(buf).ok()?, tag)
}

impl Line {
    fn metadata(v: &Value, slot: &str) -> Option<Self> {
        let value = |k: &str| {
            v[format!("narration.{slot}.{k}")]
                .as_str()
                .unwrap_or("")
                .to_owned()
        };
        let ssml = value("ssml");
        (!ssml.is_empty()).then(|| Self {
            ssml,
            provider: value("tts_provider"),
            voice: value("voice"),
            image: value("image"),
            artist: value("artist"),
        })
    }

    fn auxiliary(attrs: &Value, slot: u32) -> Option<Self> {
        let encoded = attrs["formatAttributes"]
            .as_array()?
            .iter()
            .find(|kv| kv["key"] == "auxiliary_media")?["value"]
            .as_str()?;
        if encoded.len() > 200_000 {
            return None;
        }
        let data = B64.decode(encoded).ok()?;
        let item = nested(nested(&data, slot)?, 1)?;
        let tts = nested(nested(item, 2)?, 1)?;
        let value = |n| String::from_utf8_lossy(nested(tts, n).unwrap_or_default()).into_owned();
        let ssml = value(2);
        (!ssml.is_empty()).then(|| Self {
            ssml,
            voice: value(3),
            provider: value(4),
            ..Default::default()
        })
    }

    fn request(&self) -> Vec<u8> {
        let mut b = Vec::new();
        field_string(&mut b, 2, &self.ssml);
        field_varint(&mut b, 3, 5); // MP3
        let voice = self.voice.trim_start_matches("VOICE").parse().unwrap_or(1);
        field_varint(&mut b, 5, voice);
        let provider = match self.provider.as_str() {
            "CLOUD_TTS" => 1,
            "READSPEAKER" => 2,
            "POLLY" => 3,
            "WELL_SAID" => 4,
            "SONANTIC_DEPRECATED" => 5,
            "OPENAI" => 7,
            "SONANTIC_LARGE" => 8,
            "ELEVEN_LABS" => 9,
            _ => 6,
        };
        field_varint(&mut b, 6, provider);
        field_varint(&mut b, 7, 44100);
        b
    }

    async fn track(self, api: &ApiClient) -> Option<Track> {
        static ID: AtomicU64 = AtomicU64::new(1);
        // reqwest follows Spotify's 303 to the audio CDN, stripping Authorization.
        let bytes = api
            .post_bytes_with_headers(
                &format!("{SPCLIENT_BASE}/client-tts/v1/fulfill"),
                self.request(),
                &[("Content-Type", "application/x-protobuf")],
            )
            .await
            .ok()?;
        if bytes.is_empty() || bytes.len() > 8_000_000 {
            return None;
        }
        let mut track = Track {
            uri: format!("rustify:dj:{}", ID.fetch_add(1, Ordering::Relaxed)),
            title: "DJ is speaking".into(),
            artist_names: if self.artist.is_empty() {
                "Spotify DJ".into()
            } else {
                self.artist
            },
            color: Some(0x1352f7),
            playable: true,
            narration: Some(Clip::from_mp3(
                bytes,
                crate::catalog::strip_html(&self.ssml),
            )),
            ..Default::default()
        };
        if self.image.starts_with("https://i.scdn.co/") {
            track.art.sources.push(ImageSource {
                url: self.image,
                ..Default::default()
            });
        }
        Some(track)
    }
}

fn failed(e: SpotifyError) -> &'static str {
    match e {
        SpotifyError::Status {
            status: 403 | 404, ..
        } => UNAVAILABLE,
        SpotifyError::Status { status: 429, .. } => "Spotify is busy. Try again in a minute.",
        _ => "Couldn’t reach Spotify DJ. Try again.",
    }
}

fn page_url(v: &Value) -> Option<String> {
    trusted(v["next_page_url"].as_str()?.strip_prefix("hm://")?)
}
fn trusted(path: &str) -> Option<String> {
    let tail = path.strip_prefix(SESSION)?.strip_prefix('/')?;
    if tail.is_empty() || tail.split('?').next()?.contains("..") {
        return None;
    }
    Some(format!("{SPCLIENT_BASE}/{path}"))
}

async fn assemble(
    api: &ApiClient,
    uris: Vec<String>,
    lines: Vec<(usize, Line)>,
    next: Option<Cursor>,
) -> Result<Page> {
    if uris.is_empty() {
        return Err("DJ returned no songs. Try another request.");
    }
    let mut tasks = tokio::task::JoinSet::new();
    let count = lines.len();
    for (pos, line) in lines.into_iter().take(12) {
        let api = api.clone();
        tasks.spawn(async move {
            (
                pos,
                tokio::time::timeout(Duration::from_secs(10), line.track(&api))
                    .await
                    .ok()
                    .flatten(),
            )
        });
    }
    let songs = load_tracks(api, &uris).await;
    if !songs.iter().any(|t| t.playable) {
        return Err("DJ couldn’t load these tracks. Try again.");
    }
    let mut ordered = Vec::new();
    while let Some(res) = tasks.join_next().await {
        if let Ok((pos, Some(t))) = res {
            ordered.push((pos, t))
        }
    }
    let missed_voice = ordered.len() != count;
    let mut tracks: Vec<_> = songs
        .into_iter()
        .enumerate()
        .filter(|(_, t)| t.playable)
        .map(|(i, t)| (i * 3 + 2, t))
        .collect();
    tracks.extend(ordered);
    tracks.sort_by_key(|(i, _)| *i);
    Ok(Page {
        tracks: tracks.into_iter().map(|(_, t)| t).collect(),
        next,
        missed_voice,
        jump: None,
    })
}

async fn radio(api: &ApiClient, url: String, welcome: Option<Line>) -> Result<Page> {
    let page = api.get_json(&url).await.map_err(failed)?;
    set(api, &page, &url, welcome).await
}

async fn set(api: &ApiClient, page: &Value, url: &str, welcome: Option<Line>) -> Result<Page> {
    let mut lines: Vec<_> = welcome.into_iter().map(|l| (0, l)).collect();
    let mut uris = Vec::new();
    for item in page["tracks"].as_array().into_iter().flatten().take(30) {
        if let Some(uri) = song(item) {
            let i = uris.len() * 3;
            uris.push(uri);
            for (slot, pos) in [("intro", i + 1), ("outro", i + 3)] {
                if let Some(line) = Line::metadata(&item["metadata"], slot) {
                    lines.push((pos, line))
                }
            }
        }
    }
    let next = page_url(page)
        .filter(|u| u != url)
        .map(|u| Cursor(Source::Radio(u)));
    assemble(api, uris, lines, next).await
}

/// How recently a set was heard: 0 when it is new, else higher the later its
/// songs come in `heard`, which goes from old to new.
fn heard_at(page: &Value, heard: &[String]) -> usize {
    let tracks = page["tracks"].as_array().into_iter().flatten();
    let songs: Vec<String> = tracks.filter_map(song).collect();
    let places: Vec<usize> = songs
        .iter()
        .filter_map(|s| heard.iter().rposition(|h| h == s))
        .collect();
    // A song in common does not make it the same set.
    if songs.is_empty() || places.len() * 3 > songs.len() {
        places.into_iter().max().map_or(usize::MAX, |i| i + 1)
    } else {
        0
    }
}

fn song(v: &Value) -> Option<String> {
    let uri = v["uri"].as_str()?;
    let id = uri.strip_prefix("spotify:track:")?;
    (id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| uri.to_owned())
}

/// Whether the DJ playlist metadata is reachable for this account. `None`
/// means the check itself failed (offline, rate limit), so the caller should
/// keep its previous known state; `Some(false)` is a definite server refusal.
pub async fn available(api: &ApiClient) -> Option<bool> {
    match list(api, "", None).await {
        Ok(v) => Some(items(&v).next().is_some()),
        Err(UNAVAILABLE) => Some(false),
        Err(_) => None,
    }
}

/// How far to look for a set that was not heard yet.
const LOOK_AHEAD: usize = 16;

/// The next set the listener has not heard. Spotify makes one long programme a
/// day and always gives it from its first set, so the place in it is kept here.
/// `from` is where to go on; `greet` adds the DJ's welcome.
pub async fn pick(
    api: &ApiClient,
    from: Option<Cursor>,
    heard: &[String],
    greet: bool,
) -> Result<Page> {
    let kept = from.and_then(|c| c.place().map(str::to_owned));
    let mut welcome = None;
    let mut top = None;
    if greet || kept.is_none() {
        let session = api
            .get_json(&format!(
                "{SPCLIENT_BASE}/{SESSION}?contextUri={URI}&reason=interactive"
            ))
            .await
            .map_err(failed)?;
        top = page_url(&session["pages"][0]);
        if top.is_none() && kept.is_none() {
            // Asking again at once would get the same answer.
            return Err("Spotify did not return a DJ session.");
        }
        if greet {
            welcome = Line::metadata(&session["metadata"], "welcome");
        }
    }
    let mut found = None;
    if let Some(url) = kept {
        // Fails when the kept place belongs to a programme that is over.
        found = look(api, url, heard).await.ok().filter(|(at, ..)| *at == 0);
    }
    let (_, url, page) = match (found, top) {
        (Some(found), _) => found,
        (None, Some(top)) => look(api, top, heard).await?,
        (None, None) => return Box::pin(pick(api, None, heard, greet)).await,
    };
    let jump = async {
        let line = Line::metadata(&page["tracks"][0]["metadata"], "jump")?;
        let wait = Duration::from_secs(10);
        tokio::time::timeout(wait, line.track(api)).await.ok()?
    };
    let (found, jump) = tokio::join!(set(api, &page, &url, welcome), jump);
    found.map(|found| Page { jump, ..found })
}

/// The first new set from this place on, or the one heard longest ago.
async fn look(
    api: &ApiClient,
    mut url: String,
    heard: &[String],
) -> Result<(usize, String, Value)> {
    let mut best: Option<(usize, String, Value)> = None;
    for _ in 0..LOOK_AHEAD {
        let page = match api.get_json(&url).await {
            Ok(page) => page,
            Err(e) if best.is_none() => return Err(failed(e)),
            Err(_) => break,
        };
        let at = heard_at(&page, heard);
        let next = page_url(&page).filter(|u| *u != url);
        if best.as_ref().is_none_or(|(b, ..)| at < *b) {
            best = Some((at, url, page));
        }
        match next {
            Some(next) if at > 0 => url = next,
            _ => break,
        }
    }
    best.ok_or("Spotify did not return a DJ session.")
}

fn action(v: &Value, name: &str) -> Option<Value> {
    v["availableSignals"]
        .as_array()?
        .iter()
        .find(|a| a["identifier"] == name)
        .cloned()
}

fn payload(text: &str) -> Result<String> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > 500 || text.chars().any(char::is_control) {
        return Err("Enter a request of 1–500 characters.");
    }
    let mut b = Vec::new();
    field_string(&mut b, 1, text);
    field_varint(&mut b, 2, 2);
    // Signal.client_payload is a bytes field containing a base64 string.
    Ok(B64.encode(B64.encode(b)))
}

async fn list(api: &ApiClient, market: &str, signal: Option<(&Value, Value)>) -> Result<Value> {
    let token = SpClient::new(api.clone())
        .client_token_cached()
        .await
        .map_err(failed)?;
    let path = if signal.is_some() { "/signals" } else { "" };
    let mut url = format!(
        "{SPCLIENT_BASE}/playlist/v2/playlist/{}{path}?format=json&product=0",
        &URI["spotify:playlist:".len()..]
    );
    if market.len() == 2 && market.bytes().all(|b| b.is_ascii_alphabetic()) {
        url.push_str(&format!("&country={market}"))
    }
    let headers = [
        ("client-token", token.as_str()),
        ("spotify-list-player-enabled", "true"),
        (
            "x-accept-list-items",
            "audio-track, audio-episode, video-episode, audiobook",
        ),
        ("Accept", "application/json"),
        ("Content-Type", "application/json"),
    ];
    let bytes = if let Some((revision, action)) = signal {
        let b = json!({"baseRevision":revision,"emittedSignals":[action]});
        api.post_bytes_with_headers(&url, b.to_string().into_bytes(), &headers)
            .await
    } else {
        api.get_with_headers(&url, &headers).await
    }
    .map_err(failed)?;
    serde_json::from_slice(&bytes).map_err(|_| "Unexpected DJ response.")
}

fn items(v: &Value) -> impl Iterator<Item = &Value> {
    v["contents"]["items"].as_array().into_iter().flatten()
}
fn prompt(v: &Value) -> Option<Value> {
    items(v).find_map(|i| action(&i["attributes"], "prompt"))
}
async fn more(api: &ApiClient, market: &str, v: &Value) -> Result<Value> {
    let a = action(&v["contents"], NEXT).ok_or("DJ did not offer another set.")?;
    list(api, market, Some((&v["revision"], a))).await
}
/// Asks for music in the listener's words. With `early`, the DJ's first answer
/// goes there as soon as its voice is ready, while the songs still load.
pub async fn request(
    api: &ApiClient,
    market: &str,
    text: &str,
    early: Option<std::sync::mpsc::Sender<Track>>,
) -> Result<Page> {
    let input = payload(text)?;
    let mut v = list(api, market, None).await?;
    if prompt(&v).is_none() {
        v = more(api, market, &v).await?
    }
    let mut a = prompt(&v).ok_or("Spotify hasn’t enabled DJ requests for this account.")?;
    a["clientPayload"] = Value::String(input);
    let response = list(api, market, Some((&v["revision"], a))).await?;
    let mut ack = Line::auxiliary(&response["attributes"], 1);
    let first = early.and_then(|to| Some((to, ack.take()?)));
    let voice = async {
        if let Some((to, line)) = first {
            let wait = Duration::from_secs(10);
            if let Ok(Some(track)) = tokio::time::timeout(wait, line.track(api)).await {
                let _ = to.send(track);
            }
        }
    };
    let songs = async {
        let page = if items(&response).next().is_none() {
            more(api, market, &response).await?
        } else {
            response
        };
        requested(api, market, &page, &[], ack).await
    };
    tokio::join!(voice, songs).1
}
async fn requested(
    api: &ApiClient,
    market: &str,
    page: &Value,
    previous: &[String],
    ack: Option<Line>,
) -> Result<Page> {
    let mut lines: Vec<_> = ack.into_iter().map(|l| (0, l)).collect();
    let mut uris = Vec::new();
    let mut ids = Vec::new();
    for item in items(page).take(100) {
        let attrs = &item["attributes"];
        let Some(uri) = song(item) else { continue };
        let id = attrs["itemId"].as_str().unwrap_or(&uri).to_owned();
        let seen = previous.contains(&id);
        ids.push(id);
        if seen {
            continue;
        }
        let i = uris.len() * 3;
        uris.push(uri);
        for (slot, pos) in [(1, i + 1), (2, i + 3)] {
            if let Some(line) = Line::auxiliary(attrs, slot) {
                lines.push((pos, line))
            }
        }
    }
    let next = action(&page["contents"], NEXT).map(|action| {
        Cursor(Source::Request {
            revision: page["revision"].clone(),
            action,
            ids,
            market: market.to_owned(),
        })
    });
    assemble(api, uris, lines, next).await
}
impl Cursor {
    /// The place in the DJ's programme, to keep it for later.
    pub fn place(&self) -> Option<&str> {
        match &self.0 {
            Source::Radio(url) => Some(url),
            Source::Request { .. } => None,
        }
    }
    pub fn at(place: &str) -> Option<Self> {
        let path = place.strip_prefix(SPCLIENT_BASE)?.strip_prefix('/')?;
        trusted(path).map(|url| Self(Source::Radio(url)))
    }
    pub async fn load(self, api: &ApiClient) -> Result<Page> {
        match self.0 {
            Source::Radio(url) => radio(api, url, None).await,
            Source::Request {
                revision,
                action,
                ids,
                market,
            } => {
                let v = list(api, &market, Some((&revision, action))).await?;
                requested(api, &market, &v, &ids, None).await
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quiet_voice_is_raised_without_clipping() {
        let tone = |level: f32| -> Vec<f32> {
            (0..44_100).map(|i| level * (i as f32 * 0.05).sin()).collect()
        };
        let mut quiet = tone(0.05);
        level_voice(&mut quiet, 44_100);
        let rms = (quiet.iter().map(|x| x * x).sum::<f32>() / quiet.len() as f32).sqrt();
        assert!((20. * rms.log10() + 16.).abs() < 0.1);
        // One loud moment sets the limit.
        let mut sharp = tone(0.05);
        sharp[100] = 0.5;
        level_voice(&mut sharp, 44_100);
        assert!((sharp[100] - 0.89).abs() < 1e-3);
        let mut loud = tone(0.8);
        level_voice(&mut loud, 44_100);
        assert_eq!(loud, tone(0.8));
        level_voice(&mut [0.; 10], 44_100);
    }
    use std::collections::HashMap;
    #[test]
    fn text_payload() {
        let b = B64
            .decode(B64.decode(payload("  джаз ").unwrap()).unwrap())
            .unwrap();
        assert_eq!(nested(&b, 1), Some("джаз".as_bytes()));
        assert_eq!(first_varint(&parse_fields(&b).unwrap(), 2), Some(2));
        assert!(payload(" ").is_err());
        assert!(payload(&"é".repeat(501)).is_err());
    }
    #[test]
    fn trusted_page() {
        assert!(page_url(&json!({"next_page_url":format!("hm://{SESSION}/abc?page=1")})).is_some());
        assert!(page_url(&json!({"next_page_url":"https://other.invalid"})).is_none());
    }
    /// An answer without a programme ends the search, also from a kept place.
    #[tokio::test]
    async fn no_programme_is_not_asked_for_again_and_again() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(AtomicU64::new(0));
        let count = asked.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let _ = stream.read(&mut [0; 4096]);
                count.fetch_add(1, Ordering::SeqCst);
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}");
            }
        });
        let api = ApiClient::for_host(host);
        let place = Cursor::at(&format!("{SPCLIENT_BASE}/{SESSION}/abc?page=2"));
        assert!(place.is_some());
        for (from, greet) in [(None, true), (None, false), (place.clone(), true), (place, false)] {
            asked.store(0, Ordering::SeqCst);
            let wait = Duration::from_secs(5);
            let answer = tokio::time::timeout(wait, pick(&api, from, &[], greet)).await;
            assert!(answer.expect("it goes on asking").is_err());
            assert!(asked.load(Ordering::SeqCst) <= 3);
        }
    }
    #[test]
    fn a_place_in_the_programme_is_kept() {
        let url = page_url(&json!({"next_page_url":format!("hm://{SESSION}/abc?page=2")})).unwrap();
        let cursor = Cursor::at(&url).unwrap();
        assert_eq!(cursor.place(), Some(url.as_str()));
        assert!(Cursor::at("https://other.invalid/x").is_none());
        assert!(Cursor::at(&format!("{SPCLIENT_BASE}/other/abc")).is_none());
    }
    #[test]
    fn a_set_is_new_unless_part_of_it_was_heard() {
        let id = |c: char| format!("spotify:track:{}", c.to_string().repeat(22));
        let page = json!({"tracks": "abcde".chars().map(|c| json!({"uri": id(c)})).collect::<Vec<_>>()});
        let heard = |s: &str| s.chars().map(id).collect::<Vec<_>>();
        assert_eq!(heard_at(&page, &[]), 0);
        assert_eq!(heard_at(&page, &heard("xay")), 0);
        assert_eq!(heard_at(&page, &heard("abcdex")), 5);
        // The one heard longer ago is the better choice.
        assert!(heard_at(&page, &heard("abcdexyz")) < heard_at(&page, &heard("xyzabcde")));
        assert_eq!(heard_at(&json!({"tracks": []}), &[]), usize::MAX);
    }
    /// Picking again and again gives other music, also after a restart.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "Uses a signed-in Spotify session"]
    async fn live_picks_differ() {
        let s = crate::AuthSession::from_default().await.ok().unwrap();
        let api = ApiClient::from_session(&s);
        let (mut heard, mut place) = (Vec::<String>::new(), None::<String>);
        for n in 0..5 {
            // The fourth forgets the place, as on another day.
            let from = place.as_deref().filter(|_| n != 3).and_then(Cursor::at);
            let start = std::time::Instant::now();
            let page = pick(&api, from, &heard, n == 0).await.unwrap();
            let songs: Vec<&Track> = page.tracks.iter().filter(|t| t.narration.is_none()).collect();
            eprintln!("pick {n} in {} ms: {}", start.elapsed().as_millis(), songs.iter().map(|t| format!("{} - {}", t.artist_names, t.title)).collect::<Vec<_>>().join(" | "));
            for t in page.tracks.iter().filter(|t| t.narration.is_some()).chain(&page.jump) {
                eprintln!("   says {}", t.narration.as_ref().unwrap().text);
            }
            assert!(page.jump.is_some() && page.tracks[0].narration.is_some() && !songs.is_empty());
            let again = songs.iter().filter(|t| heard.contains(&t.uri)).count();
            assert!(again * 3 <= songs.len(), "the same set came twice");
            heard.extend(songs.iter().map(|t| t.uri.clone()));
            place = page.next.as_ref().and_then(|c| c.place()).map(str::to_owned);
        }
    }
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "Uses a signed-in Spotify session"]
    async fn live_dj_available() {
        let s = crate::AuthSession::from_default().await.ok().unwrap();
        let api = ApiClient::from_session(&s);
        assert_eq!(available(&api).await, Some(true));
    }
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "Uses a signed-in Spotify Premium session and sends a DJ request"]
    async fn live_dj() {
        let s = crate::AuthSession::from_default().await.ok().unwrap();
        let api = ApiClient::from_session(&s);
        let (_, country) = crate::actions::account_summary(&api).await.ok().unwrap();
        for request_mode in [false, true] {
            let mut page = if request_mode {
                request(&api, &country, "Chill jazz", None).await
            } else {
                pick(&api, None, &[], true).await
            }
            .unwrap();
            let mut heard = false;
            for n in 0..2 {
                let voices: Vec<_> = page
                    .tracks
                    .iter()
                    .filter_map(|t| t.narration.as_ref())
                    .collect();
                let decoded = voices
                    .iter()
                    .filter(|c| c.decode().is_ok_and(|d| d.samples.len() > d.sample_rate as usize / 10))
                    .count();
                heard |= decoded > 0;
                eprintln!("requested={request_mode} page={n} songs={} voice={} decoded={decoded} missed={} next={}",page.tracks.len()-voices.len(),voices.len(),page.missed_voice,page.next.is_some());
                assert_eq!(decoded, voices.len());
                if n == 0 {
                    page = page.next.unwrap().load(&api).await.unwrap()
                }
            }
            assert!(heard);
        }
    }

    /// Signs a test copy in, in the folder LOCALAPPDATA names. The listener
    /// approves it on Spotify's page.
    #[tokio::test]
    #[ignore = "waits for the listener to approve it"]
    async fn live_sign_in() {
        assert!(std::env::var("FLYWAVE_TEST_DATA").is_ok(), "use a folder of its own");
        crate::login::await_device_login(crate::login::DEFAULT_SCOPES, |code, state| {
            eprintln!("{state} {}", code.verification_uri_complete)
        })
        .await
        .expect("signed in");
    }
    /// What Spotify answers to a written request, set by set. Plays nothing.
    #[tokio::test]
    #[ignore = "uses a signed-in Premium account"]
    async fn live_request_answer() {
        let session = crate::AuthSession::from_default().await.expect("session");
        let api = ApiClient::from_session(&session);
        let text = std::env::var("FLYWAVE_DJ_TEXT").unwrap_or("baby monster".into());
        let show = |api: ApiClient, what: &'static str, v: Value| async move {
            let uris: Vec<String> = items(&v).filter_map(song).collect();
            let tracks = load_tracks(&api, &uris).await;
            let names: HashMap<_, _> = tracks
                .iter()
                .map(|t| (t.uri.clone(), format!("{} - {}", t.artist_names, t.title)))
                .collect();
            eprintln!("== {what}: {} items, revision {}", items(&v).count(), v["revision"]);
            eprintln!("  ack {:?}", Line::auxiliary(&v["attributes"], 1).map(|l| l.ssml));
            for (i, item) in items(&v).enumerate() {
                let keys: Vec<String> = item["attributes"]["formatAttributes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|k| {
                        let value = k["value"].as_str().unwrap_or("");
                        format!("{}={}", k["key"].as_str().unwrap_or(""), &value.chars().take(24).collect::<String>())
                    })
                    .collect();
                eprintln!(
                    "  {i} {} | {} | {}",
                    names.get(item["uri"].as_str().unwrap_or("")).map_or(item["uri"].as_str().unwrap_or(""), |v| v),
                    item["attributes"]["itemId"],
                    keys.iter().filter(|k| ["source.name", "segment", "auxiliary", "agentic"].iter().any(|n| k.starts_with(n))).cloned().collect::<Vec<_>>().join(" ")
                );
            }
        };
        let mut v = list(&api, "CL", None).await.unwrap();
        show(api.clone(), "before", v.clone()).await;
        if prompt(&v).is_none() {
            v = more(&api, "CL", &v).await.unwrap();
            show(api.clone(), "before, next set", v.clone()).await;
        }
        let mut a = prompt(&v).expect("prompt");
        a["clientPayload"] = Value::String(payload(&text).unwrap());
        let r = list(&api, "CL", Some((&v["revision"], a))).await.unwrap();
        show(api.clone(), "answer", r.clone()).await;
        let mut last = r;
        for what in ["set 1", "set 2", "set 3"] {
            let Ok(n) = more(&api, "CL", &last).await else {
                eprintln!("== no {what}");
                break;
            };
            show(api.clone(), what, n.clone()).await;
            last = n;
        }
    }
}

//! What the people that the listener follows play, from the feed behind
//! Spotify's own panel. Everyone decides there whether to share it.
use crate::{
    catalog::{load_tracks, parse_profile_view, ImageSet, ImageSource, Track},
    ApiClient, SpClient, SpotifyError,
};
use flywave_proto::endpoints::SPCLIENT_BASE;
use serde_json::{json, Value};
use std::collections::HashMap;
use tokio::sync::Mutex;

/// More would not be looked at, and each song has to be asked for.
const MOST: usize = 40;
/// How many answers are awaited at a time.
const TOGETHER: usize = 6;

#[derive(Clone, Debug)]
pub struct Friend {
    /// `spotify:user:…`
    pub uri: String,
    pub name: String,
    pub photo: ImageSet,
    pub song: Track,
    /// The list it plays from and its name, when that is known.
    pub from: Option<(String, String)>,
    /// When it was heard, in Unix milliseconds.
    pub at_ms: u64,
    pub playing: bool,
}

/// Names that hardly change, kept to ask only for what is new.
#[derive(Default)]
pub struct Known {
    people: HashMap<String, (String, ImageSet)>,
    lists: HashMap<String, String>,
    songs: HashMap<String, Track>,
}

/// One entry of the feed, before anything in it has a name.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    user: String,
    pub song: String,
    from: String,
    /// When the song began, paused or went on, whichever was last.
    pub at_ms: u64,
    pub playing: bool,
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// Milliseconds since 1970 for `2026-12-30T03:20:15.123Z`.
pub(crate) fn unix_ms(s: &str) -> Option<u64> {
    let num = |from: usize, to: usize| s.get(from..to)?.parse::<i64>().ok();
    let (y, m, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (hour, minute, second) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // Years that begin in March have the odd day at their end.
    let y = y - i64::from(m <= 2);
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * ((m + 9) % 12) + 2) / 5 + d - 1 - 719_468;
    let seconds = days * 86_400 + hour * 3_600 + minute * 60 + second;
    let digits = s.get(19..).and_then(|rest| rest.strip_prefix('.')).unwrap_or_default();
    let digits = digits.bytes().take_while(u8::is_ascii_digit).take(3);
    let part = digits.zip([100, 10, 1]).map(|(b, of)| i64::from(b - b'0') * of).sum::<i64>();
    u64::try_from(seconds * 1000 + part).ok()
}

/// The last song of each person, those of now first. `None` when the answer is
/// something else, which is not the same as nobody listening.
fn parse_feed(v: &Value) -> Option<Vec<Heard>> {
    let mut last: HashMap<String, Heard> = HashMap::new();
    for item in v.get("entities")?.as_array()? {
        let Some(person) = item.get("userEntity").or_else(|| item.get("followEntity")) else {
            continue;
        };
        let (user, heard) = (text(person, "uri"), &person["activity"]);
        let (song, from) = (text(heard, "entityUri"), text(heard, "contextUri"));
        let Some(at_ms) = unix_ms(text(heard, "timestamp")) else {
            continue;
        };
        if !user.starts_with("spotify:user:") || !song.starts_with("spotify:track:") {
            continue;
        }
        if last.get(user).is_none_or(|known| known.at_ms < at_ms) {
            let playing = heard["isPlaying"].as_bool().unwrap_or(false);
            let entry = Heard { user: user.into(), song: song.into(), from: from.into(), at_ms, playing };
            last.insert(user.into(), entry);
        }
    }
    let mut all: Vec<_> = last.into_values().collect();
    all.sort_by_key(|h| (!h.playing, std::cmp::Reverse(h.at_ms)));
    all.truncate(MOST);
    Some(all)
}

fn photo(url: &str) -> ImageSet {
    let sources = match url {
        "" => Vec::new(),
        url => vec![ImageSource { url: url.into(), width: None, height: None }],
    };
    ImageSet { sources }
}

/// The older list, which has all the names but not who plays right now.
fn parse_old_list(v: &Value) -> Option<Vec<Friend>> {
    let mut all: Vec<Friend> = v
        .get("friends")?
        .as_array()?
        .iter()
        .filter_map(|f| {
            let (user, track) = (f.get("user")?, f.get("track")?);
            let (uri, song) = (text(user, "uri"), text(track, "uri"));
            if uri.is_empty() || song.is_empty() {
                return None;
            }
            let from = &track["context"];
            let (list, name) = (text(from, "uri"), text(from, "name"));
            Some(Friend {
                uri: uri.into(),
                name: text(user, "name").into(),
                photo: photo(text(user, "imageUrl")),
                song: Track {
                    uri: song.into(),
                    title: text(track, "name").into(),
                    artist_names: text(&track["artist"], "name").into(),
                    art: photo(text(track, "imageUrl")),
                    playable: true,
                    ..Default::default()
                },
                from: (!list.is_empty() && !name.is_empty()).then(|| (list.into(), name.into())),
                at_ms: f["timestamp"].as_u64()?,
                playing: false,
            })
        })
        .collect();
    all.sort_by_key(|f| std::cmp::Reverse(f.at_ms));
    all.truncate(MOST);
    Some(all)
}

fn unreadable() -> SpotifyError {
    SpotifyError::Status { status: 0, body: "no friends in the reply".into() }
}

/// The name of a list, without its songs.
async fn list_name(api: &ApiClient, uri: &str) -> Option<String> {
    let id = uri.strip_prefix("spotify:playlist:")?;
    let url = format!("{SPCLIENT_BASE}/playlist/v2/playlist/{id}?format=json&from=0&length=0");
    let v = api.get_json(&url).await.ok()?;
    Some(text(&v["attributes"], "name").to_owned()).filter(|name| !name.is_empty())
}

/// Asks for several things at a time, and gives those that were answered.
async fn each<T: Send + 'static, F>(uris: Vec<String>, ask: impl Fn(String) -> F) -> Vec<(String, T)>
where
    F: std::future::Future<Output = Option<T>> + Send + 'static,
{
    let mut out = Vec::new();
    for part in uris.chunks(TOGETHER) {
        let asked: Vec<_> = part.iter().map(|uri| (uri.clone(), tokio::spawn(ask(uri.clone())))).collect();
        for (uri, answer) in asked {
            if let Ok(Some(answer)) = answer.await {
                out.push((uri, answer));
            }
        }
    }
    out
}

/// Those of `uris` that are not known yet, once each.
fn missing<'a, T>(uris: impl Iterator<Item = &'a String>, known: &HashMap<String, T>) -> Vec<String> {
    let mut new: Vec<String> = uris.filter(|u| !known.contains_key(*u)).cloned().collect();
    new.sort_unstable();
    new.dedup();
    new
}

fn feed() -> (String, Value) {
    (format!("{SPCLIENT_BASE}/listening-activity/v1/feed"), json!({ "unused": true, "resultLimit": 100 }))
}

/// What one of them plays. `None` if that person is not in the feed.
pub async fn heard_of(api: &ApiClient, user: &str) -> Result<Option<Heard>, SpotifyError> {
    let (url, ask) = feed();
    let all = parse_feed(&api.post_json(&url, &ask).await?).ok_or_else(unreadable)?;
    Ok(all.into_iter().find(|h| h.user == user))
}

/// What a message, or the answer to `follow`, says of one person. It leaves out
/// that something does not play.
fn parse_live(v: &Value) -> Option<Heard> {
    let (user, heard) = (text(v, "username"), &v["activity"]);
    let song = ["uri", "entityUri"].map(|key| text(heard, key)).into_iter().find(|s| !s.is_empty())?;
    if user.is_empty() || !song.starts_with("spotify:track:") {
        return None;
    }
    Some(Heard {
        user: format!("spotify:user:{user}"),
        song: song.into(),
        from: text(heard, "contextUri").into(),
        // A message has it as a number, and an answer as text.
        at_ms: heard["timestamp"].as_u64().or_else(|| unix_ms(text(heard, "timestamp")))?,
        playing: heard["isPlaying"].as_bool().unwrap_or(false),
    })
}

/// The same from the bytes of a message.
pub fn told(message: &[u8]) -> Option<Heard> {
    parse_live(&serde_json::from_slice(message).ok()?)
}

/// Asks Spotify to say at once, over this connection, when that person plays
/// something else, or to stop that. Gives what plays now and when it ends.
pub async fn follow(api: &ApiClient, user: &str, connection: &str, on: bool) -> Result<(Option<Heard>, Option<u64>), SpotifyError> {
    let what = if on { "subscribe" } else { "unsubscribe" };
    let name = user.strip_prefix("spotify:user:").unwrap_or(user);
    let ask = json!({ "subscriptions": [{ "username": name, "pusher": { "connectionId": connection } }] });
    let v = api.post_json(&format!("{SPCLIENT_BASE}/listening-activity/v1/{what}"), &ask).await?;
    let now = v["activities"].as_array().into_iter().flatten().find_map(parse_live).filter(|h| h.is_by(user));
    Ok((now, unix_ms(text(&v, "subscriptionExpirationTimestamp"))))
}

impl Heard {
    pub fn is_by(&self, user: &str) -> bool {
        self.user == user
    }
}

/// What the followed people play, those of now first.
pub async fn load_friends(api: &ApiClient, known: &Mutex<Known>) -> Result<Vec<Friend>, SpotifyError> {
    let (url, ask) = feed();
    let live = api.post_json(&url, &ask).await;
    let heard = match live.and_then(|v| parse_feed(&v).ok_or_else(unreadable)) {
        Ok(heard) => heard,
        // Without a network the other one does not answer either.
        Err(e @ SpotifyError::Http(_)) => return Err(e),
        Err(_) => {
            let old = format!("{SPCLIENT_BASE}/presence-view/v1/buddylist");
            return parse_old_list(&api.get_json(&old).await?).ok_or_else(unreadable);
        }
    };
    let mut known = known.lock().await;
    let people = missing(heard.iter().map(|h| &h.user), &known.people);
    let lists = heard.iter().map(|h| &h.from).filter(|u| u.starts_with("spotify:playlist:"));
    let lists = missing(lists, &known.lists);
    let songs = missing(heard.iter().map(|h| &h.song), &known.songs);
    let (people, lists, songs) = tokio::join!(
        each(people, |uri| {
            let sp = SpClient::new(api.clone());
            async move {
                let name = uri.strip_prefix("spotify:user:")?;
                let view = parse_profile_view(&sp.profile_view_proto(name, 0, 0, 0).await.ok()?).ok()?;
                Some((view.display_name, view.image))
            }
        }),
        each(lists, |uri| {
            let api = api.clone();
            async move { list_name(&api, &uri).await }
        }),
        load_tracks(api, &songs)
    );
    known.people.extend(people);
    known.lists.extend(lists);
    known.songs.extend(songs.into_iter().filter(|t| t.duration_ms > 0).map(|t| (t.uri.clone(), t)));
    let friends = heard.iter().filter_map(|h| name(h, &known)).collect();
    // Only what is on screen is worth keeping.
    known.songs.retain(|uri, _| heard.iter().any(|h| &h.song == uri));
    Ok(friends)
}

/// Puts the names to an entry. One without its song has nothing to show.
fn name(h: &Heard, known: &Known) -> Option<Friend> {
    let song = known.songs.get(&h.song)?.clone();
    let (person, photo) = known.people.get(&h.user).cloned().unwrap_or_default();
    let id = h.user.trim_start_matches("spotify:user:");
    let album = song.album.as_ref();
    let from = known.lists.get(&h.from).cloned().or_else(|| {
        let artist = song.artists.iter().find(|a| a.uri == h.from).map(|a| a.name.clone());
        artist.or_else(|| album.filter(|a| a.uri == h.from).map(|a| a.name.clone()))
    });
    let from = match from.filter(|name| !name.is_empty()) {
        Some(name) => Some((h.from.clone(), name)),
        None => album.filter(|a| !a.name.is_empty()).map(|a| (a.uri.clone(), a.name.clone())),
    };
    let name = if person.is_empty() { id.to_owned() } else { person };
    Some(Friend { uri: h.user.clone(), name, photo, song, from, at_ms: h.at_ms, playing: h.playing })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{AlbumRef, ArtistRef};

    #[test]
    fn a_moment_is_read_to_the_millisecond() {
        assert_eq!(unix_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(unix_ms("2024-02-29T12:30:05.250Z"), Some(1_709_209_805_250));
        assert_eq!(unix_ms("2026-12-30T03:20:15Z"), Some(1_798_600_815_000));
        for wrong in ["", "2026-12-30", "2026-13-01T00:00:00Z", "yesterday at noon…"] {
            assert_eq!(unix_ms(wrong), None, "{wrong}");
        }
    }

    fn entry(user: &str, song: &str, at: &str, playing: bool) -> Value {
        json!({ "userEntity": { "uri": user, "activity": {
            "entityUri": song, "contextUri": "spotify:playlist:p", "timestamp": at, "isPlaying": playing } } })
    }

    #[test]
    fn each_person_has_their_last_song() {
        let (ana, leo) = ("spotify:user:ana", "spotify:user:leo");
        let v = json!({ "entities": [
            entry(leo, "spotify:track:old", "2026-12-30T01:00:00Z", false),
            entry(leo, "spotify:track:new", "2026-12-30T02:00:00Z", false),
            // Someone who plays now goes first, also with an earlier start.
            entry(ana, "spotify:track:a", "2026-12-30T01:30:00Z", true),
            entry(ana, "spotify:episode:e", "2026-12-30T03:00:00Z", true),
            entry("spotify:artist:x", "spotify:track:a", "2026-12-30T03:00:00Z", true),
            entry("spotify:user:eva", "spotify:track:a", "", true),
            { "somethingElse": {} },
        ] });
        let heard = parse_feed(&v).unwrap();
        let short: Vec<_> = heard.iter().map(|h| (h.user.as_str(), h.song.as_str(), h.playing)).collect();
        assert_eq!(short, [(ana, "spotify:track:a", true), (leo, "spotify:track:new", false)]);
        assert_eq!(parse_feed(&json!({ "entities": [] })), Some(Vec::new()));
        assert_eq!(parse_feed(&json!({ "error": 1 })), None, "not the same as nobody");
    }

    /// Whether the time of an entry stays the same while a song just plays. Reads the feed twice, without names.
    #[tokio::test]
    #[ignore = "reads the friends of the current Spotify session"]
    async fn live_what_the_time_means() {
        let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
        let stored = crate::load_stored_session().expect("session");
        // Without the session, so that the app that is open keeps its token.
        assert!(stored.expires_at_ms > now() + 300_000, "the token is about to end: try again later");
        let api = ApiClient::new(&stored.access_token);
        let feed = format!("{SPCLIENT_BASE}/listening-activity/v1/feed");
        for turn in 1..=2 {
            let v = api.post_json(&feed, &json!({ "unused": true, "resultLimit": 100 })).await.unwrap();
            let heard = parse_feed(&v).unwrap();
            let playing: Vec<_> = heard.iter().filter(|h| h.playing).collect();
            println!("turn {turn}: {} people, {} playing", heard.len(), playing.len());
            if let Some(entry) = v["entities"].as_array().and_then(|all| all.first()).and_then(Value::as_object) {
                let activity = entry.values().find_map(|p| p["activity"].as_object());
                println!("  fields: {:?}", activity.map(|a| a.keys().collect::<Vec<_>>()));
            }
            let songs: Vec<String> = playing.iter().map(|h| h.song.clone()).collect();
            let tracks = load_tracks(&api, &songs).await;
            for (h, track) in playing.iter().zip(&tracks) {
                let id = |s: &str| s.bytes().fold(7u32, |n, b| n.wrapping_mul(31).wrapping_add(b.into())) % 10_000;
                println!("  person {:04} song {:04} at {} age {} s of {} s", id(&h.user), id(&h.song), h.at_ms,
                    now().saturating_sub(h.at_ms) / 1000, track.duration_ms / 1000);
            }
            if turn == 1 {
                tokio::time::sleep(std::time::Duration::from_secs(40)).await;
            }
        }
    }

    #[test]
    fn a_message_says_what_plays_now() {
        let say = |activity: Value| told(json!({ "username": "ana", "activity": activity }).to_string().as_bytes());
        let on = say(json!({ "uri": "spotify:track:a", "isPlaying": true, "timestamp": "1970-01-01T00:00:05Z" })).unwrap();
        assert!(on.is_by("spotify:user:ana") && on.playing && on.song == "spotify:track:a" && on.at_ms == 5_000);
        // As it comes over the connection.
        let live = say(json!({ "uri": "spotify:track:a", "isPlaying": true, "timestamp": 1_795_719_468_690_u64 }));
        assert_eq!(live.unwrap().at_ms, 1_795_719_468_690);
        let off = say(json!({ "entityUri": "spotify:track:a", "timestamp": "1970-01-01T00:00:05Z" })).unwrap();
        assert!(!off.playing);
        assert!(say(json!({ "uri": "spotify:local:a", "timestamp": "1970-01-01T00:00:05Z" })).is_none());
        assert!(told(b"{}").is_none() && told(b"\x08\x2a").is_none());
    }

    #[test]
    fn the_older_list_will_do() {
        let v = json!({ "friends": [
            { "timestamp": 10, "user": { "uri": "spotify:user:leo", "name": "Leo", "imageUrl": "https://i/leo" },
              "track": { "uri": "spotify:track:a", "name": "Faro", "imageUrl": "https://i/a",
                "artist": { "name": "Marea" }, "context": { "uri": "spotify:album:a", "name": "Costa" } } },
            { "timestamp": 20, "user": { "uri": "spotify:user:ana", "name": "Ana" },
              "track": { "uri": "spotify:track:b", "name": "Orilla" } },
            { "timestamp": 30, "user": { "uri": "spotify:user:eva" } },
        ] });
        let all = parse_old_list(&v).unwrap();
        assert_eq!(all.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Ana", "Leo"]);
        assert!(all[0].from.is_none() && all[0].photo.sources.is_empty());
        assert_eq!(all[1].from, Some(("spotify:album:a".into(), "Costa".into())));
        assert_eq!((all[1].song.artist_names.as_str(), all[1].playing), ("Marea", false));
        assert!(parse_old_list(&json!({})).is_none());
    }

    #[test]
    fn an_entry_gets_its_names() {
        let song = Track {
            uri: "spotify:track:a".into(),
            artists: vec![ArtistRef { uri: "spotify:artist:m".into(), name: "Marea".into() }],
            album: Some(AlbumRef { uri: "spotify:album:c".into(), name: "Costa".into() }),
            ..Default::default()
        };
        let mut known = Known::default();
        let mut h = Heard {
            user: "spotify:user:ana".into(), song: song.uri.clone(), from: "spotify:playlist:p".into(),
            at_ms: 1, playing: true,
        };
        assert!(name(&h, &known).is_none(), "nothing to show");
        known.songs.insert(song.uri.clone(), song);
        let from = |h: &Heard, known: &Known| name(h, known).unwrap().from.unwrap().1;
        // Without its own name it says the album, as Spotify does.
        assert_eq!((name(&h, &known).unwrap().name.as_str(), from(&h, &known).as_str()), ("ana", "Costa"));
        known.lists.insert(h.from.clone(), "Para correr".into());
        known.people.insert(h.user.clone(), ("Ana".into(), photo("https://i/ana")));
        assert_eq!((name(&h, &known).unwrap().name.as_str(), from(&h, &known).as_str()), ("Ana", "Para correr"));
        h.from = "spotify:artist:m".into();
        assert_eq!(from(&h, &known), "Marea");
        assert_eq!(missing([&h.song, &h.from, &h.from].into_iter(), &known.songs), ["spotify:artist:m"]);
    }
}

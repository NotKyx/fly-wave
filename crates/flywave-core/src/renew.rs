//! Finds the current code of a stored query when Spotify drops the one this
//! version came with. Spotify's public web player names them all, so its
//! scripts are read as text: nothing in them is run, and the account is not
//! involved.

use crate::client::ApiClient;
use crate::user_data;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

const PAGE: &str = "https://open.spotify.com/";
const SCRIPTS: &str = "https://open.spotifycdn.com/cdn/build/web-player/";
/// Without it the page names the scripts for phones.
const BROWSER: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36";
/// The parts of the web player with queries of ours that its main script does
/// not have.
const PARTS: [&str; 5] = [
    "xpui-routes-search",
    "xpui-routes-artist",
    "xpui-routes-profile",
    "xpui-routes-track-v2",
    "xpui-root-dialogs",
];
/// How long what was read, or that it could not be, is good for.
const FRESH: Duration = Duration::from_secs(3600);
const PATIENCE: Duration = Duration::from_secs(60);

/// The codes in use, by the one they take the place of. A new version of the
/// app with other codes starts clean by itself.
fn renewed() -> MutexGuard<'static, HashMap<String, String>> {
    static RENEWED: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    RENEWED
        .get_or_init(|| {
            let saved: Option<HashMap<String, String>> = path().and_then(|p| user_data::load_settings(&p));
            let mut saved = saved.unwrap_or_default();
            saved.retain(|old, new| is_code(old) && is_code(new));
            Mutex::new(saved)
        })
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Tests leave the listener's own folder alone.
fn path() -> Option<PathBuf> {
    (!cfg!(test)).then(|| user_data::data_dir().join("queries.json"))
}

fn is_code(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The code to ask with.
pub(crate) fn current(shipped: &str) -> String {
    renewed().get(shipped).cloned().unwrap_or_else(|| shipped.to_owned())
}

/// Remembers a code that Spotify took.
pub(crate) async fn keep(shipped: &str, new: String) {
    let all = {
        let mut all = renewed();
        all.insert(shipped.to_owned(), new);
        all.clone()
    };
    if let Some(path) = path() {
        // Without the file it is found again after the next start.
        let _ = tokio::task::spawn_blocking(move || user_data::save_settings(&path, &all)).await;
    }
}

#[derive(Default)]
struct Found {
    read: Option<Instant>,
    failed: Option<Instant>,
    main: String,
    parts_read: bool,
    codes: HashMap<String, String>,
}

/// The code the web player has for this query, if it is not the refused one.
/// Many queries can fail at once: the first reads, and the others wait for it.
pub(crate) async fn find(api: &ApiClient, name: &str, refused: &str) -> Option<String> {
    static FOUND: OnceLock<tokio::sync::Mutex<Found>> = OnceLock::new();
    let mut found = FOUND.get_or_init(Default::default).lock().await;
    look(&mut found, api, name, refused).await
}

async fn look(found: &mut Found, api: &ApiClient, name: &str, refused: &str) -> Option<String> {
    if found.failed.is_some_and(|t| t.elapsed() < PATIENCE) {
        return None;
    }
    if found.read.is_none_or(|t| t.elapsed() > FRESH) {
        let Some(main) = read_main(api).await else {
            found.failed = Some(Instant::now());
            return None;
        };
        *found = Found { read: Some(Instant::now()), codes: codes(&main), main, ..Default::default() };
    }
    if !found.codes.contains_key(name) && !found.parts_read {
        for url in parts(&found.main) {
            let Some(text) = read(api, &url).await else {
                found.failed = Some(Instant::now());
                continue;
            };
            for (name, code) in codes(&text) {
                found.codes.entry(name).or_insert(code);
            }
        }
        // A part that did not come is asked for again later.
        found.parts_read = found.failed.is_none();
        if found.parts_read {
            found.main = String::new();
        }
    }
    found.codes.get(name).filter(|code| *code != refused).cloned()
}

async fn read(api: &ApiClient, url: &str) -> Option<String> {
    let asked = api.get_public_bytes(url, &[("User-Agent", BROWSER)]);
    let bytes = tokio::time::timeout(Duration::from_secs(20), asked).await.ok()?.ok()?;
    String::from_utf8(bytes).ok()
}

async fn read_main(api: &ApiClient) -> Option<String> {
    let page = read(api, PAGE).await?;
    let file = main_script(&page)?;
    read(api, &format!("{SCRIPTS}{file}")).await
}

/// `web-player.<8 hex>.js`, as the page names it.
fn main_script(page: &str) -> Option<&str> {
    page.split(SCRIPTS).skip(1).find_map(|rest| {
        let file = rest.split(['"', '\'']).next()?;
        let version = file.strip_prefix("web-player.")?.strip_suffix(".js")?;
        is_version(version).then_some(file)
    })
}

fn is_version(s: &str) -> bool {
    s.len() == 8 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Every `"name","query","<64 hex>"` of a script.
fn codes(script: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for kind in ["\",\"query\",\"", "\",\"mutation\",\""] {
        for (at, _) in script.match_indices(kind) {
            let name = script[..at].rsplit('"').next().unwrap_or_default();
            let code = script[at + kind.len()..].split('"').next().unwrap_or_default();
            if is_code(code) && !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                out.entry(name.to_owned()).or_insert_with(|| code.to_owned());
            }
        }
    }
    out
}

/// Where the [`PARTS`] are. The main script has a table with the name of each
/// one by number, followed by a table with their versions.
fn parts(main: &str) -> Vec<String> {
    PARTS
        .iter()
        .filter_map(|name| {
            let (before, after) = main.split_once(&format!(":\"{name}\""))?;
            let digits = before.bytes().rev().take_while(u8::is_ascii_digit).count();
            let number = &before[before.len() - digits..];
            if number.is_empty() {
                return None;
            }
            // The table after this one is for styles.
            let table = after.split("\".js\"").next()?;
            let version = [format!("{{{number}:\""), format!(",{number}:\"")]
                .iter()
                .find_map(|key| table.split_once(key.as_str())?.1.split('"').next())?;
            is_version(version).then(|| format!("{SCRIPTS}{name}.{version}.js"))
        })
        .collect()
}

/// Whether Spotify says that it does not know the code of a query.
pub(crate) fn is_refused(answer: &Result<Value, crate::SpotifyError>) -> bool {
    const UNKNOWN: &str = "PersistedQueryNotFound";
    match answer {
        Err(crate::SpotifyError::Status { status: 412, .. }) => true,
        Err(crate::SpotifyError::Status { status: 400 | 404, body }) => body.contains(UNKNOWN),
        Ok(v) => v["errors"]
            .as_array()
            .is_some_and(|all| all.iter().any(|e| e["message"] == UNKNOWN)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Pathfinder, SpotifyError};
    use serde_json::json;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::sync::{Arc, Mutex};

    const NEW: &str = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";

    /// Spotify with `NEW` as the only code it takes, and its web player.
    /// Every request is noted, the queries by their code.
    fn spotify(web: bool) -> (ApiClient, Arc<Mutex<Vec<String>>>) {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("http://{}", server.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        std::thread::spawn(move || {
            for stream in server.incoming() {
                let mut stream = BufReader::new(stream.unwrap());
                let (mut first, mut size) = (String::new(), 0);
                stream.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    stream.read_line(&mut line).unwrap();
                    let line = line.to_lowercase();
                    assert!(first.starts_with("POST") || !line.starts_with("authorization"), "the token stays home");
                    if let Some(n) = line.strip_prefix("content-length:") {
                        size = n.trim().parse().unwrap();
                    }
                    if line.trim().is_empty() {
                        break;
                    }
                }
                let mut body = vec![0; size];
                stream.read_exact(&mut body).unwrap();
                let path = first.split(' ').nth(1).unwrap().to_owned();
                let (status, answer) = if first.starts_with("POST") {
                    let body: Value = serde_json::from_slice(&body).unwrap();
                    let code = body["extensions"]["persistedQuery"]["sha256Hash"].as_str().unwrap().to_owned();
                    let taken = code == NEW;
                    log.lock().unwrap().push(code);
                    if taken {
                        (200, json!({ "data": { "ok": true } }).to_string())
                    } else {
                        (412, "Invalid query hash".to_owned())
                    }
                } else {
                    log.lock().unwrap().push(path.clone());
                    match path.as_str() {
                        _ if !web => (503, String::new()),
                        "/" => (200, format!("<script src=\"{SCRIPTS}vendor~web-player.00000000.js\"></script><script src=\"{SCRIPTS}web-player.01234567.js\"></script>")),
                        "/cdn/build/web-player/web-player.01234567.js" => (200, format!(
                            "x=new l(\"inMain\",\"query\",\"{NEW}\",null);u=e=>\"\"+({{7:\"other\",42:\"xpui-routes-search\"}}[e]||e)+\".\"+{{7:\"11111111\",42:\"22222222\"}}[e]+\".js\",c=e=>{{42:\"33333333\"}}[e]+\".css\""
                        )),
                        "/cdn/build/web-player/xpui-routes-search.22222222.js" => (200, format!("new l(\"inPart\",\"mutation\",\"{NEW}\",null)")),
                        _ => (404, String::new()),
                    }
                };
                let head = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", answer.len());
                let _ = stream.get_mut().write_all((head + &answer).as_bytes());
            }
        });
        (ApiClient::for_host(host), asked)
    }

    #[tokio::test]
    async fn a_dropped_code_is_renewed_once() {
        let (api, asked) = spotify(true);
        let pf = Pathfinder::new(api);
        let (a, b) = ("1a".repeat(32), "2b".repeat(32));
        assert_eq!(pf.query("inMain", &a, json!({})).await.unwrap()["data"]["ok"], true);
        assert_eq!(asked.lock().unwrap().drain(..).collect::<Vec<_>>(),
            [a.as_str(), "/", "/cdn/build/web-player/web-player.01234567.js", NEW]);
        // From now on at the first try.
        pf.query("inMain", &a, json!({})).await.unwrap();
        assert_eq!(asked.lock().unwrap().drain(..).collect::<Vec<_>>(), [NEW]);
        // One that is in another part: what was read is not read again.
        pf.query("inPart", &b, json!({})).await.unwrap();
        assert_eq!(asked.lock().unwrap().drain(..).collect::<Vec<_>>(),
            [b.as_str(), "/cdn/build/web-player/xpui-routes-search.22222222.js", NEW]);
        // One that is nowhere stays an error, without asking twice.
        let c = "3c".repeat(32);
        let lost = pf.query("gone", &c, json!({})).await;
        assert!(matches!(lost, Err(SpotifyError::Status { status: 412, .. })));
        assert_eq!(asked.lock().unwrap().drain(..).collect::<Vec<_>>(), [c.as_str()]);
    }

    #[tokio::test]
    async fn without_the_web_player_it_fails_as_before() {
        let (api, asked) = spotify(false);
        let mut found = Found::default();
        assert!(look(&mut found, &api, "inMain", "old").await.is_none());
        assert!(look(&mut found, &api, "inMain", "old").await.is_none(), "and waits before it asks again");
        assert_eq!(*asked.lock().unwrap(), ["/"]);
    }

    #[test]
    fn only_codes_are_taken() {
        let script = format!(
            "l(\"a\",\"query\",\"{NEW}\")l(\"b\",\"query\",\"{}\")l(\"c\",\"query\",\"short\")l(\"no good\",\"query\",\"{NEW}\")é",
            NEW.to_uppercase()
        );
        assert_eq!(codes(&script).into_keys().collect::<Vec<_>>(), ["a"]);
        assert_eq!(main_script(&format!("{SCRIPTS}web-player.../../x.js\"")), None);
    }

    #[test]
    fn only_a_refused_code_counts() {
        let status = |status, body: &str| Err(SpotifyError::Status { status, body: body.into() });
        assert!(is_refused(&status(412, "")));
        assert!(is_refused(&status(400, "PersistedQueryNotFound")));
        assert!(is_refused(&Ok(json!({ "errors": [{ "message": "PersistedQueryNotFound" }] }))));
        for other in [status(400, "bad variable"), status(401, ""), status(403, ""), status(429, ""), status(503, ""),
            Ok(json!({ "errors": [{ "message": "slow" }], "data": {} })), Ok(json!({ "data": {} }))] {
            assert!(!is_refused(&other));
        }
    }

    /// Reads Spotify's public page, without an account.
    #[tokio::test]
    #[ignore = "asks open.spotify.com"]
    async fn live_the_web_player_names_our_queries() {
        let (api, mut found) = (ApiClient::new(""), Found::default());
        let ours = ["home", "getTrack", "queryArtistOverview", "fetchPlaylist", "libraryV3", "searchDesktop",
            "browseAll", "searchTracks", "userTopContent", "queryArtistDiscographyAll", "queryTrackCreditsGroupedModal"];
        for name in ours {
            assert!(look(&mut found, &api, name, "").await.is_some(), "{name}");
        }
    }
}

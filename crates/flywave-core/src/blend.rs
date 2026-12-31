//! Blends: a playlist that Spotify makes from the tastes of a few people. One
//! of them asks for a link, and whoever opens it can join.
use crate::{
    catalog::{ImageSet, ImageSource},
    ApiClient, SpotifyError,
};
use serde_json::Value;

const BASE: &str = "https://spclient.wg.spotify.com/blend-invitation";
/// Without the length of an empty body Spotify answers 411.
const EMPTY: [(&str, &str); 2] = [("Accept", "application/json"), ("Content-Length", "0")];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// Nobody was invited yet, or this is the listener's own invitation.
    #[default]
    Pending,
    Ready,
    Full,
    Joined,
    Gone,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    pub uri: String,
    pub name: String,
    pub photo: String,
}
impl Person {
    pub fn art(&self) -> ImageSet {
        let sources = match self.photo.as_str() {
            "" => Vec::new(),
            url => vec![ImageSource { url: url.into(), width: None, height: None }],
        };
        ImageSet { sources }
    }
}

/// An invitation as Spotify describes it, in the language of the app.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Invitation {
    pub state: State,
    pub title: String,
    pub subtitle: String,
    pub note: String,
    pub people: Vec<Person>,
    /// Once there is one.
    pub playlist: Option<String>,
}

fn status(body: &str) -> SpotifyError {
    SpotifyError::Status { status: 200, body: body.into() }
}

fn parse_invitation(v: &Value) -> Option<Invitation> {
    let text = |key: &str| v[key].as_str().unwrap_or_default().trim().to_owned();
    let state = match v["page_type"].as_str()? {
        "PENDING_INVITATION" => State::Pending,
        "READY_TO_JOIN_EMPTY_BLEND" | "READY_TO_JOIN_ALREADY_CREATED_BLEND" => State::Ready,
        "MAX_MEMBERS" => State::Full,
        "ALREADY_JOINED" => State::Joined,
        "DELETED" => State::Gone,
        _ => return None,
    };
    let person = |p: &Value| {
        let of = |key: &str| p[key].as_str().unwrap_or_default().to_owned();
        let (name, user) = (of("name"), of("username"));
        let photo = Some(of("image_url")).filter(|u| u.starts_with("https://")).unwrap_or_default();
        (!name.is_empty() || !user.is_empty()).then(|| Person {
            uri: if user.is_empty() { String::new() } else { format!("spotify:user:{user}") },
            name: if name.is_empty() { user } else { name },
            photo,
        })
    };
    let mut people: Vec<Person> =
        v["members"].as_array().into_iter().flatten().chain([&v["recipient"]]).filter_map(person).collect();
    let mut seen = std::collections::HashSet::new();
    people.retain(|p| p.uri.is_empty() || seen.insert(p.uri.clone()));
    Some(Invitation {
        state,
        title: text("title"),
        subtitle: text("subtitle"),
        note: text("footnote"),
        people,
        playlist: playlist_in(v),
    })
}

fn playlist_in(v: &Value) -> Option<String> {
    v["playlist_uri"].as_str().filter(|u| u.starts_with("spotify:playlist:")).map(str::to_owned)
}

/// The name of an invitation in the text that goes around with its link.
pub fn invitation_in(text: &str) -> Option<String> {
    let (_, rest) = text.split_once("open.spotify.com/")?;
    let (_, rest) = rest.split_once("blend/taste-match/")?;
    let id: String = rest.chars().take_while(char::is_ascii_alphanumeric).collect();
    (!id.is_empty()).then_some(id)
}

/// A new link to invite somebody.
pub async fn new_link(api: &ApiClient) -> Result<String, SpotifyError> {
    let reply = api.post_bytes_with_headers(&format!("{BASE}/v1/generate"), Vec::new(), &EMPTY).await?;
    let v: Value = serde_json::from_slice(&reply)?;
    let link = v["invite"].as_str().filter(|l| l.starts_with("https://"));
    link.map(str::to_owned).ok_or_else(|| status("no link in the reply"))
}

pub async fn load_invitation(api: &ApiClient, id: &str) -> Result<Invitation, SpotifyError> {
    let v = api.get_json(&format!("{BASE}/v3/view-invitation/{id}")).await?;
    parse_invitation(&v).ok_or_else(|| status("not an invitation"))
}

/// Joins, and gives the playlist.
pub async fn join(api: &ApiClient, id: &str) -> Result<String, SpotifyError> {
    let v = api.put_empty(&format!("{BASE}/v2/join/{id}")).await?;
    playlist_in(&v).ok_or_else(|| status("no playlist in the reply"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Spotify answers 411 to a request that does not say that it is empty.
    #[tokio::test]
    async fn an_empty_request_says_so() {
        use std::io::{BufRead, BufReader, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api = ApiClient::for_host(format!("http://{}", server.local_addr().unwrap()));
        let asked = std::thread::spawn(move || {
            let reply = r#"{"invite":"https://i/x","playlist_uri":"spotify:playlist:p"}"#;
            [0, 1].map(|_| {
                let mut stream = BufReader::new(server.accept().unwrap().0);
                let mut head = String::new();
                while stream.read_line(&mut head).unwrap_or(0) > 2 {}
                let answer = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len());
                stream.get_mut().write_all(answer.as_bytes()).unwrap();
                head.to_ascii_lowercase()
            })
        });
        assert_eq!(new_link(&api).await.unwrap(), "https://i/x");
        assert_eq!(join(&api, "ab").await.unwrap(), "spotify:playlist:p");
        let [link, join] = asked.join().unwrap();
        assert!(link.starts_with("post /blend-invitation/v1/generate ") && join.starts_with("put /blend-invitation/v2/join/ab "));
        for head in [link, join] {
            assert_eq!(head.matches("content-length: 0\r\n").count(), 1, "{head}");
        }
    }

    #[test]
    fn an_invitation_is_found_in_its_message() {
        let id = |s: &str| invitation_in(s);
        let message = "Ana te invitó. Únete. https://open.spotify.com/blend/taste-match/ab12cd?si=x&fallback=getapp";
        assert_eq!(id(message).as_deref(), Some("ab12cd"));
        assert_eq!(id("https://open.spotify.com/intl-es/blend/taste-match/ab12cd").as_deref(), Some("ab12cd"));
        assert_eq!(id("https://open.spotify.com/blend/taste-match/"), None);
        assert_eq!(id("https://open.spotify.com/playlist/ab12cd"), None);
        assert_eq!(id("blend/taste-match/ab12cd"), None);
    }

    #[test]
    fn an_invitation_says_who_and_how() {
        let ana = json!({ "name": "Ana", "username": "ana", "image_url": "https://i/a", "hash": "" });
        let me = json!({ "name": "", "username": "me", "image_url": null });
        let v = json!({
            "page_type": "READY_TO_JOIN_EMPTY_BLEND", "title": "Join Ana ", "subtitle": "s", "footnote": null,
            "members": [ana, ana], "recipient": me, "playlist_uri": null
        });
        let i = parse_invitation(&v).unwrap();
        assert_eq!((i.state, i.title.as_str(), i.note.as_str(), i.playlist), (State::Ready, "Join Ana", "", None));
        let people: Vec<_> = i.people.iter().map(|p| (p.uri.as_str(), p.name.as_str(), p.photo.as_str())).collect();
        assert_eq!(people, [("spotify:user:ana", "Ana", "https://i/a"), ("spotify:user:me", "me", "")]);
        let joined = parse_invitation(&json!({ "page_type": "ALREADY_JOINED", "playlist_uri": "spotify:playlist:p" })).unwrap();
        assert_eq!((joined.state, joined.playlist.as_deref()), (State::Joined, Some("spotify:playlist:p")));
        assert!(parse_invitation(&json!({ "page_type": "SOMETHING_NEW" })).is_none() && parse_invitation(&json!({})).is_none());
    }
}

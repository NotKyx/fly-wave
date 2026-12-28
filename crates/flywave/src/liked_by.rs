//! The liked songs of one artist, a list of its own. It is made here from
//! Liked Songs, which are loaded anyway, and follows them.
use super::*;

const LIST: &str = "spotify:collection:artist:";

/// The address of the list for this artist.
fn list_of(artist: &str) -> Option<String> {
    Some(format!("{LIST}{}", artist.strip_prefix("spotify:artist:")?))
}

/// The artist whose liked songs this address stands for.
pub fn artist_in(uri: &str) -> Option<String> {
    Some(format!("spotify:artist:{}", uri.strip_prefix(LIST)?))
}

/// Guests count too: a duet is a song of both.
fn by<'a>(liked: &'a [Track], artist: &'a str) -> impl Iterator<Item = &'a Track> {
    liked.iter().filter(move |t| t.artists.iter().any(|a| a.uri == artist))
}

/// The list as a page, the last song liked first.
fn page(liked: &[Track], uri: &str, art: Option<ImageSet>) -> PlaylistPage {
    let artist = artist_in(uri).unwrap_or_default();
    let mut tracks: Vec<Track> = by(liked, &artist).cloned().collect();
    tracks.sort_by(|a, b| b.added_at.cmp(&a.added_at));
    let known = tracks.iter().flat_map(|t| &t.artists).find(|a| a.uri == artist);
    let name = known.map(|a| a.name.clone()).unwrap_or_default();
    let title = match name.as_str() {
        "" => tr("Liked Songs").to_owned(),
        name => tf("Liked songs by {artist}", &[("artist", name)]),
    };
    PlaylistPage {
        uri: uri.into(),
        title,
        owner: name,
        art: art.or_else(|| tracks.first().map(|t| t.art.clone())).unwrap_or_default(),
        total_tracks: tracks.len() as u64,
        total_ms: tracks.iter().map(|t| t.duration_ms).sum(),
        tracks,
        ..Default::default()
    }
}

/// Liked Songs as they were when something was last made from them.
#[derive(Default)]
pub struct Seen {
    lists: Option<Arc<Page>>,
    /// The artist on screen, and how many songs of theirs there are.
    count: Option<(String, Arc<Page>, u64)>,
}

fn same(a: Option<&Arc<Page>>, b: Option<&Arc<Page>>) -> bool {
    a.zip(b).is_some_and(|(a, b)| Arc::ptr_eq(a, b))
}

impl Desk {
    /// A row on the artist's page that opens the list, if there is any song.
    pub fn liked_row(&mut self, ui: &mut Ui, a: &ArtistPage) {
        let (count, Some(uri)) = (self.liked_count(&a.uri), list_of(&a.uri)) else {
            return;
        };
        if count == 0 {
            return;
        }
        let card = Card {
            uri,
            kind: EntityKind::Playlist,
            title: tr("Liked Songs").into(),
            subtitle: pages::song_count(count),
            art: a.art.clone(),
            color: None,
            round: true,
            track: None,
        };
        let line = row(ui, 66.);
        self.quick(ui, sub(line, 0., 0., line.width().min(420.), 66.), &card);
        ui.space(6.);
    }
    fn liked_count(&mut self, artist: &str) -> u64 {
        let Some(now) = self.pages.get(&Route::item(LIKED)) else {
            return 0;
        };
        if let Some((name, seen, n)) = &self.v.liked_by.count {
            if name == artist && Arc::ptr_eq(seen, now) {
                return *n;
            }
        }
        let n = match now.as_ref() {
            Page::List(l) => by(&l.tracks, artist).count() as u64,
            _ => 0,
        };
        self.v.liked_by.count = Some((artist.into(), now.clone(), n));
        n
    }
    /// Asks for one of these lists. It comes with Liked Songs.
    pub fn load_liked_by(&mut self, r: Route) {
        self.serial += 1;
        self.errors.remove(&r);
        self.loading.insert(r, self.serial);
        self.v.liked_by.lists = None;
        let liked = Route::item(LIKED);
        if self.errors.contains_key(&liked) {
            self.reload(liked)
        } else {
            self.ensure(&liked)
        }
        self.follow_likes()
    }
    /// Makes these lists again when a song was liked or no longer is.
    pub fn follow_likes(&mut self) {
        let liked = Route::item(LIKED);
        let ours = |r: &&Route| artist_in(r.uri()).is_some();
        let Some(now) = self.pages.get(&liked).cloned() else {
            if let Some(why) = self.errors.get(&liked).copied() {
                let waiting: Vec<Route> = self.loading.keys().filter(ours).cloned().collect();
                for r in waiting {
                    self.loading.remove(&r);
                    self.errors.insert(r, why);
                }
            }
            return;
        };
        if same(self.v.liked_by.lists.as_ref(), Some(&now)) {
            return;
        }
        let mut lists: Vec<Route> = self.pages.keys().filter(ours).cloned().collect();
        lists.extend(self.loading.keys().filter(ours).cloned());
        if let Page::List(l) = now.as_ref() {
            for r in lists {
                let artist = Route::item(&artist_in(r.uri()).unwrap_or_default());
                let art = match self.pages.get(&artist).map(AsRef::as_ref) {
                    Some(Page::Artist(a)) => Some(a.art.clone()),
                    _ => None,
                };
                let made = page(&l.tracks, r.uri(), art);
                self.loading.remove(&r);
                self.pages.insert(r, Arc::new(Page::List(made)));
            }
        }
        self.v.liked_by.lists = Some(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(uri: &str, artists: &[&str], added: &str) -> Track {
        let artist = |n: &&str| ArtistRef { uri: format!("spotify:artist:{n}"), name: n.to_uppercase() };
        Track {
            uri: uri.into(),
            artists: artists.iter().map(artist).collect(),
            added_at: added.into(),
            duration_ms: 1000,
            ..Default::default()
        }
    }

    #[test]
    fn only_the_songs_of_the_artist_the_last_liked_first() {
        let liked = [
            song("old", &["ana"], "2026-01-02T00:00:00Z"),
            song("other", &["leo"], "2026-03-01T00:00:00Z"),
            song("duet", &["leo", "ana"], "2026-02-01T00:00:00Z"),
        ];
        let uri = list_of("spotify:artist:ana").unwrap();
        assert_eq!(artist_in(&uri).as_deref(), Some("spotify:artist:ana"));
        let made = page(&liked, &uri, None);
        let songs: Vec<_> = made.tracks.iter().map(|t| t.uri.as_str()).collect();
        assert_eq!(songs, ["duet", "old"]);
        assert_eq!((made.title.as_str(), made.owner.as_str()), ("Liked songs by ANA", "ANA"));
        assert_eq!((made.total_tracks, made.total_ms), (2, 2000));
        // The last one that was unliked leaves an empty list, not another's.
        let none = page(&liked[1..2], &uri, None);
        assert!(none.tracks.is_empty() && none.title == "Liked Songs");
    }

    #[test]
    fn other_addresses_are_not_these_lists() {
        for uri in [LIKED, LIKED_SONGS_URI, "spotify:artist:ana", "spotify:playlist:a", ""] {
            assert_eq!(artist_in(uri), None, "{uri}");
        }
        assert_eq!(list_of("spotify:album:a"), None);
        // It opens as a list, and is played as one that only is here.
        let uri = list_of("spotify:artist:ana").unwrap();
        assert_eq!(Route::link(&uri), Some(Route::item(&uri)));
        assert!(!hosted::liked_songs(&uri));
    }
}

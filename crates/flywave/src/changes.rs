//! Serialize dependent writes. Keep just the affected page Arcs for rollback.
use super::*;
use menus::Menu;
use actions::{PlaylistPosition as Position, RootlistPosition as Root};
#[derive(Clone)]
pub enum Change {
    Like(Track, bool),
    Save(LibraryItem, bool),
    Follow(String, bool),
    Pin(String, bool),
    Create(String, bool),
    Edit(String, String, String),
    Public(String, bool),
    Delete(String),
    /// With the name of the playlist, songs that it has already are not added
    /// again without asking.
    Add(String, Vec<Track>, Option<String>),
    Remove(String, String),
    /// Rows of a playlist, by their names there, to stay together.
    Move(String, Vec<String>, Position),
    Place(String, Root),
}
use Change::*;
/// How a change that did not fail went.
#[derive(Debug)]
pub enum Done {
    Saved,
    Created(String),
    /// Not done: the playlist has these of them already.
    Repeated(Vec<String>),
}
pub struct Undo {
    pages: Pages,
    keys: Vec<Route>,
    /// Pages that were not there yet and whose loading the change stopped.
    pub cut: Vec<Route>,
    delete: Option<String>,
    message: &'static str,
    membership: Option<(String, bool)>,
    /// The playlist and the songs, to ask if it turns out to have some.
    repeat: Option<(String, String, Vec<Track>)>,
}
impl Change {
    fn message(&self) -> &'static str {
        match self {
            Like(_, true) => tr("Added to Liked Songs"),
            Like(_, false) => tr("Removed from Liked Songs"),
            Save(i, true) if i.kind == LibraryKind::Artist => tr("Following"),
            Save(i, false) if i.kind == LibraryKind::Artist => tr("Unfollowed"),
            Save(_, true) => tr("Saved to Your Library"),
            Save(_, false) => tr("Removed from Your Library"),
            Follow(_, true) => tr("Following"),
            Follow(_, false) => tr("Unfollowed"),
            Pin(_, true) => tr("Pinned"),
            Pin(_, false) => tr("Unpinned"),
            Create(_, true) => tr("Folder created"),
            Create(_, false) => tr("Playlist created"),
            Edit(..) => tr("Changes saved"),
            Public(_, true) => tr("Made public"),
            Public(_, false) => tr("Made private"),
            Delete(_) => tr("Removed from library"),
            Add(..) => tr("Added to playlist"),
            Remove(..) => tr("Removed from playlist"),
            Move(_, ids, _) if ids.len() > 1 => tr("Tracks moved"),
            Move(..) => tr("Track moved"),
            Place(..) => tr("Playlist moved"),
        }
    }
    async fn apply(self, j: &Jobs) -> Result<Done, SpotifyError> {
        let a = &j.api;
        let user = &j.user;
        match self {
            Like(t, true) => actions::like_tracks(a, &[t.uri]).await?,
            Like(t, false) => actions::unlike_tracks(a, &[t.uri]).await?,
            Save(i, on) => match (i.kind, on) {
                (LibraryKind::Playlist, true) => {
                    actions::add_to_rootlist(a, user, &[i.uri], Root::Top).await?
                }
                (LibraryKind::Playlist, false) => {
                    actions::remove_from_rootlist(a, user, &[i.uri]).await?
                }
                (_, true) => actions::add_to_library(a, &[i.uri], None).await?,
                (_, false) => actions::remove_from_library(a, &[i.uri]).await?,
            },
            Follow(u, true) => actions::follow_users(a, &[u]).await?,
            Follow(u, false) => actions::unfollow_users(a, &[u]).await?,
            Pin(u, true) => actions::pin_library_item(a, &u).await?,
            Pin(u, false) => actions::unpin_library_item(a, &u).await?,
            Create(name, true) => {
                actions::create_folder(a, user, &name, Root::Top).await?;
            }
            Create(name, false) => {
                return Ok(Done::Created(
                    actions::create_playlist(a, user, &name, Root::Top).await?,
                ))
            }
            Edit(u, n, _) if u.contains(":folder:") => {
                actions::rename_folder(a, user, &u, &n).await?
            }
            Edit(u, n, d) => {
                actions::update_playlist_metadata(
                    a,
                    &u,
                    actions::PlaylistMetadataUpdate {
                        name: Some(&n),
                        description: (!d.is_empty()).then_some(d.as_str()),
                        clear_description: d.is_empty(),
                    },
                )
                .await?
            }
            Public(u, on) => actions::set_playlist_public(a, user, &u, on).await?,
            Delete(u) if u.contains(":folder:") => actions::delete_folder(a, user, &u).await?,
            Delete(u) => actions::delete_playlist(a, user, &u).await?,
            Add(u, songs, ask) => {
                let songs: Vec<String> = songs.into_iter().map(|t| t.uri).collect();
                // Without an answer they are added, as it was asked for.
                if ask.is_some() {
                    let has = actions::playlist_has(a, &u, &songs);
                    if let Ok(Ok(there)) = tokio::time::timeout(Duration::from_secs(5), has).await {
                        if !there.is_empty() {
                            return Ok(Done::Repeated(there));
                        }
                    }
                }
                // Spotify takes a hundred at a time.
                for part in songs.chunks(100) {
                    actions::add_to_playlist(a, &u, part, Position::Bottom, None).await?
                }
            }
            Remove(u, id) => actions::remove_from_playlist(a, &u, &[id]).await?,
            Move(u, ids, pos) => actions::move_playlist_items(a, &u, &ids, pos).await?,
            Place(u, pos) => actions::move_in_rootlist(a, user, &[u], pos).await?,
        }
        Ok(Done::Saved)
    }
    fn keys(&self) -> Vec<Route> {
        match self {
            Follow(u, _) => vec![Route::User(u.clone())],
            Like(..) => vec![Route::item(LIKED), Route::library()],
            Add(u, ..) | Remove(u, _) | Move(u, ..) | Edit(u, ..) | Public(u, _)
                if !u.contains(":folder:") =>
            {
                vec![Route::item(u), Route::library()]
            }
            _ => vec![Route::library()],
        }
    }
    pub fn preview(&self, p: &mut Page, root: bool) {
        match p {
            Page::User(p) => {
                if let Follow(_, value) = self {
                    p.is_following = *value
                }
            }
            Page::Library(lib) => {
                let items = &mut lib.items;
                match self {
                    Save(i, true) if root => items.insert(0, i.clone()),
                    Save(i, false) => items.retain(|x| x.uri != i.uri),
                    Delete(u) => items.retain(|x| x.uri != *u),
                    Create(n, f) if root => items.insert(
                        0,
                        LibraryItem {
                            name: n.clone(),
                            kind: if *f {
                                LibraryKind::Folder
                            } else {
                                LibraryKind::Playlist
                            },
                            subtitle: tr("Saving…").into(),
                            ..Default::default()
                        },
                    ),
                    Edit(u, n, _) => {
                        if let Some(i) = items.iter_mut().find(|x| x.uri == *u) {
                            i.name = n.clone()
                        }
                    }
                    Pin(u, val) => {
                        if let Some(i) = items.iter_mut().find(|x| x.uri == *u) {
                            i.pinned = *val
                        }
                        items.sort_by_key(|x| !x.pinned)
                    }
                    Place(u, pos) => {
                        if let Some(i) = items.iter().position(|x| x.uri == *u) {
                            let x = items.remove(i);
                            match pos {
                                Root::Top if root => items.insert(0, x),
                                Root::Bottom if root => items.push(x),
                                _ => (),
                            }
                        }
                    }
                    _ => (),
                }
            }
            Page::List(l) => {
                match self {
                    Like(t, true) => {
                        l.tracks.insert(0, t.clone());
                        l.uids.insert(0, String::new())
                    }
                    Like(t, false) => {
                        if let Some(i) = l.tracks.iter().position(|x| x.uri == t.uri) {
                            l.tracks.remove(i);
                            if i < l.uids.len() {
                                l.uids.remove(i);
                            }
                        }
                    }
                    Edit(_, n, d) => {
                        l.title = n.clone();
                        l.description = d.clone()
                    }
                    Add(_, songs, _) => {
                        l.tracks.extend(songs.iter().cloned());
                        l.uids.extend(songs.iter().map(|_| String::new()))
                    }
                    Remove(_, id) if !id.is_empty() && l.uids.len() == l.tracks.len() => {
                        if let Some(i) = l.uids.iter().position(|x| x == id) {
                            l.tracks.remove(i);
                            l.uids.remove(i);
                        }
                    }
                    Move(_, ids, pos) if l.uids.len() == l.tracks.len() => {
                        let moves = |uid: &String| !uid.is_empty() && ids.contains(uid);
                        let Some(first) = l.uids.iter().position(moves) else { return };
                        let rows = std::mem::take(&mut l.uids).into_iter().zip(std::mem::take(&mut l.tracks));
                        let (moved, mut rows): (Vec<_>, Vec<_>) = rows.partition(|(uid, _)| moves(uid));
                        let place = |k: &String| rows.iter().position(|(uid, _)| uid == k);
                        let dest = match pos {
                            Position::Top => 0,
                            Position::Bottom => rows.len(),
                            Position::BeforeUid(k) => place(k).unwrap_or(first),
                            Position::AfterUid(k) => place(k).map_or(first, |i| i + 1),
                        };
                        rows.splice(dest..dest, moved);
                        (l.uids, l.tracks) = rows.into_iter().unzip();
                    }
                    _ => (),
                }
                l.total_tracks = l.tracks.len() as u64;
                l.total_ms = l.tracks.iter().map(|t| t.duration_ms).sum()
            }
            _ => (),
        }
    }
}
/// Another change has to wait for this one, so it can't wait forever.
const LIMIT: Duration = Duration::from_secs(30);

/// What came of it, unless it failed or took too long.
async fn in_time<T, E>(limit: Duration, work: impl std::future::Future<Output = Result<T, E>>) -> Option<T> {
    tokio::time::timeout(limit, work).await.ok()?.ok()
}

#[tokio::test]
async fn a_change_without_an_answer_ends() {
    let limit = Duration::from_millis(20);
    assert_eq!(in_time(limit, std::future::pending::<Result<u8, ()>>()).await, None);
    assert_eq!(in_time(limit, async { Err::<u8, _>(()) }).await, None);
    assert_eq!(in_time(limit, async { Ok::<_, ()>(7) }).await, Some(7));
}

impl Desk {
    /// Adds songs to a playlist, or asks first if some are there already.
    pub fn add_to_list(&mut self, ctx: &mut Context, uri: String, name: String, songs: Vec<Track>) {
        let there: Vec<String> = match self.pages.get(&Route::item(&uri)).map(AsRef::as_ref) {
            Some(Page::List(l)) => {
                let has: HashSet<&str> = l.tracks.iter().map(|t| t.uri.as_str()).collect();
                songs.iter().filter(|t| has.contains(t.uri.as_str())).map(|t| t.uri.clone()).collect()
            }
            _ => Vec::new(),
        };
        if !there.is_empty() && self.pending.is_none() {
            self.popup(ctx, Menu::Repeated(uri, name, songs, there))
        } else {
            self.change(ctx, Add(uri, songs, Some(name)))
        }
    }
    pub fn change(&mut self, ctx: &mut Context, c: Change) {
        if !self.begin_change(c) {
            ctx.toast(Some(Icon::Clock), tr("Wait for the current edit to finish"));
        }
    }
    /// Shows the change and sends it, unless another one is still on its way.
    fn begin_change(&mut self, c: Change) -> bool {
        if self.pending.is_some() {
            return false;
        }
        let repeat = match &c {
            Add(u, songs, Some(name)) => Some((u.clone(), name.clone(), songs.clone())),
            _ => None,
        };
        let mut keys = c.keys();
        if !matches!(c, Like(..) | Follow(..) | Add(..) | Remove(..) | Move(..)) {
            keys.extend(
                self.pages
                    .keys()
                    .filter(|r| matches!(r,Route::Library(u) if !u.is_empty()))
                    .cloned(),
            );
        }
        let mut old = Pages::new();
        let mut cut = Vec::new();
        for r in &keys {
            if self.loading.remove(r).is_some() && !self.pages.contains_key(r) {
                cut.push(r.clone());
            }
            if let Some(p) = self.pages.get_mut(r) {
                old.insert(r.clone(), p.clone());
                c.preview(Arc::make_mut(p), r == &Route::library())
            }
        }
        if let Like(t, val) = &c {
            if *val {
                self.likes.insert(t.uri.clone());
            } else {
                self.likes.remove(&t.uri);
            }
        }
        self.v.revision += 1;
        let membership = if let Save(i, value) = &c {
            Some((
                i.uri.clone(),
                self.v
                    .membership
                    .insert(i.uri.clone(), *value)
                    .unwrap_or(!value),
            ))
        } else {
            None
        };
        self.pending = Some(Undo {
            pages: old,
            keys,
            cut,
            delete: if let Delete(u) = &c {
                Some(u.clone())
            } else {
                None
            },
            message: c.message(),
            membership,
            repeat,
        });
        let j = self.jobs.clone();
        tokio::spawn(async move {
            let result = in_time(LIMIT, c.apply(&j))
                .await
                .ok_or_else(|| tr("Couldn’t save changes. Refreshing from Spotify."));
            j.send(Event::Changed(result));
        });
        true
    }
    /// Returns what to tell the listener, if the window is there to show it.
    pub fn finish_change(
        &mut self,
        res: Result<Done, &'static str>,
    ) -> Option<(Icon, &'static str)> {
        let mut undo = self.pending.take()?;
        let mut add_after: Option<(String, Track)> = None;
        let said = match res {
            Err(msg) => {
                self.v.create_add_track = None;
                if let Some((u, value)) = undo.membership {
                    self.v.membership.insert(u, value);
                }
                self.pages.extend(undo.pages);
                if let Some(Page::List(l)) = self.pages.get(&Route::item(LIKED)).map(AsRef::as_ref)
                {
                    self.likes = l.tracks.iter().map(|t| t.uri.clone()).collect()
                }
                Some((Icon::Warning, msg))
            }
            Ok(Done::Repeated(there)) => {
                self.pages.extend(undo.pages);
                self.v.repeated = undo.repeat.map(|(u, name, songs)| Menu::Repeated(u, name, songs, there));
                // Nothing changed there.
                undo.keys.retain(|k| undo.cut.contains(k));
                None
            }
            Ok(done) => {
                if let Some(u) = undo.delete {
                    self.pages.remove(&Route::item(&u));
                    self.pages.remove(&Route::Library(u.clone()));
                    undo.cut.retain(|r| r.uri() != u);
                    if self.route.uri() == u {
                        self.go(Route::library())
                    }
                }
                if let Done::Created(u) = done {
                    if let Some(track) = self.v.create_add_track.take() {
                        add_after = Some((u, track));
                    } else {
                        self.go(Route::item(&u))
                    }
                }
                Some((Icon::Check, undo.message))
            }
        };
        for k in undo.keys {
            if k == Route::library() || self.pages.contains_key(&k) || undo.cut.contains(&k) {
                self.reload(k)
            }
        }
        if let Some((u, track)) = add_after {
            self.begin_change(Change::Add(u, vec![track], None));
        }
        said
    }
    /// Whether the song that plays is liked, if that is known and can change.
    #[cfg(windows)]
    pub fn playing_liked(&self) -> Option<bool> {
        let t = self.audio.now_playing.as_ref()?;
        let known = t.uri.starts_with("spotify:episode:")
            || t.uri.starts_with("spotify:track:")
                && self.pages.contains_key(&Route::item(LIKED));
        (t.narration.is_none() && known).then(|| self.saved(&t.uri))
    }
    /// The same as the heart in the player, also with the window minimized.
    pub fn like_playing(&mut self) {
        let Some(t) = self.audio.now_playing.clone().filter(|t| t.narration.is_none()) else {
            return;
        };
        if let Some(change) = self.liking(&t) {
            self.begin_change(change);
        }
    }
    pub fn like(&mut self, ctx: &mut Context, t: &Track) {
        if let Some(change) = self.liking(t) {
            self.change(ctx, change)
        } else if t.uri.starts_with("spotify:track:") {
            self.reload(Route::item(LIKED));
            ctx.toast(Some(Icon::Clock), tr("Refreshing Liked Songs"));
        }
    }
    /// The change that likes it or takes the like away. A song has none until
    /// Liked Songs is there.
    fn liking(&self, t: &Track) -> Option<Change> {
        let on = !self.saved(&t.uri);
        if t.uri.starts_with("spotify:episode:") {
            Some(Save(
                LibraryItem {
                    uri: t.uri.clone(),
                    name: t.title.clone(),
                    art: t.art.clone(),
                    ..Default::default()
                },
                on,
            ))
        } else if t.uri.starts_with("spotify:track:")
            && self.pages.contains_key(&Route::item(LIKED))
        {
            Some(Like(t.clone(), on))
        } else {
            None
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn moving_duplicates_uses_row_ids() {
        let t = Track {
            uri: "same".into(),
            ..Default::default()
        };
        let mut p = Page::List(PlaylistPage {
            tracks: vec![t.clone(), t.clone(), t],
            uids: vec!["a".into(), "b".into(), "c".into()],
            ..Default::default()
        });
        Move("p".into(), vec!["a".into()], Position::AfterUid("b".into())).preview(&mut p, false);
        Remove("p".into(), "c".into()).preview(&mut p, false);
        let Page::List(l) = p else { panic!() };
        assert_eq!(l.uids, ["b", "a"]);
        assert_eq!(l.total_tracks, 2);
    }
    #[test]
    fn several_rows_move_together() {
        let song = |n: &str| Track { uri: n.into(), ..Default::default() };
        let names = ["a", "b", "c", "d", "e"];
        let after = |ids: &[&str], pos: Position| {
            let mut p = Page::List(PlaylistPage {
                tracks: names.map(song).to_vec(),
                uids: names.map(String::from).to_vec(),
                ..Default::default()
            });
            let ids = ids.iter().map(|id| id.to_string()).collect();
            Move("p".into(), ids, pos).preview(&mut p, false);
            let Page::List(l) = p else { panic!() };
            assert!(l.tracks.iter().map(|t| &t.uri).eq(&l.uids), "each song keeps its row");
            l.uids.concat()
        };
        assert_eq!(after(&["a", "c"], Position::BeforeUid("e".into())), "bdace");
        assert_eq!(after(&["d", "e"], Position::BeforeUid("a".into())), "deabc");
        assert_eq!(after(&["b"], Position::Bottom), "acdeb");
        assert_eq!(after(&["d"], Position::Top), "dabce");
        assert_eq!(after(&["gone"], Position::Top), "abcde");
    }
}

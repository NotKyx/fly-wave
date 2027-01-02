use super::*;
fn extras_path() -> PathBuf {
    user_data::data_dir().join("interface.json")
}
pub fn saved_extras() -> Option<Extras> {
    user_data::load_settings(&extras_path())
}
/// What the settings say about updates before anyone signs in.
pub fn manual_updates() -> bool {
    saved_extras().is_some_and(|e| e.manual_updates)
}
pub fn close_behavior() -> CloseBehavior {
    saved_extras().map(|e| e.close_behavior).unwrap_or_default()
}
/// The chosen size and colors, for the first frame.
pub fn saved_look(ctx: &mut Context) {
    if let Some(extra) = saved_extras() {
        extra.apply_look(ctx)
    }
}

/// How many songs the player on this computer is ahead of what the servers
/// said last. `None` when the two do not fit together.
fn ahead(spot: &soloist::Spot, remote: &connect::RemotePlayerView) -> Option<usize> {
    if spot.uri == remote.track.uri {
        return (!spot.uri.is_empty()).then_some(0);
    }
    let next = remote.next.iter().take(3);
    next.enumerate().find(|(_, t)| t.uri == spot.uri).map(|(i, _)| i + 1)
}

/// What the servers will say once they know that `n` songs went by. The list
/// of what comes next stays whole, since its places are used to skip.
fn moved_on(remote: &connect::RemotePlayerView, n: usize) -> connect::RemotePlayerView {
    let mut moved = remote.clone();
    moved.track = remote.next[n - 1].clone();
    moved.duration_ms = 0;
    moved.position_ms = 0;
    moved.is_buffering = false;
    moved
}

/// Whether the active device really plays. For Soloist its own word counts.
fn sounding(cluster: &connect::ClusterView, own: Option<&soloist::Status>) -> bool {
    match own.filter(|s| s.device_id == cluster.active_device_id) {
        Some(s) => s.active && s.sound == soloist::Sound::Playing,
        None => cluster.player.is_active_playing() && !cluster.player.is_buffering,
    }
}

fn history_label(item: &RecentItem) -> Option<(String, String)> {
    (item.kind == EntityKind::Track).then(|| {
        (
            item.title.trim().to_lowercase(),
            item.subtitle.trim().to_lowercase(),
        )
    })
}

fn merge_search_history(
    local: &[RecentItem],
    server: &[RecentItem],
    hidden: &[String],
) -> Vec<RecentItem> {
    let hidden: HashSet<&str> = hidden.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut seen_labels = HashSet::new();
    for item in local.iter().chain(server) {
        if item.uri.is_empty()
            || hidden.contains(item.uri.as_str())
            || !seen.insert(item.uri.clone())
        {
            continue;
        }
        if let Some(label) = history_label(item) {
            if !seen_labels.insert(label) {
                continue;
            }
        }
        out.push(item.clone());
    }
    out.truncate(80);
    out
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn remote_image_url(raw: &str) -> Option<String> {
    if let Some(id) = raw.strip_prefix("spotify:image:") {
        return Some(format!("https://i.scdn.co/image/{id}"));
    }
    if raw.starts_with("https://") || raw.starts_with("http://") {
        return Some(raw.into());
    }
    if raw.len() >= 32 && raw.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Some(format!("https://i.scdn.co/image/{raw}"));
    }
    None
}

/// When to look again while a song plays: four times a second, as the time
/// shown changes. The end of a song and a new one on its way are looked at
/// more often, because what comes next is asked for there.
fn playing_delay(position_ms: u64, duration_ms: u64, starting: bool) -> u64 {
    const ENDING: u64 = 2000;
    const QUICK: u64 = 125;
    let left = duration_ms.saturating_sub(position_ms);
    if starting || duration_ms > 0 && left <= ENDING {
        return QUICK;
    }
    (250 - position_ms % 250).max(20)
}

/// Whether Soloist and the servers' last word agree that it is the player.
fn plays_on(cluster: &connect::ClusterView, own: &soloist::Status) -> bool {
    own.active && !own.device_id.is_empty() && cluster.active_device_id == own.device_id
}

#[test]
fn soloist_is_the_player_only_when_both_say_so() {
    let cluster = |id: &str| connect::ClusterView {
        active_device_id: id.into(),
        ..Default::default()
    };
    let own = |active, id: &str| soloist::Status {
        active,
        device_id: id.into(),
        ..Default::default()
    };
    assert!(plays_on(&cluster("a"), &own(true, "a")));
    assert!(!plays_on(&cluster("a"), &own(false, "a")), "it ended");
    assert!(!plays_on(&cluster("phone"), &own(true, "a")));
    assert!(!plays_on(&cluster(""), &own(true, "")));
}

#[test]
fn the_end_of_a_song_is_watched_closely() {
    assert_eq!(playing_delay(60_000, 200_000, false), 250);
    assert_eq!(playing_delay(60_240, 200_000, false), 20);
    // Nothing is known about how long it is.
    assert_eq!(playing_delay(60_000, 0, false), 250);
    assert_eq!(playing_delay(198_000, 200_000, false), 125);
    assert_eq!(playing_delay(200_500, 200_000, false), 125);
    assert_eq!(playing_delay(60_000, 200_000, true), 125);
}

/// The songs of `list` among those whose name is missing.
fn names_in(list: &[Track], missing: &[String]) -> Vec<Track> {
    let missing: HashSet<&str> = missing.iter().map(String::as_str).collect();
    let named = |t: &&Track| t.narration.is_none() && t.playable && !t.title.is_empty();
    list.iter().filter(|t| missing.contains(t.uri.as_str())).filter(named).cloned().collect()
}

/// Spotify can play another copy of a song, with its own address and cover.
/// Returns the one of `list` that `heard` stands for, if it is not there itself.
fn listed_copy<'a>(heard: &Track, list: impl Iterator<Item = &'a Track> + Clone) -> Option<&'a Track> {
    if list.clone().any(|t| t.uri == heard.uri) {
        return None;
    }
    let title = plain(&heard.title);
    let by = |t: &Track| t.artists.first().map(|a| a.uri.clone()).filter(|uri| !uri.is_empty());
    let same = |t: &&Track| {
        plain(&t.title) == title
            && (by(t).is_some() && by(t) == by(heard) || plain(&t.artist_names) == plain(&heard.artist_names))
    };
    list.filter(|t| t.narration.is_none()).find(same)
}

#[test]
fn another_copy_is_shown_as_the_one_of_the_list() {
    let song = |uri: &str, title: &str, by: &str| Track {
        uri: uri.into(),
        title: title.into(),
        artist_names: by.into(),
        artists: vec![ArtistRef { uri: format!("artist:{by}"), name: by.into() }],
        ..Default::default()
    };
    let list = [song("a", "Canción", "Uno"), song("b", "Canción", "Dos"), song("c", "Otra", "Uno")];
    let shown = |heard: &Track| listed_copy(heard, list.iter()).map(|t| t.uri.clone());
    assert_eq!(shown(&song("x", "Canción", "Dos")).as_deref(), Some("b"));
    assert_eq!(shown(&song("x", "Canción - Remix", "Dos")), None, "another version");
    assert_eq!(shown(&song("x", "Otra", "Dos")), None, "of somebody else");
    assert_eq!(shown(&song("c", "Otra", "Uno")), None, "it is there itself");
}

/// How many names are asked for at once, the next songs first.
const NAMES: usize = 24;
/// Whether its name is still on the way.
fn nameless(t: &Track) -> bool {
    t.narration.is_none() && (t.title.is_empty() || t.title == tr("Loading track…"))
}

/// The song while it plays, as Spotify does, and otherwise the app.
#[cfg(windows)]
fn title_of(a: &PlayerState) -> String {
    match a.now_playing.as_ref().filter(|t| a.is_playing() && !nameless(t)) {
        Some(t) if t.artist_names.trim().is_empty() => t.title.clone(),
        Some(t) => format!("{} - {}", t.artist_names.trim(), t.title),
        None => "Fly Wave".into(),
    }
}

#[cfg(windows)]
#[test]
fn the_window_is_called_like_the_song_only_while_it_plays() {
    let song = |title: &str, artists: &str| {
        let t = Track { title: title.into(), artist_names: artists.into(), ..Default::default() };
        PlayerState { now_playing: Some(t), playing: true, ..Default::default() }
    };
    let mut a = song("Marea", "Lirio, Vera");
    assert_eq!(title_of(&a), "Lirio, Vera - Marea");
    a.paused = true;
    assert_eq!(title_of(&a), "Fly Wave");
    assert_eq!(title_of(&song("Marea", " ")), "Marea");
    assert_eq!(title_of(&song("", "Lirio")), "Fly Wave", "its name is on the way");
    assert_eq!(title_of(&PlayerState::default()), "Fly Wave");
}

/// What to ask for: the song that plays by itself and at once, since a group
/// answers when the last of it is there, and the others from time to time.
fn names_to_ask(playing: &str, missing: Vec<String>, others: bool) -> Vec<Vec<String>> {
    let (now, rest): (Vec<_>, Vec<_>) = missing.into_iter().partition(|u| u == playing);
    [now, if others { rest } else { Vec::new() }].into_iter().filter(|group| !group.is_empty()).collect()
}

#[test]
fn the_song_that_plays_gets_its_name_first() {
    let song = |name: &str, title: &str| Track {
        uri: name.into(), title: title.into(), playable: true, ..Default::default()
    };
    let missing = || ["b", "a", "c"].map(String::from).to_vec();
    assert_eq!(names_to_ask("b", missing(), true), [vec!["b"], vec!["a", "c"]]);
    assert_eq!(names_to_ask("b", missing(), false), [["b"]], "it does not wait for its turn");
    assert_eq!(names_to_ask("x", missing(), true), [["b", "a", "c"]]);
    assert!(names_to_ask("x", missing(), false).is_empty());
    let gone = Track { playable: false, ..song("c", "Unavailable track") };
    let list = [song("z", "Z"), song("a", "A"), gone, song("b", "")];
    let found: Vec<_> = names_in(&list, &missing()).into_iter().map(|t| t.title).collect();
    assert_eq!(found, ["A"]);
}

pub fn remote_track_fallback(rt: &connect::RemoteTrackView, duration_ms: u64) -> Track {
    let meta = &rt.metadata;
    let pick = |keys: &[&str]| {
        keys.iter()
            .find_map(|k| meta.get(*k).filter(|v| !v.is_empty()).cloned())
    };
    let title =
        pick(&["title", "name", "track_name"]).unwrap_or_else(|| tr("Loading track…").into());
    let artist_names = pick(&["artist_name", "artist_names", "artist"]).unwrap_or_default();
    let album_title = pick(&["album_title", "album_name"]).unwrap_or_default();
    let album_uri = if rt.album_uri.is_empty() {
        pick(&["album_uri"]).unwrap_or_default()
    } else {
        rt.album_uri.clone()
    };
    let artist_uri = if rt.artist_uri.is_empty() {
        pick(&["artist_uri"]).unwrap_or_default()
    } else {
        rt.artist_uri.clone()
    };
    let album = (!album_uri.is_empty()).then(|| AlbumRef {
        uri: album_uri,
        name: album_title,
    });
    let artists = if !artist_uri.is_empty() && !artist_names.is_empty() {
        vec![ArtistRef {
            uri: artist_uri,
            name: artist_names.clone(),
        }]
    } else {
        Vec::new()
    };
    let mut art = ImageSet::default();
    if let Some(url) = pick(&["image_url", "image_uri", "image"]).and_then(|u| remote_image_url(&u))
    {
        art.sources.push(ImageSource {
            url,
            width: Some(640),
            height: Some(640),
        });
    }
    let duration = pick(&["duration"])
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(duration_ms);
    Track {
        uri: rt.uri.clone(),
        title,
        artists,
        artist_names,
        album,
        duration_ms: duration,
        art,
        playable: true,
        ..Default::default()
    }
}

fn connect_toast(message: &str) -> String {
    match message {
        "Connect access denied" => tr("Spotify Connect access denied. Check your account.").into(),
        "Rate limited" => tr("Spotify Connect is rate limited. Try again in a minute.").into(),
        "Queue request failed" => tr("Couldn't change the queue. Try again.").into(),
        "Refreshing session" => tr("Refreshing Spotify session…").into(),
        "Connect request timed out" | "Connect unavailable" => {
            tr("Couldn't reach Spotify Connect. Check your connection.").into()
        }
        _ => tr("Spotify Connect request failed.").into(),
    }
}

/// Signs Soloist in with the session of the app. It runs in a thread of its own.
fn soloist_signer(session: &AuthSession, account: &str) -> Option<soloist::Signer> {
    use flywave_core::pairing::{pair, PairError};
    let runtime = tokio::runtime::Handle::try_current().ok()?;
    let (session, account) = (session.clone(), account.to_owned());
    (!account.is_empty()).then(|| {
        Arc::new(move |port| {
            runtime.block_on(async {
                let token = session.token().await.map_err(|_| PairError::Network)?;
                pair(&token, &account, port).await
            })
        }) as soloist::Signer
    })
}

impl Desk {
    pub fn playlist_sort_for(&self, uri: &str, liked: bool) -> PlaylistSortSetting {
        self.extra
            .playlist_sort
            .get(uri)
            .copied()
            .unwrap_or_else(|| {
                if liked {
                    PlaylistSortSetting::new(PlaylistSort::Added)
                } else {
                    PlaylistSortSetting::default()
                }
            })
    }
    pub fn playlist_order(&self, l: &PlaylistPage) -> Vec<usize> {
        let liked = l.uri == LIKED || liked_by::artist_in(&l.uri).is_some();
        playlist_sort_order(&l.tracks, self.playlist_sort_for(&l.uri, liked))
    }
    pub fn playlist_tracks_ordered(&self, l: &PlaylistPage) -> Vec<Track> {
        let order = self.playlist_order(l);
        if order.iter().enumerate().all(|(i, &j)| i == j) {
            l.tracks.clone()
        } else {
            order
                .into_iter()
                .filter_map(|i| l.tracks.get(i).cloned())
                .collect()
        }
    }
    pub fn new(s: AuthSession) -> Self {
        Self::open_session(s, !cfg!(test))
    }
    /// `live` connects this computer to Spotify Connect, which most tests avoid.
    pub fn open_session(s: AuthSession, live: bool) -> Self {
        let prefs = user_data::load_preferences();
        let mut extra: Extras = saved_extras().unwrap_or_else(|| Extras {
            lyric_size: 1,
            ..Default::default()
        });
        let language_first = extra.language.is_none();
        if language_first {
            extra.language = Some(crate::i18n::Language::detect());
        }
        crate::i18n::set(extra.language.unwrap_or_default());
        let discord_migrated = extra.migrate_discord_default();
        let search_history_migrated = !extra.search_history_v2;
        if search_history_migrated {
            extra.local_recent.clear();
            extra.search_history_v2 = true;
        }
        extra.validate_eq();
        let cached_access = extra.dj_access;
        let account = s.username().unwrap_or_default();
        if extra.from_another(&account) {
            extra.forget_account();
            last::forget();
        }
        let new_account = !account.is_empty() && extra.account != account;
        if new_account {
            extra.account = account.clone();
        }
        let (tx, rx) = mpsc::channel();
        let jobs = Jobs {
            api: ApiClient::from_session(&s),
            user: account.clone(),
            tx,
            limit: Arc::new(tokio::sync::Semaphore::new(6)),
            friends: Default::default(),
            line: Default::default(),
        };
        let player = Player::spawn();
        let audio = player.snapshot();
        let fx = player.sound_route();
        player.set_volume(prefs.volume);
        player.equalizer().configure(extra.eq_config());
        player.send(PlayerCommand::SetOutput(extra.output.clone()));
        player.set_shuffle(prefs.shuffle);
        player.set_repeat(last::repeat_named(&prefs.repeat));
        let mut device_id = flywave_core::user_data::stable_device_id();
        if !live {
            // Tests must not take the place of an app that is open.
            device_id.replace_range(..4, "7e57");
        }
        let new_id = extra.connect_id != device_id;
        if new_id {
            extra.connect_id = device_id;
        }
        if soloist::configured() || extra.soloist == Some(true) {
            // Versions up to 0.2.6 could play without it.
            extra.adopt_soloist();
        }
        if live {
            spotify_app::keep_closed(!extra.keep_spotify);
            jobs.drop_old_audio();
        }
        let mut soloist_config = Self::soloist_config(&extra, &prefs, prefs.volume);
        soloist_config.on &= live;
        let signer = soloist_signer(&s, &account).filter(|_| live);
        let mut d = Self {
            soloist: soloist::Soloist::spawn(&account, soloist_config, signer),
            #[cfg(windows)]
            setup_child: None,
            dj: Default::default(),
            dj_access: if cfg!(test) {
                Some(true)
            } else {
                cached_access
            },
            connect: connect::Receiver::spawn(
                s,
                jobs.clone(),
                extra.connect_id.clone(),
                live,
            ),
            media: None,
            jobs,
            rx,
            held: Default::default(),
            player,
            fx,
            audio: audio.clone(),
            local: audio,
            prefs,
            extra,
            presence: None,
            route: Route::home(),
            pages: Pages::new(),
            loading: HashMap::new(),
            errors: HashMap::new(),
            serial: 0,
            likes: HashSet::new(),
            pending: None,
            art: Art::default(),
            movie: Default::default(),
            updater: Default::default(),
            news: updater::News::startup(),
            v: View::default(),
        };
        d.v.connect = d.connect.snapshot();
        // The servers still know the lists of the last run.
        d.v.sent_serial = now_ms() / 1000;
        d.recall_saved();
        if language_first || discord_migrated || new_id || search_history_migrated || new_account {
            d.save();
        }
        if !cfg!(test) {
            d.jobs.dj_access();
            d.jobs.tastes();
        }
        if d.extra.discord && !cfg!(test) {
            d.presence = discord::spawn()
        }
        for r in [
            Route::home(),
            Route::Profile,
            Route::library(),
            Route::item(LIKED),
        ] {
            d.reload(r)
        }
        d.v.history_loading = true;
        d.v.transition = Transition::Reveal;
        d.v.transition_at = -1.;
        d.v.entered = -1.;
        d.jobs.history();
        d
    }
    pub fn history_items(&self) -> Vec<RecentItem> {
        merge_search_history(
            &self.extra.local_recent,
            &self.v.history_searches,
            &self.extra.hidden_recent,
        )
    }
    pub fn refresh_history(&mut self, now: f64, force: bool) {
        if self.v.history_loading || (!force && now - self.v.history_at < 30.) {
            return;
        }
        self.v.history_loading = true;
        self.v.history_at = now;
        self.jobs.history();
    }
    pub fn remember_history(&mut self, item: RecentItem) {
        if item.uri.is_empty() || is_local_uri(&item.uri) {
            return;
        }
        self.extra.hidden_recent.retain(|u| u != &item.uri);
        let label = history_label(&item);
        self.extra
            .local_recent
            .retain(|x| x.uri != item.uri && label.as_ref().is_none_or(|l| history_label(x).as_ref() != Some(l)));
        self.extra.local_recent.insert(0, item.clone());
        self.extra.local_recent.truncate(80);
        self.jobs.save_recent_search(item.uri);
        self.save();
    }
    pub fn remove_history_item(&mut self, uri: &str) {
        let label = self
            .v
            .history_searches
            .iter()
            .chain(&self.extra.local_recent)
            .find(|x| x.uri == uri)
            .and_then(history_label);
        let matches = |x: &RecentItem| {
            x.uri == uri
                || label
                    .as_ref()
                    .is_some_and(|l| history_label(x).as_ref() == Some(l))
        };
        let mut removed = Vec::new();
        for x in self
            .v
            .history_searches
            .iter()
            .chain(&self.extra.local_recent)
        {
            if matches(x) && !removed.contains(&x.uri) {
                removed.push(x.uri.clone());
            }
        }
        let before = self.v.history_searches.len() + self.extra.local_recent.len();
        self.v.history_searches.retain(|x| !matches(x));
        self.extra.local_recent.retain(|x| !matches(x));
        let was_search = before != self.v.history_searches.len() + self.extra.local_recent.len();
        for u in &removed {
            if !self.extra.hidden_recent.iter().any(|h| h == u) {
                self.extra.hidden_recent.push(u.clone());
            }
        }
        if removed.is_empty() && !self.extra.hidden_recent.iter().any(|u| u == uri) {
            self.extra.hidden_recent.push(uri.to_string());
        }
        self.save();
        if was_search {
            self.jobs.remove_recent_searches(if removed.is_empty() {
                vec![uri.to_string()]
            } else {
                removed
            });
        }
    }
    pub fn clear_history(&mut self) {
        let mut search_uris: Vec<String> = self
            .v
            .history_searches
            .iter()
            .chain(&self.extra.local_recent)
            .map(|it| it.uri.clone())
            .collect();
        search_uris.sort();
        search_uris.dedup();
        for it in self.history_items() {
            if !self.extra.hidden_recent.iter().any(|u| u == &it.uri) {
                self.extra.hidden_recent.push(it.uri);
            }
        }
        self.extra.hidden_recent.truncate(500);
        self.extra.local_recent.clear();
        self.extra.history.clear();
        self.v.history_searches.clear();
        self.save();
        if !search_uris.is_empty() {
            self.jobs.remove_recent_searches(search_uris);
        }
    }
    /// Everything that is saved, as one number that changes with it.
    fn mark(&self) -> u64 {
        use std::hash::{DefaultHasher, Hasher};
        let mut hash = DefaultHasher::new();
        for part in [serde_json::to_vec(&self.extra), serde_json::to_vec(&self.prefs)] {
            hash.write(&part.unwrap_or_default());
        }
        hash.finish()
    }
    /// Whether a setting changed since the files were written.
    pub fn unsaved(&mut self) -> bool {
        self.gather();
        self.mark() != self.v.saved_mark
    }
    pub fn mark_saved(&mut self) {
        self.v.saved_mark = self.mark();
    }
    fn gather(&mut self) {
        let mut a = self.player.snapshot();
        if self.playing_here() {
            let (shuffle, repeat) = (a.shuffle, a.repeat);
            a = self.audio.clone();
            // Another device can have changed them for the music here.
            if self.v.snapshot_ready && a.context_uri != flywave_core::dj::URI {
                if a.shuffle != shuffle {
                    self.player.set_shuffle(a.shuffle);
                }
                if a.repeat != repeat {
                    self.player.set_repeat(a.repeat);
                }
            }
        }
        let p = &mut self.prefs;
        if self.v.snapshot_ready {
            p.volume = self.v.lull.as_ref().map_or(a.volume, |lull| lull.base);
            if a.context_uri != flywave_core::dj::URI {
                p.shuffle = a.shuffle;
                p.repeat = format!("{:?}", a.repeat).to_lowercase();
            }
        }
    }
    pub fn save(&mut self) {
        // Headless playback tests use a muted player and a temporary queue.
        if cfg!(test) {
            return;
        }
        self.gather();
        self.keep_last(true);
        let prefs = user_data::save_preferences(&self.prefs);
        let extras = user_data::save_settings(&extras_path(), &self.extra);
        // Otherwise it is tried again in a few seconds.
        if prefs.is_ok() && extras.is_ok() {
            self.mark_saved();
        }
    }
    /// Changes the language everywhere at once, also in what Spotify wrote.
    pub fn change_language(&mut self, next: Language) {
        let greeted = self.dj_greeted();
        self.extra.language = Some(next);
        i18n::set(next);
        // The main pages stay on screen until their new version arrives.
        let mut again: Vec<Route> = self.loading.drain().map(|(r, _)| r).collect();
        self.v.preview = None;
        self.errors.clear();
        let liked = Route::item(LIKED);
        self.pages.retain(|r, _| {
            matches!(r, Route::Home(_) | Route::Library(_) | Route::Profile)
                || *r == liked
        });
        for r in self.pages.keys() {
            if matches!(r, Route::Home(_) | Route::Library(_)) && !again.contains(r) {
                again.push(r.clone());
            }
        }
        for r in again {
            self.reload(r);
        }
        self.dj_translate(greeted);
        self.refresh_history(0., true);
        self.save();
        crate::tray::refresh_language();
    }
    pub fn shutdown(&mut self, ctx: &mut Context) {
        spotify_app::keep_closed(false);
        self.save();
        self.connect.close();
        self.player.stop();
        self.fx.close();
        self.soloist.forget();
        self.extra.forget_account();
        media::set_remote(None);
        if let Some(p) = self.presence.take() {
            p.clear()
        }
        self.movie.clear(ctx);
        self.art.clear(ctx);
        let _ = user_data::save_settings(&extras_path(), &self.extra);
        user_data::forget_backup(&extras_path());
        last::forget();
    }
    pub fn reload(&mut self, r: Route) {
        if r == Route::Settings {
            self.jobs.cache();
            if self.extra.output.is_some() && self.v.outputs.is_none() {
                self.jobs.outputs();
            }
            self.reload(Route::Profile);
            return;
        }
        if liked_by::artist_in(r.uri()).is_some() {
            return self.load_liked_by(r);
        }
        self.serial += 1;
        self.errors.remove(&r);
        self.loading.insert(r.clone(), self.serial);
        self.v.asked_at.insert(r.clone(), Instant::now());
        // At the same time, so that the list opens as it stays.
        if r.uri().starts_with("spotify:playlist:") {
            self.jobs.mix(r.uri().to_owned());
        }
        self.jobs.load(r, self.serial)
    }
    /// Asks again for a list that other devices may have changed since. The
    /// one on screen stays until the new one arrives, and if it does not.
    pub fn refresh_old(&mut self, r: &Route) {
        let age = self.v.asked_at.get(r).map(Instant::elapsed);
        if may_be_old(r, age) {
            self.refresh(r);
        }
    }
    /// Whether it could be asked for, or did not have to be.
    pub fn refresh(&mut self, r: &Route) -> bool {
        if !self.pages.contains_key(r) {
            return true;
        }
        if self.pending.is_some() || self.loading.contains_key(r) {
            return false;
        }
        self.reload(r.clone());
        self.v.refreshing.insert(r.clone(), self.serial);
        true
    }
    /// After a page failed for want of a network, waits for it. A page that
    /// fails again with the network there is left to the listener.
    fn await_net(&mut self, r: &Route) {
        let lost = self.errors.get(r).is_some_and(|e| may_be_offline(e));
        if lost && !self.v.awaiting_net {
            self.v.awaiting_net = true;
            self.jobs.await_online()
        }
    }
    fn net_back(&mut self, was_out: bool) {
        self.v.awaiting_net = false;
        if was_out {
            self.v.net_retried.clear();
            self.v.connect_skipped.clear();
            self.jobs.dj_access();
            self.jobs.tastes();
        }
        for r in self.lost_pages() {
            self.v.net_retried.insert(r.clone());
            self.reload(r)
        }
    }
    fn lost_pages(&self) -> Vec<Route> {
        self.errors
            .iter()
            .filter(|(r, e)| may_be_offline(e) && !self.v.net_retried.contains(*r))
            .map(|(r, _)| r.clone())
            .collect()
    }
    pub fn ensure(&mut self, r: &Route) {
        if *r != Route::Settings
            && !self.pages.contains_key(r)
            && !self.loading.contains_key(r)
            && !self.errors.contains_key(r)
        {
            self.reload(r.clone())
        }
    }
    pub fn go(&mut self, r: Route) {
        if r.uri() == flywave_core::dj::URI {
            self.open_dj();
            return;
        }
        if r != self.route {
            self.v.past.push(self.route.clone());
            self.v.forward.clear();
            self.switch(r)
        } else {
            self.v.expanded = false
        }
    }
    /// The page as far as it is there.
    pub fn shown(&self, r: &Route) -> Option<Arc<Page>> {
        let preview = || self.v.preview.as_ref().filter(|(p, _)| p == r).map(|(_, p)| p);
        self.pages.get(r).or_else(preview).cloned()
    }
    /// Asks for the first songs of a list whose loading takes longer.
    fn preview(&mut self, r: &Route) {
        let list = r.uri().starts_with("spotify:playlist:");
        // In another order these would not be the first ones.
        let plain = self.playlist_sort_for(r.uri(), false) == PlaylistSortSetting::default();
        if let Some(id) = self.loading.get(r).filter(|_| list && plain && self.shown(r).is_none()) {
            self.jobs.preview(r.clone(), *id);
        }
    }
    fn page_enters(&mut self, now: f64) {
        self.v.loading_out_from = self.v.loading_since.map_or(0., |t| {
            let v = ((now - t) / SPINNER_FADE).clamp(0., 1.) as f32;
            1. - (1. - v).powi(3)
        });
        self.v.entered = now;
        self.v.page_in_at = now;
        self.v.loading_done = Some(now);
    }
    pub fn switch(&mut self, r: Route) {
        self.v.loading_done = None;
        self.v.menu = None;
        self.v.search_history_open = false;
        self.v.news_open = false;
        self.v.friends_open = false;
        self.v.me_open = false;
        self.v.month_all = false;
        (self.v.blend_link, self.v.blend_busy) = (None, false);
        self.v.picked.clear();
        self.v.editing = false;
        self.v.expanded = false;
        self.v.video = 0;
        self.v.search_at = None;
        self.v.find.clear();
        self.v.focus_find = false;
        self.v.go_to_song = false;
        self.v.filter = 0;
        self.v.query = if let Route::Search(q) = &r {
            q.clone()
        } else {
            String::new()
        };
        let old_route = self.route.clone();
        let old_page = self.shown(&old_route);
        let keep_home_nav = matches!(r, Route::Home(_)) && matches!(old_route, Route::Home(_));
        let leave_home = matches!(old_route, Route::Home(_)) && !matches!(r, Route::Home(_));
        if !keep_home_nav {
            self.v.home_prev = None;
            self.v.home_pending = false;
            self.v.home_fade_only = false;
        }
        let transition = self.v.next_transition.take().unwrap_or(Transition::Reveal);
        self.v.transition = transition;
        self.v.transition_at = -1.;
        self.v.loading_since = None;
        self.v.loading_out_from = 0.;
        self.v.page_in_at = 0.;
        self.v.hero_current = None;
        self.v.rendering_old = false;
        if !keep_home_nav
            && matches!(
                transition,
                Transition::Slide(_) | Transition::SlideX(_) | Transition::Morph
            )
        {
            self.v.prev_route = Some(old_route.clone());
            self.v.prev_page = old_page;
        } else {
            self.v.prev_route = None;
            self.v.prev_page = None;
        }
        if !matches!(transition, Transition::Morph) {
            self.v.cover_morph = None;
            self.v.morph_back = None;
        }
        if matches!(transition, Transition::Reveal) {
            self.v.entered = -1.;
        }
        if let Some(index) = sidebar_index(&r) {
            self.v.side_index = index;
        }
        if r == Route::Settings {
            self.jobs.cache()
        }
        self.ensure(&r);
        self.preview(&r);
        self.refresh_old(&r);
        self.route = r;
        // Refresh Home in the background while the user is on another page,
        // so returning to it never swaps the visible feed in place.
        if leave_home
            && self.pages.contains_key(&old_route)
            && !self.loading.contains_key(&old_route)
            && !self.errors.contains_key(&old_route)
        {
            self.reload(old_route);
        }
    }
    /// Switching from the sidebar moves the page vertically in the direction
    /// of the sidebar item (`1.0` from below, `-1.0` from above).
    pub fn navigate_side(&mut self, r: Route, index: usize) {
        // The DJ opens over the page, which stays where it is.
        if r == self.route || r.uri() == flywave_core::dj::URI {
            self.v.next_transition = None;
            self.go(r);
            return;
        }
        let same_home = matches!((&self.route, &r), (Route::Home(_), Route::Home(_)));
        if same_home {
            self.v.home_prev = None;
            self.v.home_pending = false;
            self.v.home_fade_only = false;
        }
        let old = self.v.side_index;
        let dir = if index > old {
            1.
        } else if index < old {
            -1.
        } else {
            1.
        };
        self.v.side_index = index;
        self.v.next_transition = Some(if same_home {
            Transition::None
        } else {
            Transition::Slide(dir)
        });
        self.go(r);
    }
    fn reverse_morph_for(&self, target: &Route, old: &Route) -> Option<CoverMorph> {
        let b = self
            .v
            .morph_back
            .as_ref()
            .filter(|b| b.dest == *old && b.origin == *target)?
            .clone();
        let from = self
            .v
            .hero_current
            .as_ref()
            .filter(|(r, _)| *r == *old)
            .map(|(_, r)| *r)
            .or(b.hero)?;
        Some(CoverMorph {
            art: b.art,
            round: b.round,
            fallback: b.fallback,
            from,
            to: b.card,
            dest_route: target.clone(),
            at: -1.,
            reverse: true,
        })
    }
    fn forward_morph_for(&self, target: &Route, old: &Route) -> Option<CoverMorph> {
        let b = self
            .v
            .morph_back
            .as_ref()
            .filter(|b| b.origin == *old && b.dest == *target)?
            .clone();
        Some(CoverMorph {
            art: b.art,
            round: b.round,
            fallback: b.fallback,
            from: b.card,
            to: Rect::default(),
            dest_route: target.clone(),
            at: -1.,
            reverse: false,
        })
    }
    pub fn history_back(&mut self) {
        let Some(r) = self.v.past.pop() else {
            return;
        };
        self.v.forward.push(self.route.clone());
        let old = self.v.side_index;
        let target = sidebar_index(&r);
        if let Some(index) = target {
            self.v.side_index = index;
        }
        let dir = match target {
            Some(index) if index < old => -1.,
            Some(index) if index > old => 1.,
            _ => -1.,
        };
        let same_home = matches!((&self.route, &r), (Route::Home(_), Route::Home(_)));
        let reverse = self
            .reverse_morph_for(&r, &self.route)
            .filter(|_| !same_home);
        self.v.next_transition = Some(if same_home {
            Transition::None
        } else if let Some(m) = reverse {
            self.v.cover_morph = Some(m);
            Transition::Morph
        } else {
            Transition::Slide(dir)
        });
        self.switch(r);
    }
    pub fn history_forward(&mut self) {
        let Some(r) = self.v.forward.pop() else {
            return;
        };
        self.v.past.push(self.route.clone());
        let old = self.v.side_index;
        let target = sidebar_index(&r);
        if let Some(index) = target {
            self.v.side_index = index;
        }
        let dir = match target {
            Some(index) if index < old => -1.,
            Some(index) if index > old => 1.,
            _ => 1.,
        };
        let same_home = matches!((&self.route, &r), (Route::Home(_), Route::Home(_)));
        let forward = self
            .forward_morph_for(&r, &self.route)
            .filter(|_| !same_home);
        self.v.next_transition = Some(if same_home {
            Transition::None
        } else if let Some(m) = forward {
            self.v.cover_morph = Some(m);
            Transition::Morph
        } else {
            Transition::Slide(dir)
        });
        self.switch(r);
    }
    pub fn open(&mut self, ctx: &mut Context, u: &str) {
        if let Some(r) = Route::link(u) {
            self.go(r)
        } else {
            ctx.toast(
                Some(Icon::Info),
                tr("This link isn’t available in the catalog"),
            )
        }
    }
    pub fn library(&self) -> &[LibraryItem] {
        match self.pages.get(&Route::library()).map(AsRef::as_ref) {
            Some(Page::Library(l)) => &l.items,
            _ => &[],
        }
    }
    pub fn saved(&self, u: &str) -> bool {
        let known = self.v.membership.get(u).copied();
        // What the library shows is there, whatever Spotify said before.
        // Not what was just taken out here: the library can be a little behind.
        let settled = !u.starts_with("spotify:playlist:") || self.v.taken_out.contains(u);
        if known == Some(true) || known.is_some() && settled {
            return known == Some(true);
        }
        if u.starts_with("spotify:track:") {
            self.likes.contains(u)
        } else {
            self.pages.iter().any(|(r, p)| {
                matches!(r, Route::Library(_))
                    && matches!(p.as_ref(),Page::Library(l) if l.items.iter().any(|i|i.uri==u))
            })
        }
    }
    pub fn artist_blocked(&self, uri: &str) -> bool {
        self.extra.blocked_artists.iter().any(|u| u == uri)
    }
    pub fn track_blocked(&self, track: &Track) -> bool {
        track.artists.iter().any(|a| self.artist_blocked(&a.uri))
    }
    pub fn sleep_status(&self) -> Option<String> {
        match self.v.sleep.as_ref()? {
            SleepTimer::Minutes { until, .. } => {
                let secs = until
                    .saturating_duration_since(Instant::now())
                    .as_secs()
                    .max(1);
                Some(format!("{}:{:02}", secs / 60, secs % 60))
            }
            SleepTimer::EndOfTrack { .. } => Some(tr("End of track").into()),
        }
    }
    /// How long until the timer stops the music, for the title strip.
    pub fn sleep_clock(&self) -> Option<String> {
        match self.v.sleep.as_ref()? {
            SleepTimer::Minutes { .. } => self.sleep_status(),
            SleepTimer::EndOfTrack { .. } => {
                Some(format_ms(self.audio.duration_ms.saturating_sub(self.audio.position_ms)))
            }
        }
    }
    pub fn set_sleep_minutes(&mut self, ctx: &mut Context, minutes: u64) {
        let until = Instant::now() + Duration::from_secs(minutes * 60);
        self.v.sleep = Some(SleepTimer::Minutes { until, minutes });
        ctx.toast(
            Some(Icon::Clock),
            &tf(
                "Sleep timer set for {count} minutes",
                &[("count", &minutes.to_string())],
            ),
        );
        ctx.request_repaint();
    }
    pub fn set_sleep_end_of_track(&mut self, ctx: &mut Context) {
        let Some(uri) = self.audio.now_playing.as_ref().map(|t| t.uri.clone()) else {
            ctx.toast(Some(Icon::Info), tr("Nothing is playing."));
            return;
        };
        self.v.sleep = Some(SleepTimer::EndOfTrack { uri, left_ms: u64::MAX });
        ctx.toast(
            Some(Icon::Clock),
            tr("Sleep timer set for the end of this track"),
        );
        ctx.request_repaint();
    }
    pub fn clear_sleep(&mut self, ctx: Option<&mut Context>) {
        self.v.sleep = None;
        if let Some(c) = ctx {
            c.toast(Some(Icon::Clock), tr("Sleep timer turned off"));
            c.request_repaint();
        }
    }
    pub fn remote_target(&self) -> Option<&str> {
        (!self.v.connect_remote.is_empty()).then_some(self.v.connect_remote.as_str())
    }
    fn active_remote_id(&self, local: &PlayerState) -> Option<String> {
        if self.dj.introducing() || self.v.parked.is_some() {
            return None;
        }
        if !self.v.connect.enabled {
            return None;
        }
        let cluster = self.v.connect.cluster.as_ref()?;
        let own = Some(&self.v.soloist).filter(|s| self.hosted() && plays_on(cluster, s));
        // Soloist goes on without the servers, and takes orders directly.
        if !self.v.connect.connected && own.is_none() {
            return None;
        }
        if !cluster.active_is_remote(&self.extra.connect_id) {
            return None;
        }
        if local.is_playing() || local.audio_loading {
            return None;
        }
        // Servers keep the last song of a device that went quiet, sometimes as
        // still loading. Until something sounds, `recall` shows what was heard.
        if !self.v.started && !self.v.sounded {
            return None;
        }
        cluster.active().map(|_| cluster.active_device_id.clone())
    }
    /// Notes the first sound of this run, on this computer or elsewhere.
    fn note_sound(&mut self) {
        if self.v.sounded {
            return;
        }
        let Some(cluster) = self.v.connect.cluster.as_ref() else {
            return;
        };
        let own = Some(&self.v.soloist).filter(|_| self.hosted());
        self.v.sounded = sounding(cluster, own);
    }
    pub fn pause_active(&mut self) {
        if self.v.parked.is_some() || self.pause_starting() {
            return;
        }
        if let Some(id) = self.remote_target().map(str::to_owned) {
            self.connect.set_paused(&id, true);
        } else {
            self.player.send(PlayerCommand::SetPaused(true));
        }
    }
    pub fn seek_active(&mut self, ms: u64) {
        self.together_moved(ms);
        if self.seek_parked(ms) {
            return;
        }
        if let Some(id) = self.remote_target().map(str::to_owned) {
            self.connect.seek(&id, ms);
        } else {
            if self.v.starting.is_none() {
                self.player.seek_ms(ms);
            }
        }
    }
    /// For both players of this computer: the songs and the DJ's voice.
    fn level_here(&self, volume: f32) {
        self.player.set_volume(volume);
        if self.hosted() {
            self.soloist.set_volume(volume);
        }
    }
    /// The listener chose a volume: the sleep timer does not move it any more.
    pub fn leave_volume(&mut self) {
        if self.v.lull.take().is_some() {
            self.v.lull_held = true;
        }
    }
    /// Lowers the volume in the last seconds of the sleep timer, only on this
    /// computer, and brings it back once the music stopped.
    fn sleep_lull(&mut self) {
        let left = match &self.v.sleep {
            Some(SleepTimer::Minutes { until, .. }) if self.volume_here() => {
                Some(until.saturating_duration_since(Instant::now()))
            }
            _ => None,
        };
        let soon = left.is_some_and(Lull::due);
        self.v.lull_held &= soon;
        if self.v.lull.is_none() && soon && !self.v.lull_held && self.audio.is_playing() {
            let base = self.local.volume;
            self.v.lull = Some(Lull { base, shown: base, over: None });
        }
        let quiet = self.v.soloist.sound != soloist::Sound::Playing && !self.local.is_playing();
        let Some(lull) = self.v.lull.as_mut() else {
            return;
        };
        let level = match lull.step(left, quiet) {
            LullStep::Wait => return,
            LullStep::Lower(level) if (level - lull.shown).abs() < 0.01 => return,
            LullStep::Lower(level) => {
                lull.shown = level;
                level
            }
            LullStep::Restore => {
                let base = lull.base;
                self.v.lull = None;
                base
            }
        };
        self.level_here(level);
    }
    pub fn set_volume_active(&mut self, volume: f32) {
        self.leave_volume();
        if self.volume_here() {
            self.level_here(volume);
        } else if let Some(id) = self.remote_target().map(str::to_owned) {
            let locked = self
                .v
                .connect
                .cluster
                .as_ref()
                .and_then(|c| c.active())
                .is_some_and(|d| d.id == id && d.disable_volume);
            if !locked {
                self.connect.set_volume(&id, volume);
            }
        }
    }
    pub fn toggle_shuffle_active(&mut self) {
        let on = !self.audio.shuffle;
        // Its own player keeps the last choice, for when nothing plays here.
        self.player.set_shuffle(on);
        if !on {
            if self.unmix() {
                return;
            }
            self.calm();
        }
        if self.set_modes_hosted(on, self.audio.repeat) {
            return;
        }
        if let Some(id) = self.remote_target().map(str::to_owned) {
            self.connect.set_shuffle(&id, on);
        }
    }
    pub fn set_repeat_active(&mut self, mode: RepeatMode) {
        self.player.set_repeat(mode);
        if self.set_modes_hosted(self.audio.shuffle, mode) {
            return;
        }
        if let Some(id) = self.remote_target().map(str::to_owned) {
            self.connect
                .set_repeat(&id, mode == RepeatMode::Track, mode == RepeatMode::Context);
        }
    }
    pub fn cycle_repeat_active(&mut self) {
        let mode = match self.audio.repeat {
            RepeatMode::Off => RepeatMode::Context,
            RepeatMode::Context => RepeatMode::Track,
            RepeatMode::Track => RepeatMode::Off,
        };
        self.set_repeat_active(mode);
    }
    /// From the media controls of Windows. The DJ has neither of them.
    pub fn modes_asked(&mut self, shuffle: bool, repeat: RepeatMode) {
        if self.audio.context_uri == flywave_core::dj::URI {
            return;
        }
        if shuffle != self.audio.shuffle {
            self.toggle_shuffle_active();
        }
        if repeat != self.audio.repeat {
            self.set_repeat_active(repeat);
        }
    }
    /// Adds a song to the queue, or says why it cannot be there.
    pub fn queue_track_active(
        &mut self,
        track: &Track,
        next: bool,
    ) -> std::result::Result<(), &'static str> {
        if !hosted::ours(&track.uri) {
            return Err(not_here());
        }
        if self.queue_waiting(track, next) {
            return Ok(());
        }
        if self.v.parked.is_some() || self.v.starting.is_some() {
            return Err(tr("Start the music first, then add songs to the queue."));
        }
        if let Some(id) = self.remote_target().map(str::to_owned) {
            self.connect.queue(&id, &track.uri, next);
        } else if self.guide_first() {
            return Err(needs_soloist());
        } else {
            // Nothing plays in Soloist, so there is no queue to add to.
            self.single(track);
        }
        Ok(())
    }
    pub fn connect_transfer(&mut self, ctx: &mut Context, from: &str, to: &str, paused: bool) {
        if !self.v.connect.connected {
            ctx.toast(Some(Icon::Warning), tr("Spotify Connect is offline."));
            return;
        }
        if from.is_empty() || to.is_empty() || from == to {
            return;
        }
        self.dj_intro_stop();
        self.v.connect_pending = Some((to.into(), ctx.time));
        self.connect.transfer(from, to, paused);
        ctx.request_repaint();
    }
    /// Keeps the names of songs, to show them as soon as they play.
    pub fn keep_names<'a>(&mut self, songs: impl Iterator<Item = &'a Track>) {
        if self.v.remote_tracks.len() > 400 {
            // Not the ones on screen.
            let player = self.v.connect.cluster.as_ref().map(|c| &c.player);
            let shown: HashSet<&str> = player
                .into_iter()
                .flat_map(|p| std::iter::once(&p.track).chain(&p.next))
                .map(|t| t.uri.as_str())
                .collect();
            self.v.remote_tracks.retain(|uri, _| shown.contains(uri.as_str()));
        }
        // A song far down the queue may be saved before its name came.
        for t in songs.filter(|t| t.narration.is_none() && !nameless(t)) {
            self.v.remote_tracks.insert(t.uri.clone(), t.clone());
        }
    }
    /// Gets the names that are missing, from the pages or from Spotify.
    fn ask_names(&mut self, context: &str, playing: &str, mut uris: Vec<String>, now: f64) {
        uris.retain(|u| {
            (u.starts_with("spotify:track:") || u.starts_with("spotify:episode:"))
                && !self.v.remote_tracks.contains_key(u)
                && !self.v.connect_fetching.contains(u)
                && self.v.connect_skipped.due(u, now)
        });
        if uris.is_empty() {
            return;
        }
        let here = self.names_here(context, &uris);
        self.keep_names(here.iter());
        uris.retain(|u| !self.v.remote_tracks.contains_key(u));
        uris.truncate(NAMES);
        let others = now - self.v.connect_fetch_at >= 0.8;
        if others && !uris.is_empty() {
            self.v.connect_fetch_at = now;
        }
        for group in names_to_ask(playing, uris, others) {
            self.v.connect_fetching.extend(group.iter().cloned());
            self.jobs.connect_tracks(group);
        }
    }
    /// The songs that wait can be from before their names came.
    pub fn name_waiting(&mut self, now: f64) {
        let Some(p) = self.v.parked.as_ref() else {
            return;
        };
        let mut shown = queue::Shown::default();
        let next = p.shown.upcoming.iter();
        let next = next.filter(|u| shown.takes(matches!(u.source, flywave_player::UpcomingSource::UserQueue(_))));
        let songs = std::iter::once(&p.track).chain(next.map(|u| &u.track));
        let missing: Vec<_> = songs.filter(|t| nameless(t)).map(|t| t.uri.clone()).collect();
        if missing.is_empty() {
            return;
        }
        let (context, playing) = (p.shown.context_uri.clone(), p.track.uri.clone());
        self.ask_names(&context, &playing, missing.clone(), now);
        let names = &self.v.remote_tracks;
        let Some(p) = self.v.parked.as_mut().filter(|_| missing.iter().any(|uri| names.contains_key(uri))) else {
            return;
        };
        let name = |t: &mut Track| {
            if let Some(known) = names.get(&t.uri).filter(|_| nameless(t)) {
                *t = known.clone();
            }
        };
        name(&mut p.track);
        let shown = Arc::make_mut(&mut p.shown);
        shown.now_playing.iter_mut().for_each(name);
        Arc::make_mut(&mut shown.upcoming).iter_mut().for_each(|u| name(&mut u.track));
    }
    /// The missing names that a page has already: the list that plays, or
    /// Liked Songs, which are always there.
    fn names_here(&self, context: &str, missing: &[String]) -> Vec<Track> {
        let lists = [self.songs_of(context), self.songs_of(LIKED)];
        lists.into_iter().flat_map(|songs| names_in(songs, missing)).collect()
    }
    /// The songs of the list that plays, or of another one, if its page is there.
    fn songs_of(&self, context: &str) -> &[Track] {
        let sent = &self.v.sent;
        let list = if !sent.context.is_empty() && sent.context == context {
            &sent.uri
        } else if hosted::liked_songs(context) {
            LIKED
        } else {
            context
        };
        match self.pages.get(&Route::item(list)).map(AsRef::as_ref) {
            Some(Page::List(l)) => &l.tracks,
            Some(Page::Album(a)) => &a.tracks,
            _ => &[],
        }
    }
    /// Keeps the names that came. A copy of a song of the list that plays goes
    /// by that one: its cover, its heart and its row.
    fn names_came(&mut self, asked: &[String], tracks: Vec<Track>) {
        self.keep_names(tracks.iter());
        let context = self.v.connect.cluster.as_ref().map(|c| c.player.context_uri.clone()).unwrap_or_default();
        for track in tracks {
            // Asked for by itself, it can also answer with the other address.
            let heard = match asked {
                [one] => one.clone(),
                _ => track.uri.clone(),
            };
            let list = self.v.chosen.iter().chain(self.songs_of(&context));
            let shown = listed_copy(&track, list).cloned();
            if shown.is_some() || heard != track.uri {
                self.v.remote_tracks.insert(heard, shown.unwrap_or(track));
            }
        }
    }
    pub fn build_remote_state(
        &self,
        cluster: &connect::ClusterView,
        local: &PlayerState,
        now: u64,
    ) -> PlayerState {
        let here = self.hosted() && cluster.active_device_id == self.v.soloist.device_id;
        // The player on this computer says where it is before the servers do.
        let own = Some(&self.v.soloist).filter(|s| here && s.sound != soloist::Sound::Idle);
        let ahead = own.and_then(|s| ahead(s.spot.as_ref()?, &cluster.player));
        let moved;
        let remote = match ahead {
            Some(n) if n > 0 => {
                moved = moved_on(&cluster.player, n);
                &moved
            }
            _ => &cluster.player,
        };
        let device = cluster.active();
        let cache = &self.v.remote_tracks;
        let track_for = |rt: &connect::RemoteTrackView, duration_ms: u64| {
            cache.get(&rt.uri).cloned().unwrap_or_else(|| {
                let mut track = remote_track_fallback(rt, duration_ms);
                if hosted::narration(&rt.metadata, &rt.uri) {
                    track.title = tr("DJ is speaking").into();
                    track.narration =
                        Some(flywave_core::dj::Clip::from_mp3(Vec::new(), String::new()));
                }
                track
            })
        };
        // Soloist plays lists of this app under a made-up address.
        let sent = Some(&self.v.sent)
            .filter(|s| !s.context.is_empty() && s.context == remote.context_uri);
        let context_uri = match sent {
            Some(sent) => sent.uri.clone(),
            None if hosted::liked_songs(&remote.context_uri) => LIKED.into(),
            None => remote.context_uri.clone(),
        };
        let duration = if remote.duration_ms > 0 {
            remote.duration_ms as u64
        } else {
            track_for(&remote.track, 0).duration_ms
        };
        let mut now_playing = if remote.track.uri.is_empty() {
            None
        } else {
            Some(track_for(&remote.track, duration))
        };
        if let Some(t) = now_playing.as_mut() {
            if t.duration_ms == 0 {
                t.duration_ms = duration;
            }
        }
        let upcoming: Vec<flywave_player::UpcomingItem> = remote
            .next
            .iter()
            .take(64)
            .enumerate()
            .skip(ahead.unwrap_or(0))
            .filter(|(_, rt)| rt.metadata.get("hidden_in_queue").is_none_or(|v| v != "true"))
            .map(|(i, rt)| {
                let track = track_for(rt, 0);
                let source = match rt.provider.as_str() {
                    "queue" => flywave_player::UpcomingSource::UserQueue(i),
                    "autoplay" => flywave_player::UpcomingSource::Autoplay(i),
                    _ => flywave_player::UpcomingSource::Context(i),
                };
                flywave_player::UpcomingItem { source, track }
            })
            .collect();
        let context_label = sent
            .map(|s| &s.label)
            .filter(|l| !l.is_empty())
            .or_else(|| remote.context_metadata.get("context_description"))
            .or_else(|| remote.context_metadata.get("context_title"))
            .or_else(|| remote.page_metadata.get("context_description"))
            .cloned()
            .or_else(|| {
                match self
                    .pages
                    .get(&Route::item(&context_uri))
                    .map(AsRef::as_ref)
                {
                    Some(Page::List(p)) => Some(item_title(&p.uri, &p.title).to_owned()),
                    Some(Page::Album(a)) => Some(a.title.clone()),
                    Some(Page::Artist(a)) => Some(a.name.clone()),
                    Some(Page::Show(s, _)) => Some(s.show.name.clone()),
                    Some(Page::Track(t)) => Some(t.title.clone()),
                    _ => None,
                }
            })
            .or_else(|| {
                device.map(|d| {
                    if d.is_self {
                        tr("This computer").into()
                    } else {
                        tf("Playing on {device}", &[("device", &d.name)])
                    }
                })
            })
            .unwrap_or_else(|| tr("Connect").into());
        let mut volume = device
            .filter(|_| !here)
            .map(|d| d.volume())
            .unwrap_or(local.volume);
        if let Some(rv) = &self.v.connect_volume {
            if Some(rv.target.as_str()) == device.map(|d| d.id.as_str()) {
                volume = rv.value;
            }
        }
        let mut state = PlayerState::default();
        state.now_playing = now_playing;
        state.context_uri = context_uri;
        state.context_label = context_label;
        state.context_len = remote.index_track as usize + 1 + upcoming.len();
        state.context_revision = cluster.changed_timestamp_ms.max(0) as u64;
        // In a list of the app's own, each song says its place itself.
        let place = sent.and_then(|_| hosted::place_named(&remote.track.uid));
        state.context_index = place.unwrap_or(remote.index_track as usize);
        state.shuffle = remote.shuffle;
        state.repeat = remote.repeat();
        if let Some(modes) = self.v.modes.filter(|_| here) {
            (state.shuffle, state.repeat) = (modes.shuffle, modes.repeat);
        }
        state.shuffle |= sent.is_some_and(|s| s.mixed);
        // Its own word is newer than the servers'.
        state.audio_loading =
            remote.is_buffering && (!here || !matches!(self.v.soloist.sound, soloist::Sound::Playing | soloist::Sound::Paused));
        state.playing = remote.is_active_playing() && state.now_playing.is_some();
        state.paused = remote.is_paused;
        state.position_ms = remote.position_at(now);
        if let Some((own, spot)) = own.filter(|_| ahead.is_some()).and_then(|s| Some((s, s.spot.as_ref()?))) {
            state.playing = own.sound != soloist::Sound::Paused && state.now_playing.is_some();
            state.paused = own.sound == soloist::Sound::Paused;
            // What is heard, which the equalizer delays a little.
            let position = spot.position_at(now).saturating_sub(self.fx.late_ms());
            state.position_ms = if duration > 0 { position.min(duration) } else { position };
        } else if let Some(own) = own.filter(|_| !self.v.connect.connected) {
            // The servers' last word is old, but not whether it sounds.
            state.playing = own.sound != soloist::Sound::Paused && state.now_playing.is_some();
            state.paused = own.sound == soloist::Sound::Paused;
        }
        state.duration_ms = duration;
        state.volume = volume.clamp(0., 1.);
        state.error_serial = local.error_serial;
        state.format_label = if here {
            self.v.soloist.format.clone()
        } else {
            String::new()
        };
        state.upcoming = Arc::new(upcoming);
        state
    }
    fn sync_connect(&mut self, ctx: &mut Context) {
        if let Some(mut snapshot) = self.connect.changed() {
            self.claim_devices(&mut snapshot);
            let error_changed = snapshot.error_seq != self.v.connect.error_seq;
            let error = snapshot.error.clone();
            self.v.connect = snapshot;
            if error_changed {
                self.v.queue_edits.clear();
                if self.v.starting.as_ref().is_some_and(hosted::Starting::refused) {
                    self.v.starting = None;
                }
                if let Some(message) = error {
                    ctx.toast(Some(Icon::Warning), connect_toast(&message));
                }
            }
            self.queue_again();
        }
        let mut send_volume = None;
        if let Some(rv) = self.v.connect_volume.as_mut() {
            if ctx.time - rv.changed_at > 1.2 {
                self.v.connect_volume = None;
            } else if ctx.time - rv.sent_at >= 0.06 && rv.sent != Some(rv.value) {
                rv.sent_at = ctx.time;
                rv.sent = Some(rv.value);
                send_volume = Some((rv.target.clone(), rv.value));
            }
        }
        if let Some((target, value)) = send_volume {
            let locked = self
                .v
                .connect
                .cluster
                .as_ref()
                .and_then(|c| c.device(&target))
                .is_some_and(|d| d.disable_volume);
            if !locked {
                self.connect.set_volume(&target, value);
            } else {
                self.v.connect_volume = None;
            }
        }
        self.follow_waiting();
        if let Some((target, at)) = self.v.connect_pending.clone() {
            let active = self
                .v
                .connect
                .cluster
                .as_ref()
                .map(|c| c.active_device_id.as_str())
                .unwrap_or_default();
            if active == target && self.v.parked.is_none() || ctx.time - at > 8. {
                self.v.connect_pending = None;
            }
        }
        self.name_waiting(ctx.time);
        if self.v.connect.enabled && self.v.connect.connected {
            let newer = self.newer_elsewhere();
            if let Some(cluster) = self.v.connect.cluster.clone() {
                if newer || cluster.active_is_remote(&self.extra.connect_id) {
                    // Those that the queue shows.
                    let mut shown = queue::Shown::default();
                    let next = cluster.player.next.iter().filter(|rt| {
                        rt.metadata.get("hidden_in_queue").is_none_or(|v| v != "true")
                            && shown.takes(rt.provider == "queue")
                    });
                    let songs = std::iter::once(&cluster.player.track).chain(next);
                    let uris = songs.map(|rt| rt.uri.clone()).collect();
                    self.ask_names(&cluster.player.context_uri, &cluster.player.track.uri, uris, ctx.time);
                }
            }
            if newer {
                self.recall_newer();
            }
        }
    }
    pub fn sleep_poll(&mut self, ctx: Option<&mut Context>) {
        self.heed_media_keys();
        self.sleep_lull();
        let Some(mut timer) = self.v.sleep.take() else {
            return;
        };
        let mut ended = false;
        match timer {
            SleepTimer::Minutes { until, minutes } => {
                if Instant::now() >= until {
                    if self.audio.is_playing() || self.v.starting.is_some() {
                        self.pause_active();
                    }
                    ended = true;
                } else {
                    self.v.sleep = Some(SleepTimer::Minutes { until, minutes });
                }
            }
            SleepTimer::EndOfTrack { .. } => {
                // Soloist can take some seconds to get to a song.
                let chosen = self.v.chose_at.is_some_and(|t| t.elapsed() < Duration::from_secs(10));
                let mixed = self.v.mixes.contains_key(&self.audio.context_uri);
                ended = timer.song_over(&self.audio, chosen, mixed);
                if !ended {
                    self.v.sleep = Some(timer);
                } else if self.audio.now_playing.is_some() {
                    self.pause_active();
                }
            }
        }
        if ended {
            if let Some(lull) = self.v.lull.as_mut() {
                lull.over = Some(Instant::now());
            }
            if let Some(c) = ctx {
                c.toast(Some(Icon::Moon), tr("Sleep timer ended"));
                c.request_repaint();
            }
        }
    }
    pub fn check_saved(&mut self, u: &str) {
        if self.v.membership.contains_key(u) || self.pending.is_some() {
            return;
        }
        self.v.membership.insert(u.into(), self.saved(u));
        let j = self.jobs.clone();
        let rev = self.v.revision;
        let u = u.to_string();
        tokio::spawn(async move {
            if let Ok(data) = actions::are_in_library(&j.api, std::slice::from_ref(&u)).await {
                if let Some((_, saved)) = data.first() {
                    j.send(Event::Saved(u, rev, *saved))
                }
            }
        });
    }
    pub fn sync_discord(&mut self) {
        if !self.extra.discord {
            return;
        }
        let Some(p) = &self.presence else { return };
        let a = &self.audio;
        if let Some(t) = a.now_playing.as_ref().filter(|_| a.playing || a.paused) {
            let stamp = if a.paused {
                a.position_ms as i64
            } else {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as i64
                    - a.position_ms as i64
            };
            if self.v.last_presence.as_ref().is_some_and(|(u, paused, s)| {
                *u == t.uri && *paused == a.paused && (s - stamp).abs() < 1100
            }) {
                return;
            }
            self.v.last_presence = Some((t.uri.clone(), a.paused, stamp));
            let duration = if a.duration_ms > 0 {
                a.duration_ms
            } else {
                t.duration_ms
            };
            let activity =
                discord::DiscordActivity::for_track(t, a.position_ms, duration, a.paused);
            if a.paused {
                p.set_paused(activity)
            } else {
                p.set(activity)
            }
        } else if self.v.last_presence.take().is_some() {
            p.clear()
        }
    }
    /// With the window minimized only edits are finished, so that the next one
    /// can go out. The rest waits, in order, for the window.
    pub fn finish_edits(&mut self) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Changed(result) => {
                    self.finish_change(result);
                }
                other => self.held.push_back(other),
            }
        }
    }
    #[cfg(windows)]
    pub fn taskbar_state(&self) -> taskbar::State {
        taskbar::State {
            ready: true,
            song: self.audio.now_playing.is_some(),
            playing: self.audio.is_playing(),
            liked: self.playing_liked(),
        }
    }
    pub fn sync_tray(&mut self) {
        tray::status("Fly Wave", self.audio.is_playing());
    }
    /// The name of the window, which the taskbar shows.
    #[cfg(windows)]
    pub fn window_title(&self) -> String {
        title_of(&self.audio)
    }
    pub fn start(&mut self, label: &str, uri: &str, ts: &[Track], idx: usize) {
        if ts.is_empty() {
            return;
        }
        self.v.chose_at = Some(Instant::now());
        // Not the few songs that are there so far: the list, once it is whole.
        let route = Route::item(uri);
        if !self.pages.contains_key(&route) && self.shown(&route).is_some() {
            self.dj.cancel();
            self.v.radio = None;
            self.v.pending_at = ts.get(idx).map(|t| StartAt::Row(idx, t.uri.clone()));
            self.v.pending_play = Some(route);
            return;
        }
        let tracks: Vec<Track> = if self.extra.blocked_artists.is_empty() {
            ts.to_vec()
        } else {
            ts.iter()
                .filter(|t| !self.track_blocked(t))
                .cloned()
                .collect()
        };
        self.dj.cancel();
        self.v.started = true;
        self.v.pending_play = None;
        self.v.radio = None;
        if tracks.is_empty() {
            return;
        }
        let asked = place_left(ts, idx, |t| self.track_blocked(t));
        let Some(start) = next_ours(&tracks, asked) else {
            self.v.notice = Some(not_here());
            return;
        };
        if start != asked {
            self.v.notice = Some(not_here());
        }
        let selection = hosted::Selection {
            label,
            uri,
            tracks: &tracks,
            index: start,
            position_ms: 0,
        };
        if !self.play_hosted(selection) {
            self.guide_first();
        }
    }
    pub fn single(&mut self, t: &Track) {
        if self.track_blocked(t) {
            return;
        }
        self.dj.cancel();
        self.v.started = true;
        self.v.pending_play = None;
        self.v.radio = None;
        let selection = hosted::Selection {
            label: &t.title,
            uri: &t.uri,
            tracks: std::slice::from_ref(t),
            index: 0,
            position_ms: 0,
        };
        if !hosted::ours(&t.uri) {
            self.v.notice = Some(not_here());
        } else if !self.play_hosted(selection) {
            self.guide_first();
        }
    }
    pub fn play_route(&mut self, ctx: &mut Context, r: Route) {
        if r.uri() == flywave_core::dj::URI {
            self.open_dj();
            self.dj_pick(ctx);
            return;
        }
        self.dj.cancel();
        if self.audio.is_context_active(r.uri()) && self.audio.error.is_none() {
            self.toggle();
            return;
        }
        self.v.pending_play = Some(r.clone());
        self.v.pending_at = None;
        self.v.radio = None;
        if self.errors.contains_key(&r) {
            self.reload(r.clone())
        } else {
            self.ensure(&r)
        }
        self.resolve(ctx)
    }
    pub fn toggle(&mut self) {
        if self.dj.introducing() {
            self.player.toggle_pause();
            return;
        }
        // Before the device: it can still be the player that is starting again.
        if self.hosted() && self.toggle_waiting() {
            return;
        }
        if let Some(id) = self.remote_target().map(str::to_owned) {
            let pause = self.audio.is_playing();
            self.connect.set_paused(&id, pause);
            return;
        }
        if !self.local.is_playing() && self.resume_hosted(0) {
            return;
        }
        if self.audio.now_playing.is_some() {
            self.player.toggle_pause()
        } else if self.play_last() {
            // Not the first liked song, while it is known what was playing.
        } else if let Some(p) = self.pages.get(&Route::item(LIKED)).cloned() {
            if let Page::List(l) = p.as_ref() {
                let ts = self.playlist_tracks_ordered(l);
                self.start(&l.title, &l.uri, &ts, 0)
            } else if let Some((l, u, ts)) = p.playback() {
                self.start(l, u, ts, 0)
            }
        }
    }
    fn resolve(&mut self, ctx: &mut Context) {
        let Some(r) = self.v.pending_play.clone() else {
            return;
        };
        let cut = self.pending.as_ref().is_some_and(|undo| undo.cut.contains(&r));
        if (cut || self.loading.contains_key(&r)) && !self.pages.contains_key(&r) {
            return;
        }
        self.v.pending_play = None;
        let at = self.v.pending_at.take();
        let p = self.pages.get(&r).cloned();
        let data = match p.as_deref() {
            Some(Page::List(l)) => Some((
                l.title.clone(),
                l.uri.clone(),
                self.playlist_tracks_ordered(l),
            )),
            Some(Page::Episode(e)) => {
                let t = e.as_track();
                Some((t.title.clone(), t.uri.clone(), vec![t]))
            }
            Some(other) => other
                .playback()
                .map(|(l, u, ts)| (l.to_string(), u.to_string(), ts.to_vec())),
            None => None,
        };
        if let Some((l, u, ts)) = data.filter(|x| !x.2.is_empty()) {
            if matches!(at, Some(StartAt::Any(_))) {
                // What plays meanwhile may have brought its own mode back.
                self.player.set_shuffle(true);
                Arc::make_mut(&mut self.audio).shuffle = true;
            }
            self.start(&l, &u, &ts, at.map_or(0, |at| at.place(&ts)))
        } else {
            ctx.toast(
                Some(Icon::Info),
                self.errors
                    .get(&r)
                    .copied()
                    .unwrap_or(tr("No audio available for this item")),
            )
        }
    }
    /// What plays now, on this computer or on the device being controlled. Also
    /// decides which of the two the controls and the media keys act on.
    pub fn current_audio(&mut self) -> Arc<PlayerState> {
        #[cfg(test)]
        if let Some(state) = demo::plays() {
            return state;
        }
        if let Some(mut snapshot) = self.connect.unseen(self.v.connect.error_seq) {
            self.claim_devices(&mut snapshot);
            self.v.connect = snapshot;
        }
        let local = self.player.snapshot();
        self.local = local.clone();
        self.note_sound();
        self.v.connect_remote = self.active_remote_id(local.as_ref()).unwrap_or_default();
        let starting = self.starting_state(local.as_ref());
        let audio = if let Some(state) = starting {
            Arc::new(state)
        } else if let Some(parked) = self.v.parked.as_mut() {
            if parked.shown.volume != local.volume {
                Arc::make_mut(&mut parked.shown).volume = local.volume;
            }
            parked.shown.clone()
        } else {
            match self.v.connect.cluster.as_ref() {
                Some(cluster) if !self.v.connect_remote.is_empty() => {
                    Arc::new(self.build_remote_state(cluster, local.as_ref(), now_ms()))
                }
                _ if local.context_uri == hosted::VOICE => {
                    let mut state = local.as_ref().clone();
                    state.context_uri = flywave_core::dj::URI.into();
                    Arc::new(state)
                }
                _ => local,
            }
        };
        if self.v.starting.is_none() && self.playing_here() && audio.now_playing.is_some() {
            self.v.last_here = Some((Instant::now(), audio.clone()));
        }
        let coming = self.v.starting.as_ref().map(|s| !s.pause);
        let waiting = coming.or(self.v.parked.as_ref().map(|_| false));
        let target = self.remote_target().or(waiting.map(|_| ""));
        media::set_remote(target.map(|id| {
            let playing = waiting.unwrap_or(audio.is_playing());
            self.connect
                .keys(id, playing, audio.duration_ms, waiting.is_some())
        }));
        audio
    }
    pub fn tick(&mut self, ctx: &mut Context) {
        #[cfg(windows)]
        setup::handoff(ctx, &mut self.setup_child);
        if self.v.loading_since.is_none() && self.loading.contains_key(&self.route) {
            self.v.loading_since = Some(ctx.time);
        }
        self.sync_connect(ctx);
        self.hosted_tick(Some(ctx));
        let display = self.current_audio();
        self.track_transition(ctx, &display);
        self.audio = display;
        self.guide_tick();
        self.news_tick();
        self.notices_tick(ctx);
        self.friends_tick();
        self.together_tick();
        self.me_tick();
        self.pour_tick(ctx);
        self.dj_tick(Some(ctx));
        self.sleep_poll(Some(ctx));
        ctx.quality = if self.extra.eco {
            Quality::Low
        } else {
            Quality::Reduced
        };
        ctx.theme.reduce_motion = self.extra.reduce;
        self.extra.apply_look(ctx);
        for _ in 0..10 {
            let Some(evt) = self.held.pop_front().or_else(|| self.rx.try_recv().ok()) else {
                break;
            };
            match evt {
                Event::Outputs(list) => self.v.outputs = Some(list),
                Event::Account(plan, market) => {
                    self.v.plan = plan;
                    self.v.market = market;
                    if self.dj_access != Some(true) && !cfg!(test) {
                        self.jobs.dj_access()
                    }
                }
                Event::DjAccess(value) => {
                    if let Some(allowed) = value {
                        self.set_dj_access(allowed);
                    }
                }
                // Settings ask for it when they open.
                Event::CrossfadeMoved if self.v.fade.on_screen() => self.load_crossfade(),
                Event::CrossfadeMoved => {}
                Event::CrossfadeRead(moves, value) => self.crossfade_read(moves, value),
                Event::CrossfadeSaved(done) => self.crossfade_saved(done, ctx),
                Event::QualityKept(device, level, taken) => self.quality_kept(device, level, taken),
                Event::Tastes(artists, songs) => self.dj_tastes(artists, songs),
                Event::Saved(u, rev, value) => {
                    if rev == self.v.revision {
                        self.v.membership.insert(u, value);
                    }
                }
                Event::SearchMore(r, group, offset, result) => {
                    let key = (r, group);
                    self.v.search_loading.remove(&key);
                    match result {
                        Ok(more) => {
                            // Skip a reply for a page that was loaded again since.
                            if let Some(page) = self.pages.get_mut(&key.0).filter(|p| {
                                matches!(p.as_ref(), Page::Search(s, _)
                                    if s.next.get(&group) == Some(&offset))
                            }) {
                                if let Page::Search(s, _) = Arc::make_mut(page) {
                                    s.extend(group, more)
                                }
                            }
                        }
                        Err(e) => {
                            self.v.search_errors.insert(key, e);
                        }
                    }
                    ctx.request_repaint();
                }
                Event::Online(was_out) => {
                    self.net_back(was_out);
                    ctx.request_repaint();
                }
                Event::Page(r, id, result) => {
                    if self.loading.get(&r) != Some(&id) {
                        continue;
                    }
                    self.loading.remove(&r);
                    let refreshed = self.v.refreshing.remove(&r) == Some(id);
                    if refreshed && result.is_err() && self.pages.contains_key(&r) {
                        // Nobody asked for it: the page stays as it was.
                        if r == self.route {
                            self.v.loading_since = None;
                        }
                        continue;
                    }
                    match result {
                        Ok(mut p) => {
                            self.keep_covers(&mut p);
                            if r == Route::library() {
                                self.blend_ready(ctx, &p);
                            }
                            if r == Route::library() && !self.jobs.user.is_empty() {
                                self.jobs.public_lists();
                            }
                            self.v.net_retried.remove(&r);
                            if r == self.route
                                && self.pages.contains_key(&r)
                                && matches!(r, Route::Home(_))
                            {
                                self.v.loading_since = None;
                                continue;
                            }
                            if matches!(
                                p.as_ref(),
                                Page::Artist(_)
                                    | Page::Album(_)
                                    | Page::Show(..)
                                    | Page::Episode(_)
                            ) {
                                self.check_saved(r.uri())
                            }
                            if let Page::List(l) = p.as_ref() {
                                if l.owner != "You" && l.uri != LIKED {
                                    self.check_saved(&l.uri)
                                }
                            }
                            if let Page::Profile(user) = p.as_ref() {
                                self.art.preload_avatar(&self.jobs, &user.avatar, ctx.time);
                                if self.jobs.user != user.username && !user.username.is_empty() {
                                    self.jobs.user = user.username.clone();
                                    self.reload(Route::library())
                                }
                            }
                            if r.uri() == LIKED {
                                if let Page::List(l) = p.as_ref() {
                                    self.likes = l.tracks.iter().map(|t| t.uri.clone()).collect()
                                }
                            }
                            if self.pages.len() > 48 {
                                self.pages.retain(|k, _| {
                                    *k == self.route
                                        || *k == Route::Profile
                                        || matches!(k, Route::Home(_) | Route::Library(_))
                                        || k.uri() == LIKED
                                        || (matches!(k, Route::Search(_))
                                            && (self.v.past.contains(k)
                                                || self.v.forward.contains(k)))
                                        || Some(k) == self.v.pending_play.as_ref()
                                });
                            }
                            if self.v.edit_when_ready.as_deref() == Some(r.uri()) && self.route == r
                            {
                                if let Page::List(l) = p.as_ref() {
                                    if l.owner == "You" {
                                        self.edit_list(ctx, l);
                                    }
                                }
                                self.v.edit_when_ready = None;
                            }
                            if r == self.route {
                                if self.shown(&r).is_none() {
                                    self.page_enters(ctx.time)
                                }
                                self.v.loading_since = None;
                            }
                            let facets = if let Page::Home(h) = p.as_ref() {
                                h.chips
                                    .iter()
                                    .filter(|c| !c.id.is_empty())
                                    .map(|c| Route::Home(c.id.clone()))
                                    .collect::<Vec<_>>()
                            } else {
                                Vec::new()
                            };
                            self.v.preview.take_if(|(shown, _)| *shown == r);
                            self.pages.insert(r, p);
                            for facet in facets {
                                if facet != self.route
                                    && !self.pages.contains_key(&facet)
                                    && !self.loading.contains_key(&facet)
                                    && !self.errors.contains_key(&facet)
                                {
                                    self.reload(facet);
                                }
                            }
                        }
                        Err(e) => {
                            if self.pages.contains_key(&r) {
                                ctx.toast(
                                    Some(Icon::Warning),
                                    tr("Couldn’t refresh. Showing the previous result."),
                                )
                            }
                            if r == self.route {
                                let out = self.v.loading_since.map_or(0., |t| {
                                    let v = ((ctx.time - t) / SPINNER_FADE).clamp(0., 1.) as f32;
                                    1. - (1. - v).powi(3)
                                });
                                self.v.loading_since = None;
                                self.v.loading_done = Some(ctx.time);
                                self.v.loading_out_from = out;
                            }
                            self.v.preview.take_if(|(shown, _)| *shown == r);
                            self.errors.insert(r.clone(), e);
                            self.await_net(&r);
                        }
                    }
                }
                Event::Art(u, img) => self.art.insert(ctx, u, img),
                Event::Canvas(u, token, result) => {
                    if self.movie.uri == u
                        && self.movie.token == token
                        && self.movie.meta_task.is_some()
                    {
                        self.movie.meta_task = None;
                        match result {
                            Ok(Some(info)) => self.movie.meta_loaded(info),
                            Ok(None) => {
                                self.movie.meta_missing();
                                if std::mem::take(&mut self.movie.asked) {
                                    ctx.toast(Some(Icon::Info), tr("This song has no video."))
                                }
                            }
                            Err(()) => self.movie.meta_failed(ctx.time),
                        }
                    }
                }
                Event::Movie(u, token, frames) => {
                    if self.movie.uri == u && self.movie.token == token && self.movie.task.is_some()
                    {
                        self.movie.task = None;
                        if frames.is_empty() {
                            self.movie.video_failed(ctx.time);
                        } else {
                            self.movie.video_loaded(ctx.time, frames);
                        }
                    }
                }
                Event::History(searches) => {
                    if let Some(s) = searches {
                        self.v.history_searches = s;
                    }
                    self.v.history_loading = false;
                    self.v.history_at = ctx.time;
                }
                Event::Photo(playlist, photo) => self.photo_came(ctx, &playlist, photo),
                Event::BlendLink(link) => self.blend_link_came(ctx, link),
                Event::BlendJoined(id, list) => self.blend_joined(ctx, &id, list),
                Event::NoTaste(all) => {
                    if self.pending.is_none() {
                        self.v.no_taste = all;
                    }
                }
                Event::PublicLists(known) => {
                    // A change on its way is newer than this.
                    if known.is_some() && self.pending.is_none() {
                        self.v.public_lists = known;
                    }
                }
                Event::Changed(result) => {
                    if let Some((icon, text)) = self.finish_change(result) {
                        ctx.toast(Some(icon), text)
                    }
                    if let Some(ask) = self.v.repeated.take() {
                        self.popup(ctx, ask)
                    }
                }
                Event::Cache(b) => self.v.cache_bytes = Some(b),
                Event::Smart(list, songs) => {
                    let waited = self.smart_loading();
                    if let Some(why) = self.smart_came(&list, songs) {
                        ctx.toast(Some(Icon::Info), why);
                    } else if waited && !self.smart_loading() {
                        ctx.toast(Some(Icon::Sparkles), tr("Smart Shuffle adds songs you may like."));
                    }
                }
                Event::Mix(uri, found) => {
                    let (pages, loading) = (&self.pages, &self.loading);
                    self.v.mixes.retain(|uri, _| {
                        let r = Route::item(uri);
                        pages.contains_key(&r) || loading.contains_key(&r)
                    });
                    match found {
                        Some(mix) => self.v.mixes.insert(uri, mix),
                        None => self.v.mixes.remove(&uri),
                    };
                }
                Event::ArtistYear(uri, year) => {
                    self.v.artist_years.insert(uri, year);
                }
                // Something else was chosen while it was on its way.
                Event::Radio(request, ..) if self.v.radio != Some(request) => {}
                Event::Radio(_, label, context, result) => match result {
                    Ok(tracks) => {
                        let tracks: Vec<Track> = tracks
                            .into_iter()
                            .filter(|t| !self.track_blocked(t))
                            .collect();
                        if tracks.is_empty() {
                            ctx.toast(
                                Some(Icon::Warning),
                                tr("No playable tracks for this radio."),
                            );
                        } else {
                            self.start(&label, &context, &tracks, 0);
                        }
                    }
                    Err(msg) => ctx.toast(Some(Icon::Warning), msg),
                },
                Event::LibraryFolder(folder, request, result) => {
                    if let Some(menus::Submenu::Pick(pick)) = self.v.submenu.as_mut() {
                        if pick.request == request
                            && pick.folder.as_ref().is_some_and(|f| f.uri == folder)
                        {
                            pick.loading = false;
                            match result {
                                Ok(items) => pick.items = Some(items),
                                Err(msg) => {
                                    pick.items = Some(Vec::new());
                                    ctx.toast(Some(Icon::Warning), msg);
                                }
                            }
                        }
                    }
                }
                Event::Credits(uri, result) => {
                    if let Some(m) = self.v.credits.as_mut().filter(|m| m.track.uri == uri) {
                        match result {
                            Ok(data) => m.data = Some(data),
                            Err(_) => m.error = true,
                        }
                        ctx.request_repaint();
                    }
                }
                Event::Preview(r, id, page) => {
                    // The whole list may have come first, or another page.
                    if r == self.route && self.loading.get(&r) == Some(&id) && self.shown(&r).is_none() {
                        if matches!(page.as_ref(), Page::List(l) if l.owner != "You") {
                            self.check_saved(r.uri())
                        }
                        self.page_enters(ctx.time);
                        self.v.preview = Some((r, page));
                    }
                }
                Event::Elsewhere(r, at) => {
                    // A page asked for since then has the change already.
                    if self.v.asked_at.get(&r).is_none_or(|asked| *asked < at) {
                        if r == Route::library() {
                            // Somebody may have joined a Blend. The notice of
                            // it can come a little later.
                            self.v.notices_due = vec![ctx.time + 2., ctx.time + 15.];
                        }
                        self.v.outdated.insert(r);
                    }
                }
                Event::ConnectTracks(requested, tracks) => {
                    self.names_came(&requested, tracks);
                    for uri in requested {
                        self.v.connect_fetching.remove(&uri);
                        if !self.v.remote_tracks.contains_key(&uri) {
                            let playing = self.v.connect.cluster.as_ref().map(|c| &c.player.track.uri);
                            let soon = playing == Some(&uri);
                            self.v.connect_skipped.missed(uri, ctx.time, soon);
                        }
                    }
                }
            }
        }
        for r in std::mem::take(&mut self.v.outdated) {
            if !self.refresh(&r) {
                self.v.outdated.insert(r);
            }
        }
        self.art.trim(ctx);
        self.sync_canvas(ctx);
        self.follow_likes();
        self.resolve(ctx);
        if self.local.error_serial != self.v.error_serial {
            self.v.error_serial = self.local.error_serial;
            let error = self.local.error.as_deref().unwrap_or_default();
            ctx.toast(Some(Icon::Warning), friendly(error));
        }
        if let Some(why) = self.v.notice.take() {
            ctx.toast(Some(Icon::Info), why);
        }
        if self.local.finished_serial != self.v.finished {
            self.v.finished = self.local.finished_serial;
            self.v.seek = None
        }
        self.sync_discord();
        self.sync_tray();
        if ctx.time > 0.5 {
            self.v.snapshot_ready = true
        }
        // Whatever changed is on disk within seconds, however the app ends.
        if ctx.time - self.v.saved_at > 3. {
            self.v.saved_at = ctx.time;
            if self.v.snapshot_ready && self.unsaved() {
                self.save();
            }
        }
        // The answers of the network wake the window by themselves. These also
        // depend on how long they take.
        let busy = self.dj.busy()
            || self.v.pending_play.is_some()
            || self.v.starting.is_some()
            || self.audio.audio_loading;
        let delay = if !ctx.input.keys.is_empty() || ctx.input.released {
            20
        } else if busy {
            35
        } else if self.audio.is_playing() && self.movie.moves(ctx.time) {
            // Each picture of the video brings the rest up to date.
            420
        } else if self.audio.is_playing() {
            playing_delay(
                self.audio.position_ms,
                self.audio.duration_ms,
                self.v.starting.is_some(),
            )
        } else {
            420
        };
        ctx.request_repaint_after(Duration::from_millis(delay))
    }
    fn sync_canvas(&mut self, ctx: &mut Context) {
        let uri = self
            .audio
            .now_playing
            .as_ref()
            .map(|t| t.uri.as_str())
            .unwrap_or_default();
        if uri != self.movie.uri {
            self.movie.clear(ctx);
            self.movie.uri = uri.to_owned();
            if !cfg!(windows) || !uri.starts_with("spotify:track:") {
                self.movie.available = Some(false);
            }
        }
        let can_canvas =
            cfg!(windows) && uri.starts_with("spotify:track:") && !ctx.software_renderer();
        let panel = (self.v.pane == Pane::Details || self.v.expanded)
            && !ctx.software_renderer()
            && !uri.is_empty();
        // Look up Canvas metadata as soon as a track starts, so opening Now Playing does not
        // depend on the first request completing. Failures are retried instead of cached as
        // "unavailable", which used to last until the next track change. With Canvas off, only
        // where its button is.
        if can_canvas
            && (self.extra.canvas || self.v.expanded || self.v.pane == Pane::Details)
            && self.movie.available.is_none()
            && self.movie.meta_task.is_none()
            && self.movie.meta_due(ctx.time)
        {
            let token = self.movie.next_token();
            self.movie.meta_task = Some(self.jobs.canvas_meta(uri.to_owned(), token));
        }
        let visible = panel && (self.v.pane == Pane::Details || self.v.stage.mode == 0);
        // The download starts as the pointer reaches the button, not with the press.
        let wanted = self.extra.canvas || self.movie.near;
        if !visible || !wanted {
            let away = ctx.time - self.movie.last_visible;
            if !video_stays(visible, wanted, !self.movie.frames.is_empty(), away) {
                self.movie.release_video(ctx);
            }
            return;
        }
        self.movie.last_visible = ctx.time;
        if self.movie.available == Some(true)
            && self.movie.frames.is_empty()
            && self.movie.task.is_none()
            && self.movie.video_due(ctx.time)
        {
            if let Some(info) = self.movie.info.clone() {
                let token = self.movie.next_token();
                self.movie.task = Some(self.jobs.movie(uri.to_owned(), info, token));
            }
        }
    }
    pub fn windows(&mut self, win: Option<&Window>) {
        let Some(w) = win else { return };
        if self.extra.no_keys {
            self.media = None;
            self.v.media_tried = false
        } else if !self.v.media_tried {
            self.v.media_tried = true;
            self.media = media::Media::start(w, &self.player)
        }
        if let Some(m) = &mut self.media {
            self.v.media_error = m.sync(&self.audio).is_err()
        }
        if self.v.fullscreen != w.fullscreen().is_some() {
            chrome::native_frame(w, !self.v.fullscreen);
            w.set_fullscreen(self.v.fullscreen.then_some(Fullscreen::Borderless(None)))
        }
    }
}

/// Whether to keep a video that is not shown. `there`: it was loaded already.
fn video_stays(visible: bool, wanted: bool, there: bool, away: f64) -> bool {
    if visible {
        // Behind the cover: a press brings it back at once, for a while.
        there && away < 30.
    } else {
        // The closing animation ends, and a quick reopen finds it.
        (wanted || there) && away <= 1.
    }
}

/// Where the song at `idx` is once the blocked ones are out. One that is out
/// itself gives way to the next, and after the last to the first.
pub fn place_left(tracks: &[Track], idx: usize, blocked: impl Fn(&Track) -> bool) -> usize {
    let left = |part: &[Track]| part.iter().filter(|t| !blocked(t)).count();
    let place = left(&tracks[..idx.min(tracks.len())]);
    if place < left(tracks) {
        place
    } else {
        0
    }
}
/// The first song from here on that Spotify has, or else from the beginning.
fn next_ours(tracks: &[Track], from: usize) -> Option<usize> {
    (from..tracks.len()).chain(0..from).find(|&i| hosted::ours(&tracks[i].uri))
}
/// Whether a page loaded this long ago is worth asking for again. Only the
/// listener's own lists change on other devices, and there may be new music.
fn may_be_old(r: &Route, age: Option<Duration>) -> bool {
    let list = matches!(r, Route::Library(_) | Route::News | Route::Friends | Route::Month | Route::Notices)
        || r.uri() == LIKED
        || r.uri().starts_with("spotify:playlist:");
    let minutes = match r {
        Route::Friends => 1,
        Route::Month => 60,
        _ => 5,
    };
    list && age.is_none_or(|t| t >= Duration::from_secs(minutes * 60))
}

#[cfg(test)]
mod tests {
    use super::{may_be_old, next_ours, place_left, Duration, Route, Track, LIKED};
    use super::{ahead, moved_on, connect, merge_search_history, soloist, sounding, RecentItem};

    fn recent(uri: &str) -> RecentItem {
        RecentItem {
            uri: uri.into(),
            title: uri.into(),
            ..Default::default()
        }
    }


    #[test]
    fn a_list_starts_where_it_was_asked_to() {
        let tracks = ["a", "b", "a", "c"].map(|uri| Track {
            uri: uri.into(),
            ..Default::default()
        });
        let row = |n, uri: &str| crate::StartAt::Row(n, uri.into()).place(&tracks);
        assert_eq!(row(2, "a"), 2, "not the first copy");
        assert_eq!(row(0, "c"), 3, "the list changed meanwhile");
        assert_eq!(row(1, "gone"), 0);
        assert_eq!(crate::StartAt::Any(7).place(&tracks), 3);
        assert_eq!(crate::StartAt::Any(7).place(&[]), 0);
    }

    #[test]
    fn a_repeated_song_keeps_its_place() {
        let tracks = ["a", "x", "b", "a", "c", "x"].map(|uri| Track {
            uri: uri.into(),
            ..Default::default()
        });
        assert_eq!(place_left(&tracks, 3, |_| false), 3, "not the first copy");
        let blocked = |t: &Track| t.uri == "x";
        assert_eq!(place_left(&tracks, 3, blocked), 2);
        assert_eq!(place_left(&tracks, 1, blocked), 1, "the next one");
        assert_eq!(place_left(&tracks, 5, blocked), 0, "nothing after it");
        assert_eq!(place_left(&tracks, 9, |_| false), 0);
    }

    #[test]
    fn a_file_in_a_list_gives_way_to_the_next_song() {
        let list = |uris: &[&str]| -> Vec<Track> {
            uris.iter().map(|uri| Track { uri: (*uri).into(), ..Default::default() }).collect()
        };
        let (song, file) = ("spotify:track:a", "spotify:local:a:b:c:9");
        let mixed = list(&[file, song, file, file]);
        assert_eq!(next_ours(&mixed, 0), Some(1));
        assert_eq!(next_ours(&mixed, 1), Some(1));
        assert_eq!(next_ours(&mixed, 2), Some(1), "after the last one, from the top");
        assert_eq!(next_ours(&list(&[file, file]), 1), None);
        assert_eq!(next_ours(&[], 0), None);
    }

    #[test]
    fn a_video_behind_the_cover_is_ready_to_come_back() {
        use super::video_stays;
        assert!(video_stays(true, false, true, 20.) && !video_stays(true, false, true, 31.));
        // Nobody waits for one that is still on its way.
        assert!(!video_stays(true, false, false, 0.1));
        // With nothing on screen it goes soon.
        assert!(video_stays(false, true, true, 0.5) && !video_stays(false, true, true, 2.));
    }

    #[test]
    fn only_own_lists_are_asked_for_again() {
        let (new, old) = (Some(Duration::from_secs(60)), Some(Duration::from_secs(600)));
        let list = Route::item("spotify:playlist:a");
        for r in [Route::library(), Route::item(LIKED), Route::News, list] {
            assert!(may_be_old(&r, old) && !may_be_old(&r, new));
        }
        // What friends play changes sooner.
        assert!(may_be_old(&Route::Friends, new) && !may_be_old(&Route::Friends, Some(Duration::from_secs(50))));
        for r in [Route::home(), Route::Settings, Route::item("spotify:album:a")] {
            assert!(!may_be_old(&r, old));
        }
    }

    #[test]
    fn a_new_song_shows_before_the_servers_tell() {
        let song = |uri: &str| connect::RemoteTrackView { uri: uri.into(), ..Default::default() };
        let remote = connect::RemotePlayerView {
            track: song("a"),
            next: vec![song("b"), song("c"), song("b")],
            ..Default::default()
        };
        let at = |uri: &str| {
            let mut spot = soloist::Spot::default();
            spot.uri = uri.into();
            spot
        };
        assert_eq!(ahead(&at("a"), &remote), Some(0));
        assert_eq!(ahead(&at("c"), &remote), Some(2));
        assert_eq!(ahead(&at("z"), &remote), None);
        assert_eq!(ahead(&at(""), &remote), None);
        let moved = moved_on(&remote, 2);
        assert!(moved.track.uri == "c" && moved.next.len() == 3);
    }

    #[test]
    fn a_song_left_on_a_quiet_device_is_not_playing() {
        use soloist::Sound;
        let mut cluster = connect::ClusterView {
            active_device_id: "pc".into(),
            ..Default::default()
        };
        cluster.player.is_playing = true;
        cluster.player.is_buffering = true;
        let mut own = soloist::Status {
            device_id: "pc".into(),
            ..Default::default()
        };
        // What the servers remember after the app closed in the middle of a song.
        assert!(!sounding(&cluster, Some(&own)));
        own.active = true;
        for (sound, plays) in [
            (Sound::Idle, false),
            (Sound::Loading, false),
            (Sound::Paused, false),
            (Sound::Playing, true),
        ] {
            own.sound = sound;
            assert_eq!(sounding(&cluster, Some(&own)), plays);
        }
        // Another device has only the servers to speak for it.
        cluster.active_device_id = "phone".into();
        assert!(!sounding(&cluster, Some(&own)));
        cluster.player.is_buffering = false;
        assert!(sounding(&cluster, Some(&own)));
        cluster.player.is_paused = true;
        assert!(!sounding(&cluster, None));
    }

    #[test]
    fn search_history_keeps_only_local_and_server_searches() {
        let local = vec![recent("spotify:track:clicked"), recent("spotify:album:x")];
        let server = vec![
            recent("spotify:track:clicked"),
            recent("spotify:artist:y"),
            recent("spotify:track:hidden"),
        ];
        let hidden = vec!["spotify:track:hidden".to_string()];
        let items = merge_search_history(&local, &server, &hidden);
        let uris: Vec<_> = items.iter().map(|item| item.uri.as_str()).collect();
        assert_eq!(
            uris,
            vec![
                "spotify:track:clicked",
                "spotify:album:x",
                "spotify:artist:y"
            ]
        );
    }
}

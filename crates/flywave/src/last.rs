//! The song from before: paused at its second when the app opens again.
use super::*;
use flywave_player::{UpcomingItem, UpcomingSource};
use session::now_ms;

/// While a song plays its place is written this often. Changes go at once.
const EVERY: Duration = Duration::from_secs(15);
/// This much newer, what the servers know was heard after the file was written.
const NEWER_MS: u64 = 10_000;

fn last_path() -> PathBuf {
    user_data::data_dir().join("last.json")
}
/// Of the account that signs out.
pub fn forget() {
    let _ = std::fs::remove_file(last_path());
    user_data::forget_backup(&last_path());
}
pub fn repeat_named(name: &str) -> RepeatMode {
    match name {
        "track" => RepeatMode::Track,
        "context" => RepeatMode::Context,
        _ => RepeatMode::Off,
    }
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Last {
    /// When it was so, in Unix milliseconds.
    pub at: u64,
    pub song: Track,
    pub context: String,
    pub label: String,
    /// The name Spotify has for the list, when the app made it up.
    pub list: String,
    /// Soloist's name for this computer, which it says late when it starts.
    pub device: String,
    pub index: usize,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub next: Vec<(u8, usize, Track)>,
    /// Smart Shuffle brought it, so its list does not have it.
    pub brought: bool,
    /// Smart Shuffle was on for the list.
    pub smart: Option<KeptSmart>,
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct KeptSmart {
    pub songs: Vec<String>,
    /// Those that were heard or taken out.
    pub heard: Vec<String>,
}

/// What is known of the file, and what was written last.
#[derive(Default)]
pub struct Kept {
    last: Last,
    written: Option<(Instant, String, bool)>,
    /// The listener added to its queue, so it stays the song that waits.
    added: bool,
    /// Play was pressed before its list was there.
    hold: Option<Instant>,
}
/// A song this close to its end was over, more or less: its place is only
/// written every `EVERY`.
const ENDING_MS: u64 = 20_000;

fn place_to_resume(position_ms: u64, duration_ms: u64) -> u64 {
    if duration_ms > 0 && position_ms + ENDING_MS >= duration_ms { 0 } else { position_ms }
}
/// The list can stay away, with the window closed or without a network.
const LIST_WAIT: Duration = Duration::from_secs(6);

/// What comes next with the listener's queue first, as Spotify plays it, and
/// before that the queue by itself.
fn queue_first(next: &[UpcomingItem]) -> (Vec<Track>, Vec<UpcomingItem>) {
    let queued = |u: &&UpcomingItem| matches!(u.source, UpcomingSource::UserQueue(_));
    let (first, rest): (Vec<_>, Vec<_>) = next.iter().partition(queued);
    let songs = first.iter().map(|u| u.track.clone()).collect();
    (songs, first.into_iter().chain(rest).cloned().collect())
}
/// Adds a song to both, before or after the others that were queued.
fn queue_song(queued: &mut Vec<Track>, next: &mut Vec<UpcomingItem>, song: &Track, first: bool) {
    let place = if first { 0 } else { queued.len() };
    queued.insert(place, song.clone());
    let source = UpcomingSource::UserQueue(place);
    next.insert(place, UpcomingItem { source, track: song.clone() });
}

impl Desk {
    /// What plays or waits now. Not what the DJ says.
    pub fn remember(&self, at: u64) -> Option<Last> {
        let a = &self.audio;
        let song = a.now_playing.as_ref()?;
        if song.narration.is_some() || !hosted::ours(&song.uri) {
            return None;
        }
        let sent = &self.v.sent;
        let own = sent.uri == a.context_uri && sent.context.starts_with(hosted::LIST);
        Some(Last {
            brought: self.brought(&song.uri),
            smart: self.keep_smart(&a.context_uri),
            at,
            song: song.clone(),
            context: a.context_uri.clone(),
            label: a.context_label.clone(),
            list: if own { sent.context.clone() } else { String::new() },
            device: self.here_id().to_owned(),
            index: a.context_index,
            position_ms: a.position_ms,
            duration_ms: a.duration_ms,
            next: a
                .upcoming
                .iter()
                .filter(|u| u.track.narration.is_none())
                .map(|u| match u.source {
                    UpcomingSource::UserQueue(i) => (0, i, u.track.clone()),
                    UpcomingSource::Context(i) => (1, i, u.track.clone()),
                    UpcomingSource::Autoplay(i) => (2, i, u.track.clone()),
                })
                .collect(),
        })
    }
    /// Whether a song plays that its list does not have. To go on with it the
    /// player needs the songs themselves, not the address of the list.
    pub fn brought(&self, uri: &str) -> bool {
        let last = &self.v.last.last;
        let told = self.v.connect.cluster.as_ref().map(|c| &c.player.track).is_some_and(|t| {
            t.uri == uri && t.metadata.get("provider").is_some_and(|p| p == flywave_core::smart::RECOMMENDED)
        });
        told || self.recommended(uri) || last.brought && last.song.uri == uri
    }
    /// Writes it when it changed, or now if the app may be closing.
    pub fn keep_last(&mut self, now: bool) {
        // Still the one from before: its time must stay the old one.
        let untouched = !self.v.started && !self.v.last.added;
        if cfg!(test) || self.v.parked.is_some() && untouched {
            return;
        }
        let playing = self.audio.is_playing();
        let Some(uri) = self.audio.now_playing.as_ref().map(|t| &t.uri) else {
            return;
        };
        let same = self.v.last.written.as_ref().is_some_and(|(at, song, was)| {
            song == uri && *was == playing && (!playing || at.elapsed() < EVERY)
        });
        if same && !now {
            return;
        }
        let uri = uri.clone();
        if let Some(last) = self.remember(now_ms()) {
            let _ = user_data::save_settings(&last_path(), &last);
            self.v.last.last = last;
        }
        self.v.last.written = Some((Instant::now(), uri, playing));
    }
    pub fn recall_saved(&mut self) {
        if cfg!(test) || !self.hosted() {
            return;
        }
        if let Some(last) = user_data::load_settings(&last_path()) {
            self.recall(last);
        }
    }
    /// Shows it paused. It goes to Soloist when the listener presses play.
    pub fn recall(&mut self, last: Last) {
        self.v.last.last = last.clone();
        if self.may_recall() && hosted::ours(&last.song.uri) {
            self.show_last(last);
        }
    }
    /// Plays the last song when there is nothing else to go on with, as when
    /// another device took its place for a moment. `false` when there is none.
    pub fn play_last(&mut self) -> bool {
        let mut last = self.v.last.last.clone();
        if !self.hosted() || !hosted::ours(&last.song.uri) {
            return false;
        }
        last.position_ms = place_to_resume(last.position_ms, last.duration_ms);
        self.show_last(last);
        self.v.parked.is_some() && self.toggle_waiting()
    }
    fn show_last(&mut self, last: Last) {
        self.recall_smart(&last);
        let next = last.next.into_iter().map(|(kind, i, track)| UpcomingItem {
            source: match kind {
                0 => UpcomingSource::UserQueue(i),
                1 => UpcomingSource::Context(i),
                _ => UpcomingSource::Autoplay(i),
            },
            track,
        });
        self.park_last(PlayerState {
            now_playing: Some(last.song),
            context_uri: last.context,
            context_label: last.label,
            context_index: last.index,
            position_ms: last.position_ms,
            duration_ms: last.duration_ms,
            upcoming: Arc::new(next.collect()),
            shuffle: self.prefs.shuffle,
            repeat: repeat_named(&self.prefs.repeat),
            volume: self.prefs.volume,
            ..Default::default()
        });
    }
    /// This computer among the devices, also before Soloist is ready.
    pub fn here_id(&self) -> &str {
        match self.v.soloist.device_id.as_str() {
            "" => &self.v.last.last.device,
            id => id,
        }
    }
    /// Nothing was chosen yet, and there is a player to go on with.
    fn may_recall(&self) -> bool {
        self.hosted()
            && self.extra.player_settled
            && !self.v.started
            && !self.v.last.added
            && self.v.starting.is_none()
            && self.remote_target().is_none()
    }
    /// Queues a song after the one from before, which Soloist does not have yet.
    /// `false` when there is none.
    pub fn queue_waiting(&mut self, song: &Track, first: bool) -> bool {
        let Some(p) = self.v.parked.as_mut().filter(|_| !self.v.started) else {
            return false;
        };
        let next = Arc::make_mut(&mut Arc::make_mut(&mut p.shown).upcoming);
        queue_song(&mut self.v.queued, next, song, first);
        self.v.last.added = true;
        true
    }
    /// Its queue changed, so it is written down as it is now.
    pub fn queue_kept(&mut self) {
        self.v.last.added = true;
    }
    fn park_last(&mut self, mut shown: PlayerState) {
        let (queued, next) = queue_first(&shown.upcoming);
        (self.v.queued, shown.upcoming) = (queued, Arc::new(next));
        self.audio = Arc::new(shown.clone());
        if let Some((track, command)) = self.resume_command(0) {
            self.park(track, command, &shown);
        }
        self.v.modes = None;
        // Spotify does not know the order chosen here, so it takes the whole
        // list. Liked Songs always load when the app opens.
        let list = self.audio.context_uri.clone();
        // The one that is shuffled is there to show when shuffle is turned off.
        let shuffled = shown.shuffle && (list.starts_with("spotify:playlist:") || list.starts_with("spotify:album:"));
        if list != LIKED && list != flywave_core::dj::URI && (self.needs_list(&list) || shuffled) {
            self.ensure(&Route::item(&list));
        }
    }
    /// Play or pause while its list is still on its way. `false` when it is not.
    pub fn wait_for_list(&mut self) -> bool {
        let coming = self.v.parked.as_ref().filter(|_| !self.v.started).is_some_and(|p| {
            let list = &p.shown.context_uri;
            self.needs_list(list) && self.loading.contains_key(&Route::item(list))
        });
        if coming {
            let hold = self.v.last.hold.is_none();
            self.v.last.hold = hold.then(Instant::now);
            if let Some(p) = self.v.parked.as_mut() {
                Arc::make_mut(&mut p.shown).audio_loading = hold;
            }
        }
        coming
    }
    /// Plays it as soon as the list is there, or without it after a while.
    pub fn list_came(&mut self) {
        let Some(since) = self.v.last.hold else {
            return;
        };
        let Some(p) = self.v.parked.as_mut().filter(|_| !self.v.started) else {
            self.v.last.hold = None;
            return;
        };
        let coming = self.loading.contains_key(&Route::item(&p.shown.context_uri));
        if !coming || since.elapsed() > LIST_WAIT {
            Arc::make_mut(&mut p.shown).audio_loading = false;
            self.v.last.hold = None;
            self.unpark();
        }
    }
    /// Whether the servers know of something heard on another device since.
    pub fn newer_elsewhere(&self) -> bool {
        let connect = &self.v.connect;
        let Some(cluster) = connect.cluster.as_ref() else {
            return false;
        };
        let (player, last) = (&cluster.player, &self.v.last.last);
        // The file knows better what was heard here, and up to which second.
        let file_knows = cluster.active_device_id == self.here_id()
            || player.timestamp_ms.max(0) as u64 <= last.at + NEWER_MS
            || player.track.uri == last.song.uri
                && player.position_ms.max(0) as u64 <= last.position_ms;
        self.may_recall()
            && connect.connected
            && !hosted::elsewhere(connect, self.here_id())
            && hosted::ours(&player.track.uri)
            && !hosted::narration(&player.track.metadata, &player.track.uri)
            && (self.v.parked.is_none() || !file_knows)
    }
    /// Shows that instead, once its name is there.
    pub fn recall_newer(&mut self) {
        let Some(mut cluster) = self.v.connect.cluster.clone() else {
            return;
        };
        let known = self.v.remote_tracks.contains_key(&cluster.player.track.uri);
        if !known || !self.v.connect_fetching.is_empty() {
            return;
        }
        let last = &self.v.last.last;
        if !last.list.is_empty() && cluster.player.context_uri == last.list {
            self.v.sent = hosted::Sent {
                context: last.list.clone(),
                uri: last.context.clone(),
                label: last.label.clone(),
                ..Default::default()
            };
        }
        // It is not on that device any more, nor does it go on by itself.
        cluster.active_device_id.clear();
        let place = cluster.player.position_ms.max(0) as u64;
        let mut shown = self.build_remote_state(&cluster, &self.local, now_ms());
        shown.position_ms = place.min(shown.duration_ms);
        if shown.context_label == tr("Connect") {
            shown.context_label.clear();
        }
        self.park_last(shown);
        if let Some(last) = self.remember(cluster.player.timestamp_ms.max(0) as u64) {
            if !cfg!(test) {
                let _ = user_data::save_settings(&last_path(), &last);
            }
            self.v.last.last = last;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_goes_on_unless_it_was_over() {
        assert_eq!(place_to_resume(61_000, 180_000), 61_000);
        assert_eq!(place_to_resume(170_000, 180_000), 0);
        assert_eq!(place_to_resume(61_000, 0), 61_000, "its length is not known");
    }
    #[test]
    fn songs_are_queued_while_the_last_one_waits() {
        let song = |name: &str| Track { uri: format!("spotify:track:{name}"), ..Default::default() };
        let item = |name: &str, source| UpcomingItem { source, track: song(name) };
        use UpcomingSource as S;
        let saved = [item("a", S::Context(0)), item("q", S::UserQueue(1)), item("b", S::Autoplay(2))];
        let (mut queued, mut next) = queue_first(&saved);
        let names = |queued: &[Track], next: &[UpcomingItem]| {
            let name = |t: &Track| t.uri.rsplit(':').next().unwrap().to_owned();
            let both: [Vec<_>; 2] = [queued.iter().map(name).collect(), next.iter().map(|u| name(&u.track)).collect()];
            both.map(|v| v.concat())
        };
        assert_eq!(names(&queued, &next), ["q", "qab"]);
        queue_song(&mut queued, &mut next, &song("x"), false);
        assert_eq!(names(&queued, &next), ["qx", "qxab"], "after the others");
        queue_song(&mut queued, &mut next, &song("y"), true);
        assert_eq!(names(&queued, &next), ["yqx", "yqxab"], "it plays next");
        let own = next.iter().take_while(|u| matches!(u.source, S::UserQueue(_))).count();
        assert_eq!(own, queued.len(), "shown apart from the list");
    }
}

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
}

/// What is known of the file, and what was written last.
#[derive(Default)]
pub struct Kept {
    last: Last,
    written: Option<(Instant, String, bool)>,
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
    /// Writes it when it changed, or now if the app may be closing.
    pub fn keep_last(&mut self, now: bool) {
        // Still the one from before: its time must stay the old one.
        if cfg!(test) || self.v.parked.is_some() && !self.v.started {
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
        if !self.may_recall() || !hosted::ours(&last.song.uri) {
            return;
        }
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
            && self.v.starting.is_none()
            && self.remote_target().is_none()
    }
    fn park_last(&mut self, shown: PlayerState) {
        self.audio = Arc::new(shown.clone());
        if let Some((track, command)) = self.resume_command(0) {
            self.park(track, command, &shown);
        }
        self.v.modes = None;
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
                songs: Vec::new(),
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

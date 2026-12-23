//! Plays on this computer through Soloist. Fly Wave already shows and controls
//! other Connect devices; here Soloist is one of them that counts as "this
//! computer", so only starting playback needs its own path.
use super::*;
use flywave_core::dj;
use flywave_player::RouteState;
use serde_json::{json, Value};

/// Names the app's own lists (search results, sorted playlists) for Soloist.
const LIST: &str = "spotify:flywave:list";
/// Names what the DJ says here itself. Not the DJ's own address: this computer
/// would tell Spotify that it plays, and Soloist would stop.
pub const VOICE: &str = "rustify:dj-voice";
/// Spotify takes long lists slowly; this many songs go: the ones around the
/// chosen one or, in shuffle, some from the whole list. Of those, some follow
/// the chosen one, for when shuffle is turned off.
const LIST_LIMIT: usize = 400;
const LIST_BEFORE: usize = 50;
const LIST_AFTER: usize = 100;
/// Soloist takes about this long to start something else.
const REQUEST_END_MS: u64 = 350;

/// What was last sent to Soloist, to show its state under the name it has here.
#[derive(Clone, Debug, Default)]
pub struct Sent {
    pub context: String,
    pub uri: String,
    pub label: String,
    /// The names of the songs in a list of the app's own, in order.
    pub songs: Vec<String>,
}

/// Shuffle and repeat as the listener wants them in Soloist, until the servers
/// say the same: shown at once, and asked for again if a new song lost them.
#[derive(Clone, Copy, Debug)]
pub struct Modes {
    pub shuffle: bool,
    pub repeat: RepeatMode,
    since: Instant,
    asked: Option<Instant>,
}

#[derive(Debug, PartialEq)]
enum Step {
    Wait,
    Ask,
    Done,
}

impl Modes {
    fn new(shuffle: bool, repeat: RepeatMode) -> Self {
        Self { shuffle, repeat, since: Instant::now(), asked: None }
    }
    fn step(&self, seen: (bool, RepeatMode), now: Instant) -> Step {
        let past = |t: Instant, ms| now.saturating_duration_since(t) >= Duration::from_millis(ms);
        let same = seen == (self.shuffle, self.repeat);
        // The servers' word can be older than the last press.
        if past(self.since, if same { 1500 } else { 5000 }) {
            Step::Done
        } else if !same && self.asked.is_none_or(|t| past(t, 1000)) {
            Step::Ask
        } else {
            Step::Wait
        }
    }
}

/// Where a request to the DJ is, to tell when its last song is over.
#[derive(Clone, Copy, Default)]
struct Spot {
    /// The last song of the request, or one queued after it.
    last: bool,
    /// The first song of the request.
    first: bool,
    /// Another song of the request.
    inside: bool,
    /// Songs the listener queued still wait.
    queued: bool,
    playing: bool,
    position_ms: u64,
    duration_ms: u64,
}

/// Whether the request is over. `before` is the previous spot, if that was at
/// the end of the request: playing or not, and the position.
fn request_over(before: Option<(bool, u64)>, now: Spot) -> bool {
    if now.queued {
        return false;
    }
    if now.last {
        let ending = now.playing
            && now.duration_ms > 0
            && now.position_ms + REQUEST_END_MS >= now.duration_ms;
        let stopped = !now.playing
            && now.position_ms < 1000
            && before.is_some_and(|(playing, at)| playing && at > 2000);
        return ending || stopped;
    }
    // It began again, or something that nobody asked for plays.
    before.is_some() && (now.first || !now.inside)
}

/// A song on its way to Soloist: shown as loading until Spotify confirms it.
#[derive(Clone)]
pub struct Starting {
    pub track: Track,
    pub at: Instant,
    /// Held until Soloist can take it.
    pub command: Option<Value>,
    /// Sent, and how many times.
    pub sent: Option<(Value, u8)>,
    /// When Soloist was asked to become the active device.
    pub woken: Option<Instant>,
}

pub struct Selection<'a> {
    pub label: &'a str,
    pub uri: &'a str,
    pub tracks: &'a [Track],
    pub index: usize,
    pub position_ms: u64,
}

/// Leaves shuffle and repeat to `Modes`. Forced on a song from here, Soloist
/// may say yes to changing them later and do nothing.
fn options(position_ms: u64) -> Value {
    json!({
        "initially_paused": false,
        "seek_to": position_ms,
        "player_options_override": {},
    })
}

/// The DJ's songs come in its order and once, as in its own programme. There
/// is nothing to press there that would change it.
fn dj_options(position_ms: u64) -> Value {
    let mut options = options(position_ms);
    options["player_options_override"] = json!({
        "shuffling_context": false,
        "repeating_context": false,
        "repeating_track": false,
    });
    options
}

/// Plays a playlist, album or show as Spotify has it, from one of its songs.
fn context_command(context: &str, from: Option<&str>, mut options: Value) -> Value {
    if let Some(uri) = from {
        options["skip_to"] = json!({ "track_uri": uri });
    }
    json!({
        "endpoint": "play",
        "context": { "uri": context, "url": format!("context://{context}") },
        "play_origin": { "feature_identifier": "flywave" },
        "options": options,
    })
}

/// The places of the songs to send from a list, in order and with `index`.
fn list_part(tracks: &[Track], index: usize, shuffle: bool) -> Vec<usize> {
    let ours = |i: &usize| tracks[*i].uri.starts_with("spotify:");
    if !shuffle {
        let first = index.saturating_sub(LIST_BEFORE);
        return (first..tracks.len()).take(LIST_LIMIT).filter(ours).collect();
    }
    // Soloist only shuffles what it gets. Its keys are new every time.
    use std::hash::BuildHasher;
    let chance = std::collections::hash_map::RandomState::new();
    let mut part: Vec<usize> = (0..tracks.len()).filter(ours).collect();
    let follows = |i| (index..index + LIST_AFTER).contains(&i);
    part.sort_by_cached_key(|&i| (!follows(i), chance.hash_one(i)));
    part.truncate(LIST_LIMIT);
    part.sort_unstable();
    part
}

/// Plays exactly these songs, in this order. `shuffle` only chooses them.
fn list_command(
    context: &str,
    tracks: &[Track],
    index: usize,
    shuffle: bool,
    mut options: Value,
) -> Value {
    let uid = |i: usize| format!("fw{i}");
    let songs: Vec<Value> = list_part(tracks, index, shuffle)
        .into_iter()
        .map(|i| json!({ "uri": tracks[i].uri, "uid": uid(i) }))
        .collect();
    // Files on this computer were left out, so the place in the list moved.
    let place = songs
        .iter()
        .position(|s| s["uid"] == uid(index))
        .unwrap_or(0);
    options["skip_to"] = json!({ "track_index": place, "track_uid": uid(index) });
    json!({
        "endpoint": "play",
        // No "url": Spotify would look the made-up address up.
        "context": { "uri": context, "pages": [{ "tracks": songs }] },
        "play_origin": { "feature_identifier": "flywave" },
        "options": options,
    })
}

/// Whether a context keeps its own order and name on Spotify's side.
fn known_context(uri: &str) -> bool {
    // The DJ's address stands for its own programme, not for the songs on
    // screen: those are its answer to a written request.
    uri != dj::URI
        && matches!(uri.split(':').nth(1), Some("playlist" | "album" | "show"))
        && uri.starts_with("spotify:")
}

pub fn narration(metadata: &HashMap<String, String>, uri: &str) -> bool {
    uri.starts_with("spotify:media:") || metadata.get("is_narration").is_some_and(|v| v == "true")
}

impl Desk {
    /// Whether this computer plays through Soloist instead of on its own.
    pub fn hosted(&self) -> bool {
        soloist::SUPPORTED && self.extra.soloist == Some(true)
    }
    pub fn soloist_config(extra: &Extras, prefs: &Preferences, volume: f32) -> soloist::Config {
        soloist::Config {
            on: extra.soloist == Some(true),
            quality: extra.audio_quality,
            lossless: extra.lossless,
            normalize: extra.normalize,
            cache_mb: prefs.audio_cache_limit_mb,
            output: extra.output.clone(),
            volume,
        }
    }
    /// Whether Soloist is the device playing now.
    pub fn playing_here(&self) -> bool {
        self.hosted()
            && !self.v.soloist.device_id.is_empty()
            && self.remote_target() == Some(self.v.soloist.device_id.as_str())
    }
    /// Whether the volume is this computer's. Both of its players keep the
    /// same level, so it can be set before anything plays.
    pub fn volume_here(&self) -> bool {
        self.remote_target().is_none() || self.playing_here()
    }
    fn soloist_ready(&self) -> bool {
        self.v.soloist.state == soloist::State::Ready && self.v.connect.connected
    }
    pub fn set_soloist(&mut self, on: bool) {
        self.pause_active();
        self.v.starting = None;
        self.extra.soloist = Some(on);
        if on {
            self.extra.no_connect = false;
        }
        connect::hide(self.hosted());
        // Registers again, so the other Spotify apps list one device, not two.
        self.connect.enable(!self.extra.no_connect);
        self.soloist
            .configure(Self::soloist_config(&self.extra, &self.prefs, self.local.volume));
        self.save();
    }
    /// Applies a new output or quality. Soloist reads both when it starts, so
    /// what plays continues in the new process from the same place.
    pub fn refresh_soloist(&mut self) {
        if self.hosted() {
            let config = Self::soloist_config(&self.extra, &self.prefs, self.local.volume);
            self.restart_soloist(|s| s.configure(config));
        }
    }
    pub fn clear_cache(&mut self) {
        self.jobs.cache(true, self.hosted());
        if self.hosted() {
            self.restart_soloist(|s| s.clear_cache());
        }
    }
    fn restart_soloist(&mut self, order: impl FnOnce(&soloist::Soloist)) {
        let again = (self.playing_here() && self.audio.is_playing())
            .then(|| self.resume_command(0))
            .flatten();
        order(&self.soloist);
        if let Some((track, command)) = again {
            self.v.starting = Some(Starting {
                track,
                at: Instant::now(),
                command: Some(command),
                sent: None,
                woken: None,
            });
            // Not this process: it is about to stop.
            self.v.soloist.state = soloist::State::Starting;
            self.v.soloist_hold = Some(Instant::now());
        }
    }
    /// Returns whether the clipboard had a key.
    pub fn paste_soloist_key(&mut self, ctx: &mut Context) -> bool {
        let text = arboard::Clipboard::new()
            .and_then(|mut c| c.get_text())
            .unwrap_or_default();
        if let Some(key) = soloist::plausible_key(&text) {
            self.soloist.set_key(key.to_owned());
            if let Ok(mut clipboard) = arboard::Clipboard::new() {
                let _ = clipboard.clear();
            }
            ctx.toast(Some(Icon::Check), tr("Key saved. Starting the player…"));
            true
        } else {
            ctx.toast(
                Some(Icon::Warning),
                tr("The clipboard has no Soloist key. Copy it from Spotify’s page and try again."),
            );
            false
        }
    }

    /// The address of a context whose songs Spotify can list by itself, when
    /// that gives the same songs in the same order as the screen.
    fn own_context(&self, uri: &str, count: usize) -> Option<String> {
        let sort = self.playlist_sort_for(uri, uri == LIKED);
        if uri == LIKED {
            return (sort == PlaylistSortSetting::new(PlaylistSort::Added)
                && !self.jobs.user.is_empty())
            .then(|| format!("spotify:user:{}:collection", self.jobs.user));
        }
        if !known_context(uri) || sort != PlaylistSortSetting::default() {
            return None;
        }
        let whole = match self.pages.get(&Route::item(uri)).map(AsRef::as_ref) {
            Some(Page::List(l)) => l.tracks.len() == count,
            Some(Page::Album(a)) => a.tracks.len() == count,
            _ => true,
        };
        whole.then(|| uri.to_owned())
    }

    /// Starts a selection through Soloist. `false` leaves it to the local
    /// engine: without Soloist, and for files on this computer.
    pub fn play_hosted(&mut self, s: Selection) -> bool {
        let Some((track, command)) = self.selection_command(&s) else {
            return false;
        };
        self.send_hosted(track, command);
        true
    }
    fn selection_command(&mut self, s: &Selection) -> Option<(Track, Value)> {
        let track = s.tracks.get(s.index)?;
        if !self.hosted() || !track.uri.starts_with("spotify:") {
            return None;
        }
        let (shuffle, repeat) = (self.audio.shuffle, self.audio.repeat);
        let modes = (s.uri != dj::URI).then(|| Modes::new(shuffle, repeat));
        let options = match modes {
            Some(_) => options(s.position_ms),
            None => dj_options(s.position_ms),
        };
        let mut songs = Vec::new();
        let (context, command) = if s.tracks.len() == 1 && s.uri == track.uri {
            (
                track.uri.clone(),
                context_command(&track.uri, None, options),
            )
        } else if let Some(context) = self.own_context(s.uri, s.tracks.len()) {
            let command = context_command(&context, Some(&track.uri), options);
            (context, command)
        } else {
            self.v.sent_serial += 1;
            let context = format!("{LIST}{}", self.v.sent_serial);
            let command = list_command(&context, s.tracks, s.index, modes.is_some() && shuffle, options);
            songs = command["context"]["pages"][0]["tracks"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|t| t["uid"].as_str().map(str::to_owned))
                .collect();
            (context, command)
        };
        self.v.sent = Sent {
            context,
            uri: s.uri.to_owned(),
            label: s.label.to_owned(),
            songs,
        };
        self.v.modes = modes;
        Some((track.clone(), command))
    }
    fn send_hosted(&mut self, track: Track, command: Value) {
        // The DJ's last words end by themselves while Soloist gets ready.
        let l = &self.local;
        let words = l.context_uri == VOICE && l.position_ms + 600 >= l.duration_ms;
        if (l.is_playing() || l.audio_loading) && !words {
            self.player.send(PlayerCommand::SetPaused(true));
        }
        self.v.starting = Some(Starting {
            track,
            at: Instant::now(),
            command: Some(command),
            sent: None,
            woken: None,
        });
        self.v.soloist_notice = !self.flush_hosted();
    }
    /// Sends what waits for Soloist. Returns whether nothing waits any more.
    fn flush_hosted(&mut self) -> bool {
        if !self.soloist_ready() {
            return self.v.starting.as_ref().is_none_or(|s| s.command.is_none());
        }
        let id = self.v.soloist.device_id.clone();
        if let Some(start) = self.v.starting.as_mut() {
            // Spotify's servers can take many seconds to list a Soloist that has
            // only just signed in. It becomes the active device by itself, and
            // from then on they know it.
            if start.command.is_some() && !self.v.soloist.active {
                let woken = *start.woken.get_or_insert_with(|| {
                    self.soloist.activate();
                    Instant::now()
                });
                if woken.elapsed() < Duration::from_secs(3) {
                    return true;
                }
            }
            if let Some(command) = start.command.take() {
                start.at = Instant::now();
                start.sent = Some((command.clone(), 1));
                self.connect.play(&id, command);
            }
        }
        true
    }
    /// The current song, or one further on in the queue, as a new selection.
    fn resume_command(&mut self, ahead: usize) -> Option<(Track, Value)> {
        let a = self.audio.clone();
        let now = a.now_playing.as_ref()?;
        if a.context_uri == dj::URI && ahead == 0 && now.narration.is_some() {
            return Some(self.dj_command());
        }
        let tracks: Vec<Track> = std::iter::once(now)
            .chain(a.upcoming.iter().map(|u| &u.track))
            .filter(|t| t.narration.is_none())
            .cloned()
            .collect();
        let index = ahead.min(tracks.len().checked_sub(1)?);
        let position_ms = if ahead == 0 { a.position_ms } else { 0 };
        if known_context(&a.context_uri) || a.context_uri == LIKED {
            // Only the song and the address matter: Spotify has the rest.
            let one = tracks[index].clone();
            let count = match self
                .pages
                .get(&Route::item(&a.context_uri))
                .map(AsRef::as_ref)
            {
                Some(Page::List(l)) => l.tracks.len(),
                Some(Page::Album(l)) => l.tracks.len(),
                _ => 0,
            };
            if one.uri.starts_with("spotify:") {
                if let Some(context) = self.own_context(&a.context_uri, count) {
                    let command = context_command(
                        &context,
                        Some(&one.uri),
                        options(position_ms),
                    );
                    self.v.sent = Sent {
                        context,
                        uri: a.context_uri.clone(),
                        label: a.context_label.clone(),
                        songs: Vec::new(),
                    };
                    self.v.modes = Some(Modes::new(a.shuffle, a.repeat));
                    return Some((one, command));
                }
            }
        }
        self.selection_command(&Selection {
            label: &a.context_label,
            uri: &a.context_uri,
            tracks: &tracks,
            index,
            position_ms,
        })
    }
    /// Plays what is on screen but not in Soloist yet. `false` when that is not the case.
    pub fn resume_hosted(&mut self, ahead: usize) -> bool {
        if !self.hosted() || self.remote_target().is_some() {
            return false;
        }
        let Some((track, command)) = self.resume_command(ahead) else {
            return false;
        };
        self.v.started = true;
        self.send_hosted(track, command);
        true
    }

    /// Shuffle and repeat in Soloist, also for a song on its way there.
    /// `false` when the listener controls something else.
    pub fn set_modes_hosted(&mut self, shuffle: bool, repeat: RepeatMode) -> bool {
        if !self.hosted() || !(self.v.starting.is_some() || self.playing_here()) {
            return false;
        }
        self.v.modes = Some(Modes::new(shuffle, repeat));
        // What is on its way shows these.
        let shown = Arc::make_mut(&mut self.audio);
        (shown.shuffle, shown.repeat) = (shuffle, repeat);
        self.modes_tick();
        true
    }
    fn modes_tick(&mut self) {
        let Some(modes) = self.v.modes.as_mut() else {
            return;
        };
        if self.v.starting.is_some() {
            modes.since = Instant::now();
            return;
        }
        let modes = *modes;
        let player = self.v.connect.cluster.as_ref().map(|c| &c.player);
        let Some(player) = player.filter(|_| self.playing_here()) else {
            if modes.since.elapsed() > Duration::from_secs(5) {
                self.v.modes = None;
            }
            return;
        };
        let seen = (player.shuffle, player.repeat());
        match modes.step(seen, Instant::now()) {
            Step::Wait => {}
            Step::Done => self.v.modes = None,
            Step::Ask => {
                self.v.modes = Some(Modes { asked: Some(Instant::now()), ..modes });
                let id = &self.v.soloist.device_id;
                if seen.0 != modes.shuffle {
                    self.connect.set_shuffle(id, modes.shuffle);
                }
                if seen.1 != modes.repeat {
                    let (track, context) = (RepeatMode::Track, RepeatMode::Context);
                    self.connect
                        .set_repeat(id, modes.repeat == track, modes.repeat == context);
                }
            }
        }
    }

    fn dj_command(&mut self) -> (Track, Value) {
        self.v.sent = Sent {
            context: dj::URI.into(),
            uri: dj::URI.into(),
            label: tr("Spotify DJ").into(),
            songs: Vec::new(),
        };
        self.v.modes = None;
        let command = context_command(dj::URI, None, dj_options(0));
        (self.dj_track(), command)
    }
    fn dj_track(&self) -> Track {
        Track {
            uri: "spotify:media:dj".into(),
            title: tr("Spotify DJ").into(),
            artist_names: self.dj_name().to_owned(),
            playable: true,
            narration: Some(dj::Clip::from_mp3(Vec::new(), String::new())),
            ..Default::default()
        }
    }
    /// The DJ's name for this account, as Spotify gives it: it depends on the
    /// listener's language and region.
    pub fn dj_name(&self) -> &str {
        if self.extra.dj_name.is_empty() {
            "DJ"
        } else {
            &self.extra.dj_name
        }
    }
    /// Plays the DJ's programme as Soloist has it, from the top: for when the
    /// app could not get a set itself.
    pub fn dj_hosted_programme(&mut self) {
        self.v.started = true;
        self.v.pending_play = None;
        let (track, command) = self.dj_command();
        self.send_hosted(track, command);
    }
    /// Plays the songs the DJ chose, for a written request or a set of its own.
    pub fn dj_hosted_request(&mut self, tracks: &[Track]) {
        let songs: Vec<Track> = tracks
            .iter()
            .filter(|t| t.narration.is_none())
            .cloned()
            .collect();
        self.v.started = true;
        self.play_hosted(Selection {
            label: tr("Spotify DJ"),
            uri: dj::URI,
            tracks: &songs,
            index: 0,
            position_ms: 0,
        });
    }
    /// Whether songs of the DJ sent by the app play, not Soloist's programme.
    pub fn dj_hosted_list(&self) -> bool {
        self.v.sent.uri == dj::URI && self.v.sent.context != dj::URI
    }

    fn request_spot(&self) -> Option<Spot> {
        if !self.dj_hosted_list() || self.v.starting.is_some() || !self.playing_here() {
            return None;
        }
        let player = &self.v.connect.cluster.as_ref()?.player;
        if player.context_uri != self.v.sent.context {
            return None;
        }
        let songs = &self.v.sent.songs;
        let uid = &player.track.uid;
        let a = &self.audio;
        Some(Spot {
            last: songs.last() == Some(uid)
                || player.track.provider == "queue" && self.v.request_tail.is_some(),
            // Of two songs, the first one is also the previous one.
            first: songs.len() > 2 && songs.first() == Some(uid),
            inside: songs.contains(uid),
            queued: a
                .upcoming
                .iter()
                .any(|u| matches!(u.source, flywave_player::UpcomingSource::UserQueue(_))),
            playing: a.playing && !a.paused,
            position_ms: a.position_ms,
            duration_ms: a.duration_ms,
        })
    }
    /// After the last song of a request or a set, the DJ goes on with the next
    /// set: other music, and its voice. Does not need the window, which can be
    /// hidden.
    pub fn dj_hosted_follow(&mut self) {
        if self.dj.waiting() || self.dj.introducing() {
            return; // Something else is about to play.
        }
        let Some(spot) = self.request_spot() else {
            self.v.request_tail = None;
            return;
        };
        if request_over(self.v.request_tail, spot) {
            self.v.request_tail = None;
            self.dj_follow(false);
        } else {
            self.v.request_tail = spot.last.then_some((spot.playing, spot.position_ms));
        }
    }
    /// Skipping the last song of a request also goes on with the programme.
    pub fn dj_hosted_skip(&mut self) -> bool {
        let last = self.request_spot().is_some_and(|s| s.last && !s.queued);
        if last && !self.dj.waiting() {
            self.v.request_tail = None;
            self.dj_follow(true);
        }
        last
    }
    /// Goes to a song in the queue. `false` when this is not possible here.
    pub fn play_upcoming_hosted(&mut self, position: usize) -> bool {
        if self.resume_hosted(position + 1) {
            return true;
        }
        if !self.playing_here() {
            return false;
        }
        use flywave_player::UpcomingSource as S;
        let index = match self.audio.upcoming.get(position).map(|u| &u.source) {
            Some(S::Context(i) | S::UserQueue(i) | S::Autoplay(i)) => *i,
            None => return true,
        };
        let next = self
            .v
            .connect
            .cluster
            .as_ref()
            .and_then(|c| c.player.next.get(index).cloned());
        if let Some(next) = next {
            let id = self.v.soloist.device_id.clone();
            self.connect.skip_to(&id, &next.uri, &next.uid);
        }
        true
    }

    /// Makes Soloist "this computer" in the device list, in place of the
    /// app's own entry, which other apps do not see either.
    pub fn claim_devices(&self, state: &mut connect::ConnectState) {
        let here = &self.v.soloist.device_id;
        if !self.hosted() || here.is_empty() {
            return;
        }
        if let Some(cluster) = state.cluster.as_mut() {
            let local = std::mem::replace(&mut state.local_id, here.clone());
            let active = cluster.active_device_id.clone();
            cluster.devices.retain(|d| d.id != local || d.id == active);
            for device in &mut cluster.devices {
                device.is_self = device.id == *here;
            }
        }
    }

    /// `ctx` is missing while the window is hidden; messages wait for it.
    pub fn hosted_tick(&mut self, mut ctx: Option<&mut Context>) {
        let status = self.soloist.status();
        // The old process can still answer for a moment after a restart was asked.
        let held = self.v.soloist_hold.is_some_and(|t| {
            t.elapsed() < Duration::from_secs(2) && status.state == soloist::State::Ready
        });
        if !held {
            self.v.soloist_hold = None;
            if self.v.soloist.device_id != status.device_id {
                self.v.soloist = status;
                let mut state = self.connect.snapshot();
                self.claim_devices(&mut state);
                self.v.connect = state;
            } else {
                self.v.soloist = status;
            }
        }
        // Only while it plays, and in short pauses, so that nothing is watched
        // for no reason: looking through Windows' sounds takes a while.
        if matches!(
            self.v.soloist.sound,
            soloist::Sound::Playing | soloist::Sound::Loading
        ) {
            self.v.heard_at = Some(Instant::now());
        }
        let sounding = self.hosted()
            && self.v.soloist.sound != soloist::Sound::Idle
            // An equalizer in place stays, to be there when the song goes on.
            && (self.fx.state() == RouteState::Equalized
                || self.v.heard_at.is_some_and(|t| t.elapsed() < Duration::from_secs(20)));
        self.fx.set(
            self.v.soloist.pid.filter(|_| sounding),
            self.extra.eq_enabled,
        );
        // Until it is the active device, only the servers can make it play.
        let near = (self.hosted() && self.v.soloist.active).then(|| self.soloist.control());
        self.connect
            .set_near(near.map(|c| (self.v.soloist.device_id.as_str(), c)));
        if !self.hosted() {
            return;
        }
        if let Some(volume) = self.soloist.heard_volume() {
            self.player.set_volume(volume);
        }
        self.flush_hosted();
        if self.v.soloist.astray
            && self.v.soloist.state == soloist::State::Ready
            && self.v.starting.is_none()
        {
            self.v.soloist.astray = false;
            self.restart_soloist(|s| s.reopen());
        }
        // The phone brings its song along when it signs Soloist in. The app
        // opens quiet, so that the listener chooses.
        if self.v.soloist.active
            && !self.v.started
            && self.v.guide.pairing()
            && self.v.soloist_rested.is_none_or(|t| t.elapsed() > Duration::from_secs(2))
        {
            self.v.soloist_rested = Some(Instant::now());
            self.soloist.rest();
        }
        if let Some(ctx) = ctx.as_mut().filter(|_| self.v.soloist_notice) {
            self.v.soloist_notice = false;
            use soloist::State as S;
            if matches!(
                self.v.soloist.state,
                S::Ready | S::Starting | S::Downloading
            ) {
                let message = self.soloist_message();
                ctx.toast(Some(Icon::Info), message);
            } else if self.v.soloist.state == S::Offline {
                self.v.starting = None;
                let message = self.soloist_message();
                ctx.toast(Some(Icon::Wifi), message);
            } else {
                self.v.starting = None;
                self.open_guide();
            }
        }
        // Soloist plays but the servers' last word here is older: ask again.
        let known = self.v.connect.cluster.as_ref();
        let apart = self.v.soloist.active
            && self.v.connect.connected
            && known.is_some_and(|c| c.active_device_id != self.v.soloist.device_id);
        if !apart {
            self.v.soloist_apart = None;
        } else if self
            .v
            .soloist_apart
            .get_or_insert_with(Instant::now)
            .elapsed()
            > Duration::from_secs(2)
        {
            self.v.soloist_apart = Some(Instant::now());
            self.connect.refresh();
        }
        // Sends the song again when Soloist did not become the active device.
        let active = self.v.soloist.active;
        if let Some(start) = self.v.starting.as_mut().filter(|_| !active) {
            if let Some((command, times)) = start.sent.as_mut() {
                if *times < 5 && start.at.elapsed() > Duration::from_millis(1800) {
                    *times += 1;
                    start.at = Instant::now();
                    self.connect
                        .play(&self.v.soloist.device_id, command.clone());
                }
            }
        }
        let confirmed = self.v.starting.as_ref().is_some_and(|start| {
            let limit = if start.command.is_some() { 60 } else { 12 };
            if start.at.elapsed() > Duration::from_secs(limit) {
                return true;
            }
            let Some(cluster) = self.v.connect.cluster.as_ref() else {
                return false;
            };
            start.command.is_none()
                && active
                && cluster.active_device_id == self.v.soloist.device_id
                // The same song can still be the one of the list before.
                && (cluster.player.track.uri == start.track.uri
                    && (!self.v.sent.context.starts_with(LIST)
                        || cluster.player.context_uri == self.v.sent.context)
                    || cluster.player.context_uri == self.v.sent.context
                        && start.at.elapsed() > Duration::from_millis(1500))
        });
        if confirmed {
            self.v.starting = None;
        }
        self.modes_tick();
        // After the DJ's words the app's own player has nothing more to play.
        let l = &self.local;
        if l.context_uri == VOICE
            && (l.is_playing() || l.audio_loading)
            && l.now_playing.as_ref().is_some_and(|t| t.narration.is_none())
        {
            self.player.send(PlayerCommand::SetPaused(true));
        }
        if self.playing_here() && self.v.starting.is_none() {
            let name = self
                .audio
                .now_playing
                .as_ref()
                .filter(|t| t.narration.is_some())
                .map(|t| t.artist_names.clone())
                .filter(|n| !matches!(n.as_str(), "" | "DJ") && *n != self.extra.dj_name);
            if let Some(name) = name {
                self.extra.dj_name = name;
            }
        }
        if self.v.soloist.expires > 0 && self.v.soloist.days_left() < 7 && !self.v.soloist_warned {
            let Some(ctx) = ctx else { return };
            self.v.soloist_warned = true;
            ctx.toast(
                Some(Icon::Warning),
                tf(
                    "Spotify’s player needs an update within {days} days. Keep Fly Wave open and online.",
                    &[("days", &self.v.soloist.days_left().to_string())],
                ),
            );
        }
    }
    pub fn soloist_message(&self) -> &'static str {
        use soloist::State as S;
        match self.v.soloist.state {
            S::Off => tr("Off"),
            S::Downloading => tr("Downloading Spotify’s player…"),
            S::Starting => tr("Starting Spotify’s player…"),
            S::NeedsKey => tr("Spotify’s player needs your key. Add it in Settings."),
            S::BadKey => tr("Spotify didn’t accept the key. Create a new one and paste it in Settings."),
            S::Pairing => {
                tr("Open Spotify on your phone or computer, start a song and choose the device “Fly Wave”.")
            }
            S::Ready if !self.v.connect.connected => tr("Connecting to Spotify…"),
            S::Ready => tr("Ready to play on this computer"),
            S::NoDownload => tr("Couldn’t download Spotify’s player. Check your connection and try again."),
            S::Offline => tr("No internet connection. Fly Wave will try again on its own."),
            S::Failed => tr("Spotify’s player stopped working. Try again in Settings."),
        }
    }
    /// What to show while Soloist loads the chosen song.
    pub fn starting_state(&self, local: &PlayerState) -> Option<PlayerState> {
        let start = self.v.starting.as_ref().filter(|_| self.hosted());
        let mut s = PlayerState::default();
        if let Some(start) = start {
            s.now_playing = Some(start.track.clone());
            s.duration_ms = start.track.duration_ms;
            s.context_uri = self.v.sent.uri.clone();
            s.context_label = self.v.sent.label.clone();
        } else if self.dj.introducing()
            && (!self.dj.speaking() || local.context_uri != VOICE)
        {
            // Just before the DJ's words, and between them and the songs.
            s.now_playing = Some(self.dj_track());
            s.context_uri = dj::URI.into();
            s.context_label = tr("Spotify DJ").into();
        } else {
            return None;
        }
        s.context_revision = self.audio.context_revision;
        s.audio_loading = true;
        s.shuffle = self.audio.shuffle;
        s.repeat = self.audio.repeat;
        s.volume = local.volume;
        s.auto_advance = local.auto_advance;
        s.error_serial = local.error_serial;
        Some(s)
    }

    pub fn soloist_settings(&mut self, ui: &mut Ui) {
        if !soloist::SUPPORTED {
            return;
        }
        let on = self.hosted();
        let mut note = String::from(if on {
            self.soloist_message()
        } else {
            tr("For accounts where songs stay loading. Uses the player Spotify makes for other apps. Needs Premium and a free personal key.")
        });
        if on && self.v.soloist.expires > 0 {
            note.push('\n');
            note.push_str(&tf(
                "Soloist {version} · works for {days} more days and updates by itself",
                &[
                    ("version", &self.v.soloist.version),
                    ("days", &self.v.soloist.days_left().to_string()),
                ],
            ));
        }
        if self.switch_note(ui, tr("Play with Spotify’s player (Soloist)"), &note, on) {
            self.set_soloist(!on);
            if !on {
                self.open_guide();
            }
        }
        if !on {
            return;
        }
        use soloist::State as S;
        let state = self.v.soloist.state;
        if matches!(state, S::NeedsKey | S::BadKey) {
            para(ui, tr("1. Create your key on Spotify’s page.  2. Copy it.  3. Come back and press Paste key. It stays on this computer."));
            ui.horizontal(|ui| {
                if action(ui, tr("Get your key"), Icon::Link, false) {
                    ui.ctx
                        .host_commands
                        .push(rust_glass::context::HostCommand::OpenUrl(
                            soloist::KEY_PAGE.into(),
                        ));
                }
                if action(ui, tr("Paste key"), Icon::Plus, true) {
                    self.paste_soloist_key(ui.ctx);
                }
            });
        }
        if state == S::Pairing && action(ui, tr("Set it up step by step"), Icon::Phone, true) {
            self.open_guide();
        }
        if matches!(state, S::NoDownload | S::Failed)
            && action(ui, tr("Try again"), Icon::Repeat, false)
        {
            self.soloist.retry();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(uri: &str) -> Track {
        Track {
            uri: uri.into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_request_ends_after_its_last_song() {
        let last = Spot {
            last: true,
            inside: true,
            playing: true,
            position_ms: 60_000,
            duration_ms: 180_000,
            ..Default::default()
        };
        let tail = Some((true, 60_000));
        assert!(!request_over(tail, last));
        // At its end, or already stopped by Soloist.
        assert!(request_over(tail, Spot { position_ms: 179_700, ..last }));
        let stopped = Spot { playing: false, position_ms: 0, ..last };
        assert!(request_over(tail, stopped));
        // Paused by the listener, also after going back to its start.
        assert!(!request_over(tail, Spot { playing: false, ..last }));
        assert!(!request_over(Some((false, 0)), stopped));
        // The list began again, or something else came after it.
        let other = Spot { last: false, ..last };
        assert!(request_over(tail, Spot { first: true, ..other }));
        assert!(request_over(tail, Spot { inside: false, ..other }));
        // Back to the previous song, or anywhere before the end.
        assert!(!request_over(tail, other));
        assert!(!request_over(None, Spot { first: true, ..other }));
        // What the listener queued plays first.
        assert!(!request_over(tail, Spot { queued: true, position_ms: 179_900, ..last }));
    }

    #[test]
    fn a_playlist_starts_from_the_chosen_song() {
        let c = context_command(
            "spotify:playlist:a",
            Some("spotify:track:b"),
            options(1200),
        );
        assert_eq!(c["context"]["uri"], "spotify:playlist:a");
        assert_eq!(c["options"]["skip_to"]["track_uri"], "spotify:track:b");
        assert_eq!(c["options"]["seek_to"], 1200);
        // Forced here, the buttons would not change them later.
        assert_eq!(c["options"]["player_options_override"], json!({}));
        let dj = &dj_options(0)["player_options_override"];
        assert!(dj["shuffling_context"] == false && dj["repeating_context"] == false);
    }

    #[test]
    fn own_lists_leave_out_local_files_and_keep_the_place() {
        let tracks = [
            song("rustify:local:x"),
            song("spotify:track:a"),
            song("spotify:track:a"),
            song("spotify:track:c"),
        ];
        let c = list_command(
            "spotify:flywave:list1",
            &tracks,
            2,
            false,
            options(0),
        );
        let sent = c["context"]["pages"][0]["tracks"].as_array().unwrap();
        assert_eq!(sent.len(), 3);
        assert_eq!(c["options"]["skip_to"]["track_index"], 1);
        assert_eq!(c["options"]["skip_to"]["track_uid"], sent[1]["uid"]);
        assert!(c["context"]["url"].is_null());
    }

    #[test]
    fn long_lists_are_sent_around_the_chosen_song() {
        let tracks: Vec<Track> = (0..3000)
            .map(|i| song(&format!("spotify:track:{i}")))
            .collect();
        let c = list_command("x", &tracks, 2000, false, options(0));
        let sent = c["context"]["pages"][0]["tracks"].as_array().unwrap();
        assert_eq!(sent.len(), LIST_LIMIT);
        let place = c["options"]["skip_to"]["track_index"].as_u64().unwrap() as usize;
        assert_eq!(sent[place]["uri"], "spotify:track:2000");
    }

    #[test]
    fn a_pressed_button_waits_for_the_servers() {
        let (on, off) = ((true, RepeatMode::Off), (false, RepeatMode::Off));
        let mut m = Modes::new(true, RepeatMode::Off);
        let at = |ms| m.since + Duration::from_millis(ms);
        let (now, soon, later, end) = (at(0), at(900), at(1600), at(5000));
        assert_eq!(m.step(off, now), Step::Ask);
        assert_eq!(m.step(on, now), Step::Wait, "their word can be an old one");
        assert_eq!(m.step(on, later), Step::Done);
        m.asked = Some(now);
        assert_eq!(m.step(off, soon), Step::Wait);
        assert_eq!(m.step(off, later), Step::Ask, "a new song lost it");
        assert_eq!(m.step(off, end), Step::Done, "it cannot be");
        assert_eq!(m.step((true, RepeatMode::Track), later), Step::Ask);
    }

    #[test]
    fn shuffle_takes_songs_from_the_whole_list() {
        let mut tracks: Vec<Track> = (0..3000)
            .map(|i| song(&format!("spotify:track:{i}")))
            .collect();
        tracks[7] = song("rustify:local:x");
        let send = |index| {
            let c = list_command("x", &tracks, index, true, options(0));
            let sent = c["context"]["pages"][0]["tracks"].as_array().unwrap().clone();
            let place = c["options"]["skip_to"]["track_index"].as_u64().unwrap() as usize;
            assert_eq!(sent[place]["uri"], format!("spotify:track:{index}"));
            assert_eq!(c["options"]["skip_to"]["track_uid"], sent[place]["uid"]);
            sent.iter()
                .map(|s| s["uri"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        for index in [0, 1500, 2999] {
            let sent = send(index);
            let place = |s: &String| s.rsplit(':').next().unwrap().parse::<usize>().unwrap();
            let different: std::collections::HashSet<_> = sent.iter().collect();
            assert_eq!(different.len(), LIST_LIMIT, "no song twice");
            // Without shuffle the next ones are those on screen.
            for next in (index..3000).take(LIST_AFTER).filter(|&i| i != 7) {
                assert!(different.contains(&format!("spotify:track:{next}")));
            }
            assert!(sent.iter().all(|s| s.starts_with("spotify:")));
            for third in 0..3 {
                let n = sent.iter().filter(|s| place(s) / 1000 == third).count();
                assert!(n > 60, "{n} songs from part {third} of the list");
            }
        }
        assert_ne!(send(0), send(0), "other songs each time");
        // A list that fits goes whole, also from its last song.
        let all = list_part(&tracks[100..500], 399, true);
        assert_eq!(all, (0..400).collect::<Vec<_>>());
    }

    #[test]
    fn only_contexts_spotify_can_list_keep_their_address() {
        assert!(known_context("spotify:album:a") && known_context("spotify:playlist:a"));
        assert!(!known_context("spotify:search:a") && !known_context("rustify:files"));
        assert!(!known_context("spotify:artist:a"));
        // It once played its own programme instead of the requested songs.
        assert!(!known_context(dj::URI));
    }
}

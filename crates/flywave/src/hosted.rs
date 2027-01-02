//! Plays on this computer through Soloist. Fly Wave already shows and controls
//! other Connect devices; here Soloist is one of them that counts as "this
//! computer", so only starting playback needs its own path.
use super::*;
use flywave_core::dj;
use flywave_player::RouteState;
use serde_json::{json, Value};

/// Names the app's own lists (search results, sorted playlists) for Soloist.
pub const LIST: &str = "spotify:flywave:list";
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
/// Without a next song it can also stay loading a little before the end.
const STUCK_END_MS: u64 = 5_000;
const STUCK_FOR: Duration = Duration::from_millis(1500);
/// A song that comes from another device usually plays before this.
const LOST_FOR: Duration = Duration::from_secs(2);

/// What was last sent to Soloist, to show its state under the name it has here.
#[derive(Clone, Debug, Default)]
pub struct Sent {
    pub context: String,
    pub uri: String,
    pub label: String,
    /// The names of the songs in a list of the app's own, in order.
    pub songs: Vec<String>,
    /// Shuffled already when it was sent, to come in the order seen before.
    /// Soloist does not know, and must not shuffle it again.
    pub mixed: bool,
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
    /// It loads, with no more than its last seconds left.
    stuck: bool,
    position_ms: u64,
    duration_ms: u64,
}

/// Where the player is in what the DJ chose. `tail`: it was at its end before.
fn spot_in(player: &connect::RemotePlayerView, sent: &Sent, a: &PlayerState, tail: bool) -> Option<Spot> {
    let own = sent.uri == dj::URI && sent.context != dj::URI && player.context_uri == sent.context;
    // A song that came along from the DJ on another device, and nothing after
    // it. With more songs Soloist goes on by itself.
    let alone = player.context_uri == dj::URI
        && a.upcoming.is_empty()
        && a.now_playing.as_ref().is_some_and(|t| t.narration.is_none());
    if !own && !alone {
        return None;
    }
    let songs = &sent.songs;
    let uid = &player.track.uid;
    Some(Spot {
        last: alone || songs.last() == Some(uid) || player.track.provider == "queue" && tail,
        // Of two songs, the first one is also the previous one.
        first: songs.len() > 2 && songs.first() == Some(uid),
        inside: songs.contains(uid),
        queued: a
            .upcoming
            .iter()
            .any(|u| matches!(u.source, flywave_player::UpcomingSource::UserQueue(_))),
        playing: a.playing && !a.paused,
        stuck: a.audio_loading && a.duration_ms > 0 && a.position_ms + STUCK_END_MS >= a.duration_ms,
        position_ms: a.position_ms,
        duration_ms: a.duration_ms,
    })
}

/// What the DJ was about to play on another device.
#[derive(Clone, Debug, Default)]
pub struct Programme {
    now: String,
    next: Vec<connect::RemoteTrackView>,
}

impl Programme {
    fn of(player: &connect::RemotePlayerView) -> Self {
        Self { now: player.track.uri.clone(), next: player.next.clone() }
    }
    fn is_of(&self, player: &connect::RemotePlayerView) -> bool {
        let same = |(a, b): (&connect::RemoteTrackView, &connect::RemoteTrackView)| a.uri == b.uri;
        self.now == player.track.uri
            && self.next.len() == player.next.len()
            && self.next.iter().zip(&player.next).all(same)
    }
    /// The songs after `uri`, up to where the DJ speaks again.
    fn after(&self, uri: &str) -> &[connect::RemoteTrackView] {
        let place = self.next.iter().position(|t| t.uri == uri).map(|i| i + 1);
        let from = if self.now == uri { Some(0) } else { place };
        let rest = from.map_or(&[][..], |i| &self.next[i..]);
        let words = rest.iter().position(|t| narration(&t.metadata, &t.uri));
        &rest[..words.unwrap_or(rest.len())]
    }
}

/// Whether Soloist does not get on with the DJ that came from another device.
fn dj_lost(player: &connect::RemotePlayerView, sent: &Sent, a: &PlayerState, sound: soloist::Sound) -> bool {
    player.context_uri == dj::URI
        // The programme that the app asked for itself takes its time.
        && sent.context != dj::URI
        && a.audio_loading
        && a.now_playing.is_some()
        && !matches!(sound, soloist::Sound::Playing | soloist::Sound::Paused)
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

/// Whether Spotify has this song. A file that someone added to a playlist
/// looks alike, but there is only its name.
pub fn ours(uri: &str) -> bool {
    uri.starts_with("spotify:") && !is_local_uri(uri)
}

/// Whether another device than `here` plays.
pub fn elsewhere(connect: &connect::ConnectState, here: &str) -> bool {
    connect.connected
        && connect.cluster.as_ref().is_some_and(|c| {
            !c.active_device_id.is_empty()
                && c.active_device_id != here
                && c.player.is_active_playing()
        })
}

/// A paused song that Soloist does not have, because it began again or was
/// still getting ready. It goes there when the listener presses play.
pub struct Parked {
    pub shown: Arc<PlayerState>,
    pub track: Track,
    pub command: Value,
}

/// What a press of play or pause does to a song on its way to Soloist.
#[derive(Debug, PartialEq)]
enum Press {
    Nothing,
    Park,
    Pause,
    Play,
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
    /// When the listener chose it.
    chosen: Instant,
    /// It was already here, and goes on from its place.
    again: bool,
    pub position_ms: u64,
    upcoming: Arc<Vec<flywave_player::UpcomingItem>>,
    /// Pause was pressed after it was sent, and when Soloist was last told.
    pub pause: bool,
    told: Option<Instant>,
    /// Next was pressed before anyone here knew which song that is.
    skip: bool,
    /// What Soloist had when it was sent.
    before: String,
}

impl Starting {
    /// It is the song that plays, sent again with other songs after it.
    pub fn go_on(&mut self, upcoming: Arc<Vec<flywave_player::UpcomingItem>>) {
        (self.again, self.upcoming) = (true, upcoming);
    }
    fn new(track: Track, command: Value) -> Self {
        Self {
            position_ms: command["options"]["seek_to"].as_u64().unwrap_or(0),
            track,
            at: Instant::now(),
            command: Some(command),
            sent: None,
            woken: None,
            chosen: Instant::now(),
            again: false,
            upcoming: Default::default(),
            pause: false,
            told: None,
            skip: false,
            before: String::new(),
        }
    }
    fn press(&self, now: Instant) -> Press {
        // The second press of a double click.
        let twice = now.saturating_duration_since(self.chosen) < Duration::from_millis(400);
        if self.pause {
            Press::Play
        } else if twice && !self.again {
            Press::Nothing
        } else if self.command.is_some() {
            Press::Park
        } else {
            Press::Pause
        }
    }
    /// The process it was sent to is gone: it waits for the next one.
    fn take_back(&mut self) {
        let sent = self.sent.take().map(|(command, _)| command);
        self.command = self.command.take().or(sent);
        self.at = Instant::now();
        self.woken = None;
        self.told = None;
        self.again = true;
    }
    /// Whether to tell Soloist to pause. The song before this one may be what
    /// plays, so once is not enough.
    fn hush(&mut self, sound: soloist::Sound, now: Instant) -> bool {
        let wait = Duration::from_millis(500);
        let due = self.pause
            && sound == soloist::Sound::Playing
            && self.told.is_none_or(|t| now.saturating_duration_since(t) >= wait);
        if due {
            self.told = Some(now);
        }
        due
    }
    /// Whether Soloist has it, going by the player itself: the servers can
    /// still name the same song from before it began again.
    fn landed(&self, sound: soloist::Sound) -> bool {
        self.command.is_none()
            && (!self.pause || sound == soloist::Sound::Paused)
            && (!self.again || self.pause || sound == soloist::Sound::Playing)
    }
    /// Whether to send it once more. A Soloist that began again can be the
    /// active device from before, while the song never got there.
    fn missed(&self, active: bool, sound: soloist::Sound) -> bool {
        !self.pause && (!active || self.again && silent(sound))
    }
    /// Whether to keep it for later when it does not get to Soloist: it was
    /// already here, or the listener paused it.
    fn stays(&self, active: bool, sound: soloist::Sound) -> bool {
        let quiet = !active || silent(sound);
        self.again && self.command.is_some() || (self.again || self.pause) && quiet
    }
    /// Whether a refused request is the end of it. Soloist may only be new to
    /// the servers, and then it is sent again.
    pub fn refused(&self) -> bool {
        self.command.is_none() && !self.again && !self.pause
    }
}

/// Whether what the servers say is the song that was asked for. Spotify can play
/// another copy of it, with its own address, and has two names for Liked Songs:
/// then `new`, that Soloist itself plays something else than before, will do.
fn arrived(asked: (&str, &str), heard: (&str, &str), new: bool, waited: Duration) -> bool {
    let ((song, context), (now, list)) = (asked, heard);
    let listed = list == context || liked_songs(list) && liked_songs(context);
    // The same song can still be the one of the list before.
    now == song && (listed || !context.starts_with(LIST))
        || (listed || new) && waited > Duration::from_millis(1500)
}

fn silent(sound: soloist::Sound) -> bool {
    matches!(sound, soloist::Sound::Idle | soloist::Sound::Paused)
}

/// The same list from its next song, if that is `uri`.
fn next_in_list(mut command: Value, uri: &str) -> Option<Value> {
    let place = command["options"]["skip_to"]["track_index"].as_u64()? as usize + 1;
    let next = &command["context"]["pages"][0]["tracks"][place];
    let uid = next["uid"].clone();
    (next["uri"] == uri).then_some(())?;
    command["options"]["skip_to"] = json!({ "track_index": place, "track_uid": uid });
    command["options"]["seek_to"] = json!(0);
    Some(command)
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

/// The same for another device, which only gets ready: play was not pressed.
fn waiting_there(mut command: Value, shuffle: bool, repeat: RepeatMode) -> Value {
    let options = &mut command["options"];
    options["initially_paused"] = json!(true);
    // The DJ brings its own. Other players take these well from the start.
    if options["player_options_override"] == json!({}) {
        options["player_options_override"] = json!({
            "shuffling_context": shuffle,
            "repeating_context": repeat == RepeatMode::Context,
            "repeating_track": repeat == RepeatMode::Track,
        });
    }
    command
}

/// Plays a playlist, album or show as Spotify has it, from one of its songs.
fn context_command(context: &str, from: Option<&str>, mut options: Value) -> Value {
    if let Some(uri) = from {
        options["skip_to"] = json!({ "track_uri": uri });
    }
    // Soloist gets the transitions of a mixed playlist only when asked for them.
    let playlist = context.starts_with("spotify:playlist:") && context != dj::URI;
    let lens = if playlist { "?spotify-apply-lenses=mix" } else { "" };
    json!({
        "endpoint": "play",
        "context": { "uri": context, "url": format!("context://{context}{lens}") },
        "play_origin": { "feature_identifier": "flywave" },
        "options": options,
    })
}

/// The places of the songs to send from a list, in order and with `index`.
fn list_part(tracks: &[Track], index: usize, shuffle: bool) -> Vec<usize> {
    let mut part: Vec<usize> = (0..tracks.len())
        .filter(|&i| ours(&tracks[i].uri))
        .collect();
    if !shuffle {
        // A list that fits goes whole, to have its first songs when it repeats.
        let place = part.partition_point(|&i| i < index);
        let first = place
            .saturating_sub(LIST_BEFORE)
            .min(part.len().saturating_sub(LIST_LIMIT));
        return part.into_iter().skip(first).take(LIST_LIMIT).collect();
    }
    // Soloist only shuffles what it gets. Its keys are new every time.
    use std::hash::BuildHasher;
    let chance = std::collections::hash_map::RandomState::new();
    let follows = |i| (index..index + LIST_AFTER).contains(&i);
    part.sort_by_cached_key(|&i| (!follows(i), chance.hash_one(i)));
    part.truncate(LIST_LIMIT);
    part.sort_unstable();
    part
}

/// Whether the song at `index` is also earlier in the list. Spotify is told
/// only which song to start from, and would take that one.
fn repeated(tracks: &[Track], index: usize) -> bool {
    tracks[..index].iter().any(|t| t.uri == tracks[index].uri)
}

/// Where a song is in its list. Of several copies, the one before `next`.
fn place_of(tracks: &[Track], uri: &str, next: Option<&str>) -> Option<usize> {
    let copies = || (0..tracks.len()).filter(|&i| tracks[i].uri == uri);
    copies()
        .find(|i| tracks.get(i + 1).map(|t| t.uri.as_str()) == next)
        .or_else(|| copies().next())
}

/// The place in the whole list that `list_command` names a song after.
pub fn place_named(uid: &str) -> Option<usize> {
    uid.strip_prefix("fw")?.parse().ok()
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
    // Files were left out, so the place in the list moved.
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

/// Whether a context is Liked Songs, under any of the names Spotify has for it.
pub fn liked_songs(uri: &str) -> bool {
    uri == LIKED || uri == LIKED_SONGS_URI || uri.starts_with("spotify:user:") && uri.ends_with(":collection")
}

pub fn narration(metadata: &HashMap<String, String>, uri: &str) -> bool {
    uri.starts_with("spotify:media:") || metadata.get("is_narration").is_some_and(|v| v == "true")
}

impl Desk {
    /// Whether Soloist, which plays the songs from Spotify, is set up here.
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
    /// Whether songs have to wait for Soloist to be set up: then the guide is
    /// there, or the reason where there is no Soloist.
    pub fn guide_first(&mut self) -> bool {
        if self.hosted() {
            return false;
        }
        if soloist::SUPPORTED {
            self.open_guide();
        } else {
            self.v.notice = Some(needs_soloist());
        }
        true
    }
    fn soloist_ready(&self) -> bool {
        self.v.soloist.state == soloist::State::Ready && self.v.connect.connected
    }
    pub fn use_soloist(&mut self) {
        if self.hosted() {
            return;
        }
        self.pause_active();
        self.v.starting = None;
        self.v.parked = None;
        self.extra.adopt_soloist();
        self.soloist
            .configure(Self::soloist_config(&self.extra, &self.prefs, self.local.volume));
        self.save();
    }
    /// Applies a new output or quality. Soloist reads both when it starts, so
    /// the song continues in the new process from the same place.
    pub fn refresh_soloist(&mut self) {
        if self.hosted() {
            let config = Self::soloist_config(&self.extra, &self.prefs, self.local.volume);
            self.restart_soloist(|s| s.configure(config));
        }
    }
    pub fn clear_cache(&mut self) {
        if self.hosted() {
            self.restart_soloist(|s| s.clear_cache());
            self.v.cache_bytes = Some(0);
        }
    }
    fn restart_soloist(&mut self, order: impl FnOnce(&soloist::Soloist)) {
        self.keep_song(false);
        order(&self.soloist);
        if self.v.starting.is_some() || self.v.parked.is_some() {
            // Not this process: it is about to stop.
            self.v.soloist.state = soloist::State::Starting;
            self.v.soloist_hold = Some(Instant::now());
        }
    }
    /// Keeps the song of a Soloist that ends, for the next one: to go on at
    /// once or, if it was paused, when the listener wants. `gone`: it ended by
    /// itself, and Spotify's servers may have said so before it was noticed.
    fn keep_song(&mut self, gone: bool) {
        if let Some(start) = self.v.starting.as_mut() {
            start.take_back();
            if start.pause {
                self.park_starting();
            }
            return;
        }
        if self.v.parked.is_some() {
            return;
        }
        let shown = if self.playing_here() && self.audio.now_playing.is_some() {
            self.audio.clone()
        } else {
            let last = self.v.last_here.take();
            let last = last.filter(|(at, _)| gone && at.elapsed() < Duration::from_secs(10));
            let taken = self.local.is_playing()
                || elsewhere(&self.v.connect, &self.v.soloist.device_id);
            let Some((_, shown)) = last.filter(|_| !taken) else {
                return;
            };
            self.audio = shown.clone();
            shown
        };
        let Some((track, command)) = self.resume_command(0) else {
            return;
        };
        if shown.is_playing() {
            let mut start = Starting::new(track, command);
            start.again = true;
            start.upcoming = shown.upcoming.clone();
            self.v.starting = Some(start);
        } else {
            self.park(track, command, &shown);
        }
    }
    pub fn park(&mut self, track: Track, command: Value, shown: &PlayerState) {
        let mut shown = shown.clone();
        (shown.playing, shown.paused, shown.audio_loading) = (false, true, false);
        self.v.parked = Some(Parked { shown: Arc::new(shown), track, command });
    }
    fn park_starting(&mut self) {
        let shown = self.starting_state(&self.local);
        let Some(start) = self.v.starting.take() else {
            return;
        };
        let command = start.command.or(start.sent.map(|(command, _)| command));
        if let Some((command, shown)) = command.zip(shown) {
            self.park(start.track, command, &shown);
        }
    }
    /// Takes the parked song to another device, where it waits too. `false`
    /// when there is none.
    pub fn send_waiting(&mut self, to: &str, now: f64) -> bool {
        let Some(p) = self.v.parked.as_ref() else {
            return false;
        };
        let (shown, mut command) = (p.shown.clone(), p.command.clone());
        if !self.v.started {
            self.show_without_queue(&shown);
            if let Some((_, fresh)) = self.resume_command(0) {
                command = fresh;
            }
        }
        let cluster = self.v.connect.cluster.as_ref();
        self.v.sent_over = cluster.filter(|c| c.active_device_id == to).map(|c| c.player.track.uri.clone());
        let shuffle = shown.shuffle && !self.v.sent.mixed;
        self.connect.play(to, waiting_there(command, shuffle, shown.repeat));
        self.v.connect_pending = Some((to.into(), now));
        true
    }
    /// Once the song that waited here waits on the other device, the queue
    /// follows it. Until then it stays, as the device may never answer.
    pub fn follow_waiting(&mut self) {
        let Some((to, _)) = self.v.connect_pending.as_ref() else {
            return;
        };
        let there = self.v.connect.cluster.as_ref().is_some_and(|c| {
            // If it was in use already, only another song says that it came.
            let track = &c.player.track.uri;
            let came = self.v.sent_over.as_ref().is_none_or(|before| before != track)
                || self.v.parked.as_ref().is_some_and(|p| &p.track.uri == track);
            &c.active_device_id == to && came
        });
        if !there || self.v.parked.take().is_none() {
            return;
        }
        for song in std::mem::take(&mut self.v.queued) {
            self.connect.queue(to, &song.uri, false);
        }
        self.v.connect_pending = None;
        self.v.started = true;
    }
    /// Plays the parked song. `false` when there is none.
    pub fn unpark(&mut self) -> bool {
        let Some(mut p) = self.v.parked.take() else {
            return false;
        };
        if !self.v.started {
            // From before the app opened. Its list can be there by now. What
            // the listener queued is not part of it.
            self.show_without_queue(&p.shown);
            if let Some((track, command)) = self.resume_command(0) {
                (p.track, p.command) = (track, command);
            }
        }
        self.v.started = true;
        self.v.modes = (p.shown.context_uri != dj::URI)
            .then(|| Modes::new(p.shown.shuffle && !self.v.sent.mixed, p.shown.repeat));
        self.send_hosted(p.track, p.command);
        if let Some(start) = self.v.starting.as_mut() {
            start.again = true;
            start.upcoming = p.shown.upcoming.clone();
        }
        true
    }
    fn show_without_queue(&mut self, shown: &PlayerState) {
        let mut shown = shown.clone();
        let list = shown.upcoming.iter().skip(self.v.queued.len()).cloned();
        shown.upcoming = Arc::new(list.collect());
        self.audio = Arc::new(shown);
    }
    /// Pauses a song on its way to Soloist. `false` when there is none.
    pub fn pause_starting(&mut self) -> bool {
        let Some(start) = self.v.starting.as_mut() else {
            return false;
        };
        // The song before it can still be heard, and has to stop first.
        if start.command.is_some() && self.v.soloist.sound != soloist::Sound::Playing {
            self.park_starting();
        } else {
            start.pause = true;
        }
        true
    }
    /// Play or pause for a song that Soloist does not play yet. `false` when
    /// there is none.
    pub fn toggle_waiting(&mut self) -> bool {
        if self.wait_for_list() || self.unpark() {
            return true;
        }
        let Some(start) = self.v.starting.as_mut() else {
            return false;
        };
        match start.press(Instant::now()) {
            Press::Nothing => {}
            Press::Play => {
                start.pause = false;
                if start.told.take().is_some() && start.command.is_none() {
                    self.connect.set_paused(&self.v.soloist.device_id, false);
                }
            }
            Press::Park | Press::Pause => {
                self.pause_starting();
            }
        }
        true
    }
    /// Next, and going on from a pause, for a song that Soloist does not play
    /// yet. `false` leaves the press to what plays.
    pub fn skip_waiting(&mut self, step: i8) -> bool {
        if step <= 0 {
            return self.v.starting.as_ref().is_some_and(|s| s.pause) && self.toggle_waiting();
        }
        let (command, upcoming) = if let Some(s) = &self.v.starting {
            let sent = s.sent.as_ref().map(|(command, _)| command);
            (s.command.as_ref().or(sent).cloned(), s.upcoming.clone())
        } else if let Some(p) = &self.v.parked {
            (Some(p.command.clone()), p.shown.upcoming.clone())
        } else {
            return false;
        };
        // Soloist gets the queue once it plays, and only then goes on to it.
        let queued = !self.v.queued.is_empty();
        if let Some(next) = upcoming.first().filter(|_| !queued) {
            let same = command.and_then(|c| next_in_list(c, &next.track.uri));
            let modes = Modes::new(self.audio.shuffle && !self.v.sent.mixed, self.audio.repeat);
            let (track, command) = if let Some(command) = same {
                self.v.modes = (self.v.sent.uri != dj::URI).then_some(modes);
                (next.track.clone(), command)
            } else if let Some(next) = self.resume_command(1) {
                next
            } else {
                return false;
            };
            self.v.started = true;
            self.send_hosted(track, command);
            if let Some(start) = self.v.starting.as_mut() {
                start.upcoming = Arc::new(upcoming[1..].to_vec());
            }
            return true;
        }
        if self.v.sent.uri == dj::URI && !queued {
            return false;
        }
        // In shuffle only Soloist knows what comes next.
        if !self.unpark() && self.v.starting.as_ref().is_some_and(|s| s.pause) {
            self.toggle_waiting();
        }
        if let Some(start) = self.v.starting.as_mut() {
            start.skip = true;
        }
        true
    }
    /// Moves within a parked song. `false` when there is none.
    pub fn seek_parked(&mut self, ms: u64) -> bool {
        let Some(p) = self.v.parked.as_mut() else {
            return false;
        };
        p.command["options"]["seek_to"] = json!(ms);
        Arc::make_mut(&mut p.shown).position_ms = ms;
        true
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
        // Spotify would also play the artists that are blocked here.
        let whole = match self.pages.get(&Route::item(uri)).map(AsRef::as_ref) {
            Some(Page::List(l)) => Some(&l.tracks),
            Some(Page::Album(a)) => Some(&a.tracks),
            _ => None,
        }
        .is_none_or(|all| all.len() == count && !all.iter().any(|t| self.track_blocked(t)));
        if !whole {
            return None;
        }
        if uri == LIKED {
            return (sort == PlaylistSortSetting::new(PlaylistSort::Added)
                && !self.jobs.user.is_empty())
            .then(|| format!("spotify:user:{}:collection", self.jobs.user));
        }
        (known_context(uri) && sort == PlaylistSortSetting::default()).then(|| uri.to_owned())
    }
    /// Whether only the loaded list says which songs come next, because the
    /// listener sorted it here.
    pub fn needs_list(&self, uri: &str) -> bool {
        (known_context(uri) || uri == LIKED || liked_by::artist_in(uri).is_some())
            && !self.pages.contains_key(&Route::item(uri))
            && self.own_context(uri, 0).is_none()
    }
    /// The songs of a loaded list as `start` plays them.
    pub fn page_songs(&self, uri: &str) -> Option<Vec<Track>> {
        let mut all = match self.pages.get(&Route::item(uri))?.as_ref() {
            Page::List(l) => self.playlist_tracks_ordered(l),
            Page::Album(a) => a.tracks.clone(),
            _ => return None,
        };
        all.retain(|t| !self.track_blocked(t));
        Some(all)
    }

    /// Starts a selection through Soloist. `false` when it is not set up.
    pub fn play_hosted(&mut self, s: Selection) -> bool {
        let Some((track, command)) = self.selection_command(&s) else {
            return false;
        };
        self.send_hosted(track, command);
        // Known here already, for going on from a pause before it plays.
        if s.uri == dj::URI || !self.audio.shuffle {
            let next = s.tracks.iter().enumerate().skip(s.index + 1);
            let next = next.filter(|(_, t)| ours(&t.uri)).take(64);
            let next = next.map(|(i, t)| flywave_player::UpcomingItem {
                source: flywave_player::UpcomingSource::Context(i),
                track: t.clone(),
            });
            if let Some(start) = self.v.starting.as_mut() {
                start.upcoming = Arc::new(next.collect());
            }
        }
        true
    }
    fn selection_command(&mut self, s: &Selection) -> Option<(Track, Value)> {
        let track = s.tracks.get(s.index)?;
        if !self.hosted() || !ours(&track.uri) {
            return None;
        }
        self.v.mixed_here = None;
        // Their names are known here, also those of the DJ's songs.
        self.keep_names(s.tracks[s.index..].iter().take(64));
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
        } else if let Some(context) = self
            .own_context(s.uri, s.tracks.len())
            .filter(|_| shuffle || !repeated(s.tracks, s.index))
            .filter(|_| !self.brought(&track.uri))
        {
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
            mixed: false,
        };
        self.v.modes = modes;
        Some((track.clone(), command))
    }
    /// Songs in this very order, under the name of the list they are from.
    /// `mixed`: they are shuffled, and shown so.
    pub fn exact_command(&mut self, s: &Selection, mixed: bool) -> Option<(Track, Value)> {
        let track = s.tracks.get(s.index)?;
        if !self.hosted() || !ours(&track.uri) {
            return None;
        }
        self.keep_names(s.tracks[s.index..].iter().take(64));
        self.v.sent_serial += 1;
        let context = format!("{LIST}{}", self.v.sent_serial);
        let mut options = options(s.position_ms);
        options["player_options_override"] = json!({ "shuffling_context": false });
        let command = list_command(&context, s.tracks, s.index, false, options);
        let songs = command["context"]["pages"][0]["tracks"].as_array().into_iter().flatten();
        let songs = songs.filter_map(|t| t["uid"].as_str().map(str::to_owned)).collect();
        self.v.sent = Sent { context, uri: s.uri.to_owned(), label: s.label.to_owned(), songs, mixed };
        self.v.modes = Some(Modes::new(false, self.audio.repeat));
        Some((track.clone(), command))
    }
    /// One song and nothing after it, from this place on.
    pub fn alone_command(&mut self, track: &Track, label: &str, position_ms: u64) -> Option<(Track, Value)> {
        if !self.hosted() || !ours(&track.uri) {
            return None;
        }
        self.v.mixed_here = None;
        self.keep_names(std::iter::once(track));
        self.v.sent_serial += 1;
        let context = format!("{LIST}{}", self.v.sent_serial);
        let command = list_command(&context, std::slice::from_ref(track), 0, false, options(position_ms));
        self.v.sent = Sent {
            context,
            uri: track.uri.clone(),
            label: label.to_owned(),
            songs: vec!["fw0".into()],
            mixed: false,
        };
        self.v.modes = Some(Modes::new(self.audio.shuffle, self.audio.repeat));
        Some((track.clone(), command))
    }
    pub fn send_hosted(&mut self, track: Track, command: Value) {
        // Another song is the listener's own choice.
        if self.v.together.as_ref().is_some_and(|t| !t.is_theirs(&track.uri)) {
            self.v.together = None;
        }
        // The DJ's last words end by themselves while Soloist gets ready.
        let l = &self.local;
        let words = l.context_uri == VOICE && l.position_ms + 600 >= l.duration_ms;
        if (l.is_playing() || l.audio_loading) && !words {
            self.player.send(PlayerCommand::SetPaused(true));
        }
        self.v.parked = None;
        self.v.chosen = Some(track.clone());
        self.v.starting = Some(Starting::new(track, command));
        self.v.soloist_notice = !self.flush_hosted();
    }
    /// Sends what waits for Soloist. Returns whether nothing waits any more.
    fn flush_hosted(&mut self) -> bool {
        if !self.soloist_ready() {
            return self.v.starting.as_ref().is_none_or(|s| s.command.is_none());
        }
        let id = self.v.soloist.device_id.clone();
        // While Soloist was away the listener went on with another device.
        if self.v.starting.as_ref().is_some_and(|s| s.again && s.command.is_some())
            && elsewhere(&self.v.connect, &id)
        {
            self.v.starting = None;
        }
        if let Some(start) = self.v.starting.as_mut().filter(|s| !s.pause) {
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
                start.before = self.v.soloist.spot.as_ref().map(|s| s.uri.clone()).unwrap_or_default();
                start.at = Instant::now();
                start.sent = Some((command.clone(), 1));
                self.connect.play(&id, command);
            }
        }
        true
    }
    /// The current song, or one further on in the queue, as a new selection.
    pub fn resume_command(&mut self, ahead: usize) -> Option<(Track, Value)> {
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
        // What was shuffled here, or by Smart Shuffle, is only in what comes
        // next, and Spotify would shuffle it again.
        let here = self.v.mixed_here.as_ref() == Some(&a.context_uri);
        if a.shuffle && (here || self.smart_songs(&a.context_uri).is_some()) {
            let there: HashSet<&str> = tracks.iter().map(|t| t.uri.as_str()).collect();
            let mut rest = self.page_songs(&a.context_uri).unwrap_or_default();
            rest.retain(|t| !there.contains(t.uri.as_str()));
            queue::mix(&mut rest);
            let tracks = [tracks, rest].concat();
            let s = Selection {
                label: &a.context_label,
                uri: &a.context_uri,
                tracks: &tracks,
                index,
                position_ms,
            };
            return self.exact_command(&s, true);
        }
        let part = liked_by::artist_in(&a.context_uri).is_some();
        if known_context(&a.context_uri) || a.context_uri == LIKED || part {
            let one = tracks[index].clone();
            let next = tracks.get(index + 1).map(|t| t.uri.as_str());
            let all = self.page_songs(&a.context_uri).unwrap_or_default();
            // Songs the listener queued are only in what comes next.
            let queued = a
                .upcoming
                .iter()
                .any(|u| matches!(u.source, flywave_player::UpcomingSource::UserQueue(_)))
                && self.own_context(&a.context_uri, all.len()).is_none();
            if let Some(index) = place_of(&all, &one.uri, next).filter(|_| !queued) {
                return self.selection_command(&Selection {
                    label: &a.context_label,
                    uri: &a.context_uri,
                    tracks: &all,
                    index,
                    position_ms,
                });
            }
            // Only the song and the address matter: Spotify has the rest.
            if ours(&one.uri) && !self.brought(&one.uri) {
                if let Some(context) = self.own_context(&a.context_uri, all.len()) {
                    let command = context_command(
                        &context,
                        Some(&one.uri),
                        options(position_ms),
                    );
                    self.v.sent = Sent {
                        context,
                        uri: a.context_uri.clone(),
                        label: a.context_label.clone(),
                        ..Default::default()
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
    pub fn resume_hosted(&mut self, mut ahead: usize) -> bool {
        let queued = self.v.queued.len();
        let shown = self.v.parked.as_ref().filter(|_| ahead > 0 && queued > 0).map(|p| p.shown.clone());
        if let Some(shown) = shown.filter(|_| !self.v.started) {
            if ahead <= queued {
                self.unpark();
                self.v.queued.drain(..ahead - 1);
                if let Some(start) = self.v.starting.as_mut() {
                    start.skip = true;
                }
                return true;
            }
            self.show_without_queue(&shown);
            ahead -= queued;
        }
        // What comes after it is only known once it plays.
        let alone = |p: &Parked| ahead == 0 || p.shown.upcoming.is_empty();
        if self.v.parked.as_ref().is_some_and(alone) {
            self.seek_parked(0);
            return self.unpark();
        }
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
        if let Some(p) = self.v.parked.as_mut() {
            let shown = Arc::make_mut(&mut p.shown);
            let changed = shown.shuffle != shuffle;
            (shown.shuffle, shown.repeat) = (shuffle, repeat);
            if changed {
                self.v.reorder = Some(shuffle);
                self.order_waiting();
            }
            return true;
        }
        if !self.hosted() || !(self.v.starting.is_some() || self.playing_here()) {
            return false;
        }
        self.v.modes = Some(Modes::new(shuffle && !self.v.sent.mixed, repeat));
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
            ..Default::default()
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

    /// Keeps what the DJ is about to play on another device: Soloist gets only
    /// the song when the listener goes on here.
    fn note_programme(&mut self) {
        let here = &self.v.soloist.device_id;
        let Some(cluster) = self.v.connect.cluster.as_ref() else {
            return;
        };
        let there = !cluster.active_device_id.is_empty() && cluster.active_device_id != *here;
        if there && cluster.player.context_uri == dj::URI && !self.v.dj_there.is_of(&cluster.player) {
            self.v.dj_there = Programme::of(&cluster.player);
        }
    }
    /// The rest of the set that came from another device, after what plays.
    pub fn dj_rest(&self) -> Vec<Track> {
        let player = self.v.connect.cluster.as_ref().map(|c| &c.player);
        let Some(player) = player.filter(|p| p.context_uri == dj::URI) else {
            return Vec::new();
        };
        let rest = self.v.dj_there.after(&player.track.uri).iter().filter(|t| ours(&t.uri));
        rest.map(|t| {
            let known = self.v.remote_tracks.get(&t.uri).cloned();
            known.unwrap_or_else(|| session::remote_track_fallback(t, 0))
        })
        .collect()
    }
    /// Sends the DJ's song itself, with the rest of its set, when Soloist stays
    /// loading what another device handed over.
    pub fn dj_rescue(&mut self) {
        let busy = self.dj.waiting() || self.dj.introducing() || self.v.starting.is_some() || self.v.parked.is_some();
        let sound = self.v.soloist.sound;
        let lost = !busy
            && self.v.connect.connected
            && self.playing_here()
            && (self.v.started || !self.v.guide.pairing())
            && self.v.connect.cluster.as_ref()
                .is_some_and(|c| dj_lost(&c.player, &self.v.sent, &self.audio, sound));
        if !lost {
            self.v.dj_lost = None;
            return;
        }
        // The servers may count on, although nothing sounds.
        let here = (Instant::now(), self.audio.position_ms);
        let (since, position_ms) = *self.v.dj_lost.get_or_insert(here);
        if since.elapsed() < LOST_FOR {
            return;
        }
        self.v.dj_lost = None;
        let song = self.audio.now_playing.clone().filter(|t| t.narration.is_none());
        let position_ms = if song.is_some() { position_ms } else { 0 };
        let tracks: Vec<Track> = song.into_iter().chain(self.dj_rest()).collect();
        if tracks.is_empty() {
            if self.dj_access != Some(false) {
                self.dj_follow(false);
            }
            return;
        }
        self.dj_heard(&tracks);
        self.v.started = true;
        let s = Selection { label: tr("Spotify DJ"), uri: dj::URI, tracks: &tracks, index: 0, position_ms };
        if self.audio.paused {
            // It came paused, and waits here for the listener.
            let mut shown = PlayerState::clone(&self.audio);
            let next = tracks.iter().enumerate().skip(1).map(|(i, t)| flywave_player::UpcomingItem {
                source: flywave_player::UpcomingSource::Context(i),
                track: t.clone(),
            });
            (shown.now_playing, shown.position_ms) = (Some(tracks[0].clone()), position_ms);
            shown.upcoming = Arc::new(next.collect());
            if let Some((track, command)) = self.selection_command(&s) {
                self.park(track, command, &shown);
            }
        } else if self.play_hosted(s) {
            if let Some(start) = self.v.starting.as_mut() {
                start.again = true;
            }
        }
    }
    /// Whether the DJ's songs play here, and the app has to bring the next ones.
    pub fn dj_needs_more(&self) -> bool {
        self.request_spot().is_some()
    }
    fn request_spot(&self) -> Option<Spot> {
        // Without the DJ there is nobody to go on.
        let refused = self.dj_access == Some(false);
        if refused || self.v.starting.is_some() || !self.playing_here() {
            return None;
        }
        let player = &self.v.connect.cluster.as_ref()?.player;
        spot_in(player, &self.v.sent, &self.audio, self.v.request_tail.is_some())
    }
    /// After the last song of a request or a set, the DJ goes on with the next
    /// set: other music, and its voice. Does not need the window, which can be
    /// hidden.
    pub fn dj_hosted_follow(&mut self) {
        if self.dj.waiting() || self.dj.introducing() {
            return; // Something else is about to play.
        }
        let Some(spot) = self.request_spot() else {
            (self.v.request_tail, self.v.request_stuck) = (None, None);
            return;
        };
        // A pause there is the listener's.
        let paused = self.v.soloist.sound == soloist::Sound::Paused;
        let stuck = spot.last && spot.stuck && !spot.queued && !paused;
        self.v.request_stuck = stuck.then(|| self.v.request_stuck.unwrap_or_else(Instant::now));
        let given_up = self.v.request_stuck.is_some_and(|t| t.elapsed() >= STUCK_FOR);
        if given_up || request_over(self.v.request_tail, spot) {
            (self.v.request_tail, self.v.request_stuck) = (None, None);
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
        self.v.chose_at = Some(Instant::now());
        self.v.radio = None;
        if self.v.starting.is_some() {
            return true; // The queue is still the one from before.
        }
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
        if let Some(cluster) = self.v.connect.cluster.as_ref().filter(|_| self.playing_here()) {
            let p = &cluster.player;
            self.soloist.came_in(&p.track.uri, p.position_ms, p.timestamp_ms);
        }
        let status = self.soloist.status();
        // The old process can still answer for a moment after a restart was asked.
        let held = self.v.soloist_hold.is_some_and(|t| {
            t.elapsed() < Duration::from_secs(2) && status.state == soloist::State::Ready
        });
        if !held {
            self.v.soloist_hold = None;
            // It ended by itself, or as asked.
            if self.hosted()
                && soloist::ended(&self.v.soloist, &status, self.v.starting.is_some())
            {
                self.keep_song(true);
            }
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
            self.leave_volume();
            self.player.set_volume(volume);
        }
        self.note_programme();
        self.keep_quality();
        self.keep_last(false);
        self.order_waiting();
        self.list_came();
        self.flush_hosted();
        self.follow_waiting();
        if self.v.parked.is_some()
            && (!held && self.v.soloist.sound == soloist::Sound::Playing
                || elsewhere(&self.v.connect, self.here_id()))
        {
            self.v.parked = None;
            self.v.queued.clear();
        }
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
                self.drop_starting();
                let message = self.soloist_message();
                ctx.toast(Some(Icon::Wifi), message);
            } else {
                self.drop_starting();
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
        let sound = self.v.soloist.sound;
        if let Some(start) = self.v.starting.as_mut() {
            if start.hush(sound, Instant::now()) {
                self.connect.set_paused(&self.v.soloist.device_id, true);
            }
            if start.pause && start.command.is_some() && sound != soloist::Sound::Playing {
                self.park_starting();
            }
        }
        if let Some(start) = self.v.starting.as_mut().filter(|s| s.missed(active, sound)) {
            if let Some((command, times)) = start.sent.as_mut() {
                if *times < 5 && start.at.elapsed() > Duration::from_millis(1800) {
                    *times += 1;
                    start.at = Instant::now();
                    self.connect
                        .play(&self.v.soloist.device_id, command.clone());
                }
            }
        }
        let late = self.v.starting.as_ref().is_some_and(|start| {
            let limit = if start.command.is_some() { 60 } else { 12 };
            start.at.elapsed() > Duration::from_secs(limit)
        });
        if late {
            self.drop_starting();
        }
        let confirmed = self.v.starting.as_ref().is_some_and(|start| {
            let Some(cluster) = self.v.connect.cluster.as_ref() else {
                return false;
            };
            start.landed(sound)
                && active
                && cluster.active_device_id == self.v.soloist.device_id
                && arrived(
                    (&start.track.uri, &self.v.sent.context),
                    (&cluster.player.track.uri, &cluster.player.context_uri),
                    sound == soloist::Sound::Playing
                        && self.v.soloist.spot.as_ref().is_some_and(|s| s.uri != start.before),
                    start.at.elapsed(),
                )
                // Another copy waits for its name, which is about to come.
                && (cluster.player.track.uri == start.track.uri
                    || self.v.remote_tracks.contains_key(&cluster.player.track.uri)
                    || start.at.elapsed() > Duration::from_secs(4))
        });
        if let Some(start) = self.v.starting.take_if(|_| confirmed) {
            let (here, queued) = (&self.v.soloist.device_id, std::mem::take(&mut self.v.queued));
            for song in &queued {
                self.connect.queue(here, &song.uri, false);
            }
            match start.skip && !start.pause {
                true if queued.is_empty() => self.connect.skip(here, 1),
                true => self.connect.skip_after(here),
                false => {}
            }
        }
        self.modes_tick();
        self.smart_tick();
        self.skip_blocked();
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
    /// Goes past an artist blocked in the middle of a list, which Soloist has
    /// already. Asked for again if the song is still there after a while.
    fn skip_blocked(&mut self) {
        let a = self.audio.clone();
        let Some(song) = a.now_playing.as_ref().filter(|t| self.track_blocked(t)) else {
            return;
        };
        let waits = self.v.blocked_skip.as_ref().is_some_and(|(uri, at)| {
            *uri == song.uri && at.elapsed() < Duration::from_secs(4)
        });
        if waits
            || !self.playing_here()
            || self.v.starting.is_some()
            || !a.is_playing()
            || a.upcoming.iter().all(|u| self.track_blocked(&u.track))
        {
            return;
        }
        self.v.blocked_skip = Some((song.uri.clone(), Instant::now()));
        self.skip(1);
    }
    /// Gives up on a song that did not get to Soloist. One that was already
    /// here, or that the listener paused, stays to be played later.
    fn drop_starting(&mut self) {
        let own = &self.v.soloist;
        let Some(start) = self.v.starting.as_ref() else {
            return;
        };
        if start.stays(own.active, own.sound) {
            self.park_starting();
            return;
        }
        if start.pause {
            self.connect.set_paused(&self.v.soloist.device_id, true);
        }
        self.v.starting = None;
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
            s.position_ms = start.position_ms;
            s.upcoming = start.upcoming.clone();
            s.paused = start.pause;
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
        s.audio_loading = !s.paused;
        s.shuffle = self.audio.shuffle;
        s.repeat = self.audio.repeat;
        s.volume = local.volume;
        s.error_serial = local.error_serial;
        Some(s)
    }

    pub fn soloist_settings(&mut self, ui: &mut Ui) {
        if !self.hosted() {
            return;
        }
        let mut note = String::from(self.soloist_message());
        if self.v.soloist.expires > 0 {
            note.push('\n');
            note.push_str(&tf(
                "Soloist {version} · works for {days} more days and updates by itself",
                &[
                    ("version", &self.v.soloist.version),
                    ("days", &self.v.soloist.days_left().to_string()),
                ],
            ));
        }
        self.setting_note(ui, tr("Spotify’s player (Soloist)"), &note, 0.);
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
    fn the_phones_dj_goes_on_here() {
        // Its song came along from the phone, and nothing after it.
        let mut player = connect::RemotePlayerView { context_uri: dj::URI.into(), ..Default::default() };
        player.track.uri = "spotify:track:a".into();
        let mut shown = PlayerState { now_playing: Some(song("spotify:track:a")), playing: true, ..Default::default() };
        (shown.position_ms, shown.duration_ms) = (60_000, 179_600);
        let spot = |p: &_, a: &_| spot_in(p, &Sent::default(), a, false);
        let half = spot(&player, &shown).expect("nobody goes on with it");
        assert!(half.last && !request_over(None, half));
        shown.position_ms = 179_400;
        assert!(request_over(Some((true, 60_000)), spot(&player, &shown).unwrap()));
        // Or it stays loading just before, and not when it was paused there.
        (shown.position_ms, shown.audio_loading) = (178_400, true);
        assert!(spot(&player, &shown).unwrap().stuck);
        assert!(!spot(&player, &PlayerState { audio_loading: false, ..shown.clone() }).unwrap().stuck);
        assert!(!spot(&player, &PlayerState { position_ms: 60_000, ..shown.clone() }).unwrap().stuck);
        // Chosen here before, it is a list with a single song.
        let sent = Sent { context: format!("{LIST}1"), uri: dj::URI.into(), songs: vec!["fw0".into()], ..Default::default() };
        let mut listed = connect::RemotePlayerView { context_uri: sent.context.clone(), ..Default::default() };
        listed.track.uid = "fw0".into();
        let spot_there = spot_in(&listed, &sent, &shown, false).unwrap();
        assert!(spot_there.last && spot_there.stuck);
        // With more songs Soloist goes on by itself.
        let more = flywave_player::UpcomingItem {
            source: flywave_player::UpcomingSource::Context(0),
            track: song("spotify:track:b"),
        };
        let longer = PlayerState { upcoming: Arc::new(vec![more]), ..shown.clone() };
        assert!(spot(&player, &longer).is_none());
        // Not its voice, nor the end of any other list.
        let clip = dj::Clip::from_mp3(Vec::new(), String::new());
        let voice = Track { narration: Some(clip), ..song("spotify:media:a") };
        assert!(spot(&player, &PlayerState { now_playing: Some(voice), ..shown.clone() }).is_none());
        player.context_uri = "spotify:album:a".into();
        assert!(spot(&player, &shown).is_none());
    }

    #[test]
    fn the_phones_dj_keeps_its_queue() {
        use soloist::Sound::*;
        let there = |uri: &str| connect::RemoteTrackView { uri: uri.into(), ..Default::default() };
        let uris = |p: &Programme, uri: &str| p.after(uri).iter().map(|t| t.uri.clone()).collect::<Vec<_>>();
        let (a, b, c, d) = ("spotify:track:a", "spotify:track:b", "spotify:track:c", "spotify:track:d");
        let mut player = connect::RemotePlayerView {
            context_uri: dj::URI.into(),
            track: there(a),
            next: [b, c, "spotify:media:words", d].map(there).to_vec(),
            ..Default::default()
        };
        let kept = Programme::of(&player);
        assert!(kept.is_of(&player));
        assert_eq!(uris(&kept, a), [b, c], "until the DJ speaks");
        assert_eq!(uris(&kept, b), [c], "it went on meanwhile");
        assert_eq!(uris(&kept, "spotify:media:words"), [d]);
        assert!(uris(&kept, "spotify:track:other").is_empty());
        player.next.clear();
        assert!(!kept.is_of(&player));
        // Here it stays loading, in the middle of the song.
        let shown = PlayerState {
            now_playing: Some(song(a)),
            audio_loading: true,
            position_ms: 130_000,
            duration_ms: 169_000,
            ..Default::default()
        };
        let none = Sent::default();
        assert!(dj_lost(&player, &none, &shown, Loading) && dj_lost(&player, &none, &shown, Idle));
        assert!(!dj_lost(&player, &none, &shown, Playing) && !dj_lost(&player, &none, &shown, Paused));
        assert!(!dj_lost(&player, &none, &PlayerState { audio_loading: false, ..shown.clone() }, Idle));
        let own = Sent { context: dj::URI.into(), ..Default::default() };
        assert!(!dj_lost(&player, &own, &shown, Loading), "the app asked for it");
        player.context_uri = "spotify:album:a".into();
        assert!(!dj_lost(&player, &none, &shown, Loading));
    }

    #[test]
    fn a_song_on_its_way_can_be_paused() {
        use soloist::Sound;
        let command = context_command("spotify:album:a", None, options(42_000));
        let mut s = Starting::new(song("spotify:track:a"), command.clone());
        let at = |ms| s.chosen + Duration::from_millis(ms);
        let (soon, later, next) = (at(200), at(900), at(1500));
        assert_eq!(s.position_ms, 42_000);
        assert_eq!(s.press(soon), Press::Nothing, "a double click");
        // Not sent yet: it stays here, and Soloist hears nothing of it.
        assert_eq!(s.press(later), Press::Park);
        s.sent = s.command.take().map(|c| (c, 1));
        assert_eq!(s.press(later), Press::Pause);
        assert!(!s.hush(Sound::Playing, later), "nobody asked for silence");
        s.pause = true;
        assert!(!s.hush(Sound::Loading, later));
        assert!(s.hush(Sound::Playing, later));
        assert!(!s.hush(Sound::Playing, later));
        assert!(s.hush(Sound::Playing, next), "that was the song before");
        assert_eq!(s.press(next), Press::Play);
        // Soloist ended: the same command, from the same place, once more.
        s.take_back();
        assert_eq!(s.command, Some(command));
        assert!(s.sent.is_none() && s.woken.is_none() && s.again);
        s.pause = false;
        assert_eq!(s.press(soon), Press::Park, "it was here before");
    }

    #[test]
    fn a_song_that_was_here_is_not_lost() {
        use soloist::Sound::*;
        let new = || Starting::new(song("spotify:track:a"), json!({}));
        let sent = |again, pause| {
            let mut s = new();
            s.sent = s.command.take().map(|c| (c, 1));
            (s.again, s.pause) = (again, pause);
            s
        };
        // The servers may not list a Soloist that has just begun again.
        assert!(sent(false, false).refused());
        assert!(!sent(true, false).refused() && !sent(false, true).refused());
        assert!(!new().refused());
        // After too long without an answer.
        assert!(!sent(false, false).stays(false, Idle));
        assert!(sent(true, false).stays(false, Idle) && sent(true, false).stays(true, Idle));
        assert!(!sent(true, false).stays(true, Playing), "it plays");
        assert!(sent(false, true).stays(false, Idle));
        assert!(!new().stays(false, Idle));
        // The servers name the same song as before the restart.
        assert!(!sent(true, false).landed(Idle) && !sent(true, false).landed(Paused));
        assert!(sent(true, false).landed(Playing) && sent(true, true).landed(Paused));
        // Active from before, but silent: the song never got there.
        assert!(sent(true, false).missed(true, Paused) && sent(true, false).missed(true, Idle));
        assert!(!sent(true, false).missed(true, Loading), "it is coming");
        assert!(!sent(false, false).missed(true, Idle) && sent(false, false).missed(false, Idle));
        assert!(!sent(true, true).missed(false, Idle), "the listener wants silence");
        assert!(sent(false, false).landed(Idle));
        assert!(!sent(false, true).landed(Playing) && sent(false, true).landed(Paused));
        assert!(!new().landed(Playing));
    }

    #[test]
    fn next_before_it_plays_stays_in_the_list() {
        let tracks: Vec<Track> = (0..500).map(|i| song(&format!("spotify:track:{i}"))).collect();
        let first = list_command("x", &tracks, 80, false, options(9000));
        let next = next_in_list(first.clone(), "spotify:track:81").unwrap();
        assert_eq!(next["context"], first["context"], "the whole list goes along");
        let place = next["options"]["skip_to"]["track_index"].as_u64().unwrap() as usize;
        let sent = &next["context"]["pages"][0]["tracks"][place];
        assert_eq!(sent["uri"], "spotify:track:81");
        assert_eq!(next["options"]["skip_to"]["track_uid"], sent["uid"]);
        assert_eq!(next["options"]["seek_to"], 0);
        assert!(next_in_list(first, "spotify:track:90").is_none());
        let end = list_command("x", &tracks[..2], 1, false, options(0));
        assert!(next_in_list(end, "spotify:track:2").is_none());
        let album = context_command("spotify:album:a", Some("spotify:track:1"), options(0));
        assert!(next_in_list(album, "spotify:track:2").is_none());
    }

    #[test]
    fn a_kept_song_gives_way_to_another_device() {
        let mut state = connect::ConnectState { connected: true, ..Default::default() };
        assert!(!elsewhere(&state, "here"));
        let mut cluster = connect::ClusterView::default();
        cluster.player.is_playing = true;
        for (id, other) in [("", false), ("here", false), ("phone", true)] {
            cluster.active_device_id = id.into();
            state.cluster = Some(cluster.clone());
            assert_eq!(elsewhere(&state, "here"), other, "{id}");
        }
        cluster.player.is_paused = true;
        state.cluster = Some(cluster);
        assert!(!elsewhere(&state, "here"));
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
    fn a_waiting_song_waits_on_the_other_device_too() {
        let list = context_command("spotify:playlist:a", Some("spotify:track:b"), options(61_000));
        let there = waiting_there(list.clone(), true, RepeatMode::Track);
        assert_eq!(there["context"], list["context"]);
        assert_eq!(there["options"]["skip_to"], list["options"]["skip_to"]);
        assert_eq!(there["options"]["seek_to"], 61_000);
        assert_eq!(there["options"]["initially_paused"], true, "nobody pressed play");
        let modes = &there["options"]["player_options_override"];
        assert!(modes["shuffling_context"] == true && modes["repeating_track"] == true);
        assert_eq!(modes["repeating_context"], false);
        // The DJ's songs keep their order.
        let dj = context_command(dj::URI, None, dj_options(0));
        let there = waiting_there(dj.clone(), true, RepeatMode::Context);
        assert_eq!(there["options"]["player_options_override"], dj["options"]["player_options_override"]);
    }

    #[test]
    fn a_song_that_sounds_is_not_waited_for() {
        let (soon, later) = (Duration::from_millis(300), Duration::from_secs(2));
        let (song, liked) = ("spotify:track:a", "spotify:user:me:collection");
        assert!(arrived((song, liked), (song, "spotify:album:x"), false, soon));
        assert!(!arrived((song, liked), ("spotify:track:old", "spotify:album:x"), false, later), "the one before");
        // Another copy of it, with Liked Songs under its other name.
        let copy = ("spotify:track:copy", LIKED_SONGS_URI);
        assert!(arrived((song, liked), copy, false, later) && !arrived((song, liked), copy, false, soon));
        // Under a name nobody knows: Soloist says that it plays something new.
        let odd = ("spotify:track:copy", "spotify:other");
        assert!(arrived((song, liked), odd, true, later));
        assert!(!arrived((song, liked), odd, false, later) && !arrived((song, liked), odd, true, soon));
        // The song of the list before does not count for a list of this app.
        let own = format!("{LIST}7");
        assert!(!arrived((song, &own), (song, "spotify:album:x"), false, later));
        assert!(arrived((song, &own), (song, &own), false, soon));
    }

    #[test]
    fn a_playlist_is_asked_for_with_its_mix() {
        let context = |uri: &str| context_command(uri, None, options(0))["context"].clone();
        let list = context("spotify:playlist:a");
        assert_eq!(list["url"], "context://spotify:playlist:a?spotify-apply-lenses=mix");
        assert_eq!(list["uri"], "spotify:playlist:a", "the name it is known by here");
        // The DJ's address looks like a playlist, but it is a programme.
        for plain in [dj::URI, "spotify:album:a", "spotify:show:a", "spotify:track:a", "spotify:user:a:collection"] {
            assert_eq!(context(plain)["url"], format!("context://{plain}"));
        }
    }

    #[test]
    fn own_lists_leave_out_local_files_and_keep_the_place() {
        let tracks = [
            song("spotify:local:x"),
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
        assert_eq!(place_named(sent[1]["uid"].as_str().unwrap()), Some(2));
        assert_eq!(place_named("a1b2"), None);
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
    fn a_list_that_fits_goes_whole() {
        let tracks: Vec<Track> = (0..1000)
            .map(|i| song(&format!("spotify:track:{i}")))
            .collect();
        // Its first songs have to be there when it repeats.
        assert_eq!(list_part(&tracks[..120], 80, false), (0..120).collect::<Vec<_>>());
        assert_eq!(list_part(&tracks, 980, false), (600..1000).collect::<Vec<_>>());
        assert_eq!(list_part(&tracks, 200, false), (150..550).collect::<Vec<_>>());
    }

    #[test]
    fn the_chosen_copy_of_a_song_plays() {
        let tracks = ["a", "b", "c", "a", "d"].map(|s| song(&format!("spotify:track:{s}")));
        assert!(repeated(&tracks, 3) && !repeated(&tracks, 0) && !repeated(&tracks, 4));
        let place = |next| place_of(&tracks, "spotify:track:a", next);
        assert_eq!(place(Some("spotify:track:d")), Some(3));
        assert_eq!(place(Some("spotify:track:b")), Some(0));
        assert_eq!(place(Some("spotify:track:z")), Some(0));
        assert_eq!(place_of(&tracks, "spotify:track:z", None), None);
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
        tracks[7] = song("spotify:local:x");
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
            assert!(sent.iter().all(|s| ours(s)));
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
        for liked in [LIKED, "spotify:user:a:collection", LIKED_SONGS_URI] {
            assert!(liked_songs(liked), "{liked}");
        }
        assert!(!liked_songs("spotify:playlist:a") && !liked_songs("spotify:user:a:collection:artist:b"));
        // It once played its own programme instead of the requested songs.
        assert!(!known_context(dj::URI));
    }
}

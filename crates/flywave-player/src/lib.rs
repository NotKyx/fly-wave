//! Plays the DJ's voice, clip by clip; the songs come from Soloist. It also
//! holds the volume, shuffle and repeat the listener chose while nothing plays.
//! UI layers only send commands and read immutable snapshots.

use flywave_audio::Player as AudioOutput;
pub use flywave_audio::{EQ_BANDS, EQ_MAX_DB};
pub use flywave_audio::{route::{sounding, Route as SoundRoute, RouteState}, eq::{EqConfig, EqEffect, EqShared, BASIC, PRO_FREQ}, Spectrum};
use flywave_core::catalog::Track;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepeatMode {
    Off,
    Context,
    Track,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpcomingSource {
    /// Index in the user queue (`play next` / `add to queue`).
    UserQueue(usize),
    /// Index in the active playback context.
    Context(usize),
    /// Index in the autoplay continuation appended after the context.
    Autoplay(usize),
}

#[derive(Clone, Debug)]
pub struct UpcomingItem {
    pub source: UpcomingSource,
    pub track: Track,
}

#[derive(Clone)]
pub struct PlayerState {
    pub now_playing: Option<Track>,
    pub context_uri: String,
    pub context_label: String,
    pub context_len: usize,
    pub context_revision: u64,
    pub context_index: usize,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub audio_loading: bool,
    pub playing: bool,
    pub paused: bool,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub volume: f32,
    pub finished_serial: u64,
    /// Next was asked for, and there is nothing after a clip.
    pub empty_next_serial: u64,
    pub error_serial: u64,
    pub error: Option<String>,
    pub format_label: String,
    pub dj_level: f32,
    pub upcoming: Arc<Vec<UpcomingItem>>,
}

impl Default for PlayerState {
    fn default() -> Self {
        Self {
            now_playing: None,
            context_uri: String::new(),
            context_label: String::new(),
            context_len: 0,
            context_revision: 0,
            context_index: 0,
            shuffle: false,
            repeat: RepeatMode::Off,
            audio_loading: false,
            playing: false,
            paused: false,
            position_ms: 0,
            duration_ms: 0,
            volume: 0.8,
            finished_serial: 0,
            empty_next_serial: 0,
            error_serial: 0,
            error: None,
            format_label: String::new(),
            dj_level: 0.,
            upcoming: Arc::new(Vec::new()),
        }
    }
}

impl PlayerState {
    pub fn is_playing(&self) -> bool {
        self.playing && !self.paused && self.now_playing.is_some()
    }

    pub fn is_context_active(&self, uri: &str) -> bool {
        self.context_uri == uri && self.now_playing.is_some()
    }
}

/// Commands accepted by the player service.
pub enum PlayerCommand {
    Say {
        label: String,
        uri: String,
        /// Its narration is what sounds.
        clip: Box<Track>,
    },
    TogglePause,
    SetPaused(bool),
    Next,
    Previous,
    SeekMs(u64),
    SetVolume(f32),
    SetShuffle(bool),
    SetRepeat(RepeatMode),
    SetOutput(Option<String>),
    Stop,
}

/// A handle to the background player service.
#[derive(Clone)]
pub struct Player {
    eq: Arc<EqShared>,
    tx: Sender<PlayerCommand>,
    shared: Arc<Mutex<Arc<PlayerState>>>,
}

impl Player {
    pub fn outputs() -> Vec<(String, String)> {
        AudioOutput::outputs()
    }
    /// Whether the output with this ID is connected.
    pub fn has_output(id: &str) -> bool {
        AudioOutput::has_output(id)
    }
    pub fn spawn() -> Self {
        let (tx, rx) = mpsc::channel::<PlayerCommand>();
        let shared = Arc::new(Mutex::new(Arc::new(PlayerState::default())));
        let engine = Engine::new(shared.clone(), rx);
        std::thread::spawn(move || engine.run());
        Self { tx, shared, eq: Arc::new(EqShared::new()) }
    }

    /// Cheap snapshot of the full player state.
    pub fn snapshot(&self) -> Arc<PlayerState> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn send(&self, cmd: PlayerCommand) {
        let _ = self.tx.send(cmd);
    }

    pub fn say(&self, label: String, uri: String, clip: Track) {
        self.send(PlayerCommand::Say { label, uri, clip: Box::new(clip) });
    }

    pub fn toggle_pause(&self) {
        self.send(PlayerCommand::TogglePause);
    }

    pub fn next(&self) {
        self.send(PlayerCommand::Next);
    }

    pub fn previous(&self) {
        self.send(PlayerCommand::Previous);
    }

    pub fn seek_ms(&self, ms: u64) {
        self.send(PlayerCommand::SeekMs(ms));
    }

    pub fn set_volume(&self, volume: f32) {
        self.send(PlayerCommand::SetVolume(volume));
    }

    /// Equalizes what another program plays, with this player's equalizer.
    pub fn sound_route(&self) -> SoundRoute {
        SoundRoute::spawn(self.eq.clone())
    }
    pub fn equalizer(&self) -> &EqShared {
        &self.eq
    }

    pub fn set_shuffle(&self, on: bool) {
        self.send(PlayerCommand::SetShuffle(on));
    }

    pub fn set_repeat(&self, mode: RepeatMode) {
        self.send(PlayerCommand::SetRepeat(mode));
    }

    pub fn stop(&self) {
        self.send(PlayerCommand::Stop);
    }
}

// ---------------------------------------------------------------------------
// Background engine

struct Engine {
    output: Option<String>,
    shared: Arc<Mutex<Arc<PlayerState>>>,
    rx: Receiver<PlayerCommand>,
    state: PlayerState,
    player: Option<AudioOutput>,
    /// To start next, from `pending_seek` if there is one.
    pending: Option<Track>,
    pending_seek: Option<u64>,
    dj_levels: Vec<f32>,
    /// When outputs were lost lately.
    losses: Vec<Instant>,
}

impl Engine {
    fn new(shared: Arc<Mutex<Arc<PlayerState>>>, rx: Receiver<PlayerCommand>) -> Self {
        Self {
            output: None,
            shared,
            rx,
            state: PlayerState::default(),
            player: None,
            pending: None,
            pending_seek: None,
            dj_levels: Vec::new(),
            losses: Vec::new(),
        }
    }

    fn publish(&self) {
        let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        *g = Arc::new(self.state.clone());
    }

    fn fade_player(&mut self) {
        if let Some(player) = self.player.take() {
            player.fade_out(Duration::from_millis(190));
        }
    }

    fn fail(&mut self, message: String) {
        self.state.audio_loading = false;
        self.state.playing = false;
        self.state.paused = false;
        self.state.error = Some(message);
        self.state.error_serial = self.state.error_serial.wrapping_add(1);
        self.player = None;
        self.publish();
    }

    fn start(&mut self, track: Track) {
        self.dj_levels.clear();
        self.state.dj_level = 0.;
        self.state.now_playing = Some(track.clone());
        self.state.audio_loading = true;
        self.state.playing = false;
        self.state.paused = false;
        self.state.position_ms = self.pending_seek.unwrap_or_default().min(track.duration_ms);
        self.state.duration_ms = track.duration_ms;
        self.state.error = None;
        self.state.format_label.clear();
        self.publish();
        let Some(Ok(audio)) = track.narration.as_ref().map(|clip| clip.decode()) else {
            self.fail("DJ voice unavailable".into());
            return;
        };
        let window = (audio.sample_rate as usize / 40 * audio.channels as usize).max(1);
        self.dj_levels = audio.samples.chunks(window).map(|samples| {
            let energy = samples.iter().map(|s| s*s).sum::<f32>() / samples.len() as f32;
            (energy.sqrt() * 5.).min(1.)
        }).collect();
        // Already mastered speech: it stays out of the music's equalizer.
        let output = AudioOutput::play_owned(audio.samples, audio.sample_rate, audio.channels,
            self.output.as_deref(), Arc::new(EqShared::new()), self.state.volume);
        let player = match output {
            Ok(player) => player,
            Err(e) => {
                self.fail(format!("Audio output error: {e}"));
                return;
            }
        };
        let duration_ms = if track.duration_ms == 0 { player.total_ms() } else { track.duration_ms };
        self.state.audio_loading = false;
        self.state.playing = true;
        self.state.duration_ms = duration_ms;
        self.state.position_ms = 0;
        self.state.format_label =
            format!("Spotify DJ · {:.1} kHz", audio.sample_rate as f32 / 1000.0);
        if let Some(ms) = self.pending_seek.take() {
            let target = ms.min(duration_ms);
            player.seek_ms(target);
            self.state.position_ms = target;
        }
        self.publish();
        self.player = Some(player);
        self.run_active(duration_ms);
    }

    /// Goes on from the same place on the output there is now. Without any, or
    /// with one that keeps vanishing, the clip waits in pause.
    fn reopen_output(&mut self, position_ms: u64) {
        self.player = None;
        self.pending_seek = Some(position_ms);
        self.state.position_ms = position_ms;
        if !self.state.playing {
            // The next press of play opens it.
            self.publish();
            return;
        }
        // Windows takes a moment to name the next output.
        let start = Instant::now();
        std::thread::sleep(Duration::from_millis(300));
        while !AudioOutput::any_output() && start.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(100));
        }
        if AudioOutput::any_output() && !keeps_vanishing(&mut self.losses, Instant::now()) {
            self.pending = self.state.now_playing.clone();
        } else {
            self.state.playing = false;
            self.state.paused = true;
            self.publish();
        }
    }

    fn seek(&mut self, ms: u64) {
        let target = ms.min(self.state.duration_ms);
        if let Some(player) = &self.player {
            player.seek_ms(target);
        }
        self.state.position_ms = target;
        self.publish();
    }

    /// Applies a command. What it leaves in `pending` starts next.
    fn apply(&mut self, cmd: PlayerCommand) {
        match cmd {
            PlayerCommand::Say { label, uri, clip } => {
                self.state.context_label = label;
                self.state.context_uri = uri;
                self.state.context_len = 1;
                self.state.context_index = 0;
                self.state.context_revision = self.state.context_revision.wrapping_add(1);
                self.pending = Some(*clip);
                self.pending_seek = None;
            }
            PlayerCommand::TogglePause => {
                let paused = self.player.is_some() && self.state.playing;
                self.apply(PlayerCommand::SetPaused(paused));
            }
            PlayerCommand::SetPaused(paused) => {
                if let Some(player) = &self.player {
                    player.set_paused(paused);
                    self.state.paused = paused;
                    self.state.playing = !paused;
                    self.publish();
                } else if !paused && !self.state.playing && !self.state.audio_loading {
                    self.pending = self.state.now_playing.clone();
                }
            }
            PlayerCommand::Next => {
                self.state.empty_next_serial = self.state.empty_next_serial.wrapping_add(1);
                self.publish();
            }
            PlayerCommand::Previous if self.player.is_some() => self.seek(0),
            PlayerCommand::Previous => {}
            PlayerCommand::SeekMs(ms) => {
                if self.player.is_some() {
                    self.seek(ms);
                } else if self.state.now_playing.is_some() {
                    self.pending_seek = Some(ms.min(self.state.duration_ms));
                    if self.state.paused {
                        self.seek(ms);
                    } else {
                        self.pending = self.state.now_playing.clone();
                    }
                }
            }
            PlayerCommand::SetVolume(v) => {
                self.state.volume = v.clamp(0.0, 1.5);
                if let Some(player) = &self.player {
                    player.set_volume(self.state.volume);
                }
                self.publish();
            }
            PlayerCommand::SetShuffle(on) => {
                self.state.shuffle = on;
                self.publish();
            }
            PlayerCommand::SetRepeat(mode) => {
                self.state.repeat = mode;
                self.publish();
            }
            PlayerCommand::SetOutput(id) => {
                if self.output == id {
                    return;
                }
                self.output = id;
                if let Some(stream) = self.player.take() {
                    self.pending_seek = Some(stream.position_ms());
                    stream.fade_out(Duration::from_millis(120));
                    if self.state.playing {
                        self.pending = self.state.now_playing.clone();
                    }
                }
            }
            PlayerCommand::Stop => {
                self.pending = None;
                self.pending_seek = None;
                self.state.playing = false;
                self.state.paused = false;
                self.state.audio_loading = false;
                self.state.position_ms = 0;
                self.state.format_label.clear();
                self.publish();
                self.fade_player();
            }
        }
    }

    /// Follows a clip until it ends, or something takes its place.
    fn run_active(&mut self, duration_ms: u64) {
        loop {
            loop {
                match self.rx.try_recv() {
                    Ok(cmd) => self.apply(cmd),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.fade_player();
                        return;
                    }
                }
                if self.pending.is_some() {
                    self.fade_player();
                    return;
                }
            }
            let Some(player) = self.player.as_ref() else {
                return;
            };
            let pos = player.position_ms();
            if player.is_lost() {
                self.reopen_output(pos);
                return;
            }
            if player.is_finished() {
                self.state.playing = false;
                self.state.paused = false;
                self.state.position_ms = duration_ms;
                self.state.finished_serial = self.state.finished_serial.wrapping_add(1);
                self.player = None;
                self.publish();
                return;
            }
            let changed = self.state.position_ms != pos;
            self.state.position_ms = pos;
            self.state.dj_level = self.dj_levels.get((pos / 25) as usize).copied().unwrap_or_default();
            if changed {
                self.publish();
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    fn run(mut self) {
        loop {
            match self.pending.take() {
                Some(track) => self.start(track),
                None => match self.rx.recv() {
                    Ok(cmd) => self.apply(cmd),
                    Err(_) => return,
                },
            }
        }
    }
}

/// Notes one more lost output. Returns whether there were too many lately.
fn keeps_vanishing(losses: &mut Vec<Instant>, now: Instant) -> bool {
    losses.retain(|at| now.duration_since(*at) < Duration::from_secs(15));
    losses.push(now);
    losses.len() > 4
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_output_that_keeps_vanishing_is_given_up() {
        let (mut losses, start) = (Vec::new(), Instant::now());
        let at = |s| start + Duration::from_secs(s);
        for s in 0..4 {
            assert!(!keeps_vanishing(&mut losses, at(s)));
        }
        assert!(keeps_vanishing(&mut losses, at(4)));
        assert!(!keeps_vanishing(&mut losses, at(60)), "a later change is a new one");
    }

    fn engine() -> (Engine, Sender<PlayerCommand>) {
        let (tx, rx) = mpsc::channel();
        (Engine::new(Default::default(), rx), tx)
    }
    fn say(engine: &mut Engine, uri: &str) {
        let clip = Box::new(Track { uri: uri.into(), duration_ms: 3000, ..Default::default() });
        engine.apply(PlayerCommand::Say { label: "DJ".into(), uri: "voice".into(), clip });
    }

    #[test]
    fn only_the_last_clip_is_said() {
        let (mut e, _tx) = engine();
        say(&mut e, "a");
        e.apply(PlayerCommand::SeekMs(500));
        say(&mut e, "b");
        assert_eq!(e.pending.as_ref().unwrap().uri, "b");
        assert!(e.pending_seek.is_none(), "the place was in the one before");
        assert_eq!((e.state.context_uri.as_str(), e.state.context_revision), ("voice", 2));
        e.apply(PlayerCommand::Stop);
        assert!(e.pending.is_none());
    }

    /// The DJ waits for one of these numbers to move.
    #[test]
    fn a_clip_that_cannot_sound_says_so() {
        let (mut e, _tx) = engine();
        say(&mut e, "a");
        let clip = e.pending.take().unwrap();
        e.start(clip);
        assert_eq!((e.state.error_serial, e.state.playing, e.state.audio_loading), (1, false, false));
        e.apply(PlayerCommand::Next);
        assert_eq!(e.state.empty_next_serial, 1);
        assert!(e.pending.is_none());
    }

    #[test]
    fn it_remembers_what_was_chosen_while_quiet() {
        let (mut e, _tx) = engine();
        e.apply(PlayerCommand::SetShuffle(true));
        e.apply(PlayerCommand::SetRepeat(RepeatMode::Track));
        e.apply(PlayerCommand::SetVolume(9.));
        let shown = e.shared.lock().unwrap().clone();
        assert!(shown.shuffle && shown.repeat == RepeatMode::Track && shown.volume == 1.5);
        // There is nothing to go on with.
        for cmd in [PlayerCommand::TogglePause, PlayerCommand::SetPaused(false), PlayerCommand::SeekMs(9)] {
            e.apply(cmd);
            assert!(e.pending.is_none());
        }
        say(&mut e, "a");
        assert!(e.state.shuffle, "a clip does not change them");
    }
}

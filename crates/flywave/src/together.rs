//! Listening along with a friend. Spotify says which song a friend plays and
//! when it began, and that is all that is needed to be at the same place. What
//! the listener does with the player always goes first.
use super::*;
use flywave_core::friends::{self, Friend, Heard};
use tokio::sync::{broadcast, watch};

/// Further apart than this is heard as another place.
const APART_MS: u64 = 5_000;
/// How long an order has to be heard before the next correction.
const SETTLE: Duration = Duration::from_secs(15);
/// What an order takes to get to Soloist.
const WAY_MS: u64 = 500;
/// A song that has only this left is not worth beginning.
const TAIL_MS: u64 = 4_000;
/// A friend who is quiet for this long is gone.
const GONE: Duration = Duration::from_secs(20 * 60);

/// Where Spotify says at once what the friend plays, for who listens along.
pub struct Line {
    /// The open connection, which Spotify has to be told.
    pub connection: watch::Sender<String>,
    /// All of it, as two things can change within a second.
    pub heard: broadcast::Sender<Heard>,
}

impl Default for Line {
    fn default() -> Self {
        Self { connection: watch::Sender::new(String::new()), heard: broadcast::Sender::new(32) }
    }
}

/// What the friend plays, as last heard.
#[derive(Clone, Debug, Default)]
struct Told {
    song: Track,
    /// When that changed.
    at_ms: u64,
    playing: bool,
    /// Nothing is known any more.
    over: bool,
}

/// What sounds here.
#[derive(Clone, Debug, Default)]
struct Here {
    uri: String,
    position_ms: u64,
    playing: bool,
    /// On its way to the player.
    coming: bool,
    /// Something else took over: another device, or the DJ.
    away: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Wait,
    Play(u64),
    Seek(u64),
    /// At this place, where the friend did, if that is known.
    Pause(Option<u64>),
    Resume,
    Leave,
}

/// Where the friend is. Spotify says when something last changed: the song
/// began, paused or went on. From all of it in a row comes the place.
#[derive(Debug, Default)]
struct Theirs {
    song: Track,
    /// Counts the songs, also one that begins again.
    turn: u32,
    /// The last change.
    at_ms: u64,
    /// When the song would have begun without pauses.
    start_ms: u64,
    paused: bool,
    /// Something was missed, and the place is not known in this song.
    lost: bool,
}

impl Theirs {
    fn hear(&mut self, told: &Told) {
        let same = self.turn > 0 && told.song.uri == self.song.uri;
        // How far the song was at that moment.
        let place = told.at_ms.saturating_sub(self.start_ms);
        let moved = told.at_ms.abs_diff(self.at_ms) > 100;
        let length = told.song.duration_ms;
        if !same || (moved && told.playing && !self.paused && place + 8_000 >= length) {
            *self = Self {
                song: told.song.clone(),
                turn: self.turn + 1,
                at_ms: told.at_ms,
                start_ms: told.at_ms,
                paused: !told.playing,
                lost: !told.playing,
            };
            return;
        }
        match (self.paused, told.playing) {
            // The place stays from here until it goes on.
            (false, false) => self.lost |= !moved,
            (true, true) if moved => self.start_ms += told.at_ms.saturating_sub(self.at_ms),
            (true, true) => self.lost = true,
            // It went on after a pause that nobody told.
            (false, true) => self.lost |= moved,
            (true, false) => return,
        }
        (self.at_ms, self.paused) = (told.at_ms, !told.playing);
    }
    /// The listener moved to this place. Spotify does not say when a friend
    /// moves in a song, so that is how to get there, and it stays.
    fn moved(&mut self, ms: u64, now_ms: u64) {
        let now = if self.paused { self.at_ms } else { now_ms + WAY_MS };
        (self.start_ms, self.lost) = (now.saturating_sub(ms), false);
    }
    fn place(&self, now_ms: u64) -> u64 {
        let now = if self.paused { self.at_ms } else { now_ms + WAY_MS };
        now.saturating_sub(self.start_ms)
    }
}

#[derive(Debug, Default)]
struct Pace {
    theirs: Theirs,
    /// The song that was put on here, by its address and its turn.
    song: String,
    turn: u32,
    /// The address under which it plays: Spotify can have another copy.
    landed: Option<String>,
    /// Paused here because the friend paused.
    held: bool,
    /// It played up to its end, so the quiet after it is no pause.
    ended: bool,
    /// It was paused here, and goes on where the friend is.
    left: bool,
}

impl Pace {
    /// `now_ms` by Spotify's clock; `since` the last order.
    fn step(&mut self, here: &Here, now_ms: u64, since: Duration) -> Step {
        if here.away {
            return Step::Leave;
        }
        if here.coming || self.theirs.turn == 0 {
            return Step::Wait;
        }
        let same = self.theirs.turn == self.turn;
        let length = self.theirs.song.duration_ms;
        if here.playing && self.turn > 0 {
            match &self.landed {
                None if since < Duration::from_secs(2) => {}
                None => self.landed = Some(here.uri.clone()),
                Some(landed) if *landed != here.uri => return Step::Leave,
                Some(_) => {}
            }
            if same {
                self.ended = length > 0 && here.position_ms + 3_000 >= length;
            }
        }
        let quiet = !here.playing && self.landed.is_some() && !self.ended;
        let place = self.theirs.place(now_ms);
        let known = !self.theirs.lost;
        if self.theirs.paused {
            if same && here.playing && !self.held {
                self.held = true;
                return Step::Pause(known.then_some(place).filter(|ms| *ms < length));
            }
            // Play was pressed here meanwhile: on without the friend.
            let alone = self.held && here.playing && since > Duration::from_secs(3);
            return if alone { Step::Leave } else { Step::Wait };
        }
        if quiet && !self.held {
            // Paused by the listener, who comes back with play.
            self.left = true;
            return Step::Wait;
        }
        if !same {
            let first = self.turn == 0;
            // Longer than the song: there was a pause before anyone looked.
            let lost = !known || place > length + 10_000;
            if !lost && place + TAIL_MS > length {
                return Step::Wait;
            }
            self.theirs.lost = lost;
            let (song, turn) = (self.theirs.song.uri.clone(), self.theirs.turn);
            (self.song, self.turn, self.landed) = (song, turn, None);
            (self.held, self.ended, self.left) = (false, false, false);
            // The first seconds are heard whole, if they only just began.
            let whole = lost || !first && place < 1_500;
            return Step::Play(if whole { 0 } else { place });
        }
        if std::mem::take(&mut self.held) {
            self.left = true;
            return if here.playing { Step::Wait } else { Step::Resume };
        }
        // Back from a pause: to the friend's place at once.
        let back = here.playing && std::mem::take(&mut self.left);
        let apart = here.position_ms.abs_diff(place) > if back { 1_500 } else { APART_MS };
        if here.playing && known && (back || since >= SETTLE) && place + TAIL_MS < length && apart {
            return Step::Seek(place);
        }
        Step::Wait
    }
}

/// What was heard and not followed yet, in order.
type News = Arc<std::sync::Mutex<Vec<Told>>>;

pub struct Together {
    /// The friend.
    pub uri: String,
    pub name: String,
    told: News,
    task: tokio::task::AbortHandle,
    jobs: Option<Jobs>,
    pace: Pace,
    ordered: Instant,
}

impl Drop for Together {
    fn drop(&mut self) {
        self.task.abort();
        let Some(jobs) = self.jobs.take() else {
            return;
        };
        let (user, connection) = (self.uri.clone(), jobs.line.connection.borrow().clone());
        if !connection.is_empty() {
            tokio::spawn(async move {
                // Without an answer it ends by itself after a while.
                let _ = friends::follow(&jobs.api, &user, &connection, false).await;
            });
        }
    }
}

impl Together {
    #[cfg(test)]
    pub fn shown(f: &Friend, held: bool) -> Self {
        Self {
            uri: f.uri.clone(),
            name: f.name.clone(),
            told: Default::default(),
            task: tokio::spawn(async {}).abort_handle(),
            jobs: None,
            pace: Pace { held, ..Default::default() },
            ordered: Instant::now(),
        }
    }
    /// Whether a song that starts now is the friend's.
    pub fn is_theirs(&self, uri: &str) -> bool {
        self.pace.song == uri
    }
    /// The friend paused, and the music here waits.
    pub fn waits(&self) -> bool {
        self.pace.held
    }
}

/// How long to wait before asking again. Often only around the end of a song,
/// and not even then when Spotify says it by itself (`live`).
fn rest(told: Option<&Told>, now_ms: u64, quiet: Duration, live: bool) -> Duration {
    if live {
        return Duration::from_secs(20);
    }
    let Some(told) = told.filter(|t| t.playing && t.song.duration_ms > 0) else {
        let secs = if quiet < Duration::from_secs(5) { 2 } else if quiet < Duration::from_secs(300) { 10 } else { 20 };
        return Duration::from_secs(secs);
    };
    let end = told.at_ms + told.song.duration_ms;
    let wait = match now_ms.checked_sub(end) {
        None => end - now_ms,
        Some(late) if late < 12_000 => 1_000,
        Some(late) if late < 30_000 => 3_000,
        Some(_) => 10_000,
    };
    Duration::from_millis(wait.clamp(1_000, 10_000))
}

/// Asks what this friend plays until nobody wants to know.
async fn listen(jobs: Jobs, uri: String, shown: Track, told: News) {
    let mut last: Option<Told> = None;
    let mut quiet: Option<Instant> = None;
    let mut failed = 0;
    let (mut connection, mut heard) = (jobs.line.connection.subscribe(), jobs.line.heard.subscribe());
    connection.mark_changed();
    let mut renew = Instant::now();
    // Whether Spotify has said something by itself on this connection.
    let mut live = false;
    // Whether `said` came that way.
    let mut fresh = false;
    let mut said: Option<Heard> = None;
    loop {
        let new_line = connection.has_changed().unwrap_or(false);
        if new_line || Instant::now() >= renew {
            live &= !new_line;
            let id = connection.borrow_and_update().clone();
            renew = Instant::now() + Duration::from_secs(60);
            if !id.is_empty() {
                let asked = tokio::time::timeout(Duration::from_secs(10), friends::follow(&jobs.api, &uri, &id, true)).await;
                if let Ok(Ok((now, until))) = asked {
                    said = said.or(now);
                    let left = until.map_or(1_500_000, |ms| ms.saturating_sub(session::now_ms()));
                    renew = Instant::now() + Duration::from_millis(left.saturating_sub(60_000).clamp(60_000, 3_600_000));
                }
            }
        }
        let at_once = std::mem::take(&mut fresh);
        let asked = match said.take() {
            Some(heard) => Ok(Ok(Some(heard))),
            None => tokio::time::timeout(Duration::from_secs(10), friends::heard_of(&jobs.api, &uri)).await,
        };
        let mut new = last.clone();
        match asked {
            // An answer can be older than what was said.
            Ok(Ok(Some(Heard { at_ms, .. }))) if last.as_ref().is_some_and(|t| at_ms + 1_500 < t.at_ms) => failed = 0,
            Ok(Ok(Some(Heard { song, at_ms, playing, .. }))) => {
                failed = 0;
                let mut known = last.as_ref().map(|t| &t.song).into_iter().chain([&shown]);
                let known = known.find(|t| t.uri == song && t.duration_ms > 0).cloned();
                let song = match known {
                    Some(track) => Some(track),
                    None => load_tracks(&jobs.api, &[song]).await.into_iter().next().filter(|t| t.duration_ms > 0),
                };
                match song {
                    Some(song) => new = Some(Told { song, at_ms, playing, over: false }),
                    None => failed += 1,
                }
            }
            // No longer among those who share what they play.
            Ok(Ok(None)) => {
                failed = 0;
                if let Some(t) = &mut new {
                    t.playing = false
                }
            }
            _ => failed += 1,
        }
        // Asked for between two songs, it can look like a pause: that has to be
        // answered twice.
        if new.as_ref().is_some_and(|t| t.playing) {
            quiet = None;
        } else {
            let first = quiet.is_none();
            let since = *quiet.get_or_insert_with(Instant::now);
            if first && !at_once && last.as_ref().is_some_and(|t| t.playing) {
                new = last.clone();
            } else if since.elapsed() > GONE {
                failed = u32::MAX / 2;
            }
        }
        if failed >= 8 {
            new = Some(Told { over: true, ..Default::default() });
        }
        let changed = match (&last, &new) {
            (Some(a), Some(b)) => a.song.uri != b.song.uri || a.at_ms.abs_diff(b.at_ms) > 100 || a.playing != b.playing || b.over,
            (a, b) => a.is_some() != b.is_some(),
        };
        if changed {
            told.lock().unwrap_or_else(|e| e.into_inner()).extend(new.clone());
            worker::show();
        }
        if new.as_ref().is_some_and(|t| t.over) {
            return;
        }
        last = new;
        let wait = match quiet {
            // What is asked for can be older than what was said, so a pause that
            // was said stays until the next word.
            Some(since) => rest(None, 0, since.elapsed(), live && last.as_ref().is_some_and(|t| !t.playing)),
            None => rest(last.as_ref(), session::now_ms(), Duration::ZERO, live),
        };
        let until = tokio::time::Instant::now() + wait;
        loop {
            tokio::select! {
                _ = tokio::time::sleep_until(until) => break,
                Ok(()) = connection.changed() => {
                    connection.mark_changed();
                    break;
                }
                Ok(now) = heard.recv() => {
                    said = Some(now).filter(|h| h.is_by(&uri));
                    if said.is_some() {
                        (live, fresh) = (true, true);
                        break;
                    }
                }
            }
        }
    }
}

impl Desk {
    /// Starts to listen along, or stops.
    pub fn listen_along(&mut self, f: &Friend) {
        if self.v.together.take().is_some_and(|t| t.uri == f.uri) || self.guide_first() {
            return;
        }
        // The list on screen can be a minute old, so it is asked again first.
        let told = News::default();
        let listen = listen(self.jobs.clone(), f.uri.clone(), f.song.clone(), told.clone());
        let task = tokio::spawn(listen).abort_handle();
        self.v.together = Some(Together {
            uri: f.uri.clone(),
            name: f.name.clone(),
            told,
            task,
            jobs: Some(self.jobs.clone()),
            pace: Default::default(),
            ordered: Instant::now(),
        });
    }
    /// By Spotify's clock, or this one while that is not known.
    fn server_ms(&self, now: Instant) -> u64 {
        self.v.connect.clock.at(now).map_or_else(session::now_ms, |ms| ms.max(0) as u64)
    }
    /// From here on this is the place to be at in the friend's song.
    pub fn together_moved(&mut self, ms: u64) {
        let now = self.server_ms(Instant::now());
        if let Some(t) = self.v.together.as_mut().filter(|t| t.pace.turn == t.pace.theirs.turn) {
            t.pace.theirs.moved(ms, now);
        }
    }
    /// Also runs while the window is hidden.
    pub fn together_tick(&mut self) {
        let Some(mut t) = self.v.together.take() else {
            return;
        };
        let mut over = false;
        for told in std::mem::take(&mut *t.told.lock().unwrap_or_else(|e| e.into_inner())) {
            over |= told.over;
            if !told.over {
                t.pace.theirs.hear(&told);
            }
        }
        let now = Instant::now();
        let server_ms = self.server_ms(now);
        let a = &self.audio;
        let here = Here {
            uri: a.now_playing.as_ref().map(|t| t.uri.clone()).unwrap_or_default(),
            position_ms: a.position_ms,
            playing: a.is_playing() && self.playing_here(),
            coming: self.v.starting.is_some() || a.audio_loading,
            away: t.pace.landed.is_some() && hosted::elsewhere(&self.v.connect, self.here_id()),
        };
        let step = if over { Step::Leave } else { t.pace.step(&here, server_ms, t.ordered.elapsed()) };
        if step != Step::Wait {
            t.ordered = now;
        }
        let label = tf("Listening along with {name}", &[("name", &t.name)]);
        let song = t.pace.theirs.song.clone();
        // In place before the song goes out, which ends it for any other song.
        self.v.together = Some(t);
        match step {
            Step::Wait => {}
            Step::Play(ms) => self.play_along(&song, &label, ms),
            Step::Seek(ms) => self.seek_active(ms),
            Step::Pause(place) => {
                self.pause_active();
                if let Some(ms) = place.filter(|ms| here.position_ms.abs_diff(*ms) > 700) {
                    self.seek_active(ms);
                }
            }
            Step::Resume => self.toggle(),
            Step::Leave => {
                self.v.together = None;
                self.v.notice = Some(tr("You’re no longer listening along."));
            }
        }
    }
    fn play_along(&mut self, song: &Track, label: &str, ms: u64) {
        if self.track_blocked(song) || !hosted::ours(&song.uri) {
            return;
        }
        self.dj.cancel();
        self.v.started = true;
        self.v.pending_play = None;
        self.v.radio = None;
        if let Some((track, command)) = self.alone_command(song, label, ms) {
            self.send_hosted(track, command);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(60);

    fn told(song: &str, at_ms: u64, playing: bool) -> Told {
        let song = Track { uri: song.into(), duration_ms: 200_000, ..Default::default() };
        Told { song, at_ms, playing, over: false }
    }
    fn here(uri: &str, position_ms: u64, playing: bool) -> Here {
        Here { uri: uri.into(), position_ms, playing, ..Default::default() }
    }
    /// In the middle of song `a`, which began at 1,000,000.
    fn inside() -> Pace {
        let mut p = Pace::default();
        assert_eq!(p.step(&Here::default(), 1_060_000, LONG), Step::Wait, "nothing heard yet");
        p.theirs.hear(&told("a", 1_000_000, true));
        assert_eq!(p.step(&Here::default(), 1_060_000, LONG), Step::Play(60_500));
        assert_eq!(p.step(&here("a2", 64_000, true), 1_065_000, LONG), Step::Wait);
        p
    }

    #[test]
    fn it_joins_follows_and_corrects() {
        let mut p = inside();
        // A little apart is fine, and a lot only once the last order is heard.
        assert_eq!(p.step(&here("a2", 96_500, true), 1_100_000, LONG), Step::Wait);
        assert_eq!(p.step(&here("a2", 80_000, true), 1_100_000, Duration::from_secs(5)), Step::Wait);
        assert_eq!(p.step(&here("a2", 80_000, true), 1_100_000, LONG), Step::Seek(100_500));
        // The song ends here, and the friend's next one comes.
        assert_eq!(p.step(&here("a2", 199_000, true), 1_199_000, LONG), Step::Wait);
        assert_eq!(p.step(&here("a2", 0, false), 1_201_000, LONG), Step::Wait);
        p.theirs.hear(&told("b", 1_200_500, true));
        assert_eq!(p.step(&here("a2", 0, false), 1_203_000, LONG), Step::Play(3_000));
        // The same one again is another start.
        assert_eq!(p.step(&here("b", 190_000, true), 1_390_000, LONG), Step::Wait);
        p.theirs.hear(&told("b", 1_400_000, true));
        assert_eq!(p.step(&here("b", 199_000, true), 1_400_500, LONG), Step::Play(0));
    }

    #[test]
    fn both_stop_and_go_on_at_the_same_place() {
        let mut p = inside();
        // Heard of after 3 seconds: back to where the friend stopped.
        p.theirs.hear(&told("a", 1_108_000, false));
        assert_eq!(p.step(&here("a2", 111_000, true), 1_111_000, LONG), Step::Pause(Some(108_000)));
        assert_eq!(p.step(&here("a2", 111_000, true), 1_111_400, Duration::from_millis(400)), Step::Wait);
        assert_eq!(p.step(&here("a2", 108_000, false), 1_120_000, LONG), Step::Wait);
        p.theirs.hear(&told("a", 1_130_000, true));
        assert_eq!(p.step(&here("a2", 108_000, false), 1_130_400, LONG), Step::Resume);
        assert_eq!(p.step(&here("a2", 108_200, true), 1_131_000, Duration::from_millis(600)), Step::Wait);
        assert_eq!(p.step(&here("a2", 118_000, true), 1_150_000, LONG), Step::Seek(128_500));
        // A second pause counts from there.
        p.theirs.hear(&told("a", 1_160_000, false));
        assert_eq!(p.step(&here("a2", 138_400, true), 1_160_300, LONG), Step::Pause(Some(138_000)));
        // Play pressed here goes on alone.
        assert_eq!(p.step(&here("a2", 139_000, true), 1_170_000, LONG), Step::Leave);
    }

    #[test]
    fn a_place_chosen_by_hand_stays() {
        // The friend moved a minute ahead, and the listener goes there.
        let mut p = inside();
        p.theirs.moved(130_000, 1_070_000);
        assert_eq!(p.step(&here("a2", 149_500, true), 1_090_000, LONG), Step::Wait);
        assert_eq!(p.step(&here("a2", 140_000, true), 1_090_000, LONG), Step::Seek(150_000));
        // Pauses count from there too.
        p.theirs.hear(&told("a", 1_100_500, false));
        assert_eq!(p.step(&here("a2", 160_000, true), 1_100_600, LONG), Step::Pause(Some(160_000)));
    }

    #[test]
    fn what_changes_twice_at_once_does_not_begin_again() {
        // As Spotify told it on 2 January 2027: 65.8 s in, then 0.6 s later.
        let mut p = inside();
        p.theirs.hear(&told("a", 1_065_811, false));
        p.theirs.hear(&told("a", 1_066_417, true));
        assert_eq!(p.step(&here("a2", 66_000, true), 1_066_500, LONG), Step::Wait);
        assert_eq!(p.theirs.place(1_100_000), 100_000 - 606 + WAY_MS);
        // The pause of a pair did not come: nothing is known, and nothing moves.
        p.theirs.hear(&told("a", 1_120_000, true));
        assert_eq!(p.step(&here("a2", 70_000, true), 1_121_000, LONG), Step::Wait);
        // Until the next song.
        p.theirs.hear(&told("b", 1_210_000, true));
        assert_eq!(p.step(&here("a2", 150_000, true), 1_211_500, LONG), Step::Play(2_000));
    }

    #[test]
    fn what_the_listener_does_goes_first() {
        // Paused here: quiet, also when the friend's song changes.
        let mut p = inside();
        assert_eq!(p.step(&here("a2", 70_000, false), 1_080_000, LONG), Step::Wait);
        p.theirs.hear(&told("b", 1_090_000, true));
        assert_eq!(p.step(&here("a2", 70_000, false), 1_100_000, LONG), Step::Wait);
        // Back with play: where the friend is.
        assert_eq!(p.step(&here("a2", 70_500, true), 1_120_000, LONG), Step::Play(30_500));
        // The same with the song still on: at once, and with the friend's own
        // pause meanwhile.
        let mut p = inside();
        assert_eq!(p.step(&here("a2", 70_000, false), 1_080_000, LONG), Step::Wait);
        p.theirs.hear(&told("a", 1_081_000, false));
        p.theirs.hear(&told("a", 1_085_000, true));
        assert_eq!(p.step(&here("a2", 70_300, true), 1_090_000, Duration::from_secs(9)), Step::Seek(86_500));
        assert_eq!(p.step(&here("a2", 86_500, true), 1_091_000, Duration::from_secs(1)), Step::Wait);
        // Another song, or another device.
        assert_eq!(inside().step(&here("mine", 1_000, true), 1_080_000, LONG), Step::Leave);
        assert_eq!(inside().step(&Here { away: true, ..here("a2", 1, false) }, 1_080_000, LONG), Step::Leave);
    }

    #[test]
    fn an_odd_beginning_is_not_trusted() {
        let joins = |at, playing| {
            let mut p = Pace::default();
            p.theirs.hear(&told("a", at, playing));
            p
        };
        // Almost over: the next one is worth the wait.
        assert_eq!(joins(1_000_000, true).step(&Here::default(), 1_198_000, LONG), Step::Wait);
        // It began longer ago than it lasts, so there was a pause.
        let mut p = joins(1_000_000, true);
        assert_eq!(p.step(&Here::default(), 1_400_000, LONG), Step::Play(0));
        assert_eq!(p.step(&here("a", 20_000, true), 1_420_000, LONG), Step::Wait);
        // Paused before anyone listened along: its place is not known.
        let mut p = joins(1_000_000, false);
        assert_eq!(p.step(&Here::default(), 1_005_000, LONG), Step::Wait);
        p.theirs.hear(&told("a", 1_010_000, true));
        assert_eq!(p.step(&Here::default(), 1_010_500, LONG), Step::Play(0));
        // A clock that is behind.
        assert_eq!(joins(1_000_000, true).step(&Here::default(), 900_000, LONG), Step::Play(0));
    }

    #[test]
    fn spotify_is_asked_often_only_at_the_end() {
        let a = told("a", 1_000_000, true);
        let wait = |now| rest(Some(&a), now, Duration::ZERO, false).as_millis();
        assert_eq!((wait(1_010_000), wait(1_195_000), wait(1_203_000)), (10_000, 5_000, 1_000));
        assert_eq!(wait(1_300_000), 10_000);
        let quiet = |secs| rest(None, 0, Duration::from_secs(secs), false).as_secs();
        assert_eq!((quiet(0), quiet(60), quiet(900)), (2, 10, 20));
        assert_eq!(rest(Some(&a), 1_203_000, Duration::ZERO, true).as_secs(), 20, "it will be said");
    }
}

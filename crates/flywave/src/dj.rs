use super::*;
use rust_glass::geometry::{lerp, smoothstep};
use flywave_core::dj::{self, URI};
use std::f32::consts::TAU;

const MINT: Color = Color::hex(0x65ded5);
const ICE: Color = Color::hex(0xd2e6ff);
const BLUE: Color = Color::hex(0x2860ba);
const DEEP: Color = Color::hex(0x153f82);
const PICK: &str = "Let DJ pick";
const SEND_TIME: f64 = 0.48;
/// Suggestions for when Spotify does not tell what the listener plays.
const SUGGESTIONS: &[&str] = &[
    "Melodic techno for a morning workout",
    "Play my old favorites",
    "Late night synthwave",
    "Find new artists I might like",
    "Chill jazz for cooking",
];
/// How long the suggestions stay as they are, in seconds.
const SUGGESTIONS_AGE: f64 = 600.;
/// About eighty sets: more than a day of the DJ.
const HEARD_LIMIT: usize = 400;
/// The DJ makes another programme every day.
const PLACE_AGE: u64 = 12 * 3600;

/// Requests in the listener's words, from their artists, the favorite first.
/// `turn` gives others each time, always beginning with one of the first three.
///
/// The DJ takes the words literally: "energy for the afternoon, with X" plays X
/// in turns with any energetic song, so they ask for songs like those of X.
fn suggestions(artists: &[String], hour: u32, turn: usize) -> Vec<String> {
    let mut out = Vec::new();
    if !artists.is_empty() {
        let a = |i: usize| artists[(turn % 3 + i) % artists.len()].as_str();
        let moment = match hour {
            5..=11 => "Happy songs like the ones by {artist}",
            12..=18 => "Upbeat songs like the ones by {artist}",
            19..=23 => "Party songs like the ones by {artist}",
            _ => "Calm songs like the ones by {artist}",
        };
        out.push(tf(moment, &[("artist", a(0))]));
        if artists.len() > 2 {
            out.push(tf("Mix hits by {a} and {b}", &[("a", a(1)), ("b", a(2))]));
        }
        out.push(tf("Something like {artist}", &[("artist", a(3))]));
        out.push(tf("New artists similar to {artist}", &[("artist", a(4))]));
        if artists.len() > 6 {
            out.push(tf("Mix hits by {a} and {b}", &[("a", a(5)), ("b", a(6))]));
        }
        out.push(tr("Play my old favorites").to_owned());
        out.push(tr("Find new artists I might like").to_owned());
    } else {
        out.extend(SUGGESTIONS.iter().map(|s| tr(s).to_owned()));
    }
    out
}

/// The hour on the listener's clock.
pub fn local_hour() -> u32 {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetLocalTime(time: *mut [u16; 8]);
        }
        let mut time = [0u16; 8];
        // SAFETY: SYSTEMTIME is eight 16-bit numbers; the fifth is the hour.
        unsafe { GetLocalTime(&mut time) };
        u32::from(time[4])
    }
    #[cfg(not(windows))]
    {
        (unix_now() / 3600 % 24) as u32
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Why the DJ begins another set, which decides its words.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Turn {
    /// Nothing of the DJ was playing.
    Start,
    /// The listener wants something else.
    Jump,
    /// The set before is over.
    Follow,
}

/// What the DJ says after the last song.
fn ending(tracks: &[Track]) -> Option<Track> {
    tracks.last().filter(|t| t.narration.is_some()).cloned()
}

/// What the DJ says before a set.
fn words(turn: Turn, farewell: Option<Track>, page: &dj::Page) -> Vec<Track> {
    let intro = page.tracks.iter().take_while(|t| t.narration.is_some());
    match (turn, &page.jump) {
        (Turn::Jump, Some(jump)) => vec![jump.clone()],
        (Turn::Follow, _) => farewell.into_iter().chain(intro.cloned()).collect(),
        _ => intro.cloned().collect(),
    }
}

struct Job {
    rx: mpsc::Receiver<Result<dj::Page, &'static str>>,
    append: bool,
    /// A set of the DJ's programme for Soloist. With `append` it only waits
    /// until the one that plays is over.
    set: bool,
    revision: u64,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.task.abort()
    }
}

/// The DJ's answer to a request, spoken here before Soloist plays the songs.
struct Intro {
    /// Its first words, which arrive before the songs.
    early: mpsc::Receiver<Track>,
    voices: std::collections::VecDeque<Track>,
    clip: Option<Clip>,
    songs: Option<Vec<Track>>,
    /// It has spoken, so what played before is over.
    begun: bool,
    skipped: bool,
}

struct Clip {
    uri: String,
    /// The player's counters when it was sent, which move when it ends.
    serials: (u64, u64, u64),
    sent: Instant,
    started: bool,
}

/// Soloist takes about this long to play, so it is asked before the voice ends.
const LEAD_MS: u64 = 450;

fn serials(s: &flywave_player::PlayerState) -> (u64, u64, u64) {
    (s.finished_serial, s.empty_next_serial, s.error_serial)
}

impl Clip {
    fn over(&mut self, s: &flywave_player::PlayerState, lead: u64) -> bool {
        let here = s.now_playing.as_ref().is_some_and(|t| t.uri == self.uri);
        self.started |= here && s.playing;
        if serials(s) != self.serials || self.started && !here {
            return true;
        }
        if !self.started {
            return self.sent.elapsed() > Duration::from_secs(5);
        }
        lead > 0 && s.is_playing() && s.duration_ms > 0 && s.position_ms + lead >= s.duration_ms
    }
}

#[derive(Clone, PartialEq)]
enum Feed {
    Line(String),
    Thinking,
}

pub struct PanelState {
    pub open: bool,
    /// Opened by the click of this frame, which must not close it again.
    just_opened: bool,
    pub editing: bool,
    pub anchor: Rect,
    pub bounds: Rect,
    draft: String,
    job: Option<Job>,
    applying: Option<(u64, Option<usize>)>,
    next: Option<dj::Cursor>,
    refill_for: Option<(u64, String)>,
    advance_from: Option<(String, usize)>,
    skip_pending: bool,
    segment: Option<usize>,
    prompt: String,
    old_prompt: Option<String>,
    prompt_at: f64,
    feed: Feed,
    old_feed: Option<Feed>,
    feed_at: f64,
    last_clip: String,
    suggestion: usize,
    /// The artists on the listener's profile and the credits of their last songs.
    tastes: (Vec<(String, String)>, Vec<String>),
    /// How many liked songs the suggestions were made with.
    liked: usize,
    suggestions: Vec<String>,
    /// When the suggestions were made; before that there are none.
    suggested_at: Option<f64>,
    intro: Option<Intro>,
    /// The next set, ready to begin at once.
    ready: Option<dj::Page>,
    turn: Turn,
    /// What the DJ says when the set that plays is over.
    farewell: Option<Track>,
    /// Not before this is the next set asked for again.
    retry_at: Option<Instant>,
    /// A set could not be loaded and is being asked for again.
    retried: bool,
    clock: f64,
}

impl Default for PanelState {
    fn default() -> Self {
        Self {
            open: false,
            just_opened: false,
            editing: false,
            anchor: Rect::default(),
            bounds: Rect::default(),
            draft: String::new(),
            job: None,
            applying: None,
            next: None,
            refill_for: None,
            advance_from: None,
            skip_pending: false,
            segment: None,
            prompt: String::new(),
            old_prompt: None,
            prompt_at: -1.,
            feed: Feed::Line(tr("DJ X here. What can I play for you?").into()),
            old_feed: None,
            feed_at: -1.,
            last_clip: String::new(),
            suggestion: 0,
            tastes: Default::default(),
            liked: 0,
            suggestions: Vec::new(),
            suggested_at: None,
            intro: None,
            ready: None,
            turn: Turn::Start,
            farewell: None,
            retry_at: None,
            retried: false,
            clock: 0.,
        }
    }
}

impl PanelState {
    /// Whether a click let go at `at` leaves the panel. Asked once per frame.
    fn dismissed_by(&mut self, at: Option<Vec2>) -> bool {
        !std::mem::take(&mut self.just_opened)
            && self.open
            && at.is_some_and(|p| !self.bounds.contains(p) && !self.anchor.contains(p))
    }
    pub fn busy(&self) -> bool {
        self.job.is_some() || self.applying.is_some()
    }
    pub(crate) fn waiting(&self) -> bool {
        matches!(self.applying, Some((_, None))) || self.job.as_ref().is_some_and(|j| !j.append)
    }
    pub fn cancel(&mut self) {
        if self.feed == Feed::Thinking {
            self.feed = Feed::Line(tr("Request canceled.").into());
            self.old_feed = None;
            self.feed_at = -1.;
        }
        self.job = None;
        self.intro = None;
        self.farewell = None;
        self.applying = None;
        self.next = None;
        self.refill_for = None;
        self.advance_from = None;
        self.skip_pending = false;
        self.segment = None;
    }
    /// Whether the DJ answers a request in its voice, before the songs.
    pub fn introducing(&self) -> bool {
        self.intro.as_ref().is_some_and(|i| i.begun)
    }
    #[cfg(test)]
    pub fn suggested(&self) -> &[String] {
        &self.suggestions
    }
    #[cfg(test)]
    pub fn tasted(&self) -> bool {
        !self.tastes.0.is_empty()
    }
    #[cfg(test)]
    pub fn said(&self) -> &str {
        match &self.feed {
            Feed::Line(text) => text,
            Feed::Thinking => "",
        }
    }
    pub fn speaking(&self) -> bool {
        self.intro.as_ref().is_some_and(|i| i.clip.is_some())
    }
    /// The songs of a request are over and the DJ chooses again.
    pub fn request_done(&mut self) {
        if !self.waiting() {
            self.prompt.clear();
            self.old_prompt = None;
            self.feed = Feed::Line(tr("Your set is ready.").into());
            self.old_feed = None;
        }
    }
    fn show_feed(&mut self, now: f64, feed: Feed) {
        if self.feed == feed {
            return;
        }
        self.old_feed = Some(std::mem::replace(&mut self.feed, feed));
        self.feed_at = now;
    }
    fn show_prompt(&mut self, now: f64, text: &str) {
        if text.is_empty() {
            return;
        }
        let old = std::mem::replace(&mut self.prompt, text.to_owned());
        self.old_prompt =
            (!old.is_empty() && now - self.prompt_at >= SEND_TIME * 0.8).then_some(old);
        self.prompt_at = now;
    }
    fn spoken(&mut self, now: f64, track: &Track) {
        if let Some(clip) = &track.narration {
            if track.uri != self.last_clip || self.feed == Feed::Thinking {
                self.show_feed(now, Feed::Line(clip.text.to_string()));
                self.last_clip = track.uri.clone();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_click_that_opens_the_dj_from_the_sidebar_does_not_close_it() {
        let mut panel = PanelState { bounds: rect(300., 200., 452., 404.), ..Default::default() };
        let sidebar = Some(vec2(60., 400.));
        (panel.open, panel.just_opened) = (true, true);
        assert!(!panel.dismissed_by(sidebar));
        assert!(!panel.dismissed_by(None));
        assert!(!panel.dismissed_by(Some(vec2(400., 300.))));
        assert!(panel.dismissed_by(sidebar), "the next click outside closes it");
    }

    #[test]
    fn replacing_an_in_flight_prompt_doesnt_flash_it_in_the_final_slot() {
        let mut panel = PanelState::default();
        panel.show_prompt(1., PICK);
        panel.show_prompt(2., "Morning jazz");
        assert_eq!(panel.old_prompt.as_deref(), Some(PICK));
        panel.show_prompt(2.1, "Late night jazz");
        assert!(panel.old_prompt.is_none());
        assert_eq!(panel.prompt, "Late night jazz");
        assert_eq!(panel.prompt_at, 2.1);
    }

    #[test]
    fn suggestions_come_from_what_the_listener_plays() {
        let artists: Vec<String> = ["A1", "B2", "C3", "D4", "E5", "F6", "G7"].map(Into::into).into();
        let night = suggestions(&artists, 2, 0);
        assert_eq!(night[0], "Calm songs like the ones by A1");
        assert_eq!(night[1], "Mix hits by B2 and C3");
        assert_ne!(night[0], suggestions(&artists, 9, 0)[0]);
        assert_ne!(night, suggestions(&artists, 2, 1));
        assert!(night.iter().all(|s| s.chars().count() <= 500 && !s.contains('{')));
        // One artist is not mixed with itself.
        assert!(suggestions(&artists[..1], 9, 5).iter().all(|s| !s.starts_with("Mix")));
        assert_eq!(suggestions(&[], 9, 3), SUGGESTIONS);
        assert!(local_hour() < 24);
    }

    #[test]
    fn the_dj_says_what_fits_the_moment() {
        let say = |uri: &str| Track {
            uri: uri.into(),
            narration: Some(dj::Clip::from_mp3(Vec::new(), uri.into())),
            ..Default::default()
        };
        let song = Track { uri: "song".into(), ..Default::default() };
        let mut page = dj::Page {
            tracks: vec![say("hello"), say("intro"), song, say("outro")],
            next: None,
            missed_voice: false,
            jump: Some(say("jump")),
        };
        let said = |turn, page: &dj::Page| {
            words(turn, Some(say("bye")), page).iter().map(|t| t.uri.clone()).collect::<Vec<_>>()
        };
        assert_eq!(said(Turn::Start, &page), ["hello", "intro"]);
        assert_eq!(said(Turn::Jump, &page), ["jump"]);
        assert_eq!(said(Turn::Follow, &page), ["bye", "hello", "intro"]);
        page.jump = None;
        assert_eq!(said(Turn::Jump, &page), ["hello", "intro"]);
    }

    #[test]
    fn a_clip_is_over_when_it_ends_but_not_when_paused() {
        let mut state = flywave_player::PlayerState::default();
        let mut clip = Clip {
            uri: "voice".into(),
            serials: serials(&state),
            sent: Instant::now(),
            started: false,
        };
        assert!(!clip.over(&state, 0)); // not there yet
        state.now_playing = Some(Track {
            uri: "voice".into(),
            ..Default::default()
        });
        (state.playing, state.position_ms, state.duration_ms) = (true, 1000, 3000);
        assert!(!clip.over(&state, LEAD_MS));
        state.position_ms = 2700;
        assert!(!clip.over(&state, 0) && clip.over(&state, LEAD_MS));
        state.paused = true;
        assert!(!clip.over(&state, LEAD_MS));
        (state.paused, state.playing) = (false, false);
        state.finished_serial += 1;
        assert!(clip.over(&state, 0));
    }

    #[test]
    fn cancel_clears_thinking_and_keeps_draft() {
        let mut panel = PanelState {
            draft: "Next request".into(),
            applying: Some((1, None)),
            ..Default::default()
        };
        panel.show_feed(1., Feed::Thinking);
        assert!(panel.waiting());
        panel.cancel();
        assert!(!panel.busy() && panel.feed != Feed::Thinking);
        assert_eq!(panel.draft, "Next request");
    }
}

impl Desk {
    #[cfg(test)]
    pub fn dj_ask(&mut self, ctx: &mut Context, text: &str) {
        self.dj_load(ctx, false, Some(text.into()));
    }
    fn dj_load(&mut self, ctx: &mut Context, more: bool, prompt: Option<String>) {
        let cursor = if more { self.dj.next.clone() } else { None };
        if !more {
            if prompt
                .as_ref()
                .is_some_and(|p| p.chars().count() > 500 || p.chars().any(char::is_control))
            {
                self.dj.show_feed(
                    ctx.time,
                    Feed::Line(tr("Enter a request of up to 500 characters.").into()),
                );
                return;
            }
            self.dj
                .show_prompt(ctx.time, prompt.as_deref().unwrap_or(tr(PICK)));
            if prompt.is_some() {
                self.dj.draft.clear();
            }
            self.dj.show_feed(ctx.time, Feed::Thinking);
            self.v.pending_play = None;
            self.dj.skip_pending = false;
            self.dj.advance_from = None;
            self.dj_intro_stop();
            if prompt.is_none() && self.hosted() {
                self.dj.clock = ctx.time;
                self.v.started = true;
                // Also while the DJ speaks or its song is on the way.
                let on = self.audio.context_uri == URI && self.audio.now_playing.is_some();
                self.dj_turn(if on { Turn::Jump } else { Turn::Start });
                return;
            }
        }
        let api = self.jobs.api.clone();
        let market = self.v.market.clone();
        let heard = self.extra.dj_heard.clone();
        let (tx, rx) = mpsc::channel();
        let mut early = None;
        if self.hosted() && prompt.is_some() && !self.extra.skip_dj_speech {
            let (say, hear) = mpsc::channel();
            early = Some(say);
            self.dj.intro = Some(Intro {
                early: hear,
                voices: Default::default(),
                clip: None,
                songs: None,
                begun: false,
                skipped: false,
            });
        }
        let task = tokio::spawn(async move {
            let result = tokio::time::timeout(Duration::from_secs(40), async {
                if let Some(page) = cursor {
                    page.load(&api).await
                } else if let Some(q) = prompt {
                    dj::request(&api, &market, &q, early).await
                } else {
                    dj::pick(&api, None, &heard, true).await
                }
            })
            .await
            .unwrap_or(Err(tr("Spotify DJ timed out. Try again.")));
            let _ = tx.send(result);
        });
        let revision = self
            .dj
            .applying
            .map_or(self.audio.context_revision, |(n, _)| n.wrapping_add(1));
        self.dj.job = Some(Job {
            rx,
            append: more,
            set: false,
            revision,
            task,
        });
    }

    /// Begins another set of the DJ's programme in Soloist.
    fn dj_turn(&mut self, turn: Turn) {
        let time = self.dj.clock;
        self.dj.turn = turn;
        self.dj.retried = false;
        self.dj_note_programme();
        self.dj.next = None;
        if let Some(page) = self.dj.ready.take() {
            self.dj.job = None;
            self.dj_play_set(page, time);
            return;
        }
        self.dj.show_feed(time, Feed::Thinking);
        match self.dj.job.as_mut().filter(|j| j.set) {
            // It was on its way already.
            Some(job) => job.append = false,
            None => self.dj_ask_set(false),
        }
    }
    fn dj_ask_set(&mut self, ahead: bool) {
        let api = self.jobs.api.clone();
        let heard = self.extra.dj_heard.clone();
        let (place, at) = &self.extra.dj_place;
        let fresh = unix_now().saturating_sub(*at) < PLACE_AGE;
        let from = fresh.then(|| dj::Cursor::at(place)).flatten();
        let greet = !ahead && self.dj.turn == Turn::Start;
        let jobs = self.jobs.clone();
        let (tx, rx) = mpsc::channel();
        let task = tokio::spawn(async move {
            let wait = Duration::from_secs(40);
            let find = async {
                let mut heard = heard;
                if heard.is_empty() {
                    // The first time here: what played elsewhere counts too.
                    let recents = load_recents(&Pathfinder::new(jobs.api.clone()), 0, 50).await;
                    heard = recents.map(|r| r.items).unwrap_or_default().into_iter()
                        .map(|i| i.uri)
                        .collect();
                }
                dj::pick(&api, from, &heard, greet).await
            };
            let result = tokio::time::timeout(wait, find)
                .await
                .unwrap_or(Err("Spotify DJ timed out. Try again."));
            let _ = tx.send(result);
        });
        self.dj.job = Some(Job {
            rx,
            append: ahead,
            set: true,
            revision: 0,
            task,
        });
    }
    /// Says the words of a set and then plays its songs.
    fn dj_play_set(&mut self, page: dj::Page, time: f64) {
        self.dj_heard(&page.tracks);
        let name = page.tracks.iter().find(|t| t.narration.is_some());
        let name = name.map_or("", |t| t.artist_names.as_str());
        if !matches!(name, "" | "DJ" | "Spotify DJ") {
            self.extra.dj_name = name.to_owned();
        }
        let place = page.next.as_ref().and_then(|c| c.place());
        self.extra.dj_place = (place.unwrap_or_default().to_owned(), unix_now());
        self.save();
        let farewell = std::mem::replace(&mut self.dj.farewell, ending(&page.tracks));
        let voices = words(self.dj.turn, farewell, &page);
        if self.extra.skip_dj_speech || voices.is_empty() {
            let text = voices.last().and_then(|t| t.narration.as_ref());
            let text = text.map_or_else(|| tr("Your set is ready.").into(), |c| c.text.to_string());
            self.dj.show_feed(time, Feed::Line(text));
            self.dj_hosted_request(&page.tracks);
            return;
        }
        self.dj.intro = Some(Intro {
            early: mpsc::channel().1,
            voices: voices.into(),
            clip: None,
            songs: Some(page.tracks),
            begun: false,
            skipped: false,
        });
        // Now, so that there is no moment in which nothing is about to play.
        self.dj_intro_tick(time);
    }
    /// Remembers the songs of the DJ's programme, so that it does not repeat.
    fn dj_heard(&mut self, tracks: &[Track]) {
        let songs = tracks.iter().filter(|t| t.narration.is_none());
        self.dj_heard_uris(songs.map(|t| t.uri.clone()).collect());
    }
    /// The same for a programme this app did not start, as from the phone: what
    /// played, and the rest of the set that plays.
    fn dj_note_programme(&mut self) {
        let Some(cluster) = self.v.connect.cluster.as_ref() else { return };
        let p = &cluster.player;
        if p.context_uri != URI {
            return;
        }
        let spoken = |t: &&connect::RemoteTrackView| hosted::narration(&t.metadata, &t.uri);
        let rest = p.next.iter().take_while(|t| !spoken(t));
        let played = p.prev.iter().chain([&p.track]).filter(|t| !spoken(t));
        let songs = played.chain(rest).map(|t| t.uri.clone());
        let songs = songs.filter(|u| u.starts_with("spotify:track:")).collect();
        self.dj_heard_uris(songs);
    }
    fn dj_heard_uris(&mut self, songs: Vec<String>) {
        let heard = &mut self.extra.dj_heard;
        for uri in songs {
            heard.retain(|u| *u != uri);
            heard.push(uri);
        }
        let extra = heard.len().saturating_sub(HEARD_LIMIT);
        heard.drain(..extra);
    }
    /// The set that plays is over: the DJ goes on by itself.
    pub fn dj_follow(&mut self, skipped: bool) {
        self.dj.request_done();
        if skipped {
            self.dj.farewell = None;
        }
        self.dj_turn(Turn::Follow);
    }
    /// Gets the next set while this one plays, to begin it without a wait.
    fn dj_look_ahead(&mut self) {
        let quiet = self.dj.job.is_none() && self.dj.intro.is_none() && self.v.starting.is_none();
        if quiet
            && self.dj.ready.is_none()
            && self.playing_here()
            && self.dj_hosted_list()
            && self.dj.retry_at.is_none_or(|t| Instant::now() >= t)
        {
            self.dj_ask_set(true);
        }
    }

    fn dj_greeting(&self) -> String {
        let greeting = tr("DJ X here. What can I play for you?");
        match self.extra.dj_name.as_str() {
            "" => greeting.to_owned(),
            name => greeting.replace("DJ X", name),
        }
    }
    /// Whether the panel still shows only its greeting.
    pub fn dj_greeted(&self) -> bool {
        matches!(&self.dj.feed, Feed::Line(line) if line == tr("DJ X here. What can I play for you?")
            || *line == self.dj_greeting())
    }
    /// Says the greeting and the suggestions in the language chosen now.
    pub fn dj_translate(&mut self, greeted: bool) {
        if greeted {
            self.dj.feed = Feed::Line(self.dj_greeting());
        }
        self.dj.suggestions.clear();
    }
    /// What the listener plays, for the suggestions.
    pub fn dj_tastes(&mut self, artists: Vec<(String, String)>, songs: Vec<String>) {
        self.dj.tastes = (artists, songs);
        self.dj.suggestions.clear();
    }
    fn dj_suggest(&mut self, now: f64) {
        if self.dj.suggested_at.is_none_or(|t| now - t > SUGGESTIONS_AGE) {
            // At first they were asked for when the app opened.
            if self.dj.suggested_at.is_some() || self.dj.tastes.0.is_empty() {
                self.jobs.tastes();
            }
            self.dj.suggested_at = Some(now);
            self.dj.suggestions.clear();
        }
        let page = self.pages.get(&Route::item(LIKED)).cloned();
        let liked: &[Track] = match page.as_deref() {
            Some(Page::List(l)) => &l.tracks,
            _ => &[],
        };
        // The liked songs can arrive after the panel opened.
        if self.dj.suggestions.is_empty() || self.dj.liked == 0 && !liked.is_empty() {
            let mut artists = worker::favorites(liked, &self.dj.tastes.0, &self.dj.tastes.1);
            artists.retain(|(_, uri)| !self.artist_blocked(uri));
            let names: Vec<String> = artists.into_iter().map(|(name, _)| name).collect();
            let turn = (unix_now() / SUGGESTIONS_AGE as u64) as usize;
            self.dj.liked = liked.len();
            self.dj.suggestions = suggestions(&names, local_hour(), turn);
            self.dj.suggestion = 0;
        }
    }

    /// Soloist always starts the DJ's programme from the top, the same songs all
    /// day. So the app goes through it, set by set: it says the DJ's words and
    /// then sends the songs as a list, the same as for a written request. `ctx`
    /// is missing while the window is hidden.
    pub fn dj_hosted_tick(&mut self, ctx: Option<&mut Context>) {
        if !self.hosted() {
            return;
        }
        let time = ctx.as_ref().map_or(self.dj.feed_at, |c| c.time);
        self.dj.clock = time;
        self.v.empty_next_serial = self.local.empty_next_serial;
        let greeting = tr("DJ X here. What can I play for you?");
        if !self.extra.dj_name.is_empty() && self.dj.feed == Feed::Line(greeting.to_owned()) {
            self.dj.feed = Feed::Line(self.dj_greeting());
        }
        self.dj_hosted_poll();
        self.dj_answer(ctx, time);
        self.dj_intro_tick(time);
        self.dj_look_ahead();
    }
    fn dj_answer(&mut self, ctx: Option<&mut Context>, time: f64) {
        let Some(job) = &self.dj.job else { return };
        let result = match job.rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err(tr("DJ stopped responding. Try again.")),
        };
        let (set, ahead) = (job.set, job.append);
        self.dj.job = None;
        self.dj.retry_at = None;
        match result {
            Ok(page) if ahead => self.dj.ready = Some(page),
            Ok(page) if set => self.dj_play_set(page, time),
            Err(_) if ahead => {
                self.dj.retry_at = Some(Instant::now() + Duration::from_secs(30));
            }
            Err(e) if set && e != dj::UNAVAILABLE && !self.dj.retried => {
                self.dj.retried = true;
                self.dj_ask_set(false);
            }
            Err(e) if set && e != dj::UNAVAILABLE => {
                // Better the programme from its top than silence.
                self.dj
                    .show_feed(time, Feed::Line(tr("Your set is ready.").into()));
                self.dj_hosted_programme();
            }
            Ok(page) => {
                self.dj.next = None;
                self.dj.farewell = ending(&page.tracks);
                if let Some(intro) = self.dj.intro.as_mut() {
                    intro.voices.extend(intro.early.try_iter());
                    let words = page.tracks.iter().take_while(|t| t.narration.is_some());
                    intro.voices.extend(words.cloned());
                    if intro.begun || !intro.voices.is_empty() {
                        intro.songs = Some(page.tracks);
                        return;
                    }
                    self.dj.intro = None;
                }
                let text = page
                    .tracks
                    .iter()
                    .find_map(|t| t.narration.as_ref())
                    .map_or_else(|| tr("Your set is ready.").to_owned(), |c| c.text.to_string());
                self.dj.show_feed(time, Feed::Line(text));
                self.dj_hosted_request(&page.tracks);
            }
            Err(e) => {
                let message = tr(e);
                self.dj.next = None;
                self.dj_intro_stop();
                if e == dj::UNAVAILABLE {
                    self.set_dj_access(false);
                }
                self.dj.show_feed(time, Feed::Line(message.to_owned()));
                if let Some(ctx) = ctx.filter(|_| !self.dj.open) {
                    ctx.toast(Some(Icon::Warning), message)
                }
            }
        }
    }

    /// Says the DJ's answer clip by clip, then plays the songs.
    fn dj_intro_tick(&mut self, time: f64) {
        let skip = self.extra.skip_dj_speech;
        let Some(intro) = self.dj.intro.as_mut() else {
            return;
        };
        intro.voices.extend(intro.early.try_iter());
        if skip || intro.skipped {
            intro.voices.clear();
        }
        let ready = intro.voices.is_empty() && intro.songs.is_some();
        if let Some(clip) = intro.clip.as_mut() {
            // On repeat the voice would start again: then it is not cut short.
            let once = self.local.repeat == RepeatMode::Off;
            let lead = if ready && once { LEAD_MS } else { 0 };
            if !skip && !intro.skipped && !clip.over(&self.local, lead) {
                return;
            }
            intro.clip = None;
            if lead == 0 || skip || intro.skipped {
                self.player.send(PlayerCommand::SetPaused(true));
            }
        }
        if let Some(mut voice) = intro.voices.pop_front() {
            let first = !std::mem::replace(&mut intro.begun, true);
            intro.clip = Some(Clip {
                uri: voice.uri.clone(),
                serials: serials(&self.local),
                sent: Instant::now(),
                started: false,
            });
            if first && self.audio.is_playing() {
                self.pause_active();
            }
            self.v.starting = None;
            self.v.parked = None;
            self.v.started = true;
            self.dj.spoken(time, &voice);
            voice.title = tr("DJ is speaking").into();
            voice.artist_names = self.dj_name().to_owned();
            self.player.play_context(
                tr("Spotify DJ").into(),
                hosted::VOICE.into(),
                vec![voice],
                0,
            );
        } else if let Some(songs) = intro.songs.take() {
            self.dj.intro = None;
            self.dj_hosted_request(&songs);
        }
    }
    /// Goes straight to the songs, or to waiting for them.
    pub fn dj_intro_skip(&mut self) {
        if let Some(intro) = self.dj.intro.as_mut() {
            intro.skipped = true;
        }
    }
    /// Ends the answer without its songs.
    pub fn dj_intro_stop(&mut self) {
        if self.dj.intro.take().is_some_and(|i| i.clip.is_some()) {
            self.player.send(PlayerCommand::SetPaused(true));
        }
    }

    fn dj_hosted_poll(&mut self) {
        let speaking = self
            .playing_here()
            .then(|| self.audio.now_playing.as_ref())
            .flatten()
            .filter(|t| t.narration.is_some())
            .map(|t| t.uri.clone());
        if let Some(uri) = speaking {
            if self.extra.skip_dj_speech && self.audio.playing && self.dj.last_clip != uri {
                self.skip(1);
            }
            self.dj.last_clip = uri;
        } else {
            self.dj.last_clip.clear();
        }
        self.dj_hosted_follow();
    }

    pub fn dj_tick(&mut self, ctx: &mut Context) {
        if self.hosted() {
            self.dj_hosted_tick(Some(ctx));
            return;
        }
        let active = self.remote_target().is_none() && self.audio.context_uri == URI;
        if self.local.empty_next_serial != self.v.empty_next_serial {
            self.v.empty_next_serial = self.local.empty_next_serial;
            if active {
                let current = self
                    .audio
                    .now_playing
                    .as_ref()
                    .map(|t| (t.uri.clone(), self.audio.context_index));
                if !self.dj.waiting() && current.is_some() {
                    self.dj.advance_from = current.clone();
                    self.dj.refill_for = current.map(|(uri, _)| (self.audio.context_revision, uri));
                    self.dj_load(ctx, true, None);
                } else if self.dj.waiting() {
                    self.dj.advance_from = current;
                }
                ctx.toast(Some(Icon::Info), tr("Loading more music from DJ…"));
            } else if self.remote_target().is_none() {
                ctx.toast(Some(Icon::Info), tr("No more tracks in the queue."));
            }
        }
        // A fade can leave the previous queue visible for several UI frames.
        if let Some((revision, added)) = self.dj.applying {
            if revision == self.audio.context_revision {
                return;
            }
            self.dj.applying = None;
            if !active || self.audio.context_revision != revision.wrapping_add(1) {
                self.dj.cancel();
                return;
            }
            self.dj.segment = added.map(|n| self.audio.context_len.saturating_sub(n));
            if let Some((uri, index)) = self.dj.advance_from.take() {
                // A track that ended while the page loaded is already advancing
                // inside the player; only skip here if the current track is still playing.
                if self.audio.context_index == index
                    && self
                        .audio
                        .now_playing
                        .as_ref()
                        .is_some_and(|t| t.uri == uri)
                {
                    if self.audio.upcoming.is_empty() {
                        ctx.toast(Some(Icon::Info), tr("DJ found no playable tracks."));
                    } else {
                        self.player.next();
                    }
                }
            }
        }
        if active && !self.dj.waiting() {
            if let Some(t) = self.audio.now_playing.as_ref() {
                self.dj.spoken(ctx.time, t)
            }
        }
        if let Some(job) = &self.dj.job {
            if job.revision != self.audio.context_revision || (job.append && !active) {
                self.dj.cancel();
                return;
            }
            let result = match job.rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => Err(tr("DJ stopped responding. Try again.")),
            };
            let append = job.append;
            let revision = job.revision;
            self.dj.job = None;
            match result {
                Ok(mut page) => {
                    self.dj_heard(&page.tracks);
                    for track in page.tracks.iter_mut().filter(|t| t.narration.is_some()) {
                        track.title = tr("DJ is speaking").into();
                    }
                    self.dj.applying = Some((revision, append.then_some(page.tracks.len())));
                    self.dj.next = page.next;
                    self.dj.refill_for = None;
                    if page.missed_voice && !self.extra.skip_dj_speech {
                        ctx.toast(
                            Some(Icon::Info),
                            tr("Some DJ speech is unavailable. Music will continue."),
                        )
                    }
                    if append {
                        self.player.send(PlayerCommand::AppendDj {
                            revision,
                            tracks: page.tracks,
                        });
                    } else {
                        self.v.started = true;
                        self.dj.segment = None;
                        if self.extra.skip_dj_speech {
                            if let Some(t) = page.tracks.iter().find(|t| t.narration.is_some()) {
                                self.dj.spoken(ctx.time, t);
                            }
                        }
                        if page.tracks.first().is_some_and(|t| t.narration.is_none()) {
                            self.dj
                                .show_feed(ctx.time, Feed::Line(tr("Your set is ready.").into()));
                        }
                        self.player.play_context(
                            tr("Spotify DJ").into(),
                            URI.into(),
                            page.tracks,
                            0,
                        );
                    }
                }
                Err(e) => {
                    // `flywave_core::dj` reports fixed English messages.
                    let message = tr(e);
                    if append {
                        self.dj.next = None
                    }
                    if e == dj::UNAVAILABLE {
                        self.set_dj_access(false);
                    }
                    self.dj.show_feed(ctx.time, Feed::Line(message.to_owned()));
                    self.dj.skip_pending = false;
                    self.dj.advance_from = None;
                    if !self.dj.open {
                        ctx.toast(Some(Icon::Warning), message)
                    }
                }
            }
            return;
        }
        if !active {
            self.dj.cancel();
            return;
        }
        if self.dj.skip_pending
            && self
                .audio
                .upcoming
                .iter()
                .any(|u| u.track.narration.is_none())
        {
            self.dj.skip_pending = false;
            if self
                .audio
                .now_playing
                .as_ref()
                .is_some_and(|t| t.narration.is_some())
            {
                self.dj_skip_speech(ctx)
            }
        }
        // A transferred DJ queue has no local page cursor. Start one continuation
        // when it runs out, keeping the current track and any transferred songs.
        let current = self
            .audio
            .now_playing
            .as_ref()
            .map(|t| t.uri.clone())
            .unwrap_or_default();
        if self.dj.refill_for.as_ref().is_some_and(|(revision, uri)| {
            *revision != self.audio.context_revision || *uri != current
        }) {
            self.dj.refill_for = None;
        }
        let low = self
            .audio
            .context_len
            .saturating_sub(self.audio.context_index)
            <= 7;
        if self.dj.next.is_some() && self.audio.playing && low {
            self.dj_load(ctx, true, None);
        } else if self.dj.next.is_none()
            && self.dj.advance_from.is_none()
            && !self.dj.waiting()
            && !self.audio.paused
            && !self.audio.audio_loading
            && self.audio.now_playing.is_some()
            && self.audio.upcoming.is_empty()
            && self.dj.refill_for.is_none()
        {
            self.dj.refill_for = Some((self.audio.context_revision, current));
            self.dj_load(ctx, true, None);
        }
    }
    pub fn set_dj_access(&mut self, allowed: bool) {
        if self.dj_access == Some(allowed) {
            return;
        }
        if !allowed {
            self.dj_close();
        }
        self.dj_access = Some(allowed);
        self.extra.dj_access = Some(allowed);
        self.save();
    }
    /// A finished exchange with the DJ, for the pictures in the README.
    #[cfg(test)]
    pub fn dj_example(&mut self, now: f64, asked: &str, answer: &str) {
        self.open_dj();
        self.dj.show_prompt(now, asked);
        self.dj.show_feed(now, Feed::Line(answer.into()));
    }
    pub fn open_dj(&mut self) {
        self.dj.open = true;
        self.dj.just_opened = true;
        self.v.search_history_open = false;
        self.v.menu = None;
    }
    fn dj_close(&mut self) {
        self.dj.open = false;
        self.dj.editing = false;
    }
    pub fn dj_escape(&mut self, ctx: &mut Context) {
        self.dj_close();
        ctx.set_focus(None);
    }
    pub fn dj_skip_speech(&mut self, ctx: &mut Context) {
        if self.hosted() {
            if self.playing_here() || self.dj.introducing() {
                self.skip(1);
            }
            return;
        }
        if let Some(i) = self
            .audio
            .upcoming
            .iter()
            .position(|u| u.track.narration.is_none())
        {
            self.player.play_upcoming(i)
        } else if self.dj.job.is_some() || self.dj.applying.is_some() || self.dj.next.is_some() {
            self.dj.skip_pending = true;
            if self.dj.job.is_none() && self.dj.applying.is_none() {
                self.dj_load(ctx, true, None)
            }
        } else {
            self.dj_load(ctx, false, None)
        }
    }
    pub fn dj_pick(&mut self, ctx: &mut Context) {
        if self.dj.waiting() {
            return;
        }
        if self.hosted() {
            self.dj_load(ctx, false, None);
            return;
        }
        if let Some(segment) = self
            .dj
            .segment
            .filter(|i| self.audio.context_uri == URI && *i > self.audio.context_index)
        {
            if let Some(index) = self.audio.upcoming.iter().position(
                |u| matches!(u.source,flywave_player::UpcomingSource::Context(n) if n>=segment),
            ) {
                let voice = self
                    .audio
                    .upcoming
                    .get(index)
                    .is_some_and(|u| u.track.narration.is_some());
                self.dj.show_prompt(ctx.time, tr(PICK));
                self.dj.show_feed(
                    ctx.time,
                    if voice {
                        Feed::Thinking
                    } else {
                        Feed::Line(tr("Your set is ready.").into())
                    },
                );
                self.player.play_upcoming(index);
                return;
            }
        }
        self.dj_load(ctx, false, None)
    }
    pub fn dj_button(&mut self, a: Rect) {
        self.dj.anchor = a.shrink(2.);
    }
    pub fn dj_panel(&mut self, ctx: &mut Context) {
        if self.dj_access != Some(true) {
            return;
        }
        let id = Id::new("dj-chat");
        let t = if self.extra.reduce {
            self.dj.open as u8 as f32
        } else {
            let tuning = if self.dj.open {
                Tuning::new(0.60, 0.88)
            } else {
                Tuning::new(0.48, 0.90)
            };
            ctx.animate_bool(id.with("split"), self.dj.open, tuning)
                .clamp(0., 1.)
        };
        let home = self.dj.anchor;
        let layer = ctx.layer(id, Order::Popover);
        let w = 452.;
        let h = (ctx.screen.height() - 171.).clamp(340., 404.);
        let x = (home.center().x - w * 0.5).clamp(14., (ctx.screen.right() - w - 14.).max(14.));
        let target = rect(x, home.center().y - 62. - h, w, h);
        let spread = smoothstep(0.14, 1., t);
        let seed = home.width() * 0.5;
        let size = Vec2::splat(seed).lerp(vec2(w, h), spread);
        let bottom = lerp(
            home.center().y + seed * 0.5,
            home.top() - 3.,
            smoothstep(0., 0.38, t),
        ) - (home.top() - 3. - target.bottom()) * smoothstep(0.38, 1., t);
        let a = rect(
            lerp(home.center().x, target.center().x, spread) - size.x / 2.,
            bottom - size.y,
            size.x,
            size.y,
        );
        if self.dj.open {
            self.dj.bounds = a;
        }
        let radius = (30. + 26. * (1. - spread)).min(size.y * 0.5);
        let anchor = Color::hex(0x095bb5).fade(0.88);
        let tint = anchor.lerp(BLUE.fade(0.94), smoothstep(0.22, 0.55, t));
        let mut shapes = vec![GlassShape::new(home, Corner::Capsule).tint(Some(anchor))];
        if t > 0. {
            shapes.push(GlassShape::new(a, radius).tint(Some(tint)));
        }
        // Keep a neck rooted at the lower edge even when the panel is clamped
        // off-center. Retract its tip into the panel during the last few pixels.
        let pull = smoothstep(0.82, 1., t);
        let fuse = 24. * smoothstep(0., 0.32, t) * (1. - pull);
        if t > 0.38 && t < 1. {
            let x = home.center().x.clamp(a.left() + radius, a.right() - radius);
            let width = lerp(10., 19., smoothstep(0.38, 0.65, t)) * (1. - 0.75 * pull);
            let reach = smoothstep(0.38, 0.52, t) * (1. - smoothstep(0.9, 1., t));
            let tip = lerp(bottom - 26., home.top() + 2., reach);
            let top = bottom - 38.;
            let neck = rect(x - width * 0.5, top, width, tip - top);
            shapes.push(GlassShape::new(neck, Corner::Capsule).tint(Some(tint)));
        }
        let mut glass = Glass::group(shapes, ctx.theme.regular).fuse(fuse);
        ctx.prepare_glass(id, &mut glass, false);
        let mut ui = Ui::new(ctx, layer, id, a);
        ui.surface = Surface::Glass { dark: 1. };
        ui.painter().glass(&glass);
        let speaking = self
            .audio
            .now_playing
            .as_ref()
            .is_some_and(|t| t.narration.is_some());
        let live = speaking && self.audio.is_playing();
        let level = ui.ctx.animate(
            id.with("voice"),
            if speaking && !self.extra.reduce {
                self.audio.dj_level
            } else {
                0.
            },
            Tuning::new(0.095, 1.),
        );
        if !self.extra.reduce && (live || self.dj.waiting()) {
            ui.ctx.request_repaint_after(Duration::from_millis(32));
        }
        let motion = if self.extra.reduce {
            0.
        } else if self.dj.waiting() {
            ui.ctx.time as f32
        } else if speaking {
            self.audio.position_ms as f32 / 1000.
        } else {
            0.
        };
        // The bottom of the layout contains the dark input well. Never let
        // it paint through the seed while it is still inside the DJ button.
        if bottom < home.top() {
            ui.interact(id.with("block"), a, Sense::Hover);
            ui.opacity = smoothstep(0., 9., home.top() - bottom);
            ui.painter().gradient(
                a,
                radius,
                BLUE.fade(0.66 * spread),
                Color::hex(0x1e4f9b).fade(0.86 * spread),
                vec2(0.24, 1.),
            );
            // The content is already laid out inside the liquid; the moving glass
            // outline reveals it instead of crossfading the whole panel in.
            let mask =
                ui.painter()
                    .add_mask(a, radius, false, rust_glass::paint::Feather::default());
            ui.mask = mask;
            ui.enabled = true;
            ui.clip = a.shrink(4.);
            let area = rect(a.center().x - w / 2., a.bottom() - h, w, h);
            let head = sub(area, 18., 13., w - 36., 36.);
            // Spotify gives each account its own DJ.
            let name = match self.extra.dj_name.as_str() {
                "" => tr("DJ X").to_owned(),
                name => name.to_owned(),
            };
            jellyfish(
                &mut ui,
                vec2(head.left() + 18., head.center().y),
                31.,
                motion,
                level,
            );
            text(
                &mut ui,
                sub(head, 44., 0., 86., 36.),
                &name,
                17.,
                Weight::Bold,
                WHITE,
            );
            let label = tr("Auto-skip voice");
            let row = sub(head, head.width() - 226., 0., 172., 36.);
            let caption = sub(row, 0., 0., 121., 36.);
            text(&mut ui, caption, label, 15., Weight::Medium, WHITE);
            let clicked = hit(&mut ui, "auto-label", caption, label).0.clicked();
            if clicked {
                self.extra.skip_dj_speech = !self.extra.skip_dj_speech;
            }
            let toggle = ui.in_rect("auto", sub(row, 121., 4.5, 51., 27.), |ui| {
                ui.add(
                    Toggle::new(&mut self.extra.skip_dj_speech).tint(accent_color())
                        .tint(MINT)
                        .scale(0.85),
                )
            });
            ui.ctx.access_label(toggle.id, label);
            if clicked || toggle.changed() {
                if self.extra.skip_dj_speech && speaking {
                    self.dj_skip_speech(ui.ctx)
                }
                self.player
                    .send(PlayerCommand::SkipDjSpeech(self.extra.skip_dj_speech));
                self.save();
            }
            if icon(
                &mut ui,
                "fold",
                sub(head, head.width() - 36., 0., 36., 36.),
                Icon::ChevronDown,
                tr("Collapse DJ"),
                false,
            ) {
                self.dj_escape(ui.ctx)
            }
            let chat = sub(area, 20., 58., w - 40., h - 221.);
            let actions = sub(area, 18., h - 151., w - 36., 70.);
            self.dj_actions(&mut ui, actions, speaking);
            let input = sub(area, 12., h - 66., w - 24., 54.);
            let send = sub(input, input.width() - 47., 7., 40., 40.);
            self.dj_input(&mut ui, input, send);
            self.dj_messages(&mut ui, chat, send.center());
            if !self.dj.open {
                // Content stays fully painted while the liquid recedes, but
                // blocks its own widgets so a hidden control cannot fire.
                ui.interact(id.with("closing"), a, Sense::Hover);
            }
        }
        // The anchor is the topmost, stable hit on the DJ layer. This keeps
        // rapid open/close clicks reliable throughout the liquid motion.
        ui.enabled = true;
        ui.clip = Rect::EVERYTHING;
        ui.mask = 0;
        ui.opacity = 1.;
        let (r, hov) = hit(&mut ui, "dj", home, tr("Spotify DJ"));
        let down = press(&mut ui, &r);
        let visual = home.shrink(down * 2.);
        ui.painter().gradient(
            visual,
            Corner::Capsule,
            Color::hex(0x398dff).fade(0.36),
            Color::hex(0x0350aa).fade(0.55),
            vec2(0.3, 1.),
        );
        if hov > 0.002 {
            ui.painter()
                .fill(visual, Corner::Capsule, Color::white(0.09 * hov));
        }
        jellyfish(
            &mut ui,
            visual.center(),
            visual.width() * 0.74,
            motion,
            level,
        );
        if r.hovered && !self.dj.open {
            tooltip(ui.ctx, r.id, home, tr("Spotify DJ"));
        }
        if r.clicked() {
            if self.dj.open {
                self.dj_escape(ui.ctx)
            } else {
                ui.ctx.set_focus(None);
                self.open_dj()
            }
        }
    }
    fn dj_messages(&mut self, ui: &mut Ui, a: Rect, origin: Vec2) {
        let now = ui.ctx.time;
        let reduce = ui.ctx.theme.reduce_motion;
        let duration = if reduce { 0.12 } else { SEND_TIME };
        let prompt_x = if self.dj.prompt_at < 0. {
            1.
        } else {
            ((now - self.dj.prompt_at) / duration).clamp(0., 1.) as f32
        };
        let feed_x = if reduce || self.dj.feed_at < 0. {
            1.
        } else {
            ((now - self.dj.feed_at) / 0.38).clamp(0., 1.) as f32
        };
        let prompt_out = smoothstep(0., if reduce { 0.5 } else { 0.32 }, prompt_x);
        let feed_out = smoothstep(0., 0.30, feed_x);
        let feed_in = if self.dj.feed_at < 0. {
            1.
        } else {
            smoothstep(0.06, 0.58, feed_x)
        };
        if prompt_x < 1. || feed_x < 1. {
            ui.ctx.request_repaint();
        }
        if !reduce && matches!(self.dj.feed, Feed::Thinking) {
            ui.ctx.request_repaint_after(Duration::from_millis(16));
        }
        let has_prompt = !self.dj.prompt.is_empty() || self.dj.old_prompt.is_some();
        let prompt_y = if has_prompt { 42. } else { 0. };
        ui.in_rect("messages", a, |ui| {
            ui.clip = ui.clip.intersect(a);
            let reply = sub(a, 0., prompt_y, a.width(), a.height() - prompt_y);
            if feed_out < 1. {
                if let Some(old) = &self.dj.old_feed {
                    draw_feed(ui, reply, old, 1. - feed_out, -10. * feed_out, now, reduce);
                }
            }
            draw_feed(
                ui,
                reply,
                &self.dj.feed,
                feed_in,
                12. * (1. - feed_in),
                now,
                reduce,
            );
        });
        // Paint above the input and action cards, still inside the panel mask.
        let slot = sub(a, 0., 1., a.width(), 36.);
        if prompt_out >= 1. {
            self.dj.old_prompt = None;
        } else if let Some(old) = &self.dj.old_prompt {
            let offset = if reduce { 0. } else { -7. * prompt_out };
            draw_prompt(
                ui,
                slot.translate(vec2(0., offset)),
                old,
                origin,
                1.,
                1. - prompt_out,
            );
        }
        if !self.dj.prompt.is_empty() {
            let (flight, alpha) = if reduce {
                (1., smoothstep(0.35, 1., prompt_x))
            } else {
                (prompt_x, smoothstep(0., 0.12, prompt_x))
            };
            draw_prompt(ui, slot, &self.dj.prompt, origin, flight, alpha);
        }
        if reduce || feed_x >= 1. {
            self.dj.old_feed = None;
        }
    }
    fn dj_actions(&mut self, ui: &mut Ui, a: Rect, speaking: bool) {
        self.dj_suggest(ui.ctx.time);
        let first = sub(a, 0., 0., 121., a.height());
        let skip = speaking && !self.extra.skip_dj_speech;
        let label = if skip { tr("Skip speech") } else { tr(PICK) };
        let (r, hover) = hit(ui, "pick", first, label);
        let d = press(ui, &r);
        ui.painter().fill(
            first.shrink(d * 2.),
            16.,
            Color::white(0.135 + hover * 0.09),
        );
        jellyfish(ui, vec2(first.center().x, first.top() + 21.), 23., 0., 0.);
        center(
            ui,
            sub(first, 0., 37., 121., 24.),
            label,
            14.,
            Weight::Bold,
            WHITE,
        );
        if r.clicked() {
            if skip {
                self.dj_skip_speech(ui.ctx)
            } else {
                self.dj_pick(ui.ctx)
            }
        }
        let next = sub(a, a.width() - 35., 16., 36., 38.);
        if icon(
            ui,
            "suggestions",
            next,
            Icon::ChevronRight,
            tr("More requests"),
            false,
        ) {
            self.dj.suggestion = (self.dj.suggestion + 1) % self.dj.suggestions.len();
        }
        let card = sub(a, 131., 0., a.width() - 170., a.height());
        let query = self.dj.suggestions[self.dj.suggestion].clone();
        let (r, h) = hit(ui, ("suggestion", self.dj.suggestion), card, &query);
        let ease = ui.ctx.animate_bool(
            ui.make_id(("suggest", self.dj.suggestion)),
            true,
            Tuning::SMOOTH,
        );
        ui.painter().fill(card, wing(16.), Color::white(0.035 + h * 0.08));
        ui.painter()
            .stroke(card, wing(16.), 1., Color::white(0.24 + h * 0.16));
        let layout = ui.layout_text(
            &query,
            &TextStyle::new(15.)
                .weight(Weight::Medium)
                .wrap(card.width() - 28.),
        );
        ui.painter().text(
            vec2(
                (card.left() + 14. + (1. - ease) * 10.).round(),
                (card.center().y - layout.size.y / 2.).round(),
            ),
            &layout,
            ICE,
        );
        if r.clicked() && !self.dj.waiting() {
            self.dj_load(ui.ctx, false, Some(query));
            // This one is asked for: offer another.
            self.dj.suggestion = (self.dj.suggestion + 1) % self.dj.suggestions.len();
        }
    }
    fn dj_input(&mut self, ui: &mut Ui, a: Rect, button: Rect) {
        let busy = self.dj.waiting();
        let enter = self.dj.open
            && self.dj.editing
            && !busy
            && ui.ctx.input.key(Key::Enter)
            && ui.ctx.input.preedit.is_none();
        // One shape holds the text and the button, and all of it takes clicks.
        let on = |ui: &mut Ui, what: &str, now: bool| {
            let id = ui.make_id(("bar", what));
            ui.ctx.animate_bool(id, now, Tuning::new(0.2, 1.)).clamp(0., 1.)
        };
        let over = ui.ctx.input.pointer.is_some_and(|p| a.contains(p));
        let hover = on(ui, "hover", over && self.dj.open);
        let focus = on(ui, "focus", self.dj.editing);
        ui.painter()
            .fill(a, Corner::Capsule, DEEP.lerp(BLUE, 0.16 * hover * (1. - focus)).fade(0.96));
        ui.painter().stroke(
            a,
            Corner::Capsule,
            1. + 0.5 * focus,
            ICE.fade(0.14 + 0.1 * hover).lerp(MINT.fade(0.75), focus),
        );
        let field = sub(a, 8., 0., button.left() - a.left() - 14., a.height());
        let (accent, height) = (ui.ctx.theme.accent, ui.ctx.theme.control_height);
        ui.ctx.theme.accent = MINT;
        ui.ctx.theme.control_height = field.height();
        let r = ui.in_rect("prompt", field, |ui| {
            ui.add(
                TextEdit::new(&mut self.dj.draft)
                    .hint(tr("Ask DJ for music…"))
                    .width(field.width())
                    .bare(),
            )
        });
        ui.ctx.theme.accent = accent;
        ui.ctx.theme.control_height = height;
        self.dj.editing = self.dj.open && r.focused;
        let ready = !busy && !self.dj.draft.trim().is_empty();
        let t = ui
            .ctx
            .animate_bool(ui.make_id("to-send"), ready, Tuning::new(0.18, 0.87))
            .clamp(0., 1.);
        let label = if busy {
            tr("DJ is choosing music")
        } else {
            tr("Send request")
        };
        let (r, h) = hit(ui, "action", button, label);
        let d = press(ui, &r);
        let b = button.expand((h - 2. * d) * t);
        if busy {
            ui.painter().fill(b, Corner::Capsule, Color::white(0.15));
            ui.painter()
                .stroke(b, Corner::Capsule, 1., Color::white(0.16));
            let c = b.center();
            let spin = if ui.ctx.theme.reduce_motion {
                0.
            } else {
                ((ui.ctx.time * 1.65) % 1.) as f32 * TAU
            };
            ui.painter()
                .arc(c, 9.5, 2.4, 0., TAU, Color::white(0.16), Color::white(0.16));
            ui.painter()
                .arc(c, 9.5, 2.4, spin, 1.85, MINT, Color::hex(0xc1e7ff));
        } else {
            ui.painter()
                .fill(b, Corner::Capsule, Color::white(0.1 + 0.06 * h).lerp(MINT, t));
            ui.painter().icon(
                b.center(),
                21. + h * t,
                Icon::ArrowUp,
                Color::white(0.65).lerp(DEEP, t),
            );
        }
        if ready && (enter || r.clicked()) {
            self.dj_load(ui.ctx, false, Some(self.dj.draft.trim().to_owned()));
        } else if r.hovered && (ready || busy) {
            tooltip(ui.ctx, r.id, button, label)
        }
    }
    /// Closes the panel when a click lands outside it. The click that hit a
    /// player control is allowed to complete first.
    pub fn dj_dismiss(&mut self, ctx: &mut Context) {
        let click = ctx.input.pointer.filter(|_| ctx.input.released);
        if self.dj.dismissed_by(click) {
            self.dj_close()
        }
    }
}

fn draw_prompt(ui: &mut Ui, area: Rect, s: &str, origin: Vec2, t: f32, alpha: f32) {
    if alpha <= 0.002 || area.width() < 1. {
        return;
    }
    // A long request gets smaller letters before it is cut.
    let room = area.width() - 42. - 30.;
    let mut size = 15.;
    let mut layout = ui.layout_text(s, &TextStyle::new(size).weight(Weight::Medium));
    while layout.size.x > room && size > 12.5 {
        size -= 0.5;
        layout = ui.layout_text(s, &TextStyle::new(size).weight(Weight::Medium));
    }
    let width = (layout.size.x.ceil() + 30.).clamp(44., area.width() - 42.);
    let rise = 1. - (1. - smoothstep(0., 0.84, t)).powi(2);
    let open = smoothstep(0.24, 0.81, t);
    let bounce = smoothstep(0.56, 0.76, t) * (1. - smoothstep(0.76, 1., t));
    let w = lerp(18., width, open) + 5. * bounce;
    let h = lerp(18., 36., rise) + 9. * (rise - open) - 3. * bounce;
    let right = lerp(origin.x + 9., area.right(), rise);
    let y = lerp(origin.y, area.center().y, rise) - 4. * bounce;
    let bubble = rect(right - w, y - h * 0.5, w, h);
    let base = ui.opacity;
    ui.opacity = base * alpha;
    let mut p = ui.painter();
    if t < 0.8 {
        let ripple = smoothstep(0., 0.38, t);
        p.stroke(
            Rect::from_center_size(origin, Vec2::splat(35. + 22. * ripple)),
            Corner::Capsule,
            2.,
            MINT.fade(0.6 * (1. - ripple)),
        );
        for (lag, drift, size) in [(0.04, -28., 12.), (0.10, 9., 8.), (0.16, -12., 6.)] {
            let u = smoothstep(lag, lag + 0.62, t);
            let arc = (u * TAU * 0.5).sin().max(0.);
            let dest = vec2(right - w * 0.24, y);
            let pos = origin.lerp(dest, u) + vec2(drift * arc, 0.);
            let drop = Rect::from_center_size(pos, vec2(size, size * (1. + arc)));
            p.fill(drop, Corner::Capsule, MINT.lerp(ICE, u).fade(arc));
        }
    }
    p.gradient(
        bubble,
        Corner::Capsule,
        MINT.lerp(Color::hex(0x397de2), open),
        Color::hex(0x2466cd),
        vec2(0.4, 1.),
    );
    p.stroke(bubble, Corner::Capsule, 1., ICE.fade(0.26));
    ui.opacity *= smoothstep(0.69, 0.9, t);
    let clip = ui.clip;
    ui.clip = clip.intersect(bubble.shrink(5.));
    text(
        ui,
        rect(right - width + 15., y - 18., width - 30., 36.),
        s,
        size,
        Weight::Medium,
        WHITE,
    );
    ui.clip = clip;
    ui.opacity = base;
}

fn draw_feed(ui: &mut Ui, a: Rect, feed: &Feed, alpha: f32, dy: f32, now: f64, reduce: bool) {
    if alpha <= 0.002 || a.height() < 1. {
        return;
    }
    let base = ui.opacity;
    ui.opacity = base * alpha;
    match feed {
        Feed::Thinking => draw_thinking(ui, a.translate(vec2(0., dy)), now, reduce),
        Feed::Line(s) => {
            let inner = rect(
                a.left() + 3.,
                a.top(),
                (a.width() - 22.).max(10.),
                a.height(),
            );
            let mut layout = ui.layout_text(
                s,
                &TextStyle::new(16.).weight(Weight::Bold).wrap(inner.width()),
            );
            for size in [27., 25., 23., 21., 19., 18., 17.] {
                let candidate = ui.layout_text(
                    s,
                    &TextStyle::new(size)
                        .weight(Weight::Bold)
                        .wrap(inner.width()),
                );
                if candidate.size.y <= inner.height() {
                    layout = candidate;
                    break;
                }
            }
            if layout.size.y > inner.height() {
                let id = Id::new(("dj-fit", s, inner.height().to_bits()));
                let short = ui
                    .ctx
                    .try_get::<std::rc::Rc<String>>(id)
                    .unwrap_or_else(|| {
                        let line = layout.caret(0).2;
                        let rows = (inner.height() / line).floor().max(1.);
                        let end = layout.hit(vec2(inner.width() - 24., (rows - 0.5) * line));
                        let short = std::rc::Rc::new(format!("{}…", s[..end].trim_end()));
                        ui.ctx.set(id, short.clone());
                        short
                    });
                layout = ui.layout_text(
                    &short,
                    &TextStyle::new(16.).weight(Weight::Bold).wrap(inner.width()),
                );
            }
            let old_clip = ui.clip;
            ui.clip = ui.clip.intersect(a);
            ui.painter().text(
                vec2(
                    inner.left().round(),
                    (inner.center().y - layout.size.y * 0.5 + dy).round(),
                ),
                &layout,
                WHITE,
            );
            ui.clip = old_clip;
        }
    }
    ui.opacity = base;
}

fn draw_thinking(ui: &mut Ui, a: Rect, now: f64, reduce: bool) {
    let time = if reduce { 0.35 } else { (now % 24.) as f32 };
    let cycle = time * TAU / 24.;
    let c = a.center() - vec2(0., 13.);
    let width = a.width().min(276.);
    let height = ((a.height() - 32.) * 0.35).min(29.);
    let mut p = ui.painter();
    p.shadow(
        Rect::from_center_size(c, vec2(width * 0.62, height)),
        Corner::Capsule,
        21.,
        Color::hex(0x28ebd8).fade(0.19),
    );
    for (i, color) in [Color::hex(0x54adff), Color::hex(0x38f2e7), MINT]
        .into_iter()
        .enumerate()
    {
        let k = i as f32;
        let offset = k * TAU / 3.;
        let phase = cycle * (8. + k) + offset;
        let pulse = 0.81 + 0.19 * (cycle * 5. + offset).sin();
        let head = (time * (10. + k) / 24. + k / 3.).fract();
        let point = |u: f32| {
            let envelope = (u * TAU * 0.5).sin();
            let wave = (u * TAU * (1.4 + k * 0.17) - phase).sin()
                + 0.22 * (u * TAU * 3. + cycle * 6. + offset).sin();
            c + vec2((u - 0.5) * width, wave * envelope * height * pulse)
        };
        let mut last = point(0.);
        let mut edge = last;
        for n in 1..=64 {
            let u = n as f32 / 64.;
            let next = point(u);
            let light = (1. - (u - head).abs() * 7.).max(0.).powi(2);
            let fade = (u * TAU * 0.5).sin().max(0.);
            let fold = (u * TAU * 1.75 - phase + 1.2).sin() * fade;
            let rim = next + vec2(0., fold * 6.);
            let tone = color.lerp(Color::hex(0x57ffbf), u * 0.46);
            p.line(last, next, 3. + 9. * fold.abs(), tone.fade(0.11 * fade));
            p.line(edge, rim, 1.1, tone.fade(0.5 * fade));
            p.line(
                last,
                next,
                1.3 + fade + light * 1.5,
                tone.lerp(WHITE, light).fade(fade),
            );
            last = next;
            edge = rim;
        }
        let pos = point(head);
        let fade = (head * TAU * 0.5).sin();
        p.shadow(
            Rect::from_center_size(pos, Vec2::splat(18.)),
            Corner::Capsule,
            9.,
            color.fade(0.65 * fade),
        );
        for (size, tone) in [(9., color.fade(0.42)), (4., WHITE)] {
            p.fill(
                Rect::from_center_size(pos, Vec2::splat(size)),
                Corner::Capsule,
                tone.fade(fade),
            );
        }
        if !reduce {
            for j in 1..=3 {
                let age = (head + j as f32 * 0.23).fract();
                let sparkle = point(age) - vec2(0., 4. + 7. * age);
                p.fill(
                    Rect::from_center_size(sparkle, Vec2::splat(2.)),
                    Corner::Capsule,
                    ICE.fade(0.75 * (age * TAU * 0.5).sin()),
                );
            }
        }
    }
    let label = Rect::from_center_size(c + vec2(0., height + 16.), vec2(width, 22.));
    center(ui, label, tr("Thinking…"), 15., Weight::Semibold, ICE);
}

fn jellyfish(ui: &mut Ui, c: Vec2, size: f32, time: f32, level: f32) {
    let mut p = ui.painter();
    // At rest the silhouette leans right like the DJ mark. Speech opens the
    // crease and lets the back layers ripple out from behind it.
    let segments = if size > 80. { 104 } else { 44 };
    let width = (size * 0.074).max(1.75);
    let radius = (size - width) * 0.5;
    let fold = -0.88 + 0.26 * (time * 1.65).sin() + 0.10 * (time * 2.35 + 0.6).sin();
    let swell = 0.38 + 0.22 * (time * 1.15 + 0.7).sin();
    for (i, color) in [Color::hex(0x1e95d7), Color::hex(0x1ed7bc), MINT]
        .into_iter()
        .enumerate()
    {
        let k = i as f32;
        let phase = time * 2.35 + k * 0.62;
        let dent_depth = 0.065 + 0.07 * k + level * 0.068;
        let swell_depth = 0.19 - 0.04 * k + level * 0.045;
        let mut last = None;
        for n in 0..=segments {
            let angle = n as f32 / segments as f32 * TAU;
            let dent = (5.2 * ((angle - fold - 0.05 * k).cos() - 1.)).exp();
            let swell = (2.9 * ((angle - swell - 0.05 * k).cos() - 1.)).exp();
            let r = radius
                * (1. - dent_depth * dent
                    + swell_depth * swell
                    + 0.020 * (angle * 2. + phase - 0.8).sin()
                    + level
                        * ((angle * 3. - phase * 1.45).sin() * 0.052
                            + (angle * 2. + phase).sin() * 0.038));
            let v = c + vec2(angle.cos(), angle.sin()) * r;
            if let Some(from) = last {
                p.line(from, v, width, color)
            }
            last = Some(v)
        }
    }
}

pub fn artwork(ui: &mut Ui, a: Rect, audio: &PlayerState) {
    let size = a.width().min(a.height());
    ui.painter().fill(a, size * 0.09, Color::hex(0x0b59b4));
    let (time, level) = if ui.ctx.theme.reduce_motion {
        (0., 0.)
    } else {
        (
            audio.position_ms as f32 / 1000.,
            ui.ctx.animate(
                ui.make_id("dj-amplitude"),
                audio.dj_level,
                Tuning::new(0.10, 1.),
            ),
        )
    };
    jellyfish(ui, a.center(), size * 0.74, time, level);
}

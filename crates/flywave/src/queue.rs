//! Changes to what comes next: songs taken out, moved, or added by Smart
//! Shuffle. The player only takes the whole list back, so a change is written
//! down as what it does and applied to the newest list there is.
use super::*;
use flywave_core::smart::RECOMMENDED;
use flywave_player::{UpcomingItem, UpcomingSource};

/// A change shows at once, and until the player had time to say it itself.
const UNTIL_SAID: Duration = Duration::from_secs(3);
/// Smart Shuffle adds a song after this many of the playlist.
const APART: usize = 3;
/// How far ahead its songs are put. The player learns the rest later.
const REACH: usize = 40;
/// How many songs are shown of a list that waits.
const AHEAD: usize = 64;
const TOP_UP: Duration = Duration::from_secs(5);

/// How many songs of the list the queue shows. The rest is kept, only unseen.
const SHOWN: usize = 20;
/// Goes over the next songs and says which are shown: all that the listener
/// queued, and the first ones of the list.
#[derive(Default)]
pub struct Shown(usize);
impl Shown {
    pub fn takes(&mut self, queued: bool) -> bool {
        self.0 += usize::from(!queued);
        queued || self.0 <= SHOWN
    }
}

/// A song among the next ones, as the player names it.
pub trait Coming {
    fn uri(&self) -> &str;
    fn uid(&self) -> &str;
    fn queued(&self) -> bool;
    fn recommended(uri: &str) -> Self;
}

/// A song that comes next, and where it was seen.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    at: usize,
    uri: String,
    uid: String,
    queued: bool,
}
impl Spot {
    fn of<T: Coming>(next: &[T], at: usize) -> Option<Self> {
        let t = next.get(at)?;
        Some(Self { at, uri: t.uri().into(), uid: t.uid().into(), queued: t.queued() })
    }
    /// Where it is now: songs end and others are added meanwhile.
    fn find<T: Coming>(&self, next: &[T]) -> Option<usize> {
        let same = |t: &T| t.uri() == self.uri && t.uid() == self.uid && t.queued() == self.queued;
        (0..next.len()).filter(|&i| same(&next[i])).min_by_key(|&i| i.abs_diff(self.at))
    }
}

#[derive(Clone, Debug)]
pub enum Edit {
    Remove(Vec<Spot>),
    Move { song: Spot, beside: Spot, after: bool },
    /// Songs of Smart Shuffle that were not heard yet, and the address of the
    /// list they are for.
    Blend { list: String, songs: Vec<String> },
}
impl Edit {
    /// Whether it still belongs to what plays.
    pub fn fits(&self, context: &str, shuffle: bool) -> bool {
        match self {
            // A list of the app's own was shuffled before it was sent.
            Self::Blend { list, .. } => list == context && (shuffle || context.starts_with(hosted::LIST)),
            _ => true,
        }
    }
    pub fn by_itself(&self) -> bool {
        matches!(self, Self::Blend { .. })
    }
    /// Doing it twice changes nothing more.
    pub fn apply<T: Coming>(&self, next: &mut Vec<T>) {
        match self {
            Self::Remove(songs) => {
                for song in songs {
                    if let Some(i) = song.find(next) {
                        next.remove(i);
                    }
                }
            }
            Self::Move { song, beside, after } => {
                let Some(from) = song.find(next) else {
                    return;
                };
                let moved = next.remove(from);
                let to = beside.find(next).map_or(from, |i| i + usize::from(*after));
                next.insert(to.min(next.len()), moved);
            }
            Self::Blend { songs, .. } => blend(next, songs),
        }
    }
}

fn blend<T: Coming>(next: &mut Vec<T>, songs: &[String]) {
    let there: HashSet<String> = next.iter().map(|t| t.uri().to_owned()).collect();
    let extra: HashSet<&str> = songs.iter().map(String::as_str).collect();
    let mut left = songs.iter().filter(|uri| !there.contains(*uri));
    // The first one comes soon, to show that it works.
    let (mut since, mut at) = (APART - 1, 0);
    while at < next.len().min(REACH) {
        if extra.contains(next[at].uri()) {
            since = 0;
        } else if !next[at].queued() {
            // Not right before another one.
            let near = next[at..].iter().take(APART).any(|t| extra.contains(t.uri()));
            if since >= APART && !near {
                let Some(uri) = left.next() else {
                    return;
                };
                next.insert(at, T::recommended(uri));
                since = 0;
            } else {
                since += 1;
            }
        }
        at += 1;
    }
}

/// Which of the next songs the listener can change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Nothing,
    /// The song waits to be played: its list goes to the player whole.
    Queued,
    Everything,
}

/// Smart Shuffle, for as long as its playlist plays.
pub struct Smart {
    list: String,
    /// `None` while Spotify is asked.
    songs: Option<Vec<String>>,
    heard: HashSet<String>,
    since: Instant,
    topped: Option<Instant>,
}

impl Desk {
    pub fn queue_change(&self) -> Change {
        if self.v.parked.is_some() && !self.v.started {
            Change::Queued
        } else if self.v.starting.is_some()
            || self.v.parked.is_some()
            || self.remote_target().is_none()
            || self.audio.context_uri == flywave_core::dj::URI
        {
            Change::Nothing
        } else {
            Change::Everything
        }
    }
    fn coming(&self, position: usize) -> Option<Spot> {
        use UpcomingSource as S;
        let (S::UserQueue(at) | S::Context(at) | S::Autoplay(at)) = self.audio.upcoming.get(position)?.source;
        Spot::of(&self.v.connect.cluster.as_ref()?.player.next, at)
    }
    /// Takes songs out, by their place on screen.
    pub fn queue_remove(&mut self, positions: &[usize]) {
        match self.queue_change() {
            Change::Nothing => {}
            Change::Queued => self.change_waiting(|queued| {
                let mut at = 0..;
                queued.retain(|_| !positions.contains(&at.next().unwrap_or_default()));
            }),
            Change::Everything => {
                let songs: Vec<_> = positions.iter().filter_map(|&n| self.coming(n)).collect();
                if let Some(smart) = self.v.smart.as_mut() {
                    // It does not bring them again.
                    smart.heard.extend(songs.iter().map(|s| s.uri.clone()));
                }
                self.queue_edit(Edit::Remove(songs));
            }
        }
    }
    /// Puts a song beside another one, by their places on screen.
    pub fn queue_move(&mut self, from: usize, beside: usize, after: bool) {
        match self.queue_change() {
            Change::Nothing => {}
            Change::Queued => self.change_waiting(|queued| {
                if from.max(beside) < queued.len() && from != beside {
                    let song = queued.remove(from);
                    let beside = beside - usize::from(beside > from);
                    queued.insert(beside + usize::from(after), song);
                }
            }),
            Change::Everything => {
                if let Some((song, beside)) = self.coming(from).zip(self.coming(beside)) {
                    self.queue_edit(Edit::Move { song, beside, after });
                }
            }
        }
    }
    /// Those of the song from before are still here, and go along with it.
    fn change_waiting(&mut self, change: impl FnOnce(&mut Vec<Track>)) {
        let old = self.v.queued.len();
        change(&mut self.v.queued);
        let Some(p) = self.v.parked.as_mut() else {
            return;
        };
        let shown = Arc::make_mut(&mut p.shown);
        let queued = self.v.queued.iter().enumerate().map(|(i, track)| UpcomingItem {
            source: UpcomingSource::UserQueue(i),
            track: track.clone(),
        });
        shown.upcoming = Arc::new(queued.chain(shown.upcoming.iter().skip(old).cloned()).collect());
        self.queue_kept();
    }
    fn queue_edit(&mut self, edit: Edit) {
        let Some(id) = self.remote_target().map(str::to_owned) else {
            return;
        };
        if let Some(cluster) = self.v.connect.cluster.as_mut() {
            edit.apply(&mut cluster.player.next);
        }
        self.connect.edit_queue(&id, edit.clone());
        self.v.queue_edits.push((Instant::now(), edit));
    }
    /// What the servers say can be from before the last changes.
    pub fn queue_again(&mut self) {
        self.v.queue_edits.retain(|(at, _)| at.elapsed() < UNTIL_SAID);
        if let Some(player) = self.v.connect.cluster.as_mut().map(|c| &mut c.player) {
            // The player did not hear yet that shuffle is off.
            match self.v.calmed.as_ref().filter(|(at, _)| at.elapsed() < UNTIL_SAID && player.shuffle) {
                Some((_, next)) => player.next = next.clone(),
                None => self.v.calmed = None,
            }
            for (_, edit) in &self.v.queue_edits {
                if edit.fits(&player.context_uri, player.shuffle) {
                    edit.apply(&mut player.next);
                }
            }
        }
    }

    #[cfg(test)]
    pub fn smart_due(&mut self) {
        self.v.queue_edits.clear();
        if let Some(smart) = self.v.smart.as_mut() {
            smart.topped = None;
            smart.since = Instant::now().checked_sub(Duration::from_secs(1)).unwrap_or(smart.since);
        }
    }
    #[cfg(test)]
    pub fn smart_demo(&mut self, list: &str, songs: Vec<String>) {
        let since = Instant::now();
        self.v.smart = Some(Smart {
            list: list.into(), songs: Some(songs), heard: HashSet::new(), since, topped: Some(since),
        });
    }
    pub fn smart(&self) -> bool {
        self.v.smart.is_some()
    }
    pub fn smart_loading(&self) -> bool {
        self.v.smart.as_ref().is_some_and(|s| s.songs.is_none())
    }
    /// Its songs, if it is on for this list.
    pub fn smart_songs(&self, list: &str) -> Option<&[String]> {
        self.v.smart.as_ref().filter(|s| s.list == list)?.songs.as_deref()
    }
    pub fn keep_smart(&self, list: &str) -> Option<last::KeptSmart> {
        let songs = self.smart_songs(list)?.to_vec();
        let heard = self.v.smart.as_ref()?.heard.iter().filter(|uri| songs.contains(uri)).cloned().collect();
        Some(last::KeptSmart { songs, heard })
    }
    /// It goes on when the app opens again, as shuffle does.
    pub fn recall_smart(&mut self, last: &last::Last) {
        let kept = last.smart.clone().filter(|k| self.prefs.shuffle && !k.songs.is_empty());
        self.v.smart = kept.map(|kept| Smart {
            list: last.context.clone(),
            songs: Some(kept.songs),
            heard: kept.heard.into_iter().collect(),
            since: Instant::now(),
            topped: Some(Instant::now()),
        });
    }
    /// Whether Smart Shuffle brought this song.
    pub fn recommended(&self, uri: &str) -> bool {
        let songs = self.v.smart.as_ref().and_then(|s| s.songs.as_ref());
        songs.is_some_and(|songs| songs.iter().any(|song| song == uri))
    }
    /// The button: off, shuffle and, in a playlist or Liked Songs, Smart Shuffle.
    pub fn next_shuffle(&mut self) {
        let list = &self.audio.context_uri;
        let can = self.audio.shuffle
            && self.v.smart.is_none()
            // Without songs to add, the next press is for turning it off.
            && self.v.smart_none.as_ref() != Some(list)
            && self.playing_here()
            && self.v.starting.is_none()
            && (list == LIKED || list.starts_with("spotify:playlist:"))
            && list != flywave_core::dj::URI;
        if can {
            let list = list.clone();
            self.jobs.smart(list.clone());
            // To show its order when it is turned off.
            self.ensure(&Route::item(&list));
            self.v.smart = Some(Smart {
                list,
                songs: None,
                heard: HashSet::new(),
                since: Instant::now(),
                topped: None,
            });
        } else {
            if let Some(mut p) = self.v.parked.take() {
                // Its songs go with it.
                let shown = Arc::make_mut(&mut p.shown);
                shown.upcoming = Arc::new(self.without_smart(&shown.upcoming));
                self.v.parked = Some(p);
            }
            self.v.smart_none = None;
            self.toggle_shuffle_active();
            self.end_smart();
        }
    }
    fn without_smart(&self, next: &[UpcomingItem]) -> Vec<UpcomingItem> {
        next.iter().filter(|u| !self.recommended(&u.track.uri)).cloned().collect()
    }
    /// Shuffle was turned on or off while the song waits. What comes next is
    /// shown as it will play then, once its list is there.
    pub fn order_waiting(&mut self) {
        let Some(mixed) = self.v.reorder else {
            return;
        };
        let Some(p) = self.v.parked.as_ref().filter(|p| p.shown.context_uri != flywave_core::dj::URI) else {
            self.v.reorder = None;
            return;
        };
        let (list, now) = (p.shown.context_uri.clone(), p.track.uri.clone());
        let Some(all) = self.page_songs(&list) else {
            if list == LIKED || list.starts_with("spotify:playlist:") || list.starts_with("spotify:album:") {
                self.ensure(&Route::item(&list));
            }
            return;
        };
        self.v.reorder = None;
        let next = if mixed {
            let place = all.iter().position(|t| t.uri == now);
            let mut songs: Vec<_> = all.into_iter().enumerate().filter(|(i, _)| Some(*i) != place).collect();
            mix(&mut songs);
            songs.truncate(AHEAD);
            songs.into_iter().map(from_list).collect()
        } else {
            follows(all, &now)
        };
        self.v.mixed_here = mixed.then_some(list);
        let queued = if self.v.started { 0 } else { self.v.queued.len() };
        let Some(mut p) = self.v.parked.take() else {
            return;
        };
        let shown = Arc::make_mut(&mut p.shown);
        shown.upcoming = Arc::new(shown.upcoming.iter().take(queued).cloned().chain(next).collect());
        if self.v.started {
            // Only before the first song is this said again when it plays.
            self.audio = p.shown.clone();
            if let Some((track, command)) = self.resume_command(0) {
                (p.track, p.command) = (track, command);
            }
        }
        self.v.parked = Some(p);
        self.queue_kept();
    }
    /// Shows the songs of the list in their order as soon as shuffle is turned
    /// off, and not when the player answers.
    pub fn calm(&mut self) {
        let Some(now) = self.audio.now_playing.as_ref().map(|t| t.uri.clone()) else {
            return;
        };
        // After a song from elsewhere only the player knows where it goes on.
        if !self.playing_here() || self.v.starting.is_some() || self.brought(&now) {
            return;
        }
        let list = self.audio.context_uri.clone();
        let Some(all) = self.page_songs(&list).filter(|all| all.iter().any(|t| t.uri == now)) else {
            return;
        };
        let songs: Vec<_> = follows(all, &now).into_iter().map(|u| u.track).collect();
        self.keep_names(songs.iter());
        let Some(player) = self.v.connect.cluster.as_mut().map(|c| &mut c.player) else {
            return;
        };
        player.next.retain(|t| t.queued());
        player.next.extend(songs.into_iter().map(|t| connect::RemoteTrackView {
            uri: t.uri,
            provider: "context".into(),
            ..Default::default()
        }));
        self.v.calmed = Some((Instant::now(), player.next.clone()));
    }
    /// Turns shuffle off for a list that was sent shuffled: it goes again, in
    /// its own order. `false` when Soloist shuffles by itself.
    pub fn unmix(&mut self) -> bool {
        let coming = self.v.starting.as_ref().map(|s| !s.pause);
        if !self.v.sent.mixed || self.v.parked.is_some() || coming.is_none() && !self.playing_here() {
            return false;
        }
        let Some(song) = self.audio.now_playing.clone() else {
            return false;
        };
        let foreign = self.brought(&song.uri);
        let next = self.without_smart(&self.audio.upcoming);
        self.end_smart();
        self.v.mixed_here = None;
        let audio = Arc::make_mut(&mut self.audio);
        (audio.shuffle, audio.upcoming) = (false, Arc::new(next));
        let a = self.audio.clone();
        let found = if foreign {
            // Its list does not have it, so the list begins after it.
            let shown = || a.upcoming.iter().map(|u| u.track.clone()).collect();
            let rest = self.page_songs(&a.context_uri).unwrap_or_else(shown);
            let tracks: Vec<_> = std::iter::once(song).chain(rest).collect();
            let s = hosted::Selection {
                label: &a.context_label,
                uri: &a.context_uri,
                tracks: &tracks,
                index: 0,
                position_ms: a.position_ms,
            };
            self.exact_command(&s, false)
        } else {
            self.resume_command(0)
        };
        let Some((track, command)) = found else {
            return false;
        };
        let mut shown = PlayerState::clone(&a);
        if let Some(all) = self.page_songs(&a.context_uri) {
            shown.upcoming = Arc::new(follows(all, &track.uri));
        }
        if coming.unwrap_or(a.is_playing()) {
            self.send_hosted(track, command);
            if let Some(start) = self.v.starting.as_mut() {
                start.go_on(shown.upcoming.clone());
            }
        } else {
            self.park(track, command, &shown);
        }
        true
    }
    fn end_smart(&mut self) {
        if let Some(Smart { list, songs: Some(songs), heard, .. }) = self.v.smart.take() {
            let heard = songs.into_iter().filter(|uri| heard.contains(uri));
            self.v.smart_heard.entry(list).or_default().extend(heard);
        }
        self.v.queue_edits.retain(|(_, edit)| !edit.by_itself());
    }
    /// The answer to it. Says what to tell the listener when there is none.
    pub fn smart_came(&mut self, list: &str, songs: Option<Vec<String>>) -> Option<&'static str> {
        let smart = self.v.smart.as_mut().filter(|s| s.list == list && s.songs.is_none())?;
        match songs {
            Some(mut songs) if !songs.is_empty() => {
                // Spotify names the same ones for a while, in the same order.
                mix(&mut songs);
                let before = self.v.smart_heard.entry(list.to_owned()).or_default();
                if songs.iter().all(|uri| before.contains(uri)) {
                    before.clear();
                }
                smart.heard.extend(before.iter().cloned());
                smart.songs = Some(songs);
                None
            }
            other => {
                self.v.smart = None;
                self.v.smart_none = Some(list.to_owned());
                Some(match other {
                    Some(_) => tr("Spotify has nothing to add to this playlist."),
                    None => tr("Couldn't get songs for Smart Shuffle."),
                })
            }
        }
    }
    /// Keeps some of its songs ahead. It ends with its playlist, or when
    /// shuffle is turned off anywhere.
    pub fn smart_tick(&mut self) {
        let Some(smart) = self.v.smart.as_mut() else {
            return;
        };
        if self.v.starting.is_some() || self.v.parked.is_some() || smart.since.elapsed() < Duration::from_millis(600) {
            return;
        }
        if self.audio.context_uri != smart.list || !self.audio.shuffle {
            self.end_smart();
            return;
        }
        if let Some(song) = &self.audio.now_playing {
            smart.heard.insert(song.uri.clone());
        }
        let Some(songs) = smart.songs.as_ref() else {
            return;
        };
        self.v.queue_edits.retain(|(at, _)| at.elapsed() < UNTIL_SAID);
        if smart.topped.is_some_and(|at| at.elapsed() < TOP_UP) || !self.v.queue_edits.is_empty() {
            return;
        }
        smart.topped = Some(Instant::now());
        let left: Vec<_> = songs.iter().filter(|uri| !smart.heard.contains(*uri)).cloned().collect();
        let Some(cluster) = self.v.connect.cluster.as_ref() else {
            return;
        };
        let edit = Edit::Blend { list: cluster.player.context_uri.clone(), songs: left };
        if !edit.fits(&cluster.player.context_uri, cluster.player.shuffle) {
            return;
        }
        let mut next = cluster.player.next.clone();
        let had = next.len();
        edit.apply(&mut next);
        if next.len() != had {
            self.queue_edit(edit);
        }
    }
}

fn from_list((i, track): (usize, Track)) -> UpcomingItem {
    UpcomingItem { source: UpcomingSource::Context(i), track }
}
/// What comes after a song in its list. One from elsewhere has no place in it,
/// so the list begins.
fn follows(all: Vec<Track>, now: &str) -> Vec<UpcomingItem> {
    let after = all.iter().position(|t| t.uri == now).map_or(0, |i| i + 1);
    all.into_iter().enumerate().skip(after).take(AHEAD).map(from_list).collect()
}

/// Shuffles them, in another way each time.
pub fn mix<T>(songs: &mut [T]) {
    use std::hash::BuildHasher;
    let chance = std::collections::hash_map::RandomState::new();
    for last in (1..songs.len()).rev() {
        songs.swap(last, chance.hash_one(last) as usize % (last + 1));
    }
}

/// The song that was dragged and the one it landed beside, from the places the
/// songs had before, in their new order.
pub fn landed(order: &[usize]) -> Option<(usize, usize, bool)> {
    let mut before = order.to_vec();
    before.sort_unstable();
    let first = (0..order.len()).find(|&i| order[i] != before[i])?;
    let down = order.get(first) == before.get(first + 1);
    let song = if down { before[first] } else { order[first] };
    let at = order.iter().position(|&n| n == song)?;
    match at {
        0 => order.get(1).map(|&n| (song, n, false)),
        _ => Some((song, order[at - 1], true)),
    }
}

impl Coming for connect::RemoteTrackView {
    fn uri(&self) -> &str {
        &self.uri
    }
    fn uid(&self) -> &str {
        &self.uid
    }
    fn queued(&self) -> bool {
        self.provider == "queue"
    }
    fn recommended(uri: &str) -> Self {
        Self {
            uri: uri.into(),
            uid: smart_uid(uri),
            provider: "context".into(),
            metadata: HashMap::from([("provider".into(), RECOMMENDED.into())]),
            ..Default::default()
        }
    }
}
/// A row of its own, which does not say a place in a list of the app.
pub fn smart_uid(uri: &str) -> String {
    format!("smart-{}", uri.rsplit(':').next().unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use connect::RemoteTrackView as Song;

    fn next(names: &str) -> Vec<Song> {
        // A capital letter is a song of the queue.
        let song = |(i, c): (usize, char)| Song {
            uri: format!("spotify:track:{}", c.to_ascii_lowercase()),
            uid: format!("{c}{i}"),
            provider: if c.is_uppercase() { "queue" } else { "context" }.into(),
            ..Default::default()
        };
        names.chars().enumerate().map(song).collect()
    }
    fn names(next: &[Song]) -> String {
        let name = |s: &Song| {
            let c = s.uri.chars().last().unwrap();
            if s.queued() { c.to_ascii_uppercase() } else { c }
        };
        next.iter().map(name).collect()
    }

    #[test]
    fn a_change_finds_its_song_in_a_newer_list() {
        let seen = next("ABcdef");
        let spot = |i| Spot::of(&seen, i).unwrap();
        let mut now = seen.clone();
        now.remove(0);
        let out = Edit::Remove(vec![spot(1), spot(3)]);
        out.apply(&mut now);
        assert_eq!(names(&now), "cef");
        out.apply(&mut now);
        assert_eq!(names(&now), "cef", "once is enough");
        let up = Edit::Move { song: spot(5), beside: spot(2), after: false };
        up.apply(&mut now);
        up.apply(&mut now);
        assert_eq!(names(&now), "fce");
        Edit::Move { song: spot(5), beside: spot(4), after: true }.apply(&mut now);
        assert_eq!(names(&now), "cef");
        // The song beside it ended.
        Edit::Move { song: spot(4), beside: spot(0), after: true }.apply(&mut now);
        assert_eq!(names(&now), "cef");
    }
    #[test]
    fn the_queue_shows_all_that_was_added_and_some_of_the_list() {
        let mut shown = Shown::default();
        let next = std::iter::repeat_n(true, 30).chain(std::iter::repeat_n(false, 50));
        assert_eq!(next.filter(|queued| shown.takes(*queued)).count(), 30 + SHOWN);
    }
    #[test]
    fn one_of_two_copies_goes() {
        let seen = next("abab");
        let mut now = seen.clone();
        Edit::Remove(vec![Spot::of(&seen, 2).unwrap()]).apply(&mut now);
        assert_eq!(now.iter().map(|s| s.uid.as_str()).collect::<Vec<_>>(), ["a0", "b1", "b3"]);
    }
    #[test]
    fn a_dragged_song_is_told_by_the_new_order() {
        assert_eq!(landed(&[4, 5, 6]), None);
        assert_eq!(landed(&[6, 4, 5]), Some((6, 4, false)));
        assert_eq!(landed(&[5, 6, 4]), Some((4, 6, true)));
        assert_eq!(landed(&[4, 7, 5, 6]), Some((7, 4, true)));
        assert!(matches!(landed(&[5, 4]), Some((4, 5, true) | (5, 4, false))));
    }
    #[test]
    fn recommendations_go_between_the_songs() {
        let extra: Vec<_> = ["x", "y", "z"].map(|n| format!("spotify:track:{n}")).into();
        let edit = Edit::Blend { list: "list".into(), songs: extra };
        assert!(edit.fits("list", true) && !edit.fits("other", true) && !edit.fits("list", false));
        let mut now = next("Aabcdefgh");
        edit.apply(&mut now);
        // The queue is the listener's own, and stays first.
        assert_eq!(names(&now), "Aaxbcdyefgzh");
        assert_eq!(now[2].metadata.get("provider").map(String::as_str), Some(RECOMMENDED));
        edit.apply(&mut now);
        assert_eq!(names(&now), "Aaxbcdyefgzh", "again and again");
        // As songs end and the player learns of others, more are added.
        let mut later = next("bcdefghi");
        later.insert(3, Song::recommended("spotify:track:y"));
        let songs = vec!["spotify:track:y".into(), "spotify:track:z".into()];
        Edit::Blend { list: "list".into(), songs }.apply(&mut later);
        assert_eq!(names(&later), "bcdyefgzhi");
        let mut none = next("abcdef");
        Edit::Blend { list: "list".into(), songs: Vec::new() }.apply(&mut none);
        assert_eq!(names(&none), "abcdef");
    }
}

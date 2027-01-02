use super::*;
pub use crate::i18n::Language;
pub use flywave_core::spclient::AudioQuality;

pub const LIKED: &str = COLLECTION_TRACKS_URI;
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Route {
    Home(String),
    Search(String),
    Library(String),
    Item(String, u64),
    Recents(u64),
    Settings,
    Profile,
    Lyrics(String),
    User(String),
    /// What the bell shows. Never a page of its own.
    News,
    /// Neither is this one: it is in a menu beside that.
    Friends,
    /// What the listener played most lately, part of their own page.
    Month,
    /// What Spotify tells the listener, in the bell.
    Notices,
    /// To invite to a Blend, or an invitation from somebody.
    Blend(String),
}
impl Route {
    pub fn home() -> Self {
        Self::Home(String::new())
    }
    pub fn library() -> Self {
        Self::Library(String::new())
    }
    pub fn item(u: &str) -> Self {
        Self::Item(if u == LIKED_SONGS_URI { LIKED } else { u }.into(), 0)
    }
    pub fn uri(&self) -> &str {
        match self {
            Self::Item(u, _) | Self::Library(u) => u,
            _ => "",
        }
    }
    pub fn link(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        if let Some(id) = flywave_core::blend::invitation_in(raw) {
            return Some(Self::Blend(id));
        }
        let uri = if let Some(link) = raw.strip_prefix("https://open.spotify.com/") {
            let mut parts = link
                .split(['?', '#'])
                .next()?
                .trim_matches('/')
                .split('/')
                .rev();
            let id = parts.next()?;
            format!("spotify:{}:{id}", parts.next()?)
        } else {
            raw.to_owned()
        };
        let mut parts = uri.split(':');
        if parts.next() != Some("spotify") {
            return None;
        }
        let k = parts.next()?;
        let id = parts.next()?;
        if id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
        {
            return None;
        }
        if k == "user" && parts.next() == Some("folder") {
            return Some(Self::Library(uri));
        }
        if k == "user" {
            return Some(Self::User(uri));
        }
        matches!(
            k,
            "track"
                | "playlist"
                | "artist"
                | "album"
                | "episode"
                | "show"
                | "collection"
                | "audiobook"
                | "chapter"
        )
        .then(|| {
            Self::item(
                &uri.replace("spotify:audiobook:", "spotify:show:")
                    .replace("spotify:chapter:", "spotify:episode:"),
            )
        })
    }
}

#[derive(Clone)]
pub enum Page {
    Home(HomeData),
    Browse(Vec<BrowseCard>),
    Search(SearchData, Vec<Card>),
    Library(LibraryV3),
    List(PlaylistPage),
    Album(AlbumPage),
    Artist(ArtistPage),
    Show(ShowPage, Vec<Track>),
    Episode(podcast::Episode),
    Track(Track),
    Recent(RecentsPage),
    Profile(actions::UserProfile),
    Lyrics(lyrics::Lyrics),
    User(UserProfileView),
    News(Vec<Release>),
    Friends(Vec<flywave_core::friends::Friend>),
    Month(flywave_core::month::Month),
    Blend(flywave_core::blend::Invitation),
    Notices(flywave_core::notices::Notices),
}
impl Page {
    pub fn playback(&self) -> Option<(&str, &str, &[Track])> {
        Some(match self {
            Self::List(p) => (item_title(&p.uri, &p.title), &p.uri, &p.tracks),
            Self::Album(p) => (&p.title, &p.uri, &p.tracks),
            Self::Artist(p) => (&p.name, &p.uri, &p.top_tracks),
            Self::Show(p, ts) => (&p.show.name, &p.show.uri, ts),
            Self::Track(t) => (&t.title, &t.uri, std::slice::from_ref(t)),
            Self::Search(s, _) => (tr("Search"), "", &s.tracks),
            _ => return None,
        })
    }
    pub fn color(&self) -> Option<u32> {
        match self {
            Self::List(p) => p.color,
            Self::Album(p) => p.color,
            Self::Artist(p) => p.color,
            Self::Show(p, _) => p.show.color,
            Self::Episode(e) => e.color,
            Self::Track(t) => t.color,
            Self::User(p) => p.color,
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Pane {
    #[default]
    None,
    Queue,
    Lyrics,
    Connect,
    AudioOutput,
    Details,
}
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Transition {
    #[default]
    None,
    Reveal,
    Slide(f32),
    SlideX(f32),
    Morph,
}
pub const MORPH_DURATION: f64 = 0.26;
pub const SPINNER_FADE: f64 = 0.26;
#[derive(Clone)]
pub struct CoverMorph {
    pub art: ImageSet,
    pub round: bool,
    pub fallback: Icon,
    pub from: Rect,
    pub to: Rect,
    pub dest_route: Route,
    pub at: f64,
    pub reverse: bool,
}
#[derive(Clone)]
pub struct MorphBack {
    pub origin: Route,
    pub dest: Route,
    pub art: ImageSet,
    pub round: bool,
    pub fallback: Icon,
    pub card: Rect,
    pub hero: Option<Rect>,
}
#[derive(Clone)]
pub struct ArtistModal {
    pub uri: String,
    pub gallery: usize,
    pub pending: Option<usize>,
    pub dir: f32,
    pub at: f64,
    pub opened: f64,
    pub closing_at: Option<f64>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FpsLimit {
    Fps60,
    Fps90,
    #[default]
    #[serde(alias = "Monitor")]
    Adaptive,
}
impl FpsLimit {
    pub fn interval(self) -> Option<std::time::Duration> {
        match self {
            Self::Fps60 => Some(std::time::Duration::from_micros(16_666)),
            Self::Fps90 => Some(std::time::Duration::from_micros(11_111)),
            Self::Adaptive => None,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CloseBehavior {
    #[default]
    MinimizeToTray,
    Quit,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaylistSort {
    #[default]
    Custom,
    Title,
    Artist,
    Album,
    Added,
    Duration,
}
impl PlaylistSort {
    pub fn default_desc(self) -> bool {
        matches!(self, Self::Added)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PlaylistSortSetting {
    pub key: PlaylistSort,
    pub desc: bool,
}
impl PlaylistSortSetting {
    pub fn new(key: PlaylistSort) -> Self {
        Self {
            key,
            desc: key.default_desc(),
        }
    }
}
pub const PLAYLIST_SORTS: [PlaylistSort; 6] = [
    PlaylistSort::Custom,
    PlaylistSort::Title,
    PlaylistSort::Artist,
    PlaylistSort::Album,
    PlaylistSort::Added,
    PlaylistSort::Duration,
];
pub const LIKED_SORTS: [PlaylistSort; 5] = [
    PlaylistSort::Added,
    PlaylistSort::Title,
    PlaylistSort::Artist,
    PlaylistSort::Album,
    PlaylistSort::Duration,
];
pub fn playlist_sort_label(key: PlaylistSort, liked: bool) -> &'static str {
    match key {
        PlaylistSort::Custom => tr("Custom order"),
        PlaylistSort::Title => tr("Title"),
        PlaylistSort::Artist => tr("Artist"),
        PlaylistSort::Album => tr("Album"),
        PlaylistSort::Added if liked => tr("Recently added"),
        PlaylistSort::Added => tr("Added to playlist"),
        PlaylistSort::Duration => tr("Duration"),
    }
}
/// Where a list starts that was asked for before all of it was there.
pub enum StartAt {
    Row(usize, String),
    /// Any song: a number from which to choose it.
    Any(usize),
}
impl StartAt {
    pub fn place(&self, tracks: &[Track]) -> usize {
        match self {
            Self::Any(n) => n % tracks.len().max(1),
            Self::Row(row, uri) if tracks.get(*row).is_some_and(|t| t.uri == *uri) => *row,
            Self::Row(_, uri) => tracks.iter().position(|t| t.uri == *uri).unwrap_or(0),
        }
    }
}

/// The order of the list on screen, kept until something it is sorted by changes.
#[derive(Default)]
pub struct Sorted {
    mark: Option<u64>,
    order: Arc<[usize]>,
}
impl Sorted {
    pub fn order(&mut self, tracks: &[Track], setting: PlaylistSortSetting) -> Arc<[usize]> {
        let mark = Some(sort_mark(tracks, setting));
        if self.mark != mark {
            self.order = playlist_sort_order(tracks, setting).into();
            self.mark = mark;
        }
        self.order.clone()
    }
}
/// `text` as it is looked for: in lower case and without accents.
pub fn plain(text: &str) -> String {
    const LETTERS: [(&str, &str); 23] = [
        ("áàâäãåāăą", "a"),
        ("æ", "ae"),
        ("çćčĉċ", "c"),
        ("ďđð", "d"),
        ("éèêëēėęěĕ", "e"),
        ("ğĝġģ", "g"),
        ("ħĥ", "h"),
        ("íìîïīįıĭĩ", "i"),
        ("ķ", "k"),
        ("łľĺļ", "l"),
        ("ñńňņ", "n"),
        ("óòôöõøōőŏ", "o"),
        ("œ", "oe"),
        ("řŕ", "r"),
        ("śšşșŝ", "s"),
        ("ß", "ss"),
        ("ťţțŧ", "t"),
        ("þ", "th"),
        ("úùûüūůűųŭũ", "u"),
        ("ýÿŷ", "y"),
        ("źžż", "z"),
        ("ё", "е"),
        ("’‘´`", "'"),
    ];
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        // An accent of its own, after its letter.
        if c.is_ascii() && c != '`' {
            out.push(c)
        } else if !('\u{300}'..='\u{36f}').contains(&c) {
            match LETTERS.iter().find(|(from, _)| from.contains(c)) {
                Some((_, to)) => out.push_str(to),
                None => out.push(c),
            }
        }
    }
    out
}

/// The rows of the open list with what is looked for, kept until it changes.
#[derive(Default)]
pub struct Found {
    mark: Option<u64>,
    rows: Arc<[usize]>,
}
impl Found {
    /// Places in `order`, or in `tracks` without one, of the songs with every
    /// word of `find` in their title, artists or album.
    pub fn rows(&mut self, tracks: &[Track], order: Option<&[usize]>, find: &str) -> Arc<[usize]> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let song = |row: usize| order.map_or(Some(row), |o| o.get(row).copied()).and_then(|i| tracks.get(i));
        let len = order.map_or(tracks.len(), <[usize]>::len);
        let mut hash = DefaultHasher::new();
        (find, len).hash(&mut hash);
        for t in (0..len).filter_map(song) {
            (&t.uri, &t.title).hash(&mut hash);
        }
        let mark = Some(hash.finish());
        if self.mark != mark {
            let find = plain(find);
            let has = |t: &Track| {
                let album = t.album.as_ref().map_or("", |a| &a.name);
                let text = plain(&format!("{}\n{}\n{album}", t.title, t.artist_names));
                find.split_whitespace().all(|word| text.contains(word))
            };
            self.rows = (0..len).filter(|&row| song(row).is_some_and(has)).collect();
            self.mark = mark;
        }
        self.rows.clone()
    }
}
/// Changes with the setting and with whatever `playlist_sort_order` looks at.
fn sort_mark(tracks: &[Track], setting: PlaylistSortSetting) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    (setting.key as u8, setting.desc, tracks.len()).hash(&mut hash);
    for t in tracks {
        match setting.key {
            PlaylistSort::Custom => break,
            PlaylistSort::Title => t.title.hash(&mut hash),
            PlaylistSort::Artist => t.artist_names.hash(&mut hash),
            PlaylistSort::Album => t.album.as_ref().map_or("", |a| &a.name).hash(&mut hash),
            PlaylistSort::Added => t.added_at.hash(&mut hash),
            PlaylistSort::Duration => t.duration_ms.hash(&mut hash),
        }
    }
    hash.finish()
}

pub fn playlist_sort_order(tracks: &[Track], setting: PlaylistSortSetting) -> Vec<usize> {
    let mut order: Vec<usize> = (0..tracks.len()).collect();
    if setting.key == PlaylistSort::Custom || tracks.len() < 2 {
        return order;
    }
    let desc = setting.desc;
    order.sort_by(|&ia, &ib| {
        let a = &tracks[ia];
        let b = &tracks[ib];
        let cmp = match setting.key {
            PlaylistSort::Custom => std::cmp::Ordering::Equal,
            PlaylistSort::Title => a.title.to_lowercase().cmp(&b.title.to_lowercase()),
            PlaylistSort::Artist => a
                .artist_names
                .to_lowercase()
                .cmp(&b.artist_names.to_lowercase()),
            PlaylistSort::Album => {
                let an = a.album.as_ref().map_or("", |x| x.name.as_str());
                let bn = b.album.as_ref().map_or("", |x| x.name.as_str());
                an.to_lowercase().cmp(&bn.to_lowercase())
            }
            PlaylistSort::Added => {
                return match (a.added_at.is_empty(), b.added_at.is_empty()) {
                    (true, true) => std::cmp::Ordering::Equal,
                    (true, false) => std::cmp::Ordering::Greater,
                    (false, true) => std::cmp::Ordering::Less,
                    _ if desc => b.added_at.cmp(&a.added_at),
                    _ => a.added_at.cmp(&b.added_at),
                };
            }
            PlaylistSort::Duration => a.duration_ms.cmp(&b.duration_ms),
        };
        if desc {
            cmp.reverse()
        } else {
            cmp
        }
    });
    order
}
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Extras {
    pub last_volume: Option<f32>,
    pub history: Vec<String>,
    pub discord: bool,
    pub discord_migrated: bool,
    pub canvas: bool,
    pub reduce: bool,
    pub compact: bool,
    /// Opened by the listener in a window where it is folded otherwise.
    pub side_open: bool,
    /// What plays stays on the right, beside the page.
    pub now_panel: bool,
    /// Widths the listener gave the sidebar and the lyrics or queue. 0: the usual.
    pub side_w: f32,
    pub pane_w: f32,
    /// Black and grays instead of petrol.
    pub dark: bool,
    /// The minimalist theme: straight corners instead of wings.
    pub sharp: bool,
    /// Size of the interface: tens of percent above or below 100%.
    pub size_step: i8,
    pub eco: bool,
    pub fps_limit: FpsLimit,
    pub close_behavior: CloseBehavior,
    pub plain: bool,
    pub output: Option<String>,
    pub audio_quality: AudioQuality,
    /// Asks Soloist for lossless sound. Apart from the quality above, so that
    /// older versions can still read the file.
    pub lossless: bool,
    /// The device and the quality that Spotify was last told for it.
    pub quality_sent: (String, u8),
    /// Every song at a similar level. Unset leaves what the account has.
    pub normalize: Option<bool>,
    #[serde(default)]
    pub language: Option<Language>,
    pub no_keys: bool,
    /// Spotify's own app may stay in the background.
    pub keep_spotify: bool,
    pub skip_dj_speech: bool,
    /// New versions wait to be asked for instead of installing at startup.
    pub manual_updates: bool,
    #[serde(default)]
    pub dj_access: Option<bool>,
    pub connect_id: String,
    /// Plays through Spotify's own player. Unset until it is known whether
    /// this computer has a key for it.
    #[serde(default)]
    pub soloist: Option<bool>,
    /// Music has been able to play here.
    #[serde(default)]
    pub player_settled: bool,
    /// The DJ's name for this account, from Spotify.
    #[serde(default)]
    pub dj_name: String,
    /// Songs of the DJ's programme that played, from old to new.
    #[serde(default)]
    pub dj_heard: Vec<String>,
    /// Where the DJ goes on in its programme, and since when (Unix seconds).
    #[serde(default)]
    pub dj_place: (String, u64),
    #[serde(default = "normal_size")]
    pub lyric_size: usize,
    pub offset: i32,
    pub no_sweep: bool,
    /// Offline cache of search-history entities; listening history is separate.
    #[serde(default)]
    pub local_recent: Vec<RecentItem>,
    #[serde(default)]
    pub search_history_v2: bool,
    /// Whose searches and songs these are.
    #[serde(default)]
    pub account: String,
    #[serde(default)]
    pub hidden_recent: Vec<String>,
    /// New music that the listener saw in the bell. Unset until it is known
    /// what was there from before.
    pub news_seen: Option<Vec<String>>,
    #[serde(default)]
    pub blocked_artists: Vec<String>,
    pub eq_enabled: bool,
    #[serde(default = "flat_eq")]
    pub eq_gains: [f32; EQ_BANDS],
    pub eq_preset: usize,
    pub eq_pro: bool,
    pub eq_detail: [f32; 6],
    pub eq_preamp: Option<f32>,
    pub eq_no_spectrum: bool,
    #[serde(
        default,
        alias = "eq_underwater",
        deserialize_with = "crate::equalizer::deserialize_effect_index"
    )]
    pub eq_effect: u8,
    pub eq_saved: Vec<(String, equalizer::Curve)>,
    pub eq_devices: HashMap<String, equalizer::Profile>,
    pub eq_name: Option<String>,
    #[serde(default)]
    pub playlist_sort: HashMap<String, PlaylistSortSetting>,
}
fn normal_size() -> usize {
    1
}
fn flat_eq() -> [f32; EQ_BANDS] {
    [0.0; EQ_BANDS]
}
pub const EQ_CUSTOM: usize = EQ_PRESETS.len();
pub const EQ_PRESETS: &[(&str, [f32; EQ_BANDS])] = &[
    ("Flat", [0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Acoustic", [4.0, 3.0, 1.0, 1.5, 2.5, 2.0]),
    ("Bass Booster", [5.0, 4.0, 3.0, 1.0, 0.0, 0.0]),
    ("Bass Reducer", [-3.0, -3.0, -1.0, 0.0, 0.0, 0.0]),
    ("Classical", [4.0, 3.0, 0.0, 0.0, 0.0, 3.0]),
    ("Dance", [5.0, 3.0, 0.0, 1.0, 3.0, 4.0]),
    ("Deep", [4.0, 2.0, 0.0, 1.0, 3.0, 2.0]),
    ("Electronic", [4.0, 2.0, 0.0, 0.0, 3.0, 5.0]),
    ("Hip-Hop", [5.0, 3.0, 0.0, 1.0, 2.0, 1.0]),
    ("Jazz", [3.0, 1.0, 0.0, 1.0, 2.0, 3.0]),
    ("Latin", [3.0, 0.0, 0.0, 1.0, 3.0, 4.0]),
    ("Loudness", [5.0, 3.0, 0.0, 0.0, 3.0, 4.0]),
    ("Lounge", [3.0, 0.0, 0.0, 0.0, 2.0, 3.0]),
    ("Piano", [3.0, 1.0, 0.0, 1.0, 2.0, 3.0]),
    ("Pop", [-1.0, -1.0, 2.0, 3.0, 2.0, 0.0]),
    ("R&B", [4.0, 2.0, 0.0, 1.0, 2.0, 1.0]),
    ("Rock", [4.0, 2.0, 0.0, 1.0, 3.0, 4.0]),
    ("Small Speakers", [4.0, 2.0, 0.0, -1.0, -2.0, -2.0]),
    ("Spoken Word", [-2.0, -1.0, 0.0, 2.0, 3.0, 1.0]),
    ("Treble Booster", [0.0, 0.0, 0.0, 1.0, 3.0, 5.0]),
    ("Treble Reducer", [0.0, 0.0, 0.0, -2.0, -3.0, -3.0]),
    ("Vocal Booster", [-1.0, -2.0, 0.0, 3.0, 3.0, 2.0]),
];
/// Interface sizes offered, in percent.
pub const SIZES: [&str; 7] = ["70%", "80%", "90%", "100%", "110%", "120%", "130%"];
/// Songs that came without their details, how often, and when to ask again:
/// soon after a short cut, rarely for one that is gone.
#[derive(Default)]
pub struct Missing(HashMap<String, (i32, f64)>);
impl Missing {
    pub fn due(&self, uri: &str, now: f64) -> bool {
        self.0.get(uri).is_none_or(|(_, at)| now >= *at)
    }
    /// `soon`: it plays now, so the first wait is short.
    pub fn missed(&mut self, uri: String, now: f64, soon: bool) {
        let (times, at) = self.0.entry(uri).or_default();
        *at = now + if soon && *times == 0 { 1. } else { 5. * 4f64.powi(*times) };
        *times = (*times + 1).min(3);
    }
    pub fn clear(&mut self) {
        self.0.clear();
    }
}
impl Extras {
    pub fn size_index(&self) -> usize {
        (self.size_step.clamp(-3, 3) + 3) as usize
    }
    /// Whether what is kept here is from somebody else, who did not sign out.
    /// Without both names nothing is known.
    pub fn from_another(&self, account: &str) -> bool {
        !account.is_empty() && !self.account.is_empty() && self.account != account
    }
    /// What belongs to the account that signs out, not to this computer.
    pub fn forget_account(&mut self) {
        self.soloist = None;
        self.quality_sent = Default::default();
        self.player_settled = false;
        self.dj_name.clear();
        self.dj_heard.clear();
        self.dj_place = Default::default();
        self.history.clear();
        self.local_recent.clear();
        self.hidden_recent.clear();
        self.news_seen = None;
        self.account.clear();
    }
    /// The next frame is drawn with the chosen size and colors.
    pub fn apply_look(&self, ctx: &mut Context) {
        let zoom = (self.size_index() + 7) as f32 / 10.;
        if ctx.zoom != zoom || css::dark() != self.dark || css::sharp() != self.sharp {
            ctx.zoom = zoom;
            css::set_dark(self.dark);
            css::set_sharp(self.sharp);
            css::apply_to_context(ctx, ACCENT);
            ctx.request_repaint();
        }
    }
    /// Rich Presence is on by default now that Fly Wave ships a built-in Discord
    /// application. Existing configs predate the marker and migrate once;
    /// turning the toggle off afterwards is preserved.
    pub fn migrate_discord_default(&mut self) -> bool {
        if self.discord_migrated {
            return false;
        }
        self.discord_migrated = true;
        self.discord = true;
        true
    }
    pub fn toggle_mute(&mut self, current: f32) -> f32 {
        if current > 0.0 {
            self.last_volume = Some(current);
            0.0
        } else {
            self.last_volume.unwrap_or(0.3)
        }
    }

    pub fn remember(&mut self, q: &str) {
        if q.trim().is_empty() {
            return;
        }
        self.history.retain(|s| !s.eq_ignore_ascii_case(q));
        self.history.insert(0, q.into());
        self.history.truncate(10)
    }
}
pub type Pages = HashMap<Route, Arc<Page>>;
#[derive(Default)]
pub struct View {
    pub eq: equalizer::Editor,
    pub plan: String,
    pub market: String,
    pub edit_when_ready: Option<String>,
    pub membership: HashMap<String, bool>,
    pub revision: u64,
    pub past: Vec<Route>,
    pub forward: Vec<Route>,
    pub entered: f64,
    pub query: String,
    pub search_at: Option<f64>,
    pub focus_search: bool,
    /// What is looked for in the open list. Only hides rows: the list that
    /// plays is always the whole one.
    pub find: String,
    pub focus_find: bool,
    /// Whether it is being typed.
    pub finding: bool,
    pub found: Found,
    /// The open list goes to the song that plays, and where its row is.
    pub go_to_song: bool,
    pub song_top: Option<f32>,
    pub editing: bool,
    pub filter: usize,
    pub pane: Pane,
    pub last_pane: Pane,
    pub expanded: bool,
    pub video: usize,
    pub seek: Option<f32>,
    pub menu: Option<menus::Menu>,
    pub menu_pos: Vec2,
    pub menu_time: f64,
    pub menu_focus: bool,
    pub menu_exit: Option<menus::MenuExit>,
    pub submenu: Option<menus::Submenu>,
    pub submenu_pos: Vec2,
    pub submenu_time: f64,
    pub right_targets: Vec<(Rect, menus::Menu)>,
    /// Panels over the first so many of them.
    pub right_covers: Vec<(usize, Rect)>,
    pub create_add_track: Option<Track>,
    /// To ask whether to add a song that the playlist has already.
    pub repeated: Option<menus::Menu>,
    pub sleep: Option<SleepTimer>,
    pub lull: Option<Lull>,
    /// The listener moved the volume while it went down: it is left alone.
    pub lull_held: bool,
    /// When the listener last chose another song here.
    pub chose_at: Option<std::time::Instant>,
    pub credits: Option<credits::Modal>,
    pub logout: bool,
    pub shelves: HashMap<Id, usize>,
    pub descriptions: HashSet<Id>,
    pub cache_bytes: Option<u64>,
    pub error_serial: u64,
    /// To show as soon as there is a window for it.
    pub notice: Option<&'static str>,
    pub finished: u64,
    pub saved_at: f64,
    /// What the settings files hold, to notice changes.
    pub saved_mark: u64,
    /// When the player on this computer was last heard.
    pub heard_at: Option<Instant>,
    pub snapshot_ready: bool,
    pub last_presence: Option<(String, bool, i64)>,
    pub pending_play: Option<Route>,
    /// Where `pending_play` starts, when not with the first song.
    pub pending_at: Option<StartAt>,
    /// The first songs of the open list while the rest loads. Only to look at:
    /// a list in `pages` is always whole.
    pub preview: Option<(Route, Arc<Page>)>,
    pub started: bool,
    /// Something played since the app opened, here or on another device.
    pub sounded: bool,
    pub outputs: Option<Vec<(String, String)>>,
    pub history_tab: usize,
    pub fullscreen: bool,
    pub media_tried: bool,
    pub media_error: bool,
    pub stage: stage::Stage,
    pub loading_done: Option<f64>,
    pub loading_out_from: f32,
    pub loading_since: Option<f64>,
    /// Waiting to hear that Spotify can be reached again.
    pub awaiting_net: bool,
    /// Pages already asked for again since the network came back.
    pub net_retried: HashSet<Route>,
    pub page_in_at: f64,
    pub cover_morph: Option<CoverMorph>,
    pub morph_back: Option<MorphBack>,
    pub hero_current: Option<(Route, Rect)>,
    pub rendering_old: bool,
    pub search_history_open: bool,
    /// The bell, whether its menu is open and which of its lists.
    pub bell: Rect,
    pub news_open: bool,
    pub news_tab: usize,
    /// The same of what friends play.
    pub friends: Rect,
    pub friends_open: bool,
    /// The friend that the listener listens along with.
    pub together: Option<together::Together>,
    /// The listener's photo and its menu.
    pub me: Rect,
    pub me_open: bool,
    /// Whether all the songs of the month are listed, not only the first.
    pub month_all: bool,
    /// The button that was just pressed to keep something.
    pub just_kept: Option<Id>,
    /// The playlist whose details are being changed.
    pub editing_list: Option<details::Editing>,
    pub new_covers: HashMap<String, details::NewCover>,
    /// The listener's name before and after it was changed here.
    pub new_name: Option<(String, String)>,
    /// The playlists on the listener's profile, once Spotify said which.
    pub public_lists: Option<HashSet<String>>,
    pub pour: Option<details::Pour>,
    /// Playlists that the listener took out of the library here.
    pub taken_out: HashSet<String>,
    /// The playlists that are out of the listener's taste.
    pub no_taste: HashSet<String>,
    /// The last invitation, and whether Spotify is being asked for something.
    pub blend_link: Option<String>,
    pub blend_busy: bool,
    /// A playlist whose songs go to one that was just made.
    pub new_list: Option<(String, String)>,
    pub liked_by: liked_by::Seen,
    pub picked: picking::Picked,
    pub search_rect: Rect,
    pub history_searches: Vec<RecentItem>,
    pub history_loading: bool,
    pub history_at: f64,
    pub search_filter: usize,
    pub sorted: Sorted,
    /// What is known of the mixed playlists among the loaded pages.
    pub mixes: HashMap<String, Arc<flywave_core::mix::Mix>>,
    /// When the current UI language was picked, for the fade/slide swap.
    pub lang_at: f64,
    /// Scroll position of each search page and filter. The state of a scroll
    /// area is forgotten when it is not drawn for a while.
    pub search_scroll: HashMap<(Route, usize), Place>,
    /// Where the endless list of the search page drawn last starts on screen.
    pub search_list: Option<(ListKind, f32)>,
    pub search_loading: HashSet<(Route, SearchGroup)>,
    pub search_errors: HashMap<(Route, SearchGroup), &'static str>,
    pub transition: Transition,
    pub transition_at: f64,
    pub next_transition: Option<Transition>,
    pub side_index: usize,
    pub prev_route: Option<Route>,
    pub prev_page: Option<Arc<Page>>,
    pub lib_pos: HashMap<String, f32>,
    pub home_prev: Option<HomeData>,
    pub home_dir: f32,
    pub home_at: f64,
    pub home_pending: bool,
    pub home_fade_only: bool,
    pub artist_modal: Option<ArtistModal>,
    pub artist_years: HashMap<String, Option<u32>>,
    pub bar_old: Option<Track>,
    pub bar_since: f64,
    pub bar_sign: f32,
    pub player_more: Option<Rect>,
    /// The panel on the right has its own place, and does not cover the page.
    pub docked: bool,
    /// There is room for that.
    pub docks: bool,
    /// The panel comes and goes at the edge, as it has a place of its own.
    pub slides: bool,
    pub glide: glide::Glide,
    /// What the panel shows, and since when.
    pub pane_shown: (Option<Pane>, f64),
    pub connect: connect::ConnectState,
    pub remote_tracks: HashMap<String, Track>,
    /// The song last sent to Soloist, as the listener saw it.
    pub chosen: Option<Track>,
    pub connect_fetching: HashSet<String>,
    pub connect_skipped: Missing,
    /// The radio that is on its way, until something else is chosen.
    pub radio: Option<u64>,
    pub connect_fetch_at: f64,
    pub connect_remote: String,
    pub connect_pending: Option<(String, f64)>,
    /// Changes to what comes next that the servers may not know yet.
    pub queue_edits: Vec<(Instant, queue::Edit)>,
    /// A song that was just taken out: the one after it, and since when.
    pub queue_gone: Option<(String, f64)>,
    pub smart: Option<queue::Smart>,
    /// The waiting song's list has to be shown shuffled, or in its own order,
    /// as soon as it is there.
    pub reorder: Option<bool>,
    /// The list that was shuffled here, while its song waited.
    pub mixed_here: Option<String>,
    /// The songs of Smart Shuffle that were heard or taken out in each list, so
    /// that others come when it is turned on again.
    pub smart_heard: HashMap<String, HashSet<String>>,
    /// Shuffle was just turned off: the songs that come next in the list,
    /// until the player says so.
    pub calmed: Option<(Instant, Vec<connect::RemoteTrackView>)>,
    /// The playlist Smart Shuffle had nothing for.
    pub smart_none: Option<String>,
    /// What the device that gets the waiting song had, if it was in use.
    pub sent_over: Option<String>,
    pub connect_volume: Option<RemoteVolume>,
    pub connect_active: Option<connect::DeviceView>,
    pub connect_prev_active: Option<connect::DeviceView>,
    pub connect_switch_at: f64,
    pub soloist: soloist::Status,
    pub soloist_hold: Option<Instant>,
    pub fade: fade::Fade,
    pub keeping: quality::Keeping,
    pub soloist_notice: bool,
    pub guide: onboarding::Guide,
    /// There is new music that the bell did not show yet, and the page that
    /// says so.
    pub news_dot: bool,
    /// The same of Spotify's notices, and those that were seen here.
    pub notices_page: Option<Arc<Page>>,
    pub notices_dot: bool,
    /// When to ask for them again, sooner than usual.
    pub notices_due: Vec<f64>,
    pub notices_seen: HashSet<String>,
    pub news_page: Option<Arc<Page>>,
    /// The last song of a request to the DJ plays: playing or not, and where.
    pub request_tail: Option<(bool, u64)>,
    /// Since when that last song stays loading at its end.
    pub request_stuck: Option<Instant>,
    /// What the DJ was about to play on another device.
    pub dj_there: hosted::Programme,
    /// Since when Soloist stays loading the DJ from there, and at which place.
    pub dj_lost: Option<(Instant, u64)>,
    /// Since when Soloist and Spotify's servers disagree on what is active.
    pub soloist_rested: Option<Instant>,
    pub soloist_apart: Option<std::time::Instant>,
    pub soloist_warned: bool,
    /// The last song skipped because of a blocked artist, and when.
    pub blocked_skip: Option<(String, Instant)>,
    /// When each page was last asked for.
    pub asked_at: HashMap<Route, Instant>,
    /// Pages being brought up to date while the old version is on screen.
    pub refreshing: HashMap<Route, u64>,
    /// Pages that changed on Spotify while something else had to end first.
    pub outdated: HashSet<Route>,
    pub sent: hosted::Sent,
    pub sent_serial: u64,
    pub modes: Option<hosted::Modes>,
    pub starting: Option<hosted::Starting>,
    pub parked: Option<hosted::Parked>,
    pub last: last::Kept,
    /// The listener's queue while the song from before waits. Soloist gets it
    /// once it plays.
    pub queued: Vec<Track>,
    /// What Soloist played when it was last seen as the active device.
    pub last_here: Option<(Instant, Arc<PlayerState>)>,
}
/// An endless list on the search page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ListKind {
    Tracks,
    Cards,
}
impl ListKind {
    /// Items in a row and the height of a row, in a list this wide.
    pub fn rows(self, width: f32) -> (usize, f32) {
        match self {
            Self::Tracks => (1, 60.),
            Self::Cards => {
                let (count, gap, w) = card_columns(width);
                (count, w + 59. + gap)
            }
        }
    }
}
/// Number of cards in a row of this width, the gap and the width of a card.
pub fn card_columns(width: f32) -> (usize, f32, f32) {
    let count = (width / 166.).floor().clamp(3., 10.) as usize;
    let gap = 18.;
    (count, gap, (width + gap) / count as f32 - gap)
}
/// A scroll position that stays at the same item when the width changes, and
/// with it the number of cards in a row.
#[derive(Clone, Copy, Debug, Default)]
pub struct Place {
    pub y: f32,
    /// The list, and where it starts in the content.
    list: Option<(ListKind, f32)>,
    width: f32,
    /// The item at the top, and how much of its row is scrolled away. There is
    /// none while the page is above the list.
    pub item: Option<usize>,
    part: f32,
}
impl Place {
    /// Takes over a position the reader scrolled to. The item stays the same
    /// if the position did, so going through several widths adds up to nothing.
    pub fn scrolled(&mut self, y: f32) {
        if (y - self.y).abs() <= 0.5 {
            return;
        }
        self.y = y;
        self.item = None;
        if let Some((kind, top)) = self.list.filter(|(_, top)| y > *top) {
            let (count, height) = kind.rows(self.width);
            let row = ((y - top) / height).round();
            self.item = Some(row as usize * count);
            self.part = (y - top) / height - row;
        }
    }
    /// Notes the layout of this frame. Returns `true` if the position moved.
    pub fn laid_out(&mut self, list: Option<(ListKind, f32)>, width: f32) -> bool {
        let same = self.width == width
            && match (self.list, list) {
                (Some((a, x)), Some((b, y))) => a == b && (x - y).abs() <= 1.,
                (a, b) => a == b,
            };
        if same {
            return false;
        }
        let old = self.y;
        let first = self.list.is_none();
        (self.list, self.width) = (list, width);
        if first {
            self.y = f32::NEG_INFINITY;
            self.scrolled(old);
        } else if let (Some(item), Some((kind, top))) = (self.item, list) {
            let (count, height) = kind.rows(width);
            self.y = (top + ((item / count) as f32 + self.part) * height).max(0.);
        }
        (self.y - old).abs() > 0.5
    }
    pub fn resized(&mut self, width: f32) -> bool {
        self.laid_out(self.list, width)
    }
}
#[derive(Clone)]
pub struct RemoteVolume {
    pub target: String,
    pub value: f32,
    pub changed_at: f64,
    pub sent_at: f64,
    pub sent: Option<f32>,
}
pub enum SleepTimer {
    Minutes {
        until: std::time::Instant,
        minutes: u64,
    },
    EndOfTrack {
        uri: String,
        /// How much of it was left when last seen.
        left_ms: u64,
    },
}
/// A song that changes with less than this left has ended by itself. Those that
/// go over into the next one leave before their end.
const SONG_TAIL_MS: u64 = 30_000;

impl SleepTimer {
    /// Whether the song that the timer waits for is over. When the listener
    /// chose another one, it waits for that one. In a `mixed` playlist a song
    /// can leave at any point.
    pub fn song_over(&mut self, now: &PlayerState, chosen: bool, mixed: bool) -> bool {
        let Self::EndOfTrack { uri, left_ms } = self else {
            return false;
        };
        let Some(song) = &now.now_playing else {
            return true;
        };
        if song.uri != *uri {
            if !chosen && (mixed || *left_ms <= SONG_TAIL_MS) {
                return true;
            }
            uri.clone_from(&song.uri);
            *left_ms = u64::MAX;
        }
        if now.duration_ms > 0 {
            *left_ms = now.duration_ms.saturating_sub(now.position_ms);
        }
        now.is_playing() && *left_ms <= 900
    }
}

/// The volume on its way down before the sleep timer stops the music.
pub struct Lull {
    /// The listener's own, for afterwards. The one that is saved.
    pub base: f32,
    pub shown: f32,
    /// When the timer stopped the music.
    pub over: Option<std::time::Instant>,
}
#[derive(Debug, PartialEq)]
pub enum LullStep {
    Wait,
    Lower(f32),
    Restore,
}
impl Lull {
    const LONG: Duration = Duration::from_secs(20);
    /// How long to wait for the music to stop.
    const PATIENCE: Duration = Duration::from_secs(3);

    /// Whether it goes down with this much left.
    pub fn due(left: Duration) -> bool {
        left < Self::LONG
    }
    /// `left` until the music stops, unless the timer is gone. `quiet`: nothing
    /// sounds, so that the volume can come back without being heard.
    pub fn step(&self, left: Option<Duration>, quiet: bool) -> LullStep {
        match left.filter(|left| Self::due(*left)) {
            Some(left) => LullStep::Lower(self.base * left.as_secs_f32() / Self::LONG.as_secs_f32()),
            None if self.over.is_none_or(|t| quiet || t.elapsed() > Self::PATIENCE) => LullStep::Restore,
            None => LullStep::Wait,
        }
    }
}

/// Whether an error on a page may be a lost connection.
pub fn may_be_offline(shown: &str) -> bool {
    shown == friendly("") || shown == tr("Request timed out. Try again.")
}
/// Why a file that someone added to a playlist does not play.
pub fn not_here() -> &'static str {
    tr("This song is a file from another device, so it can’t play here.")
}
/// Why a song from Spotify does not play while Soloist is not set up.
pub fn needs_soloist() -> &'static str {
    tr("Songs from Spotify need Spotify’s own player (Soloist).")
}
pub fn friendly(e: &str) -> &'static str {
    if e.contains("http status 429") {
        tr("Spotify rate limit reached. Wait a minute and try again.")
    } else if e.contains("http status 403") {
        tr("This track can’t be played on your account. It may be restricted by explicit-content settings, unavailable in your region, or require Premium.")
    } else if e.contains("http status 401")
        || e.contains("token refresh failed")
        || e.contains("no access token")
    {
        tr("Session expired. Sign in again from Settings.")
    } else if e.contains("output") {
        tr("Check your audio output device and try again.")
    } else {
        tr("Couldn’t load this item. Check your connection and try again.")
    }
}
fn parse_iso_seconds(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let num = |start: usize, len: usize| -> Option<i64> {
        std::str::from_utf8(&b[start..start + len]).ok()?.parse().ok()
    };
    let (y, m, d) = (num(0, 4)?, num(5, 2)?, num(8, 2)?);
    let (hh, mm, ss) = (num(11, 2)?, num(14, 2)?, num(17, 2)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || hh > 23 || mm > 59 || ss > 60 {
        return None;
    }
    Some(days_from_civil(y, m, d) * 86_400 + hh * 3_600 + mm * 60 + ss)
}

pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    (y + i64::from(m <= 2), m, d)
}

fn ago_key(lang: Language, n: i64, unit: &str) -> String {
    let one = match lang {
        Language::Russian => n % 10 == 1 && n % 100 != 11,
        _ => n == 1,
    };
    let few = matches!(lang, Language::Russian | Language::Polish) && {
        let last = n % 10;
        let last2 = n % 100;
        (2..=4).contains(&last) && !(12..=14).contains(&last2)
    };
    if one {
        format!("{{count}} {unit} ago")
    } else if few {
        format!("{{count}} {unit}s few ago")
    } else if matches!(lang, Language::Russian | Language::Polish) {
        format!("{{count}} {unit}s many ago")
    } else {
        format!("{{count}} {unit}s ago")
    }
}

pub fn format_added_at(iso: &str) -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let Some(ts) = parse_iso_seconds(iso) else {
        return String::new();
    };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    format_moment(ts, now)
}
/// How long ago `ts` was, or its day when that is long. Both in Unix seconds.
pub fn format_moment(ts: i64, now: i64) -> String {
    let diff = (now - ts).max(0);
    if diff < 60 {
        return tr("Just now").into();
    }
    if diff < 3_600 {
        ago(diff / 60, "minute")
    } else if diff < 86_400 {
        ago(diff / 3_600, "hour")
    } else if diff < 28 * 86_400 {
        days_ago(diff / 86_400)
    } else {
        format_day(ts)
    }
}
fn ago(n: i64, unit: &str) -> String {
    tf(&ago_key(i18n::current(), n, unit), &[("count", &n.to_string())])
}
/// In days, or in weeks from the first one on.
pub fn days_ago(n: i64) -> String {
    if n < 7 { ago(n, "day") } else { ago(n / 7, "week") }
}
/// The days from 1970 to a date such as `2026-12-28`.
pub fn day_number(date: &str) -> Option<i64> {
    parse_iso_seconds(&format!("{date}T00:00:00Z")).map(|ts| ts / 86_400)
}
fn format_day(ts: i64) -> String {
    let (y, m, d) = civil_from_days(ts.div_euclid(86_400));
    if i18n::current() == Language::English {
        const MONTHS: [&str; 12] = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        return format!("{} {}, {}", MONTHS[(m - 1) as usize], d, y);
    }
    format!("{d:02}.{m:02}.{y}")
}
/// `May 4, 2026`, as each language writes it out.
pub fn long_day(language: Language, ts: i64) -> String {
    let (y, m, d) = civil_from_days(ts.div_euclid(86_400));
    let months = match language {
        Language::English => "January February March April May June July August September October November December",
        Language::Spanish => "enero febrero marzo abril mayo junio julio agosto septiembre octubre noviembre diciembre",
        Language::German => "Januar Februar März April Mai Juni Juli August September Oktober November Dezember",
        Language::Polish => "stycznia lutego marca kwietnia maja czerwca lipca sierpnia września października listopada grudnia",
        Language::Russian => "января февраля марта апреля мая июня июля августа сентября октября ноября декабря",
    };
    let month = months.split(' ').nth(m as usize - 1).unwrap_or_default();
    match language {
        Language::English => format!("{month} {d}, {y}"),
        Language::Spanish => format!("{d} de {month} de {y}"),
        Language::German => format!("{d}. {month} {y}"),
        Language::Polish | Language::Russian => format!("{d} {month} {y}"),
    }
}
/// The day an album came out, or its year when that is all there is.
pub fn album_date(a: &AlbumPage) -> String {
    match parse_iso_seconds(&format!("{}T00:00:00Z", a.released)) {
        Some(ts) if !a.released.is_empty() => long_day(i18n::current(), ts),
        _ => a.year.clone(),
    }
}
/// The rows where another disc begins. None for an album with only one.
pub fn disc_starts(ts: &[Track]) -> Vec<usize> {
    let starts: Vec<_> = (0..ts.len())
        .filter(|&i| i == 0 || ts[i].disc_number != ts[i - 1].disc_number)
        .collect();
    let numbered = ts.iter().all(|t| t.disc_number > 0);
    if numbered && starts.len() > 1 { starts } else { Vec::new() }
}

pub fn sidebar_index(route: &Route) -> Option<usize> {
    match route {
        Route::Home(_) => Some(0),
        Route::Search(_) => Some(1),
        Route::Library(_) => Some(2),
        Route::Item(u, _) if u == LIKED => Some(3),
        Route::Recents(_) => Some(4),
        Route::Settings => Some(7),
        _ => None,
    }
}
/// Name of a list or track, with Spotify's built-in ones translated.
pub fn item_title<'a>(uri: &str, title: &'a str) -> &'a str {
    if matches!(uri, COLLECTION_TRACKS_URI | LIKED_SONGS_URI) {
        tr("Liked Songs")
    } else if matches!(title, "Your Episodes" | "Unavailable track") {
        tr(title)
    } else {
        title
    }
}
pub fn as_card(t: &Track) -> Card {
    Card {
        uri: t.uri.clone(),
        kind: EntityKind::Track,
        title: t.title.clone(),
        subtitle: t.artist_names.clone(),
        art: t.art.clone(),
        color: t.color,
        round: false,
        track: Some(t.clone()),
    }
}
pub fn recent_item_from_card(c: &Card) -> RecentItem {
    RecentItem {
        uri: c.uri.clone(),
        kind: c.kind,
        title: c.title.clone(),
        subtitle: strip_html(&c.subtitle),
        art: c.art.clone(),
        color: c.color,
        added_at: String::new(),
    }
}
pub fn recent_item_from_track(t: &Track) -> RecentItem {
    RecentItem {
        uri: t.uri.clone(),
        kind: if t.uri.starts_with("spotify:episode:") {
            EntityKind::Other
        } else {
            EntityKind::Track
        },
        title: t.title.clone(),
        subtitle: t.artist_names.clone(),
        art: t.art.clone(),
        color: t.color,
        added_at: String::new(),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_next_account_sees_nothing_of_the_last() {
        let searched = RecentItem { uri: "spotify:search:mine".into(), ..Default::default() };
        let mut extra = Extras {
            local_recent: vec![searched],
            hidden_recent: vec!["spotify:artist:mine".into()],
            history: vec!["mine".into()],
            dj_name: "X".into(),
            soloist: Some(true),
            dark: true,
            ..Default::default()
        };
        extra.forget_account();
        assert!(extra.local_recent.is_empty() && extra.hidden_recent.is_empty());
        assert!(extra.history.is_empty() && extra.dj_name.is_empty() && extra.soloist.is_none());
        assert!(extra.dark, "the look is of this computer");
    }
    #[test]
    fn the_sleep_timer_stops_when_a_song_goes_over_into_the_next() {
        let at = |uri: &str, position_ms, duration_ms| PlayerState {
            now_playing: Some(Track { uri: uri.into(), ..Default::default() }),
            playing: true,
            position_ms,
            duration_ms,
            ..Default::default()
        };
        let timer = || SleepTimer::EndOfTrack { uri: "a".into(), left_ms: u64::MAX };
        // To its end, as in any list.
        let mut t = timer();
        assert!(!t.song_over(&at("a", 100_000, 200_000), false, false));
        assert!(t.song_over(&at("a", 199_500, 200_000), false, false));
        // It left 12 seconds before its end, or anywhere in a mixed playlist.
        let mut t = timer();
        assert!(!t.song_over(&at("a", 188_000, 200_000), false, false));
        assert!(t.song_over(&at("b", 0, 200_000), false, false));
        let mut t = timer();
        assert!(!t.song_over(&at("a", 100_000, 200_000), false, true));
        assert!(t.song_over(&at("b", 40_000, 200_000), false, true));
        // Skipped here, or from the middle on another device: the next one counts.
        for (left_at, chosen, mixed) in [(188_000, true, false), (100_000, true, true), (100_000, false, false)] {
            let mut t = timer();
            assert!(!t.song_over(&at("a", left_at, 200_000), false, mixed));
            assert!(!t.song_over(&at("b", 0, 180_000), chosen, mixed));
            assert!(!t.song_over(&at("b", 90_000, 180_000), false, mixed));
            assert!(t.song_over(&at("b", 179_500, 180_000), false, mixed));
        }
        assert!(timer().song_over(&PlayerState::default(), false, false), "nothing is left to play");
    }
    #[test]
    fn a_kept_order_is_never_an_old_one() {
        let song = |name: &str, n: u64| Track {
            title: name.into(),
            artist_names: format!("{}", 9 - n),
            album: Some(AlbumRef { name: format!("{}", n * 7 % 5), ..Default::default() }),
            added_at: format!("{}", n * 3 % 5),
            duration_ms: n * 5 % 7,
            ..Default::default()
        };
        let mut tracks = vec![song("c", 1), song("a", 2), song("B", 3), song("d", 4)];
        let settings = PLAYLIST_SORTS.iter().flat_map(|&key| [false, true].map(|desc| PlaylistSortSetting { key, desc }));
        let mut kept: Vec<_> = settings.map(|s| (s, Sorted::default())).collect();
        for step in 0..8 {
            match step {
                // Same songs and as many of them, in another place.
                1 => tracks.swap(0, 3),
                2 => tracks[1].title = "z".into(),
                3 => tracks[2].duration_ms = 90,
                4 => tracks[0].album = None,
                5 => tracks[3].added_at.clear(),
                6 => tracks[1].artist_names = "zz".into(),
                7 => drop(tracks.remove(1)),
                _ => {}
            }
            for (setting, sorted) in &mut kept {
                assert_eq!(*sorted.order(&tracks, *setting), playlist_sort_order(&tracks, *setting)[..], "{step}");
            }
        }
        let (setting, sorted) = &mut kept[2];
        let first = sorted.order(&tracks, *setting);
        assert!(Arc::ptr_eq(&first, &sorted.order(&tracks, *setting)), "sorted again");
    }
    #[test]
    fn a_date_is_written_out_in_every_language() {
        let day = |date: &str| day_number(date).unwrap() * 86_400;
        let says = |date: &str| Language::ALL.map(|l| long_day(l, day(date)));
        assert_eq!(says("2026-05-04"), ["May 4, 2026", "4 мая 2026", "4 maja 2026", "4. Mai 2026", "4 de mayo de 2026"]);
        assert_eq!(says("1999-12-31"), ["December 31, 1999", "31 декабря 1999", "31 grudnia 1999", "31. Dezember 1999", "31 de diciembre de 1999"]);
        assert!(says("2026-01-01").iter().all(|s| !s.contains("  ")));
    }
    #[test]
    fn an_album_in_discs_says_where_each_begins() {
        let song = |disc_number| Track { disc_number, ..Default::default() };
        let discs = |numbers: &[u32]| disc_starts(&numbers.iter().map(|&n| song(n)).collect::<Vec<_>>());
        assert_eq!(discs(&[1, 1, 2, 2, 2, 3]), [0, 2, 5]);
        assert!(discs(&[1, 1, 1]).is_empty() && discs(&[]).is_empty());
        assert!(discs(&[0, 0, 1]).is_empty(), "Spotify did not say");
    }
    #[test]
    fn the_minimalist_theme_changes_every_corner_but_the_dj() {
        let mut ctx = Context::new();
        let button = rect(0., 0., 90., 36.);
        let mut x = Extras::default();
        css::apply_to_context(&mut ctx, ACCENT);
        x.apply_look(&mut ctx);
        assert!(matches!(crate::ui_kit::wing(30.), Corner::Wing { .. }));
        assert!(matches!(ctx.theme.corner(30.), Corner::Wing { .. }));
        assert_eq!(crate::ui_kit::even(12.), Corner::Radius(12.));
        x.sharp = true;
        x.apply_look(&mut ctx);
        let straight = Corner::Radius(css::EDGE);
        for corner in [
            crate::ui_kit::wing(30.),
            crate::ui_kit::blade(button),
            crate::ui_kit::even(12.),
            ctx.theme.corner(30.),
            ctx.theme.pill(button),
        ] {
            assert_eq!(corner, straight);
        }
        assert!(matches!(crate::ui_kit::fly_wing(16.), Corner::Wing { .. }));
        // The colors are chosen apart. Only over black is a line needed.
        assert!(!css::dark() && ctx.theme.thick.outline.is_none());
        x.dark = true;
        x.apply_look(&mut ctx);
        assert!(css::dark() && ctx.theme.thick.outline.is_some());
        x.sharp = false;
        x.apply_look(&mut ctx);
        assert!(ctx.theme.thick.outline.is_none(), "the Fly theme stays as it was");
        assert_eq!(ctx.theme.pill(button), crate::ui_kit::blade(button));
    }
    #[test]
    fn what_somebody_else_left_is_not_shown() {
        let of = |account: &str| Extras { account: account.into(), ..Default::default() };
        assert!(of("ana").from_another("luis"));
        assert!(!of("ana").from_another("ana"));
        // From a version that did not say, or without an answer from Spotify.
        assert!(!of("").from_another("luis") && !of("ana").from_another(""));
        let mut left = of("ana");
        left.history.push("a song".into());
        left.forget_account();
        assert!(left.history.is_empty() && left.account.is_empty());
    }
    #[test]
    fn the_volume_goes_down_before_the_timer_and_comes_back() {
        let secs = Duration::from_secs;
        let mut lull = Lull { base: 0.8, shown: 0.8, over: None };
        assert!(!Lull::due(secs(20)) && Lull::due(secs(19)));
        assert_eq!(lull.step(Some(secs(10)), false), LullStep::Lower(0.4));
        assert_eq!(lull.step(Some(secs(0)), false), LullStep::Lower(0.));
        // Turned off, or set again for later.
        assert_eq!(lull.step(None, false), LullStep::Restore);
        assert_eq!(lull.step(Some(secs(600)), false), LullStep::Restore);
        // Not while the music is still heard.
        lull.over = Some(std::time::Instant::now());
        assert_eq!(lull.step(None, false), LullStep::Wait);
        assert_eq!(lull.step(None, true), LullStep::Restore);
        lull.over = std::time::Instant::now().checked_sub(secs(4));
        assert_eq!(lull.step(None, false), LullStep::Restore, "it never stays low");
    }
    #[test]
    fn a_list_is_searched_without_accents() {
        assert_eq!(plain("Canción del AÑO"), "cancion del ano");
        assert_eq!(plain("Cancio\u{301}n"), "cancion");
        assert_eq!(plain("Größe, Żółć, Ёлка, Don’t"), "grosse, zolc, елка, don't");
        assert_eq!(plain("夜に駆ける"), "夜に駆ける");

        let song = |title: &str, artist: &str, album: &str| Track {
            uri: format!("spotify:track:{title}"),
            title: title.into(),
            artist_names: artist.into(),
            album: Some(AlbumRef { name: album.into(), ..Default::default() }),
            ..Default::default()
        };
        let mut tracks = vec![
            song("Última canción", "Rosalía", "Motomami"),
            song("Otra", "Bad Bunny", "Verano"),
            song("Cancion", "Björk", "Vespertine"),
        ];
        let mut found = Found::default();
        let mut find = |tracks: &[Track], order: Option<&[usize]>, q: &str| found.rows(tracks, order, q).to_vec();
        assert_eq!(find(&tracks, None, "CANCIÓN"), [0, 2]);
        assert_eq!(find(&tracks, None, " motomami  rosalia "), [0], "in any place and order");
        assert_eq!(find(&tracks, None, "bjork"), [2]);
        assert!(find(&tracks, None, "rosalia bunny").is_empty());
        // Rows of the list on screen, as sorted: what plays from there counts on it.
        assert_eq!(find(&tracks, Some(&[1, 2, 0]), "cancion"), [1, 2]);
        assert_eq!(find(&tracks, Some(&[2, 1, 0]), "cancion"), [0, 2]);
        // The same search after a change of the list.
        tracks.swap(0, 1);
        assert_eq!(find(&tracks, None, "cancion"), [1, 2]);
        tracks.remove(1);
        assert_eq!(find(&tracks, None, "cancion"), [1]);
    }
    #[test]
    fn a_song_without_its_name_is_asked_for_again() {
        let (mut missing, uri) = (Missing::default(), "spotify:track:a");
        assert!(missing.due(uri, 0.));
        let mut now = 100.;
        for wait in [5., 20., 80., 320., 320.] {
            missing.missed(uri.into(), now, false);
            assert!(!missing.due(uri, now + wait - 1.) && missing.due(uri, now + wait), "{wait}");
            now += wait;
        }
        assert!(missing.due("spotify:track:b", 0.));
        // The one that plays is asked for again at once, but only once.
        missing.missed("now".into(), 0., true);
        assert!(!missing.due("now", 0.5) && missing.due("now", 1.));
        missing.missed("now".into(), 1., true);
        assert!(!missing.due("now", 20.) && missing.due("now", 21.));
    }
    #[test]
    fn a_place_stays_at_its_item_through_widths() {
        let list = Some((ListKind::Cards, 57.));
        let mut p = Place::default();
        p.scrolled(4000.);
        p.laid_out(list, 1076.);
        let (y, item) = (p.y, p.item.unwrap());
        assert!(y == 4000. && item > 0 && item % 6 == 0);
        // A drawer slides open and shut: every width on the way is drawn.
        for w in (500..=1076).rev().chain(500..=1076) {
            p.resized(w as f32);
            p.scrolled(p.y);
            p.laid_out(list, w as f32);
            let (count, height) = ListKind::Cards.rows(w as f32);
            let top = 57. + (item / count) as f32 * height;
            assert!((p.y - top).abs() <= height * 0.51, "width {w}");
            assert_eq!(p.item, Some(item));
        }
        assert!((p.y - y).abs() < 0.5);

        // Songs keep their row when the shelves above them grow.
        let mut p = Place::default();
        p.scrolled(3000.);
        p.laid_out(Some((ListKind::Tracks, 2000.)), 1076.);
        assert!(p.laid_out(Some((ListKind::Tracks, 2150.)), 900.));
        assert!((p.y - 3150.).abs() < 0.5);
    }

    #[test]
    fn mute_preserves_quiet_volume_across_restart() {
        let mut prefs: Extras = serde_json::from_str("{}").unwrap();
        assert_eq!(prefs.toggle_mute(0.0), 0.3);
        assert_eq!(prefs.toggle_mute(0.02), 0.0);
        let mut restored: Extras =
            serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
        assert_eq!(restored.toggle_mute(0.0), 0.02);
    }
    #[test]
    fn equalizer_prefs_roundtrip_and_defaults() {
        let mut prefs = Extras::default();
        assert!(!prefs.eq_enabled);
        assert_eq!(prefs.eq_gains, [0.0; EQ_BANDS]);
        assert_eq!(prefs.eq_preset, 0);
        prefs.eq_enabled = true;
        prefs.eq_gains = EQ_PRESETS[2].1;
        prefs.eq_preset = 2;
        let restored: Extras =
            serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
        assert!(restored.eq_enabled);
        assert_eq!(restored.eq_gains, prefs.eq_gains);
        assert_eq!(restored.eq_preset, 2);
        let legacy: Extras = serde_json::from_str("{\"history\":[]}").unwrap();
        assert!(!legacy.eq_enabled);
        assert_eq!(legacy.eq_gains, [0.0; EQ_BANDS]);
        assert_eq!(legacy.eq_preset, 0);
        for (name, gains) in EQ_PRESETS {
            assert!(
                gains.iter().all(|g| g.abs() <= EQ_MAX_DB),
                "preset {name} out of range"
            );
        }
    }
    #[test]
    fn discord_defaults_on_with_one_time_opt_out() {
        let mut fresh = Extras::default();
        assert!(!fresh.discord_migrated);
        assert!(fresh.migrate_discord_default());
        assert!(fresh.discord);
        assert!(!fresh.migrate_discord_default());
        fresh.discord = false;
        let mut restored: Extras =
            serde_json::from_slice(&serde_json::to_vec(&fresh).unwrap()).unwrap();
        assert!(!restored.migrate_discord_default());
        assert!(!restored.discord);
        let mut legacy: Extras = serde_json::from_str("{\"discord\":false}").unwrap();
        assert!(legacy.migrate_discord_default());
        assert!(legacy.discord);
    }
    #[test]
    fn links() {
        assert_eq!(
            Route::link("https://open.spotify.com/intl-de/album/abcdef?si=x"),
            Some(Route::item("spotify:album:abcdef"))
        );
        assert_eq!(
            Route::link("spotify:playlist:37i9dQZF1F5p3rmiWPIYgZ"),
            Some(Route::item(LIKED))
        );
        assert_eq!(Route::link("other:track:abc"), None);
        assert_eq!(
            Route::link("spotify:user:a:folder:b"),
            Some(Route::Library("spotify:user:a:folder:b".into()))
        );
    }
    #[test]
    fn frame_rate_limit_defaults_to_adaptive() {
        let extras: Extras = serde_json::from_str("{}").unwrap();
        assert_eq!(extras.fps_limit, FpsLimit::Adaptive);
        assert_eq!(extras.close_behavior, CloseBehavior::MinimizeToTray);
        assert_eq!(extras.audio_quality, AudioQuality::Auto);
        assert_eq!(extras.language, None);
        assert_eq!(
            FpsLimit::Fps60.interval(),
            Some(std::time::Duration::from_micros(16_666))
        );
        assert_eq!(
            FpsLimit::Fps90.interval(),
            Some(std::time::Duration::from_micros(11_111))
        );
        assert_eq!(FpsLimit::Adaptive.interval(), None);
    }
    #[test]
    fn older_settings_keep_the_size_and_colors_they_had() {
        let mut x: Extras = serde_json::from_str("{}").unwrap();
        assert_eq!((SIZES[x.size_index()], x.dark, x.sharp), ("100%", false, false));
        for (step, label) in [(-3, "70%"), (3, "130%"), (-128, "70%"), (127, "130%")] {
            x.size_step = step;
            assert_eq!(SIZES[x.size_index()], label);
        }
    }
    #[test]
    fn history() {
        let mut x = Extras::default();
        for n in 0..15 {
            x.remember(&n.to_string())
        }
        x.remember("12");
        assert_eq!(x.history.len(), 10);
        assert_eq!(x.history[0], "12");
    }
}

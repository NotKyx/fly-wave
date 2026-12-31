use super::*;
use actions::{PlaylistPosition as Position, RootlistPosition as Root};
use changes::Change;
use rust_glass::geometry::smoothstep;

pub struct MenuExit {
    at: f64,
    confirmed: bool,
}

#[derive(Clone)]
pub enum Menu {
    Create,
    Edit {
        uri: String,
        name: String,
        desc: String,
        folder: bool,
    },
    Delete(String, String),
    /// A song that a playlist has already: its address, its name and the song.
    /// The playlist, its name, the songs to add and those that it has.
    Repeated(String, String, Vec<Track>, Vec<String>),
    Logout,
    Clear,
    Song(Box<Track>, Option<(String, String)>),
    Artist {
        uri: String,
        name: String,
    },
    Library(LibraryItem),
    Details(String, String, bool),
    Move(String),
}
impl Menu {
    pub fn track(t: Track, src: Option<(String, String)>) -> Self {
        Self::Song(Box::new(t), src)
    }
    pub fn artist(artist: ArtistRef) -> Self {
        Self::Artist {
            uri: artist.uri,
            name: artist.name,
        }
    }
    pub fn library_item(item: &LibraryItem) -> Self {
        if item.kind == LibraryKind::Artist {
            Self::artist(ArtistRef {
                uri: item.uri.clone(),
                name: item.name.clone(),
            })
        } else {
            Self::Library(item.clone())
        }
    }
    fn key(&self) -> String {
        match self {
            Song(t, src) => format!(
                "song:{}|{}",
                t.uri,
                src.as_ref()
                    .map(|(u, id)| format!("{u}:{id}"))
                    .unwrap_or_default()
            ),
            Artist { uri, .. } => format!("artist:{uri}"),
            Library(i) => format!("library:{}", i.uri),
            Details(u, ..) => format!("details:{u}"),
            Create => "create".into(),
            Edit { uri, folder, .. } => format!("edit:{uri}:{folder}"),
            Delete(u, _) => format!("delete:{u}"),
            Repeated(u, _, songs, _) => format!("repeated:{u}|{}|{}", songs.len(), songs.first().map_or("", |t| &t.uri)),
            Move(u) => format!("move:{u}"),
            Logout => "logout".into(),
            Clear => "clear".into(),
        }
    }
    pub fn same_target(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}

#[derive(Debug, Clone, Copy)]
pub enum SleepChoice {
    Minutes(u64),
    EndOfTrack,
    Cancel,
}

pub struct PickState {
    pub track: Track,
    pub query: String,
    pub folder: Option<LibraryItem>,
    pub items: Option<Vec<LibraryItem>>,
    pub loading: bool,
    pub request: u64,
    pub focus: bool,
}
impl PickState {
    fn new(track: Track) -> Self {
        Self {
            track,
            query: String::new(),
            folder: None,
            items: None,
            loading: false,
            request: 0,
            focus: true,
        }
    }
}

pub enum Submenu {
    Sleep,
    Artists(Vec<ArtistRef>),
    Pick(PickState),
}

#[derive(Clone)]
enum SubKind {
    Sleep,
    Artists(Vec<ArtistRef>),
    Pick(Box<Track>),
}

struct Entry {
    icon: Icon,
    label: String,
    action: Option<Do>,
    submenu: Option<SubKind>,
    hint: Option<String>,
    divider: bool,
    danger: bool,
}
impl Entry {
    fn new(icon: Icon, label: impl Into<String>, action: Do) -> Self {
        Self {
            icon,
            label: label.into(),
            action: Some(action),
            submenu: None,
            hint: None,
            divider: false,
            danger: false,
        }
    }
    fn submenu(icon: Icon, label: impl Into<String>, kind: SubKind) -> Self {
        Self {
            icon,
            label: label.into(),
            action: None,
            submenu: Some(kind),
            hint: None,
            divider: false,
            danger: false,
        }
    }
    fn divider(mut self) -> Self {
        self.divider = true;
        self
    }
    fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
    fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
}

enum Do {
    Open(Route),
    Play(Route),
    Change(Change),
    Copy(String),
    Share(String),
    OpenUrl(String),
    Next(Menu),
    PlayTrack,
    Queue(bool),
    /// Out of the queue, by its place on screen.
    Unqueue(usize),
    Edit(String),
    Pin(String, bool),
    Sleep(SleepChoice),
    Radio {
        label: String,
        context: String,
        seed: String,
    },
    BlockArtist {
        uri: String,
        name: String,
        blocked: bool,
    },
    Credits(Box<Track>),
}
use Menu::*;

/// The topmost target of a right click that no later panel covers.
fn target_at<'a, T>(targets: &'a [(Rect, T)], covers: &[(usize, Rect)], at: Vec2) -> Option<&'a T> {
    let below = covers.iter().filter(|(_, panel)| panel.contains(at)).map(|(n, _)| *n).max();
    targets.iter().skip(below.unwrap_or(0)).rev().find(|(rect, _)| rect.contains(at)).map(|(_, t)| t)
}

#[test]
fn a_right_click_on_a_panel_does_not_reach_what_is_below() {
    let targets = [
        (rect(0., 0., 100., 100.), "card"),
        (rect(0., 80., 30., 20.), "song in the bar"),
    ];
    let covers = [(1, rect(0., 80., 100., 20.))];
    let at = |x, y| target_at(&targets, &covers, vec2(x, y)).copied();
    assert_eq!(at(50., 40.), Some("card"));
    assert_eq!(at(10., 90.), Some("song in the bar"));
    assert_eq!(at(50., 90.), None, "a free spot of the bar");
}

fn copy(ctx: &mut Context, uri: &str) {
    let link = uri.strip_prefix("spotify:").map_or_else(
        || uri.to_owned(),
        |s| format!("https://open.spotify.com/{}", s.replace(':', "/")),
    );
    ctx.copy_text(link);
    ctx.toast(Some(Icon::Copy), tr("Link copied"))
}

/// Where a song comes from, when it is not a playlist.
pub const QUEUE: &str = "queue";
const ROW_H: f32 = 38.;
const DIVIDER_H: f32 = 9.;
const MENU_PAD: f32 = 10.;
const PICK_W: f32 = 300.;

enum PickAction {
    Back,
    OpenFolder(LibraryItem),
    Add(LibraryItem, Track),
    Create(Track),
}

impl Desk {
    pub fn popup(&mut self, ctx: &mut Context, menu: Menu) {
        if matches!(&menu, Menu::Song(t, _) if t.narration.is_some()) {
            self.open_dj();
            return;
        }
        self.v.menu_focus = matches!(menu, Edit { .. });
        self.v.menu = Some(menu);
        self.v.menu_exit = None;
        self.v.menu_time = ctx.time;
        self.v.menu_pos = ctx.pointer_or(ctx.screen.center());
        self.v.submenu = None;
        self.v.submenu_time = ctx.time;
        ctx.set_focus(None);
        ctx.request_repaint()
    }

    fn options(&self, m: &Menu, ctx: &Context) -> Vec<Entry> {
        let mut list = Vec::new();
        match m {
            Song(t, src) => {
                let track = (**t).clone();
                let local = is_local_uri(&track.uri);
                list.push(Entry::new(Icon::Play, tr("Play"), Do::PlayTrack));
                list.push(Entry::new(Icon::Forward, tr("Play next"), Do::Queue(true)));
                if !local {
                    list.push(
                        Entry::submenu(
                            Icon::Plus,
                            tr("Add to playlist"),
                            SubKind::Pick(Box::new(track.clone())),
                        )
                        .divider(),
                    );
                    if track.uri.starts_with("spotify:track:") {
                        let saved = self.saved(&track.uri);
                        list.push(Entry::new(
                            Icon::Heart,
                            if saved {
                                tr("Remove from Liked Songs")
                            } else {
                                tr("Add to Liked Songs")
                            },
                            Do::Change(Change::Like(track.clone(), !saved)),
                        ));
                    }
                    list.push(Entry::new(
                        Icon::Queue,
                        tr("Add to queue"),
                        Do::Queue(false),
                    ));
                } else {
                    list.push(Entry::new(
                        Icon::Queue,
                        tr("Add to queue"),
                        Do::Queue(false),
                    ));
                }
                let sleep =
                    Entry::submenu(Icon::Clock, tr("Sleep timer"), SubKind::Sleep).divider();
                list.push(if let Some(hint) = self.sleep_status() {
                    sleep.hint(hint)
                } else {
                    sleep
                });
                if !local {
                    list.push(
                        Entry::new(
                            Icon::Music,
                            tr("Go to track radio"),
                            Do::Radio {
                                label: tf("{name} Radio", &[("name", &track.title)]),
                                context: track.uri.clone(),
                                seed: track.uri.clone(),
                            },
                        )
                        .divider(),
                    );
                    let artists: Vec<ArtistRef> = track
                        .artists
                        .iter()
                        .filter(|a| !a.uri.is_empty() && a.uri.starts_with("spotify:artist:"))
                        .cloned()
                        .collect();
                    if artists.len() == 1 {
                        list.push(Entry::new(
                            Icon::User,
                            tr("Go to artist"),
                            Do::Open(Route::item(&artists[0].uri)),
                        ));
                    } else if artists.len() > 1 {
                        list.push(Entry::submenu(
                            Icon::User,
                            tr("Go to artist"),
                            SubKind::Artists(artists),
                        ));
                    }
                    if let Some(al) = track.album.as_ref().filter(|a| !a.uri.is_empty()) {
                        list.push(Entry::new(
                            Icon::Layers,
                            tr("Go to album"),
                            Do::Open(Route::item(&al.uri)),
                        ));
                    }
                    if track.uri.starts_with("spotify:track:") {
                        list.push(Entry::new(
                            Icon::Info,
                            tr("View credits"),
                            Do::Credits(Box::new(track.clone())),
                        ));
                    }
                    if let Some(place) = src.as_ref().filter(|(u, _)| u == QUEUE).and_then(|(_, n)| n.parse().ok()) {
                        list.push(Entry::new(Icon::Close, tr("Remove from queue"), Do::Unqueue(place)).divider());
                    }
                    if let Some((u, id)) = src {
                        if let Some(Page::List(p)) =
                            self.pages.get(&Route::item(u)).map(AsRef::as_ref)
                        {
                            if let Some(i) = p.uids.iter().position(|v| v == id) {
                                let mv = |pos| Do::Change(Change::Move(u.clone(), vec![id.clone()], pos));
                                let mut added = false;
                                let mut add = |entry: Entry| {
                                    if !added {
                                        list.push(Entry {
                                            divider: true,
                                            ..entry
                                        });
                                        added = true;
                                    } else {
                                        list.push(entry);
                                    }
                                };
                                if self.playlist_sort_for(u, false).key == PlaylistSort::Custom {
                                    if i > 0 {
                                        add(Entry::new(
                                            Icon::ChevronUp,
                                            tr("Move up"),
                                            mv(Position::BeforeUid(p.uids[i - 1].clone())),
                                        ));
                                        add(Entry::new(
                                            Icon::ArrowUp,
                                            tr("Move to top"),
                                            mv(Position::Top),
                                        ))
                                    }
                                    if i + 1 < p.uids.len() {
                                        add(Entry::new(
                                            Icon::ChevronDown,
                                            tr("Move down"),
                                            mv(Position::AfterUid(p.uids[i + 1].clone())),
                                        ));
                                        add(Entry::new(
                                            Icon::Download,
                                            tr("Move to bottom"),
                                            mv(Position::Bottom),
                                        ))
                                    }
                                }
                                add(Entry::new(
                                    Icon::Trash,
                                    tr("Remove from playlist"),
                                    Do::Change(Change::Remove(u.clone(), id.clone())),
                                )
                                .danger())
                            }
                        }
                    }
                    let shift = ctx.input.modifiers.shift;
                    list.push(
                        if shift {
                            Entry::new(Icon::Copy, tr("Copy link"), Do::Copy(track.uri.clone()))
                        } else {
                            Entry::new(Icon::Share, tr("Share"), Do::Share(track.uri.clone()))
                        }
                        .divider(),
                    );
                }
            }
            Artist { uri, name } => {
                let following = self.saved(uri);
                list.push(Entry::new(
                    if following { Icon::Check } else { Icon::Plus },
                    if following {
                        tr("Unfollow")
                    } else {
                        tr("Follow")
                    },
                    Do::Change(Change::Save(
                        LibraryItem {
                            uri: uri.clone(),
                            kind: LibraryKind::Artist,
                            name: name.clone(),
                            ..Default::default()
                        },
                        !following,
                    )),
                ));
                let blocked = self.artist_blocked(uri);
                list.push(Entry::new(
                    Icon::Minus,
                    if blocked {
                        tr("Allow this artist")
                    } else {
                        tr("Don't play this artist")
                    },
                    Do::BlockArtist {
                        uri: uri.clone(),
                        name: name.clone(),
                        blocked: !blocked,
                    },
                ));
                list.push(Entry::new(
                    Icon::Music,
                    tr("Go to artist radio"),
                    Do::Radio {
                        label: tf("{name} Radio", &[("name", &name)]),
                        context: uri.clone(),
                        seed: String::new(),
                    },
                ));
                list.push(Entry::new(
                    Icon::Warning,
                    tr("Report"),
                    Do::OpenUrl("https://support.spotify.com/content-policy-reporting/".into()),
                ));
                let shift = ctx.input.modifiers.shift;
                list.push(if shift {
                    Entry::new(Icon::Copy, tr("Copy link"), Do::Copy(uri.clone()))
                } else {
                    Entry::new(Icon::Share, tr("Share"), Do::Share(uri.clone()))
                });
            }
            Library(i) if i.kind == LibraryKind::Folder => {
                list.push(Entry::new(
                    Icon::Folder,
                    tr("Open folder"),
                    Do::Open(Route::Library(i.uri.clone())),
                ));
                list.push(Entry::new(
                    Icon::Pencil,
                    tr("Rename"),
                    Do::Next(Edit {
                        uri: i.uri.clone(),
                        name: i.name.clone(),
                        desc: String::new(),
                        folder: true,
                    }),
                ));
                list.push(
                    Entry::new(
                        Icon::Trash,
                        tr("Delete folder"),
                        Do::Next(Delete(i.uri.clone(), i.name.clone())),
                    )
                    .danger(),
                );
            }
            Library(_) | Details(..) => {
                let (u, name, own, item) = match m {
                    Library(i) => (
                        &i.uri,
                        &i.name,
                        i.kind == LibraryKind::Playlist && i.subtitle == "You",
                        Some(i),
                    ),
                    Details(u, n, b) => (u, n, *b, self.library().iter().find(|i| i.uri == *u)),
                    _ => unreachable!(),
                };
                let u = match item.map(|i| i.kind) {
                    Some(LibraryKind::LikedSongs) => LIKED.into(),
                    Some(LibraryKind::YourEpisodes) => {
                        format!("spotify:playlist:{YOUR_EPISODES_PLAYLIST_ID}")
                    }
                    _ => u.clone(),
                };
                list.push(Entry::new(
                    Icon::Play,
                    tr("Play"),
                    Do::Play(Route::item(&u)),
                ));
                list.push(Entry::new(
                    Icon::ChevronRight,
                    tr("Open"),
                    Do::Open(Route::item(&u)),
                ));
                // Made here: there is nothing to share or to save.
                if liked_by::artist_in(&u).is_some() {
                    return list;
                }
                if let Some(i) = item {
                    list.push(Entry::new(
                        Icon::Pin,
                        if i.pinned {
                            tr("Unpin")
                        } else {
                            tr("Pin to library")
                        },
                        Do::Pin(i.uri.clone(), !i.pinned),
                    ));
                    if i.kind == LibraryKind::Playlist {
                        list.push(Entry::new(
                            Icon::Folder,
                            tr("Move to:"),
                            Do::Next(Move(u.clone())),
                        ))
                    }
                    if !own
                        && !matches!(i.kind, LibraryKind::LikedSongs | LibraryKind::YourEpisodes)
                    {
                        list.push(Entry::new(
                            Icon::Minus,
                            tr("Remove from library"),
                            Do::Change(Change::Save(i.clone(), false)),
                        ))
                    }
                }
                if u.starts_with("spotify:playlist:") && !name.is_empty() {
                    let all = details::whole(&u, name);
                    list.push(Entry::submenu(Icon::Plus, tr("Add to another playlist"), SubKind::Pick(Box::new(all))));
                    let out = self.v.no_taste.contains(&u);
                    list.push(Entry::new(
                        Icon::Sparkles,
                        if out { tr("Include in your taste") } else { tr("Exclude from your taste") },
                        Do::Change(Change::Taste(u.clone(), out)),
                    ));
                }
                if own {
                    list.push(Entry::new(
                        Icon::Pencil,
                        tr("Edit details"),
                        Do::Edit(u.clone()),
                    ));
                    // Both, until Spotify says how it is.
                    let shown = self.v.public_lists.as_ref().map(|all| all.contains(&u));
                    if shown != Some(true) {
                        list.push(Entry::new(
                            Icon::Eye,
                            tr("Make public"),
                            Do::Change(Change::Public(u.clone(), true)),
                        ));
                    }
                    if shown != Some(false) {
                        list.push(Entry::new(
                            Icon::User,
                            tr("Make private"),
                            Do::Change(Change::Public(u.clone(), false)),
                        ));
                    }
                    list.push(
                        Entry::new(
                            Icon::Trash,
                            tr("Delete playlist"),
                            Do::Next(Delete(u.clone(), name.clone())),
                        )
                        .danger(),
                    );
                }
                list.push(Entry::new(Icon::Link, tr("Copy link"), Do::Copy(u)));
            }
            Move(u) => {
                list.push(Entry::new(
                    Icon::ArrowUp,
                    tr("Top of library"),
                    Do::Change(Change::Place(u.clone(), Root::Top)),
                ));
                list.push(Entry::new(
                    Icon::Download,
                    tr("Bottom of library"),
                    Do::Change(Change::Place(u.clone(), Root::Bottom)),
                ));
                for f in self
                    .library()
                    .iter()
                    .filter(|i| i.kind == LibraryKind::Folder)
                {
                    if let Some((_, hash)) = f.uri.rsplit_once(":folder:") {
                        list.push(Entry::new(
                            Icon::Folder,
                            f.name.clone(),
                            Do::Change(Change::Place(
                                u.clone(),
                                Root::BeforeUri(format!("spotify:end-group:{hash}")),
                            )),
                        ))
                    }
                }
            }
            _ => (),
        }
        list
    }

    fn dismiss_menu(&mut self, ctx: &mut Context, menu: Menu, confirmed: bool) {
        if matches!(menu, Edit { .. }) {
            self.v.create_add_track = None;
        }
        ctx.set_focus(None);
        ctx.request_repaint();
        if ctx.theme.reduce_motion {
            self.v.logout = confirmed && matches!(menu, Logout);
        } else {
            self.v.menu_exit = Some(MenuExit {
                at: ctx.time,
                confirmed,
            });
            self.v.menu = Some(menu);
        }
    }

    fn menu_dims(&self, ctx: &Context, m: &Menu, entries: &[Entry]) -> (f32, f32, f32) {
        let dialog = matches!(m, Edit { .. } | Delete(..) | Repeated(..) | Clear);
        let list = matches!(m, Edit { uri, folder, .. } if !uri.is_empty() && !*folder);
        let w = if list {
            details::SIZE.x.min(ctx.screen.width() - 32.)
        } else if dialog {
            428.
        } else if matches!(m, Song(..)) || matches!(m, Artist { .. }) {
            286.
        } else {
            278.
        };
        let w = if matches!(m, Create) { CREATE_W.min(ctx.screen.width() - 24.) } else { w };
        let pad = if dialog { 22. } else { MENU_PAD };
        let content: f32 = entries
            .iter()
            .enumerate()
            .map(|(i, e)| ROW_H + if i > 0 && e.divider { DIVIDER_H } else { 0. })
            .sum();
        let h = match m {
            _ if list => details::SIZE.y,
            Create => 3. * CREATE_ROW + CREATE_REST + pad * 2. + 2.,
            Edit { .. } => 200.,
            Delete(..) | Repeated(..) | Clear => 206.,
            _ => (content + pad * 2. + 2.).clamp(62., ctx.screen.height() - 24.),
        };
        (w, h, pad)
    }

    fn pick_items(&self, pick: &PickState) -> Vec<LibraryItem> {
        let source: Vec<LibraryItem> = if pick.folder.is_some() {
            pick.items.clone().unwrap_or_default()
        } else {
            self.library()
                .iter()
                .filter(|i| {
                    matches!(
                        i.kind,
                        LibraryKind::LikedSongs | LibraryKind::Playlist | LibraryKind::Folder
                    )
                })
                .cloned()
                .collect()
        };
        let q = plain(pick.query.trim());
        source
            .into_iter()
            .filter(|i| q.is_empty() || plain(&i.name).contains(&q))
            // A playlist goes neither to itself nor to the likes.
            .filter(|i| !details::is_whole(&pick.track) || i.uri != pick.track.uri && i.kind != LibraryKind::LikedSongs)
            .collect()
    }

    fn submenu_size(&self, ctx: &Context, sub: &Submenu) -> Vec2 {
        match sub {
            Submenu::Sleep => {
                let rows = 7 + if self.v.sleep.is_some() { 1 } else { 0 };
                let extra = if self.v.sleep.is_some() {
                    DIVIDER_H
                } else {
                    0.
                };
                vec2(226., ROW_H * rows as f32 + extra + MENU_PAD * 2. + 2.)
            }
            Submenu::Artists(artists) => {
                let rows = artists.len().max(1);
                vec2(236., ROW_H * rows as f32 + MENU_PAD * 2. + 2.)
            }
            Submenu::Pick(pick) => {
                let items = self.pick_items(pick);
                let rows = if pick.loading || items.is_empty() {
                    1
                } else {
                    items.len()
                };
                let list_h = (rows as f32 * ROW_H).min(ROW_H * 9.);
                let back = if pick.folder.is_some() { 34. } else { 0. };
                let h = MENU_PAD * 2. + 42. + back + ROW_H + 10. + list_h + 4.;
                vec2(PICK_W, h.clamp(220., ctx.screen.height() - 24.))
            }
        }
    }

    fn submenu_pos(ctx: &Context, anchor: Rect, size: Vec2) -> Vec2 {
        let screen = ctx.screen.shrink(10.);
        let x = if anchor.right() + 8. + size.x <= screen.right() {
            anchor.right() + 8.
        } else {
            (anchor.left() - 8. - size.x).max(screen.left())
        };
        let y = anchor.top().min(screen.bottom() - size.y).max(screen.top());
        vec2(x, y)
    }

    fn same_submenu(sub: &Submenu, kind: &SubKind) -> bool {
        match (sub, kind) {
            (Submenu::Sleep, SubKind::Sleep) => true,
            (Submenu::Artists(a), SubKind::Artists(b)) => {
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| x.uri == y.uri)
            }
            (Submenu::Pick(p), SubKind::Pick(t)) => p.track.uri == t.uri,
            _ => false,
        }
    }

    fn open_pick_folder(&mut self, folder: LibraryItem, request: u64) {
        if let Some(Submenu::Pick(pick)) = self.v.submenu.as_mut() {
            pick.folder = Some(folder);
            pick.items = None;
            pick.loading = true;
            pick.query.clear();
            pick.request = request;
            pick.focus = true;
        }
        if let Some(Submenu::Pick(pick)) = self.v.submenu.as_ref() {
            if let Some(folder) = &pick.folder {
                self.jobs.library_folder(folder.uri.clone(), request);
            }
        }
    }

    pub fn menu(&mut self, ctx: &mut Context) {
        let Some(mut m) = self.v.menu.take() else {
            return;
        };
        let mut entries = self.options(&m, ctx);
        if ctx.input.secondary_clicked && ctx.time > self.v.menu_time && self.v.menu_exit.is_none()
        {
            let pointer = ctx.input.pointer.unwrap_or(self.v.menu_pos);
            let target = target_at(&self.v.right_targets, &self.v.right_covers, pointer).cloned();
            let (w, h, _) = self.menu_dims(ctx, &m, &entries);
            let area = if matches!(m, Edit { .. } | Delete(..) | Repeated(..) | Clear | Logout) {
                Rect::from_center_size(ctx.screen.center(), vec2(w, h))
            } else {
                Rect::from_min_size(self.v.menu_pos, vec2(w, h))
                    .clamp_inside(ctx.screen.shrink(12.))
            };
            let sub_rect = self.v.submenu.as_ref().map(|sub| {
                let size = self.submenu_size(ctx, sub);
                Rect::from_min_size(self.v.submenu_pos, size).clamp_inside(ctx.screen.shrink(8.))
            });
            let inside = area.contains(pointer) || sub_rect.is_some_and(|r| r.contains(pointer));
            if let Some(target_menu) = target {
                if target_menu.same_target(&m) {
                    self.dismiss_menu(ctx, m.clone(), false);
                    if self.v.menu_exit.is_none() {
                        return;
                    }
                } else if !inside {
                    self.v.menu = Some(target_menu.clone());
                    self.v.menu_exit = None;
                    self.v.menu_time = ctx.time;
                    self.v.menu_pos = pointer;
                    self.v.submenu = None;
                    self.v.submenu_time = ctx.time;
                    ctx.set_focus(None);
                    ctx.request_repaint();
                    m = target_menu;
                    entries = self.options(&m, ctx);
                } else {
                    self.dismiss_menu(ctx, m.clone(), false);
                    if self.v.menu_exit.is_none() {
                        return;
                    }
                }
            } else {
                self.dismiss_menu(ctx, m.clone(), false);
                if self.v.menu_exit.is_none() {
                    return;
                }
            }
        }
        let closing = self.v.menu_exit.is_some();
        let entered = |now: f64| ((now - self.v.menu_time) / 0.18).clamp(0., 1.) as f32;
        let appear = |t: f32| 1. - (1. - t).powi(3);
        let (t, presence) = if let Some(exit) = &self.v.menu_exit {
            let progress = ((ctx.time - exit.at) / 0.15) as f32;
            if progress >= 1. || ctx.theme.reduce_motion {
                self.v.logout = exit.confirmed && matches!(m, Logout);
                self.v.menu_exit = None;
                self.v.submenu = None;
                ctx.set_focus(None);
                ctx.request_repaint();
                return;
            }
            let from = entered(exit.at);
            let fade = 1. - smoothstep(0., 1., progress);
            (from * (1. - progress), appear(from) * fade)
        } else if ctx.theme.reduce_motion {
            (1., 1.)
        } else {
            let t = entered(ctx.time);
            (t, appear(t))
        };
        if t < 1. || closing {
            ctx.request_repaint();
        }
        let mut escape = ctx.input.take_key(Key::Escape);
        if matches!(m, Logout) {
            match sign_out_dialog(ctx, self.v.menu_time, t, presence, closing, escape, self.hosted()) {
                Some(confirmed) if !closing => self.dismiss_menu(ctx, m, confirmed),
                _ => self.v.menu = Some(m),
            }
            return;
        }
        if !closing && escape && self.v.submenu.is_some() {
            self.v.submenu = None;
            self.v.submenu_time = ctx.time;
            escape = false;
            ctx.set_focus(None);
            ctx.request_repaint();
        }
        let dialog = matches!(m, Edit { .. } | Delete(..) | Repeated(..) | Clear);
        let (w, h, pad) = self.menu_dims(ctx, &m, &entries);
        let area = if dialog {
            Rect::from_center_size(ctx.screen.center(), vec2(w, h))
        } else {
            Rect::from_min_size(self.v.menu_pos, vec2(w, h)).clamp_inside(ctx.screen.shrink(12.))
        };
        let block = ctx.layer(Id::new("scrim"), Order::Modal);
        ctx.interact(
            Id::new("block"),
            ctx.screen,
            ctx.screen,
            block,
            Sense::Click,
        );
        let s = ctx.screen;
        ctx.painter(block, s).fill(
            s,
            0.,
            Color::black(if dialog { 0.52 * t } else { 0.14 * t }),
        );
        let mut submenu = self.v.submenu.take();
        let sub_rect_now = submenu.as_ref().map(|sub| {
            let size = self.submenu_size(ctx, sub);
            Rect::from_min_size(self.v.submenu_pos, size).clamp_inside(ctx.screen.shrink(8.))
        });
        let mut close = escape;
        if ctx.input.pressed {
            if let Some(p) = ctx.input.pointer {
                if !area.contains(p) && !sub_rect_now.is_some_and(|r| r.contains(p)) {
                    close = true;
                }
            }
        }
        let mut selected: Option<Do> = None;
        let mut pick_action: Option<PickAction> = None;
        let mut open_sub: Option<(SubKind, Rect)> = None;
        let mut plain_hover = false;
        let offset = 1. - presence;
        let panel_rect = area.scale_from_center(1. - 0.08 * offset, 1. - 0.12 * offset);
        Panel::new(("options", self.v.menu_time.to_bits()), panel_rect)
            .presence(1. - offset)
            .order(Order::Popup)
            .padding(pad)
            .corner(wing(if dialog { 24. } else { 22. }))
            .show(ctx, |ui| {
                if closing || close {
                    freeze_menu(ui);
                }
                let a = ui.available();
                match &mut m {
                    Edit {
                        uri,
                        name,
                        desc,
                        folder,
                    } if !uri.is_empty() && !*folder => {
                        let _ = uri;
                        if let Some(c) = self.details_window(ui, name, desc, &mut close) {
                            selected = Some(Do::Change(c));
                        }
                    }
                    Edit { uri, name, folder, .. } => {
                        let create = uri.is_empty();
                        heading(
                            ui,
                            match (create, *folder) {
                                (true, true) => tr("Create folder"),
                                (true, false) => tr("Create playlist"),
                                _ => tr("Rename folder"),
                            },
                        );
                        let r = ui.add(TextEdit::new(name).width(a.width()).hint(tr("Name")));
                        if self.v.menu_focus {
                            ui.ctx.set_focus(Some(r.id));
                            self.v.menu_focus = false;
                        }
                        let valid = !name.trim().is_empty();
                        if buttons(ui, a, if create { tr("Create") } else { tr("Save") }, tr("Cancel"), &mut close)
                            && valid
                        {
                            selected = Some(Do::Change(if create {
                                Change::Create(name.trim().into(), *folder)
                            } else {
                                Change::Edit(
                                    uri.clone(),
                                    name.trim().into(),
                                    String::new(),
                                )
                            }))
                        }
                    }
                    Delete(..) | Repeated(..) | Clear => {
                        let (label, body, ok) = match &m {
                            Delete(u, n) => (
                                tr("Remove from library?"),
                                if u.contains(":folder:") {
                                    tf(
                                        "Delete “{name}” and all playlists inside this folder?",
                                        &[("name", &n)],
                                    )
                                } else {
                                    tf("Remove “{name}” from your library?", &[("name", &n)])
                                },
                                tr("Delete"),
                            ),
                            Repeated(_, n, songs, there) => {
                                let (name, fresh) = (ellipsize(n, 34), fresh(songs, there).len());
                                let body = match (songs.as_slice(), fresh) {
                                    ([t], _) => tf(
                                        "“{song}” is already in “{name}”.",
                                        &[("song", &ellipsize(&t.title, 44)), ("name", &name)],
                                    ),
                                    (_, 0) => tf("All of these songs are already in “{name}”.", &[("name", &name)]),
                                    (all, fresh) => tf(
                                        "“{name}” already has {count} of these {total} songs.",
                                        &[
                                            ("count", &(all.len() - fresh).to_string()),
                                            ("total", &all.len().to_string()),
                                            ("name", &name),
                                        ],
                                    ),
                                };
                                let ok = if fresh > 0 { tr("Add only the new ones") } else { tr("Add anyway") };
                                (tr("Already in this playlist"), body, ok)
                            }
                            _ => (
                                tr("Clear audio cache?"),
                                tr("Downloaded audio will be fetched again as needed.")
                                    .into(),
                                tr("Clear"),
                            ),
                        };
                        heading(ui, label);
                        para(ui, &ellipsize(&body, 120));
                        // With some new ones the other way is to add them all.
                        let every = match &m {
                            Repeated(_, _, songs, there) if !fresh(songs, there).is_empty() => Some(tr("Add all")),
                            _ => None,
                        };
                        let mut aside = false;
                        let pressed = buttons(ui, a, ok, every.unwrap_or(tr("Cancel")), &mut aside);
                        if let (Repeated(u, _, songs, _), true, Some(_)) = (&m, aside, every) {
                            selected = Some(Do::Change(Change::Add(u.clone(), songs.clone(), None)));
                        }
                        close |= aside;
                        if pressed {
                            match &m {
                                Delete(u, _) => {
                                    selected = Some(Do::Change(Change::Delete(u.clone())))
                                }
                                Repeated(u, _, songs, there) => {
                                    let new = fresh(songs, there);
                                    let add = if new.is_empty() { songs.clone() } else { new };
                                    selected = Some(Do::Change(Change::Add(u.clone(), add, None)))
                                }
                                _ => self.clear_cache(),
                            }
                            close = true
                        }
                    }
                    Create => selected = create_rows(ui),
                    _ => {
                        if entries.is_empty() {
                            para(ui, tr("No editable playlists. Create one in Your Library."));
                        }
                        ScrollArea::new().bar_inset(-7.).show(ui, |ui| {
                            ui.spacing = 0.;
                            for (n, entry) in entries.into_iter().enumerate() {
                                if n > 0 && entry.divider {
                                    let sp = row(ui, DIVIDER_H);
                                    ui.painter().fill(
                                        rect(sp.left() + 11., sp.center().y, sp.width() - 22., 1.),
                                        0.,
                                        Color::white(0.09),
                                    );
                                }
                                let b = row(ui, ROW_H);
                                if !ui.clip.intersects(&b) {
                                    continue;
                                }
                                let (r, hv) = hit(ui, ("menu-item", n), b, &entry.label);
                                let down = press(ui, &r);
                                let item = b.shrink(down * 1.5);
                                let danger = entry.danger;
                                let icon_color = if danger || entry.icon == Icon::Heart {
                                    PINK
                                } else {
                                    muted_color().lerp(WHITE, hv)
                                };
                                let text_color = if danger {
                                    PINK
                                } else {
                                    WHITE.lerp(muted_color(), 0.08 * (1. - hv))
                                };
                                let mut p = ui.painter();
                                p.fill(item, wing(12.), Color::white(0.105 * hv));
                                p.stroke(item, wing(12.), 1., Color::white(0.075 * hv));
                                p.icon(
                                    vec2(item.left() + 20., item.center().y),
                                    18.,
                                    entry.icon,
                                    icon_color,
                                );
                                drop(p);
                                let mut label_right = item.right() - 14.;
                                if entry.submenu.is_some() {
                                    ui.painter().icon(
                                        vec2(item.right() - 17., item.center().y),
                                        15.,
                                        Icon::ChevronRight,
                                        muted_color().lerp(WHITE, hv),
                                    );
                                    label_right -= 22.;
                                }
                                if let Some(hint) = &entry.hint {
                                    let tw = ui.ctx.measure(hint, 12.5, Weight::Medium).x;
                                    text(
                                        ui,
                                        rect(
                                            label_right - tw - 4.,
                                            item.top(),
                                            tw + 4.,
                                            ROW_H,
                                        ),
                                        hint,
                                        12.5,
                                        Weight::Medium,
                                        faint_color().lerp(muted_color(), hv),
                                    );
                                    label_right -= tw + 10.;
                                }
                                text(
                                    ui,
                                    rect(
                                        item.left() + 42.,
                                        item.top(),
                                        (label_right - item.left() - 42.).max(20.),
                                        ROW_H,
                                    ),
                                    &entry.label,
                                    14.5,
                                    Weight::Medium,
                                    text_color,
                                );
                                if r.hovered {
                                    if let Some(kind) = entry.submenu.clone() {
                                        open_sub = Some((kind, b));
                                    } else if entry.action.is_some() {
                                        plain_hover = true;
                                    }
                                }
                                if r.clicked() {
                                    if let Some(action) = entry.action {
                                        selected = Some(action);
                                    } else if let Some(kind) = entry.submenu.clone() {
                                        open_sub = Some((kind, b));
                                    }
                                }
                            }
                        });
                    }
                }
            });
        if let Some((kind, anchor)) = open_sub {
            if !submenu
                .as_ref()
                .is_some_and(|sub| Self::same_submenu(sub, &kind))
            {
                let (sub, size) = match kind {
                    SubKind::Sleep => (Submenu::Sleep, Vec2::ZERO),
                    SubKind::Artists(a) => (Submenu::Artists(a), Vec2::ZERO),
                    SubKind::Pick(t) => (Submenu::Pick(PickState::new(*t)), Vec2::ZERO),
                };
                let size = if size.x > 0. {
                    size
                } else {
                    self.submenu_size(ctx, &sub)
                };
                self.v.submenu_pos = Self::submenu_pos(ctx, anchor, size);
                self.v.submenu_time = ctx.time;
                submenu = Some(sub);
                ctx.request_repaint();
            }
        } else if plain_hover {
            submenu = None;
        }
        if let Some(mut sub) = submenu {
            let size = self.submenu_size(ctx, &sub);
            let screen = ctx.screen.shrink(8.);
            let pos = vec2(
                self.v
                    .submenu_pos
                    .x
                    .min(screen.right() - size.x)
                    .max(screen.left()),
                self.v
                    .submenu_pos
                    .y
                    .min(screen.bottom() - size.y)
                    .max(screen.top()),
            );
            self.v.submenu_pos = pos;
            let rect = Rect::from_min_size(pos, size);
            let sub_presence = if closing {
                presence
            } else if ctx.theme.reduce_motion {
                1.
            } else {
                appear(((ctx.time - self.v.submenu_time) / 0.14).clamp(0., 1.) as f32)
            };
            if sub_presence < 1. || closing {
                ctx.request_repaint();
            }
            if sub_presence > 0.001 {
                Panel::new(("submenu", self.v.submenu_time.to_bits()), rect)
                    .presence(sub_presence)
                    .order(Order::Popup)
                    .padding(MENU_PAD)
                    .corner(wing(22.))
                    .show(ctx, |ui| {
                        if closing || close {
                            freeze_menu(ui);
                        }
                        ui.opacity *= sub_presence;
                        let action = self.draw_submenu(ui, &mut sub);
                        match action {
                            Some(SubAction::Do(d)) => selected = Some(d),
                            Some(SubAction::Pick(p)) => pick_action = Some(p),
                            None => {}
                        }
                    });
            }
            let consumed = selected.is_some() || pick_action.is_some();
            let keep_pick = pick_action
                .as_ref()
                .is_some_and(|a| matches!(a, PickAction::Back | PickAction::OpenFolder(_)));
            if !closing && selected.is_none() && !close && (!consumed || keep_pick) {
                self.v.submenu = Some(sub);
            }
        }
        if closing {
            self.v.menu = Some(m);
        } else if let Some(action) = pick_action {
            match action {
                PickAction::Back => {
                    if let Some(Submenu::Pick(pick)) = self.v.submenu.as_mut() {
                        pick.folder = None;
                        pick.items = None;
                        pick.loading = false;
                        pick.query.clear();
                        pick.focus = true;
                    }
                    self.v.menu = Some(m);
                }
                PickAction::OpenFolder(folder) => {
                    let request = if let Some(Submenu::Pick(pick)) = self.v.submenu.as_mut() {
                        pick.request += 1;
                        pick.request
                    } else {
                        1
                    };
                    self.open_pick_folder(folder, request);
                    self.v.menu = Some(m);
                }
                PickAction::Add(item, track) => {
                    self.v.submenu = None;
                    ctx.set_focus(None);
                    if details::is_whole(&track) {
                        self.pour(ctx, &track.uri, item.uri, item.name, false);
                    } else if item.kind == LibraryKind::LikedSongs {
                        if !self.saved(&track.uri) {
                            self.change(ctx, Change::Like(track, true));
                        } else {
                            ctx.toast(Some(Icon::Info), tr("Already in Liked Songs"));
                        }
                    } else {
                        self.add_to_list(ctx, item.uri, item.name, vec![track]);
                    }
                }
                PickAction::Create(track) => {
                    self.v.create_add_track = Some(track);
                    self.v.submenu = None;
                    self.popup(
                        ctx,
                        Edit {
                            uri: String::new(),
                            name: String::new(),
                            desc: String::new(),
                            folder: false,
                        },
                    );
                }
            }
        } else if let Some(d) = selected {
            self.v.submenu = None;
            ctx.set_focus(None);
            match d {
                Do::Change(c) => self.change(ctx, c),
                Do::Open(r) => self.go(r),
                Do::Copy(u) => copy(ctx, &u),
                Do::Share(u) => copy(ctx, &u),
                Do::OpenUrl(u) => ctx
                    .host_commands
                    .push(rust_glass::context::HostCommand::OpenUrl(u)),
                Do::Play(r) => self.play_route(ctx, r),
                Do::Pin(u, on) => self.change(ctx, Change::Pin(u, on)),
                Do::Next(menu) => self.popup(ctx, menu),
                Do::Edit(u) => {
                    if let Some(Page::List(p)) = self.pages.get(&Route::item(&u)).map(AsRef::as_ref)
                    {
                        let list = p.clone();
                        self.edit_list(ctx, &list)
                    } else {
                        self.go(Route::item(&u));
                        self.v.edit_when_ready = Some(u)
                    }
                }
                Do::PlayTrack => {
                    if let Song(t, _) = m {
                        if self.track_blocked(&t) {
                            ctx.toast(Some(Icon::Warning), tr("This artist is blocked."));
                        } else {
                            self.single(&t)
                        }
                    }
                }
                Do::Queue(next) => {
                    if let Song(t, _) = m {
                        if self.track_blocked(&t) {
                            ctx.toast(Some(Icon::Warning), tr("This artist is blocked."));
                        } else if let Err(why) = self.queue_track_active(&t, next) {
                            ctx.toast(Some(Icon::Info), why);
                        } else if next {
                            ctx.toast(Some(Icon::Queue), tr("Playing next"));
                        } else {
                            ctx.toast(Some(Icon::Queue), tr("Added to queue"));
                        }
                    }
                }
                Do::Unqueue(place) => {
                    if let Song(t, _) = m {
                        // Songs may have ended while the menu was open.
                        let same = |&n: &usize| self.audio.upcoming.get(n).is_some_and(|u| u.track.uri == t.uri);
                        if let Some(place) = (0..=place).rev().find(same) {
                            self.queue_remove(&[place]);
                        }
                    }
                }
                Do::Sleep(choice) => match choice {
                    SleepChoice::Minutes(minutes) => self.set_sleep_minutes(ctx, minutes),
                    SleepChoice::EndOfTrack => self.set_sleep_end_of_track(ctx),
                    SleepChoice::Cancel => self.clear_sleep(Some(ctx)),
                },
                Do::Radio {
                    label,
                    context,
                    seed,
                } => {
                    let seed = if !seed.is_empty() {
                        seed
                    } else {
                        self.audio
                            .now_playing
                            .as_ref()
                            .filter(|t| {
                                t.uri == context || t.artists.iter().any(|a| a.uri == context)
                            })
                            .map(|t| t.uri.clone())
                            .unwrap_or_default()
                    };
                    self.serial += 1;
                    self.v.radio = Some(self.serial);
                    self.v.pending_play = None;
                    self.jobs.radio(self.serial, label, context, seed);
                    ctx.toast(Some(Icon::Music), tr("Starting radio…"));
                }
                Do::BlockArtist { uri, name, blocked } => {
                    if blocked {
                        if !self.extra.blocked_artists.contains(&uri) {
                            self.extra.blocked_artists.push(uri);
                        }
                        ctx.toast(
                            Some(Icon::Info),
                            &tf("{name} won't be played", &[("name", &name)]),
                        );
                    } else {
                        self.extra.blocked_artists.retain(|u| u != &uri);
                        ctx.toast(
                            Some(Icon::Info),
                            &tf("{name} can be played again", &[("name", &name)]),
                        );
                    }
                    if blocked
                        && self
                            .audio
                            .now_playing
                            .as_ref()
                            .is_some_and(|t| self.track_blocked(t))
                    {
                        let has_next = self
                            .audio
                            .upcoming
                            .iter()
                            .any(|u| !self.track_blocked(&u.track));
                        if has_next {
                            let song = self.audio.now_playing.as_ref().map(|t| t.uri.clone());
                            self.v.blocked_skip = song.map(|uri| (uri, std::time::Instant::now()));
                            self.skip(1);
                        } else if self.audio.is_playing() {
                            self.pause_active();
                        }
                    }
                    self.save();
                }
                Do::Credits(track) => self.open_credits(ctx, *track),
            }
        } else if close {
            self.v.submenu = None;
            self.dismiss_menu(ctx, m, false);
        } else {
            self.v.menu = Some(m);
        }
    }

    fn draw_submenu(&self, ui: &mut Ui, menu_sub: &mut Submenu) -> Option<SubAction> {
        ui.spacing = 0.;
        match menu_sub {
            Submenu::Sleep => {
                for (label, choice) in [
                    (tr("5 minutes"), SleepChoice::Minutes(5)),
                    (tr("10 minutes"), SleepChoice::Minutes(10)),
                    (tr("15 minutes"), SleepChoice::Minutes(15)),
                    (tr("30 minutes"), SleepChoice::Minutes(30)),
                    (tr("45 minutes"), SleepChoice::Minutes(45)),
                    (tr("1 hour"), SleepChoice::Minutes(60)),
                    (tr("End of track"), SleepChoice::EndOfTrack),
                ] {
                    let item = submenu_row(ui, label, None, false);
                    if item.clicked {
                        return Some(SubAction::Do(Do::Sleep(choice)));
                    }
                }
                if self.v.sleep.is_some() && submenu_divider(ui, tr("Turn off timer"), false) {
                    return Some(SubAction::Do(Do::Sleep(SleepChoice::Cancel)));
                }
                None
            }
            Submenu::Artists(artists) => {
                if artists.is_empty() {
                    submenu_label_row(ui, tr("No artists listed"));
                    return None;
                }
                for ar in artists.iter() {
                    let item = submenu_row(ui, &ar.name, Some(Icon::User), false);
                    if item.clicked {
                        return Some(SubAction::Do(Do::Open(Route::item(&ar.uri))));
                    }
                }
                None
            }
            Submenu::Pick(pick) => {
                let sr = row(ui, 42.);
                let hint = if pick.folder.is_some() {
                    tr("Search this folder")
                } else {
                    tr("Search playlists")
                };
                let r = ui.in_rect("pick-search", sr, |ui| {
                    ui.add(
                        TextEdit::new(&mut pick.query)
                            .search()
                            .hint(hint)
                            .width(sr.width()),
                    )
                });
                if pick.focus {
                    ui.ctx.set_focus(Some(r.id));
                    pick.focus = false;
                }
                if let Some(folder) = pick.folder.clone() {
                    let b = row(ui, 34.);
                    let (r, h) = hit(ui, "pick-back", b, tr("Back"));
                    ui.painter().fill(b, even(11.), Color::white(0.06 * h));
                    ui.painter().icon(
                        vec2(b.left() + 14., b.center().y),
                        16.,
                        Icon::ChevronLeft,
                        muted_color().lerp(WHITE, h),
                    );
                    text(
                        ui,
                        sub(b, 32., 0., b.width() - 40., 34.),
                        &tf("Back to playlists  ·  {name}", &[("name", &folder.name)]),
                        13.5,
                        Weight::Medium,
                        muted_color().lerp(WHITE, h),
                    );
                    if r.clicked() {
                        return Some(SubAction::Pick(PickAction::Back));
                    }
                }
                let track = pick.track.clone();
                let create = submenu_row(ui, tr("Create playlist"), Some(Icon::Plus), false);
                if create.clicked {
                    return Some(SubAction::Pick(PickAction::Create(track)));
                }
                let line = row(ui, 10.);
                ui.painter().fill(
                    rect(line.left() + 8., line.center().y, line.width() - 16., 1.),
                    0.,
                    Color::white(0.10),
                );
                let list_h = ui.available_height().max(60.);
                if pick.loading {
                    ScrollArea::new()
                        .id("pick-list")
                        .height(list_h)
                        .show(ui, |ui| {
                            let a = row(ui, 76.);
                            spinner(ui, a.center(), 1.);
                        });
                    return None;
                }
                let items = self.pick_items(pick);
                if items.is_empty() {
                    ScrollArea::new()
                        .id("pick-list")
                        .height(list_h)
                        .show(ui, |ui| {
                            let a = row(ui, 54.);
                            center(
                                ui,
                                a,
                                if pick.query.trim().is_empty() {
                                    tr("No playlists yet")
                                } else {
                                    tr("No matching playlists")
                                },
                                13.5,
                                Weight::Regular,
                                MUTED,
                            );
                        });
                    return None;
                }
                let mut action = None;
                ScrollArea::new()
                    .id("pick-list")
                    .height(list_h)
                    .bar_inset(-7.)
                    .fade(6., 14.)
                    .show(ui, |ui| {
                        ui.spacing = 0.;
                        for (n, item) in items.iter().enumerate() {
                            if action.is_some() {
                                break;
                            }
                            let b = row(ui, ROW_H);
                            if !ui.clip.intersects(&b) {
                                continue;
                            }
                            let (r, h) = hit(
                                ui,
                                ("pick-item", n, &item.uri),
                                b,
                                item_title(&item.uri, &item.name),
                            );
                            ui.painter().fill(b, even(11.), Color::white(0.085 * h));
                            let is_folder = item.kind == LibraryKind::Folder;
                            let is_liked = item.kind == LibraryKind::LikedSongs;
                            let icon = if is_folder {
                                Icon::Folder
                            } else if is_liked {
                                Icon::Heart
                            } else {
                                Icon::Music
                            };
                            let ic = if is_liked { PINK } else { muted_color().lerp(WHITE, h) };
                            ui.painter()
                                .icon(vec2(b.left() + 19., b.center().y), 17., icon, ic);
                            let c = muted_color().lerp(WHITE, h);
                            text(
                                ui,
                                sub(b, 40., 0., b.width() - 72., ROW_H),
                                item_title(&item.uri, &item.name),
                                14.5,
                                Weight::Medium,
                                c,
                            );
                            if is_folder {
                                ui.painter().icon(
                                    vec2(b.right() - 18., b.center().y),
                                    15.,
                                    Icon::ChevronRight,
                                    MUTED,
                                );
                            }
                            if r.clicked() {
                                if is_folder {
                                    action = Some(PickAction::OpenFolder(item.clone()));
                                } else {
                                    action = Some(PickAction::Add(item.clone(), track.clone()));
                                }
                            }
                        }
                    });
                action.map(SubAction::Pick)
            }
        }
    }
}

const CREATE_W: f32 = 356.;
const CREATE_ROW: f32 = 70.;
const CREATE_REST: f32 = 13.;

/// What can be made: each with its picture and a few words about it.
fn create_rows(ui: &mut Ui) -> Option<Do> {
    ui.spacing = 0.;
    let new = |folder| {
        Do::Next(Edit { uri: String::new(), name: String::new(), desc: String::new(), folder })
    };
    let mut chosen = None;
    if create_row(ui, tr("Playlist"), tr("With the songs and episodes you choose"), Some(Icon::Music)) {
        chosen = Some(new(false));
    }
    if create_row(ui, tr("Blend"), tr("Your taste and a friend’s in one playlist"), None) {
        chosen = Some(Do::Open(Route::Blend(String::new())));
    }
    let rest = row(ui, CREATE_REST);
    ui.painter().fill(rect(rest.left() + 10., rest.center().y, rest.width() - 20., 1.), 0., Color::white(0.09));
    if create_row(ui, tr("Folder"), tr("Keeps your playlists in order"), Some(Icon::Folder)) {
        chosen = Some(new(true));
    }
    chosen
}
/// Without an icon it has the two circles of a Blend.
fn create_row(ui: &mut Ui, name: &str, about: &str, i: Option<Icon>) -> bool {
    let b = row(ui, CREATE_ROW);
    let (r, h) = hit(ui, ("create-row", name), b, name);
    let a = b.shrink(press(ui, &r) * 1.5);
    ui.painter().fill(a, wing(16.), Color::white(0.095 * h));
    ui.painter().stroke(a, wing(16.), 1., Color::white(0.07 * h));
    let tile = sub(a, 10., 11., 48., 48.);
    let mark = accent_color();
    ui.painter().fill(tile, wing(15.), mark.fade(0.13 + 0.12 * h));
    ui.painter().stroke(tile, wing(15.), 1., mark.fade(0.28 + 0.4 * h));
    let mid = tile.center();
    match i {
        Some(i) => ui.painter().icon(mid, 23., i, mark.lerp(WHITE, 0.25 + 0.5 * h)),
        None => {
            // They come a little closer when the pointer is there.
            let apart = 6.5 - 2. * h;
            for (x, color) in [(-apart, mark), (apart, PINK)] {
                let circle = Rect::from_center_size(mid + vec2(x, 0.), Vec2::splat(20.));
                ui.painter().fill(circle, Corner::Capsule, color.fade(0.72));
            }
        }
    }
    let w = a.width() - 72. - 12.;
    text(ui, sub(a, 72., 14., w, 22.), name, 15.5, Weight::Semibold, text_color());
    text(ui, sub(a, 72., 36., w, 19.), about, 13., Weight::Regular, muted_color().lerp(WHITE, 0.4 * h));
    r.clicked()
}

enum SubAction {
    Do(Do),
    Pick(PickAction),
}

struct SubRow {
    clicked: bool,
}
fn submenu_row(ui: &mut Ui, label: &str, icon: Option<Icon>, danger: bool) -> SubRow {
    let b = row(ui, ROW_H);
    if !ui.clip.intersects(&b) {
        return SubRow { clicked: false };
    }
    let (r, h) = hit(ui, ("submenu-row", label), b, label);
    let down = press(ui, &r);
    let item = b.shrink(down * 1.5);
    let color = if danger { PINK } else { muted_color().lerp(WHITE, h) };
    let mut p = ui.painter();
    p.fill(item, wing(12.), Color::white(0.105 * h));
    p.stroke(item, wing(12.), 1., Color::white(0.075 * h));
    if let Some(icon) = icon {
        p.icon(vec2(item.left() + 20., item.center().y), 18., icon, color);
    }
    drop(p);
    text(
        ui,
        sub(
            item,
            if icon.is_some() { 42. } else { 14. },
            0.,
            item.width() - if icon.is_some() { 48. } else { 20. },
            ROW_H,
        ),
        label,
        14.5,
        Weight::Medium,
        if danger { PINK } else { WHITE },
    );
    SubRow {
        clicked: r.clicked(),
    }
}
fn submenu_label_row(ui: &mut Ui, label: &str) {
    let a = row(ui, 54.);
    center(ui, a, label, 13.5, Weight::Regular, MUTED);
}
fn submenu_divider(ui: &mut Ui, label: &str, danger: bool) -> bool {
    let sp = row(ui, DIVIDER_H);
    ui.painter().fill(
        rect(sp.left() + 10., sp.center().y, sp.width() - 20., 1.),
        0.,
        Color::white(0.09),
    );
    submenu_row(ui, label, None, danger).clicked
}

fn freeze_menu(ui: &mut Ui) {
    ui.enabled = false;
    // Cancel rust-glass's disabled tint; the panel already fades its contents.
    ui.opacity /= 0.4;
}

const SIGN_OUT_SIZE: Vec2 = vec2(506., 216.);
/// What it takes away, with Soloist set up here and without it.
const SIGN_OUT: [&str; 2] = [
    "Your Soloist key is also removed from this computer.",
    "You’ll be signed out on this device.",
];

#[test]
fn what_signing_out_takes_away_can_be_read() {
    let mut ctx = Context::new();
    for language in i18n::Language::ALL {
        for line in SIGN_OUT {
            let text = i18n::lookup(language, line).unwrap_or(line);
            assert!(text != line || language == i18n::Language::English, "{language:?}: {line}");
            let width = ctx.measure(text, 14., Weight::Semibold).x;
            assert!(width <= SIGN_OUT_SIZE.x - 2. * 28., "{language:?}: {width} for {text}");
        }
    }
}

fn sign_out_dialog(
    ctx: &mut Context,
    opened: f64,
    t: f32,
    presence: f32,
    closing: bool,
    escape: bool,
    hosted: bool,
) -> Option<bool> {
    let screen = ctx.screen;
    let area = Rect::from_center_size(screen.center(), SIGN_OUT_SIZE);
    let layer = ctx.layer(Id::new("sign-out-scrim"), Order::Modal);
    ctx.interact(
        Id::new("sign-out-block"),
        screen,
        screen,
        layer,
        Sense::Click,
    );
    let dismiss = escape || ctx.pressed_outside(area);
    if !ctx.theme.reduce_motion && ctx.quality != Quality::Low && t > 0.01 {
        ctx.painter(layer, screen).blur(screen, 0., 8. * t);
    }
    ctx.painter(layer, screen)
        .fill(screen, 0., Color::black(0.42 * t));
    let offset = 1. - presence;
    let panel = area.scale_from_center(1. - 0.08 * offset, 1. - 0.12 * offset);
    Panel::new("sign-out", panel)
        .order(Order::Popup)
        .presence(presence)
        .corner(wing(36.))
        .padding(28.)
        .show(ctx, |ui| {
            if closing || dismiss {
                freeze_menu(ui);
            }
            let a = ui.available();
            center(
                ui,
                sub(a, 0., 0., a.width(), 38.),
                tr("Sign out of Fly Wave?"),
                30.,
                Weight::Bold,
                WHITE,
            );
            // The key on a line of its own: without it there is no music here.
            let line = SIGN_OUT[usize::from(!hosted)];
            center(ui, sub(a, 0., 37., a.width(), 23.), tr("Playback will stop."), 14., Weight::Medium, MUTED);
            center(ui, sub(a, 0., 60., a.width(), 23.), tr(line), 14., Weight::Semibold, WHITE);
            let w = (a.width() - 12.) * 0.5;
            let cancel = rect(a.left(), a.bottom() - 54., w, 54.);
            let confirm = cancel.translate(vec2(w + 12., 0.));
            let rings = ui.ctx.theme.focus_ring;
            ui.ctx.theme.focus_ring = true;
            if ui.enabled && ui.ctx.time > opened && !ui.ctx.shows_focus(ui.make_id("sign-out")) {
                ui.ctx.set_focus(Some(ui.make_id("update-secondary")));
            }
            let cancelled = updater::update_secondary(ui, cancel, tr("Cancel"));
            let (r, hover) = hit(ui, "sign-out", confirm, tr("Sign out"));
            let body = confirm.shrink(press(ui, &r) * 1.5);
            let red = Color::hex(0xff485c);
            {
                let mut p = ui.painter();
                p.shadow(body.translate(vec2(0., 3.)), blade(body), 9., Color::black(0.26));
                p.fill(body, blade(body), Color::hex(0xd8274a).lerp(red, hover));
                p.stroke(body, blade(body), 1., Color::white(0.22));
            }
            center(ui, body, tr("Sign out"), 17., Weight::Bold, Color::WHITE);
            ui.ctx.theme.focus_ring = rings;
            if dismiss || cancelled {
                Some(false)
            } else if r.clicked() {
                Some(true)
            } else {
                None
            }
        })
}

/// The songs that the playlist does not have yet.
fn fresh(songs: &[Track], there: &[String]) -> Vec<Track> {
    songs.iter().filter(|t| !there.contains(&t.uri)).cloned().collect()
}

/// `other`: what the button beside it says, and sets `aside`.
pub fn buttons(ui: &mut Ui, a: Rect, ok: &str, other: &str, aside: &mut bool) -> bool {
    let mut wide = |s: &str| (ui.ctx.measure(s, 14., Weight::Semibold).x + 34.).max(114.);
    let (w, beside) = (wide(ok), wide(other));
    let b = rect(a.right() - w, a.bottom() - 39., w, 39.);
    let c = rect(b.left() - beside - 12., b.top(), beside, 39.);
    *aside |= pill(ui, "cancel", c, other, None, false);
    pill(ui, "confirm", b, ok, None, true)
}

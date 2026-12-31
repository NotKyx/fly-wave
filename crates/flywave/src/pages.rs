use super::*;
use changes::Change;
use menus::Menu;
use rust_glass::widgets::scroll::{restore_scroll_offset, scroll_offset, scroll_position, scroll_to, set_scroll_offset};
const SEARCH_FILTERS: &[&str] = &[
    "All",
    "Tracks",
    "Albums",
    "Playlists",
    "Profiles",
    "Artists",
    "Podcasts & Shows",
    "Audiobooks",
    "Authors",
];
/// Fills a `{count}` template with a grouped number.
fn counted(key: &str, n: u64) -> String {
    tf(key, &[("count", &format_count(n))])
}
fn follower_count(n: u64) -> String {
    counted(if n == 1 { "{count} follower" } else { "{count} followers" }, n)
}
fn public_count(n: u64) -> String {
    counted(if n == 1 { "{count} public playlist" } else { "{count} public playlists" }, n)
}
pub fn song_count(n: u64) -> String {
    let key = if n == 1 {
        "{count} song"
    } else {
        "{count} songs"
    };
    counted(key, n)
}
impl Desk {
    fn search_filters(&mut self, ui: &mut Ui) {
        let full = ui.available_width();
        let gap = 8.;
        let mut lines: Vec<Vec<(usize, f32)>> = Vec::new();
        let mut line = Vec::new();
        let mut used = 0.;
        for (i, label) in SEARCH_FILTERS.iter().enumerate() {
            let w = ui.ctx.measure(tr(label), 13.5, Weight::Semibold).x + 26.;
            if !line.is_empty() && used + w > full {
                lines.push(std::mem::take(&mut line));
                used = 0.;
            }
            used += w + gap;
            line.push((i, w));
        }
        if !line.is_empty() {
            lines.push(line);
        }
        for line in lines {
            let r = row(ui, 34.);
            let mut x = r.left();
            for (i, w) in line {
                let b = rect(x, r.top() + 1., w, 32.);
                if pill(
                    ui,
                    ("search-filter", i),
                    b,
                    tr(SEARCH_FILTERS[i]),
                    None,
                    self.v.search_filter == i,
                ) {
                    self.v.search_filter = i;
                }
                x += w + gap;
            }
        }
    }
    /// The page of `route` in its scroll area. Search keeps its filters above
    /// the area, and every filter scrolls on its own. Returns how far the
    /// page is scrolled.
    /// `seen`: how much of the width shows, which is more while a panel moves.
    pub fn page_view(&mut self, ui: &mut Ui, route: &Route, p: Option<&Page>, area: Rect, seen: f32) -> f32 {
        let search = matches!(route, Route::Search(q) if !q.is_empty());
        let filter = if search { self.v.search_filter } else { 0 };
        let key = (route.clone(), filter);
        let mut position = 0.;
        let view = rect(area.left(), area.top(), seen, area.height());
        ui.in_rect(&key, view, |ui| {
            let mut top = 26.;
            if search {
                ui.spacing = 8.;
                ui.space(top - ui.spacing);
                self.search_filters(ui);
                top = 6.;
                if let Some(place) = self.v.search_scroll.get_mut(&key).filter(|_| p.is_some()) {
                    if place.resized(area.width()) || scroll_offset(ui, "page").y == 0. {
                        restore_scroll_offset(ui, "page", vec2(0., place.y));
                    }
                }
                self.v.search_list = None;
            }
            if self.v.focus_find && !self.v.rendering_old {
                // Its field is at the top of the list.
                set_scroll_offset(ui, "page", vec2(0., 0.));
            }
            if !self.v.rendering_old {
                let speed = self.carried_speed(ui.ctx, route.uri(), area);
                if speed != 0. {
                    let now = scroll_offset(ui, "page");
                    set_scroll_offset(ui, "page", vec2(0., (now.y + speed * ui.ctx.dt).max(0.)));
                    ui.ctx.request_repaint();
                }
            }
            let view_top = ui.next_pos().y;
            ScrollArea::new()
                .id("page")
                // In the free margin, clear of cards and arrows.
                .bar_inset(-18.)
                .height(ui.available_height())
                .fade(14., 36.)
                .insets(top, 128.)
                .show(ui, |ui| {
                    let at = ui.next_pos();
                    // Cards glide by themselves; the rest follows the panel.
                    let cards = matches!(
                        p,
                        Some(Page::Home(_) | Page::Browse(_) | Page::Search(..) | Page::Artist(_) | Page::User(_))
                    );
                    let width = if cards { area.width() } else { self.glide_width(ui, area.width()) };
                    let (_, used) = ui.in_rect_sized("column", rect(at.x, at.y, width, 1e5), |ui| {
                        ui.spacing = 10.;
                        self.page(ui, route, p)
                    });
                    ui.allocate(vec2(width, used.y));
                });
            position = scroll_position(ui, "page").y;
            if let Some(moved) = self.glide_scroll().filter(|_| position > 1. && !search) {
                set_scroll_offset(ui, "page", vec2(0., (position + moved).max(0.)));
            }
            if self.v.go_to_song && !self.v.rendering_old {
                self.v.go_to_song = false;
                if let Some(top) = self.v.song_top.take() {
                    // With some of the songs before it above.
                    scroll_to(ui, "page", vec2(0., top - view_top + position - area.height() * 0.3));
                }
            }
            if search && p.is_some() && !self.v.rendering_old {
                let y = scroll_offset(ui, "page").y;
                if y > 0.5 {
                    let list = self
                        .v
                        .search_list
                        .map(|(k, top)| (k, top - view_top + position));
                    let place = self.v.search_scroll.entry(key.clone()).or_default();
                    place.scrolled(y);
                    if place.laid_out(list, area.width()) {
                        // Something above the list changed its height.
                        restore_scroll_offset(ui, "page", vec2(0., place.y));
                        ui.ctx.request_repaint();
                    }
                } else {
                    self.v.search_scroll.remove(&key);
                }
            }
        });
        position
    }
    pub fn page(&mut self, ui: &mut Ui, route: &Route, p: Option<&Page>) {
        if *route == Route::Settings {
            self.settings(ui);
            return;
        }
        let Some(p) = p else {
            if let Some(err) = self.errors.get(route) {
                empty(ui, Icon::Wifi, tr("Couldn’t open this page"), err);
                if action(ui, tr("Try again"), Icon::Repeat, true) {
                    self.reload(route.clone())
                }
            } else if matches!(route, Route::Home(_)) {
                if let Some(prev) = self.v.home_prev.clone() {
                    self.home_header(ui, &prev);
                }
            }
            return;
        };
        match p {
            Page::Home(h) => self.home(ui, h),
            Page::Browse(cards) => {
                title(ui, tr("Search"));
                heading(ui, tr("Browse all"));
                let cols = (ui.available_width() / 220.).floor().max(2.) as usize;
                for chunk in cards.chunks(cols) {
                    let a = row(ui, 104.);
                    if !a.intersects(&ui.clip) {
                        continue;
                    }
                    let w = (a.width() + 12.) / cols as f32 - 12.;
                    for (i, c) in chunk.iter().enumerate() {
                        let b = sub(a, i as f32 * (w + 12.), 0., w, 104.);
                        let place = ui.make_id(("browse-place", &c.uri, &c.title));
                        let (b, _) = self.glide(ui, place, b);
                        let w = b.width();
                        let (r, h) = hit(ui, (&c.uri, &c.title), b, &c.title);
                        let col = Color::hex(c.color);
                        ui.painter().gradient(
                            b,
                            wing(20.),
                            col.lerp(WHITE, 0.12 * h),
                            col.lerp(INK, 0.65),
                            vec2(0.6, 1.),
                        );
                        self.cover(
                            ui,
                            sub(b, w - 79., 19., 66., 66.),
                            &c.art,
                            false,
                            Icon::Music,
                        );
                        text(
                            ui,
                            sub(b, 14., 8., w - 96., 44.),
                            &c.title,
                            18.,
                            Weight::Bold,
                            WHITE,
                        );
                        if r.clicked() {
                            self.go(Route::Search(c.title.clone()))
                        }
                    }
                }
            }
            Page::Search(s, _spoken) => {
                let filter = self.v.search_filter.min(SEARCH_FILTERS.len() - 1);
                let mut any = false;
                match filter {
                    0 => {
                        if let Some(top) = &s.top {
                            any = true;
                            heading(ui, tr("Top result"));
                            let a = row(ui, 94.);
                            match top {
                                TopResult::Card(c) => self.quick(ui, a, c),
                                TopResult::Track(t) => self.quick(ui, a, &as_card(t)),
                            }
                        }
                        if !s.tracks.is_empty() {
                            any = true;
                            heading(ui, tr("Songs"));
                            self.tracks(ui, tr("Search"), "", &s.tracks, None, None, Some(5))
                        }
                        for (n, (label, cards)) in [
                            (tr("Podcasts & shows"), &s.podcasts),
                            (tr("Episodes"), &s.episodes),
                            (tr("Audiobooks"), &s.audiobooks),
                            (tr("Artists"), &s.artists),
                            (tr("Albums"), &s.albums),
                            (tr("Playlists"), &s.playlists),
                            (tr("Profiles"), &s.profiles),
                            (tr("Authors"), &s.authors),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            if !cards.is_empty() {
                                any = true;
                                self.shelf(ui, label, cards, n + 1)
                            }
                        }
                        if s.tracks.len() > 5 {
                            heading(ui, tr("All songs"));
                            self.v.search_list = Some((ListKind::Tracks, ui.next_pos().y));
                            self.tracks(ui, tr("Search"), "", &s.tracks, None, None, None);
                            self.search_more(ui, route, s, SearchGroup::Tracks)
                        }
                    }
                    1 => {
                        if s.tracks.is_empty() {
                            empty(
                                ui,
                                Icon::Search,
                                tr("No tracks found"),
                                tr("Try another filter or query."),
                            )
                        } else {
                            any = true;
                            heading(ui, tr("Tracks"));
                            self.v.search_list = Some((ListKind::Tracks, ui.next_pos().y));
                            self.tracks(ui, tr("Search"), "", &s.tracks, None, None, None);
                            self.search_more(ui, route, s, SearchGroup::Tracks)
                        }
                    }
                    6 => {
                        any = !s.podcasts.is_empty() || !s.episodes.is_empty();
                        if s.episodes.is_empty() {
                            self.grid(ui, tr("Podcasts & shows"), &s.podcasts);
                            self.search_more(ui, route, s, SearchGroup::Podcasts)
                        } else {
                            // Only one list can be endless, so shows stay on a shelf.
                            self.shelf(ui, tr("Podcasts & shows"), &s.podcasts, 5);
                            let id = ui.make_id(("shelf", 5usize));
                            let at = self.v.shelves.get(&id).copied().unwrap_or(0);
                            if at > 0 && at + 20 >= s.podcasts.len() {
                                self.load_more(route, s, SearchGroup::Podcasts)
                            }
                            self.grid(ui, tr("Episodes"), &s.episodes);
                            self.search_more(ui, route, s, SearchGroup::Episodes)
                        }
                    }
                    _ => {
                        let (label, cards, group) = match filter {
                            2 => (tr("Albums"), &s.albums, SearchGroup::Albums),
                            3 => (tr("Playlists"), &s.playlists, SearchGroup::Playlists),
                            4 => (tr("Profiles"), &s.profiles, SearchGroup::Profiles),
                            5 => (tr("Artists"), &s.artists, SearchGroup::Artists),
                            7 => (tr("Audiobooks"), &s.audiobooks, SearchGroup::Audiobooks),
                            _ => (tr("Authors"), &s.authors, SearchGroup::Authors),
                        };
                        any = !cards.is_empty();
                        self.grid(ui, label, cards);
                        self.search_more(ui, route, s, group)
                    }
                }
                if !any && filter != 0 {
                    if filter == 2
                        || filter == 3
                        || filter == 4
                        || filter == 5
                        || filter == 6
                        || filter == 7
                        || filter == 8
                    {
                        let label = tr(SEARCH_FILTERS[filter]);
                        empty(
                            ui,
                            Icon::Search,
                            &tf("No results in {label}", &[("label", label)]),
                            tr("Try another filter or query."),
                        )
                    }
                }
                if filter == 0
                    && !any
                    && s.top.is_none()
                    && s.tracks.is_empty()
                    && s.artists.is_empty()
                    && s.albums.is_empty()
                    && s.playlists.is_empty()
                    && s.profiles.is_empty()
                    && s.podcasts.is_empty()
                    && s.audiobooks.is_empty()
                    && s.episodes.is_empty()
                    && s.authors.is_empty()
                {
                    empty(
                        ui,
                        Icon::Search,
                        tr("No results"),
                        tr("Try another title or paste a Spotify link."),
                    )
                }
            }
            Page::Library(l) => self.library_page(ui, l),
            Page::List(l) => {
                let liked = l.uri == LIKED || route.uri() == LIKED;
                // Those of one artist, made here from Liked Songs.
                let part = liked_by::artist_in(&l.uri).is_some();
                let name = if liked {
                    tr("Liked Songs")
                } else {
                    item_title(&l.uri, &l.title)
                };
                let owner = match self.v.mixes.contains_key(&l.uri) {
                    true if l.owner == "You" => tr("Mixed by you").to_owned(),
                    true => tf("Mixed by {owner}", &[("owner", label(&l.owner))]),
                    false => label(&l.owner).to_owned(),
                };
                let mut meta = format!("{owner}   ·   {}", song_count(l.total_tracks as u64));
                // Not known until the whole list is there.
                if self.v.preview.as_ref().is_none_or(|(r, _)| r != route) {
                    meta += &format!("   ·   {}", format_duration_long(l.total_ms));
                }
                self.hero(
                    ui,
                    if liked || part {
                        tr("Collection")
                    } else {
                        tr("Playlist")
                    },
                    name,
                    &meta,
                    &l.art,
                    part,
                    false,
                    liked,
                );
                if !liked && l.owner == "You" {
                    self.cover_button(ui, l);
                }
                let mut sort = self.playlist_sort_for(&l.uri, liked || part);
                let mut order = self.v.sorted.order(&l.tracks, sort);
                self.controls(
                    ui,
                    name,
                    &l.uri,
                    &l.tracks,
                    Some(&order),
                    if liked || part {
                        None
                    } else {
                        Some(LibraryKind::Playlist)
                    },
                    &l.art,
                    l.owner == "You",
                );
                let picked = self.playlist_sort_control(ui, &l.uri, liked || part, !l.tracks.is_empty());
                if picked != sort {
                    sort = picked;
                    order = self.v.sorted.order(&l.tracks, sort);
                }
                let _ = sort;
                self.tracks(
                    ui,
                    name,
                    &l.uri,
                    &l.tracks,
                    (!liked && l.owner == "You").then_some(l),
                    Some(&order),
                    None,
                )
            }
            Page::Album(a) => {
                let line = self.hero(ui, tr("Album"), &a.title, "", &a.art, false, false, false);
                let songs = song_count(a.tracks.len() as u64);
                let about = [
                    (a.artist_names.as_str(), muted_color()),
                    (&album_date(a), accent_color()),
                    (&songs, muted_color()),
                    (&format_duration_long(a.total_ms), muted_color()),
                ];
                facts(ui, line, &about);
                self.controls(
                    ui,
                    &a.title,
                    &a.uri,
                    &a.tracks,
                    None,
                    Some(LibraryKind::Album),
                    &a.art,
                    false,
                );
                if !a.artists.is_empty() {
                    let ar = row(ui, 24.);
                    let mut targets = Vec::new();
                    let hit = artist_links(
                        ui,
                        ui.make_id(("album-artists", &a.uri)),
                        ar,
                        &a.artists,
                        &a.artist_names,
                        14.,
                        Weight::Medium,
                        MUTED,
                        &mut targets,
                    );
                    for (rect, artist) in targets {
                        self.v.right_targets.push((rect, Menu::artist(artist)));
                    }
                    if let Some(hit) = hit {
                        if hit.secondary {
                            self.popup(ui.ctx, Menu::artist(hit.artist));
                        } else {
                            self.open(ui.ctx, &hit.artist.uri);
                        }
                    }
                }
                self.tracks(ui, &a.title, &a.uri, &a.tracks, None, None, None);
                para(ui, &a.copyright)
            }
            Page::Artist(a) => {
                self.hero(
                    ui,
                    tr("Artist"),
                    &a.name,
                    &format!(
                        "{}   ·   {}",
                        counted("{count} monthly listeners", a.monthly_listeners),
                        follower_count(a.followers)
                    ),
                    &a.art,
                    true,
                    a.verified,
                    false,
                );
                self.controls(
                    ui,
                    &a.name,
                    &a.uri,
                    &a.top_tracks,
                    None,
                    Some(LibraryKind::Artist),
                    &a.art,
                    false,
                );
                self.liked_row(ui, a);
                heading(ui, tr("Popular"));
                self.tracks(ui, &a.name, &a.uri, &a.top_tracks, None, None, None);
                self.shelf(ui, tr("Albums"), &a.albums, 0);
                self.shelf(ui, tr("Singles & EPs"), &a.singles, 1);
                if !a.bio.is_empty() {
                    heading(ui, tr("About"));
                    para(ui, &strip_html(&a.bio))
                }
            }
            Page::Track(t) => {
                self.hero(
                    ui,
                    tr("Song"),
                    &t.title,
                    &t.artist_names,
                    &t.art,
                    false,
                    false,
                    false,
                );
                self.controls(
                    ui,
                    &t.title,
                    &t.uri,
                    std::slice::from_ref(t),
                    None,
                    None,
                    &t.art,
                    false,
                );
                self.tracks(ui, &t.title, &t.uri, std::slice::from_ref(t), None, None, None)
            }
            Page::Show(s, tracks) => {
                let a = &s.show;
                let book = a.is_audiobook;
                self.hero(
                    ui,
                    if book { tr("Audiobook") } else { tr("Podcast") },
                    &a.name,
                    &a.publisher,
                    &a.art,
                    false,
                    false,
                    false,
                );
                self.description(ui, &a.description);
                self.media_mode(ui);
                if self.v.video == 0 {
                    self.controls(
                        ui,
                        &a.name,
                        &a.uri,
                        tracks,
                        None,
                        Some(if book {
                            LibraryKind::Audiobook
                        } else {
                            LibraryKind::Show
                        }),
                        &a.art,
                        false,
                    )
                }
                heading(
                    ui,
                    &format!(
                        "{}  ·  {}",
                        if book { tr("Chapters") } else { tr("Episodes") },
                        s.total_episodes
                    ),
                );
                for (i, e) in s.episodes.iter().enumerate() {
                    let b = row(ui, 82.);
                    if !ui.clip.intersects(&b) {
                        continue;
                    }
                    if let Some(track) = tracks.get(i) {
                        self.v
                            .right_targets
                            .push((b, Menu::track(track.clone(), None)));
                    }
                    let (r, h) = hit(ui, &e.uri, b, &e.name);
                    surface(ui, b, 18., h);
                    self.cover(ui, sub(b, 9., 9., 64., 64.), &e.art, false, Icon::Mic);
                    text(
                        ui,
                        sub(b, 90., 10., b.width() - 162., 29.),
                        &e.name,
                        16.,
                        Weight::Semibold,
                        WHITE,
                    );
                    text(
                        ui,
                        sub(b, 90., 42., b.width() - 162., 24.),
                        &format!(
                            "{}   ·   {}   {}",
                            e.release_date.split('T').next().unwrap_or(""),
                            format_duration_long(e.duration_ms),
                            if e.is_video { tr("Audio + video") } else { "" }
                        ),
                        13.,
                        Weight::Regular,
                        MUTED,
                    );
                    if self.v.video == 0
                        && play(
                            ui,
                            ("play", i),
                            sub(b, b.width() - 57., 21., 40., 40.),
                            self.playing(&e.uri),
                            false,
                        )
                    {
                        self.play_index(&a.name, &a.uri, tracks, i)
                    }
                    if r.clicked() {
                        self.open(ui.ctx, &e.uri)
                    }
                    if r.secondary_clicked {
                        self.popup(ui.ctx, Menu::track(tracks[i].clone(), None))
                    }
                }
                self.paging(ui, s.next_offset, 40);
            }
            Page::Episode(e) => {
                self.hero(
                    ui,
                    tr("Episode / Chapter"),
                    &e.name,
                    &format!(
                        "{}   ·   {}",
                        e.show_name,
                        format_duration_long(e.duration_ms)
                    ),
                    &e.art,
                    false,
                    false,
                    false,
                );
                if ui.link(&e.show_name).clicked() {
                    self.open(ui.ctx, &e.show_uri)
                }
                self.media_mode(ui);
                if self.v.video == 0 {
                    let t = e.as_track();
                    ui.horizontal(|ui| {
                        if action(
                            ui,
                            if self.playing(&e.uri) {
                                tr("Pause")
                            } else {
                                tr("Play audio")
                            },
                            if self.playing(&e.uri) {
                                Icon::Pause
                            } else {
                                Icon::Play
                            },
                            true,
                        ) {
                            if self.current(&e.uri) {
                                self.toggle()
                            } else {
                                self.single(&t)
                            }
                        }
                        if action(ui, tr("Add to queue"), Icon::Queue, false) {
                            match self.queue_track_active(&t, false) {
                                Ok(()) => ui.ctx.toast(Some(Icon::Check), tr("Added to queue")),
                                Err(why) => ui.ctx.toast(Some(Icon::Info), why),
                            }
                        }
                    });
                    if self.current(&e.uri) {
                        let b = row(ui, 36.);
                        self.progress(ui, b)
                    }
                    if !e.playable {
                        para(
                            ui,
                            tr("Access to this title may require a separate purchase or subscription."),
                        )
                    }
                }
                para(ui, &strip_html(&e.description))
            }
            Page::Recent(s) => {
                title(ui, tr("Recents"));
                for (n, item) in s.items.iter().enumerate() {
                    let a = row(ui, 63.);
                    if !a.intersects(&ui.clip) {
                        continue;
                    }
                    let menu = if item.kind == EntityKind::Artist
                        || item.uri.starts_with("spotify:artist:")
                    {
                        Menu::artist(ArtistRef {
                            uri: item.uri.clone(),
                            name: item.title.clone(),
                        })
                    } else {
                        Menu::Details(item.uri.clone(), item.title.clone(), false)
                    };
                    self.v.right_targets.push((a, menu.clone()));
                    let (r, h) = hit(ui, ("recent", n), a, item_title(&item.uri, &item.title));
                    ui.painter().fill(a, wing(14.), sky().fade(0.08 * h));
                    self.cover(
                        ui,
                        sub(a, 6., 6., 51., 51.),
                        &item.art,
                        item.kind == EntityKind::Artist,
                        Icon::Music,
                    );
                    text(
                        ui,
                        sub(a, 72., 4., a.width() - 260., 28.),
                        item_title(&item.uri, &item.title),
                        16.,
                        Weight::Semibold,
                        WHITE,
                    );
                    text(
                        ui,
                        sub(a, 72., 32., a.width() - 260., 22.),
                        &subtitle(&item.subtitle),
                        14.,
                        Weight::Regular,
                        MUTED,
                    );
                    text(
                        ui,
                        sub(a, a.width() - 171., 0., 106., 63.),
                        item.added_at.split('T').next().unwrap_or(""),
                        13.,
                        Weight::Medium,
                        MUTED,
                    );
                    if play(
                        ui,
                        ("recent-play", n),
                        sub(a, a.width() - 47., 12., 38., 38.),
                        self.playing(&item.uri),
                        false,
                    ) {
                        self.play_route(ui.ctx, Route::item(&item.uri))
                    }
                    if r.clicked() {
                        self.open(ui.ctx, &item.uri)
                    }
                    if r.secondary_clicked {
                        self.popup(ui.ctx, menu)
                    }
                }
                self.paging(ui, s.next_offset, 50)
            }
            Page::Blend(i) => {
                if let Route::Blend(id) = route {
                    self.blend_page(ui, id, i)
                }
            }
            Page::User(p) => self.user_page(ui, p),
            _ => (),
        }
    }
    fn user_page(&mut self, ui: &mut Ui, p: &UserProfileView) {
        let own = p.is_current_user || self.my_uri().is_some_and(|u| u == p.uri);
        let w = ui.available_width();
        let z = (w * 0.17).clamp(118., 178.);
        // In a small window the button reaches further down than the photo.
        let hero = row(ui, (z + 16.).max(190.));
        if hero.intersects(&ui.clip) {
            let pic = rect(hero.left() + 3., hero.top() + 4., z, z);
            if !self.v.rendering_old {
                self.v.hero_current = Some((self.route.clone(), pic));
                if let Some(b) = self.v.morph_back.as_mut() {
                    if b.dest == self.route && b.hero.is_none() {
                        b.hero = Some(pic);
                    }
                }
            }
            if !self.morph_hides_hero(ui.ctx.time) {
                let draw = self.reveal_hero_rect(ui, pic);
                self.cover(ui, draw, &p.image, true, Icon::User);
            }
            let x = pic.right() + 26.;
            let iw = (hero.right() - x).max(120.);
            text(
                ui,
                rect(x, pic.top(), iw, 22.),
                tr("PROFILE"),
                12.,
                Weight::Bold,
                ACCENT,
            );
            let name = if p.display_name.is_empty() {
                p.username.as_str()
            } else {
                p.display_name.as_str()
            };
            text(
                ui,
                rect(x, pic.top() + 23., iw, 54.),
                name,
                38.,
                Weight::Bold,
                WHITE,
            );
            text(
                ui,
                rect(x, pic.top() + 80., iw, 24.),
                &format!(
                    "{}   ·   {}   ·   {}",
                    public_count(p.total_public_playlists.max(p.public_playlists.len() as u64)),
                    follower_count(p.followers),
                    counted("{count} following", p.following)
                ),
                14.5,
                Weight::Medium,
                MUTED,
            );
            let mut extra = String::new();
            if !p.pronouns.is_empty() {
                extra.push_str(&p.pronouns);
            }
            if !p.location.is_empty() {
                if !extra.is_empty() {
                    extra.push_str("   ·   ");
                }
                extra.push_str(&p.location);
            }
            if !extra.is_empty() {
                text(
                    ui,
                    rect(x, pic.top() + 108., iw, 22.),
                    &extra,
                    13.5,
                    Weight::Regular,
                    MUTED,
                );
            }
            if own {
                let taken = self.month_button(ui, &p.uri, x, pic.top() + 136.);
                let label = tr("Edit profile");
                let b = rect(x + taken, pic.top() + 136., pill_width(ui.ctx, label), 38.);
                let over = !self.v.rendering_old
                    && !self.morph_hides_hero(ui.ctx.time)
                    && details::edit_over(ui, pic, Corner::Capsule, label);
                if pill(ui, "edit-me", b, label, Some(Icon::Pencil), false) || over {
                    self.edit_me(ui.ctx, p);
                }
            } else {
                let on = p.is_following;
                let b = rect(x, pic.top() + 136., keep_width(ui.ctx, true), 38.);
                if self.keep_button(ui, ("user-follow", &p.uri), b, true, on) {
                    let uri = if !p.uri.is_empty() {
                        p.uri.clone()
                    } else if let Route::User(u) = &self.route {
                        u.clone()
                    } else {
                        String::new()
                    };
                    if !uri.is_empty() {
                        self.change(ui.ctx, Change::Follow(uri, !on));
                    }
                }
            }
        }
        let bio = strip_html(&p.bio);
        if !bio.is_empty() {
            ui.styled_text(&bio, TextStyle::new(14.).wrap(w.min(860.)), MUTED);
            ui.space(4.);
        }
        if own {
            self.month(ui, &p.uri);
        }
        if p.public_playlists.is_empty() {
            heading(ui, tr("Public playlists"));
            para(ui, tr("No public playlists to show."));
        } else {
            self.shelf(
                ui,
                &format!(
                    "{}  ·  {}",
                    tr("Public playlists"),
                    p.total_public_playlists
                        .max(p.public_playlists.len() as u64)
                ),
                &p.public_playlists,
                0,
            );
        }
        if !p.followers_list.is_empty() {
            self.shelf(ui, tr("Followers"), &p.followers_list, 1);
        }
        if !p.following_list.is_empty() {
            self.shelf(ui, tr("Following"), &p.following_list, 2);
        }
        if !p.recent_artists.is_empty() {
            self.shelf(ui, tr("Recently played"), &p.recent_artists, 3);
        }
    }
    fn paging(&mut self, ui: &mut Ui, next: Option<u64>, size: u64) {
        let (u, n) = match &self.route {
            Route::Item(u, n) => (u.clone(), *n),
            Route::Recents(n) => (String::new(), *n),
            _ => return,
        };
        let route = |i| {
            if u.is_empty() {
                Route::Recents(i)
            } else {
                Route::Item(u.clone(), i)
            }
        };
        ui.horizontal(|ui| {
            if n > 0 && action(ui, tr("Previous"), Icon::ChevronLeft, false) {
                self.go(route(n.saturating_sub(size)))
            }
            if let Some(k) = next.filter(|k| *k > n) {
                if action(ui, tr("Next page"), Icon::ChevronRight, true) {
                    self.go(route(k))
                }
            }
        });
    }
    fn media_mode(&mut self, ui: &mut Ui) {
        ui.add(segments(&mut self.v.video, &[tr("Audio"), tr("Video")]).width(216.));
        if self.v.video == 1 {
            empty(
                ui,
                Icon::Camera,
                tr("Video stream unavailable"),
                tr("Widevine video isn’t supported. Choose Audio to listen."),
            )
        }
    }
    fn description(&mut self, ui: &mut Ui, html: &str) {
        if html.is_empty() {
            return;
        }
        let id = ui.make_id("details");
        let desc = strip_html(html);
        let open = self.v.descriptions.contains(&id);
        let long = desc.chars().count() > 174;
        para(ui, &if open { desc } else { ellipsize(&desc, 174) });
        if long
            && ui
                .link(if open {
                    tr("Show less")
                } else {
                    tr("Read more")
                })
                .clicked()
        {
            if open {
                self.v.descriptions.remove(&id);
            } else {
                self.v.descriptions.insert(id);
            }
        }
    }
    /// Returns where the line below the name goes, for who draws it apart.
    fn hero(
        &mut self,
        ui: &mut Ui,
        kind: &str,
        name: &str,
        meta: &str,
        art: &ImageSet,
        round: bool,
        verified: bool,
        liked: bool,
    ) -> Rect {
        let z = (ui.available_width() * 0.22).clamp(136., 213.);
        let a = row(ui, z + 16.);
        if !ui.clip.intersects(&a) {
            return Rect::default();
        }
        let cover = sub(a, 3., 6., z, z);
        if !self.v.rendering_old {
            self.v.hero_current = Some((self.route.clone(), cover));
            if let Some(b) = self.v.morph_back.as_mut() {
                if b.dest == self.route && b.hero.is_none() {
                    b.hero = Some(cover);
                }
            }
        }
        if !self.morph_hides_hero(ui.ctx.time) {
            let draw = self.reveal_hero_rect(ui, cover);
            self.cover(
                ui,
                draw,
                art,
                round,
                if liked { Icon::Heart } else { Icon::Music },
            );
        }
        let b = sub(
            a,
            z + 30.,
            a.height() * 0.5 - 62.,
            a.width() - z - 42.,
            124.,
        );
        text(
            ui,
            sub(b, 0., 0., b.width(), 22.),
            &kind.to_uppercase(),
            12.,
            Weight::Bold,
            ACCENT,
        );
        let fs = (b.width() / 13.)
            .clamp(26., 50.)
            .min((b.width() / ui.ctx.measure(name, 40., Weight::Bold).x * 40.).max(26.));
        text(
            ui,
            sub(b, 0., 23., b.width(), 68.),
            name,
            fs,
            Weight::Bold,
            WHITE,
        );
        if verified {
            let name_w = ui.ctx.measure(name, fs, Weight::Bold).x;
            if name_w + fs * 1.3 <= b.width() {
                verified_badge(
                    ui,
                    vec2(b.left() + name_w + fs * 0.55, b.top() + 23. + 34.),
                    fs * 0.86,
                );
            }
        }
        let line = sub(b, 0., 94., b.width(), 26.);
        text(ui, line, meta, 15., Weight::Medium, MUTED);
        line
    }
    fn playlist_sort_control(
        &mut self,
        ui: &mut Ui,
        uri: &str,
        liked: bool,
        find: bool,
    ) -> PlaylistSortSetting {
        let current = self.playlist_sort_for(uri, liked);
        let choices: &[PlaylistSort] = if liked {
            &LIKED_SORTS
        } else {
            &PLAYLIST_SORTS
        };
        let labels: Vec<&str> = choices
            .iter()
            .map(|k| playlist_sort_label(*k, liked))
            .collect();
        let mut idx = choices
            .iter()
            .position(|k| *k == current.key)
            .unwrap_or(0);
        let a = row(ui, 38.);
        let combo_w = (a.width() - 186.).clamp(120., 240.);
        let combo = sub(a, 0., 2., combo_w, 34.);
        let picked = ui.in_rect(("playlist-sort", uri), combo, |ui| {
            ComboBox::new(&mut idx, &labels)
                .width(combo.width())
                .max_height(230.)
                .show(ui)
        });
        let mut next = current;
        if picked {
            if let Some(key) = choices.get(idx).copied() {
                next = PlaylistSortSetting::new(key);
            }
        }
        if next.key != PlaylistSort::Custom {
            let dir = sub(a, combo_w + 6., 3., 32., 32.);
            let label = if next.desc {
                tr("Descending")
            } else {
                tr("Ascending")
            };
            if icon(
                ui,
                ("playlist-sort-dir", uri),
                dir,
                if next.desc {
                    Icon::ArrowDown
                } else {
                    Icon::ArrowUp
                },
                label,
                false,
            ) {
                next.desc = !next.desc;
            }
        }
        // Not at the end of the row, where an open lyrics or queue covers it.
        let find_x = combo_w + 48.;
        let find_w = (a.width() - find_x).min(230.);
        if find && find_w > 80. {
            let b = sub(a, find_x, 0., find_w, 38.);
            let r = ui.in_rect(("playlist-find", uri), b, |ui| {
                ui.add(TextEdit::new(&mut self.v.find).search().hint(tr("Find in this list")).width(find_w))
            });
            if !self.v.rendering_old {
                if std::mem::take(&mut self.v.focus_find) {
                    ui.ctx.set_focus(Some(r.id));
                    ui.ctx.request_repaint()
                }
                self.v.finding = r.focused;
                self.v.editing |= r.focused;
            }
        }
        if next != current {
            self.extra.playlist_sort.insert(uri.to_string(), next);
            self.save();
        }
        next
    }
    fn controls(
        &mut self,
        ui: &mut Ui,
        name: &str,
        u: &str,
        ts: &[Track],
        order: Option<&[usize]>,
        kind: Option<LibraryKind>,
        art: &ImageSet,
        own: bool,
    ) {
        let on = self.audio.is_context_active(u);
        let busy = self.v.pending_play.as_ref().is_some_and(|r| r.uri() == u);
        let a = row(ui, 58.);
        if !ts.is_empty() {
            if play(
                ui,
                "context",
                sub(a, 0., 4., 50., 50.),
                on && self.audio.is_playing(),
                busy || on && self.audio.audio_loading,
            ) {
                if on {
                    self.toggle()
                } else if let Some(order) = order {
                    let ordered: Vec<Track> = order
                        .iter()
                        .filter_map(|&i| ts.get(i)).cloned()
                        .collect();
                    self.start(name, u, &ordered, 0)
                } else {
                    self.start(name, u, ts, 0)
                }
            }
            let random = sub(a, 62., 7., 44., 44.);
            let pressed = if on {
                self.shuffle_button(ui, "random", random)
            } else {
                icon(ui, "random", random, Icon::Shuffle, tr("Shuffle"), self.audio.shuffle)
            };
            if pressed {
                if on {
                    self.next_shuffle()
                } else {
                    self.player.set_shuffle(true);
                    // The list below starts with this, before the player answers.
                    Arc::make_mut(&mut self.audio).shuffle = true;
                    if let Some(order) = order {
                        let ordered: Vec<Track> = order
                            .iter()
                            .filter_map(|&i| ts.get(i)).cloned()
                            .collect();
                        self.start(name, u, &ordered, ui.ctx.frame as usize % ordered.len())
                    } else {
                        self.start(name, u, ts, ui.ctx.frame as usize % ts.len())
                    }
                    // Still loading: from all of its songs, not from the first ones.
                    if self.v.pending_play.is_some() {
                        self.v.pending_at = Some(StartAt::Any(ui.ctx.frame as usize));
                    }
                }
            }
        }
        let mut free = 118.;
        if let Some(k) = kind {
            if !own {
                let saved = self.saved(u);
                let follow = matches!(k, LibraryKind::Artist | LibraryKind::Show);
                let pill_w = keep_width(ui.ctx, follow);
                free += pill_w + 10.;
                if self.keep_button(ui, ("save", u), sub(a, 118., 10., pill_w, 38.), follow, saved) {
                    self.change(
                        ui.ctx,
                        Change::Save(
                            LibraryItem {
                                name: name.into(),
                                uri: u.into(),
                                kind: k,
                                art: art.clone(),
                                ..Default::default()
                            },
                            !saved,
                        ),
                    )
                }
            }
        }
        // A short list shows it anyway.
        if ts.len() > 8 && ts.iter().any(|t| self.current(&t.uri)) {
            let label = tr("Go to the song that plays");
            // On the left: an open lyrics or queue covers the end of the row.
            let w = ui.ctx.measure(label, 14., Weight::Semibold).x + 34.;
            let pressed = if free + w < a.width() - 56. {
                pill(ui, "go-to-song", sub(a, free, 10., w, 38.), label, None, false)
            } else {
                icon(ui, "go-to-song", sub(a, free, 7., 44., 44.), Icon::Music, label, false)
            };
            if pressed {
                // It may be among the songs that the search hides.
                self.v.find.clear();
                self.v.go_to_song = true;
            }
        }
        if icon(
            ui,
            "more",
            sub(a, a.width() - 46., 7., 44., 44.),
            Icon::Ellipsis,
            tr("More options"),
            false,
        ) {
            self.popup(ui.ctx, Menu::Details(u.into(), name.into(), own))
        }
    }
    fn home_header(&mut self, ui: &mut Ui, h: &HomeData) {
        let a = row(ui, 52.);
        // By the clock of the computer, also when the page was loaded hours ago.
        let hour = if cfg!(test) { 15 } else { dj::local_hour() };
        let hello = greeting(hour, i18n::current());
        let titlew = ui.ctx.measure(hello, 35., Weight::Bold).x;
        let compact = titlew + 390. > a.width();
        text(ui, a, hello, 35., Weight::Bold, WHITE);
        let b = if compact { row(ui, 36.) } else { a };
        let mut right = b.right();
        let active = match &self.route {
            Route::Home(f) => f.clone(),
            _ => String::new(),
        };
        let mut chips: Vec<_> = h
            .chips
            .iter()
            .map(|c| (c.id.as_str(), c.label.as_str()))
            .collect();
        if !chips
            .iter()
            .any(|(id, label)| id.is_empty() || label.eq_ignore_ascii_case(tr("All")))
        {
            chips.insert(0, ("", tr("All")))
        }
        let all_label = tr("All");
        let old_idx = chips.iter().position(|(id, label)| {
            *id == active || (active.is_empty() && (*label == all_label || *label == "All"))
        });
        let mut pick: Option<(String, f32)> = None;
        for (idx, (id, label)) in chips.iter().enumerate().rev() {
            let w = ui.ctx.measure(label, 14., Weight::Semibold).x + 32.;
            if right - w < b.left() + if compact { 0. } else { titlew + 15. } {
                break;
            }
            let on =
                active == *id || (active.is_empty() && (*label == all_label || *label == "All"));
            let place = ui.make_id(("chip-place", *id));
            let (chip, _) = self.glide(ui, place, rect(right - w, b.center().y - 17., w, 34.));
            if pill(
                ui,
                ("chip", *id),
                chip,
                label,
                None,
                on,
            ) && !on
            {
                let dir = if old_idx.is_none_or(|old| idx >= old) {
                    1.
                } else {
                    -1.
                };
                pick = Some(((*id).to_string(), dir));
            }
            right -= w + 8.;
        }
        if let Some((id, dir)) = pick {
            let target = Route::Home(id);
            let wait_for_load = !self.pages.contains_key(&target);
            self.v.home_prev = Some(h.clone());
            self.v.home_dir = dir;
            self.v.home_fade_only = wait_for_load;
            // Start at zero progress for the rest of this frame, otherwise the
            // old body keeps drawing with ease=1 and clears `home_prev` before
            // the new facet ever gets its transition frame.
            self.v.home_at = ui.ctx.time;
            self.v.home_pending = true;
            self.v.next_transition = Some(Transition::None);
            self.go(target);
        }
    }
    fn home_sections(&mut self, ui: &mut Ui, h: &HomeData) {
        let width = ui.available_width();
        let first = &h.sections[0];
        let cols = (width / 285.).floor().clamp(2., 4.) as usize;
        let cols = cols.min(first.cards.len().max(1));
        let n = first.cards.len().min(cols * 2);
        let w = (width + 12.) / cols as f32 - 12.;
        for chunk in first.cards[..n].chunks(cols) {
            let b = row(ui, 65.);
            if ui.clip.intersects(&b) {
                for (i, c) in chunk.iter().enumerate() {
                    self.quick(ui, sub(b, i as f32 * (w + 12.), 0., w, 65.), c)
                }
            }
        }
        ui.space(5.);
        for (i, s) in h.sections.iter().enumerate().skip(1) {
            self.shelf(ui, label(&s.title), &s.cards, i)
        }
    }
    fn home_layer(
        &mut self,
        ui: &mut Ui,
        h: &HomeData,
        off: Vec2,
        alpha: f32,
        top: f32,
        w: f32,
        tag: u8,
    ) -> f32 {
        let (layer, id, clip, mask, opacity, surface) =
            (ui.layer, ui.id, ui.clip, ui.mask, ui.opacity, ui.surface);
        let mut dui = Ui::new(
            ui.ctx,
            layer,
            id.with(("home-layer", tag)),
            rect(ui.max_rect.min.x + off.x, top + off.y, w, 6000.),
        );
        dui.clip = clip;
        dui.mask = mask;
        dui.opacity = opacity * alpha;
        dui.surface = surface;
        dui.spacing = ui.spacing;
        dui.enabled = tag == 1;
        // The outgoing body only crossfades/slides; a fresh-facet page-load
        // reveal must not re-hide the old cards while they fade out.
        let entered = self.v.entered;
        if tag == 0 {
            self.v.entered = f64::NEG_INFINITY;
        }
        if !h.sections.is_empty() {
            self.home_sections(&mut dui, h);
        }
        self.v.entered = entered;
        dui.used().height()
    }
    pub fn morph_hides_hero(&self, now: f64) -> bool {
        self.v.cover_morph.as_ref().is_some_and(|m| {
            if m.reverse {
                self.v.rendering_old
            } else if !self.v.rendering_old && m.dest_route == self.route {
                let x = if m.at >= 0. {
                    ((now - m.at).max(0.) / MORPH_DURATION).clamp(0., 1.) as f32
                } else {
                    0.
                };
                let fade = if self.v.page_in_at > 0. {
                    ((now - self.v.page_in_at) / MORPH_DURATION).clamp(0., 1.) as f32
                } else {
                    x
                };
                fade < 0.999
            } else {
                false
            }
        })
    }
    fn morph_target_rect(body: Rect, route: &Route) -> Rect {
        if matches!(route, Route::User(_)) {
            let z = (body.width() * 0.17).clamp(118., 178.);
            rect(body.left() + 3., body.top() + 26. + 4., z, z)
        } else {
            let z = (body.width() * 0.22).clamp(136., 213.);
            rect(body.left() + 3., body.top() + 26. + 6., z, z)
        }
    }
    pub(crate) fn morph_open(
        &mut self,
        route: Route,
        art: ImageSet,
        round: bool,
        fallback: Icon,
        from: Rect,
    ) -> bool {
        self.morph_open_inner(route, art, round, fallback, from, true)
    }
    pub(crate) fn morph_open_overlay(
        &mut self,
        route: Route,
        art: ImageSet,
        round: bool,
        fallback: Icon,
        from: Rect,
    ) -> bool {
        self.morph_open_inner(route, art, round, fallback, from, false)
    }
    fn morph_open_inner(
        &mut self,
        route: Route,
        art: ImageSet,
        round: bool,
        fallback: Icon,
        from: Rect,
        remember: bool,
    ) -> bool {
        // DJ has no catalog page; its card opens the floating panel instead.
        if route.uri() == flywave_core::dj::URI {
            return false;
        }
        if !matches!(route, Route::Item(_, _) | Route::User(_)) || route == self.route {
            return false;
        }
        let origin = self.route.clone();
        self.v.cover_morph = Some(CoverMorph {
            art: art.clone(),
            round,
            fallback,
            from,
            to: Rect::default(),
            dest_route: route.clone(),
            at: -1.,
            reverse: false,
        });
        self.v.morph_back = remember.then(|| MorphBack {
            origin,
            dest: route.clone(),
            art,
            round,
            fallback,
            card: from,
            hero: None,
        });
        self.v.next_transition = Some(Transition::Morph);
        self.go(route);
        true
    }
    fn morph_card(&mut self, _ctx: &mut Context, c: &Card, cover: Rect, fallback: Icon) -> bool {
        if c.track.is_some() {
            return false;
        }
        let Some(route) = Route::link(&c.uri) else {
            return false;
        };
        if !matches!(route, Route::Item(_, _) | Route::User(_)) || route == self.route {
            return false;
        }
        if let Route::Search(q) = &self.route {
            let q = q.clone();
            self.extra.remember(&q);
            self.remember_history(recent_item_from_card(c));
        }
        self.morph_open(route, c.art.clone(), c.round, fallback, cover)
    }
    fn reveal_hero_rect(&self, ui: &mut Ui, a: Rect) -> Rect {
        if self.v.rendering_old
            || self.extra.reduce
            || !matches!(self.v.transition, Transition::Reveal)
            || self.v.entered < 0.
        {
            return a;
        }
        let age = (ui.ctx.time - self.v.entered) as f32;
        let v = (age / SPINNER_FADE as f32).clamp(0., 1.);
        let e = 1. - (1. - v).powi(3);
        if e < 1. {
            ui.ctx.request_repaint();
        }
        let scale = 0.94 + 0.06 * e;
        let c = a.center() + vec2(16. * (1. - e), 0.);
        Rect::from_center_size(c, vec2(a.width() * scale, a.height() * scale))
    }
    pub(crate) fn draw_cover_morph(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        page_ready: bool,
        scroll_y: f32,
    ) {
        if self.extra.reduce {
            self.v.cover_morph = None;
            return;
        }
        if let Some(m) = &mut self.v.cover_morph {
            if m.at < 0. {
                m.at = ui.ctx.time;
            }
            if !m.reverse && m.to.width() < 1. {
                m.to = Self::morph_target_rect(body, &m.dest_route);
            }
        } else {
            return;
        }
        let m = self.v.cover_morph.clone().unwrap();
        let target = if m.reverse {
            m.to
        } else {
            m.to.translate(vec2(0., -scroll_y))
        };
        let x = ((ui.ctx.time - m.at).max(0.) / MORPH_DURATION).clamp(0., 1.) as f32;
        let late_page = self.v.page_in_at > 0.0;
        let fade_t = if page_ready {
            if late_page {
                ((ui.ctx.time - self.v.page_in_at) / MORPH_DURATION).clamp(0., 1.) as f32
            } else {
                x
            }
        } else {
            0.
        };
        if page_ready && late_page && fade_t < 1. {
            ui.ctx.request_repaint();
        }
        if x < 1. {
            ui.ctx.request_repaint();
        }
        let e = 1. - (1. - x).powi(3);
        let lerp = |a: f32, b: f32| a + (b - a) * e;
        let a = Rect {
            min: vec2(
                lerp(m.from.min.x, target.min.x),
                lerp(m.from.min.y, target.min.y),
            ),
            max: vec2(
                lerp(m.from.max.x, target.max.x),
                lerp(m.from.max.y, target.max.y),
            ),
        };
        let _ = fade_t;
        // The morph card belongs to the page, not the floating top bar: clip
        // it to the content viewport (with the page's top fade) so it passes
        // behind the front surface instead of over it.
        let old_clip = ui.clip;
        let old_mask = ui.mask;
        let view = Rect {
            min: vec2(body.min.x - 30., body.min.y),
            max: vec2(body.max.x + 30., body.max.y),
        };
        ui.clip = old_clip.intersect(view);
        ui.mask = ui.painter().add_mask(
            view,
            0.,
            false,
            rust_glass::paint::Feather {
                top: 14.,
                ..Default::default()
            },
        );
        self.morph_cover(ui, a, &m.art, m.round, m.fallback, 1.);
        ui.clip = old_clip;
        ui.mask = old_mask;
    }
    fn home(&mut self, ui: &mut Ui, h: &HomeData) {
        if self.v.home_pending {
            self.v.home_at = if self.v.home_fade_only {
                self.v.loading_done.unwrap_or(ui.ctx.time)
            } else {
                ui.ctx.time
            };
            self.v.home_pending = false;
        }
        self.home_header(ui, h);
        if h.sections.is_empty() {
            self.v.home_prev = None;
            empty(
                ui,
                Icon::Music,
                tr("Nothing here yet"),
                tr("Explore Search or refresh Home."),
            );
            return;
        }
        let w = ui.available_width();
        let top = ui.next_pos().y;
        let reduce = self.extra.reduce;
        let switching = self.v.home_prev.is_some();
        let fade_only = switching && self.v.home_fade_only;
        let t = if switching && !reduce {
            ((ui.ctx.time - self.v.home_at) / 0.24).clamp(0., 1.) as f32
        } else {
            1.
        };
        if t < 1. {
            ui.ctx.request_repaint();
        }
        let dir = if self.v.home_dir == 0. {
            1.
        } else {
            self.v.home_dir
        };
        let ease_out = |x: f32| {
            let x = x.clamp(0., 1.);
            1. - (1. - x).powi(3)
        };
        let eased = ease_out(t);
        // Never draw the previous facet body under the new facet header:
        // a cached facet swaps immediately (with a slight slide), while a
        // facet that had to load fades in only after the spinner finishes.
        let new_alpha = if switching && !reduce {
            if fade_only {
                ease_out(t)
            } else {
                0.84 + 0.16 * eased
            }
        } else {
            1.
        };
        let new_off = if switching && !reduce && !fade_only {
            dir * 12. * (1. - eased)
        } else {
            0.
        };
        let entered = self.v.entered;
        if switching {
            // The whole facet animates; skip the per-card page reveal on top.
            self.v.entered = f64::NEG_INFINITY;
        }
        let new_h = self.home_layer(ui, h, vec2(new_off, 0.), new_alpha, top, w, 1);
        self.v.entered = entered;
        ui.allocate(vec2(w, new_h));
        if t >= 1. {
            self.v.home_prev = None;
            self.v.home_fade_only = false;
        }
    }
    fn choose(&mut self, ctx: &mut Context, c: &Card, autoplay: bool) {
        if let Route::Search(q) = &self.route {
            let q = q.clone();
            self.extra.remember(&q);
            self.remember_history(recent_item_from_card(c));
        }
        if let Some(t) = &c.track {
            if self.current(&t.uri) {
                self.toggle()
            } else if self.track_blocked(t) {
                ctx.toast(Some(Icon::Warning), tr("This artist is blocked."));
            } else {
                let page = self.pages.get(&self.route).cloned();
                let context =
                    page.as_deref()
                        .and_then(Page::playback)
                        .and_then(|(label, uri, tracks)| {
                            let idx = tracks.iter().position(|x| x.uri == t.uri)?;
                            (tracks.len() > 1)
                                .then(|| (label.to_string(), uri.to_string(), tracks.to_vec(), idx))
                        });
                if let Some((label, uri, ts, idx)) = context {
                    self.start(&label, &uri, &ts, idx);
                } else {
                    self.single(t);
                }
            }
        } else if autoplay {
            if let Some(r) = Route::link(&c.uri) {
                self.play_route(ctx, r)
            } else if c.uri.starts_with("spotify:author:") || c.uri.starts_with("spotify:genre:") {
                self.go(Route::Search(c.title.clone()))
            } else {
                self.open(ctx, &c.uri)
            }
        } else if c.uri.starts_with("spotify:author:") || c.uri.starts_with("spotify:genre:") {
            self.go(Route::Search(c.title.clone()));
        } else {
            self.open(ctx, &c.uri)
        }
    }
    fn card_menu(&mut self, ctx: &mut Context, c: &Card) {
        let menu = self.card_target(c);
        self.popup(ctx, menu)
    }
    fn reveal(&self, ui: &mut Ui, a: Rect) -> f32 {
        if self.extra.reduce {
            return 1.;
        }
        let age = (ui.ctx.time - self.v.entered) as f32;
        let dx = ((a.center().x - ui.clip.center().x) / ui.clip.width().max(1.)).abs();
        let dy = ((a.center().y - ui.clip.top()) / ui.clip.height().max(1.)).clamp(0., 1.);
        let f = 1. - (1. - ((age - dx * 0.18 - dy * 0.10) / 0.31).clamp(0., 1.)).powi(3);
        if f < 1. {
            ui.ctx.request_repaint();
            ui.opacity *= f
        }
        f
    }
    fn card_play(&self, ui: &mut Ui, id: Id, b: Rect, c: &Card, h: f32) -> bool {
        // Register the same target on every frame, even when the overlay is transparent.
        let u = if c.uri == LIKED_SONGS_URI {
            LIKED
        } else {
            &c.uri
        };
        let on = self.playing(u);
        let busy = self.v.pending_play.as_ref().is_some_and(|r| r.uri() == u);
        let old = ui.opacity;
        let key = id.with("play-overlay");
        if !busy && !on && !ui.ctx.shows_focus(ui.make_id(key)) {
            ui.opacity *= h
        }
        let clicked = play(ui, key, b, on, busy);
        ui.opacity = old;
        clicked
    }
    fn card_target(&self, c: &Card) -> Menu {
        if let Some(t) = &c.track {
            Menu::track(t.clone(), None)
        } else if c.kind == EntityKind::Artist || c.uri.starts_with("spotify:artist:") {
            Menu::artist(ArtistRef {
                uri: c.uri.clone(),
                name: c.title.clone(),
            })
        } else {
            Menu::Details(c.uri.clone(), c.title.clone(), false)
        }
    }

    pub fn quick(&mut self, ui: &mut Ui, a: Rect, c: &Card) {
        let id = ui.make_id(("quick-place", &c.uri));
        let (a, shown) = self.glide(ui, id, a);
        let menu = self.card_target(c);
        self.v.right_targets.push((a, menu));
        let (r, _) = hit(ui, ("quick", &c.uri), a, item_title(&c.uri, &c.title));
        let h = card_hover(ui, &r);
        let d = press(ui, &r);
        let opacity = ui.opacity;
        ui.opacity *= shown;
        let reveal = self.reveal(ui, a);
        let b = a.translate(vec2(0., d - 2. * h + 8. * (1. - reveal)));
        surface(ui, b, 17., h);
        let z = b.height() - 10.;
        let fallback = stand_in(&c.uri);
        self.cover(ui, sub(b, 5., 5., z, z), &c.art, c.round, fallback);
        let width = b.width() - z - 34. - 45.;
        text(
            ui,
            sub(b, z + 17., b.height() * 0.5 - 22., width, 25.),
            item_title(&c.uri, &c.title),
            15.5,
            Weight::Semibold,
            WHITE,
        );
        let subtitle = if c.subtitle.is_empty() {
            label(&format!("{:?}", c.kind)).to_owned()
        } else {
            subtitle(&strip_html(&c.subtitle))
        };
        text(
            ui,
            sub(b, z + 17., b.height() * 0.5 + 3., width, 20.),
            &subtitle,
            13.,
            Weight::Regular,
            MUTED,
        );
        if self.card_play(
            ui,
            r.id,
            sub(a, a.width() - 53., a.height() * 0.5 - 17., 34., 34.),
            c,
            h.max(0.82),
        ) {
            self.choose(ui.ctx, c, true)
        }
        ui.opacity = opacity;
        if r.clicked() && !self.morph_card(ui.ctx, c, sub(b, 5., 5., z, z), fallback) {
            self.choose(ui.ctx, c, false)
        }
        if r.secondary_clicked {
            self.card_menu(ui.ctx, c)
        }
    }
    fn shelf<C: std::borrow::Borrow<Card>>(
        &mut self,
        ui: &mut Ui,
        label: &str,
        cards: &[C],
        number: usize,
    ) {
        if cards.is_empty() {
            return;
        }
        let header = row(ui, 41.);
        let (count, gap, w) = card_columns(header.width());
        let a = row(ui, w + 59.);
        // One that was on screen is seen until it left.
        let more = self.glide_more(ui, count);
        let near = if self.v.glide.moves(ui.ctx.time) { 400. } else { 0. };
        if !header.union(a).intersects(&ui.clip.expand2(vec2(0., near))) {
            return;
        }
        let id = ui.make_id(("shelf", number));
        let (header, shown) = self.glide(ui, id.with("header"), header);
        let full = ui.opacity;
        ui.opacity = full * shown;
        text(
            ui,
            sub(header, 0., 0., header.width() - 96., 41.),
            label,
            23.,
            Weight::Bold,
            WHITE,
        );
        let index = self.v.shelves.entry(id).or_default();
        let max = cards.len().saturating_sub(count);
        *index = (*index).min(max);
        if max > 0 {
            for (i, ic) in [Icon::ChevronLeft, Icon::ChevronRight]
                .into_iter()
                .enumerate()
            {
                let b = sub(header, header.width() - 76. + i as f32 * 41., 3., 34., 34.);
                surface(ui, b, 17., 0.);
                if icon(
                    ui,
                    (id, i),
                    b,
                    ic,
                    if i == 0 { tr("Previous") } else { tr("Next") },
                    false,
                ) {
                    *index = if i == 0 {
                        index.saturating_sub(count)
                    } else {
                        (*index + count).min(max)
                    }
                }
            }
        }
        ui.opacity = full;
        let scroll = ui
            .ctx
            .animate(id.with("swipe"), *index as f32, Tuning::new(0.42, 0.96))
            .clamp(0., max as f32);
        let clip = ui.clip;
        let moves = self.v.glide.moves(ui.ctx.time);
        if !moves {
            ui.clip = clip.intersect(a.expand2(vec2(34., 30.)));
        }
        for (i, c) in cards
            .iter()
            .enumerate()
            .skip(scroll.floor() as usize)
            .take(count + 1 + more)
        {
            let c: &Card = c.borrow();
            let b = sub(a, (i as f32 - scroll) * (w + gap), 0., w, a.height());
            if !b.intersects(&a.shrink(1.)) && more == 0 {
                continue;
            }
            let id = id.with(("card", i));
            let (b, shown) = self.glide(ui, id, b);
            let leaves = more > 0 && i as f32 >= scroll + count as f32;
            ui.opacity = full * if leaves { shown * self.glide_out(ui) } else { shown };
            if ui.opacity > 0.004 {
                self.tile(ui, id, b, w, c)
            }
        }
        (ui.clip, ui.opacity) = (clip, full)
    }
    /// Cards in rows that fill the width. Only the visible rows are drawn, so
    /// the length of the list does not matter.
    fn grid(&mut self, ui: &mut Ui, label: &str, cards: &[Card]) {
        if cards.is_empty() {
            return;
        }
        let header = row(ui, 41.);
        text(ui, header, label, 23., Weight::Bold, WHITE);
        let id = ui.make_id(("grid", label));
        let (count, gap, w) = card_columns(header.width());
        let stride = w + 59. + gap;
        let rows = cards.len().div_ceil(count);
        let area = row(ui, rows as f32 * stride - gap);
        self.v.search_list = Some((ListKind::Cards, area.top()));
        // Covers cast a shadow past their row.
        let first = ((ui.clip.top() - 30. - area.top()) / stride)
            .floor()
            .max(0.) as usize;
        let last = ((ui.clip.bottom() + 30. - area.top()) / stride)
            .ceil()
            .max(0.) as usize;
        for n in first..last.min(rows) {
            for (i, c) in cards.iter().enumerate().skip(n * count).take(count) {
                let x = (i - n * count) as f32 * (w + gap);
                let b = sub(area, x, n as f32 * stride, w, w + 59.);
                let (b, shown) = self.glide(ui, id.with(i), b);
                let full = ui.opacity;
                ui.opacity = full * shown;
                self.tile(ui, id.with(i), b, w, c);
                ui.opacity = full;
            }
        }
    }
    /// The end of an endless list: loads the next page before the reader gets
    /// here, and shows progress or a way to try again.
    fn search_more(&mut self, ui: &mut Ui, route: &Route, s: &SearchData, group: SearchGroup) {
        if !s.next.contains_key(&group) {
            return;
        }
        let a = row(ui, 64.);
        let key = (route.clone(), group);
        if let Some(e) = self.v.search_errors.get(&key).copied() {
            let w = pill_width(ui.ctx, tr("Try again"));
            text(
                ui,
                sub(a, 0., 12., a.width() - w - 18., 40.),
                e,
                14.,
                Weight::Medium,
                MUTED,
            );
            let b = sub(a, a.width() - w, 13., w, 38.);
            if pill(
                ui,
                ("search-retry", group),
                b,
                tr("Try again"),
                Some(Icon::Repeat),
                false,
            ) {
                self.v.search_errors.remove(&key);
                self.load_more(route, s, group)
            }
            return;
        }
        if a.top() - ui.clip.bottom() < ui.clip.height() * 2. {
            self.load_more(route, s, group)
        }
        if a.intersects(&ui.clip) {
            spinner(ui, a.center(), 0.8)
        }
    }
    fn load_more(&mut self, route: &Route, s: &SearchData, group: SearchGroup) {
        let (Route::Search(q), Some(&offset)) = (route, s.next.get(&group)) else {
            return;
        };
        let key = (route.clone(), group);
        if self.v.rendering_old
            || self.v.search_errors.contains_key(&key)
            || !self.v.search_loading.insert(key)
        {
            return;
        }
        self.jobs
            .search_more(route.clone(), q.clone(), group, offset)
    }
    /// `w` is how wide it ends up: while it glides its words are not laid out
    /// again for every size on the way.
    pub fn tile(&mut self, ui: &mut Ui, id: Id, b: Rect, w: f32, c: &Card) {
        let z = b.width();
        let menu = self.card_target(c);
        self.v.right_targets.push((b, menu));
        let (r, _) = hit(ui, id, b, item_title(&c.uri, &c.title));
        let h = card_hover(ui, &r);
        let d = press(ui, &r);
        let opacity = ui.opacity;
        let reveal = self.reveal(ui, b);
        let cover = sub(b, 0., -4. * h, z, z).shrink(d * 2. + (1. - reveal) * z * 0.044);
        let fallback = stand_in(&c.uri);
        self.cover(ui, cover, &c.art, c.round, fallback);
        text(
            ui,
            sub(b, 1., z + 9., w - 3., 23.),
            item_title(&c.uri, &c.title),
            15.5,
            Weight::Semibold,
            WHITE,
        );
        let subtitle = if c.subtitle.is_empty() {
            label(&format!("{:?}", c.kind)).to_owned()
        } else {
            subtitle(&strip_html(&c.subtitle))
        };
        text(
            ui,
            sub(b, 1., z + 32., w - 3., 20.),
            &subtitle,
            13.5,
            Weight::Medium,
            MUTED,
        );
        if self.card_play(ui, r.id, sub(b, z - 55., z - 57., 42., 42.), c, h) {
            self.choose(ui.ctx, c, true)
        }
        ui.opacity = opacity;
        if r.clicked() && !self.morph_card(ui.ctx, c, cover, fallback) {
            self.choose(ui.ctx, c, false)
        }
        if r.secondary_clicked {
            self.card_menu(ui.ctx, c)
        }
    }
}
/// What is drawn for something without a picture.
fn stand_in(uri: &str) -> Icon {
    let person = ["spotify:user:", "spotify:artist:", "spotify:author:"];
    if uri == COLLECTION_TRACKS_URI || uri == LIKED_SONGS_URI {
        Icon::Heart
    } else if person.iter().any(|p| uri.strip_prefix(p).is_some_and(|id| !id.contains(':'))) {
        Icon::User
    } else {
        Icon::Music
    }
}
/// Facts in one line with dots between them, each in its color.
fn facts(ui: &mut Ui, a: Rect, facts: &[(&str, Color)]) {
    let mut x = 0.;
    let dot = ("   ·   ", muted_color());
    for (i, fact) in facts.iter().enumerate() {
        for (s, color) in (i > 0).then_some(&dot).into_iter().chain([fact]) {
            text(ui, sub(a, x, 0., (a.width() - x).max(0.), a.height()), s, 15., Weight::Medium, *color);
            x += ui.ctx.measure(s, 15., Weight::Medium).x;
        }
    }
}
fn card_hover(ui: &mut Ui, r: &Response) -> f32 {
    let inside = ui.pointer_over(r.rect);
    ui.ctx
        .animate_bool(
            r.id.with("inside"),
            inside || r.held,
            Tuning::new(0.28, 0.83),
        )
        .clamp(0., 1.)
}
#[test]
fn people_without_a_photo_are_not_songs() {
    for uri in ["spotify:user:ana", "spotify:artist:a"] {
        assert!(stand_in(uri) == Icon::User, "{uri}");
    }
    for uri in ["spotify:playlist:a", "spotify:user:ana:folder:b", "spotify:collection:artist:a"] {
        assert!(stand_in(uri) == Icon::Music, "{uri}");
    }
    assert!(stand_in(LIKED_SONGS_URI) == Icon::Heart);
}
#[test]
fn play_target_survives_hover_and_press() {
    use rust_glass::input::Event::*;
    let mut ctx = Context::new();
    let mut clicks = 0;
    for n in 0..90 {
        let events = match n {
            1 => vec![PointerMoved(vec2(60., 50.))],
            21 => vec![PointerMoved(vec2(170., 50.))],
            60 => vec![PointerDown],
            70 => vec![PointerUp],
            _ => vec![],
        };
        ctx.begin_frame(vec2(400., 200.), 1., n as f64 / 60., &events);
        let a = rect(20., 20., 180., 60.);
        region(&mut ctx, "page", a, |ui| {
            let (r, _) = hit(ui, "song", a, tr("Song"));
            let h = card_hover(ui, &r);
            assert!(!r.clicked());
            if n > 22 {
                assert!(h > 0.95)
            }
            if play(
                ui,
                r.id.with("play-overlay"),
                rect(150., 30., 40., 40.),
                false,
                false,
            ) {
                clicks += 1
            }
        });
        ctx.end_frame()
    }
    assert_eq!(clicks, 1)
}

#[test]
fn a_card_under_the_player_does_not_feel_the_pointer() {
    use rust_glass::input::Event as E;
    let (card, button) = (rect(20., 20., 100., 100.), rect(70., 30., 40., 40.));
    let mut ctx = Context::new();
    let mut time = 0.;
    let mut lift = |at: Vec2| {
        let mut h = 0.;
        for _ in 0..60 {
            time += 0.02;
            ctx.begin_frame(vec2(200., 200.), 1., time, &[E::Focus(true), E::PointerMoved(at)]);
            region(&mut ctx, "content", rect(0., 0., 200., 200.), |ui| {
                let (r, _) = hit(ui, "card", card, "Card");
                h = card_hover(ui, &r);
                hit(ui, "play", button, "Play");
            });
            // As the player: over the lower half of the card.
            Panel::new("player", rect(0., 80., 200., 100.)).show(&mut ctx, |_| {});
            ctx.end_frame();
        }
        h
    };
    assert!(lift(vec2(30., 40.)) > 0.9, "on the card");
    assert!(lift(vec2(90., 50.)) > 0.9, "on its own button");
    assert!(lift(vec2(30., 100.)) < 0.1, "on the player that covers it");
    assert!(lift(vec2(180., 40.)) < 0.1, "beside it");
}

/// What to say at this hour. In Spanish the afternoon lasts until eight.
fn greeting(hour: u32, language: i18n::Language) -> &'static str {
    let evening = if language == i18n::Language::Spanish { 20 } else { 18 };
    match hour {
        5..12 => tr("Good morning"),
        h if (12..evening).contains(&h) => tr("Good afternoon"),
        _ => tr("Good evening"),
    }
}

#[test]
fn the_greeting_follows_the_clock() {
    use i18n::Language::{English, Spanish};
    let says = |hours: [u32; 7], l| hours.map(|h| greeting(h, l));
    let (m, a, e) = ("Good morning", "Good afternoon", "Good evening");
    assert_eq!(says([4, 5, 11, 12, 17, 18, 23], English), [e, m, m, a, a, e, e]);
    assert_eq!(says([4, 5, 11, 12, 17, 19, 20], Spanish), [e, m, m, a, a, a, e]);
}

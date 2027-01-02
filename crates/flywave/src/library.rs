use super::*;
use flywave_core::mix::Seam;
use menus::Menu;
use rust_glass::animation::Spring;
impl Desk {
    pub fn library_page(&mut self, ui: &mut Ui, l: &LibraryV3) {
        let route = self.route.clone();
        let folder = route.uri();
        let label = self
            .library()
            .iter()
            .find(|x| x.uri == folder)
            .map_or(tr("Your Library"), |x| x.name.as_str());
        let a = row(ui, 54.);
        text(
            ui,
            sub(a, 0., 0., a.width() - 150., 54.),
            label,
            33.,
            Weight::Bold,
            WHITE,
        );
        if pill(
            ui,
            "new",
            sub(a, a.width() - 122., 7., 122., 40.),
            tr("Create"),
            Some(Icon::Plus),
            true,
        ) {
            self.popup(ui.ctx, Menu::Create)
        }
        ui.add(
            segments(
                &mut self.v.filter,
                &[
                    tr("All"),
                    tr("Playlists"),
                    tr("Albums"),
                    tr("Artists"),
                    tr("Podcasts"),
                    tr("Books"),
                    tr("Folders"),
                ],
            )
            .fit()
            .width(650.),
        );
        ui.space(4.);
        let filter = self.v.filter;
        let w = ui.available_width();
        let stride = 73.;
        let mut next_slot = 0usize;
        let mut max_h = 0f32;
        let mut rows: Vec<(usize, f32, f32, bool)> = Vec::new();
        for (i, item) in l.items.iter().enumerate() {
            use LibraryKind::*;
            let k = match item.kind {
                Playlist | LikedSongs => 1,
                Album => 2,
                Artist => 3,
                Show | YourEpisodes => 4,
                Audiobook => 5,
                Folder => 6,
                _ => 0,
            };
            let visible = filter == 0 || filter == k;
            let prev = self.v.lib_pos.get(&item.uri).copied();
            if !visible && prev.is_none() {
                continue;
            }
            let target_y = if visible {
                let y = next_slot as f32 * stride;
                next_slot += 1;
                self.v.lib_pos.insert(item.uri.clone(), y);
                y
            } else {
                prev.unwrap_or(0.)
            };
            let id = ui.make_id(("librow", &item.uri));
            if visible && prev.is_none() {
                ui.ctx.set(id.with("vis"), Spring::new(0.0));
            }
            let y = ui
                .ctx
                .animate(id.with("y"), target_y, Tuning::new(0.36, 0.9));
            let vis = ui
                .ctx
                .animate_bool(id.with("vis"), visible, Tuning::new(0.24, 1.0));
            if visible || vis > 0.01 {
                max_h = max_h.max(y.max(target_y) + 69.);
            }
            if vis > 0.01 || visible {
                rows.push((i, y, vis, visible));
            }
        }
        ui.spacing = 0.;
        let area = ui.allocate(vec2(w, max_h.max(if next_slot > 0 { 69. } else { 0. })));
        let base_alpha = ui.opacity;
        for &(i, y, vis, visible) in &rows {
            let item = &l.items[i];
            use LibraryKind::*;
            let (label, ic) = match item.kind {
                Playlist => (tr("Playlist"), Icon::Music),
                Album => (tr("Album"), Icon::Music),
                Artist => (tr("Artist"), Icon::User),
                Show => (tr("Podcast"), Icon::Mic),
                Audiobook => (tr("Audiobook"), Icon::Library),
                Folder => (tr("Folder"), Icon::Folder),
                LikedSongs => (tr("Collection"), Icon::Heart),
                YourEpisodes => (tr("Episodes"), Icon::Mic),
                _ => (tr("Saved"), Icon::Star),
            };
            let b = rect(area.left(), area.top() + y, w, 69.);
            if !b.intersects(&ui.clip) || vis <= 0.01 {
                continue;
            }
            ui.opacity = base_alpha * vis.clamp(0., 1.);
            let interactive = visible && vis > 0.04;
            let (clicked, secondary, h) = if interactive {
                let (r, h) = hit(ui, ("lib", &item.uri), b, item_title(&item.uri, &item.name));
                (r.clicked(), r.secondary_clicked, h)
            } else {
                (false, false, 0.)
            };
            if interactive {
                let menu = Menu::library_item(item);
                self.v.right_targets.push((b, menu));
            }
            ui.painter().fill(b, wing(14.), sky().fade(0.035 + h * 0.075));
            self.cover(
                ui,
                sub(b, 9., 8., 53., 53.),
                &item.art,
                item.kind == Artist,
                ic,
            );
            text(
                ui,
                sub(b, 78., 8., w - 232., 27.),
                item_title(&item.uri, &item.name),
                16.,
                Weight::Semibold,
                WHITE,
            );
            // For an artist, Spotify's detail is the word "Artist" again.
            let detail = i18n::label(&item.subtitle);
            let subtitle = if detail.is_empty() || detail == label {
                label.into()
            } else {
                format!("{label}   ·   {detail}")
            };
            text(
                ui,
                sub(b, 78., 35., w - 232., 24.),
                &subtitle,
                14.,
                Weight::Regular,
                MUTED,
            );
            if item.pinned {
                ui.painter()
                    .icon(vec2(b.right() - 134., b.center().y), 18., Icon::Pin, ACCENT)
            }
            let u = match item.kind {
                LikedSongs => LIKED,
                YourEpisodes => "spotify:playlist:37i9dQZF1FgnTBfUlzkeKt",
                _ => &item.uri,
            };
            if item.kind != Folder {
                let pb = sub(b, w - 100., 16., 37., 37.);
                if interactive {
                    if play(ui, ("libplay", &item.uri), pb, self.playing(u), false) {
                        self.play_route(ui.ctx, Route::item(u))
                    }
                } else {
                    ui.painter().fill(pb, Corner::Capsule, Color::white(0.13));
                    ui.painter().icon(pb.center(), 18., Icon::Play, INK);
                }
            }
            if interactive {
                if secondary
                    || icon(
                        ui,
                        ("libmore", &item.uri),
                        sub(b, w - 53., 14., 41., 41.),
                        Icon::Ellipsis,
                        tr("Options"),
                        false,
                    )
                {
                    self.popup(ui.ctx, Menu::library_item(item))
                }
                if clicked {
                    if item.kind == Folder {
                        self.go(Route::Library(u.into()))
                    } else {
                        self.open(ui.ctx, u)
                    }
                }
            } else {
                ui.painter().icon(
                    sub(b, w - 53., 14., 41., 41.).center(),
                    20.,
                    Icon::Ellipsis,
                    MUTED,
                );
            }
            ui.opacity = base_alpha;
        }
        let any_visible = next_slot > 0 || rows.iter().any(|(_, _, vis, _)| *vis > 0.01);
        if !any_visible {
            empty(
                ui,
                Icon::Library,
                tr("Nothing saved here yet"),
                tr("Find something you like in Search."),
            )
        }
    }
    pub fn current(&self, u: &str) -> bool {
        self.audio.now_playing.as_ref().is_some_and(|t| t.uri == u)
    }
    pub fn playing(&self, u: &str) -> bool {
        self.audio.is_playing() && (self.current(u) || self.audio.is_context_active(u))
    }
    pub fn play_index(&mut self, name: &str, u: &str, ts: &[Track], idx: usize) {
        if ts.get(idx).is_some_and(|t| self.track_blocked(t)) {
            return;
        }
        if self.current(&ts[idx].uri)
            && self.audio.context_uri == u
            // The player has the list without the blocked artists.
            && self.audio.context_index == session::place_left(ts, idx, |t| self.track_blocked(t))
        {
            self.toggle()
        } else {
            self.start(name, u, ts, idx)
        }
    }
    /// Whether the current song is the one in row `i`, and not another copy of
    /// it. Without knowing which one plays, any copy will do.
    fn plays_at(&self, u: &str, ts: &[Track], order: Option<&[usize]>, i: usize) -> bool {
        if self.audio.context_uri != u {
            return true;
        }
        let song = |row: usize| order.map_or(Some(row), |o| o.get(row).copied()).and_then(|j| ts.get(j));
        let rows = 0..order.map_or(ts.len(), <[usize]>::len);
        // The player has the list without the blocked artists.
        rows.filter(|&row| self.extra.blocked_artists.is_empty() || song(row).is_some_and(|t| !self.track_blocked(t)))
            .nth(self.audio.context_index)
            .is_none_or(|row| row == i || song(row).is_none_or(|t| !self.current(&t.uri)))
    }
    pub fn tracks(
        &mut self,
        ui: &mut Ui,
        name: &str,
        u: &str,
        ts: &[Track],
        editable: Option<&PlaylistPage>,
        order: Option<&[usize]>,
        limit: Option<usize>,
    ) {
        if ts.is_empty() {
            empty(
                ui,
                Icon::Music,
                tr("No tracks yet"),
                tr("Open a song’s menu to add it to a playlist."),
            );
            return;
        }
        // Only a list has the field, and leaving it empties it.
        let found = (!self.v.find.trim().is_empty() && !self.v.rendering_old)
            .then(|| self.v.found.rows(ts, order, &self.v.find));
        if found.as_ref().is_some_and(|rows| rows.is_empty()) {
            if self.pages.contains_key(&self.route) {
                empty(
                    ui,
                    Icon::Search,
                    tr("No matching songs"),
                    tr("Try another title, artist or album."),
                );
            } else {
                // It may be among the songs still to come.
                let a = row(ui, 76.);
                spinner(ui, a.center(), 1.);
            }
            return;
        }
        let w = match self.route {
            // Beside cards, which glide while the page has its new width.
            Route::Search(_) => self.glide_width(ui, ui.available_width()),
            _ if matches!(self.pages.get(&self.route).map(AsRef::as_ref), Some(Page::Artist(_) | Page::User(_))) => {
                self.glide_width(ui, ui.available_width())
            }
            _ => ui.available_width(),
        };
        let mix = self.v.mixes.get(u).cloned();
        // Speed and key take the place of the plays, before that of the album.
        let album = w > if mix.is_some() { 900. } else { 680. }
            && !u.starts_with("spotify:album:")
            && ts
                .iter()
                .take(30)
                .any(|t| t.album.as_ref().is_some_and(|al| !al.name.is_empty()));
        let has_plays = ts.iter().any(|t| t.playcount.is_some());
        let wide = if album { w >= 900. } else { w >= 700. };
        let plays = has_plays && mix.is_none() && wide;
        let tones = mix.as_ref().filter(|_| wide);
        let columns = plays || tones.is_some();
        let seams = mix
            .as_ref()
            // Next to each other on screen, but not when they play.
            .filter(|_| found.is_none())
            .filter(|_| stays_mixed(self.playlist_sort_for(u, false), ts, &self.extra.blocked_artists));
        let step = if seams.is_some() { 60. + SEAM } else { 60. };
        let liked_page = u == LIKED || u == LIKED_SONGS_URI || liked_by::artist_in(u).is_some();
        let added = liked_page && w > 820.;
        const DATE_W: f32 = 150.;
        let date_x = w - 164. - 12. - DATE_W;
        let title_w = if album {
            (w * if added { 0.38 } else { 0.43 } - 36.).max(120.)
        } else {
            w - 267. - if columns { 151. } else { 0. }
        };
        let head = row(ui, 28.);
        text(
            ui,
            sub(head, 14., 0., 20., 28.),
            "#",
            14.,
            Weight::Medium,
            FAINT,
        );
        text(
            ui,
            sub(head, 46., 0., 160., 28.),
            tr("Title"),
            14.,
            Weight::Medium,
            FAINT,
        );
        if album {
            text(
                ui,
                sub(head, title_w + 119., 0., 120., 28.),
                tr("Album"),
                14.,
                Weight::Medium,
                FAINT,
            )
        }
        if added {
            text(
                ui,
                sub(head, date_x, 0., DATE_W, 28.),
                tr("Date added"),
                14.,
                Weight::Medium,
                FAINT,
            );
        }
        if plays {
            center(
                ui,
                sub(head, w - 302., 0., 126., 28.),
                tr("Plays"),
                14.,
                Weight::Medium,
                FAINT,
            );
        }
        if tones.is_some() {
            for (x, name) in [(302., "BPM"), (238., tr("Key"))] {
                center(ui, sub(head, w - x, 0., 62., 28.), name, 14., Weight::Medium, FAINT);
            }
        }
        ui.painter().icon(
            vec2(head.right() - 84., head.center().y),
            16.,
            Icon::Clock,
            FAINT,
        );
        ui.painter().fill(
            rect(head.left(), head.bottom(), w, 1.),
            0.,
            Color::white(0.1),
        );
        let len = order.map_or(ts.len(), |o| o.len().min(ts.len()));
        let n = limit.unwrap_or(len).min(len);
        let rows = found.as_ref().map_or(n, |found| found.len());
        // An album in several discs says where each begins.
        const DISC: f32 = 46.;
        let discs = if u.starts_with("spotify:album:") && order.is_none() && limit.is_none() {
            disc_starts(ts)
        } else {
            Vec::new()
        };
        let heads = |at: usize| DISC * discs.partition_point(|&d| d <= at) as f32;
        let area = row(ui, step * rows as f32 - (step - 60.) + DISC * discs.len() as f32);
        let above = ui.clip.top() - area.top() - DISC * discs.len() as f32;
        let first = (above / step).floor().max(0.) as usize;
        let last = (((ui.clip.bottom() - area.top()) / step).ceil().max(0.) as usize).min(rows);
        if self.v.go_to_song && !self.v.rendering_old {
            let song = |i: usize| ts.get(order.map_or(Some(i), |o| o.get(i).copied())?);
            let plays = |&i: &usize| song(i).is_some_and(|t| self.current(&t.uri)) && self.plays_at(u, ts, order, i);
            self.v.song_top = (0..n).find(plays).map(|i| area.top() + step * i as f32 + heads(i));
        }
        let list = ui.make_id(("track-list", limit, u));
        let song = |i: usize| ts.get(order.map_or(Some(i), |o| o.get(i).copied())?);
        // While more songs are on their way there is no page to change yet.
        let own = editable
            .filter(|l| l.uids.len() == ts.len() && self.pages.contains_key(&Route::item(&l.uri)))
            .map(|page| {
                let custom = self.playlist_sort_for(u, false) == PlaylistSortSetting::default();
                picking::Own { page, order, movable: custom && found.is_none() && limit.is_none() }
            });
        for at in first..last {
            // Its place in the whole list, which is what plays.
            let i = found.as_ref().map_or(at, |found| found[at]);
            let src = order.map_or(i, |o| o.get(i).copied().unwrap_or(i));
            let t = &ts[src];
            let b = sub(area, 0., step * at as f32 + heads(at), w, 58.);
            if discs.contains(&at) {
                let name = tf("Disc {n}", &[("n", &t.disc_number.to_string())]);
                text(ui, sub(b, 14., -DISC + 4., w - 28., DISC - 4.), &name, 16., Weight::Semibold, muted_color());
            }
            let next = seams.filter(|_| i + 1 < n).and_then(|mix| {
                let next = ts.get(order.map_or(i + 1, |o| o.get(i + 1).copied().unwrap_or(i + 1)))?;
                Some(mix.seam(&t.uri, &next.uri))
            });
            if let Some(seam) = next {
                draw_seam(ui, b, seam);
            }
            let id = ui.make_id(("track", limit, i, &t.uri));
            let source = editable.and_then(|l| {
                l.uids
                    .get(src)
                    .filter(|x| !x.is_empty())
                    .map(|x| (u.to_owned(), x.clone()))
            });
            self.v
                .right_targets
                .push((b, Menu::track(t.clone(), source.clone())));
            let (r, _) = hit(ui, id, b, &t.title);
            let on = self.current(&t.uri) && self.plays_at(u, ts, order, i);
            let inside = r.hovered || ui.pointer_over(b);
            let hover = ui
                .ctx
                .animate_bool(id.with("row-hover"), inside, Tuning::new(0.26, 1.0));
            let active = ui
                .ctx
                .animate_bool(id.with("row-active"), on, Tuning::new(0.34, 1.0));
            ui.painter().fill(
                b,
                wing(13.),
                Color::white(0.075 * hover).lerp(selection(0.115), active),
            );
            self.carry(ui, list, i, b, song, own);
            let chosen = self.v.picked.has(list, i, &t.uri);
            let index = sub(b, 0., 0., 39., 58.);
            let vis = hover.max(active).clamp(0., 1.);
            if chosen {
                ui.painter().fill(b, wing(13.), accent_color().fade(0.17));
                ui.painter().stroke(b, wing(13.), 1., accent_color().fade(0.4));
                ui.painter().icon(index.center(), 18., Icon::Check, accent_color());
            } else if vis > 0.01 {
                ui.painter().icon(
                    index.center(),
                    18.,
                    if on && self.audio.is_playing() {
                        Icon::Pause
                    } else {
                        Icon::Play
                    },
                    ACCENT.fade(vis),
                );
            }
            if vis < 0.99 && !chosen {
                center(
                    ui,
                    index,
                    &if discs.is_empty() { i + 1 } else { t.track_number as usize }.to_string(),
                    15.,
                    Weight::Regular,
                    muted_color().fade(1. - vis),
                );
            }
            self.cover(ui, sub(b, 44., 7., 44., 44.), &t.art, false, Icon::Music);
            text(
                ui,
                sub(b, 102., 4., title_w, 26.),
                item_title(&t.uri, &t.title),
                15.5,
                Weight::Semibold,
                WHITE.lerp(ACCENT, active),
            );
            let artist_x = if t.explicit {
                102. + explicit_badge(ui, sub(b, 102., 29., 17., 22.))
            } else {
                102.
            };
            let artists = sub(b, artist_x, 29., (title_w - (artist_x - 102.)).max(20.), 22.);
            let mut artist_targets = Vec::new();
            let artist_hit = artist_links(
                ui,
                id.with("artists"),
                artists,
                &t.artists,
                &t.artist_names,
                14.5,
                Weight::Regular,
                MUTED,
                &mut artist_targets,
            );
            for (rect, artist) in artist_targets {
                self.v.right_targets.push((rect, Menu::artist(artist)));
            }
            let mut artist_menu = false;
            if let Some(hit) = artist_hit {
                if hit.secondary {
                    self.popup(ui.ctx, Menu::artist(hit.artist));
                    artist_menu = true;
                } else {
                    self.open(ui.ctx, &hit.artist.uri);
                }
            }
            if let Some(al) = t.album.as_ref().filter(|_| album) {
                let album_w = (w
                    - title_w
                    - 295.
                    - if columns { 140. } else { 0. }
                    - if added { DATE_W + 24. } else { 0. })
                .max(60.);
                let a = sub(b, title_w + 119., 0., album_w, 58.);
                let (link, h) = hit(ui, id.with("album"), a, &al.name);
                text(ui, a, &al.name, 14.5, Weight::Regular, muted_color().lerp(WHITE, h));
                if link.clicked() && !al.uri.is_empty() {
                    self.open(ui.ctx, &al.uri)
                }
            }
            if added {
                text(
                    ui,
                    sub(b, date_x, 0., DATE_W, 58.),
                    &format_added_at(&t.added_at),
                    14.5,
                    Weight::Regular,
                    MUTED,
                );
            }
            if plays {
                if let Some(n) = t.playcount {
                    center(
                        ui,
                        sub(b, w - 302., 0., 126., 58.),
                        &format_count(n),
                        13.,
                        Weight::Regular,
                        MUTED,
                    );
                }
            }
            if let Some(tone) = tones.and_then(|mix| mix.tone(&t.uri)) {
                let bpm = format!("{:.0}", tone.bpm);
                center(ui, sub(b, w - 302., 0., 62., 58.), &bpm, 14.5, Weight::Regular, MUTED);
                if !tone.key.is_empty() {
                    let chip = Rect::from_center_size(sub(b, w - 238., 0., 62., 58.).center(), vec2(34., 20.));
                    ui.painter().fill(chip, wing(7.), Color::hex(tone.color));
                    center(ui, chip, &tone.key, 12.5, Weight::Bold, Color::hex(0x17181c));
                }
            }
            if !is_local_uri(&t.uri)
                && icon(
                    ui,
                    id.with("like"),
                    sub(b, w - 164., 11., 36., 36.),
                    Icon::Heart,
                    tr("Save"),
                    self.saved(&t.uri),
                )
            {
                self.like(ui.ctx, t)
            }
            center(
                ui,
                sub(b, w - 123., 0., 75., 58.),
                &format_ms(t.duration_ms),
                14.5,
                Weight::Regular,
                MUTED,
            );
            let menu_open = matches!(
                &self.v.menu,
                Some(menus::Menu::Song(song, _)) if song.uri == t.uri
            );
            let dots_vis = ui
                .ctx
                .animate_bool(
                    id.with("dots-vis"),
                    inside || menu_open,
                    Tuning::new(0.22, 1.0),
                )
                .clamp(0., 1.);
            let old_opacity = ui.opacity;
            ui.opacity = old_opacity * dots_vis;
            let dots_clicked = icon(
                ui,
                id.with("dots"),
                sub(b, w - 42., 11., 36., 36.),
                Icon::Ellipsis,
                tr("Song options"),
                false,
            );
            ui.opacity = old_opacity;
            if dots_clicked || (r.secondary_clicked && !artist_menu) {
                self.popup(ui.ctx, Menu::track(t.clone(), source))
            }
            if r.clicked() && ui.ctx.dragged_id().is_none() {
                let place = |at: usize| found.as_ref().map_or(at, |found| found[at]);
                let shown: Vec<(usize, &str)> =
                    (0..rows).filter_map(|at| song(place(at)).map(|t| (place(at), t.uri.as_str()))).collect();
                if self.pick(ui.ctx, list, i, &shown) {
                    continue;
                }
                if let Route::Search(q) = &self.route {
                    let q = q.clone();
                    self.extra.remember(&q);
                    self.remember_history(recent_item_from_track(t));
                }
                if self.track_blocked(t) {
                    ui.ctx
                        .toast(Some(Icon::Warning), tr("This artist is blocked."));
                } else if let Some(order) = order {
                    let ordered: Vec<Track> = order
                        .iter()
                        .filter_map(|&j| ts.get(j))
                        .cloned()
                        .collect();
                    self.play_index(name, u, &ordered, i)
                } else {
                    self.play_index(name, u, ts, i)
                }
            }
        }
        if let Some(own) = own.filter(|_| !self.v.rendering_old) {
            self.reorder(ui, own.page, area, step);
        }
    }
    pub fn settings(&mut self, ui: &mut Ui) {
        title(ui, tr("Settings"));
        let a = row(ui, 94.);
        panel(ui, a, 23.);
        if let Some(p) = self.pages.get(&Route::Profile).cloned() {
            if let Page::Profile(user) = p.as_ref() {
                self.cover(
                    ui,
                    sub(a, 15., 14., 66., 66.),
                    &user.avatar,
                    true,
                    Icon::User,
                );
                text(
                    ui,
                    sub(a, 98., 14., a.width() - 255., 36.),
                    &user.display_name,
                    22.,
                    Weight::Bold,
                    WHITE,
                );
                let status = if self.v.plan.is_empty() {
                    tr("Signed in with Spotify").into()
                } else {
                    format!(
                        "Spotify   ·   {}   ·   {}",
                        self.v.plan.to_uppercase(),
                        self.v.market
                    )
                };
                text(
                    ui,
                    sub(a, 98., 49., a.width() - 255., 25.),
                    &status,
                    14.,
                    Weight::Regular,
                    MUTED,
                )
            }
        } else {
            text(
                ui,
                a.shrink(18.),
                tr("Spotify account"),
                19.,
                Weight::Semibold,
                WHITE,
            )
        }
        if pill(
            ui,
            "exit",
            sub(a, a.width() - 137., 28., 118., 38.),
            tr("Sign out"),
            None,
            false,
        ) {
            self.popup(ui.ctx, Menu::Logout)
        }
        section(ui, tr("General"));
        let b = self.setting(ui, tr("Language"));
        let current = self.extra.language.unwrap_or_else(i18n::current);
        let mut selected = current.index();
        let names: Vec<&str> = Language::ALL.iter().map(|l| l.native_name()).collect();
        let picked = ui.in_rect("language", b, |ui| {
            ComboBox::new(&mut selected, &names)
                .width(b.width())
                .max_height(220.)
                .show(ui)
        });
        if picked {
            let next = Language::from_index(selected);
            if next != current {
                self.change_language(next);
                self.v.lang_at = ui.ctx.time.max(0.001);
                ui.ctx.request_repaint();
            }
        }
        #[cfg(windows)]
        {
            // Read once a second: Task Manager can change it too.
            let id = ui.make_id("autostart");
            let (at, mut on) = ui.ctx.try_get::<(f64, bool)>(id).unwrap_or((f64::MIN, false));
            if ui.ctx.time - at > 1. {
                on = autostart::enabled();
                ui.ctx.set(id, (ui.ctx.time, on));
            }
            if self.switch_note(
                ui,
                tr("Start with Windows"),
                tr("Opens in the tray when you turn on the computer."),
                on,
            ) {
                if autostart::set(!on).is_err() {
                    ui.ctx.toast(Some(Icon::Warning), tr("Windows didn’t allow the change."));
                }
                ui.ctx.set(id, (ui.ctx.time, autostart::enabled()));
            }
        }
        // Closing always quits where the window cannot be hidden (Wayland).
        if tray::can_hide() {
            let close_to_tray = self.extra.close_behavior == CloseBehavior::MinimizeToTray;
            if self.switch_note(
                ui,
                tr("Close to tray"),
                tr("Keep Fly Wave in the tray when the window is closed. Turn off to quit immediately."),
                close_to_tray,
            ) {
                self.extra.close_behavior = if close_to_tray {
                    CloseBehavior::Quit
                } else {
                    CloseBehavior::MinimizeToTray
                };
                self.save();
            }
        }
        if cfg!(windows) {
            let on = !self.extra.keep_spotify;
            let note = tr("Closes what Spotify’s app leaves running without a window, while Fly Wave is open. It stays if you use it.");
            if self.switch_note(ui, tr("Close Spotify in the background"), note, on) {
                self.extra.keep_spotify = on;
                spotify_app::keep_closed(!on);
                self.save();
            }
        }
        let keys = !self.extra.no_keys;
        let note = match keys {
            false => "",
            true if self.media.is_some() && !self.v.media_error => tr("Media session ready"),
            true => tr("Media session unavailable. Toggle to retry."),
        };
        if self.switch_note(ui, tr("Media keys"), note, keys) {
            self.extra.no_keys ^= true
        }
        section(ui, tr("Playback"));
        let a = self.setting(ui, tr("Volume"));
        self.volume(ui, a);
        let b = self.setting(ui, tr("Audio output"));
        if pill(
            ui,
            "output",
            b,
            tr("Choose device"),
            Some(Icon::Devices),
            false,
        ) {
            self.v.pane = Pane::AudioOutput;
            self.jobs.outputs()
        }
        self.quality_setting(ui);
        if self.hosted() {
            let on = self.extra.normalize.unwrap_or(true);
            let note = tr("Plays every song at a similar level.");
            if self.switch_note(ui, tr("Normalize volume"), note, on) {
                self.extra.normalize = Some(!on);
                self.refresh_soloist();
                self.save();
            }
        }
        self.crossfade_setting(ui);
        self.soloist_settings(ui);
        self.equalizer(ui);
        let enabled = ui.enabled;
        if self.audio.context_uri == flywave_core::dj::URI {
            para(ui, tr("DJ controls the order of this set. Your playback settings return when you play something else."));
            ui.enabled = false;
        }
        let mut mode = match self.audio.repeat {
            RepeatMode::Off => 0,
            RepeatMode::Context => 1,
            RepeatMode::Track => 2,
        };
        let b = self.setting(ui, tr("Repeat"));
        if ui
            .in_rect("rep", b, |ui| {
                ui.add(
                    segments(&mut mode, &[tr("Off"), tr("All"), tr("One")]).width(b.width()),
                )
            })
            .changed()
        {
            self.set_repeat_active([RepeatMode::Off, RepeatMode::Context, RepeatMode::Track][mode])
        }
        if self.setting_switch(ui, tr("Shuffle"), self.audio.shuffle) {
            self.toggle_shuffle_active()
        }
        ui.enabled = enabled;
        if self.setting_switch(ui, tr("Video in Now Playing"), self.extra.canvas) {
            self.extra.canvas ^= true
        }
        if discord::configured_client_id().is_some() {
            para(
                ui,
                tr("Connect uses a private Spotify session, so Discord shows only Fly Wave."),
            );
        }
        section(ui, tr("Appearance"));
        let b = self.setting(ui, tr("Theme"));
        let mut theme = self.extra.sharp as usize;
        ui.in_rect("theme", b, |ui| {
            ui.add(segments(&mut theme, &["Fly", tr("Minimalist")]).width(b.width()))
        });
        self.extra.sharp = theme == 1;
        let b = self.setting(ui, tr("Colors"));
        let mut look = self.extra.dark as usize;
        ui.in_rect("colors", b, |ui| {
            ui.add(segments(&mut look, &[tr("Original"), tr("Dark")]).width(b.width()))
        });
        self.extra.dark = look == 1;
        self.size_setting(ui);
        if self.setting_switch(ui, tr("Blurred artwork"), !self.extra.plain) {
            self.extra.plain ^= true
        }
        if self.setting_switch(ui, tr("Compact sidebar"), self.extra.compact) {
            self.extra.compact ^= true
        }
        if self.setting_switch(ui, tr("Reduce motion"), self.extra.reduce) {
            self.extra.reduce ^= true
        }
        let b = self.setting_note(ui, tr("Frame rate limit"), tr("Adaptive follows the display refresh rate."), CONTROL);
        let mut limit = match self.extra.fps_limit {
            FpsLimit::Fps60 => 0,
            FpsLimit::Fps90 => 1,
            FpsLimit::Adaptive => 2,
        };
        if ui
            .in_rect("fps-limit", b, |ui| {
                ui.add(
                    segments(&mut limit, &[tr("60 fps"), tr("90 fps"), tr("Adaptive")])
                        .width(b.width()),
                )
            })
            .changed()
        {
            self.extra.fps_limit = match limit {
                0 => FpsLimit::Fps60,
                1 => FpsLimit::Fps90,
                _ => FpsLimit::Adaptive,
            };
            self.save();
        }
        if self.setting_switch(ui, tr("Energy saver · 30 fps"), self.extra.eco) {
            self.extra.eco ^= true
        }
        section(ui, tr("Lyrics"));
        let b = self.setting(ui, tr("Lyrics size"));
        ui.in_rect("text-size", b, |ui| {
            ui.add(
                segments(
                    &mut self.extra.lyric_size,
                    &[tr("Small"), tr("Normal"), tr("Large")],
                )
                .width(b.width()),
            )
        });
        if self.setting_switch(ui, tr("Progressive highlight"), !self.extra.no_sweep) {
            self.extra.no_sweep ^= true
        }
        let b = self.setting(ui, tr("Timing adjustment"));
        if icon(
            ui,
            "earlier",
            sub(b, 0., 0., 34., 34.),
            Icon::Minus,
            tr("Delay by 100 ms"),
            false,
        ) {
            self.extra.offset = (self.extra.offset - 100).max(-5000)
        }
        if icon(
            ui,
            "later",
            sub(b, b.width() - 34., 0., 34., 34.),
            Icon::Plus,
            tr("Advance by 100 ms"),
            false,
        ) {
            self.extra.offset = (self.extra.offset + 100).min(5000)
        }
        if pill(
            ui,
            "offset-reset",
            b.shrink2(vec2(42., 0.)),
            &if self.extra.offset == 0 { "0 ms".into() } else { format!("{:+} ms", self.extra.offset) },
            None,
            false,
        ) {
            self.extra.offset = 0
        }
        if discord::configured_client_id().is_some() {
            section(ui, tr("Discord Rich Presence"));
            if self.setting_switch(ui, tr("Share listening activity"), self.extra.discord) {
                self.extra.discord ^= true;
                if self.extra.discord {
                    self.presence = discord::spawn()
                } else if let Some(p) = self.presence.take() {
                    p.clear()
                }
                self.v.last_presence = None;
                self.save();
            }
            para(
                ui,
                if let Some(p) = &self.presence {
                    if self.v.last_presence.is_none() {
                        tr("Ready to share when you play music.")
                    } else if p.connected() {
                        tr("Discord accepted your listening activity.")
                    } else {
                        tr("Waiting for the Discord desktop app.")
                    }
                } else if self.extra.discord {
                    tr("Waiting for the Discord desktop app.")
                } else {
                    tr("Sharing is off.")
                },
            );
            para(
                ui,
                tr("Uses the Fly Wave Discord application. The GitHub button is visible to other viewers; Discord hides it from your own profile."),
            );
        }
        section(ui, tr("Storage"));
        let a = self.setting_note(
            ui,
            tr("Cache limit after restart"),
            tr("Keeps songs you have played, to save data. Size in MB."),
            CONTROL,
        );
        let limits = [128, 256, 512, 1024, 2048];
        let mut i = limits
            .iter()
            .position(|v| *v == self.prefs.audio_cache_limit_mb)
            .unwrap_or(2);
        if ui
            .in_rect("limit", a, |ui| {
                ui.add(segments(&mut i, &["128", "256", "512", "1 GB", "2 GB"]).width(a.width()))
            })
            .changed()
        {
            self.prefs.audio_cache_limit_mb = limits[i]
        }
        ui.horizontal(|ui| {
            if action(
                ui,
                &tf(
                    "Clear cache  ·  {size} MB",
                    &[(
                        "size",
                        &(self.v.cache_bytes.unwrap_or(0) / 1048576).to_string(),
                    )],
                ),
                Icon::Trash,
                false,
            ) {
                self.popup(ui.ctx, Menu::Clear)
            }
        });
        section(ui, tr("About Fly Wave"));
        let status = row(ui, 26.);
        let checking = self.updater.checking();
        let spinning = checking && !self.extra.reduce;
        if spinning {
            sized_spinner(ui, status.min + vec2(10., 13.), 0.9, 8.);
        }
        let x = if spinning { 28. } else { 0. };
        let summary = tf(
            "Version {version}  ·  {status}",
            &[
                ("version", updater::CURRENT_VERSION),
                ("status", &self.updater.summary()),
            ],
        );
        text(
            ui,
            sub(status, x, 0., status.width() - x, 26.),
            &summary,
            14.,
            Weight::Medium,
            MUTED,
        );
        let wide = if self.updater.unreachable() { 640. } else { 440. };
        let actions = |ui: &mut Ui| {
            let label = match self.updater.offered() {
                Some(version) => tf("Update to {version}", &[("version", version)]),
                None => tr("Check for updates").to_owned(),
            };
            let offered = self.updater.offered().is_some();
            let icon = if offered { Icon::Download } else { Icon::Repeat };
            if action(ui, &label, icon, offered) && !checking {
                let now = ui.ctx.time;
                match offered {
                    true => self.updater.open(now),
                    false => self.updater.check(true),
                }
            }
            if self.updater.unreachable()
                && action(ui, tr("Download from the website"), Icon::Download, false)
            {
                let page = "https://flylabs.cl/fly-wave/".to_owned();
                ui.ctx.host_commands.push(rust_glass::context::HostCommand::OpenUrl(page));
            }
            #[cfg(windows)]
            crate::setup::portable_action(ui, &mut self.setup_child);
        };
        if ui.available_width() >= wide {
            ui.horizontal(actions);
        } else {
            ui.vertical(ui.available_width(), actions);
        }
        if self.switch_note(
            ui,
            tr("Update automatically"),
            tr("New versions install when Fly Wave starts or waits in the tray, unless music is playing. You stay signed in."),
            !self.extra.manual_updates,
        ) {
            self.extra.manual_updates ^= true;
            self.save();
        }
        ui.space(4.);
        para(ui, tr("Fly Wave is independent of Spotify AB."));
        ui.hyperlink(
            tr("Licenses"),
            "https://github.com/NotKyx/fly-wave/blob/main/THIRD_PARTY_NOTICES.md",
        );
        section(ui, tr("Keyboard shortcuts"));
        shortcuts(ui);
    }
    fn quality_setting(&mut self, ui: &mut Ui) {
        let mut options: Vec<(bool, AudioQuality)> =
            AudioQuality::ALL.iter().map(|q| (false, *q)).collect();
        options.insert(1, (true, AudioQuality::High));
        let now = (self.extra.lossless, self.extra.audio_quality);
        let mut selected = options
            .iter()
            .position(|o| if now.0 { o.0 } else { *o == now })
            .unwrap_or(0);
        let labels: Vec<&str> = options
            .iter()
            .map(|(lossless, q)| tr(if *lossless { "Lossless" } else { q.label() }))
            .collect();
        let format = playback::stream_badge(&self.audio.format_label)
            .filter(|_| self.audio.now_playing.is_some());
        let mut note = String::from(tr("Auto lets Spotify choose what suits your connection. Lossless uses more data."));
        if let Some(format) = format {
            note.push('\n');
            note.push_str(&tf("Currently playing: {format}", &[("format", &format)]));
        }
        let b = self.setting_note(ui, tr("Streaming quality"), &note, CONTROL);
        let picked = ui.in_rect("streaming-quality", b, |ui| {
            ComboBox::new(&mut selected, &labels)
                .width(b.width())
                .max_height(220.)
                .show(ui)
        });
        if picked {
            let (lossless, quality) = options[selected.min(options.len() - 1)];
            self.extra.lossless = lossless;
            self.extra.audio_quality = quality;
            // Before Soloist starts again and asks for it.
            self.keep_quality();
            self.refresh_soloist();
            self.save();
        }
    }
    fn setting(&self, ui: &mut Ui, label: &str) -> Rect {
        self.setting_note(ui, label, "", CONTROL)
    }
    /// One row of Settings: its name, what it does and, at the end, the place
    /// for a control up to `control` wide.
    pub fn setting_note(&self, ui: &mut Ui, label: &str, note: &str, control: f32) -> Rect {
        let w = ui.available_width();
        let size = (w * 0.47).min(control);
        let words = (w - size - 45.).max(60.);
        let style = TextStyle::new(13.).wrap(words);
        let below = if note.is_empty() { 0. } else { ui.layout_text(note, &style).size.y };
        let h = if note.is_empty() { 48. } else { (below + 49.).ceil() };
        let a = row(ui, h);
        let theme = css::active();
        let op = theme.surface_opacity.unwrap_or(1.0);
        // Dark enough for the words to be read over any artwork.
        let fill = theme
            .surface_bg
            .map(|c| c.fade(0.45 * op))
            .unwrap_or_else(|| petrol().fade(0.5 * op));
        ui.painter().fill(a, wing(13.), fill);
        let top = if note.is_empty() { (h - 24.) * 0.5 } else { 11. };
        text(ui, sub(a, 15., top, words, 24.), label, 15., Weight::Medium, text_color());
        if !note.is_empty() {
            ui.in_rect(("note", label), sub(a, 15., 36., words, below), |ui| {
                ui.styled_text(note, style, muted_color())
            });
        }
        sub(a, w - size - 14., ((h - 34.) * 0.5).round(), size, 34.)
    }
    /// Seven sizes need the whole width, below the name and the note.
    fn size_setting(&mut self, ui: &mut Ui) {
        let note = tr("Smaller shows more at once. In a small window, the large sizes grow only as far as everything fits.");
        let words = ui.available_width() - 30.;
        let style = TextStyle::new(13.).wrap(words);
        let below = ui.layout_text(note, &style).size.y.ceil();
        let a = row(ui, below + 96.);
        ui.painter().fill(a, wing(13.), petrol().fade(0.5));
        text(ui, sub(a, 15., 11., words, 24.), tr("Interface size"), 15., Weight::Medium, text_color());
        ui.in_rect("size-note", sub(a, 15., 36., words, below), |ui| {
            ui.styled_text(note, style, muted_color())
        });
        let mut size = self.extra.size_index();
        ui.in_rect("size", sub(a, 15., below + 48., words, 34.), |ui| {
            ui.add(segments(&mut size, &SIZES).width(words))
        });
        self.extra.size_step = size as i8 - 3;
    }
    pub fn setting_switch(&self, ui: &mut Ui, label: &str, value: bool) -> bool {
        self.switch_note(ui, label, "", value)
    }
    pub fn switch_note(&self, ui: &mut Ui, label: &str, note: &str, mut value: bool) -> bool {
        let a = self.setting_note(ui, label, note, 56.);
        ui.in_rect(label, sub(a, a.width() - 56., 5., 56., 28.), |ui| {
            ui.add(Toggle::new(&mut value).name(label).tint(accent_color()).scale(0.86))
        })
        .changed()
    }
}

/// The room between two songs of a mixed playlist.
const SEAM: f32 = 28.;

/// How a song goes over to the next one, on a line from cover to cover.
fn draw_seam(ui: &mut Ui, song: Rect, seam: Seam) {
    let name = match seam {
        Seam::Auto => tr("Auto transition"),
        Seam::Custom => tr("Custom transition"),
        Seam::Cut => tr("No transition"),
    };
    let c = if seam == Seam::Custom { text_color().fade(0.86) } else { muted_color() };
    let line = rect(song.left() + 65.25, song.bottom() - 7., 1.5, 7. + SEAM + 2. + 7.);
    ui.painter().fill(line, 0.75, sky().fade(0.22));
    let w = ui.ctx.measure(name, 12.5, Weight::Semibold).x.ceil();
    let chip = rect(song.left() + 44., song.bottom() + 4., w + 38., 22.);
    if !chip.intersects(&ui.clip) {
        return;
    }
    let mut p = ui.painter();
    p.fill(chip, wing(8.), petrol());
    p.fill(chip, wing(8.), sky().fade(if seam == Seam::Custom { 0.17 } else { 0.09 }));
    p.icon(vec2(chip.left() + 15., chip.center().y), 14., Icon::Wave, c);
    text(ui, sub(chip, 28., 0., w + 4., 22.), name, 12.5, Weight::Semibold, c);
}

/// Whether a mixed playlist is played as Spotify has it. In another order, or
/// without the blocked artists, its songs just follow each other.
fn stays_mixed(sort: PlaylistSortSetting, tracks: &[Track], blocked: &[String]) -> bool {
    sort == PlaylistSortSetting::default()
        && (blocked.is_empty() || !tracks.iter().any(|t| t.artists.iter().any(|a| blocked.contains(&a.uri))))
}

#[test]
fn transitions_show_only_where_they_are_heard() {
    let song = |artist: &str| Track {
        artists: vec![ArtistRef { uri: artist.into(), ..Default::default() }],
        ..Default::default()
    };
    let (list, own) = ([song("a"), song("b")], PlaylistSortSetting::default());
    assert!(stays_mixed(own, &list, &[]) && stays_mixed(own, &list, &["c".into()]));
    assert!(!stays_mixed(own, &list, &["b".into()]), "it is sent without that song");
    assert!(!stays_mixed(PlaylistSortSetting::new(PlaylistSort::Title), &list, &[]));
}

/// How wide the lists, sliders and choices of Settings can be.
const CONTROL: f32 = 266.;

/// A heading with more room above than below, so it belongs to what follows.
fn section(ui: &mut Ui, s: &str) {
    ui.space(14.);
    heading(ui, s);
}

fn shortcuts(ui: &mut Ui) {
    let items = [
        (tr("Space"), tr("Play / pause")),
        ("Ctrl + ← / →", tr("Previous / next")),
        (tr("Ctrl + F"), tr("Find in this list")),
        ("Ctrl + K", tr("Search")),
        ("L", tr("Lyrics")),
        ("Q", tr("Queue")),
        (tr("F11"), tr("Full screen")),
        (tr("Esc"), tr("Close")),
    ];
    let columns = (ui.available_width() / 220.).floor().clamp(1., 4.) as usize;
    for group in items.chunks(columns) {
        let line = row(ui, 28.);
        let width = line.width() / columns as f32;
        for (i, &(key, label)) in group.iter().enumerate() {
            let x = i as f32 * width;
            let w = (ui.ctx.measure(key, 13., Weight::Semibold).x + 16.).max(28.);
            let cap = sub(line, x, 1., w, 26.);
            ui.painter().fill(cap, wing(7.), sky().fade(0.09));
            center(ui, cap, key, 13., Weight::Semibold, text_color());
            let desc = sub(line, x + w + 9., 0., width - w - 14., 28.);
            text(ui, desc, label, 14., Weight::Regular, MUTED);
        }
    }
}

//! The listener: the menu of their photo, and what only their own page shows.
use super::*;
use menus::Menu;
use rust_glass::context::HostCommand;

const WIDTH: f32 = 304.;
const PAD: f32 = 12.;
const HEAD: f32 = 66.;
const FACES: f32 = 100.;
const LINE: f32 = 40.;
const REST: f32 = 11.;
/// How many songs of the month show before asking for the rest.
const FIRST: usize = 5;

const ACCOUNT: &str = "https://www.spotify.com/account/";
const HELP: &str = "https://support.spotify.com/";

/// Places side by side for the first of a list, each a little smaller than the
/// one before: where it starts and how wide it is.
fn falling(width: f32, gap: f32, count: usize, most: f32) -> Vec<(f32, f32)> {
    let n = count as f32;
    // Few of them do not shrink as far.
    let step = 0.4 / (n - 1.).max(4.);
    let total = n - step * n * (n - 1.) * 0.5;
    let first = ((width - gap * (n - 1.)) / total.max(1.)).clamp(0., most);
    let mut x = 0.;
    (0..count)
        .map(|i| {
            let size = first * (1. - step * i as f32);
            let place = (x, size);
            x += size + gap;
            place
        })
        .collect()
}

#[derive(Clone, Copy)]
enum Pick {
    Page,
    Recents,
    Account,
    Help,
    Settings,
    Leave,
}

fn line(ui: &mut Ui, label: &str, i: Icon, web: bool) -> bool {
    let b = row(ui, LINE);
    let (r, h) = hit(ui, ("me-line", label), b, label);
    let a = b.shrink(press(ui, &r) * 1.5);
    ui.painter().fill(a, wing(13.), Color::white(0.10 * h));
    let color = muted_color().lerp(WHITE, h);
    ui.painter().icon(vec2(a.left() + 21., a.center().y), 18., i, color);
    text(ui, sub(a, 44., 0., a.width() - 76., LINE), label, 14.5, Weight::Medium, text_color());
    if web {
        ui.painter().icon(vec2(a.right() - 20., a.center().y), 14., Icon::Outside, faint_color());
    }
    r.clicked()
}

impl Desk {
    /// The address of the listener's own page.
    pub fn my_uri(&self) -> Option<String> {
        match self.pages.get(&Route::Profile).map(AsRef::as_ref) {
            Some(Page::Profile(user)) if !user.uri.is_empty() => Some(user.uri.clone()),
            _ if !self.jobs.user.is_empty() => Some(format!("spotify:user:{}", self.jobs.user)),
            _ => None,
        }
    }
    fn my_page(&self) -> bool {
        matches!(&self.route, Route::User(u) if self.my_uri().as_ref() == Some(u))
    }
    /// The photo in the bar at the top.
    pub fn me_button(&mut self, ui: &mut Ui, b: Rect) {
        self.v.me = b;
        let (r, t) = hit(ui, "me", b, tr("Your profile and settings"));
        let t = t.max(ui.ctx.animate_bool(r.id.with("on"), self.v.me_open, Tuning::SMOOTH));
        ui.painter().stroke(b.expand(2.), Corner::Capsule, 1., Color::white(0.3 + t * 0.6));
        match self.pages.get(&Route::Profile).cloned().as_deref() {
            Some(Page::Profile(user)) => self.cover(ui, b, &user.avatar, true, Icon::User),
            _ => ui.painter().icon(b.center(), 23., Icon::User, WHITE),
        }
        if r.clicked() {
            self.v.me_open = !self.v.me_open;
            if self.v.me_open {
                (self.v.news_open, self.v.friends_open) = (false, false);
                (self.v.search_history_open, self.v.menu) = (false, None);
                if self.dj.open {
                    self.dj_escape(ui.ctx);
                }
                ui.ctx.set_focus(None);
                // One that failed gets another chance.
                self.errors.remove(&Route::Month);
            }
        }
    }
    /// The month is only asked for where it is seen.
    pub fn me_tick(&mut self) {
        if self.v.me_open || self.my_page() {
            self.ensure(&Route::Month);
            self.refresh_old(&Route::Month);
        }
    }
    pub fn me_menu(&mut self, ctx: &mut Context, bottom: f32) {
        let button = self.v.me;
        let month = self.pages.get(&Route::Month).cloned();
        let artists: Option<&[Card]> = match month.as_deref() {
            Some(Page::Month(m)) => Some(&m.artists),
            // Its place is kept while it is on its way.
            _ if self.errors.contains_key(&Route::Month) => Some(&[]),
            _ => None,
        };
        let faces = if artists.is_some_and(<[Card]>::is_empty) { 0. } else { FACES };
        let wanted = 2. * PAD + HEAD + faces + 5. * LINE + 2. * REST;
        let top = button.bottom() + 10.;
        let right = (button.right() + 2.).min(ctx.screen.width() - 16.);
        let width = WIDTH.min(ctx.screen.width() - 32.);
        let area = rect(right - width, top, width, wanted.min((bottom - 12. - top).max(180.)));
        if self.v.me_open {
            let elsewhere = ctx.pressed_outside(area) && ctx.pressed_outside(button);
            let covered = self.v.expanded
                || self.v.fullscreen
                || self.v.search_history_open
                || self.v.news_open
                || self.v.friends_open
                || self.v.menu.is_some()
                || self.dj.open;
            if elsewhere || covered {
                self.v.me_open = false;
            }
        }
        let open = self.v.me_open;
        let t = ctx.animate_bool(Id::new("me-menu-open"), open, Tuning::SMOOTH);
        if t <= 0.001 {
            return;
        }
        self.cover_targets(area);
        let (mut pick, mut artist) = (None, None);
        Panel::new("me-menu", area)
            .presence(t)
            .order(Order::Popover)
            .padding(PAD)
            .corner(wing(26.))
            .show(ctx, |ui| {
                ui.opacity *= t.clamp(0., 1.);
                ui.add_enabled(open, |ui| {
                    ScrollArea::new().id("me").bar_inset(-7.).height(ui.available_height()).show(ui, |ui| {
                        ui.spacing = 0.;
                        pick = self.me_head(ui);
                        if faces > 0. {
                            artist = self.me_faces(ui, artists.unwrap_or_default());
                        }
                        let rest = |ui: &mut Ui| {
                            let a = row(ui, REST);
                            ui.painter().fill(sub(a, 6., REST * 0.5, a.width() - 12., 1.), 0., Color::white(0.09));
                        };
                        rest(ui);
                        for (label, i, web, to) in [
                            (tr("Recents"), Icon::Clock, false, Pick::Recents),
                            (tr("Settings"), Icon::Gear, false, Pick::Settings),
                            (tr("Spotify account"), Icon::User, true, Pick::Account),
                            (tr("Spotify help"), Icon::Info, true, Pick::Help),
                        ] {
                            if line(ui, label, i, web) {
                                pick = Some(to);
                            }
                        }
                        rest(ui);
                        if line(ui, tr("Sign out"), Icon::Leave, false) {
                            pick = Some(Pick::Leave);
                        }
                    });
                });
            });
        if !open {
            return;
        }
        if let Some(uri) = artist {
            self.v.me_open = false;
            self.open(ctx, &uri);
        }
        let Some(pick) = pick else {
            return;
        };
        self.v.me_open = false;
        match pick {
            Pick::Page => {
                if let Some(uri) = self.my_uri() {
                    self.go(Route::User(uri));
                }
            }
            Pick::Recents => self.go(Route::Recents(0)),
            Pick::Settings => {
                if self.route != Route::Settings {
                    self.v.next_transition = Some(Transition::SlideX(1.0));
                }
                self.go(Route::Settings)
            }
            Pick::Account => ctx.host_commands.push(HostCommand::OpenUrl(ACCOUNT.into())),
            Pick::Help => ctx.host_commands.push(HostCommand::OpenUrl(HELP.into())),
            Pick::Leave => self.popup(ctx, Menu::Logout),
        }
    }
    /// The photo and the name, which lead to the page.
    fn me_head(&mut self, ui: &mut Ui) -> Option<Pick> {
        let b = row(ui, HEAD);
        let (r, h) = hit(ui, "me-page", b, tr("View your profile"));
        let a = b.shrink(press(ui, &r) * 1.5);
        ui.painter().fill(a, wing(18.), Color::white(0.05 + 0.07 * h));
        let face = sub(a, 10., 9., 48., 48.);
        let page = self.pages.get(&Route::Profile).cloned();
        let name = match page.as_deref() {
            Some(Page::Profile(user)) => {
                self.cover(ui, face, &user.avatar, true, Icon::User);
                if user.display_name.is_empty() { user.username.as_str() } else { user.display_name.as_str() }
            }
            _ => {
                ui.painter().icon(face.center(), 24., Icon::User, WHITE);
                self.jobs.user.as_str()
            }
        };
        let w = a.width() - 70. - 34.;
        text(ui, sub(a, 70., 12., w, 22.), name, 16.5, Weight::Bold, text_color());
        text(ui, sub(a, 70., 34., w, 19.), tr("View your profile"), 13., Weight::Medium, muted_color().lerp(WHITE, h));
        ui.painter().icon(vec2(a.right() - 20., a.center().y), 15., Icon::ChevronRight, muted_color().lerp(WHITE, h));
        r.clicked().then_some(Pick::Page)
    }
    /// The artists of the month, the first the largest. Says who the pointer is on.
    fn me_faces(&mut self, ui: &mut Ui, artists: &[Card]) -> Option<String> {
        let a = row(ui, FACES);
        let mut name = tr("Your artists this month");
        let mut open = None;
        let line = sub(a, 6., 9., a.width() - 12., 20.);
        let faces = sub(a, 6., 35., a.width() - 12., 60.);
        if artists.is_empty() {
            for (x, z) in falling(faces.width(), 9., 5, 60.) {
                ui.painter().fill(sub(faces, x, 60. - z, z, z), Corner::Capsule, Color::white(0.06));
            }
        }
        let shown = artists.len().min(5);
        for (c, (x, z)) in artists.iter().zip(falling(faces.width(), 9., shown, 60.)) {
            let b = sub(faces, x, 60. - z, z, z);
            let (r, h) = hit(ui, ("me-face", &c.uri), b, &c.title);
            self.cover(ui, b.expand(1.5 * h), &c.art, true, Icon::User);
            if r.hovered {
                name = &c.title;
            }
            if r.clicked() {
                open = Some(c.uri.clone());
            }
        }
        text(ui, line, name, 13., Weight::Semibold, muted_color());
        open
    }

    /// Plays the songs of the month, the one played most first.
    /// Returns how much room it took.
    pub fn month_button(&mut self, ui: &mut Ui, uri: &str, x: f32, y: f32) -> f32 {
        let page = self.pages.get(&Route::Month).cloned();
        let Some(Page::Month(m)) = page.as_deref().filter(|p| matches!(p, Page::Month(m) if !m.songs.is_empty())) else {
            return 0.;
        };
        let on = self.playing(uri);
        let (label, i) = if on { (tr("Pause"), Icon::Pause) } else { (tr("Play your month"), Icon::Play) };
        let b = rect(x, y, pill_width(ui.ctx, label), 38.);
        if pill(ui, "play-month", b, label, Some(i), true) {
            if self.audio.is_context_active(uri) {
                self.toggle()
            } else {
                self.start(tr("Your month"), uri, &m.songs, 0)
            }
        }
        b.width() + 10.
    }
    /// What was played most this month, on the listener's own page.
    pub fn month(&mut self, ui: &mut Ui, uri: &str) {
        let (columns, gap, w) = card_columns(ui.available_width());
        let high = w * 1.3;
        let Some(page) = self.pages.get(&Route::Month).cloned() else {
            if let Some(why) = self.errors.get(&Route::Month).copied() {
                whats_new::notice(ui, Icon::Wifi, tr("Couldn’t load your month"), why);
                let (a, w) = (row(ui, 56.), pill_width(ui.ctx, tr("Try again")));
                let b = sub(a, (a.width() - w) * 0.5, 14., w, 38.);
                if pill(ui, "month-again", b, tr("Try again"), Some(Icon::Repeat), true) {
                    self.reload(Route::Month);
                }
            } else {
                // About as high as what comes, so that the rest hardly moves.
                heading(ui, tr("Your artists this month"));
                let a = row(ui, high + 59. + 63. + 60. * FIRST as f32);
                spinner(ui, vec2(a.center().x, a.top() + high * 0.5), 1.);
            }
            return;
        };
        let Page::Month(m) = page.as_ref() else {
            return;
        };
        if !m.artists.is_empty() {
            private_heading(ui, tr("Your artists this month"), true);
            let count = (columns + 1).min(m.artists.len());
            let places = falling(ui.available_width(), gap, count, high);
            let tall = places.first().map_or(0., |p| p.1);
            let a = row(ui, tall + 59.);
            let base = ui.make_id("month-artists");
            let full = ui.opacity;
            for (i, (c, (x, z))) in m.artists.iter().zip(places).enumerate() {
                let id = base.with(i);
                let (b, shown) = self.glide(ui, id, sub(a, x, tall - z, z, z + 59.));
                ui.opacity = full * shown;
                if b.intersects(&ui.clip) && ui.opacity > 0.004 {
                    self.tile(ui, id, b, z, c);
                }
            }
            ui.opacity = full;
        }
        if !m.songs.is_empty() {
            private_heading(ui, tr("Your songs this month"), m.artists.is_empty());
            let limit = (!self.v.month_all).then_some(FIRST);
            self.tracks(ui, tr("Your month"), uri, &m.songs, None, None, limit);
            if m.songs.len() > FIRST {
                let label = if self.v.month_all { tr("Show less") } else { tr("Show all") };
                if ui.link(label).clicked() {
                    self.v.month_all = !self.v.month_all;
                }
                ui.space(6.);
            }
        }
    }
}

/// Says once that nobody else sees it.
fn private_heading(ui: &mut Ui, label: &str, says: bool) {
    let a = row(ui, 35.);
    text(ui, a, label, 22., Weight::Bold, text_color());
    if says {
        let x = ui.ctx.measure(label, 22., Weight::Bold).x + 14.;
        text(ui, sub(a, x, 4., a.width() - x, 31.), tr("Only you see this"), 13., Weight::Medium, faint_color());
    }
}

#[test]
fn each_one_is_smaller_than_the_one_before() {
    for (width, count) in [(268., 5), (1200., 8), (460., 4)] {
        let places = falling(width, 9., count, 1000.);
        assert!(places.windows(2).all(|p| p[1].1 < p[0].1 && (p[1].0 - p[0].0 - p[0].1 - 9.).abs() < 0.01));
        let (x, z) = places[count - 1];
        assert!((x + z - width).abs() < 0.1, "they fill the width: {}", x + z);
    }
    // Few of them do not grow without end, and none is no trouble.
    assert_eq!(falling(1200., 9., 1, 200.), [(0., 200.)]);
    assert!(falling(1200., 9., 0, 200.).is_empty());
}

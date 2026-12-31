//! The bell beside the profile: the latest music of the artists the listener
//! follows, and what changed in Fly Wave. A dot says that there is new music.
use super::*;

const WIDTH: f32 = 400.;
const PAD: f32 = 14.;
const ROW: f32 = 72.;
/// How often Spotify is asked while nobody opens it.
const EVERY: Duration = Duration::from_secs(3 * 60 * 60);
/// Older music is not news: it comes with an artist who was just followed.
const NEW_DAYS: i64 = 14;
/// How much of what was seen is kept.
const SEEN: usize = 200;

/// Whether something came out these days that was not seen.
fn unseen(releases: &[Release], seen: &[String], today: i64) -> bool {
    releases.iter().any(|r| {
        day_number(&r.date).is_some_and(|day| (-1..=NEW_DAYS).contains(&(today - day))) && !seen.contains(&r.card.uri)
    })
}

/// What was seen, with these first. `None` when nothing changes.
fn now_seen(releases: &[Release], seen: Option<&Vec<String>>) -> Option<Vec<String>> {
    let old = seen.map_or(&[][..], Vec::as_slice);
    if seen.is_some() && releases.iter().all(|r| old.contains(&r.card.uri)) {
        return None;
    }
    let mut all: Vec<String> = releases.iter().map(|r| r.card.uri.clone()).collect();
    let rest: Vec<_> = old.iter().filter(|u| !all.contains(u)).cloned().collect();
    all.extend(rest);
    all.truncate(SEEN);
    Some(all)
}

/// When something came out, as a listener would say it. `today` counts days
/// since 1970 on their clock. A lone year stays as it is.
fn released(date: &str, today: i64) -> String {
    let Some(day) = day_number(date) else {
        return date.to_owned();
    };
    match today - day {
        // Midnight comes earlier elsewhere.
        -1..=0 => tr("today").to_owned(),
        n @ 1..=27 => days_ago(n),
        _ => long_day(i18n::current(), day * 86_400),
    }
}

/// `Single · 2 days ago`, or what is known of it.
fn about(r: &Release, today: i64) -> String {
    match released(&r.date, today) {
        when if when.is_empty() => label(&r.kind).to_owned(),
        when => format!("{} · {when}", label(&r.kind)),
    }
}

/// Words over several lines, as high as they need.
fn lines(ui: &mut Ui, left: f32, s: &str, style: TextStyle, color: Color) -> Rect {
    let style = style.wrap(ui.available_width() - left);
    let height = ui.ctx.text.layout(s, &style).size.y;
    let a = row(ui, height + 2.);
    ui.in_rect(("lines", s), sub(a, left, 0., a.width() - left, a.height()), |ui| {
        ui.styled_text(s, style, color);
    });
    a
}

/// Something to say instead of the list.
pub fn notice(ui: &mut Ui, i: Icon, title: &str, detail: &str) {
    let a = row(ui, 84.);
    ui.painter().icon(vec2(a.center().x, a.top() + 40.), 30., i, accent_color());
    let middle = |size| TextStyle::new(size).align(TextAlign::Center);
    lines(ui, 0., title, middle(16.).weight(Weight::Semibold), text_color());
    lines(ui, 0., detail, middle(13.5), muted_color());
}

impl Desk {
    /// The bell, in the bar at the top.
    pub fn bell(&mut self, ui: &mut Ui, b: Rect) {
        self.v.bell = b;
        if icon(ui, "bell", b, Icon::Bell, tr("What’s new"), self.v.news_open) {
            if self.v.news_open {
                self.v.news_open = false;
            } else {
                if self.v.notices_dot {
                    self.v.news_tab = notices::NOTICES;
                } else if self.v.news_dot {
                    self.v.news_tab = 0;
                }
                self.open_news(ui.ctx);
            }
        }
        let id = ui.make_id("bell-dot");
        let t = ui.ctx.animate_bool(id, self.v.news_dot || self.v.notices_dot, Tuning::SMOOTH).clamp(0., 1.);
        if t > 0.01 {
            let dot = Rect::from_center_size(b.center() + vec2(7., -8.), Vec2::splat(9. * t));
            ui.painter().fill(dot, dot.width() * 0.5, accent_color());
        }
    }
    /// Asks for new music now and then, and looks whether some was not seen.
    pub fn news_tick(&mut self) {
        let age = self.v.asked_at.get(&Route::News).map(Instant::elapsed);
        // With the library there, the network is too.
        let ready = self.pages.contains_key(&Route::library()) && !self.loading.contains_key(&Route::News);
        if !cfg!(test) && ready && self.pending.is_none() && age.is_none_or(|t| t >= EVERY) {
            self.errors.remove(&Route::News);
            self.ensure(&Route::News);
            self.refresh_old(&Route::News);
        }
        let Some(page) = self.pages.get(&Route::News) else {
            return;
        };
        let known = self.v.news_page.as_ref().is_some_and(|p| Arc::ptr_eq(p, page));
        let shown = self.v.news_open && self.v.news_tab == 0;
        if known && !(shown && self.v.news_dot) {
            return;
        }
        let page = page.clone();
        let Page::News(releases) = page.as_ref() else {
            return;
        };
        // The first time all of it is from before.
        if shown || self.extra.news_seen.is_none() {
            if let Some(seen) = now_seen(releases, self.extra.news_seen.as_ref()) {
                self.extra.news_seen = Some(seen);
                self.save();
            }
        }
        let seen = self.extra.news_seen.as_deref().unwrap_or_default();
        self.v.news_dot = unseen(releases, seen, dj::local_day());
        self.v.news_page = Some(page);
    }
    fn open_news(&mut self, ctx: &mut Context) {
        self.v.search_history_open = false;
        self.v.menu = None;
        if self.dj.open {
            self.dj_escape(ctx);
        }
        ctx.set_focus(None);
        self.v.news_open = true;
        // What is there now, not a minute ago.
        self.v.notices_due.push(ctx.time);
        // One that failed gets another chance.
        for r in [Route::News, Route::Notices] {
            self.errors.remove(&r);
            self.refresh_old(&r);
        }
    }
    pub fn news_menu(&mut self, ctx: &mut Context, bottom: f32) {
        let bell = self.v.bell;
        let width = WIDTH.min(ctx.screen.width() - 32.);
        let right = (bell.right() + 92.).min(ctx.screen.width() - 16.);
        let top = bell.bottom() + 10.;
        let area = rect(right - width, top, width, (bottom - 12. - top).clamp(180., 560.));
        if self.v.news_open {
            let elsewhere = ctx.pressed_outside(area) && ctx.pressed_outside(bell);
            let covered = self.v.expanded
                || self.v.fullscreen
                || self.v.search_history_open
                || self.v.menu.is_some()
                || self.dj.open;
            if elsewhere || covered {
                self.v.news_open = false;
            }
        }
        let open = self.v.news_open;
        let t = ctx.animate_bool(Id::new("news-menu-open"), open, Tuning::SMOOTH);
        if t <= 0.001 {
            return;
        }
        if open {
            self.ensure(&Route::News);
            self.ensure(&Route::Notices);
        }
        let (mut chosen, mut told) = (None, None);
        Panel::new("news-menu", area)
            .presence(t)
            .order(Order::Popover)
            .padding(PAD)
            .corner(wing(26.))
            .show(ctx, |ui| {
                ui.opacity *= t.clamp(0., 1.);
                ui.spacing = 10.;
                let tabs = [tr("Your artists"), tr("Notifications"), "Fly Wave"];
                ui.add(segments(&mut self.v.news_tab, &tabs).width(width - 2. * PAD));
                let own = self.v.news_tab == 2;
                let notices = self.v.news_tab == notices::NOTICES;
                ScrollArea::new()
                    .id(["news-artists", "news-notices", "news-own"][self.v.news_tab.min(2)])
                    .bar_inset(-9.)
                    .height(ui.available_height())
                    .fade(4., 14.)
                    .show(ui, |ui| {
                        if own {
                            own_news(ui)
                        } else if notices {
                            told = self.notices(ui).filter(|_| open);
                        } else {
                            chosen = self.releases(ui).filter(|_| open);
                        }
                    });
            });
        if let Some(uri) = told {
            self.v.news_open = false;
            self.open(ctx, &uri);
        }
        if let Some((card, from)) = chosen {
            self.v.news_open = false;
            if let Some(route) = Route::link(&card.uri) {
                if !self.morph_open_overlay(route.clone(), card.art, false, Icon::Music, from) {
                    self.go(route);
                }
            }
        }
    }
    /// The list of releases. Returns the one that was chosen and its cover.
    fn releases(&mut self, ui: &mut Ui) -> Option<(Card, Rect)> {
        ui.spacing = 2.;
        let Some(page) = self.pages.get(&Route::News).cloned() else {
            if let Some(why) = self.errors.get(&Route::News).copied() {
                notice(ui, Icon::Wifi, tr("Couldn’t load what’s new"), why);
                let (a, w) = (row(ui, 56.), pill_width(ui.ctx, tr("Try again")));
                let b = sub(a, (a.width() - w) * 0.5, 14., w, 38.);
                if pill(ui, "news-again", b, tr("Try again"), Some(Icon::Repeat), true) {
                    self.reload(Route::News);
                }
            } else {
                let a = row(ui, 130.);
                spinner(ui, a.center(), 0.8);
            }
            return None;
        };
        let Page::News(releases) = page.as_ref() else {
            return None;
        };
        if releases.is_empty() {
            let detail = tr("Follow artists to see their new music here.");
            notice(ui, Icon::Bell, tr("Nothing new yet"), detail);
        }
        let today = dj::local_day();
        let mut chosen = None;
        for r in releases {
            let b = row(ui, ROW);
            if !b.intersects(&ui.clip) {
                continue;
            }
            let (response, hover) = hit(ui, &r.card.uri, b, &r.card.title);
            let cover = sub(b, 6., 8., 56., 56.);
            ui.painter().fill(b, wing(14.), Color::white(hover * 0.09));
            self.cover(ui, cover, &r.card.art, false, Icon::Music);
            let mut line = |y, h, s: &str, size, weight, color| {
                text(ui, sub(b, 74., y, b.width() - 84., h), s, size, weight, color)
            };
            line(8., 21., &r.card.title, 15., Weight::Semibold, text_color());
            line(29., 19., &r.card.subtitle, 13.5, Weight::Medium, muted_color());
            line(47., 18., &about(r, today), 12.5, Weight::Regular, faint_color());
            if response.clicked() {
                chosen = Some((r.card.clone(), cover));
            }
        }
        chosen
    }
}

/// The two lists that are shown once after an update, to read them again.
fn own_news(ui: &mut Ui) {
    ui.spacing = 9.;
    let version = [("version", updater::CURRENT_VERSION)];
    let parts = [
        (tf("What’s new in {version}", &version), updater::NEW, Icon::Check, accent_color()),
        (tr("Coming next").to_owned(), updater::NEXT, Icon::Clock, sky()),
    ];
    for (title, part, mark, color) in parts {
        let a = row(ui, 32.);
        text(ui, a, &title, 17., Weight::Bold, text_color());
        for line in updater::highlights(part) {
            let style = TextStyle::new(14.).weight(Weight::Medium);
            let a = lines(ui, 30., line, style, text_color());
            ui.painter().icon(vec2(a.left() + 11., a.top() + 10.), 16., mark, color);
        }
        ui.space(6.);
    }
    let ideas = tr("These are ideas without a date. They can change.");
    lines(ui, 0., ideas, TextStyle::new(13.), muted_color());
}

#[test]
fn only_new_music_puts_a_dot() {
    let today = day_number("2026-12-29").unwrap();
    let out = |uri: &str, date: &str| Release {
        card: Card { kind: EntityKind::Album, uri: uri.into(), title: String::new(), subtitle: String::new(), art: ImageSet::default(), color: None, round: false, track: None },
        kind: String::new(),
        date: date.into(),
    };
    let first = [out("a", "2026-12-28"), out("b", "2026-10-01")];
    assert!(unseen(&first, &[], today));
    let seen = now_seen(&first, None).unwrap();
    assert!(!unseen(&first, &seen, today));
    assert!(now_seen(&first, Some(&seen)).is_none(), "nothing to write");
    // Old music of an artist who was just followed, or without a day.
    assert!(!unseen(&[out("c", "2026-11-01"), out("d", "2026")], &seen, today));
    let later = [out("e", "2026-12-29"), first[0].clone()];
    assert!(unseen(&later, &seen, today));
    let seen = now_seen(&later, Some(&seen)).unwrap();
    assert_eq!(seen, ["e", "a", "b"]);
    let many: Vec<_> = (0..300).map(|n| out(&n.to_string(), "2026")).collect();
    assert_eq!(now_seen(&many, Some(&seen)).unwrap().len(), SEEN);
}

#[test]
fn a_release_says_when_it_came_out() {
    let today = day_number("2026-12-28").unwrap();
    let says = |date| released(date, today);
    assert_eq!(says("2026-12-28"), "today");
    assert_eq!(says("2026-12-29"), "today");
    assert_eq!(says("2026-12-27"), "1 day ago");
    assert_eq!(says("2026-12-14"), "2 weeks ago");
    assert_eq!(says("2026-11-30"), "November 30, 2026");
    assert_eq!(says("2027-01-15"), "January 15, 2027");
    // Without a day there is nothing to count.
    assert_eq!((says("2026"), says("")), ("2026".into(), String::new()));
}

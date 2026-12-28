//! The bell beside the profile: the latest music of the artists the listener
//! follows, and what changed in Fly Wave. Spotify is only asked when it opens.
use super::*;

const WIDTH: f32 = 400.;
const PAD: f32 = 14.;
const ROW: f32 = 72.;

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
fn notice(ui: &mut Ui, i: Icon, title: &str, detail: &str) {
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
                self.open_news(ui.ctx);
            }
        }
    }
    fn open_news(&mut self, ctx: &mut Context) {
        self.v.search_history_open = false;
        self.v.menu = None;
        if self.dj.open {
            self.dj_escape(ctx);
        }
        ctx.set_focus(None);
        self.v.news_open = true;
        // One that failed gets another chance.
        self.errors.remove(&Route::News);
        self.refresh_old(&Route::News);
    }
    pub fn news_menu(&mut self, ctx: &mut Context, bottom: f32) {
        let bell = self.v.bell;
        let width = WIDTH.min(ctx.screen.width() - 32.);
        let right = (bell.right() + 50.).min(ctx.screen.width() - 16.);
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
        }
        let mut chosen = None;
        Panel::new("news-menu", area)
            .presence(t)
            .order(Order::Popover)
            .padding(PAD)
            .corner(wing(26.))
            .show(ctx, |ui| {
                ui.opacity *= t.clamp(0., 1.);
                ui.spacing = 10.;
                let tabs = [tr("Your artists"), "Fly Wave"];
                ui.add(segments(&mut self.v.news_tab, &tabs).width(width - 2. * PAD));
                let own = self.v.news_tab == 1;
                ScrollArea::new()
                    .id(if own { "news-own" } else { "news-artists" })
                    .bar_inset(-9.)
                    .height(ui.available_height())
                    .fade(4., 14.)
                    .show(ui, |ui| {
                        if own {
                            own_news(ui)
                        } else {
                            chosen = self.releases(ui).filter(|_| open);
                        }
                    });
            });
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

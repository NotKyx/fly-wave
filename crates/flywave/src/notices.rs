//! Spotify's notices, in a tab of the bell: who joined a Blend, who follows.
use super::*;
use flywave_core::notices::{picture, Notice};

const ROW: f32 = 74.;

/// What came since the last look, the latest first.
fn fresh<'a>(before: &[Notice], now: &'a [Notice]) -> Option<&'a Notice> {
    now.iter().find(|n| n.new && !before.iter().any(|b| b.id == n.id))
}

impl Desk {
    /// Asks now and then, and sooner when the library changed: that is what
    /// happens when somebody joins a Blend. Says when something came.
    pub fn notices_tick(&mut self, ctx: &mut Context) {
        // With the library there, the network is too.
        if !cfg!(test) && self.pages.contains_key(&Route::library()) && self.pending.is_none() {
            let age = self.v.asked_at.get(&Route::Notices).map(Instant::elapsed);
            if self.errors.contains_key(&Route::Notices) && age.is_some_and(|t| t >= Duration::from_secs(300)) {
                self.errors.remove(&Route::Notices);
            }
            self.ensure(&Route::Notices);
            self.refresh_old(&Route::Notices);
            let now = ctx.time;
            if self.v.notices_due.iter().any(|at| now >= *at) && self.refresh(&Route::Notices) {
                self.v.notices_due.retain(|at| now < *at);
            }
            if let Some(next) = self.v.notices_due.iter().copied().reduce(f64::min) {
                ctx.request_repaint_after(Duration::from_secs_f64((next - now).max(0.2)));
            }
        }
        let Some(page) = self.pages.get(&Route::Notices) else {
            return;
        };
        let known = self.v.notices_page.as_ref().is_some_and(|p| Arc::ptr_eq(p, page));
        let shown = self.v.news_open && self.v.news_tab == NOTICES;
        if known && !(shown && self.v.notices_dot) {
            return;
        }
        let page = page.clone();
        let Page::Notices(now) = page.as_ref() else {
            return;
        };
        let new = now.all.iter().any(|n| n.new && !self.v.notices_seen.contains(&n.id));
        // At the start the dot is enough: they may be from days ago.
        if let Some(Page::Notices(before)) = self.v.notices_page.as_deref().filter(|_| !known && !shown) {
            if let Some(n) = fresh(&before.all, &now.all) {
                ctx.toast(Some(Icon::Bell), &n.title);
            }
        }
        if shown && new {
            self.v.notices_seen.extend(now.all.iter().map(|n| n.id.clone()));
            if let Some(cursor) = &now.cursor {
                self.jobs.notices_seen(cursor.clone());
            }
        }
        self.v.notices_dot = new && !shown;
        self.v.notices_page = Some(page);
    }
    /// The list. Returns the address of the one that was chosen.
    pub fn notices(&mut self, ui: &mut Ui) -> Option<String> {
        ui.spacing = 2.;
        let Some(page) = self.pages.get(&Route::Notices).cloned() else {
            if let Some(why) = self.errors.get(&Route::Notices).copied() {
                whats_new::notice(ui, Icon::Wifi, tr("Couldn’t load your notifications"), why);
                let (a, w) = (row(ui, 56.), pill_width(ui.ctx, tr("Try again")));
                let b = sub(a, (a.width() - w) * 0.5, 14., w, 38.);
                if pill(ui, "notices-again", b, tr("Try again"), Some(Icon::Repeat), true) {
                    self.reload(Route::Notices);
                }
            } else {
                let a = row(ui, 130.);
                spinner(ui, a.center(), 0.8);
            }
            return None;
        };
        let Page::Notices(list) = page.as_ref() else {
            return None;
        };
        if list.all.is_empty() {
            let detail = tr("Here you see when somebody joins your Blend or follows you.");
            whats_new::notice(ui, Icon::Bell, tr("No notifications"), detail);
        }
        let now = session::now_ms();
        let mut chosen = None;
        for n in &list.all {
            let b = row(ui, ROW);
            if !b.intersects(&ui.clip) {
                continue;
            }
            let (r, h) = hit(ui, ("notice", &n.id), b, &n.title);
            ui.painter().fill(b, wing(14.), Color::white(h * 0.09));
            let art = sub(b, 6., 10., 52., 52.);
            match (&n.cover, &n.face) {
                (Some(cover), face) => {
                    self.cover(ui, art, &picture(cover), false, Icon::Music);
                    if let Some(face) = face {
                        let small = rect(art.right() - 21., art.bottom() - 21., 26., 26.);
                        ui.painter().fill(small.expand(2.), Corner::Capsule, petrol());
                        self.cover(ui, small, &picture(face), true, Icon::User);
                    }
                }
                (None, Some(face)) => self.cover(ui, art, &picture(face), true, Icon::User),
                _ => ui.painter().icon(art.center(), 26., Icon::Bell, accent_color()),
            }
            let when = n.at_ms.map(|at| format_moment((at / 1000) as i64, (now / 1000) as i64)).unwrap_or_default();
            let style = TextStyle::new(14.).weight(Weight::Medium).wrap(b.width() - 74. - 26.);
            let high = ui.ctx.text.layout(&n.title, &style).size.y.min(38.);
            let top = (ROW - high - if when.is_empty() { 0. } else { 18. }) * 0.5;
            ui.in_rect(("notice-words", &n.id), sub(b, 74., top, b.width() - 100., high), |ui| {
                ui.clip = ui.clip.intersect(b);
                ui.styled_text(&n.title, style, text_color());
            });
            text(ui, sub(b, 74., top + high, b.width() - 100., 18.), &when, 12.5, Weight::Regular, faint_color());
            if n.new {
                let dot = Rect::from_center_size(vec2(b.right() - 14., b.center().y), Vec2::splat(8.));
                ui.painter().fill(dot, Corner::Capsule, accent_color());
            }
            if r.clicked() {
                chosen = n.uri.clone();
            }
        }
        chosen
    }
}

/// Its place among the tabs of the bell.
pub const NOTICES: usize = 1;

#[test]
fn only_what_just_came_is_told() {
    let n = |id: &str, new| Notice { id: id.into(), new, ..Default::default() };
    let before = [n("a", true), n("b", false)];
    assert!(fresh(&before, &before).is_none(), "it is told again");
    assert_eq!(fresh(&before, &[n("c", true), n("a", true)]).unwrap().id, "c");
    assert!(fresh(&before, &[n("c", false), n("a", true)]).is_none(), "seen in another app");
}

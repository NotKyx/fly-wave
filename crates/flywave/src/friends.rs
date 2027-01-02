//! What the people that the listener follows play, in a menu beside the bell.
//! Spotify is only asked while it is open.
use super::*;
use flywave_core::friends::Friend;
use menus::Menu;

const ROW: f32 = 78.;
/// With the button to listen along.
const TALL: f32 = ROW + 40.;
const HEAD: f32 = 26.;
const GAP: f32 = 6.;
const WIDTH: f32 = 400.;
const PAD: f32 = 14.;

/// Who plays can be listened along with, and the one it is done with (`along`)
/// keeps the button to stop.
fn has_button(f: &Friend, along: &str) -> bool {
    f.playing || f.uri == along
}

/// How high the menu has to be to show all of them.
fn height(all: &[Friend], along: &str) -> f32 {
    let playing = all.iter().filter(|f| f.playing).count();
    let parts = usize::from(playing > 0) + usize::from(playing < all.len());
    let more = all.iter().filter(|f| has_button(f, along)).count() as f32 * (TALL - ROW);
    2. * PAD + 40. + more + all.len() as f32 * (ROW + GAP) + parts as f32 * (HEAD + 2. * GAP + 8.)
}

/// `2 hours ago · Costa`, or only the list while it still plays.
fn whence(f: &Friend, now_ms: u64) -> String {
    let list = f.from.as_ref().map_or("", |(_, name)| name.as_str());
    if f.playing {
        return list.to_owned();
    }
    let when = format_moment((f.at_ms / 1000) as i64, (now_ms / 1000) as i64);
    if list.is_empty() { when } else { format!("{when} · {list}") }
}

/// Three bars at rest: that it sounds is said without drawing all the time.
fn bars(ui: &mut Ui, b: Rect) {
    ui.painter().fill(b, Corner::Capsule, petrol());
    ui.painter().fill(b.shrink(1.5), Corner::Capsule, accent_color());
    for (i, h) in [5., 9., 6.5].into_iter().enumerate() {
        let x = b.center().x + (i as f32 - 1.) * 3.6;
        ui.painter().fill(rect(x - 1., b.center().y - h * 0.5, 2., h), 1., petrol());
    }
}

impl Desk {
    /// The button beside the bell.
    pub fn friends_button(&mut self, ui: &mut Ui, b: Rect) {
        self.v.friends = b;
        let on = self.v.friends_open;
        if icon(ui, "friends", b, Icon::Friends, tr("Friend activity"), on || self.v.together.is_some()) {
            self.v.friends_open = !on;
            if !on {
                (self.v.news_open, self.v.search_history_open, self.v.menu) = (false, false, None);
                if self.dj.open {
                    self.dj_escape(ui.ctx);
                }
                ui.ctx.set_focus(None);
                // One that failed gets another chance.
                self.errors.remove(&Route::Friends);
            }
        }
    }
    pub fn friends_tick(&mut self) {
        if self.v.friends_open {
            self.ensure(&Route::Friends);
            self.refresh_old(&Route::Friends);
        }
    }
    pub fn friends_menu(&mut self, ctx: &mut Context, bottom: f32) {
        let button = self.v.friends;
        let width = WIDTH.min(ctx.screen.width() - 32.);
        let right = (button.right() + 50.).min(ctx.screen.width() - 16.);
        let top = button.bottom() + 10.;
        let wanted = match self.pages.get(&Route::Friends).map(AsRef::as_ref) {
            Some(Page::Friends(all)) if !all.is_empty() => height(all, self.along()),
            _ => 250.,
        };
        let most = (bottom - 12. - top).clamp(180., 560.);
        let area = rect(right - width, top, width, wanted.clamp(180., most));
        if self.v.friends_open {
            let elsewhere = ctx.pressed_outside(area) && ctx.pressed_outside(button);
            let covered = self.v.expanded
                || self.v.fullscreen
                || self.v.search_history_open
                || self.v.news_open
                || self.v.menu.is_some()
                || self.dj.open;
            if elsewhere || covered {
                self.v.friends_open = false;
            }
        }
        let open = self.v.friends_open;
        let t = ctx.animate_bool(Id::new("friends-menu-open"), open, Tuning::SMOOTH);
        if t <= 0.001 {
            return;
        }
        self.cover_targets(area);
        Panel::new("friends-menu", area)
            .presence(t)
            .order(Order::Popover)
            .padding(PAD)
            .corner(wing(26.))
            .show(ctx, |ui| {
                ui.opacity *= t.clamp(0., 1.);
                ui.spacing = GAP;
                let a = row(ui, 34.);
                text(ui, a, tr("Friend activity"), 19., Weight::Bold, text_color());
                ui.add_enabled(open, |ui| self.friends_list(ui));
            });
    }
    fn along(&self) -> &str {
        self.v.together.as_ref().map_or("", |t| &t.uri)
    }
    fn friends_list(&mut self, ui: &mut Ui) {
        let Some(page) = self.pages.get(&Route::Friends).cloned() else {
            if let Some(why) = self.errors.get(&Route::Friends).copied() {
                whats_new::notice(ui, Icon::Wifi, tr("Couldn’t load friend activity"), why);
                let (a, w) = (row(ui, 56.), pill_width(ui.ctx, tr("Try again")));
                let b = sub(a, (a.width() - w) * 0.5, 14., w, 38.);
                if pill(ui, "friends-again", b, tr("Try again"), Some(Icon::Repeat), true) {
                    self.reload(Route::Friends);
                }
            } else {
                spinner(ui, ui.available().center(), 1.);
            }
            return;
        };
        let Page::Friends(all) = page.as_ref() else {
            return;
        };
        if all.is_empty() {
            let detail = tr("Here you see what the people you follow play, if they share it on Spotify.");
            whats_new::notice(ui, Icon::Friends, tr("Nothing to see yet"), detail);
            return;
        }
        ScrollArea::new().id("friends").bar_inset(-9.).fade(4., 14.).show(ui, |ui| {
            ui.spacing = GAP;
            let now = session::now_ms();
            for playing in [true, false] {
                let mut part = all.iter().filter(|f| f.playing == playing).peekable();
                if part.peek().is_none() {
                    continue;
                }
                let title = if playing { tr("Listening now") } else { tr("Earlier") };
                let a = row(ui, HEAD);
                text(ui, a, title, 13.5, Weight::Semibold, if playing { accent_color() } else { muted_color() });
                for f in part {
                    let b = row(ui, if has_button(f, self.along()) { TALL } else { ROW });
                    if b.intersects(&ui.clip) {
                        self.friend(ui, b, f, now);
                    }
                }
                ui.space(8.);
            }
        });
    }
    fn friend(&mut self, ui: &mut Ui, b: Rect, f: &Friend, now: u64) {
        let id = ui.make_id(("friend", &f.uri));
        self.v.right_targets.push((b, Menu::track(f.song.clone(), None)));
        let inside = ui.pointer_over(b);
        let h = ui.ctx.animate_bool(id.with("over"), inside, Tuning::SNAP).clamp(0., 1.);
        if f.playing {
            let (hue, tone, _) = f.song.color.map_or_else(accent_color, Color::hex).to_hsv();
            ui.painter().fill(b, wing(18.), Color::from_hsv(hue, tone.min(0.55), 0.30 + 0.05 * h).fade(0.8));
            ui.painter().stroke(b, wing(18.), 1., Color::white(0.10 + 0.08 * h));
        } else {
            ui.painter().fill(b, wing(18.), Color::white(0.03 + 0.06 * h));
        }
        let face = sub(b, 11., 16., 46., 46.);
        let (r, _) = hit(ui, id.with("face"), face, &f.name);
        let mut open = r.clicked().then(|| f.uri.clone());
        self.cover(ui, face, &f.photo, true, Icon::User);
        if f.playing {
            bars(ui, rect(face.right() - 15., face.bottom() - 15., 18., 18.));
        }
        let cover = sub(b, b.width() - 65., 12., 54., 54.);
        let (x, w) = (69., (cover.left() - b.left() - 69. - 10.).max(40.));
        let song = match f.song.artist_names.as_str() {
            "" => f.song.title.clone(),
            artist => format!("{} · {artist}", f.song.title),
        };
        let album = f.song.album.as_ref().map(|a| &a.uri).filter(|u| !u.is_empty());
        let list = f.from.as_ref().map(|(uri, _)| uri);
        let last = whence(f, now);
        let lines = [
            (12., 20., f.name.as_str(), 14.5, Weight::Semibold, text_color(), Some(&f.uri)),
            (32., 18., &song, 13.5, Weight::Medium, muted_color(), album.or(Some(&f.song.uri))),
            (50., 17., &last, 12.5, Weight::Regular, faint_color(), list),
        ];
        for (i, (y, high, words, size, weight, color, to)) in lines.into_iter().enumerate() {
            let wide = (ui.ctx.measure(words, size, weight).x.ceil() + 2.).min(w);
            let a = sub(b, x, y, wide, high);
            let over = match to {
                Some(to) => {
                    let (r, over) = hit(ui, id.with(("line", i)), a, words);
                    if r.clicked() {
                        open = Some(to.clone());
                    }
                    over
                }
                None => 0.,
            };
            text(ui, a, words, size, weight, color.lerp(WHITE, over));
        }
        self.cover(ui, cover, &f.song.art, false, Icon::Music);
        let on = self.current(&f.song.uri);
        let key = id.with("play");
        let opacity = ui.opacity;
        if !on && !ui.ctx.shows_focus(ui.make_id(key)) {
            ui.opacity *= h;
        }
        let button = Rect::from_center_size(cover.center(), Vec2::splat(34.));
        let clicked = play(ui, key, button, on && self.audio.is_playing(), false);
        ui.opacity = opacity;
        if clicked && on {
            self.toggle();
        } else if clicked {
            self.single(&f.song);
        }
        if has_button(f, self.along()) {
            let along = self.v.together.as_ref().filter(|t| t.uri == f.uri);
            let on = along.is_some();
            let (words, sign) = match along {
                Some(t) if t.waits() => (tr("Paused with your friend"), Icon::Pause),
                Some(_) => (tr("Stop listening along"), Icon::Close),
                None => (tr("Listen along"), Icon::Friends),
            };
            let w = pill_width(ui.ctx, words).min(b.width() - 22.);
            if pill(ui, id.with("along"), sub(b, 11., ROW - 4., w, 32.), words, Some(sign), on) {
                self.listen_along(f);
            }
        }
        if let Some(uri) = open {
            self.open(ui.ctx, &uri);
        }
    }
}

#[cfg(test)]
fn ana() -> Friend {
    Friend {
        uri: "spotify:user:ana".into(),
        name: "Ana".into(),
        photo: Default::default(),
        song: Default::default(),
        from: Some(("spotify:album:c".into(), "Costa".into())),
        at_ms: 1_000_000_000,
        playing: false,
    }
}

#[test]
fn the_menu_is_as_high_as_its_friends() {
    let now = Friend { playing: true, ..ana() };
    let one = height(&[ana()], "");
    assert_eq!(height(&[ana(), ana()], "") - one, ROW + GAP);
    assert!(height(&[now.clone(), ana()], "") > height(&[ana(), ana()], ""), "both have a title");
    assert_eq!(height(&[now], "") - one, TALL - ROW, "room for its button");
    assert_eq!(height(&[ana()], "spotify:user:ana") - one, TALL - ROW, "also while that friend pauses");
}

#[test]
fn it_says_when_and_from_where() {
    let mut f = ana();
    let now = f.at_ms + 2 * 3_600_000;
    assert_eq!(whence(&f, now), "2 hours ago · Costa");
    f.from = None;
    assert_eq!(whence(&f, now), "2 hours ago");
    // Their clock can be ahead of this one.
    assert_eq!(whence(&f, 0), "Just now");
    f.playing = true;
    assert_eq!(whence(&f, now), "");
}

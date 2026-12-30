use super::*;
use menus::Menu;
use rust_glass::widgets::scroll::{scroll_offset, set_scroll_offset};

/// Narrower windows show the sidebar folded, unless the listener opens it.
const ROOMY: f32 = 1010.;
const SIDE_LEFT: f32 = 16.;
const SIDE_LEAST: f32 = 200.;

/// How wide the open sidebar is in a window this wide.
fn side_width(window: f32, chosen: f32) -> f32 {
    // The page keeps its 480.
    let most = (window - 546.).clamp(SIDE_LEAST, 420.);
    let usual = (window * 0.184).clamp(216., 284.);
    if chosen > 0. { chosen.max(SIDE_LEAST) } else { usual }.min(most)
}
/// How wide the lyrics, the queue and the like are.
fn pane_width(window: f32, chosen: f32) -> f32 {
    if chosen > 0. {
        chosen.clamp(300., (window * 0.5).max(314.))
    } else {
        (window * 0.28).clamp(314., 460.)
    }
}
/// The same beside the page, which starts at `left` and never gets narrower
/// than in the smallest window. `None` without room for both.
fn docked_width(window: f32, left: f32, wanted: f32) -> Option<f32> {
    let most = window - left - 26. - 14. - 480.;
    (most >= 300.).then_some(wanted.min(most))
}
/// How much of the page shows with the panel this far from its place.
fn seen_width(wide: f32, beside: f32, away: f32) -> f32 {
    (beside + away).clamp(beside.min(wide), wide)
}
/// The edge of a panel, to drag. Returns where it is dragged to, and whether
/// it was let go.
fn edge(ctx: &mut Context, name: &'static str, x: f32, side: Rect, order: Order) -> (Option<f32>, bool) {
    let id = Id::new(name);
    let layer = ctx.layer(id.with("layer"), order);
    let area = rect(x - 5., side.top(), 10., side.height());
    let r = ctx.interact(id, area, ctx.screen, layer, Sense::Drag);
    let on = r.hovered || r.held;
    if on {
        ctx.cursor = rust_glass::context::Cursor::ResizeHorizontal;
    }
    let t = ctx.animate_bool(id.with("on"), on, Tuning::new(0.2, 1.0)).clamp(0., 1.);
    if t > 0.01 {
        let line = rect(x - 1., side.top() + 24., 2., (side.height() - 48.).max(0.));
        ctx.painter(layer, ctx.screen).fill(line, 1., Color::white(0.45 * t));
    }
    let moved = r.held && r.delta.x != 0.;
    (r.pointer.filter(|_| moved).map(|p| p.x), r.released)
}

impl Desk {
    /// Opens or closes what plays on the right. With room for it, it stays.
    pub fn toggle_details(&mut self) {
        let open = self.v.pane != Pane::Details;
        if self.v.docks {
            self.extra.now_panel = open;
            self.save();
        }
        self.v.pane = if open { Pane::Details } else { Pane::None };
        if open {
            (self.v.expanded, self.v.fullscreen) = (false, false);
        }
    }
    /// Whatever closes in the place of what plays gives it back.
    fn keep_panel(&mut self, docks: bool) {
        self.v.docks = docks;
        let full = self.v.expanded || self.v.fullscreen;
        // Any panel takes that place, and none covers the page. Under the
        // full view the page keeps its shape, to be there as it was.
        let wanted = self.extra.now_panel || self.v.pane != Pane::None;
        let was = std::mem::replace(&mut self.v.docked, wanted && docks);
        let lost = was && !self.v.docked;
        if self.v.pane == Pane::Details && (full || lost) {
            self.v.pane = Pane::None;
        } else if self.v.docked && !full && self.v.pane == Pane::None {
            self.v.pane = Pane::Details;
        }
        if self.v.pane != Pane::None {
            self.v.slides = self.v.docked && !full;
        }
    }
    /// Folds or opens the sidebar, in this window or in any narrow one.
    fn fold_side(&mut self, window: f32, fold: bool) {
        if window < ROOMY {
            self.extra.side_open = !fold;
        }
        if window >= ROOMY || !fold {
            self.extra.compact = fold;
        }
    }
    /// The edges of the sidebar and of the panel on the right, under the pointer.
    fn drag_side(&mut self, ctx: &mut Context, side: Rect) {
        let (to, done) = edge(ctx, "side-edge", side.right() + 7., side, Order::Bar);
        if let Some(x) = to {
            let wide = x - 7. - SIDE_LEFT;
            // Halfway to the icons it folds, as in Spotify.
            let fold = wide < SIDE_LEAST * 0.67;
            self.fold_side(ctx.screen.width(), fold);
            if !fold {
                self.extra.side_w = side_width(ctx.screen.width(), wide);
            }
            ctx.request_repaint();
        }
        if done {
            self.save();
        }
    }
    fn drag_pane(&mut self, ctx: &mut Context, area: Rect) {
        let (to, done) = edge(ctx, "pane-edge", area.left(), area, Order::Window);
        if let Some(x) = to {
            self.extra.pane_w = pane_width(ctx.screen.width(), (area.right() - x).max(1.));
            ctx.request_repaint();
        }
        if done {
            self.save();
        }
    }
    fn keys(&mut self, ctx: &mut Context) {
        if !ctx.input.keys.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
        if ctx.input.take_key(Key::F11) {
            self.v.fullscreen ^= true;
            if self.v.fullscreen {
                if self.v.pane == Pane::Lyrics {
                    self.show_mode(1, ctx.time)
                }
                self.v.pane = Pane::None;
                self.v.expanded = true;
                self.v.stage.reset = true;
                self.v.stage.jump = false;
            }
        }
        if ctx.input.take_back() {
            self.history_back();
            return;
        }
        if ctx.input.take_forward() {
            self.history_forward();
            return;
        }
        if ctx.input.take_key(Key::Escape) {
            if self.updater.visible() {
                let now = ctx.time;
                self.updater.dismiss(now);
                ctx.set_focus(None)
            } else if self.v.artist_modal.is_some() {
                if self
                    .v
                    .artist_modal
                    .as_ref()
                    .is_some_and(|m| m.closing_at.is_none())
                {
                    let now = ctx.time;
                    self.close_artist_modal(now);
                }
                ctx.set_focus(None)
            } else if ctx.popup_open(Id::new("player-more")) {
                ctx.set_popup(Id::new("player-more"), false)
            } else if self.dj.open {
                self.dj_escape(ctx);
            } else if self.v.news_open || self.v.friends_open {
                (self.v.news_open, self.v.friends_open) = (false, false)
            } else if !self.v.picked.is_empty() {
                self.v.picked.clear()
            } else if self.v.search_history_open {
                self.v.search_history_open = false;
                self.v.editing = false;
                ctx.set_focus(None)
            } else if self.v.editing {
                ctx.set_focus(None);
                self.v.editing = false;
                if self.v.finding {
                    self.v.find.clear()
                }
            } else if self.v.fullscreen {
                self.v.fullscreen = false
            } else if self.v.pane != Pane::None && !(self.v.docked && self.v.pane == Pane::Details) {
                self.v.pane = Pane::None
            } else {
                self.v.expanded = false;
                ctx.set_focus(None)
            }
            return;
        }
        if self.updater.visible() || self.dj.editing {
            return;
        }
        if self.v.artist_modal.is_some() {
            return;
        }
        let command = |ctx: &mut Context, k: Key| {
            let keys = &mut ctx.input.keys;
            let count = keys.len();
            keys.retain(|(key, m)| !(*key == k && m.command));
            keys.len() != count
        };
        let list = !self.v.expanded
            && !self.v.fullscreen
            && matches!(self.shown(&self.route).as_deref(), Some(Page::List(l)) if !l.tracks.is_empty());
        if list && command(ctx, Key::Char('f')) {
            self.v.focus_find = true
        } else if command(ctx, Key::Char('f')) || command(ctx, Key::Char('k')) {
            self.v.focus_search = true;
            self.v.expanded = false;
            if !matches!(self.route, Route::Search(_)) {
                self.go(Route::Search(String::new()))
            }
        }
        if self.v.editing {
            return;
        }
        // A button chosen with Tab is pressed with it instead.
        if !ctx.keyboard_focus() && ctx.input.take_key(Key::Space) {
            self.toggle()
        }
        if ctx.input.take_key(Key::Char('l')) {
            if self.v.expanded {
                self.show_mode(if self.v.stage.mode == 1 { 0 } else { 1 }, ctx.time)
            } else {
                self.v.pane = if self.v.pane == Pane::Lyrics {
                    Pane::None
                } else {
                    Pane::Lyrics
                }
            }
        }
        if ctx.input.take_key(Key::Char('q')) {
            self.v.pane = if self.v.pane == Pane::Queue {
                Pane::None
            } else {
                Pane::Queue
            }
        }
        if command(ctx, Key::Left) {
            self.skip(-1)
        }
        if command(ctx, Key::Right) {
            self.skip(1)
        }
        if command(ctx, Key::Up) {
            self.set_volume_active((self.audio.volume + 0.05).min(1.))
        }
        if command(ctx, Key::Down) {
            self.set_volume_active((self.audio.volume - 0.05).max(0.))
        }
        if ctx.input.take_key(Key::Char('m')) {
            self.mute()
        }
    }
    pub fn shell(&mut self, ctx: &mut Context, g: ImageId) {
        self.v.right_targets.clear();
        self.v.right_covers.clear();
        self.picking_frame(ctx);
        if self.guide(ctx, g) {
            return;
        }
        let show_news = self.news.as_ref().is_some_and(|news| {
            news.visible()
                || (matches!(self.route, Route::Home(_))
                    && self.pages.contains_key(&self.route)
                    && self.v.loading_done.is_none()
                    && !self.v.expanded
                    && !self.v.editing
                    && !self.dj.open
                    && !self.v.news_open
                    && !self.v.friends_open
                    && self.v.menu.is_none()
                    && !self.updater.visible()
                    && !ctx.any_active())
        });
        if show_news {
            ctx.set_focus(None);
        } else if self.v.menu.is_none() {
            self.keys(ctx);
        }
        self.v.editing = false;
        self.v.finding = false;
        let a = ctx.screen;
        let w = a.width();
        let h = a.height();
        let p = self.shown(&self.route);
        let color = self
            .audio
            .now_playing
            .as_ref()
            .and_then(|t| t.color.or_else(|| self.art.color(&t.art)));
        let hint = p.as_deref().and_then(Page::color);
        let wall = self
            .audio
            .now_playing
            .as_ref()
            .map(|t| &t.art)
            .filter(|a| !a.sources.is_empty())
            .or_else(|| match p.as_deref() {
                Some(Page::Home(h)) => h
                    .sections
                    .iter()
                    .flat_map(|s| &s.cards)
                    .find(|c| !c.art.sources.is_empty())
                    .map(|c| &c.art),
                Some(Page::Artist(a)) => Some(&a.art),
                Some(Page::Album(a)) => Some(&a.art),
                Some(Page::List(a)) => Some(&a.art),
                Some(Page::User(p)) if !p.image.sources.is_empty() => Some(&p.image),
                _ => None,
            });
        self.art.wallpaper(
            ctx,
            wall.filter(|_| !self.extra.plain),
            g,
            hint.or(color).unwrap_or(0x1fa39b),
        );
        let top = if self.v.fullscreen || !cfg!(windows) {
            12.
        } else {
            42.
        };
        let compact_target = self.extra.compact || w < ROOMY && !self.extra.side_open;
        let fold = ctx
            .animate_bool(Id::new("side-fold"), compact_target, Tuning::new(0.22, 1.0))
            .clamp(0., 1.);
        let wide_sw = side_width(w, self.extra.side_w);
        let sw = wide_sw + (68. - wide_sw) * fold;
        let narrow = fold > 0.5;
        let bw = (w - 32.).min(1610.);
        let bar = rect((w - bw) * 0.5, h - 108., bw, 94.);
        let settled = SIDE_LEFT + if compact_target { 68. } else { wide_sw } + 24.;
        let was = self.v.docked;
        self.keep_panel(docked_width(w, settled, 0.).is_some());
        let pane = ctx
            .animate_bool(
                Id::new("drawer"),
                self.v.pane != Pane::None,
                if self.v.slides { Tuning::new(0.36, 1.) } else { Tuning::SMOOTH },
            )
            .clamp(0., 1.);
        let pw = pane_width(w, self.extra.pane_w);
        let side = rect(SIDE_LEFT, top, sw, bar.top() - top - 14.);
        let left = side.right() + 24.;
        let pw = docked_width(w, left, pw).filter(|_| self.v.slides).unwrap_or(pw);
        let wide = w - left - 26.;
        let beside = wide - pw - 14.;
        let main = rect(left, top + 59., if self.v.docked { beside } else { wide }, h - top - 59.);
        self.v.glide.frame();
        if was != self.v.docked {
            self.v.glide.start(ctx.time, if was { beside } else { wide });
        }
        // The page ends where the panel is on its way, so nothing of it shows
        // through the glass.
        let away = if self.v.slides { pw + 30. } else { 44. };
        let seen = match self.v.slides {
            true => seen_width(wide, beside, (1. - pane) * away),
            false => main.width(),
        };
        let body = rect(left, main.top(), main.width(), main.height());
        if let Some(m) = self.v.cover_morph.clone() {
            let ready = p.is_some();
            let x = if m.at >= 0. {
                ((ctx.time - m.at).max(0.) / MORPH_DURATION).clamp(0., 1.) as f32
            } else {
                0.
            };
            let fade = if ready {
                if self.v.page_in_at > 0. {
                    ((ctx.time - self.v.page_in_at) / MORPH_DURATION).clamp(0., 1.) as f32
                } else {
                    x
                }
            } else {
                0.
            };
            if m.at >= 0. && x >= 1. && ready && fade >= 1. {
                self.v.cover_morph = None;
            }
        }
        let transition = self.v.transition;
        let reveal = matches!(transition, Transition::Reveal);
        if reveal && self.v.entered < 0. {
            self.v.entered = ctx.time;
        }
        let t = if ctx.theme.reduce_motion || !reveal {
            0.
        } else {
            (1. - ((ctx.time - self.v.entered) as f32 / SPINNER_FADE as f32).clamp(0., 1.)).powi(3)
        };
        let slide = match transition {
            Transition::Slide(_) | Transition::SlideX(_) | Transition::Morph
                if !ctx.theme.reduce_motion =>
            {
                if self.v.transition_at < 0. {
                    self.v.transition_at = ctx.time;
                }
                let morph = matches!(transition, Transition::Morph);
                let sign = match transition {
                    Transition::Slide(s) | Transition::SlideX(s) => s,
                    _ => 0.,
                };
                let x = ((ctx.time - self.v.transition_at).max(0.) as f32
                    / if morph { MORPH_DURATION as f32 } else { 0.24 })
                .clamp(0., 1.);
                let ease_out = |v: f32| {
                    let v = v.clamp(0., 1.);
                    1. - (1. - v).powi(3)
                };
                let smooth = |v: f32| {
                    let v = v.clamp(0., 1.);
                    v * v * (3. - 2. * v)
                };
                let (out, inn) = if morph {
                    (smooth(x / 0.72), ease_out(x))
                } else {
                    (ease_out(x / 0.26), ease_out((x - 0.20) / 0.80))
                };
                if x < 1. {
                    ctx.request_repaint();
                }
                Some((
                    if morph { 0. } else { sign },
                    out,
                    inn,
                    !morph && matches!(transition, Transition::SlideX(_)),
                ))
            }
            _ => None,
        };
        let (mut new_dx, mut new_dy, old_dx, old_dy, slide_a, old_a) = match slide {
            Some((sign, out, inn, true)) => (
                sign * 16. * (1. - inn),
                0.,
                -sign * 8. * out,
                0.,
                inn,
                1. - out,
            ),
            Some((sign, out, inn, false)) => (
                0.,
                sign * 12. * (1. - inn),
                0.,
                -sign * 8. * out,
                inn,
                1. - out,
            ),
            None => (0., 0., 0., 0., 1., 0.),
        };
        if matches!(transition, Transition::Morph) && slide.is_some() {
            new_dx = 19. * (1. - slide_a);
            new_dy = 0.;
        }
        let page_in = if matches!(transition, Transition::Morph) && self.v.page_in_at > 0. {
            let v = ((ctx.time - self.v.page_in_at) / MORPH_DURATION).clamp(0., 1.) as f32;
            if v < 1. {
                ctx.request_repaint();
            }
            1. - (1. - v).powi(3)
        } else {
            1.
        };
        if t > 0. {
            ctx.request_repaint()
        }
        let expand = ctx
            .animate_bool(
                Id::new("full"),
                self.v.expanded,
                Tuning::new(if self.v.expanded { 0.53 } else { 0.31 }, 1.),
            )
            .clamp(0., 1.);
        let chrome = (1. - expand * 2.15).max(0.);
        let lang_ease = if self.v.lang_at > 0. && !self.extra.reduce {
            let v = ((ctx.time - self.v.lang_at) / 0.34).clamp(0., 1.) as f32;
            if v < 1. {
                ctx.request_repaint();
            }
            Some(v * v * (3. - 2. * v))
        } else {
            None
        };
        let lang_alpha = lang_ease.unwrap_or(1.);
        let lang_slide = lang_ease.map_or(0., |e| 8. * (1. - e));
        if chrome > 0.001 {
            region(ctx, "content", body, |ui| {
                let clip = rect(body.left(), body.top(), seen, body.height()).expand(42.);
                ui.clip = clip;
                if let Some((_, _, inn, _)) = slide {
                    if old_a > 0.001 {
                        if let Some(old_route) = self.v.prev_route.clone() {
                            let old_page = self.v.prev_page.clone();
                            if old_page.is_some() || old_route == Route::Settings {
                                let base_opacity = (1. - t) * chrome;
                                ui.add_enabled(false, |ui| {
                                    ui.opacity = (base_opacity * old_a).clamp(0., 1.);
                                    self.v.rendering_old = true;
                                    self.page_view(
                                        ui,
                                        &old_route,
                                        old_page.as_deref(),
                                        body.translate(vec2(old_dx, old_dy)),
                                        body.width(),
                                    );
                                    self.v.rendering_old = false;
                                });
                            }
                        }
                    }
                    if inn >= 1. {
                        self.v.prev_page = None;
                        self.v.prev_route = None;
                    }
                }
                ui.opacity = (1. - t) * chrome * slide_a * page_in * lang_alpha;
                let route = self.route.clone();
                let area = body.translate(vec2(new_dx, new_dy + lang_slide));
                let page_scroll = self.page_view(ui, &route, p.as_deref(), area, seen);
                ui.opacity = 1.;
                self.draw_cover_morph(ui, body, p.is_some(), page_scroll);
            });
            let spinner_alpha = if let Some(done) = self.v.loading_done {
                let v = ((ctx.time - done) / SPINNER_FADE).clamp(0., 1.) as f32;
                if v >= 1. {
                    self.v.loading_done = None;
                    self.v.loading_out_from = 0.;
                    0.
                } else {
                    ctx.request_repaint();
                    self.v.loading_out_from * (1. - v * v * (3. - 2. * v))
                }
            } else if p.is_none() {
                if let Some(since) = self.v.loading_since {
                    let v = ((ctx.time - since) / SPINNER_FADE).clamp(0., 1.) as f32;
                    if v < 1. {
                        ctx.request_repaint();
                    }
                    1. - (1. - v).powi(3)
                } else {
                    0.
                }
            } else {
                0.
            };
            // Without motion there is no fading over the page that came.
            if spinner_alpha > 0.002 && (!ctx.theme.reduce_motion || p.is_none()) {
                region(ctx, "loading", body, |ui| {
                    spinner(ui, body.center(), spinner_alpha)
                })
            }
            self.cover_targets(side);
            Panel::new("sidebar", side)
                .presence(chrome)
                .padding(11.)
                .corner(wing(30.))
                .show(ctx, |ui| {
                    let opacity = ui.opacity;
                    ui.opacity = opacity * lang_alpha;
                    self.side(ui, narrow);
                    ui.opacity = opacity;
                });
            if chrome > 0.9 {
                self.drag_side(ctx, side);
            }
            self.toolbar(ctx, rect(left, top, wide, 52.), chrome);
        }
        if expand > 0.001 {
            let full = rect(16., top, w - 32., side.height());
            self.full(ctx, full, expand);
        }
        if pane > 0.001 {
            // What plays is never over the full view, so it has only one height.
            let shown = if self.v.pane == Pane::None { self.v.last_pane } else { self.v.pane };
            let up = if shown == Pane::Details { 0. } else { expand };
            let y = main.top() + (top - main.top()) * up;
            let area = rect(w - 16. - pw + (1. - pane) * away, y, pw, side.bottom() - y);
            self.cover_targets(area);
            self.drawer(ctx, area, pane);
            if pane > 0.99 && self.v.pane != Pane::None {
                self.drag_pane(ctx, area);
            }
        }
        self.search_history(ctx, bar.top());
        self.news_menu(ctx, bar.top());
        self.friends_menu(ctx, bar.top());
        self.cover_targets(bar);
        Panel::new("player", bar)
            .padding(0.)
            .corner(wing(33.))
            .show(ctx, |ui| {
                let opacity = ui.opacity;
                ui.opacity = opacity * lang_alpha;
                self.bar(ui, bar);
                ui.opacity = opacity;
            });
        self.draw_carried(ctx);
        self.player_more(ctx);
        self.dj_panel(ctx);
        self.menu(ctx);
        self.credits_modal(ctx);
        self.artist_modal(ctx);
        if show_news {
            if self.news.as_mut().is_some_and(|news| news.show(ctx)) {
                self.news = None;
                ctx.request_repaint();
            }
        } else {
            self.updater.show(ctx, self.extra.reduce);
        }
        self.dj_dismiss(ctx);
    }
    /// Looks for new versions. One may install itself only while no music plays
    /// and nobody is setting up the player.
    pub fn update_tick(&mut self, now: Option<f64>) -> updater::Tick {
        let idle = !self.audio.is_playing()
            && self.v.starting.is_none()
            && !self.v.guide.pairing()
            && !self.dj.waiting();
        self.updater.tick(now, idle, !self.extra.manual_updates)
    }
    /// What was drawn so far does not get right clicks on this panel.
    pub fn cover_targets(&mut self, panel: Rect) {
        self.v.right_covers.push((self.v.right_targets.len(), panel));
    }
    fn search_history(&mut self, ctx: &mut Context, bottom: f32) {
        let mut allowed = self.v.search_history_open
            && !self.v.expanded
            && !self.v.fullscreen
            && (self.v.pane == Pane::None || self.v.docked)
            && self.v.search_rect.width() > 1.;
        if self.v.search_history_open && !allowed {
            self.v.search_history_open = false;
        }
        let screen_w = ctx.screen.width();
        let search = self.v.search_rect;
        let items = self.history_items();
        let row_h = 64.;
        let pad = 14.;
        let pw = search.width().max(540.).min((screen_w - 32.).max(320.));
        let px = (search.center().x - pw * 0.5).clamp(16., (screen_w - 16. - pw).max(16.));
        let py = search.bottom() + 8.;
        let max_bottom = (bottom - 10.).max(py + 120.);
        let max_h = (max_bottom - py).max(150.);
        let natural = if items.is_empty() {
            pad * 2. + 28. + 6. + 48.
        } else {
            pad * 2. + 28. + 6. + items.len() as f32 * row_h + 6. + 36.
        };
        let ph = natural.min(max_h);
        let prect = rect(px, py, pw, ph);
        if allowed {
            let pointer_out = ctx
                .input
                .pointer
                .is_some_and(|p| ctx.input.pressed && !prect.contains(p) && !search.contains(p));
            let keyboard_blur =
                !self.v.editing && !ctx.input.down && !ctx.input.pressed && !ctx.input.released;
            if pointer_out || !ctx.input.focused || keyboard_blur {
                self.v.search_history_open = false;
                allowed = false;
                if pointer_out || keyboard_blur {
                    ctx.set_focus(None);
                }
            }
        }
        let open = allowed;
        let t = ctx.animate_bool(Id::new("search-history-open"), open, Tuning::SMOOTH);
        if t <= 0.001 {
            return;
        }
        let mut remove: Option<String> = None;
        let mut clear = false;
        let mut opened: Option<(RecentItem, Rect, bool, Icon)> = None;
        let loading = self.v.history_loading;
        Panel::new("search-history", prect)
            .presence(t)
            .order(Order::Window)
            .padding(pad)
            .corner(wing(26.))
            .show(ctx, |ui| {
                ui.opacity *= t;
                ui.spacing = 6.;
                let h = row(ui, 28.);
                text(ui, h, tr("Search history"), 17., Weight::Bold, WHITE);
                if items.is_empty() {
                    let a = row(ui, 48.);
                    text(
                        ui,
                        a,
                        if loading {
                            tr("Loading history…")
                        } else {
                            tr("No recent searches yet.")
                        },
                        14.,
                        Weight::Regular,
                        MUTED,
                    );
                } else {
                    let list_h = (ui.available_height() - 48.).max(30.);
                    ScrollArea::new()
                        .id("search-history-list")
                        .bar_inset(-9.)
                        .height(list_h)
                        .fade(4., 14.)
                        .show(ui, |ui| {
                            ui.spacing = 0.;
                            for (i, item) in items.iter().enumerate() {
                                let b = row(ui, row_h);
                                if !b.intersects(&ui.clip) {
                                    continue;
                                }
                                let (r, hover) = hit(
                                    ui,
                                    ("history-row", i, &item.uri),
                                    b,
                                    item_title(&item.uri, &item.title),
                                );
                                let inside = ui.pointer_over(r.rect);
                                ui.painter().fill(
                                    b,
                                    wing(14.),
                                    Color::white(if inside { 1. } else { hover } * 0.09),
                                );
                                let round = item.kind == EntityKind::Artist
                                    || item.uri.starts_with("spotify:user:")
                                    || item.uri.starts_with("spotify:author:");
                                let fallback = if item.uri.starts_with("spotify:user:") {
                                    Icon::User
                                } else if item.uri == LIKED
                                    || item.uri == COLLECTION_TRACKS_URI
                                    || item.uri == LIKED_SONGS_URI
                                {
                                    Icon::Heart
                                } else {
                                    Icon::Music
                                };
                                let art_rect = sub(b, 4., 6., 52., 52.);
                                self.cover(ui, art_rect, &item.art, round, fallback);
                                text(
                                    ui,
                                    sub(b, 66., 9., (b.width() - 112.).max(80.), 25.),
                                    item_title(&item.uri, &item.title),
                                    15.5,
                                    Weight::Semibold,
                                    WHITE,
                                );
                                text(
                                    ui,
                                    sub(b, 66., 34., (b.width() - 112.).max(80.), 21.),
                                    &subtitle(&item.subtitle),
                                    13.,
                                    Weight::Regular,
                                    MUTED,
                                );
                                let xa = ui.ctx.animate_bool(
                                    ui.make_id(("history-x", i, &item.uri)),
                                    inside && open,
                                    Tuning::SNAP,
                                );
                                if open && (inside || xa > 0.01) {
                                    let old = ui.opacity;
                                    ui.opacity *= xa.clamp(0., 1.);
                                    if icon(
                                        ui,
                                        ("history-remove", i, &item.uri),
                                        sub(b, b.width() - 44., 14., 36., 36.),
                                        Icon::Close,
                                        tr("Remove from search history"),
                                        false,
                                    ) {
                                        remove = Some(item.uri.clone());
                                    }
                                    ui.opacity = old;
                                }
                                if open && r.clicked() {
                                    opened = Some((item.clone(), art_rect, round, fallback));
                                }
                            }
                        });
                    let f = row(ui, 36.);
                    let (fr, fh) = hit(ui, "clear-search-history", f, tr("Clear search history"));
                    ui.painter().fill(f, even(12.), Color::white(fh * 0.06));
                    ui.painter().icon(
                        vec2(f.left() + 15., f.center().y),
                        16.,
                        Icon::Trash,
                        muted_color().lerp(WHITE, fh),
                    );
                    text(
                        ui,
                        sub(f, 30., 0., f.width() - 34., 36.),
                        tr("Clear search history"),
                        13.5,
                        Weight::Semibold,
                        muted_color().lerp(WHITE, fh),
                    );
                    if open && fr.clicked() {
                        clear = true;
                    }
                }
            });
        if let Some(uri) = remove {
            self.remove_history_item(&uri);
        }
        if clear {
            self.clear_history();
        }
        if let Some((item, from, round, fallback)) = opened {
            self.v.search_history_open = false;
            self.v.editing = false;
            self.v.query.clear();
            ctx.set_focus(None);
            if let Some(route) = Route::link(&item.uri) {
                if !self.morph_open_overlay(route.clone(), item.art.clone(), round, fallback, from)
                {
                    self.go(route);
                }
            } else {
                self.go(Route::Search(item.title));
            }
        }
    }

    fn toolbar(&mut self, ctx: &mut Context, a: Rect, chrome: f32) {
        let y = a.center().y;
        let x = a.left();
        Panel::new("history", rect(x, y - 21., 86., 42.))
            .presence(chrome)
            .corner(wing(21.))
            .padding(0.)
            .show(ctx, |ui| {
                for (i, ic, label, enabled) in [
                    (0, Icon::ChevronLeft, tr("Back"), !self.v.past.is_empty()),
                    (
                        1,
                        Icon::ChevronRight,
                        tr("Forward"),
                        !self.v.forward.is_empty(),
                    ),
                ] {
                    let b = rect(x + 3. + i as f32 * 40., y - 19., 38., 38.);
                    if !enabled {
                        ui.painter().icon(b.center(), 20., ic, Color::white(0.29))
                    } else if icon(ui, label, b, ic, label, false) {
                        if i == 0 {
                            self.history_back()
                        } else {
                            self.history_forward()
                        }
                    }
                }
            });
        // The buttons on the right need as much room on both sides.
        let width = (a.width() - 290.).clamp(190., 500.);
        let search = rect(a.center().x - width * 0.5, y - 21., width, 42.);
        self.v.search_rect = search;
        Panel::new("search", search)
            .presence(chrome)
            .padding(3.)
            .corner(wing(21.))
            .show(ctx, |ui| {
                let submit = ui.ctx.input.key(Key::Enter)
                    && !self.dj.editing
                    && matches!(self.route, Route::Search(_))
                    && self.v.menu.is_none();
                let r = ui.add(
                    TextEdit::new(&mut self.v.query)
                        .search()
                        .hint(if width < 365. {
                            tr("Search or paste a link")
                        } else {
                            tr("Search songs, artists, podcasts or paste a link")
                        })
                        .width(width - 6.),
                );
                if self.v.focus_search {
                    ui.ctx.set_focus(Some(r.id));
                    self.v.focus_search = false;
                    ui.ctx.request_repaint()
                }
                // The page, drawn before, may have a field of its own.
                self.v.editing |= r.focused;
                if self.v.finding {
                    self.v.search_history_open = false;
                }
                if r.focused {
                    if self.v.query.trim().is_empty() {
                        if !self.v.search_history_open {
                            self.v.search_history_open = true;
                            self.refresh_history(ui.ctx.time, false);
                        }
                    } else if r.changed {
                        self.v.search_history_open = false;
                    }
                }
                if r.changed {
                    self.v.search_at = Some(ui.ctx.time + 0.31)
                }
                if submit || self.v.search_at.is_some_and(|at| ui.ctx.time >= at) {
                    let q = self.v.query.trim().to_owned();
                    self.v.search_at = None;
                    self.v.search_history_open = false;
                    if let Some(route) = Route::link(&q) {
                        self.go(route);
                        ui.ctx.set_focus(None)
                    } else {
                        let r = Route::Search(q.clone());
                        if matches!(self.route, Route::Search(_)) {
                            self.route = r.clone();
                            self.v.transition = Transition::Reveal;
                            self.v.transition_at = -1.;
                            self.v.entered = -1.;
                            self.ensure(&r);
                        } else {
                            self.go(r)
                        }
                        if submit {
                            self.extra.remember(&q);
                            ui.ctx.set_focus(None)
                        }
                    }
                }
            });
        let b = rect(a.right() - 42., y - 21., 42., 42.);
        region(ctx, "tools", a, |ui| {
            ui.opacity = chrome;
            let (r, t) = hit(ui, "me", b, tr("Profile and settings"));
            ui.painter().stroke(
                b.expand(2.),
                Corner::Capsule,
                1.,
                Color::white(0.3 + t * 0.6),
            );
            if let Some(p) = self.pages.get(&Route::Profile).cloned() {
                if let Page::Profile(user) = p.as_ref() {
                    self.cover(ui, b, &user.avatar, true, Icon::User)
                }
            } else {
                ui.painter().icon(b.center(), 23., Icon::User, WHITE)
            }
            if r.clicked() {
                if self.route != Route::Settings {
                    self.v.next_transition = Some(Transition::SlideX(1.0));
                }
                self.go(Route::Settings)
            }
            self.friends_button(ui, rect(b.left() - 48., b.top() + 2., 38., 38.));
            self.bell(ui, rect(b.left() - 90., b.top() + 2., 38., 38.));
        });
    }
    fn side(&mut self, ui: &mut Ui, narrow: bool) {
        let a = ui.available();
        // The scroll bar lives in the padding beside the lists.
        ui.clip = ui.clip.intersect(a.expand2(vec2(9., 0.)));
        let x = a.left();
        let w = a.width();
        let y = a.top();
        if narrow {
            logo(ui, rect(x + 8., y + 10., 30., 30.))
        }
        if !narrow {
            logo(ui, rect(x + 8., y + 8., 32., 32.));
            text(
                ui,
                rect(x + 47., y + 4., (w - 83.).max(0.), 40.),
                tr("Library"),
                22.,
                Weight::Bold,
                WHITE,
            );
            let window = ui.ctx.screen.width();
            if !self.extra.compact
                && icon(
                    ui,
                    "collapse",
                    rect(a.right() - 35., y + 9., 32., 32.),
                    Icon::ChevronLeft,
                    tr("Collapse sidebar"),
                    false,
                )
            {
                self.fold_side(window, true)
            }
        } else if hit(ui, "expand-side", rect(x, y, w, 48.), tr("Expand sidebar"))
            .0
            .clicked()
        {
            self.fold_side(ui.ctx.screen.width(), false)
        }
        let links = [
            (
                Icon::Home,
                tr("Home"),
                Route::home(),
                matches!(self.route, Route::Home(_)),
            ),
            (
                Icon::Search,
                tr("Search"),
                Route::Search(String::new()),
                matches!(self.route, Route::Search(_)),
            ),
            (
                Icon::Library,
                tr("Your Library"),
                Route::library(),
                matches!(self.route, Route::Library(_)),
            ),
            (
                Icon::Heart,
                tr("Liked Songs"),
                Route::item(LIKED),
                self.route.uri() == LIKED,
            ),
            (
                Icon::Clock,
                tr("Recents"),
                Route::Recents(0),
                matches!(self.route, Route::Recents(_)),
            ),
        ];
        let step = if a.height() < 510. { 38. } else { 44. };
        let top = y + 64.;
        let active = links.iter().position(|v| v.3);
        let active_id = ui.make_id("nav-active");
        let target = if let Some(i) = active {
            let t = i as f32;
            ui.ctx.set(active_id, t);
            t
        } else {
            ui.ctx.get(active_id)
        };
        let pos = ui.ctx.animate(ui.make_id("nav"), target, Tuning::SMOOTH);
        let pill = ui
            .ctx
            .animate_bool(ui.make_id("nav-pill"), active.is_some(), Tuning::SMOOTH)
            .clamp(0., 1.);
        if pill > 0.001 {
            let b = rect(x, top + pos * step, w, step - 3.);
            let opacity = ui.opacity;
            ui.opacity *= pill;
            surface(ui, b, 16., 0.8);
            ui.painter().fill(b, wing(16.), selection(0.11));
            ui.opacity = opacity;
        }
        let links_end = top + step * links.len() as f32;
        for (i, (ic, label, route, on)) in links.into_iter().enumerate() {
            let b = rect(x, top + i as f32 * step, w, step - 3.);
            if nav(ui, b, label, ic, on, narrow) {
                self.navigate_side(route, i);
                if ic == Icon::Search {
                    self.v.focus_search = true
                }
            }
        }
        let b = rect(x, a.bottom() - 42., w, 42.);
        let settings_on = self.route == Route::Settings;
        let settings_pill = ui
            .ctx
            .animate_bool(ui.make_id("nav-settings-pill"), settings_on, Tuning::SMOOTH)
            .clamp(0., 1.);
        if settings_pill > 0.001 {
            let opacity = ui.opacity;
            ui.opacity *= settings_pill;
            surface(ui, b, 16., 0.8);
            ui.painter().fill(b, wing(16.), selection(0.11));
            ui.opacity = opacity;
        }
        if nav(ui, b, tr("Settings"), Icon::Gear, settings_on, narrow) {
            self.navigate_side(Route::Settings, 7)
        }
        let y = links_end + 14.;
        if b.top() - y < 45. {
            return;
        }
        ui.painter()
            .fill(rect(x + 7., y, w - 14., 1.), 0., Color::white(0.1));
        if !narrow {
            text(
                ui,
                rect(x + 12., y + 12., w - 54., 32.),
                tr("SAVED"),
                11.5,
                Weight::Bold,
                faint_color(),
            )
        }
        if icon(
            ui,
            "create",
            rect(a.right() - 38., y + 10., 36., 36.),
            Icon::Plus,
            tr("Create"),
            false,
        ) {
            self.popup(ui.ctx, Menu::Create)
        }
        if b.top() - y < 88. {
            return;
        }
        if let Some(p) = self.pages.get(&Route::library()).cloned() {
            if let Page::Library(lib) = p.as_ref() {
                let saved = rect(x, y + 50., w, b.top() - y - 54.);
                let mut dropped = None;
                ui.in_rect("playlists", saved, |ui| {
                    // A playlist further down is reached without letting go.
                    let held = ui.ctx.input.pointer.filter(|_| ui.ctx.drag_over::<picking::Songs>(saved));
                    let speed = held.map_or(0., |at| picking::edge_speed(saved, at.y));
                    if speed != 0. {
                        let now = scroll_offset(ui, "saved");
                        set_scroll_offset(ui, "saved", vec2(0., (now.y + speed * ui.ctx.dt).max(0.)));
                        ui.ctx.request_repaint();
                    }
                    ScrollArea::new().id("saved").bar_inset(-8.).fade(7., 20.).show(ui, |ui| {
                        ui.spacing = 2.;
                        for item in lib
                            .items
                            .iter()
                            .filter(|i| i.uri != LIKED && i.uri != LIKED_SONGS_URI)
                        {
                            let b = row(ui, 46.);
                            if !ui.clip.intersects(&b) {
                                continue;
                            }
                            let menu = Menu::library_item(item);
                            self.v.right_targets.push((b, menu.clone()));
                            let (r, h) = hit(ui, &item.uri, b, item_title(&item.uri, &item.name));
                            let on = self.route.uri() == item.uri;
                            let on = ui
                                .ctx
                                .animate_bool(r.id.with("on"), on, Tuning::SMOOTH)
                                .clamp(0., 1.);
                            ui.painter().fill(
                                b,
                                wing(13.),
                                Color::white(0.14 * on + h * 0.08 * (1. - on)),
                            );
                            let cover = sub(b, 6., 6., 34., 34.);
                            if item.kind == LibraryKind::Folder {
                                ui.painter()
                                    .icon(cover.center(), 24., Icon::Folder, accent_color())
                            } else {
                                self.cover(
                                    ui,
                                    cover,
                                    &item.art,
                                    item.kind == LibraryKind::Artist,
                                    Icon::Music,
                                )
                            }
                            if !narrow {
                                text(
                                    ui,
                                    sub(b, 50., 0., w - 59., 46.),
                                    item_title(&item.uri, &item.name),
                                    14.,
                                    Weight::Medium,
                                    muted_color().lerp(text_color(), on),
                                )
                            }
                            if let Some(songs) = self.drop_target(ui, b, item) {
                                dropped = Some((item.uri.clone(), item.name.clone(), songs));
                            }
                            if r.clicked() {
                                let route = if item.kind == LibraryKind::YourEpisodes {
                                    Some(Route::item(&format!(
                                        "spotify:playlist:{YOUR_EPISODES_PLAYLIST_ID}"
                                    )))
                                } else {
                                    Route::link(&item.uri)
                                };
                                if let Some(route) = route {
                                    self.navigate_side(route, 6);
                                } else {
                                    self.open(ui.ctx, &item.uri)
                                }
                            }
                            if r.secondary_clicked {
                                let menu = Menu::library_item(item);
                                self.popup(ui.ctx, menu)
                            }
                        }
                    })
                });
                if let Some((uri, name, songs)) = dropped {
                    self.v.picked.clear();
                    let songs: Vec<_> = songs.0.iter().filter(|t| hosted::ours(&t.uri)).cloned().collect();
                    if !songs.is_empty() {
                        self.add_to_list(ui.ctx, uri, name, songs);
                    }
                }
            }
        }
    }
}
fn nav(ui: &mut Ui, b: Rect, label: &str, i: Icon, on: bool, narrow: bool) -> bool {
    let (r, h) = hit(ui, label, b, label);
    let on = ui
        .ctx
        .animate_bool(r.id.with("on"), on, Tuning::SMOOTH)
        .clamp(0., 1.);
    let d = press(ui, &r);
    let txt = text_color();
    let mut_c = muted_color();
    let acc = accent_color();
    let base = mut_c.lerp(txt, h);
    let c = base.lerp(txt, on);
    let hov_bg = css::active()
        .button_hover_bg
        .map(|bg| bg.fade(h * 0.6))
        .unwrap_or_else(|| sky().fade(h * 0.1));
    let mut p = ui.painter();
    p.fill(b.shrink(d * 2.), wing(15.), hov_bg);
    p.icon(
        vec2(b.left() + 23., b.center().y),
        21. - d * 2.,
        i,
        if i == Icon::Heart {
            PINK
        } else {
            base.lerp(acc, on)
        },
    );
    if narrow {
        if r.hovered {
            tooltip(ui.ctx, r.id, b, label)
        }
    } else {
        text(
            ui,
            sub(b, 46., 0., b.width() - 50., b.height()),
            label,
            15.5,
            Weight::Semibold,
            c,
        )
    }
    r.clicked()
}

#[test]
fn panels_take_the_width_they_are_given() {
    // As before for whoever never drags.
    for w in [1010., 1280., 1920.] {
        assert_eq!(side_width(w, 0.), (w * 0.184_f32).clamp(216., 284.));
        assert_eq!(pane_width(w, 0.), (w * 0.28_f32).clamp(314., 460.));
    }
    assert_eq!((side_width(1280., 330.), pane_width(1280., 500.)), (330., 500.));
    assert_eq!((side_width(1920., 900.), side_width(1280., 5.)), (420., SIDE_LEAST));
    // The page keeps its place in a small window, and the choice comes back.
    assert!(760. - 66. - side_width(760., 400.) >= 480.);
    assert_eq!(side_width(1280., 400.), 400.);
    assert_eq!((pane_width(760., 900.), pane_width(760., 1.)), (380., 300.));
    // Beside the panel the page is never narrower than in the smallest window.
    let page = |w: f32, side: f32, pane: f32| {
        let left = SIDE_LEFT + side_width(w, side) + 24.;
        docked_width(w, left, pane_width(w, pane)).map(|pane| w - left - 26. - pane - 14.)
    };
    // While the panel moves the page never goes under it.
    assert_eq!((seen_width(1300., 900., 0.), seen_width(1300., 900., 430.)), (900., 1300.));
    assert_eq!(seen_width(1300., 900., 150.), 1050.);
    assert!(page(900., 0., 0.).is_none() && page(1120., 900., 0.).is_none(), "no room");
    for w in [1200., 1440., 1920.] {
        assert!(page(w, 0., 0.).is_some_and(|p| p >= 480.));
        assert!(page(w, 0., 900.).is_some_and(|p| p >= 480.));
    }
}

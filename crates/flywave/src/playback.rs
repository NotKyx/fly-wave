use super::*;
use menus::Menu;
use queue::{landed, Change, Shown};
use rust_glass::geometry::smoothstep;
use flywave_player::{UpcomingItem, UpcomingSource};
use std::hash::{Hash, Hasher};
use worker::{FPS, VH, VW};
const QUEUE_ROW: f32 = 44.;
/// How long a removed song takes to leave its place to the next, in seconds.
const QUEUE_CLOSES: f64 = 0.2;
const CANVAS_RETRY_DELAYS: [f64; 3] = [1.5, 4., 10.];
struct QueueEntry {
    snapshot: usize,
    key: String,
    item: UpcomingItem,
}
impl Hash for QueueEntry {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.key.hash(state);
    }
}
fn canvas_retry_delay(failures: u32) -> f64 {
    CANVAS_RETRY_DELAYS[(failures.saturating_sub(1) as usize).min(CANVAS_RETRY_DELAYS.len() - 1)]
}
/// The quality being heard, from the names `soloist::format_name` gives.
pub fn stream_badge(format: &str) -> Option<String> {
    if format.is_empty() {
        None
    } else if format.starts_with("FLAC") {
        Some(format!("{}   ·   {format}", tr("Lossless")))
    } else {
        Some(format.to_owned())
    }
}
/// A picture of the video. Its bytes stay in memory only until it is first
/// shown: from then on the GPU has it, and only its light is still needed.
pub enum Frame {
    Loaded(Arc<Vec<u8>>),
    Shown(ImageId, (Color, Color)),
}
#[derive(Default)]
pub struct Movie {
    pub uri: String,
    pub available: Option<bool>,
    pub info: Option<canvas::CanvasInfo>,
    pub meta_task: Option<tokio::task::JoinHandle<()>>,
    pub task: Option<tokio::task::JoinHandle<()>>,
    pub frames: Vec<Frame>,
    pub start: f64,
    pub last_visible: f64,
    pub token: u64,
    /// The listener wants this song's video and is waiting to see it.
    pub asked: bool,
    /// The pointer is on the video button: the press is likely to follow.
    pub near: bool,
    pub meta_retry_at: f64,
    pub meta_failures: u32,
    pub video_retry_at: f64,
    pub video_failures: u32,
    last: usize,
    /// When a picture was last drawn that another one follows.
    moved_at: Option<f64>,
}
impl Movie {
    /// Whether the video is on screen and moves.
    pub fn moves(&self, now: f64) -> bool {
        self.moved_at.is_some_and(|at| (0. ..0.25).contains(&(now - at)))
    }
    #[cfg(test)]
    pub fn busy(&self) -> bool {
        self.meta_task.is_some() || self.task.is_some()
    }
    pub fn clear(&mut self, ctx: &mut Context) {
        if let Some(t) = self.meta_task.take() {
            t.abort()
        }
        self.release_video(ctx);
        let token = self.token;
        *self = Self::default();
        self.token = token;
    }
    pub fn release_video(&mut self, ctx: &mut Context) {
        if let Some(t) = self.task.take() {
            t.abort()
        }
        for frame in self.frames.drain(..) {
            if let Frame::Shown(id, _) = frame {
                ctx.remove_image(id)
            }
        }
        self.last = 0;
        self.video_retry_at = 0.;
        self.video_failures = 0;
    }
    /// Whether asking for the video of this song makes sense: there is one, or
    /// nobody has looked yet, which is so while Canvas is off.
    pub fn may_exist(&self, uri: &str) -> bool {
        self.uri == uri && self.available != Some(false)
    }
    pub fn next_token(&mut self) -> u64 {
        self.token = self.token.wrapping_add(1).max(1);
        self.token
    }
    pub fn meta_due(&self, now: f64) -> bool {
        now >= self.meta_retry_at
    }
    pub fn video_due(&self, now: f64) -> bool {
        now >= self.video_retry_at
    }
    pub fn meta_loaded(&mut self, info: canvas::CanvasInfo) {
        self.info = Some(info);
        self.available = Some(true);
        self.meta_failures = 0;
        self.meta_retry_at = 0.;
    }
    pub fn meta_missing(&mut self) {
        self.info = None;
        self.available = Some(false);
        self.meta_failures = 0;
        self.meta_retry_at = 0.;
    }
    pub fn meta_failed(&mut self, now: f64) {
        self.info = None;
        self.available = None;
        self.meta_failures = self.meta_failures.saturating_add(1);
        self.meta_retry_at = now + canvas_retry_delay(self.meta_failures);
    }
    pub fn video_loaded(&mut self, now: f64, frames: Vec<Arc<Vec<u8>>>) {
        self.frames = frames.into_iter().map(Frame::Loaded).collect();
        self.available = Some(true);
        self.video_failures = 0;
        self.video_retry_at = 0.;
        self.start = now;
        self.last = 0;
    }
    pub fn video_failed(&mut self, now: f64) {
        self.frames.clear();
        self.last = 0;
        self.video_failures = self.video_failures.saturating_add(1);
        if self.video_failures >= 3 {
            self.available = Some(false);
            self.video_retry_at = f64::INFINITY;
        } else {
            self.video_retry_at = now + canvas_retry_delay(self.video_failures);
        }
    }
    pub fn light(&self) -> Option<(Color, Color)> {
        match self.frames.get(self.last)? {
            Frame::Loaded(data) => Some(Self::light_of(data)),
            Frame::Shown(_, light) => Some(*light),
        }
    }
    fn light_of(data: &[u8]) -> (Color, Color) {
        let w = VW as usize;
        let h = VH as usize;
        let sample = |ox: usize| {
            let (mut y, mut u, mut v) = (0., 0., 0.);
            for j in 0..8 {
                for i in 0..8 {
                    let row = (j * 2 + 1) * h / 16;
                    let col = ox + (i * 2 + 1) * w / 32;
                    let uv = w * h + row / 2 * w + (col & !1);
                    y += data[row * w + col] as f32;
                    u += data[uv] as f32;
                    v += data[uv + 1] as f32
                }
            }
            let (y, u, v) = (y / 64., (u / 64. - 128.) * 1.72, (v / 64. - 128.) * 1.72);
            let channel = |x: f32| x.clamp(0., 255.) as u32;
            Color::hex(
                (channel(y + 1.57 * v) << 16)
                    | (channel(y - 0.18 * u - 0.47 * v) << 8)
                    | channel(y + 1.85 * u),
            )
        };
        (sample(0), sample(w / 2))
    }
    pub fn draw(&mut self, ui: &mut Ui, a: Rect, playing: bool) {
        self.draw_in(ui, a, a, even(30.), playing)
    }
    /// The part of the video `full` that `a` lets through.
    pub fn draw_in(&mut self, ui: &mut Ui, a: Rect, full: Rect, corner: impl Into<Corner>, playing: bool) {
        if self.frames.is_empty() {
            return;
        }
        if playing {
            self.moved_at = Some(ui.ctx.time);
            let dt = (ui.ctx.time - self.start) * FPS;
            ui.ctx.request_repaint_after(Duration::from_secs_f64(
                ((1. - dt.fract()) / FPS).max(0.005),
            ))
        } else {
            self.start = ui.ctx.time - self.last as f64 / FPS
        }
        let idx = if playing {
            ((ui.ctx.time - self.start) * FPS) as usize % self.frames.len()
        } else {
            self.last
        };
        self.last = idx;
        let frame = &mut self.frames[idx];
        if let Frame::Loaded(data) = frame {
            if let Some(id) = ui.ctx.upload_nv12(None, VW, VH, data.clone()) {
                *frame = Frame::Shown(id, Self::light_of(data));
            }
        }
        if let Frame::Shown(id, _) = *frame {
            let mut p = ui.painter();
            let mask = p.add_mask(a, corner, false, Default::default());
            p.with_mask(mask, |p| p.video_nv12(full, id, VW, VH))
        }
    }
}
fn displayed_progress(position_ms: u64, duration_ms: u64, seek: Option<f32>) -> f32 {
    if let Some(seek) = seek {
        return seek.clamp(0., 1.);
    }
    // Match the normal 4 Hz playback tick so a 60 fps lyric sweep does not
    // redraw the distant progress bar and its glass every frame.
    let ms = position_ms / 250 * 250;
    (ms as f32 / duration_ms.max(1) as f32).clamp(0., 1.)
}
pub fn active_line(l: &lyrics::Lyrics, ms: u64) -> Option<usize> {
    if l.sync_type == "UNSYNCED" {
        return None;
    }
    l.lines.partition_point(|x| x.start_ms <= ms).checked_sub(1)
}
impl Desk {
    pub fn progress(&mut self, ui: &mut Ui, a: Rect) {
        // The DJ talking is not a song: there is nothing to seek in.
        if self
            .audio
            .now_playing
            .as_ref()
            .is_some_and(|t| t.narration.is_some())
        {
            self.v.seek = None;
            return;
        }
        let duration = self.audio.duration_ms.max(1);
        let mut pos = displayed_progress(self.audio.position_ms, duration, self.v.seek);
        let pad = if duration >= 3600000 { 62. } else { 46. };
        let b = sub(a, pad, 0., a.width() - 2. * pad, 32.);
        // The part already played lights up while the music moves.
        let lit = ui.ctx.animate_bool(
            ui.make_id("lit"),
            self.audio.is_playing(),
            Tuning::SMOOTH,
        );
        let r = ui.in_rect("seek", b, |ui| {
            ui.add(
                Slider::new(&mut pos, 0.0..=1.0)
                    .tracking()
                    .neon(0.35 + 0.65 * lit.clamp(0., 1.))
                    .scale(0.52)
                    .width(b.width())
                    .tint(accent_color())
                    .thumb_color(sky())
                    .track_color(sky().fade(0.2)),
            )
        });
        if r.held {
            self.v.seek = Some(pos)
        }
        if r.released || r.changed && !r.held {
            self.v.seek = None;
            if duration > 0 {
                self.seek_active((duration as f32 * pos) as u64)
            }
        }
        center(
            ui,
            sub(a, 0., 0., pad, 32.),
            &format_ms((duration as f32 * pos) as u64),
            12.,
            Weight::Medium,
            MUTED,
        );
        center(
            ui,
            sub(a, a.width() - pad, 0., pad, 32.),
            &format_ms(duration),
            12.,
            Weight::Medium,
            MUTED,
        )
    }
    fn remote_volume_locked(&self) -> bool {
        self.remote_target().is_some_and(|id| {
            self.v
                .connect
                .cluster
                .as_ref()
                .and_then(|c| c.active())
                .is_some_and(|d| d.id == id && d.disable_volume)
        })
    }
    pub fn mute(&mut self) {
        if self.remote_volume_locked() {
            return;
        }
        let volume = self.extra.toggle_mute(self.audio.volume);
        self.set_volume_active(volume);
    }
    pub fn volume(&mut self, ui: &mut Ui, a: Rect) {
        let remote = self
            .remote_target()
            .filter(|_| !self.volume_here())
            .map(str::to_owned);
        let locked = self.remote_volume_locked();
        let mut v = remote
            .as_deref()
            .and_then(|id| {
                self.v
                    .connect_volume
                    .as_ref()
                    .filter(|rv| rv.target == id)
                    .map(|rv| rv.value)
            })
            .unwrap_or(self.audio.volume);
        let (speaker, label) = if v == 0.0 {
            (Icon::VolumeX, tr("Unmute  ·  M"))
        } else if v < 0.5 {
            (Icon::VolumeLow, tr("Mute  ·  M"))
        } else {
            (Icon::Volume, tr("Mute  ·  M"))
        };
        let mute = ui.add_enabled(!locked, |ui| {
            icon(ui, "mute", sub(a, 0., 0., 34., 34.), speaker, label, false)
        });
        if mute {
            self.mute()
        }
        if a.width() <= 60. {
            return;
        }
        let b = sub(a, 36., 1., a.width() - 36., 32.);
        let changed = ui.in_rect("volume", b, |ui| {
            let mut changed = ui
                .add_enabled(!locked, |ui| {
                    ui.add(
                        Slider::new(&mut v, 0.0..=1.0)
                            .scale(0.59)
                            .width(b.width())
                            .tint(sky())
                            .thumb_color(sky())
                            .track_color(sky().fade(0.2)),
                    )
                })
                .changed();
            if !locked {
                let wheel = ui.scroll_wheel(ui.make_id("volume-wheel"), b, false, true);
                if wheel.y != 0.0 {
                    let next = (v + wheel.y / 56.0 * 0.05).clamp(0.0, 1.0);
                    if next != v {
                        v = next;
                        changed = true;
                    }
                }
            }
            changed
        });
        if changed {
            if let Some(target) = remote {
                let now = ui.ctx.time;
                if let Some(rv) = self.v.connect_volume.as_mut() {
                    if rv.target != target {
                        rv.sent = None;
                    }
                    rv.target = target.clone();
                    rv.value = v;
                    rv.changed_at = now;
                } else {
                    self.v.connect_volume = Some(RemoteVolume {
                        target,
                        value: v,
                        changed_at: now,
                        sent_at: f64::NEG_INFINITY,
                        sent: None,
                    });
                }
            } else {
                self.set_volume_active(v)
            }
        }
    }
    fn expand_player(&mut self, now: f64) {
        self.v.expanded ^= true;
        if self.v.expanded {
            self.v.stage.reset = true;
            self.v.stage.jump = false;
            if self.v.pane == Pane::Lyrics {
                self.show_mode(1, now)
            }
            self.v.pane = Pane::None;
        } else {
            self.v.fullscreen = false
        }
    }
    pub fn bar(&mut self, ui: &mut Ui, a: Rect) {
        let audio = self.audio.clone();
        let w = a.width();
        let small = w < 1120.;
        let x = a.center().x - if small { 13. } else { 0. };
        let width = (w * 0.37).clamp(267., 600.);
        let edge = x - width * 0.5;
        let cover = sub(a, 15., 15., 64., 64.);
        if let Some(t) = &audio.now_playing {
            let old = self.v.bar_old.clone();
            let sign = self.v.bar_sign;
            let ease = if old.is_some() && !self.extra.reduce {
                stage::phase(ui.ctx.time, self.v.bar_since, 0.34)
            } else {
                1.
            };
            let sliding = ease < 1. && old.is_some();
            if sliding {
                ui.ctx.request_repaint();
            }
            if sliding {
                if ease < 0.5 {
                    if let Some(old) = &old {
                        let p = (ease / 0.5).clamp(0., 1.);
                        let ang = p * std::f32::consts::FRAC_PI_2;
                        let c = vec2(
                            cover.center().x - sign * cover.width() * 0.10 * ang.sin(),
                            cover.center().y,
                        );
                        let cb = Rect::from_center_size(
                            c,
                            vec2(
                                cover.width() * ang.cos().max(0.03),
                                cover.height() * (1. - 0.05 * ang.sin()),
                            ),
                        );
                        self.cover_squashed(
                            ui,
                            cb,
                            &old.art,
                            false,
                            Icon::Music,
                            1.,
                            ang.sin() * 0.4,
                        );
                    }
                } else {
                    let q = ((ease - 0.5) / 0.5).clamp(0., 1.);
                    let ang = (1. - q) * std::f32::consts::FRAC_PI_2;
                    let c = vec2(
                        cover.center().x + sign * cover.width() * 0.10 * ang.sin(),
                        cover.center().y,
                    );
                    let cb = Rect::from_center_size(
                        c,
                        vec2(
                            cover.width() * ang.cos().max(0.03),
                            cover.height() * (1. - 0.05 * ang.sin()),
                        ),
                    );
                    self.cover_squashed(ui, cb, &t.art, false, Icon::Music, 1., ang.sin() * 0.32);
                }
            } else if t.narration.is_some() {
                dj::artwork(ui, cover, &audio);
            } else {
                self.cover(ui, cover, &t.art, false, Icon::Music);
            }
            if hit(ui, "full", cover, tr("Now Playing")).0.clicked() {
                if self.v.expanded {
                    self.expand_player(ui.ctx.time)
                } else {
                    self.toggle_details()
                }
            }
            let tw = edge - a.left() - if small { 95. } else { 141. };
            let title = sub(a, 92., 17., tw, 28.);
            let ar = sub(a, 92., 45., tw, 26.);
            let mut secondary = false;
            if sliding {
                let clip = ui.clip;
                let base = ui.opacity;
                let dx_old = -sign * 26. * ease;
                let dx_new = sign * 26. * (1. - ease);
                let old_alpha = (1. - ease).clamp(0., 1.);
                let new_alpha = ease.clamp(0., 1.);
                ui.clip = clip.intersect(title);
                if let Some(old) = &old {
                    ui.opacity = base * old_alpha;
                    text(
                        ui,
                        title.translate(vec2(dx_old, 0.)),
                        &old.title,
                        16.,
                        Weight::Semibold,
                        WHITE,
                    );
                }
                ui.opacity = base * new_alpha;
                text(
                    ui,
                    title.translate(vec2(dx_new, 0.)),
                    &t.title,
                    16.,
                    Weight::Semibold,
                    WHITE,
                );
                ui.clip = clip.intersect(ar);
                if let Some(old) = &old {
                    ui.opacity = base * old_alpha;
                    text(
                        ui,
                        ar.translate(vec2(dx_old, 0.)),
                        &old.artist_names,
                        14.,
                        Weight::Regular,
                        MUTED,
                    );
                }
                ui.opacity = base * new_alpha;
                text(
                    ui,
                    ar.translate(vec2(dx_new, 0.)),
                    &t.artist_names,
                    14.,
                    Weight::Regular,
                    MUTED,
                );
                ui.opacity = base;
                ui.clip = clip;
            } else {
                let (r, h) = hit(ui, "title", title, &t.title);
                text(
                    ui,
                    title,
                    &t.title,
                    16.,
                    Weight::Semibold,
                    WHITE.lerp(ACCENT, h),
                );
                if r.clicked() {
                    self.expand_player(ui.ctx.time)
                }
                self.v
                    .right_targets
                    .push((cover.union(title).union(ar), Menu::track(t.clone(), None)));
                let mut artist_targets = Vec::new();
                let bar_artists = if t.explicit {
                    let x = ar.left() + explicit_badge(ui, sub(ar, 0., 0., 17., ar.height()));
                    rect(x, ar.top(), (ar.width() - 22.).max(0.), ar.height())
                } else {
                    ar
                };
                let artist_hit = artist_links(
                    ui,
                    ui.make_id("bar-artists"),
                    bar_artists,
                    &t.artists,
                    &t.artist_names,
                    14.,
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
                secondary = self.v.menu.is_none()
                    && !artist_menu
                    && (r.secondary_clicked
                        || ui.ctx.input.secondary_clicked
                            && ui.ctx.input.pointer.is_some_and(|p| {
                                cover.contains(p) || title.contains(p) || ar.contains(p)
                            }));
            }
            if !small
                && t.narration.is_none()
                && !is_local_uri(&t.uri)
                && icon(
                    ui,
                    "fav",
                    rect(edge - 44., a.top() + 28., 38., 38.),
                    Icon::Heart,
                    tr("Like"),
                    self.saved(&t.uri),
                )
            {
                self.like(ui.ctx, t)
            }
            if secondary && t.narration.is_none() {
                self.popup(ui.ctx, Menu::track(t.clone(), None))
            }
        } else {
            self.cover(ui, cover, &ImageSet::default(), false, Icon::Heart);
            let tw = edge - a.left() - 94.;
            text(
                ui,
                sub(a, 92., 17., tw, 28.),
                tr("Nothing playing"),
                16.,
                Weight::Semibold,
                WHITE,
            );
            text(
                ui,
                sub(a, 92., 45., tw, 26.),
                tr("Choose what you want to hear"),
                14.,
                Weight::Regular,
                MUTED,
            );
            if hit(ui, "liked", cover, tr("Liked Songs")).0.clicked() {
                self.go(Route::item(LIKED))
            }
        }
        let y = a.top() + 11.;
        if play(
            ui,
            "play",
            rect(x - 22., y, 44., 44.),
            audio.is_playing(),
            audio.audio_loading || self.v.pending_play.is_some(),
        ) {
            self.toggle()
        }
        for (dx, i, s, on) in [
            (-110., Icon::Shuffle, tr("Shuffle"), audio.shuffle),
            (-57., Icon::Backward, tr("Previous"), false),
            (57., Icon::Forward, tr("Next"), false),
            (
                110.,
                if audio.repeat == RepeatMode::Track {
                    Icon::RepeatOne
                } else {
                    Icon::Repeat
                },
                tr("Repeat"),
                audio.repeat != RepeatMode::Off,
            ),
        ] {
            if audio.context_uri == flywave_core::dj::URI
                && matches!(i, Icon::Shuffle | Icon::Repeat | Icon::RepeatOne)
            {
                if dx > 0.
                    && audio
                        .now_playing
                        .as_ref()
                        .is_some_and(|t| t.narration.is_some())
                    && icon(
                        ui,
                        "skip-dj",
                        rect(x + dx - 19., y + 3., 38., 38.),
                        Icon::Music,
                        tr("Skip speech"),
                        false,
                    )
                {
                    self.dj_skip_speech();
                }
                continue;
            }
            let b = rect(x + dx - 19., y + 3., 38., 38.);
            if i == Icon::Shuffle {
                if self.shuffle_button(ui, "shuffle", b) {
                    self.next_shuffle();
                }
                continue;
            }
            if icon(ui, s, b, i, s, on) {
                match i {
                    Icon::Backward => self.skip(-1),
                    Icon::Forward => self.skip(1),
                    _ => self.cycle_repeat_active(),
                }
            }
        }
        self.progress(ui, rect(edge, a.top() + 55., width, 32.));
        let right = a.right() - 14.;
        let start = x + width * 0.5 + 5.;
        let step = if small { 32. } else { 37. };
        let n = 3.;
        let mut xx = right - step * n;
        let vol = (xx - start - 50.).clamp(34., 193.);
        let start = xx - 6. - vol;
        self.dj_button(rect(start - 43., a.center().y - 19., 38., 38.));
        self.volume(ui, rect(start, a.top() + 30., vol, 34.));
        let items = [
            (
                Icon::Lyrics,
                tr("Lyrics"),
                self.v.pane == Pane::Lyrics || self.v.expanded && self.v.stage.mode == 1,
            ),
            (Icon::MusicQueue, tr("Queue"), self.v.pane == Pane::Queue),
        ];
        for (s, label, on) in items {
            let b = rect(xx, a.center().y - step * 0.5, step, step);
            if icon(ui, label, b, s, label, on) {
                match s {
                    Icon::Lyrics if self.v.expanded => {
                        self.show_mode(if self.v.stage.mode == 1 { 0 } else { 1 }, ui.ctx.time)
                    }
                    Icon::Lyrics => self.v.pane = if on { Pane::None } else { Pane::Lyrics },
                    _ => self.v.pane = if on { Pane::None } else { Pane::Queue },
                }
            }
            xx += step;
        }
        let b = rect(xx, a.center().y - step * 0.5, step, step);
        self.v.player_more = Some(b);
        let more = Id::new("player-more");
        let progress = rust_glass::widgets::popup::popup_progress(ui.ctx, more);
        let opacity = ui.opacity;
        ui.opacity = opacity * (1. - smoothstep(0., 0.4, progress));
        let clicked = icon(
            ui,
            "player-more",
            b,
            Icon::Ellipsis,
            tr("More options"),
            ui.ctx.popup_open(more),
        );
        ui.opacity = opacity;
        if clicked {
            self.v.search_history_open = false;
            self.v.menu = None;
            if self.dj.open {
                self.dj_escape(ui.ctx);
            }
            ui.ctx.set_popup(more, true);
        }
    }
    pub fn player_more(&mut self, ctx: &mut Context) {
        let Some(home) = self.v.player_more else {
            return;
        };
        let id = Id::new("player-more");
        let details_on = self.v.pane == Pane::Details;
        let connect_on = self.v.pane == Pane::Connect;
        let expanded_on = self.v.expanded;
        let mut action = None;
        popup(ctx, id, home, 236., |ui| {
            let row_h = 42.;
            ui.spacing = 0.;
            for (i, icon_kind, label, on) in [
                (0u8, Icon::TrackDetails, tr("Track details"), details_on),
                (1, Icon::Connect, tr("Connect"), connect_on),
                (
                    2,
                    if expanded_on {
                        Icon::ArrowsIn
                    } else {
                        Icon::ArrowsOut
                    },
                    tr("Now Playing"),
                    expanded_on,
                ),
            ] {
                let b = row(ui, row_h);
                let (r, hover) = hit(ui, ("player-more-item", i), b, label);
                ui.painter()
                    .fill(b, wing(13.), sky().fade(if on { 0.13 } else { 0.08 * hover }));
                let color = if on { ACCENT } else { text_color() };
                ui.painter().icon(
                    rect(b.left() + 14., b.center().y - 10., 20., 20.).center(),
                    20.,
                    icon_kind,
                    color,
                );
                text(
                    ui,
                    sub(b, 46., 0., b.width() - 56., row_h),
                    label,
                    14.,
                    Weight::Medium,
                    color,
                );
                if r.clicked() {
                    action = Some(i);
                }
            }
        });
        if let Some(a) = action {
            ctx.set_popup(id, false);
            match a {
                0 => self.toggle_details(),
                1 => {
                    if connect_on {
                        self.v.pane = Pane::None;
                    } else {
                        self.connect.refresh();
                        self.v.pane = Pane::Connect;
                    }
                }
                _ => self.expand_player(ctx.time),
            }
            ctx.request_repaint();
        }
    }
    fn queue_group(
        &mut self,
        ui: &mut Ui,
        id: &'static str,
        label: &str,
        entries: &mut Vec<QueueEntry>,
    ) {
        let own = id == "queue-user";
        let can = match self.queue_change() {
            Change::Everything => true,
            Change::Queued => own,
            Change::Nothing => false,
        };
        let b = row(ui, 28.);
        if own && can && quiet_button(ui, "queue-clear", b, tr("Clear queue")) {
            self.queue_remove(&entries.iter().map(|e| e.snapshot).collect::<Vec<_>>());
        }
        if b.intersects(&ui.clip) {
            text(
                ui,
                b,
                label,
                13.5,
                Weight::Semibold,
                ACCENT,
            );
        }
        if entries.is_empty() {
            return;
        }
        // The songs below a removed one close its gap, instead of jumping.
        let gone = self.v.queue_gone.clone().filter(|_| !self.extra.reduce).and_then(|(key, at)| {
            let left = 1. - ((ui.ctx.time - at) / QUEUE_CLOSES).clamp(0., 1.) as f32;
            (left > 0.).then_some((key, left.powi(3)))
        });
        if gone.is_some() {
            ui.ctx.request_repaint();
        }
        let room = if can { 32. } else { 0. };
        let (changed, responses) = ui.reorder_with_responses(id, entries, |ui, entry| {
            if let Some((_, left)) = gone.as_ref().filter(|(key, _)| *key == entry.key) {
                ui.space((QUEUE_ROW + ui.spacing) * left);
            }
            let b = row(ui, QUEUE_ROW);
            if !b.intersects(&ui.clip) {
                return;
            }
            let t = &entry.item.track;
            let hovered = ui.pointer_over(b);
            let h = ui
                .ctx
                .animate_bool(ui.make_id((id, &entry.key, "hover")), hovered, Tuning::SNAP);
            ui.painter().fill(b, wing(12.), sky().fade(0.085 * h));
            self.cover(ui, sub(b, 5., 6., 32., 32.), &t.art, false, Icon::Music);
            text(
                ui,
                sub(b, 47., 1., b.width() - 52. - room, 21.),
                &t.title,
                14.,
                Weight::Semibold,
                WHITE,
            );
            let mut artist_x = 47.;
            if self.recommended(&t.uri) {
                artist_x += smart_mark(ui, sub(b, artist_x, 21., 17., 19.));
            }
            if t.explicit {
                artist_x += explicit_badge(ui, sub(b, artist_x, 21., 17., 19.));
            }
            text(
                ui,
                sub(b, artist_x, 21., (b.width() - artist_x - 5. - room).max(10.), 19.),
                &t.artist_names,
                12.,
                Weight::Regular,
                MUTED,
            );
        });
        if changed {
            let order: Vec<_> = entries.iter().map(|e| e.snapshot).collect();
            if can {
                if let Some((song, beside, after)) = landed(&order) {
                    self.queue_move(song, beside, after);
                }
            } else {
                ui.ctx.toast(Some(Icon::Info), if self.audio.context_uri == flywave_core::dj::URI {
                    tr("The DJ chooses the order.")
                } else if self.v.parked.is_some() || self.v.starting.is_some() {
                    tr("Start the music first, then change what comes next.")
                } else {
                    tr("Queue is controlled on the active device.")
                });
            }
            return;
        }
        let still = ui.ctx.dragged_id().is_none();
        for (n, (entry, r)) in entries.iter().zip(responses.iter()).enumerate() {
            let t = &entry.item.track;
            let from = can.then(|| (menus::QUEUE.to_owned(), entry.snapshot.to_string()));
            if r.rect.intersects(&ui.clip) {
                self.v.right_targets.push((r.rect, Menu::track(t.clone(), from.clone())));
                if can && still {
                    let a = rect(r.rect.right() - 36., r.rect.bottom() - 38., 32., 32.);
                    let key = ("queue-remove", &entry.key);
                    let id = ui.make_id(key);
                    let over = ui.pointer_over(r.rect);
                    let shown = over || ui.ctx.shows_focus(id);
                    let t = ui.ctx.animate_bool(id.with("shown"), shown, Tuning::SNAP);
                    let opacity = ui.opacity;
                    ui.opacity *= t.clamp(0., 1.);
                    let out = icon(ui, key, a, Icon::Close, tr("Remove from queue"), false);
                    ui.opacity = opacity;
                    if out {
                        self.v.queue_gone = entries.get(n + 1).map(|e| (e.key.clone(), ui.ctx.time));
                        self.queue_remove(&[entry.snapshot]);
                        return;
                    }
                }
            }
            if r.clicked() {
                if self.play_upcoming_hosted(entry.snapshot) {
                    // Soloist jumped to it.
                } else if self.remote_target().is_some() {
                    ui.ctx.toast(
                        Some(Icon::Info),
                        tr("Queue is controlled on the active device."),
                    );
                }
            }
            if r.secondary_clicked {
                self.popup(ui.ctx, Menu::track(t.clone(), from))
            }
        }
    }
    /// Off, shuffle, and Smart Shuffle with a spark on it.
    pub fn shuffle_button(&mut self, ui: &mut Ui, key: &'static str, a: Rect) -> bool {
        let smart = self.smart();
        let label = tr(if smart { "Smart Shuffle" } else { "Shuffle" });
        let clicked = icon(ui, key, a, Icon::Shuffle, label, self.audio.shuffle);
        let id = ui.make_id((key, "smart"));
        let t = ui.ctx.animate_bool(id, smart, Tuning::PRESS);
        if t > 0.01 {
            let waits = self.smart_loading();
            let light = if waits && !self.extra.reduce {
                ui.ctx.request_repaint();
                0.55 + 0.35 * (ui.ctx.time * 6.).sin() as f32
            } else if waits {
                0.5
            } else {
                1.
            };
            let side = a.width().min(a.height()).min(40.);
            let at = a.center() + vec2(side * 0.36, -side * 0.3);
            ui.painter().icon(at, side * 0.34 * (0.6 + 0.4 * t), Icon::Sparkles, accent_color().fade(light * t.min(1.)));
        }
        clicked
    }
    pub fn drawer(&mut self, ctx: &mut Context, a: Rect, pane_t: f32) {
        if self.v.pane != Pane::None {
            self.v.last_pane = self.v.pane
        }
        let pane = self.v.last_pane;
        if self.v.pane_shown.0 != Some(pane) {
            // The first one comes with the panel itself.
            let change = self.v.pane_shown.0.is_some() && pane_t > 0.5;
            self.v.pane_shown = (Some(pane), if change { ctx.time } else { 0. });
        }
        let fresh = if self.extra.reduce { 1. } else { stage::phase(ctx.time, self.v.pane_shown.1, 0.3) };
        if fresh < 1. {
            ctx.request_repaint();
        }
        let slides = self.v.slides;
        Panel::new("drawer", a)
            .presence(if slides { 1. } else { pane_t })
            .order(Order::Window)
            .padding(17.)
            .corner(wing(28.))
            .show(ctx, |ui| {
                if !slides {
                    ui.clip = a.scale_from_center(0.86 + 0.14 * pane_t, 0.64 + 0.36 * pane_t);
                }
                ui.opacity *= fresh;
                let b = row(ui, 40.);
                if pane == Pane::Queue {
                    let tabs = sub(b, 0., 1., b.width() - 45., 36.);
                    ui.in_rect("queue-tabs", tabs, |ui| {
                        ui.add(
                            segments(&mut self.v.history_tab, &[tr("Queue"), tr("Recents")])
                                .width(tabs.width()),
                        )
                    });
                } else if pane == Pane::Details {
                    let audio = self.audio.clone();
                    let from = Some(audio.context_label.as_str()).filter(|l| !l.is_empty());
                    let title = sub(b, 0., 0., b.width() - 84., 40.);
                    text(ui, title, from.unwrap_or(tr("Now Playing")), 17., Weight::Bold, WHITE);
                    if !audio.context_uri.is_empty() && hit(ui, "from", title, tr("Open context")).0.clicked() {
                        self.open(ui.ctx, &audio.context_uri);
                    }
                    let big = sub(b, b.width() - 78., 2., 36., 36.);
                    if icon(ui, "expand", big, Icon::Expand, tr("Expand artwork"), false) {
                        self.expand_player(ui.ctx.time);
                    }
                } else if matches!(pane, Pane::Connect | Pane::AudioOutput) {
                    let title = match pane {
                        Pane::Connect => tr("Connect"),
                        _ => tr("Audio output"),
                    };
                    text(
                        ui,
                        sub(b, 0., 0., b.width() - 45., 40.),
                        title,
                        21.,
                        Weight::Bold,
                        WHITE,
                    );
                } else {
                    text(ui, b, tr("Lyrics"), 23., Weight::Bold, WHITE);
                    if icon(
                        ui,
                        "expand",
                        sub(b, b.width() - 80., 2., 36., 36.),
                        Icon::Expand,
                        tr("Expand lyrics"),
                        false,
                    ) {
                        self.v.pane = Pane::None;
                        self.v.expanded = true;
                        self.show_mode(1, ui.ctx.time)
                    }
                }
                if icon(
                    ui,
                    "close",
                    sub(b, b.width() - 36., 2., 36., 36.),
                    Icon::Close,
                    tr("Close"),
                    false,
                ) {
                    match self.v.pane {
                        Pane::Details => self.toggle_details(),
                        _ => self.v.pane = Pane::None,
                    }
                }
                let audio = self.audio.clone();
                if pane == Pane::Connect {
                    self.connect_pane(ui);
                    return;
                }
                if pane == Pane::AudioOutput {
                    self.devices(ui);
                    return;
                }
                if pane == Pane::Details {
                    self.companion(ui);
                    return;
                }
                if pane == Pane::Queue {
                    if self.v.history_tab == 1 {
                        self.recent_drawer(ui);
                        return;
                    }
                    if let Some(t) = &audio.now_playing {
                        let b = row(ui, 58.);
                        self.v.right_targets.push((b, Menu::track(t.clone(), None)));
                        surface(ui, b, 16., 0.3);
                        self.cover(ui, sub(b, 6., 6., 44., 44.), &t.art, false, Icon::Music);
                        text(
                            ui,
                            sub(b, 60., 6., b.width() - 66., 20.),
                            tr("NOW PLAYING"),
                            10.5,
                            Weight::Bold,
                            ACCENT,
                        );
                        text(
                            ui,
                            sub(b, 60., 25., b.width() - 66., 23.),
                            &t.title,
                            15.,
                            Weight::Semibold,
                            WHITE,
                        );
                        if self.recommended(&t.uri) {
                            smart_mark(ui, sub(b, b.width() - 28., 6., 17., 20.));
                        }
                        let current = hit(ui, "current", b, &t.title).0;
                        if current.clicked() {
                            self.v.expanded = true;
                            self.v.pane = Pane::None
                        } else if current.secondary_clicked {
                            self.popup(ui.ctx, Menu::track(t.clone(), None))
                        }
                    }
                    if audio.upcoming.is_empty() {
                        let a = row(ui, 144.);
                        center(ui, a, tr("Queue is empty"), 19., Weight::Semibold, WHITE);
                        center(
                            ui,
                            a.translate(vec2(0., 30.)),
                            tr("Add a track from its menu."),
                            14.,
                            Weight::Regular,
                            MUTED,
                        );
                        return;
                    }
                    let mut counts: HashMap<String, usize> = HashMap::new();
                    let mut entries = Vec::with_capacity(audio.upcoming.len());
                    let mut shown = Shown::default();
                    for (n, item) in audio.upcoming.iter().enumerate() {
                        if !shown.takes(matches!(item.source, UpcomingSource::UserQueue(_))) {
                            continue;
                        }
                        let count = counts.entry(item.track.uri.clone()).or_default();
                        let key = format!("{}#{}", item.track.uri, *count);
                        *count += 1;
                        entries.push(QueueEntry {
                            snapshot: n,
                            key,
                            item: item.clone(),
                        });
                    }
                    let mut user = Vec::new();
                    let mut context = Vec::new();
                    let mut autoplay = Vec::new();
                    for entry in entries {
                        match entry.item.source {
                            UpcomingSource::UserQueue(_) => user.push(entry),
                            UpcomingSource::Context(_) => context.push(entry),
                            UpcomingSource::Autoplay(_) => autoplay.push(entry),
                        }
                    }
                    ScrollArea::new().id("songs").bar_inset(-12.).fade(6., 24.).show(ui, |ui| {
                        ui.spacing = 2.;
                        if !user.is_empty() {
                            self.queue_group(
                                ui,
                                "queue-user",
                                tr("Next in queue"),
                                &mut user,
                            );
                        }
                        if !context.is_empty() {
                            self.queue_group(
                                ui,
                                "queue-context",
                                if audio.context_label.is_empty() {
                                    tr("Next up")
                                } else {
                                    audio.context_label.as_str()
                                },
                                &mut context,
                            );
                        }
                        if !autoplay.is_empty() {
                            self.queue_group(
                                ui,
                                "queue-autoplay",
                                tr("Autoplay"),
                                &mut autoplay,
                            );
                        }
                    })
                } else {
                    if let Some(song) = &audio.now_playing {
                        self.verse(ui, ui.available(), song, audio.position_ms, verse::Look::Side, false)
                    } else {
                        empty(
                            ui,
                            Icon::Mic,
                            tr("Lyrics"),
                            tr("Select a song from Spotify."),
                        )
                    }
                }
            });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lyric_boundaries() {
        let mut l = lyrics::Lyrics::default();
        l.lines = vec![
            lyrics::LyricLine {
                start_ms: 600,
                ..Default::default()
            },
            lyrics::LyricLine {
                start_ms: 1400,
                ..Default::default()
            },
        ];
        assert_eq!(active_line(&l, 501), None);
        assert_eq!(active_line(&l, 600), Some(0));
        assert_eq!(active_line(&l, 1400), Some(1));
        l.sync_type = "UNSYNCED".into();
        assert_eq!(active_line(&l, 1400), None)
    }
    #[test]
    fn progress_updates_once_per_playback_tick() {
        assert_eq!(displayed_progress(249, 1000, None), 0.);
        assert_eq!(displayed_progress(250, 1000, None), 0.25);
        assert_eq!(displayed_progress(999, 1000, None), 0.75);
        assert_eq!(displayed_progress(999, 1000, Some(0.42)), 0.42);
    }
    #[test]
    fn a_video_can_be_asked_for_until_there_is_none() {
        let mut m = Movie { uri: "a".into(), ..Default::default() };
        assert!(m.may_exist("a"), "nobody looked");
        assert!(!m.may_exist("b"));
        m.meta_failed(1.);
        assert!(m.may_exist("a"), "it can still be there");
        m.meta_loaded(canvas::CanvasInfo::default());
        assert!(m.may_exist("a"));
        m.meta_missing();
        assert!(!m.may_exist("a"));
    }
    #[test]
    fn canvas_metadata_errors_are_retried_not_cached_missing() {
        let mut m = Movie::default();
        m.meta_failed(10.);
        assert_eq!(m.available, None);
        assert!(!m.meta_due(11.4));
        assert!(m.meta_due(12.));
        m.meta_failed(12.);
        assert!(!m.meta_due(15.9));
        assert!(m.meta_due(16.));
        m.meta_loaded(canvas::CanvasInfo::default());
        assert_eq!(m.available, Some(true));
        assert!(m.info.is_some());
        assert!(m.meta_due(0.));
        m.meta_missing();
        assert_eq!(m.available, Some(false));
        assert!(m.info.is_none());
    }
    #[test]
    fn canvas_tokens_and_video_failures_keep_canvas_known() {
        let mut m = Movie::default();
        let first = m.next_token();
        let second = m.next_token();
        assert!(second > first);
        m.meta_loaded(canvas::CanvasInfo::default());
        m.video_failed(5.);
        assert_eq!(m.available, Some(true));
        assert!(!m.video_due(6.4));
        assert!(m.video_due(6.5));
        m.video_failed(7.);
        assert_eq!(m.available, Some(true));
        m.video_failed(12.);
        assert_eq!(m.available, Some(false));
        assert!(!m.video_due(100.));
        m.video_loaded(20., vec![Arc::new(vec![0; 16])]);
        assert_eq!(m.available, Some(true));
        assert_eq!(m.frames.len(), 1);
        assert!(m.video_due(20.));
    }
}

//! The drawer and the stage share the playback timeline and highlight settings.
use super::*;
use playback::active_line;
use rust_glass::widgets::scroll::{scroll_to, set_scroll_offset};
use std::rc::Rc;

/// Where the lyrics are. They move the same everywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Look {
    Big,
    Side,
    /// A few lines inside something else that scrolls and takes the clicks.
    Card,
}

fn interval(l: &lyrics::Lyrics, n: usize, duration: u64) -> u64 {
    let x = &l.lines[n];
    let next = l.lines.get(n + 1).map(|p| p.start_ms).unwrap_or(duration);
    x.end_ms
        .filter(|ms| *ms > x.start_ms)
        .unwrap_or(next)
        .min(next)
        .saturating_sub(x.start_ms)
        .max(1)
}
/// How long the filling of a line can go without being drawn again: words with
/// times of their own move fast; a whole line fills a pixel at a time.
fn sweep_step(line: &lyrics::LyricLine, length: u64, height: f32) -> u64 {
    if !line.syllables.is_empty() {
        return 16;
    }
    ((length.min(6000) as f32 * 0.9 / height.max(1.)) as u64).clamp(16, 40)
}
/// The same for the few small lines beside other things. They move less than a
/// pixel between two of these, and with a video its pictures bring them along.
/// `None` when nothing has to be asked for.
fn small_step(line: &lyrics::LyricLine, length: u64, height: f32, film: bool) -> Option<u64> {
    if !line.syllables.is_empty() {
        return Some(33);
    }
    let step = ((length.min(6000) as f32 * 0.9 / height.max(1.)) as u64).clamp(16, 66);
    (!film || step < FILM_STEP).then_some(step)
}
/// How long a picture of the video stays.
const FILM_STEP: u64 = (1000. / worker::FPS) as u64;
/// The transfer between colors always runs downwards. Without granular
/// timestamps every glyph of the phrase shares the same advancing edge.
fn fill_at(line: &lyrics::LyricLine, now: u64, length: u64) -> impl Fn(usize) -> (f32, f32) {
    let end = line.start_ms.saturating_add(length);
    let cues = &line.syllables;
    let n = cues.partition_point(|cue| cue.start_ms <= now);
    let timed = cues.last().is_some_and(|c| c.start_ms < end);
    let (start, stop, from, until) = if !timed {
        (0, usize::MAX, line.start_ms, end)
    } else if n == 0 {
        (0, usize::MAX, line.start_ms, line.start_ms)
    } else {
        let cue = &cues[n - 1];
        let next = cues.get(n);
        let limit = next.map_or(end, |s| s.start_ms);
        (
            cue.start,
            next.map_or(usize::MAX, |s| s.start),
            cue.start_ms,
            cue.end_ms.unwrap_or(limit).min(limit),
        )
    };
    let duration = until.saturating_sub(from);
    // Finish just before the next cue. Long instrumental gaps shouldn't
    // stretch a single short phrase out for many seconds.
    let fraction = if duration == 0 {
        0.
    } else {
        (now.saturating_sub(from) as f32 / (duration.min(6000) as f32 * 0.9)).min(1.)
    };
    let amount = fraction * (1. + 0.34 * fraction * (1. - fraction));
    // Both endpoints are at rest, including short syllables and seek jumps.
    let envelope = (4. * fraction * (1. - fraction)).powi(2);
    let lift = if timed { 0.095 } else { 0.048 } * envelope;
    move |byte| {
        if byte < start {
            (1., 0.)
        } else if byte >= stop {
            (0., 0.)
        } else {
            (amount, lift)
        }
    }
}

impl Desk {
    pub fn verse(&mut self, ui: &mut Ui, a: Rect, song: &Track, pos: u64, look: Look, old: bool) {
        let (big, card) = (look == Look::Big, look == Look::Card);
        let key = Route::Lyrics(song.uri.clone());
        if !old && song.uri.starts_with("spotify:track:") {
            self.ensure(&key)
        }
        let page = self.pages.get(&key).cloned();
        let Some(Page::Lyrics(l)) = page.as_deref() else {
            if old {
                return;
            }
            if self.loading.contains_key(&key) {
                spinner(ui, a.center(), 1.);
                return;
            }
            center(ui, a, tr("Lyrics unavailable"), 21., Weight::Bold, WHITE);
            if song.uri.starts_with("spotify:track:")
                && pill(
                    ui,
                    "retry",
                    Rect::from_center_size(a.center() + vec2(0., 54.), vec2(112., 36.)),
                    tr("Retry"),
                    Some(Icon::Repeat),
                    false,
                )
            {
                self.reload(key)
            }
            return;
        };
        if l.lines.is_empty() {
            center(ui, a, tr("Instrumental"), 22., Weight::Bold, MUTED);
            return;
        }
        let now = pos.saturating_add_signed(self.extra.offset as i64);
        let active = active_line(l, now);
        let width = a.width().min(1380.);
        let size = if big {
            (width * 0.045).clamp(29., 64.)
        } else {
            20.
        } * [0.85, 1., 1.16][self.extra.lyric_size.min(2)];
        let wrap = width * if big { 0.83 } else { 0.90 };
        let shift = if card { 0. } else { 30. };
        let style = TextStyle::new(size)
            .weight(Weight::Bold)
            .wrap(wrap)
            .align(if big {
                TextAlign::Center
            } else if l.is_rtl {
                TextAlign::Right
            } else {
                TextAlign::Left
            });
        let b = rect(a.center().x - width * 0.5, a.top(), width, a.height() - shift);
        let provider = l
            .provider_display_name
            .as_deref()
            .or(l.provider.as_deref())
            .unwrap_or(tr("Lyrics"));
        if !card {
            let a = rect(b.left(), b.bottom() + 4., width, 24.);
            center(ui, a, provider, 12., Weight::Medium, MUTED);
        }
        ui.in_rect(("verse", &song.uri, look), b, |ui| {
            let id = ui.make_id(("metric", wrap.to_bits(), size.to_bits(), l.lines.len()));
            let pad = size * 0.78;
            let heights: Rc<Vec<f32>> = ui.ctx.try_get(id).unwrap_or_else(|| {
                let v = Rc::new(
                    l.lines
                        .iter()
                        .map(|line| ui.layout_text(&line.words, &style).size.y.max(size) + pad)
                        .collect::<Vec<_>>(),
                );
                ui.ctx.set(id, v.clone());
                v
            });
            let lead = if l.sync_type == "UNSYNCED" {
                0.
            } else {
                (b.height() - heights[0]).max(0.) * 0.5
            };
            let tail = if l.sync_type == "UNSYNCED" {
                0.
            } else {
                (b.height() - heights.last().unwrap()).max(0.) * 0.5
            };
            let manual = ui.make_id("manual");
            if !card && ui.ctx.input.scroll.y != 0. && ui.ctx.input.pointer.is_some_and(|p| b.contains(p)) {
                ui.ctx.set(manual, ui.ctx.time + 3.)
            }
            let resume = ui.ctx.try_get::<f64>(manual).unwrap_or(0.);
            let n = active.unwrap_or(0);
            let back = !old && glide::came_back(ui.ctx, id.with("seen"));
            if back {
                ui.ctx.set(manual, 0f64);
            }
            let resume = if back { 0. } else { resume };
            let last = ui.ctx.try_get::<usize>(id.with("last")).filter(|_| !back);
            let follow = !old
                && l.sync_type != "UNSYNCED"
                && ui.ctx.time >= resume
                && (last != Some(n) || resume > 0.);
            let fade = (b.height() * 0.22).min(size * 2.7);
            let lines = |ui: &mut Ui| {
                    ui.spacing = 0.;
                    ui.space(lead);
                    for (i, line) in l.lines.iter().enumerate() {
                        let r = row(ui, heights[i]);
                        if !ui.clip.intersects(&r) {
                            continue;
                        }
                        let (pressed, h) = if old || card {
                            (false, 0.)
                        } else {
                            let (response, h) = hit(ui, i, r, &line.words);
                            (response.clicked(), h)
                        };
                        if pressed && l.sync_type != "UNSYNCED" {
                            self.seek_active(
                                line.start_ms
                                    .saturating_add_signed(-(self.extra.offset as i64)),
                            );
                            ui.ctx.set(manual, 0.01f64)
                        }
                        let on = active == Some(i);
                        if back {
                            ui.ctx.set(id.with(("focus", i)), Spring::new(f32::from(u8::from(on))));
                        }
                        let lit = ui
                            .ctx
                            .animate_bool(id.with(("focus", i)), on, Tuning::new(0.42, 0.86))
                            .clamp(0., 1.);
                        let distance = ((r.center().y - b.center().y) / b.height()).abs();
                        let text = if line.words.trim().is_empty() {
                            "•  •  •"
                        } else {
                            &line.words
                        };
                        let layout = ui.layout_text(text, &style);
                        let origin = vec2(
                            if big {
                                b.center().x
                            } else if l.is_rtl {
                                b.right() - 8.
                            } else {
                                b.left() + 6.
                            },
                            r.center().y,
                        );
                        let x = if big {
                            origin.x - layout.size.x * 0.5
                        } else if l.is_rtl {
                            origin.x - layout.size.x
                        } else {
                            origin.x
                        };
                        let at = vec2(x, r.center().y - layout.size.y * 0.5);
                        let scale = if self.extra.reduce {
                            1.
                        } else {
                            1. + lit * if big { 0.12 } else { 0.065 }
                        };
                        let sweep = on && !self.extra.no_sweep && !self.extra.reduce;
                        let shade = if l.sync_type == "UNSYNCED" {
                            WHITE
                        } else {
                            let dim = (0.43 - distance * 0.78).clamp(0.16, 0.43);
                            let tint = song
                                .color
                                .map(Color::hex)
                                .unwrap_or(ACCENT)
                                .lerp(WHITE, 0.80);
                            tint.fade(dim).lerp(WHITE, h * 0.24)
                        };
                        if sweep {
                            let length = interval(l, i, song.duration_ms);
                            ui.painter().text_scaled_fill(
                                at,
                                &layout,
                                [shade, Color::WHITE],
                                scale,
                                origin,
                                fill_at(line, now, length),
                            );
                            if !old
                                && self.audio.is_playing()
                                && now.saturating_sub(line.start_ms) < length
                            {
                                let height = layout.size.y * scale * ui.ctx.pixels_per_point;
                                let step = match card {
                                    true => small_step(line, length, height, self.movie.moves(ui.ctx.time)),
                                    false => Some(sweep_step(line, length, height)),
                                };
                                if let Some(step) = step {
                                    ui.ctx.request_repaint_after(Duration::from_millis(
                                        if self.extra.eco { step.max(33) } else { step },
                                    ))
                                }
                            }
                        } else {
                            let color = shade.lerp(WHITE, lit.max(h * 0.50));
                            ui.painter().text_scaled(at, &layout, color, scale, origin);
                        }
                    }
                    ui.space(tail);
                };
            let y = (lead + heights[..n].iter().sum::<f32>() + (heights[n] - b.height()) * 0.5).max(0.);
            if card {
                let y = if l.sync_type == "UNSYNCED" { 0. } else { y };
                if back {
                    ui.ctx.set(id.with("roll"), Spring::new(y));
                }
                let roll = ui.ctx.animate(id.with("roll"), y, Tuning::new(0.42, 1.));
                let (clip, mask) = (ui.clip, ui.mask);
                ui.clip = clip.intersect(b);
                let feather = rust_glass::paint::Feather { top: 26., bottom: 26., ..Default::default() };
                ui.mask = ui.painter().add_mask(b, 0., false, feather);
                ui.in_rect("lines", rect(b.left(), b.top() - roll, b.width(), 1e5), lines);
                (ui.clip, ui.mask) = (clip, mask);
            } else {
                ScrollArea::new()
                    .id("lines")
                    .bar_inset(if big { 4. } else { -12. })
                    .height(b.height())
                    .fade(fade, fade)
                    .show(ui, lines);
            }
            // The next line comes on time, not with the next tick of the clock.
            let next = l.lines.get(active.map_or(0, |n| n + 1));
            if let Some(next) = next.filter(|_| !old && l.sync_type != "UNSYNCED") {
                if self.audio.is_playing() && next.start_ms > now {
                    ui.ctx
                        .request_repaint_after(Duration::from_millis(next.start_ms - now + 1));
                }
            }
            if follow && !card {
                if last.is_none() {
                    set_scroll_offset(ui, "lines", vec2(0., y));
                    ui.ctx.request_repaint()
                } else {
                    scroll_to(ui, "lines", vec2(0., y))
                }
                ui.ctx.set(id.with("last"), n);
                ui.ctx.set(manual, 0f64)
            }
        });
    }
}
#[test]
fn small_lines_are_drawn_as_often_as_they_move() {
    let whole = lyrics::LyricLine::default();
    // Slow lines wait longer, and quick ones still move a pixel at a time.
    assert_eq!(small_step(&whole, 5400, 26., false), Some(66));
    assert_eq!(small_step(&whole, 900, 26., false), Some(31));
    // The video brings along what is slower than itself.
    assert_eq!(small_step(&whole, 5400, 26., true), None);
    assert_eq!(small_step(&whole, 900, 26., true), Some(31));
    let words = lyrics::LyricLine { syllables: vec![lyrics::Syllable { start: 0, start_ms: 0, end_ms: None }], ..Default::default() };
    assert_eq!(small_step(&words, 5400, 26., true), Some(33));
}
#[test]
fn interval_uses_server_end_and_bounds() {
    let mut l = lyrics::Lyrics::default();
    for start_ms in [0, 900, 2300] {
        l.lines.push(lyrics::LyricLine {
            start_ms,
            ..Default::default()
        })
    }
    l.lines[0].end_ms = Some(500);
    assert_eq!(interval(&l, 0, 5000), 500);
    assert_eq!(interval(&l, 1, 5000), 1400);
    assert_eq!(interval(&l, 2, 5000), 2700);
}

#[test]
fn a_line_is_drawn_again_when_its_filling_moved() {
    let mut line = lyrics::LyricLine::default();
    // Small and slow, then big, then very fast.
    assert_eq!(sweep_step(&line, 4000, 24.), 40);
    assert_eq!(sweep_step(&line, 4000, 120.), 30);
    assert_eq!(sweep_step(&line, 300, 120.), 16);
    line.syllables.push(lyrics::Syllable {
        start: 0,
        start_ms: 0,
        end_ms: None,
    });
    assert_eq!(sweep_step(&line, 4000, 24.), 16);
}

#[test]
fn untimed_letters_share_a_soft_downward_fill() {
    let line = lyrics::LyricLine {
        start_ms: 100,
        words: "Air".into(),
        ..Default::default()
    };
    assert_eq!(fill_at(&line, 100, 1000)(1), (0., 0.));
    let middle = fill_at(&line, 550, 1000);
    assert!((0.4..0.6).contains(&middle(0).0));
    assert!(middle(0).1 > 0.);
    assert_eq!(middle(0), middle(2));
    assert_eq!(fill_at(&line, 1010, 1000)(0), (1., 0.));
}

#[test]
fn timed_clusters_respect_gaps_seeks_and_utf8() {
    let line = lyrics::LyricLine {
        start_ms: 100,
        words: "муза".into(),
        syllables: vec![
            lyrics::Syllable {
                start: 0,
                start_ms: 180,
                end_ms: Some(350),
            },
            lyrics::Syllable {
                start: "му".len(),
                start_ms: 480,
                end_ms: None,
            },
        ],
        ..Default::default()
    };
    let late = fill_at(&line, 680, 900);
    assert_eq!(late(0), (1., 0.));
    assert!(late(4).0 > 0. && late(4).0 < 1.);
    assert!(late(4).1 > 0.07);
    let gap = fill_at(&line, 400, 900);
    assert_eq!(gap(2), (1., 0.));
    assert_eq!(gap(4), (0., 0.));
    assert_eq!(fill_at(&line, 115, 900)(0), (0., 0.));
}

#[test]
#[ignore = "requires a graphics adapter"]
fn render_lyric_progress() {
    struct Demo;
    impl App for Demo {
        fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
            let a = ctx.screen;
            ctx.background().fill(a, 0., Color::hex(0x06181e));
            region(ctx, "controls", a, |ui| {
                for (i, glyph) in [Icon::Shuffle, Icon::Repeat, Icon::RepeatOne, Icon::Shuffle]
                    .into_iter()
                    .enumerate()
                {
                    icon(
                        ui,
                        i,
                        rect(133. + i as f32 * 56., 10., 38., 38.),
                        glyph,
                        "",
                        i >= 2,
                    );
                }
                let line = lyrics::LyricLine {
                    words: "Fly Wave".into(),
                    ..Default::default()
                };
                let layout = ui.layout_text(&line.words, &TextStyle::new(44.).weight(Weight::Bold));
                for (i, ms) in [0, 320, 480, 900].into_iter().enumerate() {
                    let p = vec2(236., 92. + 65. * i as f32);
                    ui.painter().text_scaled_fill(
                        p - layout.size * 0.5,
                        &layout,
                        [WHITE.fade(0.39), Color::WHITE],
                        1.,
                        p,
                        fill_at(&line, ms, 1000),
                    );
                }
            });
        }
    }
    let mut host = rust_glass::headless::Headless::new(472, 340, 1.).unwrap();
    host.settle(&mut Demo, 0.5);
    let frame = host.pixels();
    if let Some(path) = std::env::var_os("FLYWAVE_TEST_PREVIEW") {
        image::save_buffer(path, &frame, 472, 340, image::ColorType::Rgba8).unwrap();
    }
    let light = |y: usize| {
        frame[472 * 4 * y..472 * 4 * (y + 60)]
            .chunks_exact(4)
            .map(|p| p[0] as u64)
            .sum::<u64>()
    };
    assert!(light(62) < light(127) && light(127) < light(192) && light(192) < light(257));
}

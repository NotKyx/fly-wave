//! Toasts: short messages at the top of the window.

use crate::animation::{POINTS, Spring, Tuning};
use crate::context::{Context, Id, Order};
use crate::geometry::{Rect, Vec2, lerp, smoothstep, vec2};
use crate::icon::Icon;
use crate::material::{Corner, Glass, GlassShape};
use crate::text::{TextStyle, Weight};

#[derive(Clone, Debug)]
pub(crate) struct ToastState {
    icon: Option<Icon>,
    text: String,
    born: Option<f64>,
    t: Spring,
    y: Spring,
    key: u64,
}

impl ToastState {
    pub(crate) fn new(icon: Option<Icon>, text: String) -> Self {
        Self { icon, text, born: None, t: Spring::new(0.0), y: Spring::default(), key: 0 }
    }
}

/// How long it stays: a sentence of several lines takes longer to read.
fn stay(text: &str) -> f64 {
    2.6 + text.chars().count().saturating_sub(60) as f64 * 0.045
}

/// The room for its words in a window this wide, beside an icon of `iw`.
fn room(window: f32, iw: f32) -> f32 {
    (window - 32.0 - 40.0 - iw).clamp(80.0, 560.0)
}

pub(crate) fn show_toasts(ctx: &mut Context) {
    let mut list = ctx.take_toasts();
    if list.is_empty() {
        return;
    }
    let layer = ctx.layer(Id::new("toasts"), Order::Toast);
    let now = ctx.time;
    let mut y = 24.0;
    let n = list.len();
    let mut shapes = Vec::new();
    let mut faces = Vec::new();
    let mut moving = false;
    let mut next_hide = f64::MAX;
    for (i, t) in list.iter_mut().enumerate() {
        if t.born.is_none() {
            t.born = Some(now);
            t.key = (now * 1000.0) as u64 + i as u64;
        }
        let age = now - t.born.unwrap_or(now);
        let life = stay(&t.text);
        let show = age < life && i + 4 > n;
        let tune = ctx.tuning(if show { Tuning::new(0.46, 0.70) } else { Tuning::new(0.30, 1.0) });
        moving |= t.t.step(show as u32 as f32, tune, ctx.dt);
        moving |= t.y.step_within(y, ctx.tuning(Tuning::SMOOTH), ctx.dt, POINTS);
        if show {
            next_hide = next_hide.min(life - age);
        }
        let iw = if t.icon.is_some() { 28.0 } else { 0.0 };
        let style = TextStyle::new(14.0).weight(Weight::Semibold).wrap(room(ctx.screen.width(), iw));
        let l = ctx.text.layout(&t.text, &style);
        let full = vec2(l.size.x + iw + 40.0, (l.size.y + 26.0).max(46.0));
        // Starts as a small drop at the top edge.
        let size = vec2(lerp(46.0, full.x, t.t.value), lerp(34.0, full.y, t.t.value.min(1.1)));
        let cy = lerp(-30.0, t.y.value + full.y * 0.5, t.t.value);
        let r = Rect::from_center_size(vec2(ctx.screen.center().x, cy), size.max(Vec2::splat(8.0)));
        let corner = if full.y > 47.0 { ctx.theme.corner(20.0) } else { Corner::Capsule };
        shapes.push(GlassShape::new(r, corner));
        faces.push((r, l, t.icon, t.t.value, iw));
        if show {
            y += full.y + 8.0;
        }
    }
    list.retain(|t| t.born.is_some_and(|b| now - b < stay(&t.text)) || t.t.value > 0.01);
    // A toast that rests needs no frames until it leaves.
    if moving || next_hide == f64::MAX {
        ctx.request_repaint();
    } else {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(next_hide.max(0.001)));
    }
    let mut g = Glass::group(shapes, ctx.theme.thick).fuse(5.0);
    g.material.shadow_radius = 22.0;
    g.material.blur = 6.0;
    let a = ctx.prepare_glass(Id::new("toasts"), &mut g, false);
    let c = a.surface().text_color();
    let mut p = ctx.painter(layer, Rect::EVERYTHING);
    p.glass(&g);
    for (r, l, icon, t, iw) in faces {
        let k = smoothstep(0.45, 0.95, t);
        let x = r.center().x - (l.size.x + iw) * 0.5;
        if let Some(i) = icon {
            p.icon(vec2(x + 9.0, r.center().y), 19.0, i, c.fade(k));
        }
        p.text(vec2(x + iw, r.center().y - l.size.y * 0.5), &l, c.fade(k));
    }
    ctx.put_toasts(list);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_message_fits_the_window_and_can_be_read() {
        let long = "No se puede reproducir esta canción en tu cuenta. ".repeat(3);
        let mut ctx = Context::new();
        let mut size = |text: &str, window: f32| {
            let style = TextStyle::new(14.0).weight(Weight::Semibold).wrap(room(window, 28.0));
            ctx.text.layout(text, &style).size
        };
        for window in [320.0, 760.0, 1920.0] {
            assert!(size(&long, window).x + 28.0 + 40.0 <= window - 32.0, "{window}");
        }
        // A short one stays in one line, for as long as before.
        assert!(size("Guardado", 760.0).y < 20.0);
        assert_eq!(stay("Guardado"), 2.6);
        assert!(stay(&long) > 5.0);
    }
}

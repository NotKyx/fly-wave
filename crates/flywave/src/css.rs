//! The look of the app: optional overrides read by every widget, and the glass.
use crate::ui_kit::{PETROL, SKY};
use rust_glass::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CustomTheme {
    pub bg_top: Option<Color>,
    pub bg_bottom: Option<Color>,
    pub bg_glow: Option<Color>,
    pub wallpaper_opacity: Option<f32>,
    pub bg_overlay_opacity: Option<f32>,

    pub accent: Option<Color>,
    pub text: Option<Color>,
    pub muted: Option<Color>,
    pub faint: Option<Color>,
    pub ink: Option<Color>,

    pub button_bg: Option<Color>,
    pub button_bg_bottom: Option<Color>,
    pub button_hover_bg: Option<Color>,
    pub button_color: Option<Color>,
    pub button_border: Option<Color>,
    pub button_opacity: Option<f32>,

    pub button_active_bg: Option<Color>,
    pub button_active_bg_bottom: Option<Color>,
    pub button_active_color: Option<Color>,
    pub play_bg: Option<Color>,
    pub play_bg_bottom: Option<Color>,
    pub play_color: Option<Color>,

    pub icon_color: Option<Color>,
    pub icon_hover_bg: Option<Color>,

    pub surface_bg: Option<Color>,
    pub surface_bg_bottom: Option<Color>,
    pub surface_border: Option<Color>,
    pub surface_opacity: Option<f32>,
    pub glass_tint: Option<f32>,
    pub glass_opacity: Option<f32>,
    pub blur: Option<f32>,
}

impl CustomTheme {
    pub fn has_custom_bg(&self) -> bool {
        self.bg_top.is_some() || self.bg_bottom.is_some()
    }
}

pub fn active() -> CustomTheme {
    CustomTheme::default()
}

pub fn apply_to_context(ctx: &mut Context, default_accent: Color) {
    let t = active();
    ctx.theme.accent = t.accent.unwrap_or(default_accent);
    ctx.theme.glass_tint = t
        .glass_tint
        .or(t.glass_opacity)
        .unwrap_or(0.22)
        .clamp(0.0, 1.0);
    let thick_blur = t.blur.unwrap_or(32.0).max(0.0);
    let regular_blur = t.blur.map(|b| (b * 0.75).max(0.0)).unwrap_or(24.0);
    ctx.theme.thick.blur = thick_blur;
    ctx.theme.regular.blur = regular_blur;
    // Petrol glass, unless a custom background sets its own mood.
    let tint = |strength| (!t.has_custom_bg()).then(|| PETROL.fade(strength));
    ctx.theme.thick.tint = tint(0.34);
    ctx.theme.regular.tint = tint(0.28);
    // A crisp waterline all around instead of a light from one side.
    for glass in [&mut ctx.theme.thick, &mut ctx.theme.regular] {
        (glass.rim, glass.rim_base, glass.rim_width) = (1.0, 0.58, 0.9);
    }
    ctx.theme.wing = 0.26;
    let bar = ctx.theme.accent;
    ctx.theme.scroll_bar = Some((SKY.fade(0.5), bar));
}

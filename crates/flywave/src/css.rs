//! The look of the app: optional overrides read by every widget, and the glass.
use crate::ui_kit::{petrol, sky};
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

thread_local!(static DARK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
pub fn dark() -> bool {
    DARK.get()
}
pub fn set_dark(on: bool) {
    DARK.set(on)
}

/// How round the corners of the minimalist theme are: only enough for clean edges.
pub const EDGE: f32 = 3.;
thread_local!(static SHARP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
/// Whether corners are straight and all alike, instead of wings.
pub fn sharp() -> bool {
    SHARP.get()
}
pub fn set_sharp(on: bool) {
    SHARP.set(on)
}

pub fn active() -> CustomTheme {
    if !dark() {
        return CustomTheme::default();
    }
    CustomTheme {
        // Grays instead of petrol, behind the same blurred artwork.
        bg_top: Some(Color::hex(0x141415)),
        bg_bottom: Some(Color::hex(0x0b0b0c)),
        bg_glow: Some(Color::white(0.03)),
        wallpaper_opacity: Some(1.),
        muted: Some(Color::hex(0xb3b5b7)),
        faint: Some(Color::hex(0x8b8d8f)),
        surface_opacity: Some(0.62),
        ..Default::default()
    }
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
    // Petrol glass, stronger in the dark look.
    let tint = |strength| Some(petrol().fade(if dark() { strength * 2.6 } else { strength }));
    ctx.theme.thick.tint = tint(0.34);
    ctx.theme.regular.tint = tint(0.28);
    // A crisp waterline all around instead of a light from one side.
    for glass in [&mut ctx.theme.thick, &mut ctx.theme.regular] {
        (glass.rim, glass.rim_base, glass.rim_width) = (1.0, 0.58, 0.9);
    }
    // No white light along the edges of the dark look.
    let glow = |preset: rust_glass::Material| if dark() { 0. } else { preset.inner_glow };
    ctx.theme.thick.inner_glow = glow(rust_glass::Material::THICK);
    ctx.theme.regular.inner_glow = glow(rust_glass::Material::REGULAR);
    ctx.theme.wing = 0.26;
    ctx.theme.max_corner = sharp().then_some(EDGE);
    for glass in [&mut ctx.theme.thick, &mut ctx.theme.regular] {
        // Over black nothing else tells where a panel ends.
        glass.outline = (sharp() && dark()).then_some(Color::white(0.11));
        if sharp() {
            // Along straight corners these lights meet in a line, like a frame.
            (glass.inner_glow, glass.light_spill, glass.inner_shadow) = (0., 0., 0.);
        }
    }
    let bar = ctx.theme.accent;
    ctx.theme.scroll_bar = Some((sky().fade(0.5), bar));
}

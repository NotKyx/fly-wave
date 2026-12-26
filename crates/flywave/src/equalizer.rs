use super::*;
use flywave_player::{EqConfig, EqEffect, RouteState, Spectrum, BASIC, PRO_FREQ};
use serde::{Deserialize, Serialize};

const DETAIL: [usize; 6] = [0, 2, 4, 6, 9, 10];

/// Accepts the numeric effect index written by current builds, effect names,
/// and the legacy boolean `eq_underwater`/`underwater` field where `true`
/// meant the old wavy underwater effect.
pub(crate) fn deserialize_effect_index<'de, D>(deserializer: D) -> Result<u8, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct EffectVisitor;
    impl<'de> serde::de::Visitor<'de> for EffectVisitor {
        type Value = u8;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("an effect index, effect name or legacy boolean")
        }
        fn visit_bool<E>(self, v: bool) -> Result<u8, E> {
            Ok(if v {
                EqEffect::UnderwaterWave.index() as u8
            } else {
                0
            })
        }
        fn visit_u64<E>(self, v: u64) -> Result<u8, E> {
            Ok(v.min(255) as u8)
        }
        fn visit_i64<E>(self, v: i64) -> Result<u8, E> {
            Ok(v.clamp(0, 255) as u8)
        }
        fn visit_str<E>(self, v: &str) -> Result<u8, E> {
            let idx = EqEffect::ALL
                .iter()
                .find(|e| {
                    e.label().eq_ignore_ascii_case(v) || format!("{e:?}").eq_ignore_ascii_case(v)
                })
                .map_or(0, |e| e.index() as u8);
            Ok(idx)
        }
    }
    deserializer.deserialize_any(EffectVisitor)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_curve_survives_mode_changes() {
        let mut e: Extras = serde_json::from_str(
            r#"{"eq_enabled":true,"eq_preset":22,"eq_gains":[1,4.5,4.5,2,0.5,0]}"#,
        )
        .unwrap();
        e.validate_eq();
        let cfg = e.eq_config();
        assert_eq!(
            cfg.gains,
            [0., 1., 0., 4.5, 0., 4.5, 0., 2., 0.5, 0., 0., 0.]
        );
        assert!(cfg.enabled && cfg.preamp.is_none());
        // Its ends reach as far as Spotify's only while there is nothing beyond.
        e.eq_pro = true;
        assert_eq!(EqConfig { shelves: false, ..cfg }, e.eq_config());
        assert!(cfg.shelves);
        e.eq_detail[0] = 3.;
        e.eq_pro = false;
        assert_eq!(cfg, e.eq_config());
        e.eq_pro = true;
        assert_eq!(e.eq_config().gains[0], 3.);
    }

    #[test]
    fn effects_survive_presets_and_output_switches() {
        let mut e = Extras::default();
        e.eq_enabled = true;
        assert_eq!(e.eq_config().effect, EqEffect::None);
        e.eq_effect = EqEffect::Underwater.index() as u8;
        assert_eq!(e.eq_config().effect, EqEffect::Underwater);
        e.preset(2);
        assert_eq!(e.eq_config().effect, EqEffect::Underwater);
        let speakers = e.profile();
        e.switch_eq_output(Some("Headphones".into()));
        e.eq_effect = EqEffect::Reverb.index() as u8;
        let headphones = e.profile();
        e.switch_eq_output(None);
        assert_eq!(e.profile(), speakers);
        assert_eq!(e.eq_config().effect, EqEffect::Underwater);
        e.switch_eq_output(Some("Headphones".into()));
        assert_eq!(e.profile(), headphones);
        assert_eq!(e.eq_config().effect, EqEffect::Reverb);
        let mut e: Extras = serde_json::from_slice(&serde_json::to_vec(&e).unwrap()).unwrap();
        e.validate_eq();
        assert_eq!(e.eq_config().effect, EqEffect::Reverb);
        e.switch_eq_output(None);
        assert_eq!(e.eq_config().effect, EqEffect::Underwater);
    }

    #[test]
    fn legacy_underwater_flag_migrates_to_wave() {
        let e: Extras = serde_json::from_str(r#"{"eq_underwater":true}"#).unwrap();
        assert_eq!(e.eq_effect, EqEffect::UnderwaterWave.index() as u8);
        let e: Extras = serde_json::from_str(r#"{"eq_underwater":false}"#).unwrap();
        assert_eq!(e.eq_effect, 0);
        let p: Profile = serde_json::from_str(
            r#"{"curve":{},"enabled":true,"preset":0,"name":null,"underwater":true}"#,
        )
        .unwrap();
        assert_eq!(p.effect, EqEffect::UnderwaterWave.index() as u8);
        let json = serde_json::to_string(&e).unwrap();
        assert!(json.contains("\"eq_effect\":0"));
        assert!(!json.contains("eq_underwater"));
    }

    #[test]
    fn output_profiles_and_named_curves_persist_independently() {
        let mut e = Extras::default();
        e.eq_enabled = true;
        e.preset(2);
        let speakers = e.profile();
        e.switch_eq_output(Some("Headphones".into()));
        e.eq_pro = true;
        e.eq_preamp = Some(-2.);
        e.eq_detail[1] = 5.;
        e.eq_saved.push(("Mine".into(), e.profile().curve));
        e.preset(EQ_CUSTOM);
        let headphones = e.profile();
        e.switch_eq_output(None);
        assert_eq!(e.profile(), speakers);
        let mut e: Extras = serde_json::from_slice(&serde_json::to_vec(&e).unwrap()).unwrap();
        e.switch_eq_output(Some("Headphones".into()));
        assert_eq!(e.profile(), headphones);
        e.preset(0);
        assert_eq!(e.eq_config().gains, [0.; 12]);
        e.preset(EQ_CUSTOM);
        assert_eq!(e.profile(), headphones);
    }
}
const ALL: [usize; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const LABELS: [&str; 12] = [
    "30", "60", "95", "150", "250", "400", "630", "1k", "2.4k", "4.8k", "8k", "15k",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Curve {
    basic: [f32; 6],
    detail: [f32; 6],
    pro: bool,
    manual: Option<f32>,
}
impl Curve {
    fn clean(mut self) -> Self {
        for v in self.basic.iter_mut().chain(self.detail.iter_mut()) {
            *v = if v.is_finite() {
                v.clamp(-EQ_MAX_DB, EQ_MAX_DB)
            } else {
                0.
            };
        }
        self.manual = self
            .manual
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(-18., 6.));
        self
    }
    fn config(self, enabled: bool) -> EqConfig {
        let mut cfg = EqConfig::basic(enabled, self.basic);
        cfg.preamp = self.manual;
        if self.pro {
            cfg.shelves = false;
            for (i, v) in DETAIL.into_iter().zip(self.detail) {
                cfg.gains[i] = v;
            }
        }
        cfg
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    curve: Curve,
    enabled: bool,
    preset: usize,
    name: Option<String>,
    #[serde(
        default,
        alias = "underwater",
        deserialize_with = "deserialize_effect_index"
    )]
    effect: u8,
}
impl Extras {
    fn profile(&self) -> Profile {
        Profile {
            curve: Curve {
                basic: self.eq_gains,
                detail: self.eq_detail,
                pro: self.eq_pro,
                manual: self.eq_preamp,
            },
            enabled: self.eq_enabled,
            preset: self.eq_preset,
            name: self.eq_name.clone(),
            effect: self.eq_effect,
        }
    }
    fn set_curve(&mut self, c: Curve) {
        let c = c.clean();
        self.eq_gains = c.basic;
        self.eq_detail = c.detail;
        self.eq_pro = c.pro;
        self.eq_preamp = c.manual;
        self.eq_preset = EQ_CUSTOM;
        self.eq_name = None;
    }
    fn restore_profile(&mut self, p: Profile) {
        self.set_curve(p.curve);
        self.eq_enabled = p.enabled;
        self.eq_preset = p.preset.min(EQ_CUSTOM);
        self.eq_effect = EqEffect::from_index(p.effect as usize).index() as u8;
        self.eq_name = p.name.filter(|n| {
            self.eq_saved
                .iter()
                .any(|(name, c)| name == n && *c == p.curve)
        });
    }
    pub fn eq_config(&self) -> EqConfig {
        let mut cfg = self.profile().curve.config(self.eq_enabled);
        cfg.effect = EqEffect::from_index(self.eq_effect as usize);
        cfg
    }
    pub fn validate_eq(&mut self) {
        self.restore_profile(self.profile());
    }
    pub fn switch_eq_output(&mut self, id: Option<String>) {
        if self.output == id {
            return;
        }
        self.eq_devices
            .insert(self.output.clone().unwrap_or_default(), self.profile());
        self.output = id;
        // A new output starts with the current sound, then remembers its own edits.
        if let Some(p) = self
            .eq_devices
            .remove(self.output.as_deref().unwrap_or_default())
        {
            self.restore_profile(p)
        }
    }
    fn preset(&mut self, i: usize) {
        if let Some(&(_, basic)) = EQ_PRESETS.get(i) {
            self.set_curve(Curve {
                basic,
                pro: self.eq_pro,
                ..Default::default()
            });
            self.eq_preset = i;
        } else if let Some((name, c)) = self.eq_saved.get(i - EQ_CUSTOM).cloned() {
            self.set_curve(c);
            self.eq_name = Some(name);
        }
    }
}

#[derive(Default)]
pub struct Editor {
    response: bool,
    measured: Option<(EqConfig, u32, Vec<f32>)>,
    spectrum: Option<Spectrum>,
    levels: Vec<f32>,
    sampled: f64,
    undo: Option<Profile>,
    dragging: bool,
    naming: bool,
    name: String,
    deleting: Option<String>,
    last_press: Option<usize>,
    ignore_drag: Option<usize>,
    manual: Option<f32>,
    redo: bool,
}
fn db(v: f32) -> String {
    if v.abs() < 0.05 {
        tr("0 dB").into()
    } else {
        format!("{v:+} dB")
    }
}

impl Desk {
    pub fn equalizer(&mut self, ui: &mut Ui) {
        let width = ui.available_width();
        let narrow = width < 590.;
        let name_row = self.v.eq.naming || self.v.eq.deleting.is_some();
        let dy = if name_row { 48. } else { 0. };
        let card = ui.allocate(vec2(width, 464. + dy + if narrow { 41. } else { 0. }));
        if !card.intersects(&ui.clip) {
            return;
        }
        let before = self.extra.profile();
        let mut persist = false;
        let mut held = false;
        let w = width - 32.;
        panel(ui, card, 24.);
        let head = sub(card, 16., 10., w, 38.);
        text(
            ui,
            sub(head, 1., 0., w - 230., 38.),
            tr("Equalizer"),
            19.,
            Weight::Bold,
            WHITE,
        );
        if w > 535. {
            let device = match &self.extra.output {
                None => tr("System default"),
                Some(id) => self
                    .v
                    .outputs
                    .as_ref()
                    .and_then(|list| list.iter().find(|(k, _)| k == id))
                    .map(|(_, v)| v.as_str())
                    .unwrap_or(tr("Selected output")),
            };
            let b = sub(head, 115., 0., w - 359., 38.);
            ui.painter().icon(
                vec2(b.left() + 10., b.center().y),
                16.,
                Icon::Devices,
                MUTED,
            );
            text(
                ui,
                sub(b, 25., 0., b.width() - 25., 38.),
                device,
                13.,
                Weight::Medium,
                MUTED,
            );
            let r = ui.interact(ui.make_id("profile-hint"), b, Sense::Hover);
            if r.hovered {
                tooltip(
                    ui.ctx,
                    r.id,
                    b,
                    tr("Settings are remembered for each output"),
                )
            }
        }
        // Only the switch answers while it is off: people moved the bands and
        // wondered why nothing changed.
        let could = std::mem::replace(&mut ui.enabled, self.extra.eq_enabled);
        let mut mode = self.extra.eq_pro as usize;
        if ui
            .in_rect("eq-mode", sub(head, w - 226., 1., 154., 36.), |ui| {
                ui.add(segments(&mut mode, &[tr("Basic"), tr("Pro")]).width(154.))
            })
            .changed()
        {
            self.extra.eq_pro = mode == 1;
            if self.extra.eq_name.is_some() {
                self.extra.eq_name = None;
            }
        }
        ui.enabled = could;
        ui.in_rect("eq-switch", sub(head, w - 54., 7., 54., 28.), |ui| {
            ui.add(Toggle::new(&mut self.extra.eq_enabled).name(tr("Equalizer")).tint(accent_color()).scale(0.86))
        });
        let on = ui.ctx.animate_bool(
            ui.make_id("eq-brightness"),
            self.extra.eq_enabled,
            Tuning::SMOOTH,
        );
        ui.enabled = could && self.extra.eq_enabled;
        let b = sub(card, 16., 57., w, 38.);
        let compact = w < 530.;
        let menu_w = (w - if compact { 191. } else { 335. }).clamp(112., 256.);
        let mut selected = self
            .extra
            .eq_name
            .as_ref()
            .and_then(|name| self.extra.eq_saved.iter().position(|(n, _)| n == name))
            .map(|k| EQ_CUSTOM + k)
            .unwrap_or_else(|| {
                if self.extra.eq_preset < EQ_CUSTOM {
                    self.extra.eq_preset
                } else {
                    EQ_CUSTOM + self.extra.eq_saved.len()
                }
            });
        let short_names: Vec<_> = self
            .extra
            .eq_saved
            .iter()
            .map(|(name, _)| {
                let mut short = name.clone();
                if ui.ctx.measure(name, 14., Weight::Semibold).x > menu_w - 53. {
                    while !short.is_empty()
                        && ui.ctx.measure(&short, 14., Weight::Semibold).x > menu_w - 69.
                    {
                        short.pop();
                    }
                    short.push('…');
                }
                short
            })
            .collect();
        let mut options: Vec<_> = EQ_PRESETS.iter().map(|p| tr(p.0)).collect();
        options.extend(short_names.iter().map(String::as_str));
        if selected == options.len() {
            options.push(tr("Custom"));
        }
        let picked = ui.in_rect("eq-presets", sub(b, 0., 0., menu_w, 38.), |ui| {
            ComboBox::new(&mut selected, &options)
                .width(menu_w)
                .max_height((ui.ctx.screen.height() * 0.48).min(368.))
                .show(ui)
        });
        if picked {
            self.extra.preset(selected);
            self.v.eq.naming = false;
            self.v.eq.deleting = None;
        }
        let reset_label = tr("Reset");
        let reset_w = if compact {
            35.
        } else {
            (ui.ctx.measure(reset_label, 14., Weight::Semibold).x + 50.).max(90.)
        };
        let reset_x = w - reset_w;
        let undo_x = if compact { w - 72. } else { reset_x - 5. - 35. };
        let spectrum_label = tr("Spectrum");
        let spectrum_w = (ui.ctx.measure(spectrum_label, 14., Weight::Semibold).x + 34.).max(106.);
        let spectrum_x = if compact { w - 107. } else { undo_x - 6. - spectrum_w };
        let right_start = if compact { w - 107. } else { spectrum_x };
        let add_label = tr("Save as preset");
        let add_full_w = (ui.ctx.measure(add_label, 14., Weight::Semibold).x + 50.).max(153.);
        let delete_space = if self.extra.eq_name.is_some() { 45. } else { 0. };
        let max_add_w = (right_start - (menu_w + 7.) - delete_space - 6.).max(36.);
        let add_w = if w >= 720. && max_add_w >= add_full_w {
            add_full_w
        } else {
            36.
        };
        let add = sub(b, menu_w + 7., 0., add_w, 36.);
        let adding = if add_w > 36. {
            pill(
                ui,
                "eq-add",
                add,
                add_label,
                Some(Icon::Plus),
                self.v.eq.naming,
            )
        } else {
            icon(
                ui,
                "eq-add",
                add,
                Icon::Plus,
                add_label,
                self.v.eq.naming,
            )
        };
        if adding {
            self.v.eq.naming = !self.v.eq.naming;
            self.v.eq.name.clear();
            self.v.eq.deleting = None;
        }
        if let Some(name) = &self.extra.eq_name {
            if icon(
                ui,
                "eq-delete",
                sub(b, menu_w + add_w + 9., 0., 36., 36.),
                Icon::Trash,
                tr("Delete saved preset"),
                false,
            ) {
                self.v.eq.deleting = Some(name.clone());
                self.v.eq.naming = false;
            }
        }
        let spectrum = !self.extra.eq_no_spectrum;
        let spectrum_clicked = if compact {
            icon(
                ui,
                "eq-spectrum",
                sub(b, spectrum_x, 0., 34., 34.),
                Icon::Music,
                tr("Live spectrum"),
                spectrum,
            )
        } else {
            pill(
                ui,
                "eq-spectrum",
                sub(b, spectrum_x, 0., spectrum_w, 35.),
                spectrum_label,
                None,
                spectrum,
            )
        };
        if spectrum_clicked {
            self.extra.eq_no_spectrum = spectrum;
            self.v.eq.levels.clear();
            persist = true;
        }
        let swapping = self.v.eq.undo.is_some()
            && undo_button(ui, sub(b, undo_x, 0., 35., 35.), self.v.eq.redo);
        if swapping {
            if let Some(previous) = self.v.eq.undo.take() {
                self.extra.restore_profile(previous);
            }
            self.v.eq.naming = false;
            self.v.eq.deleting = None;
        }
        let reset = if compact {
            icon(
                ui,
                "eq-reset",
                sub(b, reset_x, 0., 35., 35.),
                Icon::Repeat,
                tr("Reset to flat"),
                false,
            )
        } else {
            pill(
                ui,
                "eq-reset",
                sub(b, reset_x, 0., reset_w, 35.),
                reset_label,
                Some(Icon::Repeat),
                false,
            )
        };
        if reset {
            self.extra.preset(0);
        }
        if name_row {
            persist |= self.preset_editor(ui, sub(card, 16., 102., w, 40.));
        }
        let plot = sub(card, 13., 104. + dy, width - 26., 235.);
        let mut cfg = self.extra.eq_config();
        let dim = if ui.enabled { 0.48 + 0.52 * on } else { 1. };
        if self.chart(ui, plot, &mut cfg, dim, &mut held) {
            self.extra.eq_gains = BASIC.map(|i| cfg.gains[i]);
            if self.extra.eq_pro {
                self.extra.eq_detail = DETAIL.map(|i| cfg.gains[i]);
            }
            self.extra.eq_name = None;
            self.extra.eq_preset = EQ_CUSTOM;
        }
        let foot = sub(card, 16., 347. + dy, w, 36.);
        let mut auto = self.extra.eq_preamp.is_none();
        let amp = self.player.equalizer().preamp_db();
        if ui
            .in_rect("auto-preamp", sub(foot, 0., 7., 49., 28.), |ui| {
                ui.add(Toggle::new(&mut auto).name(tr("Auto preamp")).tint(accent_color()).scale(0.75))
            })
            .changed()
        {
            if auto {
                self.v.eq.manual = self.extra.eq_preamp;
            }
            self.extra.eq_preamp =
                (!auto).then(|| self.v.eq.manual.unwrap_or((amp * 2.).round() * 0.5));
            self.extra.eq_name = None;
            self.extra.eq_preset = EQ_CUSTOM;
        }
        let name = tr("Auto preamp");
        // The value follows the words, which are longer in some languages.
        let name_w = ui.ctx.measure(name, 14., Weight::Semibold).x.min(w - 140.).ceil() + 2.;
        text(
            ui,
            sub(foot, 58., 0., name_w, 36.),
            name,
            14.,
            Weight::Semibold,
            WHITE,
        );
        let value = self.extra.eq_preamp.unwrap_or(amp);
        text(
            ui,
            sub(foot, 58. + name_w + 14., 0., 66., 36.),
            &db(value),
            14.,
            Weight::Semibold,
            ACCENT,
        );
        if !auto {
            let r = if narrow {
                sub(foot, 0., 40., w, 34.)
            } else {
                {
                let x = 58. + name_w + 88.;
                sub(foot, x, 2., (w - x - 145.).clamp(60., 320.), 34.)
            }
            };
            let mut v = value;
            let response = ui.in_rect("eq-trim", r, |ui| {
                ui.add(
                    Slider::new(&mut v, -18.0..=6.)
                        .width(r.width())
                        .scale(0.76)
                        .step(0.5)
                        .tint(ACCENT),
                )
            });
            held |= response.held;
            if response.changed() {
                self.extra.eq_preamp = Some(v);
                self.extra.eq_name = None;
                self.extra.eq_preset = EQ_CUSTOM;
            }
        }
        let fx_top = 386. + dy + if narrow { 41. } else { 0. };
        let fx = sub(card, 16., fx_top, w, 36.);
        text(
            ui,
            sub(fx, 2., 0., 74., 36.),
            tr("Effect"),
            14.,
            Weight::Semibold,
            WHITE,
        );
        let combo_w = (w * 0.32).clamp(170., 236.);
        let mut fx_idx = EqEffect::from_index(self.extra.eq_effect as usize).index();
        let names: Vec<&str> = EqEffect::ALL.iter().map(|e| tr(e.label())).collect();
        let picked_fx = ui.in_rect("eq-effect", sub(fx, 76., 0., combo_w, 34.), |ui| {
            ComboBox::new(&mut fx_idx, &names)
                .width(combo_w)
                .max_height((ui.ctx.screen.height() * 0.48).min(368.))
                .show(ui)
        });
        if picked_fx {
            self.extra.eq_effect = EqEffect::ALL[fx_idx.min(EqEffect::ALL.len() - 1)].index() as u8;
        }
        if w > 600. {
            let selected_fx = EqEffect::from_index(self.extra.eq_effect as usize);
            let hint = match selected_fx {
                EqEffect::None => tr("Optional sound effect"),
                EqEffect::Underwater => tr("Steady muffled low-pass, deep underwater tone"),
                EqEffect::UnderwaterWave => tr("Muffled low-pass with slow underwater drift"),
                EqEffect::LoFi => tr("Band-limited, crunchy lo-fi texture"),
                EqEffect::Telephone => tr("Narrow band and saturation like a phone call"),
                EqEffect::Echo => tr("Slapback echo with soft feedback"),
                EqEffect::Chorus => tr("Shimmering modulated stereo delay"),
                EqEffect::Reverb => tr("Cavernous reverb tail"),
            };
            let hint_color = if selected_fx != EqEffect::None && self.extra.eq_enabled {
                ACCENT
            } else {
                MUTED
            };
            text(
                ui,
                sub(
                    fx,
                    76. + combo_w + 14.,
                    0.,
                    (w - combo_w - 106.).max(0.),
                    36.,
                ),
                hint,
                12.5,
                Weight::Medium,
                hint_color,
            );
        }
        let response_label = if self.v.eq.response {
            tr("Edit bands")
        } else {
            tr("Response")
        };
        let response_w = (ui.ctx.measure(response_label, 14., Weight::Semibold).x + 34.).max(111.);
        if pill(
            ui,
            "eq-response",
            sub(card, width - 17. - response_w, card.height() - 40., response_w, 32.),
            response_label,
            None,
            self.v.eq.response,
        ) {
            self.v.eq.response ^= true;
            self.v.eq.levels.clear();
            ui.ctx.request_repaint();
        }
        let note = if self.v.eq.response {
            tr("Frequency response   ·   Includes preamp gain")
        } else if narrow && auto {
            tr("Automatic gain compensation")
        } else if narrow {
            tr("Adjust gain in 0.5 dB steps")
        } else if self.extra.eq_pro {
            tr("12 bands   ·   Drag to adjust   ·   Double-click to reset   ·   Arrow keys for fine tuning")
        } else {
            tr("6 bands   ·   Drag to adjust   ·   Double-click to reset")
        };
        let footer = sub(card, 18., card.height() - 35., w - 122., 23.);
        let here = self.playing_here();
        ui.enabled = could;
        if here && self.extra.eq_enabled && self.fx.state() == RouteState::Failed {
            let sorry = tr("The equalizer can’t reach Spotify’s player on this computer. Songs play without it.");
            text(ui, footer, sorry, 12.5, Weight::Medium, WHITE);
        } else if !self.extra.eq_enabled {
            let hint = tr("Turn on the switch above to use the equalizer.");
            text(ui, footer, hint, 13., Weight::Semibold, WHITE);
        } else if !here && !self.extra.eq_no_spectrum && self.remote_target().is_some() {
            let hint = if narrow {
                tr("Spectrum: select Fly Wave in Connect")
            } else {
                tr("To see the live spectrum, select Fly Wave in Connect")
            };
            if link_text_ex(ui, "eq-connect", footer, hint, 12.5, Weight::Medium, ACCENT).0 {
                self.connect.refresh();
                self.v.pane = Pane::Connect;
            }
        } else {
            text(ui, footer, note, 12.5, Weight::Regular, MUTED);
        }
        if before != self.extra.profile() {
            if !self.v.eq.dragging {
                self.v.eq.undo = Some(before);
                self.v.eq.redo = swapping && !self.v.eq.redo;
            }
            self.player.equalizer().configure(self.extra.eq_config());
            persist |= !held;
            ui.ctx.request_repaint();
        }
        persist |= self.v.eq.dragging && !held;
        self.v.eq.dragging = held;
        if persist {
            self.save()
        }
    }

    fn preset_editor(&mut self, ui: &mut Ui, a: Rect) -> bool {
        let w = a.width();
        let close = icon(
            ui,
            "eq-cancel",
            sub(a, w - 36., 1., 36., 36.),
            Icon::Close,
            tr("Cancel"),
            false,
        );
        if close {
            self.v.eq.naming = false;
            self.v.eq.deleting = None;
        } else if let Some(n) = self.v.eq.deleting.clone() {
            text(
                ui,
                sub(a, 0., 0., w - 144., 38.),
                &tf("Delete “{name}”?", &[("name", &n)]),
                14.,
                Weight::Medium,
                WHITE,
            );
            if pill(
                ui,
                "confirm-delete",
                sub(a, w - 138., 1., 94., 36.),
                tr("Delete"),
                None,
                false,
            ) {
                self.extra.eq_saved.retain(|(name, _)| name != &n);
                if self.extra.eq_name.as_ref() == Some(&n) {
                    self.extra.eq_name = None;
                }
                self.v.eq.deleting = None;
                return true;
            }
        } else if self.v.eq.naming {
            let name = self.v.eq.name.trim().to_string();
            let exists = self
                .extra
                .eq_saved
                .iter()
                .position(|(n, _)| n.eq_ignore_ascii_case(&name));
            let save_label = if exists.is_some() {
                tr("Replace")
            } else {
                tr("Save")
            };
            let save_w =
                (ui.ctx.measure(save_label, 14., Weight::Semibold).x + 50.).max(104.);
            let save_x = w - 36. - 8. - save_w;
            let input_w = (save_x - 8.).max(40.);
            let r = ui.in_rect("eq-name", sub(a, 0., 0., input_w, 40.), |ui| {
                ui.add(
                    TextEdit::new(&mut self.v.eq.name)
                        .hint(tr("Preset name"))
                        .width(input_w),
                )
            });
            self.v.editing |= r.focused;
            let clicked = pill(
                ui,
                "eq-save",
                sub(a, save_x, 1., save_w, 36.),
                save_label,
                Some(Icon::Check),
                true,
            );
            if clicked || (r.focused && exists.is_none() && ui.ctx.input.take_key(Key::Enter)) {
                if name.is_empty()
                    || name.chars().count() > 24
                    || name.chars().any(char::is_control)
                {
                    ui.ctx
                        .toast(Some(Icon::Warning), tr("Enter a name of 1–24 characters"));
                } else if EQ_PRESETS.iter().any(|(s, _)| s.eq_ignore_ascii_case(&name))
                    || name.eq_ignore_ascii_case("custom")
                {
                    ui.ctx
                        .toast(Some(Icon::Warning), tr("Choose a different preset name"));
                } else {
                    let entry = (name.to_owned(), self.extra.profile().curve);
                    if let Some(i) = exists {
                        self.extra.eq_saved[i] = entry
                    } else {
                        self.extra.eq_saved.push(entry)
                    }
                    self.extra.eq_name = Some(name.to_owned());
                    self.extra.eq_preset = EQ_CUSTOM;
                    self.v.eq.naming = false;
                    ui.ctx.toast(Some(Icon::Check), tr("Preset saved"));
                    return true;
                }
            }
        }
        false
    }

    fn chart(
        &mut self,
        ui: &mut Ui,
        a: Rect,
        cfg: &mut EqConfig,
        dim: f32,
        held: &mut bool,
    ) -> bool {
        let indices: &[usize] = if self.extra.eq_pro { &ALL } else { &BASIC };
        let count = indices.len();
        let graph = sub(a, 36., 43., a.width() - 47., 149.);
        let dx = graph.width() / count as f32;
        let mid = graph.center().y;
        let scale = graph.height() / (2. * EQ_MAX_DB);
        let mut changed = false;
        let mut points = [Vec2::ZERO; 12];
        let mut hover = [0.; 12];
        let mut p = ui.painter();
        p.gradient(
            a,
            wing(17.),
            if css::dark() { petrol() } else { INK }.fade(0.54),
            Color::black(0.22),
            vec2(0., 1.),
        );
        p.stroke(a, wing(17.), 1., Color::white(0.076));
        // Connect reports remote playback progress but supplies no audio samples.
        let live = !self.extra.eq_no_spectrum
            && (self.remote_target().is_none()
                || self.playing_here() && self.fx.state() == RouteState::Equalized)
            && self.audio.is_playing()
            && graph.intersects(&ui.clip);
        if live {
            let period = if self.extra.eco || self.extra.reduce {
                0.085
            } else {
                0.033
            };
            let t = ui.ctx.time;
            let bars = (((graph.width() / 8.) as usize).clamp(36, 132) / count) * count;
            if t - self.v.eq.sampled >= period || self.v.eq.levels.len() != bars {
                let edges: Vec<_> = (0..=bars)
                    .map(|k| {
                        if self.v.eq.response {
                            log_hz(k as f32 / bars as f32)
                        } else {
                            frequency(indices, k as f32 * count as f32 / bars as f32 - 0.5)
                        }
                    })
                    .collect();
                self.v.eq.levels.resize(bars, 0.);
                self.v
                    .eq
                    .spectrum
                    .get_or_insert_with(Default::default)
                    .read(self.player.equalizer(), &edges, &mut self.v.eq.levels);
                self.v.eq.sampled = t;
            }
            ui.ctx.request_repaint_after(Duration::from_secs_f64(
                (period - (t - self.v.eq.sampled)).max(0.001),
            ));
            let step = graph.width() / bars as f32;
            let mut p = ui.painter();
            for (i, &v) in self.v.eq.levels.iter().enumerate() {
                if v < 0.015 {
                    continue;
                }
                let h = graph.height() * v;
                let b = rect(
                    graph.left() + (i as f32 + 0.14) * step,
                    graph.bottom() - h,
                    step * 0.72,
                    h,
                );
                p.gradient(
                    b,
                    Corner::Capsule,
                    tint(i as f32 / bars as f32).fade(0.23 * dim),
                    ACCENT.fade(0.025),
                    vec2(0., 1.),
                );
            }
        } else {
            self.v.eq.levels.clear()
        }
        if self.v.eq.response {
            let rate = self.player.equalizer().sample_rate();
            if !matches!(&self.v.eq.measured,Some((c,hz,_)) if c==cfg && *hz==rate) {
                let freqs: Vec<_> = (0..=256).map(|k| log_hz(k as f32 / 256.)).collect();
                let mut values = vec![0.; freqs.len()];
                cfg.response_db(rate as f32, &freqs, &mut values);
                self.v.eq.measured = Some((*cfg, rate, values));
            }
            if let Some((_, _, values)) = &self.v.eq.measured {
                response_plot(ui, graph, values, dim);
            }
            return false;
        }
        for i in -2..=2 {
            let y = mid - i as f32 * 6. * scale;
            ui.painter().line(
                vec2(graph.left(), y),
                vec2(graph.right(), y),
                1.,
                Color::white(if i == 0 { 0.2 } else { 0.065 }),
            );
            center(
                ui,
                rect(a.left() + 3., y - 10., 31., 20.),
                ["−12", "−6", "0", "+6", "+12"][(i + 2) as usize],
                11.,
                Weight::Medium,
                MUTED,
            );
        }
        center(
            ui,
            sub(a, 1., 7., 35., 21.),
            "dB",
            11.,
            Weight::Medium,
            FAINT,
        );
        center(
            ui,
            sub(a, 1., 204., 35., 21.),
            tr("Hz"),
            11.,
            Weight::Medium,
            FAINT,
        );
        for (k, &i) in indices.iter().enumerate() {
            let x = graph.left() + (k as f32 + 0.5) * dx;
            let id = ui.make_id(("eq-point", i));
            let hit = Rect::from_center_size(vec2(x, mid), vec2(dx - 1., graph.height() + 25.));
            let r = ui.interact(id, hit, Sense::Drag);
            ui.ctx.focusable(id);
            if r.pressed {
                self.v.eq.ignore_drag =
                    (r.double_clicked && self.v.eq.last_press == Some(i)).then_some(i);
                self.v.eq.last_press = Some(i);
            }
            let mut v = cfg.gains[i];
            if r.secondary_clicked || (r.held && self.v.eq.ignore_drag == Some(i)) {
                v = 0.;
            } else if r.held || r.pressed {
                if let Some(pointer) = r.pointer {
                    v = (mid - pointer.y) / scale;
                }
            }
            if r.focused && ui.enabled {
                if ui.ctx.input.take_key(Key::Up) || ui.ctx.input.take_key(Key::Right) {
                    v += 0.5;
                }
                if ui.ctx.input.take_key(Key::Down) || ui.ctx.input.take_key(Key::Left) {
                    v -= 0.5;
                }
                if ui.ctx.input.take_key(Key::Delete) {
                    v = 0.;
                }
            }
            if let Some(number) = ui.ctx.take_access_number(id).filter(|_| ui.enabled) {
                v = number as f32;
            }
            v = (v.clamp(-EQ_MAX_DB, EQ_MAX_DB) * 2.).round() * 0.5;
            if v != cfg.gains[i] {
                cfg.gains[i] = v;
                changed = true;
            }
            if let Some(n) = ui.access(id, rust_glass::accessibility::Role::Slider, hit) {
                n.label(tf(
                    "{rate} Hz equalizer",
                    &[("rate", &PRO_FREQ[i].to_string())],
                ))
                .numeric(v as f64, -EQ_MAX_DB as f64, EQ_MAX_DB as f64, Some(0.5));
            }
            *held |= r.held;
            if r.hovered || r.held {
                ui.ctx.cursor = rust_glass::context::Cursor::Grab;
            }
            ui.focus_ring(id, hit, 10.);
            let hot = ui
                .ctx
                .animate_bool(id.with("hover"), r.hovered || r.held, Tuning::SNAP);
            hover[k] = hot;
            let value_id = id.with("db");
            if r.held {
                ui.ctx.set(value_id, rust_glass::animation::Spring::new(v));
            }
            let value = ui.ctx.animate(value_id, v, Tuning::new(0.26, 0.87));
            let y = mid - value * scale;
            points[k] = vec2(x, y);
            let hue = tint(k as f32 / (count - 1) as f32);
            let mut p = ui.painter();
            p.line(
                vec2(x, graph.top()),
                vec2(x, graph.bottom()),
                1.,
                Color::white(0.048 + hot * 0.12),
            );
            if (y - mid).abs() > 1. {
                p.line(
                    vec2(x, mid),
                    vec2(x, y),
                    2.,
                    hue.fade((0.23 + hot * 0.4) * dim),
                );
            }
            let size = if dx < 43. { 10.5 } else { 12.5 };
            let label = if v.abs() < 0.05 {
                "0".to_string()
            } else {
                format!("{v:+}")
            };
            center(
                ui,
                rect(x - dx / 2., a.top() + 7., dx, 21.),
                &label,
                size,
                Weight::Semibold,
                if v == 0. { MUTED } else { hue.lerp(WHITE, 0.4) }.fade(dim),
            );
            center(
                ui,
                rect(x - dx / 2., a.top() + 204., dx, 21.),
                LABELS[i],
                size,
                Weight::Medium,
                muted_color().lerp(WHITE, hot),
            );
        }
        curve(ui, &points[..count], &hover, dim, dx);
        changed
    }
}
fn undo_button(ui: &mut Ui, a: Rect, redo: bool) -> bool {
    let label = if redo { tr("Redo") } else { tr("Undo") };
    let (r, hot) = hit(ui, "eq-undo", a, label);
    let scale = (1. - 0.1 * press(ui, &r)) * if redo { -1. } else { 1. };
    let point = |x: f32, y: f32| a.center() + vec2(x * scale, y);
    let c = muted_color().lerp(WHITE, hot);
    let mut p = ui.painter();
    p.fill(a, Corner::Capsule, Color::white(0.1 * hot));
    for (x, y) in [(-3., -8.), (-3., 0.), (2., -4.)] {
        p.line(point(-7., -4.), point(x, y), 1.9, c);
    }
    let mut prev = point(2., -4.);
    for i in 1..=12 {
        let t = std::f32::consts::PI * i as f32 / 12.;
        let next = point(2. + 5. * t.sin(), 1. - 5. * t.cos());
        p.line(prev, next, 1.9, c);
        prev = next;
    }
    p.line(prev, point(-4., 6.), 1.9, c);
    if r.hovered {
        tooltip(ui.ctx, r.id, a, label)
    }
    r.clicked()
}
fn log_hz(t: f32) -> f32 {
    20. * 1000f32.powf(t)
}
fn response_plot(ui: &mut Ui, g: Rect, values: &[f32], dim: f32) {
    let span = (values.iter().map(|v| v.abs()).fold(6., f32::max) / 6.).ceil() * 6.;
    let y = |v: f32| g.center().y - v / span * g.height() * 0.5;
    for i in -2..=2 {
        let v = i as f32 * span / 2.;
        let label = if i == 0 { "0".into() } else { format!("{v:+}") };
        ui.painter().line(
            vec2(g.left(), y(v)),
            vec2(g.right(), y(v)),
            1.,
            Color::white(if i == 0 { 0.22 } else { 0.08 }),
        );
        center(
            ui,
            rect(g.left() - 35., y(v) - 10., 34., 20.),
            &label,
            11.,
            Weight::Medium,
            MUTED,
        );
    }
    for f in [
        20., 50., 100., 200., 500., 1000., 2000., 5000., 10000., 20000.,
    ] {
        let x = g.left() + (f / 20f32).log10() / 3. * g.width();
        let label = if f >= 1000. {
            format!("{}k", f / 1000.)
        } else {
            f.to_string()
        };
        ui.painter().line(
            vec2(x, g.top()),
            vec2(x, g.bottom()),
            1.,
            Color::white(0.06),
        );
        center(
            ui,
            rect(x.min(g.right() - 9.) - 20., g.bottom() + 12., 40., 21.),
            &label,
            11.5,
            Weight::Medium,
            MUTED,
        );
    }
    let point = |i: usize| vec2(g.left() + g.width() * i as f32 / 256., y(values[i]));
    let mut p = ui.painter();
    for i in 1..values.len() {
        let col = tint(i as f32 / 256.);
        p.line(point(i - 1), point(i), 9., col.fade(0.07 * dim));
        p.line(point(i - 1), point(i), 2.6, col.fade(dim));
    }
    let r = ui.interact(ui.make_id("eq-inspect"), g, Sense::Hover);
    if let Some(pos) = r.pointer.filter(|_| r.hovered) {
        let i = (((pos.x - g.left()) / g.width()).clamp(0., 1.) * 256.).round() as usize;
        let v = point(i);
        ui.painter().line(
            vec2(v.x, g.top()),
            vec2(v.x, g.bottom()),
            1.,
            Color::white(0.36),
        );
        ui.painter().fill(
            Rect::from_center_size(v, Vec2::splat(11.)),
            Corner::Capsule,
            WHITE,
        );
        let label = format!(
            "{:.0} Hz   ·   {:+.2} dB",
            log_hz(i as f32 / 256.),
            values[i]
        );
        center(
            ui,
            rect(g.left(), g.top() - 36., g.width(), 24.),
            &label,
            14.,
            Weight::Semibold,
            WHITE,
        );
    } else {
        center(
            ui,
            rect(g.left(), g.top() - 36., g.width(), 24.),
            tr("Hover to inspect gain"),
            13.,
            Weight::Medium,
            MUTED,
        );
    }
}
fn tint(t: f32) -> Color {
    let sky = Color::hex(0xc2dff8);
    if t < 0.5 {
        Color::hex(0x65ded5).lerp(sky, t * 2.)
    } else {
        sky.lerp(Color::hex(0xd4c6ff), 2. * t - 1.)
    }
}
fn frequency(indices: &[usize], x: f32) -> f32 {
    let i = (x.floor().max(0.) as usize).min(indices.len() - 2);
    let a = PRO_FREQ[indices[i]];
    let b = PRO_FREQ[indices[i + 1]];
    (a * (b / a).powf(x - i as f32)).clamp(16., 22000.)
}
fn curve(ui: &mut Ui, points: &[Vec2], hover: &[f32], dim: f32, dx: f32) {
    let n = points.len();
    let mut p = ui.painter();
    let slope = |i: usize| {
        if i == 0 || i + 1 == n {
            return 0.;
        }
        let a = points[i].y - points[i - 1].y;
        let b = points[i + 1].y - points[i].y;
        if a * b <= 0. {
            0.
        } else {
            2. * a * b / (a + b)
        }
    };
    // Monotone cubic interpolation through the editable gains.
    let steps = ((dx / 7.).ceil() as usize).clamp(9, 36);
    for (i, pair) in points.windows(2).enumerate() {
        let a = pair[0];
        let b = pair[1];
        let mut prev = a;
        for j in 1..=steps {
            let t = j as f32 / steps as f32;
            let y = a.y
                + (b.y - a.y) * t * t * (3. - 2. * t)
                + t * (1. - t) * ((1. - t) * slope(i) - t * slope(i + 1));
            let next = vec2(a.x + t * (b.x - a.x), y);
            let hue = tint((i as f32 + t) / (n - 1) as f32);
            p.line(prev, next, 8., hue.fade(0.065 * dim));
            p.line(prev, next, 2.7, hue.fade(dim));
            prev = next;
        }
    }
    for (i, &pt) in points.iter().enumerate() {
        let h = hover[i];
        let hue = tint(i as f32 / (n - 1) as f32);
        let knob = Rect::from_center_size(pt, Vec2::splat(15. + 4. * h));
        p.shadow(
            knob,
            Corner::Capsule,
            11. + h * 4.,
            hue.fade((0.42 + h * 0.25) * dim),
        );
        p.fill(
            knob.shrink(-4. - 2. * h),
            Corner::Capsule,
            hue.fade((0.13 + 0.16 * h) * dim),
        );
        p.gradient(
            knob,
            Corner::Capsule,
            WHITE.fade(dim),
            hue.lerp(WHITE, 0.48).fade(dim),
            vec2(0., 1.),
        );
        p.stroke(knob, Corner::Capsule, 1., WHITE.fade(dim));
    }
}

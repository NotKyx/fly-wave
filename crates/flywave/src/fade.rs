//! Crossfade in Settings. The value is the account's: Spotify can change it at
//! any time, so nothing about it is saved here.
use super::*;
use crossfade::{Crossfade, MAX_SECONDS};

#[derive(Default)]
pub struct Fade {
    /// `None` until Spotify says it, which is not the same as off.
    shown: Option<Crossfade>,
    /// Counts the changes made here, so that older answers are left out.
    moves: u64,
    held: bool,
    unsaved: bool,
    saving: bool,
    /// When the setting was last drawn and last asked for.
    drawn: Option<Instant>,
    asked: Option<Instant>,
}

impl Fade {
    fn change(&mut self, value: Crossfade) {
        self.shown = Some(value);
        self.moves += 1;
        self.unsaved = true;
    }
    /// What has to go to Spotify now: one at a time, and only once let go.
    fn take(&mut self) -> Option<Crossfade> {
        if self.held || self.saving || !std::mem::take(&mut self.unsaved) {
            return None;
        }
        self.saving = true;
        self.shown
    }
    /// Whether it has to be read again: Spotify did not take it.
    fn saved(&mut self, done: bool) -> bool {
        // What was asked for before this can say the old value.
        self.moves += 1;
        self.saving = false;
        let lost = !done && !self.unsaved;
        if lost {
            self.shown = None;
        }
        lost
    }
    fn read(&mut self, moves: u64, value: Option<Crossfade>) {
        if moves == self.moves && !self.saving {
            self.shown = value.or(self.shown);
        }
    }
    pub fn on_screen(&self) -> bool {
        self.drawn.is_some_and(|t| t.elapsed() < Duration::from_secs(2))
    }
    /// Whether to ask for it: when Settings opens, and later if it failed.
    fn due(&mut self, now: Instant) -> bool {
        let since = |t: Option<Instant>| t.map(|t| now.duration_since(t).as_secs());
        let opened = since(self.drawn).is_none_or(|s| s >= 2);
        self.drawn = Some(now);
        opened || self.shown.is_none() && since(self.asked).is_none_or(|s| s >= 10)
    }
}

impl Desk {
    pub fn load_crossfade(&mut self) {
        self.v.fade.asked = Some(Instant::now());
        self.jobs.load_crossfade(self.v.fade.moves);
    }
    pub fn crossfade_read(&mut self, moves: u64, value: Option<Crossfade>) {
        self.v.fade.read(moves, value);
    }
    pub fn crossfade_saved(&mut self, done: bool, ctx: &mut Context) {
        if self.v.fade.saved(done) {
            ctx.toast(Some(Icon::Warning), tr("Couldn’t change the crossfade. Try again."));
            self.load_crossfade();
        }
        self.save_crossfade();
    }
    fn save_crossfade(&mut self) {
        if let Some(value) = self.v.fade.take() {
            self.jobs.save_crossfade(value);
        }
    }

    /// A switch and, while it is on, how many seconds below it. Only Spotify's
    /// player follows it.
    pub fn crossfade_setting(&mut self, ui: &mut Ui) {
        if !self.hosted() {
            return;
        }
        if self.v.fade.due(Instant::now()) {
            self.load_crossfade();
        }
        let known = self.v.fade.shown;
        let now = known.unwrap_or_default();
        let note = tr("Sets how long songs fade and overlap. It is the same setting as in Spotify, so it changes there too. Requires Spotify Premium.");
        let words = ui.available_width() - 115.;
        let style = TextStyle::new(13.).wrap(words);
        let below = ui.layout_text(note, &style).size.y.ceil();
        let top = below + 49.;
        let a = row(ui, if now.on { top + 40. } else { top });
        ui.painter().fill(a, wing(13.), petrol().fade(0.5));
        text(ui, sub(a, 15., 11., words, 24.), tr("Crossfade"), 15., Weight::Medium, text_color());
        ui.in_rect("crossfade-note", sub(a, 15., 36., words, below), |ui| {
            ui.styled_text(note, style, muted_color())
        });
        let mut next = now;
        let switch = sub(a, a.width() - 70., ((top - 28.) * 0.5).round(), 56., 28.);
        ui.in_rect("crossfade-on", switch, |ui| {
            ui.add_enabled(known.is_some(), |ui| {
                ui.add(Toggle::new(&mut next.on).name(tr("Crossfade")).tint(accent_color()).scale(0.86))
            })
        });
        self.v.fade.held = false;
        if now.on {
            let mut seconds = now.seconds as f32;
            let b = sub(a, 15., top - 4., a.width() - 85., 32.);
            let r = ui.in_rect("crossfade", b, |ui| {
                ui.add(
                    Slider::new(&mut seconds, 1.0..=MAX_SECONDS as f32)
                        .step(1.)
                        .scale(0.59)
                        .width(b.width())
                        .tint(accent_color())
                        .thumb_color(sky())
                        .track_color(sky().fade(0.2)),
                )
            });
            self.v.fade.held = r.held;
            next.seconds = seconds.round() as u8;
            let label = sub(a, a.width() - 58., top, 44., 24.);
            text(ui, label, &format!("{} s", next.seconds), 13., Weight::Medium, text_color());
        }
        if next != now && known.is_some() {
            self.v.fade.change(next);
        }
        self.save_crossfade();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn at(on: bool, seconds: u8) -> Crossfade {
        Crossfade { on, seconds }
    }

    #[test]
    fn it_shows_what_the_account_has() {
        let mut f = Fade::default();
        f.read(0, None);
        assert_eq!(f.shown, None, "not known is not off");
        f.read(0, Some(at(true, 12)));
        // Turned off in Spotify.
        f.read(0, Some(at(false, 12)));
        assert_eq!(f.shown, Some(at(false, 12)));
        f.read(0, None);
        assert_eq!(f.shown, Some(at(false, 12)), "no network changes nothing");
        assert_eq!(f.take(), None, "reading must not write");
    }

    #[test]
    fn the_slider_is_saved_once_when_let_go() {
        let mut f = Fade::default();
        f.read(0, Some(at(true, 5)));
        f.held = true;
        for seconds in [6, 7, 8] {
            f.change(at(true, seconds));
            assert_eq!(f.take(), None);
        }
        // Asked for before it was moved.
        f.read(0, Some(at(true, 5)));
        f.held = false;
        assert_eq!(f.take(), Some(at(true, 8)));
        assert_eq!(f.take(), None);
        // Its own echo can still bring the value from before.
        f.read(f.moves, Some(at(true, 5)));
        assert_eq!(f.shown, Some(at(true, 8)));
        // Changed again meanwhile: it goes after the first one.
        f.change(at(false, 8));
        assert_eq!(f.take(), None);
        assert!(!f.saved(true));
        assert_eq!(f.take(), Some(at(false, 8)));
        let before = f.moves;
        assert!(!f.saved(true));
        f.read(before, Some(at(true, 8)));
        assert_eq!(f.shown, Some(at(false, 8)));
    }

    #[test]
    fn a_change_that_failed_is_not_shown_as_done() {
        let mut f = Fade::default();
        f.read(0, Some(at(false, 5)));
        f.change(at(true, 5));
        assert!(f.take().is_some() && f.saved(false));
        assert_eq!(f.shown, None);
        f.read(f.moves, Some(at(false, 5)));
        assert_eq!(f.shown, Some(at(false, 5)));
    }

    #[test]
    fn it_is_asked_for_when_settings_open() {
        let mut f = Fade::default();
        let start = Instant::now();
        let after = |s| start + Duration::from_secs(s);
        assert!(f.due(start));
        f.asked = Some(start);
        assert!(!f.due(after(1)));
        f.shown = Some(at(true, 5));
        for s in 2..30 {
            assert!(!f.due(after(s)), "not again and again");
        }
        assert!(f.due(after(60)));
        f.shown = None;
        f.asked = Some(after(60));
        assert!(!f.due(after(61)));
        assert!((62..=70).any(|s| f.due(after(s))));
    }
}

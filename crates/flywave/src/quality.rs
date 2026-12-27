//! Keeps the chosen sound quality with Spotify too, once for every change: one
//! made later in another Spotify app, for this device, then stays.
use super::*;

/// What is under way with Spotify.
#[derive(Default)]
pub struct Keeping {
    level: u8,
    sending: bool,
    failed: u32,
    at: Option<Instant>,
}

impl Keeping {
    /// Whether to send `level` now: one at a time, and three tries.
    fn due(&mut self, level: u8, now: Instant) -> bool {
        if self.sending {
            return false;
        }
        if self.level != level {
            *self = Self { level, ..Self::default() };
        }
        let soon = self.at.is_some_and(|t| now.duration_since(t) < Duration::from_secs(30));
        if self.failed >= 3 || soon && self.failed > 0 {
            return false;
        }
        (self.sending, self.at) = (true, Some(now));
        true
    }
    fn done(&mut self, taken: bool) {
        self.sending = false;
        self.failed = if taken { 0 } else { self.failed + 1 };
    }
}

/// The level to send for `device`, unless Spotify has it already. A device it
/// was never told about is as Spotify made it, which is level 0.
fn untold(sent: &(String, u8), device: &str, level: u8) -> Option<u8> {
    let known = if sent.0 == device { sent.1 } else { 0 };
    (known != level).then_some(level)
}

impl Desk {
    pub fn keep_quality(&mut self) {
        let own = &self.v.soloist;
        if !self.hosted() || own.state != soloist::State::Ready || own.device_id.is_empty() {
            return;
        }
        let level = soloist::kept_level(self.extra.lossless, self.extra.audio_quality);
        let Some(level) = untold(&self.extra.quality_sent, &own.device_id, level) else {
            return;
        };
        if self.v.keeping.due(level, Instant::now()) {
            self.jobs.save_quality(own.device_id.clone(), level);
        }
    }
    pub fn quality_kept(&mut self, device: String, level: u8, taken: bool) {
        self.v.keeping.done(taken);
        if taken {
            self.extra.quality_sent = (device, level);
            self.save();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_is_sent_once() {
        let new = (String::new(), 0);
        assert_eq!(untold(&new, "own", 0), None, "nothing was chosen");
        assert_eq!(untold(&new, "own", 6), Some(6));
        let sent = ("own".to_owned(), 6);
        assert_eq!(untold(&sent, "own", 6), None);
        assert_eq!(untold(&sent, "own", 0), Some(0), "back to what Spotify chooses");
        // Set up again it is another device, which knows nothing.
        assert_eq!(untold(&sent, "other", 6), Some(6));
        assert_eq!(untold(&sent, "other", 0), None);
    }

    #[test]
    fn what_spotify_does_not_take_is_tried_a_few_times() {
        let start = Instant::now();
        let after = |s| start + Duration::from_secs(s);
        let mut k = Keeping::default();
        assert!(k.due(4, start) && !k.due(4, after(60)), "one at a time");
        k.done(false);
        assert!(!k.due(4, after(1)) && k.due(4, after(31)));
        k.done(false);
        assert!(k.due(4, after(62)));
        k.done(false);
        assert!(!k.due(4, after(600)), "not again and again");
        assert!(k.due(6, after(601)), "another choice goes at once");
        k.done(true);
        assert!(k.due(4, after(602)));
    }
}

//! The private session. Spotify takes it but does not say whether it is on, so
//! only the one that was started here is shown, until it ends by itself, it is
//! turned off or the app closes.
use super::*;
use flywave_core::private::{self, LASTS};

/// How long the app waits for the answer when it closes.
const PARTING: Duration = Duration::from_secs(3);

/// Whether one that was to end then, in Unix seconds, is still on.
fn lasts(until: u64, now: u64) -> bool {
    until > now
}

impl Jobs {
    pub fn private_session(&self, on: bool) {
        let j = self.clone();
        tokio::spawn(async move {
            let set = |on| tokio::time::timeout(Duration::from_secs(15), private::set(&j.api, on));
            let taken = matches!(set(on).await, Ok(Ok(())));
            if on && !taken {
                // It may be on although the answer was lost.
                let _ = set(false).await;
            }
            j.send(Event::Private(on, taken))
        });
    }
}

impl Desk {
    pub fn private_on(&self) -> bool {
        lasts(self.extra.private_until, session::now_ms() / 1000)
    }
    pub fn set_private(&mut self, on: bool) {
        if self.v.going_private.is_none() {
            self.v.going_private = Some(on);
            self.jobs.private_session(on)
        }
    }
    /// One that was on when the app ended in a hurry is not left on.
    pub fn end_old_private(&mut self) {
        if self.private_on() {
            self.set_private(false)
        }
    }
    pub fn private_set(&mut self, ctx: &mut Context, on: bool, taken: bool) {
        self.v.going_private = None;
        if !taken {
            ctx.toast(Some(Icon::Warning), tr("Couldn’t change the private session. Try again."));
            return;
        }
        self.extra.private_until = if on { session::now_ms() / 1000 + LASTS } else { 0 };
        self.save();
        ctx.toast(Some(Icon::Eye), if on { tr("Private session on") } else { tr("Private session off") });
    }
    /// Spotify ends it by itself after some hours.
    pub fn private_tick(&mut self, ctx: &mut Context) {
        if self.extra.private_until != 0 && !self.private_on() {
            self.extra.private_until = 0;
            self.save();
            ctx.toast(Some(Icon::Eye), tr("Private session off"));
        }
    }
    /// Before the app closes. Without an answer it is tried again next time.
    pub fn leave_private(&mut self) {
        // One that is on its way counts too.
        if !self.private_on() && self.v.going_private != Some(true) {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let api = self.jobs.api.clone();
        tokio::spawn(async move {
            if private::set(&api, false).await.is_ok() {
                let _ = tx.send(());
            }
        });
        self.extra.private_until = match rx.recv_timeout(PARTING) {
            Ok(()) => 0,
            Err(_) => self.extra.private_until.max(session::now_ms() / 1000 + LASTS),
        };
    }
    pub fn private_setting(&mut self, ui: &mut Ui) {
        let on = self.v.going_private.unwrap_or_else(|| self.private_on());
        let note = tr("Your followers don’t see what you play, and it doesn’t change your recommendations. Your own history still keeps it. It covers your whole account and ends after 6 hours or when you close Fly Wave. One started on another device isn’t shown here.");
        if self.switch_note(ui, tr("Private session"), note, on) {
            self.set_private(!on)
        }
    }
}

#[test]
fn a_private_session_ends_by_itself() {
    let now = 1_800_000_000;
    assert!(!lasts(0, now), "never started");
    assert!(lasts(now + LASTS, now) && lasts(now + LASTS, now + LASTS - 1));
    assert!(!lasts(now + LASTS, now + LASTS));
}

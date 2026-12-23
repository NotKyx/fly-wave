//! The first-run screen: gets music playing before anything else. Accounts that
//! Spotify lets play directly never see it. The rest need Soloist, Spotify's own
//! player: a personal key, and choosing it once from a Spotify app, which is the
//! only way Soloist signs in.

use super::*;
use soloist::State;
use updater::{update_primary, update_secondary};

/// A phone opens this in the Spotify app, with something to play.
const PLAYLIST: &str = "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M";
/// The QR code of `https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M`,
/// one number per row and the lowest bit on the left.
const QR: [u64; 33] = [
    0x1fcdd2c7f, 0x10527e841, 0x174bca75d, 0x174c9415d, 0x17434b35d, 0x10517cb41, 0x1fd55557f,
    0x608900, 0x7d4be87d, 0x16def15ae, 0x53119a5c, 0x70e0d38f, 0xbbfe9e73, 0x1a233f0a3, 0xa63215c5,
    0x5f3924af, 0x13b5a7656, 0x1ecbd2727, 0xd800df7f, 0x1fa398a23, 0x326108ff, 0x14bdeafbf,
    0xa751e4f9, 0x5ef8d385, 0x13f46b36d, 0x1d17f7300, 0xd5d0de7f, 0xf1e0a141, 0x13f6c995d,
    0x1f337bf5d, 0x2f720d5d, 0x75216241, 0x8dcb777f,
];
const PATIENCE: Duration = Duration::from_secs(12);
const HELP_AFTER: f64 = 8.;
/// How long each piece of help stays.
const HELP_TURN: f64 = 9.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Checking,
    Key,
    Preparing,
    Pair,
    Broken,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Later,
    GetKey,
    PasteKey,
    OpenSpotify,
    Retry,
    Finish,
}

#[derive(Default)]
pub struct Guide {
    started: bool,
    open: bool,
    /// The listener had something to do, so the end is worth telling.
    guided: bool,
    page_opened: bool,
    key_sent: bool,
    probe: Option<(Instant, mpsc::Receiver<Option<bool>>)>,
    since: Option<f64>,
    shown: Option<(Step, f64)>,
    /// Whether this computer has the Spotify app.
    desktop: bool,
}

impl Guide {
    /// Whether the player is being set up right now.
    pub fn pairing(&self) -> bool {
        self.open && self.guided
    }
    fn step(&self, hosted: bool, state: State) -> Step {
        if self.probe.is_some() {
            return Step::Checking;
        }
        if !hosted {
            return Step::Key;
        }
        match state {
            State::Off | State::Starting if !self.guided => Step::Checking,
            State::Off | State::Downloading | State::NeedsKey if !self.key_sent => Step::Key,
            State::Off | State::Downloading | State::NeedsKey | State::Starting => Step::Preparing,
            State::BadKey => Step::Key,
            State::Pairing => Step::Pair,
            State::NoDownload | State::Offline | State::Failed => Step::Broken,
            State::Ready => Step::Done,
        }
    }
}

#[cfg(windows)]
fn has_desktop_app() -> bool {
    windows_registry::CLASSES_ROOT
        .open(r"spotify\shell\open\command")
        .is_ok()
}
#[cfg(not(windows))]
fn has_desktop_app() -> bool {
    false
}

impl Desk {
    /// Shows the guide again, such as after a song that cannot play yet.
    pub fn open_guide(&mut self) {
        let g = &mut self.v.guide;
        if !g.open {
            *g = Guide {
                started: true,
                open: true,
                guided: true,
                key_sent: soloist::configured(),
                desktop: has_desktop_app(),
                ..Default::default()
            };
        }
    }

    pub fn guide_tick(&mut self, ctx: &mut Context) {
        if !soloist::SUPPORTED {
            return;
        }
        if !self.v.guide.started {
            self.v.guide.started = true;
            if !self.extra.player_settled && !cfg!(test) {
                self.v.guide.open = true;
                self.v.guide.key_sent = soloist::configured();
                self.v.guide.desktop = has_desktop_app();
                if !self.hosted() {
                    self.v.guide.probe = Some((Instant::now(), self.player.check_access()));
                }
            }
        }
        if let Some((at, answer)) = &self.v.guide.probe {
            ctx.request_repaint_after(Duration::from_millis(100));
            let answer = match answer.try_recv() {
                Ok(answer) => answer,
                Err(mpsc::TryRecvError::Empty) if at.elapsed() < PATIENCE => return,
                Err(_) => None,
            };
            self.v.guide.probe = None;
            if answer == Some(true) {
                self.settle_player();
                self.v.guide.open = false;
            }
        }
        if self.hosted() && self.v.soloist.state == State::Ready {
            if !self.extra.player_settled {
                self.settle_player();
            }
            if !self.v.guide.guided {
                self.v.guide.open = false;
            }
        }
    }

    fn settle_player(&mut self) {
        self.extra.player_settled = true;
        self.save();
    }

    /// Draws the guide in place of the app. Returns whether it is open.
    pub fn guide(&mut self, ctx: &mut Context, g: ImageId) -> bool {
        if !self.v.guide.open {
            return false;
        }
        background(ctx, g, 0x1fa39b);
        let state = self.v.soloist.state;
        let step = self.v.guide.step(self.hosted(), state);
        if !matches!(step, Step::Checking | Step::Preparing | Step::Done) {
            self.v.guide.guided = true;
        }
        let message = self.soloist_message();
        let act = draw(ctx, &mut self.v.guide, step, state, message);
        match act {
            Some(Act::Later) => {
                self.settle_player();
                self.v.guide.open = false;
            }
            Some(Act::GetKey) => {
                self.v.guide.page_opened = true;
                ctx.host_commands
                    .push(rust_glass::context::HostCommand::OpenUrl(
                        soloist::KEY_PAGE.into(),
                    ));
                // Downloads while the listener creates the key.
                if !self.hosted() {
                    self.set_soloist(true);
                }
            }
            Some(Act::PasteKey) => {
                if !self.hosted() {
                    self.set_soloist(true);
                }
                if self.paste_soloist_key(ctx) {
                    self.v.guide.key_sent = true;
                }
            }
            Some(Act::OpenSpotify) => {
                let _ = std::process::Command::new("explorer").arg(PLAYLIST).spawn();
            }
            Some(Act::Retry) => self.soloist.retry(),
            Some(Act::Finish) => self.v.guide.open = false,
            None => {}
        }
        true
    }
}

fn draw(
    ctx: &mut Context,
    guide: &mut Guide,
    step: Step,
    state: State,
    message: &str,
) -> Option<Act> {
    let t = if ctx.theme.reduce_motion {
        1.
    } else {
        stage::phase(ctx.time, *guide.since.get_or_insert(ctx.time), 0.36)
    };
    if t < 1. {
        ctx.request_repaint();
    }
    let since = match guide.shown {
        Some((shown, at)) if shown == step => at,
        _ => ctx.time,
    };
    guide.shown = Some((step, since));
    let waited = ctx.time - since;
    let size = vec2(
        (ctx.screen.width() - 60.).clamp(640., 780.),
        (ctx.screen.height() - 64.).clamp(470., 560.),
    );
    let mut act = None;
    welcome_panel("guide", ctx.screen, size, t, 8.).show(ctx, |ui| {
        let a = ui.available();
        let w = a.width();
        let foot = a.height() - 58.;
        let (title, subtitle) = match step {
            Step::Checking => (tr("Fly Wave"), tr("Getting your music ready…")),
            Step::Key => (tr("Turn on your music"), tr("Step 1 of 3  ·  Your free Spotify key")),
            Step::Preparing => (
                tr("Setting up the player"),
                tr("Step 2 of 3  ·  Nothing to do here"),
            ),
            Step::Pair => (tr("Connect your Spotify"), tr("Step 3 of 3  ·  Phone on this same Wi-Fi")),
            Step::Broken => (tr("The player isn’t ready"), tr("Your music needs one more try")),
            Step::Done => (tr("All set"), tr("Fly Wave now plays on its own")),
        };
        let busy = matches!(step, Step::Checking | Step::Preparing);
        welcome_header(ui, title, subtitle, t, busy);
        let reached = match step {
            Step::Checking | Step::Broken => 0,
            Step::Key => 1,
            Step::Preparing => 2,
            Step::Pair | Step::Done => 3,
        };
        if reached > 0 {
            for i in 0..3 {
                let bar = sub(a, w * 0.5 - 78. + 54. * i as f32, 138., 48., 4.);
                let color = if i < reached { accent_color() } else { Color::white(0.14) };
                ui.painter().fill(bar, Corner::Capsule, color);
            }
        }
        // Between the header and the buttons.
        let body = sub(a, 0., 158., w, foot - 158. - 14.);
        let secondary = sub(a, 0., foot, 150., 58.);
        let primary = sub(a, 162., foot, w - 162., 58.);
        match step {
            Step::Checking | Step::Preparing => {
                let c = body.center();
                ui.in_rect("busy", Rect::from_center_size(c - vec2(0., 24.), vec2(30., 30.)), |ui| {
                    ui.add(Spinner::new().size(30.));
                });
                if step == Step::Preparing {
                    let line = Rect::from_center_size(c + vec2(0., 20.), vec2(w, 28.));
                    center(ui, line, message, 15., Weight::Medium, WHITE);
                    if update_secondary(ui, secondary, tr("Not now")) {
                        act = Some(Act::Later);
                    }
                }
                ui.ctx.request_repaint_after(Duration::from_millis(100));
            }
            Step::Key => {
                let lines = [
                    tr("Create your key on Spotify’s page. It’s free and takes a minute."),
                    tr("Copy the key."),
                    tr("Come back here and press Paste key."),
                ];
                let gap = ((body.height() - 34.) / 3.).min(58.);
                for (i, line) in lines.into_iter().enumerate() {
                    let slot = sub(body, w * 0.07, gap * i as f32, w * 0.86, gap);
                    // The next thing to do stands out.
                    let next = if guide.page_opened { i > 0 } else { i == 0 };
                    numbered(ui, slot, i + 1, line, next);
                }
                let note = sub(body, 0., body.height() - 28., w, 26.);
                if state == State::BadKey {
                    let text = tr("Spotify didn’t accept that key. Create a new one and try again.");
                    center(ui, note, text, 14., Weight::Semibold, PINK);
                } else {
                    let text = tr("Needs Spotify Premium. Your key stays on this computer.");
                    center(ui, note, text, 13.5, Weight::Regular, MUTED);
                }
                if update_secondary(ui, secondary, tr("Not now")) {
                    act = Some(Act::Later);
                }
                let half = (primary.width() - 12.) * 0.5;
                let get = sub(primary, 0., 0., half, 58.);
                let paste = sub(primary, half + 12., 0., half, 58.);
                let (get, paste) = if guide.page_opened {
                    (
                        ui.in_rect("get", get, |ui| update_secondary(ui, get, tr("Get your key"))),
                        update_primary(ui, paste, tr("Paste key"), false, 0., false),
                    )
                } else {
                    (
                        update_primary(ui, get, tr("Get your key"), false, 0., false),
                        ui.in_rect("paste", paste, |ui| update_secondary(ui, paste, tr("Paste key"))),
                    )
                };
                if get {
                    act = Some(Act::GetKey);
                }
                if paste {
                    act = Some(Act::PasteKey);
                }
            }
            Step::Pair => {
                let column = (w - 32.) / 3.;
                let tall = (body.height() - 64.).min(column).min(196.);
                let lines = [
                    tr("Scan it and play a song (not the DJ)"),
                    tr("Tap this icon"),
                    tr("Choose “Fly Wave”"),
                ];
                for (i, line) in lines.into_iter().enumerate() {
                    let slot = sub(body, (column + 16.) * i as f32, 0., column, body.height());
                    let picture = sub(slot, 0., 0., column, tall);
                    match i {
                        0 => qr(ui, sub(picture, (column - tall) * 0.5, 0., tall, tall)),
                        1 => phone_player(ui, picture),
                        _ => phone_devices(ui, picture),
                    }
                    numbered(ui, sub(slot, 0., tall + 14., column, 34.), i + 1, line, true);
                }
                if update_secondary(ui, secondary, tr("Not now")) {
                    act = Some(Act::Later);
                }
                let wait = if guide.desktop {
                    let half = (primary.width() - 12.) * 0.5;
                    let label = tr("Use Spotify on this PC");
                    let slot = sub(primary, half + 12., 0., half, 58.);
                    if update_primary(ui, slot, label, false, 0., false) {
                        act = Some(Act::OpenSpotify);
                    }
                    sub(primary, 0., 0., half, 58.)
                } else {
                    primary
                };
                waiting(ui, wait, waited);
                ui.ctx.request_repaint_after(Duration::from_millis(100));
            }
            Step::Broken => {
                center(ui, body, message, 15., Weight::Medium, WHITE);
                if update_secondary(ui, secondary, tr("Not now")) {
                    act = Some(Act::Later);
                }
                if update_primary(ui, primary, tr("Try again"), false, 0., false) {
                    act = Some(Act::Retry);
                }
            }
            Step::Done => {
                let c = body.center() - vec2(0., 24.);
                let disc = Rect::from_center_size(c, vec2(64., 64.));
                ui.painter().fill(disc, Corner::Capsule, accent_color().fade(0.16));
                ui.painter().icon(c, 34., Icon::Check, accent_color());
                center(
                    ui,
                    Rect::from_center_size(c + vec2(0., 62.), vec2(w, 28.)),
                    tr("You won’t need your phone or the Spotify app again."),
                    15.,
                    Weight::Medium,
                    WHITE,
                );
                let whole = sub(a, 0., foot, w, 58.);
                if update_primary(ui, whole, tr("Start listening"), false, 0., false) {
                    act = Some(Act::Finish);
                }
            }
        }
    });
    act
}

fn numbered(ui: &mut Ui, a: Rect, n: usize, line: &str, bright: bool) {
    let color = if bright { text_color() } else { muted_color() };
    let style = TextStyle::new(15.5).weight(Weight::Medium).wrap(a.width() - 46.);
    let height = ui.layout_text(line, &style).size.y;
    let badge = sub(a, 0., 0., 30., 30.);
    ui.painter().fill(badge, Corner::Capsule, accent_color().fade(if bright { 0.2 } else { 0.1 }));
    let digit = n.to_string();
    center(ui, badge, &digit, 14., Weight::Bold, accent_color());
    // One line sits level with the number; two start a little above it.
    let top = ((30. - height) * 0.5).max(-4.);
    ui.in_rect(("line", n), sub(a, 46., top, a.width() - 46., height + 2.), |ui| {
        ui.styled_text(line, style, color);
    });
}

fn waiting(ui: &mut Ui, a: Rect, waited: f64) {
    let line = if waited < HELP_AFTER {
        tr("Waiting for Spotify…")
    } else {
        match ((waited - HELP_AFTER) / HELP_TURN) as usize % 3 {
            // Spotify's app offers no other device while its DJ plays.
            0 => tr("Says it’s unavailable? Play a normal song, not the DJ."),
            // It can still list a Fly Wave from before a new setup.
            1 => tr("Still the same? Close Spotify on your phone and open it again."),
            _ => tr("Not in the list? Allow the local network for Spotify and Fly Wave."),
        }
    };
    let style = TextStyle::new(13.5).weight(Weight::Medium).wrap(a.width() - 44.);
    let size = ui.layout_text(line, &style).size;
    let left = a.left() + ((a.width() - size.x - 34.) * 0.5).max(0.);
    let spin = rect(left, a.center().y - 10., 20., 20.);
    ui.in_rect("wait", spin, |ui| {
        ui.add(Spinner::new().size(20.));
    });
    let text = rect(left + 34., a.center().y - size.y * 0.5, size.x + 2., size.y + 2.);
    ui.in_rect("wait-text", text, |ui| {
        ui.styled_text(line, style, muted_color());
    });
}

/// The dark screen of the drawn phones, whatever the theme.
fn phone_screen(ui: &mut Ui, a: Rect) {
    let mut p = ui.painter();
    p.fill(a, 18., Color::hex(0x101b1f));
    p.stroke(a, 18., 1., Color::white(0.1));
}

/// Where to look: a ring in the app's color.
fn ring(ui: &mut Ui, c: Vec2, size: f32) {
    let mut p = ui.painter();
    let circle = |s: f32| Rect::from_center_size(c, vec2(s, s));
    p.fill(circle(size + 12.), Corner::Capsule, accent_color().fade(0.16));
    p.fill(circle(size), Corner::Capsule, Color::hex(0x101b1f));
    p.stroke(circle(size), Corner::Capsule, 2.5, accent_color());
}

/// Spotify's sign for speakers, `h` points tall.
fn speaker(ui: &mut Ui, c: Vec2, h: f32, color: Color) {
    let s = h / 60.;
    let mut p = ui.painter();
    let case = Rect::from_center_size(c, vec2(36., 54.) * s);
    p.stroke(case, 6. * s, 6. * s, color);
    p.fill(Rect::from_center_size(c - vec2(0., 14.) * s, vec2(8., 8.) * s), Corner::Capsule, color);
    p.stroke(Rect::from_center_size(c + vec2(0., 8.) * s, vec2(15., 15.) * s), Corner::Capsule, 5.5 * s, color);
}

/// Spotify's sign for other devices: a speaker before a screen.
fn devices(ui: &mut Ui, c: Vec2, h: f32, color: Color) {
    let s = h / 60.;
    speaker(ui, c + vec2(14., 0.) * s, h, color);
    let at = |x: f32, y: f32| c + vec2(x, y) * s;
    let mut p = ui.painter();
    for (from, to) in [
        (at(-17., -27.), at(-32., -27.)),
        (at(-32., -27.), at(-32., 9.)),
        (at(-32., 9.), at(-17., 9.)),
        (at(-23., 27.), at(-17., 27.)),
    ] {
        p.line(from, to, 6. * s, color);
    }
}

/// The song at the bottom of Spotify's phone app, and the button to tap.
fn phone_player(ui: &mut Ui, a: Rect) {
    phone_screen(ui, a);
    let bar = sub(a, 10., a.height() - 74., a.width() - 20., 58.);
    let c = vec2(bar.right() - 56., bar.center().y);
    {
        let mut p = ui.painter();
        let faint = Color::white(0.07);
        let rows = ((bar.top() - a.top() - 14.) / 34.).floor() as usize;
        for i in 0..rows {
            let y = 16. + 34. * i as f32;
            p.fill(sub(a, 16., y, 24., 24.), 6., faint);
            p.fill(sub(a, 50., y + 3., a.width() * 0.42, 6.), 3., faint);
            p.fill(sub(a, 50., y + 14., a.width() * 0.26, 6.), 3., faint);
        }
        p.fill(bar, 12., Color::white(0.12));
        p.fill(sub(bar, 10., 11., 36., 36.), 7., accent_color().fade(0.55));
        let room = c.x - 32. - bar.left() - 56.;
        p.fill(sub(bar, 56., 19., room, 7.), 3.5, Color::white(0.75));
        p.fill(sub(bar, 56., 33., room * 0.65, 6.), 3., Color::white(0.3));
        p.icon(vec2(bar.right() - 17., c.y), 16., Icon::Play, Color::white(0.45));
    }
    ring(ui, c, 44.);
    devices(ui, c, 23., Color::white(1.));
}

/// The list that opens then, with this computer in it.
fn phone_devices(ui: &mut Ui, a: Rect) {
    phone_screen(ui, a);
    let row = ((a.height() - 28.) / 3.).min(54.);
    let top = (a.height() - row * 3.) * 0.5;
    for i in 0..3 {
        let r = sub(a, 10., top + row * i as f32, a.width() - 20., row);
        let sign = vec2(r.left() + 26., r.center().y);
        if i == 1 {
            let mut p = ui.painter();
            p.fill(r, 12., accent_color().fade(0.2));
            p.stroke(r, 12., 2.5, accent_color());
            speaker(ui, sign, 25., Color::white(1.));
            text(
                ui,
                sub(r, 50., (row - 24.) * 0.5, r.width() - 56., 24.),
                "Fly Wave",
                16.,
                Weight::Semibold,
                Color::white(1.),
            );
        } else {
            let mut p = ui.painter();
            p.stroke(Rect::from_center_size(sign, vec2(14., 22.)), 4., 2., Color::white(0.25));
            let wide = r.width() * if i == 0 { 0.5 } else { 0.36 };
            p.fill(sub(r, 50., row * 0.5 - 4., wide, 8.), 4., Color::white(0.14));
        }
    }
}

/// Black on white whatever the theme, with the quiet border scanners need.
fn qr(ui: &mut Ui, a: Rect) {
    let mut p = ui.painter();
    p.fill(a, 12., Color::white(1.));
    // Whole pixels keep the squares sharp.
    let cell = (a.width() / (QR.len() + 6) as f32).floor();
    let inset = ((a.width() - cell * QR.len() as f32) * 0.5).round();
    let start = vec2(a.left().round() + inset, a.top().round() + inset);
    for (y, row) in QR.iter().enumerate() {
        let mut x = 0;
        while x < QR.len() {
            let from = x;
            while x < QR.len() && row >> x & 1 == 1 {
                x += 1;
            }
            if x > from {
                let at = start + vec2(from as f32, y as f32) * cell;
                p.fill(
                    rect(at.x, at.y, (x - from) as f32 * cell, cell),
                    0.,
                    Color::hex(0x06181e),
                );
            }
            x += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_guide_follows_the_player() {
        let mut g = Guide::default();
        // A computer that is already paired only waits for its player.
        assert_eq!(g.step(true, State::Off), Step::Checking);
        assert_eq!(g.step(true, State::Starting), Step::Checking);
        assert_eq!(g.step(false, State::Off), Step::Key);
        g.guided = true;
        // The download runs behind the first step, until there is a key.
        for state in [State::Off, State::Downloading, State::NeedsKey] {
            g.key_sent = false;
            assert_eq!(g.step(true, state), Step::Key);
            g.key_sent = true;
            assert_eq!(g.step(true, state), Step::Preparing);
        }
        assert_eq!(g.step(true, State::BadKey), Step::Key);
        assert_eq!(g.step(true, State::Pairing), Step::Pair);
        assert_eq!(g.step(true, State::NoDownload), Step::Broken);
        // Without a network nobody is sent to create another key.
        assert_eq!(g.step(true, State::Offline), Step::Broken);
        assert_eq!(g.step(true, State::Ready), Step::Done);
    }

    /// An account that Spotify refuses goes to the first step; one that can
    /// play goes straight into the app.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "uses a signed-in account and a GPU"]
    async fn live_guide_checks_the_account() {
        struct Live(Desk, ImageId);
        impl App for Live {
            fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
                self.0.tick(ctx);
                self.0.shell(ctx, self.1);
            }
        }
        let mut host = rust_glass::headless::Headless::new(1100, 760, 1.).unwrap();
        host.ctx.theme.dark = true;
        let session = AuthSession::from_default().await.ok().expect("session");
        let mut d = Desk::open_session(session, false);
        d.extra.soloist = None;
        d.v.guide = Guide {
            started: true,
            open: true,
            probe: Some((Instant::now(), d.player.check_access())),
            ..Default::default()
        };
        let mut app = Live(d, glow(&mut host.ctx));
        let start = Instant::now();
        while app.0.v.guide.probe.is_some() {
            host.step(&mut app, 0.05, &[]);
            assert!(start.elapsed() < PATIENCE * 2);
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        host.step(&mut app, 0.05, &[]);
        let open = app.0.v.guide.open;
        eprintln!("after {:?}: guide open = {open}", start.elapsed());
        assert!(start.elapsed() < PATIENCE, "no clear answer");
        assert_eq!(open, !app.0.extra.player_settled);
    }

    #[test]
    #[ignore = "renders the first-run guide on a GPU"]
    fn guide_screens() {
        use rust_glass::{headless::Headless, input::Event as E};
        struct Screen(Guide, Step, State, ImageId, Option<Act>);
        impl App for Screen {
            fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
                background(ctx, self.3, 0x1fa39b);
                let act = draw(ctx, &mut self.0, self.1, self.2, tr("Downloading Spotify’s player…"));
                self.4 = self.4.or(act);
            }
        }
        for (w, h) in [(760, 540), (1340, 844)] {
            let mut host = Headless::new(w, h, 1.).unwrap();
            host.ctx.theme.dark = true;
            css::apply_to_context(&mut host.ctx, ACCENT);
            let glow = glow(&mut host.ctx);
            for language in i18n::Language::ALL {
                i18n::set(language);
                let shots = [
                    ("clave", Step::Key, State::NeedsKey, false, 0.8),
                    ("pegar", Step::Key, State::BadKey, true, 0.8),
                    ("preparar", Step::Preparing, State::Downloading, true, 0.8),
                    ("vincular", Step::Pair, State::Pairing, true, 0.8),
                    ("ayuda", Step::Pair, State::Pairing, true, 9.),
                    ("ayuda2", Step::Pair, State::Pairing, true, 18.),
                    ("ayuda3", Step::Pair, State::Pairing, true, 27.),
                    ("sin-app", Step::Pair, State::Pairing, false, 0.8),
                    ("listo", Step::Done, State::Ready, true, 0.8),
                ];
                for (name, step, state, flag, wait) in shots {
                    let guide = Guide { page_opened: flag, desktop: flag, ..Default::default() };
                    let mut app = Screen(guide, step, state, glow, None);
                    host.step(&mut app, 0.02, &[E::Focus(true)]);
                    host.settle(&mut app, 0.8);
                    if wait > 1. {
                        host.step(&mut app, wait, &[]);
                        host.settle(&mut app, 0.1);
                    }
                    assert_eq!(app.4, None);
                    if let Some(dir) = std::env::var_os("FLYWAVE_SETUP_SHOTS") {
                        image::RgbaImage::from_raw(w, h, host.pixels())
                            .unwrap()
                            .save(PathBuf::from(dir).join(format!("guia-{language:?}-{w}-{name}.png")))
                            .unwrap();
                    }
                    // The button on the right of the footer.
                    let foot = h as f32 * 0.5 + 8. + (h as f32 - 64.).clamp(470., 560.) * 0.5 - 58.;
                    let x = w as f32 * 0.5 + 200.;
                    host.step(&mut app, 0.04, &[E::PointerMoved(vec2(x, foot))]);
                    host.step(&mut app, 0.04, &[E::PointerDown]);
                    host.step(&mut app, 0.04, &[E::PointerUp]);
                    let expected = match (step, flag) {
                        (Step::Key, _) => Some(Act::PasteKey),
                        (Step::Pair, true) => Some(Act::OpenSpotify),
                        (Step::Done, _) => Some(Act::Finish),
                        _ => None,
                    };
                    assert_eq!(app.4, expected, "{name}");
                }
            }
        }
        i18n::set(i18n::Language::English);
    }
}

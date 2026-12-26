//! The first-run screen: gets music playing before anything else. That takes
//! Soloist, Spotify's own player: a personal key, and signing it in. The app does
//! that by itself; if it cannot, the listener chooses Soloist once from a
//! Spotify app.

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
/// What Spotify's page shows, in English whatever the listener's language.
const GENERATE: &str = "Generate API Key";
const HELP_AFTER: f64 = 8.;
/// How long each piece of help stays.
const HELP_TURN: f64 = 9.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Checking,
    Key,
    Preparing,
    /// A song on the phone comes first: only then does it offer other devices.
    Play,
    Pair,
    Broken,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    SignOut,
    Close,
    GetKey,
    PasteKey,
    OpenSpotify,
    Playing,
    ShowCode,
    Retry,
    Finish,
}

#[derive(Default)]
pub struct Guide {
    started: bool,
    open: bool,
    /// The listener had something to do, so the end is worth telling.
    guided: bool,
    /// Music played here without Soloist until this version.
    moved: bool,
    /// The new version was shown, if there is one.
    offered: bool,
    page_opened: bool,
    /// The window had the listener's attention in the last frame.
    here: bool,
    /// What was copied when the listener came back from the page.
    looking: Option<mpsc::Receiver<Option<bool>>>,
    /// Whether it is a key, when that is clear.
    copied: Option<bool>,
    key_sent: bool,
    /// The listener has a song on, by what Spotify says or by their word.
    song: bool,
    /// What Spotify says of the other devices.
    heard: bool,
    dj: bool,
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
        if !hosted {
            return Step::Key;
        }
        match state {
            State::Off | State::Starting if !self.guided => Step::Checking,
            State::Off | State::Downloading | State::NeedsKey if !self.key_sent => Step::Key,
            State::Off | State::Downloading | State::NeedsKey | State::Starting => Step::Preparing,
            State::BadKey => Step::Key,
            State::Pairing if self.song => Step::Pair,
            State::Pairing => Step::Play,
            State::NoDownload | State::Offline | State::Failed => Step::Broken,
            State::Ready => Step::Done,
        }
    }
    /// Looks for a copied key when the listener comes back from the page.
    fn look(&mut self, focused: bool) {
        let back = focused && !self.here;
        self.here = focused;
        if back && self.page_opened {
            // Another program can hold the clipboard for a while.
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || tx.send(key_copied()));
            self.looking = Some(rx);
        }
        if let Some(found) = self.looking.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.copied = found;
            self.looking = None;
        }
    }
    /// A minimized window draws no frame that would tell.
    pub fn away(&mut self) {
        self.here = false;
    }
    /// Follows what the listener's other devices play.
    fn listen(&mut self, playing: bool, dj: bool) {
        let dj = playing && dj;
        let song = playing && !dj;
        // Only what changes counts: after that, the listener's word does.
        if dj && !self.dj {
            // Spotify's app offers no other device while its DJ plays.
            self.song = false;
        } else if song && !self.heard {
            self.song = true;
        }
        self.dj = dj;
        self.heard = song;
    }
}

/// Says only whether it is there. It is read when the listener chooses it.
fn key_copied() -> Option<bool> {
    let text = arboard::Clipboard::new().and_then(|mut c| c.get_text());
    looks_like_key(&text.unwrap_or_default())
}
/// Stricter than what may be pasted: nobody has said that this is a key. What
/// could still be one gets no answer, as Spotify may change how they look.
fn looks_like_key(text: &str) -> Option<bool> {
    let Some(key) = soloist::plausible_key(text) else {
        return Some(false);
    };
    let clear = (24..=128).contains(&key.len())
        && key.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.+/=".contains(&b))
        && key.bytes().any(|b| b.is_ascii_digit())
        && key.bytes().any(|b| b.is_ascii_alphabetic());
    clear.then_some(true)
}

/// Whether the guide opens by itself, and then whether it has to say why.
fn greets(e: &mut Extras, has_key: bool) -> Option<bool> {
    let on = e.soloist == Some(true);
    if on && !has_key {
        // Versions up to 0.2.6 let them leave before it could play.
        e.player_settled = false;
    }
    (!(on && e.player_settled)).then_some(!on && e.player_settled)
}

impl Extras {
    /// Soloist plays from now on, and the guide stays until it does.
    pub fn adopt_soloist(&mut self) {
        if self.soloist != Some(true) {
            self.soloist = Some(true);
            self.player_settled = false;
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

    pub fn guide_tick(&mut self) {
        if !soloist::SUPPORTED {
            return;
        }
        if !self.v.guide.started {
            self.v.guide.started = true;
            if let Some(moved) = greets(&mut self.extra, soloist::configured()).filter(|_| !cfg!(test)) {
                self.v.guide.open = true;
                self.v.guide.moved = moved;
                self.v.guide.key_sent = soloist::configured();
                self.v.guide.desktop = has_desktop_app();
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
        if let Some(c) = self.v.connect.cluster.as_ref().filter(|_| state == State::Pairing) {
            let playing = c.player.is_active_playing() && c.active_is_remote(&self.extra.connect_id);
            self.v.guide.listen(playing, c.player.context_uri == flywave_core::dj::URI);
        }
        let step = self.v.guide.step(self.hosted(), state);
        if step == Step::Key {
            self.v.guide.look(ctx.input.focused);
            if self.v.guide.looking.is_some() {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
        }
        if !matches!(step, Step::Checking | Step::Preparing | Step::Done) {
            self.v.guide.guided = true;
        }
        let message = self.soloist_message();
        // There is nothing behind it until Soloist has played here once.
        let closes = self.hosted() && self.extra.player_settled;
        let act = draw(ctx, &mut self.v.guide, step, state, message, closes);
        match act {
            Some(Act::SignOut) => self.popup(ctx, menus::Menu::Logout),
            Some(Act::GetKey) => {
                self.v.guide.page_opened = true;
                self.v.guide.copied = None;
                ctx.host_commands
                    .push(rust_glass::context::HostCommand::OpenUrl(
                        soloist::KEY_PAGE.into(),
                    ));
                // Downloads while the listener creates the key.
                self.use_soloist();
            }
            Some(Act::PasteKey) => {
                self.use_soloist();
                self.v.guide.copied = None;
                if self.paste_soloist_key(ctx) {
                    self.v.guide.key_sent = true;
                }
            }
            Some(Act::OpenSpotify) => {
                let _ = std::process::Command::new("explorer").arg(PLAYLIST).spawn();
            }
            Some(Act::Playing) => self.v.guide.song = true,
            Some(Act::ShowCode) => self.v.guide.song = false,
            Some(Act::Retry) => self.soloist.retry(),
            Some(Act::Close | Act::Finish) => self.v.guide.open = false,
            None => {}
        }
        self.menu(ctx);
        // The button for a new version is in the app, which cannot be reached.
        if self.updater.offered().is_some() && !std::mem::replace(&mut self.v.guide.offered, true) {
            self.updater.open(ctx.time);
        }
        self.updater.show(ctx, self.extra.reduce);
        true
    }
}

fn draw(
    ctx: &mut Context,
    guide: &mut Guide,
    step: Step,
    state: State,
    message: &str,
    closes: bool,
) -> Option<Act> {
    let (leave, left) = match closes {
        true => (tr("Close"), Act::Close),
        false => (tr("Sign out"), Act::SignOut),
    };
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
            Step::Key => (
                match guide.copied {
                    Some(true) => tr("We’ve got your key"),
                    _ => tr("Turn on your music"),
                },
                tr("Step 1 of 2  ·  Your free Spotify key"),
            ),
            Step::Preparing => (
                tr("Setting up the player"),
                tr("Step 2 of 2  ·  Nothing to do here"),
            ),
            Step::Play => (
                tr("Play a song on your phone"),
                tr("One more step  ·  Phone on this same Wi-Fi"),
            ),
            Step::Pair => (
                tr("Now choose Fly Wave"),
                tr("One more step  ·  Phone on this same Wi-Fi"),
            ),
            Step::Broken => (tr("The player isn’t ready"), tr("Your music needs one more try")),
            Step::Done => (tr("All set"), tr("Fly Wave now plays on its own")),
        };
        let busy = matches!(step, Step::Checking | Step::Preparing);
        welcome_header(ui, title, subtitle, t, busy);
        let reached = match step {
            Step::Checking | Step::Broken => 0,
            Step::Key => 1,
            Step::Preparing | Step::Done => 2,
            Step::Play | Step::Pair => 3,
        };
        if reached > 0 {
            // The phone is one step more, for when it is needed.
            let steps = reached.max(2);
            for i in 0..steps {
                let bar = sub(a, w * 0.5 + 3. - 27. * steps as f32 + 54. * i as f32, 138., 48., 4.);
                let color = if i < reached { accent_color() } else { Color::white(0.14) };
                ui.painter().fill(bar, Corner::Capsule, color);
            }
        }
        // Between the header and the buttons.
        let body = sub(a, 0., 158., w, foot - 158. - 14.);
        let secondary = sub(a, 0., foot, 150., 58.);
        // An account that cannot play stays at the last step.
        let leaves = closes || matches!(step, Step::Play | Step::Pair | Step::Broken);
        let primary = match leaves {
            true => sub(a, 162., foot, w - 162., 58.),
            false => sub(a, 0., foot, w, 58.),
        };
        match step {
            Step::Checking | Step::Preparing => {
                let c = body.center();
                ui.in_rect("busy", Rect::from_center_size(c - vec2(0., 24.), vec2(30., 30.)), |ui| {
                    ui.add(Spinner::new().size(30.));
                });
                if step == Step::Preparing {
                    let line = Rect::from_center_size(c + vec2(0., 20.), vec2(w, 28.));
                    center(ui, line, message, 15., Weight::Medium, WHITE);
                    if leaves && update_secondary(ui, secondary, leave) {
                        act = Some(left);
                    }
                }
                ui.ctx.request_repaint_after(Duration::from_millis(100));
            }
            Step::Key => {
                let found = guide.copied == Some(true);
                if found {
                    tick(ui, body.center() - vec2(0., 34.));
                } else {
                    let labels = [
                        tr("Press “Generate API Key”. If it asks you to accept something, accept."),
                        tr("Press “Copy”. Already had a key? Start here."),
                    ];
                    for (i, line) in labels.into_iter().enumerate() {
                        let (picture, words) = column(body, 2, i, 40.);
                        key_page(ui, picture, i == 1);
                        numbered(ui, words, i + 1, line);
                    }
                }
                let note = sub(body, 0., body.height() - 28., w, 26.);
                if state == State::BadKey && !found {
                    let text = tr("Spotify didn’t accept that key. Create a new one and try again.");
                    center(ui, note, text, 14., Weight::Semibold, PINK);
                } else {
                    let (text, color) = match guide.copied {
                        Some(true) => (tr("You copied it on Spotify’s page. It stays on this computer."), WHITE),
                        Some(false) => (
                            tr("We can’t see your key yet. Press “Copy” on the page and come back."),
                            accent_color(),
                        ),
                        None if guide.page_opened => {
                            (tr("When you’ve copied it, come back here and press “Paste key”."), WHITE)
                        }
                        None if guide.moved => (
                            tr("Fly Wave now plays with Spotify’s own player. You set it up only once."),
                            MUTED,
                        ),
                        None => (tr("Needs Spotify Premium. Sign in there with this same account."), MUTED),
                    };
                    center(ui, note, text, 14., Weight::Medium, color);
                }
                if leaves && update_secondary(ui, secondary, leave) {
                    act = Some(left);
                }
                let (get, paste) = if guide.page_opened {
                    let (get, paste) = halves(primary);
                    let label = if found { tr("Use this key") } else { tr("Paste key") };
                    (
                        ui.in_rect("get", get, |ui| update_secondary(ui, get, tr("Open the page again"))),
                        update_primary(ui, paste, label, false, 0., false),
                    )
                } else {
                    (update_primary(ui, primary, tr("Open Spotify’s page"), false, 0., false), false)
                };
                if get {
                    act = Some(Act::GetKey);
                }
                if paste {
                    act = Some(Act::PasteKey);
                }
            }
            Step::Play => {
                let side = body.height().min(w * 0.4);
                qr(ui, sub(body, 0., (body.height() - side) * 0.5, side, side));
                let words = sub(body, side + 28., 0., w - side - 28., body.height());
                let lines = [
                    tr("Point your phone’s camera at this code."),
                    tr("Press play on any song in Spotify."),
                ];
                let gap = (words.height() * 0.32).min(74.);
                let top = (words.height() - gap * 2. - 30.) * 0.5;
                for (i, line) in lines.into_iter().enumerate() {
                    numbered(ui, sub(words, 0., top + gap * i as f32, words.width(), gap), i + 1, line);
                }
                let state = sub(words, 0., top + gap * 2., words.width(), 40.);
                if guide.dj {
                    let text = tr("That’s the DJ. Play a normal song.");
                    center(ui, state, text, 15., Weight::Semibold, PINK);
                } else {
                    waiting(ui, state, tr("Waiting for the music…"));
                }
                if update_secondary(ui, secondary, leave) {
                    act = Some(left);
                }
                let playing = if guide.desktop {
                    let (here, playing) = halves(primary);
                    let label = tr("Use Spotify on this PC");
                    if ui.in_rect("here", here, |ui| update_secondary(ui, here, label)) {
                        act = Some(Act::OpenSpotify);
                    }
                    playing
                } else {
                    primary
                };
                // It moves on by itself; this is for when Spotify says nothing.
                if update_primary(ui, playing, tr("It’s already playing"), false, 0., false) {
                    act = Some(Act::Playing);
                }
                ui.ctx.request_repaint_after(Duration::from_millis(100));
            }
            Step::Pair => {
                let lines = [tr("Tap this icon"), tr("Choose “Fly Wave”")];
                for (i, line) in lines.into_iter().enumerate() {
                    let (picture, words) = column(body, 2, i, 8.);
                    match i {
                        0 => phone_player(ui, picture),
                        _ => phone_devices(ui, picture),
                    }
                    numbered(ui, words, i + 1, line);
                }
                if update_secondary(ui, secondary, leave) {
                    act = Some(left);
                }
                let code = sub(primary, primary.width() - 170., 0., 170., 58.);
                if ui.in_rect("code", code, |ui| update_secondary(ui, code, tr("Show the code"))) {
                    act = Some(Act::ShowCode);
                }
                waiting(ui, sub(primary, 0., 0., primary.width() - 182., 58.), help(waited));
                ui.ctx.request_repaint_after(Duration::from_millis(100));
            }
            Step::Broken => {
                center(ui, body, message, 15., Weight::Medium, WHITE);
                if update_secondary(ui, secondary, leave) {
                    act = Some(left);
                }
                if update_primary(ui, primary, tr("Try again"), false, 0., false) {
                    act = Some(Act::Retry);
                }
            }
            Step::Done => {
                let c = body.center() - vec2(0., 24.);
                tick(ui, c);
                center(
                    ui,
                    Rect::from_center_size(c + vec2(0., 62.), vec2(w, 28.)),
                    tr("You don’t need your phone or the Spotify app."),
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

/// One of `n` pictures side by side, and the line below it. `under` stays free.
fn column(body: Rect, n: usize, i: usize, under: f32) -> (Rect, Rect) {
    let w = (body.width() - 16. * (n - 1) as f32) / n as f32;
    let tall = (body.height() - 44. - under).min(196.);
    let slot = sub(body, (w + 16.) * i as f32, 0., w, body.height());
    (sub(slot, 0., 0., w, tall), sub(slot, 0., tall + 12., w, 34.))
}

fn halves(a: Rect) -> (Rect, Rect) {
    let half = (a.width() - 12.) * 0.5;
    (sub(a, 0., 0., half, a.height()), sub(a, half + 12., 0., half, a.height()))
}

fn tick(ui: &mut Ui, c: Vec2) {
    let disc = Rect::from_center_size(c, vec2(64., 64.));
    ui.painter().fill(disc, Corner::Capsule, accent_color().fade(0.16));
    ui.painter().icon(c, 34., Icon::Check, accent_color());
}

fn numbered(ui: &mut Ui, a: Rect, n: usize, line: &str) {
    let color = text_color();
    let style = TextStyle::new(15.5).weight(Weight::Medium).wrap(a.width() - 46.);
    let height = ui.layout_text(line, &style).size.y;
    let badge = sub(a, 0., 0., 30., 30.);
    ui.painter().fill(badge, Corner::Capsule, accent_color().fade(0.2));
    let digit = n.to_string();
    center(ui, badge, &digit, 14., Weight::Bold, accent_color());
    // One line sits level with the number; two start a little above it.
    let top = ((30. - height) * 0.5).max(-4.);
    ui.in_rect(("line", n), sub(a, 46., top, a.width() - 46., height + 2.), |ui| {
        ui.styled_text(line, style, color);
    });
}

fn help(waited: f64) -> &'static str {
    if waited < HELP_AFTER {
        tr("Waiting for Spotify…")
    } else {
        match ((waited - HELP_AFTER) / HELP_TURN) as usize % 3 {
            // Spotify's app offers no other device while its DJ plays.
            0 => tr("Says it’s unavailable? Play a normal song, not the DJ."),
            // It can still list a Fly Wave from before a new setup.
            1 => tr("Still the same? Close Spotify on your phone and open it again."),
            _ => tr("Not in the list? Allow the local network for Spotify and Fly Wave."),
        }
    }
}

fn waiting(ui: &mut Ui, a: Rect, line: &str) {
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

/// Spotify's page for keys, as it looks before there is one or after.
fn key_page(ui: &mut Ui, a: Rect, there: bool) {
    let ink = Color::hex(0x121212);
    let faint = Color::hex(0xc9cdce);
    let middle = a.center().y;
    ui.painter().fill(a, 14., Color::white(1.));
    text(ui, sub(a, 18., 12., a.width() - 36., 22.), "Your API key", 14., Weight::Bold, ink);
    let row = (middle + 12.).min(a.bottom() - 34.);
    if there {
        let field = rect(a.left() + 18., row - 20., a.width() - 36., 40.);
        let copy = rect(field.right() - 76., field.top() + 4., 72., 32.);
        let mut p = ui.painter();
        p.stroke(field, 8., 1.2, faint);
        let mut x = field.left() + 14.;
        while x < copy.left() - 14. {
            p.fill(Rect::from_center_size(vec2(x, row), vec2(5., 5.)), Corner::Capsule, faint);
            x += 11.;
        }
        p.fill(copy, 8., accent_color().fade(0.3));
        p.stroke(copy, 8., 2.5, Color::hex(0x0f9d92));
        center_on_page(ui, copy, "Copy", ink);
    } else {
        let button = Rect::from_center_size(vec2(a.center().x, row), vec2(176., 40.));
        let mut p = ui.painter();
        p.stroke(button.expand(5.), Corner::Capsule, 2.5, Color::hex(0x0f9d92));
        p.fill(button, Corner::Capsule, Color::hex(0x4312f0));
        center_on_page(ui, button, GENERATE, Color::white(1.));
    }
}
/// The page keeps its colors, whatever the theme does to the app's words.
fn center_on_page(ui: &mut Ui, a: Rect, line: &str, color: Color) {
    let style = TextStyle::new(14.).weight(Weight::Bold);
    let size = ui.layout_text(line, &style).size;
    let at = a.center() - size * 0.5;
    ui.in_rect(("page", line), rect(at.x, at.y, size.x + 2., size.y + 2.), |ui| {
        ui.styled_text(line, style, color);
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
        assert_eq!(g.step(true, State::Pairing), Step::Play);
        assert_eq!(g.step(true, State::NoDownload), Step::Broken);
        // Without a network nobody is sent to create another key.
        assert_eq!(g.step(true, State::Offline), Step::Broken);
        assert_eq!(g.step(true, State::Ready), Step::Done);
    }

    /// The last step follows the listener's phone.
    #[test]
    fn the_phone_moves_the_guide_on() {
        let mut g = Guide::default();
        let step = |g: &Guide| g.step(true, State::Pairing);
        g.listen(false, false);
        assert_eq!(step(&g), Step::Play);
        // Spotify's app offers no other device while its DJ plays.
        g.listen(true, true);
        assert!(step(&g) == Step::Play && g.dj);
        // What Spotify says can be old, so the listener can still go on.
        g.song = true;
        g.listen(true, true);
        assert_eq!(step(&g), Step::Pair);
        g.listen(false, false);
        g.listen(true, true);
        assert_eq!(step(&g), Step::Play);
        g.listen(true, false);
        assert!(step(&g) == Step::Pair && !g.dj);
        // A pause changes nothing, and the code can be looked at again.
        g.listen(false, false);
        assert_eq!(step(&g), Step::Pair);
        g.listen(true, false);
        g.song = false;
        g.listen(true, false);
        assert_eq!(step(&g), Step::Play);
        // Whoever is not heard by Spotify goes on by hand.
        g.song = true;
        g.listen(false, false);
        assert_eq!(step(&g), Step::Pair);
    }

    #[test]
    fn only_what_looks_like_a_key_is_offered() {
        let key = "a1B2c3D4e5F6a7B8c9D0e1F2a3B4c5D6e7F8g";
        assert_eq!(looks_like_key(&format!(" {key}\n")), Some(true));
        // Nobody is told that their key is not there when it could be one.
        assert_eq!(looks_like_key(&format!("v2:{key}")), None);
        for none in ["", "una frase con 24 letras o mas y espacios"] {
            assert_eq!(looks_like_key(none), Some(false), "{none}");
        }
        for other in [
            "",
            "hunter2hunter2",
            "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M",
            "una frase con 24 letras o mas y espacios",
            "abcdefghijklmnopqrstuvwxyzabcdefghijk",
            "alguien.con.correo.largo1@example.com",
            r"C:\Users\alguien\Documents\archivo12.txt",
        ] {
            assert_ne!(looks_like_key(other), Some(true), "{other}");
        }
    }

    /// The page is looked for a key only after it was opened, and once per
    /// return to the window.
    #[test]
    fn the_key_is_looked_for_on_the_way_back() {
        let mut g = Guide::default();
        g.look(true);
        g.look(false);
        g.look(true);
        assert!(g.looking.is_none() && g.copied.is_none(), "nobody opened the page");
        g.page_opened = true;
        g.look(true);
        assert!(g.looking.is_none(), "the listener is still here");
        // What the thread says, without reading this computer's clipboard.
        let (tx, rx) = mpsc::channel();
        g.looking = Some(rx);
        g.look(true);
        assert_eq!(g.copied, None);
        tx.send(Some(true)).unwrap();
        g.look(true);
        assert!(g.copied == Some(true) && g.looking.is_none());
        g.away();
        g.look(true);
        assert!(g.looking.is_some(), "back from the taskbar");
    }

    /// Who already plays with Soloist sees nothing new; the rest need it, and
    /// who played without it is told why.
    #[test]
    fn the_guide_opens_for_those_who_need_it() {
        let who = |soloist, player_settled| Extras {
            soloist,
            player_settled,
            ..Default::default()
        };
        assert_eq!(greets(&mut who(Some(true), true), true), None);
        assert_eq!(greets(&mut who(None, true), false), Some(true));
        assert_eq!(greets(&mut who(Some(false), true), false), Some(true));
        assert_eq!(greets(&mut who(None, false), false), Some(false));
        // Left without a key: it opens, and there is no app to close it to.
        let mut e = who(Some(true), true);
        assert_eq!((greets(&mut e, false), e.player_settled), (Some(false), false));
        // It has a key but was off: on without a word, and then it only waits.
        let mut e = who(Some(false), true);
        e.adopt_soloist();
        assert_eq!((e.soloist, greets(&mut e, true)), (Some(true), Some(false)));
        // Once it plays, starting again changes nothing.
        e.player_settled = true;
        e.adopt_soloist();
        assert_eq!(greets(&mut e, true), None);
    }

    #[test]
    #[ignore = "renders the first-run guide on a GPU"]
    fn guide_screens() {
        use rust_glass::{headless::Headless, input::Event as E};
        struct Screen(Guide, Step, State, ImageId, Option<Act>);
        impl App for Screen {
            fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
                background(ctx, self.3, 0x1fa39b);
                let closes = self.2 == State::BadKey;
                let act = draw(ctx, &mut self.0, self.1, self.2, tr("Downloading Spotify’s player…"), closes);
                self.4 = act.or(self.4);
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
                    ("cambio", Step::Key, State::NeedsKey, false, 0.8),
                    ("abierta", Step::Key, State::NeedsKey, true, 0.8),
                    ("sin-clave", Step::Key, State::NeedsKey, true, 0.8),
                    ("encontrada", Step::Key, State::NeedsKey, true, 0.8),
                    ("pegar", Step::Key, State::BadKey, true, 0.8),
                    ("otra-clave", Step::Key, State::BadKey, true, 0.8),
                    ("preparar", Step::Preparing, State::Downloading, true, 0.8),
                    ("vincular", Step::Pair, State::Pairing, true, 0.8),
                    ("ayuda", Step::Pair, State::Pairing, true, 9.),
                    ("ayuda2", Step::Pair, State::Pairing, true, 18.),
                    ("ayuda3", Step::Pair, State::Pairing, true, 27.),
                    ("cancion", Step::Play, State::Pairing, true, 0.8),
                    ("dj", Step::Play, State::Pairing, true, 0.8),
                    ("sin-app", Step::Play, State::Pairing, false, 0.8),
                    ("listo", Step::Done, State::Ready, true, 0.8),
                ];
                for (name, step, state, flag, wait) in shots {
                    let guide = Guide {
                        page_opened: flag,
                        desktop: flag,
                        moved: name == "cambio",
                        dj: name == "dj",
                        copied: match name {
                            "encontrada" | "otra-clave" => Some(true),
                            "sin-clave" => Some(false),
                            _ => None,
                        },
                        ..Default::default()
                    };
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
                    let x = w as f32 * 0.5 + 260.;
                    host.step(&mut app, 0.04, &[E::PointerMoved(vec2(x, foot))]);
                    host.step(&mut app, 0.04, &[E::PointerDown]);
                    host.step(&mut app, 0.04, &[E::PointerUp]);
                    let expected = match (step, flag) {
                        (Step::Key, true) => Some(Act::PasteKey),
                        (Step::Key, false) => Some(Act::GetKey),
                        (Step::Play, _) => Some(Act::Playing),
                        (Step::Pair, _) => Some(Act::ShowCode),
                        (Step::Done, _) => Some(Act::Finish),
                        _ => None,
                    };
                    assert_eq!(app.4, expected, "{name}");
                    // And the one on the left.
                    let x = w as f32 * 0.5 - (w as f32 - 60.).clamp(640., 780.) * 0.5 + 90.;
                    host.step(&mut app, 0.04, &[E::PointerMoved(vec2(x, foot))]);
                    host.step(&mut app, 0.04, &[E::PointerDown]);
                    host.step(&mut app, 0.04, &[E::PointerUp]);
                    let expected = match (step, state) {
                        (Step::Done, _) => Some(Act::Finish),
                        (_, State::BadKey) => Some(Act::Close),
                        (Step::Key, _) => Some(Act::GetKey),
                        (Step::Play | Step::Pair, _) => Some(Act::SignOut),
                        _ => None,
                    };
                    assert_eq!(app.4, expected, "{name}");
                }
            }
        }
        i18n::set(i18n::Language::English);
    }
}

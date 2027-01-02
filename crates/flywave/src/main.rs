#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod artist_modal;
mod autostart;
mod beacon;
mod chrome;
mod connect;
mod credits;
mod css;
mod dj;
mod equalizer;
mod fade;
mod hosted;
mod i18n;
mod instance;
mod last;
mod media;
mod model;
mod onboarding;
mod stage;
mod verse;
use rust_glass::winit::window::{Fullscreen, Window};
#[cfg(any(not(windows), test))]
mod canvas_codec;
mod blend;
mod changes;
mod details;
mod library;
mod links;
mod liked_by;
mod me;
mod menus;
mod native;
mod notices;
mod pages;
mod friends;
mod together;
mod glide;
mod picking;
mod playback;
mod quality;
mod queue;
mod session;
#[cfg(windows)]
mod setup;
mod shell;
mod soloist;
mod spotify_app;
#[cfg(test)]
mod demo;
#[cfg(test)]
mod smoke;
#[cfg(windows)]
mod taskbar;
mod tray;
mod ui_kit;
mod updater;
mod whats_new;
mod worker;

use i18n::{format_count, format_duration_long, label, subtitle, tf, tr};
use model::*;
use rust_glass::{input::Key, prelude::*, GraphicsLog};
use flywave_core::{
    actions, canvas, crossfade,
    catalog::*,
    discord, login, lyrics,
    podcast::{self, ShowPage},
    user_data::{self, Preferences},
    ApiClient, AuthSession, Pathfinder, SpClient, SpotifyError,
};
use flywave_player::{Player, PlayerCommand, PlayerState, RepeatMode, EQ_BANDS, EQ_MAX_DB};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};
use ui_kit::*;
use worker::{Event, Jobs};

enum Auth {
    Checking,
    Start(&'static str),
    Waiting {
        code: String,
        url: String,
        base: String,
        end: Instant,
    },
    Ready(AuthSession),
    Approved(login::StoredSession),
}
struct FlyWave {
    window: Option<Arc<Window>>,
    /// The name the window has now.
    #[cfg(windows)]
    title: String,
    auth: Auth,
    rx: mpsc::Receiver<Auth>,
    task: Option<tokio::task::JoinHandle<()>>,
    desk: Option<Desk>,
    glow: Option<ImageId>,
    login_since: Option<f64>,
    /// Opened by Windows and not shown yet.
    quiet: bool,
    /// Works before sign-in too: a new version may be what repairs it.
    updater: updater::Updater,
    manual_updates: bool,
    /// What closing does while there is no account to ask.
    close_behavior: CloseBehavior,
}
/// Whether closing the window leaves the app in the tray.
fn stays_in_tray(close: CloseBehavior, tray: bool, leaving: bool) -> bool {
    close == CloseBehavior::MinimizeToTray && tray && !leaving
}
#[test]
fn closing_quits_unless_it_is_to_stay() {
    use CloseBehavior::{MinimizeToTray, Quit};
    assert!(stays_in_tray(MinimizeToTray, true, false));
    assert!(!stays_in_tray(Quit, true, false), "it was turned off");
    assert!(!stays_in_tray(MinimizeToTray, false, false), "nobody could bring it back");
    assert!(!stays_in_tray(MinimizeToTray, true, true), "it was asked to quit");
}
fn signed_out() -> PathBuf {
    user_data::data_dir().join("signed-out")
}
/// Why the app opens without an account.
fn no_session(err: &SpotifyError) -> &'static str {
    if login::is_transient(err) {
        "Couldn’t reach Spotify. Check your connection and try again."
    } else {
        "Connect your Spotify account to get started."
    }
}
impl FlyWave {
    fn sync_tray_visibility(&self) {
        if let Some(w) = &self.window {
            let shown = w.is_visible() != Some(false) && w.is_minimized() != Some(true);
            tray::set_visible(shown);
        }
    }
    fn sync_taskbar(&mut self) {
        #[cfg(windows)]
        {
            taskbar::sync(self.desk.as_ref().map(Desk::taskbar_state).unwrap_or_default());
            let title = self.desk.as_ref().map_or_else(|| "Fly Wave".into(), Desk::window_title);
            if let Some(w) = self.window.as_ref().filter(|_| title != self.title) {
                w.set_title(&title);
                self.title = title;
            }
        }
    }
    /// Takes what the sign-in task found, also while the window is hidden.
    fn pump_auth(&mut self) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Auth::Ready(s) => {
                    let mut desk = Desk::new(s);
                    desk.updater = std::mem::take(&mut self.updater);
                    self.desk = Some(desk);
                    self.login_since = None;
                    self.auth = Auth::Checking;
                }
                Auth::Approved(s) => {
                    if login::save_stored_session(&s).is_ok() {
                        let _ = std::fs::remove_file(signed_out());
                        self.connect(false);
                    } else {
                        self.auth =
                            Auth::Start(tr("Can’t save the session. Check disk permissions."))
                    }
                }
                e => self.auth = e,
            }
        }
    }
    fn update_tick(&mut self, now: Option<f64>) -> updater::Tick {
        if let Some(d) = &mut self.desk {
            return d.update_tick(now);
        }
        let idle = !matches!(self.auth, Auth::Waiting { .. });
        self.updater.tick(now, idle, !self.manual_updates)
    }
    fn pump_tray(&mut self) {
        let mut show = false;
        let mut hide = false;
        let mut quit = false;
        while let Some(command) = tray::next() {
            match command {
                tray::Command::Show => show = true,
                tray::Command::Hide => hide = true,
                tray::Command::Quit => quit = true,
                tray::Command::Toggle => {
                    if let Some(d) = self.desk.as_mut() {
                        d.toggle()
                    }
                }
                tray::Command::Next => {
                    if let Some(d) = self.desk.as_mut() {
                        d.skip(1)
                    }
                }
                tray::Command::Previous => {
                    if let Some(d) = self.desk.as_mut() {
                        d.skip(-1)
                    }
                }
                tray::Command::Like => {
                    if let Some(d) = self.desk.as_mut() {
                        d.like_playing()
                    }
                }
                tray::Command::Shuffle(on) => {
                    if let Some(d) = self.desk.as_mut() {
                        d.modes_asked(on, d.audio.repeat)
                    }
                }
                tray::Command::Repeat(mode) => {
                    if let Some(d) = self.desk.as_mut() {
                        d.modes_asked(d.audio.shuffle, mode)
                    }
                }
            }
        }
        if quit {
            self.shutdown();
            std::process::exit(0);
        }
        if show {
            if let Some(w) = &self.window {
                w.set_visible(true);
                w.set_minimized(false);
                w.focus_window();
                w.request_redraw();
            }
            tray::set_visible(true);
            if let Some(d) = self.desk.as_mut() {
                d.v.transition = Transition::Reveal;
                d.v.transition_at = -1.;
                d.v.entered = -1.;
                d.v.prev_route = None;
                d.v.prev_page = None;
                d.v.loading_done = None;
                d.v.loading_since = None;
                let route = d.route.clone();
                d.refresh_old(&route);
            } else {
                self.login_since = None;
                // No more waiting for the network behind someone's back.
                if std::mem::take(&mut self.quiet) {
                    self.connect(false)
                }
            }
            self.quiet = false;
        } else if hide {
            if let Some(w) = &self.window {
                if !tray::can_hide() {
                    w.set_minimized(true);
                    return;
                }
                w.set_visible(false);
            }
            tray::set_visible(false);
        }
    }
    fn shutdown(&mut self) {
        if let Some(d) = self.desk.as_mut() {
            d.save();
            d.connect.close();
            d.player.stop();
            // Before Soloist ends: it gives back its own level.
            d.fx.close();
            d.soloist.close();
            if let Some(r) = &d.presence {
                r.clear()
            }
        }
        #[cfg(windows)]
        taskbar::shutdown();
        tray::shutdown();
    }
    fn connect(&mut self, device: bool) {
        if let Some(t) = self.task.take() {
            t.abort()
        }
        let (tx, rx) = mpsc::channel();
        self.rx = rx;
        self.auth = Auth::Checking;
        // Right after sign-in to Windows the network may still be down.
        let mut tries = if self.quiet { 24 } else { 1 };
        self.task = Some(tokio::spawn(async move {
            let event = if !device {
                loop {
                    tries -= 1;
                    match AuthSession::from_default().await {
                        Ok(s) => break Auth::Ready(s),
                        Err(_) if tries > 0 => tokio::time::sleep(Duration::from_secs(5)).await,
                        Err(e) => break Auth::Start(tr(no_session(&e))),
                    }
                }
            } else {
                Self::pair(&tx).await
            };
            let _ = tx.send(event);
        }));
    }
    async fn pair(tx: &mpsc::Sender<Auth>) -> Auth {
        let Ok(d) = login::start_device_login(login::DEFAULT_SCOPES).await else {
            return Auth::Start(tr("Couldn’t request a code. Try again."));
        };
        let end = Instant::now() + Duration::from_secs(d.expires_in.min(3600));
        let _ = tx.send(Auth::Waiting {
            code: d.user_code,
            url: if d.verification_uri_complete.is_empty() {
                d.verification_uri.clone()
            } else {
                d.verification_uri_complete
            },
            base: d.verification_uri,
            end,
        });
        let mut wait = Duration::from_secs(d.interval.clamp(1, 60));
        loop {
            tokio::time::sleep(wait).await;
            if Instant::now() >= end {
                break;
            }
            match login::pace(login::poll_device_token(&d.device_code).await, &mut wait) {
                Ok(login::DevicePoll::Pending | login::DevicePoll::SlowDown) => (),
                Ok(login::DevicePoll::Denied) => {
                    return Auth::Start(tr("Request declined. You can try again."))
                }
                Ok(login::DevicePoll::Expired) => break,
                Ok(login::DevicePoll::Approved(mut session)) => {
                    session.username = login::fetch_current_username(&session.access_token).await;
                    return Auth::Approved(session);
                }
                Err(_) => {
                    return Auth::Start(tr("Couldn’t verify this code. Check your connection."))
                }
            }
        }
        Auth::Start(tr("Your code expired. Request a new one."))
    }
    fn login_screen(&mut self, ctx: &mut Context) {
        use updater::{update_primary, update_secondary};
        let t = if ctx.theme.reduce_motion {
            1.
        } else {
            stage::phase(ctx.time, *self.login_since.get_or_insert(ctx.time), 0.36)
        };
        if t < 1. {
            ctx.request_repaint();
        }
        welcome_panel("sign", ctx.screen, welcome_size(ctx.screen), t, 0.).show(ctx, |ui| {
            let a = ui.available();
            let w = a.width();
            let foot = a.height() - 58.;
            // The middle of the space between the header and the buttons.
            let drop = (foot - 306.) * 0.5;
            let primary = sub(a, 162., foot, w - 162., 58.);
            let secondary = sub(a, 0., foot, 150., 58.);
            match &self.auth {
                Auth::Waiting {
                    code,
                    url,
                    base,
                    end,
                } => {
                    welcome_header(
                        ui,
                        tr("Connect Spotify"),
                        tr("Enter this code on the Spotify pairing page."),
                        t,
                        false,
                    );
                    let code_box = sub(a, 80., 147. + drop, w - 160., 68.);
                    surface(ui, code_box, 21., 0.25);
                    center(ui, code_box.shrink(8.), code, 36., Weight::Bold, ACCENT);
                    center(
                        ui,
                        sub(a, 0., 222. + drop, w, 26.),
                        base,
                        14.,
                        Weight::Medium,
                        WHITE,
                    );
                    if update_primary(ui, primary, tr("Open in browser"), false, 0., false)
                        && url.starts_with("https://")
                    {
                        ui.ctx
                            .host_commands
                            .push(rust_glass::context::HostCommand::OpenUrl(url.clone()))
                    }
                    let secs = end.saturating_duration_since(Instant::now()).as_secs();
                    center(
                        ui,
                        sub(a, 0., 249. + drop, w, 28.),
                        &tf(
                            "Waiting for approval  ·  {time}",
                            &[("time", &format!("{}:{:02}", secs / 60, secs % 60))],
                        ),
                        14.,
                        Weight::Medium,
                        MUTED,
                    );
                    ui.ctx.request_repaint_after(Duration::from_millis(250));
                    if update_secondary(ui, secondary, tr("Cancel"))
                        || ui.ctx.input.take_key(Key::Escape)
                    {
                        if let Some(task) = self.task.take() {
                            task.abort()
                        }
                        self.rx = mpsc::channel().1;
                        self.auth = Auth::Start(tr("Sign in when you’re ready."));
                    }
                }
                Auth::Start(msg) => {
                    welcome_header(ui, tr("Welcome to Fly Wave"), msg, t, false);
                    let retry = !signed_out().exists();
                    center(
                        ui,
                        sub(a, 0., 178. + drop, w, 32.),
                        tr("Sign in through your browser"),
                        18.,
                        Weight::Semibold,
                        WHITE,
                    );
                    center(
                        ui,
                        sub(a, 0., 213. + drop, w, 28.),
                        tr("Use a one-time code to link this device to Spotify."),
                        14.,
                        Weight::Regular,
                        MUTED,
                    );
                    let slot = if retry {
                        primary
                    } else {
                        sub(a, 0., foot, w, 58.)
                    };
                    if update_primary(ui, slot, tr("Sign in with Spotify"), false, 0., false) {
                        self.connect(true)
                    } else if retry && update_secondary(ui, secondary, tr("Retry")) {
                        self.connect(false)
                    }
                }
                _ => {
                    welcome_header(ui, tr("Fly Wave"), tr("Connecting to Spotify…"), t, true);
                    ui.in_rect("busy", sub(a, w * 0.5 - 14., 210. + drop, 28., 28.), |ui| {
                        ui.spinner();
                    });
                    ui.ctx.request_repaint_after(Duration::from_millis(100));
                }
            }
        });
    }
}
/// Animations nobody started, such as the next line of the lyrics, are smooth
/// at this rate; more only spends power on fast screens.
pub const CALM: Duration = Duration::from_micros(16_666);

impl App for FlyWave {
    fn file_dropped(&mut self, _ctx: &mut Context, path: &std::path::Path) {
        if let Some(desk) = self.desk.as_mut() {
            desk.photo_dropped(path)
        }
    }
    fn decorations(&self) -> bool {
        // Windows uses the custom title strip; other desktops
        // get their native window decorations for moving/closing the window.
        !cfg!(windows)
    }
    fn minimized_interval(&self) -> Option<Duration> {
        // A button pressed in the taskbar doesn't wait for the next look.
        Some(Duration::from_millis(if tray::waiting() { 0 } else { 400 }))
    }
    fn minimized_update(&mut self, ctx: &mut Context) {
        self.sync_tray_visibility();
        self.pump_tray();
        self.pump_auth();
        // A window in the taskbar comes back; one in the tray stays there.
        let clock = self
            .window
            .as_ref()
            .is_some_and(|w| w.is_visible() != Some(false))
            .then_some(0.);
        if let Some(d) = &mut self.desk {
            // In the tray nobody sees the video. It loads again with the window.
            if clock.is_none() {
                d.movie.release_video(ctx);
            }
            d.finish_edits();
            d.v.guide.away();
            d.hosted_tick(None);
            d.audio = d.current_audio();
            d.together_tick();
            d.dj_tick(None);
            if let Some(media) = &mut d.media {
                d.v.media_error = media.sync(&d.audio).is_err();
            }
            d.sleep_poll(None);
            d.sync_discord();
            d.sync_tray();
        }
        self.sync_taskbar();
        if matches!(self.update_tick(clock), updater::Tick::Restart) {
            self.shutdown();
            std::process::exit(0);
        }
    }
    fn calm_limit(&self) -> Option<Duration> {
        Some(CALM)
    }
    fn frame_limit(&self) -> Option<Duration> {
        self.desk.as_ref().and_then(|d| {
            if d.extra.eco {
                Some(Duration::from_micros(33333))
            } else {
                d.extra.fps_limit.interval()
            }
        })
    }
    fn host_window(&mut self, w: Arc<Window>) {
        chrome::native_frame(&w, true);
        #[cfg(windows)]
        {
            instance::mark(&w, true);
            taskbar::init(w.clone());
        }
        tray::init(w.clone());
        let screen = w.clone();
        soloist::on_change(move || screen.request_redraw());
        let screen = w.clone();
        worker::on_answer(move || screen.request_redraw());
        tray::set_visible(true);
        self.window = Some(w)
    }

    fn setup(&mut self, ctx: &mut Context) {
        ctx.theme.dark = true;
        ctx.theme.accent = ACCENT;
        ctx.theme.body_size = 15.;
        ctx.theme.glass_tint = 0.22;
        ctx.theme.thick.blur = 32.;
        ctx.theme.regular.blur = 24.;
        ctx.quality = Quality::Reduced;
        session::saved_look(ctx);
        css::apply_to_context(ctx, ACCENT);
        self.glow = Some(glow(ctx));
        if !signed_out().exists() {
            self.connect(false)
        }
    }
    fn update(&mut self, ctx: &mut Context, _info: &FrameInfo) {
        ctx.request_repaint_after(Duration::from_millis(400));
        if let Some(w) = &self.window {
            chrome::note_shown(w);
        }
        self.sync_tray_visibility();
        self.pump_tray();
        self.pump_auth();
        css::apply_to_context(ctx, ACCENT);
        if let Some(d) = self.desk.as_mut() {
            if let Some(page) = links::next() {
                d.go(page)
            }
            d.tick(ctx);
            d.shell(ctx, self.glow.unwrap());
            d.windows(self.window.as_deref());
            if d.v.logout {
                if std::fs::write(signed_out(), b"").is_ok() && login::logout().is_ok() {
                    d.shutdown(ctx);
                    self.manual_updates = d.extra.manual_updates;
                    self.close_behavior = d.extra.close_behavior;
                    self.updater = std::mem::take(&mut d.updater);
                    self.desk = None;
                    self.auth = Auth::Start(tr("Sign in to listen on this device."));
                } else {
                    d.v.logout = false;
                    let _ = std::fs::remove_file(signed_out());
                    ctx.toast(Some(Icon::Warning), tr("Couldn’t sign out. Try again."))
                }
            }
        } else {
            background(ctx, self.glow.unwrap(), 0x1fa39b);
            self.login_screen(ctx);
            let reduce = ctx.theme.reduce_motion;
            self.updater.show(ctx, reduce);
        }
        self.sync_taskbar();
        match self.update_tick(Some(ctx.time)) {
            updater::Tick::Nothing => {}
            updater::Tick::Say(icon, text) => ctx.toast(Some(icon), text),
            updater::Tick::Restart => ctx
                .host_commands
                .push(rust_glass::context::HostCommand::Close),
        }
        if let Some(w) = &self.window {
            let updater = match &self.desk {
                Some(d) => &d.updater,
                None => &self.updater,
            };
            let update = updater.offered().is_some() && !updater.visible();
            let timer = self.desk.as_ref().and_then(Desk::sleep_clock);
            match chrome::controls(ctx, w, update, timer.as_deref()) {
                Some(chrome::Pressed::Update) => match &mut self.desk {
                    Some(d) => d.updater.open(ctx.time),
                    None => self.updater.open(ctx.time),
                },
                Some(chrome::Pressed::TimerOff) => {
                    if let Some(d) = &mut self.desk {
                        d.clear_sleep(Some(ctx))
                    }
                }
                None => {}
            }
        }
    }
    fn close_requested(&mut self, ctx: &mut Context) -> bool {
        let (close, restarting) = match &self.desk {
            Some(d) => (d.extra.close_behavior, d.updater.restarting()),
            None => (self.close_behavior, self.updater.restarting()),
        };
        if stays_in_tray(close, tray::enabled() && tray::can_hide(), restarting || tray::exiting()) {
            ctx.hide_window();
            tray::set_visible(false);
            return false;
        }
        // Soloist can take a moment to end: the window does not wait for it.
        if let Some(w) = &self.window {
            w.set_visible(false);
            if !restarting {
                // Whoever opens the app meanwhile waits for this one to end,
                // instead of bringing back a window that is about to go.
                w.set_title("");
                #[cfg(windows)]
                instance::mark(w, false);
            }
        }
        self.shutdown();
        true
    }
}
fn graphics_log() -> Option<GraphicsLog> {
    let dir = flywave_core::user_data::data_dir();
    std::fs::create_dir_all(&dir).ok()?;
    Some(GraphicsLog { path: dir.join("graphics.txt"), version: env!("CARGO_PKG_VERSION").into() })
}
fn run_app() -> Result<(), String> {
    #[cfg(windows)]
    if let Some(result) = setup::startup() {
        return result;
    }
    // What comes after a link was not written by us either.
    let link = links::given();
    let handoff = link.is_none()
        && std::env::args_os()
            .skip(1)
            .any(|arg| arg.to_str() == Some("--replace-instance"));
    // Opened by Windows at sign-in: ready in the tray, out of the way.
    let quiet = link.is_none()
        && tray::can_hide()
        && !signed_out().exists()
        && std::env::args_os().any(|arg| arg.to_str() == Some(autostart::QUIET));
    let instance = match instance::acquire(handoff, link.as_deref()) {
        instance::Start::First(guard) => {
            if let Some(link) = link {
                links::arrived(link)
            }
            guard
        }
        instance::Start::Existing => return Ok(()),
    };
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let _enter = rt.enter();
    let app = FlyWave {
        window: None,
        #[cfg(windows)]
        title: String::new(),
        auth: Auth::Start(tr("Sign in to listen on this device.")),
        rx: mpsc::channel().1,
        task: None,
        desk: None,
        glow: None,
        login_since: None,
        quiet,
        updater: Default::default(),
        manual_updates: session::manual_updates(),
        close_behavior: session::close_behavior(),
    };
    let result = run(
        Options {
            title: tr("Fly Wave").into(),
            icon: Some(chrome::app_icon()),
            size: (1340., 844.),
            min_size: (760., 540.),
            visible: !quiet,
            graphics_log: graphics_log(),
            ..Default::default()
        },
        app,
    );
    // Dropping the runtime would wait for blocking jobs (decoding, scans) and
    // keep a closed app running.
    drop(_enter);
    rt.shutdown_timeout(Duration::from_secs(1));
    drop(instance);
    result
}

fn report_startup_error(error: &str) {
    let dir = user_data::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("startup-error.log"), format!("{error}\n"));
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        let body: Vec<u16> = format!("{}\n\n{error}", tr("Fly Wave couldn’t start:"))
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let title: Vec<u16> = tr("Fly Wave").encode_utf16().chain(Some(0)).collect();
        unsafe {
            MessageBoxW(
                None,
                PCWSTR(body.as_ptr()),
                PCWSTR(title.as_ptr()),
                MB_OK | MB_ICONERROR,
            );
        }
    }
    #[cfg(not(windows))]
    eprintln!("Fly Wave couldn’t start: {error}");
}

fn main() {
    native::tune_allocator();
    let _ = i18n::init_for_launch();
    if let Err(error) = run_app() {
        report_startup_error(&error);
    }
}

struct Desk {
    #[cfg(windows)]
    setup_child: Option<std::process::Child>,
    dj: dj::PanelState,
    dj_access: Option<bool>,
    connect: connect::Receiver,
    soloist: soloist::Soloist,
    media: Option<media::Media>,
    jobs: Jobs,
    rx: mpsc::Receiver<Event>,
    /// What arrived while the window was minimized.
    held: std::collections::VecDeque<Event>,
    player: Player,
    /// Brings the equalizer to what Soloist plays.
    fx: flywave_player::SoundRoute,
    audio: Arc<PlayerState>,
    local: Arc<PlayerState>,
    prefs: Preferences,
    extra: Extras,
    presence: Option<discord::DiscordPresence>,
    route: Route,
    pages: Pages,
    loading: HashMap<Route, u64>,
    errors: HashMap<Route, &'static str>,
    serial: u64,
    likes: HashSet<String>,
    pending: Option<changes::Undo>,
    art: Art,
    movie: playback::Movie,
    updater: updater::Updater,
    news: Option<updater::News>,
    v: View,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_network_is_not_shown_as_no_account() {
        let status = |status| SpotifyError::Status { status, body: String::new() };
        let offline = no_session(&status(503));
        for err in [SpotifyError::MissingToken, status(400), status(401)] {
            assert_ne!(no_session(&err), offline);
        }
        for language in i18n::Language::ALL.into_iter().skip(1) {
            assert!(i18n::lookup(language, offline).is_some(), "{language:?}");
        }
    }
}

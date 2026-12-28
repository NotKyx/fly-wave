//! Runs Soloist, Spotify's own headless player, as this computer's sound.
//!
//! Spotify refuses audio keys to independent players on many accounts. Soloist
//! is the player Spotify publishes for such apps: Fly Wave downloads it from
//! Spotify, starts it without a window, and drives it through Connect. A
//! thread here owns the process; the window only reads [`Status`].
use crate::beacon::Beacon;
use flywave_core::{pairing::PairError, spclient::AudioQuality};
use flywave_player::Player;
use std::{
    io::{BufRead, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU16, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio_tungstenite::tungstenite::{self, Message, WebSocket};

/// Spotify publishes Soloist for more systems; only this one is tested here.
pub const SUPPORTED: bool = cfg!(all(windows, target_arch = "x86_64"));
pub const KEY_PAGE: &str = "https://developer.spotify.com/dashboard/soloist";
pub const DEVICE_NAME: &str = "Fly Wave";
const ARCHIVE: &str = "https://soloist-builds.spotifycdn.com/soloist_release_windows_x86_64.zip";
const EXE: &str = "soloist.exe";
const ARCHIVE_LIMIT: u64 = 80 * 1024 * 1024;
const EXPANDED_LIMIT: u64 = 160 * 1024 * 1024;
const DAY: u64 = 86_400;
/// Spotify stops every build 90 days after it was made.
const LIFETIME: u64 = 90 * DAY;
/// Exit code of a build that is past its date.
const EXPIRED: i32 = 10;
const RETRIES: [u64; 3] = [2, 10, 30];
/// How long a saved pairing gets to sign in before the app asks to pair.
const RESTORE: Duration = Duration::from_secs(8);
/// How often to look for the network while there is none.
const LOOK_AGAIN: Duration = Duration::from_secs(5);
/// Soloist repeats a new level back; older ones may still be on their way.
const ECHO: Duration = Duration::from_secs(1);

type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Off,
    Downloading,
    Starting,
    NeedsKey,
    /// Spotify did not accept the saved key.
    BadKey,
    /// Running, but it could not sign in by itself: it has to be chosen from a
    /// signed-in Spotify app.
    Pairing,
    Ready,
    NoDownload,
    /// Spotify cannot be reached. It starts by itself once it can.
    Offline,
    Failed,
}

/// What Soloist says that it is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sound {
    #[default]
    Idle,
    Loading,
    Playing,
    Paused,
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub state: State,
    pub device_id: String,
    pub version: String,
    /// Unix seconds after which this build stops working.
    pub expires: u64,
    /// Whether Soloist itself says that it is the active device.
    pub active: bool,
    pub sound: Sound,
    /// The process that plays, while there is one.
    pub pid: Option<u32>,
    /// What Soloist says about the sound of this song.
    pub format: String,
    /// Where the song is, from the player itself.
    pub spot: Option<Spot>,
    /// The chosen output came or went since this process started, which is
    /// the only time Soloist looks for it.
    pub astray: bool,
}

/// A place in a song and the moment it was there, to count on from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spot {
    pub uri: String,
    position_ms: f64,
    at_ms: u64,
    speed: f64,
    /// When the song came on, while the player only counts from its start.
    began_ms: Option<u64>,
    /// How much further in than that a mixed song began.
    further_ms: f64,
}

impl Spot {
    pub fn position_at(&self, now_ms: u64) -> u64 {
        (self.counted(now_ms) + self.further_ms).max(0.) as u64
    }
    /// The place by the player's own count.
    fn counted(&self, now_ms: u64) -> f64 {
        let gone = now_ms.saturating_sub(self.at_ms) as f64;
        self.position_ms + gone * self.speed
    }
    fn stop_or_go(&mut self, speed: f64, now_ms: u64) {
        self.position_ms = self.counted(now_ms);
        (self.at_ms, self.speed) = (now_ms, speed);
    }
    /// Notes where the servers say that the song was at `since_ms`. A song that
    /// is mixed in begins further on, but the player counts it from zero until
    /// the transition is over. The servers know at once.
    fn came_in(&mut self, uri: &str, place_ms: u64, since_ms: u64, now_ms: u64) {
        let Some(began) = self.began_ms.filter(|_| self.uri == uri) else {
            return;
        };
        let counted = self.counted(now_ms);
        let further = place_ms as f64 - counted;
        // Not what they still say of an earlier time that it played.
        if since_ms + 3_000 >= began && further > 1_500. {
            // Their word took a while to get here, and the song went on. Only
            // the first one counts, and not for long: their clock can be another.
            let late = if self.further_ms == 0. {
                (counted - self.counted(since_ms.max(began).min(now_ms))).clamp(0., 2_000.)
            } else {
                0.
            };
            self.further_ms = self.further_ms.max(further + late);
        }
    }
}

/// Lets the thread that listens to the player show a change at once.
static SCREEN: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
pub fn on_change(show: impl Fn() + Send + Sync + 'static) {
    let _ = SCREEN.set(Box::new(show));
}

/// Sends a command, or does something else when the player did not take it.
type Direct = (serde_json::Value, Box<dyn FnOnce() + Send>);

/// Controls the player inside this computer, in less than a millisecond,
/// instead of through Spotify's servers and back.
#[derive(Clone)]
pub struct Control(Sender<Direct>);

impl Control {
    fn spawn(port: Arc<AtomicU16>) -> Self {
        let (tx, rx) = mpsc::channel::<Direct>();
        std::thread::spawn(move || {
            for (command, otherwise) in rx {
                if !deliver(port.load(Ordering::Acquire), &command) {
                    otherwise();
                }
            }
        });
        Self(tx)
    }
    /// `command` is one for Spotify's servers. Hands back `otherwise` when the
    /// player has no such command of its own.
    pub fn send(
        &self,
        command: &serde_json::Value,
        otherwise: Box<dyn FnOnce() + Send>,
    ) -> std::result::Result<(), Box<dyn FnOnce() + Send>> {
        match own_command(command) {
            Some(own) => self.0.send((own, otherwise)).map_err(|e| e.0 .1),
            None => Err(otherwise),
        }
    }
}

fn own_command(command: &serde_json::Value) -> Option<serde_json::Value> {
    let value = &command["value"];
    let (name, field) = match command["endpoint"].as_str()? {
        "pause" => ("pause", None),
        "resume" => ("play", None),
        "skip_prev" => ("skip_prev", None),
        // To a certain song only the servers know how.
        "skip_next" if command["track"].is_null() => ("skip_next", None),
        "seek_to" => ("seek", Some("position_ms")),
        "set_shuffling_context" => ("set_shuffle", Some("enabled")),
        "set_repeating_context" => ("set_repeat_context", Some("enabled")),
        "set_repeating_track" => ("set_repeat_track", Some("enabled")),
        _ => return None,
    };
    let mut own = serde_json::json!({"type": "command", "command": name});
    if let Some(field) = field {
        own[field] = value.clone();
    }
    Some(own)
}

/// Whether the player took the command. One that was sent and not answered
/// counts as taken: sending it twice would skip two songs.
fn deliver(port: u16, command: &serde_json::Value) -> bool {
    if port == 0 {
        return false;
    }
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let wait = Duration::from_millis(400);
    let Ok(stream) = TcpStream::connect_timeout(&address, wait) else {
        return false;
    };
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(wait));
    let Ok((mut socket, _)) = tungstenite::client(format!("ws://127.0.0.1:{port}/"), stream) else {
        return false;
    };
    if !tell(&mut socket, command.clone()) {
        return false;
    }
    let sent = Instant::now();
    while sent.elapsed() < wait {
        let Ok(Message::Text(text)) = socket.read() else {
            break;
        };
        let answer = serde_json::from_str::<serde_json::Value>(&text).unwrap_or_default();
        match answer["type"].as_str() {
            Some("command_result") => break,
            Some("error") => return false,
            _ => {}
        }
    }
    let _ = socket.close(None);
    true
}

impl Status {
    pub fn days_left(&self) -> u64 {
        self.expires.saturating_sub(now()) / DAY
    }
}

#[derive(Clone, Debug, Default)]
pub struct Config {
    pub on: bool,
    pub quality: AudioQuality,
    pub lossless: bool,
    /// Every song at a similar level. Unset leaves what the account has.
    pub normalize: Option<bool>,
    pub output: Option<String>,
    pub volume: f32,
    pub cache_mb: u64,
}

impl Config {
    /// Whether a running player has to start again. Volume is only the level
    /// it starts at, and the size of the cache can wait for the next time.
    fn restarts(&self, other: &Self) -> bool {
        self.on != other.on
            || self.quality != other.quality
            || self.lossless != other.lossless
            || self.normalize != other.normalize
            || self.output != other.output
    }
}

enum Order {
    Configure(Config),
    Key(String),
    Retry,
    /// Start again, on the output there is now.
    Reopen,
    ClearCache,
    Forget,
    Stop,
}

/// The volume in percent, shared by the slider and Soloist.
#[derive(Default)]
struct Level {
    wanted: u8,
    /// Not sent yet.
    fresh: bool,
    set: Option<Instant>,
    /// Changed from another app since the window last asked.
    heard: bool,
}

impl Level {
    fn set(&mut self, percent: u8) {
        if self.wanted != percent {
            self.wanted = percent;
            self.fresh = true;
        }
        self.set = Some(Instant::now());
        self.heard = false;
    }
    fn take(&mut self) -> Option<u8> {
        std::mem::take(&mut self.fresh).then_some(self.wanted)
    }
    fn moving(&self) -> bool {
        self.set.is_some_and(|t| t.elapsed() < ECHO)
    }
    fn hear(&mut self, percent: u8) {
        if !self.fresh && !self.moving() && percent != self.wanted {
            self.wanted = percent;
            self.heard = true;
        }
    }
}

fn percent(volume: f32) -> u8 {
    (volume.clamp(0., 1.) * 100.).round() as u8
}

pub struct Soloist {
    level: Arc<Mutex<Level>>,
    wake: Arc<AtomicBool>,
    rest: Arc<AtomicBool>,
    orders: Sender<Order>,
    status: Arc<Mutex<Status>>,
    stopped: Arc<AtomicBool>,
    control: Control,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn root() -> PathBuf {
    flywave_core::user_data::data_dir().join("soloist")
}

/// Songs kept by Soloist. The pairing is elsewhere, in its data.
pub fn cache_dir() -> PathBuf {
    root().join("cache")
}

fn has_key(data: &Path) -> bool {
    data.join("credentials").join("api_key").is_file()
}

/// Whether this computer already has a key, so playback can start by itself.
pub fn configured() -> bool {
    SUPPORTED && has_key(&root().join("data"))
}

/// What a key copied from Spotify's page can look like. The page itself and
/// text copied by mistake are refused before anything is saved.
pub fn plausible_key(text: &str) -> Option<&str> {
    let text = text.trim();
    let fits = (16..=2048).contains(&text.len())
        && text.bytes().all(|b| b.is_ascii_graphic())
        && !text.starts_with("http")
        && !text.starts_with("spotify:");
    fits.then_some(text)
}

/// Signs the player that waits at this port in to the account of the app.
pub type Signer = Arc<dyn Fn(u16) -> std::result::Result<(), PairError> + Send + Sync>;

/// Signing in without a Spotify app, before the listener is asked to use one.
struct Own {
    /// Gone once it did not work.
    signer: Option<Signer>,
    tries: u32,
    next: Instant,
    /// Since when its port is looked for.
    looking: Option<Instant>,
    answer: Option<Receiver<std::result::Result<(), PairError>>>,
    given: Option<Instant>,
    /// The last try failed for something that passes, such as the network.
    cut: bool,
}
const OWN_TRIES: u32 = 3;
const OWN_PAUSE: Duration = Duration::from_secs(3);
/// For the player to open its port, and to sign in with what it was given.
const OWN_WAIT: Duration = Duration::from_secs(15);

impl Own {
    fn new(signer: Option<Signer>) -> Self {
        let next = Instant::now();
        Self { signer, tries: 0, next, looking: None, answer: None, given: None, cut: false }
    }
    /// Goes on with it. `false` once only a Spotify app can help.
    fn go_on(&mut self, port: impl Fn() -> Option<u16>) -> bool {
        let Some(signer) = self.signer.clone() else {
            return false;
        };
        if self.given.is_some_and(|at| at.elapsed() < OWN_WAIT) {
            return true;
        }
        if let Some(answer) = &self.answer {
            let said = match answer.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(mpsc::TryRecvError::Disconnected) => None,
                Ok(said) => Some(said),
            };
            self.answer = None;
            match said {
                Some(Ok(())) => {
                    self.given = Some(Instant::now());
                    return true;
                }
                Some(Err(e)) if e.is_temporary() => {
                    self.cut = true;
                    self.next = Instant::now() + OWN_PAUSE;
                }
                _ => {
                    self.cut = false;
                    self.tries = OWN_TRIES;
                }
            }
        }
        let looked = self.looking.is_some_and(|at| at.elapsed() >= OWN_WAIT);
        if self.given.is_some() || self.tries >= OWN_TRIES || looked {
            self.signer = None;
            return false;
        }
        if Instant::now() < self.next {
            return true;
        }
        let Some(port) = port() else {
            self.looking.get_or_insert_with(Instant::now);
            self.next = Instant::now() + Duration::from_millis(300);
            return true;
        };
        (self.tries, self.looking) = (self.tries + 1, None);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || tx.send(signer(port)));
        self.answer = Some(rx);
        true
    }
}

impl Soloist {
    pub fn spawn(account: &str, config: Config, signer: Option<Signer>) -> Self {
        Self::spawn_in(root(), account, config, signer)
    }
    pub fn spawn_in(root: PathBuf, account: &str, config: Config, signer: Option<Signer>) -> Self {
        let wake = Arc::new(AtomicBool::new(false));
        let rest = Arc::new(AtomicBool::new(false));
        let level = Arc::new(Mutex::new(Level {
            wanted: percent(config.volume),
            ..Default::default()
        }));
        let (orders, rx) = mpsc::channel();
        let status = Arc::new(Mutex::new(Status::default()));
        let stopped = Arc::new(AtomicBool::new(false));
        let port = Arc::new(AtomicU16::new(0));
        let runner = Runner {
            port: port.clone(),
            root,
            account: account.to_owned(),
            status: status.clone(),
            level: level.clone(),
            wake: wake.clone(),
            rest: rest.clone(),
            orders: rx,
            config,
            update: None,
            waiting_key: None,
            online: reachable,
            signer,
        };
        let done = stopped.clone();
        std::thread::spawn(move || {
            if SUPPORTED {
                runner.run();
            }
            done.store(true, Ordering::Release);
        });
        Self {
            level,
            wake,
            rest,
            orders,
            status,
            stopped,
            control: Control::spawn(port),
        }
    }
    pub fn control(&self) -> Control {
        self.control.clone()
    }

    pub fn status(&self) -> Status {
        self.status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
    /// Where Spotify's servers say that its song was, and when.
    pub fn came_in(&self, uri: &str, place_ms: i64, since_ms: i64) {
        let mut status = self.status.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(spot) = status.spot.as_mut() {
            spot.came_in(uri, place_ms.max(0) as u64, since_ms.max(0) as u64, now_ms());
        }
    }
    /// Uses a Soloist that was started outside the app.
    #[cfg(test)]
    pub fn adopt(&self, device_id: &str, playing: bool) {
        *self.status.lock().unwrap() = Status {
            state: State::Ready,
            device_id: device_id.into(),
            version: "2.1.1.6".into(),
            expires: now() + 89 * DAY,
            active: playing,
            sound: if playing { Sound::Playing } else { Sound::Idle },
            ..Default::default()
        };
    }
    /// Asks Soloist to go quiet and stop being the active device.
    pub fn rest(&self) {
        self.rest.store(true, Ordering::Relaxed);
    }
    /// Asks Soloist to become the active device, without playing anything.
    pub fn activate(&self) {
        self.wake.store(true, Ordering::Relaxed);
    }
    /// Sets the level at once, without going through Spotify's servers.
    pub fn set_volume(&self, volume: f32) {
        self.level().set(percent(volume));
    }
    /// The level, when another app has changed it.
    pub fn heard_volume(&self) -> Option<f32> {
        let mut level = self.level();
        std::mem::take(&mut level.heard).then(|| f32::from(level.wanted) / 100.)
    }
    fn level(&self) -> std::sync::MutexGuard<'_, Level> {
        self.level.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn configure(&self, config: Config) {
        self.level().set(percent(config.volume));
        let _ = self.orders.send(Order::Configure(config));
    }
    pub fn set_key(&self, key: String) {
        let _ = self.orders.send(Order::Key(key));
    }
    pub fn retry(&self) {
        let _ = self.orders.send(Order::Retry);
    }
    pub fn reopen(&self) {
        // Asked once: the process that is ending says no more about it.
        self.status.lock().unwrap_or_else(|e| e.into_inner()).astray = false;
        let _ = self.orders.send(Order::Reopen);
    }
    /// Removes the songs it keeps. It starts again if it was running.
    pub fn clear_cache(&self) {
        let _ = self.orders.send(Order::ClearCache);
    }
    /// Signing out also removes the key and the pairing.
    pub fn forget(&self) {
        let _ = self.orders.send(Order::Forget);
        self.close();
    }
    pub fn close(&self) {
        let _ = self.orders.send(Order::Stop);
        let start = Instant::now();
        while !self.stopped.load(Ordering::Acquire) && start.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Build {
    built: u64,
    version: String,
    exe: PathBuf,
}

impl Build {
    fn usable(&self, at: u64) -> bool {
        at < self.built.saturating_add(LIFETIME)
    }
    fn name(&self) -> String {
        format!("{}-{}", self.built, self.version)
    }
}

/// `soloist 2.1.1.6 build 1797984082 (20261223) …`
fn parse_version(text: &str) -> Option<(String, u64)> {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.first() != Some(&"soloist") {
        return None;
    }
    let version = words.get(1)?;
    let safe = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_');
    if !version.bytes().all(safe) {
        return None;
    }
    let at = words.iter().position(|w| *w == "build")?;
    Some((version.to_string(), words.get(at + 1)?.parse().ok()?))
}

/// Installed builds, newest first. Each is in a folder named after its build
/// date and version, so there is no separate record to go out of step.
fn builds(app: &Path) -> Vec<Build> {
    let mut found: Vec<Build> = std::fs::read_dir(app)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let (built, version) = name.split_once('-')?;
            let exe = entry.path().join(EXE);
            Some(Build {
                built: built.parse().ok()?,
                version: version.to_owned(),
                exe: exe.is_file().then_some(exe)?,
            })
        })
        .collect();
    found.sort_by(|a, b| b.built.cmp(&a.built));
    found
}

fn hidden(exe: &Path) -> Command {
    let mut command = Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
}

fn unpack(archive: impl Read + std::io::Seek, to: &Path) -> Result<()> {
    const BAD: &str = "Unexpected Soloist archive";
    let mut zip = zip::ZipArchive::new(archive).map_err(|_| BAD)?;
    if zip.len() > 64 {
        return Err(BAD);
    }
    let mut left = EXPANDED_LIMIT;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|_| BAD)?;
        let path = entry.name().map_err(|_| BAD)?.into_owned();
        // Only these names are ever written, so no path in it is followed.
        let Some(name) = [EXE, "THIRD_PARTY_LICENSES.txt", "CHANGELOG.md"]
            .into_iter()
            .find(|n| entry.is_file() && path.rsplit('/').next() == Some(n))
        else {
            continue;
        };
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(to.join(name))
            .map_err(|_| BAD)?;
        let written =
            std::io::copy(&mut (&mut entry).take(left + 1), &mut file).map_err(|_| BAD)?;
        left = left.checked_sub(written).ok_or(BAD)?;
    }
    to.join(EXE).is_file().then_some(()).ok_or(BAD)
}

/// Fetches Spotify's current build and installs it beside the others.
fn download(app: &Path) -> Result<Build> {
    const OFFLINE: &str = "Soloist could not be downloaded";
    std::fs::create_dir_all(app).map_err(|_| "Soloist could not be saved")?;
    let response = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(180))
        .no_gzip()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .and_then(|c| c.get(ARCHIVE).send())
        .and_then(|r| r.error_for_status())
        .map_err(|_| OFFLINE)?;
    let mut bytes = Vec::new();
    response
        .take(ARCHIVE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| OFFLINE)?;
    if bytes.len() as u64 > ARCHIVE_LIMIT {
        return Err("Soloist download is too large");
    }
    let stage = app.join(format!("staging-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir(&stage).map_err(|_| "Soloist could not be saved")?;
    let result = unpack(std::io::Cursor::new(bytes), &stage).and_then(|()| install(app, &stage));
    let _ = std::fs::remove_dir_all(&stage);
    result
}

/// What is left of an install that was cut short, as when the computer went off.
fn drop_stages(app: &Path) {
    for entry in std::fs::read_dir(app).into_iter().flatten().flatten() {
        if entry.file_name().to_str().is_some_and(|n| n.starts_with("staging-")) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

fn install(app: &Path, stage: &Path) -> Result<Build> {
    const BROKEN: &str = "Soloist does not run on this computer";
    let output = hidden(&stage.join(EXE))
        .arg("-V")
        .stdin(Stdio::null())
        .output()
        .map_err(|_| BROKEN)?;
    let (version, built) = parse_version(&String::from_utf8_lossy(&output.stdout)).ok_or(BROKEN)?;
    let mut build = Build {
        built,
        version,
        exe: PathBuf::new(),
    };
    if !build.usable(now()) {
        return Err("Soloist build has expired");
    }
    let name = build.name();
    if app.join(format!("bad-{name}")).exists() {
        return Err("Soloist build does not work on this computer");
    }
    let home = app.join(name);
    build.exe = home.join(EXE);
    place(stage, &home)?;
    Ok(build)
}

/// Puts a build where it belongs, unless it is there and whole.
fn place(stage: &Path, home: &Path) -> Result<()> {
    if home.join(EXE).is_file() {
        return Ok(());
    }
    // What an antivirus left of it: nothing can take its place while it is there.
    let _ = std::fs::remove_dir_all(home);
    // It may still be reading the new program.
    let start = Instant::now();
    while std::fs::rename(stage, home).is_err() {
        if start.elapsed() > Duration::from_secs(5) {
            return Err("Soloist could not be saved");
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(())
}

fn quality_level(quality: AudioQuality) -> Option<u8> {
    match quality {
        AudioQuality::Auto => None,
        AudioQuality::High => Some(4),
        AudioQuality::Normal => Some(3),
        AudioQuality::Low => Some(2),
    }
}

/// The same choice as Spotify's servers count it.
pub fn kept_level(lossless: bool, quality: AudioQuality) -> u8 {
    if lossless {
        6
    } else {
        quality_level(quality).unwrap_or(0)
    }
}

/// How Soloist names the tiers of its settings: 96, 160 and 320 kbps.
fn format_name(quality: &serde_json::Value) -> String {
    match quality["tier"].as_str() {
        Some("lossless") => match quality["source_bit_depth"].as_u64() {
            Some(bits) => format!("FLAC {bits}-bit"),
            None => "FLAC".into(),
        },
        Some("very_high") => "320 kbps".into(),
        Some("high") => "160 kbps".into(),
        Some("normal") => "96 kbps".into(),
        Some("low") => "24 kbps".into(),
        _ => String::new(),
    }
}

/// Whether this version has `--volume-normalization`.
fn normalizes(version: &str) -> bool {
    let mut parts = version.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0)) >= (2, 1)
}

/// `text` with the streaming quality set, and every other line unchanged.
fn with_quality(text: &str, quality: Option<u8>) -> String {
    const KEYS: [&str; 2] = [
        "audio.play_bitrate_enumeration",
        "audio.play_bitrate_non_metered_enumeration",
    ];
    let ours = |line: &&str| {
        KEYS.iter()
            .any(|k| line.strip_prefix(k).is_some_and(|r| r.starts_with('=')))
    };
    let mut out: String = text
        .lines()
        .filter(|line| !ours(line))
        .flat_map(|line| [line, "\n"])
        .collect();
    if let Some(level) = quality {
        for key in KEYS {
            out.push_str(&format!("{key}={level}\n"));
        }
    }
    out
}

/// Soloist has no option for quality: it reads it from its settings files.
fn apply_quality(data: &Path, quality: Option<u8>) {
    let settings = data.join("settings");
    if std::fs::create_dir_all(&settings).is_err() {
        return;
    }
    let users = std::fs::read_dir(settings.join("Users"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|user| user.path().join("prefs"))
        .filter(|path| path.is_file());
    for path in std::iter::once(settings.join("prefs")).chain(users) {
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(_) => continue,
        };
        let updated = with_quality(&text, quality);
        if updated != text {
            let staged = path.with_extension("flywave");
            if std::fs::write(&staged, updated).is_ok() {
                let _ = std::fs::rename(&staged, &path);
            }
        }
    }
}

/// Ends the player when Fly Wave ends, however it ends: Windows closes the
/// job's only handle with this process and then stops what is in the job.
#[cfg(windows)]
struct Bond(#[allow(dead_code)] std::os::windows::io::OwnedHandle);
#[cfg(windows)]
impl Bond {
    fn new(child: &Child) -> Option<Self> {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use windows::Win32::{
            Foundation::HANDLE,
            System::JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
                SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            },
        };
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // The new handle has no other owner, the class matches the structure
        // passed, and the child's handle is open for as long as `child` is.
        unsafe {
            let job = CreateJobObjectW(None, windows::core::PCWSTR::null()).ok()?;
            let owned = OwnedHandle::from_raw_handle(job.0);
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                std::mem::size_of_val(&limits) as u32,
            )
            .ok()?;
            AssignProcessToJobObject(job, HANDLE(child.as_raw_handle())).ok()?;
            Some(Self(owned))
        }
    }
}

struct Process {
    child: Child,
    #[cfg(windows)]
    _bond: Option<Bond>,
    /// Soloist said that Spotify refused the key.
    refused: Arc<AtomicBool>,
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Whether Spotify answers at all. Blocks for a few seconds at worst.
pub fn reachable() -> bool {
    use std::net::ToSocketAddrs;
    ("accounts.spotify.com", 443)
        .to_socket_addrs()
        .is_ok_and(|mut all| {
            all.any(|a| TcpStream::connect_timeout(&a, Duration::from_secs(2)).is_ok())
        })
}

/// The output can name the account, so it is only searched, never kept.
fn watch(output: impl Read + Send + 'static, refused: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        let mut reader = std::io::BufReader::new(output);
        let mut line = Vec::new();
        while reader.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            if String::from_utf8_lossy(&line).contains("login failed") {
                refused.store(true, Ordering::Relaxed);
            }
            line.clear();
        }
    });
}

type Socket = WebSocket<TcpStream>;

fn open_socket(port: u16) -> Option<Socket> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let stream = TcpStream::connect_timeout(&address, Duration::from_secs(3)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    let url = format!("ws://127.0.0.1:{port}/");
    let (mut socket, _) = tungstenite::client(url, stream).ok()?;
    socket.get_ref().set_read_timeout(Some(CALM)).ok()?;
    ask(&mut socket, "get_auth_state").then_some(())?;
    Some(socket)
}

/// How long the thread listens before it looks for something new to send:
/// often while the volume moves, rarely otherwise.
const CALM: Duration = Duration::from_millis(150);
const QUICK: Duration = Duration::from_millis(25);

fn tell(socket: &mut Socket, command: serde_json::Value) -> bool {
    socket.send(Message::text(command.to_string())).is_ok()
}
fn ask(socket: &mut Socket, command: &str) -> bool {
    tell(
        socket,
        serde_json::json!({"type":"command","command":command}),
    )
}

enum End {
    Order(Order),
    Expired,
    Crashed { refused: bool },
    Offline,
    Updated,
}

struct Runner {
    /// Where the player takes commands, or zero while it takes none.
    port: Arc<AtomicU16>,
    root: PathBuf,
    account: String,
    status: Arc<Mutex<Status>>,
    level: Arc<Mutex<Level>>,
    wake: Arc<AtomicBool>,
    rest: Arc<AtomicBool>,
    orders: Receiver<Order>,
    config: Config,
    update: Option<Receiver<Result<Build>>>,
    /// A key given before there was a player to save it.
    waiting_key: Option<String>,
    /// Whether Spotify can be reached. Soloist reports a missing network as a
    /// failed login too, which says nothing about the key.
    online: fn() -> bool,
    signer: Option<Signer>,
}

impl Runner {
    fn data(&self) -> PathBuf {
        self.root.join("data")
    }
    fn app(&self) -> PathBuf {
        self.root.join("app")
    }
    fn level(&self) -> std::sync::MutexGuard<'_, Level> {
        self.level.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn set(&self, state: State) {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).state = state;
    }
    fn forget_data(&self) {
        let _ = std::fs::remove_dir_all(self.data());
        let _ = std::fs::remove_file(self.root.join("account"));
    }

    /// The key and pairing belong to one Spotify account. Signing in with
    /// another one must not play through the first.
    fn claim(&self) {
        if self.account.is_empty() {
            return;
        }
        let digest = ring::digest::digest(&ring::digest::SHA256, self.account.as_bytes());
        let owner: String = digest.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        let marker = self.root.join("account");
        match std::fs::read_to_string(&marker) {
            Ok(saved) if saved.trim() == owner => return,
            Ok(_) => self.forget_data(),
            Err(_) => {}
        }
        let _ = std::fs::create_dir_all(&self.root);
        let _ = std::fs::write(marker, owner);
    }

    fn save_key(&self, key: &str) -> bool {
        let Some(build) = self.current() else {
            return false;
        };
        let _ = std::fs::create_dir_all(self.data());
        let child = hidden(&build.exe)
            .arg("setup-api-key")
            .arg("--data-dir")
            .arg(self.data())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut child) = child else { return false };
        // Through a pipe: arguments of a process can be read by other programs.
        let sent = child
            .stdin
            .take()
            .is_some_and(|mut pipe| writeln!(pipe, "{key}").is_ok());
        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(exit)) => return sent && exit.success(),
                Ok(None) if start.elapsed() < Duration::from_secs(15) => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return false;
                }
            }
        }
    }

    fn take_key(&mut self, key: &str) {
        self.set(State::Starting);
        if self.save_key(key) {
            return;
        }
        if (self.online)() {
            self.set(State::BadKey);
        } else {
            self.waiting_key = Some(key.to_owned());
            self.set(State::Offline);
        }
    }

    /// Waits for the network, or for an order; `false` ends the thread.
    fn wait_online(&mut self) -> bool {
        self.set(State::Offline);
        while !(self.online)() {
            match self.orders.recv_timeout(LOOK_AGAIN) {
                Ok(order) => return self.apply(order),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return false,
            }
        }
        true
    }

    fn current(&self) -> Option<Build> {
        builds(&self.app()).into_iter().find(|b| b.usable(now()))
    }

    /// Applies an order; `false` ends the thread.
    fn apply(&mut self, order: Order) -> bool {
        match order {
            Order::Configure(config) => self.config = config,
            // Soloist itself saves the key, so it waits for the download.
            Order::Key(key) if self.current().is_none() => self.waiting_key = Some(key),
            Order::Key(key) => self.take_key(&key),
            Order::Retry | Order::Reopen => {}
            Order::ClearCache => {
                let _ = std::fs::remove_dir_all(self.root.join("cache"));
            }
            Order::Forget => self.forget_data(),
            Order::Stop => return false,
        }
        true
    }

    fn wait(&mut self) -> bool {
        match self.orders.recv() {
            Ok(order) => self.apply(order),
            Err(_) => false,
        }
    }

    fn run(mut self) {
        self.claim();
        let mut crashes = 0;
        let mut downloaded = false;
        loop {
            if !self.config.on {
                self.set(State::Off);
                crashes = 0;
                if !self.wait() {
                    break;
                }
                continue;
            }
            let Some(build) = self.current() else {
                self.set(State::Downloading);
                let ok = !downloaded && download(&self.app()).is_ok();
                downloaded = ok;
                if !ok {
                    self.set(State::NoDownload);
                    if !self.wait() {
                        break;
                    }
                }
                continue;
            };
            downloaded = false;
            self.prune();
            {
                let mut s = self.status.lock().unwrap_or_else(|e| e.into_inner());
                s.version = build.version.clone();
                s.expires = build.built + LIFETIME;
            }
            if let Some(key) = self.waiting_key.take() {
                self.take_key(&key);
            }
            if self.waiting_key.is_some() {
                if !self.wait_online() {
                    break;
                }
                continue;
            }
            if !has_key(&self.data()) {
                let refused = self.status.lock().unwrap_or_else(|e| e.into_inner()).state
                    == State::BadKey;
                if !refused {
                    self.set(State::NeedsKey);
                }
                if !self.wait() {
                    break;
                }
                continue;
            }
            self.set(State::Starting);
            let started = Instant::now();
            let end = self.supervise(&build);
            self.port.store(0, Ordering::Release);
            {
                let mut s = self.status.lock().unwrap_or_else(|e| e.into_inner());
                s.pid = None;
                s.spot = None;
                s.format.clear();
                s.active = false;
                s.sound = Sound::Idle;
                // Nothing takes a song until the next one is ready.
                if s.state == State::Ready {
                    s.state = State::Starting;
                }
            }
            if started.elapsed() > Duration::from_secs(120) {
                crashes = 0;
            }
            match end {
                End::Order(order) => {
                    crashes = 0;
                    if !self.apply(order) {
                        break;
                    }
                }
                End::Updated => crashes = 0,
                End::Expired => {
                    // The clock here disagrees with the build; do not run it again.
                    self.set_aside(&build);
                }
                End::Offline => {
                    crashes = 0;
                    if !self.wait_online() {
                        break;
                    }
                }
                End::Crashed { .. } if !(self.online)() => {
                    crashes = 0;
                    if !self.wait_online() {
                        break;
                    }
                }
                End::Crashed { refused } => {
                    if let Some(wait) = RETRIES.get(crashes) {
                        crashes += 1;
                        if refused {
                            self.set(State::BadKey);
                        }
                        match self.orders.recv_timeout(Duration::from_secs(*wait)) {
                            Ok(order) => {
                                if !self.apply(order) {
                                    break;
                                }
                            }
                            Err(RecvTimeoutError::Timeout) => {}
                            Err(RecvTimeoutError::Disconnected) => break,
                        }
                        continue;
                    }
                    crashes = 0;
                    let older = builds(&self.app())
                        .iter()
                        .any(|b| b.built < build.built && b.usable(now()));
                    if !refused && older {
                        self.set_aside(&build);
                        continue;
                    }
                    self.set(if refused {
                        State::BadKey
                    } else {
                        State::Failed
                    });
                    if !self.wait() {
                        break;
                    }
                }
            }
        }
        self.set(State::Off);
    }

    /// Keeps a build that does not work from being chosen or installed again.
    fn set_aside(&self, build: &Build) {
        if let Some(home) = build.exe.parent() {
            let bad = self.app().join(format!("bad-{}", build.name()));
            if std::fs::rename(home, bad).is_err() {
                let _ = std::fs::remove_dir_all(home);
            }
        }
    }

    /// Leaves the build in use and the one before it.
    fn prune(&self) {
        for old in builds(&self.app()).into_iter().skip(2) {
            if let Some(home) = old.exe.parent() {
                let _ = std::fs::remove_dir_all(home);
            }
        }
        drop_stages(&self.app());
    }

    fn launch(&self, build: &Build, output: Option<&str>) -> Option<Process> {
        let data = self.data();
        for file in ["ws.port", "ws.addr"] {
            let _ = std::fs::remove_file(data.join(file));
        }
        let level = quality_level(self.config.quality);
        apply_quality(&data, if self.config.lossless { Some(5) } else { level });
        let mut command = hidden(&build.exe);
        command
            .args(["--device-name", DEVICE_NAME])
            .args(["--integrator-name", "fly-wave"])
            // Only this computer may reach the control port: it has no password.
            .args(["--ws", "127.0.0.1:0"])
            .arg("--cache-size")
            .arg(self.config.cache_mb.clamp(128, 16384).to_string())
            .arg("--initial-volume")
            .arg(self.level().wanted.to_string())
            .arg("--data-dir")
            .arg(&data)
            .arg("--cache-dir")
            .arg(self.root.join("cache"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(output) = output {
            let id = output.split_once(':').map_or(output, |(_, id)| id);
            command.args(["--audio-device", id]);
        }
        if let Some(on) = self.config.normalize.filter(|_| normalizes(&build.version)) {
            command.args(["--volume-normalization", if on { "normal" } else { "off" }]);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // Ahead of what fills the processor, such as a game: it needs
            // little, but on time. No window, and above normal priority.
            command.creation_flags(0x0800_0000 | 0x0000_8000);
        }
        let mut child = command.spawn().ok()?;
        let refused = Arc::new(AtomicBool::new(false));
        if let Some(out) = child.stdout.take() {
            watch(out, refused.clone());
        }
        if let Some(err) = child.stderr.take() {
            watch(err, refused.clone());
        }
        Some(Process {
            #[cfg(windows)]
            _bond: Bond::new(&child),
            child,
            refused,
        })
    }

    /// Runs one Soloist until it ends or an order needs it stopped.
    fn supervise(&mut self, build: &Build) -> End {
        // Without its output Soloist would be silent; without one named, it
        // follows the system's.
        let chosen = self.config.output.clone();
        let there = chosen.as_deref().is_some_and(Player::has_output);
        let (mut strays, mut listed) = (0, Instant::now());
        let Some(mut process) = self.launch(build, chosen.as_deref().filter(|_| there)) else {
            return End::Crashed { refused: false };
        };
        {
            let mut status = self.status.lock().unwrap_or_else(|e| e.into_inner());
            status.active = false;
            status.sound = Sound::Idle;
            status.spot = None;
            status.astray = false;
            status.pid = Some(process.child.id());
        }
        let data = self.data();
        let started = Instant::now();
        let mut socket: Option<Socket> = None;
        let mut lost = 0;
        let mut asked = Instant::now();
        let mut idle = true;
        let mut updated = false;
        let mut login = None;
        let restore = if data.join("cache").join("Users").is_dir() {
            RESTORE
        } else {
            Duration::ZERO
        };
        let mut signed_out = Instant::now();
        let mut quick = false;
        let mut beacon: Option<Beacon> = None;
        let mut own = Own::new(self.signer.clone());
        let mut looked = Instant::now();
        // The network is only checked when it would explain what went wrong.
        let mut checked = false;
        loop {
            let refused = process.refused.load(Ordering::Relaxed);
            match process.child.try_wait() {
                Ok(None) => {}
                Ok(Some(exit)) if exit.code() == Some(EXPIRED) => return End::Expired,
                _ => return End::Crashed { refused },
            }
            match self.orders.try_recv() {
                Ok(Order::Configure(config)) if !config.restarts(&self.config) => {
                    self.config = config;
                }
                Ok(Order::Retry) => {}
                Ok(order) => return End::Order(order),
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => return End::Order(Order::Stop),
            }
            if let Some(id) = &chosen {
                if listed.elapsed() > Duration::from_secs(if idle { 5 } else { 1 }) {
                    listed = Instant::now();
                    let astray = strayed(there, Player::has_output(id), &mut strays);
                    self.status.lock().unwrap_or_else(|e| e.into_inner()).astray = astray;
                }
            }
            // While an account is signed in a song may play from what is loaded.
            let blamed = refused && login != Some(true);
            let unpaired = login == Some(false)
                && !restore.is_zero()
                && signed_out.elapsed() >= restore;
            if !blamed && !unpaired {
                checked = false;
            } else if !checked {
                if !(self.online)() {
                    return End::Offline;
                }
                checked = true;
            }
            if blamed {
                self.set(State::BadKey);
            }
            let Some(link) = &mut socket else {
                let port = std::fs::read_to_string(data.join("ws.port"))
                    .ok()
                    .and_then(|p| p.trim().parse::<u16>().ok())
                    .filter(|p| *p != 0);
                socket = port.and_then(open_socket);
                quick = false;
                if socket.is_some() {
                    let id = std::fs::read_to_string(data.join(".device_id")).unwrap_or_default();
                    self.status
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .device_id = id.trim().to_owned();
                } else if started.elapsed() > Duration::from_secs(25) {
                    return End::Crashed { refused };
                } else {
                    std::thread::sleep(Duration::from_millis(100));
                }
                continue;
            };
            let mut open = true;
            if login == Some(true) {
                let (level, moving) = {
                    let mut level = self.level();
                    (level.take(), level.moving())
                };
                if let Some(volume) = level {
                    open = tell(
                        link,
                        serde_json::json!({"type":"command","command":"set_volume","volume":volume}),
                    );
                }
                if self.rest.swap(false, Ordering::Relaxed) {
                    open &= ask(link, "deactivate");
                }
                if self.wake.swap(false, Ordering::Relaxed) {
                    open &= ask(link, "activate");
                }
                if moving != quick {
                    quick = moving;
                    let wait = if quick { QUICK } else { CALM };
                    let _ = link.get_ref().set_read_timeout(Some(wait));
                }
            }
            match link.read() {
                Ok(Message::Text(text)) => {
                    if let Some(now) = self.heard(&text, &process.refused, &mut idle) {
                        if now && login != Some(true) {
                            // Soloist comes back with a level of its own.
                            self.level().fresh = true;
                        } else if !now && login != Some(false) {
                            signed_out = Instant::now();
                        }
                        login = Some(now);
                        let port = link.get_ref().peer_addr().map_or(0, |a| a.port());
                        self.port.store(if now { port } else { 0 }, Ordering::Release);
                    }
                }
                Ok(Message::Close(_)) => open = false,
                Ok(_) => {}
                Err(tungstenite::Error::Io(e))
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                Err(_) => open = false,
            }
            if login == Some(false) && !process.refused.load(Ordering::Relaxed) {
                // Signing in with a saved pairing takes a moment.
                let alone = signed_out.elapsed() < restore
                    || own.go_on(|| crate::beacon::listening_port(&build.exe));
                if !alone && std::mem::take(&mut own.cut) && !(self.online)() {
                    return End::Offline;
                }
                self.set(if alone { State::Starting } else { State::Pairing });
                if beacon.is_none()
                    && !alone
                    && looked.elapsed() > Duration::from_millis(500)
                {
                    looked = Instant::now();
                    beacon = Beacon::start(&build.exe);
                }
            } else if login == Some(true) {
                // From now on Spotify's servers list it.
                beacon = None;
                if own.tries > 0 {
                    own = Own::new(self.signer.clone());
                }
            }
            let often = if login == Some(true) { 20 } else { 2 };
            if open && asked.elapsed() > Duration::from_secs(often) {
                asked = Instant::now();
                open = ask(link, "get_auth_state");
                updated |= self.look_for_update(build);
            }
            if !open {
                self.port.store(0, Ordering::Release);
                socket = None;
                lost += 1;
                if lost > 3 {
                    return End::Crashed { refused };
                }
                // If it ended, that shows in a moment; asking a closed port
                // for an answer takes seconds.
                std::thread::sleep(Duration::from_millis(100));
            }
            if updated && idle {
                return End::Updated;
            }
        }
    }

    /// Takes in one message. Returns whether an account is signed in, when the
    /// message says so.
    fn heard(&self, text: &str, refused: &AtomicBool, idle: &mut bool) -> Option<bool> {
        let event = serde_json::from_str::<serde_json::Value>(text).ok()?;
        let mut login = None;
        match event["type"].as_str() {
            Some("auth_state") => {
                login = event["logged_in"].as_bool();
                if login == Some(true) {
                    refused.store(false, Ordering::Relaxed);
                    self.set(State::Ready);
                }
            }
            // A paused song would be lost with the player, so only a stopped
            // one lets an update in.
            Some("playback_state" | "playback_changed") => {
                if let Some(status) = event["status"].as_str() {
                    *idle = status == "idle";
                    self.status.lock().unwrap_or_else(|e| e.into_inner()).sound = match status {
                        "playing" => Sound::Playing,
                        "paused" => Sound::Paused,
                        "buffering" | "loading" => Sound::Loading,
                        _ => Sound::Idle,
                    };
                }
            }
            _ => {}
        }
        if matches!(
            event["type"].as_str(),
            Some("playback_state" | "volume_changed")
        ) {
            if let Some(volume) = event["volume"].as_u64() {
                self.level().hear(volume.min(100) as u8);
            }
        }
        self.hear_spot(&event);
        if event["audio_quality"].is_object() {
            self.status.lock().unwrap_or_else(|e| e.into_inner()).format =
                format_name(&event["audio_quality"]);
        }
        if let Some(active) = event["is_active"].as_bool() {
            *idle |= !active;
            self.status.lock().unwrap_or_else(|e| e.into_inner()).active = active;
        }
        login
    }

    /// Notes which song it is and where. Position updates come only when
    /// something else than time moves it.
    fn hear_spot(&self, event: &serde_json::Value) {
        let kind = event["type"].as_str().unwrap_or_default();
        if !matches!(
            kind,
            "playback_state" | "playback_changed" | "position_sync" | "track_changed"
        ) {
            return;
        }
        let now = now_ms();
        let mut status = self.status.lock().unwrap_or_else(|e| e.into_inner());
        let playing = status.sound == Sound::Playing;
        let spot = status.spot.get_or_insert_with(|| Spot { at_ms: now, ..Spot::default() });
        if let Some(uri) = event["item"]["uri"].as_str() {
            if spot.uri != uri {
                let speed = f64::from(u8::from(playing));
                *spot = Spot { uri: uri.into(), at_ms: now, speed, began_ms: Some(now), ..Spot::default() };
            }
        }
        let place = &event["position"];
        if let Some(ms) = place["position_ms"].as_f64() {
            let counted = spot.counted(now);
            spot.position_ms = ms;
            // The clock is this computer's, so never ahead of now.
            spot.at_ms = place["timestamp_ms"].as_f64().map_or(now, |t| (t as u64).min(now));
            spot.speed = place["speed"].as_f64().unwrap_or(1.);
            // It knows its place now, or the listener went elsewhere.
            if (spot.counted(now) - counted).abs() > 1_000. {
                (spot.began_ms, spot.further_ms) = (None, 0.);
            }
        } else if event["status"].is_string() && playing != (spot.speed > 0.) {
            spot.stop_or_go(f64::from(u8::from(playing)), now);
        }
        drop(status);
        if let Some(show) = SCREEN.get() {
            show();
        }
    }

    /// Looks for a newer build once a day in the last 30 days of this one.
    /// Returns whether one was installed.
    fn look_for_update(&mut self, build: &Build) -> bool {
        if let Some(job) = &self.update {
            return match job.try_recv() {
                Err(mpsc::TryRecvError::Empty) => false,
                result => {
                    self.update = None;
                    matches!(result, Ok(Ok(new)) if new.built > build.built)
                }
            };
        }
        let stamp = self.root.join("checked");
        let checked = std::fs::read_to_string(&stamp)
            .ok()
            .and_then(|t| t.trim().parse().ok())
            .unwrap_or(0);
        if update_due(build.built, checked, now()) {
            let _ = std::fs::write(stamp, now().to_string());
            let (tx, rx) = mpsc::channel();
            let app = self.app();
            std::thread::spawn(move || {
                let _ = tx.send(download(&app));
            });
            self.update = Some(rx);
        }
        false
    }
}

/// Whether the process that had a song is gone. `sending`: one was on its way.
pub fn ended(before: &Status, now: &Status, sending: bool) -> bool {
    before.pid.is_some() && now.pid != before.pid && (sending || before.sound != Sound::Idle)
}

/// Whether to move to another output. One that is gone is left at once; one
/// that is back has to stay for a moment, as wireless ones come and go.
fn strayed(started_with: bool, there: bool, looks: &mut u32) -> bool {
    *looks = if there == started_with { 0 } else { *looks + 1 };
    *looks >= if started_with { 1 } else { 3 }
}

fn update_due(built: u64, checked: u64, at: u64) -> bool {
    at.saturating_sub(built) >= LIFETIME - 30 * DAY && at.saturating_sub(checked) >= DAY
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unplugged_output_is_left_at_once_and_taken_back_when_it_stays() {
        let looks = &mut 0;
        assert!(!strayed(true, true, looks));
        assert!(strayed(true, false, looks));
        let looks = &mut 0;
        assert!(!strayed(false, true, looks) && !strayed(false, true, looks));
        assert!(!strayed(false, false, looks), "it was gone again");
        assert!(!strayed(false, true, looks) && !strayed(false, true, looks));
        assert!(strayed(false, true, looks));
    }

    #[test]
    fn a_player_that_ends_leaves_its_song() {
        let playing = Status { pid: Some(7), sound: Sound::Playing, ..Default::default() };
        let paused = Status { sound: Sound::Paused, ..playing.clone() };
        let quiet = Status { sound: Sound::Idle, ..playing.clone() };
        let gone = Status::default();
        let next = Status { pid: Some(8), ..Default::default() };
        assert!(ended(&playing, &gone, false) && ended(&paused, &next, false));
        assert!(!ended(&playing, &playing, false));
        assert!(!ended(&quiet, &gone, false) && ended(&quiet, &gone, true));
        assert!(!ended(&gone, &next, true), "it was noticed already");
    }

    fn scratch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("flywave-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn versions_are_read_and_odd_ones_refused() {
        let text = "soloist 2.1.1.6 build 1797984082 (20261223) (gf827bc67b2) (windows/x86_64)";
        assert_eq!(parse_version(text), Some(("2.1.1.6".into(), 1797984082)));
        assert!(parse_version("other 1 build 2").is_none());
        assert!(parse_version("soloist ../x build 2").is_none());
        assert!(parse_version("soloist 2.1").is_none());
    }

    #[test]
    fn newest_working_build_is_chosen() {
        let app = scratch();
        for name in ["100-1.0", "300-3.0", "bad-400-4.0", "staging-500"] {
            std::fs::create_dir(app.join(name)).unwrap();
            std::fs::write(app.join(name).join(EXE), b"").unwrap();
        }
        std::fs::create_dir(app.join("900-9.0")).unwrap(); // no program in it
        let found: Vec<u64> = builds(&app).iter().map(|b| b.built).collect();
        assert_eq!(found, [300, 100]);
        drop_stages(&app);
        assert!(!app.join("staging-500").exists() && app.join("300-3.0").join(EXE).exists());
        assert!(app.join("bad-400-4.0").exists(), "it would be tried again");
        std::fs::remove_dir_all(app).unwrap();
    }

    #[test]
    fn a_player_that_an_antivirus_took_comes_back() {
        let app = scratch();
        let (home, stage) = (app.join("100-1.0"), app.join("staging-1"));
        for dir in [&home, &stage] {
            std::fs::create_dir(dir).unwrap();
            std::fs::write(dir.join("CHANGELOG.md"), b"").unwrap();
        }
        std::fs::write(stage.join(EXE), b"new").unwrap();
        assert!(builds(&app).is_empty());
        place(&stage, &home).unwrap();
        assert_eq!(std::fs::read(home.join(EXE)).unwrap(), b"new");
        assert_eq!(builds(&app).len(), 1);
        // One that works is not touched.
        std::fs::create_dir(&stage).unwrap();
        std::fs::write(stage.join(EXE), b"other").unwrap();
        place(&stage, &home).unwrap();
        assert_eq!(std::fs::read(home.join(EXE)).unwrap(), b"new");
        std::fs::remove_dir_all(app).unwrap();
    }

    #[test]
    fn updates_start_before_the_build_expires() {
        let built = 1000 * DAY;
        assert!(!update_due(built, 0, built + 59 * DAY));
        assert!(update_due(built, 0, built + 60 * DAY));
        assert!(!update_due(built, built + 60 * DAY, built + 60 * DAY + 100));
        assert!(update_due(built, built + 60 * DAY, built + 61 * DAY));
        let build = Build {
            built,
            version: "1".into(),
            exe: PathBuf::new(),
        };
        assert!(build.usable(built + 89 * DAY) && !build.usable(built + 90 * DAY));
    }

    #[test]
    fn only_something_like_a_key_is_accepted() {
        assert_eq!(
            plausible_key("  abcdefghijklmnop0123 \n"),
            Some("abcdefghijklmnop0123")
        );
        for bad in [
            "",
            "short",
            "two words that are long enough",
            "https://developer.spotify.com/x",
        ] {
            assert!(plausible_key(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn the_servers_count_lossless_their_own_way() {
        let levels = AudioQuality::ALL.map(|q| kept_level(false, q));
        assert_eq!(levels, [0, 4, 3, 2], "auto, high, normal, low");
        assert_eq!(kept_level(true, AudioQuality::High), 6);
    }

    #[test]
    fn quality_changes_only_its_own_lines() {
        let old = "a=1\naudio.play_bitrate_enumeration=2\nz=9\n";
        let high = with_quality(old, quality_level(AudioQuality::High));
        assert!(high.starts_with("a=1\nz=9\n"));
        assert!(high.contains("audio.play_bitrate_enumeration=4\n"));
        assert_eq!(with_quality(&high, quality_level(AudioQuality::Auto)), "a=1\nz=9\n");
        let best = with_quality(&high, Some(5));
        assert_eq!(best.matches("enumeration=5\n").count(), 2);
        assert!(!best.contains("enumeration=4"));
    }

    #[test]
    fn the_real_quality_is_read_from_soloist() {
        let name = |json: &str| format_name(&serde_json::from_str(json).unwrap());
        assert_eq!(name(r#"{"tier":"lossless","source_bit_depth":24}"#), "FLAC 24-bit");
        assert_eq!(name(r#"{"tier":"lossless","source_bit_depth":null}"#), "FLAC");
        assert_eq!(name(r#"{"tier":"very_high","source_bit_depth":null}"#), "320 kbps");
        assert_eq!(name(r#"{"tier":"unknown"}"#), "");
        // Settings shows every one of them.
        for tier in ["lossless", "very_high", "high", "normal", "low"] {
            let format = format_name(&serde_json::json!({ "tier": tier }));
            assert!(crate::playback::stream_badge(&format).is_some(), "{format}");
        }
        assert!(crate::playback::stream_badge("").is_none());
        assert!(normalizes("2.1.0") && normalizes("2.1.1.7") && normalizes("3.0"));
        assert!(!normalizes("2.0.9") && !normalizes("odd"));
    }

    #[test]
    fn only_the_known_files_leave_the_archive() {
        use zip::write::SimpleFileOptions;
        let pack = |names: &[&str]| {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            for name in names {
                zip.start_file(*name, SimpleFileOptions::default()).unwrap();
                zip.write_all(b"x").unwrap();
            }
            std::io::Cursor::new(zip.finish().unwrap().into_inner())
        };
        let dir = scratch();
        let to = dir.join("stage");
        std::fs::create_dir(&to).unwrap();
        unpack(
            pack(&["soloist/soloist.exe", "../evil.dll", "readme.md"]),
            &to,
        )
        .unwrap();
        assert_eq!(std::fs::read_dir(&to).unwrap().count(), 1);
        assert!(!dir.join("evil.dll").exists());
        let other = dir.join("other");
        std::fs::create_dir(&other).unwrap();
        assert!(unpack(pack(&["readme.md"]), &other).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Closing the job is what Windows does when the app ends in any way.
    #[cfg(windows)]
    #[test]
    fn the_player_ends_with_the_app() {
        let mut child = hidden(Path::new("ping"))
            .args(["-n", "60", "127.0.0.1"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let bond = Bond::new(&child).expect("job");
        assert!(child.try_wait().unwrap().is_none());
        drop(bond);
        let start = Instant::now();
        while child.try_wait().unwrap().is_none() {
            assert!(start.elapsed() < Duration::from_secs(5), "still running");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn the_place_in_a_song_comes_from_the_player() {
        let runner = Runner {
            root: PathBuf::new(),
            account: String::new(),
            port: Default::default(),
            status: Default::default(),
            level: Default::default(),
            wake: Default::default(),
            rest: Default::default(),
            orders: mpsc::channel().1,
            config: Config::default(),
            update: None,
            waiting_key: None,
            online: || true,
            signer: None,
        };
        let refused = AtomicBool::new(false);
        let hear = |event: serde_json::Value| {
            runner.heard(&event.to_string(), &refused, &mut false);
            runner.status.lock().unwrap().spot.clone().unwrap()
        };
        let now = now_ms();
        let place = |ms: u64, ago: u64, speed: f64| {
            serde_json::json!({"position_ms": ms, "timestamp_ms": now - ago, "speed": speed})
        };
        let s = hear(serde_json::json!({"type": "playback_state", "status": "playing",
            "item": {"uri": "spotify:track:a"}, "position": place(45_000, 2_000, 1.)}));
        assert_eq!((s.uri.as_str(), s.position_at(now)), ("spotify:track:a", 47_000));
        let s = hear(serde_json::json!({"type": "position_sync", "position": place(90_000, 0, 1.)}));
        assert_eq!(s.position_at(now + 500), 90_500);
        // Stops where it is, even before it says where that was.
        let s = hear(serde_json::json!({"type": "playback_changed", "status": "paused"}));
        let still = s.position_at(now_ms());
        assert!((90_000..91_000).contains(&still) && s.position_at(now + 60_000) == still);
        hear(serde_json::json!({"type": "playback_changed", "status": "playing"}));
        let s = hear(serde_json::json!({"type": "track_changed", "item": {"uri": "spotify:track:b"}}));
        assert!(s.uri == "spotify:track:b" && s.position_at(now_ms()) < 100);
    }

    #[test]
    fn a_mixed_song_comes_in_where_the_servers_say() {
        use serde_json::json;
        let runner = Runner {
            root: PathBuf::new(),
            account: String::new(),
            port: Default::default(),
            status: Default::default(),
            level: Default::default(),
            wake: Default::default(),
            rest: Default::default(),
            orders: mpsc::channel().1,
            config: Config::default(),
            update: None,
            waiting_key: None,
            online: || true,
            signer: None,
        };
        let refused = AtomicBool::new(false);
        let hear = |event: serde_json::Value| runner.heard(&event.to_string(), &refused, &mut false);
        let at = || runner.status.lock().unwrap().spot.as_ref().unwrap().position_at(now_ms());
        let near = |ms: u64| (ms..ms + 400).contains(&at());
        // What the servers say of a song: where it was, and how long ago.
        let servers = |uri: &str, ms: u64, ago: u64| {
            let now = now_ms();
            runner.status.lock().unwrap().spot.as_mut().unwrap().came_in(uri, ms, now - ago, now)
        };
        let place = |ms: u64| json!({"position_ms": ms, "timestamp_ms": now_ms(), "speed": 1.});
        let next = |uri: &str| {
            hear(json!({"type": "track_changed", "item": {"uri": uri}}));
            hear(json!({"type": "playback_state", "status": "playing", "item": {"uri": uri}, "position": place(0)}));
            hear(json!({"type": "position_sync", "position": place(0)}));
        };
        hear(json!({"type": "playback_state", "status": "playing", "item": {"uri": "a"}, "position": place(200_000)}));
        next("b");
        servers("a", 200_000, 0);
        servers("b", 90_000, 60_000);
        assert!(near(0), "that was another song, or another time");
        servers("b", 70_000, 0);
        assert!(near(70_000), "{}", at());
        // It says the same once more, and it is told the same once more.
        hear(json!({"type": "playback_state", "status": "playing", "position": place(0)}));
        servers("b", 70_000, 0);
        assert!(near(70_000), "{}", at());
        // Stopped before the transition is over.
        hear(json!({"type": "playback_changed", "status": "paused"}));
        assert!(near(70_000), "{}", at());
        hear(json!({"type": "playback_changed", "status": "playing"}));
        // When it is over, Soloist says where it is by itself.
        hear(json!({"type": "position_sync", "position": place(70_900)}));
        servers("b", 75_000, 0);
        assert!(near(70_900), "{}", at());
        // A song from its start, which the servers tell a little later.
        next("c");
        servers("c", 300, 0);
        assert!(near(0), "{}", at());
        // Their word comes late: the song went on meanwhile.
        next("e");
        std::thread::sleep(Duration::from_millis(600));
        servers("e", 40_000, 600);
        assert!(near(40_600), "{}", at());
        servers("e", 40_000, 600);
        assert!(near(40_600), "{}", at());
        // The listener went elsewhere in it: the servers' word is from before.
        next("d");
        servers("d", 30_000, 0);
        hear(json!({"type": "position_sync", "position": place(5_000)}));
        servers("d", 30_000, 0);
        assert!(near(5_000), "{}", at());
    }

    #[test]
    fn commands_stay_inside_this_computer() {
        use serde_json::json;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let player = std::thread::spawn(move || {
            let mut got = Vec::new();
            for answer in ["command_result", "command_result", "error"] {
                let mut socket = tungstenite::accept(listener.accept().unwrap().0).unwrap();
                socket.send(Message::text(r#"{"type":"auth_state"}"#)).unwrap();
                let text = socket.read().unwrap().into_text().unwrap();
                got.push((serde_json::from_str::<serde_json::Value>(&text).unwrap(), Instant::now()));
                socket.send(Message::text(json!({"type": answer}).to_string())).unwrap();
                let _ = socket.read();
            }
            got
        });
        let control = Control::spawn(Arc::new(AtomicU16::new(port)));
        let (tx, refused) = mpsc::channel();
        let send = |v: serde_json::Value, n: u8| {
            let tx = tx.clone();
            control.send(&v, Box::new(move || tx.send(n).unwrap())).is_ok()
        };
        let start = Instant::now();
        assert!(send(json!({"endpoint": "pause"}), 1));
        assert!(send(json!({"endpoint": "seek_to", "value": 1234, "position": 1234}), 2));
        assert!(send(json!({"endpoint": "set_shuffling_context", "value": true}), 3));
        assert!(!send(json!({"endpoint": "skip_next", "track": {"uri": "x"}}), 4));
        let got = player.join().unwrap();
        eprintln!("first command after {:?}", got[0].1 - start);
        assert!(got[0].1 - start < Duration::from_millis(100));
        assert_eq!(got[0].0, json!({"type": "command", "command": "pause"}));
        assert_eq!(got[1].0, json!({"type": "command", "command": "seek", "position_ms": 1234}));
        assert_eq!(got[2].0["enabled"], true);
        // Only the refused one goes through the servers.
        assert_eq!(refused.recv_timeout(Duration::from_secs(1)), Ok(3));
        assert!(refused.try_recv().is_err());
        assert!(!deliver(0, &json!({})));
    }

    #[test]
    fn a_key_given_during_the_download_is_kept() {
        let root = scratch();
        let mut runner = Runner {
            root: root.clone(),
            account: String::new(),
            status: Default::default(),
            level: Default::default(),
            wake: Default::default(),
            rest: Default::default(),
            orders: mpsc::channel().1,
            config: Config::default(),
            update: None,
            waiting_key: None,
            online: || true,
            signer: None,
            port: Default::default(),
        };
        runner.set(State::Downloading);
        assert!(runner.apply(Order::Key("test".into())));
        assert_eq!(runner.waiting_key.as_deref(), Some("test"));
        assert_eq!(runner.status.lock().unwrap().state, State::Downloading);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn no_network_is_not_a_bad_key() {
        let runner = |online| {
            let (orders, inbox) = mpsc::channel();
            let runner = Runner {
                root: std::env::temp_dir().join("flywave-no-soloist-here"),
                account: String::new(),
                port: Default::default(),
                status: Default::default(),
                level: Default::default(),
                wake: Default::default(),
                rest: Default::default(),
                orders: inbox,
                config: Config::default(),
                update: None,
                waiting_key: None,
                online,
                signer: None,
            };
            (runner, orders)
        };
        let state = |r: &Runner| r.status.lock().unwrap().state;
        // The key could not be saved, and without a network that is no refusal.
        let (mut offline, orders) = runner(|| false);
        offline.take_key("test");
        assert_eq!(state(&offline), State::Offline);
        assert_eq!(offline.waiting_key.as_deref(), Some("test"));
        // An order is heard while it waits, and a closed app ends it.
        orders.send(Order::Retry).unwrap();
        assert!(offline.wait_online());
        orders.send(Order::Stop).unwrap();
        assert!(!offline.wait_online());
        drop(orders);
        assert!(!offline.wait_online());

        let (mut online, _orders) = runner(|| true);
        online.take_key("test");
        assert_eq!(state(&online), State::BadKey);
        assert!(online.waiting_key.is_none());
        assert!(online.wait_online());
    }

    #[test]
    fn another_account_does_not_get_the_key() {
        let root = scratch();
        let runner = |account: &str| Runner {
            root: root.clone(),
            account: account.into(),
            port: Default::default(),
            status: Default::default(),
            level: Default::default(),
            wake: Default::default(),
            rest: Default::default(),
            orders: mpsc::channel().1,
            config: Config::default(),
            update: None,
            waiting_key: None,
            online: || true,
            signer: None,
        };
        runner("one").claim();
        let key = root.join("data").join("credentials").join("api_key");
        std::fs::create_dir_all(key.parent().unwrap()).unwrap();
        std::fs::write(&key, b"x").unwrap();
        runner("one").claim();
        assert!(has_key(&root.join("data")));
        runner("two").claim();
        assert!(!has_key(&root.join("data")));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "downloads Soloist from Spotify and tries a made-up key"]
    fn live_first_run() {
        let root = scratch();
        let on = Config {
            on: true,
            ..Default::default()
        };
        let soloist = Soloist::spawn_in(root.clone(), "test", on, None);
        let until = |what: &str, secs: u64, wanted: &[State]| {
            let start = Instant::now();
            loop {
                let state = soloist.status().state;
                if wanted.contains(&state) {
                    eprintln!(
                        "{what}: {state:?} in {:.1} s",
                        start.elapsed().as_secs_f32()
                    );
                    return;
                }
                assert!(
                    start.elapsed() < Duration::from_secs(secs),
                    "{what}: {state:?}"
                );
                std::thread::sleep(Duration::from_millis(50));
            }
        };
        until("download", 60, &[State::NeedsKey]);
        let status = soloist.status();
        eprintln!(
            "version {}, {} days left",
            status.version,
            status.days_left()
        );
        assert!(status.days_left() > 0);
        soloist.set_key("made-up-key-0123456789abcdefABCDEF".into());
        // Spotify checks the key only when the device is paired.
        until("running", 45, &[State::Pairing]);
        soloist.close();
        assert_eq!(soloist.status().state, State::Off);
        // Nothing holds the program any more.
        std::fs::remove_dir_all(root).unwrap();
    }

    /// The whole way of a new listener, but for the phone. In a folder of its own,
    /// which goes away at the end, and without renewing the stored session: the
    /// open app would lose it. Nothing plays.
    #[test]
    #[ignore = "uses the signed-in account and the Soloist key on the clipboard; downloads Soloist"]
    fn live_pairs_without_a_phone() {
        struct Gone(PathBuf);
        impl Drop for Gone {
            fn drop(&mut self) {
                // It holds the key, and the player can take a moment to let go.
                for _ in 0..50 {
                    if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                eprintln!("delete this folder by hand: {}", self.0.display());
            }
        }
        let stored = flywave_core::load_stored_session().expect("no session: sign in to Fly Wave first");
        let left = stored.expires_at_ms.saturating_sub(now_ms()) / 60_000;
        assert!(left >= 5, "the session has {left} min left: leave Fly Wave open for a while and try again");
        let user = stored.username.clone().expect("the session has no name: open Fly Wave and try again");
        let mut clipboard = arboard::Clipboard::new().unwrap();
        let text = clipboard.get_text().unwrap_or_default();
        let key = plausible_key(&text).filter(|k| k.starts_with("spak_")).expect("copy the Soloist key first").to_owned();
        let _ = clipboard.clear();

        let gone = Gone(scratch());
        let on = Config { on: true, ..Default::default() };
        let (token, name) = (stored.access_token.clone(), user.clone());
        let signer: Signer = Arc::new(move |port| {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            let said = runtime.block_on(flywave_core::pairing::pair(&token, &name, port));
            eprintln!("offered to it: {said:?}");
            said
        });
        let soloist = Soloist::spawn_in(gone.0.clone(), &user, on, Some(signer));
        let until = |what: &str, secs: u64, wanted: State| {
            let start = Instant::now();
            while soloist.status().state != wanted {
                let state = soloist.status().state;
                assert!(start.elapsed() < Duration::from_secs(secs), "{what}: still {state:?}");
                assert_ne!(state, State::Pairing, "it needs the phone");
                std::thread::sleep(Duration::from_millis(50));
            }
            eprintln!("{what}: {:.1} s", start.elapsed().as_secs_f32());
        };
        until("1. downloaded", 90, State::NeedsKey);
        soloist.set_key(key);
        until("2. signed in without a phone", 60, State::Ready);
        soloist.close();
    }

    #[test]
    fn the_phone_is_only_asked_for_when_it_cannot_sign_in_alone() {
        use std::sync::atomic::AtomicU32;
        let asked = Arc::new(AtomicU32::new(0));
        let own = |answer: fn() -> std::result::Result<(), PairError>| {
            let asked = asked.clone();
            asked.store(0, Ordering::SeqCst);
            Own::new(Some(Arc::new(move |port| {
                assert_eq!(port, 7);
                asked.fetch_add(1, Ordering::SeqCst);
                answer()
            })))
        };
        // Goes on without the pauses between tries.
        let run = |own: &mut Own| {
            for _ in 0..200 {
                own.next = Instant::now();
                if !own.go_on(|| Some(7)) || own.given.is_some() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            asked.load(Ordering::SeqCst)
        };
        assert!(!Own::new(None).go_on(|| Some(7)), "nobody to sign it in");
        let mut o = own(|| Ok(()));
        assert!(run(&mut o) == 1 && o.go_on(|| Some(7)), "it takes a moment to sign in");
        o.given = Instant::now().checked_sub(OWN_WAIT);
        assert!(!o.go_on(|| Some(7)), "it never did");
        // Spotify said no, so asking again changes nothing.
        let mut o = own(|| Err(PairError::Spotify(400, String::new())));
        assert!(run(&mut o) == 1 && !o.go_on(|| Some(7)) && !o.cut);
        let mut o = own(|| Err(PairError::Network));
        assert!(run(&mut o) == OWN_TRIES && !o.go_on(|| Some(7)) && o.cut);
        // One that does not listen yet, and one that never does.
        let mut o = own(|| Ok(()));
        assert!(o.go_on(|| None) && o.tries == 0);
        o.looking = Instant::now().checked_sub(OWN_WAIT);
        assert!(!o.go_on(|| None));
    }

    #[test]
    fn only_the_last_level_is_sent_and_echoes_are_ignored() {
        let mut level = Level::default();
        for step in [10, 20, 30] {
            level.set(step);
        }
        assert_eq!(level.take(), Some(30));
        assert_eq!(level.take(), None);
        level.set(30);
        assert_eq!(level.take(), None); // nothing new
        level.hear(20); // late echo while the slider moves
        assert!(level.wanted == 30 && !level.heard);
        level.set = None;
        level.hear(55); // from a phone
        assert!(level.wanted == 55 && level.heard);
        assert_eq!(level.take(), None); // and is not sent back
    }

    #[test]
    fn a_new_volume_does_not_restart_the_player() {
        let base = Config {
            on: true,
            ..Default::default()
        };
        let louder = Config {
            volume: 0.9,
            ..base.clone()
        };
        let other = Config {
            output: Some("wasapi:{x}".into()),
            ..base.clone()
        };
        assert!(!louder.restarts(&base) && other.restarts(&base));
        let small = Config { cache_mb: 128, ..base.clone() };
        let best = Config { lossless: true, ..base.clone() };
        let loud = Config { normalize: Some(false), ..base.clone() };
        assert!(!small.restarts(&base) && best.restarts(&base) && loud.restarts(&base));
    }
}

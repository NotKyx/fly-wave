//! Follows and controls the players of the same account through Spotify
//! Connect. Nothing plays here: on this computer that is Soloist's work.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use futures_util::{SinkExt, StreamExt};
include!(concat!(env!("OUT_DIR"), "/connect/mod.rs"));
use protobuf::{Message, MessageField};
use serde_json::{json, Value};
use std::io::Read;
use tokio::sync::watch;
use tokio::time::timeout;
use tokio_tungstenite::{
    connect_async,
    tungstenite::{client::IntoClientRequest, http::HeaderValue, Message as Frame},
    MaybeTlsStream, WebSocketStream,
};
use uuid::Uuid;
use wire::*;

const BASE: &str = "https://spclient.wg.spotify.com/connect-state/v1";
type Socket = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;
type Result<T> = std::result::Result<T, &'static str>;

fn timestamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

// Only static labels and numbers. Transport errors may contain the access token.
fn diagnostic(event: &'static str, detail: u64) {
    use std::io::Write;
    if cfg!(test) {
        return;
    }
    let path = user_data::data_dir().join("connect.log");
    let reset = path.metadata().is_ok_and(|m| m.len() >= 64 * 1024);
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(reset)
        .append(!reset)
        .open(path)
    {
        let _ = writeln!(file, "{} {event} {detail}", timestamp());
    }
}

pub(super) fn device_name() -> &'static str {
    static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NAME.get_or_init(|| {
        let env = std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .unwrap_or_default();
        let env = env.trim();
        if !env.is_empty() {
            return env.to_owned();
        }
        #[cfg(not(windows))]
        if let Ok(host) = std::fs::read_to_string("/etc/hostname") {
            let host = host.trim();
            if !host.is_empty() {
                return host.to_owned();
            }
        }
        "PC".to_owned()
    })
}

fn valid_id(id: &str) -> bool {
    id.len() == 22 && id.bytes().all(|c| c.is_ascii_alphanumeric())
}

fn device(id: &str) -> DeviceInfo {
    DeviceInfo {
        name: device_name().into(),
        device_id: id.into(),
        device_type: DeviceType::COMPUTER.into(),
        device_software_version: flywave_core::client::SPOTIFY_DESKTOP_VERSION.into(),
        spirc_version: "3.2.6".into(),
        can_play: true,
        // Non-private sessions keep listening history, Last.fm scrobbling
        // and Spotify's Discord status in sync with this device.
        is_private_session: false,
        client_id: "65b708073fc0480ea92a077233ca87bd".into(),
        brand: "spotify".into(),
        model: "PC desktop".into(),
        license: "premium".into(),
        capabilities: MessageField::some(Capabilities {
            can_be_player: true,
            is_controllable: true,
            is_observable: true,
            volume_steps: 100,
            command_acks: true,
            needs_full_player_state: true,
            supports_playlist_v2: true,
            supports_transfer_command: true,
            supports_command_request: true,
            supports_set_options_command: true,
            supports_gzip_pushes: true,
            supports_ping_request: true,
            // Soloist is the device to choose here.
            hidden: true,
            supported_types: vec!["audio/track".into(), "audio/episode".into()],
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DeviceKind {
    #[default]
    Unknown,
    Computer,
    Tablet,
    Phone,
    Speaker,
    Tv,
    Avr,
    Stb,
    AudioDongle,
    GameConsole,
    CastVideo,
    CastAudio,
    Automobile,
    Smartwatch,
    Chromebook,
    CarThing,
    Observer,
    HomeThing,
    Other,
}

impl DeviceKind {
    fn from_raw(raw: i32) -> Self {
        match raw {
            1 => Self::Computer,
            2 => Self::Tablet,
            3 => Self::Phone,
            4 => Self::Speaker,
            5 => Self::Tv,
            6 => Self::Avr,
            7 => Self::Stb,
            8 => Self::AudioDongle,
            9 => Self::GameConsole,
            10 => Self::CastVideo,
            11 => Self::CastAudio,
            12 => Self::Automobile,
            13 => Self::Smartwatch,
            14 => Self::Chromebook,
            101 => Self::CarThing,
            102 => Self::Observer,
            103 => Self::HomeThing,
            100 => Self::Other,
            _ => Self::Unknown,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Computer => "Computer",
            Self::Tablet => "Tablet",
            Self::Phone => "Phone",
            Self::Speaker => "Speaker",
            Self::Tv | Self::CastVideo => "TV",
            Self::Avr => "Receiver",
            Self::Stb => "Set-top box",
            Self::AudioDongle | Self::CastAudio => "Audio device",
            Self::GameConsole => "Game console",
            Self::Automobile | Self::CarThing => "Car",
            Self::Smartwatch => "Smartwatch",
            Self::Chromebook => "Chromebook",
            Self::Observer => "Observer",
            Self::HomeThing => "Smart home device",
            Self::Other | Self::Unknown => "Device",
        }
    }
}

#[derive(Clone, Default, Debug)]
pub struct DeviceView {
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub volume_raw: u32,
    pub is_active: bool,
    pub is_self: bool,
    pub is_offline: bool,
    pub can_play: bool,
    pub can_transfer: bool,
    pub disable_volume: bool,
    pub brand: String,
    pub model: String,
}

impl DeviceView {
    pub fn volume(&self) -> f32 {
        (self.volume_raw as f32 / 65535.).clamp(0., 1.)
    }
    pub fn subtitle(&self) -> String {
        if self.is_self {
            return tr("This computer").into();
        }
        if self.is_offline {
            return tr("Offline").into();
        }
        let kind = self.kind.label();
        let hardware = [self.brand.trim(), self.model.trim()]
            .into_iter()
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("spotify"))
            .collect::<Vec<_>>()
            .join(" ");
        let label = tr(kind);
        if hardware.is_empty() || hardware.eq_ignore_ascii_case(kind) {
            label.into()
        } else {
            format!("{label} · {hardware}")
        }
    }
}

#[derive(Clone, Default, Debug)]
pub struct RemoteTrackView {
    pub uri: String,
    pub uid: String,
    pub provider: String,
    pub metadata: HashMap<String, String>,
    pub album_uri: String,
    pub artist_uri: String,
}

#[derive(Clone, Default, Debug)]
pub struct RemotePlayerView {
    pub context_uri: String,
    pub context_metadata: HashMap<String, String>,
    pub page_metadata: HashMap<String, String>,
    pub track: RemoteTrackView,
    pub prev: Vec<RemoteTrackView>,
    pub next: Vec<RemoteTrackView>,
    pub index_track: u32,
    pub timestamp_ms: i64,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub playback_speed: f64,
    pub is_playing: bool,
    pub is_paused: bool,
    pub is_buffering: bool,
    pub shuffle: bool,
    pub repeat_context: bool,
    pub repeat_track: bool,
}

impl RemotePlayerView {
    pub fn repeat(&self) -> RepeatMode {
        if self.repeat_track {
            RepeatMode::Track
        } else if self.repeat_context {
            RepeatMode::Context
        } else {
            RepeatMode::Off
        }
    }
    pub fn is_active_playing(&self) -> bool {
        self.is_playing && !self.is_paused
    }
    pub fn position_at(&self, now_ms: u64) -> u64 {
        let mut pos = self.position_ms.max(0) as f64;
        if self.is_active_playing() && self.playback_speed > 0. {
            let elapsed = now_ms as i64 - self.timestamp_ms;
            if elapsed > 0 && elapsed < 86_400_000 {
                pos += elapsed as f64 * self.playback_speed;
            }
        }
        pos.clamp(0., self.duration_ms.max(0) as f64) as u64
    }
}

#[derive(Clone, Default, Debug)]
pub struct ClusterView {
    pub active_device_id: String,
    pub player: RemotePlayerView,
    pub devices: Vec<DeviceView>,
    pub changed_timestamp_ms: i64,
}

impl ClusterView {
    pub fn device(&self, id: &str) -> Option<&DeviceView> {
        self.devices.iter().find(|d| d.id == id)
    }
    pub fn active(&self) -> Option<&DeviceView> {
        self.device(&self.active_device_id)
    }
    pub fn active_is_remote(&self, local_id: &str) -> bool {
        !self.active_device_id.is_empty() && self.active_device_id != local_id
    }
}

/// Spotify's clock. The one of this computer can be wrong, and the place in a
/// song on another device is counted from a moment by Spotify's.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ServerClock(Option<(std::time::Instant, i64)>);

impl ServerClock {
    /// What a message on its way may add, which is not a wrong clock.
    const SLACK_MS: i64 = 2_000;

    /// Notes the time in a message. Each is a little old when it gets here, so
    /// the one that says the latest time is the nearest.
    fn heard(&mut self, server_ms: i64, at: std::time::Instant) {
        if server_ms > 0 && self.at(at).is_none_or(|known| server_ms > known) {
            self.0 = Some((at, server_ms));
        }
    }
    pub(crate) fn at(&self, at: std::time::Instant) -> Option<i64> {
        let (then, server_ms) = self.0?;
        Some(server_ms.saturating_add(at.saturating_duration_since(then).as_millis() as i64))
    }
    /// How far this computer's clock is ahead, or behind if it is negative.
    fn ahead(&self, at: std::time::Instant, here_ms: i64) -> i64 {
        let ahead = self.at(at).map_or(0, |server_ms| here_ms.saturating_sub(server_ms));
        if ahead.saturating_abs() < Self::SLACK_MS { 0 } else { ahead }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ConnectState {
    pub local_id: String,
    pub enabled: bool,
    pub connected: bool,
    pub status: String,
    pub cluster: Option<ClusterView>,
    pub(crate) clock: ServerClock,
    pub revision: u64,
    pub error_seq: u64,
    pub error: Option<String>,
}

fn remote_track(t: &ProvidedTrack) -> RemoteTrackView {
    RemoteTrackView {
        uri: t.uri.clone(),
        uid: t.uid.clone(),
        provider: t.provider.clone(),
        metadata: t
            .metadata
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        album_uri: t.album_uri.clone(),
        artist_uri: t.artist_uri.clone(),
    }
}

fn remote_player(p: &RemoteState) -> RemotePlayerView {
    let opts = &p.options;
    RemotePlayerView {
        context_uri: p.context_uri.clone(),
        context_metadata: p
            .context_metadata
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        page_metadata: p
            .page_metadata
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        track: remote_track(&p.track),
        prev: p.prev_tracks.iter().map(remote_track).collect(),
        next: p.next_tracks.iter().map(remote_track).collect(),
        index_track: p.index.track,
        timestamp_ms: p.timestamp,
        position_ms: p.position_as_of_timestamp,
        duration_ms: p.duration,
        playback_speed: if p.playback_speed <= 0. {
            1.
        } else {
            p.playback_speed
        },
        is_playing: p.is_playing,
        is_paused: p.is_paused,
        is_buffering: p.is_buffering,
        shuffle: opts.shuffling_context,
        repeat_context: opts.repeating_context,
        repeat_track: opts.repeating_track,
    }
}

fn device_view(id: &str, d: &DeviceInfo, active: &str, local_id: &str) -> DeviceView {
    let caps = &d.capabilities;
    let offline = d.is_offline;
    DeviceView {
        id: id.into(),
        name: if d.name.is_empty() {
            tr("Device").into()
        } else {
            d.name.clone()
        },
        kind: DeviceKind::from_raw(d.device_type.enum_value_or_default() as i32),
        volume_raw: d.volume.min(65535),
        is_active: id == active,
        is_self: id == local_id,
        is_offline: offline,
        can_play: d.can_play,
        can_transfer: d.can_play
            && !offline
            && d.disallow_transfer_reasons.is_empty()
            && !caps.connect_disabled,
        disable_volume: caps.disable_volume,
        brand: d.brand.clone(),
        model: d.model.clone(),
    }
}

fn cluster_view(c: &Cluster, local_id: &str) -> ClusterView {
    let mut devices: Vec<DeviceView> = c
        .device
        .iter()
        .map(|(id, d)| device_view(id, d, &c.active_device_id, local_id))
        .collect();
    devices.sort_by(|a, b| {
        b.is_active
            .cmp(&a.is_active)
            .then_with(|| a.is_offline.cmp(&b.is_offline))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    ClusterView {
        active_device_id: c.active_device_id.clone(),
        player: remote_player(&c.player_state),
        devices,
        changed_timestamp_ms: c.changed_timestamp_ms,
    }
}

fn payload(value: &Value) -> Option<Vec<u8>> {
    const LIMIT: usize = 2 * 1024 * 1024;
    let encoded = value.as_str()?;
    if encoded.len() > LIMIT * 2 {
        return None;
    }
    let data = STANDARD.decode(encoded).ok()?;
    if !data.starts_with(&[0x1f, 0x8b]) {
        return (data.len() <= LIMIT).then_some(data);
    }
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(&data[..])
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut out)
        .ok()?;
    (out.len() <= LIMIT).then_some(out)
}

async fn receive(socket: &mut Socket) -> Result<Value> {
    loop {
        match socket.next().await {
            Some(Ok(Frame::Text(text))) => {
                if let Ok(value) = serde_json::from_str(&text) {
                    return Ok(value);
                }
            }
            Some(Ok(Frame::Ping(_))) => socket.flush().await.map_err(|_| "Disconnected")?,
            Some(Ok(Frame::Pong(_))) => return Ok(json!({"type":"pong"})),
            Some(Ok(Frame::Close(frame))) => {
                diagnostic(
                    "Dealer close code",
                    frame.map_or(0, |f| u16::from(f.code) as u64),
                );
                return Err("Dealer closed connection");
            }
            Some(Ok(_)) => continue,
            _ => return Err("Disconnected"),
        }
    }
}

#[derive(Clone)]
struct Client {
    connection: String,
    id: String,
    session: AuthSession,
    http: reqwest::Client,
}

struct Link {
    socket: Socket,
    client: Client,
}

impl Link {
    async fn open(session: &AuthSession, id: &str) -> Result<Self> {
        // Never propagate transport errors: the handshake URL contains a bearer token.
        let token = session.token().await.map_err(|_| "Sign in again")?;
        let mut url = reqwest::Url::parse("wss://dealer.g2.spotify.com:443/").unwrap();
        url.query_pairs_mut().append_pair("access_token", &token);
        let mut request = url
            .as_str()
            .into_client_request()
            .map_err(|_| "Dealer unavailable")?;
        request.headers_mut().insert(
            "user-agent",
            HeaderValue::from_static(flywave_core::client::SPOTIFY_USER_AGENT),
        );
        request
            .headers_mut()
            .insert("app-platform", HeaderValue::from_static("Win32"));
        request.headers_mut().insert(
            "spotify-app-version",
            HeaderValue::from_static(flywave_core::client::SPOTIFY_DESKTOP_VERSION),
        );
        let (mut socket, _) = connect_async(request)
            .await
            .map_err(|_| "Dealer unavailable")?;
        let hello = receive(&mut socket).await?;
        let connection = hello["headers"]["Spotify-Connection-Id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("Missing connection ID")?;
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert("app-platform", HeaderValue::from_static("Win32"));
        let http = reqwest::Client::builder()
            .no_gzip()
            .timeout(Duration::from_secs(8))
            .pool_idle_timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .default_headers(headers)
            .user_agent(flywave_core::client::SPOTIFY_USER_AGENT)
            .build()
            .map_err(|_| "HTTP unavailable")?;
        Ok(Self {
            socket,
            client: Client {
                connection: connection.into(),
                id: id.into(),
                session: session.clone(),
                http,
            },
        })
    }

    async fn put(&self, state: &PutStateRequest) -> Result<Cluster> {
        self.client.put(state).await
    }

    async fn cluster(&self) -> Result<Cluster> {
        self.client.cluster().await
    }

    async fn close(&mut self) -> Result<()> {
        let result = self
            .client
            .request(
                reqwest::Method::DELETE,
                &format!("devices/{}", self.client.id),
                vec![],
            )
            .await;
        let _ = self.socket.close(None).await;
        result.map(|_| ())
    }
}

impl Client {
    async fn request(&self, method: reqwest::Method, path: &str, body: Vec<u8>) -> Result<Vec<u8>> {
        let token = self.session.token().await.map_err(|_| "Sign in again")?;
        let kind = match method.as_str() {
            "PUT" if path.contains("/inactive") => "Inactive HTTP",
            "PUT" => "State HTTP",
            "DELETE" => "Delete HTTP",
            _ => "Cluster HTTP",
        };
        let resp = self
            .http
            .request(method, format!("{BASE}/{path}"))
            .bearer_auth(&token)
            .header("X-Spotify-Connection-Id", &self.connection)
            .header("Content-Type", "application/x-protobuf")
            .header("Accept", "application/x-protobuf")
            .header(reqwest::header::CONTENT_LENGTH, body.len())
            .body(body)
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    "State request timed out"
                } else {
                    "Connect unavailable"
                }
            })?;
        if !resp.status().is_success() {
            diagnostic(kind, resp.status().as_u16() as u64);
        }
        match resp.status().as_u16() {
            200..=299 => resp
                .bytes()
                .await
                .map(|b| b.to_vec())
                .map_err(|_| "Incomplete response"),
            401 => {
                let _ = self.session.refresh_after_unauthorized(&token).await;
                Err("Refreshing session")
            }
            403 => Err("Connect access denied"),
            429 => Err("Rate limited"),
            _ => Err("Connect request failed"),
        }
    }

    async fn put(&self, state: &PutStateRequest) -> Result<Cluster> {
        let body = state.write_to_bytes().map_err(|_| "Invalid state")?;
        let data = self
            .request(reqwest::Method::PUT, &format!("devices/{}", self.id), body)
            .await?;
        Cluster::parse_from_bytes(&data).map_err(|_| "Invalid cluster")
    }

    async fn cluster(&self) -> Result<Cluster> {
        let data = self
            .request(
                reqwest::Method::GET,
                &format!("cluster?device_id={}", self.id),
                vec![],
            )
            .await?;
        Cluster::parse_from_bytes(&data).map_err(|_| "Invalid cluster")
    }

    async fn json_request(
        &self,
        method: reqwest::Method,
        path: &str,
        body: &Value,
    ) -> Result<Vec<u8>> {
        let token = self.session.token().await.map_err(|_| "Sign in again")?;
        let resp = self
            .http
            .request(method, format!("{BASE}/{path}"))
            .bearer_auth(&token)
            .header("X-Spotify-Connection-Id", &self.connection)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .json(body)
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    "Connect request timed out"
                } else {
                    "Connect unavailable"
                }
            })?;
        let status = resp.status().as_u16();
        if !(200..=299).contains(&status) {
            let kind = if path.contains("/transfer/") {
                "Transfer HTTP"
            } else if path.contains("/volume/") {
                "Volume HTTP"
            } else {
                "Command HTTP"
            };
            diagnostic(kind, status as u64);
        }
        match status {
            200..=299 => resp
                .bytes()
                .await
                .map(|b| b.to_vec())
                .map_err(|_| "Incomplete response"),
            400 => {
                let text = resp.text().await.unwrap_or_default();
                if text.contains("DEVICE_DOES_NOT_SUPPORT_COMMAND") {
                    Err("Volume is controlled on the device")
                } else {
                    Err("Connect request failed")
                }
            }
            401 => {
                let _ = self.session.refresh_after_unauthorized(&token).await;
                Err("Refreshing session")
            }
            403 => Err("Connect access denied"),
            429 => Err("Rate limited"),
            _ => Err("Connect request failed"),
        }
    }

    async fn send_command(&self, target: &str, cmd: &Value) -> Result<()> {
        let body = json!({
            "command": cmd,
            "connection_type": "CONNECT",
            "intent_id": Uuid::new_v4().to_string(),
        });
        self.json_request(
            reqwest::Method::POST,
            &format!("player/command/from/{}/to/{}", self.id, target),
            &body,
        )
        .await
        .map(|_| ())
    }

    async fn transfer(&self, from: &str, to: &str, paused: bool) -> Result<()> {
        let body = json!({
            "transfer_options": {
                "restore_paused": if paused { "pause" } else { "resume" },
                "restore_position": "extrapolate",
            }
        });
        self.json_request(
            reqwest::Method::POST,
            &format!("connect/transfer/from/{}/to/{}", from, to),
            &body,
        )
        .await
        .map(|_| ())
    }

    async fn set_volume(&self, target: &str, raw: u32) -> Result<()> {
        let body = json!({
            "volume": raw.min(65535),
            "connection_type": "CONNECT",
        });
        self.json_request(
            reqwest::Method::PUT,
            &format!("connect/volume/from/{}/to/{}", self.id, target),
            &body,
        )
        .await
        .map(|_| ())
    }
}

fn initial(id: &str) -> PutStateRequest {
    PutStateRequest {
        member_type: MemberType::CONNECT_STATE.into(),
        put_state_reason: PutStateReason::NEW_CONNECTION.into(),
        client_side_timestamp: timestamp(),
        message_id: 1,
        device: MessageField::some(Device {
            device_info: MessageField::some(device(id)),
            player_state: MessageField::some(RemoteState::new()),
            ..Default::default()
        }),
        ..Default::default()
    }
}

enum Request {
    Refresh,
    Command {
        target: String,
        command: Value,
    },
    /// Starts playback. A player that has just come up is not known to
    /// Spotify's servers at once, so this is tried more than once.
    Play {
        target: String,
        command: Value,
    },
    /// Changes what comes next.
    Queue {
        target: String,
        edit: crate::queue::Edit,
    },
    /// Puts a song right after the current one.
    PlayNext {
        target: String,
        uri: String,
    },
    Transfer {
        from: String,
        to: String,
        paused: bool,
    },
    Volume {
        target: String,
        raw: u32,
    },
}

/// The page that a message from Spotify says has changed, here or on another
/// device.
fn changed_page(uri: &str) -> Option<Route> {
    if uri.starts_with("hm://collection/collection/") {
        return Some(Route::item(LIKED));
    }
    let list = uri.strip_prefix("hm://playlist/v2/")?;
    if list.starts_with("user/") && list.ends_with("/rootlist") {
        return Some(Route::library());
    }
    let id = list.strip_prefix("playlist/")?;
    valid_id(id).then(|| Route::item(&format!("spotify:playlist:{id}")))
}

/// What puts `uri` before everything else that comes next. Soloist ignores the
/// "play_as_next_in_queue" that its messages name.
fn play_next_command(uri: &str, player: &RemoteState) -> Value {
    // After no other song in the queue, its end is also its start.
    if player.next_tracks.iter().all(|t| t.provider != "queue") {
        return json!({"endpoint": "add_to_queue", "track": {"uri": uri}});
    }
    let song = ProvidedTrack {
        uri: uri.into(),
        provider: "queue".into(),
        metadata: [("is_queued".into(), "true".into())].into(),
        ..Default::default()
    };
    let next: Vec<_> = std::iter::once(&song).chain(&player.next_tracks).collect();
    set_queue(player, &next)
}

/// Gives a player its next songs back, in another order or with others.
fn set_queue(player: &RemoteState, next: &[&ProvidedTrack]) -> Value {
    let track = |t: &ProvidedTrack| {
        json!({"uri": t.uri, "uid": t.uid, "provider": t.provider, "metadata": t.metadata})
    };
    json!({
        "endpoint": "set_queue",
        "next_tracks": next.iter().map(|t| track(t)).collect::<Vec<_>>(),
        "prev_tracks": player.prev_tracks.iter().map(track).collect::<Vec<_>>(),
        "queue_revision": player.queue_revision,
    })
}
impl crate::queue::Coming for ProvidedTrack {
    fn uri(&self) -> &str {
        &self.uri
    }
    fn uid(&self) -> &str {
        &self.uid
    }
    fn queued(&self) -> bool {
        self.provider == "queue"
    }
    fn recommended(uri: &str) -> Self {
        Self {
            uri: uri.into(),
            uid: crate::queue::smart_uid(uri),
            provider: "context".into(),
            metadata: [("provider".into(), flywave_core::smart::RECOMMENDED.into())].into(),
            ..Default::default()
        }
    }
}
/// The newest list with the change in it. A player refuses one that was made
/// from an older list, as happens with two changes in a row, so it is read again.
async fn edit_queue(client: &Client, target: &str, edit: &crate::queue::Edit) -> Result<()> {
    let mut result = Err("Queue request failed");
    for wait in [0, 400, 600, 900] {
        tokio::time::sleep(Duration::from_millis(wait)).await;
        let cluster = client.cluster().await?;
        if cluster.active_device_id != target {
            return Err("Queue request failed");
        }
        let player = &cluster.player_state;
        if !edit.fits(&player.context_uri, player.options.shuffling_context) {
            return Ok(());
        }
        let mut next = player.next_tracks.clone();
        edit.apply(&mut next);
        if next.len() == player.next_tracks.len()
            && next.iter().zip(&player.next_tracks).all(|(a, b)| a.uri == b.uri && a.uid == b.uid)
        {
            return Ok(());
        }
        result = client.send_command(target, &set_queue(player, &next.iter().collect::<Vec<_>>())).await;
        if result.is_ok() || result == Err("Rate limited") {
            break;
        }
    }
    result.map_err(|e| if e == "Rate limited" { e } else { "Queue request failed" })
}

/// The player on this computer, when it takes commands itself.
type Near = Option<(String, crate::soloist::Control)>;

fn dispatch(
    commands: &tokio::sync::mpsc::UnboundedSender<Request>,
    near: &Near,
    target: &str,
    command: Value,
) {
    let far: Box<dyn FnOnce() + Send> = {
        let (commands, command) = (commands.clone(), command.clone());
        let target = target.to_owned();
        Box::new(move || {
            let _ = commands.send(Request::Command { target, command });
        })
    };
    match near.as_ref().filter(|(id, _)| id == target) {
        Some((_, control)) => {
            if let Err(far) = control.send(&command, far) {
                far();
            }
        }
        None => far(),
    }
}

pub struct Receiver {
    near: Near,
    enabled: watch::Sender<bool>,
    commands: tokio::sync::mpsc::UnboundedSender<Request>,
    state: watch::Receiver<ConnectState>,
    seen: bool,
}

/// What the keyboard's media keys need to control the device that plays,
/// without waiting for the window.
pub struct Keys {
    target: String,
    pub playing: bool,
    pub waiting: bool,
    duration_ms: u64,
    commands: tokio::sync::mpsc::UnboundedSender<Request>,
    near: Near,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Keys {
    pub fn send(&self, command: &PlayerCommand) {
        let command = match command {
            PlayerCommand::TogglePause => {
                json!({"endpoint": if self.playing { "pause" } else { "resume" }})
            }
            PlayerCommand::Stop => json!({"endpoint": "pause"}),
            PlayerCommand::Next => json!({"endpoint": "skip_next"}),
            PlayerCommand::Previous => json!({"endpoint": "skip_prev"}),
            _ => return,
        };
        self.request(command);
    }
    pub fn seek(&self, ms: u64) {
        let ms = ms.min(self.duration_ms);
        self.request(json!({"endpoint": "seek_to", "value": ms, "position": ms}));
    }
    fn request(&self, command: Value) {
        dispatch(&self.commands, &self.near, &self.target, command);
    }
}

fn set_error(tx: &watch::Sender<ConnectState>, error: &str) {
    tx.send_modify(|s| {
        s.error_seq = s.error_seq.wrapping_add(1);
        s.error = Some(error.into());
    });
}

fn publish_cluster(
    tx: &watch::Sender<ConnectState>,
    cluster: &Cluster,
    local_id: &str,
    status: Option<&str>,
) -> bool {
    let mut view = cluster_view(cluster, local_id);
    let mut clock = tx.borrow().clock;
    let at = std::time::Instant::now();
    clock.heard(cluster.server_timestamp_ms, at);
    let stamp = &mut view.player.timestamp_ms;
    if *stamp > 0 {
        // From here on by the clock of this computer, as all else in the app.
        *stamp = stamp.saturating_add(clock.ahead(at, timestamp() as i64));
    }
    let remote = view.active_is_remote(local_id);
    // Spotify's servers sometimes answer a request with a state older than one
    // already pushed here, though the answer itself is new. It must not bring
    // that state back.
    if status.is_none() {
        let overtaken = tx.borrow().cluster.as_ref().and_then(|now| {
            let (old, new) = (now.changed_timestamp_ms, view.changed_timestamp_ms);
            (new > 0 && new < old).then(|| now.active_is_remote(local_id))
        });
        if let Some(remote) = overtaken {
            diagnostic("Old state ignored", 0);
            return remote;
        }
    }
    tx.send_modify(|s| {
        s.connected = true;
        s.enabled = true;
        if let Some(status) = status {
            s.status = status.into();
        }
        s.cluster = Some(view);
        s.clock = clock;
        s.revision = s.revision.wrapping_add(1);
    });
    remote
}

fn optimistic_command(tx: &watch::Sender<ConnectState>, target: &str, cmd: &Value) {
    let endpoint = cmd["endpoint"].as_str().unwrap_or_default();
    let now = timestamp();
    tx.send_modify(|s| {
        let Some(cluster) = s.cluster.as_mut() else {
            return;
        };
        if cluster.active_device_id != target {
            return;
        }
        let p = &mut cluster.player;
        match endpoint {
            "pause" | "resume" => {
                let pos = p.position_at(now);
                p.position_ms = pos.min(i64::MAX as u64) as i64;
                p.timestamp_ms = now as i64;
                let paused = endpoint == "pause";
                p.is_paused = paused;
                p.is_playing = !paused;
            }
            "seek_to" => {
                if let Some(ms) = cmd["value"].as_u64().or_else(|| cmd["position"].as_u64()) {
                    p.position_ms = ms.min(p.duration_ms.max(0) as u64) as i64;
                    p.timestamp_ms = now as i64;
                }
            }
            "set_shuffling_context" => {
                if let Some(v) = cmd["value"].as_bool() {
                    p.shuffle = v;
                }
            }
            "set_repeating_context" => {
                if let Some(v) = cmd["value"].as_bool() {
                    p.repeat_context = v;
                }
            }
            "set_repeating_track" => {
                if let Some(v) = cmd["value"].as_bool() {
                    p.repeat_track = v;
                }
            }
            _ => {
                return;
            }
        }
        s.revision = s.revision.wrapping_add(1);
    });
}

fn optimistic_volume(tx: &watch::Sender<ConnectState>, target: &str, raw: u32) {
    tx.send_modify(|s| {
        let changed = s
            .cluster
            .as_mut()
            .and_then(|c| c.devices.iter_mut().find(|d| d.id == target))
            .map(|device| {
                device.volume_raw = raw.min(65535);
            })
            .is_some();
        if changed {
            s.revision = s.revision.wrapping_add(1);
        }
    });
}

impl Receiver {
    pub fn spawn(session: AuthSession, jobs: Jobs, id: String, on: bool) -> Self {
        let (enabled, mut flag) = watch::channel(on);
        let initial = ConnectState {
            local_id: id.clone(),
            enabled: on,
            status: if on { "Connecting…" } else { "Off" }.into(),
            ..Default::default()
        };
        let (tx, state) = watch::channel(initial);
        let (commands, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel::<Request>();
        tokio::spawn(async move {
            loop {
                if !*flag.borrow() {
                    tx.send_modify(|s| {
                        s.enabled = false;
                        s.connected = false;
                        s.status = "Off".into();
                        s.cluster = None;
                    });
                    if flag.changed().await.is_err() {
                        break;
                    }
                    continue;
                }
                let mut delay = 1;
                while *flag.borrow() {
                    tx.send_modify(|s| {
                        s.enabled = true;
                        s.connected = false;
                        s.status = "Connecting…".into();
                    });
                    let opened = tokio::select! {
                        biased;
                        _ = flag.changed() => break,
                        r = timeout(Duration::from_secs(15), Link::open(&session, &id)) => r.unwrap_or(Err("Connection timed out")),
                    };
                    let err = match opened {
                        Err(e) => e,
                        Ok(mut link) => {
                            let start = Instant::now();
                            while cmd_rx.try_recv().is_ok() {}
                            let result = tokio::select! {
                                biased;
                                _ = flag.changed() => None,
                                r = link.listen(&jobs, &tx, &mut cmd_rx) => Some(r),
                            };
                            let Some(result) = result else {
                                diagnostic("Disabled", 0);
                                let _ = timeout(Duration::from_secs(3), link.close()).await;
                                break;
                            };
                            if start.elapsed().as_secs() > 30 {
                                delay = 1;
                            }
                            result.err().unwrap_or("Disconnected")
                        }
                    };
                    if !*flag.borrow() {
                        break;
                    }
                    tx.send_modify(|s| {
                        s.connected = false;
                        s.status = err.into();
                    });
                    if matches!(err, "Rate limited" | "Connect access denied") {
                        delay = 120;
                    }
                    diagnostic(err, delay);
                    let wait = tokio::time::sleep(Duration::from_secs(delay));
                    tokio::pin!(wait);
                    let mut wake_retry = false;
                    loop {
                        tokio::select! {
                            _ = flag.changed() => break,
                            Some(req) = cmd_rx.recv() => {
                                if matches!(req, Request::Refresh) {
                                    wake_retry = true;
                                    break;
                                }
                            }
                            _ = &mut wait => {
                                delay = (delay * 2).min(15);
                                break;
                            }
                        }
                    }
                    if wake_retry {
                        delay = 1;
                        continue;
                    }
                }
            }
        });
        Self {
            enabled,
            near: None,
            commands,
            state,
            seen: false,
        }
    }

    #[cfg(test)]
    pub fn enable(&self, on: bool) {
        self.enabled.send_replace(on);
    }
    pub fn close(&self) {
        if !*self.enabled.borrow() {
            return;
        }
        self.enabled.send_replace(false);
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(700) {
            if self.state.borrow().status == "Off" {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    pub fn snapshot(&self) -> ConnectState {
        self.state.borrow().clone()
    }
    pub fn changed(&mut self) -> Option<ConnectState> {
        if self.seen && !self.state.has_changed().unwrap_or(false) {
            return None;
        }
        self.seen = true;
        Some(self.state.borrow_and_update().clone())
    }
    /// The state, if it is new. An error the window still has to show is left
    /// for `changed`, which then returns this state again.
    pub fn unseen(&mut self, error_seq: u64) -> Option<ConnectState> {
        if !self.state.has_changed().unwrap_or(false) {
            return None;
        }
        let mut state = self.state.borrow_and_update().clone();
        if state.error_seq != error_seq {
            self.seen = false;
            state.error_seq = error_seq;
        }
        Some(state)
    }
    fn command(&self, target: &str, command: Value) {
        if target.is_empty() {
            return;
        }
        dispatch(&self.commands, &self.near, target, command);
    }
    /// Says which device is the player on this computer.
    pub fn set_near(&mut self, near: Option<(&str, crate::soloist::Control)>) {
        self.near = near.map(|(id, control)| (id.to_owned(), control));
    }
    pub fn refresh(&self) {
        let _ = self.commands.send(Request::Refresh);
    }
    pub fn set_paused(&self, target: &str, paused: bool) {
        self.command(
            target,
            json!({"endpoint": if paused { "pause" } else { "resume" }}),
        );
    }
    pub fn seek(&self, target: &str, ms: u64) {
        self.command(
            target,
            json!({"endpoint": "seek_to", "value": ms, "position": ms}),
        );
    }
    pub fn skip(&self, target: &str, step: i8) {
        self.command(
            target,
            json!({"endpoint": if step < 0 { "skip_prev" } else { "skip_next" }}),
        );
    }
    pub fn play(&self, target: &str, command: Value) {
        if !target.is_empty() {
            let _ = self.commands.send(Request::Play {
                target: target.into(),
                command,
            });
        }
    }
    pub fn skip_to(&self, target: &str, uri: &str, uid: &str) {
        self.command(
            target,
            json!({"endpoint": "skip_next", "track": {"uri": uri, "uid": uid}}),
        );
    }
    /// `waiting`: the song is not in the player yet, so the app decides.
    pub fn keys(&self, target: &str, playing: bool, duration_ms: u64, waiting: bool) -> Keys {
        Keys {
            target: target.into(),
            playing,
            waiting,
            duration_ms,
            commands: self.commands.clone(),
            near: self.near.clone(),
        }
    }
    pub fn set_shuffle(&self, target: &str, on: bool) {
        self.command(
            target,
            json!({"endpoint": "set_shuffling_context", "value": on}),
        );
    }
    pub fn set_repeat(&self, target: &str, track: bool, context: bool) {
        self.command(
            target,
            json!({"endpoint": "set_repeating_track", "value": track}),
        );
        self.command(
            target,
            json!({"endpoint": "set_repeating_context", "value": context}),
        );
    }
    pub fn queue(&self, target: &str, uri: &str, next: bool) {
        if target.is_empty() {
            return;
        }
        if next {
            let _ = self.commands.send(Request::PlayNext {
                target: target.into(),
                uri: uri.into(),
            });
            return;
        }
        self.command(
            target,
            json!({"endpoint": "add_to_queue", "track": {"uri": uri}}),
        );
    }
    pub fn edit_queue(&self, target: &str, edit: crate::queue::Edit) {
        if !target.is_empty() {
            let _ = self.commands.send(Request::Queue { target: target.into(), edit });
        }
    }
    pub fn transfer(&self, from: &str, to: &str, paused: bool) {
        if from.is_empty() || to.is_empty() || from == to {
            return;
        }
        let _ = self.commands.send(Request::Transfer {
            from: from.into(),
            to: to.into(),
            paused,
        });
    }
    /// Next, once the player has all that was sent before. Asked for directly
    /// it would come first.
    pub fn skip_after(&self, target: &str) {
        let _ = self.commands.send(Request::Command {
            target: target.into(),
            command: json!({"endpoint": "skip_next"}),
        });
    }
    pub fn set_volume(&self, target: &str, volume: f32) {
        if target.is_empty() {
            return;
        }
        let raw = (volume.clamp(0., 1.) * 65535.).round() as u32;
        let _ = self.commands.send(Request::Volume {
            target: target.into(),
            raw,
        });
    }
}

impl Link {
    async fn send(&mut self, value: Value) -> Result<()> {
        timeout(
            Duration::from_secs(5),
            self.socket.send(Frame::text(value.to_string())),
        )
        .await
        .map_err(|_| "Send timed out")?
        .map_err(|_| "Disconnected")
    }

    async fn listen(
        &mut self,
        jobs: &Jobs,
        view: &watch::Sender<ConnectState>,
        commands_rx: &mut tokio::sync::mpsc::UnboundedReceiver<Request>,
    ) -> Result<()> {
        let id = self.client.id.clone();
        let cluster = self.put(&initial(&id)).await?;
        // A hidden device is not in the list, unless Spotify lost it.
        if cluster.device.get(&id).is_some_and(|d| d.is_offline) {
            return Err("Device registration failed");
        }
        diagnostic("Registered", 0);
        jobs.line.connection.send_replace(self.client.connection.clone());
        let mut remote_active = publish_cluster(view, &cluster, &id, Some("Connected"));
        let (wire_tx, mut wire_rx) = tokio::sync::mpsc::unbounded_channel::<Request>();
        let worker = self.client.clone();
        let worker_view = view.clone();
        tokio::spawn(async move {
            let mut next = None;
            loop {
                let req = match next.take() {
                    Some(req) => req,
                    None => match wire_rx.recv().await {
                        Some(req) => req,
                        None => break,
                    },
                };
                let (req, after) = latest(req, || wire_rx.try_recv().ok());
                next = after;
                handle_request(req, &worker, &worker_view).await;
            }
        });
        let mut tick = tokio::time::interval(Duration::from_millis(250));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut heartbeat = tokio::time::interval(Duration::from_secs(15));
        heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut last_refresh = Instant::now();
        let mut ping = None::<Instant>;
        loop {
            let v = tokio::select! {
                _ = heartbeat.tick() => {
                    if ping.is_some() { return Err("Dealer heartbeat timed out"); }
                    self.send(json!({"type":"ping"})).await?;
                    ping = Some(Instant::now());
                    continue;
                }
                Some(req) = commands_rx.recv() => {
                    let _ = wire_tx.send(req);
                    continue;
                }
                _ = tick.tick() => {
                    if ping.is_some_and(|p| p.elapsed() > Duration::from_secs(10)) {
                        return Err("Dealer heartbeat timed out");
                    }
                    let every = Duration::from_secs(if remote_active { 3 } else { 15 });
                    if last_refresh.elapsed() >= every {
                        last_refresh = Instant::now();
                        if let Ok(cluster) = self.cluster().await {
                            remote_active = publish_cluster(view, &cluster, &id, None);
                        }
                    }
                    continue;
                }
                r = receive(&mut self.socket) => r?,
            };
            match v["type"].as_str() {
                Some("pong") => ping = None,
                Some("ping") => self.send(json!({"type":"pong"})).await?,
                Some("message") => {
                    let uri = v["uri"].as_str().unwrap_or_default();
                    if uri.starts_with("hm://playback-settings/user-settings") {
                        jobs.send(Event::CrossfadeMoved);
                        continue;
                    }
                    if uri.starts_with("hm://listening-activity/") {
                        let heard = payload(&v["payloads"][0]).or_else(|| serde_json::to_vec(&v["payloads"][0]).ok());
                        if let Some(heard) = heard.and_then(|bytes| flywave_core::friends::told(&bytes)) {
                            // Nobody may be listening along.
                            let _ = jobs.line.heard.send(heard);
                        }
                        continue;
                    }
                    if let Some(route) = changed_page(uri) {
                        let (jobs, at) = (jobs.clone(), Instant::now());
                        tokio::spawn(async move {
                            // The page can be a little behind the message.
                            tokio::time::sleep(Duration::from_millis(1500)).await;
                            jobs.send(Event::Elsewhere(route, at));
                        });
                        continue;
                    }
                    let Some(uri) = uri.strip_prefix("hm://connect-state/v1/") else {
                        continue;
                    };
                    let Some(bytes) = payload(&v["payloads"][0]) else {
                        continue;
                    };
                    if uri == "cluster" {
                        if let Ok(update) = ClusterUpdate::parse_from_bytes(&bytes) {
                            remote_active = publish_cluster(view, &update.cluster, &id, None);
                        }
                    }
                }
                Some("request") => {
                    let Some(key) = v["key"].as_str().filter(|s| !s.is_empty()) else {
                        continue;
                    };
                    // Orders are for a player.
                    let success = v["message_ident"] == "hm://connect-state/v1/ping";
                    self.send(json!({"type":"reply","key":key,"payload":{"success":success}}))
                        .await?;
                }
                _ => {}
            }
        }
    }
}

/// Skips the levels a moving slider has already left behind. Returns what to
/// send now and a request of another kind that came after it.
fn latest(
    mut req: Request,
    mut more: impl FnMut() -> Option<Request>,
) -> (Request, Option<Request>) {
    while let Request::Volume { target, .. } = &req {
        match more() {
            Some(Request::Volume { target: to, raw }) if to == *target => {
                req = Request::Volume { target: to, raw };
            }
            other => return (req, other),
        }
    }
    (req, None)
}

async fn handle_request(req: Request, client: &Client, view: &watch::Sender<ConnectState>) {
    match req {
        Request::Refresh => match client.cluster().await {
            Ok(cluster) => {
                publish_cluster(view, &cluster, &client.id, None);
            }
            Err(e) => set_error(view, e),
        },
        Request::Command { target, command } => {
            match client.send_command(&target, &command).await {
                Ok(()) => optimistic_command(view, &target, &command),
                Err(e) => set_error(view, e),
            }
        }
        Request::Play { target, command } => {
            let mut result = client.send_command(&target, &command).await;
            for wait in [600, 1200, 2400] {
                if matches!(result, Ok(()) | Err("Rate limited")) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(wait)).await;
                result = client.send_command(&target, &command).await;
            }
            match result {
                Ok(()) => {
                    if let Ok(cluster) = client.cluster().await {
                        publish_cluster(view, &cluster, &client.id, None);
                    }
                }
                Err(e) => set_error(view, e),
            }
        }
        Request::PlayNext { target, uri } => {
            // From what the servers have now: the queue goes back whole.
            let result = match client.cluster().await {
                Ok(c) if c.active_device_id == target => {
                    let command = play_next_command(&uri, &c.player_state);
                    client.send_command(&target, &command).await
                }
                Ok(_) => Err("Connect request failed"),
                Err(e) => Err(e),
            };
            if let Err(e) = result {
                set_error(view, e);
            }
        }
        Request::Queue { target, edit } => {
            let result = edit_queue(client, &target, &edit).await;
            // Nobody asked for the songs that are added on the way.
            if let Err(e) = result.or_else(|e| if edit.by_itself() { Ok(()) } else { Err(e) }) {
                set_error(view, e);
            }
        }
        Request::Transfer { from, to, paused } => match client.transfer(&from, &to, paused).await {
            Ok(()) => {
                if let Ok(cluster) = client.cluster().await {
                    publish_cluster(view, &cluster, &client.id, None);
                }
            }
            Err(e) => set_error(view, e),
        },
        Request::Volume { target, raw } => match client.set_volume(&target, raw).await {
            Ok(()) => optimistic_volume(view, &target, raw),
            Err("Volume is controlled on the device") => {}
            Err(e) => set_error(view, e),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wrong_clock_here_does_not_move_the_song() {
        // How far into the song it looks, with this clock `off` by so much.
        let place = |off: i64| {
            let (tx, rx) = watch::channel(ConnectState::default());
            let server = timestamp() as i64 - off;
            let mut cluster = Cluster { server_timestamp_ms: server, ..Default::default() };
            let p = cluster.player_state.mut_or_insert_default();
            (p.timestamp, p.position_as_of_timestamp, p.duration) = (server - 20_000, 10_000, 200_000);
            (p.is_playing, p.playback_speed) = (true, 1.);
            publish_cluster(&tx, &cluster, "me", None);
            let place = rx.borrow().cluster.as_ref().unwrap().player.position_at(timestamp());
            place as i64
        };
        for off in [0, 60_000, -60_000] {
            assert!((place(off) - 30_000).abs() < 1_000, "{off}: {}", place(off));
        }
        // A second is the way here, and not the clock.
        assert!((place(1_000) - 31_000).abs() < 900);
    }

    #[test]
    fn the_latest_time_is_the_nearest() {
        let start = std::time::Instant::now();
        let after = |ms| start + Duration::from_millis(ms);
        let mut clock = ServerClock::default();
        assert_eq!(clock.ahead(start, 5_000_000), 0, "not known yet");
        clock.heard(1_000_000, start);
        // Nine seconds under way, or kept by the servers: says nothing new.
        clock.heard(1_001_000, after(10_000));
        assert_eq!(clock.at(after(10_000)), Some(1_010_000));
        // Faster than the first: nearer.
        clock.heard(1_020_300, after(20_000));
        assert_eq!(clock.at(after(20_000)), Some(1_020_300));
        clock.heard(0, after(21_000));
        assert_eq!(clock.ahead(after(20_000), 1_025_300), 5_000);
        assert_eq!(clock.ahead(after(20_000), 1_000_300), -20_000);
    }

    #[test]
    fn a_late_answer_does_not_undo_newer_state() {
        let (tx, rx) = watch::channel(ConnectState::default());
        let at = |time: i64, active: &str| Cluster {
            changed_timestamp_ms: time,
            active_device_id: active.into(),
            ..Default::default()
        };
        let active = || rx.borrow().cluster.as_ref().unwrap().active_device_id.clone();
        publish_cluster(&tx, &at(10, ""), "me", Some("Ready"));
        publish_cluster(&tx, &at(30, "soloist"), "me", None);
        publish_cluster(&tx, &at(20, ""), "me", None);
        assert_eq!(active(), "soloist");
        publish_cluster(&tx, &at(30, "phone"), "me", None);
        assert_eq!(active(), "phone");
        publish_cluster(&tx, &at(0, "tv"), "me", None); // without a time
        assert_eq!(active(), "tv");
        publish_cluster(&tx, &at(5, "new"), "me", Some("Ready")); // a new connection
        assert_eq!(active(), "new");
    }

    #[test]
    fn an_error_does_not_hide_what_comes_after_it() {
        let (tx, state) = watch::channel(ConnectState::default());
        let mut r = Receiver {
            near: None,
            enabled: watch::channel(true).0,
            commands: tokio::sync::mpsc::unbounded_channel().0,
            state,
            seen: true,
        };
        assert!(r.unseen(0).is_none());
        set_error(&tx, "Rate limited");
        assert_eq!(r.unseen(0).unwrap().error_seq, 0);
        tx.send_modify(|s| s.status = "Ready".into());
        assert_eq!(r.unseen(0).unwrap().status, "Ready");
        assert!(r.unseen(0).is_none());
        // The window opens: the error is still there to show, once.
        let shown = r.changed().unwrap();
        assert_eq!((shown.error_seq, shown.error.as_deref()), (1, Some("Rate limited")));
        assert!(r.changed().is_none() && r.unseen(1).is_none());
    }

    #[test]
    fn a_moving_slider_sends_only_its_last_level() {
        let volume = |to: &str, raw| Request::Volume {
            target: to.into(),
            raw,
        };
        let mut queue = vec![volume("a", 2), volume("a", 3), Request::Refresh].into_iter();
        let (now, after) = latest(volume("a", 1), || queue.next());
        assert!(matches!(now, Request::Volume { raw: 3, .. }));
        assert!(matches!(after, Some(Request::Refresh)));
        let mut queue = vec![volume("b", 9)].into_iter();
        let (now, after) = latest(volume("a", 1), || queue.next());
        assert!(matches!(now, Request::Volume { raw: 1, .. }));
        assert!(matches!(after, Some(Request::Volume { raw: 9, .. })));
        // Anything else goes out as it is, and takes nothing with it.
        let (_, after) = latest(Request::Refresh, || panic!("read ahead"));
        assert!(after.is_none());
    }

    #[test]
    fn a_song_to_play_next_goes_before_the_queue() {
        let track = |uri: &str, provider: &str| ProvidedTrack {
            uri: uri.into(),
            uid: format!("{uri}1"),
            provider: provider.into(),
            ..Default::default()
        };
        let mut player = RemoteState {
            next_tracks: vec![track("b", "context")],
            queue_revision: "7".into(),
            ..Default::default()
        };
        assert_eq!(play_next_command("new", &player)["endpoint"], "add_to_queue");
        player.next_tracks.insert(0, track("a", "queue"));
        player.prev_tracks.push(track("z", "context"));
        let c = play_next_command("new", &player);
        assert_eq!((&c["endpoint"], &c["queue_revision"]), (&json!("set_queue"), &json!("7")));
        let next: Vec<_> = c["next_tracks"].as_array().unwrap().iter()
            .map(|t| (t["uri"].as_str().unwrap(), t["provider"].as_str().unwrap())).collect();
        assert_eq!(next, [("new", "queue"), ("a", "queue"), ("b", "context")]);
        assert_eq!(c["next_tracks"][1]["uid"], "a1");
        assert_eq!(c["prev_tracks"][0]["uri"], "z");
    }

    #[test]
    fn a_change_on_the_phone_names_its_page() {
        let id = "37i9dQZF1DXcBWIGoYBM5M";
        let list = format!("hm://playlist/v2/playlist/{id}");
        assert_eq!(changed_page(&list), Some(Route::item(&format!("spotify:playlist:{id}"))));
        for uri in ["hm://collection/collection/me/json", "hm://collection/collection/me"] {
            assert_eq!(changed_page(uri), Some(Route::item(LIKED)));
        }
        assert_eq!(changed_page("hm://playlist/v2/user/me/rootlist"), Some(Route::library()));
        for uri in ["hm://playlist/v2/list/liked-songs-artist/x", "hm://playlist/v2/playlist/", "hm://connect-state/v1/cluster"] {
            assert_eq!(changed_page(uri), None);
        }
    }

    #[test]
    fn dealer_gzip_and_invalid_payload() {
        use std::io::Write;
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(b"cluster").unwrap();
        let body = |bytes: &[u8]| json!(STANDARD.encode(bytes));
        assert_eq!(payload(&body(&gz.finish().unwrap())).unwrap(), b"cluster");
        assert_eq!(payload(&body(b"plain")).unwrap(), b"plain");
        assert!(payload(&json!("!")).is_none() && payload(&json!(null)).is_none());
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "uses a signed-in account and a running Soloist named by FLYWAVE_SOLOIST_NAME; loads paused"]
    async fn live_play_on_soloist() {
        let name = std::env::var("FLYWAVE_SOLOIST_NAME").expect("device name");
        let session = AuthSession::from_default().await.ok().expect("session");
        let id = Uuid::new_v4().simple().to_string();
        let mut link = Link::open(&session, &id).await.unwrap();
        let cluster = link.put(&initial(&id)).await.unwrap();
        let target = cluster
            .device
            .iter()
            .find(|(_, d)| d.name == name)
            .map(|(id, _)| id.clone())
            .expect("Soloist is not in the device list");
        let playlist = "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M";
        let paused = json!({"initially_paused": true});
        let first = json!({"endpoint":"play","options":paused,
            "context":{"uri":playlist,"url":format!("context://{playlist}")}});
        let own = |place: usize| json!({"endpoint":"play",
            "context":{"uri":"spotify:flywave:list1","pages":[{"tracks":[
                {"uri":"spotify:track:3zOYmiNOuyDL0ClxJcEJ0T","uid":"fw0"},
                {"uri":"spotify:track:7qiZfU4dY1lWllzX7mPBI3","uid":"fw1"}]}]},
            "options":{"initially_paused":true,"skip_to":{"track_index":place,"track_uid":format!("fw{place}")}}});
        link.client.send_command(&target, &first).await.unwrap();
        tokio::time::sleep(Duration::from_millis(2000)).await;
        let state = link.cluster().await.unwrap().player_state;
        let third = state.next_tracks[1].uri.clone();
        let mut from = first.clone();
        from["options"]["skip_to"] = json!({"track_uri": third});
        for (command, context, track) in [
            (from, playlist, third.as_str()),
            (own(1), "spotify:flywave:list1", "spotify:track:7qiZfU4dY1lWllzX7mPBI3"),
        ] {
            link.client.send_command(&target, &command).await.unwrap();
            tokio::time::sleep(Duration::from_millis(2000)).await;
            let state = link.cluster().await.unwrap().player_state;
            assert_eq!(state.context_uri, context);
            assert_eq!(state.track.uri, track);
        }
        let _ = link.close().await;
    }

    /// Only reads, prints no names, and never renews the session, which the
    /// open app uses.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "reads the quality that Spotify keeps for this account's Soloist"]
    async fn live_kept_quality() {
        use flywave_core::SpotifyError;
        let stored = flywave_core::load_stored_session().expect("no session");
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
        let left = stored.expires_at_ms.saturating_sub(now.as_millis() as u64) / 1000;
        assert!(left > 120, "the token is old: open Fly Wave for a moment");
        let session = AuthSession::from_default().await.ok().expect("session");
        let id = Uuid::new_v4().simple().to_string();
        let mut link = timeout(Duration::from_secs(15), Link::open(&session, &id)).await.unwrap().unwrap();
        let cluster = link.cluster().await.unwrap();
        let _ = link.socket.close(None).await;
        // A message inside another, all shorter than 128 bytes.
        let within = |field: u8, bytes: &[u8]| [&[field << 3 | 2, bytes.len() as u8], bytes].concat();
        let api = ApiClient::new(&stored.access_token);
        for (device, info) in cluster.device.iter().filter(|(_, d)| d.model == "Soloist") {
            let body = within(1, &within(1, &within(1, device.as_bytes())));
            let kind = "application/x-protobuf";
            let url = "https://spclient.wg.spotify.com/playback-settings/spotify.playbacksettings.PlaybackSettingsService/GetDeviceSettings";
            let answer = api
                .post_bytes_with_headers(url, body, &[("Content-Type", kind), ("Accept", kind), ("App-Platform", "Win32")])
                .await;
            let active = *device == cluster.active_device_id;
            match answer {
                // Its second field has the settings: 0 Auto, 2: 96, 3: 160, 4: 320, 5 or 6 lossless.
                Ok(b) => {
                    let id = device.as_bytes();
                    let after = b.windows(id.len()).position(|w| w == id).map_or(0, |at| at + id.len());
                    println!("Soloist, active {active}, speaker {}: {} bytes, after its id {:?}",
                        info.can_play, b.len(), &b[after..]);
                }
                Err(SpotifyError::Status { status, .. }) => println!("Soloist, active {active}: status {status}"),
                Err(_) => println!("Soloist, active {active}: no answer"),
            }
        }
    }

    /// Whether Spotify says at once what a friend plays. Needs one who plays,
    /// and who changes or pauses a song in the next minutes. Prints no names.
    #[tokio::test]
    #[ignore = "listens to what a friend of the signed-in account plays"]
    async fn live_a_friend_is_heard_at_once() {
        use flywave_core::friends;
        let stored = flywave_core::load_stored_session().expect("session");
        assert!(stored.expires_at_ms > timestamp() + 600_000, "the token is about to end: try again later");
        let s = AuthSession::from_default().await.ok().expect("signed-in session");
        let api = ApiClient::from_session(&s);
        let all = friends::load_friends(&api, &Default::default()).await.ok().expect("friends");
        let friend = all.iter().find(|f| f.playing).expect("nobody plays");
        let mut link = Link::open(&s, &Uuid::new_v4().simple().to_string()).await.unwrap();
        let id = link.client.connection.clone();
        let (now, until) = friends::follow(&api, &friend.uri, &id, true).await.ok().expect("subscribed");
        println!("subscribed: now {} until {}", now.is_some(), until.is_some());
        println!("READY: change, pause or move in the song now");
        let begin = Instant::now();
        let (mut heard, mut beat, mut asked) = (0, begin, begin);
        let mut last = (friend.song.uri.clone(), friend.at_ms, true);
        // `moved`: how much later the song is said to have begun than before.
        let mut note = |how: &str, h: friends::Heard| {
            let now = (h.song.clone(), h.at_ms, h.playing);
            if how == "told" || now != last {
                println!("{:>3} s {how}: same song {} playing {} moved {} ms place {} ms", begin.elapsed().as_secs(),
                    now.0 == last.0, h.playing, now.1 as i64 - last.1 as i64, timestamp() as i64 - h.at_ms as i64);
                last = now;
            }
        };
        while begin.elapsed() < Duration::from_secs(120) {
            if beat.elapsed() > Duration::from_secs(15) {
                link.send(json!({"type":"ping"})).await.unwrap();
                beat = Instant::now();
            }
            if asked.elapsed() > Duration::from_secs(4) {
                asked = Instant::now();
                if let Ok(Some(h)) = friends::heard_of(&api, &friend.uri).await {
                    note("asked", h);
                }
            }
            let Ok(v) = timeout(Duration::from_secs(1), receive(&mut link.socket)).await else { continue };
            let v = v.unwrap();
            if v["uri"].as_str().is_some_and(|uri| uri.starts_with("hm://listening-activity/")) {
                heard += 1;
                match serde_json::to_vec(&v["payloads"][0]).ok().and_then(|b| friends::told(&b)) {
                    Some(h) => note("told", h),
                    None => println!("told: not read"),
                }
            }
        }
        println!("DONE: {heard} told");
        let _ = friends::follow(&api, &friend.uri, &id, false).await;
    }

    #[tokio::test]
    #[ignore = "registers a temporary inactive device in the signed-in Spotify account"]
    async fn live_connect_registration() {
        let s = AuthSession::from_default()
            .await
            .map_err(|_| "session unavailable")
            .expect("signed-in session");
        let id = Uuid::new_v4().simple().to_string();
        let mut link = timeout(Duration::from_secs(15), Link::open(&s, &id))
            .await
            .unwrap()
            .unwrap();
        let registered = link.put(&initial(&id)).await;
        let removed = link.close().await;
        let cluster = registered.unwrap();
        // Registered, but not one to choose.
        assert!(!cluster.device.contains_key(&id));
        assert!(cluster.active_device_id != id);
        removed.unwrap();
    }
}

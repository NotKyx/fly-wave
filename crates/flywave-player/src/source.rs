//! Spotify audio through librespot. Songs are decrypted in memory as they
//! play; only Spotify's encrypted files are ever kept on disk.

use librespot_audio::{AudioDecrypt, AudioFile, AudioFileHead};
use librespot_core::audio_key::{AudioKey, AudioKeyError};
use librespot_core::authentication::Credentials;
use librespot_core::cache::Cache;
use librespot_core::config::SessionConfig;
use librespot_core::{FileId, Session, SpotifyId, SpotifyUri};
use librespot_metadata::audio::{AudioFileFormat, AudioFiles, AudioItem};
use flywave_audio::{MediaSource, StreamDecoder};
use flywave_core::spclient::{audio_quality, AudioQuality};
use flywave_core::{AudioCache, AuthSession, SpotifyError};
use std::collections::VecDeque;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Spotify puts a private packet of this size before the Vorbis stream.
const OGG_HEADER: u64 = 0xa7;
const HEAD_BYTES: usize = 128 * 1024;
const MAX_HEADS: usize = 3;
/// The app looks for this text to explain the refusal.
const KEY_REFUSED: &str = "audio key refused";

/// Songs sold nearly everywhere, to find out whether an account gets keys.
const PROBES: [&str; 2] = [
    "spotify:track:4uLU6hMCjMI75M1A2tKUQC",
    "spotify:track:7qiZfU4dY1lWllzX7mPBI3",
];

type Result<T> = std::result::Result<T, SpotifyError>;

fn error(status: u16, body: impl ToString) -> SpotifyError {
    SpotifyError::Status {
        status,
        body: body.to_string(),
    }
}

/// Best format first; the rest are fallbacks, since podcasts often have only one.
fn formats(quality: AudioQuality) -> [AudioFileFormat; 7] {
    use AudioFileFormat::*;
    match quality {
        AudioQuality::Auto | AudioQuality::High => [
            OGG_VORBIS_320, OGG_VORBIS_160, OGG_VORBIS_96, MP3_320, MP3_256, MP3_160, MP3_96,
        ],
        AudioQuality::Normal => [
            OGG_VORBIS_160, OGG_VORBIS_96, OGG_VORBIS_320, MP3_160, MP3_96, MP3_256, MP3_320,
        ],
        AudioQuality::Low => [
            OGG_VORBIS_96, OGG_VORBIS_160, OGG_VORBIS_320, MP3_96, MP3_160, MP3_256, MP3_320,
        ],
    }
}

/// The format number the player shows, and the file's bytes per second.
fn describe(format: AudioFileFormat) -> (u32, usize) {
    use AudioFileFormat::*;
    match format {
        OGG_VORBIS_96 => (0, 12 * 1024),
        OGG_VORBIS_160 => (1, 20 * 1024),
        OGG_VORBIS_320 => (2, 40 * 1024),
        MP3_96 => (102, 12 * 1024),
        MP3_160 => (102, 20 * 1024),
        MP3_256 => (102, 32 * 1024),
        _ => (102, 40 * 1024),
    }
}

#[derive(Clone, Copy)]
struct Resolved {
    track: SpotifyId,
    file: FileId,
    format: AudioFileFormat,
}

struct Prefetched {
    uri: String,
    quality: AudioQuality,
    resolved: Resolved,
    head: Option<AudioFileHead>,
}

struct Inner {
    auth: AuthSession,
    cache: Option<Cache>,
    session: tokio::sync::Mutex<Option<Session>>,
    prefetched: Mutex<VecDeque<Prefetched>>,
    /// Whether Spotify has given this account a key since the app started.
    had_key: AtomicBool,
}

pub(crate) struct Source {
    inner: Arc<Inner>,
    /// librespot's connection and downloads live here, whatever the player does.
    rt: tokio::runtime::Runtime,
}

impl Source {
    pub fn new(auth: AuthSession, cache: &AudioCache) -> Self {
        let cache = Cache::new(None, None, Some(cache.dir()), Some(cache.max_bytes()))
            .map_err(|e| eprintln!("audio cache unavailable: {e}"))
            .ok();
        Self {
            inner: Arc::new(Inner {
                auth,
                cache,
                session: Default::default(),
                prefetched: Default::default(),
                had_key: Default::default(),
            }),
            rt: tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("spotify-audio")
                .enable_all()
                .build()
                .expect("audio runtime"),
        }
    }

    /// Opens a track or episode, ready to play from its start.
    pub async fn open(&self, uri: &str) -> Result<(u32, StreamDecoder)> {
        let inner = self.inner.clone();
        let uri = uri.to_string();
        let opened = self.rt.spawn(async move {
            match inner.open(&uri).await {
                // The connection dropped while idle or while loading.
                Err(_) if inner.dropped().await => inner.open(&uri).await,
                opened => opened,
            }
        });
        opened.await.map_err(|e| error(500, e))?
    }

    /// Finds out whether Spotify gives this account keys; `None` when unclear.
    pub fn check(&self, answer: std::sync::mpsc::Sender<Option<bool>>) {
        let inner = self.inner.clone();
        self.rt.spawn(async move {
            let _ = answer.send(inner.check().await);
        });
    }

    /// Fetches the start of a track that is likely to play next.
    pub async fn prefetch(&self, uri: &str) {
        let inner = self.inner.clone();
        let uri = uri.to_string();
        let _ = self.rt.spawn(async move { inner.prefetch(uri).await }).await;
    }
}

impl Inner {
    /// Whether the connection was lost, rather than refused for the account.
    async fn dropped(&self) -> bool {
        self.session
            .lock()
            .await
            .as_ref()
            .is_some_and(|s| s.is_invalid() && !not_premium(s))
    }

    async fn session(&self) -> Result<Session> {
        let mut current = self.session.lock().await;
        if let Some(session) = current.as_ref().filter(|s| !s.is_invalid()) {
            return Ok(session.clone());
        }
        let session = Session::new(SessionConfig::default(), self.cache.clone());
        let token = self.auth.token().await?;
        session
            .connect(Credentials::with_access_token(token), false)
            .await
            .map_err(|e| error(401, format!("Spotify playback sign-in failed: {e}")))?;
        *current = Some(session.clone());
        Ok(session)
    }

    async fn resolve(session: &Session, uri: &str, quality: AudioQuality) -> Result<Resolved> {
        let uri = SpotifyUri::from_uri(uri).map_err(|e| error(400, e))?;
        let track = SpotifyId::try_from(&uri).map_err(|e| error(400, e))?;
        let mut item = AudioItem::get_file(session, uri)
            .await
            .map_err(|e| error(404, e))?;
        if let Err(e) = &item.availability {
            return Err(error(403, e));
        }
        if item.files.is_empty() {
            let alternatives = item.alternatives.take().map(|t| t.0).unwrap_or_default();
            for uri in alternatives {
                if let Ok(other) = AudioItem::get_file(session, uri).await {
                    if other.availability.is_ok() && !other.files.is_empty() {
                        item = other;
                        break;
                    }
                }
            }
        }
        formats(quality)
            .into_iter()
            .find_map(|format| {
                let file = *item.files.get(&format)?;
                Some(Resolved { track, file, format })
            })
            .ok_or_else(|| error(403, "This title has no playable audio"))
    }

    fn take_prefetched(&self, uri: &str, quality: AudioQuality) -> Option<Prefetched> {
        let mut list = self.prefetched.lock().unwrap_or_else(|e| e.into_inner());
        let at = list
            .iter()
            .position(|p| p.uri == uri && p.quality == quality)?;
        list.remove(at)
    }

    async fn prefetch(&self, uri: String) {
        let quality = audio_quality();
        let Ok(session) = self.session().await else {
            return;
        };
        let Ok(resolved) = Self::resolve(&session, &uri, quality).await else {
            return;
        };
        let cached = self
            .cache
            .as_ref()
            .and_then(|c| c.file_path(resolved.file))
            .is_some_and(|path| path.exists());
        let head = if cached {
            None
        } else {
            AudioFileHead::fetch(&session, resolved.file, HEAD_BYTES)
                .await
                .ok()
        };
        let mut list = self.prefetched.lock().unwrap_or_else(|e| e.into_inner());
        list.retain(|p| p.uri != uri);
        list.push_back(Prefetched {
            uri,
            quality,
            resolved,
            head,
        });
        while list.len() > MAX_HEADS {
            list.pop_front();
        }
    }

    async fn open(&self, uri: &str) -> Result<(u32, StreamDecoder)> {
        let session = self.session().await?;
        let opened = self.open_with(&session, uri).await;
        if opened.is_err() && not_premium(&session) {
            return Err(error(403, "Spotify Premium is required to play music"));
        }
        opened
    }

    /// Spotify refuses some accounts every key. Waiting out its back-off only
    /// helps one that has had a key before; any other hears about it at once.
    async fn key(
        &self,
        session: &Session,
        song: Resolved,
    ) -> std::result::Result<AudioKey, librespot_core::Error> {
        let keys = session.audio_key();
        let key = if self.had_key.load(Ordering::Relaxed) {
            keys.request(song.track, song.file).await
        } else {
            keys.try_request(song.track, song.file).await
        };
        if key.is_ok() {
            self.had_key.store(true, Ordering::Relaxed);
        }
        key
    }

    async fn check(&self) -> Option<bool> {
        let session = self.session().await.ok()?;
        for uri in PROBES {
            let Ok(song) = Self::resolve(&session, uri, audio_quality()).await else {
                continue;
            };
            return match self.key(&session, song).await {
                Ok(_) => Some(true),
                Err(e) if refused(&e) => Some(false),
                Err(_) => None,
            };
        }
        None
    }

    async fn open_with(&self, session: &Session, uri: &str) -> Result<(u32, StreamDecoder)> {
        let quality = audio_quality();
        let (resolved, head) = match self.take_prefetched(uri, quality) {
            Some(p) => (p.resolved, p.head.filter(AudioFileHead::is_fresh)),
            None => (Self::resolve(session, uri, quality).await?, None),
        };
        let ogg = AudioFiles::is_ogg_vorbis(resolved.format);
        let (number, rate) = describe(resolved.format);
        let (file, key) = tokio::join!(
            AudioFile::open_with_head(session, resolved.file, rate, head),
            self.key(session, resolved),
        );
        let file = file.map_err(|e| error(503, e))?;
        let key = match key {
            Ok(key) => Some(key),
            // Podcasts hosted as MP3 are not encrypted.
            Err(_) if !ogg => None,
            // Not a 403: the next song would be refused too, so don't skip to it.
            Err(e) if refused(&e) => return Err(error(503, KEY_REFUSED)),
            Err(e) => return Err(error(503, e)),
        };
        let control = file
            .get_stream_loader_controller()
            .map_err(|e| error(503, e))?;
        let len = control.len() as u64;
        // Probing waits for downloaded bytes, so it must not hold up the runtime.
        let decoder = tokio::task::spawn_blocking(move || {
            let offset = if ogg { OGG_HEADER } else { 0 };
            let media = Media::new(AudioDecrypt::new(key, file), offset, len)
                .map_err(|e| e.to_string())?;
            StreamDecoder::source(Box::new(media), if ogg { "ogg" } else { "mp3" })
        })
        .await
        .map_err(|e| error(500, e))?
        .map_err(|e| error(500, format!("Decode error: {e}")));
        if decoder.is_err() {
            // A damaged cached file would fail the same way every time.
            if let Some(cache) = &self.cache {
                let _ = cache.remove_file(resolved.file);
            }
        }
        control.set_stream_mode();
        Ok((number, decoder?))
    }
}

fn refused(e: &librespot_core::Error) -> bool {
    matches!(
        e.error.downcast_ref::<AudioKeyError>(),
        Some(AudioKeyError::AesKey | AudioKeyError::BackingOff)
    )
}

/// librespot closes the session of an account without Premium.
fn not_premium(session: &Session) -> bool {
    session
        .get_user_attribute("type")
        .is_some_and(|kind| kind != "premium")
}

/// The audio inside a Spotify file, past the private header.
struct Media<T> {
    stream: T,
    offset: u64,
    len: u64,
}

impl<T: Read + Seek> Media<T> {
    fn new(mut stream: T, offset: u64, total: u64) -> io::Result<Self> {
        stream.seek(SeekFrom::Start(offset))?;
        Ok(Self {
            stream,
            offset,
            len: total.saturating_sub(offset),
        })
    }
}

impl<T: Read> Read for Media<T> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.stream.read(buf)
    }
}

impl<T: Seek> Seek for Media<T> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let before_start = || io::Error::new(io::ErrorKind::InvalidInput, "seek before start");
        let target = match pos {
            SeekFrom::Start(n) => n,
            SeekFrom::End(n) => self.len.checked_add_signed(n).ok_or_else(before_start)?,
            SeekFrom::Current(n) => self
                .stream
                .stream_position()?
                .saturating_sub(self.offset)
                .checked_add_signed(n)
                .ok_or_else(before_start)?,
        };
        Ok(self.stream.seek(SeekFrom::Start(target + self.offset))? - self.offset)
    }
}

impl<T: Read + Seek + Send + Sync> MediaSource for Media<T> {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn media_hides_the_private_header() {
        let mut media = Media::new(Cursor::new((0u8..20).collect::<Vec<_>>()), 5, 20).unwrap();
        let mut byte = [0; 1];
        media.read_exact(&mut byte).unwrap();
        assert_eq!(byte[0], 5);
        assert_eq!(media.byte_len(), Some(15));
        assert_eq!(media.seek(SeekFrom::Start(3)).unwrap(), 3);
        assert_eq!(media.seek(SeekFrom::Current(1)).unwrap(), 4);
        media.read_exact(&mut byte).unwrap();
        assert_eq!(byte[0], 9);
        assert_eq!(media.seek(SeekFrom::End(-1)).unwrap(), 14);
        media.read_exact(&mut byte).unwrap();
        assert_eq!(byte[0], 19);
        assert!(media.seek(SeekFrom::End(-16)).is_err());
    }

    #[test]
    fn a_refused_key_is_told_from_a_lost_connection() {
        assert!(refused(&AudioKeyError::AesKey.into()));
        assert!(refused(&AudioKeyError::BackingOff.into()));
        assert!(!refused(&AudioKeyError::Timeout.into()));
    }

    #[test]
    fn songs_to_check_an_account_are_valid() {
        for uri in PROBES {
            assert!(SpotifyId::try_from(&SpotifyUri::from_uri(uri).unwrap()).is_ok());
        }
    }

    #[test]
    fn quality_picks_its_format_first() {
        assert_eq!(formats(AudioQuality::Auto)[0], AudioFileFormat::OGG_VORBIS_320);
        assert_eq!(formats(AudioQuality::Normal)[0], AudioFileFormat::OGG_VORBIS_160);
        assert_eq!(formats(AudioQuality::Low)[0], AudioFileFormat::OGG_VORBIS_96);
    }

    /// Opens a real song with the signed-in account, one step at a time:
    /// `RUST_LOG=librespot=debug cargo test -p flywave-player live_ -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a signed-in Premium account"]
    fn live_open() {
        let _ = env_logger::builder().is_test(false).try_init();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let auth = rt.block_on(AuthSession::from_default()).expect("signed in");
        let source = Source::new(auth, &AudioCache::new(std::env::temp_dir().join("flywave-live"), 1 << 28));
        let uri = "spotify:track:4uLU6hMCjMI75M1A2tKUQC";
        let start = std::time::Instant::now();
        let opened = rt.block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(60), source.open(uri)).await
        });
        eprintln!("after {:?}", start.elapsed());
        let (format, audio) = opened.expect("timed out").expect("open");
        eprintln!("format {format}, {} Hz", audio.sample_rate());
    }
}

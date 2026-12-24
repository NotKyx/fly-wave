//! Local user data that lives outside Spotify's own directories:
//! an offline/UI cache of Liked Songs and UI/player preferences under
//! `%LOCALAPPDATA%\flywave` on Windows, `~/Library/Application Support/flywave`
//! on macOS and `~/.local/share/flywave` on Linux.
//! The authoritative server-side Liked Songs
//! collection is fetched through `catalog::load_liked_songs_for` and
//! modified through `actions`.

use crate::catalog::Track;
use crate::error::SpotifyError;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub fn data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        let local = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".into());
        PathBuf::from(local).join("flywave")
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            if !home.is_empty() {
                return PathBuf::from(home)
                    .join("Library")
                    .join("Application Support")
                    .join("flywave");
            }
        }
        PathBuf::from(".flywave")
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            if !xdg.is_empty() {
                return PathBuf::from(xdg).join("flywave");
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            if !home.is_empty() {
                return PathBuf::from(home).join(".local").join("share").join("flywave");
            }
        }
        PathBuf::from(".flywave")
    }
}

fn backup_path(path: &Path) -> PathBuf {
    path.with_extension("bak.json")
}

/// Reads settings. The last ones that could be read are kept in a second file,
/// and take its place if this one is damaged. What is damaged is set aside, so
/// that nothing is saved over it.
pub fn load_settings<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let mut read = fs::read(path);
    // Another program, such as an antivirus, can hold it for a moment.
    for _ in 0..5 {
        match &read {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                std::thread::sleep(std::time::Duration::from_millis(40));
                read = fs::read(path);
            }
            _ => break,
        }
    }
    let backup = backup_path(path);
    match read {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Ok(bytes) => {
            if let Ok(settings) = serde_json::from_slice(&bytes) {
                if fs::read(&backup).ok().as_ref() != Some(&bytes) {
                    let _ = write_whole(&backup, &bytes);
                }
                return Some(settings);
            }
            let _ = fs::rename(path, path.with_extension("bad.json"));
            let kept = fs::read(backup).ok()?;
            let settings = serde_json::from_slice(&kept).ok()?;
            let _ = write_whole(path, &kept);
            Some(settings)
        }
        // Still held: it may be fine, so it stays where it is.
        Err(_) => serde_json::from_slice(&fs::read(backup).ok()?).ok(),
    }
}

/// Writes settings, whole or not at all.
pub fn save_settings<T: Serialize>(path: &Path, settings: &T) -> Result<(), SpotifyError> {
    write_whole(path, &serde_json::to_vec_pretty(settings)?)?;
    Ok(())
}

/// Forgets the second copy, which can name the account that signs out.
pub fn forget_backup(path: &Path) {
    let _ = fs::remove_file(backup_path(path));
    let _ = fs::remove_file(path.with_extension("bad.json"));
}

fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

/// Persistent 40-char hex device id shared by client-token and Connect.
pub fn stable_device_id() -> String {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(|| {
        let path = data_dir().join("device_id");
        if let Ok(raw) = fs::read_to_string(&path) {
            let id = raw.trim().to_ascii_lowercase();
            if id.len() == 40 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
                return id;
            }
        }
        use ring::rand::{SecureRandom, SystemRandom};
        let mut bytes = [0u8; 20];
        let _ = SystemRandom::new().fill(&mut bytes);
        let id: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let _ = fs::create_dir_all(data_dir());
        let _ = fs::write(&path, &id);
        id
    })
    .clone()
}

pub fn liked_path() -> PathBuf {
    data_dir().join("liked.json")
}

pub fn load_liked_from(path: &Path) -> Vec<Track> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

/// Loads the locally persisted Liked Songs collection (newest first).
pub fn load_liked() -> Vec<Track> {
    load_liked_from(&liked_path())
}

pub fn save_liked_to(path: &Path, tracks: &[Track]) -> Result<(), SpotifyError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec_pretty(tracks)?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

pub fn save_liked(tracks: &[Track]) {
    let _ = save_liked_to(&liked_path(), tracks);
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    /// 0.0..=1.0 output volume.
    pub volume: f32,
    pub shuffle: bool,
    /// "off" | "context" | "track"
    pub repeat: String,
    pub auto_advance: bool,
    /// Maximum size of the decrypted audio cache in MiB.
    pub audio_cache_limit_mb: u64,
    pub last_context_uri: String,
    pub last_context_label: String,
    pub last_track_uri: String,
    pub last_position_ms: u64,
    /// Account that owns the saved playback snapshot; empty for older prefs.
    pub last_account: String,
    /// Folders scanned for local audio files.
    #[serde(default)]
    pub local_folders: Vec<String>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            volume: 0.8,
            shuffle: false,
            repeat: "off".into(),
            auto_advance: true,
            audio_cache_limit_mb: 512,
            last_context_uri: String::new(),
            last_context_label: String::new(),
            last_track_uri: String::new(),
            last_position_ms: 0,
            last_account: String::new(),
            local_folders: Vec::new(),
        }
    }
}

pub fn preferences_path() -> PathBuf {
    data_dir().join("prefs.json")
}

pub fn load_preferences_from(path: &Path) -> Preferences {
    load_settings(path).unwrap_or_default()
}

pub fn load_preferences() -> Preferences {
    load_preferences_from(&preferences_path())
}

pub fn save_preferences_to(path: &Path, prefs: &Preferences) -> Result<(), SpotifyError> {
    save_settings(path, prefs)
}

pub fn save_preferences(prefs: &Preferences) -> Result<(), SpotifyError> {
    save_preferences_to(&preferences_path(), prefs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Track;

    #[test]
    fn liked_roundtrip_and_missing_file() {
        let dir = std::env::temp_dir().join(format!("flywave-liked-test-{}", std::process::id()));
        let path = dir.join("liked.json");
        let _ = fs::remove_dir_all(&dir);
        assert!(load_liked_from(&path).is_empty());
        let tracks = vec![Track {
            uri: "spotify:track:a".into(),
            title: "A".into(),
            playable: true,
            ..Default::default()
        }];
        save_liked_to(&path, &tracks).unwrap();
        let loaded = load_liked_from(&path);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].uri, "spotify:track:a");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn damaged_settings_come_back_and_are_not_written_over() {
        let dir = std::env::temp_dir().join(format!("flywave-damaged-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("prefs.json");
        let volume = |v| Preferences { volume: v, ..Default::default() };
        assert_eq!(load_preferences_from(&path).volume, 0.8, "a first start");
        save_preferences_to(&path, &volume(0.3)).unwrap();
        assert_eq!(load_preferences_from(&path).volume, 0.3);
        // As a power cut leaves it. The app reads it more than once as it opens.
        fs::write(&path, [0; 40]).unwrap();
        for _ in 0..3 {
            assert_eq!(load_preferences_from(&path).volume, 0.3);
        }
        assert_eq!(fs::read(path.with_extension("bad.json")).unwrap(), [0; 40]);
        // Without a second copy at least the damaged one stays.
        save_preferences_to(&path, &volume(0.5)).unwrap();
        forget_backup(&path);
        fs::write(&path, "{\"volume\": 0.").unwrap();
        assert_eq!(load_preferences_from(&path).volume, 0.8);
        save_preferences_to(&path, &volume(0.8)).unwrap();
        assert_eq!(fs::read(path.with_extension("bad.json")).unwrap(), b"{\"volume\": 0.");
        // Deleted on purpose: from the beginning.
        fs::remove_file(&path).unwrap();
        assert_eq!(load_preferences_from(&path).volume, 0.8);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn preferences_roundtrip() {
        let dir = std::env::temp_dir().join(format!("flywave-prefs-test-{}", std::process::id()));
        let path = dir.join("prefs.json");
        let _ = fs::remove_dir_all(&dir);
        let mut p = Preferences::default();
        p.volume = 0.42;
        p.shuffle = true;
        p.repeat = "track".into();
        save_preferences_to(&path, &p).unwrap();
        let loaded = load_preferences_from(&path);
        assert!((loaded.volume - 0.42).abs() < 1e-6);
        assert!(loaded.shuffle);
        assert_eq!(loaded.repeat, "track");
        p.last_account = "listener".into();
        p.last_track_uri = "spotify:track:test".into();
        save_preferences_to(&path, &p).unwrap();
        let loaded = load_preferences_from(&path);
        assert_eq!(loaded.last_account, "listener");
        assert_eq!(loaded.last_track_uri, "spotify:track:test");
        let _ = fs::remove_dir_all(&dir);
    }
}

//! GitHub Releases update checker, downloader and the update sheet.

use super::*;
use rust_glass::accessibility::Role;
use flywave_core::{release, user_data};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const RELEASES_API: &str = "https://api.github.com/repos/NotKyx/fly-wave/releases/latest";
/// Sends to the page of the newest release. It is asked first: the API answers
/// only 60 requests an hour to each address, which several computers can share.
const RELEASES_PAGE: &str = "https://github.com/NotKyx/fly-wave/releases";
/// How often an open app looks for a new version.
const EVERY: Duration = Duration::from_secs(5 * 60);
/// Downloads that start by themselves until the app is opened again.
const TRIES: u8 = 3;
const MAX_UPDATE_BYTES: u64 = 400 * 1024 * 1024;

#[derive(Clone, Debug, serde::Deserialize)]
struct AssetJson {
    name: String,
    browser_download_url: String,
    size: u64,
}

#[derive(Clone, Debug, serde::Deserialize)]
struct ReleaseJson {
    tag_name: String,
    #[serde(default)]
    assets: Vec<AssetJson>,
}

#[derive(Clone, Debug)]
struct UpdateRelease {
    version: String,
    asset: String,
    url: String,
    size: u64,
    signature: String,
}

fn parse_version(raw: &str) -> (u32, u32, u32) {
    let raw = raw.trim().trim_start_matches(['v', 'V']);
    let core = raw.split(['-', '+']).next().unwrap_or("");
    let mut parts = core.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

pub(super) fn version_newer(latest: &str, current: &str) -> bool {
    parse_version(latest) > parse_version(current)
}

#[cfg(target_os = "windows")]
fn asset_name(version: &str) -> String {
    format!("FlyWave-{version}-windows-x86_64.exe")
}

#[cfg(target_os = "linux")]
fn asset_name(version: &str) -> String {
    if std::env::var_os("APPIMAGE").is_some_and(|v| !v.is_empty()) {
        format!("FlyWave-{version}-x86_64.AppImage")
    } else {
        format!("FlyWave-{version}-linux-x86_64")
    }
}

#[cfg(target_os = "macos")]
fn asset_name(version: &str) -> String {
    format!("FlyWave-{version}-macos-universal.zip")
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
fn asset_name(version: &str) -> String {
    format!("FlyWave-{version}-linux-x86_64")
}

fn http_client(seconds: u64) -> Result<reqwest::blocking::Client, String> {
    http_builder(seconds).build().map_err(|e| format!("network client: {e}"))
}

fn http_builder(seconds: u64) -> reqwest::blocking::ClientBuilder {
    reqwest::blocking::Client::builder()
        .user_agent(format!("FlyWave/{CURRENT_VERSION}"))
        // The size of a download is compared with the one announced.
        .no_gzip()
        .https_only(!cfg!(debug_assertions))
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(seconds))
}

fn releases_api() -> String {
    // Debug builds can practise against a server on this computer.
    #[cfg(debug_assertions)]
    if let Ok(url) = std::env::var("FLYWAVE_RELEASES_API") {
        return url;
    }
    RELEASES_API.into()
}

fn fetch_latest() -> Result<Option<UpdateRelease>, String> {
    fetch_newer(RELEASES_PAGE, &releases_api(), CURRENT_VERSION)
}

/// Each way in answers when the other can't.
fn fetch_newer(page: &str, api: &str, current: &str) -> Result<Option<UpdateRelease>, String> {
    from_page(page, current).or_else(|_| from_api(api, current))
}

/// The version that the address of a release names, only if it is one.
fn tagged(address: &str) -> Option<&str> {
    let version = address.rsplit_once("/releases/tag/")?.1.strip_prefix('v')?;
    let (a, b, c) = parse_version(version);
    (version == format!("{a}.{b}.{c}")).then_some(version)
}

fn from_page(page: &str, current: &str) -> Result<Option<UpdateRelease>, String> {
    let failed = |e: reqwest::Error| format!("update page: {e}");
    let answer = http_builder(12)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .and_then(|client| client.get(format!("{page}/latest")).send())
        .and_then(|answer| answer.error_for_status())
        .map_err(failed)?;
    let version = answer
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|address| tagged(address.to_str().ok()?))
        .ok_or("update page: no version")?
        .to_owned();
    if !version_newer(&version, current) {
        return Ok(None);
    }
    let client = http_client(18)?;
    let asset = asset_name(&version);
    let url = format!("{page}/download/v{version}/{asset}");
    let size = client
        .head(&url)
        .send()
        .and_then(|answer| answer.error_for_status())
        .map_err(failed)?
        .headers()
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|size| size.to_str().ok()?.parse().ok())
        .filter(|size| (1..=MAX_UPDATE_BYTES).contains(size))
        .ok_or("update page: no size")?;
    let signature = client
        .get(format!("{url}.sig"))
        .send()
        .and_then(|answer| answer.error_for_status())
        .and_then(|answer| answer.text())
        .map_err(failed)?;
    Ok(Some(UpdateRelease { version, asset, url, size, signature }))
}

fn from_api(api: &str, current: &str) -> Result<Option<UpdateRelease>, String> {
    let client = http_client(18)?;
    let release: ReleaseJson = client
        .get(api)
        .header("Accept", "application/vnd.github+json")
        .header("Cache-Control", "no-cache")
        .send()
        .map_err(|e| format!("update check: {e}"))?
        .error_for_status()
        .map_err(|e| format!("update check: {e}"))?
        .json()
        .map_err(|e| format!("update check: {e}"))?;
    if !version_newer(&release.tag_name, current) {
        return Ok(None);
    }
    let tag = release.tag_name.trim().to_string();
    let version = tag.trim_start_matches(['v', 'V']).to_string();
    let wanted = asset_name(&version);
    let asset = release
        .assets
        .iter()
        .find(|a| a.name == wanted)
        .ok_or_else(|| format!("release {} has no asset {wanted}", release.tag_name))?;
    if asset.size == 0 || asset.size > MAX_UPDATE_BYTES {
        return Err(tr("release asset has an invalid size").into());
    }
    let wanted = format!("{wanted}.sig");
    let signature = release
        .assets
        .iter()
        .find(|a| a.name == wanted)
        .ok_or_else(|| format!("release {} has no {wanted}", release.tag_name))?;
    let signature = client
        .get(&signature.browser_download_url)
        .send()
        .map_err(|e| format!("signature download: {e}"))?
        .error_for_status()
        .map_err(|e| format!("signature download: {e}"))?
        .text()
        .map_err(|e| format!("signature download: {e}"))?;
    Ok(Some(UpdateRelease {
        version,
        asset: asset.name.clone(),
        url: asset.browser_download_url.clone(),
        size: asset.size,
        signature,
    }))
}

fn update_dir() -> PathBuf {
    user_data::data_dir().join("updates")
}

fn unique_suffix() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
        ^ (std::process::id() as u128)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn dir_writable(dir: &Path) -> bool {
    if fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(format!(".flywave-write-{}", unique_suffix()));
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(f) => {
            drop(f);
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

struct DownloadProgress {
    bytes: AtomicU64,
    paused: AtomicBool,
    cancel: AtomicBool,
}

#[allow(dead_code)]
enum StagedInstall {
    ReplaceExe {
        stage: PathBuf,
        target: PathBuf,
        spawn: PathBuf,
        user_desktop: bool,
    },
    MacApp {
        new_app: PathBuf,
        target_app: PathBuf,
        script_dir: PathBuf,
    },
}

struct StagedUpdate {
    install: StagedInstall,
    cleanup: bool,
}

impl Drop for StagedUpdate {
    fn drop(&mut self) {
        if !self.cleanup {
            return;
        }
        match &self.install {
            StagedInstall::ReplaceExe { stage, .. } => {
                let _ = fs::remove_file(stage);
            }
            StagedInstall::MacApp {
                new_app,
                script_dir,
                ..
            } => {
                let _ = fs::remove_dir_all(new_app);
                let _ = fs::remove_dir_all(script_dir);
            }
        }
    }
}

fn download_to_part(
    release: &UpdateRelease,
    part: &Path,
    progress: &DownloadProgress,
) -> Result<(), String> {
    if let Some(parent) = part.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("updates folder: {e}"))?;
    }
    let client = http_client(1800)?;
    let mut response = client
        .get(&release.url)
        .send()
        .map_err(|e| format!("download: {e}"))?
        .error_for_status()
        .map_err(|e| format!("download: {e}"))?;
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(part)
        .map_err(|e| format!("create update file: {e}"))?;
    let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        while progress.paused.load(Ordering::Relaxed) && !progress.cancel.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(50));
        }
        if progress.cancel.load(Ordering::Relaxed) {
            drop(file);
            let _ = fs::remove_file(part);
            return Err(tr("Canceled").into());
        }
        let n = match response.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                drop(file);
                let _ = fs::remove_file(part);
                return Err(format!("download: {e}"));
            }
        };
        total = total.saturating_add(n as u64);
        if total > release.size || total > MAX_UPDATE_BYTES {
            drop(file);
            let _ = fs::remove_file(part);
            return Err(tr("Downloaded update has an unexpected size").into());
        }
        if let Err(e) = file.write_all(&buf[..n]) {
            drop(file);
            let _ = fs::remove_file(part);
            return Err(format!("write update: {e}"));
        }
        hash.update(&buf[..n]);
        progress.bytes.store(total, Ordering::Relaxed);
    }
    if let Err(e) = file.sync_all() {
        drop(file);
        let _ = fs::remove_file(part);
        return Err(format!("write update: {e}"));
    }
    drop(file);
    if total != release.size {
        let _ = fs::remove_file(part);
        return Err(format!(
            "Update size mismatch ({} vs {} bytes)",
            total, release.size
        ));
    }
    let sum = release::hex(hash.finish().as_ref());
    if !release::verify(&release.version, &sum, &release.signature) {
        let _ = fs::remove_file(part);
        return Err(tr("This update is not signed by Fly Labs").into());
    }
    Ok(())
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
fn finalize_update(_r: &UpdateRelease, _part: &Path) -> Result<(PathBuf, PathBuf, bool), String> {
    Err(tr("Automatic updates aren't supported on this platform").into())
}

#[cfg(target_os = "windows")]
fn finalize_update(_r: &UpdateRelease, part: &Path) -> Result<(PathBuf, PathBuf, bool), String> {
    let exe = std::env::current_exe().map_err(|e| format!("current exe: {e}"))?;
    let stage = exe.with_file_name(format!(
        "{}.{}.update",
        exe.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("FlyWave.exe"),
        unique_suffix()
    ));
    if fs::rename(part, &stage).is_err() {
        fs::copy(part, &stage).map_err(|e| format!("stage update: {e}"))?;
        let _ = fs::remove_file(part);
    }
    Ok((stage, exe, false))
}

#[cfg(target_os = "linux")]
fn finalize_update(_r: &UpdateRelease, part: &Path) -> Result<(PathBuf, PathBuf, bool), String> {
    use std::os::unix::fs::PermissionsExt;
    let exe = std::env::current_exe().map_err(|e| format!("current exe: {e}"))?;
    let appimage = std::env::var_os("APPIMAGE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let (target, user_desktop) = if let Some(app) = appimage {
        (app, false)
    } else if exe.parent().is_some_and(dir_writable)
        && exe.parent().is_some_and(|p| p != Path::new("/usr/bin"))
        && exe.parent().is_some_and(|p| p != Path::new("/usr/sbin"))
    {
        (exe.clone(), false)
    } else {
        (update_dir().join("FlyWave"), true)
    };
    let parent = target
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(update_dir);
    fs::create_dir_all(&parent).map_err(|e| format!("updates folder: {e}"))?;
    let stage = parent.join(format!(
        ".{}.{}.update",
        target
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("FlyWave"),
        unique_suffix()
    ));
    if fs::rename(part, &stage).is_err() {
        fs::copy(part, &stage).map_err(|e| format!("stage update: {e}"))?;
        let _ = fs::remove_file(part);
    }
    let _ = fs::set_permissions(&stage, fs::Permissions::from_mode(0o755));
    Ok((stage, target, user_desktop))
}

#[cfg(target_os = "macos")]
fn mac_app_bundle() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("current exe: {e}"))?;
    for ancestor in exe.ancestors() {
        if ancestor.extension().and_then(|e| e.to_str()) == Some("app") {
            return Ok(ancestor.to_path_buf());
        }
    }
    Err("Fly Wave is not running from a .app bundle".into())
}

#[cfg(target_os = "macos")]
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(target_os = "macos")]
fn finalize_update(r: &UpdateRelease, part: &Path) -> Result<StagedInstall, String> {
    let work = update_dir();
    fs::create_dir_all(&work).map_err(|e| format!("updates folder: {e}"))?;
    let extract = work.join(format!("extract-{}", unique_suffix()));
    fs::create_dir_all(&extract).map_err(|e| format!("updates folder: {e}"))?;
    let status = std::process::Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .arg(part)
        .arg(&extract)
        .status()
        .map_err(|e| format!("unzip update: {e}"))?;
    if !status.success() {
        let _ = fs::remove_dir_all(&extract);
        let _ = fs::remove_file(part);
        return Err(tr("Couldn't unpack the update").into());
    }
    let mut app = None;
    if let Ok(entries) = fs::read_dir(&extract) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("app") {
                app = Some(path);
                break;
            }
        }
    }
    let Some(found) = app else {
        let _ = fs::remove_dir_all(&extract);
        let _ = fs::remove_file(part);
        return Err(tr("Update archive has no FlyWave.app").into());
    };
    let new_app = work.join(format!("FlyWave-{}.app", r.version));
    if new_app.exists() {
        let _ = fs::remove_dir_all(&new_app);
    }
    fs::rename(&found, &new_app).map_err(|e| format!("stage app: {e}"))?;
    let _ = fs::remove_dir_all(&extract);
    let _ = fs::remove_file(part);

    let current = mac_app_bundle()?;
    let parent = current.parent().ok_or("invalid app location")?;
    let target_app = if dir_writable(parent) {
        current
    } else {
        let home = std::env::var("HOME").map_err(|_| "HOME is not set")?;
        let fallback = PathBuf::from(home).join("Applications").join("FlyWave.app");
        fs::create_dir_all(fallback.parent().unwrap_or(Path::new("/Applications")))
            .map_err(|e| format!("Applications folder: {e}"))?;
        fallback
    };
    let script_dir = work.join(format!("helper-{}", unique_suffix()));
    fs::create_dir_all(&script_dir).map_err(|e| format!("updates folder: {e}"))?;
    let script = script_dir.join("update.sh");
    let content = format!(
        "#!/bin/sh\nwhile kill -0 {} 2>/dev/null; do sleep 0.2; done\nrm -rf {}\nmkdir -p \"$(dirname {})\"\nmv {} {} || exit 1\nopen {}\nrm -rf {}\n",
        std::process::id(),
        sh_quote(&target_app.to_string_lossy()),
        sh_quote(&target_app.to_string_lossy()),
        sh_quote(&new_app.to_string_lossy()),
        sh_quote(&target_app.to_string_lossy()),
        sh_quote(&target_app.to_string_lossy()),
        sh_quote(&script_dir.to_string_lossy()),
    );
    fs::write(&script, content).map_err(|e| format!("write updater helper: {e}"))?;
    Ok(StagedInstall::MacApp {
        new_app,
        target_app,
        script_dir,
    })
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
fn stage_update(
    r: &UpdateRelease,
    part: &Path,
    _progress: &DownloadProgress,
) -> Result<StagedUpdate, String> {
    let (stage, target, desktop) = finalize_update(r, part)?;
    Ok(StagedUpdate {
        install: StagedInstall::ReplaceExe {
            stage,
            target,
            spawn: target.clone(),
            user_desktop: desktop,
        },
        cleanup: true,
    })
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn stage_update(
    _r: &UpdateRelease,
    part: &Path,
    _progress: &DownloadProgress,
) -> Result<StagedUpdate, String> {
    let (stage, target, user_desktop) = finalize_update(_r, part)?;
    let spawn = target.clone();
    Ok(StagedUpdate {
        install: StagedInstall::ReplaceExe {
            stage,
            target,
            spawn,
            user_desktop,
        },
        cleanup: true,
    })
}

#[cfg(target_os = "macos")]
fn stage_update(
    r: &UpdateRelease,
    part: &Path,
    _progress: &DownloadProgress,
) -> Result<StagedUpdate, String> {
    Ok(StagedUpdate {
        install: finalize_update(r, part)?,
        cleanup: true,
    })
}

fn download_update(r: &UpdateRelease, progress: &DownloadProgress) -> Result<StagedUpdate, String> {
    let part = update_dir().join(format!("{}.{}.part", r.asset, unique_suffix()));
    download_to_part(r, &part, progress)?;
    match stage_update(r, &part, progress) {
        Ok(staged) => Ok(staged),
        Err(e) => {
            let _ = fs::remove_file(&part);
            Err(e)
        }
    }
}

#[cfg(target_os = "linux")]
fn write_user_desktop(exe: &Path) {
    let base = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".local").join("share"))
        });
    let Some(base) = base else { return };
    let dir = base.join("applications");
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let exec = exe.to_string_lossy().replace('"', "\\\"");
    let text = format!(
        "[Desktop Entry]\nType=Application\nName=Fly Wave\nComment=Independent Spotify client\nExec=\"{exec}\"\nIcon=flywave\nTerminal=false\nCategories=AudioVideo;Audio;Player;\n"
    );
    let _ = fs::write(dir.join("flywave.desktop"), text);
}

fn prune_previous() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(dir) = exe.parent() else { return };
    let Some(name) = exe.file_name().and_then(|s| s.to_str()) else {
        return;
    };
    // Only the first time: later ones can be waiting to be installed.
    static FIRST: std::sync::Once = std::sync::Once::new();
    let mut first = false;
    FIRST.call_once(|| first = true);
    prune_beside(dir, name, first);
}
/// Old programs, and downloads that were cut short before they took its place.
fn prune_beside(dir: &Path, name: &str, downloads: bool) {
    let prefix = format!("{name}.");
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let file = entry.file_name();
        let Some(name) = file.to_str() else { continue };
        let old = name.ends_with(".previous") || downloads && name.ends_with(".update");
        if name.starts_with(&prefix) && old {
            let _ = fs::remove_file(entry.path());
        }
    }
}

impl StagedUpdate {
    /// Swaps the program and starts the new one, in the tray if this one was.
    fn install(&mut self, tray: bool) -> Result<(), String> {
        match &self.install {
            StagedInstall::ReplaceExe {
                stage,
                target,
                spawn,
                user_desktop,
            } => {
                let backup = target.with_file_name(format!(
                    "{}.{}.previous",
                    target
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("FlyWave"),
                    unique_suffix()
                ));
                if target.exists() {
                    fs::rename(target, &backup).map_err(|e| format!("replace old version: {e}"))?;
                }
                if let Err(e) = fs::rename(stage, target) {
                    if backup.exists() {
                        let _ = fs::rename(&backup, target);
                    }
                    return Err(format!("install update: {e}"));
                }
                if let Err(e) = std::process::Command::new(spawn)
                    .arg("--replace-instance")
                    .args(tray.then_some(autostart::QUIET))
                    .spawn()
                {
                    let _ = fs::remove_file(target);
                    if backup.exists() {
                        let _ = fs::rename(&backup, target);
                    }
                    return Err(format!("launch updated version: {e}"));
                }
                #[cfg(target_os = "linux")]
                if *user_desktop {
                    write_user_desktop(target);
                }
                #[cfg(not(target_os = "linux"))]
                let _ = user_desktop;
                self.cleanup = false;
                Ok(())
            }
            StagedInstall::MacApp {
                new_app,
                target_app,
                script_dir,
            } => {
                let script = script_dir.join("update.sh");
                std::process::Command::new("/bin/sh")
                    .arg(&script)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                    .map_err(|e| format!("launch updater helper: {e}"))?;
                self.cleanup = false;
                let _ = (new_app, target_app);
                Ok(())
            }
        }
    }
}

struct Transfer {
    progress: Arc<DownloadProgress>,
    rx: Receiver<Result<StagedUpdate, String>>,
}

/// What a finished download does.
#[derive(Clone, Copy, PartialEq)]
enum Then {
    /// Waits for the listener.
    Ask,
    /// Installs itself unless music started meanwhile.
    WhenIdle,
    /// Installs itself: the listener asked for it.
    Install,
}

/// What the app has to do after a tick.
pub enum Tick {
    Nothing,
    Say(Icon, &'static str),
    /// The new version is starting: close this one.
    Restart,
}

pub struct Updater {
    check_rx: Option<Receiver<Result<Option<UpdateRelease>, String>>>,
    manual: bool,
    offer: Option<UpdateRelease>,
    /// Whether the sheet is on screen. An offer outlives it as a button.
    sheet: bool,
    transfer: Option<Transfer>,
    then: Then,
    ready: Option<StagedUpdate>,
    failed: Option<String>,
    status: String,
    opened: f64,
    closing_at: Option<f64>,
    restarting: bool,
    since: Instant,
    /// The app has just opened: a new version may install itself.
    startup: bool,
    /// Whether the version found may still install itself: it was not tried
    /// before, nor put off by the listener.
    alone: bool,
    tries: u8,
    /// GitHub did not answer the last time.
    unreachable: bool,
    next: Instant,
}

impl Default for Updater {
    fn default() -> Self {
        Self {
            check_rx: None,
            manual: false,
            offer: None,
            sheet: false,
            transfer: None,
            then: Then::Ask,
            ready: None,
            failed: None,
            status: String::new(),
            opened: 0.,
            closing_at: None,
            restarting: false,
            since: Instant::now(),
            startup: true,
            alone: false,
            tries: 0,
            unreachable: false,
            next: Instant::now(),
        }
    }
}

/// The version that last installed itself. One that did not take hold is not
/// tried again without asking, so a bad release cannot restart the app forever.
fn tried_path() -> PathBuf {
    user_data::data_dir().join("last-auto-update")
}

impl Drop for Updater {
    fn drop(&mut self) {
        if let Some(t) = &self.transfer {
            t.progress.cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl Updater {
    pub fn check(&mut self, manual: bool) {
        if cfg!(test) || self.check_rx.is_some() || self.transfer.is_some() || self.ready.is_some()
        {
            return;
        }
        self.failed = None;
        self.status = tr("Checking for updates…").into();
        self.manual = manual;
        self.next = Instant::now() + EVERY;
        let (tx, rx) = mpsc::channel();
        self.check_rx = Some(rx);
        std::thread::spawn(move || {
            prune_previous();
            let _ = tx.send(fetch_latest());
        });
    }

    /// The version waiting to be installed.
    pub fn offered(&self) -> Option<&str> {
        self.offer.as_ref().map(|r| r.version.as_str())
    }

    /// Shows the sheet for the version found.
    pub fn open(&mut self, now: f64) {
        if self.offer.is_some() && (!self.sheet || self.closing_at.is_some()) {
            self.sheet = true;
            self.opened = now;
            self.closing_at = None;
        }
    }

    pub fn visible(&self) -> bool {
        self.sheet && self.closing_at.is_none()
    }

    /// Moves checks and downloads along, also while the window is hidden:
    /// `now` is the clock of a visible one. `idle` means nobody is listening.
    pub fn tick(&mut self, now: Option<f64>, idle: bool, automatic: bool) -> Tick {
        if self.restarting {
            return Tick::Nothing;
        }
        // Windows opens the app before the network is up.
        let grace = if now.is_some() { 60 } else { 600 };
        self.startup &= self.since.elapsed() < Duration::from_secs(grace);
        let mut tick = Tick::Nothing;
        let checked = self.check_rx.as_ref().and_then(|rx| match rx.try_recv() {
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(tr("update check stopped").to_string())),
            Ok(result) => Some(result),
        });
        if let Some(result) = checked {
            self.check_rx = None;
            self.unreachable = result.is_err();
            match result {
                Ok(Some(release)) => {
                    let known = self.offer.as_ref().is_some_and(|r| r.version == release.version);
                    if !known {
                        self.alone = fs::read_to_string(tried_path())
                            .map_or(true, |v| v != release.version);
                    }
                    self.found(release, now, idle && automatic && self.alone);
                }
                Ok(None) => {
                    self.startup = false;
                    if !self.sheet {
                        self.offer = None;
                    }
                    self.status = tr("Fly Wave is up to date").into();
                    if self.manual {
                        tick = Tick::Say(Icon::Check, tr("Fly Wave is up to date"));
                    }
                }
                Err(_) => {
                    let wait = if self.startup { 15 } else { 300 };
                    self.next = Instant::now() + Duration::from_secs(wait);
                    self.status = tr("Couldn’t check for updates").into();
                    if self.manual {
                        tick = Tick::Say(Icon::Warning, tr("Couldn’t check for updates"));
                    }
                }
            }
        }
        let fetched = self.transfer.as_ref().and_then(|t| match t.rx.try_recv() {
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(tr("update download stopped").to_string())),
            Ok(result) => Some(result),
        });
        if let Some(result) = fetched {
            self.transfer = None;
            match result {
                Ok(staged) => {
                    self.ready = Some(staged);
                    self.failed = None;
                    self.status = tr("Update ready to install").into();
                    let then = std::mem::replace(&mut self.then, Then::Ask);
                    // Not in front of somebody who opened the window meanwhile.
                    let unseen = now.is_none() || self.sheet;
                    if then == Then::Install || (then == Then::WhenIdle && idle && automatic && unseen) {
                        if then == Then::WhenIdle {
                            if let Some(r) = &self.offer {
                                let _ = fs::write(tried_path(), &r.version);
                            }
                        }
                        if self.install(now.is_none()) {
                            return Tick::Restart;
                        }
                    }
                }
                Err(e) => {
                    self.then = Then::Ask;
                    self.failed = Some(e);
                    self.status = tr("Couldn’t download the update").into();
                }
            }
        }
        // In the tray and without music nobody notices the change.
        if now.is_none() && idle && automatic && self.alone && !self.sheet {
            if self.ready.is_some() {
                if let Some(r) = &self.offer {
                    let _ = fs::write(tried_path(), &r.version);
                }
                self.alone = false;
                if self.install(true) {
                    return Tick::Restart;
                }
            } else if let Some(release) = self.offer.clone().filter(|_| self.failed.is_none()) {
                self.download_alone(release);
            }
        }
        if !self.sheet && Instant::now() >= self.next {
            self.check(false);
        }
        tick
    }

    /// Pretends that GitHub does not answer, for screenshots.
    #[cfg(test)]
    pub fn pretend_unreachable(&mut self) {
        self.unreachable = true;
        self.status = tr("Couldn’t check for updates").into();
    }

    /// Pretends that a version was found, for screenshots.
    #[cfg(test)]
    pub fn pretend(&mut self, version: &str) {
        self.startup = false;
        self.offer = Some(UpdateRelease {
            version: version.into(),
            asset: asset_name(version),
            url: String::new(),
            size: 27_500_000,
            signature: String::new(),
        });
    }

    fn found(&mut self, release: UpdateRelease, now: Option<f64>, may_install: bool) {
        self.status = tf(
            "Update available: Fly Wave {version}",
            &[("version", &release.version)],
        );
        let alone = std::mem::take(&mut self.startup) && !self.manual && may_install;
        self.failed = None;
        self.offer = Some(release.clone());
        if alone {
            self.download_alone(release);
        }
        if let Some(now) = now {
            if self.manual || alone {
                self.open(now);
            }
        }
    }

    fn download_alone(&mut self, release: UpdateRelease) {
        if self.tries < TRIES && self.transfer.is_none() {
            self.tries += 1;
            self.start_download(release, Then::WhenIdle);
        }
    }

    fn install(&mut self, tray: bool) -> bool {
        let Some(mut staged) = self.ready.take() else {
            return false;
        };
        match staged.install(tray) {
            Ok(()) => self.restarting = true,
            Err(e) => {
                self.failed = Some(e);
                self.status = tr("Couldn’t install the update").into();
            }
        }
        self.restarting
    }

    pub fn checking(&self) -> bool {
        self.check_rx.is_some()
    }

    /// Whether the listener needs another way to the new version.
    pub fn unreachable(&self) -> bool {
        (self.unreachable || self.failed.is_some()) && !self.checking()
    }

    pub fn restarting(&self) -> bool {
        self.restarting
    }

    pub fn summary(&self) -> String {
        if self.checking() {
            return tr("Checking for updates…").into();
        }
        if let Some(t) = &self.transfer {
            let total = self.offer.as_ref().map_or(1, |r| r.size.max(1));
            let pct = (t.progress.bytes.load(Ordering::Relaxed) as f32 / total as f32 * 100.)
                .clamp(0., 100.);
            return tf(
                "Downloading update… {pct}%",
                &[("pct", &format!("{pct:.0}"))],
            );
        }
        if self.ready.is_some() {
            return tr("Update ready to install").into();
        }
        if self.failed.is_some() {
            return tr("Couldn’t update. Try again.").into();
        }
        if let Some(r) = &self.offer {
            return tf(
                "Update available: Fly Wave {version}",
                &[("version", &r.version)],
            );
        }
        if self.status.is_empty() {
            tr("Updates arrive through GitHub Releases").into()
        } else {
            self.status.clone()
        }
    }

    pub fn dismiss(&mut self, now: f64) {
        if !self.visible() {
            return;
        }
        if let Some(t) = self.transfer.take() {
            t.progress.cancel.store(true, Ordering::Relaxed);
        }
        self.then = Then::Ask;
        self.alone = false;
        self.failed = None;
        self.closing_at = Some(now);
    }

    fn start_download(&mut self, release: UpdateRelease, then: Then) {
        if self.transfer.is_some() || self.ready.is_some() {
            return;
        }
        self.failed = None;
        self.then = then;
        let progress = Arc::new(DownloadProgress {
            bytes: AtomicU64::new(0),
            paused: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
        });
        let (tx, rx) = mpsc::channel();
        let p = progress.clone();
        let r = release.clone();
        std::thread::spawn(move || {
            let _ = tx.send(download_update(&r, &p));
        });
        self.transfer = Some(Transfer { progress, rx });
    }

    pub fn show(&mut self, ctx: &mut Context, reduce: bool) -> bool {
        let now = ctx.time;
        if self.offer.is_none() || !self.sheet {
            return false;
        }
        if self.transfer.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        let open = self.closing_at.is_none();
        let t = if reduce {
            if open {
                1.
            } else {
                0.
            }
        } else if let Some(start) = self.closing_at {
            (1. - stage::phase(now, start, 0.20)).clamp(0., 1.)
        } else {
            stage::phase(now, self.opened, 0.24)
        };
        if !open && t <= 0.001 {
            self.sheet = false;
            self.closing_at = None;
            return false;
        }
        if t < 1. {
            ctx.request_repaint();
        }
        let release = self.offer.clone().unwrap();
        let screen = ctx.screen;
        let area = Rect::from_center_size(screen.center(), vec2(446., 274.));
        let layer = ctx.layer(Id::new("update-modal-scrim"), Order::Modal);
        ctx.interact(
            Id::new("update-modal-block"),
            screen,
            screen,
            layer,
            Sense::Click,
        );
        {
            let mut p = ctx.painter(layer, screen);
            if !reduce && t > 0.01 {
                p.blur(screen, 0., 16. * t);
            }
            p.fill(screen, 0., Color::black(0.48 * t));
        }
        let panel_rect = area.scale_from_center(1. - 0.05 * (1. - t), 1. - 0.05 * (1. - t));
        let mut clicked_primary = false;
        let mut clicked_secondary = false;
        let downloading = self.transfer.is_some();
        let ready = self.ready.is_some();
        let failed = self.failed.is_some();
        let fraction = self
            .offer
            .as_ref()
            .map(|r| {
                self.transfer.as_ref().map_or(0., |t| {
                    (t.progress.bytes.load(Ordering::Relaxed) as f32 / r.size.max(1) as f32)
                        .clamp(0., 1.)
                })
            })
            .unwrap_or(0.);
        let paused = self
            .transfer
            .as_ref()
            .is_some_and(|t| t.progress.paused.load(Ordering::Relaxed));
        Panel::new(("update-modal", self.opened.to_bits()), panel_rect)
            .presence(t)
            .order(Order::Popup)
            .padding(0.)
            .corner(wing(30.))
            .show(ctx, |ui| {
                ui.opacity = t;
                let full = ui.available();
                ui.painter().gradient(
                    full,
                    wing(30.),
                    if css::dark() { petrol() } else { Color::hex(0x183b47) }.fade(0.76),
                    if css::dark() { petrol() } else { INK }.fade(0.86),
                    vec2(0.16, 1.),
                );
                ui.painter().stroke(full, wing(30.), 1., Color::white(0.17));
                center(
                    ui,
                    sub(full, 16., 24., full.width() - 32., 40.),
                    tr("Update Available"),
                    27.,
                    Weight::Bold,
                    WHITE,
                );
                let detail = if downloading {
                    format!(
                        "{}  ·  {:.0}%",
                        if paused {
                            tr("Paused")
                        } else {
                            tr("Downloading update")
                        },
                        fraction * 100.
                    )
                } else if ready {
                    tf(
                        "Fly Wave {version}  ·  Download complete",
                        &[("version", &release.version)],
                    )
                } else if failed {
                    tr("Couldn’t download the update").to_string()
                } else {
                    tf(
                        "Fly Wave {version}  ·  {size} MB",
                        &[
                            ("version", &release.version),
                            ("size", &format!("{:.1}", release.size as f64 / 1_000_000.)),
                        ],
                    )
                };
                center(
                    ui,
                    sub(full, 16., 66., full.width() - 32., 24.),
                    &detail,
                    14.5,
                    Weight::Medium,
                    Color::white(0.64),
                );
                let primary_label = if downloading {
                    if paused {
                        tr("Resume")
                    } else {
                        tr("Pause")
                    }
                } else if ready {
                    tr("Update & Restart")
                } else if failed {
                    tr("Try Again")
                } else {
                    tr("Update Now")
                };
                clicked_primary = update_primary(
                    ui,
                    sub(full, 26., 112., full.width() - 52., 58.),
                    primary_label,
                    downloading,
                    fraction,
                    paused,
                );
                let secondary = if downloading {
                    tr("Cancel")
                } else if ready {
                    tr("Not Now")
                } else {
                    tr("Not Now")
                };
                clicked_secondary =
                    update_secondary(ui, sub(full, 26., 188., full.width() - 52., 52.), secondary);
            });
        if clicked_primary && open {
            if let Some(t) = &self.transfer {
                let now_paused = !t.progress.paused.load(Ordering::Relaxed);
                t.progress.paused.store(now_paused, Ordering::Relaxed);
            } else if self.ready.is_some() {
                if self.install(false) {
                    ctx.host_commands
                        .push(rust_glass::context::HostCommand::Close);
                }
            } else if let Some(release) = self.offer.clone() {
                self.start_download(release, Then::Install);
            }
            ctx.request_repaint();
        }
        if clicked_secondary && open {
            self.dismiss(now);
            ctx.request_repaint();
        }
        true
    }
}

pub(super) fn update_primary(
    ui: &mut Ui,
    slot: Rect,
    label: &str,
    downloading: bool,
    progress: f32,
    paused: bool,
) -> bool {
    let id = ui.make_id("update-primary");
    let t = ui
        .ctx
        .animate_bool(id.with("collapse"), downloading, Tuning::new(0.32, 1.0))
        .clamp(0., 1.);
    let r = Rect::from_center_size(
        slot.center(),
        vec2(slot.width() + (58. - slot.width()) * t, 58. - 4. * t),
    );
    let response = ui.interact(id, r, Sense::Click);
    ui.ctx.focusable(id);
    if let Some(n) = ui.access(id, Role::Button, r) {
        n.label(label);
    }
    if response.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
    }
    let hover = ui
        .ctx
        .animate_bool(id.with("hover"), response.hovered, Tuning::SNAP);
    let press = ui
        .ctx
        .animate_bool(id.with("down"), response.held, Tuning::PRESS);
    let f = ui
        .ctx
        .animate(id.with("progress"), progress, Tuning::new(0.18, 1.0))
        .clamp(0., 1.);
    let a = slot.center();
    let angle = if ui.ctx.theme.reduce_motion {
        0.
    } else {
        ui.ctx.time as f32 * 5.
    };
    if downloading && !paused && progress == 0. && !ui.ctx.theme.reduce_motion {
        ui.ctx.request_repaint();
    }
    let body = r.shrink(press * 1.5);
    let theme = css::active();
    let op = theme.button_opacity.unwrap_or(1.0);
    let fg = theme.button_active_color.unwrap_or(INK).fade(op);
    {
        let mut p = ui.painter();
        if t < 0.98 {
            let default_base = ACCENT.lerp(sky(), hover * 0.6);
            let default_bottom = default_base;
            let base = theme
                .button_active_bg
                .map(|c| c.lerp(Color::white(c.a), hover * 0.14))
                .unwrap_or(default_base)
                .fade(op);
            let bottom = theme
                .button_active_bg_bottom
                .or(theme.button_active_bg)
                .map(|c| c.lerp(Color::white(c.a), hover * 0.14))
                .unwrap_or(default_bottom)
                .fade(op);
            let shade = Color::black(0.26 * (1. - t) * op);
            let border = theme
                .button_border
                .unwrap_or_else(|| Color::white(0.18 * (1. - t)))
                .fade(op);
            p.shadow(body.translate(vec2(0., 3.)), blade(body), 9., shade);
            p.gradient(body, blade(body), base, bottom, vec2(0.15, 1.));
            p.stroke(body, blade(body), 1., border);
        }
        if t > 0.01 {
            let c = Color::white(t);
            let track = Color::white(0.20 * t);
            p.arc(a, 18., 3.4, 0., std::f32::consts::TAU, track, track);
            if downloading && progress == 0. && !paused {
                p.arc(a, 18., 3.4, angle, 1.5, Color::TRANSPARENT, c);
            } else {
                p.arc(
                    a,
                    18.,
                    3.4,
                    -std::f32::consts::FRAC_PI_2,
                    f * std::f32::consts::TAU,
                    c,
                    c,
                );
                let icon = if paused { Icon::Play } else { Icon::Pause };
                p.icon(a, 16., icon, c);
            }
        }
    }
    if t < 0.6 {
        let alpha = ((0.6 - t) / 0.6).clamp(0., 1.);
        center(ui, body, label, 18., Weight::Bold, fg.fade(alpha));
    }
    ui.focus_ring(id, r, blade(r));
    response.clicked()
}

pub(super) fn update_secondary(ui: &mut Ui, slot: Rect, label: &str) -> bool {
    let id = ui.make_id("update-secondary");
    let response = ui.interact(id, slot, Sense::Click);
    ui.ctx.focusable(id);
    if let Some(n) = ui.access(id, Role::Button, slot) {
        n.label(label);
    }
    if response.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
    }
    let hover = ui
        .ctx
        .animate_bool(id.with("hover"), response.hovered, Tuning::SNAP);
    let press = ui
        .ctx
        .animate_bool(id.with("down"), response.held, Tuning::PRESS);
    let body = slot.shrink(press * 1.5);
    let theme = css::active();
    let op = theme.button_opacity.unwrap_or(1.0);
    let base_top = theme
        .button_bg
        .unwrap_or_else(|| sky().fade(0.12 + 0.08 * hover));
    let base_bottom = theme
        .button_bg_bottom
        .or(theme.button_bg)
        .unwrap_or_else(|| sky().fade(0.12 + 0.08 * hover));
    let (top, bottom) = if let Some(hov) = theme.button_hover_bg {
        (base_top.lerp(hov, hover), base_bottom.lerp(hov, hover))
    } else {
        (base_top, base_bottom)
    };
    let border = theme
        .button_border
        .unwrap_or_else(|| Color::white(0.10 + 0.08 * hover))
        .fade(op);
    let fg = theme
        .button_color
        .unwrap_or_else(|| Color::WHITE.fade(0.94))
        .fade(op);
    let mut p = ui.painter();
    p.gradient(
        body,
        blade(body),
        top.fade(op),
        bottom.fade(op),
        vec2(0.15, 1.),
    );
    p.stroke(body, blade(body), 1., border);
    drop(p);
    center(ui, body, label, 17., Weight::Bold, fg);
    ui.focus_ring(id, slot, blade(slot));
    response.clicked()
}

// Keep the short in-app list available offline, including for manual upgrades.
pub const NEW: &str = "## What’s new";
/// Ideas for later versions, in the same list.
pub const NEXT: &str = "## Coming next";
pub fn highlights(part: &'static str) -> impl Iterator<Item = &'static str> {
    include_str!("../../../RELEASE_NOTES.md")
        .lines()
        .skip_while(move |line| *line != part)
        .skip(1)
        .take_while(|line| !line.starts_with('#'))
        .filter_map(|line| line.strip_prefix("- "))
        .filter(|line| cfg!(windows) || !line.starts_with("Windows:"))
}

const NEWS_WIDTH: f32 = 580.;
const NEWS_BUTTON: f32 = 58.;
/// What `welcome_panel` leaves around its content.
const PADDING: f32 = 29.;

fn news_style() -> TextStyle {
    TextStyle::new(15.).weight(Weight::Medium).wrap(NEWS_WIDTH - 2. * PADDING - 62.)
}

/// Where the points begin, below the title and the tabs.
const NEWS_TOP: f32 = 148.;
const NEWS_GAP: f32 = 6.;

/// Top and height of each point, below the title, and the height of the window
/// around them. In a low window the last points are left out.
fn news_rows(texts: &[f32], room: f32) -> (Vec<(f32, f32)>, f32) {
    let size = |below: f32| below + 14. + NEWS_BUTTON + 2. * PADDING;
    let (mut rows, mut below) = (Vec::new(), NEWS_TOP);
    for height in texts.iter().map(|h| h.max(28.)) {
        if !rows.is_empty() && size(below + height) > room {
            break;
        }
        rows.push((below, height));
        below += height + NEWS_GAP;
    }
    (rows, size(below - NEWS_GAP))
}

fn pending_news(dir: &Path, current: &str) -> bool {
    let path = dir.join("last-version");
    match fs::read_to_string(&path) {
        Ok(old) => version_newer(current, &old),
        // Versions through 0.1.2 saved preferences but no version marker.
        Err(_) if dir.join("interface.json").is_file() || dir.join("prefs.json").is_file() => true,
        Err(_) => {
            remember_version(dir, current);
            false
        }
    }
}

fn remember_version(dir: &Path, current: &str) {
    let tmp = dir.join(format!("last-version.{}.tmp", unique_suffix()));
    if fs::create_dir_all(dir)
        .and_then(|_| fs::write(&tmp, current))
        .and_then(|_| fs::rename(&tmp, dir.join("last-version")))
        .is_err()
    {
        let _ = fs::remove_file(tmp);
    }
}

#[derive(Default)]
pub(super) struct News {
    opened: Option<f64>,
    closing: Option<f64>,
    pending: Option<PathBuf>,
    /// What is new, or what comes next.
    tab: usize,
    #[cfg(test)]
    tabs_y: f32,
}

impl News {
    pub fn startup() -> Option<Self> {
        if cfg!(test) {
            return None;
        }
        let dir = user_data::data_dir();
        pending_news(&dir, CURRENT_VERSION).then_some(Self {
            pending: Some(dir),
            ..Self::default()
        })
    }

    pub fn visible(&self) -> bool {
        self.opened.is_some()
    }

    pub fn show(&mut self, ctx: &mut Context) -> bool {
        let now = ctx.time;
        let open = *self.opened.get_or_insert(now);
        let t = if ctx.theme.reduce_motion {
            if self.closing.is_some() {
                return true;
            }
            1.
        } else if let Some(start) = self.closing {
            1. - stage::phase(now, start, 0.18)
        } else {
            stage::phase(now, open, 0.36)
        };
        if self.closing.is_some() && t <= 0.001 {
            return true;
        }
        if t < 1. || self.closing.is_some() {
            ctx.request_repaint();
        }
        let screen = ctx.screen;
        let layer = ctx.layer(Id::new("news-scrim"), Order::Modal);
        let top = if cfg!(windows) { 36. } else { 0. };
        let body = sub(screen, 0., top, screen.width(), screen.height() - top);
        ctx.interact(Id::new("news-block"), body, screen, layer, Sense::Click);
        let blur = !ctx.theme.reduce_motion && ctx.quality != Quality::Low;
        let mut p = ctx.painter(layer, screen);
        if blur && t > 0.01 {
            p.blur(body, 0., 6. * t);
        }
        p.fill(body, 0., Color::black(0.42 * t));
        drop(p);
        let mut done = ctx.input.take_key(Key::Escape)
            || ctx.input.take_key(Key::Enter)
            || ctx.input.take_key(Key::Space);
        // The arrows turn the pages without having to reach the tabs first.
        if ctx.input.take_key(Key::Right) {
            self.tab = 1;
        }
        if ctx.input.take_key(Key::Left) {
            self.tab = 0;
        }
        let style = news_style();
        let ideas = tr("These are ideas without a date. They can change.");
        let pages: [Vec<&str>; 2] =
            [highlights(NEW).collect(), highlights(NEXT).chain([ideas]).collect()];
        let layouts = pages.each_ref().map(|lines| {
            let heights: Vec<f32> =
                lines.iter().map(|line| ctx.text.layout(line, &style).size.y).collect();
            let (rows, tall) = news_rows(&heights, body.height() - 8.);
            (heights, rows, tall)
        });
        // As tall as the longer page, so that the button stays in its place.
        let tall = layouts[0].2.max(layouts[1].2);
        welcome_panel("updated", screen, vec2(NEWS_WIDTH, tall), t, top * 0.5)
            .order(Order::Popup)
            .show(ctx, |ui| {
                let a = ui.available();
                // A little higher than in other windows, to leave room for the tabs.
                ui.in_rect("news-header", sub(a, 0., -8., a.width(), 104.), |ui| {
                    welcome_header(ui, tr("Fly Wave updated"), "", t, false);
                });
                let new = tf("What’s new in {version}", &[("version", CURRENT_VERSION)]);
                let tabs = sub(a, (a.width() - 400.) * 0.5, 104., 400., 34.);
                #[cfg(test)]
                {
                    self.tabs_y = tabs.center().y;
                }
                ui.in_rect("news-tabs", tabs, |ui| {
                    ui.add(segments(&mut self.tab, &[&new, tr("Coming next")]).width(400.))
                });
                let next = self.tab == 1;
                let lines = &pages[self.tab.min(1)];
                let (heights, rows, _) = &layouts[self.tab.min(1)];
                let width = a.width() - 62.;
                for (i, (line, &(y, height))) in lines.iter().zip(rows).enumerate() {
                    let aside = next && i + 1 == lines.len();
                    if !aside {
                        let (icon, color) =
                            if next { (Icon::Clock, sky()) } else { (Icon::Check, ACCENT) };
                        ui.painter().icon(sub(a, 22., y, 24., height).center(), 17., icon, color);
                    }
                    let top = y + (height - heights[i]) * 0.5;
                    let color = if aside { muted_color() } else { text_color() };
                    ui.in_rect(("news", self.tab, i), sub(a, 56., top, width, heights[i] + 2.), |ui| {
                        ui.styled_text(line, style, color);
                    });
                }
                done |= update_primary(
                    ui,
                    sub(a, 0., a.height() - NEWS_BUTTON, a.width(), NEWS_BUTTON),
                    tr("OK"),
                    false,
                    0.,
                    false,
                );
            });
        if t >= 0.95 || done {
            if let Some(dir) = self.pending.take() {
                remember_version(&dir, CURRENT_VERSION);
            }
        }
        if done {
            self.closing.get_or_insert(now);
            ctx.request_repaint();
        }
        false
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[test]
    fn what_an_update_leaves_behind_goes() {
        let dir = std::env::temp_dir().join(format!("flywave-prune-{}", unique_suffix()));
        fs::create_dir_all(&dir).unwrap();
        let left = |downloads| {
            let all = ["FlyWave.exe", "FlyWave.exe.1.previous", "FlyWave.exe.2.update", "Other.exe.3.update"];
            all.iter().for_each(|n| fs::write(dir.join(n), b"").unwrap());
            prune_beside(&dir, "FlyWave.exe", downloads);
            all.into_iter().filter(|n| dir.join(n).exists()).collect::<Vec<_>>()
        };
        assert_eq!(left(true), ["FlyWave.exe", "Other.exe.3.update"]);
        // One that was just downloaded waits for the listener.
        assert_eq!(left(false), ["FlyWave.exe", "FlyWave.exe.2.update", "Other.exe.3.update"]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn news_once_after_upgrade_only() {
        let dir = std::env::temp_dir().join(format!("flywave-news-{}", unique_suffix()));
        assert!(!pending_news(&dir, "0.1.2"));
        assert!(pending_news(&dir, "0.1.3"));
        assert_eq!(
            fs::read_to_string(dir.join("last-version")).unwrap(),
            "0.1.2"
        );
        remember_version(&dir, "0.1.3");
        assert!(!pending_news(&dir, "0.1.3"));
        assert!(!pending_news(&dir, "0.1.2"));
        assert!(!pending_news(&dir, "0.1.3"));
        fs::remove_file(dir.join("last-version")).unwrap();
        fs::write(dir.join("interface.json"), "{}").unwrap();
        assert!(pending_news(&dir, CURRENT_VERSION));
        remember_version(&dir, CURRENT_VERSION);
        assert!(!pending_news(&dir, CURRENT_VERSION));
        fs::remove_dir_all(dir).unwrap();
        assert!(include_str!("../../../RELEASE_NOTES.md")
            .starts_with(&format!("# Fly Wave {CURRENT_VERSION}")));
        assert!((1..=5).contains(&highlights(NEW).count()));
        assert!((1..=5).contains(&highlights(NEXT).count()));
    }

    #[test]
    fn news_fits_between_title_and_button() {
        let (rows, tall) = news_rows(&[20.; 3], 900.);
        assert_eq!(rows, [(148., 28.), (182., 28.), (216., 28.)]);
        assert_eq!(tall, 244. + 14. + NEWS_BUTTON + 2. * PADDING);
        // A low window keeps the first points, and always one.
        let (rows, tall) = news_rows(&[40.; 5], 450.);
        assert!(rows.len() == 3 && tall <= 450.);
        assert_eq!(news_rows(&[40.; 5], 0.).0.len(), 1);
        // All of these notes are there in the smallest window the app has.
        let mut ctx = Context::new();
        let two_lines = ctx.text.layout("A\nA", &news_style()).size.y;
        for (part, after) in [(NEW, None), (NEXT, Some("A"))] {
            let heights: Vec<f32> = highlights(part)
                .chain(after)
                .map(|line| ctx.text.layout(line, &news_style()).size.y)
                .collect();
            assert!(heights.iter().all(|h| *h <= two_lines + 1.), "{part}: {heights:?}");
            let (rows, _) = news_rows(&heights, 540. - 36. - 8.);
            assert_eq!(rows.len(), heights.len(), "{part}: {heights:?}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "draws what is new on a GPU, in FLYWAVE_SETUP_SHOTS"]
    async fn news_screens() {
        use rust_glass::{headless::Headless, input::Event};
        struct Shown(News, ImageId);
        impl App for Shown {
            fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
                background(ctx, self.1, 0x1fa39b);
                self.0.show(ctx);
            }
        }
        let dir = PathBuf::from(std::env::var_os("FLYWAVE_SETUP_SHOTS").expect("folder"));
        i18n::set(i18n::Language::Spanish);
        for (w, h) in [(760, 540), (1340, 844)] {
            let mut host = Headless::new(w, h, 1.).unwrap();
            host.ctx.theme.dark = true;
            css::apply_to_context(&mut host.ctx, ACCENT);
            let mut app = Shown(News::default(), glow(&mut host.ctx));
            for (look, sharp, dark) in
                [("fly", false, false), ("fly-oscuro", false, true), ("recto", true, false), ("recto-oscuro", true, true)]
            {
                Extras { sharp, dark, ..Default::default() }.apply_look(&mut host.ctx);
                for (key, tab, name) in [(Key::Left, 0, "nuevo"), (Key::Right, 1, "viene")] {
                    host.step(&mut app, 0.04, &[Event::Key(key)]);
                    assert_eq!(app.0.tab, tab);
                    host.settle(&mut app, 0.6);
                    image::RgbaImage::from_raw(w, h, host.pixels())
                        .unwrap()
                        .save(dir.join(format!("novedades-{w}-{look}-{name}.png")))
                        .unwrap();
                }
            }
            // The tabs answer to the pointer too, without closing the window.
            let (middle, top) = (w as f32 * 0.5, app.0.tabs_y);
            for (x, tab) in [(middle - 100., 0), (middle + 100., 1)] {
                for e in [Event::PointerMoved(vec2(x, top)), Event::PointerDown, Event::PointerUp] {
                    host.step(&mut app, 0.04, &[e]);
                }
                assert_eq!(app.0.tab, tab);
            }
            assert!(app.0.closing.is_none());
        }
    }

    #[test]
    fn compares_versions() {
        assert!(version_newer("v0.2.0", "0.1.0"));
        assert!(version_newer("0.2.10", "0.2.9"));
        assert!(!version_newer("v0.2.0", "0.2.0"));
        assert!(!version_newer("0.1.9", "0.2.0"));
        assert_eq!(parse_version("v1.2.3-beta"), (1, 2, 3));
    }

    fn release(version: &str) -> UpdateRelease {
        UpdateRelease {
            version: version.into(),
            asset: asset_name(version),
            url: String::new(),
            size: 1,
            signature: String::new(),
        }
    }

    fn staged() -> StagedUpdate {
        StagedUpdate {
            install: StagedInstall::ReplaceExe {
                stage: PathBuf::from("missing.update"),
                target: PathBuf::from("missing-folder/missing.exe"),
                spawn: PathBuf::from("missing.exe"),
                user_desktop: false,
            },
            cleanup: false,
        }
    }

    /// An updater whose check has just found a version.
    pub fn found(manual: bool) -> Updater {
        let (tx, rx) = mpsc::channel();
        tx.send(Ok(Some(release("99.0.0")))).unwrap();
        let mut u = Updater::default();
        u.check_rx = Some(rx);
        u.manual = manual;
        u
    }

    #[test]
    fn while_the_app_is_open_a_version_waits_as_a_button() {
        let mut u = found(false);
        u.startup = false;
        u.tick(Some(1.), true, true);
        assert_eq!(u.offered(), Some("99.0.0"));
        assert!(!u.visible() && u.transfer.is_none());
        u.open(2.);
        assert!(u.visible());
        u.dismiss(3.);
        assert!(!u.visible());
        assert_eq!(u.offered(), Some("99.0.0"));
        // Asking for it shows the sheet at once.
        let mut u = found(true);
        u.tick(Some(1.), true, true);
        assert!(u.visible() && u.transfer.is_none());
    }

    #[test]
    fn at_startup_it_installs_itself_only_when_nobody_listens() {
        for (idle, automatic, alone) in [(true, true, true), (false, true, false), (true, false, false)] {
            let mut u = found(false);
            u.tick(None, idle, automatic);
            assert_eq!(u.transfer.is_some(), alone);
            assert!(!u.visible());
        }
        // Music that starts during the download keeps the app open.
        let mut u = found(false);
        u.tick(None, true, true);
        let (tx, rx) = mpsc::channel();
        u.transfer.as_mut().unwrap().rx = rx;
        tx.send(Ok(staged())).unwrap();
        assert!(matches!(u.tick(None, false, true), Tick::Nothing));
        assert!(u.ready.is_some() && !u.restarting());
    }

    #[test]
    fn in_the_tray_it_installs_itself_once_the_music_stops() {
        let mut u = found(false);
        u.startup = false;
        // Found while somebody looks at the window: a button, nothing else.
        u.tick(Some(1.), true, true);
        assert!(u.offered().is_some() && u.transfer.is_none());
        u.tick(None, false, true);
        assert!(u.transfer.is_none(), "music plays");
        u.tick(None, true, false);
        assert!(u.transfer.is_none(), "the listener updates by hand");
        u.tick(None, true, true);
        assert!(u.transfer.is_some());
        // The window opened during the download: it does not close in their face.
        let (tx, rx) = mpsc::channel();
        u.transfer.as_mut().unwrap().rx = rx;
        tx.send(Ok(staged())).unwrap();
        assert!(matches!(u.tick(Some(2.), true, true), Tick::Nothing));
        assert!(u.ready.is_some() && u.failed.is_none());
        // One put off by the listener waits for them.
        let mut u = found(true);
        u.startup = false;
        u.tick(Some(1.), true, true);
        u.dismiss(2.);
        u.sheet = false;
        u.tick(None, true, true);
        assert!(u.transfer.is_none() && u.offered().is_some());
        // A download that always fails is not repeated all day.
        let mut u = found(false);
        for _ in 0..10 {
            u.startup = false;
            u.failed = None;
            u.transfer = None;
            u.tick(None, true, true);
        }
        assert_eq!(u.tries, TRIES);
    }

    /// Answers like GitHub, or as it does to an address that asked too much.
    fn github(page: bool, api: bool) -> (String, std::sync::mpsc::Receiver<String>) {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        let (tx, rx) = mpsc::channel();
        let here = base.clone();
        std::thread::spawn(move || {
            for stream in server.incoming() {
                let mut stream = stream.unwrap();
                let mut asked = [0; 2048];
                let n = stream.read(&mut asked).unwrap_or(0);
                let line = String::from_utf8_lossy(&asked[..n]).lines().next().unwrap_or("").to_owned();
                let asset = asset_name("9.1.0");
                let answer = |status: &str, more: &str, body: &str| {
                    format!("HTTP/1.1 {status}\r\n{more}Connection: close\r\n\r\n{body}")
                };
                let path = line.split(' ').nth(1).unwrap_or("").to_owned();
                let reply = match path.as_str() {
                    "/page/latest" if page => {
                        answer("302 Found", &format!("Location: {here}/releases/tag/v9.1.0\r\n"), "")
                    }
                    "/api" if api => answer("200 OK", "", &format!(
                        r#"{{"tag_name":"v9.1.0","assets":[{{"name":"{asset}","browser_download_url":"{here}/x","size":7}},{{"name":"{asset}.sig","browser_download_url":"{here}/sig","size":3}}]}}"#
                    )),
                    "/sig" => answer("200 OK", "", "abc"),
                    p if p.ends_with(".sig") => answer("200 OK", "Content-Length: 3\r\n", "abc"),
                    p if p.starts_with("/page/download/v9.1.0/") => answer("200 OK", "Content-Length: 5\r\n", ""),
                    _ => answer("403 Forbidden", "", r#"{"message":"API rate limit exceeded"}"#),
                };
                let _ = stream.write_all(reply.as_bytes());
                let _ = tx.send(path);
            }
        });
        (base, rx)
    }

    #[test]
    fn a_new_version_is_found_when_one_of_the_two_ways_is_closed() {
        for (page, api, size) in [(true, true, 5), (true, false, 5), (false, true, 7)] {
            let (base, _) = github(page, api);
            let found = fetch_newer(&format!("{base}/page"), &format!("{base}/api"), "9.0.9")
                .unwrap_or_else(|e| panic!("page {page}, api {api}: {e}"))
                .expect("a version");
            assert_eq!((found.version.as_str(), found.size), ("9.1.0", size));
            assert_eq!(found.signature, "abc");
        }
        let (base, asked) = github(true, true);
        let same = fetch_newer(&format!("{base}/page"), &format!("{base}/api"), "9.1.0").unwrap();
        assert!(same.is_none());
        assert!(asked.try_iter().all(|path| path != "/api"), "it spends what GitHub counts");
        let (base, _) = github(false, false);
        assert!(fetch_newer(&format!("{base}/page"), &format!("{base}/api"), "9.0.9").is_err());
    }

    #[test]
    fn only_the_address_of_a_release_names_a_version() {
        assert_eq!(tagged("https://github.com/NotKyx/fly-wave/releases/tag/v0.4.0"), Some("0.4.0"));
        for odd in ["https://github.com/login", "x/releases/tag/0.4.0", "x/releases/tag/v0.4", "x/releases/tag/v1.0.0/../../x", "x/releases/tag/v01.0.0"] {
            assert_eq!(tagged(odd), None, "{odd}");
        }
    }

    #[test]
    #[ignore = "asks GitHub which version is the newest; uses no account"]
    fn github_names_the_same_version_both_ways() {
        let page = from_page(RELEASES_PAGE, "0.0.1").unwrap().unwrap();
        let api = from_api(RELEASES_API, "0.0.1").unwrap().unwrap();
        eprintln!("{} {} bytes", page.version, page.size);
        assert_eq!((page.version, page.url, page.size), (api.version, api.url, api.size));
        assert_eq!(page.signature, api.signature);
    }

    #[test]
    fn a_failed_install_keeps_the_app_open() {
        let mut u = Updater::default();
        u.offer = Some(release("99.0.0"));
        u.ready = Some(staged());
        assert!(!u.install(true));
        assert!(u.failed.is_some() && !u.restarting());
    }

    #[test]
    fn asset_name_has_release_version() {
        let n = asset_name("0.2.0");
        assert!(n.contains("0.2.0"));
    }
}

//! Links of Spotify that Windows gives to Fly Wave. It is one more choice in
//! the list that Windows shows, and takes them from no other program. A link
//! only opens a page: nothing plays or changes because of it.
use super::*;

/// Longer than any link of Spotify.
const LONGEST: usize = 600;

/// The page behind `spotify:playlist:…`, `spotify://playlist/…?si=…` and what
/// the web gives when its button opens the app.
pub fn page(link: &str) -> Option<Route> {
    let link = link.trim();
    let rest = link.get(..8).filter(|s| s.eq_ignore_ascii_case("spotify:")).map(|_| &link[8..])?;
    if link.len() > LONGEST {
        return None;
    }
    if rest.starts_with("https://open.spotify.com/") {
        return Route::link(rest);
    }
    let path = rest.split(['?', '#']).next()?;
    let parts: Vec<&str> = path.split([':', '/']).filter(|p| !p.is_empty()).collect();
    let after = |name: &str| parts.iter().position(|p| *p == name).and_then(|i| parts.get(i + 1));
    if let Some(id) = after("taste-match") {
        return Route::link(&format!("https://open.spotify.com/blend/taste-match/{id}"));
    }
    // Old links name the owner of a playlist before it.
    let (kind, id) = match (parts.as_slice(), after("playlist")) {
        (["user", ..], Some(id)) => ("playlist", *id),
        ([kind, id, ..], _) => (*kind, *id),
        _ => return None,
    };
    Route::link(&format!("spotify:{kind}:{id}"))
}

/// The link that this copy was opened with.
pub fn given() -> Option<String> {
    std::env::args().nth(1).filter(|a| page(a).is_some())
}

static WAITING: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Keeps it until the app can show it, also while signing in.
pub fn arrived(link: String) {
    if page(&link).is_some() {
        *WAITING.lock().unwrap_or_else(|e| e.into_inner()) = Some(link);
    }
}
pub fn next() -> Option<Route> {
    page(&WAITING.lock().unwrap_or_else(|e| e.into_inner()).take()?)
}

#[cfg(windows)]
pub use imp::{give, receive, register, unregister};

#[cfg(windows)]
mod imp {
    use super::LONGEST;
    use std::{io, path::Path};
    use windows::Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        System::DataExchange::COPYDATASTRUCT,
        UI::{
            Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST},
            WindowsAndMessaging::{SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_COPYDATA},
        },
    };
    use windows_registry::CURRENT_USER;

    /// Tells our message from those of other programs.
    const LINK: usize = 0x464c_594c;

    /// Hands a link to the window of the copy that is open. `false` if it did
    /// not take it, as older versions do.
    pub fn give(window: HWND, link: &str) -> bool {
        let data = COPYDATASTRUCT { dwData: LINK, cbData: link.len() as u32, lpData: link.as_ptr() as _ };
        // SAFETY: Windows copies the bytes before this returns.
        unsafe {
            let (data, mut taken) = (LPARAM(&data as *const _ as isize), 0);
            let sent = SendMessageTimeoutW(window, WM_COPYDATA, WPARAM(0), data, SMTO_ABORTIFHUNG, 3000, Some(&mut taken));
            sent.0 != 0 && taken == 1
        }
    }

    /// Takes the link out of a `WM_COPYDATA`. Any program can send one, so it is
    /// read like a link from the web.
    ///
    /// # Safety
    /// `data` has to be the last value of that message, while it is handled.
    pub unsafe fn receive(data: LPARAM) -> bool {
        let Some(data) = (data.0 as *const COPYDATASTRUCT).as_ref() else {
            return false;
        };
        let size = data.cbData as usize;
        if data.dwData != LINK || data.lpData.is_null() || size > LONGEST {
            return false;
        }
        let bytes = std::slice::from_raw_parts(data.lpData as *const u8, size);
        if let Ok(link) = std::str::from_utf8(bytes) {
            super::arrived(link.to_owned());
        }
        true
    }

    const CLASS: &str = r"Software\Classes\FlyWave.Link";
    const ABOUT: &str = r"Software\Fly Labs\Fly Wave\Capabilities";
    const APPS: &str = r"Software\RegisteredApplications";

    fn write(root: &str, exe: &Path) -> io::Result<bool> {
        let at = |key: &str| format!("{root}{key}");
        let command = format!("\"{}\" \"%1\"", exe.display());
        let open = at(CLASS) + r"\shell\open\command";
        let known = CURRENT_USER.open(&open).and_then(|k| k.get_string("")).is_ok_and(|c| c == command);
        if known && CURRENT_USER.open(at(APPS)).and_then(|k| k.get_string("Fly Wave")).is_ok() {
            return Ok(false);
        }
        let class = CURRENT_USER.create(at(CLASS))?;
        class.set_string("", "URL:Spotify link")?;
        class.set_string("URL Protocol", "")?;
        let icon = format!("\"{}\",0", exe.display());
        CURRENT_USER.create(at(CLASS) + r"\DefaultIcon")?.set_string("", &icon)?;
        CURRENT_USER.create(open)?.set_string("", command)?;
        let about = CURRENT_USER.create(at(ABOUT))?;
        about.set_string("ApplicationName", "Fly Wave")?;
        about.set_string("ApplicationDescription", "Fly Wave")?;
        about.set_string("ApplicationIcon", &icon)?;
        CURRENT_USER.create(at(ABOUT) + r"\URLAssociations")?.set_string("spotify", "FlyWave.Link")?;
        CURRENT_USER.create(at(APPS))?.set_string("Fly Wave", at(ABOUT))?;
        Ok(true)
    }

    fn erase(root: &str) {
        let at = |key: &str| format!("{root}{key}");
        if let Ok(key) = CURRENT_USER.options().read().write().open(at(APPS)) {
            let _ = key.remove_value("Fly Wave");
        }
        for key in [CLASS, r"Software\Fly Labs\Fly Wave"] {
            let _ = CURRENT_USER.remove_tree(at(key));
        }
    }

    fn tell_windows() {
        // SAFETY: this event has no data.
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) }
    }

    /// Offers the installed copy for links of Spotify.
    pub fn register(exe: &Path) {
        if write("", exe).unwrap_or(false) {
            tell_windows();
        }
    }
    pub fn unregister() {
        erase("");
        tell_windows();
    }

    #[test]
    fn it_is_offered_once_and_leaves_nothing_behind() {
        let root = format!(r"Software\FlyWave.Test.Links.{}\", std::process::id());
        let exe = Path::new(r"C:\Fly Wave\FlyWave.exe");
        let read = |key: &str, name: &str| CURRENT_USER.open(format!("{root}{key}")).and_then(|k| k.get_string(name));
        assert!(write(&root, exe).unwrap());
        assert_eq!(read(&format!(r"{CLASS}\shell\open\command"), "").unwrap(), r#""C:\Fly Wave\FlyWave.exe" "%1""#);
        assert_eq!(read(&format!(r"{ABOUT}\URLAssociations"), "spotify").unwrap(), "FlyWave.Link");
        assert!(!write(&root, exe).unwrap(), "it is written each time");
        assert!(write(&root, Path::new(r"D:\Other\FlyWave.exe")).unwrap(), "it moved");
        // Another program's entry stays.
        CURRENT_USER.open(format!("{root}{APPS}")).unwrap();
        CURRENT_USER.create(format!("{root}{APPS}")).unwrap().set_string("Other", "x").unwrap();
        erase(&root);
        assert!(read(APPS, "Fly Wave").is_err() && read(CLASS, "").is_err() && read(ABOUT, "ApplicationName").is_err());
        assert_eq!(read(APPS, "Other").unwrap(), "x");
        CURRENT_USER.remove_tree(root.trim_end_matches('\\')).unwrap();
    }

    #[test]
    fn a_message_is_read_only_if_it_is_ours() {
        use windows::{core::w, Win32::UI::{Shell::SetWindowSubclass, WindowsAndMessaging::*}};
        let link = "spotify:track:abc";
        // The second program of this test: it only hands the link over.
        if let Ok(window) = std::env::var("FLYWAVE_TEST_LINK_TO") {
            assert!(give(HWND(window.parse::<isize>().unwrap() as _), link));
            return;
        }
        // SAFETY: a window of this test, on its own thread.
        unsafe {
            let window = CreateWindowExW(
                Default::default(), w!("STATIC"), None, Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None,
            ).unwrap();
            assert!(!give(window, link), "nobody listens yet");
            assert!(SetWindowSubclass(window, Some(crate::taskbar::procedure), 3, 0).as_bool());
            let mut other = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "links::imp::a_message_is_read_only_if_it_is_ours"])
                .env("FLYWAVE_TEST_LINK_TO", (window.0 as isize).to_string())
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap();
            let done = loop {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {}
                if let Some(done) = other.try_wait().unwrap() {
                    break done;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            };
            assert!(done.success());
            let _ = DestroyWindow(window);
        }
        assert_eq!(super::next(), Some(super::Route::item(link)));
        let mut data = COPYDATASTRUCT { dwData: LINK, cbData: link.len() as u32, lpData: link.as_ptr() as _ };
        let read = |d: &COPYDATASTRUCT| unsafe { receive(LPARAM(d as *const _ as isize)) };
        assert!(read(&data));
        assert_eq!(super::next(), Some(super::Route::item(link)));
        data.dwData = 1;
        assert!(!read(&data));
        (data.dwData, data.cbData) = (LINK, LONGEST as u32 + 1);
        assert!(!read(&data) && super::next().is_none());
        assert!(!unsafe { receive(LPARAM(0)) });
    }
}

#[test]
fn a_link_only_opens_a_page() {
    let blend = Some(Route::Blend("ab12".into()));
    for link in [
        "spotify:blend:taste-match:ab12", "spotify://blend/taste-match/ab12?si=x&fallback=getapp",
        "SPOTIFY:blend/taste-match/ab12", "spotify:https://open.spotify.com/blend/taste-match/ab12?si=x",
    ] {
        assert_eq!(page(link), blend, "{link}");
    }
    let list = Some(Route::item("spotify:playlist:p1"));
    for link in ["spotify:playlist:p1", "spotify://playlist/p1", "spotify:playlist:p1:play", "spotify:user:ana:playlist:p1", "spotify:playlist:p1?si=1"] {
        assert_eq!(page(link), list, "{link}");
    }
    assert_eq!(page("spotify:user:ana"), Some(Route::User("spotify:user:ana".into())));
    for link in ["", "spotify:", "spotify:app:x", "https://open.spotify.com/track/a", "--uninstall", "spotify:track:a b", "spotify:track:\" --tray", "ñspotify:x"] {
        assert_eq!(page(link), None, "{link}");
    }
    assert_eq!(page(&format!("spotify:track:{}", "a".repeat(700))), None);
}

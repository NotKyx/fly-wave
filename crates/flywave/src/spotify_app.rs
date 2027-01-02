//! Spotify's own app, while it runs in the background. Parts of it stay there
//! without a window: one that Windows starts at sign-in, the widget of the Xbox
//! Game Bar, and the app itself once its window is closed. They are closed while
//! Fly Wave is open, unless the listener turns that off. What is in use stays:
//! with a window, with sound, or just started.

/// Starts or stops looking. Cheap to call again with the same answer.
pub fn keep_closed(on: bool) {
    #[cfg(windows)]
    imp::keep_closed(on);
    #[cfg(not(windows))]
    let _ = on;
}

#[cfg(windows)]
mod imp {
    use std::{
        collections::HashMap,
        path::Path,
        sync::atomic::{AtomicBool, Ordering},
        time::Duration,
    };
    use windows::{
        core::{BOOL, PWSTR},
        Win32::{
            Foundation::{CloseHandle, FILETIME, HWND, LPARAM},
            Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED},
            Storage::Packaging::Appx::GetPackageFamilyName,
            System::{
                Diagnostics::ToolHelp::{
                    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
                },
                Threading::{
                    GetProcessTimes, OpenProcess, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
                },
            },
            UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible},
        },
    };

    const EVERY: Duration = Duration::from_secs(30);
    /// Once something is there, until the second look.
    const AGAIN: Duration = Duration::from_secs(5);
    /// Time for its window to come, in the 100 nanoseconds of Windows.
    const YOUNG: u64 = 45 * 10_000_000;

    static ON: AtomicBool = AtomicBool::new(false);
    static RUNS: AtomicBool = AtomicBool::new(false);

    pub fn keep_closed(on: bool) {
        ON.store(on, Ordering::SeqCst);
        if !on || RUNS.swap(true, Ordering::SeqCst) {
            return;
        }
        std::thread::spawn(|| {
            let mut before = HashMap::new();
            while ON.load(Ordering::SeqCst) {
                before = look(before, close);
                std::thread::sleep(if before.is_empty() { EVERY } else { AGAIN });
            }
            RUNS.store(false, Ordering::SeqCst);
            // Turned on again in the last moment.
            if ON.load(Ordering::SeqCst) {
                keep_closed(true);
            }
        });
    }

    /// A program of Spotify's app. The one from the store says so to Windows, as
    /// do the parts of Edge that its widget uses, which stay when it is closed.
    /// The other one goes by where it is: names can be anybody's. Soloist is
    /// somewhere else, and is not one.
    fn is_spotify(name: &str, family: Option<&str>, path: Option<&Path>) -> bool {
        if let Some(family) = family {
            return may_be(name) && family.starts_with("SpotifyAB.SpotifyMusic_");
        }
        let path = path.map(|p| p.to_string_lossy().to_lowercase()).unwrap_or_default();
        name.eq_ignore_ascii_case("spotify.exe") && path.ends_with(r"\appdata\roaming\spotify\spotify.exe")
    }

    /// Anything that Spotify opens may count as its own for Windows, so these
    /// are the only ones to look at.
    fn may_be(name: &str) -> bool {
        let name = name.to_lowercase();
        name.starts_with("spotify") || matches!(name.as_str(), "msedgewebview2.exe" | "crashpad_handler.exe")
    }

    /// The app of the store that a process belongs to.
    fn family(pid: u32) -> Option<String> {
        let (mut name, mut size) = ([0u16; 128], 128u32);
        // SAFETY: the handle is closed here, and the size is that of the text.
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let read = GetPackageFamilyName(process, &mut size, Some(PWSTR(name.as_mut_ptr())));
            let _ = CloseHandle(process);
            read.ok().ok()?;
        }
        let end = name.iter().position(|c| *c == 0)?;
        Some(String::from_utf16_lossy(&name[..end]))
    }

    #[derive(Clone, Debug)]
    struct Program {
        pid: u32,
        widget: bool,
        /// When it began and how much it has worked: together they say that it
        /// is the same one, and asleep.
        began: u64,
        worked: u64,
    }

    /// Now, as Windows counts it: from 1601.
    fn clock() -> u64 {
        let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        unix.as_nanos() as u64 / 100 + 116_444_736_000_000_000
    }

    /// Those to close. Nothing of Spotify's while any of it is in use, and only
    /// what was there the last time too. A widget on the screen has no window
    /// of its own to go by, but it does not sleep.
    fn due(now: &[Program], before: &HashMap<u32, Program>, clock: u64, in_use: bool) -> Vec<u32> {
        // Next to one that is just opening, the others may be needed.
        if in_use || now.iter().any(|p| clock.saturating_sub(p.began) < YOUNG) {
            return Vec::new();
        }
        let known = |p: &Program| before.get(&p.pid).filter(|b| b.began == p.began);
        // All of the widget, or none of it.
        let asleep = now.iter().filter(|p| p.widget).all(|p| known(p).is_some_and(|b| b.worked == p.worked));
        now.iter().filter(|p| known(p).is_some() && (!p.widget || asleep)).map(|p| p.pid).collect()
    }

    fn look(before: HashMap<u32, Program>, close: fn(&Program)) -> HashMap<u32, Program> {
        let all = processes();
        let found: Vec<Program> = all
            .iter()
            .filter(|(_, _, name)| may_be(name))
            .filter(|(pid, _, name)| {
                let family = family(*pid);
                let path = family.is_none().then(|| crate::instance::process_path(*pid)).flatten();
                is_spotify(name, family.as_deref(), path.as_deref())
            })
            .filter_map(|(pid, _, name)| {
                let name = name.to_lowercase();
                let (began, worked) = times(*pid)?;
                Some(Program { pid: *pid, widget: name.contains("gamebar") || name.contains("webview"), began, worked })
            })
            .collect();
        // Most of the time there is nothing, or nothing that was there before.
        if !due(&found, &before, clock(), false).is_empty() {
            let mut relatives: Vec<u32> = found.iter().map(|p| p.pid).collect();
            let mut i = 0;
            while i < relatives.len() {
                let parent = relatives[i];
                let children = all.iter().filter(|(pid, from, _)| *from == parent && !relatives.contains(pid));
                let children: Vec<u32> = children.map(|(pid, ..)| *pid).collect();
                relatives.extend(children);
                i += 1;
            }
            let in_use = has_window(&relatives) || flywave_player::sounding(&relatives);
            let over = due(&found, &before, clock(), in_use);
            found.iter().filter(|p| over.contains(&p.pid)).for_each(close);
        }
        found.into_iter().map(|p| (p.pid, p)).collect()
    }

    /// Number, parent and name of every process.
    fn processes() -> Vec<(u32, u32, String)> {
        let mut out = Vec::new();
        // SAFETY: the entry says its own size, and the list is closed after it
        // was read.
        unsafe {
            let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return out;
            };
            let mut entry =
                PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(list, &mut entry).is_ok();
            while more {
                let end = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
                out.push((entry.th32ProcessID, entry.th32ParentProcessID, name));
                more = Process32NextW(list, &mut entry).is_ok();
            }
            let _ = CloseHandle(list);
        }
        out
    }

    fn times(pid: u32) -> Option<(u64, u64)> {
        let whole = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
        let [mut began, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
        // SAFETY: the handle is closed here, and the times are our own.
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let read = GetProcessTimes(process, &mut began, &mut ended, &mut kernel, &mut user);
            let _ = CloseHandle(process);
            read.ok()?;
        }
        Some((whole(began), whole(kernel) + whole(user)))
    }

    fn has_window(pids: &[u32]) -> bool {
        struct Search<'a> {
            pids: &'a [u32],
            found: bool,
        }
        unsafe extern "system" fn each(window: HWND, search: LPARAM) -> BOOL {
            let search = &mut *(search.0 as *mut Search);
            let (mut pid, mut cloaked) = (0, 0u32);
            GetWindowThreadProcessId(window, Some(&mut pid));
            if search.pids.contains(&pid) && IsWindowVisible(window).as_bool() {
                // Windows hides those of sleeping apps this way.
                let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4);
                search.found |= cloaked == 0;
            }
            BOOL(i32::from(!search.found))
        }
        let mut search = Search { pids, found: false };
        // SAFETY: the search outlives the call, which is over when it returns.
        unsafe {
            // Stopping early counts as an error.
            let _ = EnumWindows(Some(each), LPARAM(&mut search as *mut Search as isize));
        }
        search.found
    }

    fn close(program: &Program) {
        // Its number may be somebody else's by now.
        if times(program.pid).is_none_or(|(began, _)| began != program.began) {
            return;
        }
        // SAFETY: the handle is closed here.
        unsafe {
            if let Ok(process) = OpenProcess(PROCESS_TERMINATE, false, program.pid) {
                let _ = TerminateProcess(process, 0);
                let _ = CloseHandle(process);
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn only_spotifys_own_app_is_closed() {
            let store = Some("SpotifyAB.SpotifyMusic_zpdnekdrzrea0");
            for name in ["SpotifyLauncher.exe", "Spotify.exe", "SpotifyXboxGamebarWebView.exe", "msedgewebview2.exe", "crashpad_handler.exe"] {
                assert!(is_spotify(name, store, None), "{name}");
                // The same names of other apps.
                assert!(!is_spotify(name, Some("5319275A.WhatsAppDesktop_cv1g1gvanyjgm"), None), "{name}");
            }
            assert!(!is_spotify("FlyWave.exe", store, None), "opened from a link in Spotify");
            assert!(!is_spotify("chrome.exe", store, None));
            let at = |name, path| is_spotify(name, None, Some(Path::new(path)));
            assert!(at("Spotify.exe", r"C:\Users\ana\AppData\Roaming\Spotify\Spotify.exe"));
            assert!(!at("Spotify.exe", r"C:\Users\ana\Downloads\Spotify.exe"));
            assert!(!at("soloist.exe", r"C:\Users\ana\AppData\Local\flywave\soloist\app\1-2.1.1.7\soloist.exe"));
            assert!(!at("msedgewebview2.exe", r"C:\Program Files (x86)\Microsoft\EdgeWebView\msedgewebview2.exe"));
            assert!(!is_spotify("Spotify.exe", None, None), "nothing to go by");
        }

        #[test]
        fn what_is_in_use_stays() {
            let program = |pid, widget, worked| Program { pid, widget, began: 7, worked };
            let (launcher, widget) = (program(1, false, 50), program(2, true, 90));
            let now = [launcher.clone(), widget.clone()];
            let seen = |all: &[Program]| all.iter().map(|p| (p.pid, p.clone())).collect::<HashMap<_, _>>();
            assert!(due(&now, &HashMap::new(), YOUNG + 7, false).is_empty(), "seen for the first time");
            assert!(due(&now, &seen(&now), YOUNG + 7, true).is_empty(), "a window or sound");
            // The app is never quite still, and a widget on the screen neither.
            let before = [program(1, false, 40), program(2, true, 80)];
            assert_eq!(due(&now, &seen(&before), YOUNG + 7, false), [1]);
            assert_eq!(due(&now, &seen(&now), YOUNG + 7, false), [1, 2]);
            assert!(due(&now, &seen(&now), YOUNG, false).is_empty(), "its window may be coming");
            // One part awake keeps all of the widget.
            let page = program(3, true, 20);
            let all = [widget.clone(), page.clone()];
            assert!(due(&all, &seen(&[widget.clone(), program(3, true, 10)]), YOUNG + 7, false).is_empty());
            assert_eq!(due(&all, &seen(&all), YOUNG + 7, false), [2, 3]);
            let other = [Program { began: 6, ..launcher }];
            assert!(due(&now, &seen(&other), YOUNG + 7, false).is_empty(), "another one with its number");
        }

        /// Says what would be closed on this computer, and closes nothing.
        #[test]
        #[ignore = "looks at the processes of this computer"]
        fn what_it_would_close() {
            let say = |p: &Program| println!("would close {} widget {}", p.pid, p.widget);
            let before = look(HashMap::new(), say);
            println!("{} of Spotify", before.len());
            std::thread::sleep(Duration::from_secs(5));
            look(before, say);
        }
    }
}

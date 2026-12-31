//! One running player per desktop session. A second launch brings the open
//! window forward instead of creating another copy.
use std::time::{Duration, Instant};

#[cfg(windows)]
pub use imp::{close_running, mark};
#[cfg(windows)]
pub use imp::process_path;
pub use imp::Guard;

pub enum Start {
    First(Guard),
    Existing,
}

/// `link` goes to the copy that is open, if there is one.
pub fn acquire(handoff: bool, mut link: Option<&str>) -> Start {
    let deadline = Instant::now() + Duration::from_secs(if handoff { 15 } else { 4 });
    let mut last_focus = None;
    loop {
        if let Some(guard) = imp::try_acquire() {
            return Start::First(guard);
        }
        if !handoff
            && last_focus.is_none_or(|at: Instant| at.elapsed() >= Duration::from_millis(250))
        {
            last_focus = Some(Instant::now());
            if imp::focus_existing(&mut link) {
                return Start::Existing;
            }
        }
        if Instant::now() >= deadline {
            return Start::Existing;
        }
        std::thread::sleep(Duration::from_millis(45));
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::{
        ffi::OsString,
        path::{Path, PathBuf},
    };
    use windows::{
        core::{w, BOOL, HSTRING, PCWSTR, PWSTR},
        Win32::{
            Foundation::{
                CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM,
                WAIT_TIMEOUT, WPARAM,
            },
            System::Threading::{
                AttachThreadInput, CreateMutexW, GetCurrentThreadId, OpenProcess,
                QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
                PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
                PROCESS_TERMINATE,
            },
            UI::WindowsAndMessaging::{
                BringWindowToTop, EnumWindows, GetClassNameW, GetForegroundWindow, GetPropW,
                GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, PostMessageW,
                RemovePropW, SetForegroundWindow, SetPropW, ShowWindow, SwitchToThisWindow, SW_RESTORE, SW_SHOW, WM_CLOSE,
            },
        },
    };

    /// Set on the player's window, whose name is that of the song.
    const MARK: PCWSTR = w!("FlyLabs.Player");

    /// Lets other copies and the installer find this window, or no longer.
    pub fn mark(window: &rust_glass::winit::window::Window, on: bool) {
        use rust_glass::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let Ok(RawWindowHandle::Win32(raw)) = window.window_handle().map(|h| h.as_raw()) else {
            return;
        };
        let hwnd = HWND(raw.hwnd.get() as _);
        // SAFETY: the window is alive, and the value is only a number to find.
        unsafe {
            if on {
                let _ = SetPropW(hwnd, MARK, Some(HANDLE(1 as _)));
            } else {
                let _ = RemovePropW(hwnd, MARK);
            }
        }
    }

    const MUTEX: &str = "Local\\FlyLabs.Player.v1";

    pub struct Guard(Option<HANDLE>);

    impl Drop for Guard {
        fn drop(&mut self) {
            if let Some(handle) = self.0.take() {
                unsafe {
                    let _ = CloseHandle(handle);
                }
            }
        }
    }

    pub fn try_acquire() -> Option<Guard> {
        let name = HSTRING::from(MUTEX);
        unsafe {
            match CreateMutexW(None, false, &name) {
                Ok(handle) => {
                    if GetLastError() == ERROR_ALREADY_EXISTS {
                        let _ = CloseHandle(handle);
                        None
                    } else {
                        Some(Guard(Some(handle)))
                    }
                }
                Err(_) => Some(Guard(None)),
            }
        }
    }

    struct Search {
        visible: bool,
        found: Vec<HWND>,
    }

    unsafe extern "system" fn collect(hwnd: HWND, lp: LPARAM) -> BOOL {
        let search = &mut *(lp.0 as *mut Search);
        if search.visible && !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let read = |text: [u16; 64], len: i32| {
            String::from_utf16_lossy(&text[..usize::try_from(len).unwrap_or(0)])
        };
        let (mut title, mut class) = ([0u16; 64], [0u16; 64]);
        let long = GetWindowTextW(hwnd, &mut title);
        let wide = GetClassNameW(hwnd, &mut class);
        let marked = !GetPropW(hwnd, MARK).is_invalid();
        if is_player(marked, &read(title, long), &read(class, wide)) && !search.found.contains(&hwnd) {
            search.found.push(hwnd);
        }
        BOOL(1)
    }

    /// Versions up to 0.4.1 have no mark, only their name. That alone is not
    /// enough: a folder called like the app shows it too, and closing that by
    /// force would take the whole desktop with it. Every version so far has
    /// winit's own class.
    fn is_player(marked: bool, title: &str, class: &str) -> bool {
        (marked || title == "Fly Wave") && class == "Window Class"
    }

    #[test]
    fn a_folder_with_the_same_name_is_not_the_player() {
        assert!(is_player(false, "Fly Wave", "Window Class"));
        assert!(!is_player(false, "Fly Wave", "CabinetWClass"));
        assert!(!is_player(false, "Fly Wave - notas", "Window Class"));
        assert!(!is_player(false, "", ""));
        // While a song plays, the window has its name.
        assert!(is_player(true, "Lirio - Marea", "Window Class"));
        assert!(!is_player(true, "Lirio - Marea", "CabinetWClass"));
    }

    fn player_windows(visible: bool) -> Vec<HWND> {
        let mut search = Search {
            visible,
            found: Vec::new(),
        };
        unsafe {
            let _ = EnumWindows(
                Some(collect),
                LPARAM((&mut search as *mut Search).cast::<std::ffi::c_void>() as isize),
            );
        }
        search.found
    }

    fn window_pid(hwnd: HWND) -> u32 {
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        pid
    }

    pub fn focus_existing(link: &mut Option<&str>) -> bool {
        let windows = player_windows(false);
        // Once: it may take a few tries to bring the window forward.
        if link.is_some_and(|link| windows.iter().any(|w| crate::links::give(*w, link))) {
            *link = None;
        }
        windows.into_iter().any(bring_to_front)
    }

    fn bring_to_front(hwnd: HWND) -> bool {
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            } else {
                let _ = ShowWindow(hwnd, SW_SHOW);
            }
            let foreground = GetForegroundWindow();
            let current = GetCurrentThreadId();
            let foreground_thread = if foreground.0.is_null() {
                0
            } else {
                GetWindowThreadProcessId(foreground, None)
            };
            let attached = foreground_thread != 0
                && foreground_thread != current
                && AttachThreadInput(current, foreground_thread, true).as_bool();
            let _ = BringWindowToTop(hwnd);
            let raised = SetForegroundWindow(hwnd).as_bool();
            if attached {
                let _ = AttachThreadInput(current, foreground_thread, false);
            }
            if !raised {
                SwitchToThisWindow(hwnd, true);
            }
            raised || GetForegroundWindow() == hwnd
        }
    }

    pub fn process_path(pid: u32) -> Option<PathBuf> {
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
        let mut buffer = [0u16; 32768];
        let mut len = buffer.len() as u32;
        let result = unsafe {
            QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &mut len,
            )
        };
        unsafe {
            let _ = CloseHandle(handle);
        }
        result.ok()?;
        Some(PathBuf::from(String::from_utf16_lossy(
            &buffer[..len as usize],
        )))
    }

    fn normalized(path: &Path) -> String {
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let mut text: OsString = path.into_os_string();
        let value = text.to_string_lossy();
        let value = value.strip_prefix(r"\\?\").unwrap_or(&value).to_string();
        text = OsString::from(value);
        text.to_string_lossy()
            .replace('/', "\\")
            .to_ascii_lowercase()
    }

    /// Closes running Fly Wave windows gracefully so they save playback first.
    /// `target` limits the gesture to processes started from that executable.
    pub fn close_running(target: Option<&Path>) -> Result<usize, String> {
        let windows = player_windows(false);
        let own = std::process::id();
        let mut selected: Vec<u32> = Vec::new();
        for &hwnd in &windows {
            let pid = window_pid(hwnd);
            if pid == 0 || pid == own || selected.contains(&pid) {
                continue;
            }
            if let Some(target) = target {
                if !process_path(pid).is_some_and(|path| normalized(&path) == normalized(target)) {
                    continue;
                }
            }
            selected.push(pid);
        }
        if selected.is_empty() {
            return Ok(0);
        }
        let mut processes = Vec::new();
        for &pid in &selected {
            if let Ok(handle) = unsafe {
                OpenProcess(
                    PROCESS_SYNCHRONIZE | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
                    false,
                    pid,
                )
            } {
                processes.push((pid, handle));
            }
        }
        for &hwnd in &windows {
            if selected.contains(&window_pid(hwnd)) {
                crate::tray::request_quit(hwnd.0 as isize);
                unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
        }
        let alive = |handle: HANDLE| unsafe { WaitForSingleObject(handle, 0) == WAIT_TIMEOUT };
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if processes.iter().all(|(_, handle)| !alive(*handle)) {
                break;
            }
            if Instant::now() >= deadline {
                for (_, handle) in &processes {
                    if alive(*handle) {
                        unsafe {
                            let _ = TerminateProcess(*handle, 1);
                        }
                    }
                }
                let until = Instant::now() + Duration::from_secs(2);
                while Instant::now() < until && processes.iter().any(|(_, handle)| alive(*handle)) {
                    std::thread::sleep(Duration::from_millis(30));
                }
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        let failed = processes.iter().any(|(_, handle)| alive(*handle))
            || player_windows(false)
                .into_iter()
                .any(|hwnd| selected.contains(&window_pid(hwnd)));
        for (_, handle) in processes {
            unsafe {
                let _ = CloseHandle(handle);
            }
        }
        if failed {
            Err(crate::i18n::tr("Couldn’t close the open Fly Wave window.").into())
        } else {
            Ok(selected.len())
        }
    }
}

#[cfg(unix)]
mod imp {
    use super::*;
    use std::{
        fs::{File, OpenOptions, TryLockError},
        path::PathBuf,
        process::Command,
    };

    pub struct Guard {
        _file: File,
    }

    fn lock_path() -> PathBuf {
        crate::user_data::data_dir().join("instance.lock")
    }

    pub fn try_acquire() -> Option<Guard> {
        let path = lock_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(path)
            .ok()?;
        match file.try_lock() {
            Ok(()) | Err(TryLockError::Error(_)) => Some(Guard { _file: file }),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    pub fn focus_existing(_link: &mut Option<&str>) -> bool {
        #[cfg(target_os = "macos")]
        {
            return Command::new("osascript")
                .args(["-e", r#"tell application "Fly Wave" to activate"#])
                .output()
                .is_ok_and(|out| out.status.success());
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            for (bin, args) in [
                ("wmctrl", vec!["-a", "Fly Wave"]),
                (
                    "xdotool",
                    vec![
                        "search",
                        "--onlyvisible",
                        "--name",
                        "^Fly Wave$",
                        "windowactivate",
                        "--sync",
                    ],
                ),
            ] {
                if Command::new(bin)
                    .args(args)
                    .output()
                    .is_ok_and(|out| out.status.success())
                {
                    return true;
                }
            }
        }
        false
    }
}

#[cfg(not(any(windows, unix)))]
mod imp {
    use super::*;

    pub struct Guard;

    pub fn try_acquire() -> Option<Guard> {
        Some(Guard)
    }

    pub fn focus_existing(_link: &mut Option<&str>) -> bool {
        false
    }
}

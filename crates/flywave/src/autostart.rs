//! Opens Fly Wave with Windows: an entry of this user in the registry, the
//! same one Task Manager lists under startup apps.

/// Passed by Windows, so the window stays in the tray.
pub const QUIET: &str = "--tray";

#[cfg(windows)]
mod imp {
    use std::{io, path::Path};
    use windows_registry::CURRENT_USER;

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    /// Where Task Manager notes that someone switched an entry off.
    const APPROVED: &str =
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    const NAME: &str = "FlyWave";

    fn command(exe: &Path) -> String {
        format!("\"{}\" {}", exe.display(), super::QUIET)
    }

    fn read(run: &str, approved: &str, exe: &Path) -> bool {
        let ours = CURRENT_USER
            .open(run)
            .and_then(|k| k.get_string(NAME))
            .is_ok_and(|v| v.eq_ignore_ascii_case(&command(exe)));
        let off = CURRENT_USER
            .open(approved)
            .and_then(|k| k.get_value(NAME))
            .is_ok_and(|v| v.first().is_some_and(|b| b & 1 == 1));
        ours && !off
    }

    fn write(run: &str, approved: &str, exe: &Path, on: bool) -> io::Result<()> {
        // Both answers clear the note, so ours is the last word.
        if let Ok(key) = CURRENT_USER.options().read().write().open(approved) {
            let _ = key.remove_value(NAME);
        }
        if on {
            CURRENT_USER.create(run)?.set_string(NAME, command(exe))?;
        } else if let Ok(key) = CURRENT_USER.options().read().write().open(run) {
            if key.get_value(NAME).is_ok() {
                key.remove_value(NAME)?;
            }
        }
        Ok(())
    }

    pub fn enabled() -> bool {
        std::env::current_exe().is_ok_and(|exe| read(RUN, APPROVED, &exe))
    }

    pub fn set(on: bool) -> io::Result<()> {
        write(RUN, APPROVED, &std::env::current_exe()?, on)
    }

    #[test]
    fn switches_on_and_off_and_respects_task_manager() {
        let root = format!(r"Software\FlyWave.Test.{}", std::process::id());
        let (run, approved) = (format!(r"{root}\Run"), format!(r"{root}\Approved"));
        let exe = Path::new(r"C:\Fly Wave\FlyWave.exe");
        assert!(!read(&run, &approved, exe));
        write(&run, &approved, exe, false).unwrap();
        write(&run, &approved, exe, true).unwrap();
        assert!(read(&run, &approved, exe));
        assert!(!read(&run, &approved, Path::new(r"D:\Other\FlyWave.exe")));
        let key = CURRENT_USER.create(&approved).unwrap();
        let off = [3u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        key.set_bytes(NAME, windows_registry::Type::Bytes, &off).unwrap();
        assert!(!read(&run, &approved, exe));
        write(&run, &approved, exe, true).unwrap();
        assert!(read(&run, &approved, exe));
        write(&run, &approved, exe, false).unwrap();
        assert!(!read(&run, &approved, exe));
        CURRENT_USER.remove_tree(&root).unwrap();
    }
}

#[cfg(windows)]
pub use imp::{enabled, set};
